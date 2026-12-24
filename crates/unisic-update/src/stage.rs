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
    Store,
    System,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Flatpak => "flatpak",
            Kind::AppImage => "appimage",
            Kind::Aur => "aur",
            Kind::Store => "msstore",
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
    /// The app bundle this process runs from, on macOS: what an update swaps out.
    pub bundle: Option<PathBuf>,
    pub dev: bool,
    pub staging: PathBuf,
}

/// <data>/updates-gpui, on Windows out of the roaming profile. The data folder is the
/// original app's, and its own updates/ holds a `current` it would start, and one this
/// would clean away as older.
pub fn staging_dir() -> PathBuf {
    unisic_log::paths::local_data_dir().map(|d| d.join("updates-gpui")).unwrap_or_default()
}

/// The AppImage this process runs from. $APPIMAGE alone is not enough: a child of the
/// C++ Unisic's AppImage inherits it, and that file is not ours to replace. The binary
/// must sit in the mounted $APPDIR as well.
pub fn appimage_of(appimage: Option<OsString>, appdir: Option<OsString>, exe: &Path) -> Option<PathBuf> {
    let image = PathBuf::from(appimage.filter(|v| !v.is_empty())?);
    let dir = appdir.filter(|v| !v.is_empty())?;
    inside(exe, Path::new(&dir)).then(|| fs::canonicalize(&image).unwrap_or(image))
}

/// Whether `path` lies in `dir`, both with their links followed: /home may be one to
/// /var/home, and a process sees its own path without it.
fn inside(path: &Path, dir: &Path) -> bool {
    fs::canonicalize(path).is_ok_and(|path| fs::canonicalize(dir).is_ok_and(|dir| path.starts_with(dir)))
}

/// The bundle of a binary at <x>.app/Contents/MacOS/<binary>.
fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let bundle = macos.parent()?.parent()?;
    (macos.ends_with("Contents/MacOS") && bundle.extension().is_some_and(|e| e == "app")).then(|| bundle.to_owned())
}

/// This process is a Microsoft Store (MSIX) install's.
pub fn from_store() -> bool {
    std::env::current_exe().is_ok_and(|exe| store_path(&exe))
}

/// Windows names every package volume WindowsApps.
fn store_path(exe: &Path) -> bool {
    exe.to_string_lossy().replace('\\', "/").to_ascii_lowercase().contains("/windowsapps/")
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
        let kind = if store_path(&exe) {
            Kind::Store
        } else if std::env::var_os("FLATPAK_ID").is_some() {
            Kind::Flatpak
        } else if appimage.is_some() {
            Kind::AppImage
        } else {
            install_channel(&exe).unwrap_or(Kind::System)
        };
        let bundle = if cfg!(target_os = "macos") { fs::canonicalize(&exe).ok().and_then(|exe| bundle_of(&exe)) } else { None };
        Self { kind, exe, appimage, bundle, dev: crate::DEV, staging: staging_dir() }
    }

    /// The flatpak client, the AUR helper and the Microsoft Store own the update: the app does not even ask.
    pub fn external(&self) -> bool {
        matches!(self.kind, Kind::Flatpak | Kind::Aur | Kind::Store)
    }

    pub fn can_self_update(&self) -> bool {
        if self.dev {
            return false;
        }
        match self.kind {
            // The folder too: the download lands beside the file, for an atomic rename.
            Kind::AppImage => self.appimage.as_deref().is_some_and(|image| image.is_file() && writable(image) && image.parent().is_some_and(writable)),
            // macOS swaps the bundle, so it and its folder must be the user's to write.
            // Anywhere else the new version is staged in the user's data folder and the
            // installed binary hands over to it, a package under /usr too: no root asked.
            Kind::System => match &self.bundle {
                Some(bundle) => writable(bundle) && bundle.parent().is_some_and(writable),
                None => !cfg!(target_os = "macos"),
            },
            _ => false,
        }
    }

    /// installChannelCheck: which channel owns updates, and whether the buttons agree.
    pub fn channel_check(&self) -> String {
        let (external, own) = (self.external(), self.can_self_update());
        let verdict = if external && own {
            "FAIL (externally managed but still offers an install button)"
        } else if self.dev {
            "SKIP (dev build: every update path is off by design)"
        } else if !external && !own {
            "FAIL (no update path at all)"
        } else {
            "PASS"
        };
        let yes = |on: bool| if on { "yes" } else { "no" };
        let owns = if external { " (owns updates)" } else { "" };
        format!("{verdict} - channel '{}'{owns}, self-update {}", self.kind.name(), yes(own))
    }

    /// What a restart starts: the AppImage, else the bootstrap binary, so the new
    /// process lands on the newest stage (a staged copy starting itself would pin its
    /// own, by then old, version).
    pub fn restart_exe(&self) -> PathBuf {
        let bootstrap = || std::env::var_os(BOOTSTRAP_EXE).filter(|v| !v.is_empty()).map(PathBuf::from);
        // A staged copy that no bootstrap started, from a menu entry that names it.
        let staged_by = || inside(&self.exe, &self.staging).then(|| read_pointer(&self.staging)).flatten().map(|p| p.launcher).filter(|exe| executable(exe));
        self.appimage.clone().or_else(bootstrap).or_else(staged_by).unwrap_or_else(|| self.exe.clone())
    }
}

