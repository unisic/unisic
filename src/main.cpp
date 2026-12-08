#include "AppContext.h"
#include "record/RecordBorderHelper.h"
#include "notify/ClipOsd.h"
#include "notify/NotificationHelper.h"
#include "theme/ThemeController.h"
#include "theme/IconImageProvider.h"
#include "editor/WatermarkPreview.h"
#include "capture/ScrollPreviewProvider.h"
#include "update/StagedUpdate.h"
#include "ConfigPath.h" // app-side UnisicConfig (same-dir include always wins)
// The kit's own ConfigPath.h shares the basename, so it needs the explicit
// relative path; provides UnisicKit::setConfigFilePath (wired in main()).
#include "../external/unisic-kit/src/ConfigPath.h"
#include <QApplication>

#include "diag/DiagLog.h"
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QIcon>
#include <QStyleHints>
#include <QLocalServer>
#include <QLocalSocket>
#include <QLockFile>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QStandardPaths>
#include <QProcess>
#include <QTimer>
#include <QDebug>
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QSocketNotifier>
#include <algorithm>
#include <csignal>
#include <cstdio>
#ifdef _WIN32
#include <windows.h>
#else
#include <sys/socket.h>
#endif
#include <unistd.h>
#if defined(__GLIBC__)
#include <malloc.h>
#endif

static void printHelp(FILE *stream)
{
    std::fputs(
        "Usage: unisic [OPTION]\n"
        "\n"
        "Capture:\n"
        "  --fullscreen                 Capture all screens\n"
        "  --region                     Capture a selected region\n"
        "  --scroll                     Capture a scrolling region (long screenshot)\n"
        "  --window                     Capture the active window\n"
        "  --monitor                    Capture the screen under the cursor\n"
        "  --screen NAME                Capture the monitor named NAME (a wrong name lists them)\n"
        "  --recapture                  Capture the last selected region again\n"
        "  --measure                    Measure a selected region\n"
        "  --gif                        Record a selected region as a GIF\n"
        "\n"
        "Capture options:\n"
        "  --delay SECONDS              Delay a screenshot by 0 to 60 seconds\n"
        "  --output PATH                Save a screenshot to PATH; use - for stdout\n"
        "  --format FORMAT              Use png, jpg, webp, or gif with --output\n"
        "\n"
        "Other options:\n"
        "  --export-settings PATH       Export settings without starting the UI\n"
        "  --import-settings PATH       Import settings without starting the UI\n"
        "  --hotkey ID                  Run a configured hotkey action\n"
        "  --tray-only                  Start without showing the main window\n"
        "  --help                       Show this help and exit\n"
        "  --version                    Show the version and exit\n",
        stream);
}

static bool isKnownOption(const char *argument)
{
    const QByteArray option(argument);
    return option == "--fullscreen" || option == "--region" || option == "--scroll" || option == "--window"
           || option == "--measure" || option == "--monitor" || option == "--recapture"
           || option == "--screen" || option.startsWith("--screen=")
           || option == "--gif" || option == "--delay" || option.startsWith("--delay=")
           || option == "--output" || option.startsWith("--output=")
           || option == "--format" || option.startsWith("--format=")
           || option == "--export-settings" || option == "--import-settings"
           || option == "--hotkey" || option == "--tray-only" || option == "--help"
           || option == "--version";
}

static bool optionRequiresValue(const QByteArray &option)
{
    return option == "--delay" || option == "--output" || option == "--format"
           || option == "--export-settings" || option == "--import-settings"
           || option == "--hotkey" || option == "--screen";
}

static const char *optionMissingValue(int argc, char *argv[])
{
    for (int i = 1; i < argc; ++i) {
        const QByteArray option(argv[i]);
        if (optionRequiresValue(option)
            && (i + 1 == argc || qstrncmp(argv[i + 1], "--", 2) == 0))
            return argv[i];
        if ((option.startsWith("--delay=") || option.startsWith("--output=")
             || option.startsWith("--format=") || option.startsWith("--screen="))
            && option.endsWith('='))
            return argv[i];
    }
    return nullptr;
}

static const char *unexpectedArgument(int argc, char *argv[])
{
    for (int i = 1; i < argc; ++i) {
        const QByteArray argument(argv[i]);
        if (argument.startsWith("--")) {
            if (optionRequiresValue(argument))
                ++i;
            continue;
        }
        return argv[i];
    }
    return nullptr;
}

#ifdef _WIN32
// Windows has no socketpair or sigaction. Ctrl+C, Ctrl+Break and closing the
// console arrive on a thread the system starts for the handler; a queued quit
// is safe from there, and the destructors run on the main thread as on Linux.
static BOOL WINAPI consoleCtrlHandler(DWORD type)
{
    const char *name = type == CTRL_C_EVENT ? "CTRL_C"
                     : type == CTRL_BREAK_EVENT ? "CTRL_BREAK"
                     : type == CTRL_CLOSE_EVENT ? "CTRL_CLOSE"
                                                : "other";
    QMetaObject::invokeMethod(qApp, [name] {
        DiagLog::setQuitReason(QStringLiteral("console %1").arg(QLatin1String(name)));
        QCoreApplication::quit();
    }, Qt::QueuedConnection);
    // The process is killed as soon as a CLOSE handler returns; wait out the
    // system's grace period so the event loop can finish. main() returning
    // ends the process, and this thread with it.
    if (type == CTRL_CLOSE_EVENT)
        Sleep(5000);
    return TRUE;
}
static void installSignalHandlers(QCoreApplication *)
{
    SetConsoleCtrlHandler(consoleCtrlHandler, TRUE);
}
#else
// SIGINT/SIGTERM/SIGHUP must run destructors (QSettings flush, temp-file
// cleanup, tray teardown) — the default handlers kill the process cold and
// every settings change since launch is lost. Self-pipe pattern: the handler
// only write()s (async-signal-safe); the notifier quits the event loop.
static int sigQuitFd[2] = {-1, -1};
static void unixSignalHandler(int sig)
{
    // Carry the signal NUMBER, not a bare token: "the app vanished" reports
    // hinge on whether the quit came from a SIGTERM (systemd stopping the unit,
    // a session manager) or from inside the app, and the log has to say which.
    const char num = static_cast<char>(sig);
    (void)::write(sigQuitFd[1], &num, sizeof(num));
}
static void installSignalHandlers(QCoreApplication *app)
{
    if (::socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0, sigQuitFd) != 0)
        return; // CLOEXEC: ffmpeg/curl/grim children must not inherit the quit pipe
    auto *notifier = new QSocketNotifier(sigQuitFd[0], QSocketNotifier::Read, app);
    QObject::connect(notifier, &QSocketNotifier::activated, app, [] {
        char sig = 0;
        (void)::read(sigQuitFd[0], &sig, sizeof(sig));
        const int number = int(sig);
        DiagLog::setQuitReason(QStringLiteral("signal %1 (%2)")
                                   .arg(number)
                                   .arg(QLatin1String(number == SIGTERM ? "SIGTERM"
                                                      : number == SIGINT ? "SIGINT"
                                                      : number == SIGHUP ? "SIGHUP"
                                                                         : "other")));
        QCoreApplication::quit();
    });
    struct sigaction sa{};
    sa.sa_handler = unixSignalHandler;
    sigemptyset(&sa.sa_mask);
    sa.sa_flags = SA_RESTART;
    sigaction(SIGINT, &sa, nullptr);
    sigaction(SIGTERM, &sa, nullptr);
    sigaction(SIGHUP, &sa, nullptr);
}
#endif

