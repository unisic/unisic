// Takes the place of an older Unisic on Linux at the start of a release build: the C++
// version, whose names this app has now, and the builds up to 0.9.0-beta, which had names
// of their own. Closes a running one, moves the beta's login entry to ours (the C++
// version's has our name: `autostart::refresh_if_stale`) and stops the C++ version's own
// updater. The menu entry is `unisic_capture::ensure_desktop_file`'s, the desktop's
// shortcuts are `binder::adopt`'s. A package stays installed: removing that is the user's
// or the package manager's. On Windows the installer does all of this
// (packaging/windows/unisic.nsi); on macOS only the beta's login item is left to take
// (`autostart::adopt_beta`).
//
// What is on disk decides each time, so a start with nothing left to take changes nothing.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The login entries under other names than ours: the beta's, and the C++ version's first one.
const LOGIN: [&str; 2] = ["app.unisic.UnisicGpui.desktop", "org.unisic.Unisic.desktop"];
/// Turned on by website/static/install.sh: installs the C++ version again every day.
const TIMER: &str = "unisic-update.timer";

/// What `run` found, told once the tray is up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Found {
    Replaced,
    /// It records or uploads: closing it would lose that file.
    Busy,
}

static FOUND: OnceLock<Found> = OnceLock::new();

pub(crate) fn found() -> Option<Found> {
    FOUND.get().copied()
}

/// Whether this run stands in for an older one: an installed release build, not a test run
/// on files of its own. A Flatpak sees neither its process nor its files.
pub fn wanted() -> bool {
    cfg!(target_os = "linux")
        && !cfg!(debug_assertions)
        && !crate::autostart::sandboxed()
        && ["UNISIC_CONFIG", "UNISIC_INSTANCE"].iter().all(|name| std::env::var_os(name).is_none())
        && crate::desktop_enabled("replace")
}

/// Before the shared settings are read: the older one writes them out as it quits.
#[cfg(target_os = "linux")]
pub fn run() {
    // With this app already up, an older one started by hand since then stays.
    if !wanted() || std::os::unix::net::UnixStream::connect(crate::instance::socket_path()).is_ok() {
        return;
    }
    let closed = older().map(|(socket, program)| close(&socket, program));
    let Some(config) = dirs::config_dir() else { return };
    let moved = take_login(&config.join("autostart"), || crate::autostart::set(true)).unwrap_or_else(|e| {
        eprintln!("unisic: the old version's login entry: {e}");
        false
    });
    stop_timer(&config, &mut crate::binder::run_tool);
    let found = match closed {
        _ if closed.contains(&Closed::Busy) => Some(Found::Busy),
        _ => (moved || closed.contains(&Closed::Yes)).then_some(Found::Replaced),
    };
    if let Some(found) = found {
        let _ = FOUND.set(found);
    }
}

#[derive(Debug, PartialEq)]
enum Closed {
    Yes,
    No,
    Busy,
}

/// The single-instance socket and the program of the C++ version (a QLocalServer's file, in
/// Qt's temp folder) and of the beta.
#[cfg(target_os = "linux")]
fn older() -> [(PathBuf, &'static str); 2] {
    let uid = unsafe { libc::getuid() };
    [(std::env::temp_dir().join(format!("{}.{uid}", crate::APP_ID)), "unisic"), (beta_socket(), "unisic-gpui")]
}

#[cfg(target_os = "linux")]
fn beta_socket() -> PathBuf {
    let uid = unsafe { libc::getuid() };
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir).join(format!("{}.{uid}", unisic_capture::BETA_ID))
}

#[cfg(target_os = "linux")]
pub(crate) fn beta_runs() -> bool {
    std::os::unix::net::UnixStream::connect(beta_socket()).is_ok()
}

/// The process that answers on `socket`, when it is this user's.
#[cfg(target_os = "linux")]
fn peer(socket: &Path) -> Option<i32> {
    use std::os::fd::AsRawFd;
    let peer = std::os::unix::net::UnixStream::connect(socket).ok()?;
    let mut who = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `who` is a ucred of `size` bytes and the socket is open for the call.
    let done = unsafe { libc::getsockopt(peer.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut who).cast(), &mut size) };
    (done == 0 && who.uid == unsafe { libc::getuid() } && who.pid > 1).then_some(who.pid)
}