/// The program for a command that is kept (the login entry, the desktop's shortcuts): it
/// outlives a staged version, whose folder goes with the update after it.
pub fn launcher() -> PathBuf {
    Install::detect().restart_exe()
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

/// The unpacked version's binary: what the pointer names, and on macOS the binary of
/// the bundle the zip holds (packaging/macos/build-app.sh).
pub fn staged_exe(ver_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        ver_dir.join("bin").join("unisic-gpui.exe")
    } else if cfg!(target_os = "macos") {
        ver_dir.join("Unisic.app/Contents/MacOS/unisic-gpui")
    } else {
        ver_dir.join("squashfs-root").join("AppRun")
    }
}

pub struct Pointer {
    pub version: String,
    pub exe: PathBuf,
    pub launcher: PathBuf,
}

/// <staging>/current: the version on the first line, its binary on the second, the
/// installed binary that staged it on the third.
pub fn read_pointer(staging: &Path) -> Option<Pointer> {
    let mut text = String::new();
    fs::File::open(staging.join("current")).ok()?.take(8192).read_to_string(&mut text).ok()?;
    let mut lines = text.split('\n').map(str::trim);
    let version = lines.next()?.to_owned();
    let mut path = || PathBuf::from(lines.next().unwrap_or_default());
    Some(Pointer { version, exe: path(), launcher: path() })
}

/// The flip the bootstrap follows: written beside the pointer, then renamed over it.
pub fn write_pointer(staging: &Path, version: &str, exe: &Path, launcher: &Path) -> io::Result<()> {
    let exe = exe.to_str().ok_or_else(|| io::Error::other("the path is not text"))?;
    let part = staging.join("current.part");
    let done = write_file(&part, format!("{version}\n{exe}\n{}\n", launcher.to_str().unwrap_or_default()).as_bytes(), 0o600).and_then(|()| fs::rename(&part, staging.join("current")));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

/// pruneStages: every staged version but `keep` goes, and never the tree this process
/// runs from. So does a package whose unpacking was cut short.
pub fn prune(staging: &Path, keep: &str, exe: &Path) {
    for entry in fs::read_dir(staging).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if entry.file_name() != keep && !inside(exe, &path) {
                let _ = fs::remove_dir_all(path);
            }
        } else if entry.file_name().to_str().is_some_and(|name| feed::is_install_asset(name, std::env::consts::OS)) {
            let _ = fs::remove_file(path);
        }
    }
}

