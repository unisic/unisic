#pragma once
#include <QHash>
#include <QObject>
#include <QVariantList>
#include <QJsonObject>
#include <QJsonArray>
#include <functional>
#include <memory>
#include <qqmlregistration.h>
#include <QUrl>

class QFile;
class QTemporaryFile;
class QNetworkAccessManager;
class Settings;
class HistoryStore;

// Modular upload destinations. Each destination is a JSON object
// (~/.config/unisic/destinations.json), analogous to .sxcu:
// {
//   "name": "my-server", "type": "http",
//   "requestUrl": "https://x.example/upload", "method": "POST",
//   "fileFormName": "file",
//   "headers": {"Authorization": "Bearer ..."},
//   "arguments": {"key": "value"},
//   "responseType": "json" | "text",
//   "urlPath": "$json:files[0].url$" | "$text$" | "$regex:...$",
//   "deletionUrlPath": "$json:deletion_url$"
// }
// "urlPath"/"deletionUrlPath" may also embed tokens inline, e.g.
//   "https://imgur.com/delete/$json:data.deletehash$"
// Optional "urlReplace"/"urlReplaceWith" post-process the extracted URL with a
// plain string replace (e.g. tmpfiles.org viewer URL -> direct /dl/ URL).
// type "curl" handles ftp://, ftps://, sftp:// via the curl CLI:
// { "name":"my-sftp", "type":"curl", "requestUrl":"sftp://host/dir/",
//   "user":"name:pass", "publicUrlBase":"https://host/dir/" }
// Optional "insecure": true skips sftp host-key verification (curl builds
// whose sftp backend cannot read known_hosts). Off by default.
// A curl destination understands three more things, all optional:
//   - "%file%" anywhere in "requestUrl" is replaced by the percent-encoded file
//     name (https://host/upload/%file%?to=inbox). Without the token the name is
//     appended to the URL, which is what every FTP/SFTP destination wants.
//   - "headers" works exactly as it does for http (Bearer tokens and the like);
//     they are handed to curl through its stdin config, never through argv.
//   - "urlPath"/"deletionUrlPath" resolve against curl's stdout, so a host that
//     answers with the link (or with an id to build it from) can be used:
//     "urlPath": "https://host/$json:data.id$". Without it the link is still
//     "publicUrlBase" + file name.
//
// "body" selects the request encoding:
//   absent / "multipart" -> multipart/form-data with the file part (default),
//   "json" -> the raw string in "data" is POSTed as the body; tokens
//     $base64$ (file bytes, base64), $filename$, $mime$ are substituted first,
//     and Content-Type defaults to application/json unless a header overrides.
class UploadManager : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("Provided by AppContext")

    Q_PROPERTY(QVariantList destinations READ destinationsVariant NOTIFY destinationsChanged)
    // True while at least one CAPTURE upload is in flight; the server editor's
    // test upload deliberately does not count (see Purpose).
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    // Bytes sent over bytes to send across the capture uploads in flight,
    // 0..1; -1 when none is in flight or no size is known yet.
    Q_PROPERTY(qreal progress READ progress NOTIFY progressChanged)