static QString singleInstanceServerName()
{
    // Key on UID ALONE — deliberately not on any session/display env var.
    // Those vary between the launch contexts of ONE graphical session
    // (systemd-autostart vs an interactive click vs a compositor keybind spawn
    // often disagree on WAYLAND_DISPLAY/DISPLAY/XDG_SESSION_ID), splitting the
    // app into duplicate instances: double KGlobalAccel dispatch (every hotkey
    // fires twice) and two QSettings writers racing the same config file. One
    // instance per user is the right guarantee; two concurrent graphical
    // sessions of the same user (rare) sharing one instance is the far smaller
    // cost. Dev builds use their own socket so stable and dev can run (and be
    // CLI-targeted) side by side.
#ifdef _WIN32
    // No UIDs on Windows; the account name is the per-user key there.
    const QString user = qEnvironmentVariable("USERNAME");
#else
    const uint user = getuid();
#endif
#ifdef UNISIC_DEV_BUILD
    return QStringLiteral("app.unisic.UnisicDev.%1").arg(user);
#else
    return QStringLiteral("app.unisic.Unisic.%1").arg(user);
#endif
}

// Returns -1 when --delay is absent, -2 when it is malformed. Keep parsing at
// the CLI boundary: the setting stays untouched and the local socket gets a
// bounded millisecond value rather than arbitrary argv text.
static int cliDelayMs(const QStringList &args)
{
    QString seconds;
    for (int i = 1; i < args.size(); ++i) {
        const QString &arg = args.at(i);
        if (arg == QLatin1String("--delay")) {
            if (i + 1 >= args.size())
                return -2;
            seconds = args.at(++i);
            break;
        }
        if (arg.startsWith(QLatin1String("--delay="))) {
            seconds = arg.mid(8);
            break;
        }
    }
    if (seconds.isEmpty())
        return -1;
    bool ok = false;
    const int parsed = seconds.toInt(&ok);
    return ok && parsed >= 0 && parsed <= 60 ? parsed * 1000 : -2;
}

static QString cliValue(const QStringList &args, const QString &name)
{
    for (int i = 1; i < args.size(); ++i) {
        if (args.at(i) == name && i + 1 < args.size())
            return args.at(i + 1);
        const QString prefix = name + QLatin1Char('=');
        if (args.at(i).startsWith(prefix))
            return args.at(i).mid(prefix.size());
    }
    return {};
}

static QString cliFormat(const QStringList &args)
{
    QString fmt = cliValue(args, QStringLiteral("--format")).toLower();
    if (fmt == QLatin1String("jpeg")) fmt = QStringLiteral("jpg");
    return fmt.isEmpty() ? QStringLiteral("png") : fmt;
}

// Capture flag from argv, mapped to the command sent over the local socket —
// `unisic --region` with a running instance must trigger a capture there, not
// just raise its window.
static QByteArray cliCommand(const QStringList &args)
{
    QByteArray command;
    if (args.contains(QLatin1String("--fullscreen"))) command = "fullscreen";
    else if (args.contains(QLatin1String("--region"))) command = "region";
    else if (args.contains(QLatin1String("--scroll"))) command = "scroll";
    else if (args.contains(QLatin1String("--window"))) command = "window";
    else if (args.contains(QLatin1String("--measure"))) command = "measure";
    else if (args.contains(QLatin1String("--monitor"))) command = "monitor";
    else if (args.contains(QLatin1String("--recapture"))) command = "recapture";
    else if (const QString name = cliValue(args, QStringLiteral("--screen")); !name.isEmpty())
        command = "screen name=" + name.toUtf8().toBase64(QByteArray::Base64UrlEncoding
                                                           | QByteArray::OmitTrailingEquals);
    const int delay = cliDelayMs(args);
    if (!command.isEmpty()) {
        if (delay >= 0)
            command += " delay=" + QByteArray::number(delay);
        QString output = cliValue(args, QStringLiteral("--output"));
        if (!output.isEmpty()) {
            if (output != QLatin1String("-"))
                output = QFileInfo(output).absoluteFilePath();
            command += " output=" + output.toUtf8().toBase64(QByteArray::Base64UrlEncoding
                                                               | QByteArray::OmitTrailingEquals);
            command += " format=" + cliFormat(args).toUtf8();
            if (output == QLatin1String("-"))
                command += " stdout=1";
        }
        return command;
    }
    if (args.contains(QLatin1String("--gif"))) return "gif";
    // `--hotkey <id>` runs a hotkey action's entry point. This is what the
    // desktop custom-shortcut bindings spawn on desktops with no native hotkey
    // backend (COSMIC/Xfce/…), so a running instance behaves like a key press.
    if (args.contains(QLatin1String("--hotkey"))) {
        const QString id = cliValue(args, QStringLiteral("--hotkey"));
        if (!id.isEmpty())
            return "hotkey " + id.toUtf8();
    }
    // Autostart path: if an instance is somehow already running, do nothing
    // (never raise its window) — the flag only shapes a FRESH launch.
    if (args.contains(QLatin1String("--tray-only"))) return "tray";
    return "show";
}

