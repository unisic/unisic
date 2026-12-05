#pragma once
#include <QObject>
#include <QSet>
#include <QString>
#include <functional>

class QNetworkAccessManager;

// A game's picture from SteamGridDB (steamgriddb.com), with the user's own
// API key: only for a game Steam, Heroic and Lutris have no picture of, and
// only when the user entered a key (Settings > Clips). PRIVACY.md lists it.
// Pictures are kept in <app data>/game-art, so each game is asked for once.
class GameArt : public QObject
{
    Q_OBJECT
public:
    explicit GameArt(QObject *parent = nullptr);

    // done(path, error): the saved picture, or "" and why ("" error when
    // SteamGridDB simply has none). A game it had none for is not asked for
    // again this session; a failed request (bad key, offline) is.
    void fetch(const QString &apiKey, const QString &name,
               std::function<void(const QString &path, const QString &error)> done);

private:
    void get(const QString &apiKey, const QString &url, std::function<void(const QByteArray &body, const QString &error)> done);
    QNetworkAccessManager *m_nam = nullptr;
    QSet<QString> m_none; // shortcut: names with no picture, one per game played this session
};