public:
    using Callback = std::function<void(const QString &url, const QString &deleteUrl, const QString &error)>;
    // Same three values testFinished() carries, delivered to one caller only.
    using TestCallback = std::function<void(bool ok, const QString &url, const QString &error)>;

    explicit UploadManager(Settings *settings, QObject *parent = nullptr);

    // The failure chain: `primary` (a per-hotkey destination; empty = none) or
    // else the active server, the top of the Servers list. With
    // Settings::uploadFailureChain on, every other server down the list
    // follows, each tried only after the one before it failed. The callback
    // fires once - with the first link, or with every server's error when all
    // of them failed. Returns the upload's job id for progress(job), 0 when it
    // was refused before any transfer started (the callback already ran).
    // `insideDir` (a canonical folder, empty = any): the file opened must really
    // be an entry of that folder (openRegularFile), else the upload is refused.
    quint64 uploadFile(const QString &filePath, Callback cb, const QString &primary = {},
                       const QString &insideDir = {});
    quint64 uploadData(const QByteArray &data, const QString &fileName, const QString &mime,
                    Callback cb, const QString &primary = {});
    // Exactly `servers`, in this order, with no settings consulted: a server
    // picked by hand ({name}) must never be swapped for another, and the
    // checks chain scratch servers without reaching a real host. A name that
    // is not (or no longer) stored fails its turn.
    quint64 uploadDataTo(const QStringList &servers, const QByteArray &data,
                         const QString &fileName, const QString &mime, Callback cb);
    quint64 uploadFileTo(const QStringList &servers, const QString &filePath, Callback cb,
                         const QString &insideDir = {});
    // A job still running (pending), and stopping one: a canceled job starts
    // no further server and no curl transfer whose private copy is still being
    // staged, and ends with an error. A transfer already under way finishes.
    bool pending(quint64 job) const { return m_chains.contains(job); }
    void cancel(quint64 job);

    // Shortens a link through `service`: "tinyurl" for TinyURL, anything else
    // is.gd. Opt-in only: the service, a third party, sees every address it
    // shortens. `done` gets the short link, or an empty one and the reason.
    void shortenUrl(const QString &service, const QString &url,
                    std::function<void(const QString &shortUrl, const QString &error)> done);
    // Pure: the service's plain-text answer. The short link on a 200 that is
    // one https address on the service's own host; otherwise empty, with
    // `error` set to is.gd's "Error: " text (left empty when the body says
    // nothing usable, as TinyURL's bare "Error" does).
    static QString parseShortenReply(const QString &service, int httpStatus, const QByteArray &body,
                                     QString *error);
    // The name the user knows the service by.
    static QString shortenerName(const QString &service);

    // Pure: the names a chained upload tries, in order. `order` is the list
    // as shown (top = active), `ready` the servers that need no setup: an
    // Imgur without a Client-ID is a certain refusal, not a fallback. The
    // first server goes in even when not ready, so its own error surfaces.
    static QStringList uploadChain(const QString &primary, const QStringList &order,
                                   const QStringList &ready, bool chain);
    // uploadChain() over the stored list and settings: what uploadData() tries.
    QStringList uploadChainFor(const QString &primary) const;
    // Non-empty only while a chained upload's callback runs after a later
    // server took over: the names that failed first (comma-separated), and
    // the one that took the upload.
    QString fallbackFrom() const { return m_fallbackFrom; }
    QString fallbackTo() const { return m_fallbackTo; }
    QString fallbackReason() const { return m_fallbackReason; } // "name: error" of the first server

    QVariantList destinationsVariant() const;
    QStringList destinationNames() const;
    bool busy() const { return m_busy; }

    // `replacing` = the name the server had before an edit renamed it: the
    // entry keeps its place in the list (its place is its rank).
    Q_INVOKABLE void saveDestination(const QVariantMap &dest, const QString &replacing = {});
    // Drag-and-drop on the Servers page. The top server is the active one.
    Q_INVOKABLE void moveDestination(int from, int to);
    Q_INVOKABLE void removeDestination(const QString &name);
    Q_INVOKABLE QVariantMap destination(const QString &name) const;

    // Try a destination that has NOT been saved yet: the server editor hands in
    // the current (unsaved) form state, this uploads a tiny generated PNG
    // through the very same http/curl path a real capture takes and answers
    // with testFinished(). Nothing is persisted: no destinations.json write, no
    // history entry, no clipboard touch. It takes the whole object and not a
    // name (the way uploadDataTo() does) because an unsaved config has no name
    // in the store yet: looking one up would test whatever server is saved
    // under it, or none at all.
    Q_INVOKABLE void testDestination(const QVariantMap &dest);
    // The same test, answered on a PRIVATE channel. testFinished() is one
    // global signal that the server editor's sheet listens to permanently
    // (guarded only by "my sheet is open and testing"), so a second tester
    // emitting it would let the two steal each other's answer: whichever
    // finishes first repaints the sheet, and the other reads a verdict it never
    // asked for. Everything that is not that sheet - the developer check, the
    // F8 smoke run - therefore takes this overload.
    void testDestination(const QVariantMap &dest, TestCallback cb);

    // Imgur talks to a per-user Client-ID that the app deliberately does not
    // ship (see the note in the .cpp). The destination list marks an Imgur
    // destination without one as needing setup, and its editor swaps the raw
    // headers JSON for a plain Client-ID field.
    Q_INVOKABLE bool isImgurDestination(const QVariantMap &dest) const
    { return isImgur(QJsonObject::fromVariantMap(dest)); }
    Q_INVOKABLE QString imgurClientIdOf(const QVariantMap &dest) const
    { return imgurClientId(QJsonObject::fromVariantMap(dest)); }

    // vgy.me support: requires a user key as anonymous uploads are not allowed
    Q_INVOKABLE bool isVgyMeDestination(const QVariantMap &dest) const
    { return isVgyMe(QJsonObject::fromVariantMap(dest)); }
    Q_INVOKABLE QString vgyMeUserKeyOf(const QVariantMap &dest) const
    { return vgyMeUserKey(QJsonObject::fromVariantMap(dest)); }