// Commands cross the single-instance socket as a tiny, deliberately boring
// protocol. Parse the optional one-shot delay here too so a running instance
// has identical CLI behavior to a fresh launch.
static bool dispatchCliCommand(const QByteArray &wireCommand, AppContext &context,
                               QLocalSocket *replySocket = nullptr)
{
    const QList<QByteArray> parts = wireCommand.split(' ');
    const QByteArray command = parts.value(0);
    int delayMs = -1;
    QString outputPath;
    QString format = QStringLiteral("png");
    bool toStdout = false;
    QString screenName;
    for (const QByteArray &part : parts) {
        if (part.startsWith("delay=")) {
            bool ok = false;
            const int parsed = part.mid(6).toInt(&ok);
            if (ok && parsed >= 0 && parsed <= 60 * 1000)
                delayMs = parsed;
        } else if (part.startsWith("output=")) {
            outputPath = QString::fromUtf8(QByteArray::fromBase64(
                part.mid(7), QByteArray::Base64UrlEncoding));
        } else if (part.startsWith("format=")) {
            format = QString::fromUtf8(part.mid(7));
        } else if (part == "stdout=1") {
            toStdout = true;
        } else if (part.startsWith("name=")) {
            screenName = QString::fromUtf8(QByteArray::fromBase64(
                part.mid(5), QByteArray::Base64UrlEncoding));
        }
    }
    const bool isCapture = command == "fullscreen" || command == "region"
                           || command == "scroll"
                           || command == "window" || command == "measure"
                           || command == "monitor" || command == "recapture"
                           || command == "screen";
    // A capture already open owns the shared one-shot members (task, upload
    // destination, output, delay). The capture methods refuse a second one, but
    // only after this function has overwritten them and their refusal then
    // clears them, so the capture in progress would finish with the defaults.
    // `--output` callers wait for the outcome, the file as much as stdout, so
    // a script can use the file the moment the command returns.
    const bool replies = replySocket && isCapture && !outputPath.isEmpty();
    if (isCapture && context.captureBusy()) {
        const QString busy = AppContext::tr("Another capture is already active");
        qWarning().noquote() << busy;
        if (replies) {
            replySocket->write("ERR " + busy.toUtf8().toBase64() + "\n");
            replySocket->disconnectFromServer();
        }
        return false;
    }
    if (delayMs >= 0 && isCapture)
        context.setNextCaptureDelayMs(delayMs);
    if (!outputPath.isEmpty()) {
        context.setNextCaptureOutput(toStdout ? QString() : outputPath, format, toStdout);
        if (toStdout && replySocket) {
            QObject::connect(&context, &AppContext::cliCaptureReady, replySocket,
                             [replySocket](const QByteArray &data, const QString &error) {
                if (!error.isEmpty()) {
                    replySocket->write("ERR " + error.toUtf8().toBase64() + "\n");
                } else {
                    replySocket->write("OK " + QByteArray::number(data.size()) + "\n");
                    replySocket->write(data);
                }
                replySocket->disconnectFromServer();
            });
        } else if (replies) {
            QObject::connect(&context, &AppContext::cliCaptureFinished, replySocket,
                             [replySocket](bool ok, const QString &error) {
                replySocket->write(ok ? QByteArray("OK 0\n")
                                      : "ERR " + error.toUtf8().toBase64() + "\n");
                replySocket->disconnectFromServer();
            });
        }
    }
    if (command == "fullscreen") context.captureFullScreen();
    else if (command == "region") context.captureRegion();
    else if (command == "scroll") context.captureScroll();
    else if (command == "window") context.captureWindow();
    else if (command == "measure") context.captureMeasure();
    else if (command == "monitor") context.captureScreenUnderCursor();
    else if (command == "screen") context.captureScreenNamed(screenName);
    else if (command == "recapture") context.recaptureLastRegion();
    else if (command == "gif") context.startGifRegion();
    else if (command == "hotkey") context.runHotkeyAction(QString::fromUtf8(parts.value(1)));
    else if (command == "tray") { /* already running — stay in tray */ }
    else QMetaObject::invokeMethod(&context, "showMainWindowRequested", Qt::QueuedConnection);
    return replies;
}

// Returns -1 when there is no running peer, otherwise the command's exit code.
static int requestExistingCapture(const QString &serverName,
                                        const QByteArray &command)
{
    QLocalSocket socket;
    socket.connectToServer(serverName, QIODevice::ReadWrite);
    if (!socket.waitForConnected(200))
        return -1;
    socket.write(command + '\n');
    socket.flush();
    // flush() has already written the whole command, so this returns false at
    // once on an empty buffer; treating that as failure dropped every reply. A
    // real write failure still shows below as an empty response.
    socket.waitForBytesWritten(1000);
    QByteArray response;
    while (socket.state() != QLocalSocket::UnconnectedState) {
        if (!socket.waitForReadyRead(10 * 60 * 1000)
            && socket.state() != QLocalSocket::UnconnectedState)
            return 1;
        response += socket.readAll();
        if (response.size() > 256 * 1024 * 1024)
            return 1;
    }
    response += socket.readAll();
    // A peer from before file outputs got a reply hangs up without a word
    // after taking the command; that is how it always answered.
    if (response.isEmpty() && !command.split(' ').contains("stdout=1"))
        return 0;
    const int newline = response.indexOf('\n');
    if (newline < 0)
        return 1;
    const QByteArray header = response.left(newline);
    if (header.startsWith("ERR ")) {
        const QString error = QString::fromUtf8(QByteArray::fromBase64(header.mid(4)));
        if (!error.isEmpty())
            qWarning().noquote() << error;
        return 1;
    }
    bool sizeOk = false;
    const qint64 size = header.mid(3).toLongLong(&sizeOk);
    const QByteArray data = response.mid(newline + 1);
    if (!header.startsWith("OK ") || !sizeOk || size != data.size())
        return 1;
    QFile out;
    if (!out.open(stdout, QIODevice::WriteOnly) || out.write(data) != data.size())
        return 1;
    out.close();
    return 0;
}

static bool notifyExistingInstance(const QString &serverName, const QByteArray &command = "show")
{
    QLocalSocket socket;
    socket.connectToServer(serverName, QIODevice::WriteOnly);
    if (!socket.waitForConnected(200))
        return false;
    socket.write(command + "\n");
    socket.flush();
    socket.waitForBytesWritten(500);
    socket.disconnectFromServer();
    return true;
}

