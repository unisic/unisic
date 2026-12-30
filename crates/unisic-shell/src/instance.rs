// One instance per user, after unisic/src/main.cpp: a local socket named after the UID
// alone (session variables differ between a terminal, a .desktop launch and autostart,
// and would give each its own "single" instance). A second launch hands its command to
// the first and exits. On Windows the socket is a named pipe, in instance/windows.rs.

#[cfg(windows)]
mod windows;

use crate::{APP_ID, Action, Event};
use unisic_upload::funic::{Link, connect_host};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

/// A capture or region pick in flight in this instance. A `--output` launch captures in
/// its own process, so it asks first and is refused meanwhile, as the original's instance
/// refuses a handed-over `--output` with "Another capture is already active".
pub static CAPTURING: AtomicBool = AtomicBool::new(false);

/// What a launch asks for, and the one line it crosses the socket as. main.rs reads it
/// off the command line.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// No arguments: show the window.
    Show,
    /// `--tray-only`: start in the tray; a running instance does nothing.
    Tray,
    /// A capture flag, `--gif` or `--hotkey <id>`.
    Run(Run),
    /// A unisic://theme/<id> link of the theme gallery, by the theme's id there.
    Theme(String),
    /// A unisic://copy/… or unisic://edit/… link on the page of a Funic file.
    File(Link),
    /// A unisic://connect/<host> link in the panel of a Funic server.
    Connect(String),
}

/// An action a launch runs, with what came along on the command line.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub action: Action,
    /// From `--hotkey`: runs as a key press would.
    pub hotkey: bool,
    /// `--screen NAME`, for `Action::CaptureMonitor`.
    pub screen: Option<String>,
    /// `--delay` for this one capture, 0 to 60 000 ms.
    pub delay_ms: Option<u32>,
}

impl Run {
    pub fn new(action: Action) -> Run {
        Run { action, hotkey: false, screen: None, delay_ms: None }
    }

    /// A press of a global shortcut, which goes through dispatchHotkey as `--hotkey` does.
    pub fn hotkey(action: Action) -> Run {
        Run { hotkey: true, ..Run::new(action) }
    }
}

/// The longest `--delay`, as setNextCaptureDelayMs bounds it.
pub const MAX_DELAY_MS: u32 = 60_000;

impl Command {
    fn wire(&self) -> String {
        match self {
            Command::Show => "show".into(),
            Command::Tray => "tray".into(),
            Command::Theme(id) => format!("theme {id}"),
            Command::File(link) => format!("file {link}"),
            Command::Connect(host) => format!("connect {host}"),
            Command::Run(run) => {
                let mut line = format!("{} {}", if run.hotkey { "hotkey" } else { "run" }, run.action.id());
                if let Some(ms) = run.delay_ms {
                    line += &format!(" delay={ms}");
                }
                // Last, so a name with spaces in it arrives whole.
                if let Some(name) = &run.screen {
                    line += &format!(" name={name}");
                }
                line
            }
        }
    }

    fn from_wire(line: &str) -> Option<Command> {
        let line = line.trim_end_matches(['\r', '\n']);
        match line {
            "show" => return Some(Command::Show),
            "tray" => return Some(Command::Tray),
            _ => {}
        }
        let (verb, rest) = line.split_once(' ')?;
        if verb == "theme" {
            return unisic_settings::themes::shared_id(rest).then(|| Command::Theme(rest.into()));
        }
        if verb == "file" {
            return Link::parse(rest).map(Command::File);
        }
        if verb == "connect" {
            return connect_host(&format!("connect/{rest}")).map(Command::Connect);
        }
        let hotkey = match verb {
            "run" => false,
            "hotkey" => true,
            _ => return None,
        };
        let (rest, screen) = match rest.split_once(" name=") {
            Some((rest, name)) if !name.is_empty() => (rest, Some(name.to_string())),
            Some(_) => return None,
            None => (rest, None),
        };
        let mut parts = rest.split(' ');
        let mut run = Run { screen, hotkey, ..Run::new(Action::from_id(parts.next()?)?) };
        for part in parts {
            run.delay_ms = Some(part.strip_prefix("delay=")?.parse().ok().filter(|ms| *ms <= MAX_DELAY_MS)?);
        }
        Some(Command::Run(run))
    }

