#pragma once
#include <QByteArray>
#include <QCryptographicHash>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QList>
#include <QRegularExpression>
#include <QString>
#include <QStringList>
#include <QUrl>
#include <initializer_list>
#include <algorithm>
#include <utility>

// What a running process says about a game, from its /proc comm and cmdline
// alone. Pure functions, so tests/GameMatchTest.cpp covers every rule.
namespace GameMatch {

// A process that runs games without being one: the Steam Linux Runtime's
// helpers (pressure-vessel's launcher, capsule-capture-libs), Wine and the
// wrappers. libgamemodeauto registers every process it is preloaded into, so
// these reach GameMode's game list next to the game itself.
inline bool notAGame(const QString &name)
{
    const QString n = name.toLower();
    static const QStringList exact{QStringLiteral("steam"), QStringLiteral("reaper"), QStringLiteral("gamemoderun"),
                                   QStringLiteral("bwrap"), QStringLiteral("python3"), QStringLiteral("sh"),
                                   QStringLiteral("bash"), QStringLiteral("wine"), QStringLiteral("wine64"),
                                   QStringLiteral("wineserver"), QStringLiteral("wine-preloader"),
                                   QStringLiteral("wine64-preloader"), QStringLiteral("proton")};
    return n.isEmpty() || exact.contains(n) || n.startsWith(QLatin1String("steam-runtime"))
           || n.startsWith(QLatin1String("pressure-vessel")) || n.startsWith(QLatin1String("srt-"))
           || n.contains(QLatin1String("-linux-gnu-"));
}

// A game's name from its executable: "FortniteBootstrapper.exe" -> "Fortnite",
// "Foo-Win64-Shipping" (Unreal) -> "Foo". The launcher a store starts first is
// named after the game more often than not.
inline QString gameName(QString exe)
{
    exe = exe.mid(exe.lastIndexOf(QRegularExpression(QStringLiteral("[/\\\\]"))) + 1);
    if (exe.endsWith(QLatin1String(".exe"), Qt::CaseInsensitive))
        exe.chop(4);
    static const QRegularExpression suffix(
        QStringLiteral("(?:-Win(?:64|32|GDK)-Shipping|Bootstrapper|Launcher)$"),
        QRegularExpression::CaseInsensitiveOption);
    const QRegularExpressionMatch m = suffix.match(exe);
    if (m.hasMatch() && m.capturedStart() >= 2)
        exe.truncate(m.capturedStart());
    return exe;
}

// The exe a Proton launch runs ("python3\0/x/Proton 9.0/proton\0
// waitforexitandrun\0/games/Foo/Foo.exe"), as "Foo"; empty when it is not one.
// Steam starts Proton that way, and so do Heroic, Lutris and Bottles through
// umu-launcher, so this catches the games Steam's reaper does not.
inline QString protonGame(const QByteArray &cmdline)
{
    const QList<QByteArray> args = cmdline.split('\0');
    for (int i = 0; i + 2 < args.size(); ++i) {
        if (!args.at(i).endsWith("/proton") && args.at(i) != "proton")
            continue;
        if (args.at(i + 1) != "waitforexitandrun")
            return {};
        return gameName(QString::fromUtf8(args.at(i + 2)));
    }
    return {};
}

// A native cloud-gaming or game-streaming client, by process name (comm,
// at most 15 bytes). The comm is what the client's own binary is called.
inline QString cloudClient(const QByteArray &comm)
{
    const QByteArray c = comm.trimmed().toLower();
    if (c.contains("geforcenow"))
        return QStringLiteral("GeForce NOW");
    if (c == "steamlink")
        return QStringLiteral("Steam Link");
    if (c == "moonlight")
        return QStringLiteral("Moonlight");
    if (c.contains("boosteroid"))
        return QStringLiteral("Boosteroid");
    if (c == "greenlight") // the open-source Xbox Cloud Gaming client
        return QStringLiteral("Xbox Cloud Gaming");
    return {};
}

// Chromium-family browsers, whose cmdline names the page of an app window
// (`--app=<url>`, what "install as app" shortcuts and the services' own
// launchers use). Other processes' cmdlines are never read.
inline bool isBrowser(const QByteArray &comm)
{
    const QByteArray c = comm.trimmed().toLower();
    for (const char *name : {"chrome", "chromium", "msedge", "brave", "vivaldi", "opera", "thorium"}) {
        if (c.startsWith(name))
            return true;
    }
    return false;
}

// shortcut: a service played in an ordinary browser TAB names no URL in any
// cmdline, and Wayland lets no client read another one's window title; only
// an app window (--app=) is seen. Upgrade: a compositor window list (KWin).
inline QString cloudPage(const QByteArray &cmdline)
{
    // The host and path of the --app= URL only: a service named in its query
    // or in another argument is not that service.
    QUrl url;
    for (const QByteArray &arg : cmdline.split('\0')) {
        if (arg.toLower().startsWith("--app=")) {
            url = QUrl(QString::fromUtf8(arg.mid(6)).toLower());
            break;
        }
    }
    const QString host = url.host();
    if (host == QLatin1String("play.geforcenow.com"))
        return QStringLiteral("GeForce NOW");
    static const QRegularExpression xbox(QStringLiteral("^/([a-z]{2}-[a-z]{2}/)?play(/|$)"));
    if ((host == QLatin1String("www.xbox.com") || host == QLatin1String("xbox.com"))
        && xbox.match(url.path()).hasMatch())
        return QStringLiteral("Xbox Cloud Gaming");
    if (host.startsWith(QLatin1String("luna.amazon.")))
        return QStringLiteral("Amazon Luna");
    if (host == QLatin1String("cloud.boosteroid.com"))
        return QStringLiteral("Boosteroid");
    return {};
}

// The "name" of a Steam appmanifest_<id>.acf.
inline QString manifestName(const QByteArray &acf)
{
    static const QRegularExpression name(QStringLiteral("\"name\"\\s+\"([^\"]*)\""));
    return name.match(QString::fromUtf8(acf)).captured(1);
}

// The folder under steamapps/common that a game's appmanifest installs to.
inline QString manifestInstallDir(const QByteArray &acf)
{
    static const QRegularExpression dir(QStringLiteral("\"installdir\"\\s+\"([^\"]*)\""));
    return dir.match(QString::fromUtf8(acf)).captured(1);
}

// Is the exe at `exePath` inside `dir`? Windows paths: either separator, any
// case, and "C:\Games\Foo" does not contain "C:\Games\Foobar\x.exe".
inline bool insideDir(const QString &exePath, const QString &dir)
{
    if (exePath.isEmpty() || dir.isEmpty())
        return false;
    // Not QDir::fromNativeSeparators: that is a no-op off Windows, and the test runs on Linux.
    const auto slashes = [](QString p) { return QDir::cleanPath(p.replace(QLatin1Char('\\'), QLatin1Char('/'))); };
    QString d = slashes(dir);
    if (!d.endsWith(QLatin1Char('/')))
        d += QLatin1Char('/');
    return slashes(exePath).startsWith(d, Qt::CaseInsensitive);
}

// Every library "path" in Steam's libraryfolders.vdf (backslashes doubled).
inline QStringList libraryPaths(const QByteArray &vdf)
{
    static const QRegularExpression path(QStringLiteral("\"path\"\\s+\"([^\"]*)\""));
    QStringList out;
    for (auto it = path.globalMatch(QString::fromUtf8(vdf)); it.hasNext();)
        out << it.next().captured(1).replace(QLatin1String("\\\\"), QLatin1String("\\"));
    return out;
}

// A Steam game's art in the client's own cache (<steam>/appcache/
// librarycache), "" when it has none. Wide pictures first, as the card is
// wide: the header, the library header (newer clients keep it in a hashed
// subfolder), the hero, then the portrait cover; the old flat layout as
// <id>_<kind>.jpg last.
inline QString steamCover(const QString &steamRoot, int appId)
{
    const QString cache = steamRoot + QStringLiteral("/appcache/librarycache/");
    const QString dir = cache + QString::number(appId);
    const auto first = [&dir](std::initializer_list<const char *> names) -> QString {
        for (const char *name : names) {
            const QString path = dir + QLatin1Char('/') + QLatin1String(name);
            if (QFileInfo::exists(path))
                return path;
        }
        return {};
    };
    QString found = first({"header.jpg", "library_header.jpg"});
    if (!found.isEmpty())
        return found;
    for (const QFileInfo &sub : QDir(dir).entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot)) {
        const QString path = sub.filePath() + QStringLiteral("/library_header.jpg");
        if (QFileInfo::exists(path))
            return path;
    }
    found = first({"library_hero.jpg", "library_600x900.jpg"});
    if (!found.isEmpty())
        return found;
    for (const char *kind : {"header", "library_600x900"}) {
        const QString path = cache + QStringLiteral("%1_%2.jpg").arg(appId).arg(QLatin1String(kind));
        if (QFileInfo::exists(path))
            return path;
    }
    return {};
}