static QLocalServer *createSingleInstanceServer(const QString &serverName, QCoreApplication *app,
                                                const QByteArray &command, bool expectsReply,
                                                bool *handedOff, int *handoffResult)
{
    *handedOff = false;
    *handoffResult = 0;

    // Serialize probe-and-listen across near-simultaneous spawns (autostart
    // plus a hotkey `unisic --region`). On Linux listen() refuses a taken
    // name, but removeServer() below is an unconditional unlink that can take
    // the socket another process just bound. On Windows listen() never
    // refuses: Qt creates the pipe without FILE_FLAG_FIRST_PIPE_INSTANCE, so
    // the second process gets its own instance of the same pipe and both boot
    // in full. QLockFile auto-breaks locks held by dead PIDs, so a crash
    // mid-start can't wedge future launches; a failed tryLock (broken tmp)
    // just degrades to the unserialized behavior.
    QLockFile startLock(QDir::temp().filePath(serverName + QStringLiteral(".lock")));
    startLock.tryLock(2000);

    // A peer that came up between main()'s probe and the lock gets the REAL
    // command, and main() exits: continuing would boot a duplicate instance
    // with duplicate hotkey registrations (every press would then fire twice).
    const auto tryHandoff = [&] {
        if (expectsReply) {
            const int result = requestExistingCapture(serverName, command);
            if (result < 0)
                return false;
            *handoffResult = result;
            return true;
        }
        return notifyExistingInstance(serverName, command);
    };
    if (tryHandoff()) {
        *handedOff = true;
        return nullptr;
    }
    auto *server = new QLocalServer(app);
    if (server->listen(serverName))
        return server;
    // No peer answered, so a name still in use is a stale socket from a crash.
    QLocalServer::removeServer(serverName);
    if (server->listen(serverName))
        return server;

    // Still can't bind: a peer that ignored the lock (broken tmp) may have
    // taken the name meanwhile, so hand off instead of continuing as an
    // unguarded duplicate. Only the genuinely environmental no-peer case
    // (broken runtime dir) falls through to warn-and-continue.
    if (tryHandoff()) {
        *handedOff = true;
        delete server;
        return nullptr;
    }
    qWarning() << "Could not create single-instance server:" << server->errorString();
    delete server;
    return nullptr;
}

// KWin only allows org.kde.KWin.ScreenShot2 for apps whose installed
// .desktop file declares X-KDE-DBUS-Restricted-Interfaces. When running
// from a build tree, drop the desktop file into ~/.local/share/applications
// so the silent KDE capture path works.
#ifdef UNISIC_DEV_BUILD
// Desaturate keeping alpha — Format_Grayscale8 would drop the alpha channel
// (see the project's Qt gotchas), so convert per-pixel instead.
static QPixmap grayscalePixmap(const QPixmap &src)
{
    QImage img = src.toImage().convertToFormat(QImage::Format_ARGB32);
    for (int y = 0; y < img.height(); ++y) {
        QRgb *line = reinterpret_cast<QRgb *>(img.scanLine(y));
        for (int x = 0; x < img.width(); ++x) {
            const int g = qGray(line[x]);
            line[x] = qRgba(g, g, g, qAlpha(line[x]));
        }
    }
    return QPixmap::fromImage(img);
}
#endif

static void ensureDesktopFile()
{
    // Dev-run icon: hicolor lookup needs it on disk, not just in qrc.
    const QString iconDir = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation)
                            + QStringLiteral("/icons/hicolor/scalable/apps");
    const QString iconTarget = iconDir + QStringLiteral("/app.unisic.Unisic.svg");
    const QString legacyIconTarget = iconDir + QStringLiteral("/unisic.svg");
    QDir().mkpath(iconDir);
    if (!QFile::exists(iconTarget))
        QFile::copy(QStringLiteral(":/resources/icons/unisic.svg"), iconTarget);
    if (!QFile::exists(legacyIconTarget))
        QFile::copy(QStringLiteral(":/resources/icons/unisic.svg"), legacyIconTarget);
#ifdef UNISIC_DEV_BUILD
    // The dev app gets its own GRAY icon (menu + window + task switcher), so
    // the two flavors are distinguishable at a glance.
    const QString devIconDir = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation)
                               + QStringLiteral("/icons/hicolor/256x256/apps");
    const QString devIconTarget = devIconDir + QStringLiteral("/app.unisic.UnisicDev.png");
    QDir().mkpath(devIconDir);
    if (!QFile::exists(devIconTarget)) {
        const QPixmap gray =
            grayscalePixmap(QIcon(QStringLiteral(":/resources/icons/unisic.svg")).pixmap(256));
        gray.save(devIconTarget, "PNG");
    }
#endif

    const QString dir = QStandardPaths::writableLocation(QStandardPaths::ApplicationsLocation);
    const QString target = dir + QLatin1Char('/') + QGuiApplication::desktopFileName()
                           + QStringLiteral(".desktop");
    // Pre-rename installs dropped org.unisic.Unisic.desktop here; left behind
    // it shows up as a second "Unisic" menu entry.
    QFile::remove(dir + QStringLiteral("/org.unisic.Unisic.desktop"));
#ifdef UNISIC_DEV_BUILD
    // Older dev builds wrote app.unisic.Unisic.desktop here with Exec pointing
    // into the build tree — since ~/.local shadows /usr/share, the menu's
    // "Unisic" then launched the DEV binary instead of the installed stable
    // one. Remove that shadow when its Exec points at this build (or at a
    // binary that no longer exists); a genuine user-made local entry pointing
    // at some other existing binary is left alone.
    {
        const QString shadow = dir + QStringLiteral("/app.unisic.Unisic.desktop");
        QFile sf(shadow);
        if (sf.exists() && sf.open(QIODevice::ReadOnly)) {
            QString exec;
            const QList<QByteArray> shadowLines = sf.readAll().split('\n');
            for (const QByteArray &line : shadowLines) {
                if (!line.startsWith("Exec="))
                    continue;
                exec = QString::fromUtf8(line.mid(5)).trimmed();
                if (exec.startsWith(QLatin1Char('"'))) {
                    const int end = exec.indexOf(QLatin1Char('"'), 1);
                    exec = end > 0 ? exec.mid(1, end - 1) : QString();
                } else {
                    exec = exec.section(QLatin1Char(' '), 0, 0);
                }
                break;
            }
            sf.close();
            if (exec == QCoreApplication::applicationFilePath()
                || (exec.startsWith(QLatin1Char('/')) && !QFile::exists(exec))) {
                QFile::remove(shadow);
                qInfo() << "Removed stale dev shadow of the stable desktop entry:" << shadow;
            }
        }
    }