    /// What the running instance does with it.
    fn event(self) -> Option<Event> {
        match self {
            Command::Show => Some(Event::Action(Action::Show)),
            // Autostart found us running: never raise the window for it.
            Command::Tray => None,
            Command::Run(run) => Some(Event::Run(run)),
            Command::Theme(id) => Some(Event::Theme(id)),
            Command::File(link) => Some(Event::File(link)),
            Command::Connect(host) => Some(Event::Connect(host)),
        }
    }
}

/// What the instance answers a line from a launch with: "busy" or "idle" to "busy?",
/// else "ok" for a command it took, "unknown" for one it did not.
fn reply(line: &str) -> &'static str {
    if line.trim_end() == "busy?" {
        return if CAPTURING.load(Ordering::Relaxed) { "busy" } else { "idle" };
    }
    let command = Command::from_wire(line);
    let known = command.is_some();
    if let Some(event) = command.and_then(Command::event) {
        crate::send(event);
    }
    if known { "ok" } else { "unknown" }
}

/// Whether the running instance, if any, has a capture in flight.
#[cfg(unix)]
pub fn busy() -> bool {
    use std::io::{BufRead, BufReader, Write};
    let ask = || {
        let mut peer = std::os::unix::net::UnixStream::connect(socket_path()).ok()?;
        peer.set_read_timeout(Some(std::time::Duration::from_secs(2))).ok()?;
        writeln!(peer, "busy?").ok()?;
        let mut answer = String::new();
        BufReader::new(&peer).read_line(&mut answer).ok()?;
        Some(answer.trim() == "busy")
    };
    crate::desktop_enabled("instance") && ask().unwrap_or(false)
}

#[cfg(windows)]
pub fn busy() -> bool {
    crate::desktop_enabled("instance") && windows::ask("busy?".into()).is_some_and(|answer| answer == "busy")
}

#[cfg(not(any(unix, windows)))]
pub fn busy() -> bool {
    false
}

pub enum Start {
    /// We are the instance. Keep the guard until exit: dropping it removes the socket.
    Primary(Guard),
    /// A running instance took the command; exit with this code.
    Forwarded(i32),
}

/// `app.unisic.Unisic.<uid>.sock`, `app.unisic.UnisicDev.<uid>.sock` for a debug build so
/// it runs beside the release one. The C++ version's has no `.sock`: it speaks another
/// protocol, and `replace` has to tell the two apart. UNISIC_INSTANCE=<name>
/// appends a suffix, so a test run neither reaches nor blocks the instance the user has open.
fn name() -> String {
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() }.to_string();
    #[cfg(not(unix))]
    let uid = std::env::var("USERNAME").unwrap_or_default();
    match std::env::var("UNISIC_INSTANCE") {
        Ok(suffix) if !suffix.is_empty() => format!("{APP_ID}.{uid}.sock.{suffix}"),
        _ => format!("{APP_ID}.{uid}.sock"),
    }
}

pub fn socket_path() -> PathBuf {
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir).join(name())
}

/// The socket's path on Unix; on Windows the event that ends the pipe's thread.
pub struct Guard(Option<PathBuf>, #[cfg(windows)] usize);

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
        #[cfg(windows)]
        windows::stop(self.1);
    }
}

