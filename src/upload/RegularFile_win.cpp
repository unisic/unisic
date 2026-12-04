#include "upload/RegularFile.h"

#include <QDir>
#include <QFile>
#include <QFileInfo>

#include <fcntl.h>
#include <io.h>
#include <string>
#include <windows.h>

// Where the handle really points, every link and junction on the way
// resolved: \\?\C:\dir\file or \\?\UNC\server\share\file, made comparable
// with a Qt canonical path.
static bool openedInside(HANDLE h, const QString &insideDir)
{
    const DWORD flags = FILE_NAME_NORMALIZED | VOLUME_NAME_DOS;
    const DWORD size = GetFinalPathNameByHandleW(h, nullptr, 0, flags);
    if (size == 0)
        return false;
    std::wstring buf(size, L'\0');
    const DWORD n = GetFinalPathNameByHandleW(h, buf.data(), size, flags);
    if (n == 0 || n >= size)
        return false;
    QString real = QString::fromWCharArray(buf.data(), int(n));
    if (real.startsWith(QLatin1String("\\\\?\\UNC\\")))
        real = QStringLiteral("\\\\") + real.mid(8);
    else if (real.startsWith(QLatin1String("\\\\?\\")))
        real = real.mid(4);
    return QFileInfo(QDir::fromNativeSeparators(real)).absolutePath()
               .compare(insideDir, Qt::CaseInsensitive) == 0;
}

bool openRegularFile(const QString &path, QFile &file, const QString &insideDir)
{
    const std::wstring native = QDir::toNativeSeparators(path).toStdWString();
    // FILE_FLAG_OPEN_REPARSE_POINT opens a symbolic link or junction itself
    // instead of its target, so the attribute check below refuses it. The
    // share flags leave the user free to rename or delete the file meanwhile.
    HANDLE h = CreateFileW(native.c_str(), GENERIC_READ,
                           FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
                           OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
                           nullptr);
    if (h == INVALID_HANDLE_VALUE)
        return false;
    BY_HANDLE_FILE_INFORMATION info;
    if (GetFileType(h) != FILE_TYPE_DISK || !GetFileInformationByHandle(h, &info)
        || (info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY))
        || (!insideDir.isEmpty() && !openedInside(h, insideDir))) {
        CloseHandle(h);
        return false;
    }
    // The CRT descriptor owns the handle from here: _close() closes both.
    const int fd = _open_osfhandle(reinterpret_cast<intptr_t>(h), _O_RDONLY | _O_BINARY);
    if (fd < 0) {
        CloseHandle(h);
        return false;
    }
    if (!file.open(fd, QIODevice::ReadOnly, QFileDevice::AutoCloseHandle)) {
        _close(fd);
        return false;
    }
    return true;
}