/// cleanStaleStage, once at start. A stage newer than this binary stays and the ones
/// it replaced go; when the install caught up with it the whole staging folder goes,
/// and the version it held is returned for the log. A staged copy reads as caught up
/// with itself: it never deletes the folder it runs from.
pub fn clean_stale(staging: &Path, running: &str, exe: &Path) -> Option<String> {
    let staged = read_pointer(staging)?.version;
    if version::is_newer(&staged, running) {
        prune(staging, &staged, exe);
        return None;
    }
    if inside(exe, staging) {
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
    (inside(&pointer.exe, staging) && version::is_newer(&pointer.version, running) && executable(&pointer.exe)).then_some(pointer.exe)
}

/// Replaces this process with the staged binary, with this process's arguments.
/// Returns only when that failed (a deleted stage, the wrong architecture): the
/// installed version then carries on as itself.
#[cfg(unix)]
fn hand_over(exe: &Path, launcher: &Path) {
    use std::os::unix::process::CommandExt;
    let _ = Command::new(exe).args(std::env::args_os().skip(1)).env(STAGED, "1").env(BOOTSTRAP_EXE, launcher).exec();
}

/// Windows has no exec: this process starts the staged copy with its own arguments and
/// standard handles, waits, and exits with its exit code, so a script waiting on the
/// installed exe waits for the real run. The wait costs one blocked thread.
#[cfg(windows)]
fn hand_over(exe: &Path, launcher: &Path) {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // The staged copy handles Ctrl+C itself; the launcher only mirrors it.
    unsafe extern "system" fn follow_child(_: u32) -> i32 {
        1
    }
    let Ok(mut child) = Command::new(exe).args(std::env::args_os().skip(1)).env(STAGED, "1").env(BOOTSTRAP_EXE, launcher).spawn() else { return };
    unsafe {
        // Only the process the user started may put its window in front: pass that on.
        AllowSetForegroundWindow(child.id());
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
/// copy, an AppImage or a copy something else updates.
pub fn exec_staged() {
    #[cfg(windows)]
    wait_for_replaced_instance();
    if crate::DEV || std::env::var_os(STAGED).is_some() {
        return;
    }
    let install = Install::detect();
    if install.kind == Kind::System {
        // Only a start of the app itself is one to come up; a flag's run ends by design.
        let app = std::env::args_os().skip(1).all(|arg| arg == "--tray-only");
        bootstrap(&install.staging, crate::VERSION, &install.restart_exe(), app);
    }
}

fn bootstrap(staging: &Path, running: &str, launcher: &Path, app: bool) {
    let Some(exe) = staged_target(staging, running) else { return };
    let version = read_pointer(staging).map(|p| p.version).unwrap_or_default();
    if given_up(staging, &version) {
        return unisic_log::warn(&format!("Staged version {version} did not come up {MAX_TRIES} times in a row - running {running}"));
    }
    if app {
        let _ = write_file(&staging.join(TRIES), format!("{version}\n{}\n", tries(staging, &version) + 1).as_bytes(), 0o600);
    }
    hand_over(&exe, launcher);
}

/// Starts in a row that a staged version may fail before the installed one runs again:
/// a build that dies at the start could never fetch the one that mends it.
const MAX_TRIES: u32 = 3;
/// <staging>/tries: a version, and its starts since it last came up.
const TRIES: &str = "tries";

fn tries(staging: &Path, version: &str) -> u32 {
    let text = fs::read_to_string(staging.join(TRIES)).unwrap_or_default();
    text.split_once('\n').filter(|(of, _)| *of == version).and_then(|(_, n)| n.trim().parse().ok()).unwrap_or(0)
}

/// Whether `version` was staged and never came up. Staging it again clears that.
pub fn given_up(staging: &Path, version: &str) -> bool {
    tries(staging, version) >= MAX_TRIES
}

/// A staged copy says that it runs, or that it reached the instance that does.
pub fn came_up() {
    if std::env::var_os(STAGED).is_some() {
        let _ = fs::remove_file(staging_dir().join(TRIES));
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
    let command = |systemd_run: Option<&Path>| {
        let (program, args) = restart_command(&exe, tray_only, systemd_run);
        let mut cmd = Command::new(program);
        // Without the staged-copy markers, or the new bootstrap would not redirect.
        cmd.args(args).env_remove(STAGED).env_remove(BOOTSTRAP_EXE).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        #[cfg(windows)]
        cmd.env(RESTART_WAIT_PID, std::process::id().to_string());
        cmd
    };
    let systemd_run = if cfg!(windows) { None } else { crate::find_program("systemd-run") };
    started(systemd_run.map(|run| command(Some(&run))), command(None))
}

/// systemd-run is back as soon as the unit runs, and fails where no user manager
/// answers: the shell then starts the app without a unit.
fn started(unit: Option<Command>, mut shell: Command) -> bool {
    unit.is_some_and(|mut run| run.status().is_ok_and(|status| status.success())) || shell.spawn().is_ok()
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

/// The AppImage unpacks itself, without FUSE; the Windows zip goes through the system's
/// tar, named relative to the folder it runs in (that tar takes an ANSI argument list);
/// the macOS zip through ditto, which made it and keeps the bundle's modes and signature.
fn unpack_command(pkg: &Path) -> Option<Command> {
    #[cfg(windows)]
    {
        let mut cmd = Command::new(system_tar()?);
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        cmd.arg("-xf").arg(Path::new("..").join(pkg.file_name()?));
        Some(cmd)
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("/usr/bin/ditto");
        cmd.args(["-x", "-k"]).arg(Path::new("..").join(pkg.file_name()?)).arg(".");
        Some(cmd)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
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
    if !feed::is_install_asset(&asset.name, std::env::consts::OS) || asset.size == 0 || asset.size > MAX_PACKAGE || asset.sha256.len() != 64 {
        return Err(arg(tr("Update failed: %1"), &[&tr("the release publishes no size or checksum to check the download against - nothing was installed")]));
    }
    let dir = match install.appimage.as_ref().or(install.bundle.as_ref()) {
        Some(target) => target.parent().unwrap_or(Path::new("")).to_owned(),
        None => {
            private_dir(&install.staging).map_err(|_| arg(tr("Update failed: cannot create %1"), &[&install.staging.display()]))?;
            install.staging.clone()
        }
    };
    sweep(&dir);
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

/// What an update cut short left in `dir`, which may be the user's own folder: a
/// download, and on macOS the hidden package and the folder it unpacked into.
fn sweep(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let of = name.strip_suffix(".part").or_else(|| name.strip_prefix('.').map(|n| n.strip_suffix(".d").unwrap_or(n)));
        if of.is_some_and(|of| feed::is_install_asset(of, std::env::consts::OS)) {
            let _ = if entry.file_type().is_ok_and(|t| t.is_dir()) { fs::remove_dir_all(entry.path()) } else { fs::remove_file(entry.path()) };
        }
    }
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

/// The macOS install: the checked zip unpacks beside the bundle, and the new bundle
/// trades places with it in one atomic swap, so at no instant is there no app at its
/// path. The running instance keeps its mapped binary; the old tree goes after.
pub fn swap_bundle(part: &Path, bundle: &Path, name: &str) -> Result<(), String> {
    let parent = bundle.parent().unwrap_or(Path::new(""));
    // Hidden from the Finder while they last.
    let (pkg, ver_dir) = (parent.join(format!(".{name}")), parent.join(format!(".{name}.d")));
    let _ = fs::remove_dir_all(&ver_dir);
    let unpacked = fs::rename(part, &pkg).is_ok() && fs::create_dir(&ver_dir).is_ok() && unpack(&pkg, &ver_dir);
    let _ = fs::remove_file(part);
    let _ = fs::remove_file(&pkg);
    let swapped = unpacked && swap(&ver_dir.join("Unisic.app"), bundle);
    // After the swap it holds the old bundle.
    let _ = fs::remove_dir_all(&ver_dir);
    match (unpacked, swapped) {
        (false, _) => Err(arg(tr("Update failed: %1"), &[&tr("could not unpack the new version")])),
        (_, false) => Err(arg(tr("Update failed: %1"), &[&arg(tr("cannot replace %1"), &[&bundle.display()])])),
        _ => Ok(()),
    }
}

#[cfg(target_os = "macos")]
fn swap(a: &Path, b: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).ok();
    let (Some(a), Some(b)) = (c(a), c(b)) else { return false };
    unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) == 0 }
}

/// Only macOS installs over a bundle.
#[cfg(not(target_os = "macos"))]
fn swap(_: &Path, _: &Path) -> bool {
    false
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
        write_pointer(staging, version, &staged_exe(&ver_dir), &install.restart_exe()).map_err(|_| tr("Update failed: could not write the update pointer"))
    };
    match done {
        Ok(()) => {
            let _ = fs::remove_file(staging.join(TRIES));
            prune(staging, version, &install.exe)
        }
        Err(_) => drop(fs::remove_dir_all(&ver_dir)),
    }
    done.map_err(str::to_owned)
}

/// Stands in for the release package in the dry run. Linux: a script that answers
/// --appimage-extract as the AppImage runtime does. Windows: a zip written by hand,
/// one empty stored entry at the staged binary's path, so the dry run tests the
/// unpack and not tar against itself.
fn write_test_package(dir: &Path) -> io::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let pkg = dir.join("test.zip");
        write_file(&pkg, &test_zip(b"Unisic.app/Contents/MacOS/unisic-gpui"), 0o600)?;
        Ok(pkg)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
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
#[cfg(any(windows, target_os = "macos", test))]
fn test_zip(name: &[u8]) -> Vec<u8> {
    let mut zip = Vec::new();
    let put = |zip: &mut Vec<u8>, words: &[u16]| words.iter().for_each(|w| zip.extend(w.to_le_bytes()));
    let len = name.len() as u16;
    // Version 1.0, stored, dated 1980-01-01, crc and both sizes 0.
    put(&mut zip, &[0x4b50, 0x0403, 10, 0, 0, 0, 0x21, 0, 0, 0, 0, 0, 0, len, 0]);
    zip.extend(name);
    let directory = zip.len() as u16;
    // Made by Unix, so the entry's mode (a regular file, 0755) counts.
    put(&mut zip, &[0x4b50, 0x0201, 0x0314, 10, 0, 0, 0, 0x21, 0, 0, 0, 0, 0, 0, len, 0, 0, 0, 0, 0, 0x81ed, 0, 0]);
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
    #[cfg(all(unix, not(target_os = "macos")))]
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
        Install { kind, exe: exe.into(), appimage: None, bundle: None, dev, staging: PathBuf::new() }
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
        // A copy in the home and the package under /usr both stage the new version in
        // the user's data folder; macOS only swaps a bundle (below).
        if !cfg!(target_os = "macos") {
            for exe in ["/home/u/apps/unisic-gpui", "/usr/bin/unisic-gpui"] {
                let own = install(Kind::System, exe, false);
                assert_eq!((own.can_self_update(), own.external()), (true, false));
                assert_eq!(own.channel_check(), "PASS - channel 'system', self-update yes");
            }
        }
        for kind in [Kind::Aur, Kind::Flatpak, Kind::Store] {
            let external = install(kind, "/usr/bin/unisic-gpui", false);
            assert_eq!((external.can_self_update(), external.external()), (false, true));
            assert_eq!(external.channel_check(), format!("PASS - channel '{}' (owns updates), self-update no", kind.name()));
        }
        let dev = install(Kind::System, "/home/u/unisic/target/debug/unisic-gpui", true);
        assert!(!dev.can_self_update());
        assert_eq!(dev.channel_check(), "SKIP (dev build: every update path is off by design) - channel 'system', self-update no");
        // An AppImage whose file is gone or read-only has no path at all.
        let mut image = install(Kind::AppImage, "/tmp/.mount_x/usr/bin/unisic-gpui", false);
        image.appimage = Some("/nonexistent/unisic-gpui-0.1.0-x86_64.AppImage".into());
        assert_eq!(image.channel_check(), "FAIL (no update path at all) - channel 'appimage', self-update no");
    }

    #[test]
    fn a_store_copy_is_known_by_its_package_volume() {
        for exe in [r"C:\Program Files\WindowsApps\Unisic_0.9.0.0_x64__abc\unisic-gpui.exe", r"D:\windowsapps\Unisic\unisic-gpui.exe"] {
            assert!(store_path(Path::new(exe)), "{exe}");
        }
        for exe in [r"C:\Users\u\AppData\Local\Programs\Unisic\unisic-gpui.exe", r"C:\MyWindowsApps\unisic-gpui.exe", "/usr/bin/unisic-gpui"] {
            assert!(!store_path(Path::new(exe)), "{exe}");
        }
    }

    #[test]
    fn a_bundle_is_found_only_from_its_macos_folder() {
        assert_eq!(bundle_of(Path::new("/Applications/Unisic.app/Contents/MacOS/unisic-gpui")), Some("/Applications/Unisic.app".into()));
        assert_eq!(bundle_of(Path::new("/usr/bin/unisic-gpui")), None);
        assert_eq!(bundle_of(Path::new("/x/Unisic/Contents/MacOS/unisic-gpui")), None);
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
        let launcher = Path::new("/usr/bin/unisic-gpui");
        write_pointer(&staging, "0.2.0", &staging.join("0.2.0/squashfs-root/AppRun"), launcher).unwrap();
        write_pointer(&staging, "0.3.0", &staging.join("0.3.0/squashfs-root/AppRun"), launcher).unwrap();
        let pointer = read_pointer(&staging).unwrap();
        assert_eq!((pointer.version.as_str(), pointer.exe, pointer.launcher.as_path()), ("0.3.0", staging.join("0.3.0/squashfs-root/AppRun"), launcher));
        assert!(!staging.join("current.part").exists());

        for version in ["0.2.0", "0.3.0", "0.2.5"] {
            fs::create_dir_all(staging.join(version).join("squashfs-root")).unwrap();
        }
        // 0.2.5 is where this process runs from: it stays though it is not the one kept.
        let here = staging.join("0.2.5/squashfs-root/AppRun");
        fs::write(&here, "").unwrap();
        prune(&staging, "0.3.0", &here);
        assert_eq!((staging.join("0.2.0").exists(), staging.join("0.2.5").exists(), staging.join("0.3.0").exists()), (false, true, true));
        assert!(staging.join("current").exists());

        // A stage newer than the running version stays; one the install caught up with
        // takes the whole folder with it.
        assert_eq!(clean_stale(&staging, "0.2.9", launcher), None);
        assert_eq!((staging.join("0.2.5").exists(), staging.join("0.3.0").exists()), (false, true));
        // The staged copy itself, started from a menu entry that names it, takes nothing.
        let own = staging.join("0.3.0/squashfs-root/AppRun");
        fs::write(&own, "").unwrap();
        assert_eq!(clean_stale(&staging, "0.3.0", &own), None);
        assert!(own.exists());
        assert_eq!(clean_stale(&staging, "0.3.0", launcher), Some("0.3.0".into()));
        assert!(!staging.exists());
        assert_eq!(clean_stale(&staging, "0.3.0", launcher), None);
    }

    #[cfg(unix)]
    fn staged(staging: &Path, version: &str, script: &str) -> PathBuf {
        let exe = staged_exe(&staging.join(version));
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        write_file(&exe, script.as_bytes(), 0o700).unwrap();
        write_pointer(staging, version, &exe, Path::new("/bin/sh")).unwrap();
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
        write_pointer(&staging, "9.0.0", Path::new("/bin/sh"), Path::new("")).unwrap();
        assert_eq!(staged_target(&staging, "0.1.0"), None);
        write_pointer(&staging, "9.0.0", &staging.join("0.2.0/../../../../../../bin/sh"), Path::new("")).unwrap();
        assert_eq!(staged_target(&staging, "0.1.0"), None);
        let _ = fs::remove_dir_all(staging);
    }

    /// Run as a child of the test below: this process becomes the staged script.
    #[cfg(unix)]
    #[test]
    fn bootstrap_child() {
        if let Some(staging) = std::env::var_os("UNISIC_UPDATE_TEST_STAGING") {
            let app = std::env::var_os("UNISIC_UPDATE_TEST_APP").is_some();
            bootstrap(Path::new(&staging), "0.1.0", &std::env::current_exe().unwrap(), app);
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
        write_pointer(&staging, "0.1.0", &staged_exe(&staging.join("0.2.0")), Path::new("")).unwrap();
        assert_eq!(run(&staging), Some(7));
        assert_eq!(run(&staging.join("missing")), Some(7));
        let _ = fs::remove_dir_all(staging);
    }

    #[cfg(unix)]
    #[test]
    fn a_staged_version_that_never_comes_up_gives_way_after_three_starts() {
        let staging = scratch("tries");
        staged(&staging, "0.2.0", "#!/bin/sh\nexit 42\n");
        let me = std::env::current_exe().unwrap();
        let run = |app: bool| {
            let mut child = Command::new(&me);
            child.args(["--exact", "stage::tests::bootstrap_child"]).env("UNISIC_UPDATE_TEST_STAGING", &staging);
            if app {
                child.env("UNISIC_UPDATE_TEST_APP", "1");
            }
            child.stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().code()
        };
        // A command's run is no start of the app.
        assert_eq!((run(false), tries(&staging, "0.2.0")), (Some(42), 0));
        assert_eq!([run(true), run(true)], [Some(42); 2]);
        assert!(!given_up(&staging, "0.2.0"));
        assert_eq!([run(true), run(true), run(false)], [Some(42), Some(7), Some(7)]);
        assert!(given_up(&staging, "0.2.0"));
        // The next version starts with a clean slate.
        staged(&staging, "0.3.0", "#!/bin/sh\nexit 43\n");
        assert_eq!((run(true), tries(&staging, "0.3.0"), given_up(&staging, "0.2.0")), (Some(43), 1, false));
        let _ = fs::remove_dir_all(staging);
    }

    /// A menu entry can name the staged binary itself: a restart and the commands that are
    /// kept still go to the one that staged it.
    #[cfg(unix)]
    #[test]
    fn a_staged_copy_knows_the_binary_that_staged_it() {
        let staging = scratch("launcher");
        let exe = staged(&staging, "0.2.0", "#!/bin/sh\n");
        let mut found = install(Kind::System, exe.to_str().unwrap(), false);
        found.staging = staging.clone();
        assert_eq!(found.restart_exe(), Path::new("/bin/sh"));
        write_pointer(&staging, "0.2.0", &exe, &staging.join("moved")).unwrap();
        assert_eq!(found.restart_exe(), exe);
        found.exe = "/usr/bin/env".into();
        assert_eq!(found.restart_exe(), Path::new("/usr/bin/env"));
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
    fn the_shell_starts_the_app_only_when_systemd_run_could_not() {
        let dir = scratch("restart-fallback");
        let sh = |script: &str| {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", script]).current_dir(&dir);
            cmd
        };
        assert!(started(Some(sh("exit 0")), sh("touch twice")));
        assert!(started(Some(sh("exit 1")), sh("touch failed")));
        assert!(started(Some(Command::new("/nowhere/systemd-run")), sh("touch missing")));
        assert!(!started(None, Command::new("/nowhere/sh")));
        let there = |name: &str| dir.join(name).exists();
        for _ in 0..200 {
            if there("failed") && there("missing") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(there("failed") && there("missing") && !there("twice"));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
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

        // What an update cut short left goes; a file of the user's does not.
        let (left, own) = (dir.join("unisic-gpui-0.1.9-x86_64.AppImage.part"), dir.join("notes.part"));
        fs::write(&left, "").unwrap();
        fs::write(&own, "").unwrap();
        let part = download(&install, &asset(name, &body, &body), &progress).unwrap();
        assert_eq!(part, dir.join(format!("{name}.part")));
        assert_eq!((left.exists(), own.exists(), target.exists()), (false, true, true));
        fs::remove_file(own).unwrap();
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

    #[cfg(all(unix, not(target_os = "macos")))]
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
        fs::write(install.staging.join("unisic-gpui-0.1.5-x86_64.AppImage"), "").unwrap();
        fs::write(install.staging.join(TRIES), "0.2.0\n3\n").unwrap();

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

    #[cfg(target_os = "macos")]
    #[test]
    fn a_checked_download_swaps_the_bundle_in_one_step() {
        let dir = scratch("bundle");
        let bundle = dir.join("Unisic.app");
        let exe = bundle.join("Contents/MacOS/unisic-gpui");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"old app").unwrap();
        let mut install = install(Kind::System, exe.to_str().unwrap(), false);
        install.bundle = bundle_of(&exe);
        assert!(install.can_self_update());
        let (name, progress) = ("unisic-gpui-0.2.0-macos-arm64.zip", AtomicU32::new(0));
        let zip = test_zip(b"Unisic.app/Contents/MacOS/unisic-gpui");

        let part = download(&install, &asset(name, &zip, &zip), &progress).unwrap();
        assert_eq!(part, dir.join(format!("{name}.part")));
        swap_bundle(&part, &bundle, name).unwrap();
        // The stand-in's binary is empty and executable; the old tree is gone.
        assert_eq!((fs::read(&exe).unwrap().len(), mode(&exe) & 0o111 != 0), (0, true));
        let left: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["Unisic.app"]);

        // A package that does not unpack leaves the bundle as it was.
        fs::write(&exe, b"kept").unwrap();
        let part = download(&install, &asset(name, b"not a zip", b"not a zip"), &progress).unwrap();
        assert_eq!(swap_bundle(&part, &bundle, name).unwrap_err(), "Update failed: could not unpack the new version");
        assert_eq!(fs::read(&exe).unwrap(), b"kept");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_dry_run_unpacks_a_stand_in_and_leaves_the_staging_folder_as_it_was() {
        let staging = scratch("dryrun").join("updates");
        if cfg!(unix) {
            let exe = if cfg!(target_os = "macos") { "Unisic.app/Contents/MacOS/unisic-gpui" } else { "squashfs-root/AppRun" };
            assert_eq!(verify(&staging), Ok(format!("{exe} unpacked, pointer replaced, in {}", staging.display())));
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