#if 0 // GitHub Pages: parked, see docs/dev/architecture.md
    // GitHub Pages: the file is committed to a repository through the GitHub
    // Contents API and the link is where Pages serves it (the github.io
    // address, or the custom domain in front of it). Stored as a plain http
    // destination, so an exported destinations.json shows exactly what is
    // sent; the editor swaps the raw fields for repository, branch, folder,
    // token and public URL. The token is a fine-grained personal access token
    // with "Contents: Read and write" on that one repository (or a classic one
    // with the repo scope), kept in clear text like every credential here.
    struct GitHubSetup { QString repo, branch, folder, token, publicUrl; };
    static bool isGitHub(const QJsonObject &dest);
    // The five pieces out of a stored destination. The shipped placeholder
    // repository reads as empty (so the preset shows as needing setup), and a
    // public URL equal to the github.io default reads as empty too.
    static GitHubSetup gitHubSetup(const QJsonObject &dest);
    // The http keys (no name) for a setup. `repo` may be pasted as a github.com
    // address; an empty branch means main, an empty publicUrl the github.io
    // address, an empty repo the placeholder.
    static QJsonObject gitHubDestination(const GitHubSetup &s);
    // Where Pages serves `folder` of `repo` without a custom domain: the user
    // site (owner/owner.github.io) at the root, any other repository under
    // its name. Empty for anything that is not owner/name.
    static QString gitHubPagesUrl(const QString &repo, const QString &folder);
    // Repository and token both set: without them the API answers 404 with no
    // hint of which one is missing, so the upload is refused before it.
    static bool gitHubReady(const QJsonObject &dest);
    Q_INVOKABLE bool isGitHubDestination(const QVariantMap &dest) const
    { return isGitHub(QJsonObject::fromVariantMap(dest)); }
    Q_INVOKABLE bool gitHubReadyOf(const QVariantMap &dest) const
    { return gitHubReady(QJsonObject::fromVariantMap(dest)); }
    Q_INVOKABLE QVariantMap gitHubSetupOf(const QVariantMap &dest) const;
    Q_INVOKABLE QVariantMap gitHubDestinationFor(const QString &repo, const QString &branch,
                                                 const QString &folder, const QString &token,
                                                 const QString &publicUrl) const;
    Q_INVOKABLE QString gitHubPagesUrlFor(const QString &repo, const QString &folder) const
    { return gitHubPagesUrl(repo, folder); }
#endif

    // What a given form field substitutes, for the editor to offer as chips and
    // to draw as pills inside the field. Answered HERE and not spelled out in
    // QML because this class is the only thing that actually performs the
    // substitutions: a chip offering a token the sender ignores is worse than
    // no chip at all, since it looks like it worked. `field` is the destination
    // key ("requestUrl", "data", "urlPath"), `type` its "http"/"curl" kind -
    // both request URLs take %file%, but only curl's appends the name without it.
    //
    // Returns { "pattern": <regex matching every valid token in this field>,
    //           "vars": [ { "token", "label", "description", "caretBack" } ] }.
    // caretBack is how many characters back from the end of an inserted token
    // the caret belongs, so $json:$ leaves it between the colon and the '$'
    // where the path is typed. An empty "vars" means the field takes none.
    Q_INVOKABLE QVariantMap templateHelp(const QString &field, const QString &type) const;

    // Import a ShareX Custom Uploader (.sxcu) file. Accepts a plain path or a
    // file:// URL. Returns the imported destination's name on success, or an
    // empty string on failure (with errorOut set). Maps the common case:
    // any RequestMethod + Body MultipartFormData/JSON + JSON/text response.
    Q_INVOKABLE QString importSxcu(const QString &pathOrUrl);
    // Last import error message for the QML layer to surface.
    Q_INVOKABLE QString lastImportError() const { return m_lastImportError; }

    // Settings export/import support.
    QJsonArray destinationsJson() const { return m_destinations; }
    void replaceAllDestinations(const QJsonArray &arr);

    // Pure, server-free helpers - public so the F8 smoke run can check the two
    // pieces of destination handling that used to need a real upload to see:
    // where curl PUTs the file, and what a response is turned into.
    static QString requestUrlWithFileName(const QString &requestUrl, const QString &fileName);
    static QString curlTargetUrl(const QString &requestUrl, const QString &fileName);
    static QString extractUrl(const QJsonObject &dest, const QString &key, const QByteArray &response);
    static QString extractToken(const QString &token, const QByteArray &response);
    static QString serverErrorMessage(const QByteArray &response);
    static bool isVgyMe(const QJsonObject &dest);
    static QString vgyMeUserKey(const QJsonObject &dest);