#[cfg(unix)]
pub fn start(command: &Command) -> Start {
    use std::{
        io::{BufRead, BufReader, Write},
        os::{fd::AsRawFd, unix::net::{UnixListener, UnixStream}},
        time::{Duration, Instant},
    };

    if !crate::desktop_enabled("instance") {
        return Start::Primary(Guard(None));
    }
    let path = socket_path();
    // The lock comes before the probe: two near-simultaneous launches (autostart plus
    // a hotkey's `--region`) would otherwise both find no peer, and the second's unlink
    // of the "stale" socket would take the name the first just bound.
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(format!("{}.lock", path.display()));
    if let Ok(lock) = &lock {
        // flock dies with its process, so a crash mid-start cannot wedge later launches;
        // a broken runtime dir degrades to the unserialized behaviour.
        let deadline = Instant::now() + Duration::from_secs(2);
        while unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    let handoff = || {
        let mut peer = UnixStream::connect(&path).ok()?;
        // Connected: someone listens. Silence from here on is a busy instance, not a dead
        // one, and its socket is never taken over.
        if peer.set_read_timeout(Some(Duration::from_secs(2))).is_err() || writeln!(peer, "{}", command.wire()).is_err() {
            return Some(1);
        }
        let mut reply = String::new();
        match BufReader::new(&peer).read_line(&mut reply) {
            Ok(0) => Some(1),
            Ok(_) => Some(if reply.trim() == "ok" { 0 } else { 1 }),
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock => Some(1),
            Err(_) => None,
        }
    };
    if let Some(code) = handoff() {
        return Start::Forwarded(code);
    }
    // No peer answered, so a socket still there is a stale one from a crash.
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(e) => {
            // A peer that got past the lock may hold the name by now: hand off rather
            // than run as a duplicate with duplicate hotkey registrations.
            if let Some(code) = handoff() {
                return Start::Forwarded(code);
            }
            eprintln!("unisic: single instance socket {}: {e}", path.display());
            return Start::Primary(Guard(None));
        }
    };
    drop(lock);
    std::thread::spawn(move || {
        for peer in listener.incoming().flatten() {
            // A peer that connects and says nothing must not stall the next launch.
            let _ = peer.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            let _ = BufReader::new(&peer).read_line(&mut line);
            let _ = writeln!(&peer, "{}", reply(&line));
        }
    });
    Start::Primary(Guard(Some(path)))
}

#[cfg(windows)]
pub fn start(command: &Command) -> Start {
    windows::start(command)
}

#[cfg(not(any(unix, windows)))]
pub fn start(_command: &Command) -> Start {
    Start::Primary(Guard(None))
}

/// SIGINT, SIGTERM and SIGHUP quit through the app, so destructors run: the socket is
/// removed, the tray icon and the shortcut registrations go away with the connection.
/// Call first thing in `main`: the mask is inherited only by threads started later.
#[cfg(unix)]
pub fn quit_on_signals() {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::sigaddset(&mut set, signal);
        }
        // Blocked everywhere and collected by one thread: no handler, so nothing runs
        // in signal context. Children are unaffected, std resets their mask on spawn.
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        std::thread::spawn(move || {
            let mut signal = 0;
            loop {
                if libc::sigwait(&set, &mut signal) == 0 {
                    unisic_log::set_quit_reason(&signal_reason(signal));
                    crate::send(Event::Action(Action::Quit));
                }
            }
        });
    }
}

/// Ctrl+C, Ctrl+Break and closing the console arrive on a thread the system starts for
/// the handler; the quit is queued from there and the app thread tears down as on Linux.
#[cfg(windows)]
pub fn quit_on_signals() {
    use windows_sys::Win32::System::{Console::{CTRL_CLOSE_EVENT, SetConsoleCtrlHandler}, Threading::Sleep};
    unsafe extern "system" fn on(kind: u32) -> i32 {
        unisic_log::set_quit_reason(&console_reason(kind));
        crate::send(Event::Action(Action::Quit));
        // The process is killed as soon as a close handler returns: wait out the
        // system's grace period so the app can finish. main returning ends this thread.
        if kind == CTRL_CLOSE_EVENT {
            unsafe { Sleep(5000) };
        }
        1
    }
    unsafe { SetConsoleCtrlHandler(Some(on), 1) };
}

