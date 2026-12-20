// StagedUpdate.cpp and StagedUpdate_win.cpp, with UpdateChecker's install kinds and its
// download: which install this is, where a new version goes, the bootstrap that starts
// a staged one, and the restart. Every path here is this port's own: its data folder,
// its marker names, its file names. The C++ Unisic's /usr/bin/unisic, its
// ~/.local/share/Unisic and its UNISIC_* markers are never read or written.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};

use unisic_i18n::{arg, tr};

use crate::feed::{self, Asset};
use crate::{fetch, version};

/// Set for a staged copy, so it never redirects again.
pub const STAGED: &str = "UNISIC_GPUI_STAGED";
/// The installed binary that started a staged copy: restarts go through it.
pub const BOOTSTRAP_EXE: &str = "UNISIC_GPUI_BOOTSTRAP_EXE";
/// Windows: the instance a restart replaces, which the new one waits for.
pub const RESTART_WAIT_PID: &str = "UNISIC_GPUI_RESTART_WAIT_PID";

/// No release file of the port is near this; a feed that says more is not downloaded.
const MAX_PACKAGE: u64 = 1 << 30;
const UNPACK_TIME: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Flatpak,
    AppImage,
    Aur,
    System,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Flatpak => "flatpak",
            Kind::AppImage => "appimage",
            Kind::Aur => "aur",
            Kind::System => "system",
        }
    }
}

/// How this copy was installed, read once at start: none of it changes under a
/// running process.
#[derive(Clone, Debug)]
pub struct Install {
    pub kind: Kind,
    pub exe: PathBuf,
    /// The AppImage file this process runs from, for Kind::AppImage.
    pub appimage: Option<PathBuf>,
    pub dev: bool,
    pub staging: PathBuf,
}

/// <data>/updates-gpui. The data folder is the original app's, and its own updates/
/// holds a `current` it would start, and one this would clean away as older.
pub fn staging_dir() -> PathBuf {
    unisic_upload::data_dir().map(|d| d.join("updates-gpui")).unwrap_or_default()
}

/// The AppImage this process runs from. $APPIMAGE alone is not enough: a child of the
/// C++ Unisic's AppImage inherits it, and that file is not ours to replace. The binary
/// must sit in the mounted $APPDIR as well.
pub fn appimage_of(appimage: Option<OsString>, appdir: Option<OsString>, exe: &Path) -> Option<PathBuf> {
    let image = PathBuf::from(appimage.filter(|v| !v.is_empty())?);
    let dir = fs::canonicalize(appdir.filter(|v| !v.is_empty())?).ok()?;
    let inside = fs::canonicalize(exe).ok()?.starts_with(dir);
    inside.then(|| fs::canonicalize(&image).unwrap_or(image))
}

/// A packaging channel that owns updates leaves one word at
/// <prefix>/share/unisic-gpui/install-channel. Whitelisted: a stray file never invents
/// a kind the rest does not handle.
fn install_channel(exe: &Path) -> Option<Kind> {
    let path = exe.parent()?.join("../share/unisic-gpui/install-channel");
    let mut line = String::new();
    fs::File::open(path).ok()?.take(64).read_to_string(&mut line).ok()?;
    (line.lines().next()?.trim().to_lowercase() == "aur").then_some(Kind::Aur)
}

impl Install {
    pub fn detect() -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let appimage = appimage_of(std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"), &exe);
        let kind = if std::env::var_os("FLATPAK_ID").is_some() {
            Kind::Flatpak
        } else if appimage.is_some() {
            Kind::AppImage
        } else {
            install_channel(&exe).unwrap_or(Kind::System)
        };
        Self { kind, exe, appimage, dev: crate::DEV, staging: staging_dir() }
    }

    /// The flatpak client and the AUR helper own the update: the app does not even ask.
    pub fn external(&self) -> bool {
        matches!(self.kind, Kind::Flatpak | Kind::Aur)
    }

    fn under_usr(&self) -> bool {
        self.exe.starts_with("/usr")
    }

    pub fn can_self_update(&self) -> bool {
        if self.dev {
            return false;
        }
        match self.kind {
            // The folder too: the download lands beside the file, for an atomic rename.
            Kind::AppImage => self.appimage.as_deref().is_some_and(|image| image.is_file() && writable(image) && image.parent().is_some_and(writable)),
            // Under /usr the package manager owns the upgrade; staging is for installs
            // outside it (a folder in the home, the Windows portable zip).
            Kind::System => !self.under_usr(),
            _ => false,
        }
    }

    /// The package under /usr: install.sh reinstalls it with sudo in a terminal.
    pub fn can_install_via_script(&self) -> bool {
        !self.dev && self.kind == Kind::System && self.under_usr()
    }