#endif
    // Quote per the Desktop Entry spec — an unquoted build path with spaces
    // yields an invalid entry and silently breaks ScreenShot2 authorization.
    QString execPath = QCoreApplication::applicationFilePath();
    execPath.replace(QLatin1Char('\\'), QLatin1String("\\\\"))
            .replace(QLatin1Char('"'), QLatin1String("\\\""));
    const QByteArray execLine = "Exec=\"" + execPath.toUtf8() + "\"\n";
#ifdef UNISIC_DEV_BUILD
    // ABSOLUTE path, not a theme name: themed lookup for the freshly-dropped
    // gray dev icon proved unreliable against stale icon caches
    // (icon-theme.cache / icon-cache.kcache) — an absolute Icon= bypasses
    // theme resolution entirely.
    const QByteArray iconLine = "Icon=" + devIconTarget.toUtf8() + "\n";
#else
    const QByteArray iconLine =
        "Icon=" + QGuiApplication::desktopFileName().toUtf8() + "\n";
#endif
    // Two KWin grants: silent screenshots (ScreenShot2 DBus) and native
    // screencasting (zkde_screencast Wayland protocol — no portal dialog).
    const QByteArray restrictedLine =
        "X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n"
        "X-KDE-Wayland-Interfaces=zkde_screencast_unstable_v1\n";

    // Rewrite when missing OR stale (Exec pointing at an old build path) —
    // KWin matches the caller's /proc/<pid>/exe against the desktop Exec, so a
    // stale path silently breaks ScreenShot2 authorization.
    if (QFile::exists(target)) {
        QFile existing(target);
        if (existing.open(QIODevice::ReadOnly)) {
            const QByteArray data = existing.readAll();
            if (data.contains(execLine) && data.contains(iconLine) && data.contains(restrictedLine))
                return;
        }
    }
    QDir().mkpath(dir);
    QFile f(target);
    if (!f.open(QIODevice::WriteOnly | QIODevice::Truncate))
        return;
    f.write("[Desktop Entry]\n"
            "Type=Application\n"
            "Name=" + QGuiApplication::applicationDisplayName().toUtf8() + "\n"
            "Comment=Screenshots, annotations, uploads and GIF recording\n"
            + execLine +
            iconLine +
            "Terminal=false\n"
            "Categories=Utility;Graphics;\n"
            + restrictedLine);
    f.close();
    qInfo() << "Installed" << target << "(enables silent KWin capture)";

    // KWin reads restricted-interface grants from KDE's service cache (ksycoca),
    // which doesn't index a just-written desktop file until re-login. Rebuild it
    // now so silent capture can work in this very session.
    const QString sycoca = QStandardPaths::findExecutable(QStringLiteral("kbuildsycoca6"));
    if (!sycoca.isEmpty()) {
        // Detached: blocking up to 5 s here stalls first-run startup; if the
        // rebuild isn't done for the very first capture, the KWin path just
        // falls back to the portal once.
        QProcess::startDetached(sycoca, {});
    }
}

