#include <QTemporaryDir>
#include <QTest>
#include "record/GameMatch.h"

namespace {
template<int N> QByteArray raw(const char (&s)[N]) { return QByteArray(s, N - 1); }
}

class GameMatchTest : public QObject
{
    Q_OBJECT
private slots:
    void protonOutsideSteam()
    {
        QCOMPARE(GameMatch::protonGame(raw("python3\0/home/u/.local/share/umu/proton\0waitforexitandrun\0/games/Hades II/Hades2.exe\0")),
                 QStringLiteral("Hades2"));
        QCOMPARE(GameMatch::protonGame(raw("python3\0/x/Proton 9.0/proton\0waitforexitandrun\0Z:\\Games\\Foo\\Foo.EXE\0")),
                 QStringLiteral("Foo"));
        // Other verbs (the prefix setup Proton runs first) are not the game.
        QCOMPARE(GameMatch::protonGame(raw("python3\0/x/proton\0run\0/g/setup.exe\0")), QString());
        QCOMPARE(GameMatch::protonGame(raw("python3\0/usr/bin/http.server\0")), QString());
    }
    void gameNames()
    {
        QCOMPARE(GameMatch::gameName(QStringLiteral("Z:\\Epic\\FortniteBootstrapper.exe")), QStringLiteral("Fortnite"));
        QCOMPARE(GameMatch::gameName(QStringLiteral("/g/Foo-Win64-Shipping.exe")), QStringLiteral("Foo"));
        QCOMPARE(GameMatch::gameName(QStringLiteral("Launcher.exe")), QStringLiteral("Launcher"));
        QCOMPARE(GameMatch::gameName(QStringLiteral("/usr/bin/hl2_linux")), QStringLiteral("hl2_linux"));
    }
    void runtimeHelpersAreNotGames()
    {
        // What GameMode listed for a Steam game: truncated comms and full argv[0].
        for (const char *n : {"steam-runtime-l", "steam-runtime-launcher-service", "i386-linux-gnu-",
                              "x86_64-linux-gnu-capsule-capture-libs", "pressure-vessel-wrap", "wine64-preloader",
                              "wineserver", "reaper", ""})
            QVERIFY2(GameMatch::notAGame(QString::fromLatin1(n)), n);
        QVERIFY(!GameMatch::notAGame(QStringLiteral("Fortnite")));
        QVERIFY(!GameMatch::notAGame(QStringLiteral("hl2_linux")));
    }
    void launcherArt()
    {
        QCOMPARE(GameMatch::nameKey(QStringLiteral("Assassin's Creed® II")), QStringLiteral("assassinscreedii"));
        // No raw string literals here: moc's tokenizer mis-reads them.
        const QByteArray heroic = "{\"library\":[{\"title\":\"Other\",\"art_cover\":\"https://x/o\"},"
                                  "{\"title\":\"Fortnite\",\"art_cover\":\"https://x/wide\",\"art_square\":\"https://x/sq\","
                                  "\"install\":{\"executable\":\"FortniteGame/Binaries/Win64/FortniteBootstrapper.exe\"}}]}";
        const QStringList urls = GameMatch::heroicArtUrls(heroic, QStringLiteral("Fortnite"));
        QCOMPARE(urls.value(0), QStringLiteral("https://x/wide"));
        QCOMPARE(urls.value(2), QStringLiteral("https://x/sq"));
        QVERIFY(GameMatch::heroicArtUrls(heroic, QStringLiteral("Unknown")).isEmpty());
        QCOMPARE(GameMatch::heroicArtUrls("{\"games\":[{\"title\":\"Witcher 3\",\"art_cover\":\"u\"}]}",
                                          QStringLiteral("witcher3")).size(), 2);
        QCOMPARE(GameMatch::heroicArtUrls(heroic, QStringLiteral("FortniteBootstrapper")).value(0), QStringLiteral("https://x/wide"));

        QCOMPARE(GameMatch::lutrisSlug(QStringLiteral("the-witcher-3-1712345678.yml"), {}, QStringLiteral("The Witcher 3")),
                 QStringLiteral("the-witcher-3"));
        QCOMPARE(GameMatch::lutrisSlug(QStringLiteral("league-of-legends-17.yml"),
                                       "game:\n  exe: /games/lol/drive_c/Riot Games/LeagueClient.exe\n", QStringLiteral("LeagueClient")),
                 QStringLiteral("league-of-legends"));
        QVERIFY(GameMatch::lutrisSlug(QStringLiteral("doom-1.yml"), "game:\n  exe: doom.exe\n", QStringLiteral("Quake")).isEmpty());
    }
    void desktopIcons()
    {
        QTemporaryDir dir;
        QFile steam(dir.filePath(QStringLiteral("Among Us.desktop")));
        QVERIFY(steam.open(QIODevice::WriteOnly));
        steam.write("[Desktop Entry]\nName=Among Us\nExec=steam steam://rungameid/945360\nIcon=steam_icon_945360\n");
        steam.close();
        QCOMPARE(GameMatch::desktopIcon(QStringLiteral("Among Us"), {dir.path()}), QStringLiteral("steam_icon_945360"));
        QCOMPARE(GameMatch::desktopIcon(QStringLiteral("AmongUs"), {dir.path()}), QStringLiteral("steam_icon_945360"));
        QVERIFY(GameMatch::desktopIcon(QStringLiteral("Among Them"), {dir.path()}).isEmpty());
    }
    void cloudClients()
    {
        QCOMPARE(GameMatch::cloudClient("GeForceNOW\n"), QStringLiteral("GeForce NOW"));
        QCOMPARE(GameMatch::cloudClient("moonlight"), QStringLiteral("Moonlight"));
        QCOMPARE(GameMatch::cloudClient("steamlink"), QStringLiteral("Steam Link"));
        QCOMPARE(GameMatch::cloudClient("steam"), QString());
        QCOMPARE(GameMatch::cloudClient("moonlight-x"), QString());
    }
    void browserAppWindows()
    {
        QVERIFY(GameMatch::isBrowser("chrome"));
        QVERIFY(GameMatch::isBrowser("msedge"));
        QVERIFY(!GameMatch::isBrowser("firefox"));
        QCOMPARE(GameMatch::cloudPage(raw("/opt/google/chrome/chrome\0--app=https://www.xbox.com/pl-PL/play\0")),
                 QStringLiteral("Xbox Cloud Gaming"));
        QCOMPARE(GameMatch::cloudPage(raw("chromium\0--app=https://play.geforcenow.com/mall/\0")),
                 QStringLiteral("GeForce NOW"));
        QCOMPARE(GameMatch::cloudPage(raw("chromium\0--app=https://luna.amazon.com/\0")),
                 QStringLiteral("Amazon Luna"));
        // A page open in an ordinary window is not an app window.
        QCOMPARE(GameMatch::cloudPage(raw("chromium\0https://www.xbox.com/play\0")), QString());
        QCOMPARE(GameMatch::cloudPage(raw("chromium\0--app=https://www.xbox.com/pl-PL/games\0")), QString());
        // A service named only in the query is not that service.
        QCOMPARE(GameMatch::cloudPage(raw("chromium\0--app=https://example.com/?next=play.geforcenow.com\0")), QString());
    }
    void steamFiles()
    {
        QCOMPARE(GameMatch::manifestName("\"AppState\"\n{\n\t\"appid\"\t\t\"1091500\"\n\t\"name\"\t\t\"Cyberpunk 2077\"\n"),
                 QStringLiteral("Cyberpunk 2077"));
        QCOMPARE(GameMatch::manifestName("garbage"), QString());
        QCOMPARE(GameMatch::libraryPaths("\"0\"\n{\n\t\t\"path\"\t\t\"/home/u/.local/share/Steam\"\n}\n\"1\"\n{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n}"),
                 QStringList({QStringLiteral("/home/u/.local/share/Steam"), QStringLiteral("D:\\SteamLibrary")}));
        QCOMPARE(GameMatch::manifestInstallDir("\"AppState\"\n{\n\t\"name\"\t\t\"Hades II\"\n\t\"installdir\"\t\t\"Hades II\"\n"),
                 QStringLiteral("Hades II"));
        QCOMPARE(GameMatch::manifestInstallDir("garbage"), QString());
        const QString dir = QStringLiteral("D:\\SteamLibrary\\steamapps\\common\\Foo");
        QVERIFY(GameMatch::insideDir(QStringLiteral("d:\\steamlibrary\\STEAMAPPS\\common\\foo\\bin\\Foo.exe"), dir));
        QVERIFY(GameMatch::insideDir(QStringLiteral("D:/SteamLibrary/steamapps/common/Foo/Foo.exe"), dir + QLatin1Char('\\')));
        QVERIFY(!GameMatch::insideDir(QStringLiteral("D:\\SteamLibrary\\steamapps\\common\\Foobar\\Foo.exe"), dir));
        QVERIFY(!GameMatch::insideDir(QStringLiteral("D:\\SteamLibrary\\steamapps\\common\\Foo"), dir));
        QVERIFY(!GameMatch::insideDir(QString(), dir));
        QVERIFY(!GameMatch::insideDir(QStringLiteral("C:\\x.exe"), QString()));
    }
    void geforceNowLog()
    {
        const QByteArray launch =
            "2026-11-22T00:50:58.395[I] cefclien 1398     ShadowPlayApi.cpp:109  CreateGfnCaptureStreamApiInt\n";
        QCOMPARE(GameMatch::gfnGame(launch, QString()), QString()); // the client alone is no game
        const QByteArray start =
            "2026-11-22T00:53:23.859[I]                   ShadowPlayApi.cpp:3280 StreamingStarted calling NotifyGameStart\n"
            "2026-11-22T00:53:23.859[D] libgfnsp TASK     ShadowPlayApi.cpp:3492 CShadowPlayApi::NotifyGameStart Fortnite\xc2\xae PID: 100013311 CMSID: 100013311\n"
            "2026-11-22T00:53:25.652[I] libgfnsp TASK              Rtsp.cpp:68   operator() NotifyGameStart not required\n";
        QCOMPARE(GameMatch::gfnGame(start, QString()), QStringLiteral("Fortnite"));
        QCOMPARE(GameMatch::gfnGame(launch, QStringLiteral("Fortnite")), QStringLiteral("Fortnite")); // later lines keep it
        const QByteArray end =
            "2026-11-21T21:58:25.834[I] cefclien 1401     ShadowPlayApi.cpp:3537 NotifyGameEnd with PID = 100013311 isStremEnd 1\n";
        QCOMPARE(GameMatch::gfnGame(end, QStringLiteral("Fortnite")), QString());
        QCOMPARE(GameMatch::gfnGame(start + end, QString()), QString());
    }
    void steamCovers()
    {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        const QString cache = root.path() + QStringLiteral("/appcache/librarycache/");
        const auto touch = [](const QString &path) {
            QDir().mkpath(QFileInfo(path).path());
            QFile f(path);
            QVERIFY(f.open(QIODevice::WriteOnly));
        };
        QCOMPARE(GameMatch::steamCover(root.path(), 10), QString());
        touch(cache + QStringLiteral("10/library_600x900.jpg"));
        QCOMPARE(GameMatch::steamCover(root.path(), 10), cache + QStringLiteral("10/library_600x900.jpg"));
        touch(cache + QStringLiteral("10/abc123/library_header.jpg"));
        QCOMPARE(GameMatch::steamCover(root.path(), 10), cache + QStringLiteral("10/abc123/library_header.jpg"));
        touch(cache + QStringLiteral("10/library_600x900.jpg")); // portrait loses to the wide one
        QCOMPARE(GameMatch::steamCover(root.path(), 10), cache + QStringLiteral("10/abc123/library_header.jpg"));
        touch(cache + QStringLiteral("10/header.jpg"));
        QCOMPARE(GameMatch::steamCover(root.path(), 10), cache + QStringLiteral("10/header.jpg"));
        touch(cache + QStringLiteral("20_library_600x900.jpg")); // the old flat layout
        QCOMPARE(GameMatch::steamCover(root.path(), 20), cache + QStringLiteral("20_library_600x900.jpg"));
    }
};

QTEST_APPLESS_MAIN(GameMatchTest)
#include "GameMatchTest.moc"