    /// installChannelCheck: which channel owns updates, and whether the buttons agree.
    pub fn channel_check(&self) -> String {
        let (external, own, script) = (self.external(), self.can_self_update(), self.can_install_via_script());
        let verdict = if external && (own || script) {
            "FAIL (externally managed but still offers an install button)"
        } else if self.dev {
            "SKIP (dev build: every update path is off by design)"
        } else if !external && !own && !script {
            "FAIL (no update path at all)"
        } else {
            "PASS"
        };
        let yes = |on: bool| if on { "yes" } else { "no" };
        let owns = if external { " (owns updates)" } else { "" };
        format!("{verdict} - channel '{}'{owns}, self-update {}, install-via-script {}", self.kind.name(), yes(own), yes(script))
    }

    /// What a restart starts: the AppImage, else the bootstrap binary, so the new
    /// process lands on the newest stage (a staged copy starting itself would pin its
    /// own, by then old, version).
    pub fn restart_exe(&self) -> PathBuf {
        self.appimage.clone().or_else(|| std::env::var_os(BOOTSTRAP_EXE).filter(|v| !v.is_empty()).map(PathBuf::from)).unwrap_or_else(|| self.exe.clone())
    }
}

#[cfg(unix)]
fn writable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0)
}

#[cfg(not(unix))]
fn writable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| !m.permissions().readonly())
}

#[cfg(unix)]
pub fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub fn executable(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

/// The user's own and nobody else's to write: what the bootstrap asks of the staging
/// folder and of the pointer before it runs what they name.
#[cfg(unix)]
fn private(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o022 == 0)
}

/// %LOCALAPPDATA% is the user's by its ACL.
#[cfg(not(unix))]
fn private(path: &Path) -> bool {
    path.exists()
}

/// Creates `dir` for the user alone, and takes group and others off one that exists.
pub fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        builder.mode(0o700).create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    builder.create(dir)
}

fn create_new(path: &Path, mode: u32) -> io::Result<fs::File> {
    // A leftover goes first; create_new then never follows a link someone left there.
    let _ = fs::remove_file(path);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    let _ = mode;
    options.open(path)
}

fn write_file(path: &Path, body: &[u8], mode: u32) -> io::Result<()> {
    let mut file = create_new(path, mode)?;
    file.write_all(body)?;
    file.sync_all()
}

/// The unpacked version's binary: what the pointer names.
pub fn staged_exe(ver_dir: &Path) -> PathBuf {
    if cfg!(windows) { ver_dir.join("bin").join("unisic-gpui.exe") } else { ver_dir.join("squashfs-root").join("AppRun") }
}

pub struct Pointer {
    pub version: String,
    pub exe: PathBuf,
}

/// <staging>/current: the version on the first line, its binary on the second.
pub fn read_pointer(staging: &Path) -> Option<Pointer> {
    let mut text = String::new();
    fs::File::open(staging.join("current")).ok()?.take(8192).read_to_string(&mut text).ok()?;
    let mut lines = text.split('\n').map(str::trim);
    Some(Pointer { version: lines.next()?.to_owned(), exe: PathBuf::from(lines.next().unwrap_or_default()) })
}