/// Asks an older one to quit, as a session's end does. Found through its single-instance
/// socket, never by name, and never killed: what does not quit in time runs on.
#[cfg(target_os = "linux")]
fn close(socket: &Path, program: &str) -> Closed {
    let Some(pid) = peer(socket) else { return Closed::No };
    let proc = PathBuf::from(format!("/proc/{pid}"));
    if !fs::read_link(proc.join("exe")).is_ok_and(|exe| runs_from(&exe, program)) {
        return Closed::No;
    }
    if works(&proc) {
        return Closed::Busy;
    }
    // SAFETY: a plain signal to a process of this user, checked just above.
    if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
        return Closed::No;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if !fs::read_link(proc.join("exe")).is_ok_and(|exe| runs_from(&exe, program)) {
            return Closed::Yes;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    eprintln!("unisic: the old Unisic ({pid}) did not quit");
    Closed::No
}

/// /usr/bin/<program> or an AppImage's mount, also " (deleted)" after a package update.
fn runs_from(exe: &Path, program: &str) -> bool {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    name.strip_suffix(" (deleted)").unwrap_or(&name) == program
}

/// Its ffmpeg (a recording, a conversion, the replay) or curl (an upload) runs. It drops
/// an unfinished recording when it quits.
fn works(proc: &Path) -> bool {
    let tasks = fs::read_dir(proc.join("task")).into_iter().flatten().flatten();
    let children = tasks.filter_map(|task| fs::read_to_string(task.path().join("children")).ok());
    let pids: Vec<String> = children.flat_map(|line| line.split_whitespace().map(str::to_owned).collect::<Vec<_>>()).collect();
    pids.iter().any(|pid| fs::read_to_string(proc.with_file_name(pid).join("comm")).is_ok_and(|name| matches!(name.trim(), "ffmpeg" | "curl")))
}

/// Whether login started an older one and now starts this app. Ours is written first:
/// when that fails, theirs stays.
fn take_login(dir: &Path, enable: impl FnOnce() -> io::Result<()>) -> io::Result<bool> {
    let theirs: Vec<PathBuf> = LOGIN.iter().map(|name| dir.join(name)).filter(|path| path.is_file()).collect();
    let on = theirs.iter().any(|path| fs::read_to_string(path).is_ok_and(|text| !switched_off(&text)));
    if on {
        enable()?;
    }
    for path in &theirs {
        fs::remove_file(path)?;
    }
    Ok(on)
}

/// A desktop's own autostart settings leave the file and turn it off inside.
pub(crate) fn switched_off(entry: &str) -> bool {
    entry.lines().any(|line| matches!(line.replace(' ', "").to_lowercase().as_str(), "hidden=true" | "x-gnome-autostart-enabled=false"))
}

fn stop_timer(config: &Path, run: &mut dyn FnMut(&str, &[&str]) -> Option<String>) {
    let on = fs::symlink_metadata(config.join("systemd/user/timers.target.wants").join(TIMER)).is_ok();
    if on && run("systemctl", &["--user", "disable", "--now", TIMER]).is_none() {
        eprintln!("unisic: could not turn {TIMER} off");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-replace-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_the_older_ones_program_is_closed() {
        for exe in ["/usr/bin/unisic", "/usr/bin/unisic (deleted)", "/tmp/.mount_UnisicAb/usr/bin/unisic"] {
            assert!(runs_from(Path::new(exe), "unisic") && !runs_from(Path::new(exe), "unisic-gpui"), "{exe}");
        }
        for exe in ["/usr/bin/unisic-gpui", "/home/a/unisic/bash", "/tmp/.mount_unisic_x/usr/bin/unisic-gpui (deleted)", "/"] {
            assert!(!runs_from(Path::new(exe), "unisic"), "{exe}");
        }
    }

    #[test]
    fn neither_older_socket_is_ours() {
        let ours = crate::instance::socket_path();
        assert!(older().iter().all(|(socket, _)| socket.file_name() != ours.file_name()));
    }

    #[test]
    fn a_running_ffmpeg_or_upload_keeps_it_open() {
        let root = temp("works");
        let task = root.join("7/task/9");
        fs::create_dir_all(&task).unwrap();
        for (pid, name) in [("20", "wl-copy\n"), ("21", "ffmpeg\n")] {
            fs::create_dir_all(root.join(pid)).unwrap();
            fs::write(root.join(pid).join("comm"), name).unwrap();
        }
        fs::write(task.join("children"), "20 ").unwrap();
        assert!(!works(&root.join("7")));
        fs::write(task.join("children"), "20 21 ").unwrap();
        assert!(works(&root.join("7")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_login_entry_moves_once_and_an_off_one_only_goes() {
        let dir = temp("login");
        let theirs = dir.join(LOGIN[0]);
        assert!(!take_login(&dir, || panic!("nothing to take")).unwrap());
        fs::write(&theirs, "[Desktop Entry]\nExec=unisic --tray-only\nX-GNOME-Autostart-enabled=true\n").unwrap();
        assert!(take_login(&dir, || Err(io::Error::other("full"))).is_err());
        assert!(theirs.exists());
        assert!(take_login(&dir, || Ok(())).unwrap());
        assert!(!theirs.exists());
        assert!(!take_login(&dir, || panic!("already taken")).unwrap());
        for off in ["Hidden=true", "X-GNOME-Autostart-enabled = false"] {
            fs::write(dir.join(LOGIN[1]), format!("[Desktop Entry]\n{off}\n")).unwrap();
            assert!(!take_login(&dir, || panic!("it was off")).unwrap());
            assert!(!dir.join(LOGIN[1]).exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_updater_is_turned_off_only_where_it_is_on() {
        let config = temp("timer");
        stop_timer(&config, &mut |_, _| panic!("no timer here"));
        let wants = config.join("systemd/user/timers.target.wants");
        fs::create_dir_all(&wants).unwrap();
        // systemd's link; what it points at need not exist.
        std::os::unix::fs::symlink("/nonexistent", wants.join(TIMER)).unwrap();
        let mut calls = Vec::new();
        stop_timer(&config, &mut |program, args| {
            calls.push(format!("{program} {}", args.join(" ")));
            Some(String::new())
        });
        assert_eq!(calls, ["systemctl --user disable --now unisic-update.timer"]);
        let _ = fs::remove_dir_all(config);
    }
}
