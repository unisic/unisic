// One instance per user, after unisic/src/main.cpp: a local socket named after the UID
// alone (session variables differ between a terminal, a .desktop launch and autostart,
// and would give each its own "single" instance). A second launch hands its command to
// the first and exits.

use crate::{APP_ID, Action, Event};
use std::path::PathBuf;

/// What a launch asks for, and the one line it crosses the socket as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// No arguments: show the window.
    Show,
    /// `--tray-only`: start in the tray; a running instance does nothing.
    Tray,
    /// A capture flag or `--hotkey <id>`.
    Run(Action),
}

impl Command {
    /// Reads the arguments the shell owns. `Ok(None)` is not ours: a one-shot
    /// `--output` capture or something `main` parses itself.
    pub fn parse(args: &[String]) -> Result<Option<Command>, String> {
        if args.iter().any(|a| a == "--output") {
            return Ok(None);
        }
        let has = |flag: &str| args.iter().any(|a| a == flag);
        // The recording flags pick a source among the capture ones: --gif alone is a GIF of a region.
        let (gif, video) = (has("--gif"), has("--record"));
        let mut command = None;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let next = match arg.as_str() {
                "--fullscreen" => Command::Run(Action::CaptureFullscreen),
                "--region" => Command::Run(Action::CaptureRegion),
                "--window" => Command::Run(Action::CaptureWindow),
                "--scroll" => Command::Run(Action::CaptureScroll),
                // The original's name for the screen under the cursor.
                "--monitor" => Command::Run(Action::CaptureScreen),
                "--recapture" => Command::Run(Action::Recapture),
                "--measure" => Command::Run(Action::Measure),
                "--gif" | "--record" => continue,
                "--tray-only" => Command::Tray,
                "--hotkey" => {
                    let id = args.next().ok_or("--hotkey needs an action id")?;
                    let action = Action::from_id(id).filter(|a| Action::HOTKEYS.contains(a) || *a == Action::StopRecording);
                    Command::Run(action.ok_or_else(|| format!("--hotkey: no action {id:?}"))?)
                }
                _ => return Ok(None),
            };
            if command.replace(next).is_some() {
                return Err("one action per launch".into());
            }
        }
        let source = command.map(|c| match c {
            Command::Run(action) => action,
            _ => Action::Show,
        });
        Ok(Some(match (gif, video, source) {
            (true, true, _) => return Err("pick one of --gif and --record".into()),
            (false, false, _) => command.unwrap_or(Command::Show),
            (true, _, None | Some(Action::CaptureRegion)) => Command::Run(Action::RecordGif),
            (true, _, Some(Action::CaptureFullscreen)) => Command::Run(Action::GifScreen),
            (_, true, None | Some(Action::CaptureRegion)) => Command::Run(Action::RecordVideo),
            (_, true, Some(Action::CaptureFullscreen)) => Command::Run(Action::RecordScreen),
            (_, true, Some(Action::CaptureWindow)) => Command::Run(Action::RecordWindow),
            _ => return Err("--gif records a region or the full screen, --record also a window".into()),
        }))
    }

    fn wire(self) -> String {
        match self {
            Command::Show => "show".into(),
            Command::Tray => "tray".into(),
            Command::Run(action) => format!("run {}", action.id()),
        }
    }

    fn from_wire(line: &str) -> Option<Command> {
        match line.trim() {
            "show" => Some(Command::Show),
            "tray" => Some(Command::Tray),
            other => other.strip_prefix("run ").and_then(Action::from_id).map(Command::Run),
        }
    }

    /// What the running instance does with it.
    fn event(self) -> Option<Event> {
        match self {
            Command::Show => Some(Event::Action(Action::Show)),
            // Autostart found us running: never raise the window for it.
            Command::Tray => None,
            Command::Run(action) => Some(Event::Action(action)),
        }
    }
}

pub enum Start {
    /// We are the instance. Keep the guard until exit: dropping it removes the socket.
    Primary(Guard),
    /// A running instance took the command; exit with this code.
    Forwarded(i32),
}