// GeForce NOW's native client logs the game it streams in its
// CxNative_GeForceNOW.log: "CShadowPlayApi::NotifyGameStart <name> PID: ..."
// once the stream starts, "NotifyGameEnd with PID = ..." when it ends. Reads
// the lines of `chunk` in order, starting from `current` (what the earlier
// part of the log said), and returns the game streaming after them, "" for
// none. The client running is not a game: its library and the queue are not.
inline QString gfnGame(const QByteArray &chunk, QString current)
{
    static const QRegularExpression start(QStringLiteral("CShadowPlayApi::NotifyGameStart (.+?) PID: "));
    static const QRegularExpression marks(QStringLiteral("[\\x{00AE}\\x{2122}\\x{00A9}]")); // ® ™ ©
    for (const QByteArray &line : chunk.split('\n')) {
        if (line.contains("NotifyGameEnd with PID")) {
            current.clear();
        } else if (line.contains("CShadowPlayApi::NotifyGameStart")) {
            const QRegularExpressionMatch m = start.match(QString::fromUtf8(line));
            if (m.hasMatch())
                current = m.captured(1).remove(marks).trimmed();
        }
    }
    return current;
}

// A name reduced to what two spellings of it share: "Assassin's Creed® II"
// and "AssassinsCreedII" give the same key.
inline QString nameKey(const QString &name)
{
    QString key;
    for (const QChar c : name)
        if (c.isLetterOrNumber())
            key += c.toLower();
    return key;
}

