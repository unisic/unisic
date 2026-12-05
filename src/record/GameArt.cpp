#include "GameArt.h"
#include "GameMatch.h"

#include <QDir>
#include <QFile>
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

namespace {
const QString kApi = QStringLiteral("https://www.steamgriddb.com/api/v2");
// The card is wide (460x215), so wide grids first, then the hero banner.
const QString kFilters = QStringLiteral("types=static&nsfw=false&humor=false&epilepsy=false");
constexpr qint64 kMaxPicture = 8 << 20;

QString artDir()
{
    return QStandardPaths::writableLocation(QStandardPaths::AppLocalDataLocation) + QStringLiteral("/game-art");
}

QString firstUrl(const QByteArray &body)
{
    const QJsonArray data = QJsonDocument::fromJson(body).object().value(QLatin1String("data")).toArray();
    return data.isEmpty() ? QString() : data.first().toObject().value(QLatin1String("url")).toString();
}
}

GameArt::GameArt(QObject *parent)
    : QObject(parent)
{
}

void GameArt::get(const QString &apiKey, const QString &url,
                  std::function<void(const QByteArray &, const QString &)> done)
{
    if (!m_nam)
        m_nam = new QNetworkAccessManager(this);
    QNetworkRequest req{QUrl(url)};
    req.setTransferTimeout(15000);
    // The key goes to the API only, never to the picture's CDN host.
    if (url.startsWith(kApi))
        req.setRawHeader("Authorization", "Bearer " + apiKey.trimmed().toUtf8());
    QNetworkReply *reply = m_nam->get(req);
    connect(reply, &QNetworkReply::downloadProgress, reply, [reply](qint64 received, qint64) {
        if (received > kMaxPicture)
            reply->abort();
    });
    connect(reply, &QNetworkReply::finished, this, [reply, done] {
        reply->deleteLater();
        const int status = reply->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
        if (reply->error() != QNetworkReply::NoError && status != 404)
            done({}, status == 401 || status == 403 ? tr("SteamGridDB refused the API key")
                                                     : reply->errorString());
        else
            done(status == 404 ? QByteArray() : reply->readAll(), {});
    });
}

void GameArt::fetch(const QString &apiKey, const QString &name,
                    std::function<void(const QString &, const QString &)> done)
{
    const QString key = GameMatch::nameKey(name);
    if (key.isEmpty() || apiKey.trimmed().isEmpty() || m_none.contains(key)) {
        done({}, {});
        return;
    }
    for (const QString &ext : {QStringLiteral(".jpg"), QStringLiteral(".png"), QStringLiteral(".webp")}) {
        const QString cached = artDir() + QLatin1Char('/') + key + ext;
        if (QFileInfo(cached).size() > 0) {
            done(cached, {});
            return;
        }
    }
    const auto none = [this, key, done] {
        m_none.insert(key);
        done({}, {});
    };
    const auto save = [this, apiKey, key, done, none](const QString &pictureUrl) {
        if (!pictureUrl.startsWith(QLatin1String("https://")))
            return none();
        get(apiKey, pictureUrl, [key, done, none](const QByteArray &bytes, const QString &error) {
            if (!error.isEmpty())
                return done({}, error);
            const QImage image = QImage::fromData(bytes);
            if (image.isNull())
                return none();
            const QString ext = bytes.startsWith("\x89PNG") ? QStringLiteral(".png")
                                : bytes.startsWith("RIFF")  ? QStringLiteral(".webp")
                                                            : QStringLiteral(".jpg");
            QDir().mkpath(artDir());
            QSaveFile file(artDir() + QLatin1Char('/') + key + ext);
            if (!file.open(QIODevice::WriteOnly) || file.write(bytes) != bytes.size() || !file.commit())
                return done({}, file.errorString());
            done(file.fileName(), {});
        });
    };
    get(apiKey, kApi + QStringLiteral("/search/autocomplete/") + QString::fromUtf8(QUrl::toPercentEncoding(name)),
        [this, apiKey, done, none, save](const QByteArray &body, const QString &error) {
        if (!error.isEmpty())
            return done({}, error);
        const QJsonArray games = QJsonDocument::fromJson(body).object().value(QLatin1String("data")).toArray();
        if (games.isEmpty())
            return none();
        const QString id = QString::number(games.first().toObject().value(QLatin1String("id")).toInteger());
        get(apiKey, kApi + QStringLiteral("/grids/game/%1?dimensions=920x430,460x215&").arg(id) + kFilters,
            [this, apiKey, id, done, none, save](const QByteArray &grids, const QString &error) {
            if (!error.isEmpty())
                return done({}, error);
            if (const QString url = firstUrl(grids); !url.isEmpty())
                return save(url);
            get(apiKey, kApi + QStringLiteral("/heroes/game/%1?").arg(id) + kFilters,
                [done, none, save](const QByteArray &heroes, const QString &error) {
                if (!error.isEmpty())
                    return done({}, error);
                const QString url = firstUrl(heroes);
                url.isEmpty() ? none() : save(url);
            });
        });
    });
}
