#pragma once
#include <QObject>
#include <QSet>
#include <QString>
#include <functional>

class QNetworkAccessManager;

// A game's picture from the network, kept in <app data>/game-art so each game
// is asked for once (PRIVACY.md lists both):
//   - SteamGridDB, with the user's own API key (Settings > Clips);
//   - Wikipedia, the picture of the game's article, when the user turned it on.
// done(path, error): the saved picture, or "" and why ("" error when the
// service simply has none). A game a service had none for is not asked for
// again this session; a failed request (bad key, offline) is.
class GameArt : public QObject
{
    Q_OBJECT
public:
    using Done = std::function<void(const QString &path, const QString &error)>;
    explicit GameArt(QObject *parent = nullptr);

    void fetch(const QString &apiKey, const QString &name, Done done);
    void fetchWikipedia(const QString &name, Done done);

    static QString dir();
    // The file a source keeps a game's picture in, "" when there is none yet.
    // suffix: "" SteamGridDB, "-wiki" Wikipedia, "-icon" the game's icon.
    static QString cached(const QString &name, const QString &suffix);

private:
    void get(const QString &url, const QString &apiKey, std::function<void(const QByteArray &body, const QString &error)> done);
    void save(const QString &url, const QString &file, const QString &noneKey, Done done);
    void wikiSearch(const QString &name, Done done);
    QNetworkAccessManager *m_nam = nullptr;
    QSet<QString> m_none; // shortcut: "<source>:<name>" with no picture, one per game played this session
};