#[cfg(not(any(unix, windows)))]
pub fn quit_on_signals() {}

/// The log's clean exit reason for a console control event (CTRL_C_EVENT is 0,
/// CTRL_BREAK_EVENT 1, CTRL_CLOSE_EVENT 2), as the original's.
#[cfg_attr(not(windows), allow(dead_code))]
fn console_reason(kind: u32) -> String {
    format!("console {}", ["CTRL_C", "CTRL_BREAK", "CTRL_CLOSE"].get(kind as usize).unwrap_or(&"other"))
}

/// The log's clean exit reason for a signal, as the original's.
#[cfg_attr(not(unix), allow(dead_code))]
fn signal_reason(n: i32) -> String {
    #[cfg(unix)]
    let name = match n {
        libc::SIGTERM => "SIGTERM",
        libc::SIGINT => "SIGINT",
        libc::SIGHUP => "SIGHUP",
        _ => "other",
    };
    #[cfg(not(unix))]
    let name = "other";
    format!("signal {n} ({name})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_cross_the_wire() {
        let screen = Run { screen: Some("HDMI A 1".into()), delay_ms: Some(3000), ..Run::new(Action::CaptureMonitor) };
        let hotkey = Run { hotkey: true, ..Run::new(Action::CaptureRegion) };
        for c in [Command::Show, Command::Tray, Command::Run(Run::new(Action::CaptureScroll)), Command::Run(screen), Command::Run(hotkey), Command::Theme("nord-2".into()), Command::File(Link { edit: false, host: "[::1]:3000".into(), name: "a1.mp4".into() }), Command::Connect("img.example.com:8443".into())] {
            assert_eq!(Command::from_wire(&c.wire()), Some(c));
        }
        assert_eq!(Command::from_wire("run recapture delay=500\n"), Some(Command::Run(Run { delay_ms: Some(500), ..Run::new(Action::Recapture) })));
        // A delay past the bound or not a number, an empty name, an unknown verb: refused.
        for bad in ["run recapture delay=60001", "run recapture delay=x", "run capture-monitor name=", "go capture-region", "run", "theme ../x", "theme ", "file copy/a.example/../x.png", "file copy/a.example", "connect a.example/x", "connect "] {
            assert_eq!(Command::from_wire(bad), None, "{bad}");
        }
        assert_eq!(Command::from_wire("run bogus"), None);
        assert_eq!(Command::from_wire(""), None);
    }

    #[test]
    fn the_quit_reason_names_the_signal() {
        assert_eq!(signal_reason(15), if cfg!(unix) { "signal 15 (SIGTERM)" } else { "signal 15 (other)" });
    }

    #[test]
    fn the_quit_reason_names_the_console_event() {
        assert_eq!([0, 1, 2, 5, 6].map(console_reason), ["console CTRL_C", "console CTRL_BREAK", "console CTRL_CLOSE", "console other", "console other"]);
    }

    #[test]
    fn a_debug_build_has_a_socket_of_its_own() {
        let path = socket_path();
        let file = path.file_name().unwrap().to_str().unwrap();
        assert!(file.starts_with(if cfg!(debug_assertions) { "app.unisic.UnisicDev." } else { "app.unisic.Unisic." }) && file.contains(".sock"), "{file}");
    }

    #[test]
    fn a_launch_asking_is_told_whether_a_capture_is_in_flight() {
        assert_eq!(reply("busy?\n"), "idle");
        CAPTURING.store(true, Ordering::Relaxed);
        assert_eq!(reply("busy?\n"), "busy");
        CAPTURING.store(false, Ordering::Relaxed);
        assert_eq!((reply("tray\n"), reply("busy\n")), ("ok", "unknown"));
    }
}
