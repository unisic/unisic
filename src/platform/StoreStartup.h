// Login autostart for a Microsoft Store install (DesktopShell_win.cpp decides
// when). Inside an MSIX package every write under HKCU goes to a private copy
// of the registry, so the Run value the portable build writes would never be
// read at login; the package declares a windows.startupTask instead
// (packaging/windows/AppxManifest.xml.in), and this file switches it. Windows
// also removes it with the package, and Task Manager shows it by name.
#pragma once

namespace StoreStartup {
// Windows.ApplicationModel.StartupTaskState, or Error.
enum State { Disabled = 0, DisabledByUser = 1, Enabled = 2, DisabledByPolicy = 3,
             EnabledByPolicy = 4, Error = -1 };
// Blocks on WinRT async calls: call it from a worker thread, never the GUI one.
// want: -1 only reads the state, 0 disables, 1 asks to enable (a desktop app
// gets no consent dialog; a user's "off" in Task Manager still wins).
// Returns the state afterwards.
int apply(int want);
}
