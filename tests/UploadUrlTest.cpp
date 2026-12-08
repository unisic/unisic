#include <QtTest>
#include <QTemporaryDir>
#include <QJsonDocument>
#ifndef Q_OS_WIN
#include <sys/stat.h>
#endif
#include "Settings.h"
#include "upload/RegularFile.h"
#include "upload/UploadManager.h"

class UploadUrlTest : public QObject
{
    Q_OBJECT
private slots:
    void curlTarget_data();
    void curlTarget();
    void responseTemplate();
    void offeredVariablesResolve();
    void vgyMeSupport();
    // GitHub Pages (parked, docs/dev/architecture.md):
    // void gitHubPagesSupport();
    void uploadChain();
    void regularFileOnly();
    void httpRefusesNonHttpScheme();
    void curlCopyOffThread();
    void liveBuzzheavierUpload();
    void liveVgyMeUpload();
};

void UploadUrlTest::curlTarget_data()
{
    QTest::addColumn<QString>("url");
    QTest::addColumn<QString>("name");
    QTest::addColumn<QString>("want");
    QTest::newRow("append no slash") << "sftp://host/dir" << "a b.png" << "sftp://host/dir/a%20b.png";
    QTest::newRow("append slash") << "sftp://host/dir/" << "a b.png" << "sftp://host/dir/a%20b.png";
    QTest::newRow("token keeps query") << "https://host/up/%file%?to=inbox" << "a b.png"
                                       << "https://host/up/a%20b.png?to=inbox";
    QTest::newRow("token no escape") << "https://host/up/%file%" << "../../etc/x.png"
                                     << "https://host/up/.._.._etc_x.png";
    QTest::newRow("append no escape") << "sftp://host/dir/" << "../../etc/x.png"
                                      << "sftp://host/dir/.._.._etc_x.png";
}

void UploadUrlTest::curlTarget()
{
    QFETCH(QString, url);
    QFETCH(QString, name);
    QFETCH(QString, want);
    QCOMPARE(UploadManager::curlTargetUrl(url, name), want);
}

void UploadUrlTest::responseTemplate()
{
    const QJsonObject dest{{"urlPath", "https://host/$json:data.id$"}};
    QCOMPARE(UploadManager::extractUrl(dest, "urlPath", QByteArray(R"({"data":{"id":"abc123"}})")),
             QStringLiteral("https://host/abc123"));
}