// The art URLs Heroic lists for a game (Epic, GOG, Amazon) in one of its
// store_cache/*_library.json files, wide pictures first; the game is matched
// by title, store id, folder or executable name.
inline QStringList heroicArtUrls(const QByteArray &libraryJson, const QString &name)
{
    // A store launcher's exe name as stored before 0.8.10 matches too.
    const QString want = nameKey(name), wantGame = nameKey(gameName(name));
    const QJsonObject root = QJsonDocument::fromJson(libraryJson).object();
    const QJsonArray games = root.contains(QLatin1String("library")) ? root.value(QLatin1String("library")).toArray()
                                                                       : root.value(QLatin1String("games")).toArray();
    for (const QJsonValue &value : games) {
        const QJsonObject game = value.toObject();
        const QString exe = game.value(QLatin1String("install")).toObject().value(QLatin1String("executable")).toString();
        const QStringList names{game.value(QLatin1String("title")).toString(), game.value(QLatin1String("app_name")).toString(),
                                game.value(QLatin1String("folder_name")).toString(), exe.isEmpty() ? QString() : gameName(exe)};
        if (want.isEmpty() || !std::ranges::any_of(names, [&](const QString &n) {
                const QString key = nameKey(n);
                return key == want || key == wantGame;
            }))
            continue;
        QStringList urls;
        for (const char *key : {"art_cover", "art_background", "art_square"}) {
            const QString url = game.value(QLatin1String(key)).toString();
            if (!url.isEmpty())
                urls << url << url + QStringLiteral("?h=400&resize=1&w=300"); // Heroic's grid size for Epic art
        }
        return urls;
    }
    return {};
}

// The Lutris slug of a game, from one of its games/<slug>-<id>.yml configs:
// matched by the slug itself or by the executable the config runs.
inline QString lutrisSlug(const QString &configFile, const QByteArray &yml, const QString &name)
{
    const QString want = nameKey(name);
    QString slug = QFileInfo(configFile).completeBaseName();
    slug.remove(QRegularExpression(QStringLiteral("-\\d+$")));
    if (want.isEmpty() || slug.isEmpty())
        return {};
    if (nameKey(slug) == want)
        return slug;
    static const QRegularExpression exeLine(QStringLiteral("^\\s*exe:\\s*['\"]?([^'\"\\n]+)"),
                                            QRegularExpression::MultilineOption);
    const QRegularExpressionMatch m = exeLine.match(QString::fromUtf8(yml));
    return m.hasMatch() && nameKey(gameName(m.captured(1).trimmed())) == want ? slug : QString();
}

