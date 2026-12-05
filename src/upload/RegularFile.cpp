#include "upload/RegularFile.h"

#include <QFile>
#include <QFileInfo>

#include <climits>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

// Where the descriptor really points, from the kernel rather than the path the
// caller gave: every link on the way is already resolved.
static bool openedInside(int fd, const QString &insideDir)
{
    char buf[PATH_MAX];
    const QByteArray proc = "/proc/self/fd/" + QByteArray::number(fd);
    const ssize_t n = ::readlink(proc.constData(), buf, sizeof buf);
    if (n <= 0 || size_t(n) >= sizeof buf)
        return false; // no /proc, or a path too long to trust: refuse
    return QFileInfo(QFile::decodeName(QByteArray(buf, int(n)))).absolutePath() == insideDir;
}

bool openRegularFile(const QString &path, QFile &file, const QString &insideDir)
{
    // O_NONBLOCK: a FIFO swapped in would otherwise block the GUI thread in
    // open() until a writer appears. It changes nothing for a regular file.
    const int fd = ::open(QFile::encodeName(path).constData(),
                          O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    if (fd < 0)
        return false;
    struct stat st;
    if (::fstat(fd, &st) != 0 || !S_ISREG(st.st_mode)
        || (!insideDir.isEmpty() && !openedInside(fd, insideDir))
        || !file.open(fd, QIODevice::ReadOnly, QFileDevice::AutoCloseHandle)) {
        ::close(fd);
        return false;
    }
    return true;
}
