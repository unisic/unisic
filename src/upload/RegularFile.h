#pragma once
#include <QString>
class QFile;

// Opens `path` for reading without following a symbolic link in its last
// component, and only when what was opened is a regular file. A path check
// before an open is a race: the entry can be swapped for a link to a file
// outside the folder the user chose (a shared watched folder) in between. The
// upload then reads this handle, never the path again. False, with `file`
// left closed, for anything else. RegularFile_win.cpp is the Windows version.
// `insideDir` (canonical, empty = no check): the OPENED file must also sit
// directly in that folder, read back from the handle itself, so a watched
// folder or one of its parents replaced by a link meanwhile cannot redirect
// the open to a file elsewhere.
bool openRegularFile(const QString &path, QFile &file, const QString &insideDir = {});