int main(int argc, char *argv[])
{
    // FIRST statement, before QApplication and before the helper dispatch
    // below: a crash or a QPA/QML warning that happens during construction is
    // exactly the kind this exists to catch. Opens no file (that waits until
    // this process has won the single-instance handshake) and installs the
    // message handler by CHAINING, so journald keeps getting everything.
    DiagLog::install(argc, argv);
    // This must precede QApplication and staged-update dispatch: informational
    // CLI requests must not start the UI or change what runs.
    for (int i = 1; i < argc; ++i) {
        if (qstrcmp(argv[i], "--help") == 0) {
            printHelp(stdout);
            return 0;
        }
        if (qstrcmp(argv[i], "--version") == 0) {
            std::fputs(UNISIC_VERSION "\n", stdout);
            return 0;
        }
    }
    // Point unisic-kit's config resolution at THIS app's settings file before
    // anything from the kit (ThemeController's QSettings, themesFolder) is
    // constructed. The explicit file override — not setConfigName — because
    // Unisic's historical layout keeps the basename "unisic.conf" even in the
    // dev build's "unisic-dev" dir, which the kit's <name>/<name>.conf
    // derivation cannot express.
    UnisicKit::setConfigFilePath(UnisicConfig::filePath());
    // Record-border helper FIRST — before QApplication (it must boot on xcb,
    // not wayland; the platform is fixed at construction) and before the
    // single-instance handshake (the helper is a child of the running
    // instance, never a peer).
    for (int i = 1; i < argc; ++i) {
        if (qstrcmp(argv[i], "--record-border-helper") == 0)
            return runRecordBorderHelper(argc, argv);
        // Styled capture card for GNOME/mutter — same xcb-before-QApplication
        // reason as the record border (one process can't host two QPA platforms).
        if (qstrcmp(argv[i], "--notification-helper") == 0)
            return runNotificationHelper(argc, argv);
        // The clip indicator on X11 / GNOME, same reason again.
        if (qstrcmp(argv[i], "--osd-helper") == 0)
            return runOsdHelper(argc, argv);
    }
    for (int i = 1; i < argc; ++i) {
        if (qstrncmp(argv[i], "--", 2) == 0 && !isKnownOption(argv[i])) {
            std::fprintf(stderr, "Unknown option: %s\n\n", argv[i]);
            printHelp(stderr);
            return 2;
        }
    }
    if (const char *option = optionMissingValue(argc, argv)) {
        std::fprintf(stderr, "%s requires a value\n\n", option);
        printHelp(stderr);
        return 2;
    }
    if (const char *argument = unexpectedArgument(argc, argv)) {
        std::fprintf(stderr, "Unexpected argument: %s\n\n", argument);
        printHelp(stderr);
        return 2;
    }
    QStringList args;
    args.reserve(argc);
    for (int i = 0; i < argc; ++i)
        args.append(QString::fromLocal8Bit(argv[i]));
    const int delayMs = cliDelayMs(args);
    if (delayMs == -2) {
        std::fputs("--delay expects whole seconds from 0 to 60\n\n", stderr);
        printHelp(stderr);
        return 2;
    }
    const bool screenshotRequested = args.contains(QLatin1String("--fullscreen"))
                                   || args.contains(QLatin1String("--region"))
                                   || args.contains(QLatin1String("--scroll"))
                                   || args.contains(QLatin1String("--window"))
                                   || args.contains(QLatin1String("--measure"))
                                   || args.contains(QLatin1String("--monitor"))
                                   || args.contains(QLatin1String("--recapture"))
                                   || !cliValue(args, QStringLiteral("--screen")).isEmpty();
    if (delayMs >= 0 && !screenshotRequested) {
        std::fputs("--delay requires --fullscreen, --region, --scroll, --window, --measure, --monitor, --screen, or --recapture\n\n", stderr);
        printHelp(stderr);
        return 2;
    }
    const QString outputArg = cliValue(args, QStringLiteral("--output"));
    if (!outputArg.isEmpty() && !screenshotRequested) {
        std::fputs("--output requires --fullscreen, --region, --scroll, --window, --measure, --monitor, --screen, or --recapture\n\n", stderr);
        printHelp(stderr);
        return 2;
    }
    const QString outputFormat = cliFormat(args);
    const bool formatRequested = args.contains(QLatin1String("--format"))
                                 || std::any_of(args.cbegin(), args.cend(), [](const QString &arg) {
                                        return arg.startsWith(QLatin1String("--format="));
                                    });
    if (formatRequested && outputArg.isEmpty()) {
        std::fputs("--format requires --output\n\n", stderr);
        printHelp(stderr);
        return 2;
    }
    if (!outputArg.isEmpty() && outputFormat != QLatin1String("png")
        && outputFormat != QLatin1String("jpg") && outputFormat != QLatin1String("webp")
        && outputFormat != QLatin1String("gif")) {
        std::fputs("--format expects png, jpg, webp, or gif\n\n", stderr);
        printHelp(stderr);
        return 2;
    }
    execStagedUpdate(argc, argv);
#if defined(__GLIBC__)
    // Pin the dynamic mmap threshold. Recording pushes a frame-sized (8–33 MB)
    // QByteArray per sample through QProcess's write buffer; glibc raises its
    // mmap threshold to that block size after the first such free, after which
    // every frame is served from the heap — where freed pages linger until
    // malloc_trim, inflating RSS for the whole recording. A fixed 1 MB
    // threshold keeps frame-sized blocks in mmap so the kernel reclaims them
    // the moment they are freed (measured: −25% steady recording RSS; the
    // per-frame memcpy dominates the mmap cost either way).
    mallopt(M_MMAP_THRESHOLD, 1 << 20);
#endif
    // The desktop id is named BEFORE the application object exists. Qt 6.10+
    // registers it with xdg-desktop-portal (host Registry.Register) from its
    // platform services, which the QApplication constructor builds before the
    // platform theme. Named afterwards, Qt defers that call to the event loop,
    // and by then the platform theme and ThemeController have already reached
    // the portal on the same connection: the portal pins the identity at the
    // first call, refuses the late Register ("Connection already associated
    // with an application ID") and Qt prints it as a warning on every start
    // (#123). The static setter is safe before construction.
#ifdef UNISIC_DEV_BUILD
    QGuiApplication::setDesktopFileName(QStringLiteral("app.unisic.UnisicDev"));
#else
    QGuiApplication::setDesktopFileName(QStringLiteral("app.unisic.Unisic"));
#endif
    // GNOME: Qt's gtk3 platform theme opens the Open/Save dialogs as GTK3
    // dialogs, and GNOME's dark style never reaches GTK3 - it is a libadwaita
    // preference, the legacy GTK theme stays light unless the user flips it in
    // Tweaks. So a dark Unisic got a light file dialog (#118). The portal theme
    // keeps gtk3 as its base (fonts, icons, palette) and routes only the file
    // dialog to xdg-desktop-portal-gnome, which does follow the style. One
    // portal round-trip in the QApplication constructor; a user-set theme and
    // the sandbox (Qt picks the portal theme there itself) are left alone.
    if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORMTHEME")
        && qEnvironmentVariableIsEmpty("FLATPAK_ID")
        && qEnvironmentVariable("XDG_CURRENT_DESKTOP").contains(QLatin1String("GNOME"),
                                                                Qt::CaseInsensitive))
        qputenv("QT_QPA_PLATFORMTHEME", "xdgdesktopportal");
    QApplication app(argc, argv); // QApplication: needed for QSystemTrayIcon/QMenu
    // Dev builds are a SEPARATE app: own application name (which moves every
    // QStandardPaths location: cache, history, U-2-Net model), own desktop id,
    // own single-instance socket, own config dir (ConfigPath.h) and own
    // KGlobalAccel component (GlobalHotkeys.h) — so a build-tree binary never
    // shadows or fights the installed stable Unisic. (The desktop id is set
    // above, before the QApplication.)
#ifdef UNISIC_DEV_BUILD
    app.setApplicationName(QStringLiteral("unisic-dev"));
    app.setApplicationDisplayName(QStringLiteral("Unisic (dev)"));
#else
    app.setApplicationName(QStringLiteral("unisic"));
    app.setApplicationDisplayName(QStringLiteral("Unisic"));
#endif
    app.setApplicationVersion(QStringLiteral(UNISIC_VERSION));
    app.setOrganizationName(QStringLiteral("Unisic"));
#ifdef UNISIC_DEV_BUILD
    // Gray window icon = dev build, at a glance.
    app.setWindowIcon(QIcon(
        grayscalePixmap(QIcon(QStringLiteral(":/resources/icons/unisic.svg")).pixmap(256))));
#else
    app.setWindowIcon(QIcon(QStringLiteral(":/resources/icons/unisic.svg")));
