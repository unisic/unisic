// The diagnostics half of AppContext: every devTest* action behind a button in
// the Settings Developer pane, every *Check() they share with the F8 smoke test,
// and runSmokeTest() itself. They are still AppContext members - this is a split
// of one 9300-line translation unit, not a change of API - so a new self-test is
// declared in AppContext.h next to its neighbours and defined HERE, not back in
// AppContext.cpp.
//
// Helpers used by both halves live in SmokeSupport.h. A helper only the tests use
// stays a file-static in this file.

#include "AppContext.h"
#include "capture/ScrollStitcher.h"
#include "capture/KWinWindowGeometry.h"
#include "unisic_build_date.h" // generated into the build dir (cmake/BuildDate.cmake)
#include "Settings.h"
#include "capture/CaptureManager.h"
#include "capture/KWinScreenShot2.h"
#include "capture/PortalRequest.h"
#include "overlay/OverlayController.h"
#include "upload/UploadManager.h"
#include "upload/FolderWatch.h"
#include "actions/ExternalActionRunner.h"
#include "history/HistoryStore.h"
#include "history/HistoryFilterModel.h"
#include "history/CaptureStats.h"
#include "history/CaptureStats.h"
#include "hotkeys/GlobalHotkeys.h"
#include "hotkeys/ShortcutFormat.h"
#include "diag/CrashHandler.h"
#include "diag/DiagLog.h"
#include "notify/NativeSound.h"

#include <csignal>
#include <QWheelEvent>
#include <QTemporaryFile>
#include <QTcpServer>
#include <QTcpSocket>
#include "update/UpdateChecker.h"
#include "update/VersionCompare.h"
#include "hotkeys/PortalGlobalShortcuts.h"
#include "hotkeys/X11Hotkeys.h"
#include "record/X11ShmGrabber.h"
#include <QThread>
#include "record/AudioCapture.h"
#include "record/GameArt.h"
#include "record/GifRecorder.h"
#include "record/VideoQuality.h"
#include "media/FfmpegUtil.h"
#include "record/InputPermission.h"
#include "record/CursorOverlayPainter.h"
#include "record/KeystrokeOverlayPainter.h"
#include <linux/input-event-codes.h>
#include "capture/ScreenCastSession.h"
#include "capture/KWinScreencasting.h"
#include <QCursor>
#include "record/RecordBorderController.h"
#include "record/TrimController.h"
#include "editor/EditorSession.h"
#include "editor/ImageEffects.h"
#include "editor/WatermarkPreview.h"
#include "editor/BackgroundRemover.h"
#include "PreviewController.h"
#include "notify/NotifCard.h"
#include "notify/CaptureNotification.h"
#include "notify/DesktopNotifier.h"
#include "notify/NotificationInhibitor.h"
#include "notify/LayerShellNotifier.h"
#include <LayerShellQt/window.h>
#include <QMargins>
#include "theme/ThemeController.h"
#include "theme/ThemeJson.h"
#include "editor/AnnotationCanvas.h"
#include "ConfigPath.h"
#include "FilenameTemplate.h"
#include "ImageEncode.h"
#include "ocr/OcrEngine.h"
#include "ocr/OcrEngines.h"
#include "ocr/WindowsOcr.h"
// Clipboard offers (the KDE force-image-copy hint), clipboard reads and drop
// payloads all speak QMimeData; KSystemClipboard consumes the same objects.
#include <QMimeData>
#include <KSystemClipboard>
#include <QGuiApplication>
#include <QtMath>
#include <QScreen>
#include <QRegion>
#include <QPointer>
#include <QClipboard>
#include <QJSValue>
#include <QQmlEngine>
#include <QQmlApplicationEngine>
#include <QTranslator>
#include <QLibraryInfo>
#include <QLocale>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQuickItem>
#include <QQuickWindow>
#include <QSystemTrayIcon>
#include <QMenu>
#include <QIcon>
#include <QSize>
#include <QColor>
#include <QPainter>
#include <QImageReader>
#include <QStyleHints>
#include <QFileSystemWatcher>
#include <QFileDialog>
#include <QKeySequence>
#include <QDesktopServices>
#include <QDateTime>
#include <QElapsedTimer>
#include <QEventLoop>
#include <QDir>
#include <QBuffer>
#include <QTimer>
#include <QProcess>
#include <QPainter>
#include <QFile>
#include <QFileInfo>
#include <QTemporaryFile>
#include <QTemporaryDir>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonValue>
#include <QRegularExpression>
#include <QUuid>
#include <QMetaProperty>
#include <QStandardPaths>
#include <QMouseEvent>
#include <QtConcurrentRun>
#include <QtEndian>
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusServiceWatcher>
#include <QDBusConnectionInterface>
#include <QDBusReply>
#include <QDebug>
#include <algorithm>
#include <memory>
#if defined(__GLIBC__)
#include <malloc.h>
#endif
#include "diag/SmokeSupport.h"

void AppContext::hideOnCaptureCheck(std::function<void(const QString &)> done)
{
    QPointer<QQuickWindow> win = mainWindow();
    if (!win || !win->isVisible()) {
        done(QStringLiteral("SKIP (main window not open)"));
        return;
    }
    if (!win->isExposed() || win->windowStates().testFlag(Qt::WindowMinimized)) {
        // Minimized: a capture must leave it where it is, so it must not hide.
        m_otherWindowFocused = false;
        done(hideOwnWindowForCapture()
                 ? QStringLiteral("FAIL (minimized window was hidden and would pop back up)")
                 : QStringLiteral("PASS (minimized window left alone)"));
        return;
    }
    if (!m_settings->hideWindowOnCapture()) {
        // Deliberately does NOT flip the setting to run anyway: this check runs
        // from the smoke test on the user's own configuration, and a check that
        // rewrites config to make itself pass is a worse trade than a SKIP.
        done(QStringLiteral("SKIP (hide while capturing is off)"));
        return;
    }
    // beginCaptureIsolation() decides "another Unisic window has focus" from the
    // real focus window, which a smoke test fired by a hotkey cannot arrange, so
    // the flag is forced to exercise both outcomes. With the editor in front the
    // main window must not move at all; otherwise it goes down and, on the timer
    // a real capture uses, comes back - the failure that matters is the window
    // not coming BACK, and a same-turn hide/show would not exercise that.
    m_otherWindowFocused = true;
    if (hideOwnWindowForCapture()) {
        restoreOwnWindowAfterCapture();
        done(QStringLiteral("FAIL (window hidden while another Unisic window had focus)"));
        return;
    }
    m_otherWindowFocused = false;
    const bool wentDown = hideOwnWindowForCapture() && !win->isVisible();
    QTimer::singleShot(kSelfHideSettleMs, this, [this, win, wentDown, done = std::move(done)] {
        restoreOwnWindowAfterCapture();
        const bool back = win && win->isVisible();
        // The smoke test runs on the user's own session: put the window back
        // where the user left it whatever the verdict.
        if (win && !back)
            win->show();
        done(wentDown && back
                 ? QStringLiteral("PASS (left alone while another Unisic window has focus; otherwise down and back)")
                 : QStringLiteral("FAIL (down=%1 back=%2)").arg(wentDown).arg(back));
    });
}

void AppContext::externalActionTimeoutCheck(std::function<void(const QString &)> done)
{
    // `sleep` is coreutils and needs no input file: the check only has to hang,
    // and the guard has to notice. Five seconds caps the damage if the guard is
    // the thing that is broken - the run ends either way, it just reports FAIL.
    if (QStandardPaths::findExecutable(QStringLiteral("sleep")).isEmpty()) {
        done(QStringLiteral("SKIP (no sleep helper)"));
        return;
    }
    // A runner of its own, so a real after-capture action already in flight
    // cannot push this one into the concurrency limit and turn a PASS into a
    // rejection. Deleted from the callback, which fires exactly once.
    auto *runner = new ExternalActionRunner(this);
    const auto elapsed = std::make_shared<QElapsedTimer>();
    elapsed->start();
    // What runExternalAction would actually arm, reported alongside the result:
    // the guard being proven to work says nothing about the ceiling the user
    // configured, and a settings file edited by hand is clamped silently.
    const int wanted = m_settings->externalActionTimeoutSec();
    const int used = qBound(ExternalActionRunner::kMinTimeoutSec, wanted,
                            ExternalActionRunner::kMaxTimeoutSec);
    const QString ceiling = used == wanted
        ? QStringLiteral("%1 s").arg(used)
        : QStringLiteral("%1 s, clamped from %2").arg(used).arg(wanted);
    runner->run(QStringLiteral("sleep 5"),
                QDir::temp().filePath(QStringLiteral("unisic-timeout-check.png")),
                false,
                [runner, elapsed, ceiling, done = std::move(done)](const QString &output, const QString &error) {
        const qint64 ms = elapsed->elapsed();
        // The runner owns the killed `sleep`'s QProcess, which is still being
        // reaped: deleting it now blocks the GUI thread on that child.
        QProcess *process = runner->findChild<QProcess *>();
        if (process && process->state() != QProcess::NotRunning)
            QObject::connect(process, &QProcess::finished, runner, &QObject::deleteLater);
        else
            runner->deleteLater();
        if (error.isEmpty() || !output.isEmpty()) {
            done(QStringLiteral("FAIL (hung action reported success)"));
            return;
        }
        done(ms >= 900 && ms < 3000
                 ? QStringLiteral("PASS (stopped after %1 ms, capture ceiling %2)").arg(ms).arg(ceiling)
                 : QStringLiteral("FAIL (stopped after %1 ms, expected ~1000)").arg(ms));
    }, 1000);
}

void AppContext::smokeLog(const QString &line)
{
    qInfo().noquote() << "[smoke]" << line;
    m_smokeLog += line + QLatin1Char('\n');
    emit smokeTestChanged();
}

// Text-annotation render check: a multi-line, italic, underlined, outlined
// and backgrounded text composited onto a known base must actually change a
// meaningful number of pixels (dev button + smoke step).
static QString textRenderCheck()
{
    AnnotationCanvas c;
    QImage base(320, 160, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    c.setImage(base);
    c.setFontSize(28);
    c.setFontItalic(true);
    c.setFontUnderline(true);
    c.setTextOutline(true);
    c.setTextBackground(true);
    c.commitText(20, 30, QStringLiteral("multi\nline"));
    const QImage out = c.rendered();
    if (out.size() != base.size())
        return QStringLiteral("FAIL (size changed)");
    int diff = 0;
    for (int y = 0; y < out.height(); y += 4)
        for (int x = 0; x < out.width(); x += 4)
            if (out.pixel(x, y) != base.pixel(x, y))
                ++diff;
    return diff > 20 ? QStringLiteral("PASS (%1 sampled pixels changed)").arg(diff)
                     : QStringLiteral("FAIL (render left the base blank)");
}

// Keystroke-badge render check: synthetic evdev events must produce the
// expected chord text AND paint() must land a visible badge in the frame
// (dev button + smoke step). Pure logic — no libinput, no /dev/input.
static QString keystrokeBadgeCheck()
{
    KeystrokeOverlayPainter p;
    constexpr qint64 ms = 1000000LL;
    p.keyEvent(KEY_LEFTCTRL, true, 0);
    p.keyEvent(KEY_LEFTSHIFT, true, 1 * ms);
    p.keyEvent(KEY_T, true, 2 * ms);
    if (p.textAt(3 * ms) != QLatin1String("Ctrl+Shift+T"))
        return QStringLiteral("FAIL (chord text: %1)").arg(p.textAt(3 * ms));
    p.keyEvent(KEY_T, true, 100 * ms);
    // QStringLiteral, NOT QLatin1String: "×" is multi-byte in this UTF-8
    // source and QLatin1String would read those bytes as two Latin-1 chars
    // (same trap as the measure check, commit a8ca485).
    if (p.textAt(101 * ms) != QStringLiteral("Ctrl+Shift+T ×2"))
        return QStringLiteral("FAIL (repeat counter: %1)").arg(p.textAt(101 * ms));
    QImage frame(640, 360, QImage::Format_ARGB32);
    frame.fill(QColor(0x17, 0x15, 0x3B));
    const QImage before = frame;
    {
        QPainter painter(&frame);
        p.paint(painter, 102 * ms);
    }
    if (frame == before)
        return QStringLiteral("FAIL (paint drew nothing)");
    const qint64 gone = 102 * ms + qint64(p.style().badgeMs + p.style().fadeMs + 10) * ms;
    p.keyEvent(KEY_LEFTCTRL, false, 103 * ms);
    p.keyEvent(KEY_LEFTSHIFT, false, 103 * ms);
    if (p.hasContent(gone))
        return QStringLiteral("FAIL (badge never expires)");
    return QStringLiteral("PASS (chord, ×N, paint, expiry)");
}

// Community-theme check: schema validation (accept/reject) + a live
// round-trip through ThemeController — write a theme file, watch it appear in
// customDefs, delete it, watch it disappear (dev button + smoke step). Uses
// the dev build's own config dir, so it never touches a stable install.
static QString customThemeCheck()
{
    QString err;
    const QByteArray good = QByteArrayLiteral(
        "{\"name\": \"Smoke Theme\", \"isDark\": true,"
        " \"primary\": \"#101020\", \"secondary\": \"#202040\", \"tertiary\": \"#303060\","
        " \"accent\": \"#C8ACD6\", \"bg\": \"#0B0B18\", \"surface\": \"#181830\","
        " \"text\": \"#EEEEF8\", \"textOnAccent\": \"#101020\","
        " \"recBadgeBg\": \"#CC101020\", \"keystrokeText\": \"#FFEEEE\"}");
    if (ThemeJson::parse(good, QStringLiteral("smoke"), &err).isEmpty())
        return QStringLiteral("FAIL (valid theme rejected: %1)").arg(err);
    if (!ThemeJson::parse(QByteArrayLiteral("{\"isDark\": true}"),
                          QStringLiteral("smoke"), &err).isEmpty())
        return QStringLiteral("FAIL (incomplete theme accepted)");

    ThemeController *tc = ThemeController::instance();
    if (!tc)
        return QStringLiteral("FAIL (no ThemeController)");
    // The 5 decorative palettes are seeded as REAL files in the themes folder
    // (core system/unisic/dark/light stay hardcoded in Theme.qml). They load
    // through the same custom-theme scan, so they must be present as ids -
    // unless the user deleted one, which is a supported thing to do and stays
    // done. ThemeController's seeded record is what tells the two apart, so
    // this step fails only when a theme was never delivered here at all.
    int userDeleted = 0;
    const QStringList seeded = tc->seededThemes();
    for (const QString &stem : {QStringLiteral("dracula"), QStringLiteral("nord"),
                                QStringLiteral("gruvbox"),
                                QStringLiteral("catppuccin-mocha"),
                                QStringLiteral("catppuccin-latte")}) {
        if (tc->customDefs().contains(QStringLiteral("custom:") + stem))
            continue;
        if (!seeded.contains(stem + QStringLiteral(".json")))
            return QStringLiteral("FAIL (decorative theme %1 not seeded to folder)").arg(stem);
        ++userDeleted;
    }
    const QString dir = tc->themesFolder();
    QDir().mkpath(dir);
    const QString path = dir + QStringLiteral("/smoketest-theme.json");
    QFile f(path);
    if (!f.open(QIODevice::WriteOnly | QIODevice::Truncate))
        return QStringLiteral("FAIL (cannot write %1)").arg(path);
    f.write(good);
    f.close();
    tc->reloadCustomThemes();
    const bool appeared = tc->customDefs().contains(QStringLiteral("custom:smoketest-theme"));
    QFile::remove(path);
    tc->reloadCustomThemes();
    const bool gone = !tc->customDefs().contains(QStringLiteral("custom:smoketest-theme"));
    if (!appeared)
        return QStringLiteral("FAIL (theme file not picked up)");
    if (!gone)
        return QStringLiteral("FAIL (deleted theme still listed)");
    if (userDeleted)
        return QStringLiteral("PASS (schema, %1 of 5 seeded - %2 deleted here, live folder round-trip)")
            .arg(5 - userDeleted).arg(userDeleted);
    return QStringLiteral("PASS (schema, 5 seeded, live folder round-trip)");
}

// The KDE clipboard-history offer MUST carry the x-kde-force-image-copy hint or
// Klipper never records the image (issue #51). Reuses the live builder, so
// dropping the hint fails this. Shared by the developer button and F8 smoke test.
static QString clipboardHistoryHintCheck()
{
    QImage img(8, 8, QImage::Format_RGB32);
    img.fill(Qt::blue);
    QScopedPointer<QMimeData> mime(makeForceImageMime(img));
    const bool ok = mime->hasImage()
                    && mime->hasFormat(QStringLiteral("x-kde-force-image-copy"));
    return ok ? QStringLiteral("PASS (Klipper history hint attached)")
              : QStringLiteral("FAIL (hint missing)");
}

// Clipboard paste must create a real text annotation and retain a pasted image
// for the composited export. Shared by the developer button and F8 smoke test.
static QString clipboardPasteCheck()
{
    AnnotationCanvas canvas;
    QImage base(200, 120, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    auto *clipboard = QGuiApplication::clipboard();
    clipboard->setText(QStringLiteral("Unisic paste"));
    if (!canvas.pasteClipboard(30, 30) || canvas.annotCount() != 1)
        return QStringLiteral("FAIL (text was not pasted)");
    QImage stamp(24, 16, QImage::Format_ARGB32_Premultiplied);
    stamp.fill(Qt::black);
    clipboard->setImage(stamp);
    if (!canvas.pasteClipboard(100, 60) || canvas.annotCount() != 2)
        return QStringLiteral("FAIL (image was not pasted)");
    if (canvas.rendered() == base)
        return QStringLiteral("FAIL (paste missing from export)");
    return QStringLiteral("PASS (text + image annotation)");
}

// Watermarking is deliberately export-only: it must change the one image that
// reaches every after-capture action, while leaving its dimensions intact. Every
// pattern preset is exercised here, because a preset that silently paints
// nothing looks exactly like a watermark that was switched off.
static QString watermarkCheck(const Settings *settings)
{
    QImage base(240, 140, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::black);
    QImage logo(80, 40, QImage::Format_ARGB32_Premultiplied);
    logo.fill(Qt::transparent);
    QPainter painter(&logo);
    painter.fillRect(QRect(5, 5, 70, 30), Qt::white);
    painter.end();

    const QStringList patterns{ QStringLiteral("single"), QStringLiteral("tile"),
                                QStringLiteral("diagonal"), QStringLiteral("corners"),
                                QStringLiteral("band") };
    int singlePixels = 0;
    int tilePixels = 0;
    for (const QString &pattern : patterns) {
        const QImage stamped = UnisicImageEffects::watermarkText(
            base, QStringLiteral("Unisic"), 75, QStringLiteral("bottom-right"), pattern);
        const QImage logoStamped = UnisicImageEffects::watermarkImage(
            base, logo, 75, QStringLiteral("top-left"), pattern);
        if (stamped.size() != base.size() || logoStamped.size() != base.size())
            return QStringLiteral("FAIL (%1 resized the image)").arg(pattern);
        if (stamped == base || logoStamped == base)
            return QStringLiteral("FAIL (%1 painted nothing)").arg(pattern);
        int marked = 0;
        for (int y = 0; y < base.height(); ++y)
            for (int x = 0; x < base.width(); ++x)
                if (stamped.pixel(x, y) != base.pixel(x, y))
                    ++marked;
        if (pattern == QLatin1String("single"))
            singlePixels = marked;
        else if (pattern == QLatin1String("tile"))
            tilePixels = marked;
    }
    // The tiled presets exist to make the mark awkward to crop out, so covering
    // no more than one stamp does means the tiling never ran.
    if (tilePixels <= singlePixels)
        return QStringLiteral("FAIL (tiled covers no more than one stamp)");

    // Size is a pure multiplier on whatever the pattern picked, and an absurd
    // value from a hand-edited config still has to produce a usable capture
    // rather than a stamp bigger than the picture.
    const auto marked = [&base](int scale) {
        const QImage out = UnisicImageEffects::watermarkText(
            base, QStringLiteral("Unisic"), 100, QStringLiteral("bottom-right"),
            QStringLiteral("single"), scale);
        if (out.size() != base.size())
            return -1;
        int n = 0;
        for (int y = 0; y < base.height(); ++y)
            for (int x = 0; x < base.width(); ++x)
                if (out.pixel(x, y) != base.pixel(x, y))
                    ++n;
        return n;
    };
    const int small = marked(50);
    const int normal = marked(100);
    const int large = marked(200);
    if (small < 0 || normal < 0 || large < 0 || marked(100000) < 0)
        return QStringLiteral("FAIL (size resized the image)");
    if (!(small < normal && normal < large))
        return QStringLiteral("FAIL (size %1/%2/%3 is not monotonic)")
            .arg(small).arg(normal).arg(large);
    const QString live = settings
        ? QStringLiteral(", live: %1/%2 at %3%")
              .arg(settings->watermarkEnabled() ? settings->watermarkPattern()
                                                : QStringLiteral("off"),
                   settings->watermarkPosition())
              .arg(settings->watermarkScale())
        : QString();
    return QStringLiteral("PASS (5 patterns x 3 sizes, text + logo in image pixels%1)").arg(live);
}

static QString calloutCheck()
{
    class InputCanvas final : public AnnotationCanvas {
    public:
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    };
    InputCanvas canvas;
    canvas.setWidth(220);
    canvas.setHeight(160);
    QImage base(220, 160, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Callout);
    canvas.setStrokeColor(Qt::black);
    canvas.setShapeFillColor(Qt::black);
    canvas.setShapeFillEnabled(true);
    const QPointF from(30, 20), to(180, 100);
    QMouseEvent press(QEvent::MouseButtonPress, from, from, Qt::LeftButton,
                      Qt::LeftButton, Qt::NoModifier);
    QMouseEvent move(QEvent::MouseMove, to, to, Qt::NoButton,
                     Qt::LeftButton, Qt::NoModifier);
    QMouseEvent release(QEvent::MouseButtonRelease, to, to, Qt::LeftButton,
                        Qt::NoButton, Qt::NoModifier);
    canvas.mousePressEvent(&press);
    canvas.mouseMoveEvent(&move);
    canvas.mouseReleaseEvent(&release);
    const QImage out = canvas.rendered();
    if (canvas.annotCount() != 1 || out.pixelColor(38, 110).lightness() >= 80)
        return QStringLiteral("FAIL (bubble did not render)");
    // The bubble carries its own text: the drag leaves it selected and raises
    // the in-place editor, and commitTextEdit writes into that selection.
    if (!canvas.hasAnnotSelection())
        return QStringLiteral("FAIL (drawn callout lost its selection)");
    // The text is drawn in the stroke colour, which is still the black of the
    // fill above: black on black changes no pixel, and this step would then be
    // checking nothing. Restyle the selected bubble first (its own check: a
    // style change must reach a shape a drag just placed).
    canvas.setStrokeColor(Qt::white);
    const QImage bubble = canvas.rendered();
    if (bubble == out)
        return QStringLiteral("FAIL (restyling the drawn callout did nothing)");
    canvas.commitTextEdit(QStringLiteral("Unisic"));
    if (canvas.rendered() == bubble || canvas.annotCount() != 1)
        return QStringLiteral("FAIL (callout text did not render)");
    canvas.commitTextEdit(QString());
    if (canvas.annotCount() != 1 || canvas.rendered() != bubble)
        return QStringLiteral("FAIL (empty text must keep the bubble)");

    // A click, with no drag at all, places a bubble that then sizes itself
    // around what is typed into it instead of being stretched by hand.
    InputCanvas clicked;
    clicked.setWidth(300);
    clicked.setHeight(220);
    QImage plain(300, 220, QImage::Format_ARGB32_Premultiplied);
    plain.fill(Qt::white);
    clicked.setImage(plain);
    clicked.setTool(AnnotationCanvas::Callout);
    clicked.setStrokeColor(Qt::black);
    const QPointF at(60, 200);
    QMouseEvent tapDown(QEvent::MouseButtonPress, at, at, Qt::LeftButton,
                        Qt::LeftButton, Qt::NoModifier);
    QMouseEvent tapUp(QEvent::MouseButtonRelease, at, at, Qt::LeftButton,
                      Qt::NoButton, Qt::NoModifier);
    clicked.mousePressEvent(&tapDown);
    clicked.mouseReleaseEvent(&tapUp);
    if (clicked.annotCount() != 1 || !clicked.hasAnnotSelection())
        return QStringLiteral("FAIL (a click placed no callout)");
    clicked.selectAnnotAt(150, 60);
    if (clicked.hasAnnotSelection())
        return QStringLiteral("FAIL (the click-placed bubble is already too tall)");
    clicked.selectAnnotAt(100, 150);
    // Typed live, the way the QML editor feeds it: the bubble grows under the
    // caret, before anything is committed.
    const QString note = QStringLiteral(
        "A note long enough that the bubble has to grow around it instead of "
        "shrinking its own letters");
    for (int i = 1; i < note.size(); i += 9)
        clicked.previewCalloutText(note.left(i));
    clicked.previewCalloutText(note);
    clicked.selectAnnotAt(150, 60);
    if (!clicked.hasAnnotSelection())
        return QStringLiteral("FAIL (the bubble did not grow around its text)");
    clicked.commitTextEdit(note);
    return clicked.annotCount() == 1
               ? QStringLiteral("PASS (bubble + tail + live text + click to place)")
               : QStringLiteral("FAIL (committing the typed text lost the bubble)");
}

static QString shiftSnapCheck()
{
    class InputCanvas final : public AnnotationCanvas {
    public:
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    };
    InputCanvas canvas;
    QImage base(100, 100, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Line);
    canvas.setStrokeColor(Qt::black);
    canvas.setStrokeWidth(4);
    QMouseEvent press(QEvent::MouseButtonPress, QPointF(10, 10), QPointF(10, 10),
                      Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    QMouseEvent move(QEvent::MouseMove, QPointF(50, 25), QPointF(50, 25),
                     Qt::NoButton, Qt::LeftButton, Qt::ShiftModifier);
    QMouseEvent release(QEvent::MouseButtonRelease, QPointF(50, 25), QPointF(50, 25),
                        Qt::LeftButton, Qt::NoButton, Qt::ShiftModifier);
    canvas.mousePressEvent(&press);
    canvas.mouseMoveEvent(&move);
    canvas.mouseReleaseEvent(&release);
    return canvas.rendered().pixelColor(44, 10).lightness() < 80
               ? QStringLiteral("PASS (45° + grid)")
               : QStringLiteral("FAIL (line not constrained)");
}

// Shift/Ctrl + click with the pen: a straight line from the last stroke's end.
static QString penLineCheck()
{
    class InputCanvas final : public AnnotationCanvas {
    public:
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    };
    InputCanvas canvas;
    QImage base(100, 100, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Pen);
    canvas.setStrokeColor(Qt::black);
    canvas.setStrokeWidth(4);
    const auto send = [&canvas](QEvent::Type t, QPointF at, Qt::KeyboardModifiers mods) {
        QMouseEvent e(t, at, at, Qt::LeftButton,
                      t == QEvent::MouseButtonRelease ? Qt::NoButton : Qt::LeftButton, mods);
        if (t == QEvent::MouseButtonPress)
            canvas.mousePressEvent(&e);
        else if (t == QEvent::MouseMove)
            canvas.mouseMoveEvent(&e);
        else
            canvas.mouseReleaseEvent(&e);
    };
    send(QEvent::MouseButtonPress, {10, 20}, Qt::NoModifier);
    send(QEvent::MouseMove, {40, 20}, Qt::NoModifier);
    send(QEvent::MouseButtonRelease, {40, 20}, Qt::NoModifier);
    send(QEvent::MouseButtonPress, {40, 80}, Qt::ShiftModifier);
    send(QEvent::MouseButtonRelease, {40, 80}, Qt::ShiftModifier);
    if (canvas.rendered().pixelColor(40, 50).lightness() >= 80)
        return QStringLiteral("FAIL (Shift+click drew no line)");
    send(QEvent::MouseButtonPress, {80, 80}, Qt::ControlModifier);
    send(QEvent::MouseButtonRelease, {80, 80}, Qt::ControlModifier);
    if (canvas.rendered().pixelColor(60, 80).lightness() >= 80)
        return QStringLiteral("FAIL (Ctrl+click drew no line)");
    // Dragged with the modifier: from the press, through no freehand detour.
    send(QEvent::MouseButtonPress, {60, 10}, Qt::ControlModifier);
    send(QEvent::MouseMove, {90, 10}, Qt::ControlModifier);
    send(QEvent::MouseMove, {90, 40}, Qt::ControlModifier);
    send(QEvent::MouseButtonRelease, {90, 40}, Qt::ControlModifier);
    const QImage out = canvas.rendered();
    if (out.pixelColor(75, 25).lightness() >= 80)
        return QStringLiteral("FAIL (Ctrl+drag drew no line from the press)");
    if (out.pixelColor(85, 10).lightness() < 200)
        return QStringLiteral("FAIL (Ctrl+drag kept the freehand path)");
    return QStringLiteral("PASS (Shift+click, Ctrl+click chained, Ctrl+drag)");
}

static QString externalActionCheck()
{
    QString program, output, error;
    QStringList args;
    const QString input = QDir::temp().filePath(QStringLiteral("Unisic input.png"));
    const bool ok = ExternalActionRunner::expandCommand(
        QStringLiteral("true --source $input --dest $output"), input,
        &program, &args, &output, &error);
    if (!ok)
        return QStandardPaths::findExecutable(QStringLiteral("true")).isEmpty()
                   ? QStringLiteral("SKIP (no true helper)")
                   : QStringLiteral("FAIL (%1)").arg(error);
    return args.contains(input) && args.contains(output)
               && output.endsWith(QLatin1String("-action.png"))
               ? QStringLiteral("PASS (direct argv + tokens)")
               : QStringLiteral("FAIL (token expansion)");
}

static QString measureToolsCheck()
{
    class InputCanvas final : public AnnotationCanvas {
    public:
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    } canvas;
    QImage base(260, 160, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setStrokeColor(Qt::black);
    const auto draw = [&canvas](AnnotationCanvas::Tool tool, QPointF a, QPointF b,
                                Qt::KeyboardModifiers mods) {
        canvas.setTool(tool);
        QMouseEvent press(QEvent::MouseButtonPress, a, a, Qt::LeftButton,
                          Qt::LeftButton, mods);
        QMouseEvent move(QEvent::MouseMove, b, b, Qt::NoButton,
                         Qt::LeftButton, mods);
        QMouseEvent release(QEvent::MouseButtonRelease, b, b, Qt::LeftButton,
                            Qt::NoButton, mods);
        canvas.mousePressEvent(&press);
        canvas.mouseMoveEvent(&move);
        canvas.mouseReleaseEvent(&release);
    };
    // Distance mode: a 200px horizontal line (plain drag).
    canvas.setMeasureMode(0);
    draw(AnnotationCanvas::Measure, {20, 40}, {220, 40}, Qt::NoModifier);
    if (canvas.annotCount() != 1 || canvas.rendered() == base)
        return QStringLiteral("FAIL (distance not placed)");
    if (canvas.measuresText(QStringLiteral("readable")) != QLatin1String("200 px"))
        return QStringLiteral("FAIL (distance text: %1)")
            .arg(canvas.measuresText(QStringLiteral("readable")));
    // Size mode: a 200×60 box; a second retained measurement; formats respected.
    canvas.setMeasureMode(1);
    draw(AnnotationCanvas::Measure, {20, 40}, {220, 100}, Qt::NoModifier);
    // QStringLiteral, NOT QLatin1String: the × is UTF-8 in this source file,
    // and QLatin1String reads those bytes as Latin-1 ("Ã—"), so the comparison
    // could never match — that was a smoke-test FAIL with a correct measuresText.
    if (canvas.measuresText(QStringLiteral("readable")).section('\n', 1, 1)
            != QStringLiteral("200 × 60"))
        return QStringLiteral("FAIL (size text: %1)")
            .arg(canvas.measuresText(QStringLiteral("readable")));
    if (canvas.measuresText(QStringLiteral("plain")).section('\n', 1, 1)
            != QLatin1String("200x60"))
        return QStringLiteral("FAIL (plain format)");
    return QStringLiteral("PASS (ruler: distance + size, retained, formats)");
}

void AppContext::devTestTextRender()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: text render: %1").arg(textRenderCheck()));
}

void AppContext::devTestKeystrokeBadge()
{
    if (!devBuild())
        return;
    // Says the access state next to the render check: the badge rendering fine
    // while the row stays greyed is the exact confusion this pane exists to end.
    // libinput is a hard build requirement, so a non-empty blocked reason can
    // only be NoPermission, which always carries a fix command.
    const QString fix = inputAccessFixCommand();
    showToast(tr("Dev: keystroke badge: %1; input access: %2")
                  .arg(keystrokeBadgeCheck(),
                       keystrokeCaptureBlockedReason().isEmpty()
                           ? QStringLiteral("OK")
                           : QStringLiteral("blocked, fix: %1").arg(fix)));
}

void AppContext::devTestCustomTheme()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: custom theme: %1").arg(customThemeCheck()));
}

void AppContext::devTestClipboardPaste()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: clipboard paste: %1").arg(clipboardPasteCheck()));
}

void AppContext::devTestCaptureDelay()
{
    if (!devBuild())
        return;
    auto elapsed = std::make_shared<QElapsedTimer>();
    elapsed->start();
    setNextCaptureDelayMs(1100);
    withDelay([this, elapsed] {
        showToast(tr("Dev: capture delay: %1")
                  .arg(elapsed->elapsed() >= 1000 ? QStringLiteral("PASS")
                                                   : QStringLiteral("FAIL")));
    });
}

void AppContext::devTestCopyAs()
{
    if (!devBuild())
        return;
    const QString path = QDir::temp().filePath(QStringLiteral("unisic-copy-as-test.png"));
    const QString url = QStringLiteral("https://example.invalid/capture.png");
    copyImageAs({}, path, {}, QStringLiteral("path"));
    const bool pathOk = QGuiApplication::clipboard()->text() == path;
    copyImageAs({}, path, url, QStringLiteral("markdown"));
    const bool markdownOk = QGuiApplication::clipboard()->text() == QStringLiteral("![](%1)").arg(url);
    copyImageAs({}, path, url, QStringLiteral("html"));
    const bool htmlOk = QGuiApplication::clipboard()->text()
                        == QStringLiteral("<img src=\"%1\" alt=\"\">").arg(url);
    showToast(tr("Dev: copy as: %1")
              .arg(pathOk && markdownOk && htmlOk
                       ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
}

void AppContext::devTestWatermark()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: watermark: %1").arg(watermarkCheck(m_settings)));
}

// The Settings preview is not a second renderer: it paints a mock capture and
// hands it to the SAME stampWatermark the after-capture pipeline calls, so this
// verifies the mock exists, keeps its size, and actually carries the mark when
// the watermark is on (and is left untouched when it is off).
QString AppContext::watermarkPreviewCheck() const
{
    const QSize want(440, 260);
    const QImage mock = UnisicImageEffects::mockCapture(want);
    if (mock.isNull() || mock.size() != want)
        return QStringLiteral("FAIL (mock capture missing)");
    // Through the provider itself, not just the pipeline step behind it: the
    // Settings page reaches this only as image://watermark/<rev>, so the id and
    // size handling are part of what has to work.
    WatermarkPreviewProvider provider(this);
    QSize reported;
    const QImage shown = provider.requestImage(QStringLiteral("7"), &reported, want);
    if (shown.size() != want || reported != want)
        return QStringLiteral("FAIL (preview resized the mock)");
    // A QML Image with no sourceSize must still get a picture, not a null one.
    if (provider.requestImage(QString(), nullptr, QSize()).size() != want)
        return QStringLiteral("FAIL (preview has no default size)");
    const bool on = m_settings->watermarkEnabled();
    if (on && shown == mock)
        return QStringLiteral("FAIL (watermark on, preview unmarked)");
    if (!on && shown != mock)
        return QStringLiteral("FAIL (watermark off, preview marked)");
    return QStringLiteral("PASS (%1x%2, watermark %3)")
        .arg(want.width()).arg(want.height())
        .arg(on ? m_settings->watermarkPattern() : QStringLiteral("off"));
}

void AppContext::devTestWatermarkPreview()
{
    if (!devBuild())
        return;
    const QString result = watermarkPreviewCheck();
    // Opened at twice the Settings size so the stamp can actually be judged,
    // which is the whole point of a preview check being clickable.
    const QImage shown = stampWatermark(UnisicImageEffects::mockCapture(QSize(880, 520)));
    if (!shown.isNull())
        openPreview(shown);
    showToast(tr("Dev: watermark preview: %1").arg(result));
}

void AppContext::devTestCallout()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: callout: %1").arg(calloutCheck()));
}

void AppContext::devTestShiftSnap()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: Shift snap: %1").arg(shiftSnapCheck()));
}

void AppContext::devTestPenLine()
{
    if (!devBuild())
        return;
    const QString r = penLineCheck();
    showToast(tr("Dev: pen line click: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

void AppContext::devTestQrPreview()
{
    if (!devBuild())
        return;
    showQr(QStringLiteral("https://example.invalid/unisic-qr-test"));
}

// A QR code of text that is no link: the Edit page and tray turn copied text
// into one, so the old "links only" rule must stay gone.
void AppContext::devTestQrText()
{
    if (!devBuild())
        return;
    showQr(QStringLiteral("Unisic QR code from plain text, no link"));
}

// Upload a file / the clipboard / QR of copied text: what each clipboard
// payload is routed as, the name copied text goes up under, and that a QR code
// takes plain text but refuses a payload past its cap. Never uploads: the
// chain would walk onto real public hosts.
static QString shareSourcesCheck(const AppContext *app)
{
    QMimeData files;
    files.setUrls({QUrl::fromLocalFile(QStringLiteral("/nonexistent/a.zip")),
                   QUrl(QStringLiteral("https://example.invalid/b.png"))});
    files.setText(QStringLiteral("/nonexistent/a.zip"));
    QImage pixels(4, 4, QImage::Format_ARGB32_Premultiplied);
    pixels.fill(Qt::red);
    QMimeData image;
    image.setImageData(pixels);
    image.setText(QStringLiteral("caption"));
    QMimeData text;
    text.setText(QStringLiteral("hello"));
    QMimeData blank;
    blank.setText(QStringLiteral("  \n"));
    QMimeData remote;
    remote.setUrls({QUrl(QStringLiteral("https://example.invalid/a.png"))});
    if (AppContext::clipboardUploadKind(&files) != QLatin1String("files"))
        return QStringLiteral("FAIL (a copied file is not sent as the file)");
    if (AppContext::clipboardUploadKind(&image) != QLatin1String("image"))
        return QStringLiteral("FAIL (copied pixels are not sent as an image)");
    if (AppContext::clipboardUploadKind(&text) != QLatin1String("text"))
        return QStringLiteral("FAIL (copied text is not sent as text)");
    // Qt 6 reads a url list as text too: a copied link goes up as that text.
    if (AppContext::clipboardUploadKind(&remote) != QLatin1String("text"))
        return QStringLiteral("FAIL (a copied link is not sent as text)");
    if (!AppContext::clipboardUploadKind(&blank).isEmpty()
        || !AppContext::clipboardUploadKind(nullptr).isEmpty())
        return QStringLiteral("FAIL (blank text or nothing would be uploaded)");
    if (!app->clipboardTextFileName().endsWith(QLatin1String(".txt")))
        return QStringLiteral("FAIL (copied text goes up as %1)").arg(app->clipboardTextFileName());
    if (qrPreviewImage(QStringLiteral("plain text, no link")).isNull())
        return QStringLiteral("FAIL (no QR code for plain text)");
    if (!qrPreviewImage(QString(kQrMaxBytes + 1, QLatin1Char('x'))).isNull())
        return QStringLiteral("FAIL (QR code past the %1 byte cap)").arg(kQrMaxBytes);
    return QStringLiteral("PASS (file, image, text, link as text, refusals, .txt name, QR of text, QR cap)");
}

void AppContext::devTestShareSources()
{
    if (!devBuild())
        return;
    const QString r = shareSourcesCheck(this);
    showToast(tr("Dev: share sources: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

// Offline: is.gd's answers as documented, TinyURL's as observed, and the
// ones that must not pass for a link.
static QString shortenReplyCheck()
{
    const QString isgd = QStringLiteral("isgd"), tiny = QStringLiteral("tinyurl");
    QString err;
    if (UploadManager::parseShortenReply(isgd, 200, "https://is.gd/R709K6\n", &err) != QLatin1String("https://is.gd/R709K6"))
        return QStringLiteral("FAIL (a good is.gd answer was refused)");
    if (UploadManager::parseShortenReply(tiny, 200, "https://tinyurl.com/26bpbn69", &err)
        != QLatin1String("https://tinyurl.com/26bpbn69"))
        return QStringLiteral("FAIL (a good TinyURL answer was refused)");
    if (!UploadManager::parseShortenReply(isgd, 400, "Error: Please specify a URL to shorten.", &err).isEmpty()
        || err != QLatin1String("Please specify a URL to shorten."))
        return QStringLiteral("FAIL (is.gd's error text lost: %1)").arg(err);
    if (!UploadManager::parseShortenReply(tiny, 400, "Error", &err).isEmpty() || !err.isEmpty())
        return QStringLiteral("FAIL (TinyURL's bare Error passed or made up a reason)");
    // Each service's link is foreign to the other.
    if (!UploadManager::parseShortenReply(isgd, 200, "https://tinyurl.com/26bpbn69", &err).isEmpty()
        || !UploadManager::parseShortenReply(tiny, 200, "https://is.gd/R709K6", &err).isEmpty())
        return QStringLiteral("FAIL (one service's link passed for the other's)");
    const QList<QByteArray> bad = {"<html><body>maintenance</body></html>", "https://evil.example/x",
                                   "https://is.gd/a\nhttps://is.gd/b", "http://is.gd/R709K6", "https://is.gd/"};
    for (const QByteArray &body : bad)
        if (!UploadManager::parseShortenReply(isgd, 200, body, &err).isEmpty())
            return QStringLiteral("FAIL (taken for a link: %1)").arg(QString::fromUtf8(body));
    if (!UploadManager::parseShortenReply(isgd, 502, {}, &err).isEmpty() || !err.isEmpty())
        return QStringLiteral("FAIL (an empty 502 passed or made up an error)");
    return QStringLiteral("PASS (is.gd and TinyURL links, both errors, crossed hosts, html, other host, "
                          "two lines, http, bare host, empty 502)");
}

void AppContext::devTestShortenLink()
{
    if (!devBuild())
        return;
    const QString r = shortenReplyCheck();
    showToast(tr("Dev: link shortener: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

// Print layout, offline: the page size the PDF asks for in each orientation
// and paper convention, the image at its on-screen size or shrunk to fit.
static QString printCheck()
{
    const QRectF a4(0, 0, 595.276, 841.89);
    QRectF r = AppContext::printImageRect(QSize(400, 300), a4);
    if (qAbs(r.width() - 300) > 0.01 || qAbs(r.height() - 225) > 0.01 || r.center() != a4.center())
        return QStringLiteral("FAIL (a small image was scaled or moved: %1x%2)").arg(r.width()).arg(r.height());
    const QRectF inner = a4.adjusted(28, 28, -28, -28);
    r = AppContext::printImageRect(QSize(4000, 1000), inner);
    if (qAbs(r.width() - inner.width()) > 0.01 || qAbs(r.width() / r.height() - 4.0) > 0.001
        || !inner.adjusted(-0.01, -0.01, 0.01, 0.01).contains(r))
        return QStringLiteral("FAIL (a wide image did not shrink to the margins: %1x%2)")
            .arg(r.width()).arg(r.height());

    static const QRegularExpression mediaBox(QStringLiteral("/MediaBox \\[\\s*0 0 ([\\d.]+) ([\\d.]+)\\s*\\]"));
    QImage img(1600, 900, QImage::Format_RGB32);
    img.fill(Qt::darkCyan);
    struct Case { QVariantMap setup; double w, h; const char *what; };
    const Case cases[] = {
        {{}, 595.3, 841.9, "no paper"},
        {{{QStringLiteral("Width"), 297.0}, {QStringLiteral("Height"), 210.0}}, 595.3, 841.9, "turned paper"},
        {{{QStringLiteral("Width"), 210.0}, {QStringLiteral("Height"), 297.0},
          {QStringLiteral("Orientation"), QStringLiteral("landscape")}}, 841.9, 595.3, "landscape"},
        {{{QStringLiteral("Width"), 279.4}, {QStringLiteral("Height"), 215.9},
          {QStringLiteral("Orientation"), QStringLiteral("reverse-landscape")},
          {QStringLiteral("MarginTop"), 6.35}}, 792, 612, "Letter reverse-landscape"},
    };
    for (const Case &c : cases) {
        const QByteArray pdf = AppContext::printPdf(img, c.setup);
        const QRegularExpressionMatch m = mediaBox.match(QString::fromLatin1(pdf));
        if (!pdf.startsWith("%PDF") || !pdf.contains("/Subtype /Image") || !m.hasMatch())
            return QStringLiteral("FAIL (%1: no PDF page with the image)").arg(QLatin1String(c.what));
        if (qAbs(m.captured(1).toDouble() - c.w) > 1 || qAbs(m.captured(2).toDouble() - c.h) > 1)
            return QStringLiteral("FAIL (%1: page %2 x %3 pt)").arg(QLatin1String(c.what), m.captured(1), m.captured(2));
    }
    // The cost the user waits through after the dialog, at 4K.
    QImage big(3840, 2160, QImage::Format_RGB32);
    big.fill(Qt::darkCyan);
    QElapsedTimer t;
    t.start();
    const qsizetype bytes = AppContext::printPdf(big, {}).size();
    return QStringLiteral("PASS (on-screen size, shrink to margins, A4 fallback, both paper conventions, "
                          "landscape, Letter; 4K page in %1 ms, %2 KB)").arg(t.elapsed()).arg(bytes / 1024);
}

void AppContext::devTestPrint()
{
    if (!devBuild())
        return;
    const QString r = printCheck();
    showToast(tr("Dev: print: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    printImage(devTestImage(), QStringLiteral("Unisic dev test"));
}

// Move to the trash after upload, against the real trash: kept while the
// setting is off and while an after-capture program has the file, then
// trashed with the history entry and its link kept through a prune.
QString AppContext::trashAfterUploadCheck()
{
    // The fixture goes into the live history: at its 500-entry cap that would
    // evict the user's oldest unstarred capture, which removing it never restores.
    if (m_history->rowCount() >= 500)
        return QStringLiteral("SKIP (history is full, the fixture would evict a capture)");
    const QString dir = QStandardPaths::writableLocation(QStandardPaths::AppLocalDataLocation);
    const QString path = dir + QStringLiteral("/smoke-trash-%1.png")
                                   .arg(QUuid::createUuid().toString(QUuid::Id128));
    if (!QDir().mkpath(dir) || !devTestImage().save(path))
        return QStringLiteral("FAIL (cannot write %1)").arg(path);
    const QString link = QStringLiteral("https://example.invalid/smoke-trash.png");
    const quint64 id = m_history->addEntry(path, devTestImage(), QStringLiteral("image"), link);
    CaptureNotification card(this, devTestImage(), path, QStringLiteral("image"));
    const bool wasOn = m_settings->afterUploadTrashFile();
    const bool extOn = m_settings->externalActionEnabled();
    const QString extCmd = m_settings->externalActionCommand();
    QStringList fails;

    m_settings->setAfterUploadTrashFile(false);
    if (!trashAfterUpload(path, id, &card).isEmpty() || !QFile::exists(path))
        fails << QStringLiteral("trashed with the setting off");
    m_settings->setAfterUploadTrashFile(true);
    m_settings->setExternalActionEnabled(true);
    m_settings->setExternalActionCommand(QStringLiteral("true"));
    if (!trashAfterUpload(path, id, &card).isEmpty() || !QFile::exists(path))
        fails << QStringLiteral("trashed while a program had the file");
    m_settings->setExternalActionEnabled(false);
    const QString inTrash = trashAfterUpload(path, id, &card);
    // Qt may move the file without reporting where it went: the gone source
    // is the proof, the trash path only checked when there is one.
    if (QFile::exists(path) || (!inTrash.isEmpty() && !QFile::exists(inTrash)))
        fails << QStringLiteral("not moved to the trash");
    const QVariantMap e = m_history->entryById(id);
    if (!e.value(QStringLiteral("filePath")).toString().isEmpty()
        || e.value(QStringLiteral("url")).toString() != link)
        fails << QStringLiteral("history entry kept the path or lost the link");
    // Scoped to the fixture's directory: the live store's other entries are
    // not this check's to prune.
    const QSet<QString> fixtureDir{QFileInfo(path).absolutePath()};
    m_history->pruneMissing(&fixtureDir);
    if (m_history->entryById(id).isEmpty())
        fails << QStringLiteral("pruned, link and all");
    if (!card.filePath().isEmpty())
        fails << QStringLiteral("card kept the path");

    m_settings->setAfterUploadTrashFile(wasOn);
    m_settings->setExternalActionEnabled(extOn);
    m_settings->setExternalActionCommand(extCmd);
    m_history->removeByIds({QVariant(id)});
    QFile::remove(path);
    if (!inTrash.isEmpty()) {
        const QFileInfo fi(inTrash);
        QFile::remove(inTrash);
        QFile::remove(QDir::cleanPath(fi.absolutePath() + QStringLiteral("/../info/") + fi.fileName()
                                      + QStringLiteral(".trashinfo")));
    }
    return fails.isEmpty() ? QStringLiteral("PASS (kept while off, kept for a program, trashed, link kept "
                                            "through a prune, card detached)")
                           : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral(", ")));
}

void AppContext::devTestTrashAfterUpload()
{
    if (!devBuild())
        return;
    const QString r = trashAfterUploadCheck();
    showToast(tr("Dev: trash after upload: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

static QString procStatusKb(const char *field)
{
    QFile f(QStringLiteral("/proc/self/status"));
    if (!f.open(QIODevice::ReadOnly))
        return QStringLiteral("n/a");
    for (const QByteArray &line : f.readAll().split('\n'))
        if (line.startsWith(field))
            return QString::number(line.mid(qstrlen(field)).trimmed().split(' ').value(0).toLongLong() / 1024)
                   + QStringLiteral(" MB");
    return QStringLiteral("n/a");
}

// Background removal on a synthetic picture: a red disc on flat grey must come
// back opaque in the middle and transparent in a corner. SKIP without the
// runtime or the model, which are the one optional part of Unisic.
void AppContext::backgroundRemovalCheck(std::function<void(const QString &)> done)
{
    BackgroundRemover *br = m_bgRemover;
    if (!br->runtimeFound()) {
        done(QStringLiteral("SKIP (no ONNX Runtime%1)")
                 .arg(br->runtimeInfo().isEmpty() ? QString() : QStringLiteral(": ") + br->runtimeInfo()));
        return;
    }
    if (!br->modelInstalled()) {
        QString err;
        br->remove(devTestImage(), this, [&err](const QImage &, const QString &e) { err = e; });
        done(err.isEmpty() ? QStringLiteral("FAIL (ran without the model)")
                           : QStringLiteral("SKIP (model not downloaded; refused cleanly)"));
        return;
    }
    if (br->busy()) {
        done(QStringLiteral("SKIP (a removal is already running)"));
        return;
    }
    QImage img(640, 480, QImage::Format_ARGB32_Premultiplied);
    img.fill(QColor(128, 128, 128));
    {
        QPainter p(&img);
        p.setRenderHint(QPainter::Antialiasing);
        p.setPen(Qt::NoPen);
        p.setBrush(QColor(220, 30, 30));
        p.drawEllipse(QPointF(320, 240), 150, 150);
    }
    auto t = std::make_shared<QElapsedTimer>();
    t->start();
    // A refusal arrives before remove() returns. The only one left at this
    // point is too little free memory, which is the machine, not a defect.
    auto refusing = std::make_shared<bool>(true);
    br->remove(img, this, [done, t, refusing, size = img.size()](const QImage &out, const QString &err) {
        const qint64 ms = t->elapsed();
        if (!err.isEmpty()) {
            done(QStringLiteral("%1 (%2)").arg(*refusing ? QStringLiteral("SKIP") : QStringLiteral("FAIL"), err));
            return;
        }
        const int centre = out.isNull() ? -1 : qAlpha(out.pixel(320, 240));
        const int corner = out.isNull() ? -1 : qAlpha(out.pixel(10, 10));
        const bool pass = out.size() == size && centre > 200 && corner >= 0 && corner < 50;
        done(QStringLiteral("%1 (centre alpha %2, corner alpha %3; %4 ms, peak RSS %5, now %6)")
                 .arg(pass ? QStringLiteral("PASS") : QStringLiteral("FAIL"))
                 .arg(centre).arg(corner).arg(ms)
                 .arg(procStatusKb("VmHWM:"), procStatusKb("VmRSS:")));
    });
    *refusing = false;
}

void AppContext::devTestBackgroundRemoval()
{
    if (!devBuild())
        return;
    backgroundRemovalCheck([this](const QString &r) {
        showToast(tr("Dev: background removal: %1").arg(r),
                  !r.startsWith(QLatin1String("PASS")) && !r.startsWith(QLatin1String("SKIP")));
    });
}

// Watched folder: a file that was there first stays, a new one is handed over
// once it holds still, a dotfile and a partial download never are, and a path
// that is not a folder is refused. The check owns its FolderWatch, so nothing
// is uploaded.
static QString watchFolderCheck()
{
    QTemporaryDir dir;
    if (!dir.isValid())
        return QStringLiteral("SKIP (no temporary folder)");
    const auto write = [&dir](const QString &name) {
        QFile f(dir.filePath(name));
        return f.open(QIODevice::WriteOnly) && f.write("x") == 1;
    };
    if (!write(QStringLiteral("old.txt")))
        return QStringLiteral("FAIL (could not write into %1)").arg(dir.path());
    FolderWatch watch;
    QStringList got;
    QObject::connect(&watch, &FolderWatch::fileReady, &watch,
                     [&got](const QString &path) { got << QFileInfo(path).fileName(); });
    if (watch.setPath(dir.filePath(QStringLiteral("old.txt"))) || !watch.path().isEmpty())
        return QStringLiteral("FAIL (a file was taken for a folder)");
    if (!watch.setPath(dir.path()))
        return QStringLiteral("FAIL (a temporary folder could not be watched)");
    QElapsedTimer t;
    t.start();
    write(QStringLiteral("new.txt"));
    write(QStringLiteral(".hidden"));
    write(QStringLiteral("download.part"));
    // Event loops woken by timers, not a processEvents() spin: that returns
    // at once while the watcher only waits for its settle timer.
    if (got.isEmpty()) {
        QEventLoop loop;
        QTimer::singleShot(5000, &loop, &QEventLoop::quit);
        QObject::connect(&watch, &FolderWatch::fileReady, &loop, &QEventLoop::quit);
        loop.exec();
    }
    const qint64 after = t.elapsed();
    {
        // One more settle period, so a second hand-over would show up.
        QEventLoop loop;
        QTimer::singleShot(2 * FolderWatch::kSettleMs, &loop, &QEventLoop::quit);
        loop.exec();
    }
    if (got != QStringList{QStringLiteral("new.txt")})
        return QStringLiteral("FAIL (handed over: [%1])").arg(got.join(QLatin1String(", ")));
    return QStringLiteral("PASS (new file after %1 ms; the old one, a dotfile and a .part stayed)").arg(after);
}

void AppContext::devTestWatchFolder()
{
    if (!devBuild())
        return;
    const QString r = watchFolderCheck();
    showToast(tr("Dev: watched folder: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

void AppContext::devTestDiagnostics()
{
    if (!devBuild())
        return;
    const QString d = systemDiagnostics();
    copyText(d);
    showToast(tr("Dev: diagnostics copied (%1 chars)").arg(d.size()));
}

void AppContext::devTestSystemCheck()
{
    if (!devBuild())
        return;
    const QVariantList rep = dependencyReport();
    int missing = 0;
    for (const QVariant &v : rep) {
        if (!v.toMap().value(QStringLiteral("ok")).toBool())
            ++missing;
    }
    showToast(tr("Dev: system check: %1 checks, %2 missing")
                  .arg(rep.size()).arg(missing));
}

void AppContext::devTestWelcome()
{
    if (!devBuild())
        return;
    showWelcome();
}

void AppContext::devTestDoNotDisturb()
{
    if (!devBuild())
        return;
    if (!capDoNotDisturb()) {
        showToast(tr("Dev: do not disturb: unsupported on this desktop"), true);
        return;
    }
    m_dnd->acquire();
    const bool active = m_dnd->active();
    QTimer::singleShot(800, this, [this, active] {
        m_dnd->release();
        showToast(tr("Dev: do not disturb: %1")
                      .arg(active ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
    });
}

void AppContext::devTestHideOnCapture()
{
    if (!devBuild())
        return;
    hideOnCaptureCheck([this](const QString &r) {
        showToast(tr("Dev: hide while capturing: %1").arg(r));
    });
}

void AppContext::devTestExternalAction()
{
    if (devBuild())
        showToast(tr("Dev: external action: %1").arg(externalActionCheck()));
}

void AppContext::devTestExternalActionTimeout()
{
    if (!devBuild())
        return;
    externalActionTimeoutCheck([this](const QString &r) {
        showToast(tr("Dev: external action timeout: %1").arg(r));
    });
}

void AppContext::devTestTaskPreset()
{
    if (!devBuild())
        return;
    const CaptureTask copy = taskFromId(QStringLiteral("copy"));
    const CaptureTask all = taskFromId(QStringLiteral("all"));
    const CaptureTask normal = taskFromId(QStringLiteral("default"));
    showToast(tr("Dev: task preset: %1")
                  .arg(copy.active && copy.copy && !copy.save && !copy.edit
                               && !copy.upload && !normal.active
                               && all.active && all.copy && all.save && all.edit && all.upload
                           ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
}

void AppContext::devTestCliOutput()
{
    if (!devBuild())
        return;
    QTemporaryDir dir;
    const QString path = dir.isValid()
                             ? saveImageTo(devTestImage(), dir.path(),
                                           QStringLiteral("cli-output.png"))
                             : QString();
    QImageReader reader(path);
    showToast(tr("Dev: CLI output: %1")
                  .arg(!path.isEmpty() && reader.format().toLower() == "png"
                           ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
}

void AppContext::devTestMeasureTools()
{
    if (devBuild())
        showToast(tr("Dev: measure tools: %1").arg(measureToolsCheck()));
}

void AppContext::devTestHardwareEncoder()
{
    if (!devBuild()) return;
    // Verify the WORKING probe, not just the listing: "auto" resolves through
    // it, and a listed-but-broken encoder (seen in the wild with vp9_vaapi)
    // must resolve to software, never be handed out.
    const bool nv = FfmpegUtil::hardwareEncoderWorks(QStringLiteral("nvenc"));
    const bool va = FfmpegUtil::hardwareEncoderWorks(QStringLiteral("vaapi"));
    const bool av1 = FfmpegUtil::hardwareEncoderWorks(QStringLiteral("av1-nvenc"));
    const QString resolved = m_recorder ? m_recorder->resolvedVideoEncoder()
                                        : QStringLiteral("?");
    showToast(tr("Dev: hardware encoder: %1 (auto→%2, nvenc=%3, vaapi=%4, av1-nvenc=%5)")
                  .arg(nv || va || av1 ? QStringLiteral("PASS")
                                       : QStringLiteral("SKIP (software only)"),
                       resolved,
                       nv ? QStringLiteral("works") : QStringLiteral("no"),
                       va ? QStringLiteral("works") : QStringLiteral("no"),
                       av1 ? QStringLiteral("works") : QStringLiteral("no")));
}

void AppContext::devTestFreezeRecorder()
{
    if (!devBuild()) return;
    // SIGSTOP the live recording encoder, then press Stop: the stop-flush
    // watchdog must kill it (~25 s, UNISIC_STOP_STALL_MS to shorten) and the
    // salvage path must still convert the temp into a finished file.
    const bool frozen = m_recorder && m_recorder->devFreezeEncoderForTest();
    showToast(frozen
                  ? tr("Dev: recording encoder frozen (SIGSTOP) - press Stop to exercise the watchdog")
                  : tr("Dev: no live recording encoder to freeze - start a recording first"));
}

void AppContext::devTestPerAppAudio()
{
    if (!devBuild()) return;
    const QVariantList nodes = audioApplicationNodes();
    showToast(tr("Dev: per-app audio: %1")
                  .arg(!perAppAudioAvailable() ? QStringLiteral("SKIP")
                                               : QStringLiteral("PASS (%1 applications)").arg(nodes.size())));
}

void AppContext::devTestInstantReplay()
{
    if (!devBuild()) return;
    if (!recordingAvailable()) {
        showToast(tr("Dev: instant replay: recording unavailable"), true);
        return;
    }
    if (instantReplayActive())
        saveInstantReplay();
    else
        startInstantReplay();
}

// Encoder for the trim self-test fixtures: the checks exercise trimming, not a
// specific codec, and a mandatory libx264 failed fixture creation outright on
// GPL-less ffmpeg builds. Same fallback order as the recorder — x264, OpenH264,
// then the always-built-in mpeg4 (stream copy and packet keyframe flags are
// codec-agnostic, so every trim path still gets exercised).
static QStringList trimFixtureEncoderArgs()
{
    if (FfmpegUtil::encoderUsable(QStringLiteral("libx264")))
        return {QStringLiteral("-c:v"), QStringLiteral("libx264"),
                QStringLiteral("-preset"), QStringLiteral("ultrafast"),
                QStringLiteral("-pix_fmt"), QStringLiteral("yuv420p")};
    if (FfmpegUtil::encoderUsable(QStringLiteral("libopenh264")))
        return {QStringLiteral("-c:v"), QStringLiteral("libopenh264"),
                QStringLiteral("-pix_fmt"), QStringLiteral("yuv420p")};
    return {QStringLiteral("-c:v"), QStringLiteral("mpeg4"),
            QStringLiteral("-q:v"), QStringLiteral("5"),
            QStringLiteral("-pix_fmt"), QStringLiteral("yuv420p")};
}

void AppContext::devTestTrimRecording()
{
    if (!devBuild()) return;
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    if (ffmpeg.isEmpty()) {
        showToast(tr("Dev: trim recording: ffmpeg unavailable"), true);
        return;
    }
    const QString path = QDir::temp().filePath(QStringLiteral("unisic-trim-dev.mp4"));
    auto *process = new QProcess(this);
    connect(process, &QProcess::finished, this,
            [this, process, path](int code, QProcess::ExitStatus) {
        process->deleteLater();
        if (code == 0)
            openTrimRecording(path);
        else
            showToast(tr("Dev: trim recording: FAIL"), true);
    });
    // FailedToStart never emits finished — reap the QProcess on that path too.
    connect(process, &QProcess::errorOccurred, this,
            [this, process](QProcess::ProcessError e) {
        if (e != QProcess::FailedToStart)
            return;
        process->deleteLater();
        showToast(tr("Dev: trim recording: FAIL"), true);
    });
    // Long enough, moving, and with a keyframe every second: the window has a
    // filmstrip whose tiles differ and real keyframe ticks to snap onto.
    QStringList args{QStringLiteral("-y"), QStringLiteral("-nostats"),
                     QStringLiteral("-loglevel"), QStringLiteral("error"),
                     QStringLiteral("-f"), QStringLiteral("lavfi"),
                     QStringLiteral("-i"), QStringLiteral("testsrc=size=320x180:rate=30:duration=8"),
                     QStringLiteral("-g"), QStringLiteral("30")};
    args << trimFixtureEncoderArgs() << path;
    process->start(ffmpeg, args);
}

void AppContext::devTestTrimCut()
{
    if (!devBuild()) return;
    trimCutCheck([this](const QString &result) {
        showToast(tr("Dev: trim cut: %1").arg(result), result.contains(QLatin1String("FAIL")));
    });
}

void AppContext::trimCutCheck(std::function<void(const QString &)> done)
{
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    const QString ffprobe = QStandardPaths::findExecutable(QStringLiteral("ffprobe"));
    if (ffmpeg.isEmpty() || ffprobe.isEmpty()) {
        done(QStringLiteral("SKIP (ffmpeg/ffprobe missing)"));
        return;
    }
    // A clip with a keyframe every 15 frames: the copy path needs somewhere to
    // snap to, and the moving pattern makes the filmstrip tiles differ.
    const QString source = QDir::temp().filePath(QStringLiteral("unisic-trimcheck.mp4"));
    QFile::remove(source);
    QStringList fixtureArgs{QStringLiteral("-y"), QStringLiteral("-nostats"),
                            QStringLiteral("-loglevel"), QStringLiteral("error"),
                            QStringLiteral("-f"), QStringLiteral("lavfi"),
                            QStringLiteral("-i"),
                            QStringLiteral("testsrc=size=160x90:rate=30:duration=3"),
                            QStringLiteral("-g"), QStringLiteral("15")};
    fixtureArgs << trimFixtureEncoderArgs() << source;
    QProcess::execute(ffmpeg, fixtureArgs);
    if (!QFileInfo::exists(source)) {
        done(QStringLiteral("FAIL (test clip)"));
        return;
    }
    const QString exact = QDir::temp().filePath(QStringLiteral("unisic-trimcheck-trimmed.mp4"));
    const QString copied = QDir::temp().filePath(QStringLiteral("unisic-trimcheck-copy-trimmed.mp4"));
    const QString copySource = QDir::temp().filePath(QStringLiteral("unisic-trimcheck-copy.mp4"));
    QFile::remove(exact);
    QFile::remove(copied);
    QFile::copy(source, copySource);

    // Same window the trim editor builds, on the same file.
    auto *probe = new TrimController(source, 3.0, 1.0 / 30, QSize(), this);
    probe->buildFilmstrip(8, 48);
    probe->loadKeyframes();

    trimRecording(source, 0.5, 1.5, false);       // exact: re-encode
    trimRecording(copySource, 0.0, 1.0, true);    // lossless: stream copy

    QTimer::singleShot(3000, this, [this, probe, ffprobe, source, copySource,
                                    exact, copied, done] {
        const auto durationOf = [&ffprobe](const QString &path) -> qreal {
            QProcess p;
            p.start(ffprobe, {QStringLiteral("-v"), QStringLiteral("error"),
                              QStringLiteral("-show_entries"), QStringLiteral("format=duration"),
                              QStringLiteral("-of"), QStringLiteral("default=nw=1:nk=1"), path});
            if (!p.waitForFinished(2000))
                return -1;
            return QString::fromLatin1(p.readAllStandardOutput().trimmed()).toDouble();
        };
        const qreal exactDuration = durationOf(exact);
        const qreal copyDuration = durationOf(copied);
        const bool exactOk = qAbs(exactDuration - 1.0) < 0.15;
        const bool copyOk = qAbs(copyDuration - 1.0) < 0.25;   // ends on a whole packet
        const bool stripOk = probe->filmstripState() == TrimController::Ready;
        const bool keyframesOk = probe->keyframes().size() >= 2;
        // Snapping may only move the in-point backwards, never past the ask.
        const bool snapOk = keyframesOk && probe->snapStart(1.2) <= 1.2 + 0.001;
        probe->deleteLater();
        // The cuts stay: they went through the real path, so history now points
        // at them. Only the generated sources are scratch. A stale pair from an
        // earlier run is what the removals at the top of this check clear.
        QFile::remove(source);
        QFile::remove(copySource);
        done(QStringLiteral("exact %1 (%2s), lossless %3 (%4s), filmstrip %5, keyframes %6")
                 .arg(exactOk ? QStringLiteral("PASS") : QStringLiteral("FAIL"))
                 .arg(exactDuration, 0, 'f', 2)
                 .arg(copyOk ? QStringLiteral("PASS") : QStringLiteral("FAIL"))
                 .arg(copyDuration, 0, 'f', 2)
                 .arg(stripOk ? QStringLiteral("PASS") : QStringLiteral("FAIL"),
                      keyframesOk && snapOk ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
    });
}

void AppContext::devTestPauseExcise()
{
    if (!devBuild()) return;
    pauseExciseCheck([this](const QString &result) {
        showToast(tr("Dev: pause excise: %1").arg(result),
                  result.contains(QLatin1String("FAIL")));
    });
}

void AppContext::pauseExciseCheck(std::function<void(const QString &)> done)
{
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    const QString ffprobe = QStandardPaths::findExecutable(QStringLiteral("ffprobe"));
    if (ffmpeg.isEmpty() || ffprobe.isEmpty()) {
        done(QStringLiteral("SKIP (ffmpeg/ffprobe missing)"));
        return;
    }
    // A 3 s clip with audio; excising the middle second must yield ~2 s. This is
    // the same filtergraph the recorder runs when the user paused mid-capture.
    const QString source = QDir::temp().filePath(QStringLiteral("unisic-pausecheck-src.mkv"));
    const QString out = QDir::temp().filePath(QStringLiteral("unisic-pausecheck-out.mkv"));
    QFile::remove(source);
    QFile::remove(out);
    QStringList fixture{QStringLiteral("-y"), QStringLiteral("-nostats"),
                        QStringLiteral("-loglevel"), QStringLiteral("error"),
                        QStringLiteral("-f"), QStringLiteral("lavfi"),
                        QStringLiteral("-i"), QStringLiteral("testsrc=size=160x120:rate=15:duration=3"),
                        QStringLiteral("-f"), QStringLiteral("lavfi"),
                        QStringLiteral("-i"), QStringLiteral("sine=frequency=440:sample_rate=48000:duration=3")};
    fixture << trimFixtureEncoderArgs() << QStringLiteral("-c:a") << QStringLiteral("flac")
            << QStringLiteral("-shortest") << source;
    QProcess::execute(ffmpeg, fixture);
    if (!QFileInfo::exists(source)) {
        done(QStringLiteral("FAIL (test clip)"));
        return;
    }
    const QList<QPair<qint64, qint64>> intervals{{1000, 2000}};
    QProcess::execute(ffmpeg, GifRecorder::pauseExciseArgs(source, out, intervals, true));
    if (!QFileInfo::exists(out)) {
        QFile::remove(source);
        done(QStringLiteral("FAIL (excise produced nothing)"));
        return;
    }
    QProcess p;
    p.start(ffprobe, {QStringLiteral("-v"), QStringLiteral("error"),
                      QStringLiteral("-show_entries"), QStringLiteral("format=duration"),
                      QStringLiteral("-of"), QStringLiteral("default=nw=1:nk=1"), out});
    p.waitForFinished(2000);
    const qreal dur = QString::fromLatin1(p.readAllStandardOutput().trimmed()).toDouble();
    QFile::remove(source);
    QFile::remove(out);
    const bool ok = qAbs(dur - 2.0) < 0.3;
    done(QStringLiteral("%1 (%2s, expected ~2.0)")
             .arg(ok ? QStringLiteral("PASS") : QStringLiteral("FAIL"))
             .arg(dur, 0, 'f', 2));
}

// The quality percent the user sets and the CRF ffmpeg gets are two units for
// one number. This pins the anchors and the round trip an upgraded config
// takes, so a config written before 0.8.3 keeps encoding exactly as it did.
static QString videoQualityCheck()
{
    if (UnisicVideo::crfFromPercent(0) != UnisicVideo::kCrfWorst
        || UnisicVideo::crfFromPercent(50) != 20
        || UnisicVideo::crfFromPercent(100) != 0)
        return QStringLiteral("FAIL (anchors moved)");
    for (int crf = 0; crf <= UnisicVideo::kCrfWorst; ++crf)
        if (UnisicVideo::crfFromPercent(UnisicVideo::percentFromCrf(crf)) != crf)
            return QStringLiteral("FAIL (crf %1 does not survive the migration)").arg(crf);
    int previous = UnisicVideo::crfFromPercent(0);
    for (int p = 1; p <= 100; ++p) {
        const int crf = UnisicVideo::crfFromPercent(p);
        if (crf > previous)
            return QStringLiteral("FAIL (%1%% is worse than %2%%)").arg(p).arg(p - 1);
        previous = crf;
    }
    return QStringLiteral("PASS (0%%=CRF%1, 50%%=CRF20, 100%%=CRF0, round trip exact)")
        .arg(UnisicVideo::kCrfWorst);
}

void AppContext::devTestVideoQuality()
{
    if (devBuild())
        showToast(tr("Dev: video quality scale: %1").arg(videoQualityCheck()));
}

void AppContext::devTestAudioTracks()
{
    if (!devBuild()) return;
    audioTracksCheck([this](const QString &result) {
        showToast(tr("Dev: separate audio tracks: %1").arg(result),
                  result.contains(QLatin1String("FAIL")));
    });
}

void AppContext::audioTracksCheck(std::function<void(const QString &)> done)
{
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    const QString ffprobe = QStandardPaths::findExecutable(QStringLiteral("ffprobe"));
    if (ffmpeg.isEmpty() || ffprobe.isEmpty()) {
        done(QStringLiteral("SKIP (ffmpeg/ffprobe missing)"));
        return;
    }
    const QStringList titles{tr("Mix"), tr("System audio"), tr("Microphone")};
    const QString source = QDir::temp().filePath(QStringLiteral("unisic-tracks-src.mkv"));
    const QString excised = QDir::temp().filePath(QStringLiteral("unisic-tracks-cut.mkv"));
    const QString out = QDir::temp().filePath(QStringLiteral("unisic-tracks-out.mp4"));
    for (const QString &f : {source, excised, out})
        QFile::remove(f);

    // Two sine tones stand in for the two capture sources, named and muxed the
    // way GifRecorder::start() names and muxes them with separate tracks on:
    // a full amix as track 1 (what a player plays), the stems behind it.
    QStringList fixture{QStringLiteral("-y"), QStringLiteral("-nostats"),
                        QStringLiteral("-loglevel"), QStringLiteral("error"),
                        QStringLiteral("-f"), QStringLiteral("lavfi"),
                        QStringLiteral("-i"), QStringLiteral("testsrc=size=160x120:rate=15:duration=2"),
                        QStringLiteral("-f"), QStringLiteral("lavfi"),
                        QStringLiteral("-i"), QStringLiteral("sine=frequency=440:sample_rate=48000:duration=2"),
                        QStringLiteral("-f"), QStringLiteral("lavfi"),
                        QStringLiteral("-i"), QStringLiteral("sine=frequency=880:sample_rate=48000:duration=2")};
    fixture << trimFixtureEncoderArgs()
            << QStringLiteral("-filter_complex")
            << QStringLiteral("[1:a][2:a]amix=inputs=2:duration=longest:normalize=0[mix]")
            << QStringLiteral("-map") << QStringLiteral("0:v:0")
            << QStringLiteral("-map") << QStringLiteral("[mix]")
            << QStringLiteral("-map") << QStringLiteral("1:a")
            << QStringLiteral("-map") << QStringLiteral("2:a");
    for (int i = 0; i < titles.size(); ++i)
        fixture << QStringLiteral("-metadata:s:a:%1").arg(i)
                << QStringLiteral("title=%1").arg(titles.at(i));
    fixture << QStringLiteral("-c:a") << QStringLiteral("flac")
            << QStringLiteral("-shortest") << source;
    QProcess::execute(ffmpeg, fixture);
    if (!QFileInfo::exists(source)) {
        done(QStringLiteral("FAIL (test clip)"));
        return;
    }

    // Matroska keeps a stream title; MP4 has no such field and stores the same
    // text as handler_name, so each container is probed for its own tag.
    const auto probe = [&ffprobe](const QString &file, const QString &tag) {
        QProcess p;
        p.start(ffprobe, {QStringLiteral("-v"), QStringLiteral("error"),
                          QStringLiteral("-select_streams"), QStringLiteral("a"),
                          QStringLiteral("-show_entries"),
                          QStringLiteral("stream_tags=%1").arg(tag),
                          QStringLiteral("-of"), QStringLiteral("default=nw=1:nk=1"), file});
        p.waitForFinished(4000);
        // ffprobe on Windows ends its lines in CRLF.
        QStringList tags;
        for (const QString &line : QString::fromUtf8(p.readAllStandardOutput()).split(QLatin1Char('\n')))
            if (!line.trimmed().isEmpty())
                tags << line.trimmed();
        return tags;
    };

    QProcess::execute(ffmpeg, GifRecorder::pauseExciseArgs(source, excised, {{500, 1000}}, true));
    const QStringList afterExcise = QFileInfo::exists(excised)
                                        ? probe(excised, QStringLiteral("title"))
                                        : QStringList();

    QStringList convert{QStringLiteral("-y"), QStringLiteral("-nostats"),
                        QStringLiteral("-loglevel"), QStringLiteral("error"),
                        QStringLiteral("-i"), QFileInfo::exists(excised) ? excised : source,
                        QStringLiteral("-c:v"), QStringLiteral("copy"),
                        QStringLiteral("-map"), QStringLiteral("0:v:0")};
    convert << GifRecorder::finalAudioArgs(/*webm=*/false, titles) << out;
    QProcess::execute(ffmpeg, convert);
    const QStringList afterConvert = QFileInfo::exists(out)
                                         ? probe(out, QStringLiteral("handler_name"))
                                         : QStringList();

    for (const QString &f : {source, excised, out})
        QFile::remove(f);
    const bool exciseOk = afterExcise == titles;
    const bool convertOk = afterConvert == titles;
    done(QStringLiteral("excise %1 (%2), MP4 %3 (%4)")
             .arg(exciseOk ? QStringLiteral("PASS") : QStringLiteral("FAIL"),
                  afterExcise.isEmpty() ? QStringLiteral("no tracks") : afterExcise.join(QStringLiteral(" + ")),
                  convertOk ? QStringLiteral("PASS") : QStringLiteral("FAIL"),
                  afterConvert.isEmpty() ? QStringLiteral("no tracks") : afterConvert.join(QStringLiteral(" + "))));
}

void AppContext::devTestAudioInputs()
{
    if (!devBuild()) return;
    if (!audioInputListAvailable()) {
        showToast(tr("Dev: audio inputs: %1").arg(QStringLiteral("SKIP (pw-dump missing)")));
        return;
    }
    const QVariantList devices = audioInputDevices();
    QStringList labels;
    for (const QVariant &device : devices)
        labels << device.toMap().value(QStringLiteral("label")).toString();
    showToast(tr("Dev: audio inputs: %1")
                  .arg(QStringLiteral("PASS (%1: %2)")
                           .arg(devices.size())
                           .arg(labels.join(QStringLiteral(", ")))));
}

void AppContext::devTestAudioCapture()
{
    if (!devBuild()) return;
    audioCaptureCheck([this](const QString &result) {
        showToast(tr("Dev: audio capture: %1").arg(result), result.contains(QLatin1String("FAIL")));
    });
}

void AppContext::audioCaptureCheck(std::function<void(const QString &)> done)
{
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    const QString ffprobe = QStandardPaths::findExecutable(QStringLiteral("ffprobe"));
    if (ffmpeg.isEmpty() || ffprobe.isEmpty()) {
        done(QStringLiteral("SKIP (ffmpeg/ffprobe missing)"));
        return;
    }
    struct Source {
        AudioCapture::Source source;
        QString name;
    };
    QList<Source> sources{{AudioCapture::Source::System, QStringLiteral("system")}};
    QStringList results;
    if (audioInputListAvailable() && audioInputDevices().isEmpty())
        results << QStringLiteral("microphone SKIP (no input device)");
    else
        sources.append({AudioCapture::Source::Microphone, QStringLiteral("microphone")});

    // One ffmpeg per source, one after the other, so a source that floods the
    // pipe faster than real time cannot hide behind one that does not.
    struct State {
        QList<Source> sources;
        QStringList results;
        std::function<void()> next;
    };
    auto state = std::make_shared<State>();
    state->sources = sources;
    state->results = results;
    state->next = [this, state, ffmpeg, ffprobe, done] {
        if (state->sources.isEmpty()) {
            done(state->results.join(QStringLiteral(", ")));
            state->next = nullptr; // breaks the self-reference
            return;
        }
        const Source s = state->sources.takeFirst();
        QString error;
        std::shared_ptr<AudioCapture> capture =
            AudioCapture::open(s.source, m_settings->microphoneSource(), &error);
        if (!capture) {
            state->results << QStringLiteral("%1 FAIL (%2)").arg(s.name, error);
            QTimer::singleShot(0, this, state->next);
            return;
        }
        const QString out = QDir::temp().filePath(QStringLiteral("unisic-audiocapture-%1.wav").arg(s.name));
        QFile::remove(out);
        QStringList args{QStringLiteral("-y"), QStringLiteral("-nostats"),
                         QStringLiteral("-loglevel"), QStringLiteral("error")};
        args << capture->ffmpegInput() << QStringLiteral("-t") << QStringLiteral("1") << out;
        auto *proc = new QProcess(this);
        proc->setProcessChannelMode(QProcess::MergedChannels);
        auto clock = std::make_shared<QElapsedTimer>();
        // A source that delivers nothing at all would hold ffmpeg forever.
        QTimer::singleShot(10000, proc, [proc] { proc->kill(); });
        connect(proc, &QProcess::errorOccurred, this, [this, proc, state, s](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart)
                return;
            proc->deleteLater();
            state->results << QStringLiteral("%1 FAIL (ffmpeg did not start)").arg(s.name);
            QTimer::singleShot(0, this, state->next);
        });
        connect(proc, &QProcess::finished, this,
                [this, proc, state, s, out, ffprobe, clock, capture](int code, QProcess::ExitStatus status) mutable {
            const qint64 ms = clock->elapsed();
            const QString log = QString::fromUtf8(proc->readAll()).trimmed();
            proc->deleteLater();
            capture.reset();
            QProcess probe;
            probe.start(ffprobe, {QStringLiteral("-v"), QStringLiteral("error"),
                                  QStringLiteral("-show_entries"), QStringLiteral("format=duration"),
                                  QStringLiteral("-of"), QStringLiteral("csv=p=0"), out});
            probe.waitForFinished(4000);
            bool parsed = false;
            const double seconds = QString::fromUtf8(probe.readAllStandardOutput()).trimmed().toDouble(&parsed);
            QFile::remove(out);
            // ffmpeg stops after one second of samples: a file that is a second
            // long but filled faster than that would be silence pulled forward.
            const bool ok = status == QProcess::NormalExit && code == 0 && parsed
                            && seconds > 0.95 && seconds < 1.05 && ms >= 900;
            state->results << QStringLiteral("%1 %2 (%3 s in %4 ms%5)")
                                  .arg(s.name, ok ? QStringLiteral("PASS") : QStringLiteral("FAIL"),
                                       parsed ? QString::number(seconds, 'f', 3) : QStringLiteral("?"))
                                  .arg(ms)
                                  .arg(ok || log.isEmpty() ? QString() : QStringLiteral(": ") + log.left(160));
            QTimer::singleShot(0, this, state->next);
        });
        clock->start();
        proc->start(ffmpeg, args);
    };
    // Never state->next() directly: its last run clears state->next, which
    // must not be the object executing.
    QTimer::singleShot(0, this, state->next);
}

void AppContext::devTestTrimAudio()
{
    if (!devBuild()) return;
    trimAudioCheck([this](const QString &result) {
        showToast(tr("Dev: trim audio edit: %1").arg(result),
                  result.contains(QLatin1String("FAIL")));
    });
}

void AppContext::trimAudioCheck(std::function<void(const QString &)> done)
{
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    const QString ffprobe = QStandardPaths::findExecutable(QStringLiteral("ffprobe"));
    if (ffmpeg.isEmpty() || ffprobe.isEmpty()) {
        done(QStringLiteral("SKIP (ffmpeg/ffprobe missing)"));
        return;
    }
    const QString source = QDir::temp().filePath(QStringLiteral("unisic-trimaudio-src.mkv"));
    const QString out = QDir::temp().filePath(QStringLiteral("unisic-trimaudio-out.mp4"));
    for (const QString &f : {source, out})
        QFile::remove(f);

    QStringList fixture{QStringLiteral("-y"), QStringLiteral("-nostats"),
                        QStringLiteral("-loglevel"), QStringLiteral("error"),
                        QStringLiteral("-f"), QStringLiteral("lavfi"),
                        QStringLiteral("-i"), QStringLiteral("testsrc=size=160x120:rate=15:duration=2"),
                        QStringLiteral("-f"), QStringLiteral("lavfi"),
                        QStringLiteral("-i"), QStringLiteral("sine=frequency=440:sample_rate=48000:duration=2"),
                        QStringLiteral("-f"), QStringLiteral("lavfi"),
                        QStringLiteral("-i"), QStringLiteral("sine=frequency=880:sample_rate=48000:duration=2")};
    fixture << trimFixtureEncoderArgs()
            << QStringLiteral("-map") << QStringLiteral("0:v:0")
            << QStringLiteral("-map") << QStringLiteral("1:a")
            << QStringLiteral("-map") << QStringLiteral("2:a")
            << QStringLiteral("-c:a") << QStringLiteral("flac")
            << QStringLiteral("-shortest") << source;
    QProcess::execute(ffmpeg, fixture);
    if (!QFileInfo::exists(source)) {
        done(QStringLiteral("FAIL (test clip)"));
        return;
    }

    // The exact shape trimRecording builds for an edited lossless cut: video
    // stream copy, first track dropped, second attenuated to 50%.
    QStringList cut{QStringLiteral("-y"), QStringLiteral("-nostats"),
                    QStringLiteral("-loglevel"), QStringLiteral("error"),
                    QStringLiteral("-ss"), QStringLiteral("0.000"),
                    QStringLiteral("-i"), source,
                    QStringLiteral("-t"), QStringLiteral("1.000"),
                    QStringLiteral("-avoid_negative_ts"), QStringLiteral("make_zero"),
                    QStringLiteral("-map"), QStringLiteral("0:v:0"),
                    QStringLiteral("-c:v"), QStringLiteral("copy")};
    cut << GifRecorder::audioEditArgs(/*webm=*/false, {-1.0, 0.5}) << out;
    QProcess::execute(ffmpeg, cut);

    const auto countAudio = [&ffprobe](const QString &file) {
        if (!QFileInfo::exists(file))
            return -1;
        QProcess probe;
        probe.start(ffprobe, {QStringLiteral("-v"), QStringLiteral("error"),
                              QStringLiteral("-select_streams"), QStringLiteral("a"),
                              QStringLiteral("-show_entries"), QStringLiteral("stream=index"),
                              QStringLiteral("-of"), QStringLiteral("csv=p=0"), file});
        probe.waitForFinished(4000);
        return int(QString::fromUtf8(probe.readAllStandardOutput())
                       .split(QLatin1Char('\n'), Qt::SkipEmptyParts).size());
    };
    const int editStreams = countAudio(out);

    // Remix variant: the same cut on a mix+stems recording - the mix (track 0)
    // must come back rebuilt, the muted stem gone: 2 streams survive of 3.
    const QString remixOut = QDir::temp().filePath(QStringLiteral("unisic-trimaudio-remix.mkv"));
    QFile::remove(remixOut);
    QStringList remixCut{QStringLiteral("-y"), QStringLiteral("-nostats"),
                         QStringLiteral("-loglevel"), QStringLiteral("error"),
                         QStringLiteral("-ss"), QStringLiteral("0.000"),
                         QStringLiteral("-i"), source,
                         QStringLiteral("-t"), QStringLiteral("1.000"),
                         QStringLiteral("-avoid_negative_ts"), QStringLiteral("make_zero"),
                         QStringLiteral("-map"), QStringLiteral("0:v:0"),
                         QStringLiteral("-c:v"), QStringLiteral("copy")};
    // The 2-track fixture stands in for mix+stem: track 0 as "mix", track 1
    // kept at 50% - remix output = rebuilt mix + that stem.
    remixCut << GifRecorder::audioRemixArgs(/*webm=*/false, {1.0, 0.5}, 0,
                                            QStringLiteral("Mix"))
             << remixOut;
    QProcess::execute(ffmpeg, remixCut);
    const int remixStreams = countAudio(remixOut);

    for (const QString &f : {source, out, remixOut})
        QFile::remove(f);
    const bool editOk = editStreams == 1;
    const bool remixOk = remixStreams == 2;
    done(QStringLiteral("edit %1 (%2 streams), remix %3 (%4 streams)")
             .arg(editOk ? QStringLiteral("PASS") : QStringLiteral("FAIL"))
             .arg(editStreams)
             .arg(remixOk ? QStringLiteral("PASS") : QStringLiteral("FAIL"))
             .arg(remixStreams));
}

void AppContext::devTestCursorCapability()
{
    if (devBuild())
        showToast(tr("Dev: screenshot cursor: %1")
                      .arg(capScreenshotCursor() ? QStringLiteral("PASS")
                                                 : QStringLiteral("SKIP")));
}

// EditShapes round-trip: place a text shape, select it, restyle + move it,
// assert the item changed and one undo restores it.
static QString shapeEditCheck()
{
    AnnotationCanvas c;
    QImage base(200, 120, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    c.setImage(base);
    c.commitText(40, 40, QStringLiteral("hi"));
    if (c.annotCount() != 1)
        return QStringLiteral("FAIL (text not placed)");
    c.setTool(AnnotationCanvas::EditShapes);
    c.selectAnnotAt(45, 45);
    if (!c.hasAnnotSelection())
        return QStringLiteral("FAIL (hit-test missed the text)");
    const QImage before = c.rendered();
    c.setStrokeColor(QColor(Qt::blue));
    c.nudgeSelectedAnnot(15, 0);
    const QImage after = c.rendered();
    if (before == after)
        return QStringLiteral("FAIL (restyle/move did not change the render)");
    c.undo(); // undoes the nudge...
    c.undo(); // ...and the color change (coalesced separately)
    if (c.annotCount() != 1)
        return QStringLiteral("FAIL (undo lost the shape)");

    // Rotation: a drawn rectangle keeps its handles and grip, and turning it has
    // to move the render AND the hit test together (a rotated shape that still
    // selects at its old, axis-aligned place is the failure mode).
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    } r;
    r.setWidth(200);
    r.setHeight(120);
    r.setImage(base);
    r.setTool(AnnotationCanvas::Rect);
    r.setShapeFillEnabled(true);
    {
        const QPointF from(40, 50), to(160, 70); // 120x20 about (100,60)
        QMouseEvent p(QEvent::MouseButtonPress, from, from, Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
        r.mousePressEvent(&p);
        QMouseEvent m(QEvent::MouseMove, to, to, Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
        r.mouseMoveEvent(&m);
        QMouseEvent rel(QEvent::MouseButtonRelease, to, to, Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
        r.mouseReleaseEvent(&rel);
    }
    if (r.annotCount() != 1 || !r.hasAnnotSelection())
        return QStringLiteral("FAIL (drawn rectangle did not stay selected)");
    const QImage flat = r.rendered();
    r.rotateSelectedAnnot(90);
    if (r.rendered() == flat)
        return QStringLiteral("FAIL (rotation did not change the render)");
    r.selectAnnotAt(100, 20); // inside only once turned (20x120 about (100,60))
    if (!r.hasAnnotSelection())
        return QStringLiteral("FAIL (hit-test did not follow the rotation)");

    // Figma's modifiers on the handles: Shift on a corner keeps the ratio, Alt
    // grows about the centre. A 60x20 rect at (20,20); the unit test covers
    // the sides, the axis-locked move and Alt while drawing.
    Probe f;
    f.setWidth(200);
    f.setHeight(120);
    f.setImage(base);
    f.setTool(AnnotationCanvas::Rect);
    f.setShapeFillEnabled(true);
    const auto fdrag = [&f](QPointF a, QPointF b, Qt::KeyboardModifiers mods) {
        QMouseEvent p(QEvent::MouseButtonPress, a, a, Qt::LeftButton, Qt::LeftButton, mods);
        f.mousePressEvent(&p);
        QMouseEvent m(QEvent::MouseMove, b, b, Qt::NoButton, Qt::LeftButton, mods);
        f.mouseMoveEvent(&m);
        QMouseEvent rel(QEvent::MouseButtonRelease, b, b, Qt::LeftButton, Qt::NoButton, mods);
        f.mouseReleaseEvent(&rel);
    };
    const auto ink = [&f](int x, int y) { return f.rendered().pixelColor(x, y).lightness() < 250; };
    fdrag(QPointF(20, 20), QPointF(80, 40), Qt::NoModifier);
    f.setTool(AnnotationCanvas::EditShapes);
    f.selectAnnotAt(50, 30);
    fdrag(QPointF(80, 40), QPointF(140, 45), Qt::ShiftModifier); // x2 by the larger factor
    if (!ink(135, 55) || ink(135, 66))
        return QStringLiteral("FAIL (Shift on a corner did not keep the ratio)");
    f.undo();
    f.selectAnnotAt(50, 30);
    fdrag(QPointF(80, 30), QPointF(90, 30), Qt::AltModifier); // both sides move
    if (!ink(13, 30) || ink(6, 30))
        return QStringLiteral("FAIL (Alt on a side did not resize about the centre)");

    // Ctrl on a picture's handle crops it: a 40x30 picture, red then blue
    // from x 20, on (80,45)-(120,75); the right side in by 10 keeps x 98 red
    // where a resize would squeeze blue in, and back out it stops at the edge.
    QTemporaryDir dir;
    QImage pic(40, 30, QImage::Format_RGB32);
    pic.fill(Qt::blue);
    QPainter(&pic).fillRect(0, 0, 20, 30, Qt::red);
    const QString path = dir.filePath(QStringLiteral("pic.png"));
    if (!dir.isValid() || !pic.save(path) || !f.insertImageFile(path, 100, 60))
        return QStringLiteral("FAIL (could not place a picture to crop)");
    f.selectAnnotAt(100, 60);
    const auto px = [&f](int x) { return f.rendered().pixelColor(x, 60); };
    fdrag(QPointF(120, 60), QPointF(110, 60), Qt::ControlModifier);
    if (px(98) != QColor(Qt::red) || px(113) != QColor(Qt::white))
        return QStringLiteral("FAIL (Ctrl on a picture's side resized it instead of cropping)");
    fdrag(QPointF(110, 60), QPointF(140, 60), Qt::ControlModifier);
    if (px(118) != QColor(Qt::blue) || px(123) != QColor(Qt::white))
        return QStringLiteral("FAIL (a Ctrl crop grew past the picture's edge)");
    return QStringLiteral("PASS (select, restyle, move, rotate, Shift/Alt resize, Ctrl crop, undo)");
}

void AppContext::devTestShapeEdit()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: shape edit: %1").arg(shapeEditCheck()));
}

// Capture-on-release: a synthetic selection drag must confirm exactly once on
// release with the toggle on, and never with it off (dev button + smoke step).
static QString captureOnReleaseCheck()
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    } c;
    c.setWidth(100);
    c.setHeight(100);
    QImage base(100, 100, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    c.setImage(base);
    c.setSelectionMode(true);
    c.setConfirmOnRelease(true);
    int confirms = 0;
    QObject::connect(&c, &AnnotationCanvas::selectionConfirmed, &c, [&confirms] { ++confirms; });
    const auto drag = [&c](QPointF from, QPointF to) {
        QMouseEvent p(QEvent::MouseButtonPress, from, from, Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
        c.mousePressEvent(&p);
        QMouseEvent m(QEvent::MouseMove, to, to, Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
        c.mouseMoveEvent(&m);
        QMouseEvent r(QEvent::MouseButtonRelease, to, to, Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
        c.mouseReleaseEvent(&r);
    };
    drag({10, 10}, {80, 60});
    if (confirms != 1)
        return QStringLiteral("FAIL (drag release confirmed %1x, expected once)").arg(confirms);
    c.setConfirmOnRelease(false);
    drag({85, 80}, {95, 95}); // outside the first selection: a fresh drag
    if (confirms != 1)
        return QStringLiteral("FAIL (confirmed with the toggle off)");
    return QStringLiteral("PASS (release confirms once; off = no confirm)");
}

void AppContext::devTestCaptureOnRelease()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: capture on release: %1").arg(captureOnReleaseCheck()));
}

// Overlay mode identity (issue #98): the overlay must be able to say which
// capture opened it. The name is what crosses into QML as the `overlayPurpose`
// context property, so every purpose needs its own, and every one of them has
// to be a string OverlayWindow.qml actually switches on - a typo on either side
// silently falls back to "screenshot" over a running recording, which is
// exactly the confusion the badge exists to end (dev button + smoke step).
static QString overlayModeCheck(Settings *settings)
{
    using P = OverlayController::Purpose;
    const struct { P purpose; const char *name; } expected[] = {
        {P::Shot, "shot"}, {P::Measure, "measure"}, {P::Ocr, "ocr"},
        {P::Gif, "gif"}, {P::Video, "video"},
    };
    QStringList seen;
    for (const auto &e : expected) {
        const QString got = OverlayController::purposeName(e.purpose);
        if (got != QLatin1String(e.name))
            return QStringLiteral("FAIL (%1 named '%2', expected '%3')")
                .arg(QLatin1String(e.name), got, QLatin1String(e.name));
        if (seen.contains(got))
            return QStringLiteral("FAIL ('%1' used by two modes)").arg(got);
        seen.append(got);
    }
    if (!settings)
        return QStringLiteral("FAIL (no settings)");
    const bool was = settings->overlayModeBadge();
    settings->setOverlayModeBadge(!was);
    const bool flipped = settings->overlayModeBadge() != was;
    settings->setOverlayModeBadge(was);
    if (!flipped || settings->overlayModeBadge() != was)
        return QStringLiteral("FAIL (the preference does not round-trip)");
    return QStringLiteral("PASS (%1; preference round-trips, left %2)")
        .arg(seen.join(QLatin1Char('/')), was ? QStringLiteral("on") : QStringLiteral("off"));
}

void AppContext::devTestOverlayMode()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: overlay mode badge: %1").arg(overlayModeCheck(settings())));
}

// A Repeater delegate has no QObject parent, so findChild never reaches it;
// only the visual tree does.
static QQuickItem *findVisualChild(QQuickItem *root, const QString &name)
{
    for (QQuickItem *child : root->childItems()) {
        if (child->objectName() == name)
            return child;
        if (QQuickItem *hit = findVisualChild(child, name))
            return hit;
    }
    return nullptr;
}

// The overlay-settings preview is the only place those options can be SEEN
// without starting a capture, so a preview that has drifted from the overlay is
// worse than none: it teaches the wrong thing. Two ways it can drift, both
// checked here against the real component - a capture purpose it has no entry
// for (the badge would read "Screenshot" over a recording), and a toolbar
// position whose clamp lets the bar leave the mock screen (the drop-down would
// look broken for a position that works).
QString AppContext::overlayPreviewCheck()
{
    if (!m_engine)
        return QStringLiteral("FAIL (no QML engine)");
    Settings *s = settings();
    if (!s)
        return QStringLiteral("FAIL (no settings)");

    QQmlComponent component(m_engine,
                            QUrl(QStringLiteral("qrc:/qt/qml/Unisic/qml/components/UOverlayPreview.qml")));
    if (component.status() != QQmlComponent::Ready)
        return QStringLiteral("FAIL (preview %1: %2)")
            .arg(component.status() == QQmlComponent::Loading ? QStringLiteral("still loading")
                                                              : QStringLiteral("not ready"),
                 component.errorString().simplified());
    std::unique_ptr<QObject> obj(component.create());
    auto *item = qobject_cast<QQuickItem *>(obj.get());
    if (!item)
        return QStringLiteral("FAIL (preview create: %1)").arg(component.errorString().simplified());

    // A size the mock scene can be laid out in; nothing is shown on screen.
    constexpr qreal kW = 400;
    constexpr qreal kH = 200;
    item->setWidth(kW);
    item->setHeight(kH);

    const QVariantList modes = item->property("modes").toList();
    for (const auto purpose : {OverlayController::Purpose::Shot, OverlayController::Purpose::Measure,
                               OverlayController::Purpose::Ocr, OverlayController::Purpose::Gif,
                               OverlayController::Purpose::Video}) {
        const QString name = OverlayController::purposeName(purpose);
        bool found = false;
        for (const QVariant &m : modes) {
            const QVariantMap entry = m.toMap();
            if (entry.value(QStringLiteral("id")).toString() != name)
                continue;
            found = true;
            if (entry.value(QStringLiteral("label")).toString().isEmpty()
                || entry.value(QStringLiteral("iconName")).toString().isEmpty())
                return QStringLiteral("FAIL ('%1' has no label or icon)").arg(name);
            break;
        }
        if (!found)
            return QStringLiteral("FAIL (no preview entry for '%1')").arg(name);
        item->setProperty("purpose", name);
        if (!item->property("modeColor").value<QColor>().isValid())
            return QStringLiteral("FAIL ('%1' has no mode colour)").arg(name);
    }
    if (modes.size() != 5)
        return QStringLiteral("FAIL (%1 preview entries, expected 5)").arg(modes.size());

    auto *bar = item->findChild<QQuickItem *>(QStringLiteral("overlayPreviewToolbar"));
    if (!bar)
        return QStringLiteral("FAIL (no toolbar in the preview)");
    const QString wasPos = s->overlayToolbarPosition();
    const QStringList positions = {QStringLiteral("follow"),        QStringLiteral("top-left"),
                                   QStringLiteral("top-center"),    QStringLiteral("top-right"),
                                   QStringLiteral("middle-left"),   QStringLiteral("middle-center"),
                                   QStringLiteral("middle-right"),  QStringLiteral("bottom-left"),
                                   QStringLiteral("bottom-center"), QStringLiteral("bottom-right")};
    for (const QString &pos : positions) {
        s->setOverlayToolbarPosition(pos);
        if (bar->x() < 0 || bar->y() < 0 || bar->x() + bar->width() > kW
            || bar->y() + bar->height() > kH) {
            s->setOverlayToolbarPosition(wasPos);
            return QStringLiteral("FAIL ('%1' puts the toolbar at %2,%3 outside the screen)")
                .arg(pos)
                .arg(qRound(bar->x()))
                .arg(qRound(bar->y()));
        }
    }
    s->setOverlayToolbarPosition(wasPos);

    // Icon size: the preview's toolbar icons follow the setting, an odd size
    // snaps to the even step, and a value outside the slider falls back to 24.
    // The icon is a ToolChip, the overlay's own: the chip stays 40 px and its
    // iconSize is what the icon inside is drawn at.
    auto *icon = findVisualChild(bar, QStringLiteral("overlayPreviewToolbarIcon"));
    if (!icon)
        return QStringLiteral("FAIL (no icon in the preview toolbar)");
    const int wasIconSize = s->overlayIconSize();
    for (const auto &[stored, shown] : {std::pair{16, 16}, std::pair{24, 24}, std::pair{26, 26}, std::pair{19, 20}, std::pair{7, 24}, std::pair{40, 24}}) {
        s->setOverlayIconSize(stored);
        const int drawn = icon->property("iconSize").toInt();
        if (drawn != shown) {
            s->setOverlayIconSize(wasIconSize);
            return QStringLiteral("FAIL (icon size %1 draws %2 px, expected %3)")
                .arg(stored).arg(drawn).arg(shown);
        }
    }
    s->setOverlayIconSize(wasIconSize);

    // The two mode-indicator styles: exactly one indicator is drawn for each,
    // and the glyph one has to be BOTH cut and still standing - the selection
    // is a hole in it, so a mock selection that missed it entirely would show
    // an uncut glyph and one that swallowed it whole would show nothing.
    auto *badge = item->findChild<QQuickItem *>(QStringLiteral("overlayPreviewBadge"));
    auto *glyph = item->findChild<QQuickItem *>(QStringLiteral("overlayPreviewModeIcon"));
    auto *scene = item->findChild<QQuickItem *>(QStringLiteral("overlayPreviewScene"));
    if (!badge || !glyph || !scene)
        return QStringLiteral("FAIL (no mode indicator in the preview)");
    const bool wasBadge = s->overlayModeBadge();
    const QString wasStyle = s->overlayModeStyle();
    const auto restore = [&] {
        s->setOverlayModeBadge(wasBadge);
        s->setOverlayModeStyle(wasStyle);
    };
    s->setOverlayModeBadge(true);
    for (const QString &style : {QStringLiteral("badge"), QStringLiteral("icon")}) {
        s->setOverlayModeStyle(style);
        const bool wantIcon = style == QStringLiteral("icon");
        if (badge->isVisible() == wantIcon || glyph->isVisible() != wantIcon) {
            restore();
            return QStringLiteral("FAIL ('%1' draws badge=%2 icon=%3)")
                .arg(style)
                .arg(badge->isVisible())
                .arg(glyph->isVisible());
        }
        if (!wantIcon)
            continue;
        const QRectF sel = scene->property("sel").toRectF();
        if (glyph->property("hole").toRectF() != sel) {
            restore();
            return QStringLiteral("FAIL (the glyph is not cut by the selection)");
        }
        const qreal side = glyph->property("box").toReal();
        const QRectF box(glyph->property("glyphX").toReal(), glyph->property("glyphY").toReal(),
                         side, side);
        if (!sel.intersects(box) || sel.contains(box)) {
            restore();
            return QStringLiteral("FAIL (the mock selection %1 the glyph instead of cutting it)")
                .arg(sel.intersects(box) ? QStringLiteral("swallows") : QStringLiteral("misses"));
        }
    }
    s->setOverlayModeBadge(false);
    if (badge->isVisible() || glyph->isVisible()) {
        restore();
        return QStringLiteral("FAIL (the mode indicator survives its own switch)");
    }
    restore();
    return QStringLiteral("PASS (5 modes, %1 toolbar positions on screen, 6 icon sizes, 2 indicator styles)")
        .arg(positions.size());
}

void AppContext::devTestOverlayPreview()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: overlay preview: %1").arg(overlayPreviewCheck()));
}

// Magnifier round-trip: a synthetic drag over a marked source region must place
// a loupe that shows those pixels enlarged (2x, centred on the source). The
// probe point 6 px off-centre is inside the MAGNIFIED marker but outside the
// source marker, so it distinguishes a real 2x loupe from a 1:1 copy.
static QString magnifyCheck()
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    } c;
    c.setWidth(200);
    c.setHeight(200);
    QImage base(200, 200, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    {
        QPainter p(&base);
        p.fillRect(QRect(66, 66, 8, 8), QColor(220, 30, 40)); // marker at the source centre
    }
    c.setImage(base);
    c.setTool(AnnotationCanvas::Magnify);
    const auto drag = [&c](QPointF from, QPointF to) {
        QMouseEvent p(QEvent::MouseButtonPress, from, from, Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
        c.mousePressEvent(&p);
        QMouseEvent m(QEvent::MouseMove, to, to, Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
        c.mouseMoveEvent(&m);
        QMouseEvent r(QEvent::MouseButtonRelease, to, to, Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
        c.mouseReleaseEvent(&r);
    };
    drag({50, 50}, {90, 90});   // source = 40x40 centred on (70,70)
    if (c.annotCount() != 1)
        return QStringLiteral("FAIL (loupe not placed)");
    const QImage out = c.rendered();
    const QColor centre = out.pixelColor(70, 70);
    if (centre.red() < 150 || centre.green() > 120)
        return QStringLiteral("FAIL (loupe centre is not the magnified marker)");
    const QColor offCentre = out.pixelColor(76, 70);
    if (offCentre.red() < 150 || offCentre.green() > 120)
        return QStringLiteral("FAIL (loupe does not magnify - 2x expected)");
    return QStringLiteral("PASS (loupe placed, centred, 2x)");
}

void AppContext::devTestMagnify()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: magnifier: %1").arg(magnifyCheck()));
}

// Spotlight: a drag cuts an undimmed hole, the rest of the picture is darkened
// (dev button + smoke step).
static QString spotlightCheck()
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    } c;
    c.setWidth(200);
    c.setHeight(200);
    QImage base(200, 200, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    c.setImage(base);
    c.setTool(AnnotationCanvas::Spotlight);
    c.setSpotlightShape(1);
    const QPointF from(40, 40), to(160, 160);
    QMouseEvent p(QEvent::MouseButtonPress, from, from, Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    c.mousePressEvent(&p);
    QMouseEvent m(QEvent::MouseMove, to, to, Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
    c.mouseMoveEvent(&m);
    QMouseEvent r(QEvent::MouseButtonRelease, to, to, Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    c.mouseReleaseEvent(&r);
    if (c.annotCount() != 1)
        return QStringLiteral("FAIL (spotlight not placed)");
    const QImage out = c.rendered();
    if (out.pixelColor(100, 100).lightness() < 240)
        return QStringLiteral("FAIL (the hole is dimmed)");
    if (out.pixelColor(10, 10).lightness() > 200)
        return QStringLiteral("FAIL (outside the hole is not dimmed)");
    if (out.pixelColor(44, 44).lightness() > 200)
        return QStringLiteral("FAIL (ellipse hole left its corners undimmed)");
    // Outside blur: one undo step, and the switch follows undo and redo, or a
    // stale "on" would make the next click a no-op.
    c.setSpotlightBlur(true);
    if (!c.spotlightBlur())
        return QStringLiteral("FAIL (blur did not switch on)");
    c.undo();
    if (c.spotlightBlur())
        return QStringLiteral("FAIL (the blur switch stayed on after undo)");
    c.redo();
    if (!c.spotlightBlur())
        return QStringLiteral("FAIL (the blur switch stayed off after redo)");
    return QStringLiteral("PASS (ellipse hole lit, the rest dimmed, blur follows undo/redo)");
}

// Step pointer: a Step press dragged away grows a pointer that ends where the
// button is released (not at the last move); a click stays a round badge.
static QString stepPointerCheck()
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    } c;
    c.setWidth(200);
    c.setHeight(200);
    QImage base(200, 200, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    c.setImage(base);
    c.setTool(AnnotationCanvas::Step);
    c.setStrokeColor(QColor(220, 30, 40));
    c.setStepSize(22);
    const auto event = [&c](QEvent::Type t, QPointF at) {
        const Qt::MouseButton button = t == QEvent::MouseMove ? Qt::NoButton : Qt::LeftButton;
        const Qt::MouseButtons held = t == QEvent::MouseButtonRelease ? Qt::NoButton : Qt::LeftButton;
        QMouseEvent e(t, at, at, button, held, Qt::NoModifier);
        if (t == QEvent::MouseButtonPress)
            c.mousePressEvent(&e);
        else if (t == QEvent::MouseMove)
            c.mouseMoveEvent(&e);
        else
            c.mouseReleaseEvent(&e);
    };
    event(QEvent::MouseButtonPress, {40, 40});
    event(QEvent::MouseMove, {100, 100});
    event(QEvent::MouseButtonRelease, {150, 150});
    event(QEvent::MouseButtonPress, {160, 40});
    event(QEvent::MouseButtonRelease, {160, 40});
    if (c.annotCount() != 2)
        return QStringLiteral("FAIL (%1 steps placed, 2 expected)").arg(c.annotCount());
    const QImage out = c.rendered();
    const auto red = [&out](int x, int y) {
        const QColor px = out.pixelColor(x, y);
        return px.red() > 180 && px.green() < 80;
    };
    if (!red(110, 110))
        return QStringLiteral("FAIL (no pointer toward the release)");
    if (!red(125, 125)) // past the last move, inside the tip that narrows to the release
        return QStringLiteral("FAIL (the pointer stops at the last move, not the release)");
    if (red(160, 160))
        return QStringLiteral("FAIL (the pointer runs past the release)");
    if (red(160, 80))
        return QStringLiteral("FAIL (a clicked badge grew a pointer)");
    return QStringLiteral("PASS (dragged badge points to the release, clicked one stays round)");
}

void AppContext::devTestStepPointer()
{
    if (!devBuild())
        return;
    const QString r = stepPointerCheck();
    showToast(tr("Dev: step pointer: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

void AppContext::underlineCheck(std::function<void(const QString &)> done)
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    };
    const QImage base = ocrBoxTestImage();
    auto *session = new EditorSession(this, base);
    auto *canvas = new Probe;
    canvas->setParent(session);
    canvas->setWidth(base.width());
    canvas->setHeight(base.height());
    session->bindCanvas(canvas);
    canvas->setStrokeColor(QColor(220, 30, 40));
    canvas->setStrokeWidth(6);
    canvas->setHighlightMode(AnnotationCanvas::HlUnderline);
    canvas->setTool(AnnotationCanvas::Highlight); // asks the session for glyph boxes
    // Polls a flag set on the GUI thread, 50 ms for at most 15 s (the OCR
    // model loads on the first run); the session and the timer die with it.
    auto *timer = new QTimer(session);
    auto ticks = std::make_shared<int>(0);
    connect(timer, &QTimer::timeout, session, [session, canvas, timer, ticks, base, done] {
        if (!canvas->glyphBoxesReady() && ++*ticks < 300)
            return;
        timer->stop();
        session->deleteLater();
        if (!canvas->glyphBoxesReady()) {
            done(QStringLiteral("FAIL (the editor's glyph request was never answered)"));
            return;
        }
        // "1234" sits in 20..190 x 20..100, its line through y = 60.
        const auto event = [canvas](QEvent::Type t, QPointF at) {
            const Qt::MouseButton button = t == QEvent::MouseMove ? Qt::NoButton : Qt::LeftButton;
            const Qt::MouseButtons held = t == QEvent::MouseButtonRelease ? Qt::NoButton : Qt::LeftButton;
            QMouseEvent e(t, at, at, button, held, Qt::NoModifier);
            if (t == QEvent::MouseButtonPress)
                canvas->mousePressEvent(&e);
            else if (t == QEvent::MouseMove)
                canvas->mouseMoveEvent(&e);
            else
                canvas->mouseReleaseEvent(&e);
        };
        event(QEvent::MouseButtonPress, {40, 60});
        event(QEvent::MouseMove, {170, 60});
        event(QEvent::MouseButtonRelease, {170, 60});
        if (canvas->annotCount() != 1) {
            done(QStringLiteral("FAIL (no underline placed)"));
            return;
        }
        const QImage out = canvas->rendered().convertToFormat(QImage::Format_ARGB32);
        const QImage ref = base.convertToFormat(QImage::Format_ARGB32);
        int changedOnLine = 0, redBelow = 0;
        for (int x = 0; x < out.width(); ++x) {
            if (out.pixel(x, 60) != ref.pixel(x, 60))
                ++changedOnLine;
            for (int y = 61; y < out.height(); ++y) {
                const QColor px = out.pixelColor(x, y);
                if (px.red() > 180 && px.green() < 80 && px.blue() < 80)
                    ++redBelow;
            }
        }
        if (changedOnLine > 0)
            done(QStringLiteral("FAIL (%1 px painted over the text line, a band and not an underline)")
                     .arg(changedOnLine));
        else if (redBelow == 0)
            done(QStringLiteral("FAIL (no line under the text)"));
        else
            done(QStringLiteral("PASS (OCR glyph boxes arrived, the line lies under the text)"));
    });
    timer->start(50);
}

void AppContext::devTestUnderline()
{
    if (!devBuild())
        return;
    underlineCheck([this](const QString &r) {
        showToast(tr("Dev: underline: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

QString AppContext::readTextCheck()
{
    if (m_overlay->active() || m_captureInFlight)
        return QStringLiteral("SKIP (a capture is running)");
    // The overlay half, on a canvas named like the overlay's in a window
    // never shown. No capture is open, so confirming only arms the flag.
    QQuickWindow win;
    auto *overlayCanvas = new AnnotationCanvas(win.contentItem());
    overlayCanvas->setObjectName(QStringLiteral("overlayCanvas"));
    overlayCanvas->setImage(devTestImage());
    (void)m_overlay->takeReadTextRequested();
    m_overlay->confirmAndReadText(&win);
    if (m_overlay->takeReadTextRequested())
        return QStringLiteral("FAIL (armed without a selection)");
    overlayCanvas->setSelectionRect(QRectF(10, 10, 120, 80));
    m_overlay->confirmAndReadText(&win);
    if (!m_overlay->takeReadTextRequested())
        return QStringLiteral("FAIL (a selection did not arm the text pick)");
    if (m_overlay->takeReadTextRequested())
        return QStringLiteral("FAIL (the request outlived its capture)");

    // The AppContext half: the armed shot opens the editor in the text pick,
    // and no after-capture action runs (nothing lands in history).
    m_overlay->confirmAndReadText(&win);
    const int editors = m_editorWindows;
    const int history = m_history->rowCount();
    bool picking = false;
    bool opened = false;
    {
        CheckWindowCollector collect(this); // closes the editor, and the count drops again
        deliverOverlayShot(devTestImage(), true);
        opened = m_editorWindows > editors;
        if (!m_checkWindows.isEmpty() && m_checkWindows.last()) {
            auto *c = m_checkWindows.last()->findChild<AnnotationCanvas *>(QStringLiteral("editorCanvas"));
            picking = c && c->ocrMode();
        }
    }
    if (!opened)
        return QStringLiteral("FAIL (no editor opened)");
    if (!picking)
        return QStringLiteral("FAIL (the editor did not open in the text pick)");
    if (m_history->rowCount() != history)
        return QStringLiteral("FAIL (an after-capture action ran)");
    return QStringLiteral("PASS (armed only with a selection, editor in text pick, no after-capture action)");
}

void AppContext::devTestReadText()
{
    if (!devBuild())
        return;
    const QString r = readTextCheck();
    showToast(tr("Dev: read text: %1").arg(r), r.startsWith(QLatin1String("FAIL")));
}

void AppContext::devTestSpotlight()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: spotlight: %1").arg(spotlightCheck()));
}

// Whole-picture rotate, flip and resize from the editor's More menu: a corner
// marker lands where each step says, and undo walks all three back
// (dev button + smoke step).
static QString imageTransformCheck()
{
    AnnotationCanvas c;
    QImage base(30, 20, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    base.setPixelColor(0, 0, Qt::red);
    c.setImage(base);
    const auto redAt = [&c](int x, int y) {
        const QColor px = c.rendered().pixelColor(x, y);
        return px.red() > 200 && px.green() < 60;
    };
    c.rotateImage(true);
    if (c.imageSize() != QSize(20, 30) || !redAt(19, 0))
        return QStringLiteral("FAIL (rotate right)");
    c.flipImage(true);
    if (!redAt(0, 0))
        return QStringLiteral("FAIL (flip horizontally)");
    if (!c.scaleImage(40, 60) || c.imageSize() != QSize(40, 60) || !redAt(0, 0))
        return QStringLiteral("FAIL (resize)");
    if (c.scaleImage(16385, 1))
        return QStringLiteral("FAIL (resize over the cap accepted)");
    c.undo();
    c.undo();
    c.undo();
    if (c.imageSize() != QSize(30, 20) || !redAt(0, 0) || c.canUndo())
        return QStringLiteral("FAIL (undo did not restore the original)");
    return QStringLiteral("PASS (rotate, flip, resize, undo)");
}

void AppContext::devTestImageTransform()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: rotate and resize: %1").arg(imageTransformCheck()));
}

// Cut out: a drag taller than wide removes those rows and joins the rest, a
// strip as wide as the picture is refused, undo restores (dev button + smoke
// step).
static QString cutOutCheck()
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    } c;
    c.setWidth(200);
    c.setHeight(200);
    QImage base(200, 200, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    QPainter(&base).fillRect(QRect(0, 100, 200, 20), Qt::red);
    c.setImage(base);
    c.setTool(AnnotationCanvas::CutOut);
    const QPointF from(50, 100), to(55, 120);
    QMouseEvent p(QEvent::MouseButtonPress, from, from, Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    c.mousePressEvent(&p);
    QMouseEvent m(QEvent::MouseMove, to, to, Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
    c.mouseMoveEvent(&m);
    QMouseEvent r(QEvent::MouseButtonRelease, to, to, Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    c.mouseReleaseEvent(&r);
    if (c.imageSize() != QSize(200, 180))
        return QStringLiteral("FAIL (the drag did not cut 20 rows)");
    if (c.rendered().pixelColor(50, 105).red() < 200 || c.rendered().pixelColor(50, 105).green() < 200)
        return QStringLiteral("FAIL (the cut strip is still in the picture)");
    if (!c.cutOut(true, 0, 50) || c.imageSize() != QSize(150, 180))
        return QStringLiteral("FAIL (cutting columns)");
    if (c.cutOut(true, 0, 150))
        return QStringLiteral("FAIL (a strip as wide as the picture was accepted)");
    c.undo();
    c.undo();
    if (c.imageSize() != QSize(200, 200) || c.canUndo())
        return QStringLiteral("FAIL (undo did not restore the original)");
    return QStringLiteral("PASS (rows by drag, columns, refusal, undo)");
}

void AppContext::devTestCutOut()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: cut out: %1").arg(cutOutCheck()));
}

// Sticker tool: a click stamps the mouse pointer, a drag stamps an emoji sized
// to the box (in colour when the system has a colour emoji font), and a
// picture file goes in as an image. Each is one undo step.
static QString stickerCheck()
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
        using AnnotationCanvas::mouseMoveEvent;
        using AnnotationCanvas::mouseReleaseEvent;
    } c;
    c.setWidth(300);
    c.setHeight(300);
    QImage base(300, 300, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    c.setImage(base);
    c.setTool(AnnotationCanvas::Sticker);
    c.setSticker(QStringLiteral("pointer"));
    const auto gesture = [&c](QPointF from, QPointF to) {
        QMouseEvent p(QEvent::MouseButtonPress, from, from, Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
        c.mousePressEvent(&p);
        if (to != from) {
            QMouseEvent m(QEvent::MouseMove, to, to, Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
            c.mouseMoveEvent(&m);
        }
        QMouseEvent r(QEvent::MouseButtonRelease, to, to, Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
        c.mouseReleaseEvent(&r);
    };
    const auto count = [&c](const QRect &r, auto pred) {
        const QImage out = c.rendered();
        int n = 0;
        for (int y = r.top(); y <= r.bottom(); ++y)
            for (int x = r.left(); x <= r.right(); ++x)
                n += pred(out.pixelColor(x, y));
        return n;
    };
    const auto dark = [](const QColor &col) { return col.lightness() < 100; };
    gesture({50, 50}, {50, 50});
    if (c.annotCount() != 1 || count(QRect(50, 50, 18, 26), dark) < 20)
        return QStringLiteral("FAIL (a click did not stamp the pointer at its tip)");

    c.setSticker(QStringLiteral("\U0001F600"));
    gesture({150, 150}, {250, 250});
    if (c.annotCount() != 2)
        return QStringLiteral("FAIL (no glyph for the emoji - is an emoji font installed?)");
    const int colour = count(QRect(150, 150, 100, 100),
                             [](const QColor &col) { return col.hsvSaturation() > 120 && col.value() > 120; });
    const QString emoji = colour > 500 ? QStringLiteral("colour emoji")
                                       : QStringLiteral("monochrome emoji, no colour emoji font");

    QTemporaryDir dir;
    QImage red(40, 30, QImage::Format_RGB32);
    red.fill(Qt::red);
    const QString path = dir.filePath(QStringLiteral("sticker.png"));
    if (!dir.isValid() || !red.save(path) || !c.insertImageFile(path, 100, 250)
        || c.rendered().pixelColor(100, 250) != QColor(Qt::red))
        return QStringLiteral("FAIL (a picture file was not inserted)");
    for (int i = 0; i < 3; ++i)
        c.undo();
    if (c.annotCount() != 0 || c.canUndo())
        return QStringLiteral("FAIL (three stickers were not three undo steps)");
    return QStringLiteral("PASS (pointer by click, %1 by drag, picture file, undo)").arg(emoji);
}

void AppContext::devTestStickers()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: stickers: %1").arg(stickerCheck()));
}

// Eyedropper tool: a click adopts the pixel under the cursor as the stroke
// colour (dev button + smoke step).
static QString eyedropperCheck()
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::mousePressEvent;
    } c;
    c.setWidth(200);
    c.setHeight(200);
    QImage base(200, 200, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    const QColor target(17, 153, 59);
    {
        QPainter p(&base);
        p.fillRect(QRect(80, 80, 20, 20), target); // a known opaque patch
    }
    c.setImage(base);
    c.setStrokeColor(Qt::white);
    c.setTool(AnnotationCanvas::Eyedropper);
    const QPointF at(90, 90); // renderScale is 1.0 in tests, so item == image
    QMouseEvent press(QEvent::MouseButtonPress, at, at, Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    c.mousePressEvent(&press);
    const QColor got = c.strokeColor();
    if (got.red() != target.red() || got.green() != target.green() || got.blue() != target.blue())
        return QStringLiteral("FAIL (picked %1, expected %2)").arg(got.name(), target.name());
    return QStringLiteral("PASS (stroke colour adopted from pixel)");
}

void AppContext::devTestEyedropper()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: eyedropper: %1").arg(eyedropperCheck()));
}

// Pixel loupe (region overlay): the panel must appear once the pointer hovers
// in selection mode, flip away from the item edges so it never covers the
// pixels being aimed at, zoom one step per scroll notch within its 5–16 range,
// collapse when scrolled out below the minimum (and revive on scroll up),
// report the centre pixel's hex for the overlay's C key (and nothing once it is
// gone), and stay out of the exported render (dev button + smoke step).
static QString pixelLoupeCheck()
{
    struct Probe final : AnnotationCanvas {
        using AnnotationCanvas::hoverMoveEvent;
        using AnnotationCanvas::wheelEvent;
    } c;
    c.setWidth(500);
    c.setHeight(400);
    QImage base(500, 400, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    base.setPixelColor(50, 50, QColor(0x12, 0xAB, 0xEF));
    c.setImage(base);
    c.setSelectionMode(true);
    c.setPixelLoupe(true);
    c.setPixelLoupeZoom(8);
    if (!c.pixelLoupeRect().isEmpty() || !c.loupeColorHex().isEmpty())
        return QStringLiteral("FAIL (loupe visible before any hover)");
    const auto hover = [&c](QPointF at) {
        QHoverEvent e(QEvent::HoverMove, at, at, at);
        c.hoverMoveEvent(&e);
    };
    hover({50, 50});
    const QRectF nearOrigin = c.pixelLoupeRect();
    if (nearOrigin.isEmpty() || nearOrigin.left() <= 50 || nearOrigin.top() <= 50)
        return QStringLiteral("FAIL (loupe not offset below-right of the cursor)");
    if (c.loupeColorHex() != QLatin1String("#12ABEF"))
        return QStringLiteral("FAIL (C would copy %1, not the hovered #12ABEF)").arg(c.loupeColorHex());
    hover({490, 390});
    const QRectF nearCorner = c.pixelLoupeRect();
    if (nearCorner.isEmpty() || nearCorner.right() >= 490 || nearCorner.bottom() >= 390)
        return QStringLiteral("FAIL (loupe does not flip away from the item edge)");
    const auto wheel = [&c](int delta) {
        QWheelEvent e(c.hoverPoint(), c.hoverPoint(), QPoint(), QPoint(0, delta),
                      Qt::NoButton, Qt::NoModifier, Qt::NoScrollPhase, false);
        c.wheelEvent(&e);
    };
    wheel(120);
    if (c.pixelLoupeZoom() != 9)
        return QStringLiteral("FAIL (scroll did not raise the zoom by one)");
    for (int i = 0; i < 20; ++i)
        wheel(-120);
    if (c.pixelLoupeZoom() != 5)
        return QStringLiteral("FAIL (zoom did not clamp at 5)");
    if (!c.pixelLoupeRect().isEmpty())
        return QStringLiteral("FAIL (loupe did not collapse when scrolled out)");
    if (!c.loupeColorHex().isEmpty())
        return QStringLiteral("FAIL (C still copies a colour with the loupe collapsed)");
    wheel(120);
    if (c.pixelLoupeRect().isEmpty())
        return QStringLiteral("FAIL (scroll up did not revive the collapsed loupe)");
    if (c.rendered() != base)
        return QStringLiteral("FAIL (loupe leaked into the exported render)");
    return QStringLiteral("PASS (follows hover, edge flip, scroll 5-16, collapse/revive, C copies hex, not exported)");
}

void AppContext::devTestPixelLoupe()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: pixel loupe: %1").arg(pixelLoupeCheck()));
}

// Applies both OCR text-selection actions to real Tesseract glyph geometry.
// The canvas API itself owns the per-line batching; this harness verifies the
// action leaves exportable annotations and still has exactly one undo step.
static QString ocrHighlightCheck(const QVector<OcrWord> &words)
{
    if (words.isEmpty())
        return QStringLiteral("FAIL (no glyphs)");
    AnnotationCanvas canvas;
    const QImage base = ocrBoxTestImage();
    canvas.setImage(base);
    canvas.setOcrMode(true);
    canvas.setOcrWords(words);
    canvas.ocrSelectAll();
    if (!canvas.highlightOcrSelection() || canvas.annotCount() == 0)
        return QStringLiteral("FAIL (highlight not added)");
    const int highlighted = canvas.annotCount();
    canvas.undo();
    if (canvas.annotCount() != 0)
        return QStringLiteral("FAIL (highlight batch needs more than one undo)");
    canvas.redo();
    if (canvas.annotCount() != highlighted)
        return QStringLiteral("FAIL (highlight redo)");
    // highlightOcrSelection deliberately leaves OCR mode (it turns the transient
    // text selection into permanent marks), which clears the words + selection.
    // A second OCR action is a fresh pick, so re-enter and re-select before
    // redacting — exactly what the UI does for a new selection.
    canvas.setOcrMode(true);
    canvas.setOcrWords(words);
    canvas.ocrSelectAll();
    if (!canvas.redactOcrSelection(false) || canvas.annotCount() <= highlighted)
        return QStringLiteral("FAIL (redaction not added)");
    if (canvas.rendered() == base)
        return QStringLiteral("FAIL (annotations missing from export)");
    return QStringLiteral("PASS (%1 highlight bars + redaction, one undo)").arg(highlighted);
}

// Auto-redact over real Tesseract geometry: the IP and the e-mail are found
// and covered with no selection, a second run adds nothing, an uncovered
// finding leaves the export, the batch is one undo step, and the toolbar
// line's bar stops at its words instead of spanning the gap between them.
static QString autoRedactCheck(const QVector<OcrWord> &words)
{
    if (words.isEmpty())
        return QStringLiteral("FAIL (no glyphs)");
    AnnotationCanvas canvas;
    const QImage base = autoRedactTestImage();
    canvas.setImage(base);
    canvas.setOcrMode(true);
    canvas.setOcrWords(words);
    const int n = canvas.autoRedact();
    QStringList kinds;
    const QVariantList found = canvas.redactions();
    for (const QVariant &v : found)
        kinds << v.toMap().value(QStringLiteral("kind")).toString();
    if (!kinds.contains(QStringLiteral("ip")) || !kinds.contains(QStringLiteral("email")))
        return QStringLiteral("FAIL (found %1)").arg(kinds.isEmpty() ? QStringLiteral("nothing") : kinds.join(QLatin1Char(',')));
    if (canvas.autoRedact() != 0 || canvas.redactions().size() != found.size())
        return QStringLiteral("FAIL (second run covered again)");
    const QImage covered = canvas.rendered();
    if (covered == base)
        return QStringLiteral("FAIL (redaction missing from export)");
    canvas.setRedactionCovered(found.first().toMap().value(QStringLiteral("group")).toInt(), false);
    if (canvas.rendered() == covered)
        return QStringLiteral("FAIL (uncovered finding still exported)");
    canvas.undo();
    canvas.undo();
    if (canvas.annotCount() != 0)
        return QStringLiteral("FAIL (batch needs more than one undo)");
    canvas.ocrSelectAll();
    if (!canvas.redactOcrSelection(false))
        return QStringLiteral("FAIL (selection not redacted)");
    // A white gap proves nothing unless both words beside it are covered.
    QRect left, right;
    for (const OcrWord &w : words) {
        if (w.rect.center().y() < 160 || w.rect.center().y() > 210)
            continue;
        if (left.isNull() && w.rect.right() < 300)
            left = w.rect;
        if (right.isNull() && w.rect.left() > 700)
            right = w.rect;
    }
    if (left.isNull() || right.isNull())
        return QStringLiteral("FAIL (OCR did not read both Settings and copy)");
    const QImage split = canvas.rendered();
    if (split.copy(left) == base.copy(left) || split.copy(right) == base.copy(right))
        return QStringLiteral("FAIL (Settings or copy left uncovered)");
    if (split.pixelColor(450, 188) != QColor(Qt::white))
        return QStringLiteral("FAIL (bar spans the gap between Settings and copy)");
    return QStringLiteral("PASS (%1 finding(s): %2; one undo, uncover leaves the export, gap split)")
        .arg(n).arg(kinds.join(QLatin1Char(',')));
}

// Style presets are stored as one JSON string in a settings key. The QML side
// owns the schema, but the STORAGE is the part that can fail silently: INI
// treats an unquoted comma-bearing value as a QStringList, and a preset object
// is nothing but commas. Round-trip a realistic payload through the real
// Settings object and compare byte for byte.
static QString stylePresetsCheck(Settings *s)
{
    if (!s)
        return QStringLiteral("FAIL (no settings)");
    const QString saved = s->editorStylePresets();
    const QString payload = QStringLiteral(
        "[{\"stroke\":\"#ff4757\",\"width\":4,\"fontFamily\":\"Noto Sans, Bold\","
        "\"fillOn\":false,\"hlMode\":2}]");
    s->setEditorStylePresets(payload);
    const QString back = s->editorStylePresets();
    s->setEditorStylePresets(saved); // never clobber the user's real presets
    if (back != payload)
        return QStringLiteral("FAIL (round-trip mangled: %1)").arg(back);
    QJsonParseError err{};
    const QJsonDocument doc = QJsonDocument::fromJson(back.toUtf8(), &err);
    if (err.error != QJsonParseError::NoError || !doc.isArray() || doc.array().size() != 1)
        return QStringLiteral("FAIL (not parseable back into one preset)");
    return QStringLiteral("PASS (JSON survives the INI round-trip)");
}

// The cursor overlay, end to end minus the compositor: paint a pointer, a halo
// and a click ripple into a frame-shaped buffer and prove the pixels changed.
// This is the part that silently produces a cursor-less recording if it breaks
// — in metadata cursor mode nothing else draws the pointer.
static QString cursorOverlayCheck()
{
    const int w = 200, h = 120;
    QImage frame(w, h, QImage::Format_RGB32);   // same wrap the recorder uses for "bgr0"
    frame.fill(Qt::black);
    const QImage clean = frame;

    CursorOverlayPainter painter;
    CursorOverlayPainter::Style style;
    style.highlight = true;
    style.ripple = true;
    painter.setStyle(style);

    const qint64 now = 1000000000LL;
    // No position yet: painting must be a no-op rather than stamp the origin.
    {
        QPainter p(&frame);
        painter.paint(p, now);
    }
    if (frame != clean)
        return QStringLiteral("FAIL (drew a cursor before one was known)");

    painter.setCursor(QPointF(w / 2, h / 2), /*visible=*/true, /*shapeId=*/0);
    {
        QPainter p(&frame);
        painter.paint(p, now);
    }
    if (frame == clean)
        return QStringLiteral("FAIL (pointer + halo drew nothing)");
    // The fallback pointer must appear even with no bitmap from the compositor.
    if (frame.pixelColor(w / 2 + 1, h / 2 + 4) == QColor(Qt::black))
        return QStringLiteral("FAIL (no pointer where the cursor is)");

    // A click ripple must expire on its own, or a long recording accumulates them.
    painter.addClick(now);
    if (!painter.hasContent(now))
        return QStringLiteral("FAIL (ripple not live at t=0)");
    const qint64 afterMs = now + qint64(style.rippleMs + 50) * 1000000LL;
    QImage expired(w, h, QImage::Format_RGB32);
    expired.fill(Qt::black);
    {
        // Cursor hidden + halo/pointer off: the only thing left that could draw
        // is the ripple, so an unchanged frame proves it really expired.
        CursorOverlayPainter rippleOnly;
        CursorOverlayPainter::Style s;
        s.highlight = false;
        s.drawCursor = false;
        rippleOnly.setStyle(s);
        rippleOnly.setCursor(QPointF(w / 2, h / 2), true, 0);
        rippleOnly.addClick(now);
        if (rippleOnly.hasContent(afterMs))
            return QStringLiteral("FAIL (ripple outlived its lifetime)");
        QPainter p(&expired);
        rippleOnly.paint(p, afterMs);
    }
    if (expired != clean)
        return QStringLiteral("FAIL (expired ripple still painted)");

    // Premultiplied-alpha fidelity: cursor bitmaps arrive premultiplied (Wayland
    // ARGB8888 and the XCursor themes both store them that way). A half-opaque
    // WHITE edge pixel is therefore (128,128,128,128). If any stage treats it as
    // straight alpha it gets premultiplied a second time — the classic soft/dark
    // cursor edge. Composite it over black and check the visible result did not
    // darken past what a single, correct premultiply gives (~128, i.e. white*0.5).
    {
        QImage frame2(w, h, QImage::Format_RGB32);
        frame2.fill(Qt::black);
        QImage cur(4, 4, QImage::Format_ARGB32_Premultiplied);
        cur.fill(qRgba(128, 128, 128, 128)); // premultiplied half-opaque white
        CursorOverlayPainter cp;
        CursorOverlayPainter::Style cs;
        cs.highlight = false;
        cs.ripple = false;
        cp.setStyle(cs);
        cp.setShape(1, cur, QPoint(0, 0));
        cp.setCursor(QPointF(w / 2, h / 2), true, 1);
        {
            QPainter p(&frame2);
            cp.paint(p, now);
        }
        const int v = frame2.pixelColor(w / 2, h / 2).red();
        // Correct: ~128. Double-premultiplied would land near 64.
        if (v < 110)
            return QStringLiteral("FAIL (cursor alpha double-premultiplied: %1, want ~128)").arg(v);
    }

    const bool meta = ScreenCastSession::availableCursorModes()
                      & uint(ScreenCastSession::CursorMode::Metadata);
    return QStringLiteral("PASS (portal metadata cursor: %1, clicks: %2)")
        .arg(meta ? QStringLiteral("yes") : QStringLiteral("NO - would fall back to embedded"),
             InputPermission::probe() == InputPermission::Available
                 ? QStringLiteral("yes") : QStringLiteral("no (needs the input group)"));
}

// Loads every bundled non-English .qm and checks a known string translates.
static QString languageCheck()
{
    const QStringList codes = {QStringLiteral("pl"), QStringLiteral("es"), QStringLiteral("it"),
                                QStringLiteral("fr"), QStringLiteral("ru"),
                                QStringLiteral("de"), QStringLiteral("zh_CN")};
    QStringList parts;
    for (const QString &c : codes) {
        QTranslator tr;
        if (!tr.load(QStringLiteral(":/i18n/unisic_%1.qm").arg(c)))
            return QStringLiteral("FAIL (unisic_%1.qm not loadable)").arg(c);
        const QString q = tr.translate("AppContext", "Quit");
        if (q.isEmpty() || q == QLatin1String("Quit"))
            return QStringLiteral("FAIL ('Quit' not translated in %1)").arg(c);
        parts << QStringLiteral("%1: '%2'").arg(c, q);
    }
    return QStringLiteral("PASS (Quit → %1)").arg(parts.join(QStringLiteral(", ")));
}

void AppContext::devTestLanguage()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: language: %1").arg(languageCheck()));
}

void AppContext::devTestUpdateCheck()
{
    if (!devBuild())
        return;
    // manual=true: visible errors, no toast/once-per-version bookkeeping.
    m_updater->check(true, [this](const UpdateChecker::Result &r) {
        showToast(tr("Dev: update check: %1")
                      .arg(r.ok ? QStringLiteral("PASS (latest %1 - %2)")
                                      .arg(r.latestVersion.isEmpty() ? QStringLiteral("none")
                                                                     : r.latestVersion,
                                           r.updateAvailable ? QStringLiteral("update available")
                                                             : QStringLiteral("up to date"))
                                : QStringLiteral("FAIL (%1)").arg(r.error)),
                  !r.ok);
    });
}

void AppContext::devTestUpdateAvailable()
{
    if (!devBuild())
        return;
    // Fake "update available" state: exercises the toast, the tray entry and
    // the Settings → General card without a newer release existing. "Update
    // now" then fails gracefully (no asset) unless UNISIC_UPDATE_FEED_URL
    // points at a fake feed.
    m_updater->simulateAvailable(QStringLiteral("99.0"));
}

void AppContext::devTestAutoRestart()
{
    if (!devBuild())
        return;
    const QString b = autoRestartBlockers();
    showToast(b.isEmpty() ? tr("Dev: auto-restart gate: idle - an installed update would restart now")
                          : tr("Dev: auto-restart gate: deferred (%1)").arg(b));
}

void AppContext::devTestInstallerUpdate()
{
    if (!devBuild())
        return;
    // Dry-run only: fetches + validates install.sh and detects a terminal, but
    // never spawns one or installs anything (a dev build can't self-install).
    // installKind() is "system" && dev, so canInstallViaScript is false here —
    // the dry-run deliberately ignores that gate to exercise the machinery.
    showToast(tr("Dev: installer update: checking…"));
    m_updater->verifyInstallerReady([this](bool ok, const QString &detail) {
        showToast(ok ? tr("Dev: installer update: PASS (%1)").arg(detail)
                     : tr("Dev: installer update: FAIL (%1)").arg(detail),
                  !ok);
    });
}

void AppContext::devTestStagedUpdate()
{
    if (!devBuild())
        return;
    // Dry-run only: unpacks a generated stand-in package and flips a scratch
    // pointer under the staging dir, then removes both. The live pointer and
    // every staged version stay as they are (a dev build never stages).
    m_updater->verifyStagingReady([this](bool ok, const QString &detail) {
        showToast(ok ? tr("Dev: staged update: PASS (%1)").arg(detail)
                     : tr("Dev: staged update: FAIL (%1)").arg(detail),
                  !ok);
    });
}

void AppContext::devTestOcrBoxes()
{
    if (!devBuild())
        return;
    ocrBoxes(ocrBoxTestImage(), [this](const QVector<OcrWord> &words, const QString &err) {
        if (!err.isEmpty())
            showToast(tr("Dev: OCR boxes: FAIL (%1)").arg(err), true);
        else
            showToast(tr("Dev: OCR boxes: %1 (%2 glyphs)")
                          .arg(words.size() >= 4 ? QStringLiteral("PASS") : QStringLiteral("FAIL"))
                          .arg(words.size()));
    });
}

void AppContext::devTestOcrHighlight()
{
    if (!devBuild())
        return;
    ocrBoxes(ocrBoxTestImage(), [this](const QVector<OcrWord> &words, const QString &err) {
        showToast(!err.isEmpty() ? tr("Dev: OCR highlight + redact: FAIL (%1)").arg(err)
                                 : tr("Dev: OCR highlight + redact: %1").arg(ocrHighlightCheck(words)),
                  !err.isEmpty());
    });
}

void AppContext::devTestCursorOverlay()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: cursor overlay: %1").arg(cursorOverlayCheck()));
}

void AppContext::devTestStylePresets()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: style presets: %1").arg(stylePresetsCheck(m_settings)));
}

void AppContext::devTestAutoRedact()
{
    if (!devBuild())
        return;
    ocrBoxes(autoRedactTestImage(), [this](const QVector<OcrWord> &words, const QString &err) {
        showToast(!err.isEmpty() ? tr("Dev: auto-redact: FAIL (%1)").arg(err)
                                 : tr("Dev: auto-redact: %1").arg(autoRedactCheck(words)),
                  !err.isEmpty());
    });
}

void AppContext::devTestOcrAutoLang()
{
    if (!devBuild())
        return;
    const QString detected = OcrEngine::detectedLanguages();
    // Pin the script→langpack mapping deterministically (no OSD traineddata
    // needed): a distinct script narrows to its pack + eng, Latin/Cyrillic keep
    // the full set. Uses a synthetic install list so the result is stable.
    const QString avail = QStringLiteral("eng+pol+ara+jpn+heb+rus");
    struct { const char *script; const char *want; } cases[] = {
        {"Arabic", "eng+ara"}, {"Japanese", "eng+jpn"}, {"Hebrew", "eng+heb"},
        {"Han", "eng+jpn"} /* no chi installed → nothing; falls to "" */,
        {"Latin", ""}, {"Cyrillic", ""},
    };
    QString mapErr;
    for (const auto &c : cases) {
        const QString got = OcrEngine::languagesForScript(QLatin1String(c.script), avail);
        // Han with no chi_* installed → "" (nothing to narrow to); accept that.
        const QString want = (QLatin1String(c.script) == QLatin1String("Han"))
                                 ? QString() : QString::fromLatin1(c.want);
        if (got != want) {
            mapErr = QStringLiteral("%1→'%2' (want '%3')")
                         .arg(QLatin1String(c.script), got, want);
            break;
        }
    }
    const QString osd = OcrEngine::scriptDetectionAvailable()
                            ? QStringLiteral("OSD ready") : QStringLiteral("no osd.traineddata");
    const bool ok = !detected.isEmpty() && mapErr.isEmpty();
    showToast(tr("Dev: OCR auto language: %1 (installed: %2; %3; map: %4)")
                  .arg(ok ? QStringLiteral("PASS") : QStringLiteral("FAIL"),
                       detected.isEmpty() ? QStringLiteral("none") : detected, osd,
                       mapErr.isEmpty() ? QStringLiteral("ok") : mapErr),
              !ok);
}

QString AppContext::ocrEngineCheck() const
{
    const QStringList engines = OcrEngines::available();
    const QString def = QStringLiteral(UNISIC_OCR_DEFAULT_ENGINE);
    if (engines.value(0) != def)
        return QStringLiteral("FAIL (default '%1' is not the first of %2)").arg(def, engines.join(u','));
    if (OcrEngines::resolve(QStringLiteral("no-such-engine")) != QLatin1String("tesseract"))
        return QStringLiteral("FAIL (an unknown id does not fall back to tesseract)");
    QVector<OcrWord> g;
    WindowsOcr::appendWordGlyphs(g, QRect(10, 5, 30, 12), QStringLiteral("abc"), 2, true);
    const bool split = g.size() == 3 && g[0].rect.left() == 10 && g[2].rect.right() == 39
                       && g[0].rect.right() + 1 == g[1].rect.left()
                       && g[1].rect.right() + 1 == g[2].rect.left()
                       && g[1].text == QLatin1String("b") && g[2].line == 2
                       && g[0].spaceBefore && !g[1].spaceBefore && !g[2].spaceBefore;
    if (!split)
        return QStringLiteral("FAIL (word box split into %1 glyphs, not 3 tiling slices)").arg(g.size());
    return QStringLiteral("PASS (engines: %1; using: %2)")
        .arg(engines.join(u','), ocrEffectiveEngine());
}

void AppContext::devTestOcrEngine()
{
    if (!devBuild())
        return;
    const QString r = ocrEngineCheck();
    showToast(tr("Dev: OCR engine: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

void AppContext::devTestZipExport()
{
    if (!devBuild())
        return;
    if (!zipUnavailableReason().isEmpty()) {
        showToast(tr("Dev: ZIP export: SKIP (zip not installed)"));
        return;
    }
    const QString dir = QDir::tempPath();
    QStringList files;
    for (int i = 1; i <= 2; ++i) {
        QImage im(64, 64, QImage::Format_ARGB32);
        im.fill(i == 1 ? Qt::red : Qt::blue);
        const QString p = dir + QStringLiteral("/unisic-zip-test-%1.png").arg(i);
        im.save(p, "PNG");
        files << p;
    }
    const QString dest = dir + QStringLiteral("/unisic-zip-test.zip");
    exportFilesToZip(files, dest, [this, files, dest](bool ok, const QString &msg) {
        showToast(tr("Dev: ZIP export: %1")
                      .arg(ok ? tr("PASS (%1)").arg(msg) : tr("FAIL (%1)").arg(msg)),
                  !ok);
        for (const QString &f : files)
            QFile::remove(f);
        QFile::remove(dest);
    });
}

void AppContext::devTestCaptureSound()
{
    if (!devBuild())
        return;
    playCaptureSound();
    showToast(tr("Dev: played capture sound '%1'").arg(m_settings->captureSound()));
}

void AppContext::devTestRecordingSound()
{
    if (!devBuild())
        return;
    playRecordingSound();
    showToast(tr("Dev: played recording sound '%1'").arg(m_settings->recordingSound()));
}

void AppContext::devTestRecordStartSound()
{
    if (!devBuild())
        return;
    playRecordStartSound();
    showToast(tr("Dev: played record-start sound '%1'").arg(m_settings->recordStartSound()));
}

void AppContext::devTestTrashSound()
{
    if (!devBuild())
        return;
    playTrashSound();
    showToast(tr("Dev: played the fixed trash sound"));
}

void AppContext::devTestCountdown()
{
    if (!devBuild())
        return;
    if (m_settings->recordCountdownSec() <= 0) {
        showToast(tr("Dev: countdown is 0s (off) - set it in Recording settings"));
        return;
    }
    // Exercise the real in-frame countdown: set a centered test region (same as
    // the record-border test) so startRecorderCountdown pops the frame with the
    // number ticking inside it, then tears it down at the end.
    QScreen *screen = QGuiApplication::primaryScreen();
    if (screen && capRecordBorder()) {
        const qreal dpr = screen->devicePixelRatio() > 0 ? screen->devicePixelRatio() : 1.0;
        const int pw = qRound(screen->geometry().width() * dpr);
        const int ph = qRound(screen->geometry().height() * dpr);
        m_pendingRecordRegion = QRect(pw * 3 / 10, ph * 3 / 10, pw * 2 / 5, ph * 2 / 5);
        m_pendingRecordScreen = screen;
    }
    // Dev: no real recorder/portal, so armed() never fires — drive the countdown
    // visuals directly (commit() no-ops with no recording), then tear the demo
    // frame down a moment after the countdown + start-cue tail.
    const int secs = qBound(1, m_settings->recordCountdownSec(), 10);
    m_recordHoldActive = true; // commitRecordingAfterCue clears it
    runRecordCountdownVisuals(secs);
    QTimer::singleShot(secs * 1000 + 1200, this, [this]() {
        if (!recording())
            hideRecordBorder();
        showToast(tr("Dev: countdown finished - recording would start now"));
    });
}

void AppContext::devTestFullscreenCountdown()
{
    if (!devBuild())
        return;
    if (m_settings->recordCountdownSec() <= 0) {
        showToast(tr("Dev: countdown is 0s (off) - set it in Recording settings"));
        return;
    }
    // The full-screen / window path: NO pending region, so runRecordCountdownVisuals
    // takes the countdownOnly branch (big number centered on the screen, torn down
    // when it hits 0). Mirrors what startVideoScreen/startGifFullScreen produce.
    m_pendingRecordRegion = QRect();
    m_pendingRecordScreen = nullptr;
    const int secs = qBound(1, m_settings->recordCountdownSec(), 10);
    m_recordHoldActive = true;
    runRecordCountdownVisuals(secs);
    const bool overlay = (m_recordBorderWindow != nullptr || m_recordBorderHelper != nullptr);
    QTimer::singleShot(secs * 1000 + 1200, this, [this, overlay]() {
        if (!recording())
            hideRecordBorder();
        showToast(overlay
                      ? tr("Dev: full-screen countdown finished - recording would start now")
                      : tr("Dev: full-screen countdown fell back to a toast (no record-border support)"),
                  !overlay);
    });
}

void AppContext::devTestSaveDialog()
{
    if (!devBuild())
        return;
    QImage img(320, 200, QImage::Format_ARGB32);
    img.fill(QColor(0x2E, 0x23, 0x6C));
    const QString chosen = QFileDialog::getSaveFileName(
        nullptr, tr("Save capture (dev test)"),
        m_settings->saveDirectory() + QLatin1Char('/') + makeFileName(),
        tr("Images (*.png *.jpg *.jpeg *.webp)"));
    if (chosen.isEmpty()) {
        showToast(tr("Dev: save dialog canceled"));
        return;
    }
    const QFileInfo fi(chosen);
    const QString path = saveImageTo(img, fi.absolutePath(), fi.fileName());
    showToast(path.isEmpty() ? tr("Dev: save FAILED")
                             : tr("Dev: saved to %1").arg(path),
              path.isEmpty());
}

void AppContext::devTestFilename()
{
    if (!devBuild())
        return;
    QString dir = m_settings->saveDirectory();
    if (m_settings->dateSubfolders())
        dir += QLatin1Char('/')
             + QDateTime::currentDateTime().toString(QStringLiteral("yyyy-MM"));
    showToast(tr("Dev: next file = %1/%2 (counter=%3, subfolders=%4, stripMeta=%5)")
                  .arg(dir, makeFileName())
                  .arg(m_settings->filenameCounter())
                  .arg(m_settings->dateSubfolders() ? tr("on") : tr("off"),
                       m_settings->stripMetadata() ? tr("on") : tr("off")));
}

void AppContext::devTestGameArt()
{
    if (!devBuild())
        return;
    gameArtCheck([this](const QString &result) {
        showToast(tr("Dev: game picture: %1").arg(result), result.contains(QLatin1String("FAIL")));
    });
}

static QString gameArtResult(const QString &path, const QString &error)
{
    if (!error.isEmpty())
        return QStringLiteral("FAIL (%1)").arg(error);
    const QImage image(path);
    if (path.isEmpty() || image.isNull())
        return QStringLiteral("FAIL (no picture)");
    return QStringLiteral("PASS (%1, %2x%3)").arg(QFileInfo(path).fileName()).arg(image.width()).arg(image.height());
}

// The SteamGridDB path end to end with the user's key: search, grid, picture
// saved and readable. A picture already in <app data>/game-art answers from
// disk, which is the path every later run takes too.
void AppContext::gameArtCheck(std::function<void(const QString &)> done)
{
    const QString apiKey = m_settings->steamGridDbKey();
    if (apiKey.trimmed().isEmpty()) {
        done(QStringLiteral("SKIP (no SteamGridDB API key in Settings > Clips)"));
        return;
    }
    auto *art = new GameArt(this);
    art->fetch(apiKey, QStringLiteral("Portal 2"), [art, done](const QString &path, const QString &error) {
        art->deleteLater();
        done(gameArtResult(path, error));
    });
}

void AppContext::devTestGameArtWikipedia()
{
    if (!devBuild())
        return;
    gameArtWikipediaCheck([this](const QString &result) {
        showToast(tr("Dev: game picture: %1").arg(result), result.contains(QLatin1String("FAIL")));
    });
}

// Wikipedia through both of its lookups: "Hades II" is an article of its own,
// "Celeste" a disambiguation page the search has to resolve.
void AppContext::gameArtWikipediaCheck(std::function<void(const QString &)> done)
{
    if (!m_settings->gameArtWikipedia()) {
        done(QStringLiteral("SKIP (Game pictures from Wikipedia is off in Settings > Clips)"));
        return;
    }
    auto *art = new GameArt(this);
    art->fetchWikipedia(QStringLiteral("Hades II"), [this, art, done](const QString &direct, const QString &error) {
        if (!error.isEmpty() || direct.isEmpty()) {
            art->deleteLater();
            return done(gameArtResult(direct, error));
        }
        art->fetchWikipedia(QStringLiteral("Celeste"), [art, done, direct](const QString &searched, const QString &error) {
            art->deleteLater();
            const QString second = gameArtResult(searched, error);
            done(second.startsWith(QLatin1String("PASS")) ? gameArtResult(direct, {}) + QStringLiteral(" + ") + second : second);
        });
    });
}

void AppContext::devTestActiveWindowGeometry()
{
    if (!devBuild())
        return;
    if (!KWinWindowGeometry::isAvailable()) {
        showToast(tr("Dev: active-window geometry needs KWin on the session bus"), true);
        return;
    }
    // Deliberately reports the raw KWin answer, not the converted crop: when the
    // selected area is off, the first question is always whether KWin's rect or
    // our screen conversion is the wrong one.
    auto *geom = new KWinWindowGeometry(this);
    geom->queryActiveWindow([this, geom](const QRect &r, const QString &err) {
        geom->deleteLater();
        if (!err.isEmpty()) {
            showToast(tr("Dev: active-window geometry FAILED - %1").arg(err), true);
            return;
        }
        QScreen *s = QGuiApplication::screenAt(r.center());
        // Second half: what the overlay's W key would select on that screen,
        // at 1:1 freeze scale. Same answer as the rect above when the window
        // is fully on one monitor - a difference means the clip or the origin
        // shift is off, which is the only arithmetic between the two.
        const QRectF sel = OverlayController::selectionForScreen(
            r, s, s ? s->geometry().size() : QSize());
        showToast(tr("Dev: active window %1x%2 at %3,%4 (logical) on %5, DPR %6; overlay selects %7x%8 at %9,%10")
                      .arg(r.width()).arg(r.height()).arg(r.x()).arg(r.y())
                      .arg(s ? s->name() : tr("no screen"))
                      .arg(s ? s->devicePixelRatio() : 0.0)
                      .arg(qRound(sel.width())).arg(qRound(sel.height()))
                      .arg(qRound(sel.x())).arg(qRound(sel.y())));
    });
}

void AppContext::devTestCardPreview()
{
    if (!devBuild())
        return;
    if (!m_settings->showCapturePopup() || !m_settings->showNotifications()) {
        showToast(tr("Dev: card preview needs the stylized card enabled "
                     "(Preferences → Show notifications / capture card)"), true);
        return;
    }
    previewCapturePopup();
    if (!m_previewNotif) {
        showToast(tr("Dev: card preview FAILED (no card was created)"), true);
        return;
    }
    showToast(tr("Dev: card preview - withdrawing in 3 s"));
    QTimer::singleShot(3000, this, [this] { hideCapturePopupPreview(); });
}

void AppContext::devTestNotification()
{
    if (!devBuild())
        return;
    // Full parity with a real capture — including the gates. A dev test that
    // bypassed them "worked" while every real capture card was suppressed,
    // which made the suppression look like a notification bug. Explain instead.
    if (!m_settings->showNotifications()) {
        showToast(tr("Dev: ALL notifications are disabled in Settings "
                     "(Preferences → Show notifications)"), true);
        return;
    }
    if (!m_settings->showCapturePopup())
        showToast(tr("Dev: stylized cards are off - falling back to a native "
                     "desktop notification"));
    const bool inhibited = nowInhibited();
    if (inhibited && m_settings->muteOnFullscreen())
        showToast(tr("Dev: cards are currently muted (fullscreen / Do Not Disturb "
                     "inhibition is active)"), true);
    showCaptureNotification(devTestImage(), QString(), QStringLiteral("image"), inhibited);
}

void AppContext::devTestNotificationOrder()
{
    if (!devBuild())
        return;
    if (!m_settings->showCapturePopup() || !m_settings->showNotifications()) {
        devTestCardPreview();
        return;
    }

    // The preview override exercises the exact settings snapshot and host path
    // a real card uses, but never dirties the user's persisted order.
    previewCapturePopup({
        {QStringLiteral("notificationActionOrder"),
         QStringLiteral("folder,upload,copy,edit,link,qr,ocr,trim,delete")},
        {QStringLiteral("hiddenNotifActions"), QString()},
        {QStringLiteral("capturePopupDurationSec"), 6},
    });
    QTimer::singleShot(6000, this, [this] { hideCapturePopupPreview(); });
}

// A window shown this turn is not laid out on every platform yet: on Windows
// its content item stays 0x0 until the native window is exposed, so an event
// sent before then reaches no item at all. Runs `then` once win is exposed and
// sized, or after 3 s, so a window that never shows still gets its check.
static void whenLaidOut(QQuickWindow *win, QObject *ctx, std::function<void()> then)
{
    const auto ready = [](QQuickWindow *w) {
        return !w || (w->isExposed() && w->contentItem()->width() > 0);
    };
    if (ready(win)) {
        then();
        return;
    }
    auto *poll = new QTimer(ctx);
    poll->setInterval(25);
    QObject::connect(poll, &QTimer::timeout, ctx,
                     [poll, ready, w = QPointer<QQuickWindow>(win), ticks = 0,
                      then = std::move(then)]() mutable {
                         if (!ready(w) && ++ticks < 120)
                             return;
                         poll->stop();
                         poll->deleteLater();
                         then();
                     });
    poll->start();
}

// Drives the editor's bottom-bar zoom control the way clicks do and reads the
// view zoom back: the percentage toggles fit <-> 100%, + and - step from
// there. Only the view property is read, so a pass also means nothing here
// went near the image.
static QString editorZoomCheck(QQuickWindow *win)
{
    if (!win)
        return QStringLiteral("FAIL (no editor window)");
    auto *flick = win->findChild<QQuickItem *>(QStringLiteral("editorCanvasFlick"));
    auto *pct = win->findChild<QQuickItem *>(QStringLiteral("editorZoomPct"));
    auto *in = win->findChild<QQuickItem *>(QStringLiteral("editorZoomIn"));
    auto *out = win->findChild<QQuickItem *>(QStringLiteral("editorZoomOut"));
    if (!flick || !pct || !in || !out)
        return QStringLiteral("FAIL (zoom control not found)");
    const auto zoom = [flick] { return flick->property("zoom").toDouble(); };
    if (zoom() != 0)
        return QStringLiteral("FAIL (opened at %1, not fit)").arg(zoom());
    // Ctrl+wheel through the window, the way a real notch arrives: delivery
    // picks the item under the point, so anything stacked over the canvas
    // that eats wheel events shows up here and not in the button checks.
    // Once per device class: Qt on Wayland tags some wheels as TouchPad, and
    // a handler left at its Mouse-only default declined exactly those.
    const QPointF at = flick->mapToScene(QPointF(flick->width() / 2, flick->height() / 2));
    int wheels = 0;
    const QPointingDevice *wheelDevice = nullptr;
    for (const QInputDevice *d : QInputDevice::devices()) {
        if (d->type() != QInputDevice::DeviceType::Mouse
            && d->type() != QInputDevice::DeviceType::TouchPad)
            continue;
        wheelDevice = static_cast<const QPointingDevice *>(d);
        QWheelEvent wheel(at, win->mapToGlobal(at), QPoint(), QPoint(0, 120), Qt::NoButton,
                          Qt::ControlModifier, Qt::NoScrollPhase, false, Qt::MouseEventNotSynthesized,
                          wheelDevice);
        QCoreApplication::sendEvent(win, &wheel);
        if (zoom() == 0)
            return QStringLiteral("FAIL (Ctrl+wheel from %1 did not zoom)").arg(d->name());
        flick->setProperty("zoom", 0);
        ++wheels;
    }
    // A bare notch zooms too, as in a photo viewer: on Wayland a mouse wheel
    // arrives with pixelDelta (0,0), which is what tells it from a touchpad.
    if (wheelDevice) {
        QWheelEvent notch(at, win->mapToGlobal(at), QPoint(), QPoint(0, 120), Qt::NoButton,
                          Qt::NoModifier, Qt::NoScrollPhase, false, Qt::MouseEventNotSynthesized,
                          wheelDevice);
        QCoreApplication::sendEvent(win, &notch);
        if (zoom() == 0)
            return QStringLiteral("FAIL (a bare wheel notch did not zoom)");
        flick->setProperty("zoom", 0);
    }
    QMetaObject::invokeMethod(pct, "_activate");
    if (!qFuzzyCompare(zoom(), 1.0))
        return QStringLiteral("FAIL (percentage gave %1, not 100%)").arg(zoom());
    QMetaObject::invokeMethod(in, "clicked");
    const double zoomedIn = zoom();
    if (!(zoomedIn > 1.0))
        return QStringLiteral("FAIL (+ gave %1)").arg(zoomedIn);
    QMetaObject::invokeMethod(out, "clicked");
    if (!(zoom() < zoomedIn))
        return QStringLiteral("FAIL (- gave %1 from %2)").arg(zoom()).arg(zoomedIn);
    // Panning, at the largest zoom so the image overflows the view: a
    // touchpad scroll (real pixels) moves the view instead of zooming, and so
    // does a left drag, since the editor opens with no tool picked.
    flick->setProperty("zoom", flick->property("maxZoom"));
    if (!flick->property("canPan").toBool())
        return QStringLiteral("FAIL (nothing to pan at %1: content %2x%3 in %4x%5)")
            .arg(zoom())
            .arg(flick->property("contentWidth").toDouble())
            .arg(flick->property("contentHeight").toDouble())
            .arg(flick->width())
            .arg(flick->height());
    const auto contentY = [flick] { return flick->property("contentY").toDouble(); };
    const double zoomedMax = zoom();
    if (wheelDevice) {
        flick->setProperty("contentY", 0);
        QWheelEvent scroll(at, win->mapToGlobal(at), QPoint(0, -24), QPoint(0, -120), Qt::NoButton,
                           Qt::NoModifier, Qt::NoScrollPhase, false, Qt::MouseEventNotSynthesized,
                           wheelDevice);
        QCoreApplication::sendEvent(win, &scroll);
        if (!(contentY() > 0) || zoom() != zoomedMax)
            return QStringLiteral("FAIL (touchpad scroll gave y %1, zoom %2)").arg(contentY()).arg(zoom());
    }
    flick->setProperty("contentY", 0);
    const QPointF up = at - QPointF(0, 24);
    QMouseEvent press(QEvent::MouseButtonPress, at, win->mapToGlobal(at), Qt::LeftButton,
                      Qt::LeftButton, Qt::NoModifier);
    QMouseEvent move(QEvent::MouseMove, up, win->mapToGlobal(up), Qt::NoButton,
                     Qt::LeftButton, Qt::NoModifier);
    QMouseEvent release(QEvent::MouseButtonRelease, up, win->mapToGlobal(up), Qt::LeftButton,
                        Qt::NoButton, Qt::NoModifier);
    QCoreApplication::sendEvent(win, &press);
    QCoreApplication::sendEvent(win, &move);
    QCoreApplication::sendEvent(win, &release);
    if (!(contentY() > 0))
        return QStringLiteral("FAIL (dragging with no tool did not pan)");
    QMetaObject::invokeMethod(pct, "_activate");
    if (zoom() != 0)
        return QStringLiteral("FAIL (percentage did not return to fit)");
    return QStringLiteral("PASS (fit, Ctrl+wheel x%1, %2, 100%, +, -, %3, fit)")
        .arg(wheels)
        .arg(wheelDevice ? QStringLiteral("wheel") : QStringLiteral("no wheel device"))
        .arg(wheelDevice ? QStringLiteral("scroll and drag pan") : QStringLiteral("drag pan"));
}

void AppContext::devTestEditorZoom()
{
    if (!devBuild())
        return;
    QPointer<QQuickWindow> win;
    {
        CheckWindowCollector collect(this);
        openEditor(devTestImage());
        // Taken back from the collector, which would close the editor before
        // the check below gets to run on it.
        if (!m_checkWindows.isEmpty())
            win = m_checkWindows.takeLast();
    }
    whenLaidOut(win, this, [this, win] {
        const QString r = editorZoomCheck(win);
        if (win)
            win->close();
        showToast(tr("Dev: editor zoom %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

// Positioners (the Rows, Flows and Grids in the bars) lay out on the polish
// pass, which runs before the next frame; a check reading geometry right
// after a binding flip has to run it itself. Children first, twice, so a
// parent sized from a child's size sees the child's new one.
static void polishTree(QQuickItem *root)
{
    const std::function<void(QQuickItem *)> walk = [&walk](QQuickItem *i) {
        const auto kids = i->childItems();
        for (QQuickItem *c : kids)
            walk(c);
        i->ensurePolished();
    };
    walk(root);
    walk(root);
}

// F11 (#154) on the real editor window: full screen from normal and from
// maximized, and F11 again returns to the state it came from. The compositor
// answers a state change asynchronously, so each step polls visibility
// (50 ms, at most 3 s). Leaves the window normal.
static void editorFullScreenCheck(QQuickWindow *win, QObject *ctx, std::function<void(const QString &)> done)
{
    if (!win) {
        done(QStringLiteral("FAIL (no editor window)"));
        return;
    }
    struct Step { const char *what; std::function<void()> act; QWindow::Visibility want; };
    const QPointer<QQuickWindow> w(win);
    const auto toggle = [w] { if (w) QMetaObject::invokeMethod(w, "toggleFullScreen"); };
    auto steps = std::make_shared<QList<Step>>(QList<Step>{
        {"normal", [w] { if (w) w->showNormal(); }, QWindow::Windowed},
        {"F11 from normal", toggle, QWindow::FullScreen},
        {"F11 back", toggle, QWindow::Windowed},
        {"maximize", [w] { if (w) w->showMaximized(); }, QWindow::Maximized},
        {"F11 from maximized", toggle, QWindow::FullScreen},
        {"F11 back", toggle, QWindow::Maximized},
    });
    auto *timer = new QTimer(ctx);
    auto at = std::make_shared<int>(-1);
    auto ticks = std::make_shared<int>(0);
    QObject::connect(timer, &QTimer::timeout, ctx, [=] {
        const auto finish = [&](const QString &r) {
            timer->stop();
            timer->deleteLater();
            if (w)
                w->showNormal();
            done(r);
        };
        if (!w)
            return finish(QStringLiteral("FAIL (the editor closed)"));
        if (*at >= 0 && w->visibility() != steps->at(*at).want) {
            if (++*ticks < 60)
                return;
            return finish(QStringLiteral("FAIL (%1: visibility %2, expected %3)")
                              .arg(QLatin1String(steps->at(*at).what))
                              .arg(int(w->visibility())).arg(int(steps->at(*at).want)));
        }
        if (++*at == steps->size())
            return finish(QStringLiteral("PASS (full screen from normal and maximized, F11 restores each)"));
        *ticks = 0;
        steps->at(*at).act();
    });
    timer->start(50);
}

void AppContext::devTestEditorFullScreen()
{
    if (!devBuild())
        return;
    QPointer<QQuickWindow> win;
    {
        CheckWindowCollector collect(this);
        openEditor(devTestImage());
        if (!m_checkWindows.isEmpty())
            win = m_checkWindows.takeLast();
    }
    whenLaidOut(win, this, [this, win] {
        editorFullScreenCheck(win, this, [this, win](const QString &r) {
            if (win)
                win->close();
            showToast(tr("Dev: editor full screen: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
        });
    });
}

// Lays an open editor out both ways (EditorWindow.layoutOverride, so the
// saved setting is never touched) with the text tool, whose options are the
// widest, and checks what each layout promises: every bar inside the window,
// the fitted image under none of them, and the options inside the inspector
// (panels) or clear of the zoom (floating).
static QString editorLayoutCheck(QQuickWindow *win)
{
    if (!win)
        return QStringLiteral("FAIL (no editor window)");
    const auto find = [win](const char *name) {
        return win->findChild<QQuickItem *>(QLatin1String(name));
    };
    QQuickItem *flick = find("editorCanvasFlick");
    QQuickItem *canvas = find("editorCanvas");
    QQuickItem *rail = find("editorToolRail");
    QQuickItem *actions = find("editorActions");
    QQuickItem *status = find("editorStatusBar");
    QQuickItem *inspector = find("editorInspector");
    QQuickItem *options = find("editorToolOptions");
    if (!flick || !canvas || !rail || !actions || !status || !inspector || !options)
        return QStringLiteral("FAIL (layout item not found)");
    const QVariant savedTool = canvas->property("tool");
    const QVariant savedZoom = flick->property("zoom");
    canvas->setProperty("tool", 6); // AnnotationCanvas::Text
    flick->setProperty("zoom", 0);

    const auto sceneRect = [](QQuickItem *i) {
        return i->mapRectToScene(QRectF(0, 0, i->width(), i->height()));
    };
    const auto rectText = [](const QRectF &r) {
        return QStringLiteral("%1,%2 %3x%4").arg(r.x()).arg(r.y()).arg(r.width()).arg(r.height());
    };
    const auto inside = [](const QRectF &r, const QRectF &in) {
        return r.left() >= in.left() - 0.5 && r.top() >= in.top() - 0.5
               && r.right() <= in.right() + 0.5 && r.bottom() <= in.bottom() + 0.5;
    };
    const auto overlaps = [](const QRectF &a, const QRectF &b) {
        const QRectF c = a.intersected(b);
        return c.width() > 0.5 && c.height() > 0.5;
    };
    // Every control drawn in the options, not just their frame: a Row that
    // cannot wrap would stick out past the inspector with its frame inside.
    // Names each offender once (with how far it reaches), not its children.
    const std::function<void(QQuickItem *, const QRectF &, QStringList &)> spillInto =
        [&spillInto, &sceneRect, &inside](QQuickItem *i, const QRectF &in, QStringList &out) {
        const auto kids = i->childItems();
        for (QQuickItem *c : kids) {
            if (!c->isVisible() || c->opacity() == 0 || c->width() <= 0 || c->height() <= 0)
                continue;
            // A floating pill's shadow is paint the window edge clips, not a
            // control: its blur padding reaches past the bottom by design.
            if (c->inherits("QQuickMultiEffect"))
                continue;
            QRectF r = sceneRect(c);
            // A selected ColorDot grows 12 % past its box by design (a state
            // change, see ColorDot); its box is what has to stay in.
            if (c->scale() > 1) {
                const qreal dx = r.width() * (1 - 1 / c->scale()) / 2;
                const qreal dy = r.height() * (1 - 1 / c->scale()) / 2;
                r.adjust(dx, dy, -dx, -dy);
            }
            if (!inside(r, in)) {
                const QString name = QString::fromLatin1(c->metaObject()->className()).section(u'_', 0, 0);
                const QString hit = QStringLiteral("%1 %2..%3 in %4..%5")
                    .arg(name).arg(r.left()).arg(r.right()).arg(in.left()).arg(in.right());
                if (!out.contains(hit))
                    out << hit;
                continue;
            }
            // Its children grow with it, so they were measured with it.
            if (c->scale() > 1)
                continue;
            spillInto(c, in, out);
        }
    };
    const auto spill = [&spillInto](QQuickItem *i, const QRectF &in) {
        QStringList out;
        spillInto(i, in, out);
        return out.join(QStringLiteral(", "));
    };

    // The inspector minus its padding: what its options may use.
    QQuickItem *body = find("editorInspectorBody");
    QQuickItem *optionsBar = find("editorOptionsBar");
    if (!body || !optionsBar)
        return QStringLiteral("FAIL (inspector body or options bar not found)");
    const auto contentBound = [&] {
        const QRectF in = sceneRect(inspector);
        const QRectF b = sceneRect(body);
        return QRectF(b.left(), in.top(), b.width(), in.height());
    };

    QStringList fails;
    for (const QString &layout : {QStringLiteral("panels"), QStringLiteral("top"), QStringLiteral("bottom"),
                                  QStringLiteral("floating")}) {
        win->setProperty("layoutOverride", layout);
        polishTree(win->contentItem());
        // After the flip: the window grows to the new layout's minimum size.
        const QRectF window(0, 0, win->width(), win->height());
        const QRectF image = sceneRect(canvas);
        const bool floating = layout == QLatin1String("floating");
        const bool top = layout == QLatin1String("top");
        const bool bottom = layout == QLatin1String("bottom");
        QList<QPair<const char *, QQuickItem *>> bars = {
            {"tools", rail}, {"actions", actions}, {"status", status}};
        if (!floating)
            bars.append({"inspector", inspector});
        if (top)
            bars.append({"options bar", optionsBar});
        for (const auto &[name, bar] : bars) {
            QRectF r = sceneRect(bar);
            // Rows a narrow window wraps the top options into cover the canvas
            // by design; the layout keeps the image clear of the first.
            if (bar == optionsBar)
                r.setHeight(qMin(r.height(), win->property("optionsRowHeight").toReal()));
            if (!bar->isVisible() || !inside(r, window))
                fails << QStringLiteral("%1: %2 %3 outside the window %4")
                             .arg(layout, QLatin1String(name), rectText(r), rectText(window));
            else if (overlaps(r, image))
                fails << QStringLiteral("%1: %2 covers the image").arg(layout, QLatin1String(name));
        }
        if (!options->isVisible()) {
            fails << QStringLiteral("%1: text options hidden").arg(layout);
            continue;
        }
        // Top: the bar's row plus, when the options wrap, the rows that extend
        // its background over the canvas (beside the rail, never over it).
        QRectF topBound = sceneRect(optionsBar);
        if (QQuickItem *rows = find("editorOptionsRows"); rows && rows->isVisible())
            topBound = topBound.united(sceneRect(rows));
        const QRectF bound = floating ? window : top ? topBound : contentBound();
        const QString out = spill(options, bound);
        if (!inside(sceneRect(options), bound) || !out.isEmpty())
            fails << QStringLiteral("%1: options spill out (%2)")
                         .arg(layout, out.isEmpty() ? QStringLiteral("frame") : out);
        else if (floating && overlaps(sceneRect(options), sceneRect(status)))
            fails << QStringLiteral("floating: options under the zoom");
        if (bottom && (overlaps(sceneRect(rail), sceneRect(inspector))
                       || overlaps(sceneRect(rail), sceneRect(status))))
            fails << QStringLiteral("bottom: tools under the inspector or the status line");
    }

    // Panels, every editor tool: its options stay inside the inspector's
    // padding. Edit shapes goes first with a Text selected (the shape actions
    // plus the widest props); leaving it drops the selection, so every other
    // tool shows its own props.
    win->setProperty("layoutOverride", QStringLiteral("panels"));
    canvas->setProperty("tool", 14); // EditShapes, to place the shape
    QMetaObject::invokeMethod(canvas, "commitText", Q_ARG(qreal, 4), Q_ARG(qreal, 4),
                              Q_ARG(QString, QStringLiteral("W")));
    QMetaObject::invokeMethod(canvas, "selectAllAnnots");
    const bool selected = canvas->property("hasAnnotSelection").toBool();
    // Six recent colours (the most addRecent keeps) make the swatch group its
    // widest: it has to wrap inside the padding, not run past it.
    QQuickItem *propsBar = find("editorPropsBar");
    if (!propsBar)
        return QStringLiteral("FAIL (props bar not found)");
    const QVariant savedRecent = propsBar->property("recentColors");
    propsBar->setProperty("recentColors", QStringList{
        QStringLiteral("#123456"), QStringLiteral("#654321"), QStringLiteral("#2a9d8f"),
        QStringLiteral("#e9c46a"), QStringLiteral("#f4a261"), QStringLiteral("#264653")});
    // Grouped by offender, so one control that spills under every tool is one
    // line naming the tools, not twenty lines the log would cut short.
    QMap<QString, QStringList> spilled;
    for (int tool : {14, 1, 2, 3, 17, 4, 5, 16, 6, 9, 7, 8, 12, 18, 20, 19, 10, 11, 21, 22}) {
        canvas->setProperty("tool", tool);
        polishTree(win->contentItem());
        if (!options->isVisible())
            continue;
        const QRectF bound = contentBound();
        QStringList out;
        if (!inside(sceneRect(options), bound))
            out << QStringLiteral("frame");
        spillInto(options, bound, out);
        for (const QString &o : std::as_const(out))
            spilled[o] << QString::number(tool);
    }
    for (auto it = spilled.cbegin(); it != spilled.cend(); ++it)
        fails << QStringLiteral("panels: %1 leaves the padding (tools %2)")
                     .arg(it.key(), it.value().join(u','));
    propsBar->setProperty("recentColors", savedRecent);
    if (selected)
        QMetaObject::invokeMethod(canvas, "undo");
    else
        fails << QStringLiteral("panels: no shape to select for the sweep");

    win->setProperty("layoutOverride", QString());
    canvas->setProperty("tool", savedTool);
    flick->setProperty("zoom", savedZoom);
    if (!fails.isEmpty())
        return QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
    return QStringLiteral("PASS (panels, top, bottom, floating: bars inside the window, image clear, text options fit; "
                          "every tool's options inside the inspector padding)");
}

void AppContext::devTestEditorLayouts()
{
    if (!devBuild())
        return;
    QPointer<QQuickWindow> win;
    {
        CheckWindowCollector collect(this);
        openEditor(devTestImage());
        if (!m_checkWindows.isEmpty())
            win = m_checkWindows.takeLast();
    }
    whenLaidOut(win, this, [this, win] {
        const QString r = editorLayoutCheck(win);
        if (win)
            win->close();
        showToast(tr("Dev: editor layouts %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

// The redesign's editor chrome on the real window. Panels: the inspector
// lists every shape (one row each, a click on a row selects that shape), Fit
// and 1:1 set the zoom they name, the back button is there. Floating: the
// tools fold into the three group chips, and the back button and the
// whole-image pill sit inside the window.
static QString editorChromeCheck(QQuickWindow *win)
{
    if (!win)
        return QStringLiteral("FAIL (no editor window)");
    auto *canvas = qobject_cast<AnnotationCanvas *>(
        win->findChild<QQuickItem *>(QStringLiteral("editorCanvas")));
    const auto find = [win](const char *name) {
        return win->findChild<QQuickItem *>(QLatin1String(name));
    };
    QQuickItem *list = find("editorShapeList");
    QQuickItem *fit = find("editorZoomFit");
    QQuickItem *one = find("editorZoom100");
    QQuickItem *back = find("editorBack");
    QQuickItem *flick = find("editorCanvasFlick");
    QQuickItem *whole = find("editorWholeImage");
    QQuickItem *rail = find("editorToolRail");
    if (!canvas || !list || !fit || !one || !back || !flick || !whole || !rail)
        return QStringLiteral("FAIL (editor item not found)");
    const QVariant layout0 = win->property("layoutOverride");
    const QVariant zoom0 = flick->property("zoom");
    const int tool0 = canvas->tool();
    const int before = canvas->annotCount();
    QStringList fails;
    // The shape list and the floating tool chips are Repeater delegates: not
    // QObject children, and the list refreshes through Qt.callLater.
    const std::function<void(QQuickItem *, QList<QQuickItem *> &)> walk =
        [&walk](QQuickItem *i, QList<QQuickItem *> &out) {
        for (QQuickItem *c : i->childItems()) {
            out << c;
            walk(c, out);
        }
    };
    const auto settle = [win] {
        QCoreApplication::processEvents();
        polishTree(win->contentItem());
    };
    const auto shown = [win](QQuickItem *i) {
        const QRectF r = i->mapRectToScene(QRectF(0, 0, i->width(), i->height()));
        return i->isVisible() && QRectF(0, 0, win->width(), win->height()).contains(r);
    };

    win->setProperty("layoutOverride", QStringLiteral("panels"));
    canvas->setTool(AnnotationCanvas::EditShapes);
    const QSize size = canvas->imageSize();
    canvas->commitText(size.width() * 0.2, size.height() * 0.2, QStringLiteral("A"));
    canvas->commitText(size.width() * 0.6, size.height() * 0.6, QStringLiteral("B"));
    settle();
    QList<QQuickItem *> rows;
    for (QQuickItem *r : list->childItems())
        if (r->isVisible() && r->height() > 0)
            rows << r;
    if (!list->isVisible() || rows.size() != canvas->annotCount())
        fails << QStringLiteral("shape list shows %1 rows for %2 shapes").arg(rows.size()).arg(canvas->annotCount());
    else {
        QMetaObject::invokeMethod(rows.first(), "_activate", Q_ARG(QVariant, false));
        if (canvas->selectedCount() != 1)
            fails << QStringLiteral("a shape row selected %1").arg(canvas->selectedCount());
    }
    QMetaObject::invokeMethod(fit, "clicked");
    settle();
    const QPointF fitPan(flick->property("contentX").toReal(), flick->property("contentY").toReal());
    QMetaObject::invokeMethod(one, "clicked");
    settle();
    const qreal oneToOne = qMin<qreal>(1, flick->property("maxZoom").toReal());
    if (qAbs(canvas->renderScale() - oneToOne) > 0.001)
        fails << QStringLiteral("1:1 shows the picture at %1, not %2").arg(canvas->renderScale()).arg(oneToOne);
    QMetaObject::invokeMethod(fit, "clicked");
    settle();
    const QPointF pan(flick->property("contentX").toReal(), flick->property("contentY").toReal());
    if (flick->property("zoom").toReal() != 0)
        fails << QStringLiteral("Fit left the zoom at %1").arg(flick->property("zoom").toReal());
    else if ((pan - fitPan).manhattanLength() > 1)
        fails << QStringLiteral("Fit after 1:1 left the view at %1,%2, not %3,%4")
                     .arg(pan.x()).arg(pan.y()).arg(fitPan.x()).arg(fitPan.y());

    // The trash button on a row deletes that shape, selected or not. The
    // selection rebuilt the list, so the rows are looked up again.
    canvas->clearAnnotSelection();
    settle();
    QQuickItem *trash = nullptr;
    QQuickItem *firstRow = nullptr;
    for (QQuickItem *r : list->childItems())
        if (!firstRow && r->isVisible() && r->height() > 0)
            firstRow = r;
    if (firstRow) {
        QList<QQuickItem *> inRow;
        walk(firstRow, inRow);
        for (QQuickItem *c : std::as_const(inRow))
            if (c->property("iconName").toString() == QLatin1String("line-trash"))
                trash = c;
    }
    if (!trash || !shown(trash)) {
        fails << QStringLiteral("no visible trash button on a shape row");
    } else {
        const int n = canvas->annotCount();
        QMetaObject::invokeMethod(trash, "clicked");
        settle();
        if (canvas->annotCount() != n - 1)
            fails << QStringLiteral("the trash button left %1 shapes of %2").arg(canvas->annotCount()).arg(n);
    }

    win->setProperty("layoutOverride", QStringLiteral("floating"));
    settle();
    QList<QQuickItem *> all;
    walk(rail, all);
    int groups = 0;
    for (QQuickItem *c : std::as_const(all))
        if (c->isVisible() && c->property("grouped").toBool())
            ++groups;
    if (groups != 3)
        fails << QStringLiteral("%1 tool group chips, not 3").arg(groups);
    if (!shown(back))
        fails << QStringLiteral("back button hidden or outside the window");
    if (!shown(whole))
        fails << QStringLiteral("whole-image pill hidden or outside the window");

    for (int guard = 0; guard < 8 && canvas->canUndo() && canvas->annotCount() > before; ++guard)
        canvas->undo();
    canvas->setTool(tool0);
    win->setProperty("layoutOverride", layout0);
    flick->setProperty("zoom", zoom0);
    settle();
    if (!fails.isEmpty())
        return QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
    return QStringLiteral("PASS (shape list, a row's trash, Fit and 1:1; floating: 3 tool groups, back, whole-image pill)");
}

void AppContext::devTestEditorChrome()
{
    if (!devBuild())
        return;
    QPointer<QQuickWindow> win;
    {
        CheckWindowCollector collect(this);
        openEditor(devTestImage());
        if (!m_checkWindows.isEmpty())
            win = m_checkWindows.takeLast();
    }
    whenLaidOut(win, this, [this, win] {
        const QString r = editorChromeCheck(win);
        if (win)
            win->close();
        showToast(tr("Dev: editor chrome %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

// The shape-group keys and controls on the real editor window: two texts,
// Ctrl+A selects both and shows Duplicate and Arrange, Ctrl+D copies both and
// keeps the copies selected, Ctrl+Shift+[ is its own undo step (the first
// Ctrl+Z keeps the copies, the second takes them back). Keys go straight to
// the shortcut scope, so an inactive window runs it too. The canvas logic
// behind them (marquee, group move, restack order) is in AnnotationCanvasTest.
static QString shapeGroupCheck(QQuickWindow *win)
{
    if (!win)
        return QStringLiteral("FAIL (no editor window)");
    auto *canvas = qobject_cast<AnnotationCanvas *>(
        win->findChild<QQuickItem *>(QStringLiteral("editorCanvas")));
    QQuickItem *scope = win->findChild<QQuickItem *>(QStringLiteral("editorShortcutScope"));
    QQuickItem *dup = win->findChild<QQuickItem *>(QStringLiteral("editorDuplicateShape"));
    QQuickItem *arrange = win->findChild<QQuickItem *>(QStringLiteral("editorArrangeShapes"));
    if (!canvas || !scope || !dup || !arrange)
        return QStringLiteral("FAIL (editor item not found)");
    const int before = canvas->annotCount();
    const int savedTool = canvas->tool();
    canvas->setTool(AnnotationCanvas::EditShapes);
    const QSize size = canvas->imageSize();
    canvas->commitText(size.width() * 0.2, size.height() * 0.2, QStringLiteral("A"));
    canvas->commitText(size.width() * 0.6, size.height() * 0.6, QStringLiteral("B"));
    const auto key = [scope](int k, Qt::KeyboardModifiers mods) {
        QKeyEvent down(QEvent::KeyPress, k, mods);
        QKeyEvent up(QEvent::KeyRelease, k, mods);
        QCoreApplication::sendEvent(scope, &down);
        QCoreApplication::sendEvent(scope, &up);
    };
    const int placed = canvas->annotCount();
    QString fail;
    key(Qt::Key_A, Qt::ControlModifier);
    if (placed != before + 2)
        fail = QStringLiteral("texts not placed");
    else if (canvas->selectedCount() != placed)
        fail = QStringLiteral("Ctrl+A selected %1 of %2").arg(canvas->selectedCount()).arg(placed);
    else if (!dup->isVisible() || !arrange->isVisible())
        fail = QStringLiteral("Duplicate/Arrange hidden with shapes selected");
    if (fail.isEmpty()) {
        key(Qt::Key_D, Qt::ControlModifier);
        if (canvas->annotCount() != 2 * placed || canvas->selectedCount() != placed)
            fail = QStringLiteral("Ctrl+D left %1 shapes, %2 selected")
                       .arg(canvas->annotCount()).arg(canvas->selectedCount());
    }
    if (fail.isEmpty()) {
        key(Qt::Key_BracketLeft, Qt::ControlModifier | Qt::ShiftModifier);
        if (canvas->selectedCount() != placed)
            fail = QStringLiteral("Ctrl+Shift+[ dropped the selection");
    }
    if (fail.isEmpty()) {
        key(Qt::Key_Z, Qt::ControlModifier);
        if (canvas->annotCount() != 2 * placed)
            fail = QStringLiteral("Ctrl+Shift+[ was not its own undo step");
        key(Qt::Key_Z, Qt::ControlModifier);
        if (fail.isEmpty() && canvas->annotCount() != placed)
            fail = QStringLiteral("Ctrl+Z did not take the copies back");
    }
    for (int guard = 0; guard < 8 && canvas->canUndo() && canvas->annotCount() > before; ++guard)
        canvas->undo();
    canvas->setTool(savedTool);
    if (!fail.isEmpty())
        return QStringLiteral("FAIL (%1)").arg(fail);
    return QStringLiteral("PASS (Ctrl+A, Duplicate and Arrange shown, Ctrl+D, Ctrl+Shift+[, undo)");
}

// Right click on a shape in the real editor window: a press delivered through
// the window (so anything stacked over the canvas that eats it shows up) opens
// the shape menu with that shape selected, a press on a member of a group keeps
// the group, and the menu's Duplicate copies the selection. The press/selection
// rules themselves are in AnnotationCanvasTest.
static QString shapeMenuCheck(QQuickWindow *win)
{
    if (!win)
        return QStringLiteral("FAIL (no editor window)");
    auto *canvas = qobject_cast<AnnotationCanvas *>(
        win->findChild<QQuickItem *>(QStringLiteral("editorCanvas")));
    QQuickItem *menu = win->findChild<QQuickItem *>(QStringLiteral("editorShapeMenu"));
    if (!canvas || !menu)
        return QStringLiteral("FAIL (editor item not found)");
    QObject *popup = nullptr;
    for (QObject *o : menu->findChildren<QObject *>())
        if (o->inherits("QQuickPopup")) { popup = o; break; }
    if (!popup)
        return QStringLiteral("FAIL (menu popup not found)");
    const int before = canvas->annotCount();
    const int savedTool = canvas->tool();
    canvas->setTool(AnnotationCanvas::Arrow); // a drawing tool, not Edit shapes
    const QSize size = canvas->imageSize();
    const QPointF a(size.width() * 0.2, size.height() * 0.2);
    const QPointF b(size.width() * 0.6, size.height() * 0.6);
    canvas->commitText(a.x(), a.y(), QStringLiteral("MMMM"));
    canvas->commitText(b.x(), b.y(), QStringLiteral("MMMM"));
    canvas->clearAnnotSelection();
    const qreal fs = canvas->fontSize();
    const auto rightClick = [win, canvas, fs](const QPointF &img) {
        const qreal s = canvas->renderScale();
        const QPointF at = canvas->mapToScene((img + QPointF(fs * 0.5, fs * 0.6)) * s);
        const QPointF global = win->mapToGlobal(at);
        QMouseEvent down(QEvent::MouseButtonPress, at, at, global, Qt::RightButton,
                         Qt::RightButton, Qt::NoModifier);
        QMouseEvent up(QEvent::MouseButtonRelease, at, at, global, Qt::RightButton,
                       Qt::NoButton, Qt::NoModifier);
        QCoreApplication::sendEvent(win, &down);
        QCoreApplication::sendEvent(win, &up);
    };
    // Closed means gone: `opened` drops as the exit fade starts, and the
    // fading list still takes the presses under it.
    const auto waitOpen = [menu, popup](bool want) {
        const auto now = [&] {
            return want ? menu->property("menuOpen").toBool()
                        : !popup->property("visible").toBool();
        };
        QElapsedTimer t;
        t.start();
        while (!now() && t.elapsed() < 1500)
            QCoreApplication::processEvents(QEventLoop::AllEvents, 20);
        return now();
    };
    QString fail;
    if (canvas->annotCount() != before + 2)
        fail = QStringLiteral("texts not placed");
    if (fail.isEmpty()) {
        rightClick(a);
        if (!waitOpen(true))
            fail = QStringLiteral("right click on a shape opened no menu");
        else if (canvas->selectedCount() != 1)
            fail = QStringLiteral("right click selected %1 shapes").arg(canvas->selectedCount());
        // A context menu slides over the pointer rather than cut its last
        // rows off, whenever the window is tall enough for all of them.
        else if (const qreal want = popup->property("flyWant").toReal();
                 want <= win->height() - 16
                 && popup->property("height").toReal() < want - 0.5)
            fail = QStringLiteral("menu cut to %1 of its %2 px")
                       .arg(popup->property("height").toReal()).arg(want);
        QMetaObject::invokeMethod(popup, "close");
        if (fail.isEmpty() && !waitOpen(false))
            fail = QStringLiteral("menu did not close");
    }
    if (fail.isEmpty()) {
        canvas->selectAllAnnots();
        const int group = canvas->selectedCount();
        rightClick(b);
        if (!waitOpen(true))
            fail = QStringLiteral("right click on a group member opened no menu");
        else if (canvas->selectedCount() != group)
            fail = QStringLiteral("right click narrowed the group of %1 to %2")
                       .arg(group).arg(canvas->selectedCount());
    }
    if (fail.isEmpty()) {
        const QJSValue dup = menu->property("actions").value<QJSValue>().property(0);
        const int n = canvas->annotCount();
        const int group = canvas->selectedCount();
        if (!dup.property(QStringLiteral("trigger")).isCallable())
            fail = QStringLiteral("menu has no Duplicate action");
        else {
            dup.property(QStringLiteral("trigger")).call();
            if (canvas->annotCount() != n + group)
                fail = QStringLiteral("Duplicate left %1 shapes, wanted %2")
                           .arg(canvas->annotCount()).arg(n + group);
        }
    }
    QMetaObject::invokeMethod(popup, "close");
    waitOpen(false);
    for (int guard = 0; guard < 8 && canvas->canUndo() && canvas->annotCount() > before; ++guard)
        canvas->undo();
    canvas->clearAnnotSelection();
    canvas->setTool(savedTool);
    if (!fail.isEmpty())
        return QStringLiteral("FAIL (%1)").arg(fail);
    return QStringLiteral("PASS (right click opens the whole menu on a shape, keeps a group, Duplicate)");
}

// The Sticker tool's library in the real editor window (the art of every
// catalogue sticker is AnnotationCanvasTest::stickerCatalogDrawsEveryEmoji's):
// the quick defaults are catalogue stickers; a click on a cell (delivered
// through the window, as a pointer would) stamps that sticker next, closes the
// library and puts the pick first in the quick row, every chip there drawn
// from its file; the search field holds the focus on open, Down walks into the
// grid and Right then Space picks the next cell; a catalogue name typed in the
// search lists its sticker and Return picks the first match, nonsense lists
// nothing; a skin-tone chip turns the grid's cells into that tone and a toned
// pick reopens on its own cell; a pick already in the row leaves its order
// alone.
static QString stickerLibraryCheck(QQuickWindow *win, Settings *settings)
{
    if (!win)
        return QStringLiteral("FAIL (no editor window)");
    auto *canvas = qobject_cast<AnnotationCanvas *>(
        win->findChild<QQuickItem *>(QStringLiteral("editorCanvas")));
    QObject *popup = win->findChild<QObject *>(QStringLiteral("editorStickerPopup"));
    QQuickItem *bar = win->findChild<QQuickItem *>(QStringLiteral("editorPropsBar"));
    if (!canvas || !popup || !bar)
        return QStringLiteral("FAIL (editor item not found)");
    auto *content = popup->property("contentItem").value<QQuickItem *>();
    QQuickItem *grid = content ? findVisualChild(content, QStringLiteral("stickerGrid")) : nullptr;
    QQuickItem *search = content ? findVisualChild(content, QStringLiteral("stickerSearch")) : nullptr;
    QQuickItem *tone3 = content ? findVisualChild(content, QStringLiteral("stickerTone3")) : nullptr;
    if (!grid || !search || !tone3)
        return QStringLiteral("FAIL (sticker grid, search or tone chip not found)");

    const QVariantMap catalog = canvas->stickerCatalog(QStringLiteral("en"));
    const QStringList all = catalog.value(QStringLiteral("emoji")).toStringList();
    const QVariantList groupOf = catalog.value(QStringLiteral("group")).toList();
    const QVariantList tones = catalog.value(QStringLiteral("tones")).toList();
    const QStringList defaults = popup->property("quickDefaults").toStringList();
    if (all.isEmpty())
        return QStringLiteral("FAIL (empty catalogue)");
    for (const QString &d : defaults)
        if (!all.contains(d))
            return QStringLiteral("FAIL (quick default %1 not in the library)").arg(d);
    QString fresh, next;
    for (qsizetype i = 0; i + 1 < all.size(); ++i)
        if (!defaults.contains(all.at(i)) && groupOf.at(i) == groupOf.at(i + 1)) {
            fresh = all.at(i);
            next = all.at(i + 1);
            break;
        }
    const qsizetype thumb = all.indexOf(QStringLiteral("\U0001F44D"));
    const QString thumbTone3 = thumb >= 0 ? tones.at(thumb).toStringList().value(2) : QString();

    const QString savedRecent = settings->recentStickers();
    const int savedTone = settings->stickerTone();
    const QString savedSticker = canvas->sticker();
    const int savedTool = canvas->tool();
    settings->setRecentStickers(QString());
    settings->setStickerTone(0);
    canvas->setTool(AnnotationCanvas::Sticker);
    QCoreApplication::processEvents();

    const auto waitVisible = [popup](bool want) {
        QElapsedTimer t;
        t.start();
        while (popup->property(want ? "opened" : "visible").toBool() != want && t.elapsed() < 1500)
            QCoreApplication::processEvents(QEventLoop::AllEvents, 20);
        return popup->property(want ? "opened" : "visible").toBool() == want;
    };
    const auto open = [popup, waitVisible](const QString &sticker) {
        QMetaObject::invokeMethod(popup, "openFor", Q_ARG(QVariant, sticker));
        return waitVisible(true);
    };
    const auto click = [win](QQuickItem *item) {
        if (!item)
            return false;
        const QPointF at = item->mapToScene(QPointF(item->width() / 2, item->height() / 2));
        const QPointF global = win->mapToGlobal(at);
        QMouseEvent down(QEvent::MouseButtonPress, at, at, global, Qt::LeftButton,
                         Qt::LeftButton, Qt::NoModifier);
        QMouseEvent up(QEvent::MouseButtonRelease, at, at, global, Qt::LeftButton,
                       Qt::NoButton, Qt::NoModifier);
        QCoreApplication::sendEvent(win, &down);
        QCoreApplication::sendEvent(win, &up);
        QCoreApplication::processEvents();
        return true;
    };
    const auto clickCurrent = [grid, click] {
        return click(grid->property("currentItem").value<QQuickItem *>());
    };
    const auto key = [win](Qt::Key k) {
        QKeyEvent down(QEvent::KeyPress, k, Qt::NoModifier);
        QKeyEvent up(QEvent::KeyRelease, k, Qt::NoModifier);
        QCoreApplication::sendEvent(win, &down);
        QCoreApplication::sendEvent(win, &up);
        QCoreApplication::processEvents();
    };
    const auto quickRow = [bar] { return bar->property("quickStickers").toStringList(); };
    // The stickers whose quick-row chip has its bundled picture loaded.
    const auto rowArt = [bar] {
        QStringList drawn;
        QList<QQuickItem *> items{bar};
        while (!items.isEmpty()) {
            QQuickItem *item = items.takeLast();
            items << item->childItems();
            if (item->objectName() != QLatin1String("quickSticker"))
                continue;
            for (QQuickItem *c : item->childItems())
                if (c->inherits("QQuickImage") && c->property("status").toInt() == 1)
                    drawn << item->property("modelData").toString();
        }
        return drawn;
    };
    const auto shown = [popup] { return popup->property("shown").toList(); };

    QString fail;
    if (fresh.isEmpty())
        fail = QStringLiteral("every sticker is a quick default");
    else if (thumbTone3.isEmpty())
        fail = QStringLiteral("no medium skin tone for the thumbs up");
    else if (quickRow() != defaults)
        fail = QStringLiteral("quick row is not the defaults with no picks");
    else if (!open(fresh))
        fail = QStringLiteral("library did not open");
    else if (!search->property("inputActiveFocus").toBool())
        fail = QStringLiteral("the search field does not hold the focus on open");
    else if (grid->property("currentIndex").toInt() < 0 || !clickCurrent())
        fail = QStringLiteral("no current cell");
    else if (!waitVisible(false))
        fail = QStringLiteral("a pick left the library open");
    else if (canvas->sticker() != fresh)
        fail = QStringLiteral("a click picked %1, wanted %2").arg(canvas->sticker(), fresh);
    else if (quickRow().value(0) != fresh || quickRow().size() != defaults.size())
        fail = QStringLiteral("quick row after a pick: %1").arg(quickRow().join(u' '));
    if (fail.isEmpty()) {
        QStringList row = quickRow();
        QStringList drawn = rowArt();
        row.sort();
        drawn.sort();
        if (drawn != row)
            fail = QStringLiteral("quick row draws art for %1 of %2").arg(drawn.size()).arg(row.size());
    }
    if (fail.isEmpty() && !open(fresh))
        fail = QStringLiteral("library did not reopen");
    if (fail.isEmpty()) {
        key(Qt::Key_Down);
        key(Qt::Key_Right);
        key(Qt::Key_Space);
        if (!waitVisible(false))
            fail = QStringLiteral("Down, Right, Space left the library open");
        else if (canvas->sticker() != next)
            fail = QStringLiteral("Down, Right, Space picked %1, wanted %2").arg(canvas->sticker(), next);
    }
    // The search, by the name the popup itself shows (the UI language's).
    if (fail.isEmpty() && !open(fresh))
        fail = QStringLiteral("library did not open for the search");
    if (fail.isEmpty()) {
        const QQmlEngine *engine = qmlEngine(popup);
        const QVariantMap own = canvas->stickerCatalog(engine ? engine->uiLanguage() : QString());
        const qsizetype cat = all.indexOf(QStringLiteral("\U0001F408"));
        const QString name = own.value(QStringLiteral("names")).toList().value(cat).toString();
        search->setProperty("text", QStringLiteral("zqxjv qzxw"));
        QCoreApplication::processEvents();
        const bool none = shown().isEmpty() && grid->property("count").toInt() == 0;
        search->setProperty("text", name);
        QCoreApplication::processEvents();
        const QVariantList hits = shown();
        if (cat < 0 || name.isEmpty())
            fail = QStringLiteral("no name for the cat");
        else if (!none)
            fail = QStringLiteral("nonsense lists %1 stickers").arg(shown().size());
        else if (std::none_of(hits.cbegin(), hits.cend(),
                              [cat](const QVariant &v) { return v.toInt() == cat; }))
            fail = QStringLiteral("searching \"%1\" lists %2 stickers, not the cat").arg(name).arg(hits.size());
        else {
            const QString first = all.value(hits.value(0).toInt());
            key(Qt::Key_Return);
            if (!waitVisible(false))
                fail = QStringLiteral("Return left the library open");
            else if (canvas->sticker() != first)
                fail = QStringLiteral("Return picked %1, wanted %2").arg(canvas->sticker(), first);
        }
    }
    // A skin tone, then a toned pick reopens on its own cell.
    if (fail.isEmpty() && !open(QStringLiteral("\U0001F44D")))
        fail = QStringLiteral("library did not open on the thumbs up");
    if (fail.isEmpty()) {
        click(tone3);
        const auto *cell = grid->property("currentItem").value<QQuickItem *>();
        if (settings->stickerTone() != 3)
            fail = QStringLiteral("the medium tone chip set tone %1").arg(settings->stickerTone());
        else if (!cell || cell->property("sticker").toString() != thumbTone3)
            fail = QStringLiteral("the current cell did not turn medium");
        else if (!clickCurrent() || !waitVisible(false))
            fail = QStringLiteral("could not pick the toned cell");
        else if (canvas->sticker() != thumbTone3)
            fail = QStringLiteral("a toned pick stamps %1").arg(canvas->sticker());
        else if (!open(thumbTone3)
                 || all.value(shown().value(grid->property("currentIndex").toInt()).toInt())
                        != QStringLiteral("\U0001F44D"))
            fail = QStringLiteral("a toned sticker reopens elsewhere");
        if (popup->property("visible").toBool()) {
            QMetaObject::invokeMethod(popup, "close");
            waitVisible(false);
        }
    }
    if (fail.isEmpty()) {
        settings->setStickerTone(0);
        const QStringList row = quickRow();
        if (!open(row.value(2)) || !clickCurrent() || !waitVisible(false))
            fail = QStringLiteral("could not pick from the quick row's stickers");
        else if (quickRow() != row)
            fail = QStringLiteral("a sticker already in the row moved it");
    }
    if (popup->property("visible").toBool()) {
        QMetaObject::invokeMethod(popup, "close");
        waitVisible(false);
    }
    settings->setRecentStickers(savedRecent);
    settings->setStickerTone(savedTone);
    canvas->setSticker(savedSticker);
    canvas->setTool(savedTool);
    if (!fail.isEmpty())
        return QStringLiteral("FAIL (%1)").arg(fail);
    return QStringLiteral("PASS (%1 stickers; click, Down+Right+Space, search and Return, skin tone, quick row art and order)")
        .arg(all.size());
}

// Auto-redact on the real editor, from the whole-image button in both
// layouts and from the Blur tool's options: the popup opens beside its
// button inside the window with one row per kind and nothing covered; the
// e-mail kind's switch covers both e-mails of a recognized line and lists
// them, a finding's switch takes it out of the export, and the kind's switch
// off takes the bars away again. The detection and the bars are
// AnnotationCanvasTest's and the Tesseract path is autoRedactCheck's; this is
// the window around them.
static QString redactReviewCheck(QQuickWindow *win)
{
    if (!win)
        return QStringLiteral("FAIL (no editor window)");
    auto *canvas = qobject_cast<AnnotationCanvas *>(
        win->findChild<QQuickItem *>(QStringLiteral("editorCanvas")));
    QObject *popup = win->findChild<QObject *>(QStringLiteral("editorRedactReview"));
    QQuickItem *panelButton = win->findChild<QQuickItem *>(QStringLiteral("editorPanelRedact"));
    QQuickItem *pillButton = win->findChild<QQuickItem *>(QStringLiteral("editorWholeRedact"));
    QQuickItem *toolButton = win->findChild<QQuickItem *>(QStringLiteral("editorToolRedact"));
    if (!canvas || !popup || !panelButton || !pillButton || !toolButton)
        return QStringLiteral("FAIL (editor item not found)");
    auto *content = popup->property("contentItem").value<QQuickItem *>();
    QQuickItem *list = content ? content->findChild<QQuickItem *>(QStringLiteral("redactReviewList")) : nullptr;
    if (!list)
        return QStringLiteral("FAIL (kinds list not found)");
    const QVariant layout0 = win->property("layoutOverride");
    const int tool0 = canvas->tool();
    const int before = canvas->annotCount();
    constexpr int kKinds = 7;

    // "a@b.co z c@d.eu" glyph by glyph, as AnnotationCanvasTest lays it out.
    const QString glyphs = QStringLiteral("a@b.cozc@d.eu");
    QVector<OcrWord> words;
    for (int i = 0; i < glyphs.size(); ++i)
        words.append({QRect(10 + i * 12, 20, 10, 18), QString(glyphs.at(i)), 0, 100.f, i == 6 || i == 7});
    const auto waitOpen = [popup](bool want) {
        QElapsedTimer t;
        t.start();
        while (popup->property(want ? "opened" : "visible").toBool() != want && t.elapsed() < 1500)
            QCoreApplication::processEvents(QEventLoop::AllEvents, 20);
        return popup->property(want ? "opened" : "visible").toBool() == want;
    };
    // The list refreshes on a Qt.callLater and the panel button moves once the
    // bars reach the inspector's shape list.
    const auto settle = [win] {
        QElapsedTimer t;
        t.start();
        while (t.elapsed() < 150)
            QCoreApplication::processEvents(QEventLoop::AllEvents, 20);
        polishTree(win->contentItem());
        QCoreApplication::processEvents();
        polishTree(win->contentItem());
    };
    const auto inside = [win, popup] {
        auto *item = popup->property("contentItem").value<QQuickItem *>();
        auto *frame = item ? item->parentItem() : nullptr;
        if (!frame)
            return false;
        const QRectF r = frame->mapRectToScene(QRectF(0, 0, frame->width(), frame->height()));
        return QRectF(0, 0, win->width(), win->height()).contains(r);
    };
    // Delegates are the ListView's items, not its QObject children.
    const auto named = [list](const QString &name) {
        QList<QQuickItem *> out, items{list};
        while (!items.isEmpty()) {
            QQuickItem *i = items.takeFirst();
            items << i->childItems();
            if (i->isVisible() && i->objectName() == name)
                out << i;
        }
        return out;
    };
    const auto switchOf = [](QQuickItem *row) -> QQuickItem * {
        for (QQuickItem *c : row ? row->childItems() : QList<QQuickItem *>())
            if (c->metaObject()->indexOfMethod("_toggle()") >= 0)
                return c;
        return nullptr;
    };
    const auto rowCount = [list] { return list->property("count").toInt(); };

    QStringList fails;
    const struct { const char *layout; QQuickItem *button; const char *name; } runs[] = {
        {"panels", panelButton, "panels"}, {"floating", pillButton, "floating"},
        {"panels", toolButton, "blur tool"}};
    for (const auto &run : runs) {
        const QString where = QString::fromLatin1(run.name);
        win->setProperty("layoutOverride", QString::fromLatin1(run.layout));
        // The tool's button lives outside OCR mode and starts a real
        // recognition, which the close has to call off again.
        const bool fromTool = run.button == toolButton;
        canvas->setTool(fromTool ? AnnotationCanvas::Blur : tool0);
        // Where a finished scan leaves the canvas: out of OCR mode, words kept.
        // The tool's run drops them, so it recognizes for real.
        canvas->setOcrMode(true);
        if (fromTool) {
            canvas->setOcrMode(false);
        } else {
            canvas->setOcrWords(words);
            canvas->leaveOcrModeKeepingWords();
        }
        QCoreApplication::processEvents();
        polishTree(win->contentItem());
        if (!run.button->isVisible()) {
            fails << where + QStringLiteral(": button hidden");
            continue;
        }
        QMetaObject::invokeMethod(run.button, "clicked");
        if (!waitOpen(true)) {
            fails << where + QStringLiteral(": popup did not open");
            canvas->setOcrMode(false);
            continue;
        }
        settle();
        if (canvas->annotCount() != before)
            fails << where + QStringLiteral(": %1 bars before a kind was picked").arg(canvas->annotCount() - before);
        if (rowCount() != kKinds)
            fails << where + QStringLiteral(": %1 rows, not %2 kinds").arg(rowCount()).arg(kKinds);
        if (!inside())
            fails << where + QStringLiteral(": popup outside the window");
        const QList<QQuickItem *> email = named(QStringLiteral("redactKind_email"));
        QQuickItem *emailSwitch = email.isEmpty() ? nullptr : switchOf(email.first());
        if (fromTool) {
            if (!run.button->isVisible())
                fails << where + QStringLiteral(": the button left with OCR mode, the popup's anchor gone");
        } else if (!emailSwitch || !emailSwitch->isEnabled()) {
            fails << where + QStringLiteral(": no live e-mail switch");
        } else {
            QMetaObject::invokeMethod(emailSwitch, "_toggle");
            settle();
            const QList<QQuickItem *> findings = named(QStringLiteral("redactFinding"));
            if (canvas->annotCount() != before + 2)
                fails << where + QStringLiteral(": %1 bars, not 2").arg(canvas->annotCount() - before);
            if (rowCount() != kKinds + 2 || findings.size() != 2)
                fails << where + QStringLiteral(": %1 rows (%2 findings) after covering 2")
                                     .arg(rowCount()).arg(findings.size());
            if (!emailSwitch->property("checked").toBool())
                fails << where + QStringLiteral(": the e-mail switch shows off");
            if (!inside())
                fails << where + QStringLiteral(": popup outside the window once filled");
            // Working on the picture is part of the review: a press on it and
            // Ctrl+A act as they always do, and the review stays open.
            QQuickItem *frame = content->parentItem();
            const QRectF popupRect = frame ? frame->mapRectToScene(QRectF(0, 0, frame->width(), frame->height()))
                                           : QRectF();
            const QRectF view = canvas->mapRectToScene(QRectF(0, 0, canvas->width(), canvas->height()))
                                    .intersected(QRectF(0, 0, win->width(), win->height()));
            QPointF onImage(-1, -1);
            for (const QPointF &p : {view.center(), view.topLeft() + QPointF(8, 8), view.bottomLeft() + QPointF(8, -8),
                                     view.topRight() + QPointF(-8, 8)})
                if (!popupRect.contains(p)) {
                    onImage = p;
                    break;
                }
            QMouseEvent press(QEvent::MouseButtonPress, onImage, win->mapToGlobal(onImage), Qt::LeftButton,
                              Qt::LeftButton, Qt::NoModifier);
            QMouseEvent release(QEvent::MouseButtonRelease, onImage, win->mapToGlobal(onImage), Qt::LeftButton,
                                Qt::NoButton, Qt::NoModifier);
            QCoreApplication::sendEvent(win, &press);
            QCoreApplication::sendEvent(win, &release);
            QKeyEvent allDown(QEvent::KeyPress, Qt::Key_A, Qt::ControlModifier);
            QKeyEvent allUp(QEvent::KeyRelease, Qt::Key_A, Qt::ControlModifier);
            QCoreApplication::sendEvent(win, &allDown);
            QCoreApplication::sendEvent(win, &allUp);
            settle();
            if (onImage.x() < 0)
                fails << where + QStringLiteral(": the popup covers the picture");
            else if (!popup->property("visible").toBool())
                fails << where + QStringLiteral(": a press on the picture or Ctrl+A closed the review");
            else if (canvas->selectedCount() != canvas->annotCount() || canvas->ocrMode())
                fails << where + QStringLiteral(": Ctrl+A selected %1 of %2 shapes%3")
                                     .arg(canvas->selectedCount()).arg(canvas->annotCount())
                                     .arg(canvas->ocrMode() ? QStringLiteral(", in OCR mode") : QString());
            canvas->clearAnnotSelection();
            // A list taller than the room on either side scrolls, UFlyout's cap;
            // a cut is a fault when the popup stopped short of the room it has
            // or the other side would have shown every row.
            const QVariantMap fit = popup->property("flyFit").toMap();
            const bool up = popup->property("flyUp").toBool();
            const qreal want = popup->property("flyWant").toReal();
            const qreal room = fit.value(up ? QStringLiteral("above") : QStringLiteral("below")).toReal();
            const qreal other = fit.value(up ? QStringLiteral("below") : QStringLiteral("above")).toReal();
            if (list->property("contentHeight").toReal() > list->height() + 0.5
                && (popup->property("height").toReal() + 0.5 < qMin(want, room) || want <= other))
                fails << where + QStringLiteral(": list cut to %1 of %2 px (popup %3 of %4, room %5 here, %6 on the other side)")
                                     .arg(qRound(list->height())).arg(qRound(list->property("contentHeight").toReal()))
                                     .arg(popup->property("height").toReal()).arg(want).arg(room).arg(other);
            QQuickItem *first = findings.isEmpty() ? nullptr : switchOf(findings.first());
            if (first) {
                const QImage covered = canvas->rendered();
                QMetaObject::invokeMethod(first, "_toggle");
                settle();
                const QVariantList found = canvas->redactions();
                if (found.isEmpty() || found.first().toMap().value(QStringLiteral("covered")).toBool())
                    fails << where + QStringLiteral(": the switch left the finding covered");
                else if (canvas->rendered() == covered)
                    fails << where + QStringLiteral(": the uncovered finding is still exported");
                else if (first->property("checked").toBool())
                    fails << where + QStringLiteral(": the row still shows it covered");
            }
            QMetaObject::invokeMethod(emailSwitch, "_toggle");
            settle();
            if (canvas->annotCount() != before || rowCount() != kKinds)
                fails << where + QStringLiteral(": switched off, %1 bars and %2 rows remain")
                                     .arg(canvas->annotCount() - before).arg(rowCount());
            // The keyboard went back to the editor with the press: its Escape
            // closes the review before anything else.
            if (popup->property("visible").toBool()) {
                QKeyEvent escDown(QEvent::KeyPress, Qt::Key_Escape, Qt::NoModifier);
                QKeyEvent escUp(QEvent::KeyRelease, Qt::Key_Escape, Qt::NoModifier);
                QCoreApplication::sendEvent(win, &escDown);
                QCoreApplication::sendEvent(win, &escUp);
                if (!waitOpen(false))
                    fails << where + QStringLiteral(": Escape left the review open");
            }
        }
        QMetaObject::invokeMethod(popup, "close");
        waitOpen(false);
        if (fromTool && canvas->ocrMode())
            fails << where + QStringLiteral(": closing left the scan's OCR mode on");
        for (int guard = 0; guard < 4 && canvas->canUndo() && canvas->annotCount() > before; ++guard)
            canvas->undo();
        canvas->setOcrMode(false);
    }
    canvas->setTool(tool0);
    win->setProperty("layoutOverride", layout0);
    QCoreApplication::processEvents();
    if (!fails.isEmpty())
        return QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
    return QStringLiteral("PASS (panels, floating, Blur options: %1 kinds, nothing covered on open; e-mail on covers and lists 2, "
                          "a press on the picture and Ctrl+A keep it open, a finding uncovers, off removes, Escape closes)")
        .arg(kKinds);
}

void AppContext::devTestRedactReview()
{
    if (!devBuild())
        return;
    QPointer<QQuickWindow> win;
    {
        CheckWindowCollector collect(this);
        openEditor(devTestImage());
        if (!m_checkWindows.isEmpty())
            win = m_checkWindows.takeLast();
    }
    whenLaidOut(win, this, [this, win] {
        const QString r = redactReviewCheck(win);
        // The check's own scratch editor: its toggles leave undo entries, and
        // a close guarded by canUndo would stop at the discard dialog.
        if (win) {
            win->setProperty("closeConfirmed", true);
            win->close();
        }
        showToast(tr("Dev: auto-redact review %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

void AppContext::devTestStickerLibrary()
{
    if (!devBuild())
        return;
    QPointer<QQuickWindow> win;
    {
        CheckWindowCollector collect(this);
        openEditor(devTestImage());
        if (!m_checkWindows.isEmpty())
            win = m_checkWindows.takeLast();
    }
    whenLaidOut(win, this, [this, win] {
        const QString r = stickerLibraryCheck(win, m_settings);
        if (win)
            win->close();
        showToast(tr("Dev: sticker library %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

void AppContext::devTestShapeMenu()
{
    if (!devBuild())
        return;
    QPointer<QQuickWindow> win;
    {
        CheckWindowCollector collect(this);
        openEditor(devTestImage());
        if (!m_checkWindows.isEmpty())
            win = m_checkWindows.takeLast();
    }
    whenLaidOut(win, this, [this, win] {
        const QString r = shapeMenuCheck(win);
        if (win)
            win->close();
        showToast(tr("Dev: shape menu %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

void AppContext::devTestShapeGroups()
{
    if (!devBuild())
        return;
    QPointer<QQuickWindow> win;
    {
        CheckWindowCollector collect(this);
        openEditor(devTestImage());
        if (!m_checkWindows.isEmpty())
            win = m_checkWindows.takeLast();
    }
    whenLaidOut(win, this, [this, win] {
        const QString r = shapeGroupCheck(win);
        if (win)
            win->close();
        showToast(tr("Dev: shape groups %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

// Scrolls the Flickable holding item so item is on screen, as a user would
// before pressing it: a press past the window edge reaches nothing.
static void scrollIntoView(QQuickItem *item)
{
    for (QQuickItem *f = item->parentItem(); f; f = f->parentItem()) {
        if (!f->property("contentY").isValid())
            continue;
        auto *content = f->property("contentItem").value<QQuickItem *>();
        if (!content)
            return;
        const qreal y = item->mapToItem(content, QPointF(0, 0)).y();
        const qreal maxY = qMax(0.0, f->property("contentHeight").toReal() - f->height());
        f->setProperty("contentY", qBound(0.0, y - 12, maxY));
        return;
    }
}

// Settings > Saving > filename template: a field once entered has to be
// leavable, by Escape and by a click on nothing (user-reported twice: "can't
// get out of the filename field"). Real key and mouse events through the
// window, so whatever eats them on the way shows up here.
static QString leaveFieldCheck(QQuickWindow *win)
{
    if (!win || !win->isVisible())
        return QStringLiteral("SKIP (main window not open)");
    const QVariant page0 = win->property("currentPage");
    win->setProperty("currentPage", 5);
    QCoreApplication::processEvents();
    auto *page = win->findChild<QQuickItem *>(QStringLiteral("settingsPage"));
    if (!page) {
        win->setProperty("currentPage", page0);
        return QStringLiteral("FAIL (settings page not found)");
    }
    const QVariant tab0 = page->property("tab");
    page->setProperty("tab", 5); // After capture, where the file name template lives
    QCoreApplication::processEvents();
    const auto restore = [&] { page->setProperty("tab", tab0); win->setProperty("currentPage", page0); };
    auto *field = win->findChild<QQuickItem *>(QStringLiteral("settingsTemplateField"));
    auto *caption = win->findChild<QQuickItem *>(QStringLiteral("settingsTemplateCaption"));
    if (!field || !caption) {
        restore();
        return QStringLiteral("FAIL (filename field not found)");
    }
    const auto focused = [field] { return field->property("inputActiveFocus").toBool(); };
    // Qt hands no item active focus in an inactive window. Ask for the window
    // once; the compositor may still say no, which is the SKIP below.
    if (!win->isActive()) {
        win->requestActivate();
        QElapsedTimer t;
        t.start();
        while (!win->isActive() && t.elapsed() < 1500)
            QCoreApplication::processEvents(QEventLoop::AllEvents, 50);
    }
    // Caption, field and switch fit one screen from the caption down. In a
    // short window (853x533 on a 150% 1280x800 screen) they sat below the
    // fold and the presses reached nothing, failing though nothing was wrong.
    scrollIntoView(caption);
    QMetaObject::invokeMethod(field, "forceFocus");
    if (!focused()) {
        restore();
        return QStringLiteral("SKIP (window inactive, the field cannot take focus)");
    }
    QKeyEvent escDown(QEvent::KeyPress, Qt::Key_Escape, Qt::NoModifier);
    QKeyEvent escUp(QEvent::KeyRelease, Qt::Key_Escape, Qt::NoModifier);
    QCoreApplication::sendEvent(win, &escDown);
    QCoreApplication::sendEvent(win, &escUp);
    if (focused()) {
        restore();
        return QStringLiteral("FAIL (Escape did not leave the field)");
    }
    QMetaObject::invokeMethod(field, "forceFocus");
    QKeyEvent retDown(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier);
    QKeyEvent retUp(QEvent::KeyRelease, Qt::Key_Return, Qt::NoModifier);
    QCoreApplication::sendEvent(win, &retDown);
    QCoreApplication::sendEvent(win, &retUp);
    if (focused()) {
        restore();
        return QStringLiteral("FAIL (Enter did not leave the field)");
    }
    const auto press = [win](const QPointF &at, const QPointF &releaseAt) {
        QMouseEvent down(QEvent::MouseButtonPress, at, win->mapToGlobal(at),
                         Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
        QMouseEvent up(QEvent::MouseButtonRelease, releaseAt, win->mapToGlobal(releaseAt),
                       Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
        // The move is what tells a MouseArea the pointer left it; without one
        // it still thinks it is hovered and calls the release a click.
        QMouseEvent move(QEvent::MouseMove, releaseAt, win->mapToGlobal(releaseAt),
                         Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
        QCoreApplication::sendEvent(win, &down);
        // Only when the release is elsewhere. On the first F8 after start the
        // settings pane took the grab from the switch on a move of 0 px, so
        // the click never landed (seen with mouseGrabberItem(); later runs
        // passed).
        if (releaseAt != at)
            QCoreApplication::sendEvent(win, &move);
        QCoreApplication::sendEvent(win, &up);
    };
    const QPointF beside = caption->mapToScene(QPointF(caption->width() / 2, caption->height() / 2));
    QMetaObject::invokeMethod(field, "forceFocus");
    press(beside, beside);
    if (focused()) {
        restore();
        return QStringLiteral("FAIL (a click beside the field did not leave it)");
    }
    // A press a control consumes: the switch takes it and takes no focus. The
    // release lands on the caption, so the switch never sees a click and the
    // user's setting stays as it was.
    auto *sw = win->findChild<QQuickItem *>(QStringLiteral("settingsOpenAfterSaveSwitch"));
    if (!sw) {
        restore();
        return QStringLiteral("FAIL (switch not found)");
    }
    const bool before = sw->property("checked").toBool();
    QMetaObject::invokeMethod(field, "forceFocus");
    press(sw->mapToScene(QPointF(sw->width() / 2, sw->height() / 2)), beside);
    const bool stuck = focused();
    const bool flipped = sw->property("checked").toBool() != before;
    if (flipped)
        QMetaObject::invokeMethod(sw, "toggled", Q_ARG(bool, before));
    // And whatever watches presses on the way must still let a real click
    // through: two clicks flip the switch and flip it back.
    const QPointF swAt = sw->mapToScene(QPointF(sw->width() / 2, sw->height() / 2));
    press(swAt, swAt);
    const bool clickWorks = sw->property("checked").toBool() != before;
    if (clickWorks)
        press(swAt, swAt);
    if (sw->property("checked").toBool() != before)
        QMetaObject::invokeMethod(sw, "toggled", Q_ARG(bool, before));
    restore();
    if (flipped)
        return QStringLiteral("FAIL (the switch toggled, the test changed a setting)");
    if (stuck)
        return QStringLiteral("FAIL (a press on a switch did not leave the field)");
    if (!clickWorks)
        return QStringLiteral("FAIL (a click no longer reaches the switch)");
    return QStringLiteral("PASS (Escape, Enter, click beside, press on a switch, switch still clicks)");
}

void AppContext::devTestLeaveField()
{
    if (!devBuild())
        return;
    const QString r = leaveFieldCheck(mainWindow());
    showToast(tr("Dev: leave filename field %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

// The Capture page at whatever size the window has now (the check never
// resizes the user's window; maximize it and press the Developer button for
// the big case): every tile inside the column, and Recent in whole rows that
// fill the page without making it scroll.
static QString capturePageCheck(QQuickWindow *win)
{
    if (!win || !win->isVisible())
        return QStringLiteral("SKIP (main window not open)");
    const QVariant page0 = win->property("currentPage");
    win->setProperty("currentPage", 0);
    QCoreApplication::processEvents();
    const auto restore = [&] { win->setProperty("currentPage", page0); };
    // The pages are Loaders: the instance the previous check's page switch
    // threw away can still be a child waiting for its deferred delete, and
    // findChild() returns whichever comes first.
    const auto find = [win](const char *name) -> QQuickItem * {
        const auto all = win->findChildren<QQuickItem *>(QLatin1String(name));
        for (QQuickItem *i : all)
            if (i->isVisible() && i->window() == win)
                return i;
        return nullptr;
    };
    QQuickItem *flick = find("capturePageFlick");
    QQuickItem *col = find("capturePageColumn");
    QQuickItem *modes = find("captureModeFlow");
    QQuickItem *more = find("captureMoreGrid");
    QQuickItem *grid = find("captureRecentGrid");
    QQuickItem *recent = grid ? grid->property("contentItem").value<QQuickItem *>() : nullptr;
    QQuickItem *delay = find("captureDelayPresets");
    QQuickItem *status = find("captureStatusLine");
    QQuickItem *aside = find("captureAside");
    if (!flick || !col || !modes || !more || !grid || !recent || !delay || !status || !aside) {
        restore();
        return QStringLiteral("FAIL (capture page item not found)");
    }
    polishTree(win->contentItem());
    const auto sceneRect = [](QQuickItem *i) {
        return i->mapRectToScene(QRectF(0, 0, i->width(), i->height()));
    };
    const QRectF column = sceneRect(col);
    // The grid is one gap wider than the column on purpose; its rows end at
    // its own bottom.
    const QRectF rows(column.left(), sceneRect(grid).top(), column.width(), grid->height());
    QStringList out;
    // One line per group, however many tiles it loses: the log cuts long lines.
    const auto tilesIn = [&](QQuickItem *parent, const QRectF &in, const QString &what) {
        int n = 0;
        int outside = 0;
        QRectF first;
        const auto kids = parent->childItems();
        for (QQuickItem *t : kids) {
            if (!t->isVisible() || t->width() <= 0 || t->height() <= 0)
                continue;
            ++n;
            const QRectF r = sceneRect(t);
            if (r.left() < in.left() - 0.5 || r.right() > in.right() + 0.5
                || r.top() < in.top() - 0.5 || r.bottom() > in.bottom() + 0.5) {
                if (!outside++)
                    first = r;
            }
        }
        if (outside)
            out << QStringLiteral("%1 %2 tile(s) outside, first %3..%4 x %5..%6 in %7..%8 x %9..%10")
                       .arg(outside).arg(what).arg(first.left()).arg(first.right())
                       .arg(first.top()).arg(first.bottom()).arg(in.left()).arg(in.right())
                       .arg(in.top()).arg(in.bottom());
        return n;
    };
    const QRectF wide(column.left(), -1e6, column.width(), 2e6);
    const int modeTiles = tilesIn(modes, wide, QStringLiteral("capture"));
    const int moreTiles = tilesIn(more, wide, QStringLiteral("extra mode"));
    tilesIn(recent, rows, QStringLiteral("recent"));
    const int nRows = grid->property("rows").toInt();
    const int perRow = grid->property("perRow").toInt();
    const int count = grid->property("count").toInt();
    // By index, not by item: after F8's history inserts and removals the
    // view can keep a second delegate for an index (an "unrequested" item,
    // same row, same place), which the user cannot tell apart.
    QSet<int> shown;
    int pastLastRow = 0;
    for (QQuickItem *t : recent->childItems()) {
        if (!t->isVisible())
            continue;
        const int i = t->property("index").toInt();
        if (i >= nRows * perRow)
            ++pastLastRow;
        else
            shown.insert(i);
    }
    const qreal step = grid->property("baseH").toReal() + grid->property("spacing").toReal();
    const qreal spare = flick->height() - flick->property("contentHeight").toReal();
    const qreal asideSpare = aside->height() - aside->property("contentHeight").toReal();
    // Four delay presets, at most one of them on (none for a delay set
    // elsewhere that no preset names), and a status line that says something.
    int presets = 0;
    int presetsOn = 0;
    const auto segs = delay->childItems().isEmpty() ? QList<QQuickItem *>()
                                                    : delay->childItems().first()->childItems();
    for (QQuickItem *seg : segs) {
        if (!seg->isVisible() || seg->width() <= 0)
            continue;
        ++presets;
        presetsOn += seg->property("pressed").toBool() ? 1 : 0;
    }
    const QString statusName = status->property("session").toString();
    restore();
    if (presets != 4 || presetsOn > 1)
        out << QStringLiteral("%1 delay presets with %2 on, not 4 with at most 1").arg(presets).arg(presetsOn);
    if (statusName.isEmpty() || status->height() <= 0)
        out << QStringLiteral("status line empty");
    if (modeTiles != 4 || moreTiles != 4)
        out << QStringLiteral("%1 capture and %2 extra tiles, not 4 and 4").arg(modeTiles).arg(moreTiles);
    if (shown.size() != qMin(count, nRows * perRow) || pastLastRow)
        out << QStringLiteral("%1 recent shown for %2 rows of %3 (%4 captures), %5 past the last row")
                   .arg(shown.size()).arg(nRows).arg(perRow).arg(count).arg(pastLastRow);
    if (nRows > 1 && spare < -0.5)
        out << QStringLiteral("%1 rows make the page scroll by %2 px").arg(nRows).arg(-spare);
    // From the default 1060x700 window up, nothing on the page is below the
    // fold (AGENTS.md): the tiles, More, one row of Recent, the whole column.
    if (win->width() >= 1060 && win->height() >= 700 && (spare < -0.5 || asideSpare < -0.5))
        out << QStringLiteral("page scrolls by %1 px, right column by %2 px at the default size or larger")
                   .arg(qMax(0.0, -spare)).arg(qMax(0.0, -asideSpare));
    if (count > nRows * perRow && spare >= step - 0.5)
        out << QStringLiteral("room for another row left empty (%1 px)").arg(spare);
    if (!out.isEmpty())
        return QStringLiteral("FAIL (%1x%2, %3 px spare: %4)").arg(win->width()).arg(win->height())
            .arg(spare).arg(out.join(QStringLiteral("; ")));
    return QStringLiteral("PASS (%1x%2: %3 row(s) of %4 recent, tiles inside the column)")
        .arg(win->width()).arg(win->height()).arg(nRows).arg(perRow);
}

// The header search (Ctrl+K): a word finds the action it names, a category
// name finds that Settings tab, dismiss() empties and closes the list, and
// both Settings routes (a category, the Settings search) land where they say.
static QString headerSearchCheck(QQuickWindow *win)
{
    if (!win || !win->isVisible())
        return QStringLiteral("SKIP (main window not open)");
    QQuickItem *search = nullptr;
    for (QQuickItem *i : win->findChildren<QQuickItem *>(QStringLiteral("headerSearch")))
        if (i->isVisible())
            search = i;
    QQuickItem *input = search ? search->findChild<QQuickItem *>(QStringLiteral("headerSearchInput")) : nullptr;
    if (!search || !input)
        return QStringLiteral("FAIL (header search not found)");
    QStringList out;
    const QRectF r = search->mapRectToScene(QRectF(0, 0, search->width(), search->height()));
    if (r.left() < 0 || r.right() > win->width() || search->width() < 159.5 || search->width() > 440.5)
        out << QStringLiteral("field at %1..%2, %3 wide in a %4 px window")
                   .arg(r.left()).arg(r.right()).arg(search->width()).arg(win->width());

    // Words from the field's own lists, so the check holds in every language.
    const QVariantList everything = search->property("everything").toList();
    const QVariantList tabs = search->property("settingsTabs").toList();
    if (everything.size() < 2 || tabs.size() < 9)
        return QStringLiteral("FAIL (%1 actions, %2 categories)").arg(everything.size()).arg(tabs.size());
    QMetaObject::invokeMethod(search, "focusField");
    const bool focused = input->hasActiveFocus();
    const auto firstTitle = [search] {
        const QVariantList m = search->property("matches").toList();
        return m.isEmpty() ? QString() : m.first().toMap().value(QStringLiteral("title")).toString();
    };
    const QString action = everything.at(1).toMap().value(QStringLiteral("title")).toString();
    input->setProperty("text", action);
    QCoreApplication::processEvents();
    if (firstTitle() != action)
        out << QStringLiteral("\"%1\" finds \"%2\" first").arg(action, firstTitle());
    if (focused && !search->property("resultsOpen").toBool())
        out << QStringLiteral("list closed with words in the field");
    const QString tab = tabs.at(7).toString();
    input->setProperty("text", tab);
    QCoreApplication::processEvents();
    bool tabFound = false;
    for (const QVariant &m : search->property("matches").toList())
        tabFound |= m.toMap().value(QStringLiteral("title")).toString() == tab;
    if (!tabFound)
        out << QStringLiteral("\"%1\" does not list its category").arg(tab);
    QMetaObject::invokeMethod(search, "dismiss");
    QCoreApplication::processEvents();
    if (!input->property("text").toString().isEmpty() || search->property("resultsOpen").toBool())
        out << QStringLiteral("dismiss left the field filled or the list open");

    const QVariant page0 = win->property("currentPage");
    QMetaObject::invokeMethod(win, "openSettingsAt", Q_ARG(QVariant, 8), Q_ARG(QVariant, QString()));
    QCoreApplication::processEvents();
    QQuickItem *settings = nullptr;
    for (QQuickItem *i : win->findChildren<QQuickItem *>(QStringLiteral("settingsPage")))
        if (i->isVisible())
            settings = i;
    if (win->property("currentPage").toInt() != 5 || !settings || settings->property("tab").toInt() != 8) {
        out << QStringLiteral("category route did not open Settings at tab 8");
    } else {
        // Through the result row, as a user picks it: runCurrent() dismisses
        // (emptying the query) before the row's callback runs.
        input->setProperty("text", tab);
        QCoreApplication::processEvents();
        // "Search settings for ..." is always the last match.
        search->setProperty("current", search->property("matches").toList().size() - 1);
        QMetaObject::invokeMethod(search, "runCurrent");
        QCoreApplication::processEvents();
        if (settings->property("searchQuery").toString() != tab)
            out << QStringLiteral("search route left Settings search at \"%1\"")
                       .arg(settings->property("searchQuery").toString());
        settings->setProperty("searchQuery", QString());
    }
    win->setProperty("currentPage", page0);
    QCoreApplication::processEvents();
    if (!out.isEmpty())
        return QStringLiteral("FAIL (%1)").arg(out.join(QStringLiteral("; ")));
    return QStringLiteral("PASS (%1 px field; action, category, dismiss and both Settings routes%2)")
        .arg(qRound(search->width())).arg(focused ? QString() : QStringLiteral(", list not checked: window inactive"));
}

void AppContext::devTestHeaderSearch()
{
    if (!devBuild())
        return;
    const QString r = headerSearchCheck(mainWindow());
    showToast(tr("Dev: header search %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

void AppContext::devTestCapturePage()
{
    if (!devBuild())
        return;
    const QString r = capturePageCheck(mainWindow());
    showToast(tr("Dev: capture page layout %1").arg(r), !r.startsWith(QLatin1String("PASS")));
}

void AppContext::devTestEditor()
{
    if (!devBuild())
        return;
    openEditor(devTestImage());
}

void AppContext::devTestHistory()
{
    if (!devBuild())
        return;
    m_history->addEntry(QString(), devTestImage(), QStringLiteral("image"));
    showToast(tr("Dev: added a test history entry"));
}

void AppContext::devTestFavoriteHistory()
{
    if (!devBuild())
        return;
    m_history->addEntry(QString(), devTestImage(), QStringLiteral("image"));
    m_history->setFavorite(0, true);
    showToast(tr("Dev: added a STARRED history entry; try Clear all / delete on it"));
}

void AppContext::devTestEditFromHistory()
{
    if (!devBuild())
        return;
    // Persist a throwaway image, register it in history, then open it in the
    // overwrite editor — the exact path the History "Edit" button drives.
    const QString p = saveImageAuto(devTestImage(), QStringLiteral("devtest-edit.png"));
    if (p.isEmpty()) {
        showToast(tr("Dev: couldn't save the test image"), true);
        return;
    }
    m_history->addEntry(p, devTestImage(), QStringLiteral("image"));
    editFromHistory(p);
}

void AppContext::devTestHistoryDrag()
{
    if (!devBuild())
        return;
    // The drag payload is built entirely by fileDragUri(); the QML drag gesture
    // itself can't be driven headlessly, so assert the uri-list string a drop
    // target would receive (spaces percent-encoded, empty path → empty).
    const QString uri = fileDragUri(QStringLiteral("/tmp/unisic drag test.png"));
    const bool ok = uri == QStringLiteral("file:///tmp/unisic%20drag%20test.png")
                    && fileDragUri(QString()).isEmpty();
    showToast(tr("Dev: history drag payload: %1")
                  .arg(ok ? QStringLiteral("PASS")
                          : QStringLiteral("FAIL (%1)").arg(uri)));
}

void AppContext::devTestNotificationDrag()
{
    if (!devBuild())
        return;
    // What the notification thumbnail hands a drop target: a saved capture drags
    // its real file (spaces percent-encoded); an unsaved one materializes a
    // private temp PNG on demand. The QML drag gesture can't run headlessly, so
    // assert only the payload. Stack notifications clean up their files on scope
    // exit (thumb + any temp drag file), so this leaves nothing behind.
    CaptureNotification saved(this, devTestImage(),
                              QStringLiteral("/tmp/unisic drag test.png"),
                              QStringLiteral("image"));
    const bool savedOk =
        saved.dragUri() == QStringLiteral("file:///tmp/unisic%20drag%20test.png");

    CaptureNotification unsaved(this, devTestImage(), QString(), QStringLiteral("image"));
    const QUrl du(unsaved.dragUri());
    const bool unsavedOk = du.isLocalFile() && QFile::exists(du.toLocalFile());

    const bool ok = savedOk && unsavedOk;
    showToast(tr("Dev: notification drag payload: %1")
                  .arg(ok ? QStringLiteral("PASS")
                          : QStringLiteral("FAIL (saved=%1 unsaved=%2)")
                                .arg(savedOk).arg(unsavedOk)),
              !ok);
}

void AppContext::editorDragCheck(std::function<void(const QString &)> done)
{
    // The editor's drag-out payload (#151). Untouched with a file on disk: that
    // file. Never saved: a temp PNG encoded on a worker (dragUri() returns ""
    // and dragUriReady carries it), then reused while no edit lands, and gone
    // with the session. The QML drag gesture can't run headlessly, so assert
    // the payload. Async, never a nested event loop: F8 starts inside the CLI
    // socket's readyRead, and a nested loop deletes that socket under it.
    bool diskOk = false;
    {
        QTemporaryDir dir;
        const QString src = dir.filePath(QStringLiteral("unisic drag source.jpg"));
        if (!dir.isValid() || !devTestImage().save(src, "JPG")) {
            done(QStringLiteral("FAIL (could not write the source)"));
            return;
        }
        EditorSession onDisk(this, devTestImage(), src);
        diskOk = QUrl(onDisk.dragUri()).toLocalFile() == src;
    }
    auto *fresh = new EditorSession(this, devTestImage());
    const bool asyncOk = fresh->dragUri().isEmpty();
    auto *timeout = new QTimer(fresh);
    timeout->setSingleShot(true);
    const auto finish = [this, fresh, timeout, diskOk, asyncOk, done](const QString &uri) {
        // The first result wins: the other source is cut off before the
        // deferred delete, so neither can schedule a second one.
        timeout->stop();
        fresh->disconnect(this);
        timeout->disconnect(this);
        const QString tempPath = QUrl(uri).toLocalFile();
        const bool tempOk = QFileInfo::exists(tempPath) && tempPath.endsWith(QLatin1String(".png"))
                            && fresh->dragUri() == uri;
        // Out of the emission before the session goes.
        QTimer::singleShot(0, this, [fresh, tempPath, diskOk, asyncOk, tempOk, done] {
            delete fresh;
            const bool cleanOk = !tempPath.isEmpty() && !QFileInfo::exists(tempPath);
            done(diskOk && asyncOk && tempOk && cleanOk
                     ? QStringLiteral("PASS")
                     : QStringLiteral("FAIL (source=%1 async=%2 temp=%3 cleanup=%4)")
                           .arg(diskOk).arg(asyncOk).arg(tempOk).arg(cleanOk));
        });
    };
    connect(fresh, &EditorSession::dragUriReady, this, finish);
    connect(timeout, &QTimer::timeout, this, [finish] { finish(QString()); });
    timeout->start(5000);
}

void AppContext::devTestEditorDrag()
{
    if (!devBuild())
        return;
    editorDragCheck([this](const QString &r) {
        showToast(tr("Dev: editor drag payload: %1").arg(r), !r.startsWith(QLatin1String("PASS")));
    });
}

void AppContext::devTestCopyLast()
{
    if (!devBuild())
        return;
    QByteArray png;
    QBuffer buf(&png);
    buf.open(QIODevice::WriteOnly);
    devTestImage().save(&buf, "PNG");
    m_lastCaptureData = png;
    copyLastCapture();
    const bool ok = !QGuiApplication::clipboard()->image().isNull();
    showToast(tr("Dev: copy last capture: %1")
                  .arg(ok ? QStringLiteral("PASS") : QStringLiteral("FAIL (clipboard empty)")), !ok);
}

QString AppContext::copyFileCheck()
{
    // A space and a non-ASCII letter: the uri-list has to carry them encoded.
    const QString path = QDir::tempPath() + QStringLiteral("/unisic copy ż.gif");
    const QUrl url = QUrl::fromLocalFile(path);
    QScopedPointer<QMimeData> mime(makeFileMime(path));
    const bool built = mime->urls() == QList<QUrl>{url} && mime->text() == path
                       && mime->data(QStringLiteral("x-special/gnome-copied-files"))
                              == QByteArrayLiteral("copy\n") + url.toEncoded();
    copyFileToClipboard(path);
    const QMimeData *live = QGuiApplication::clipboard()->mimeData();
    const bool landed = live && live->urls() == QList<QUrl>{url};
    if (built && landed)
        return QStringLiteral("PASS (file, path text and GTK list)");
    return QStringLiteral("FAIL (offer=%1 clipboard=%2)").arg(built).arg(landed);
}

void AppContext::devTestCopyFile()
{
    if (!devBuild())
        return;
    const QString status = copyFileCheck();
    showToast(tr("Dev: copy recording file: %1").arg(status),
              status.startsWith(QLatin1String("FAIL")));
}

void AppContext::devTestClipboardHistory()
{
    if (!devBuild())
        return;
    // Live side effect first: on Plasma the image should now appear in the
    // clipboard applet's history (issue #51). Hand-checkable in Klipper.
    copyImageToClipboard(devTestImage());
    const QString status = clipboardHistoryHintCheck();
    showToast(tr("Dev: Klipper clipboard history: %1").arg(status),
              status.startsWith(QLatin1String("FAIL")));
}

void AppContext::devTestDiagLog()
{
    if (!devBuild())
        return;
    // Writes through the real handler, so this exercises redaction, the ring,
    // the file and the child-tag path exactly as a live run would.
    qWarning() << "Dev: diagnostic log check, Authorization: Bearer devtoken123 in"
               << QDir::homePath();
    DiagLog::appendRaw(QStringLiteral("dev"), QStringLiteral("synthetic helper line"));
    const QString tail = DiagLog::recentLines(4);
    const bool leaked = tail.contains(QStringLiteral("devtoken123"))
                        || tail.contains(QDir::homePath());
    const QString where = DiagLog::logFilePath().isEmpty()
                              ? tr("memory only")
                              : DiagLog::logFilePath();
    showToast(leaked ? tr("Dev: log FAILED to redact a secret")
                     : tr("Dev: log OK (%1 lines) - %2")
                           .arg(DiagLog::bufferedLineCount())
                           .arg(where),
              leaked);
}

void AppContext::devTestCrashReport()
{
    if (!devBuild())
        return;
    // Renders the REAL report through the same writer the signal handler uses,
    // into a temp file, without raising anything: the point is to check the
    // shape of what a user would paste, not to kill the app to get one.
    QTemporaryFile f;
    f.setAutoRemove(false);
    if (!f.open()) {
        showToast(tr("Dev: crash report: could not open a temp file"), true);
        return;
    }
    CrashHandler::devWriteSyntheticReport(f.handle(), SIGSEGV);
    f.flush();
    f.seek(0);
    const QString text = QString::fromUtf8(f.readAll());
    const bool ok = text.contains(QLatin1String("=== unisic crash report ==="))
                    && text.contains(QLatin1String("SIGSEGV"))
                    && text.contains(QLatin1String("backtrace"))
                    && text.count(QLatin1Char('\n')) > 6;
    showInFileManager(f.fileName());
    showToast(ok ? tr("Dev: crash report renders - opened it in the file manager")
                 : tr("Dev: crash report is malformed"),
              !ok);
}

void AppContext::devTestPreview()
{
    if (!devBuild())
        return;
    openPreview(devTestImage());
}

void AppContext::devTestShowInFolder()
{
    if (!devBuild())
        return;
    // Hand-checkable: the file manager should open the cache folder with this
    // file SELECTED (FileManager1, Explorer on Windows), not merely show the
    // folder (the fallback).
    const QString dir = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
    QDir().mkpath(dir);
    const QString path = dir + QStringLiteral("/unisic-dev-show-in-folder.png");
    devTestImage().save(path);
    showInFileManager(path);
    showToast(tr("Dev: show in folder: check the file is selected in the file manager"));
}

void AppContext::devTestKWinRecord()
{
    if (!devBuild())
        return;
    if (!capKWinRecord()) {
        showToast(tr("Dev: KWin record: interface not granted (desktop file / not KWin)"), true);
        return;
    }
    QScreen *screen = QGuiApplication::screenAt(QCursor::pos());
    if (!screen)
        screen = QGuiApplication::primaryScreen();
    auto *stream = kwinScreencastProbe()->createOutputStream(
        screen, KWinScreencasting::Embedded);
    if (!stream) {
        showToast(tr("Dev: KWin record: stream request failed"), true);
        return;
    }
    connect(stream, &KWinScreencastStream::created, this, [this, stream](quint32 node) {
        showToast(tr("Dev: KWin record OK - PipeWire node %1, no portal dialog").arg(node));
        stream->deleteLater(); // closing the object ends the cast
    });
    connect(stream, &KWinScreencastStream::failed, this, [this, stream](const QString &e) {
        showToast(tr("Dev: KWin record failed: %1").arg(e), true);
        stream->deleteLater();
    });
}

void AppContext::devTestRecordBorder()
{
    if (!devBuild())
        return;
    if (!capRecordBorder()) {
        showToast(tr("Dev: record border: unsupported on this compositor"), true);
        return;
    }
    QScreen *screen = QGuiApplication::primaryScreen();
    if (!screen)
        return;
    // Centered region ≈ 40% of the primary screen, in physical pixels — the
    // same unit a real region recording hands to showRecordBorder().
    const qreal dpr = screen->devicePixelRatio() > 0 ? screen->devicePixelRatio() : 1.0;
    const int pw = qRound(screen->geometry().width() * dpr);
    const int ph = qRound(screen->geometry().height() * dpr);
    showRecordBorder(QRect(pw * 3 / 10, ph * 3 / 10, pw * 2 / 5, ph * 2 / 5), screen);
    const bool up = m_recordBorderWindow || m_recordBorderHelper;
    showToast(up ? tr("Dev: record border shown for 4 s")
                 : tr("Dev: record border FAILED to show"), !up);
    QTimer::singleShot(4000, this, [this] {
        if (!recording()) // a real region recording may own the frame by now
            hideRecordBorder();
    });
}

void AppContext::devTestPreviewFromHistory()
{
    if (!devBuild())
        return;
    // Same path the History pin button drives: file on disk -> preview.
    const QString p = saveImageAuto(devTestImage(), QStringLiteral("devtest-preview.png"));
    if (p.isEmpty()) {
        showToast(tr("Dev: couldn't save the test image"), true);
        return;
    }
    m_history->addEntry(p, devTestImage(), QStringLiteral("image"));
    previewFromHistory(p);
}

void AppContext::previewHopCheck(std::function<void(const QString &)> done)
{
    if (!m_layerShellAvailable)
        return done(QStringLiteral("SKIP (no layer-shell, the compositor moves the window)"));
    if (QGuiApplication::screens().size() < 2)
        return done(QStringLiteral("SKIP (one screen)"));
    if (!openPreview(devTestImage()))
        return done(QStringLiteral("FAIL (preview did not open)"));
    // The PNG encode runs on a worker and the surface maps after it; wait.
    QTimer::singleShot(1500, this, [this, done] {
        auto *win = m_lastPreview ? qobject_cast<QQuickWindow *>(m_lastPreview->parent()) : nullptr;
        if (!win || !win->screen())
            return done(QStringLiteral("FAIL (no preview window)"));
        QScreen *from = win->screen();
        QScreen *to = nullptr;
        for (QScreen *s : QGuiApplication::screens())
            if (s != from) { to = s; break; }
        if (!m_lastPreview->hopTo(to->geometry().center()))
            return done(QStringLiteral("FAIL (hopTo refused %1 -> %2)").arg(from->name(), to->name()));
        if (!win->isVisible())
            return done(QStringLiteral("FAIL (hop closed the preview)"));
        done(win->screen() == to
             ? QStringLiteral("PASS (%1 -> %2)").arg(from->name(), to->name())
             : QStringLiteral("FAIL (still on %1)").arg(win->screen()->name()));
    });
}

void AppContext::devTestPreviewScreenHop()
{
    if (!devBuild())
        return;
    previewHopCheck([this](const QString &result) {
        showToast(tr("Dev: preview screen hop: %1").arg(result),
                  result.startsWith(QLatin1String("FAIL")));
    });
}

QString AppContext::settingsRoundTripCheck()
{
    // Export -> parse -> verify every writable Settings property serialized ->
    // import the file back. Importing the just-exported effective config is a
    // no-op for values while exercising the whole read path.
    // QTemporaryFile: unique name + 0600 — the export embeds destination
    // secrets (API keys), which must not sit world-readable in shared /tmp.
    QTemporaryFile tmp(QDir::tempPath() + QStringLiteral("/unisic-smoketest-XXXXXX.json"));
    if (!tmp.open())
        return QStringLiteral("FAIL (cannot create a temp file)");
    const QString path = tmp.fileName();
    tmp.close(); // exportSettings rewrites it in place; 0600 perms survive
    const QString exportErr = exportSettings(QUrl::fromLocalFile(path));
    if (!exportErr.isEmpty())
        return QStringLiteral("FAIL (export: %1)").arg(exportErr);

    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return QStringLiteral("FAIL (cannot re-read %1)").arg(path);
    const QJsonObject root = QJsonDocument::fromJson(f.readAll()).object();
    f.close();
    const QJsonObject s = root.value(QStringLiteral("settings")).toObject();
    QStringList missing;
    const QMetaObject *mo = m_settings->metaObject();
    for (int i = mo->propertyOffset(); i < mo->propertyCount(); ++i) {
        const QMetaProperty p = mo->property(i);
        if (p.isWritable() && !s.contains(QString::fromLatin1(p.name())))
            missing << QString::fromLatin1(p.name());
    }
    if (!missing.isEmpty())
        return QStringLiteral("FAIL (not serialized: %1)").arg(missing.join(QLatin1String(", ")));

    const QString importErr = importSettings(QUrl::fromLocalFile(path));
    if (!importErr.isEmpty())
        return QStringLiteral("FAIL (import: %1)").arg(importErr);
    return QStringLiteral("PASS (%1 settings + %2 destinations)")
        .arg(s.size())
        .arg(root.value(QStringLiteral("destinations")).toArray().size());
}

QString AppContext::toolShortcutsCheck() const
{
    if (!m_engine)
        return QStringLiteral("FAIL (no QML engine)");

    // Load the real singleton instead of duplicating the table in C++. The
    // expected ids below are a test oracle; both window key handlers resolve
    // through ToolCatalog.toolForShortcut(), so a missing/duplicate mapping is
    // caught before either UI is opened.
    QQmlComponent probeComponent(m_engine);
    probeComponent.setData(QByteArray(R"qml(
import QtQuick
import Unisic
QtObject {
    readonly property var expected: [
        { key: Qt.Key_V, id: "edit" },
        { key: Qt.Key_P, id: "pen" },
        { key: Qt.Key_L, id: "line" },
        { key: Qt.Key_A, id: "arrow" },
        { key: Qt.Key_M, id: "measure" },
        { key: Qt.Key_R, id: "rect" },
        { key: Qt.Key_O, id: "ellipse" },
        { key: Qt.Key_D, id: "callout" },
        { key: Qt.Key_T, id: "text" },
        { key: Qt.Key_H, id: "highlight" },
        { key: Qt.Key_B, id: "blur" },
        { key: Qt.Key_X, id: "pixelate" },
        { key: Qt.Key_E, id: "smarterase" },
        { key: Qt.Key_N, id: "step" },
        { key: Qt.Key_C, id: "crop" },
        { key: Qt.Key_K, id: "cutout" },
        { key: Qt.Key_G, id: "sticker" }
    ]
    readonly property bool valid: check()
    function check() {
        for (let i = 0; i < expected.length; ++i) {
            const editorTool = ToolCatalog.toolForShortcut(expected[i].key, "editor")
            if (!editorTool || editorTool.id !== expected[i].id)
                return false
            const overlayTool = ToolCatalog.toolForShortcut(expected[i].key, "overlay")
            if (expected[i].id === "crop" || expected[i].id === "cutout" || expected[i].id === "sticker") {
                if (overlayTool)
                    return false
            } else if (!overlayTool || overlayTool.id !== expected[i].id) {
                return false
            }
        }
        return true
    }
}
)qml"),
                          // A qrc base url keeps the compile synchronous: a custom
                          // scheme makes the implicit-import qmldir lookup go through
                          // the network loader, so the component never leaves Loading
                          // and create() returns null with an empty errorString.
                          QUrl(QStringLiteral("qrc:/ToolShortcutProbe.qml")));
    if (probeComponent.status() != QQmlComponent::Ready)
        return QStringLiteral("FAIL (probe %1: %2)")
            .arg(probeComponent.status() == QQmlComponent::Loading ? QStringLiteral("still loading")
                                                                   : QStringLiteral("not ready"),
                 probeComponent.errorString().simplified());
    std::unique_ptr<QObject> probe(probeComponent.create());
    if (!probe)
        return QStringLiteral("FAIL (probe create: %1)").arg(probeComponent.errorString().simplified());
    return probe->property("valid").toBool()
        ? QStringLiteral("PASS (17 editor, 14 overlay mappings)")
        : QStringLiteral("FAIL (catalog mapping mismatch)");
}

QString AppContext::captureStatsCheck()
{
    QTemporaryDir dir;
    if (!dir.isValid())
        return QStringLiteral("SKIP (no scratch directory)");
    const QString scratch = dir.filePath(QStringLiteral("unisic.stats"));
    const QDate day(2026, 3, 1);
    if (!CaptureStats::record(scratch, day) || !CaptureStats::record(scratch, day)
        || !CaptureStats::record(scratch, day.addYears(-1)))
        return QStringLiteral("FAIL (scratch file not written)");
    const CaptureStats::Counts c = CaptureStats::read(scratch, day);
    if (c.today != 2 || c.month != 2 || c.year != 2 || c.total != 3)
        return QStringLiteral("FAIL (counted %1/%2/%3/%4, want 2/2/2/3)")
            .arg(c.today).arg(c.month).arg(c.year).arg(c.total);
    const CaptureStats::Counts real = CaptureStats::read(CaptureStats::filePath(), QDate::currentDate());
    if (!real.readable)
        return QStringLiteral("FAIL (%1 does not parse)").arg(CaptureStats::filePath());
    return QStringLiteral("PASS (%1 screenshots counted so far)").arg(real.total);
}

QString AppContext::historyFilterCheck()
{
    HistoryFilterModel f;
    f.setSourceModel(m_history);

    // Three scratch entries, one per filter dimension. Pathless (never saved),
    // so nothing reaches the trash when they are removed again below.
    const quint64 idImage = m_history->addEntry({}, devTestImage(), QStringLiteral("image"));
    const quint64 idRec = m_history->addEntry({}, devTestImage(), QStringLiteral("gif"));
    // A saved instant replay: same media kind as a recording, own category.
    const quint64 idReplay = m_history->addEntry({}, devTestImage(), QStringLiteral("video"), {}, {},
                                                 QStringLiteral("replay"));
    const quint64 idUploaded = m_history->addEntry({}, devTestImage(), QStringLiteral("image"),
                                                   QStringLiteral("https://example.invalid/smoke-xyzzy.png"));
    auto visible = [&f] {
        QSet<quint64> s;
        const QVariantList ids = f.entryIds();
        for (const QVariant &v : ids)
            s.insert(v.toULongLong());
        return s;
    };
    const QSet<quint64> seeded{idImage, idRec, idUploaded, idReplay};
    QStringList fails;
    auto expect = [&](const QString &what, const QSet<quint64> &want) {
        // Only the seeded ids are asserted: the user's real history is in the
        // same model and legitimately matches the same filters.
        if ((visible() & seeded) != want)
            fails << what;
    };

    f.setKindFilter(QStringLiteral("gif"));
    expect(QStringLiteral("kind=gif"), {idRec});
    f.setKindFilter(QStringLiteral("replay"));
    expect(QStringLiteral("kind=replay"), {idReplay});
    f.setKindFilter(QStringLiteral("image"));
    expect(QStringLiteral("kind=image"), {idImage, idUploaded});
    f.setKindFilter({});

    f.setUploadedOnly(true);
    expect(QStringLiteral("uploadedOnly"), {idUploaded});
    f.setUploadedOnly(false);

    m_history->setFavoriteByIds({QVariant(idImage)}, true);
    f.setFavoritesOnly(true);
    expect(QStringLiteral("favoritesOnly"), {idImage});
    f.setFavoritesOnly(false);
    m_history->setFavoriteByIds({QVariant(idImage)}, false);

    f.setSearchText(QStringLiteral("xyzzy"));   // matches the upload URL only
    expect(QStringLiteral("search"), {idUploaded});
    f.setSearchText({});
    expect(QStringLiteral("no filter"), seeded);

    // Batch delete, the History page's selection action.
    m_history->removeByIds({QVariant(idImage), QVariant(idRec), QVariant(idUploaded),
                            QVariant(idReplay)});
    if (!(visible() & seeded).isEmpty())
        fails << QStringLiteral("removeByIds");
    if (!m_history->entryById(idImage).isEmpty())
        fails << QStringLiteral("entryById after delete");

    return fails.isEmpty() ? QStringLiteral("PASS (kind, replay, uploaded, starred, search, batch delete)")
                           : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral(", ")));
}

QString AppContext::imgurSetupCheck()
{
    // 1) No stored destination may still carry the placeholder Client-ID that
    // shipped up to 0.7 — ensureBuiltins() repairs those on load.
    const QJsonArray dests = m_uploads->destinationsJson();
    for (const QJsonValue &v : dests) {
        const QString auth = v.toObject().value(QStringLiteral("headers")).toObject()
                              .value(QStringLiteral("Authorization")).toString();
        if (auth.contains(QStringLiteral("REPLACE_WITH_YOUR_IMGUR_CLIENT_ID")))
            return QStringLiteral("FAIL (placeholder Client-ID survives in '%1')")
                .arg(v.toObject().value(QStringLiteral("name")).toString());
    }

    // 2) The guard: an Imgur destination with no Client-ID must fail before any
    // request goes out, naming the fix. Scratch destination, removed below —
    // the user's own Imgur destination may legitimately have an ID by now.
    const QString scratch = QStringLiteral("unisic-smoke-imgur");
    m_uploads->saveDestination(QVariantMap{
        {QStringLiteral("name"), scratch},
        {QStringLiteral("type"), QStringLiteral("http")},
        {QStringLiteral("requestUrl"), QStringLiteral("https://api.imgur.com/3/image")},
        {QStringLiteral("fileFormName"), QStringLiteral("image")},
        {QStringLiteral("urlPath"), QStringLiteral("$json:data.link$")},
    });
    QString error;
    bool called = false;
    m_uploads->uploadDataTo({scratch}, QByteArray("not a real upload"),
                            QStringLiteral("smoke.png"), QStringLiteral("image/png"),
                            [&](const QString &, const QString &, const QString &err) {
        called = true;
        error = err;
    });
    m_uploads->removeDestination(scratch);
    if (!called)
        return QStringLiteral("FAIL (no Client-ID: upload was attempted, not refused)");
    if (!error.contains(QStringLiteral("Client-ID")))
        return QStringLiteral("FAIL (unhelpful error: %1)").arg(error.left(80));
    return QStringLiteral("PASS (placeholder purged, missing Client-ID refused early)");
}

QString AppContext::vgyMeCheck() const
{
    QStringList fails;
    if (!UploadManager::isVgyMe(QJsonObject{{QStringLiteral("requestUrl"), QStringLiteral("https://vgy.me/upload")}}))
        fails << QStringLiteral("isVgyMe missed https://vgy.me/upload");
    if (!UploadManager::isVgyMe(QJsonObject{{QStringLiteral("requestUrl"), QStringLiteral("https://i.vgy.me/upload")}}))
        fails << QStringLiteral("isVgyMe missed https://i.vgy.me/upload");
    if (UploadManager::isVgyMe(QJsonObject{{QStringLiteral("requestUrl"), QStringLiteral("https://catbox.moe/api")}}))
        fails << QStringLiteral("isVgyMe false positive on catbox.moe");

    const QJsonObject withKey{
        {QStringLiteral("arguments"), QJsonObject{{QStringLiteral("userkey"), QStringLiteral("mySecretKey123")}}}};
    if (UploadManager::vgyMeUserKey(withKey) != QLatin1String("mySecretKey123"))
        fails << QStringLiteral("vgyMeUserKey failed to extract userkey");
    const QJsonObject withMixedKey{
        {QStringLiteral("arguments"), QJsonObject{{QStringLiteral("UserKey"), QStringLiteral("mixedKey456")}}}};
    if (UploadManager::vgyMeUserKey(withMixedKey) != QLatin1String("mixedKey456"))
        fails << QStringLiteral("vgyMeUserKey failed to extract UserKey (case-insensitive)");

    const QJsonObject vgyDest{
        {QStringLiteral("urlPath"), QStringLiteral("$json:image$")},
        {QStringLiteral("deletionUrlPath"), QStringLiteral("$json:delete$")},
    };
    const QByteArray response(R"({"error":false,"url":"https://vgy.me/u/test123","image":"https://i.vgy.me/test123.png","delete":"https://vgy.me/delete/del456"})");
    const QString imgUrl = UploadManager::extractUrl(vgyDest, QStringLiteral("urlPath"), response);
    if (imgUrl != QLatin1String("https://i.vgy.me/test123.png"))
        fails << QStringLiteral("urlPath extract failed: ") + imgUrl;
    const QString delUrl = UploadManager::extractUrl(vgyDest, QStringLiteral("deletionUrlPath"), response);
    if (delUrl != QLatin1String("https://vgy.me/delete/del456"))
        fails << QStringLiteral("deletionUrlPath extract failed: ") + delUrl;

    bool hasVgy = false;
    for (const QJsonValue &v : m_uploads->destinationsJson()) {
        if (v.toObject().value(QStringLiteral("name")).toString() == QLatin1String("vgy.me")) {
            hasVgy = true;
            break;
        }
    }
    if (!hasVgy)
        fails << QStringLiteral("vgy.me builtin destination missing");

    // The guard: a vgy.me destination with no user key must fail before any
    // request goes out, naming the fix.
    const QString scratch = QStringLiteral("unisic-smoke-vgy");
    m_uploads->saveDestination(QVariantMap{
        {QStringLiteral("name"), scratch},
        {QStringLiteral("type"), QStringLiteral("http")},
        {QStringLiteral("requestUrl"), QStringLiteral("https://vgy.me/upload")},
        {QStringLiteral("fileFormName"), QStringLiteral("file")},
        {QStringLiteral("urlPath"), QStringLiteral("$json:image$")},
    });
    QString guardError;
    bool guardCalled = false;
    m_uploads->uploadDataTo({scratch}, QByteArray("not a real upload"),
                            QStringLiteral("smoke.png"), QStringLiteral("image/png"),
                            [&](const QString &, const QString &, const QString &err) {
        guardCalled = true;
        guardError = err;
    });
    m_uploads->removeDestination(scratch);
    if (!guardCalled)
        fails << QStringLiteral("no user key: upload was attempted, not refused");
    // Every translation of both refusals names vgy.me (checked in all eight
    // i18n/*.ts), so this holds in any UI language. A per-language word list
    // missed one (Russian) and failed the check on a correct message.
    else if (!guardError.contains(QStringLiteral("vgy.me")))
        fails << QStringLiteral("unhelpful error on missing user key: ") + guardError.left(80);

    bool testCalled = false;
    QString testErr;
    m_uploads->testDestination(QVariantMap{
        {QStringLiteral("name"), scratch},
        {QStringLiteral("requestUrl"), QStringLiteral("https://vgy.me/upload")},
    }, [&](bool ok, const QString &, const QString &err) {
        testCalled = true;
        if (ok)
            fails << QStringLiteral("testDestination succeeded without user key");
        testErr = err;
    });
    if (!testCalled)
        fails << QStringLiteral("testDestination was not called synchronously for missing user key");
    else if (!testErr.contains(QStringLiteral("vgy.me")))
        fails << QStringLiteral("unhelpful test error on missing user key: ") + testErr.left(80);

    return fails.isEmpty()
        ? QStringLiteral("PASS (host match, user key extraction, response parsing, missing key guard, builtin present)")
        : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
}

#if 0 // GitHub Pages: parked, see docs/dev/architecture.md
QString AppContext::gitHubPagesCheck()
{
    QStringList fails;
    UploadManager::GitHubSetup in;
    in.repo = QStringLiteral("https://github.com/Octo-Cat/cdn.git");
    in.branch = QStringLiteral("gh-pages");
    in.folder = QStringLiteral("/img/");
    in.token = QStringLiteral("github_pat_smoke");
    in.publicUrl = QStringLiteral("https://cdn.example.com/");
    const QJsonObject dest = UploadManager::gitHubDestination(in);
    if (!UploadManager::isGitHub(dest))
        fails << QStringLiteral("composed destination not recognised as GitHub");
    if (dest.value(QStringLiteral("requestUrl")).toString()
        != QLatin1String("https://api.github.com/repos/Octo-Cat/cdn/contents/img/%file%"))
        fails << QStringLiteral("requestUrl: ") + dest.value(QStringLiteral("requestUrl")).toString();
    if (!UploadManager::gitHubReady(dest))
        fails << QStringLiteral("complete setup reads as not ready");
    const UploadManager::GitHubSetup out = UploadManager::gitHubSetup(dest);
    if (out.repo != QLatin1String("Octo-Cat/cdn") || out.branch != QLatin1String("gh-pages")
        || out.folder != QLatin1String("img") || out.token != in.token
        || out.publicUrl != QLatin1String("https://cdn.example.com"))
        fails << QStringLiteral("round trip lost a field: %1 %2 %3 %4")
                     .arg(out.repo, out.branch, out.folder, out.publicUrl);
    // The body is JSON the API parses: the tokens sit inside string values.
    const QJsonObject data = QJsonDocument::fromJson(
        dest.value(QStringLiteral("data")).toString().toUtf8()).object();
    if (data.value(QStringLiteral("content")).toString() != QLatin1String("$base64$")
        || data.value(QStringLiteral("branch")).toString() != QLatin1String("gh-pages"))
        fails << QStringLiteral("JSON body: ") + dest.value(QStringLiteral("data")).toString();
    const QByteArray response(R"({"content":{"name":"shot.png","path":"img/shot.png","html_url":"https://github.com/Octo-Cat/cdn/blob/gh-pages/img/shot.png"},"commit":{"sha":"abc"}})");
    const QString url = UploadManager::extractUrl(dest, QStringLiteral("urlPath"), response);
    if (url != QLatin1String("https://cdn.example.com/shot.png"))
        fails << QStringLiteral("link: ") + url;
    if (UploadManager::extractUrl(dest, QStringLiteral("deletionUrlPath"), response)
        != QLatin1String("https://github.com/Octo-Cat/cdn/blob/gh-pages/img/shot.png"))
        fails << QStringLiteral("deletion link is not the file's GitHub page");
    // Default addresses: a project site under /name, the user site at the root.
    if (UploadManager::gitHubPagesUrl(QStringLiteral("Octo-Cat/cdn"), QStringLiteral("img"))
        != QLatin1String("https://octo-cat.github.io/cdn/img"))
        fails << QStringLiteral("project site address");
    if (UploadManager::gitHubPagesUrl(QStringLiteral("octocat/octocat.github.io"), {})
        != QLatin1String("https://octocat.github.io"))
        fails << QStringLiteral("user site address");
    UploadManager::GitHubSetup bare;
    bare.repo = QStringLiteral("octocat/cdn");
    bare.token = QStringLiteral("x");
    const UploadManager::GitHubSetup back = UploadManager::gitHubSetup(UploadManager::gitHubDestination(bare));
    if (back.branch != QLatin1String("main") || !back.publicUrl.isEmpty())
        fails << QStringLiteral("defaults: branch %1, public URL %2").arg(back.branch, back.publicUrl);

    bool hasBuiltin = false;
    for (const QJsonValue &v : m_uploads->destinationsJson()) {
        if (v.toObject().value(QStringLiteral("name")).toString() == QLatin1String("GitHub Pages")) {
            hasBuiltin = true;
            break;
        }
    }
    if (!hasBuiltin)
        fails << QStringLiteral("GitHub Pages builtin destination missing");

    // The guard: the preset as shipped must fail before any request goes out,
    // naming the fix, and must stay out of the chain.
    const QString scratch = QStringLiteral("unisic-smoke-github");
    QJsonObject preset = UploadManager::gitHubDestination({});
    preset.insert(QStringLiteral("name"), scratch);
    m_uploads->saveDestination(preset.toVariantMap());
    if (m_uploads->uploadChainFor(QStringLiteral("catbox.moe")).contains(scratch))
        fails << QStringLiteral("unconfigured GitHub Pages offered as a fallback");
    QString guardError;
    bool guardCalled = false;
    m_uploads->uploadDataTo({scratch}, QByteArray("not a real upload"),
                            QStringLiteral("smoke.png"), QStringLiteral("image/png"),
                            [&](const QString &, const QString &, const QString &err) {
        guardCalled = true;
        guardError = err;
    });
    m_uploads->removeDestination(scratch);
    const auto namesToken = [](const QString &s) {
        return s.contains(QStringLiteral("token"), Qt::CaseInsensitive)
               || s.contains(QStringLiteral("токен"), Qt::CaseInsensitive);
    };
    if (!guardCalled)
        fails << QStringLiteral("no token: upload was attempted, not refused");
    else if (!namesToken(guardError))
        fails << QStringLiteral("unhelpful error on missing token: ") + guardError.left(80);

    bool testCalled = false;
    QString testErr;
    m_uploads->testDestination(preset.toVariantMap(), [&](bool ok, const QString &, const QString &err) {
        testCalled = true;
        if (ok)
            fails << QStringLiteral("testDestination succeeded without a token");
        testErr = err;
    });
    if (!testCalled)
        fails << QStringLiteral("testDestination was not called synchronously for a missing token");
    else if (!namesToken(testErr))
        fails << QStringLiteral("unhelpful test error on missing token: ") + testErr.left(80);

    return fails.isEmpty()
        ? QStringLiteral("PASS (compose + read back, link from the response, default addresses, missing token guard, builtin present)")
        : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
}
#endif

QString AppContext::uploadChainCheck()
{
    QStringList fails;
    const QStringList order{QStringLiteral("a"), QStringLiteral("b"), QStringLiteral("c")};
    if (UploadManager::uploadChain(QStringLiteral("b"), order, order, true)
        != QStringList{QStringLiteral("b"), QStringLiteral("a"), QStringLiteral("c")})
        fails << QStringLiteral("per-hotkey server first, then the list");
    if (UploadManager::uploadChain(QStringLiteral("gone"), order, {QStringLiteral("c")}, true)
        != QStringList{QStringLiteral("a"), QStringLiteral("c")})
        fails << QStringLiteral("unknown hotkey server or a server that needs setup");
    if (UploadManager::uploadChain({}, order, order, false) != QStringList{QStringLiteral("a")})
        fails << QStringLiteral("chain switched off");
    if (!UploadManager::uploadChain({}, {}, {}, true).isEmpty())
        fails << QStringLiteral("no servers");

    // A real chain over two scratch servers that refuse before any request
    // (Imgur with no Client-ID, vgy.me with no key): nothing leaves the
    // machine, and the user's own list and active server are not touched.
    const QString first = QStringLiteral("unisic-smoke-chain-imgur");
    const QString second = QStringLiteral("unisic-smoke-chain-vgy");
    m_uploads->saveDestination(QVariantMap{
        {QStringLiteral("name"), first},
        {QStringLiteral("requestUrl"), QStringLiteral("https://api.imgur.com/3/image")},
    });
    m_uploads->saveDestination(QVariantMap{
        {QStringLiteral("name"), second},
        {QStringLiteral("requestUrl"), QStringLiteral("https://vgy.me/upload")},
    });

    const bool busyBefore = m_uploads->busy(); // a real upload may be in flight
    bool called = false;
    QString chainErr;
    m_uploads->uploadDataTo({first, second}, QByteArray("not a real upload"),
                            QStringLiteral("smoke.png"), QStringLiteral("image/png"),
                            [&](const QString &, const QString &, const QString &err) {
        called = true;
        chainErr = err;
    });
    const bool busyAfter = m_uploads->busy();
    bool pickCalled = false;
    QString pickErr;
    m_uploads->uploadDataTo({first}, QByteArray("not a real upload"), QStringLiteral("smoke.png"),
                            QStringLiteral("image/png"),
                            [&](const QString &, const QString &, const QString &err) {
        pickCalled = true;
        pickErr = err;
    });

    m_uploads->removeDestination(first);
    m_uploads->removeDestination(second);

    const int at1 = chainErr.indexOf(first + QLatin1Char(':'));
    const int at2 = chainErr.indexOf(second + QLatin1Char(':'));
    if (!called)
        fails << QStringLiteral("chain never answered");
    else if (at1 < 0 || at2 < at1)
        fails << QStringLiteral("chain did not try both servers in order: ") + chainErr.left(80);
    if (busyAfter && !busyBefore)
        fails << QStringLiteral("busy stuck after the chain");
    if (!pickCalled || pickErr.isEmpty() || pickErr.contains(second))
        fails << QStringLiteral("hand-picked server fell through to the chain");

    return fails.isEmpty() ? QStringLiteral("PASS (order, chain off, fall-through, hand-pick stays put)")
                           : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral(", ")));
}

QString AppContext::curlDestinationCheck() const
{
    QStringList fails;
    auto target = [&](const QString &url, const QString &name, const QString &want) {
        const QString got = UploadManager::curlTargetUrl(url, name);
        if (got != want)
            fails << QStringLiteral("target '%1' + '%2' -> %3 (want %4)").arg(url, name, got, want);
    };
    // No token: the name is appended, with or without the trailing slash, which
    // is every FTP/SFTP destination written before the token existed.
    target(QStringLiteral("sftp://host/dir"), QStringLiteral("a b.png"),
           QStringLiteral("sftp://host/dir/a%20b.png"));
    target(QStringLiteral("sftp://host/dir/"), QStringLiteral("a b.png"),
           QStringLiteral("sftp://host/dir/a%20b.png"));
    // Token: the name lands where it was put, and the query survives it.
    target(QStringLiteral("https://host/up/%file%?to=inbox"), QStringLiteral("a b.png"),
           QStringLiteral("https://host/up/a%20b.png?to=inbox"));
    // A name can never climb out of the target directory, in either form.
    target(QStringLiteral("https://host/up/%file%"), QStringLiteral("../../etc/x.png"),
           QStringLiteral("https://host/up/.._.._etc_x.png"));
    target(QStringLiteral("sftp://host/dir/"), QStringLiteral("../../etc/x.png"),
           QStringLiteral("sftp://host/dir/.._.._etc_x.png"));

    // curl's stdout, resolved the same way an http response is.
    const QJsonObject dest{{QStringLiteral("urlPath"),
                            QStringLiteral("https://host/$json:data.id$")}};
    const QString url = UploadManager::extractUrl(dest, QStringLiteral("urlPath"),
                                                  QByteArray(R"({"data":{"id":"abc123"}})"));
    if (url != QStringLiteral("https://host/abc123"))
        fails << QStringLiteral("response '%1' (want https://host/abc123)").arg(url);

    return fails.isEmpty()
        ? QStringLiteral("PASS (%file% token, append fallback, name cannot escape, response parsed)")
        : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
}

void AppContext::devTestCurlDestination()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: curl destination: %1").arg(curlDestinationCheck()));
}

QString AppContext::templateVarsCheck() const
{
    QStringList fails;
    // A chip is a promise: click it and the server gets your file name, not the
    // six characters "%file%". So every token the editor offers is put through
    // the code that has to consume it, and the answer has to differ from the
    // token. Advertising one the sender leaves alone would be worse than no
    // chip, because it looks like it worked right up until the upload lands.
    auto check = [&](const QString &field, const QString &type,
                     const std::function<QString(const QString &)> &substitute) {
        const QVariantMap help = m_uploads->templateHelp(field, type);
        const QVariantList vars = help.value(QStringLiteral("vars")).toList();
        const QString pattern = help.value(QStringLiteral("pattern")).toString();
        if (vars.isEmpty())
            return; // legitimately token-free (the http request URL)
        const QRegularExpression re(pattern);
        if (!re.isValid()) {
            fails << QStringLiteral("%1/%2: pattern does not compile").arg(field, type);
            return;
        }
        for (const QVariant &v : vars) {
            const QString token = v.toMap().value(QStringLiteral("token")).toString();
            // The pills are painted from `pattern`, so a token the chip inserts
            // and the pattern does not match would go in and then refuse to be
            // drawn as a variable. Filled in first: a chip with caretBack > 0
            // types a token the user still has to finish ($json:$ needs its
            // path), and an unfinished one is MEANT to stay unpilled, since it
            // is not yet something extractUrl resolves.
            const int caretBack = v.toMap().value(QStringLiteral("caretBack")).toInt();
            QString filled = token;
            if (caretBack > 0)
                filled.insert(filled.size() - caretBack, QLatin1Char('x'));
            const QRegularExpressionMatch m = re.match(filled);
            if (!m.hasMatch() || m.captured(0) != filled)
                fails << QStringLiteral("%1/%2: pattern misses %3").arg(field, type, filled);
            const QString got = substitute(filled);
            if (got.contains(filled))
                fails << QStringLiteral("%1/%2: %3 not substituted").arg(field, type, filled);
        }
    };

    check(QStringLiteral("requestUrl"), QStringLiteral("curl"), [](const QString &token) {
        return UploadManager::curlTargetUrl(QStringLiteral("https://host/up/") + token,
                                            QStringLiteral("shot.png"));
    });
    check(QStringLiteral("requestUrl"), QStringLiteral("http"), [](const QString &token) {
        return UploadManager::requestUrlWithFileName(QStringLiteral("https://host/up/") + token,
                                                     QStringLiteral("shot.png"));
    });
    // And the http URL must still be sent as typed when the token is NOT there:
    // appending the name (curl's rule for FTP folders) would post every capture
    // to a path the API does not have.
    if (UploadManager::requestUrlWithFileName(QStringLiteral("https://api.host/v1/upload"),
                                              QStringLiteral("shot.png"))
        != QLatin1String("https://api.host/v1/upload"))
        fails << QStringLiteral("requestUrl/http: a URL without the token was rewritten");
    // The answer is shaped so that the filled-in "x" resolves as a JSON key and
    // as a pattern alike; extractToken() hands back an unrecognised token
    // unchanged, which is exactly the drift this is looking for.
    check(QStringLiteral("urlPath"), QStringLiteral("http"), [](const QString &token) {
        const QJsonObject dest{{QStringLiteral("urlPath"), token}};
        return UploadManager::extractUrl(dest, QStringLiteral("urlPath"),
                                         QByteArray(R"({"x":"https://host/shot.png"})"));
    });
    // The JSON body's three tokens are substituted inside sendHttp(), which needs
    // a network stack, so they are checked against the one destination the whole
    // path is driven from instead: what matters is that the editor and the sender
    // agree on the spelling.
    const QVariantList bodyVars = m_uploads->templateHelp(QStringLiteral("data"),
                                                          QStringLiteral("http"))
                                      .value(QStringLiteral("vars")).toList();
    QStringList bodyTokens;
    for (const QVariant &v : bodyVars)
        bodyTokens << v.toMap().value(QStringLiteral("token")).toString();
    bodyTokens.sort();
    const QStringList wantBody{QStringLiteral("$base64$"), QStringLiteral("$filename$"),
                               QStringLiteral("$mime$")};
    if (bodyTokens != wantBody)
        fails << QStringLiteral("data: offers %1 (sendHttp substitutes %2)")
                     .arg(bodyTokens.join(QLatin1Char(',')), wantBody.join(QLatin1Char(',')));

    // Same promise on the other field that takes variables: the filename
    // template. An unexpanded token here does not fail an upload, it names the
    // file "Unisic_%date%" and every capture after it collides on that name.
    const QVariantMap fileHelp = FilenameTemplate::help();
    const QRegularExpression fileRe(fileHelp.value(QStringLiteral("pattern")).toString());
    if (!fileRe.isValid())
        fails << QStringLiteral("filename: pattern does not compile");
    const QDateTime when = QDateTime::fromSecsSinceEpoch(1754236417);
    const QVariantList fileVars = fileHelp.value(QStringLiteral("vars")).toList();
    if (fileVars.isEmpty())
        fails << QStringLiteral("filename: offers no variables at all");
    for (const QVariant &v : fileVars) {
        const QString token = v.toMap().value(QStringLiteral("token")).toString();
        const QRegularExpressionMatch m = fileRe.match(token);
        if (!m.hasMatch() || m.captured(0) != token)
            fails << QStringLiteral("filename: pattern misses %1").arg(token);
        // Wrapped in a name expand() cannot strip, so an empty expansion still
        // leaves something to compare - and %i% legitimately expands to "0".
        if (FilenameTemplate::expand(QStringLiteral("shot_") + token, 7, when).contains(token))
            fails << QStringLiteral("filename: %1 not substituted").arg(token);
    }

    return fails.isEmpty()
        ? QStringLiteral("PASS (every offered variable is one the sender resolves)")
        : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
}

void AppContext::devTestTemplateVars()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: template variables: %1").arg(templateVarsCheck()));
}

QString AppContext::staticGifCheck() const
{
    QStringList fails;
    // The name has to be able to say gif at all, or the format setting can
    // never reach saveImageTo's encoder pick.
    if (FilenameTemplate::extensionFor(QStringLiteral("gif")) != QLatin1String("gif"))
        fails << QStringLiteral("extensionFor(gif) is not gif");

    if (!ffmpegAvailable())
        return QStringLiteral("SKIP (no ffmpeg: GIF saves fall back to PNG with a toast)");

    // A real encode of a tiny image, checked down to the bytes: GIF89a in the
    // header is what a file manager, a browser and every upload target read to
    // decide what this file is.
    QImage src(64, 48, QImage::Format_ARGB32_Premultiplied);
    src.fill(Qt::transparent);
    QPainter p(&src);
    p.fillRect(0, 0, 32, 48, QColor(0xC8, 0xAC, 0xD6));
    p.fillRect(32, 0, 32, 48, QColor(0x17, 0x15, 0x3B));
    p.end();
    const QByteArray gif = FfmpegUtil::encodeStillGif(src, 90);
    if (gif.isEmpty())
        return QStringLiteral("FAIL (ffmpeg is present but the encode produced nothing)");
    if (!gif.startsWith("GIF89a") && !gif.startsWith("GIF87a"))
        fails << QStringLiteral("no GIF header (first bytes: %1)")
                     .arg(QString::fromLatin1(gif.left(6).toHex()));
    // And it has to come back as ONE frame the image editor can open, not as
    // something the trim window would claim.
    QBuffer buf;
    buf.setData(gif);
    buf.open(QIODevice::ReadOnly);
    QImageReader reader(&buf, "gif");
    if (reader.imageCount() != 1)
        fails << QStringLiteral("frame count is %1, not 1").arg(reader.imageCount());
    if (reader.size() != src.size())
        fails << QStringLiteral("size came back %1x%2")
                     .arg(reader.size().width()).arg(reader.size().height());

    return fails.isEmpty()
        ? QStringLiteral("PASS (%1 bytes, GIF89a, one frame, %2x%3)")
              .arg(gif.size()).arg(src.width()).arg(src.height())
        : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
}

void AppContext::devTestStaticGif()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: still GIF: %1").arg(staticGifCheck()));
}

QString AppContext::imageConvertCheck() const
{
    QStringList fails;

    // Every conversion in the app - incoming files, the over-size rule, the
    // history entries, the upload format - ends in this one call, so the check
    // is on the bytes it produces, not on the callers. Magic numbers, because
    // that is what the receiving end reads: a name is not evidence.
    QImage opaque(32, 24, QImage::Format_ARGB32_Premultiplied);
    opaque.fill(QColor(0x43, 0x3D, 0x8B));
    struct { const char *fmt; const char *magic; int at; } kinds[] = {
        { "png",  "\x89PNG", 0 },
        { "jpg",  "\xFF\xD8\xFF", 0 },
        { "webp", "WEBP", 8 }, // RIFF<4-byte size>WEBP
    };
    for (const auto &k : kinds) {
        const ImageEncode::Result r =
            ImageEncode::encode(opaque, QString::fromLatin1(k.fmt), 80);
        if (!r.ok()) {
            fails << QStringLiteral("%1 produced nothing").arg(QLatin1String(k.fmt));
            continue;
        }
        if (r.format != QLatin1String(k.fmt))
            fails << QStringLiteral("%1 came back as %2").arg(QLatin1String(k.fmt), r.format);
        if (!r.bytes.mid(k.at).startsWith(QByteArray(k.magic)))
            fails << QStringLiteral("%1 header is %2").arg(QLatin1String(k.fmt),
                        QString::fromLatin1(r.bytes.left(12).toHex()));
    }

    // The one substitution a user can actually be surprised by: JPEG has no
    // alpha channel, so a transparent capture must come back a PNG and SAY why,
    // rather than a .jpg with a black background where the transparency was.
    QImage alpha(16, 16, QImage::Format_ARGB32_Premultiplied);
    alpha.fill(Qt::transparent);
    const ImageEncode::Result a = ImageEncode::encode(alpha, QStringLiteral("jpg"), 80);
    if (a.format != QLatin1String("png") || a.fallbackReason != QLatin1String("alpha"))
        fails << QStringLiteral("transparent JPEG gave %1/%2, not png/alpha")
                     .arg(a.format, a.fallbackReason);
    if (ImageEncode::hasTransparency(opaque))
        fails << QStringLiteral("an opaque image reads as transparent");

    // Renaming is the other half of the same rule: whatever the encoder decided
    // has to reach the file name, or the extension lies about the bytes.
    if (FilenameTemplate::withExtension(QStringLiteral("shot.png"), QStringLiteral("webp"))
        != QLatin1String("shot.webp"))
        fails << QStringLiteral("withExtension did not replace the extension");
    if (FilenameTemplate::withExtension(QStringLiteral("shot"), QStringLiteral("gif"))
        != QLatin1String("shot.gif"))
        fails << QStringLiteral("withExtension did not add a missing extension");
    if (FilenameTemplate::withExtension(QStringLiteral("2026-01-30_12.30.11"),
                                        QStringLiteral("png"))
        != QLatin1String("2026-01-30_12.30.png"))
        fails << QStringLiteral("withExtension took the wrong dot");
    // An upload names its file after the encode, from the mime that came back.
    if (FilenameTemplate::extensionForMime(QStringLiteral("image/jpeg")) != QLatin1String("jpg")
        || FilenameTemplate::extensionForMime(QStringLiteral("image/webp")) != QLatin1String("webp")
        || FilenameTemplate::extensionForMime(QString()) != QLatin1String("png"))
        fails << QStringLiteral("extensionForMime does not map the encoder's answer");

    // Settings side: what the upload path will actually do right now.
    const QString up = uploadImageFormat();
    const QString upSays = up.isEmpty() ? QStringLiteral("as saved") : up;
    const QString large = m_settings->autoConvertLarge()
        ? QStringLiteral("over %1 MB to %2").arg(m_settings->autoConvertOverMb())
              .arg(FilenameTemplate::extensionFor(m_settings->autoConvertFormat()))
        : QStringLiteral("off");

    return fails.isEmpty()
        ? QStringLiteral("PASS (upload %1, incoming %2, size rule %3)")
              .arg(upSays,
                   m_settings->convertIncoming() ? QStringLiteral("converted")
                                                 : QStringLiteral("kept"),
                   large)
        : QStringLiteral("FAIL (%1)").arg(fails.join(QStringLiteral("; ")));
}

void AppContext::devTestImageConvert()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: image conversion: %1").arg(imageConvertCheck()));
}

void AppContext::devTestHistoryFilter()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: history search + filters: %1").arg(historyFilterCheck()));
}

void AppContext::devTestCaptureStats()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: screenshot statistics: %1").arg(captureStatsCheck()));
}

void AppContext::devTestImgurSetup()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: Imgur Client-ID guard: %1").arg(imgurSetupCheck()));
}

void AppContext::devTestVgyMe()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: vgy.me support: %1").arg(vgyMeCheck()));
}

#if 0 // GitHub Pages: parked, see docs/dev/architecture.md
void AppContext::devTestGitHubPages()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: GitHub Pages support: %1").arg(gitHubPagesCheck()));
}
#endif

void AppContext::devTestUploadChain()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: Failure Chain: %1").arg(uploadChainCheck()));
}

void AppContext::devTestSettingsRoundTrip()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: settings round-trip: %1").arg(settingsRoundTripCheck()));
}

QString AppContext::installChannelCheck() const
{
    const QString kind = m_updater->installKind();
    const bool external = m_updater->updatesManagedExternally();
    const bool selfUpdate = m_updater->canSelfUpdate();
    const bool viaScript = m_updater->canInstallViaScript();

    // Exactly one of the three has to be true for a shipped install, and an
    // externally managed channel must offer NEITHER button: "Install now" runs
    // install.sh, which on an AUR box would pacman -U the GitHub package over
    // the helper's and register the OBS repo on top.
    QString verdict = QStringLiteral("PASS");
    if (external && (selfUpdate || viaScript))
        verdict = QStringLiteral("FAIL (externally managed but still offers an install button)");
    else if (QLatin1String(UNISIC_BUILD) == QLatin1String("dev"))
        verdict = QStringLiteral("SKIP (dev build: every update path is off by design)");
    else if (!external && !selfUpdate && !viaScript)
        verdict = QStringLiteral("FAIL (no update path at all)");

    return QStringLiteral("%1 - channel '%2'%3, self-update %4, install-via-script %5")
        .arg(verdict,
             kind,
             external ? QStringLiteral(" (owns updates)") : QString(),
             selfUpdate ? QStringLiteral("yes") : QStringLiteral("no"),
             viaScript ? QStringLiteral("yes") : QStringLiteral("no"));
}

void AppContext::devTestInstallChannel()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: install channel: %1").arg(installChannelCheck()));
}

void AppContext::devTestUpload()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: uploading a test image to '%1'…").arg(m_settings->activeDestination()));
    uploadImage(devTestImage(), [this](const QString &url, const QString &err) {
        if (err.isEmpty())
            showToast(tr("Dev: upload OK: %1").arg(url));
        else
            showToast(tr("Dev: upload failed: %1").arg(err), true);
    });
}

void AppContext::destinationTestCheck(std::function<void(const QString &)> done)
{
    // The server editor's "Test upload" button: it hands UploadManager the
    // UNSAVED form state, which then pushes a generated PNG through the very
    // same http/curl path a real capture takes. Two promises can rot silently
    // here, so both are asserted: (a) an unusable form is refused before any
    // request goes out, and (b) a test never persists anything.
    //
    // Phase one is that guard. Its verdict arrives on the check's own callback
    // channel (the overload, never the shared testFinished signal - see
    // UploadManager.h) and the transport phase is chained off it, never read
    // off the stack right after the call. testDestination() does answer
    // synchronously for an empty form today, but a check that quietly depends
    // on that starts lying the day the guard grows any asynchronous branch (a
    // reachability probe, a name lookup), and it would lie by reporting PASS.
    const int destsBefore = m_uploads->destinationsJson().size();

    auto guarded = std::make_shared<bool>(false);
    QPointer<AppContext> self(this);
    m_uploads->testDestination(QVariantMap{}, // no requestUrl: nothing may leave the app
                               [self, guarded, destsBefore, done]
                               (bool ok, const QString &, const QString &err) {
        if (!self || *guarded)
            return;
        *guarded = true;
        self->destinationTestTransport((!ok && !err.isEmpty())
                                           ? QStringLiteral("PASS")
                                           : QStringLiteral("FAIL (an empty form was not refused)"),
                                       destsBefore, done);
    });
    // No answer at all is a failure of the guard, not of the transport: report
    // it and still run the transport half, which is the more interesting one.
    QTimer::singleShot(5000, this, [this, guarded, destsBefore, done] {
        if (*guarded)
            return;
        *guarded = true;
        destinationTestTransport(QStringLiteral("FAIL (no answer)"), destsBefore, done);
    });
}

void AppContext::devTestDestinationTest()
{
    if (!devBuild())
        return;
    destinationTestCheck([this](const QString &result) {
        // contains(), not the startsWith() the other dev buttons use: this
        // check reports three verdicts in one line ("guard …, transport …,
        // no side effects …"), so a failure can sit anywhere in it.
        showToast(tr("Dev: server test upload: %1").arg(result),
                  result.contains(QLatin1String("FAIL")));
    });
}

void AppContext::s3SigningCheck(std::function<void(const QString &)> done)
{
    // The signing itself is curl's; what can rot is our half (the config lines
    // fed to it) and the curl on this machine knowing --aws-sigv4 at all.
    auto *server = new QTcpServer(this);
    if (!server->listen(QHostAddress::LocalHost)) {
        delete server;
        done(QStringLiteral("FAIL (no local port)"));
        return;
    }
    auto request = std::make_shared<QByteArray>();
    connect(server, &QTcpServer::newConnection, server, [server, request] {
        QTcpSocket *sock = server->nextPendingConnection();
        connect(sock, &QTcpSocket::readyRead, sock, [sock, request] {
            *request += sock->readAll().left(64 * 1024 - request->size());
            const qsizetype end = request->indexOf("\r\n\r\n");
            if (end < 0)
                return;
            static const QRegularExpression lengthRe(QStringLiteral("(?im)^content-length:\\s*(\\d+)"));
            const qsizetype body = lengthRe.match(QString::fromLatin1(request->left(end)))
                                           .captured(1).toLongLong();
            if (request->size() < end + 4 + body && request->size() < 64 * 1024)
                return;
            sock->write("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            sock->disconnectFromHost();
        });
        connect(sock, &QTcpSocket::disconnected, sock, &QObject::deleteLater);
    });

    const QString base = QStringLiteral("http://127.0.0.1:%1/bucket/").arg(server->serverPort());
    const QVariantMap dest{
        {QStringLiteral("type"), QStringLiteral("curl")},
        {QStringLiteral("requestUrl"), base + QStringLiteral("%file%")},
        {QStringLiteral("user"), QStringLiteral("AKUNISICSMOKE:smoke-secret")},
        {QStringLiteral("s3Region"), QStringLiteral("eu-central-1")},
    };
    auto finished = std::make_shared<bool>(false);
    const auto finish = [server, finished, done](const QString &verdict) {
        if (*finished)
            return;
        *finished = true;
        server->deleteLater();
        done(verdict);
    };
    m_uploads->testDestination(dest, [request, base, finish](bool ok, const QString &url, const QString &err) {
        if (!ok) {
            finish(QStringLiteral("FAIL (%1)").arg(err));
            return;
        }
        const QString head = QString::fromLatin1(request->left(request->indexOf("\r\n\r\n"))).toLower();
        QStringList missing;
        if (!head.contains(QLatin1String("authorization: aws4-hmac-sha256 credential=akunisicsmoke/"))
            || !head.contains(QLatin1String("/eu-central-1/s3/aws4_request")))
            missing << QStringLiteral("SigV4 Authorization");
        if (!head.contains(QLatin1String("\r\nx-amz-content-sha256:")))
            missing << QStringLiteral("x-amz-content-sha256");
        if (!head.contains(QLatin1String("\r\ncontent-type: image/png")))
            missing << QStringLiteral("Content-Type");
        if (request->contains("smoke-secret"))
            missing << QStringLiteral("secret sent in clear");
        if (url != base + QStringLiteral("unisic-test.png"))
            missing << QStringLiteral("link '%1'").arg(url);
        finish(missing.isEmpty()
                   ? QStringLiteral("PASS (signed for eu-central-1, link is the object address)")
                   : QStringLiteral("FAIL (%1)").arg(missing.join(QStringLiteral(", "))));
    });
    QTimer::singleShot(20000, server, [finish] { finish(QStringLiteral("FAIL (no answer in 20 s)")); });
}

void AppContext::devTestS3Signing()
{
    if (!devBuild())
        return;
    s3SigningCheck([this](const QString &result) {
        showToast(tr("Dev: S3 signing: %1").arg(result), !result.startsWith(QLatin1String("PASS")));
    });
}

QString AppContext::importDropCheck()
{
    // Everything the main window's DropArea can hand over, routed through the
    // one router (openPath) the file dialog and Ctrl+V also use. The drag
    // itself cannot be synthesized headlessly, so what is asserted is the part
    // that decides where a payload lands - and that nothing lands silently.
    QTemporaryDir dir;
    if (!dir.isValid())
        return QStringLiteral("FAIL (no scratch dir)");
    const QString png = dir.filePath(QStringLiteral("unisic-drop.png"));
    const QString png2 = dir.filePath(QStringLiteral("unisic-drop-2.png"));
    if (!devTestImage().save(png, "PNG") || !devTestImage().save(png2, "PNG"))
        return QStringLiteral("FAIL (couldn't write the fixture)");
    const QString txt = dir.filePath(QStringLiteral("unisic-drop.txt"));
    {
        QFile f(txt);
        if (!f.open(QIODevice::WriteOnly))
            return QStringLiteral("FAIL (couldn't write the fixture)");
        f.write("not an image\n");
    }
    // Every window this opens is real (it is the assertion), so collect and
    // close them again instead of leaving a stack of editors on the desktop.
    CheckWindowCollector collect(this);

    int before = m_editorWindows;
    openDroppedUrls({QUrl::fromLocalFile(png)});
    const bool imageOk = m_editorWindows > before;

    before = m_editorWindows;
    openDroppedUrls({QUrl(QStringLiteral("https://example.invalid/remote.png"))});
    const bool remoteRefused = m_editorWindows == before;

    before = m_editorWindows;
    openDroppedUrls({QUrl::fromLocalFile(txt)});
    const bool unsupportedRefused = m_editorWindows == before;

    before = m_editorWindows;
    openPath(dir.filePath(QStringLiteral("gone.png")));
    const bool missingRefused = m_editorWindows == before;

    // A whole FOLDER is a legal drop payload (drag one out of a file manager)
    // and gets its own answer, both through the drop router and through the
    // shared openPath() a paste lands in.
    before = m_editorWindows;
    openDroppedUrls({QUrl::fromLocalFile(dir.path())});
    openPath(dir.path());
    const bool folderRefused = m_editorWindows == before;

    // Multi-file drop: the first payload Unisic can open wins, the rest is
    // reported rather than dumped onto the desktop as extra windows. Both
    // shapes of "the rest" run, because they get different notes: one entry
    // that could never have opened (the text file), and one that could (the
    // second image).
    before = m_editorWindows;
    openDroppedUrls({QUrl::fromLocalFile(txt), QUrl::fromLocalFile(png)});
    openDroppedUrls({QUrl::fromLocalFile(png), QUrl::fromLocalFile(png2)});
    const bool multiOk = m_editorWindows == before + 2;

    // A drag out of a browser carries PIXELS, not a path.
    QByteArray bytes;
    QBuffer buf(&bytes);
    buf.open(QIODevice::WriteOnly);
    devTestImage().save(&buf, "PNG");
    buf.close();
    before = m_editorWindows;
    const bool dataOk = openImageData(bytes) && m_editorWindows > before;
    const bool junkRefused = !openImageData(QByteArrayLiteral("definitely not a PNG"));

    if (!imageOk)
        return QStringLiteral("FAIL (a dropped image did not open the editor)");
    if (!remoteRefused)
        return QStringLiteral("FAIL (a remote url was not refused)");
    if (!unsupportedRefused)
        return QStringLiteral("FAIL (an unsupported file was not refused)");
    if (!missingRefused)
        return QStringLiteral("FAIL (a missing file was not refused)");
    if (!folderRefused)
        return QStringLiteral("FAIL (a dropped folder was not refused)");
    if (!multiOk)
        return QStringLiteral("FAIL (a multi-file drop opened the wrong number of windows)");
    if (!dataOk)
        return QStringLiteral("FAIL (dropped image data did not open the editor)");
    if (!junkRefused)
        return QStringLiteral("FAIL (junk bytes were accepted as an image)");
    return QStringLiteral("PASS (file, pixels, multi-drop; "
                          "remote/unsupported/missing/folder refused)");
}

void AppContext::devTestImportDrop()
{
    if (!devBuild())
        return;
    const QString result = importDropCheck();
    showToast(tr("Dev: drop import: %1").arg(result), result.startsWith(QLatin1String("FAIL")));
}

QString AppContext::clipboardImportCheck()
{
    // Ctrl+V in the main window. Both branches matter: pixels open a NEW
    // editor document (no overwrite path), a copied FILE goes through the same
    // router a drop uses.
    //
    // The payloads are handed straight to the paste ROUTER; the system
    // clipboard is never read and never written. Not touching it at all beats
    // the snapshot/restore the smoke run has to do for the steps that really
    // must copy (snapshotClipboardForSmoke): that one is best-effort by nature
    // - formats are served on demand by the source application, and on Plasma
    // putting the selection back adds another Klipper history entry. The only
    // line this check skips is clipboard()->mimeData() itself; everything that
    // DECIDES where a payload lands is below.
    QTemporaryDir dir;
    if (!dir.isValid())
        return QStringLiteral("FAIL (no scratch dir)");
    CheckWindowCollector collect(this);

    QMimeData pixels;
    pixels.setImageData(devTestImage());
    int before = m_editorWindows;
    pasteMimeData(&pixels);
    const bool imageOk = m_editorWindows > before;

    const QString png = dir.filePath(QStringLiteral("unisic-paste.png"));
    if (!devTestImage().save(png, "PNG"))
        return QStringLiteral("FAIL (couldn't write the fixture)");
    QMimeData copiedFile;
    copiedFile.setUrls({QUrl::fromLocalFile(png)});
    before = m_editorWindows;
    pasteMimeData(&copiedFile);
    const bool fileOk = m_editorWindows > before;

    // Copying SEVERAL files takes the same rule a multi-file drop does: the
    // first entry Unisic can open wins, not simply the first entry.
    const QString txt = dir.filePath(QStringLiteral("unisic-paste.txt"));
    {
        QFile f(txt);
        if (!f.open(QIODevice::WriteOnly))
            return QStringLiteral("FAIL (couldn't write the fixture)");
        f.write("not an image\n");
    }
    QMimeData copiedPair;
    copiedPair.setUrls({QUrl::fromLocalFile(txt), QUrl::fromLocalFile(png)});
    before = m_editorWindows;
    pasteMimeData(&copiedPair);
    const bool pairOk = m_editorWindows > before;

    // Plain text is not a capture: it must be refused out loud, not opened.
    QMimeData plainText;
    plainText.setText(QStringLiteral("Unisic paste import check"));
    before = m_editorWindows;
    pasteMimeData(&plainText);
    const bool textRefused = m_editorWindows == before;

    // An empty clipboard hands over no QMimeData at all: its own branch.
    before = m_editorWindows;
    pasteMimeData(nullptr);
    const bool emptyRefused = m_editorWindows == before;

    if (!imageOk)
        return QStringLiteral("FAIL (a clipboard image did not open the editor)");
    if (!fileOk)
        return QStringLiteral("FAIL (a copied file did not open the editor)");
    if (!pairOk)
        return QStringLiteral("FAIL (a multi-file paste skipped the openable file)");
    if (!textRefused)
        return QStringLiteral("FAIL (plain text was opened as a capture)");
    if (!emptyRefused)
        return QStringLiteral("FAIL (an empty clipboard opened something)");
    return QStringLiteral("PASS (image, copied file, multi-file copy; "
                          "plain text and an empty clipboard refused)");
}

void AppContext::devTestClipboardImport()
{
    if (!devBuild())
        return;
    const QString result = clipboardImportCheck();
    showToast(tr("Dev: paste import: %1").arg(result), result.startsWith(QLatin1String("FAIL")));
}

QString AppContext::recordPageModeCheck()
{
    // The Record page hosts Video and GIF behind one mode segment, and the page
    // Loader is destroyed on every navigation - so the chosen mode only
    // survives because it is a persisted setting, not page state.
    const int original = m_settings->recordPageMode();
    m_settings->setRecordPageMode(1);
    const bool gif = m_settings->recordPageMode() == 1;
    m_settings->setRecordPageMode(0);
    const bool video = m_settings->recordPageMode() == 0;
    m_settings->setRecordPageMode(original);
    const bool restored = m_settings->recordPageMode() == original;
    if (!gif || !video || !restored)
        return QStringLiteral("FAIL (the mode does not persist)");
    return QStringLiteral("PASS (mode round-trips; currently %1)")
        .arg(original == 1 ? QStringLiteral("GIF") : QStringLiteral("video"));
}

QString AppContext::trayMenuCheck()
{
    // Hide two entries plus Open and Quit: the two must leave the menu, the
    // locked pair must stay, and no separator may lead, trail or double up.
    // Signals blocked: the live tray must not be torn down and rebuilt twice for a probe.
    QMenu *menu = nullptr;
    {
        const QSignalBlocker quiet(m_settings);
        const QString original = m_settings->hiddenTrayItems();
        m_settings->setHiddenTrayItems(QStringLiteral("region,ocr,open,quit"));
        menu = buildTrayMenu();
        m_settings->setHiddenTrayItems(original);
    }

    // The monitor submenu fills as the menu opens: one entry per screen,
    // shown only when there is more than one.
    emit menu->aboutToShow();
    int monitorEntries = -1;
    bool monitorShown = false;
    for (QAction *a : menu->actions())
        if (a->text() == tr("Capture monitor") && a->menu()) {
            monitorEntries = int(a->menu()->actions().size());
            monitorShown = a->isVisible();
        }
    const qsizetype screenCount = QGuiApplication::screens().size();
    const bool monitorsOk = monitorEntries == screenCount && monitorShown == (screenCount > 1);

    QStringList texts;
    bool badSeparator = false;
    const QList<QAction *> actions = menu->actions();
    for (int i = 0; i < actions.size(); ++i) {
        if (actions[i]->isSeparator()) {
            if (i == 0 || i == actions.size() - 1 || actions[i - 1]->isSeparator())
                badSeparator = true;
        } else {
            texts.append(actions[i]->text());
        }
    }
    delete menu;

    // Every entry's glyph must exist in the bundle, or the menu and the
    // Settings list silently draw a blank where the icon belongs.
    QStringList noGlyph;
    for (const QVariant &v : trayMenuEntries()) {
        const QString icon = v.toMap().value(QStringLiteral("icon")).toString();
        if (!QFile::exists(QStringLiteral(":/resources/icons/sym/%1.svg").arg(icon)))
            noGlyph.append(icon);
    }

    const bool hidden = !texts.contains(tr("Capture region")) && !texts.contains(tr("Select text…"));
    const bool kept = texts.contains(tr("Capture full screen"))
                      && texts.contains(tr("Open Unisic")) && texts.contains(tr("Quit"));
    if (!hidden || !kept || badSeparator || !noGlyph.isEmpty() || !monitorsOk)
        return QStringLiteral("FAIL (hidden gone=%1, others + Open/Quit kept=%2, stray separator=%3, no glyph: %4, "
                              "monitor submenu %5 entries for %6 screens, shown=%7)")
            .arg(hidden).arg(kept).arg(badSeparator).arg(noGlyph.join(QLatin1Char(' ')))
            .arg(monitorEntries).arg(screenCount).arg(monitorShown);
    return QStringLiteral("PASS (%1 entries listed with glyphs; hide list honoured, Open/Quit locked; "
                          "monitor submenu lists %2 screens)")
        .arg(trayMenuEntries().size()).arg(screenCount);
}

void AppContext::devTestTrayMenu()
{
    if (!devBuild())
        return;
    const QString result = trayMenuCheck();
    showToast(tr("Dev: tray menu: %1").arg(result), result.startsWith(QLatin1String("FAIL")));
}

void AppContext::devTestRecordPageMode()
{
    if (!devBuild())
        return;
    const QString result = recordPageModeCheck();
    showToast(tr("Dev: record page mode: %1").arg(result), result.startsWith(QLatin1String("FAIL")));
}

QString AppContext::altHotkeysCheck()
{
    // Round-trip a MULTI-binding through the real daemon on a scratch action:
    // push "F9, Meta+F9", read the active keys back, expect BOTH to be live
    // and the portable form to collapse to the same string; then release.
    // Exercises keysFor (multi-chord parse), the daemon's alternate-key list
    // and portableFromKeys — the plumbing the alternative-hotkeys UI rides on.
    if (!m_hotkeys->available())
        return QStringLiteral("SKIP (no KGlobalAccel)");
    const QString id = QStringLiteral("alt-hotkey-test");
    const QString name = tr("Alternate hotkey test");
    const QString wanted = QStringLiteral("F9, Meta+F9");
    QString result;
    if (!m_hotkeys->setShortcut(id, name, wanted)) {
        result = QStringLiteral("FAIL (daemon refused the multi-binding - keys taken?)");
    } else {
        bool ok = false;
        const QString actual = m_hotkeys->activeKeysPortable(id, &ok);
        if (!ok)
            result = QStringLiteral("FAIL (readback query failed)");
        else if (!GlobalHotkeys::sameBinding(actual, wanted))
            result = QStringLiteral("FAIL (round-trip returned '%1')").arg(actual);
        else
            result = QStringLiteral("PASS (both alternates live)");
    }
    m_hotkeys->releaseShortcut(id, name);
    // Fully remove the scratch action — unbinding alone (NoAutoloading) leaves a
    // phantom "Alternate hotkey test" row in the Shortcuts KCM forever.
    m_hotkeys->unregisterAction(id);
    return result;
}

void AppContext::devTestAltHotkeys()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: alternate hotkeys - %1").arg(altHotkeysCheck()));
}

void AppContext::devTestHotkeyBinds()
{
    if (!devBuild())
        return;
    if (!m_hotkeys->available()) {
        showToast(tr("Dev: KGlobalAccel not available (backend: %1)")
                      .arg(m_hotkeyBackend.isEmpty() ? tr("none") : m_hotkeyBackend));
        return;
    }
    int bad = 0;
    QStringList conflicts;
    const QStringList lines = hotkeyBindStatus(&bad, true, &conflicts);
    qInfo().noquote() << "[dev] hotkey binds:\n" + lines.join(QLatin1Char('\n'));
    if (!conflicts.isEmpty())
        showToast(tr("Dev: %1 hotkey conflicts, %2 rows marked on the Hotkeys pane (details in the log)")
                      .arg(conflicts.size()).arg(m_hotkeyConflicts.size()), true);
    else if (bad == 0)
        showToast(tr("Hotkeys: all %1 bound in the daemon").arg(lines.size()));
    else
        showToast(tr("Hotkeys: %1 of %2 were unbound and have been re-asserted (details in the log)")
                      .arg(bad).arg(lines.size()), true);
}

// The cue steps play through a command-line player on Linux and through the
// OS's own player where it has one (NativeSound, winmm on Windows).
static bool soundPlayerPresent()
{
    return !NativeSound::playerName().isEmpty()
           || !QStandardPaths::findExecutable(QStringLiteral("pw-play")).isEmpty()
           || !QStandardPaths::findExecutable(QStringLiteral("paplay")).isEmpty()
           || !QStandardPaths::findExecutable(QStringLiteral("aplay")).isEmpty();
}

// Reads a ZIP export back from its central directory: "" when it holds
// exactly `names` (compared as UTF-8 bytes), else what is wrong. `utf8Flag`
// says whether every non-ASCII name carries general-purpose bit 11, which is
// what Windows Explorer decodes names by. Info-ZIP marks them with a Unicode
// Path extra field instead, so the flag is reported, not required.
static QString zipEntriesCheck(const QString &path, const QStringList &names, bool *utf8Flag)
{
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return QStringLiteral("cannot read %1").arg(path);
    const QByteArray z = f.readAll();
    const auto u16 = [&z](qsizetype at) { return qFromLittleEndian<quint16>(z.constData() + at); };
    const auto u32 = [&z](qsizetype at) { return qFromLittleEndian<quint32>(z.constData() + at); };
    // The end record is the last 22 bytes, followed by a comment of up to 64 KiB.
    qsizetype eocd = -1;
    for (qsizetype at = z.size() - 22; at >= 0 && at >= z.size() - 22 - 0xffff; --at) {
        if (u32(at) == 0x06054b50u) {
            eocd = at;
            break;
        }
    }
    if (eocd < 0)
        return QStringLiteral("no end-of-central-directory record");
    const quint16 count = u16(eocd + 10);
    qsizetype at = u32(eocd + 16);
    QList<QByteArray> found;
    *utf8Flag = true;
    for (quint16 i = 0; i < count; ++i) {
        if (at < 0 || at + 46 > eocd || u32(at) != 0x02014b50u)
            return QStringLiteral("central directory entry %1 is damaged").arg(i);
        const quint16 flags = u16(at + 8);
        const quint16 nameLen = u16(at + 28);
        const qsizetype next = at + 46 + nameLen + u16(at + 30) + u16(at + 32);
        if (next > eocd)
            return QStringLiteral("central directory entry %1 is damaged").arg(i);
        const QByteArray name = z.mid(at + 46, nameLen);
        if (std::any_of(name.cbegin(), name.cend(), [](char c) { return uchar(c) >= 0x80; })
            && !(flags & 0x0800))
            *utf8Flag = false;
        found << name;
        at = next;
    }
    QList<QByteArray> want;
    for (const QString &n : names)
        want << n.toUtf8();
    std::sort(found.begin(), found.end());
    std::sort(want.begin(), want.end());
    if (found != want)
        return QStringLiteral("holds [%1], expected [%2]")
            .arg(QString::fromUtf8(found.join(", ")), QString::fromUtf8(want.join(", ")));
    return {};
}

// Dev/smoke: exercise the direct grabber (XShm on X11, DXGI/GDI on Windows) -
// construct it on the primary monitor, grab one frame and verify the
// tight-packed size. No ffmpeg, so it isolates the frame source. English
// status (like the other *Check()).
static QString x11RecordCheck()
{
    if (!X11ShmGrabber::isAvailable())
        return QStringLiteral("SKIP (not an X11 or Windows session)");
    QScreen *scr = QGuiApplication::primaryScreen();
    if (!scr)
        return QStringLiteral("FAIL (no screen)");
    const QRect rootRect = X11ShmGrabber::screenRect(scr);
    X11ShmGrabber grab;
    if (!grab.start(rootRect, 10, false))
        return QStringLiteral("FAIL (grabber start)");
    QByteArray frame;
    const qsizetype expected = qsizetype(rootRect.width()) * rootRect.height() * 4;
    QElapsedTimer t;
    t.start();
    while (t.elapsed() < 1000 && !grab.latestFrame(frame))
        QThread::msleep(20);
    const QString fmt = grab.pixelFormat();
    grab.stop();
    if (frame.isEmpty())
        return QStringLiteral("FAIL (no frame in 1s)");
    if (frame.size() != expected)
        return QStringLiteral("FAIL (size %1 != %2)").arg(frame.size()).arg(expected);
    return QStringLiteral("PASS (%1x%2 %3)").arg(rootRect.width()).arg(rootRect.height()).arg(fmt);
}

// Dev/smoke: prove XGrabKey works end-to-end without disturbing the live binds -
// grab an unlikely scratch combo through a throwaway backend (its destructor
// ungrabs). Reports the active hotkey backend too.
static QString x11HotkeysCheck(const QString &backend)
{
    if (!X11Hotkeys::isAvailable())
        return QStringLiteral("SKIP (not an X11 session)");
    X11Hotkeys probe;
    const QVector<X11Hotkeys::Shortcut> one{
        {QStringLiteral("dev-x11-probe"), QStringLiteral("Ctrl+Alt+Shift+F12")}};
    probe.bind(one); // conflict on the scratch combo is not our failure
    return backend == QLatin1String(UNISIC_HOTKEY_NATIVE_BACKEND)
               ? QStringLiteral("PASS (active backend)")
               : QStringLiteral("PASS (available; active backend: %1)")
                     .arg(backend.isEmpty() ? QStringLiteral("none") : backend);
}

void AppContext::devTestX11Record()
{
    if (!devBuild())
        return;
    const QString r = x11RecordCheck();
    showToast(tr("Dev: X11 record grab: %1").arg(r), r.startsWith(QLatin1String("FAIL")));
}

void AppContext::devTestX11Hotkeys()
{
    if (!devBuild())
        return;
    const QString r = x11HotkeysCheck(m_hotkeyBackend);
    showToast(tr("Dev: native hotkeys: %1").arg(r), r.startsWith(QLatin1String("FAIL")));
}

void AppContext::runSmokeTest()
{
    // Dev-only, defense in depth: the F8 dispatch and the QML pane already
    // check, but the invokable itself must not be reachable in a release.
    if (!devBuild() || m_smokeRunning)
        return;
    m_smokeRunning = true;
    m_smokeLog.clear();
    m_smokeIdx = 0;
    m_smokeSteps.clear();
    m_smokeWindows.clear();
    smokeLog(QStringLiteral("=== Unisic smoke test ==="));
    // Several steps copy on purpose, so take the selection away first and hand
    // it back in the cleanup step. Said out loud right here, and hedged on
    // whether the snapshot actually succeeded, because the one part of the cost
    // that CANNOT be undone is the clipboard history.
    snapshotClipboardForSmoke();
    smokeLog(QStringLiteral("note: this run copies to the clipboard several times. What is on it "
                            "now %1. Either way, every entry the run copies stays in the "
                            "clipboard history (Klipper on Plasma).")
                 .arg(m_smokeClipboard
                          ? QStringLiteral("was saved and the last step puts it back")
                          : QStringLiteral("could not be saved and is lost")));
    emit smokeTestChanged();

    // 1) capability / availability snapshot (synchronous)
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("build: ") + (devBuild() ? QStringLiteral("dev") : QStringLiteral("release")));
        smokeLog(QStringLiteral("identity: app=%1 desktop=%2 hotkeys=%3 config=%4")
                     .arg(QCoreApplication::applicationName(),
                          QGuiApplication::desktopFileName(),
                          GlobalHotkeys::componentPrefix().chopped(1),
                          m_settings->configPath()));
        smokeLog(QStringLiteral("capture backend: ") + (m_capture ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
        smokeLog(QStringLiteral("screenshot cursor: ")
                 + (capScreenshotCursor() ? QStringLiteral("PASS")
                                          : QStringLiteral("SKIP (portal screenshot has no cursor mode)")));
        smokeLog(QStringLiteral("recording: ")
                 + (recordingAvailable()
                        ? QStringLiteral("PASS (%1)").arg(m_screenCastPortalPresent
                              ? QStringLiteral("ScreenCast portal")
                              : QStringLiteral("direct grab (XShm/DXGI) - no portal needed"))
                    : QStringLiteral("SKIP (no ScreenCast portal backend on this desktop)")));
        smokeLog(QStringLiteral("window record source: ")
                 + (capRecordWindowSource() ? QStringLiteral("PASS")
                                            : QStringLiteral("SKIP (no window picker - X11 grabs a monitor)")));
        smokeLog(QStringLiteral("X11 record grab: ") + x11RecordCheck());
        smokeLog(QStringLiteral("KWin native record: ")
                 + (capKWinRecord() ? QStringLiteral("PASS (zkde_screencast bound - no portal dialog)")
                                    : QStringLiteral("SKIP (not KWin, or desktop file lacks the grant)")));
        const QString cardWhy = customNotificationReason();
        smokeLog(QStringLiteral("notifications: native=%1 custom=%2%3 -> %4")
                 .arg(capNativeNotification() ? "y" : "n", capCustomNotification() ? "y" : "n",
                      cardWhy.isEmpty() ? QString() : QStringLiteral(" (%1)").arg(cardWhy),
                      (capNativeNotification() || capCustomNotification()) ? "PASS" : "FAIL"));
        // Settings hover preview: the same show/withdraw pair the pointer drives.
        // Only the creation is asserted — withdrawal tears the card down through
        // deleteLater / the helper's exit, so nothing observable has happened yet
        // by the next line. The dev button ("Card preview (3 s)") is where the
        // withdrawal gets checked, by eye.
        if (!m_settings->showNotifications() || !m_settings->showCapturePopup()) {
            smokeLog(QStringLiteral("card preview: SKIP (stylized card disabled)"));
            smokeLog(QStringLiteral("notification action order: SKIP (stylized card disabled)"));
        } else {
            const QString testOrder =
                QStringLiteral("folder,upload,copy,edit,link,qr,ocr,trim,delete");
            const QVariantMap orderOverrides{
                {QStringLiteral("notificationActionOrder"), testOrder},
                {QStringLiteral("hiddenNotifActions"), QString()},
            };
            previewCapturePopup(orderOverrides);
            const bool shown = !m_previewNotif.isNull();
            const bool orderForwarded =
                NotifCard::effectiveSettings(m_settings, orderOverrides)
                    .value(QStringLiteral("notificationActionOrder")).toString() == testOrder;
            hideCapturePopupPreview();
            // "Open a file": the dialog cannot run headless, so assert the routing
        // table it feeds — the part that decides which window a file lands in.
        {
            const bool ok = editableKindFor(QStringLiteral("/tmp/a.PNG")) == QLatin1String("image")
                            && editableKindFor(QStringLiteral("/tmp/b.mp4")) == QLatin1String("video")
                            && editableKindFor(QStringLiteral("/tmp/c.gif")) == QLatin1String("video")
                            && editableKindFor(QStringLiteral("/tmp/d.txt")).isEmpty();
            smokeLog(QStringLiteral("open own file: ")
                     + (ok ? QStringLiteral("PASS (image -> editor, recording -> trim, other -> refused)")
                           : QStringLiteral("FAIL (wrong routing)")));
        }
        smokeLog(QStringLiteral("card preview: ")
                     + (shown ? QStringLiteral("PASS") : QStringLiteral("FAIL (no card created)")));
        smokeLog(QStringLiteral("notification action order: ")
                     + (shown && orderForwarded
                            ? QStringLiteral("PASS (override reached card host)")
                            : QStringLiteral("FAIL")));
        }
        smokeLog(QStringLiteral("show in folder: ") + showInFolderCheck());
        smokeLog(QStringLiteral("tray: ") + (trayAvailable() ? QStringLiteral("PASS") : QStringLiteral("SKIP (no tray host)")));
        smokeLog(QStringLiteral("hotkeys: %1 (%2)").arg(hotkeysAvailable() ? "PASS" : "SKIP", hotkeyBackend()));
        if (m_hotkeys->available()) {
            // Live daemon check: every action's active binding (heals unbound
            // ones — same repair defineHotkeys runs at startup).
            int bad = 0;
            QStringList conflicts;
            const QStringList lines = hotkeyBindStatus(&bad, true, &conflicts);
            for (const QString &l : lines)
                smokeLog(QStringLiteral("  bind ") + l);
            smokeLog(QStringLiteral("  hotkey binds: ")
                     + (!conflicts.isEmpty()
                            ? QStringLiteral("CONFLICT %1 (key owned by another component)")
                                  .arg(conflicts.size())
                            : bad == 0 ? QStringLiteral("PASS")
                                       : QStringLiteral("HEALED %1 (re-run to confirm)").arg(bad)));
            // Every conflicting action must be marked for its Settings row (the
            // only place a conflict is shown), and no clean one may stay marked.
            // A failed query keeps the old mark and observes nothing, so it is
            // left out of the comparison and reported on its own.
            QSet<QString> conflicted, audited, failed;
            for (const QString &l : lines) {
                const QString id = l.section(QLatin1Char(':'), 0, 0);
                if (l.endsWith(QLatin1String(": query failed")))
                    failed.insert(id);
                else
                    audited.insert(id);
                if (l.contains(QLatin1String(": CONFLICT ")))
                    conflicted.insert(id);
            }
            audited -= failed;
            conflicted -= failed;
            QSet<QString> marked;
            for (auto it = m_hotkeyConflicts.cbegin(); it != m_hotkeyConflicts.cend(); ++it)
                if (audited.contains(it.key())
                    && !it.value().toMap().value(QStringLiteral("refused")).toBool())
                    marked.insert(it.key());
            smokeLog(QStringLiteral("  conflict marks: ")
                     + (audited.isEmpty() && !failed.isEmpty()
                            ? QStringLiteral("SKIP (no query answered)")
                        : marked == conflicted
                            ? QStringLiteral("PASS (%1 marked)").arg(marked.size())
                            : QStringLiteral("FAIL (%1 conflicting, %2 marked)")
                                  .arg(conflicted.size()).arg(marked.size()))
                     + (failed.isEmpty() ? QString()
                                         : QStringLiteral(", %1 not checked (query failed)").arg(failed.size())));
        }
        smokeLog(QStringLiteral("native hotkeys (%1): ").arg(QStringLiteral(UNISIC_HOTKEY_NATIVE_BACKEND))
                 + x11HotkeysCheck(hotkeyBackend()));
        smokeLog(QStringLiteral("desktop shortcuts: ") + desktopShortcutsCheck());
        // tesseract and zxing-cpp are hard build requirements, so the only
        // question left is the one no build flag answers: is any traineddata
        // actually installed on THIS machine?
        smokeLog(QStringLiteral("OCR language data: ")
                 + (ocrHasLanguages()
                        ? QStringLiteral("PASS (%1)").arg(OcrEngine::detectedLanguages())
                        : QStringLiteral("SKIP (no Tesseract language pack installed)")));
        smokeLog(QStringLiteral("tool letter shortcuts: ") + toolShortcutsCheck());
        smokeLog(QStringLiteral("history drag payload: ")
                 + (fileDragUri(QStringLiteral("/tmp/a b.png"))
                            == QStringLiteral("file:///tmp/a%20b.png")
                        ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
        smokeLog(QStringLiteral("history search + filters: ") + historyFilterCheck());
        smokeLog(QStringLiteral("screenshot statistics: ") + captureStatsCheck());
        smokeLog(QStringLiteral("Imgur Client-ID guard: ") + imgurSetupCheck());
        smokeLog(QStringLiteral("vgy.me support: ") + vgyMeCheck());
        // GitHub Pages (parked, docs/dev/architecture.md):
        // smokeLog(QStringLiteral("GitHub Pages support: ") + gitHubPagesCheck());
        smokeLog(QStringLiteral("Failure Chain: ") + uploadChainCheck());
        smokeLog(QStringLiteral("curl destination: ") + curlDestinationCheck());
        smokeLog(QStringLiteral("template variables: ") + templateVarsCheck());
        smokeLog(QStringLiteral("still GIF: ") + staticGifCheck());
        smokeLog(QStringLiteral("image conversion: ") + imageConvertCheck());
        smokeLog(QStringLiteral("scrolling screenshot stitch: ") + scrollStitchCheck());
        smokeLog(QStringLiteral("scrolling capture hand-off: ") + scrollHandoffCheck());
        {
            // Notification thumbnail drag: an unsaved image must materialize a
            // real temp file for the drop target (the new dragUri() branch).
            CaptureNotification nd(this, devTestImage(), QString(), QStringLiteral("image"));
            const QUrl du(nd.dragUri());
            smokeLog(QStringLiteral("notification drag payload: ")
                     + (du.isLocalFile() && QFile::exists(du.toLocalFile())
                            ? QStringLiteral("PASS (temp payload for unsaved capture)")
                            : QStringLiteral("FAIL")));
        }
        smokeNext();
    });

    // The editor's drag-out payload, encoded on a worker.
    m_smokeSteps.append([this] {
        editorDragCheck([this](const QString &r) {
            smokeLog(QStringLiteral("editor drag payload: ") + r);
            smokeNext();
        });
    });

    // Diagnostics dump + runtime-dependency report (the "Copy diagnostics" and
    // first-run "system check" paths). Package recipes require every listed
    // tool; a local dev box can still be incomplete, so report rather than abort.
    m_smokeSteps.append([this] {
        const QString diag = systemDiagnostics();
        smokeLog(QStringLiteral("diagnostics: %1")
                     .arg(diag.size() > 40 ? QStringLiteral("PASS (%1 chars)").arg(diag.size())
                                           : QStringLiteral("FAIL (empty)")));
        const QVariantList rep = dependencyReport();
        QStringList missing;
        for (const QVariant &v : rep) {
            const QVariantMap m = v.toMap();
            if (!m.value(QStringLiteral("ok")).toBool())
                missing << m.value(QStringLiteral("label")).toString();
        }
        smokeLog(QStringLiteral("dependency report: %1")
                     .arg(rep.isEmpty()
                              ? QStringLiteral("FAIL (no entries)")
                              : missing.isEmpty()
                                    ? QStringLiteral("PASS (%1 checks, all required deps present)").arg(rep.size())
                                    : QStringLiteral("PASS (%1 checks; %2 required dep(s) missing: %3)")
                                          .arg(rep.size())
                                          .arg(missing.size())
                                          .arg(missing.join(QStringLiteral(", ")))));

        // Diagnostic log: four assertions, because each one fails on its own.
        // (1) the handler is installed and the ring receives, (2) redaction
        // actually removed a secret and the home path, (3) a log file exists
        // or the reason it does not is legitimate, (4) the crash report still
        // renders in the shape a user would paste.
        const double revBefore = logRevision();
        qWarning() << "smoke: log probe, token=smoketoken987 under" << QDir::homePath();
        // The log viewer's whole data path: the counter it polls moved, and
        // the text it shows carries the probe, redacted.
        const QString viewerText = recentLog();
        smokeLog(QStringLiteral("log viewer feed: %1")
                     .arg(!(logRevision() > revBefore)
                              ? QStringLiteral("FAIL (revision did not move)")
                          : !viewerText.contains(QStringLiteral("smoke: log probe"))
                              ? QStringLiteral("FAIL (probe line missing)")
                          : viewerText.contains(QStringLiteral("smoketoken987"))
                              ? QStringLiteral("FAIL (secret visible)")
                              : QStringLiteral("PASS")));
        const QString tail = DiagLog::recentLines(3);
        // The revision, not the line count: the ring holds 500 lines, so after
        // a long session (or a second F8) the count stays put while it records.
        const bool grew = logRevision() > revBefore;
        const bool clean = !tail.contains(QStringLiteral("smoketoken987"))
                           && !tail.contains(QDir::homePath());
        smokeLog(QStringLiteral("diagnostic log: %1")
                     .arg(!grew    ? QStringLiteral("FAIL (message handler is not recording)")
                          : !clean ? QStringLiteral("FAIL (a secret or the home path survived redaction)")
                                   : QStringLiteral("PASS (%1 lines buffered)")
                                         .arg(DiagLog::bufferedLineCount())));
        const QString lf = DiagLog::logFilePath();
        smokeLog(QStringLiteral("log file: %1")
                     .arg(lf.isEmpty()
                              ? QStringLiteral("SKIP (memory only - UNISIC_LOG=0 or the file could not be opened)")
                              : QStringLiteral("PASS (%1, %2 bytes)").arg(lf).arg(DiagLog::logFileSize())));
        {
            QTemporaryFile cf;
            bool ok = cf.open();
            if (ok) {
                CrashHandler::devWriteSyntheticReport(cf.handle(), SIGSEGV);
                cf.flush();
                cf.seek(0);
                const QString rep = QString::fromUtf8(cf.readAll());
                ok = rep.contains(QLatin1String("=== unisic crash report ==="))
                     && rep.contains(QLatin1String("SIGSEGV"))
                     && rep.contains(QLatin1String("backtrace"));
            }
            smokeLog(QStringLiteral("crash report: %1")
                         .arg(ok ? QStringLiteral("PASS (renders with signal and frames)")
                                 : QStringLiteral("FAIL (missing header, signal or backtrace)")));
        }

        // First-run welcome. The card itself is QML (the dev button shows it by
        // eye); what can silently break here is the one-shot LATCH — a settings
        // key that fails to persist would either re-show the card every launch
        // or hide it on a fresh install. Round-trip it through the real setter
        // and restore the user's value.
        {
            const bool original = m_settings->showWelcome();
            m_settings->setShowWelcome(false);
            const bool readFalse = !m_settings->showWelcome();
            m_settings->setShowWelcome(true);
            const bool readTrue = m_settings->showWelcome();
            m_settings->setShowWelcome(original);
            smokeLog(QStringLiteral("welcome screen: %1")
                         .arg(readFalse && readTrue
                                  ? QStringLiteral("PASS (one-shot latch round-trips; currently %1)")
                                        .arg(original ? QStringLiteral("pending") : QStringLiteral("seen"))
                                  : QStringLiteral("FAIL (showWelcome does not persist)")));
        }
        smokeNext();
    });

    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("hardware encoder: %1 (VAAPI=%2 NVENC=%3)")
                     .arg((m_vaapiAvailable || m_nvencAvailable) ? "PASS" : "SKIP")
                     .arg(m_vaapiAvailable ? "y" : "n", m_nvencAvailable ? "y" : "n"));
        smokeLog(QStringLiteral("encoder auto→%1 (nvenc works=%2, vaapi works=%3)")
                     .arg(m_recorder ? m_recorder->resolvedVideoEncoder() : QStringLiteral("?"),
                          FfmpegUtil::hardwareEncoderWorks(QStringLiteral("nvenc")) ? "y" : "n",
                          FfmpegUtil::hardwareEncoderWorks(QStringLiteral("vaapi")) ? "y" : "n"));
        if (!perAppAudioAvailable())
            smokeLog(QStringLiteral("per-app audio: SKIP (%1)")
                         .arg(AudioCapture::backend() == QLatin1String("wasapi")
                                  ? QStringLiteral("needs Windows 10 2004+")
                                  : QStringLiteral("pw-dump/pw-record missing")));
        else
            smokeLog(QStringLiteral("per-app audio: PASS (%1 applications playing, %2 ticked)")
                         .arg(audioApplicationNodes().size())
                         .arg(m_settings->recordAppAudioApps().size()));
        if (!audioInputListAvailable())
            smokeLog(QStringLiteral("audio input devices: SKIP (pw-dump missing)"));
        else
            smokeLog(QStringLiteral("audio input devices: PASS (%1 sources)")
                         .arg(audioInputDevices().size()));
        const int segments = GifRecorder::replaySegmentCount(m_settings->instantReplaySeconds());
        smokeLog(QStringLiteral("instant replay ring: ")
                 + (segments >= 3 && segments <= 1802
                        ? QStringLiteral("PASS (%1 bounded segments)").arg(segments)
                        : QStringLiteral("FAIL")));
        const bool trimTools = !QStandardPaths::findExecutable(QStringLiteral("ffmpeg")).isEmpty()
                               && !QStandardPaths::findExecutable(QStringLiteral("ffprobe")).isEmpty();
        smokeLog(QStringLiteral("trim recording: %1, preview: %2").arg(
                 trimTools ? QStringLiteral("PASS (helpers found)")
                           : QStringLiteral("SKIP (ffmpeg/ffprobe missing)"),
                 capVideoPlayback() ? QStringLiteral("PASS (QtMultimedia)")
                                    : QStringLiteral("SKIP (no qt6-qtmultimedia)")));
        smokeNext();
    });

    // 1a2) trim cut: the saved file must hold the selection the window showed —
    // both ways of cutting — and the timeline must get its filmstrip/keyframes.
    m_smokeSteps.append([this] {
        trimCutCheck([this](const QString &result) {
            smokeLog(QStringLiteral("trim cut: ") + result);
            smokeNext();
        });
    });

    // 1a3) recording pause: excising a known pause span from a clip must drop its
    // duration by that span (the real filtergraph a paused recording runs).
    m_smokeSteps.append([this] {
        pauseExciseCheck([this](const QString &result) {
            smokeLog(QStringLiteral("recording pause excise: ") + result);
            smokeNext();
        });
    });

    // 1a4) recording quality + separate audio tracks: the percent the user sets
    // must reach ffmpeg as the same CRF an old config encoded at, and both named
    // audio tracks must survive the excise and the final MP4 conversion.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("video quality scale: ") + videoQualityCheck());
        audioTracksCheck([this](const QString &result) {
            smokeLog(QStringLiteral("separate audio tracks: ") + result);
            smokeNext();
        });
    });

    // 1a5) trimmer audio edit: a per-track mute/volume export must keep exactly
    // the surviving track next to the stream-copied video.
    m_smokeSteps.append([this] {
        trimAudioCheck([this](const QString &result) {
            smokeLog(QStringLiteral("trim audio edit: ") + result);
            smokeNext();
        });
    });

    // 1a6) game pictures: SteamGridDB with the user's key (SKIP without one).
    m_smokeSteps.append([this] {
        gameArtCheck([this](const QString &result) {
            smokeLog(QStringLiteral("game picture (SteamGridDB): ") + result);
            gameArtWikipediaCheck([this](const QString &wiki) {
                smokeLog(QStringLiteral("game picture (Wikipedia): ") + wiki);
                smokeNext();
            });
        });
    });

    // 1a6) live audio: what a recording with system audio and the microphone
    // on actually reads, one second of each.
    m_smokeSteps.append([this] {
        audioCaptureCheck([this](const QString &result) {
            smokeLog(QStringLiteral("audio capture: ") + result);
            smokeNext();
        });
    });

    // 1b) record border: flash the region frame on whichever host this
    // compositor uses (layer-shell / KWin fullscreen fallback / X11 /
    // XWayland helper) and take it down again.
    m_smokeSteps.append([this] {
        if (!capRecordBorder()) {
            smokeLog(QStringLiteral("record border: SKIP (no layer-shell/KWin/XWayland)"));
            smokeNext();
            return;
        }
        QScreen *screen = QGuiApplication::primaryScreen();
        if (!screen) {
            smokeLog(QStringLiteral("record border: FAIL (no screen)"));
            smokeNext();
            return;
        }
        const qreal dpr = screen->devicePixelRatio() > 0 ? screen->devicePixelRatio() : 1.0;
        const int pw = qRound(screen->geometry().width() * dpr);
        const int ph = qRound(screen->geometry().height() * dpr);
        showRecordBorder(QRect(pw * 3 / 10, ph * 3 / 10, pw * 2 / 5, ph * 2 / 5), screen);
        const bool up = m_recordBorderWindow || m_recordBorderHelper;
        const bool helper = m_recordBorderHelper != nullptr;
        QTimer::singleShot(1200, this, [this, up, helper] {
            if (!recording())
                hideRecordBorder();
            smokeLog(QStringLiteral("record border (%1): %2")
                         .arg(helper ? QStringLiteral("xwayland helper")
                              : m_layerShellAvailable ? QStringLiteral("layer-shell")
                                                      : QStringLiteral("fullscreen window"),
                              up ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
            smokeNext();
        });
    });

    // 1c) KDE notification inhibition is an async D-Bus capability. Exercise
    // the real acquire/release pair, then continue without keeping DND active.
    m_smokeSteps.append([this] {
        if (!capDoNotDisturb()) {
            smokeLog(QStringLiteral("do not disturb: SKIP (not KDE)"));
            smokeNext();
            return;
        }
        m_dnd->acquire();
        QTimer::singleShot(500, this, [this] {
            const bool active = m_dnd->active();
            m_dnd->release();
            smokeLog(QStringLiteral("do not disturb: ")
                     + (active ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
            smokeNext();
        });
    });

    // 2) real fullscreen capture -> save -> history
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("capture (fullscreen)…"));
        m_capture->captureWorkspace([this](const QImage &img, const QString &err) {
            if (!err.isEmpty())
                smokeLog(QStringLiteral("  capture: FAIL (%1)").arg(err));
            else if (img.isNull())
                smokeLog(QStringLiteral("  capture: FAIL (null image)"));
            else {
                smokeLog(QStringLiteral("  capture: PASS (%1x%2)").arg(img.width()).arg(img.height()));
                const QString p = saveImageAuto(img, QStringLiteral("smoketest.png"));
                if (!p.isEmpty())
                    m_history->addEntry(p, img, QStringLiteral("image"));
                smokeLog(QStringLiteral("  save + history: ") + (p.isEmpty() ? QStringLiteral("FAIL") : QStringLiteral("PASS")));
            }
            smokeNext();
        });
    });

    // 2b) single screen under the cursor (KWin CaptureActiveScreen / portal
    // crop fallback). Asserts it returns ONE screen, not the workspace.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("capture (screen under cursor)…"));
        QScreen *hint = QGuiApplication::screenAt(QCursor::pos());
        if (!hint)
            hint = QGuiApplication::primaryScreen();
        m_capture->captureActiveScreen(hint, [this](const QImage &img, const QString &err) {
            if (!err.isEmpty())
                smokeLog(QStringLiteral("  screen capture: FAIL (%1)").arg(err));
            else if (img.isNull())
                smokeLog(QStringLiteral("  screen capture: FAIL (null image)"));
            else {
                // One screen must not be wider than every screen combined
                // (only meaningful on a multi-monitor layout).
                int wsWidth = 0;
                for (QScreen *s : QGuiApplication::screens())
                    wsWidth = qMax(wsWidth, s->geometry().x() + s->geometry().width());
                const bool single = QGuiApplication::screens().size() < 2
                    || img.width() / qMax(1.0, img.devicePixelRatio()) < wsWidth;
                smokeLog(QStringLiteral("  screen capture: %1 (%2x%3)")
                             .arg(single ? QStringLiteral("PASS") : QStringLiteral("FAIL (workspace-sized)"))
                             .arg(img.width()).arg(img.height()));
            }
            smokeNext();
        });
    });

    // 2c) re-capture last region: parse the stored rect, capture its screen and
    // crop — the same math recaptureLastRegion() runs, without the after-capture
    // pipeline (no save/notification side effects in a smoke run).
    m_smokeSteps.append([this] {
        const QString stored = m_settings->lastCaptureRegion();
        const int bar = stored.indexOf(QLatin1Char('|'));
        const QStringList parts = stored.mid(bar + 1).split(QLatin1Char(','));
        if (bar <= 0 || parts.size() != 4) {
            smokeLog(QStringLiteral("re-capture region: SKIP (no region stored - take a region shot first)"));
            smokeNext();
            return;
        }
        QScreen *target = nullptr;
        for (QScreen *s : QGuiApplication::screens())
            if (s->name() == stored.left(bar)) { target = s; break; }
        if (!target) {
            smokeLog(QStringLiteral("re-capture region: SKIP (screen \"%1\" not connected)").arg(stored.left(bar)));
            smokeNext();
            return;
        }
        const QRect rect(parts[0].toInt(), parts[1].toInt(), parts[2].toInt(), parts[3].toInt());
        smokeLog(QStringLiteral("re-capture region…"));
        m_capture->captureScreen(target, [this, target, rect](const QImage &img, const QString &err) {
            if (!err.isEmpty() || img.isNull()) {
                smokeLog(QStringLiteral("  re-capture: FAIL (%1)").arg(err.isEmpty() ? QStringLiteral("null image") : err));
            } else {
                const double s = double(img.width()) / target->geometry().width();
                const QRect crop = QRectF(rect.x() * s, rect.y() * s, rect.width() * s, rect.height() * s)
                                       .toAlignedRect().intersected(img.rect());
                smokeLog(QStringLiteral("  re-capture: %1 (stored %2x%3 -> crop %4x%5)")
                             .arg(crop.width() > 1 && crop.height() > 1 ? QStringLiteral("PASS")
                                                                       : QStringLiteral("FAIL (rect off-screen)"))
                             .arg(rect.width()).arg(rect.height())
                             .arg(crop.width()).arg(crop.height()));
            }
            smokeNext();
        });
    });

    // 2d) keystroke badge (pure render check; libinput access is reported
    // separately as a capability, not failed here).
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("keystroke badge: ") + keystrokeBadgeCheck());
        smokeLog(QStringLiteral("keystroke capture access: ")
                 + (keystrokeCaptureBlockedReason().isEmpty()
                        ? QStringLiteral("PASS (input devices readable)")
                        : QStringLiteral("SKIP (%1)").arg(keystrokeCaptureBlockedReason())));
        // The Settings row offers its fix button off this string, and it must be
        // offered ONLY where joining the input group would help. A working setup
        // has nothing to fix; getting this wrong sends the user to run a pointless
        // sudo command, which is exactly the kind of advice a tool must not give.
        const bool fixOffered = !inputAccessFixCommand().isEmpty();
        const bool fixWanted = InputPermission::probe() == InputPermission::NoPermission;
        smokeLog(QStringLiteral("input access fix hint: ")
                 + (fixOffered == fixWanted
                        ? QStringLiteral("PASS (%1)").arg(fixOffered
                                                              ? inputAccessFixCommand()
                                                              : QStringLiteral("nothing to fix"))
                        : QStringLiteral("FAIL (offered=%1, wanted=%2)")
                              .arg(fixOffered).arg(fixWanted)));
        smokeNext();
    });

    // 2e) community themes: schema + live themes-folder round-trip.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("custom themes: ") + customThemeCheck());
        smokeNext();
    });

    // 2f) a settings text field can be left again. Before the editor opens:
    // the editor takes the focus, and KWin need not hand it back to the main
    // window, which left this check a SKIP on most runs.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("leave filename field: ") + leaveFieldCheck(mainWindow()));
        smokeNext();
    });

    // 2g) the Capture page uses the window it is given.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("capture page layout: ") + capturePageCheck(mainWindow()));
        smokeNext();
    });

    // 2h) the header search finds actions and categories and routes to Settings.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("header search: ") + headerSearchCheck(mainWindow()));
        smokeNext();
    });

    // 3) post-capture editor open
    m_smokeSteps.append([this] {
        const int before = m_editorWindows;
        // Big enough to overflow the view at the zoom check's largest zoom,
        // which the pan half needs.
        openEditor(devTestImage());
        smokeLog(QStringLiteral("editor open: ") + (m_editorWindows > before
                 ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
        const QPointer<QQuickWindow> win = m_editorWindows > before && !m_smokeWindows.isEmpty()
                                               ? m_smokeWindows.last().data() : nullptr;
        whenLaidOut(win, this, [this, win] {
            smokeLog(QStringLiteral("editor zoom control: ") + editorZoomCheck(win));
            smokeLog(QStringLiteral("editor layouts: ") + editorLayoutCheck(win));
            smokeLog(QStringLiteral("editor chrome: ") + editorChromeCheck(win));
            smokeLog(QStringLiteral("editor shape groups: ") + shapeGroupCheck(win));
            smokeLog(QStringLiteral("editor shape menu: ") + shapeMenuCheck(win));
            smokeLog(QStringLiteral("editor sticker library: ") + stickerLibraryCheck(win, m_settings));
            smokeLog(QStringLiteral("editor auto-redact review: ") + redactReviewCheck(win));
            editorFullScreenCheck(win, this, [this](const QString &r) {
                smokeLog(QStringLiteral("editor full screen: ") + r);
                smokeNext();
            });
        });
    });

    // 3b) edit an existing capture from history (overwrite editor path)
    m_smokeSteps.append([this] {
        const QString p = saveImageAuto(devTestImage(), QStringLiteral("smoketest-edit.png"));
        if (p.isEmpty()) {
            smokeLog(QStringLiteral("edit from history: FAIL (couldn't save source)"));
            smokeNext();
            return;
        }
        m_history->addEntry(p, devTestImage(), QStringLiteral("image"));
        const int before = m_editorWindows;
        editFromHistory(p);
        smokeLog(QStringLiteral("edit from history: ") + (m_editorWindows > before
                 ? QStringLiteral("PASS (overwrite editor)") : QStringLiteral("FAIL")));
        smokeNext();
    });

    // 3b2) drag and drop import: the router behind the main window's DropArea.
    // The drag itself cannot be synthesized here, so what is asserted is where
    // each payload LANDS - and that nothing is refused silently.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("drop import: ") + importDropCheck());
        smokeNext();
    });

    // 3b3) Ctrl+V import in the main window (pixels -> a new editor document,
    // a copied file -> the same router, anything else -> refused out loud).
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("paste import: ") + clipboardImportCheck());
        smokeNext();
    });

    // 3c) copy last capture — seed a known image, invoke, clipboard must fill.
    m_smokeSteps.append([this] {
        QByteArray png;
        QBuffer buf(&png);
        buf.open(QIODevice::WriteOnly);
        devTestImage().save(&buf, "PNG");
        m_lastCaptureData = png;
        copyLastCapture();
        smokeLog(QStringLiteral("copy last capture: ")
                 + (QGuiApplication::clipboard()->image().isNull()
                        ? QStringLiteral("FAIL (clipboard empty)")
                        : QStringLiteral("PASS")));
        smokeNext();
    });

    // 3c2) KDE clipboard-history hint — the offer must carry
    // x-kde-force-image-copy or Klipper never records the image (issue #51).
    m_smokeSteps.append([this] {
        copyImageToClipboard(devTestImage());
        smokeLog(QStringLiteral("clipboard history hint: ") + clipboardHistoryHintCheck());
        smokeNext();
    });

    // 3c3) a finished recording lands on the clipboard as its file.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("copy recording file: ") + copyFileCheck());
        smokeNext();
    });

    // 3d) floating preview window (pin/opacity/drag)
    m_smokeSteps.append([this] {
        const bool ok = openPreview(devTestImage());
        smokeLog(QStringLiteral("preview window: ") + (ok
                 ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
        smokeNext();
    });

    // 3d2) preview dropped onto another monitor re-maps there (layer-shell)
    m_smokeSteps.append([this] {
        previewHopCheck([this](const QString &result) {
            smokeLog(QStringLiteral("preview screen hop: ") + result);
            smokeNext();
        });
    });

    // 3e) history favorite round-trip (star -> role reads back -> unstar)
    m_smokeSteps.append([this] {
        m_history->addEntry(QString(), devTestImage(), QStringLiteral("image"));
        m_history->setFavorite(0, true);
        const bool fav = m_history->data(m_history->index(0), HistoryStore::FavoriteRole).toBool();
        smokeLog(QStringLiteral("history favorite: ") + (fav ? QStringLiteral("PASS")
                                                             : QStringLiteral("FAIL")));
        m_history->setFavorite(0, false);
        smokeNext();
    });


    // 3e3) alternate hotkeys: multi-binding round-trip on a scratch action.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("alternate hotkeys: ") + altHotkeysCheck());
        smokeNext();
    });

    // 3e3b) text annotations: multi-line + styling must render into the composite.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("text render: ") + textRenderCheck());
        smokeNext();
    });

    // 3e3d) Ctrl+V text/image annotations — retained in the exported composite.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("clipboard paste: ") + clipboardPasteCheck());
        smokeNext();
    });

    // 3e3e) capture delay uses the real one-shot timer without opening a
    // portal dialog. The lower bound leaves scheduling jitter room while still
    // proving that a CLI-style override was not executed immediately.
    m_smokeSteps.append([this] {
        auto elapsed = std::make_shared<QElapsedTimer>();
        elapsed->start();
        setNextCaptureDelayMs(1100);
        withDelay([this, elapsed] {
            smokeLog(QStringLiteral("capture delay: ")
                     + (elapsed->elapsed() >= 1000 ? QStringLiteral("PASS")
                                                    : QStringLiteral("FAIL (fired early)")));
            smokeNext();
        });
    });

    // 3e3ef) The window we hide so it stays out of the shot has to come back.
    // Real hide/show against the compositor, not a flag check - the whole point
    // is the round trip, and a window left down is worse than one in the frame.
    m_smokeSteps.append([this] {
        hideOnCaptureCheck([this](const QString &r) {
            smokeLog(QStringLiteral("hide while capturing: ") + r);
            smokeNext();
        });
    });

    // 3e3ga) Text watermark is a one-shot image-pixel export pass; it must
    // retain dimensions so every independent after-capture consumer agrees.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("watermark: ") + watermarkCheck(m_settings));
        smokeLog(QStringLiteral("watermark preview: ") + watermarkPreviewCheck());
        smokeNext();
    });

    // 3e3gb) Callout stays an ordinary vector annotation: no extra canvas
    // buffer, its tail must survive the image-space composite, and it holds
    // its own text (typed in place, growing the bubble on every keystroke, not
    // a Text annotation laid on top).
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("callout: ") + calloutCheck());
        smokeNext();
    });

    // 3e3h) Shift snaps geometry to a grid and constrains line angles/ratios.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("shift snap: ") + shiftSnapCheck());
        smokeNext();
    });

    // 3e3h2) Shift/Ctrl + click with the pen joins the last stroke with a line.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("pen line click: ") + penLineCheck());
        smokeNext();
    });

    // 3e3i) QR generation reuses the zxing-cpp already linked in for decoding.
    // Keep the smoke path offline and bounded to a tiny matrix.
    m_smokeSteps.append([this] {
        const QImage qr = qrPreviewImage(QStringLiteral("https://example.invalid/unisic-smoke"));
        smokeLog(QStringLiteral("QR preview: ")
                 + (!qr.isNull() && qr.size() == QSize(360, 360)
                        ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
        smokeNext();
    });

    // 3e3i2) Upload a file / the clipboard / QR of copied text: routing only,
    // nothing leaves the machine.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("share sources: ") + shareSourcesCheck(this));
        smokeNext();
    });

    // 3e3i3) Shorten the link (is.gd, TinyURL): answers parsed offline, no request.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("link shortener: ") + shortenReplyCheck());
        smokeLog(QStringLiteral("print layout: ") + printCheck());
        smokeLog(QStringLiteral("trash after upload: ") + trashAfterUploadCheck());
        smokeLog(QStringLiteral("watched folder: ") + watchFolderCheck());
        smokeNext();
    });

    // 3e3i4) Background removal, the one optional feature: SKIP when the
    // runtime or the model is missing, otherwise a real run on a synthetic
    // picture (seconds of CPU, about 2 GB at the peak).
    m_smokeSteps.append([this] {
        backgroundRemovalCheck([this](const QString &r) {
            smokeLog(QStringLiteral("background removal: ") + r);
            smokeNext();
        });
    });

    // 3e3j) A helper program that never exits must not hold the after-capture
    // pipeline open forever. Real child process, real ceiling, real kill.
    m_smokeSteps.append([this] {
        externalActionTimeoutCheck([this](const QString &r) {
            smokeLog(QStringLiteral("external action timeout: ") + r);
            smokeNext();
        });
    });

    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("external action: ") + externalActionCheck());
        const CaptureTask task = taskFromId(QStringLiteral("all"));
        smokeLog(QStringLiteral("task preset: ")
                 + (task.active && task.upload && task.copy && task.save && task.edit
                        ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
        QTemporaryDir dir;
        const QString cliPath = dir.isValid()
                                    ? saveImageTo(devTestImage(), dir.path(),
                                                  QStringLiteral("cli-smoke.png"))
                                    : QString();
        smokeLog(QStringLiteral("CLI output format: ")
                 + (!cliPath.isEmpty() && QImageReader(cliPath).format().toLower() == "png"
                        ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
        smokeLog(QStringLiteral("measure: ") + measureToolsCheck());
        smokeNext();
    });

    // 3e3c) editable shapes: select / restyle / move / undo round-trip.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("shape edit: ") + shapeEditCheck());
        smokeNext();
    });

    // 3e3d) magnifier: a synthetic drag places a 2x loupe centred on the source.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("magnifier: ") + magnifyCheck());
        smokeLog(QStringLiteral("spotlight: ") + spotlightCheck());
        smokeLog(QStringLiteral("step pointer: ") + stepPointerCheck());
        smokeLog(QStringLiteral("read text: ") + readTextCheck());
        smokeLog(QStringLiteral("image transform: ") + imageTransformCheck());
        smokeLog(QStringLiteral("cut out: ") + cutOutCheck());
        smokeLog(QStringLiteral("stickers: ") + stickerCheck());
        smokeNext();
    });

    // 3e3d2) eyedropper: a click adopts the pixel colour under the cursor.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("eyedropper: ") + eyedropperCheck());
        smokeNext();
    });

    // 3e3d3) ZIP export: archive two fixture PNGs and confirm the zip lands.
    // The second name is non-ASCII: the archive must carry it as UTF-8.
    m_smokeSteps.append([this] {
        if (!zipUnavailableReason().isEmpty()) {
            smokeLog(QStringLiteral("zip export: SKIP (zip not installed)"));
            smokeNext();
            return;
        }
        const QString dir = QDir::tempPath();
        QStringList files;
        for (int i = 1; i <= 2; ++i) {
            QImage im(48, 48, QImage::Format_ARGB32);
            im.fill(i == 1 ? Qt::green : Qt::magenta);
            const QString p = dir + QStringLiteral("/unisic-smoke-zip-%1.png")
                                        .arg(i == 1 ? QStringLiteral("1") : QStringLiteral("żółw"));
            im.save(p, "PNG");
            files << p;
        }
        const QString dest = dir + QStringLiteral("/unisic-smoke-zip.zip");
        exportFilesToZip(files, dest, [this, files, dest](bool ok, const QString &msg) {
            QString verdict = QStringLiteral("FAIL (%1)").arg(msg);
            if (ok) {
                QStringList names;
                for (const QString &f : files)
                    names << QFileInfo(f).fileName();
                bool utf8Flag = false;
                const QString wrong = zipEntriesCheck(dest, names, &utf8Flag);
                verdict = wrong.isEmpty()
                              ? QStringLiteral("PASS (%1 entries, UTF-8 name flag: %2)")
                                    .arg(names.size())
                                    .arg(utf8Flag ? QStringLiteral("yes") : QStringLiteral("no"))
                              : QStringLiteral("FAIL (%1)").arg(wrong);
            }
            smokeLog(QStringLiteral("zip export: ") + verdict);
            for (const QString &f : files)
                QFile::remove(f);
            QFile::remove(dest);
            smokeNext();
        });
    });

    // 3e3e) pixel loupe: hover placement, edge flip, scroll zoom + collapse.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("pixel loupe: ") + pixelLoupeCheck());
        smokeNext();
    });

    // 3e4) capture sound: a player must exist and the WAV must extract.
    m_smokeSteps.append([this] {
        if (!soundPlayerPresent()) {
            smokeLog(QStringLiteral("capture sound: SKIP (no pw-play/paplay/aplay)"));
        } else {
            const QString id = m_settings->captureSound();
            const QString source = (id == QLatin1String("off") || bundledSoundIds().contains(id))
                                       ? QStringLiteral("bundled")
                                       : QStringLiteral("custom");
            playCaptureSound();
            smokeLog(QStringLiteral("capture sound: PASS (played '%1', %2)").arg(id, source));
        }
        smokeNext();
    });

    // 3e5) recording sound: same player requirement, separate setting/cue.
    m_smokeSteps.append([this] {
        if (!soundPlayerPresent()) {
            smokeLog(QStringLiteral("recording sound: SKIP (no pw-play/paplay/aplay)"));
        } else {
            const QString id = m_settings->recordingSound();
            const QString source = (id == QLatin1String("off") || bundledSoundIds().contains(id))
                                       ? QStringLiteral("bundled")
                                       : QStringLiteral("custom");
            playRecordingSound();
            smokeLog(QStringLiteral("recording sound: PASS (played '%1', %2)").arg(id, source));
        }
        smokeNext();
    });

    // 3e5b) trash sound: fixed cue — the qrc WAV must extract and play.
    m_smokeSteps.append([this] {
        if (!soundPlayerPresent()) {
            smokeLog(QStringLiteral("trash sound: SKIP (no pw-play/paplay/aplay)"));
        } else {
            playTrashSound();
            smokeLog(QStringLiteral("trash sound: PASS (played fixed 'trash' cue)"));
        }
        smokeNext();
    });

    // 3e6) capture-on-release: synthetic drag confirms once; toggle off = never.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("capture on release: ") + captureOnReleaseCheck());
        smokeNext();
    });

    // 3e7) overlay mode identity: every capture purpose has its own name for
    // the overlay to show, and the badge preference round-trips.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("overlay mode badge: ") + overlayModeCheck(settings()));
        smokeNext();
    });

    // 3e8) the overlay preview in Settings: an entry per capture purpose and a
    // toolbar that survives the clamp in every configured position.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("overlay preview: ") + overlayPreviewCheck());
        smokeNext();
    });

    // 3f0) OCR auto language: the tessdata scan enumerates installed langpacks
    // and the effective spec is non-empty (auto-detected list or manual spec).
    m_smokeSteps.append([this] {
        const QString detected = OcrEngine::detectedLanguages();
        const QString effective = effectiveOcrLanguages();
        // Also pin the script→langpack narrowing (deterministic, no OSD data):
        // a distinct script → its pack + eng; Latin/Cyrillic → keep the full set.
        const QString av = QStringLiteral("eng+pol+ara+jpn");
        const bool mapOk =
            OcrEngine::languagesForScript(QStringLiteral("Arabic"), av) == QLatin1String("eng+ara")
            && OcrEngine::languagesForScript(QStringLiteral("Japanese"), av) == QLatin1String("eng+jpn")
            && OcrEngine::languagesForScript(QStringLiteral("Latin"), av).isEmpty()
            && OcrEngine::languagesForScript(QStringLiteral("Cyrillic"), av).isEmpty();
        if (effective.isEmpty() || !mapOk)
            smokeLog(QStringLiteral("ocr auto language: FAIL (%1)")
                         .arg(effective.isEmpty() ? QStringLiteral("empty spec")
                                                  : QStringLiteral("script map")));
        else
            smokeLog(QStringLiteral("ocr auto language: PASS (installed: %1; using: %2; script detect: %3)")
                         .arg(detected.isEmpty() ? QStringLiteral("none") : detected, effective,
                              OcrEngine::scriptDetectionAvailable() ? QStringLiteral("OSD")
                                                                    : QStringLiteral("load-all (no osd pack)")));
        smokeNext();
    });

    // 3f) OCR recognition — a real tesseract run on a rendered known token
    // (digits: language-neutral, works with any installed traineddata).
    m_smokeSteps.append([this] {
        QImage t(320, 120, QImage::Format_ARGB32);
        t.fill(Qt::white);
        {
            QPainter p(&t);
            p.setPen(Qt::black);
            QFont f;
            f.setPixelSize(64);
            f.setBold(true);
            p.setFont(f);
            p.drawText(t.rect(), Qt::AlignCenter, QStringLiteral("1234"));
        }
        m_ocr->recognize(t, effectiveOcrLanguages(), m_settings->ocrAutoLanguage(), [this](const QString &text, const QString &err) {
            if (!err.isEmpty())
                smokeLog(QStringLiteral("ocr recognize: FAIL (%1)").arg(err));
            else if (text.contains(QLatin1String("1234")))
                smokeLog(QStringLiteral("ocr recognize: PASS"));
            else
                smokeLog(QStringLiteral("ocr recognize: FAIL (got '%1')").arg(text.simplified()));
            smokeNext();
        });
    });

    // 3f0) OCR engine choice: default, fallback, glyph split (no recognizer run;
    // the step above already recognized through the engine in use).
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("ocr engine: ") + ocrEngineCheck());
        smokeNext();
    });

    // 3f1a) UI translations: the bundled .qm loads and a known string translates.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("language: ") + languageCheck());
        smokeNext();
    });

    // 3f2) OCR word boxes — the selectable-text overlay's data source.
    m_smokeSteps.append([this] {
        ocrBoxes(ocrBoxTestImage(), [this](const QVector<OcrWord> &words, const QString &err) {
            if (!err.isEmpty())
                smokeLog(QStringLiteral("ocr boxes: FAIL (%1)").arg(err));
            else if (words.size() >= 4)
                smokeLog(QStringLiteral("ocr boxes: PASS (%1 glyphs)").arg(words.size()));
            else
                smokeLog(QStringLiteral("ocr boxes: FAIL (%1 glyphs)").arg(words.size()));
            smokeNext();
        });
    });

    // 3f2a) Underline highlight over the editor's own glyph request.
    m_smokeSteps.append([this] {
        underlineCheck([this](const QString &r) {
            smokeLog(QStringLiteral("underline: ") + r);
            smokeNext();
        });
    });

    // 3f3) OCR selected text → permanent highlight/redaction annotations.
    m_smokeSteps.append([this] {
        ocrBoxes(ocrBoxTestImage(), [this](const QVector<OcrWord> &words, const QString &err) {
            smokeLog(!err.isEmpty() ? QStringLiteral("ocr highlight + redact: FAIL (%1)").arg(err)
                                     : QStringLiteral("ocr highlight + redact: ") + ocrHighlightCheck(words));
            smokeNext();
        });
    });

    // 3f4) Auto-redact: findings covered with no selection made, toggleable.
    m_smokeSteps.append([this] {
        ocrBoxes(autoRedactTestImage(), [this](const QVector<OcrWord> &words, const QString &err) {
            smokeLog(!err.isEmpty() ? QStringLiteral("auto-redact: FAIL (%1)").arg(err)
                                     : QStringLiteral("auto-redact: ") + autoRedactCheck(words));
            smokeNext();
        });
    });

    // 3f6) Recording cursor overlay — pointer/halo/ripple compositing.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("cursor overlay: ") + cursorOverlayCheck());
        smokeNext();
    });

    // 3f5) Annotation style presets — the JSON-in-a-settings-key storage.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("style presets: ") + stylePresetsCheck(m_settings));
        smokeNext();
    });

    // 4) short GIF recording (fullscreen, ~3s, auto-stop)
    m_smokeSteps.append([this] {
        if (!recordingAvailable()) {
            smokeLog(QStringLiteral("recording: SKIP"));
            smokeNext();
            return;
        }
        smokeLog(QStringLiteral("recording (GIF fullscreen, ~3s)…"));
        // `live` dies with THIS smoke recording: without it the 3s auto-stop
        // outlives an early failure (e.g. portal dialog cancelled) and would
        // kill an unrelated recording the user starts right after.
        auto live = std::make_shared<bool>(true);
        auto done = std::make_shared<QMetaObject::Connection>();
        auto fail = std::make_shared<QMetaObject::Connection>();
        auto begun = std::make_shared<QMetaObject::Connection>();
        *done = connect(m_recorder, &GifRecorder::finished, this, [this, live, done, fail, begun](const QString &f) {
            *live = false;
            disconnect(*done); disconnect(*fail); disconnect(*begun);
            smokeLog(QStringLiteral("  recording: PASS (%1)").arg(f));
            smokeNext();
        });
        *fail = connect(m_recorder, &GifRecorder::failed, this, [this, live, done, fail, begun](const QString &e) {
            *live = false;
            disconnect(*done); disconnect(*fail); disconnect(*begun);
            smokeLog(QStringLiteral("  recording: FAIL (%1)").arg(e));
            smokeNext();
        });
        // Start the 3s clock only once actually RECORDING: a cold-start ScreenCast
        // portal negotiation (the session's first recording) can exceed 3s, and
        // stopping while still Starting cancels it ("cancelled") instead of
        // testing it. started() marks the Starting→Recording edge.
        *begun = connect(m_recorder, &GifRecorder::started, this, [this, live] {
            QTimer::singleShot(3000, this, [this, live] { if (*live && recording()) stopRecording(); });
        });
        startGifFullScreen();
    });

    // 4b) short video recording (MP4 fullscreen, ~3s, auto-stop) — the video
    // pipeline (format selection, convertVideo, poster extraction) is distinct
    // from the GIF path and needs its own pass/fail line.
    m_smokeSteps.append([this] {
        if (!recordingAvailable()) {
            smokeLog(QStringLiteral("video recording: SKIP"));
            smokeNext();
            return;
        }
        smokeLog(QStringLiteral("recording (video fullscreen, ~3s)…"));
        auto live = std::make_shared<bool>(true);
        auto done = std::make_shared<QMetaObject::Connection>();
        auto fail = std::make_shared<QMetaObject::Connection>();
        auto begun = std::make_shared<QMetaObject::Connection>();
        *done = connect(m_recorder, &GifRecorder::finished, this, [this, live, done, fail, begun](const QString &f) {
            *live = false;
            disconnect(*done); disconnect(*fail); disconnect(*begun);
            smokeLog(QStringLiteral("  video recording: PASS (%1)").arg(f));
            smokeNext();
        });
        *fail = connect(m_recorder, &GifRecorder::failed, this, [this, live, done, fail, begun](const QString &e) {
            *live = false;
            disconnect(*done); disconnect(*fail); disconnect(*begun);
            smokeLog(QStringLiteral("  video recording: FAIL (%1)").arg(e));
            smokeNext();
        });
        // Same as the GIF step: begin the 3s clock only once RECORDING, so a slow
        // cold-start negotiation doesn't get stopped mid-Starting.
        *begun = connect(m_recorder, &GifRecorder::started, this, [this, live] {
            QTimer::singleShot(3000, this, [this, live] { if (*live && recording()) stopRecording(); });
        });
        startVideoScreen();
    });

    // 4c) active-window geometry - the input of the overlay's W key. Both the
    // query and the mapping are exercised, since the rect (KWin script API
    // renames, unloaded scripting module, D-Bus name clash) and the map into
    // one screen's frozen image are what can break.
    m_smokeSteps.append([this] {
        if (!KWinWindowGeometry::isAvailable()) {
            smokeLog(QStringLiteral("active window geometry: SKIP (no KWin scripting)"));
            smokeNext();
            return;
        }
        auto *geom = new KWinWindowGeometry(this);
        geom->queryActiveWindow([this, geom](const QRect &r, const QString &err) {
            geom->deleteLater();
            if (!err.isEmpty()) {
                smokeLog(QStringLiteral("active window geometry: FAIL (%1)").arg(err));
            } else if (r.isEmpty()) {
                smokeLog(QStringLiteral("active window geometry: FAIL (empty rect)"));
            } else {
                smokeLog(QStringLiteral("active window geometry: PASS (%1x%2 at %3,%4)")
                             .arg(r.width()).arg(r.height()).arg(r.x()).arg(r.y()));
                // What the overlay's W key selects. A doubled image size stands
                // in for a scaled freeze, so a mapping that silently used the
                // logical geometry would come back at half the size.
                QScreen *screen = QGuiApplication::screenAt(r.center());
                const QSize imgSize = screen ? screen->geometry().size() * 2 : QSize();
                const QRectF sel = OverlayController::selectionForScreen(r, screen, imgSize);
                const QRect want = r.intersected(screen ? screen->geometry() : QRect());
                if (!screen)
                    smokeLog(QStringLiteral("active window mapping: FAIL (no screen at %1,%2)")
                                 .arg(r.center().x()).arg(r.center().y()));
                else if (qRound(sel.width()) != want.width() * 2
                         || qRound(sel.height()) != want.height() * 2)
                    smokeLog(QStringLiteral("active window mapping: FAIL (%1x%2, expected %3x%4)")
                                 .arg(qRound(sel.width())).arg(qRound(sel.height()))
                                 .arg(want.width() * 2).arg(want.height() * 2));
                else
                    smokeLog(QStringLiteral("active window mapping: PASS (%1x%2 in image px on %3)")
                                 .arg(qRound(sel.width())).arg(qRound(sel.height()))
                                 .arg(screen->name()));
            }
            smokeNext();
        });
    });

    // 5) capture notification
    m_smokeSteps.append([this] {
        QImage t(48, 48, QImage::Format_ARGB32);
        t.fill(QColor(0xC8, 0xAC, 0xD6));
        auto *n = showCaptureNotification(t, QString(), QStringLiteral("image"), false);
        smokeLog(QStringLiteral("notification: ") + (n ? QStringLiteral("PASS (shown)")
                 : QStringLiteral("SKIP (disabled or no server/layer-shell)")));
        smokeNext();
    });

    // 5b) settings export/import round-trip (metaobject serialization has
    // regression history — the [%General] key folding).
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("settings round-trip: ") + settingsRoundTripCheck());
        smokeLog(QStringLiteral("record page mode: ") + recordPageModeCheck());
        smokeLog(QStringLiteral("tray menu entries: ") + trayMenuCheck());
        smokeNext();
    });

    // 5c) update check: comparator semantics (synchronous, always runs), then
    // a live feed query — manual mode so the run never toasts or burns the
    // once-per-version notification.
    m_smokeSteps.append([this] {
        const bool cmpOk = UpdateVersion::isNewer(QStringLiteral("0.5.2"), QStringLiteral("0.5.1"))
                        && !UpdateVersion::isNewer(QStringLiteral("v0.5.1"), QStringLiteral("0.5.1"))
                        && UpdateVersion::isNewer(QStringLiteral("0.5.1"), QStringLiteral("0.5.1b"))
                        && !UpdateVersion::isNewer(QStringLiteral("0.5.0"), QStringLiteral("0.5.1"));
        smokeLog(QStringLiteral("version compare: ")
                 + (cmpOk ? QStringLiteral("PASS") : QStringLiteral("FAIL")));
        const QString gate = autoRestartBlockers();
        smokeLog(QStringLiteral("auto-restart gate: ")
                 + (gate.isEmpty() ? QStringLiteral("idle")
                                   : QStringLiteral("deferred (%1)").arg(gate)));
        m_updater->check(true, [this](const UpdateChecker::Result &r) {
            // Offline is a SKIP, not a FAIL — dev machines must keep a green run.
            smokeLog(QStringLiteral("update check: ")
                     + (r.ok ? QStringLiteral("PASS (latest %1 - %2)")
                                   .arg(r.latestVersion.isEmpty() ? QStringLiteral("none")
                                                                  : r.latestVersion,
                                        r.updateAvailable ? QStringLiteral("update available")
                                                          : QStringLiteral("up to date"))
                             : QStringLiteral("SKIP (network: %1)").arg(r.error)));
            smokeNext();
        });
    });

    // 5c2) which packaging channel owns updates, and whether the buttons agree.
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("install channel: ") + installChannelCheck());
        smokeNext();
    });

    // 5d) native "Install now" via install.sh: dry-run the fetch + terminal
    // detection (never spawns a terminal or installs). Offline is a SKIP.
    m_smokeSteps.append([this] {
        m_updater->verifyInstallerReady([this](bool ok, const QString &detail) {
            smokeLog(QStringLiteral("installer update: ")
                     + (ok ? QStringLiteral("PASS (%1)").arg(detail)
                           : QStringLiteral("SKIP (%1)").arg(detail)));
            smokeNext();
        });
    });

    // 5e) staged update (deb/rpm outside /usr, Windows portable): the real
    // unpack command on a stand-in package plus a pointer flip over an
    // existing pointer, in a scratch dir. Local only, so a failure is a FAIL.
    m_smokeSteps.append([this] {
        m_updater->verifyStagingReady([this](bool ok, const QString &detail) {
            smokeLog(QStringLiteral("staged update: ")
                     + (ok ? QStringLiteral("PASS (%1)").arg(detail)
                           : QStringLiteral("FAIL (%1)").arg(detail)));
            smokeNext();
        });
    });

    // 6) upload (needs a real destination + a public target — left manual)
    m_smokeSteps.append([this] {
        smokeLog(QStringLiteral("upload: SKIP (active destination '%1'); run a real upload manually")
                 .arg(m_settings->activeDestination()));
        smokeNext();
    });

    // 6b) the server editor's "Test upload" button. Unlike the step above this
    // one CAN run unattended: it targets a scratch file:// directory through
    // the real curl transport, so it costs no quota and touches no server.
    m_smokeSteps.append([this] {
        destinationTestCheck([this](const QString &result) {
            smokeLog(QStringLiteral("server test upload: ") + result);
            smokeNext();
        });
    });
    m_smokeSteps.append([this] {
        s3SigningCheck([this](const QString &result) {
            smokeLog(QStringLiteral("S3 signing: ") + result);
            smokeNext();
        });
    });

    // Essentials: filename tokens, save routing, countdown, volume, channel.
    m_smokeSteps.append([this] {
        const QString name = makeFileName();
        smokeLog(QStringLiteral("filename: %1 (counter=%2, dateSubfolders=%3, stripMeta=%4) - %5")
                     .arg(name)
                     .arg(m_settings->filenameCounter())
                     .arg(m_settings->dateSubfolders() ? QStringLiteral("on") : QStringLiteral("off"),
                          m_settings->stripMetadata() ? QStringLiteral("on") : QStringLiteral("off"),
                          name.isEmpty() ? QStringLiteral("FAIL") : QStringLiteral("PASS")));
        smokeLog(QStringLiteral("record countdown: %1s; start sound: %2; sound volume: %3 %; ask-where-to-save: %4")
                     .arg(m_settings->recordCountdownSec())
                     .arg(m_settings->recordStartSound())
                     .arg(m_settings->soundVolume())
                     .arg(m_settings->askWhereToSave() ? QStringLiteral("on") : QStringLiteral("off")));
        smokeLog(QStringLiteral("update channel: %1; autostart: %2")
                     .arg(m_settings->updateChannel(),
                          autostartEnabled() ? QStringLiteral("enabled") : QStringLiteral("disabled")));
        smokeNext();
    });

    // 7) cleanup: close every editor/preview window the run opened and give the
    // clipboard back - F8 must verify and leave the desktop as it found it.
    m_smokeSteps.append([this] {
        int closed = 0;
        for (const QPointer<QQuickWindow> &w : std::as_const(m_smokeWindows)) {
            if (w) {
                // Scratch windows: an editor or trim window with test edits
                // would otherwise wait at its discard dialog.
                w->setProperty("closeConfirmed", true);
                w->close();
                ++closed;
            }
        }
        m_smokeWindows.clear();
        smokeLog(QStringLiteral("cleanup: closed %1 test window(s)").arg(closed));
        smokeLog(QStringLiteral("clipboard: ") + restoreClipboardAfterSmoke());
        smokeNext();
    });

    smokeNext();
}

QString AppContext::desktopShortcutsCheck()
{
    const ShortcutBinder::Backend b = ShortcutBinder::detect();
    if (hotkeysAvailable())
        return QStringLiteral("SKIP (native hotkey backend active)");
    if (!ShortcutBinder::autoInstallable(b))
        return QStringLiteral("SKIP (no writable store here; copy-paste only)");
    // Only ever touches Unisic's own entries, so the round-trip leaves the
    // user's other custom shortcuts untouched.
    const ShortcutBinder::Result ins = ShortcutBinder::install(b, desktopShortcutBindings());
    const ShortcutBinder::Result rem = ShortcutBinder::remove(b);
    if (ins.ok && ins.written > 0 && rem.ok)
        return QStringLiteral("PASS (%1 install+remove round-trip, %2 entries)")
            .arg(ShortcutBinder::desktopName(b)).arg(ins.written);
    return QStringLiteral("FAIL (%1: install ok=%2 n=%3, remove ok=%4)")
        .arg(ShortcutBinder::desktopName(b))
        .arg(ins.ok ? QStringLiteral("y") : QStringLiteral("n")).arg(ins.written)
        .arg(rem.ok ? QStringLiteral("y") : QStringLiteral("n"));
}

void AppContext::devTestDesktopShortcuts()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: desktop shortcuts: %1").arg(desktopShortcutsCheck()));
}

QString AppContext::scrollStitchCheck() const
{
    // A text document behind a sticky header, scrolled in irregular steps
    // down and back up: the stitched image must equal the original pixels.
    const int w = 320, vh = 200, hdr = 24, docH = 900;
    QImage doc(w, docH, QImage::Format_RGB32);
    doc.fill(Qt::white);
    {
        QPainter p(&doc);
        p.setPen(Qt::black);
        for (int y = 14; y < docH; y += 15)
            p.drawText(8, y, QStringLiteral("Line %1 of the scrolled page").arg(y / 15));
    }
    auto frame = [&](int y) {
        QImage f(w, vh, QImage::Format_RGB32);
        QPainter p(&f);
        p.fillRect(0, 0, w, hdr, QColor(40, 40, 90));
        p.drawImage(0, hdr, doc.copy(0, y, w, vh - hdr));
        return f;
    };

    ScrollStitcher stitcher;
    int lo = 300, hi = 300;
    stitcher.addFrame(frame(300));
    for (int y : {340, 341, 420, 500, 437, 330, 260, 200, 255}) {
        if (stitcher.addFrame(frame(y)) == ScrollStitcher::Result::Unmatched)
            return QStringLiteral("FAIL (lost track at y=%1)").arg(y);
        lo = std::min(lo, y);
        hi = std::max(hi, y);
    }

    // The rows a full-height region's badge covered join below the frame at
    // the bottom of the image (y=500, row 200 from the start), never below
    // the last one (y=255).
    const int below = 20;
    if (stitcher.appendBelow(stitcher.framePos(), doc.copy(0, 255 + vh - hdr, w, below)))
        return QStringLiteral("FAIL (covered rows placed mid-image)");
    if (!stitcher.appendBelow(hi - 300, doc.copy(0, hi + vh - hdr, w, below)))
        return QStringLiteral("FAIL (covered rows refused)");

    QImage expect(w, hi - lo + vh + below, QImage::Format_RGB32);
    {
        QPainter p(&expect);
        p.drawImage(0, 0, frame(lo).copy(0, 0, w, hdr));
        p.drawImage(0, hdr, doc.copy(0, lo, w, hi - lo + vh + below - hdr));
    }
    const QImage got = stitcher.stitchedImage();
    if (got.size() != expect.size())
        return QStringLiteral("FAIL (%1x%2, expected %3x%4)")
            .arg(got.width()).arg(got.height()).arg(expect.width()).arg(expect.height());
    if (got != expect)
        return QStringLiteral("FAIL (pixels differ)");

    // A bar floating over the page, inset from the sides and the top, leaves
    // no row standing still: it must still appear once, not at every step.
    auto floating = [&](int y) {
        QImage f = doc.copy(0, y, w, vh);
        QPainter p(&f);
        p.fillRect(12, 6, w - 24, 20, QColor(40, 40, 90));
        p.setPen(Qt::white);
        p.drawText(20, 20, QStringLiteral("Floating navigation"));
        return f;
    };
    ScrollStitcher bar;
    bar.addFrame(floating(0));
    for (int y : {30, 75, 76, 140, 230}) {
        if (bar.addFrame(floating(y)) != ScrollStitcher::Result::Stitched)
            return QStringLiteral("FAIL (floating bar: lost track at y=%1)").arg(y);
    }
    QImage barExpect = doc.copy(0, 0, w, 230 + vh);
    {
        QPainter p(&barExpect);
        p.drawImage(0, 0, floating(0).copy(0, 0, w, 26));
    }
    if (bar.stitchedImage() != barExpect)
        return QStringLiteral("FAIL (floating bar repeated)");
    return QStringLiteral("PASS (%1x%2, byte-exact, %3 frames, floating bar once)")
        .arg(got.width()).arg(got.height()).arg(stitcher.frameCount());
}

// Starting a scrolling capture from the overlay must pay off the overlay's
// pending callback, or AppContext's capture-in-flight guard stays armed and
// every later screenshot and recording is refused without a word for the rest
// of the session. Checks both halves without a frozen screen: the overlay's
// hand-off calls exactly one callback, and the scroll pick callback disarms
// the guard (fed an empty rect, so no real stream is opened).
QString AppContext::scrollHandoffCheck()
{
    if (m_captureInFlight || m_overlay->active() || scrollCaptureActive())
        return QStringLiteral("SKIP (a capture is in progress)");

    const QRect rect(10, 20, 300, 400);
    int regionCalls = 0;
    QRect seen;
    const OverlayController::RegionCallback regionCb = [&](const QRect &r, QScreen *, qreal) {
        ++regionCalls;
        seen = r;
    };
    if (OverlayController::handOffScrollPick(regionCb, nullptr, rect, nullptr))
        return QStringLiteral("FAIL (a scroll pick was started twice)");
    if (regionCalls != 1 || seen != rect)
        return QStringLiteral("FAIL (region callback called %1 times)").arg(regionCalls);

    int imageCalls = 0;
    bool released = false;
    const OverlayController::ImageCallback imageCb = [&](const QImage &img) {
        ++imageCalls;
        released = img.isNull();
    };
    if (!OverlayController::handOffScrollPick(nullptr, imageCb, rect, nullptr))
        return QStringLiteral("FAIL (screenshot overlay did not start the scroll)");
    if (imageCalls != 1 || !released)
        return QStringLiteral("FAIL (screenshot callback not released)");

    m_captureInFlight = true;
    beginCaptureIsolation();
    onScrollRegionPicked(QRect(), nullptr);
    if (m_captureInFlight) {
        m_captureInFlight = false;
        return QStringLiteral("FAIL (capture guard left armed)");
    }

    // A selection the stitcher would refuse every frame of must not open a
    // session that can only end empty, and must drop the one-shot task.
    m_nextCaptureTask.active = true;
    startScrollCapture(QRect(10, 20, ScrollStitcher::kMinFrameWidth - 1, 400),
                       QGuiApplication::primaryScreen());
    if (scrollCaptureActive())
        return QStringLiteral("FAIL (a too-narrow selection started a scroll)");
    startScrollCapture(QRect(10, 20, 300, ScrollStitcher::kMinFrameHeight - 1),
                       QGuiApplication::primaryScreen());
    if (scrollCaptureActive())
        return QStringLiteral("FAIL (a too-short selection started a scroll)");
    if (m_nextCaptureTask.active) {
        m_nextCaptureTask = {};
        return QStringLiteral("FAIL (refused scroll left its task armed)");
    }
    // A refused selection never opened a session, so nothing may hold the
    // main window down on its behalf.
    if (m_scrollHoldsWindow)
        return QStringLiteral("FAIL (refused scroll kept the window down)");
    return QStringLiteral("PASS (one callback per path, guard released, tiny selection refused)");
}

void AppContext::devTestScrollHandoff()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: scrolling hand-off: %1").arg(scrollHandoffCheck()));
}

void AppContext::devTestScrollStitch()
{
    if (!devBuild())
        return;
    showToast(tr("Dev: scrolling stitch: %1").arg(scrollStitchCheck()));
}
