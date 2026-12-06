#include "GameArt.h"
#include "GameMatch.h"

#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QImage>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QSaveFile>
#include <QStandardPaths>
#include <QUrl>
#include <QUrlQuery>

namespace {
const QString kGridApi = QStringLiteral("https://www.steamgriddb.com/api/v2");
const QString kWikiApi = QStringLiteral("https://en.wikipedia.org/w/api.php");
// The card is wide (460x215), so wide grids first, then the hero banner.
const QString kFilters = QStringLiteral("types=static&nsfw=false&humor=false&epilepsy=false");
constexpr qint64 kMaxPicture = 8 << 20;

QString firstUrl(const QByteArray &body)
{
    const QJsonArray data = QJsonDocument::fromJson(body).object().value(QLatin1String("data")).toArray();
    return data.isEmpty() ? QString() : data.first().toObject().value(QLatin1String("url")).toString();
}

// The pageimages query both Wikipedia lookups share: the article's lead
// picture at card size, whatever its license (game covers are non-free).
QUrlQuery wikiQuery()
{
    QUrlQuery q;
    q.addQueryItem(QStringLiteral("action"), QStringLiteral("query"));
    q.addQueryItem(QStringLiteral("format"), QStringLiteral("json"));
    q.addQueryItem(QStringLiteral("formatversion"), QStringLiteral("2"));
    q.addQueryItem(QStringLiteral("prop"), QStringLiteral("pageimages|pageprops"));
    q.addQueryItem(QStringLiteral("ppprop"), QStringLiteral("disambiguation"));
    q.addQueryItem(QStringLiteral("piprop"), QStringLiteral("thumbnail"));
    q.addQueryItem(QStringLiteral("pithumbsize"), QStringLiteral("920"));
    q.addQueryItem(QStringLiteral("pilicense"), QStringLiteral("any"));
    return q;
}

struct WikiPage
{
    QString title;
    QString picture;
};

WikiPage wikiPage(const QByteArray &body)
{
    const QJsonArray pages = QJsonDocument::fromJson(body).object().value(QLatin1String("query")).toObject()
                                 .value(QLatin1String("pages")).toArray();
    if (pages.isEmpty())
        return {};
    const QJsonObject page = pages.first().toObject();
    if (page.contains(QLatin1String("missing")) || page.contains(QLatin1String("pageprops")))
        return {}; // pageprops is only asked for "disambiguation"
    return {page.value(QLatin1String("title")).toString(),
            page.value(QLatin1String("thumbnail")).toObject().value(QLatin1String("source")).toString()};
}
}

GameArt::GameArt(QObject *parent)
    : QObject(parent)
{
}

QString GameArt::dir()
{
    return QStandardPaths::writableLocation(QStandardPaths::AppLocalDataLocation) + QStringLiteral("/game-art");
}

QString GameArt::cached(const QString &name, const QString &suffix)
{
    const QString key = GameMatch::nameKey(name);
    if (key.isEmpty())
        return {};
    for (const char *ext : {".jpg", ".png", ".webp"}) {
        const QString path = dir() + QLatin1Char('/') + key + suffix + QLatin1String(ext);
        if (QFileInfo(path).size() > 0)
            return path;
    }
    return {};
}

void GameArt::get(const QString &url, const QString &apiKey,
                  std::function<void(const QByteArray &, const QString &)> done)
{
    if (!m_nam)
        m_nam = new QNetworkAccessManager(this);
    QNetworkRequest req{QUrl(url)};
    req.setTransferTimeout(15000);
    // Wikimedia asks every client to name itself and a way to reach it.
    req.setHeader(QNetworkRequest::UserAgentHeader,
                  QStringLiteral("Unisic/" UNISIC_VERSION " (https://unisic.app; screenshot tool)"));
    // The key goes to the API only, never to a picture's host.
    if (!apiKey.isEmpty() && url.startsWith(kGridApi))
        req.setRawHeader("Authorization", "Bearer " + apiKey.trimmed().toUtf8());
    QNetworkReply *reply = m_nam->get(req);
    connect(reply, &QNetworkReply::downloadProgress, reply, [reply](qint64 received, qint64) {
        if (received > kMaxPicture)
            reply->abort();
    });
    connect(reply, &QNetworkReply::finished, this, [reply, done, grid = url.startsWith(kGridApi)] {
        reply->deleteLater();
        const int status = reply->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
        if (reply->error() != QNetworkReply::NoError && status != 404)
            done({}, grid && (status == 401 || status == 403) ? tr("SteamGridDB refused the API key")
                                                              : reply->errorString());
        else
            done(status == 404 ? QByteArray() : reply->readAll(), {});
    });
}