#endif
    app.setQuitOnLastWindowClosed(false); // lives in the tray

    // The AppImage, the portable tarball and the Windows bundle ship ffmpeg (and
    // on Linux wl-copy, grim and the other helpers) beside the binary, but
    // nothing puts that folder on PATH: AppRun is a bare symlink and Windows
    // never searches it. Every lookup went to the host, so a helper the host
    // lacked counted as missing (#121) and a present one replaced the bundled
    // copy CI checked. The bundle goes first; an install already on PATH is
    // untouched.
    {
        const QString binDir = QDir::toNativeSeparators(QCoreApplication::applicationDirPath());
        const QByteArray path = qgetenv("PATH");
        if (!QStandardPaths::findExecutable(QStringLiteral("ffmpeg"), {binDir}).isEmpty()
            && !QString::fromLocal8Bit(path).split(QDir::listSeparator()).contains(binDir))
            qputenv("PATH", QFile::encodeName(binDir) + QDir::listSeparator().toLatin1() + path);
    }

    const bool settingsBatchMode = args.contains(QLatin1String("--export-settings"))
                                   || args.contains(QLatin1String("--import-settings"));

    // Batch modes run headless and exit — never boot the tray/QML/hotkeys and
    // never race a running instance's single-instance socket.
    if (settingsBatchMode) {
        // Headless: the QML engine normally instantiates the ThemeController
        // singleton — without one, themeName would silently drop out of
        // export/import.
        ThemeController batchTheme;
        AppContext batchContext;
        const int i = args.indexOf(QLatin1String("--export-settings"));
        const int j = args.indexOf(QLatin1String("--import-settings"));
        QString err;
        if (i >= 0) {
            if (i + 1 >= args.size()) {
                qWarning() << "--export-settings requires a file path";
                return 2;
            }
            err = batchContext.exportSettings(QUrl::fromLocalFile(args[i + 1]));
        } else if (j >= 0) {
            if (j + 1 >= args.size()) {
                qWarning() << "--import-settings requires a file path";
                return 2;
            }
            err = batchContext.importSettings(QUrl::fromLocalFile(args[j + 1]));
            if (err.isEmpty())
                qInfo() << "Settings imported - restart a running Unisic instance to apply them.";
        }
        if (!err.isEmpty()) {
            qWarning().noquote() << err;
            return 1;
        }
        return 0;
    }

    const QString serverName = singleInstanceServerName();
    const QByteArray startupCommand = cliCommand(args);
    const bool stdoutCapture = outputArg == QLatin1String("-");
    if (!outputArg.isEmpty()) {
        const int forwarded = requestExistingCapture(serverName, startupCommand);
        if (forwarded >= 0)
            return forwarded;
    } else if (notifyExistingInstance(serverName, startupCommand)) {
        return 0;
    }
    bool handedOff = false;
    int handoffResult = 0;
    QLocalServer *singleInstanceServer =
        createSingleInstanceServer(serverName, &app, startupCommand, !outputArg.isEmpty(),
                                   &handedOff, &handoffResult);
    if (handedOff)
        return handoffResult;
    // Batch mode and a forwarded command above run without an event loop - the
    // self-pipe notifier would never fire there, and `--output` blocks for as
    // long as the capture takes, so Ctrl+C has to kill it the default way.
    installSignalHandlers(&app);
    if (singleInstanceServer) {
        QObject::connect(&app, &QCoreApplication::aboutToQuit, &app,
                         [serverName] { QLocalServer::removeServer(serverName); });
    }

    // PHASE 2 of the diagnostic log, deliberately here and not earlier: every
    // return above this line belongs to a process that forwarded its command
    // to the RUNNING instance and is about to exit, and rotating the log from
    // one of those would throw away the running instance's own file.
    DiagLog::openLogFile();
    QObject::connect(&app, &QCoreApplication::aboutToQuit, &app,
                     [] { DiagLog::markCleanExit(); });

    QQuickStyle::setStyle(QStringLiteral("Basic")); // fully custom look, no platform theme

    // Resolve missing draw-* names against Breeze so the "System" theme still
    // gets tool icons under desktop themes that lack them.
    const bool dark = QGuiApplication::styleHints()
                      && QGuiApplication::styleHints()->colorScheme() == Qt::ColorScheme::Dark;
    QIcon::setFallbackThemeName(dark ? QStringLiteral("breeze-dark") : QStringLiteral("breeze"));
    // Re-pin on runtime light/dark flips — a fallback frozen at startup keeps
    // serving the old scheme's glyphs (dark-on-dark = invisible icons) even
    // though ThemeController bumps rev and every icon re-fetches. Direct
    // connection runs during signal emission, BEFORE ThemeController's queued
    // rev bump, so the re-fetch resolves against the corrected fallback
    // (setFallbackThemeName also flushes Qt's icon-loader cache).
    if (auto *hints = QGuiApplication::styleHints()) {
        QObject::connect(hints, &QStyleHints::colorSchemeChanged, &app,
                         [](Qt::ColorScheme scheme) {
            QIcon::setFallbackThemeName(scheme == Qt::ColorScheme::Dark
                                            ? QStringLiteral("breeze-dark")
                                            : QStringLiteral("breeze"));
        });
    }

    // The desktop file exists solely for KWin's ScreenShot2 authorization —
    // skip the app-grid pollution (with an Exec that goes stale on every
    // build-tree move / AppImage remount) on other desktops. Detect KWin by
    // its D-Bus name, not XDG_CURRENT_DESKTOP — the env var is missing on
    // systemd-autostart, where gating on it would skip the authz setup on a
    // real KDE session.
    // NOT when running as an AppImage: the user manages desktop integration
    // with a dedicated tool (AppImageLauncher, LeverGear, Gear Lever), and the
    // app dropping its own .desktop fights that — a duplicate menu entry whose
    // Exec points at the transient FUSE mount path, stale the moment the
    // AppImage moves or the mount changes. (It only ever bought silent KWin
    // ScreenShot2 authz, which was already unreliable for an AppImage since
    // KWin matches /proc/pid/exe against the .desktop Exec and the mount path
    // differs every run; the portal path still works.)
    if (qEnvironmentVariable("APPIMAGE").isEmpty()) {
        auto *bi = QDBusConnection::sessionBus().interface();
        const bool kwin = bi && bi->isServiceRegistered(QStringLiteral("org.kde.KWin"));
        if (kwin
            || qEnvironmentVariable("XDG_CURRENT_DESKTOP").contains(QLatin1String("KDE"),
                                                                    Qt::CaseInsensitive))
            ensureDesktopFile();
    }

    // ThemeController is a module QML singleton (engine-created); the icon
    // provider shares that instance lazily via ThemeController::instance().
    AppContext context;
    // Install the UI-language translators BEFORE the engine loads, so every
    // qsTr in the QML is resolved against the chosen language on first paint.
    context.applyLanguage();
    QQmlApplicationEngine engine;
    engine.addImageProvider(QStringLiteral("icon"), new IconImageProvider(nullptr));
    // Settings-only: renders the live watermark onto a mock capture. The
    // engine takes ownership, and it outlives every QML request by construction.
    engine.addImageProvider(QStringLiteral("watermark"),
                            new WatermarkPreviewProvider(&context));
    engine.addImageProvider(QStringLiteral("scrollpreview"),
                            new ScrollPreviewProvider(&context));
    engine.rootContext()->setContextProperty(QStringLiteral("App"), &context);
    // Autostart path: `unisic --tray-only` boots straight into the tray with no
    // main window (Main.qml binds `visible: !startHidden`). A manual `unisic`
    // still shows the window. Set BEFORE load so there is no visible flash.
    const bool trayOnly = args.contains(QLatin1String("--tray-only"));
    engine.rootContext()->setContextProperty(QStringLiteral("startHidden"),
                                             trayOnly || stdoutCapture);
    context.initialize(&engine);

    if (singleInstanceServer) {
        QObject::connect(singleInstanceServer, &QLocalServer::newConnection, &context,
                         [singleInstanceServer, &context] {
            while (QLocalSocket *socket = singleInstanceServer->nextPendingConnection()) {
                QObject::connect(socket, &QLocalSocket::disconnected, socket, &QObject::deleteLater);
                // Dispatch the forwarded CLI action (`unisic --region` with a
                // running instance must capture, not just raise the window).
                auto dispatch = [socket, &context] {
                    const QByteArray cmd = socket->readAll().trimmed();
                    if (cmd.isEmpty())
                        return; // second delivery (readyRead after manual call)
                    const bool waitsForReply = dispatchCliCommand(cmd, context, socket);
                    if (!waitsForReply)
                        socket->disconnectFromServer();
                };
                QObject::connect(socket, &QLocalSocket::readyRead, &context, dispatch);
                if (socket->bytesAvailable() > 0)
                    dispatch();
            }
        });
    }

    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] {
                         DiagLog::setQuitReason(QStringLiteral("QML root object failed to load"));
                         QCoreApplication::exit(1);
                     }, Qt::QueuedConnection);
    engine.load(QUrl(QStringLiteral("qrc:/qt/qml/Unisic/qml/Main.qml")));

    // Tray app: the main window spends most of its life hidden. Qt Quick's
    // default is to keep the whole scene graph AND the graphics context alive
    // across hide, so after the first open every close-to-tray pins the
    // window's textures, glyph atlases and swapchain in RAM until the next
    // show — for the lifetime of a background process. Non-persistent flags
    // let the render loop drop all of it on hide (releaseResources() nudges it
    // immediately); re-show pays a one-time scene-graph rebuild, invisible
    // next to the window-open animation itself.
    if (auto *mainWin = qobject_cast<QQuickWindow *>(engine.rootObjects().value(0))) {
        mainWin->setPersistentSceneGraph(false);
        mainWin->setPersistentGraphics(false);
        QObject::connect(mainWin, &QWindow::visibleChanged, mainWin, [mainWin](bool visible) {
            if (!visible)
                mainWin->releaseResources();
        });
    }

    // CLI triggers: screenshot modes, measure overlay, or GIF.
    if (stdoutCapture) {
        QObject::connect(&context, &AppContext::cliCaptureReady, &app,
                         [&app](const QByteArray &data, const QString &error) {
            if (!error.isEmpty()) {
                qWarning().noquote() << error;
                app.exit(1);
                return;
            }
            QFile out;
            if (!out.open(stdout, QIODevice::WriteOnly)
                || out.write(data) != data.size()) {
                app.exit(1);
                return;
            }
            out.close();
            app.exit(0);
        });
    } else if (!outputArg.isEmpty()) {
        // `unisic --region --output shot.png` is a one-shot, exactly like the
        // `--output -` variant above: end when the capture has been written,
        // instead of staying resident and holding the terminal for good. The
        // connect lives HERE, in the process that parsed --output off argv - a
        // running instance handed the same command over the single-instance
        // socket never reaches this line, so it is not the one that exits.
        QObject::connect(&context, &AppContext::cliCaptureFinished, &app,
                         [&app](bool ok, const QString &error) {
            if (!error.isEmpty())
                qWarning().noquote() << error;
            app.exit(ok ? 0 : 1);
        });
    }
    QTimer::singleShot(300, &context, [&context, args, delayMs, outputArg, outputFormat] {
        // The capture entry points no longer answer a refused call themselves, so
        // a busy resident would leave this --output run waiting for nothing.
        if (!outputArg.isEmpty() && context.captureBusy()) {
            qWarning().noquote() << AppContext::tr("Another capture is already active");
            QCoreApplication::exit(1);
            return;
        }
        if (delayMs >= 0)
            context.setNextCaptureDelayMs(delayMs);
        if (!outputArg.isEmpty()) {
            const bool toStdout = outputArg == QLatin1String("-");
            context.setNextCaptureOutput(
                toStdout ? QString() : QFileInfo(outputArg).absoluteFilePath(),
                outputFormat, toStdout);
        }
        if (args.contains(QLatin1String("--fullscreen"))) context.captureFullScreen();
        else if (args.contains(QLatin1String("--region"))) context.captureRegion();
        else if (args.contains(QLatin1String("--scroll"))) context.captureScroll();
        else if (args.contains(QLatin1String("--window"))) context.captureWindow();
        else if (args.contains(QLatin1String("--measure"))) context.captureMeasure();
        else if (args.contains(QLatin1String("--monitor"))) context.captureScreenUnderCursor();
        else if (args.contains(QLatin1String("--recapture"))) context.recaptureLastRegion();
        else if (const QString name = cliValue(args, QStringLiteral("--screen")); !name.isEmpty())
            context.captureScreenNamed(name);
        else if (args.contains(QLatin1String("--gif"))) context.startGifRegion();
        else if (args.contains(QLatin1String("--hotkey")))
            context.runHotkeyAction(cliValue(args, QStringLiteral("--hotkey")));
    });

    // Safety net for --tray-only: if this desktop has no system-tray host AT ALL
    // (GNOME without AppIndicator, bare wlroots), a hidden start would be
    // unreachable, so reveal the window. But a cold-boot login — exactly when
    // autostart fires — can take many seconds for plasmashell/waybar to register
    // the StatusNotifier host, and setupTray()'s watcher waits for it. So DON'T
    // reveal on a short fixed delay (that popped the window mid-login); use a
    // generous deadline AND cancel it the moment a tray actually appears.
    if (trayOnly && !context.trayAvailable()) {
        auto *reveal = new QTimer(&context);
        reveal->setSingleShot(true);
        reveal->setInterval(30000);
        QObject::connect(reveal, &QTimer::timeout, &context, [&context, reveal] {
            reveal->deleteLater();
            if (!context.trayAvailable())
                QMetaObject::invokeMethod(&context, "showMainWindowRequested",
                                          Qt::QueuedConnection);
        });
        // Tray showed up in time — no reveal needed.
        QObject::connect(&context, &AppContext::trayAvailableChanged, reveal, [reveal] {
            reveal->stop();
            reveal->deleteLater();
        });
        reveal->start();
    }

    return app.exec();
}