// A picture of any game from what its launcher keeps on disk, "" when none
// has one: Heroic's image cache (files named by the SHA-256 of the art URL)
// and Lutris's cover art. Steam's own art is steamCover(). Reads a few MB of
// Heroic's library lists, so it runs off the GUI thread.
inline QString launcherCover(const QString &name)
{
    const QString home = QDir::homePath();
    const auto readAll = [](const QString &path) {
        QFile f(path);
        return f.open(QIODevice::ReadOnly) ? f.read(32 << 20) : QByteArray();
    };
    QStringList heroic{home + QStringLiteral("/.config/heroic"),
                       home + QStringLiteral("/.var/app/com.heroicgameslauncher.hgl/config/heroic")};
    if (const QString appData = qEnvironmentVariable("APPDATA"); !appData.isEmpty())
        heroic << appData + QStringLiteral("/heroic"); // Windows
    for (const QString &root : std::as_const(heroic)) {
        if (!QFileInfo::exists(root + QStringLiteral("/images-cache")))
            continue;
        for (const char *store : {"legendary_library.json", "gog_library.json", "nile_library.json"}) {
            const QByteArray json = readAll(root + QStringLiteral("/store_cache/") + QLatin1String(store));
            for (const QString &url : heroicArtUrls(json, name)) {
                const QString file = root + QStringLiteral("/images-cache/")
                                     + QString::fromLatin1(QCryptographicHash::hash(url.toUtf8(), QCryptographicHash::Sha256).toHex());
                if (QFileInfo(file).size() > 0)
                    return file;
            }
        }
    }
    const QString flatpak = home + QStringLiteral("/.var/app/net.lutris.Lutris");
    for (const auto &[config, data] : {std::pair{home + QStringLiteral("/.config/lutris"), home + QStringLiteral("/.local/share/lutris")},
                                       std::pair{flatpak + QStringLiteral("/config/lutris"), flatpak + QStringLiteral("/data/lutris")}}) {
        for (const QString &dir : {config + QStringLiteral("/games"), data + QStringLiteral("/games")}) {
            for (const QFileInfo &yml : QDir(dir).entryInfoList({QStringLiteral("*.yml")}, QDir::Files)) {
                const QString slug = lutrisSlug(yml.fileName(), readAll(yml.filePath()).left(64 * 1024), name);
                if (slug.isEmpty())
                    continue;
                for (const QString &art : {data + QStringLiteral("/coverart/"), data + QStringLiteral("/banners/"),
                                           home + QStringLiteral("/.cache/lutris/coverart/"),
                                           home + QStringLiteral("/.cache/lutris/banners/")})
                    for (const char *ext : {".jpg", ".png"})
                        if (QFileInfo::exists(art + slug + QLatin1String(ext)))
                            return art + slug + QLatin1String(ext);
            }
        }
    }
    return {};
}

// The icon a desktop entry named like the game shows in the taskbar and the
// launcher (Steam writes one per game, "Icon=steam_icon_<appid>"), as the
// entry has it: a theme name or a file path; "" when no entry matches.
inline QString desktopIcon(const QString &name, const QStringList &applicationDirs)
{
    const QString want = nameKey(name), wantGame = nameKey(gameName(name));
    if (want.isEmpty())
        return {};
    static const QRegularExpression nameLine(QStringLiteral("^Name=(.*)$"), QRegularExpression::MultilineOption);
    static const QRegularExpression iconLine(QStringLiteral("^Icon=(.*)$"), QRegularExpression::MultilineOption);
    for (const QString &dir : applicationDirs) {
        for (const QFileInfo &entry : QDir(dir).entryInfoList({QStringLiteral("*.desktop")}, QDir::Files)) {
            QFile f(entry.filePath());
            if (!f.open(QIODevice::ReadOnly))
                continue;
            const QString text = QString::fromUtf8(f.read(16 * 1024));
            const QString key = nameKey(nameLine.match(text).captured(1));
            if (key.isEmpty() || (key != want && key != wantGame))
                continue;
            if (const QString icon = iconLine.match(text).captured(1).trimmed(); !icon.isEmpty())
                return icon;
        }
    }
    return {};
}
}
