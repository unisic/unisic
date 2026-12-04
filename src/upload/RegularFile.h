#pragma once
class QFile;
class QString;

// Opens `path` for reading without following a symbolic link in its last
// component, and only when what was opened is a regular file. A path check
// before an open is a race: the entry can be swapped for a link to a file
// outside the folder the user chose (a shared watched folder) in between. The
// upload then reads this handle, never the path again. False, with `file`
// left closed, for anything else. RegularFile_win.cpp is the Windows version.
bool openRegularFile(const QString &path, QFile &file);