/// `app.unisic.UnisicGpui.<uid>`. UNISIC_GPUI_INSTANCE=<name> appends a suffix, so a
/// test run neither reaches nor blocks the instance the user has open.
fn name() -> String {
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() }.to_string();
    #[cfg(not(unix))]
    let uid = std::env::var("USERNAME").unwrap_or_default();
    match std::env::var("UNISIC_GPUI_INSTANCE") {
        Ok(suffix) if !suffix.is_empty() => format!("{APP_ID}.{uid}.{suffix}"),
        _ => format!("{APP_ID}.{uid}"),
    }
}

pub fn socket_path() -> PathBuf {
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir).join(name())
}

pub struct Guard(Option<PathBuf>);

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(unix)]
pub fn start(command: Command) -> Start {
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
        peer.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        writeln!(peer, "{}", command.wire()).ok()?;
        let mut reply = String::new();
        BufReader::new(&peer).read_line(&mut reply).ok()?;
        Some(if reply.trim() == "ok" { 0 } else { 1 })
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
            eprintln!("unisic-gpui: single instance socket {}: {e}", path.display());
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
            let command = Command::from_wire(&line);
            if let Some(event) = command.and_then(Command::event) {
                crate::send(event);
            }
            let _ = writeln!(&peer, "{}", if command.is_some() { "ok" } else { "unknown" });
        }
    });
    Start::Primary(Guard(Some(path)))
}

// shortcut: no single instance on Windows (it needs a named pipe and a mutex), so a
// second launch opens a second window there; port it with the Windows hotkey backend.
#[cfg(not(unix))]
pub fn start(_command: Command) -> Start {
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
                    crate::send(Event::Action(Action::Quit));
                }
            }
        });
    }
}

#[cfg(not(unix))]
pub fn quit_on_signals() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<Command>, String> {
        Command::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn commands_parse_and_cross_the_wire() {
        assert_eq!(parse(&[]), Ok(Some(Command::Show)));
        assert_eq!(parse(&["--tray-only"]), Ok(Some(Command::Tray)));
        assert_eq!(parse(&["--region"]), Ok(Some(Command::Run(Action::CaptureRegion))));
        assert_eq!(parse(&["--measure"]), Ok(Some(Command::Run(Action::Measure))));
        assert_eq!(parse(&["--hotkey", "copy-last"]), Ok(Some(Command::Run(Action::CopyLast))));
        // The one-shot capture and unknown flags stay with main.
        assert_eq!(parse(&["--region", "--output", "a.png"]), Ok(None));
        assert_eq!(parse(&["--area"]), Ok(None));
        assert!(parse(&["--hotkey"]).is_err());
        assert!(parse(&["--hotkey", "quit"]).is_err());
        assert!(parse(&["--region", "--window"]).is_err());
        // Without --output a recording flag starts that recording in the app.
        assert_eq!(parse(&["--gif"]), Ok(Some(Command::Run(Action::RecordGif))));
        assert_eq!(parse(&["--region", "--gif"]), Ok(Some(Command::Run(Action::RecordGif))));
        assert_eq!(parse(&["--gif", "--fullscreen"]), Ok(Some(Command::Run(Action::GifScreen))));
        assert_eq!(parse(&["--record"]), Ok(Some(Command::Run(Action::RecordVideo))));
        assert_eq!(parse(&["--record", "--fullscreen"]), Ok(Some(Command::Run(Action::RecordScreen))));
        assert_eq!(parse(&["--record", "--window"]), Ok(Some(Command::Run(Action::RecordWindow))));
        assert!(parse(&["--gif", "--window"]).is_err());
        assert!(parse(&["--gif", "--record"]).is_err());
        assert!(parse(&["--gif", "--tray-only"]).is_err());
        assert_eq!(parse(&["--hotkey", "stop-recording"]), Ok(Some(Command::Run(Action::StopRecording))));
        for c in [Command::Show, Command::Tray, Command::Run(Action::CaptureScroll)] {
            assert_eq!(Command::from_wire(&c.wire()), Some(c));
        }
        assert_eq!(Command::from_wire("run bogus"), None);
        assert_eq!(Command::from_wire(""), None);
    }
}