signals:
    void destinationsChanged();
    void busyChanged();
    void progressChanged();
    // Result of testDestination(). `ok` false carries `error`; `ok` true with an
    // empty `url` is the legitimate curl case (no publicUrlBase configured).
    void testFinished(bool ok, const QString &url, const QString &error);
    // A failure the user must hear about (servers file damaged or not saved);
    // AppContext shows it as an important toast.
    void problem(const QString &message);

private:
    // What a request is FOR. A capture upload and the server editor's test
    // upload take the very same code path and differ in exactly two ways:
    //   - how long a server that goes quiet is given (a capture may be a
    //     hundreds-of-MB recording on a slow link; a test is a few hundred
    //     bytes with someone watching a "Testing…" sheet, so it fails fast -
    //     the timeouts and their reasoning live at the top of the .cpp);
    //   - whether it raises busy(), which is the UI's "a capture is being
    //     uploaded" lamp. A test must not grey out an open editor's Upload
    //     button, so it stays out of the count.
    // Both travel as this argument rather than as a flag on the request, so
    // every entry point has to say which kind of upload it is starting.
    enum class Purpose { Capture, Test };

    void loadDestinations();
    void persistDestinations();
    void reportProblem(const QString &message);
    void ensureBuiltins();
    QString configPath() const;
    // Exactly one of `data` (in-memory capture bytes) or `src` (a file on
    // disk — recordings can be hundreds of MB) is used. `src` is the handle
    // uploadFileTo() opened and checked; every server of a chain reads it from
    // the start and never reopens the path. HTTP STREAMS it (multipart body
    // device); curl gets a private copy, since it takes a path. That copy is
    // written off the GUI thread; curlUpload() then calls itself with it as
    // `staged` and starts curl.
    void httpUpload(const QJsonObject &dest, const QByteArray &data, const std::shared_ptr<QFile> &src,
                    const QString &fileName, const QString &mime, Purpose purpose, Callback cb);
    void curlUpload(const QJsonObject &dest, const QByteArray &data, const std::shared_ptr<QFile> &src,
                    const QString &fileName, const QString &mime, Purpose purpose, Callback cb,
                    const std::shared_ptr<QTemporaryFile> &staged = {});
    quint64 startUpload(const QStringList &servers, const QByteArray &data, const std::shared_ptr<QFile> &src,
                        const QString &fileName, const QString &mime, Callback cb);
    struct Chain;
    void runChain(const std::shared_ptr<Chain> &c);
    // Every chain from startUpload() until it ends: bounded by the uploads in flight.
    QHash<quint64, std::shared_ptr<Chain>> m_chains;
    bool moveActiveToTop();
    QJsonObject findDestination(const QString &name) const; // exact; {} when missing
    // Same as startUpload() but with the destination object already resolved, so
    // a caller can upload to a config that is not (or not yet) in the store.
    // Every caller states its Purpose: the public upload entry points are
    // real captures, testDestination() is the one test.
    void startUploadTo(const QJsonObject &dest, const QByteArray &data, const std::shared_ptr<QFile> &src,
                       const QString &fileName, const QString &mime, Purpose purpose, Callback cb);
    static bool isImgur(const QJsonObject &dest);
    static QString imgurClientId(const QJsonObject &dest);
    void setBusy(bool b);

    Settings *m_settings;
    QNetworkAccessManager *m_nam;
    QJsonArray m_destinations;
    bool m_busy = false;
    QString m_lastImportError;
    int m_active = 0; // in-flight CAPTURE uploads; busy = m_active > 0
    // Sent/total per capture transfer (QNetworkReply or curl QProcess), keyed
    // by the object and dropped when it is destroyed: bounded by m_active.
    // `job` is the chain that started it, so a capture card shows only its own.
    struct Transfer { quint64 job = 0; qint64 sent = 0, total = 0; };
    QHash<const QObject *, Transfer> m_transfers;
    quint64 m_nextJob = 1;
    // The chain whose server runChain() is starting right now: every transfer
    // is created synchronously inside that call, so trackTransfer() tags it.
    quint64 m_currentJob = 0;
    void trackTransfer(QObject *transfer);
    void setTransferProgress(const QObject *transfer, qint64 sent, qint64 total);
public:
    // 0..1 over every capture transfer (job 0) or over one job's; -1 = unknown.
    qreal progress(quint64 job = 0) const;
private:
    QString m_fallbackFrom, m_fallbackTo, m_fallbackReason;
    // Correlates a testFinished() emission with the QML test that asked for it
    // (see the QML overload in the .cpp): only the newest one may speak.
    quint64 m_qmlTestGen = 0;
};