/// The flip the bootstrap follows: written beside the pointer, then renamed over it.
pub fn write_pointer(staging: &Path, version: &str, exe: &Path) -> io::Result<()> {
    let exe = exe.to_str().ok_or_else(|| io::Error::other("the path is not text"))?;
    let part = staging.join("current.part");
    let done = write_file(&part, format!("{version}\n{exe}\n").as_bytes(), 0o600).and_then(|()| fs::rename(&part, staging.join("current")));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

/// pruneStages: every staged version but `keep` goes, and never the tree this process
/// runs from.
pub fn prune(staging: &Path, keep: &str, exe: &Path) {
    for entry in fs::read_dir(staging).into_iter().flatten().flatten() {
        let dir = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) && entry.file_name() != keep && !exe.starts_with(&dir) {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// cleanStaleStage, once at start. A stage newer than this binary stays and the ones
/// it replaced go; when the install caught up with it the whole staging folder goes,
/// and the version it held is returned for the log.
pub fn clean_stale(staging: &Path, running: &str, exe: &Path) -> Option<String> {
    let staged = read_pointer(staging)?.version;
    if version::is_newer(&staged, running) {
        prune(staging, &staged, exe);
        return None;
    }
    let _ = fs::remove_dir_all(staging);
    Some(staged)
}

/// The staged binary the bootstrap hands over to: strictly newer than this one, inside
/// a staging folder nobody else can write, and executable.
pub fn staged_target(staging: &Path, running: &str) -> Option<PathBuf> {
    if !private(staging) || !private(&staging.join("current")) {
        return None;
    }
    let pointer = read_pointer(staging)?;
    let inside = fs::canonicalize(&pointer.exe).ok()?.starts_with(fs::canonicalize(staging).ok()?);
    (inside && version::is_newer(&pointer.version, running) && executable(&pointer.exe)).then_some(pointer.exe)
}

/// Replaces this process with the staged binary, with this process's arguments.
/// Returns only when that failed (a deleted stage, the wrong architecture): the
/// installed version then carries on as itself.
#[cfg(unix)]
fn hand_over(exe: &Path) {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(exe);
    cmd.args(std::env::args_os().skip(1)).env(STAGED, "1");
    if let Ok(me) = std::env::current_exe() {
        cmd.env(BOOTSTRAP_EXE, me);
    }
    let _ = cmd.exec();
}

/// Windows has no exec: this process starts the staged copy with its own arguments and
/// standard handles, waits, and exits with its exit code, so a script waiting on the
/// installed exe waits for the real run. The wait costs one blocked thread.
#[cfg(windows)]
fn hand_over(exe: &Path) {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    // The staged copy handles Ctrl+C itself; the launcher only mirrors it.
    unsafe extern "system" fn follow_child(_: u32) -> i32 {
        1
    }
    let mut cmd = Command::new(exe);
    cmd.args(std::env::args_os().skip(1)).env(STAGED, "1");
    if let Ok(me) = std::env::current_exe() {
        cmd.env(BOOTSTRAP_EXE, me);
    }
    let Ok(mut child) = cmd.spawn() else { return };
    unsafe {
        SetConsoleCtrlHandler(Some(follow_child), 1);
        // This process will not touch its pages again: hand them back for the wait.
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
    std::process::exit(child.wait().ok().and_then(|s| s.code()).unwrap_or(1));
}

/// A restart waits for the instance it replaces, which holds the single-instance
/// name until it is gone. A blocked handle wait, at most 30 s.
#[cfg(windows)]
fn wait_for_replaced_instance() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    let Some(pid) = std::env::var(RESTART_WAIT_PID).ok().and_then(|v| v.parse::<u32>().ok()).filter(|pid| *pid != 0) else { return };
    unsafe {
        // Consumed here, so a stage started next does not wait a second time.
        std::env::remove_var(RESTART_WAIT_PID);
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            WaitForSingleObject(handle, 30_000);
            CloseHandle(handle);
        }
    }
}

/// execStagedUpdate: called first in main, before anything else runs. When a version
/// newer than this binary is staged, the process becomes it. A dev build never
/// redirects (it shares the data folder with a release install), nor does a staged
/// copy, an AppImage or a flatpak.
pub fn exec_staged() {
    #[cfg(windows)]
    wait_for_replaced_instance();
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if crate::DEV || std::env::var_os(STAGED).is_some() || set("APPIMAGE") || std::env::var_os("FLATPAK_ID").is_some() {
        return;
    }
    bootstrap(&staging_dir(), crate::VERSION);
}

fn bootstrap(staging: &Path, running: &str) {
    if let Some(exe) = staged_target(staging, running) {
        hand_over(&exe);
    }
}

/// restartNow's command. The 1 s lets this instance's single-instance socket go first.
/// systemd-run, where there is one, puts the new process in a unit of its own: a
/// desktop launch runs inside a unit whose processes systemd ends when this one quits.
pub fn restart_command(exe: &Path, tray_only: bool, systemd_run: Option<&Path>) -> (PathBuf, Vec<OsString>) {
    if cfg!(windows) {
        return (exe.to_owned(), tray_only.then(|| "--tray-only".into()).into_iter().collect());
    }
    let shim = if tray_only { "sleep 1; exec \"$0\" --tray-only" } else { "sleep 1; exec \"$0\"" };
    let shell: Vec<OsString> = vec!["-c".into(), shim.into(), exe.into()];
    match systemd_run {
        Some(run) => (run.to_owned(), ["--user", "--collect", "--quiet", "--", "/bin/sh"].into_iter().map(OsString::from).chain(shell).collect()),
        None => ("/bin/sh".into(), shell),
    }
}

/// Starts the replacement process. False when nothing started: the app then stays up.
pub fn restart(install: &Install, tray_only: bool) -> bool {
    let exe = install.restart_exe();
    let spawn = |systemd_run: Option<&Path>| {
        let (program, args) = restart_command(&exe, tray_only, systemd_run);
        let mut cmd = Command::new(program);
        // Without the staged-copy markers, or the new bootstrap would not redirect.
        cmd.args(args).env_remove(STAGED).env_remove(BOOTSTRAP_EXE).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        #[cfg(windows)]
        cmd.env(RESTART_WAIT_PID, std::process::id().to_string());
        cmd.spawn().is_ok()
    };
    let systemd_run = if cfg!(windows) { None } else { crate::find_program("systemd-run") };
    (systemd_run.is_some() && spawn(systemd_run.as_deref())) || spawn(None)
}

/// System32\tar.exe is bsdtar: it reads zip, refuses entries that climb out with "..",
/// and comes from the system folder, never from PATH.
#[cfg(windows)]
fn system_tar() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut dir = [0u16; 260];
    let n = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    (n != 0 && n < dir.len()).then(|| PathBuf::from(OsString::from_wide(&dir[..n])).join("tar.exe"))
}

/// The AppImage unpacks itself, without FUSE; the zip goes through the system's tar,
/// named relative to the folder it runs in (that tar takes an ANSI argument list).
fn unpack_command(pkg: &Path) -> Option<Command> {
    #[cfg(windows)]
    {
        let mut cmd = Command::new(system_tar()?);
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        cmd.arg("-xf").arg(Path::new("..").join(pkg.file_name()?));
        Some(cmd)
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new(pkg);
        cmd.arg("--appimage-extract");
        Some(cmd)
    }
}

/// Unpacks `pkg`, which lies beside `ver_dir`, into it. True when the unpack ended
/// well within ten minutes and left the staged binary.
pub fn unpack(pkg: &Path, ver_dir: &Path) -> bool {
    let Some(mut cmd) = unpack_command(pkg) else { return false };
    cmd.current_dir(ver_dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let end = Instant::now() + UNPACK_TIME;
    let mut tries = 0;
    let mut child = loop {
        match cmd.spawn() {
            Ok(child) => break child,
            // ETXTBSY: another thread's child still holds the package open for
            // writing, between its fork and its exec.
            Err(e) if e.raw_os_error() == Some(26) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return false,
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success() && executable(&staged_exe(ver_dir)),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// The download of downloadAndInstall: `asset` into a .part file beside its target (the
/// staging folder, or the AppImage's folder), checked against the size and the sha256
/// the release published, and made executable. Nothing was run or replaced yet. An
/// Err is the whole status line.
pub fn download(install: &Install, asset: &Asset, progress: &AtomicU32) -> Result<PathBuf, String> {
    // The name becomes a file name and the checksum is what the install stands on.
    if !feed::is_install_asset(&asset.name, cfg!(windows)) || asset.size == 0 || asset.size > MAX_PACKAGE || asset.sha256.len() != 64 {
        return Err(arg(tr("Update failed: %1"), &[&tr("the release publishes no size or checksum to check the download against - nothing was installed")]));
    }
    let dir = match &install.appimage {
        Some(image) => image.parent().unwrap_or(Path::new("")).to_owned(),
        None => {
            private_dir(&install.staging).map_err(|_| arg(tr("Update failed: cannot create %1"), &[&install.staging.display()]))?;
            install.staging.clone()
        }
    };
    let part = dir.join(format!("{}.part", asset.name));
    let file = create_new(&part, 0o600).map_err(|_| arg(tr("Update failed: cannot write %1"), &[&part.display()]))?;
    let checked = fetch::download(&asset.url, file, asset.size, progress).and_then(|()| {
        // A cut file must never be renamed over a working app.
        if fs::metadata(&part).map_or(0, |m| m.len()) != asset.size {
            return Err(tr("download looks truncated").into());
        }
        let got = fetch::sha256(&part).map_err(|_| tr("cannot write the file"))?;
        if got != asset.sha256 {
            unisic_log::warn(&format!("Update checksum mismatch for {} - expected {} got {got}", asset.name, asset.sha256));
            return Err(tr("the download does not match the checksum published with the release - nothing was installed").into());
        }
        set_executable(&part, install.appimage.as_deref()).map_err(|_| tr("cannot write the file").to_owned())
    });
    checked.map(|()| part.clone()).map_err(|why| {
        let _ = fs::remove_file(&part);
        arg(tr("Update failed: %1"), &[&why])
    })
}

/// Exec bits, over the target's own mode on the in-place path.
fn set_executable(part: &Path, target: Option<&Path>) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(target.unwrap_or(part))?.permissions().mode();
        fs::set_permissions(part, fs::Permissions::from_mode(mode & 0o777 | 0o111))?;
    }
    let _ = (part, target);
    Ok(())
}

/// The in-place install: one rename over the AppImage, so at no instant is there no
/// app at its path. The running instance keeps the old file through its mount.
pub fn replace(part: &Path, target: &Path) -> Result<(), String> {
    fs::rename(part, target).map_err(|_| {
        let _ = fs::remove_file(part);
        arg(tr("Update failed: %1"), &[&arg(tr("cannot replace %1"), &[&target.display()])])
    })
}

/// extractStage: the checked download becomes <staging>/<version>/, the pointer flips
/// to it, and older stages go.
pub fn stage(install: &Install, part: &Path, name: &str, version: &str) -> Result<(), String> {
    let staging = &install.staging;
    let pkg = staging.join(name);
    let _ = fs::remove_file(&pkg);
    if fs::rename(part, &pkg).is_err() {
        let _ = fs::remove_file(part);
        return Err(arg(tr("Update failed: %1"), &[&tr("cannot move the download into place")]));
    }
    let ver_dir = staging.join(version);
    let _ = fs::remove_dir_all(&ver_dir);
    if fs::create_dir_all(&ver_dir).is_err() {
        let _ = fs::remove_file(&pkg);
        return Err(arg(tr("Update failed: cannot create %1"), &[&ver_dir.display()]));
    }
    let unpacked = unpack(&pkg, &ver_dir);
    // The unpacked tree is what runs.
    let _ = fs::remove_file(&pkg);
    let done = if !unpacked {
        Err(tr("Update failed: could not unpack the new version"))
    } else {
        write_pointer(staging, version, &staged_exe(&ver_dir)).map_err(|_| tr("Update failed: could not write the update pointer"))
    };
    match done {
        Ok(()) => prune(staging, version, &install.exe),
        Err(_) => drop(fs::remove_dir_all(&ver_dir)),
    }
    done.map_err(str::to_owned)
}

/// Stands in for the release package in the dry run. Linux: a script that answers
/// --appimage-extract as the AppImage runtime does. Windows: a zip written by hand,
/// one empty stored entry at the staged binary's path, so the dry run tests the
/// unpack and not tar against itself.
fn write_test_package(dir: &Path) -> io::Result<PathBuf> {
    #[cfg(not(windows))]
    {
        let pkg = dir.join("test.AppImage");
        let body = "#!/bin/sh\n[ \"$1\" = --appimage-extract ] || exit 2\nmkdir -p squashfs-root && : > squashfs-root/AppRun && chmod 755 squashfs-root/AppRun\n";
        write_file(&pkg, body.as_bytes(), 0o700)?;
        Ok(pkg)
    }
    #[cfg(windows)]
    {
        let pkg = dir.join("test.zip");
        write_file(&pkg, &test_zip(b"bin/unisic-gpui.exe"), 0o600)?;
        Ok(pkg)
    }
}

/// A zip with one empty stored entry: local header, central directory, end record.
#[cfg(any(windows, test))]
fn test_zip(name: &[u8]) -> Vec<u8> {
    let mut zip = Vec::new();
    let put = |zip: &mut Vec<u8>, words: &[u16]| words.iter().for_each(|w| zip.extend(w.to_le_bytes()));
    let len = name.len() as u16;
    // Version 1.0, stored, dated 1980-01-01, crc and both sizes 0.
    put(&mut zip, &[0x4b50, 0x0403, 10, 0, 0, 0, 0x21, 0, 0, 0, 0, 0, 0, len, 0]);
    zip.extend(name);
    let directory = zip.len() as u16;
    put(&mut zip, &[0x4b50, 0x0201, 20, 10, 0, 0, 0, 0x21, 0, 0, 0, 0, 0, 0, len, 0, 0, 0, 0, 0, 0, 0, 0]);
    zip.extend(name);
    let size = zip.len() as u16 - directory;
    // One entry on one disk.
    put(&mut zip, &[0x4b50, 0x0605, 0, 0, 1, 1, size, 0, directory, 0, 0]);
    zip
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// verifyStagingReady: the real unpack command on a stand-in package and a pointer
/// flip over an existing pointer, in a scratch folder inside the staging folder (where
/// a real stage runs from, on the same volume), which is removed again. The live
/// pointer and every staged version stay as they are.
pub fn verify(staging: &Path) -> Result<String, String> {
    private_dir(staging).map_err(|_| format!("cannot create {}", staging.display()))?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let dir = staging.join(format!("dry-run-{:06x}", (nanos ^ std::process::id()) & 0xff_ffff));
    fs::create_dir(&dir).map_err(|_| format!("cannot create a scratch dir in {}", staging.display()))?;
    let scratch = Scratch(dir);
    let dir = &scratch.0;
    // Over an existing pointer: the second update is the one a plain rename gets
    // wrong where it refuses to replace a file.
    let (pointer, part) = (dir.join("current"), dir.join("current.part"));
    let flipped = write_file(&pointer, b"old\n", 0o600).and_then(|()| write_file(&part, b"new\n", 0o600)).and_then(|()| fs::rename(&part, &pointer));
    if flipped.is_err() {
        return Err("could not replace an existing pointer file".into());
    }
    if fs::read(&pointer).ok().as_deref() != Some(b"new\n") || part.exists() {
        return Err("the pointer flip left the wrong file behind".into());
    }
    let stage = dir.join("stage");
    let pkg = write_test_package(dir).and_then(|pkg| fs::create_dir(&stage).map(|()| pkg)).map_err(|_| format!("cannot write the test package in {}", dir.display()))?;
    let staged = staged_exe(&stage);
    let exe = staged.strip_prefix(&stage).unwrap_or(&staged).display().to_string().replace('\\', "/");
    if !unpack(&pkg, &stage) {
        return Err(format!("the test package did not unpack to {exe}"));
    }
    Ok(format!("{exe} unpacked, pointer replaced, in {}", staging.display()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::fetch::tests::serve;
    #[cfg(unix)]
    use sha2::Digest;
    #[cfg(unix)]
    use std::sync::atomic::Ordering;

    /// A folder under the build's target folder: the temp folder may be mounted noexec.
    pub fn scratch(name: &str) -> PathBuf {
        let base = std::env::current_exe().unwrap().parent().unwrap().join("unisic-update-tests");
        let dir = base.join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        private_dir(&dir).unwrap();
        dir
    }

    fn install(kind: Kind, exe: &str, dev: bool) -> Install {
        Install { kind, exe: exe.into(), appimage: None, dev, staging: PathBuf::new() }
    }

    #[cfg(unix)]
    fn sha(body: &[u8]) -> String {
        sha2::Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[cfg(unix)]
    fn asset(name: &str, body: &[u8], served: &[u8]) -> Asset {
        Asset { name: name.into(), url: serve("200 OK", served.to_vec(), Some(served.len())), size: body.len() as u64, sha256: sha(body) }
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn each_install_has_one_update_path_and_a_dev_build_none() {
        let home = install(Kind::System, "/home/u/apps/unisic-gpui", false);
        assert_eq!((home.can_self_update(), home.can_install_via_script(), home.external()), (true, false, false));
        assert_eq!(home.channel_check(), "PASS - channel 'system', self-update yes, install-via-script no");
        let package = install(Kind::System, "/usr/bin/unisic-gpui", false);
        assert_eq!((package.can_self_update(), package.can_install_via_script()), (false, true));
        assert_eq!(package.channel_check(), "PASS - channel 'system', self-update no, install-via-script yes");
        for kind in [Kind::Aur, Kind::Flatpak] {
            let external = install(kind, "/usr/bin/unisic-gpui", false);
            assert_eq!((external.can_self_update(), external.can_install_via_script(), external.external()), (false, false, true));
            assert_eq!(external.channel_check(), format!("PASS - channel '{}' (owns updates), self-update no, install-via-script no", kind.name()));
        }
        let dev = install(Kind::System, "/home/u/unisic/target/debug/unisic-gpui", true);
        assert_eq!((dev.can_self_update(), dev.can_install_via_script()), (false, false));
        assert_eq!(dev.channel_check(), "SKIP (dev build: every update path is off by design) - channel 'system', self-update no, install-via-script no");
        // An AppImage whose file is gone or read-only has no path at all.
        let mut image = install(Kind::AppImage, "/tmp/.mount_x/usr/bin/unisic-gpui", false);
        image.appimage = Some("/nonexistent/unisic-gpui-0.1.0-x86_64.AppImage".into());
        assert_eq!(image.channel_check(), "FAIL (no update path at all) - channel 'appimage', self-update no, install-via-script no");
    }

    #[test]
    fn an_appimage_is_ours_only_when_the_binary_runs_from_its_mount() {
        let dir = scratch("appimage");
        let mount = dir.join("mount/usr/bin");
        fs::create_dir_all(&mount).unwrap();
        let (exe, image) = (mount.join("unisic-gpui"), dir.join("unisic-gpui-0.1.0-x86_64.AppImage"));
        fs::write(&exe, "").unwrap();
        fs::write(&image, "").unwrap();
        let appdir = Some(dir.join("mount").into_os_string());
        assert_eq!(appimage_of(Some(image.clone().into()), appdir.clone(), &exe), Some(fs::canonicalize(&image).unwrap()));
        // The C++ Unisic's AppImage started this process: its file is not ours.
        let other = dir.join("elsewhere");
        fs::write(&other, "").unwrap();
        assert_eq!(appimage_of(Some("/opt/Unisic-0.8.11-x86_64.AppImage".into()), appdir.clone(), &other), None);
        assert_eq!(appimage_of(Some(image.clone().into()), None, &exe), None);
        assert_eq!(appimage_of(Some("".into()), appdir.clone(), &exe), None);
        assert_eq!(appimage_of(None, appdir, &exe), None);

        let mut found = install(Kind::AppImage, exe.to_str().unwrap(), false);
        found.appimage = Some(image.clone());
        assert!(found.can_self_update());
        assert_eq!(found.restart_exe(), image);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_install_channel_file_is_whitelisted() {
        let dir = scratch("channel");
        let exe = dir.join("bin/unisic-gpui");
        let marker = dir.join("share/unisic-gpui");
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::create_dir_all(&marker).unwrap();
        assert_eq!(install_channel(&exe), None);
        fs::write(marker.join("install-channel"), " AUR \nmore\n").unwrap();
        assert_eq!(install_channel(&exe), Some(Kind::Aur));
        fs::write(marker.join("install-channel"), "appimage\n").unwrap();
        assert_eq!(install_channel(&exe), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_pointer_flips_over_an_old_one_and_prune_keeps_the_live_stage() {
        let staging = scratch("pointer");
        assert!(read_pointer(&staging).is_none());
        write_pointer(&staging, "0.2.0", &staging.join("0.2.0/squashfs-root/AppRun")).unwrap();
        write_pointer(&staging, "0.3.0", &staging.join("0.3.0/squashfs-root/AppRun")).unwrap();
        let pointer = read_pointer(&staging).unwrap();
        assert_eq!((pointer.version.as_str(), pointer.exe), ("0.3.0", staging.join("0.3.0/squashfs-root/AppRun")));
        assert!(!staging.join("current.part").exists());

        for version in ["0.2.0", "0.3.0", "0.2.5"] {
            fs::create_dir_all(staging.join(version).join("squashfs-root")).unwrap();
        }
        // 0.2.5 is where this process runs from: it stays though it is not the one kept.
        prune(&staging, "0.3.0", &staging.join("0.2.5/squashfs-root/AppRun"));
        assert_eq!((staging.join("0.2.0").exists(), staging.join("0.2.5").exists(), staging.join("0.3.0").exists()), (false, true, true));
        assert!(staging.join("current").exists());

        // A stage newer than the running version stays; one the install caught up with
        // takes the whole folder with it.
        assert_eq!(clean_stale(&staging, "0.2.9", Path::new("/usr/bin/unisic-gpui")), None);
        assert_eq!((staging.join("0.2.5").exists(), staging.join("0.3.0").exists()), (false, true));
        assert_eq!(clean_stale(&staging, "0.3.0", Path::new("/usr/bin/unisic-gpui")), Some("0.3.0".into()));
        assert!(!staging.exists());
        assert_eq!(clean_stale(&staging, "0.3.0", Path::new("/usr/bin/unisic-gpui")), None);
    }

    #[cfg(unix)]
    fn staged(staging: &Path, version: &str, script: &str) -> PathBuf {
        let exe = staged_exe(&staging.join(version));
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        write_file(&exe, script.as_bytes(), 0o700).unwrap();
        write_pointer(staging, version, &exe).unwrap();
        exe
    }

    #[cfg(unix)]
    #[test]
    fn the_bootstrap_takes_only_a_newer_executable_stage_from_a_private_folder() {
        use std::os::unix::fs::PermissionsExt;
        let staging = scratch("target");
        assert_eq!(staged_target(&staging, "0.1.0"), None);
        let exe = staged(&staging, "0.2.0", "#!/bin/sh\n");
        assert_eq!(staged_target(&staging, "0.1.0"), Some(exe.clone()));
        assert_eq!(staged_target(&staging, "0.2.0"), None);
        assert_eq!(staged_target(&staging, "0.3.0"), None);

        fs::set_permissions(&exe, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(staged_target(&staging, "0.1.0"), None);
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();

        // A folder or a pointer someone else could write is not followed.
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(staged_target(&staging, "0.1.0"), None);
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(staging.join("current"), fs::Permissions::from_mode(0o666)).unwrap();
        assert_eq!(staged_target(&staging, "0.1.0"), None);
        fs::set_permissions(staging.join("current"), fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(staged_target(&staging, "0.1.0"), Some(exe));

        // Nor a pointer that names a binary outside the staging folder: the C++
        // Unisic's, or anything else.
        write_pointer(&staging, "9.0.0", Path::new("/bin/sh")).unwrap();
        assert_eq!(staged_target(&staging, "0.1.0"), None);
        write_pointer(&staging, "9.0.0", &staging.join("0.2.0/../../../../../../bin/sh")).unwrap();
        assert_eq!(staged_target(&staging, "0.1.0"), None);
        let _ = fs::remove_dir_all(staging);
    }

    /// Run as a child of the test below: this process becomes the staged script.
    #[cfg(unix)]
    #[test]
    fn bootstrap_child() {
        if let Some(staging) = std::env::var_os("UNISIC_UPDATE_TEST_STAGING") {
            bootstrap(Path::new(&staging), "0.1.0");
            std::process::exit(7);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_bootstrap_becomes_the_staged_version_with_its_arguments_and_markers() {
        let staging = scratch("bootstrap");
        let out = staging.join("out");
        let script = format!("#!/bin/sh\necho \"$UNISIC_GPUI_STAGED|$UNISIC_GPUI_BOOTSTRAP_EXE|$*\" > '{}'\nexit 42\n", out.display());
        staged(&staging, "0.2.0", &script);
        let me = std::env::current_exe().unwrap();
        let run = |staging: &Path| Command::new(&me).args(["--exact", "stage::tests::bootstrap_child", "--nocapture"]).env("UNISIC_UPDATE_TEST_STAGING", staging).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().code();
        assert_eq!(run(&staging), Some(42));
        assert_eq!(fs::read_to_string(&out).unwrap().trim(), format!("1|{}|--exact stage::tests::bootstrap_child --nocapture", me.display()));
        // Nothing newer staged: the process carries on as itself.
        write_pointer(&staging, "0.1.0", &staged_exe(&staging.join("0.2.0"))).unwrap();
        assert_eq!(run(&staging), Some(7));
        assert_eq!(run(&staging.join("missing")), Some(7));
        let _ = fs::remove_dir_all(staging);
    }

    #[test]
    fn the_restart_goes_through_a_unit_of_its_own_and_the_bare_shim_without_systemd() {
        if cfg!(windows) {
            return;
        }
        let text = |(program, args): (PathBuf, Vec<OsString>)| format!("{} {}", program.display(), args.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join("|"));
        let exe = Path::new("/home/u/apps/unisic gpui");
        assert_eq!(text(restart_command(exe, false, Some(Path::new("/usr/bin/systemd-run")))), "/usr/bin/systemd-run --user|--collect|--quiet|--|/bin/sh|-c|sleep 1; exec \"$0\"|/home/u/apps/unisic gpui");
        assert_eq!(text(restart_command(exe, true, None)), "/bin/sh -c|sleep 1; exec \"$0\" --tray-only|/home/u/apps/unisic gpui");
    }

    #[cfg(unix)]
    #[test]
    fn a_checked_download_replaces_the_appimage_in_one_rename() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("inplace");
        let target = dir.join("unisic-gpui-0.1.0-x86_64.AppImage");
        fs::write(&target, b"old app").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o750)).unwrap();
        let mut install = install(Kind::AppImage, "/x", false);
        install.appimage = Some(target.clone());
        install.staging = dir.join("staging-never-made");
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
        let name = "unisic-gpui-0.2.0-x86_64.AppImage";
        let progress = AtomicU32::new(0);

        let part = download(&install, &asset(name, &body, &body), &progress).unwrap();
        assert_eq!(part, dir.join(format!("{name}.part")));
        // Until the rename the old app is whole.
        assert_eq!(fs::read(&target).unwrap(), b"old app");
        replace(&part, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), body);
        assert_eq!((mode(&target), part.exists(), install.staging.exists()), (0o751, false, false));
        assert_eq!(f32::from_bits(progress.load(Ordering::Relaxed)) <= 1.0, true);

        // What does not match what the release published never reaches the target.
        let mut other = body.clone();
        other[1000] ^= 1;
        let refused = [
            (asset(name, &body, &other), "Update failed: the download does not match the checksum published with the release - nothing was installed"),
            (asset(name, &body, &body[..1000]), "Update failed: download looks truncated"),
            (Asset { sha256: String::new(), ..asset(name, &body, &body) }, "Update failed: the release publishes no size or checksum to check the download against - nothing was installed"),
            (Asset { size: 0, ..asset(name, &body, &body) }, "Update failed: the release publishes no size or checksum to check the download against - nothing was installed"),
            (asset("Unisic-0.8.11-x86_64.AppImage", &body, &body), "Update failed: the release publishes no size or checksum to check the download against - nothing was installed"),
            (asset("unisic-gpui-0.2.0-x86_64.AppImage/../../x", &body, &body), "Update failed: the release publishes no size or checksum to check the download against - nothing was installed"),
        ];
        for (asset, why) in refused {
            assert_eq!(download(&install, &asset, &progress).unwrap_err(), why, "{}", asset.name);
            assert_eq!(fs::read(&target).unwrap(), body);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "nothing is left beside the target");
        }
        // Longer than the release says, or over plain http to another host: refused.
        assert!(download(&install, &Asset { size: 1000, ..asset(name, &body, &body) }, &progress).is_err());
        let http = Asset { url: "http://example.com/a".into(), ..asset(name, &body, &body) };
        assert_eq!(download(&install, &http, &progress).unwrap_err(), "Update failed: only https addresses are read");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_checked_download_is_staged_and_the_pointer_follows() {
        let dir = scratch("staged");
        let mut install = install(Kind::System, "/home/u/apps/unisic-gpui", false);
        install.staging = dir.join("data/updates");
        // The scratch file standing in for the AppImage: it unpacks itself as one does.
        let body = b"#!/bin/sh\n[ \"$1\" = --appimage-extract ] || exit 2\nmkdir -p squashfs-root && echo '#!/bin/sh' > squashfs-root/AppRun && chmod 755 squashfs-root/AppRun\n";
        let name = "unisic-gpui-0.2.0-x86_64.AppImage";
        let progress = AtomicU32::new(0);
        fs::create_dir_all(install.staging.join("0.1.5")).unwrap();

        let part = download(&install, &asset(name, body, body), &progress).unwrap();
        assert_eq!((mode(&install.staging), mode(&part)), (0o700, 0o711));
        stage(&install, &part, name, "0.2.0").unwrap();
        let exe = install.staging.join("0.2.0/squashfs-root/AppRun");
        assert_eq!(staged_target(&install.staging, "0.1.0"), Some(exe));
        let mut left: Vec<_> = fs::read_dir(&install.staging).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["0.2.0", "current"], "the package, the .part and the older stage are gone");

        // A package that does not unpack leaves the pointer on the version before.
        let broken = b"#!/bin/sh\nexit 1\n";
        let name = "unisic-gpui-0.3.0-x86_64.AppImage";
        let part = download(&install, &asset(name, broken, broken), &progress).unwrap();
        assert_eq!(stage(&install, &part, name, "0.3.0").unwrap_err(), "Update failed: could not unpack the new version");
        assert_eq!(read_pointer(&install.staging).unwrap().version, "0.2.0");
        assert!(!install.staging.join("0.3.0").exists() && !install.staging.join(name).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_dry_run_unpacks_a_stand_in_and_leaves_the_staging_folder_as_it_was() {
        let staging = scratch("dryrun").join("updates");
        if cfg!(unix) {
            assert_eq!(verify(&staging), Ok(format!("squashfs-root/AppRun unpacked, pointer replaced, in {}", staging.display())));
        }
        assert_eq!(fs::read_dir(&staging).map(|d| d.count()).unwrap_or(0), 0);
        let zip = test_zip(b"bin/unisic-gpui.exe");
        assert_eq!(zip.len(), 30 + 19 + 46 + 19 + 22);
        assert_eq!((&zip[..4], &zip[49..53], &zip[114..118]), (&b"PK\x03\x04"[..], &b"PK\x01\x02"[..], &b"PK\x05\x06"[..]));
        // The end record: 65 bytes of directory at offset 49.
        assert_eq!(&zip[126..134], [65, 0, 0, 0, 49, 0, 0, 0]);
        let _ = fs::remove_dir_all(staging.parent().unwrap());
    }
}