void GameArt::save(const QString &url, const QString &file, const QString &noneKey, Done done)
{
    if (!url.startsWith(QLatin1String("https://"))) {
        m_none.insert(noneKey);
        done({}, {});
        return;
    }
    get(url, {}, [this, file, noneKey, done](const QByteArray &bytes, const QString &error) {
        if (!error.isEmpty())
            return done({}, error);
        if (QImage::fromData(bytes).isNull()) {
            m_none.insert(noneKey);
            return done({}, {});
        }
        const QString ext = bytes.startsWith("\x89PNG") ? QStringLiteral(".png")
                            : bytes.startsWith("RIFF")  ? QStringLiteral(".webp")
                                                        : QStringLiteral(".jpg");
        QDir().mkpath(dir());
        QSaveFile out(file + ext);
        if (!out.open(QIODevice::WriteOnly) || out.write(bytes) != bytes.size() || !out.commit())
            return done({}, out.errorString());
        done(out.fileName(), {});
    });
}

void GameArt::fetch(const QString &apiKey, const QString &name, Done done)
{
    const QString key = GameMatch::nameKey(name);
    const QString noneKey = QStringLiteral("grid:") + key;
    if (key.isEmpty() || apiKey.trimmed().isEmpty() || m_none.contains(noneKey))
        return done({}, {});
    if (const QString hit = cached(name, {}); !hit.isEmpty())
        return done(hit, {});
    const QString file = dir() + QLatin1Char('/') + key;
    const auto none = [this, noneKey, done] {
        m_none.insert(noneKey);
        done({}, {});
    };
    get(kGridApi + QStringLiteral("/search/autocomplete/") + QString::fromUtf8(QUrl::toPercentEncoding(name)), apiKey,
        [this, apiKey, file, noneKey, done, none](const QByteArray &body, const QString &error) {
        if (!error.isEmpty())
            return done({}, error);
        const QJsonArray games = QJsonDocument::fromJson(body).object().value(QLatin1String("data")).toArray();
        if (games.isEmpty())
            return none();
        const QString id = QString::number(games.first().toObject().value(QLatin1String("id")).toInteger());
        get(kGridApi + QStringLiteral("/grids/game/%1?dimensions=920x430,460x215&").arg(id) + kFilters, apiKey,
            [this, apiKey, id, file, noneKey, done, none](const QByteArray &grids, const QString &error) {
            if (!error.isEmpty())
                return done({}, error);
            if (const QString url = firstUrl(grids); !url.isEmpty())
                return save(url, file, noneKey, done);
            get(kGridApi + QStringLiteral("/heroes/game/%1?").arg(id) + kFilters, apiKey,
                [this, file, noneKey, done, none](const QByteArray &heroes, const QString &error) {
                if (!error.isEmpty())
                    return done({}, error);
                const QString url = firstUrl(heroes);
                url.isEmpty() ? none() : save(url, file, noneKey, done);
            });
        });
    });
}

// The article named exactly like the game first ("Hades II"); a missing or
// ambiguous one ("Celeste", "Doom") then goes to a search for "<name> video
// game", whose top hit counts only when its title, less any "(...)", is the
// game's name: a near miss ("Hades" for "Hades II") shows a wrong picture.
void GameArt::fetchWikipedia(const QString &name, Done done)
{
    const QString key = GameMatch::nameKey(name);
    if (key.isEmpty() || m_none.contains(QStringLiteral("wiki:") + key))
        return done({}, {});
    if (const QString hit = cached(name, QStringLiteral("-wiki")); !hit.isEmpty())
        return done(hit, {});
    QUrlQuery q = wikiQuery();
    q.addQueryItem(QStringLiteral("titles"), name);
    q.addQueryItem(QStringLiteral("redirects"), QStringLiteral("1"));
    get(kWikiApi + QLatin1Char('?') + q.toString(QUrl::FullyEncoded), {},
        [this, name, key, done](const QByteArray &body, const QString &error) {
        if (!error.isEmpty())
            return done({}, error);
        const WikiPage page = wikiPage(body);
        if (!page.picture.isEmpty())
            return save(page.picture, dir() + QLatin1Char('/') + key + QStringLiteral("-wiki"),
                        QStringLiteral("wiki:") + key, done);
        wikiSearch(name, done);
    });
}

void GameArt::wikiSearch(const QString &name, Done done)
{
    const QString key = GameMatch::nameKey(name);
    QUrlQuery q = wikiQuery();
    q.addQueryItem(QStringLiteral("generator"), QStringLiteral("search"));
    q.addQueryItem(QStringLiteral("gsrsearch"), name + QStringLiteral(" video game"));
    q.addQueryItem(QStringLiteral("gsrlimit"), QStringLiteral("1"));
    q.addQueryItem(QStringLiteral("gsrnamespace"), QStringLiteral("0"));
    get(kWikiApi + QLatin1Char('?') + q.toString(QUrl::FullyEncoded), {},
        [this, key, done](const QByteArray &body, const QString &error) {
        if (!error.isEmpty())
            return done({}, error);
        const WikiPage page = wikiPage(body);
        QString title = page.title;
        title.remove(QRegularExpression(QStringLiteral("\\s*\\(.*\\)$")));
        if (page.picture.isEmpty() || GameMatch::nameKey(title) != key) {
            m_none.insert(QStringLiteral("wiki:") + key);
            return done({}, {});
        }
        save(page.picture, dir() + QLatin1Char('/') + key + QStringLiteral("-wiki"), QStringLiteral("wiki:") + key, done);
    });
}