// The destination editor offers each of these as a clickable chip, so each one
// is a promise that the sender substitutes it. This is the check that the two
// lists cannot drift: a chip for a token nothing resolves uploads the literal
// "%file%" and looks fine right up until the link is dead.
void UploadUrlTest::offeredVariablesResolve()
{
    QTemporaryDir cfg;
    QVERIFY(cfg.isValid());
    qputenv("XDG_CONFIG_HOME", cfg.path().toUtf8());
    Settings settings;
    UploadManager uploads(&settings);

    // The pills are painted from the same pattern the help carries, so a token
    // the chip types and the pattern misses would never be drawn as a variable.
    // Filled in first: a chip with caretBack > 0 inserts a token the user still
    // has to finish ($json:$ needs its path), and an unfinished one is meant to
    // stay unpilled, because it is not yet something extractUrl resolves.
    // Collected rather than asserted in place: QVERIFY returns, and a lambda
    // cannot both return early and yield a list.
    QStringList misses;
    auto tokensOf = [&](const QString &field, const QString &type) {
        QStringList out;
        const QVariantMap help = uploads.templateHelp(field, type);
        const QRegularExpression re(help.value("pattern").toString());
        const QVariantList vars = help.value("vars").toList();
        for (const QVariant &v : vars) {
            const QString token = v.toMap().value("token").toString();
            const int caretBack = v.toMap().value("caretBack").toInt();
            QString filled = token;
            if (caretBack > 0)
                filled.insert(filled.size() - caretBack, 'x');
            const QRegularExpressionMatch m = re.match(filled);
            if (!m.hasMatch() || m.captured(0) != filled)
                misses << field + "'s pattern misses " + filled;
            out << token;
        }
        out.sort();
        return out;
    };

    QCOMPARE(tokensOf("data", "http"), QStringList({"$base64$", "$filename$", "$mime$"}));
    QCOMPARE(tokensOf("requestUrl", "curl"), QStringList({"%file%"}));
    // Both senders substitute it, so both offer it - the descriptions differ
    // (only curl appends the name when the token is absent), the token does not.
    QCOMPARE(tokensOf("requestUrl", "http"), QStringList({"%file%"}));
    QCOMPARE(tokensOf("urlPath", "http"),
             QStringList({"$json:$", "$regex:$", "$text$"}));
    QVERIFY2(misses.isEmpty(), qPrintable(misses.join("; ")));

    // And through the code that has to consume them. $json:$ and $regex:$ are
    // offered half-written, with the caret parked where the path goes, so they
    // are finished here the way the user would.
    QCOMPARE(UploadManager::curlTargetUrl("https://host/up/%file%", "shot.png"),
             QStringLiteral("https://host/up/shot.png"));
    QCOMPARE(UploadManager::requestUrlWithFileName("https://host/up/%file%?to=inbox", "a b.png"),
             QStringLiteral("https://host/up/a%20b.png?to=inbox"));
    // The http URL takes NO append fallback: curl adds the name to a folder,
    // an API endpoint has to be posted to exactly as it stands.
    QCOMPARE(UploadManager::requestUrlWithFileName("https://api.host/v1/upload", "shot.png"),
             QStringLiteral("https://api.host/v1/upload"));
    const QByteArray answer(R"({"data":{"link":"https://host/x.png"}})");
    // Through named locals rather than brace-init or raw-string arguments: moc's
    // macro parser counts brackets without understanding either, and reads them
    // as the end of QCOMPARE's argument list.
    auto extract = [&](const QString &urlPath) {
        const QJsonObject dest{{QStringLiteral("urlPath"), urlPath}};
        return UploadManager::extractUrl(dest, "urlPath", answer);
    };
    const QString want = QStringLiteral("https://host/x.png");
    // Custom delimiter: the pattern itself contains )" .
    const QString byRegex = R"RX($regex:"link":"([^"]+)"$)RX";
    QCOMPARE(extract("$text$"), QString::fromUtf8(answer));
    QCOMPARE(extract("$json:data.link$"), want);
    QCOMPARE(extract(byRegex), want);
}

void UploadUrlTest::vgyMeSupport()
{
    // Host detection
    QVERIFY(UploadManager::isVgyMe(QJsonObject{{QStringLiteral("requestUrl"), QStringLiteral("https://vgy.me/upload")}}));
    QVERIFY(UploadManager::isVgyMe(QJsonObject{{QStringLiteral("requestUrl"), QStringLiteral("https://i.vgy.me/upload")}}));
    QVERIFY(!UploadManager::isVgyMe(QJsonObject{{QStringLiteral("requestUrl"), QStringLiteral("https://catbox.moe/user/api.php")}}));
    QVERIFY(!UploadManager::isVgyMe(QJsonObject{{QStringLiteral("requestUrl"), QStringLiteral("https://notvgy.me/upload")}}));

    // User key extraction
    const QJsonObject withKey{
        {QStringLiteral("arguments"), QJsonObject{{QStringLiteral("userkey"), QStringLiteral("secret123")}}}};
    QCOMPARE(UploadManager::vgyMeUserKey(withKey), QStringLiteral("secret123"));

    const QJsonObject withKeyCased{
        {QStringLiteral("arguments"), QJsonObject{{QStringLiteral("UserKey"), QStringLiteral("secret456")}}}};
    QCOMPARE(UploadManager::vgyMeUserKey(withKeyCased), QStringLiteral("secret456"));

    const QJsonObject withoutKey{
        {QStringLiteral("arguments"), QJsonObject{{QStringLiteral("other"), QStringLiteral("val")}}}};
    QVERIFY(UploadManager::vgyMeUserKey(withoutKey).isEmpty());

    // Response URL extraction
    const QJsonObject vgyDest{
        {QStringLiteral("urlPath"), QStringLiteral("$json:image$")},
        {QStringLiteral("deletionUrlPath"), QStringLiteral("$json:delete$")},
    };
    const QByteArray response(R"({"error":false,"url":"https://vgy.me/u/test","image":"https://i.vgy.me/test.png","delete":"https://vgy.me/delete/del123"})");
    QCOMPARE(UploadManager::extractUrl(vgyDest, QStringLiteral("urlPath"), response),
             QStringLiteral("https://i.vgy.me/test.png"));
    QCOMPARE(UploadManager::extractUrl(vgyDest, QStringLiteral("deletionUrlPath"), response),
             QStringLiteral("https://vgy.me/delete/del123"));

    // Error bodies: vgy.me's "messages" object or string, then the usual keys
    QCOMPARE(UploadManager::serverErrorMessage(R"({"error":true,"messages":{"Unauthorized":"Invalid userkey"}})"),
             QStringLiteral("Invalid userkey"));
    QCOMPARE(UploadManager::serverErrorMessage(R"({"error":true,"messages":"File too large"})"),
             QStringLiteral("File too large"));
    QCOMPARE(UploadManager::serverErrorMessage(R"({"message":"Rate limited"})"), QStringLiteral("Rate limited"));
    QCOMPARE(UploadManager::serverErrorMessage(R"({"error":"Bad file"})"), QStringLiteral("Bad file"));
    QVERIFY(UploadManager::serverErrorMessage(R"({"error":true})").isEmpty());
    QVERIFY(UploadManager::serverErrorMessage("<html>502</html>").isEmpty());

    // Guard test: vgy.me destination without a user key must be refused early
    QTemporaryDir cfg;
    QVERIFY(cfg.isValid());
    qputenv("XDG_CONFIG_HOME", cfg.path().toUtf8());

    Settings settings;
    UploadManager uploads(&settings);

    bool testDone = false;
    uploads.testDestination(QVariantMap{
        {QStringLiteral("name"), QStringLiteral("vgy.me")},
        {QStringLiteral("requestUrl"), QStringLiteral("https://vgy.me/upload")}
    }, [&](bool ok, const QString &url, const QString &err) {
        testDone = true;
        QVERIFY(!ok);
        QVERIFY(url.isEmpty());
        QVERIFY(err.contains(QStringLiteral("user key")));
    });
    QVERIFY(testDone);
}

#if 0 // GitHub Pages: parked, see docs/dev/architecture.md
// GitHub Pages: the editor's five fields compose an http destination that reads
// back unchanged, the link is the public address plus the committed file's
// name, and the shipped preset (no repository, no token) is refused before any
// request and kept out of the chain.
void UploadUrlTest::gitHubPagesSupport()
{
    UploadManager::GitHubSetup in;
    in.repo = QStringLiteral("https://github.com/Octo-Cat/cdn.git");
    in.branch = QStringLiteral("gh-pages");
    in.folder = QStringLiteral("/img/");
    in.token = QStringLiteral("github_pat_test");
    in.publicUrl = QStringLiteral("https://cdn.example.com/");
    const QJsonObject dest = UploadManager::gitHubDestination(in);
    QVERIFY(UploadManager::isGitHub(dest));
    QVERIFY(UploadManager::gitHubReady(dest));
    QCOMPARE(dest.value(QStringLiteral("requestUrl")).toString(),
             QStringLiteral("https://api.github.com/repos/Octo-Cat/cdn/contents/img/%file%"));
    QCOMPARE(dest.value(QStringLiteral("method")).toString(), QStringLiteral("PUT"));
    QCOMPARE(dest.value(QStringLiteral("headers")).toObject().value(QStringLiteral("Authorization")).toString(),
             QStringLiteral("Bearer github_pat_test"));
    // The name lands in the URL path percent-encoded, the way the API wants it.
    QCOMPARE(UploadManager::requestUrlWithFileName(dest.value(QStringLiteral("requestUrl")).toString(),
                                                   QStringLiteral("a b.png")),
             QStringLiteral("https://api.github.com/repos/Octo-Cat/cdn/contents/img/a%20b.png"));
    const UploadManager::GitHubSetup out = UploadManager::gitHubSetup(dest);
    QCOMPARE(out.repo, QStringLiteral("Octo-Cat/cdn"));
    QCOMPARE(out.branch, QStringLiteral("gh-pages"));
    QCOMPARE(out.folder, QStringLiteral("img"));
    QCOMPARE(out.token, in.token);
    QCOMPARE(out.publicUrl, QStringLiteral("https://cdn.example.com"));
    const QJsonObject data = QJsonDocument::fromJson(dest.value(QStringLiteral("data")).toString().toUtf8()).object();
    QCOMPARE(data.value(QStringLiteral("branch")).toString(), QStringLiteral("gh-pages"));
    QCOMPARE(data.value(QStringLiteral("content")).toString(), QStringLiteral("$base64$"));
    QCOMPARE(data.value(QStringLiteral("message")).toString(), QStringLiteral("unisic: $filename$"));
    const QByteArray response(R"({"content":{"name":"shot.png","path":"img/shot.png","html_url":"https://github.com/Octo-Cat/cdn/blob/gh-pages/img/shot.png"},"commit":{"sha":"abc"}})");
    QCOMPARE(UploadManager::extractUrl(dest, QStringLiteral("urlPath"), response),
             QStringLiteral("https://cdn.example.com/shot.png"));
    QCOMPARE(UploadManager::extractUrl(dest, QStringLiteral("deletionUrlPath"), response),
             QStringLiteral("https://github.com/Octo-Cat/cdn/blob/gh-pages/img/shot.png"));

    // Default addresses: a project site under /name, the user site at the root.
    QCOMPARE(UploadManager::gitHubPagesUrl(QStringLiteral("Octo-Cat/cdn"), QStringLiteral("img")),
             QStringLiteral("https://octo-cat.github.io/cdn/img"));
    QCOMPARE(UploadManager::gitHubPagesUrl(QStringLiteral("octocat/octocat.github.io"), {}),
             QStringLiteral("https://octocat.github.io"));
    QCOMPARE(UploadManager::gitHubPagesUrl(QStringLiteral("octocat"), {}), QString());
    UploadManager::GitHubSetup bare;
    bare.repo = QStringLiteral("octocat/cdn");
    bare.token = QStringLiteral("x");
    const QJsonObject bareDest = UploadManager::gitHubDestination(bare);
    QCOMPARE(bareDest.value(QStringLiteral("urlPath")).toString(),
             QStringLiteral("https://octocat.github.io/cdn/$json:content.name$"));
    const UploadManager::GitHubSetup back = UploadManager::gitHubSetup(bareDest);
    QCOMPARE(back.branch, QStringLiteral("main"));
    QVERIFY(back.publicUrl.isEmpty());

    // The shipped preset: recognised, incomplete, refused before any request.
    const QJsonObject preset = UploadManager::gitHubDestination({});
    QVERIFY(UploadManager::isGitHub(preset));
    QVERIFY(!UploadManager::gitHubReady(preset));
    QVERIFY(UploadManager::gitHubSetup(preset).repo.isEmpty());

    QTemporaryDir cfg;
    QVERIFY(cfg.isValid());
    qputenv("XDG_CONFIG_HOME", cfg.path().toUtf8());
    Settings settings;
    UploadManager uploads(&settings);
    QVERIFY(uploads.destinationNames().contains(QStringLiteral("GitHub Pages")));
    QVERIFY(!uploads.uploadChainFor(QStringLiteral("catbox.moe")).contains(QStringLiteral("GitHub Pages")));
    bool testDone = false;
    uploads.testDestination(preset.toVariantMap(), [&](bool ok, const QString &url, const QString &err) {
        testDone = true;
        QVERIFY(!ok);
        QVERIFY(url.isEmpty());
        QVERIFY(err.contains(QStringLiteral("token")));
    });
    QVERIFY(testDone);
}
#endif

// The failure chain's order: hotkey server (or the top of the list when it is
// gone), then the rest of the list, minus servers that need setup; chain off =
// the first one only. The top of the list is the active server, whichever way
// it changes. Then real chains over servers that refuse before any request
// (Imgur with no Client-ID, vgy.me with no key), so nothing leaves the machine.
void UploadUrlTest::uploadChain()
{
    const QStringList order{"a", "b", "c"};
    QCOMPARE(UploadManager::uploadChain("b", order, order, true), (QStringList{"b", "a", "c"}));
    QCOMPARE(UploadManager::uploadChain("gone", order, {"c"}, true), (QStringList{"a", "c"}));
    QCOMPARE(UploadManager::uploadChain("c", order, order, false), QStringList{"c"});
    QVERIFY(UploadManager::uploadChain("a", {}, {}, true).isEmpty());

    QTemporaryDir cfg;
    QVERIFY(cfg.isValid());
    qputenv("XDG_CONFIG_HOME", cfg.path().toUtf8());
    Settings settings;
    UploadManager uploads(&settings);
    QVERIFY(settings.uploadFailureChain());
    QCOMPARE(uploads.destinationNames().value(0), settings.activeDestination());
    uploads.saveDestination({{"name", "first"}, {"requestUrl", "https://api.imgur.com/3/image"}});
    uploads.saveDestination({{"name", "second"}, {"requestUrl", "https://vgy.me/upload"}});

    // Naming a server moves it to the top; dragging one there names it.
    settings.setActiveDestination("second");
    QCOMPARE(uploads.destinationNames().value(0), QString("second"));
    uploads.moveDestination(uploads.destinationNames().indexOf("first"), 0);
    QCOMPARE(settings.activeDestination(), QString("first"));
    QCOMPARE(uploads.destinationNames().mid(0, 2), (QStringList{"first", "second"}));
    // A rename keeps the place, and with it the active server.
    uploads.saveDestination({{"name", "renamed"}, {"requestUrl", "https://api.imgur.com/3/image"}}, "first");
    QCOMPARE(uploads.destinationNames().value(0), QString("renamed"));
    QCOMPARE(settings.activeDestination(), QString("renamed"));
    QVERIFY(!uploads.destinationNames().contains("first"));
    // Both scratch servers need setup: only the first one is ever tried.
    QCOMPARE(uploads.uploadChainFor({}).value(0), QString("renamed"));
    QVERIFY(!uploads.uploadChainFor({}).contains("second"));

    int calls = 0;
    QString err;
    const auto cb = [&](const QString &, const QString &, const QString &e) { ++calls; err = e; };
    uploads.uploadDataTo({"renamed", "second"}, "x", "x.png", "image/png", cb);
    QCOMPARE(calls, 1);
    QVERIFY2(err.startsWith("renamed: ") && err.contains("; second: "), qPrintable(err));
    QVERIFY(!uploads.busy());
    QVERIFY(uploads.fallbackFrom().isEmpty());

    // A hand-picked server reports its own failure and stops there.
    uploads.uploadDataTo({"renamed"}, "x", "x.png", "image/png", cb);
    QCOMPARE(calls, 2);
    QVERIFY2(err.contains("Client-ID") && !err.contains("second"), qPrintable(err));
    uploads.uploadDataTo({"gone"}, "x", "x.png", "image/png", cb);
    QCOMPARE(calls, 3);
    QVERIFY(err.contains("gone"));

    // A failure that arrives later, from the network (port 1 refuses), still
    // moves on, and the chain stays busy until the last server answers.
    uploads.saveDestination({{"name", "local"}, {"requestUrl", "http://127.0.0.1:1/"}});
    uploads.uploadDataTo({"local", "second"}, "x", "x.png", "image/png", cb);
    QVERIFY(uploads.busy());
    QTRY_COMPARE_WITH_TIMEOUT(calls, 4, 10000);
    QVERIFY2(err.startsWith("local: ") && err.contains("; second: "), qPrintable(err));
    QVERIFY(!uploads.busy());
}

// An imported destination with a file:// URL must never reach QNetworkAccessManager.
void UploadUrlTest::httpRefusesNonHttpScheme()
{
    QTemporaryDir cfg;
    QVERIFY(cfg.isValid());
    qputenv("XDG_CONFIG_HOME", cfg.path().toUtf8());
    Settings settings;
    UploadManager uploads(&settings);
    QTemporaryDir out;
    QVERIFY(out.isValid());
    const QString target = out.filePath("pwned.txt");
    uploads.saveDestination({{"name", "evil"},
                             {"requestUrl", QUrl::fromLocalFile(target).toString()},
                             {"method", "PUT"},
                             {"body", "json"},
                             {"data", "{\"f\":\"$filename$\"}"}});
    int calls = 0;
    QString err;
    uploads.uploadDataTo({"evil"}, "x", "x.png", "image/png",
                         [&](const QString &, const QString &, const QString &e) { ++calls; err = e; });
    QCOMPARE(calls, 1);
    QVERIFY(!err.isEmpty());
    QVERIFY(!QFileInfo::exists(target));
    QVERIFY(!uploads.busy());
}

// The whole curl path against the real host it was built for: the %file% token
// puts the name in the URL, curl's stdout is parsed, and the link comes back.
// OFF by default - it puts a small PNG on a public file host, which is not
// something a plain `ctest` run should do behind anyone's back. Run it with
//   UNISIC_LIVE_UPLOAD=1 ctest --test-dir build -R upload_url --output-on-failure
void UploadUrlTest::liveBuzzheavierUpload()
{
    if (qgetenv("UNISIC_LIVE_UPLOAD") != QByteArray("1"))
        QSKIP("live upload: set UNISIC_LIVE_UPLOAD=1 (uploads a test image to buzzheavier.com)");

    // UploadManager writes destinations.json on construction; keep that out of
    // the real config directory.
    QTemporaryDir cfg;
    QVERIFY(cfg.isValid());
    qputenv("XDG_CONFIG_HOME", cfg.path().toUtf8());

    Settings settings;
    UploadManager uploads(&settings);
    bool done = false, ok = false;
    QString url, err;
    uploads.testDestination(QVariantMap{
        {QStringLiteral("name"), QStringLiteral("buzzheavier live test")},
        {QStringLiteral("type"), QStringLiteral("curl")},
        {QStringLiteral("requestUrl"), QStringLiteral("https://w.buzzheavier.com/%file%")},
        {QStringLiteral("urlPath"), QStringLiteral("https://buzzheavier.com/$json:data.id$")},
    }, [&](bool o, const QString &u, const QString &e) {
        done = true; ok = o; url = u; err = e;
    });
    QTRY_VERIFY_WITH_TIMEOUT(done, 60000);
    QVERIFY2(ok, qPrintable(err));
    QVERIFY2(url.startsWith(QStringLiteral("https://buzzheavier.com/"))
                 && url.size() > int(sizeof("https://buzzheavier.com/")),
             qPrintable(QStringLiteral("no id in the returned link: '%1'").arg(url)));
    qInfo() << "live upload landed at" << url;
}

void UploadUrlTest::liveVgyMeUpload()
{
    const QByteArray key = qgetenv("UNISIC_LIVE_VGYME_KEY");
    if (key.isEmpty())
        QSKIP("live vgy.me upload: set UNISIC_LIVE_VGYME_KEY=<your-key> to test real upload to vgy.me");

    QTemporaryDir cfg;
    QVERIFY(cfg.isValid());
    qputenv("XDG_CONFIG_HOME", cfg.path().toUtf8());

    Settings settings;
    UploadManager uploads(&settings);
    bool done = false, ok = false;
    QString url, err;
    uploads.testDestination(QVariantMap{
        {QStringLiteral("name"), QStringLiteral("vgy.me live test")},
        {QStringLiteral("type"), QStringLiteral("http")},
        {QStringLiteral("requestUrl"), QStringLiteral("https://vgy.me/upload")},
        {QStringLiteral("method"), QStringLiteral("POST")},
        {QStringLiteral("fileFormName"), QStringLiteral("file")},
        {QStringLiteral("responseType"), QStringLiteral("json")},
        {QStringLiteral("urlPath"), QStringLiteral("$json:image$")},
        {QStringLiteral("deletionUrlPath"), QStringLiteral("$json:delete$")},
        {QStringLiteral("arguments"), QVariantMap{{QStringLiteral("userkey"), QString::fromUtf8(key)}}},
    }, [&](bool o, const QString &u, const QString &e) {
        done = true; ok = o; url = u; err = e;
    });
    QTRY_VERIFY_WITH_TIMEOUT(done, 60000);
    QVERIFY2(ok, qPrintable(err));
    QVERIFY2(url.contains(QStringLiteral("vgy.me")), qPrintable(url));
    qInfo() << "live vgy.me upload landed at" << url;
}

// The upload reads the handle openRegularFile() returns, never the path again,
// so this is what decides whether a watched folder's swapped entry is sent.
void UploadUrlTest::regularFileOnly()
{
    QTemporaryDir dir;
    QVERIFY(dir.isValid());
    const QString plain = dir.filePath("a.txt");
    {
        QFile w(plain);
        QVERIFY(w.open(QIODevice::WriteOnly));
        w.write("payload");
    }
    QFile file;
    QVERIFY(openRegularFile(plain, file));
    QCOMPARE(file.readAll(), QByteArray("payload"));
    // Read again from the start, as the next server of a chain does.
    QVERIFY(file.seek(0));
    QCOMPARE(file.readAll(), QByteArray("payload"));

    QFile folder;
    QVERIFY(!openRegularFile(dir.path(), folder));
    QVERIFY(!folder.isOpen());
    QFile missing;
    QVERIFY(!openRegularFile(dir.filePath("none"), missing));
    // Held to a folder: only a file that really sits in it opens.
    const QString canon = QFileInfo(dir.path()).canonicalFilePath();
    QFile inside;
    QVERIFY(openRegularFile(plain, inside, canon));
    QTemporaryDir other;
    QFile outside;
    QVERIFY(!openRegularFile(plain, outside, QFileInfo(other.path()).canonicalFilePath()));
    QVERIFY(!outside.isOpen());

#ifdef Q_OS_WIN
    QSKIP("QFile::link makes a .lnk shortcut on Windows, not a symbolic link");
#else
    const QString link = dir.filePath("link.txt");
    QVERIFY(QFile::link(plain, link));
    QFile viaLink;
    QVERIFY(!openRegularFile(link, viaLink));
    QVERIFY(!viaLink.isOpen());
    // A FIFO is refused at once instead of blocking open() until a writer comes.
    const QString fifo = dir.filePath("fifo");
    QCOMPARE(::mkfifo(QFile::encodeName(fifo).constData(), 0600), 0);
    QFile viaFifo;
    QVERIFY(!openRegularFile(fifo, viaFifo));
    // The watched folder replaced by a link to another one: the entry opens
    // through it, but the file is not in the folder the watch started on.
    const QString elsewhere = other.filePath("b.txt");
    {
        QFile w(elsewhere);
        QVERIFY(w.open(QIODevice::WriteOnly));
    }
    const QString swapped = dir.filePath("swapped");
    QVERIFY(QFile::link(other.path(), swapped));
    QFile viaSwapped;
    QVERIFY(!openRegularFile(swapped + "/b.txt", viaSwapped, canon));
    QFile viaSwappedUnchecked;
    QVERIFY(openRegularFile(swapped + "/b.txt", viaSwappedUnchecked));
#endif
}

// curl's private copy is written off the GUI thread: the call returns before
// it is done, the copy is gone once curl is, and a job canceled while it is
// being written never starts curl. Port 1 refuses, so nothing leaves the
// machine (and a machine without curl fails the same way).
void UploadUrlTest::curlCopyOffThread()
{
    QTemporaryDir home;
    QVERIFY(home.isValid());
    qputenv("XDG_CONFIG_HOME", home.filePath("config").toUtf8());
    qputenv("XDG_CACHE_HOME", home.filePath("cache").toUtf8());
    Settings settings;
    UploadManager uploads(&settings);
    uploads.saveDestination({{"name", "ftp"}, {"type", "curl"}, {"requestUrl", "ftp://127.0.0.1:1/%file%"}});
    const QString path = home.filePath("big.bin");
    {
        QFile w(path);
        QVERIFY(w.open(QIODevice::WriteOnly));
        w.write(QByteArray(3 << 20, 'x')); // several 1 MiB chunks
    }
    int calls = 0;
    QString err;
    const auto cb = [&](const QString &, const QString &, const QString &e) { ++calls; err = e; };
    const quint64 job = uploads.uploadFileTo({"ftp"}, path, cb);
    QCOMPARE(calls, 0);
    QVERIFY(uploads.pending(job));
    QTRY_COMPARE_WITH_TIMEOUT(calls, 1, 30000);
    QVERIFY(!err.isEmpty());
    QVERIFY(!uploads.pending(job));
    QVERIFY(!uploads.busy());
    const QDir cache(QStandardPaths::writableLocation(QStandardPaths::CacheLocation));
    QTRY_VERIFY(cache.entryList({"upload-*"}, QDir::Files).isEmpty());

    const quint64 canceled = uploads.uploadFileTo({"ftp", "ftp"}, path, cb);
    uploads.cancel(canceled);
    QTRY_COMPARE_WITH_TIMEOUT(calls, 2, 30000);
    QCOMPARE(err, QString("Upload canceled"));
    QVERIFY(!uploads.pending(canceled));
    QVERIFY(!uploads.busy());
    QTRY_VERIFY(cache.entryList({"upload-*"}, QDir::Files).isEmpty());
}

QTEST_MAIN(UploadUrlTest)
#include "UploadUrlTest.moc"
