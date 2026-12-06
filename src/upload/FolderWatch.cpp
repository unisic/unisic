#include "upload/FolderWatch.h"

#include <QDir>
#include <QFileInfo>

FolderWatch::FolderWatch(QObject *parent)
    : QObject(parent)
{
    m_settle.setSingleShot(true);
    m_settle.setInterval(kSettleMs);
    connect(&m_settle, &QTimer::timeout, this, &FolderWatch::scan);
    // Not restarted while running: a steady stream of events would otherwise
    // postpone every scan, and scan() reads each file's own stamp anyway.
    connect(&m_watcher, &QFileSystemWatcher::directoryChanged, this, [this] {
        if (!m_settle.isActive())
            m_settle.start();
    });
}

bool FolderWatch::setPath(const QString &path)
{
    if (!m_watcher.directories().isEmpty())
        m_watcher.removePaths(m_watcher.directories());
    m_settle.stop();
    m_known.clear();
    m_pending.clear();
    m_path.clear();
    m_canonical.clear();
    if (path.isEmpty())
        return true;
    const QFileInfo info(path);
    if (!info.isDir())
        return false;
    const QString abs = info.absoluteFilePath();
    // Listed before the watch starts: a file landing in between is not in the
    // snapshot and raised no event, so one scan runs once the watch is on.
    const QStringList existing = QDir(abs).entryList(QDir::Files);
    if (!m_watcher.addPath(abs))
        return false;
    m_path = abs;
    m_canonical = info.canonicalFilePath();
    m_known = QSet<QString>(existing.cbegin(), existing.cend());
    m_settle.start();
    return true;
}

static bool isPartialDownload(const QString &name)
{
    for (const char *suffix : {".part", ".crdownload", ".download", ".tmp", "~"})
        if (name.endsWith(QLatin1String(suffix), Qt::CaseInsensitive))
            return true;
    return false;
}

void FolderWatch::scan()
{
    if (m_path.isEmpty())
        return;
    // Without QDir::Hidden dotfiles are not listed at all. A symbolic link is
    // skipped: it would hand over a file from outside the chosen folder.
    const QFileInfoList files = QDir(m_path).entryInfoList(QDir::Files | QDir::NoSymLinks);
    QSet<QString> present;
    QStringList ready;
    bool recheck = false;
    for (const QFileInfo &fi : files) {
        const QString name = fi.fileName();
        present.insert(name);
        if (m_known.contains(name) || isPartialDownload(name))
            continue;
        Stamp now{fi.size(), fi.lastModified()};
        const auto it = m_pending.constFind(name);
        if (it == m_pending.cend() || !(*it == now) || now.size == 0 || ready.size() == kPerTick) {
            // Writes into an existing file raise no folder event, so an empty
            // file is polled for kEmptyPolls ticks, then waits for the folder's
            // next create, delete or rename.
            now.emptyPolls = (now.size == 0 && it != m_pending.cend()) ? it->emptyPolls + 1 : 0;
            m_pending.insert(name, now);
            recheck = recheck || now.size > 0 || now.emptyPolls < kEmptyPolls;
            continue;
        }
        m_pending.remove(name);
        m_known.insert(name);
        ready << fi.absoluteFilePath();
    }
    // A name that left the folder is forgotten, so both sets stay bounded by
    // what is in it and a file moved out and back in counts as new.
    m_known.intersect(present);
    for (auto it = m_pending.begin(); it != m_pending.end();)
        it = present.contains(it.key()) ? std::next(it) : m_pending.erase(it);
    if (recheck)
        m_settle.start();
    // Emitted last: a receiver may call setPath() and reset the sets.
    for (const QString &path : std::as_const(ready))
        emit fileReady(path);
}
