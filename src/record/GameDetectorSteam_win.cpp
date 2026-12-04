#include "GameDetector.h"
#include "GameMatch.h"

#include <QFile>
#include <QHash>
#include <QSet>
#include <QSettings>

#include <iterator>

#include <windows.h>
#include <tlhelp32.h>

namespace {
QByteArray readSmall(const QString &path)
{
    QFile f(path);
    return f.open(QIODevice::ReadOnly) ? f.read(64 * 1024) : QByteArray();
}

// steamapps/common/<installdir> of an AppId, in whichever library holds its
// appmanifest; "" when none does. Cached: asked every 5 s while it runs.
QString installDir(const QString &steamPath, int appId)
{
    static QHash<int, QString> cache; // shortcut: grows by one entry per game played this session
    if (const auto it = cache.constFind(appId); it != cache.cend())
        return *it;
    QStringList roots{steamPath};
    roots << GameMatch::libraryPaths(readSmall(steamPath + QStringLiteral("/steamapps/libraryfolders.vdf")));
    QString dir;
    for (const QString &root : std::as_const(roots)) {
        const QString sub = GameMatch::manifestInstallDir(
            readSmall(root + QStringLiteral("/steamapps/appmanifest_%1.acf").arg(appId)));
        if (!sub.isEmpty()) {
            dir = root + QStringLiteral("/steamapps/common/") + sub;
            break;
        }
    }
    cache.insert(appId, dir);
    return dir;
}

struct Proc
{
    DWORD pid;
    DWORD parent;
};

// One Toolhelp snapshot of every process: pid and parent only. About 1 ms
// for a few hundred processes.
QList<Proc> processes()
{
    QList<Proc> out;
    HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snap == INVALID_HANDLE_VALUE)
        return out;
    PROCESSENTRY32W e = {};
    e.dwSize = sizeof(e);
    for (BOOL ok = Process32FirstW(snap, &e); ok; ok = Process32NextW(snap, &e))
        out.append(Proc{e.th32ProcessID, e.th32ParentProcessID});
    CloseHandle(snap);
    return out;
}

QString imagePath(DWORD pid)
{
    HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!h)
        return {}; // an elevated or protected process: not ours to look at
    wchar_t buf[MAX_PATH * 2];
    DWORD len = DWORD(std::size(buf));
    const QString path = QueryFullProcessImageNameW(h, 0, buf, &len) ? QString::fromWCharArray(buf, int(len))
                                                                     : QString();
    CloseHandle(h);
    return path;
}

// The topmost process running from the game's folder (its parent is not), so
// gamePids() walks the rest of the tree from there. 0 when none runs from it
// yet: a launcher still starting, or a game installed elsewhere, which then
// gets the window in front, as before.
// Cost: one OpenProcess per process (a few hundred) per 5 s poll until the
// game is found; after that one, while the same root keeps running.
qint64 gameRoot(const QString &dir)
{
    static QString lastDir;
    static DWORD lastRoot = 0;
    if (dir.isEmpty())
        return 0;
    if (lastRoot && dir == lastDir && GameMatch::insideDir(imagePath(lastRoot), dir))
        return lastRoot;
    lastDir = dir;
    lastRoot = 0;
    const QList<Proc> all = processes();
    QSet<DWORD> inDir;
    for (const Proc &p : all) {
        if (p.pid && GameMatch::insideDir(imagePath(p.pid), dir))
            inDir.insert(p.pid);
    }
    for (const Proc &p : all) {
        if (inDir.contains(p.pid) && !inDir.contains(p.parent))
            return lastRoot = p.pid;
    }
    return 0;
}
} // namespace

// Steam writes the AppId of the game it is running here, 0 when none, and
// keeps each installed app's name under Apps\<id>.
// shortcut: Steam only on Windows; cloud clients and other launchers are not
// looked for there.
GameDetector::Probe GameDetector::probe()
{
    const QSettings steam(QStringLiteral("HKEY_CURRENT_USER\\Software\\Valve\\Steam"),
                          QSettings::NativeFormat);
    const int appId = steam.value(QStringLiteral("RunningAppID")).toInt();
    if (appId <= 0)
        return {};
    const QString steamPath = steam.value(QStringLiteral("SteamPath")).toString();
    return {true, steam.value(QStringLiteral("Apps/%1/Name").arg(appId)).toString(),
            gameRoot(installDir(steamPath, appId)), GameMatch::steamCover(steamPath, appId)};
}

// shortcut: a pid reused after its process exited joins the tree if its new
// parent is in it; harmless here, the window search only ranks by size.
QList<qint64> GameDetector::withDescendants(qint64 root)
{
    const QList<Proc> all = processes();
    QList<qint64> out{root};
    for (qsizetype i = 0; i < out.size() && out.size() < 256; ++i) {
        for (const Proc &p : all) {
            if (qint64(p.parent) == out.at(i) && qint64(p.pid) != out.at(i) && !out.contains(qint64(p.pid)))
                out.append(qint64(p.pid));
        }
    }
    return out;
}
