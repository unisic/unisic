//! The activity log (DiagLog in the original): the last 500 lines of this run in memory,
//! and the same lines in <data>/logs/unisic.log so a crash leaves something to attach.
//! Secrets and the home folder are taken out of a line before it is kept.
//!
//! - `install()` once, in the window process: opens the file and takes in
//!   everything written to stderr, so every crate's `eprintln!` is a log line without
//!   knowing about this crate. Such lines are level W.
//! - `error` for a failure the user should hear about: level C, and `on_error` is told.
//! - `info`, `warn`, `record` for a line of a chosen level.
//! - `recent`, `revision`, `buffered`, `file_path`, `dir` for the log viewer and diagnostics.
//! - `set_quit_reason` before a quit, `mark_clean_exit` on quit.
//! - `previous_run` for how the run before ended: a crash report (a fatal signal, or a
//!   panic that unwound out of `PanicGuard`), a clean exit, or neither.
//!
//! A line is "HH:MM:SS.mmm L text": the level is the char at index 13.

use regex::Regex;
use std::{
    fs::File,
    io::{Seek, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, OnceLock, PoisonError},
};

/// The version this copy reports, with the stamp of a test build in it (build.rs).
pub const VERSION: &str = env!("UNISIC_VERSION");
/// VERSION for the updater to compare: a released prerelease has the time of its commit in
/// it, as a test build has, to tell the test builds before it from those after it.
pub const DATED: &str = env!("UNISIC_VERSION_DATED");
/// The stamp alone (UNISIC_BUILD), "" for any other build.
pub const BUILD: &str = env!("UNISIC_BUILD_STAMP");

const RING_LINES: usize = 500;
const MAX_LINE_CHARS: usize = 1000;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MARKER: &str = "<redacted>";
const CRASH_FILE: &str = "last-crash.log";
/// What a stderr line starts with to be level C. A child process writes it to the same stderr.
const ERROR: &str = "unisic error: ";

pub mod paths;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod crash;
#[cfg(any(windows, test))]
mod crash_win;

#[derive(Default)]
struct Log {
    // The newest line is the last one.
    ring: std::collections::VecDeque<String>,
    revision: u64,
    // The last line without its timestamp, and how often it came again since.
    last: String,
    repeat: usize,
    file: Option<(File, PathBuf)>,
    written: u64,
    quit_reason: String,
}

static LOG: LazyLock<Mutex<Log>> = LazyLock::new(Mutex::default);

fn log() -> std::sync::MutexGuard<'static, Log> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Log {
    fn write(&mut self, bytes: &[u8]) {
        let Some((file, _)) = &mut self.file else { return };
        if self.written + bytes.len() as u64 > MAX_FILE_BYTES {
            let note = b"\n=== log size cap reached, truncating and continuing ===\n";
            if file.set_len(0).is_ok() && file.rewind().is_ok() && file.write_all(note).is_ok() {
                self.written = note.len() as u64;
            }
        }
        if file.write_all(bytes).is_ok() {
            self.written += bytes.len() as u64;
        }
    }

    fn store(&mut self, line: String) {
        self.write(format!("{line}\n").as_bytes());
        if self.ring.len() == RING_LINES {
            self.ring.pop_front();
        }
        self.ring.push_back(line);
        self.revision += 1;
    }

    // A line that only repeats the one before is counted, not kept: a failing loop
    // must not push everything else out of the ring.
    fn record(&mut self, stamp: &str, level: char, tag: &str, text: &str) {
        for part in text.split('\n') {
            let mut body: String = part.chars().take(MAX_LINE_CHARS).collect();
            if body.len() < part.len() {
                body.push_str(" ...[truncated]");
            }
            let key = if tag.is_empty() { format!("{level} {body}") } else { format!("{level} [{tag}] {body}") };
            if key == self.last {
                self.repeat += 1;
                continue;
            }
            if self.repeat > 0 {
                self.store(format!("{stamp} . (previous line repeated {} more times)", self.repeat));
                self.repeat = 0;
            }
            self.store(format!("{stamp} {key}"));
            self.last = key;
        }
    }

    fn recent(&self, max: usize) -> String {
        let skip = self.ring.len().saturating_sub(max);
        self.ring.iter().skip(skip).map(String::as_str).collect::<Vec<_>>().join("\n")
    }

    // unisic.log becomes .1 and that one .2, so the two runs before this one stay.
    fn open(&mut self, dir: &Path, header: &str) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let path = dir.join("unisic.log");
        let (prev, prev2) = (dir.join("unisic.log.1"), dir.join("unisic.log.2"));
        let _ = std::fs::remove_file(&prev2);
        let _ = std::fs::rename(&prev, &prev2);
        let _ = std::fs::rename(&path, &prev);
        let file = owner_only(&path)?;
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        crash::LOG_FD.store(std::os::fd::AsRawFd::as_raw_fd(&file), std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        crash_win::LOG.store(std::os::windows::io::AsRawHandle::as_raw_handle(&file), std::sync::atomic::Ordering::Relaxed);
        self.file = Some((file, path.clone()));
        self.written = 0;
        // What was logged before the file existed goes in first.
        let early: String = self.ring.iter().map(|l| format!("{l}\n")).collect();
        self.write(format!("{header}\n{early}").as_bytes());
        Ok(path)
    }
}

fn owner_only(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// DiagRedact::redact: what must not reach a bug report is replaced, the field's name
/// stays so the line still says what was sent.
pub fn redact(line: &str, home: &str, user: &str) -> String {
    const NAMES: &str = "authorization|proxy-authorization|x-api-key|api[-_]?key|access[-_]?token|refresh[-_]?token|client[-_]?secret|client[-_]?id|token|secret|password|passwd|pwd";
    static RULES: LazyLock<[(Regex, String); 6]> = LazyLock::new(|| {
        let rule = |pattern: String, with: String| (Regex::new(&pattern).expect("a fixed pattern"), with);
        [
            rule(format!(r#"(?i)"?\b({NAMES})\b"?\s*[:=]\s*"([^"]*)""#), format!(r#""${{1}}": "{MARKER}""#)),
            rule(format!(r#"(?i)\b({NAMES})\b(\s*=\s*)([^\s,;&}}"]+)"#), format!("${{1}}${{2}}{MARKER}")),
            // (?m): a header on any line of a multi-line text, not only the last one.
            rule(format!(r"(?im)\b({NAMES})(\s*:\s*).*$"), format!("${{1}}${{2}}{MARKER}")),
            rule(r"(?i)\b(bearer|basic)\s+([A-Za-z0-9._~+/=-]{8,})".into(), format!("${{1}} {MARKER}")),
            rule(r"([a-zA-Z][a-zA-Z0-9+.-]*://)[^/@\s]+@".into(), format!("${{1}}{MARKER}@")),
            rule(r#"([a-zA-Z][a-zA-Z0-9+.-]*://[^\s?]+)\?[^\s"']*"#.into(), format!("${{1}}?{MARKER}")),
        ]
    });
    let mut line = line.to_owned();
    for (rule, with) in RULES.iter() {
        line = rule.replace_all(&line, with.as_str()).into_owned();
    }
    if !home.is_empty() {
        line = line.replace(home, "~");
    }
    if user.len() >= 3 {
        line = line.replace(&format!("/home/{user}"), "~");
    }
    line
}

/// One line of the given level: D, I, W, C or F as Qt's, H for a child's output.
pub fn record(level: char, tag: &str, text: &str) {
    let text = redacted(text);
    let stamp = jiff::Zoned::now().strftime("%H:%M:%S%.3f").to_string();
    log().record(&stamp, level, tag, &text);
    if is_error(level) {
        tell(&text);
    }
}

fn is_error(level: char) -> bool {
    matches!(level, 'C' | 'F')
}

type Listener = Box<dyn Fn(&str) + Send + Sync>;
static ON_ERROR: OnceLock<Listener> = OnceLock::new();

// With the log unlocked: the listener may read it.
fn tell(text: &str) {
    if let Some(listener) = ON_ERROR.get() {
        listener(text.lines().next().unwrap_or_default());
    }
}

/// `listener` gets the first line of every error from now on, on whichever thread logged it,
/// and the newest one logged before this call. One listener for the life of the process.
pub fn on_error(listener: impl Fn(&str) + Send + Sync + 'static) {
    let _ = ON_ERROR.set(Box::new(listener));
    let early = log().ring.iter().rev().find(|line| line.chars().nth(13).is_some_and(is_error)).cloned();
    if let Some(line) = early {
        tell(line.get(15..).unwrap_or_default());
    }
}

/// A failure that cost the user something they asked for: a file not written, a feature
/// that stopped. Not for the network, a wrong setting, or a fallback that worked: the user
/// is told that the log has an error and asked to send it.
pub fn error(text: impl std::fmt::Display) {
    eprintln!("{ERROR}{text}");
}

fn redacted(text: &str) -> String {
    static HOME: LazyLock<(String, String)> = LazyLock::new(|| {
        let home = dirs::home_dir().map(|h| h.display().to_string()).unwrap_or_default();
        (home, std::env::var("USER").unwrap_or_default())
    });
    redact(text, &HOME.0, &HOME.1)
}

pub fn info(text: &str) {
    record('I', "", text);
}

pub fn warn(text: &str) {
    record('W', "", text);
}

/// The newest `max` lines, oldest first, one per line.
pub fn recent(max: usize) -> String {
    log().recent(max)
}

/// Goes up with every line kept, so a viewer knows when to read again.
pub fn revision() -> u64 {
    log().revision
}

pub fn buffered() -> usize {
    log().ring.len()
}

/// The log file of this run; None when none was opened.
pub fn file_path() -> Option<PathBuf> {
    log().file.as_ref().map(|f| f.1.clone())
}

/// The C++ version's own folder and file names: it has quit before `install` turns its log
/// over, and its log ends in the same clean-exit line.
pub fn dir() -> PathBuf {
    paths::data_dir().unwrap_or_default().join("logs")
}

fn now() -> String {
    jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string()
}

/// Opens the log file (not with UNISIC_LOG=0) and starts taking in stderr.
/// For the window process only: a batch mode's stderr is its output.
pub fn install() {
    if std::env::var("UNISIC_LOG").as_deref() != Ok("0") {
        let header = format!("=== unisic {} pid={} started {} ===", VERSION, std::process::id(), now());
        // No file: the log stays in memory and nothing else changes.
        let _ = log().open(&dir(), &header);
    }
    #[cfg(any(unix, windows))]
    capture_stderr();
    let header = format!("unisic {} pid={}", VERSION, std::process::id());
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    crash::install(&dir().join(CRASH_FILE), header.clone());
    #[cfg(windows)]
    crash_win::install(&dir().join(CRASH_FILE), header.clone());
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        let message = info.payload_as_str().unwrap_or("non-text payload").lines().next().unwrap_or_default();
        let at = info.location().map(|l| format!(" at {}:{}", l.file(), l.line())).unwrap_or_default();
        let frames = std::backtrace::Backtrace::force_capture();
        // Straight into the file: a panic that cannot unwind (out of a window procedure on
        // Windows) aborts past every handler before the stderr thread passes the hook's
        // text on. try_lock: the panic may have struck with the log locked.
        if let Ok(mut log) = LOG.try_lock() {
            let stamp = jiff::Zoned::now().strftime("%H:%M:%S%.3f").to_string();
            log.record(&stamp, 'F', "", &redacted(&format!("panic on thread {thread}: {message}{at}\n{frames}")));
            drop(log);
            // A panic on the main thread ends the app: the next start tells about it.
            if thread != "main" {
                tell(&redacted(&message));
            }
        }
        // gpui runs the whole app on the main thread: a panic there ends it, unless caught.
        if thread == "main" {
            let unix = jiff::Timestamp::now().as_second();
            *PANIC.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!(
                "\n=== unisic crash report ===\n{header}\nwhen: unix {unix}\nsignal: panic ({message}{at})\nthread: main\nbacktrace:\n{frames}\n=== end crash report ===\n"
            ));
        }
    }));
    info(&format!("unisic {} started", VERSION));
}

static PANIC: Mutex<Option<String>> = Mutex::new(None);

/// Held by `main` around the app: a panic that unwinds out of it leaves the crash
/// report a fatal signal leaves. One something catches on the way leaves none.
pub struct PanicGuard;

impl Drop for PanicGuard {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let Some(report) = PANIC.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
        // The panic may have struck with the log locked.
        if let Ok(mut log) = LOG.try_lock() {
            log.write(report.as_bytes());
        }
        let _ = owner_only(&dir().join(CRASH_FILE)).and_then(|mut f| f.write_all(report.as_bytes()));
    }
}

/// How the run before this one ended (DiagLog::PreviousRun).
#[derive(Clone, Debug, PartialEq)]
pub enum PreviousRun {
    /// No earlier log.
    Unknown,
    Clean,
    /// The log ends without the clean-exit line: a kill, the OOM killer, a power cut.
    Killed,
    /// A crash report is there; `signal` is its "signal:" line.
    Crashed { signal: String, report: String },
}

/// CrashHandler::devWriteSyntheticReport: the report the signal handler would write for
/// a SIGSEGV here, through the same writer, into `path`, without raising anything.
pub fn synthetic_crash_report(path: &Path) -> std::io::Result<String> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let file = owner_only(path)?;
        let mut frames = [std::ptr::null_mut(); 16];
        // SAFETY: a buffer of the length passed.
        let count = unsafe { libc::backtrace(frames.as_mut_ptr(), 16) }.max(0) as usize;
        crash::report(std::os::fd::AsRawFd::as_raw_fd(&file), libc::SIGSEGV, 0, &frames[..count]);
        std::fs::read_to_string(path)
    }
    #[cfg(windows)]
    {
        crash_win::synthetic(&owner_only(path)?);
        std::fs::read_to_string(path)
    }
    #[cfg(not(any(all(target_os = "linux", target_env = "gnu"), windows)))]
    {
        let _ = path;
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Read once, after `install` turned the last run's log into unisic.log.1.
pub fn previous_run() -> &'static PreviousRun {
    static PREVIOUS: LazyLock<PreviousRun> = LazyLock::new(|| previous_in(&dir()));
    &PREVIOUS
}

// The crash file is kept for the user to attach, so it is read again on every start;
// `previous_run_key` is what keeps one crash from being announced twice. It only speaks
// for the run right before this one: a report older than that run's log (unisic.log.1)
// is stale, and the log's last line decides instead.
fn previous_in(dir: &Path) -> PreviousRun {
    let modified = |name: &str| std::fs::metadata(dir.join(name)).and_then(|m| m.modified()).ok();
    let stale = match (modified(CRASH_FILE), modified("unisic.log.1")) {
        (Some(crash), Some(log)) => crash + std::time::Duration::from_secs(2) < log,
        _ => false,
    };
    if let Some(report) = (!stale).then(|| std::fs::read(dir.join(CRASH_FILE)).ok()).flatten() {
        let report = redacted(&String::from_utf8_lossy(&report));
        let signal = report.lines().find_map(|l| l.strip_prefix("signal: ")).unwrap_or_default().trim().to_owned();
        return PreviousRun::Crashed { signal, report };
    }
    let Ok(log) = std::fs::read(dir.join("unisic.log.1")) else { return PreviousRun::Unknown };
    let tail = String::from_utf8_lossy(&log[log.len().saturating_sub(512)..]);
    if tail.contains("=== clean exit") { PreviousRun::Clean } else { PreviousRun::Killed }
}

/// The last `max` lines of the run before this one (unisic.log.1), from its last 16 KiB,
/// with secrets taken out: what a run that ended without a report was doing.
pub fn previous_tail(max: usize) -> String {
    let Ok(log) = std::fs::read(dir().join("unisic.log.1")) else { return String::new() };
    let text = String::from_utf8_lossy(&log[log.len().saturating_sub(16 * 1024)..]).into_owned();
    let lines: Vec<&str> = text.lines().collect();
    redacted(&lines[lines.len().saturating_sub(max)..].join("\n"))
}

/// The crash notice latch (crashNoticeSeen): keyed on the report, so the same crash is
/// announced once and a new one again. Empty when the last run did not crash.
pub fn previous_run_key() -> String {
    match previous_run() {
        PreviousRun::Crashed { report, .. } => key(report),
        _ => String::new(),
    }
}

// FNV-1a: stable across builds, unlike std's hasher.
fn key(report: &str) -> String {
    let hash = report.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    format!("{hash:x}")
}

/// What asked the app to quit, for the clean-exit line. Call it right before quitting.
pub fn set_quit_reason(reason: &str) {
    log().quit_reason = reason.to_owned();
}

/// The last line of a run that ended on its own: a log without it ended in a crash or a
/// kill. With no reason set, nothing inside the app asked: the session or a kill did.
pub fn mark_clean_exit() {
    let mut log = log();
    let reason = std::mem::take(&mut log.quit_reason);
    let reason = if reason.is_empty() { "external (nothing in the app asked to quit)" } else { &reason };
    log.write(format!("=== clean exit {} reason={reason} ===\n", now()).as_bytes());
    if let Some((file, _)) = &log.file {
        let _ = file.sync_all();
    }
}

// Stderr becomes a pipe; a thread passes what arrives on to the real stderr and keeps it
// as log lines. The thread never writes to the stderr it replaced, or it would feed its own pipe.
#[cfg(unix)]
fn capture_stderr() {
    let Some((from, real)) = redirect_fd(2) else { return };
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    crash::STDERR_FD.store(std::os::fd::AsRawFd::as_raw_fd(&real), std::sync::atomic::Ordering::Relaxed);
    pass_on(from, Some(real));
}

// Replaces `target` with a pipe's write end, returning the pipe's read end and a saved
// duplicate of the original `target`. Both returned descriptors are close-on-exec so
// child processes never inherit the reader (which would prevent EPIPE after exit) or the
// saved descriptor; `target` itself stays inheritable so children never exec with fd 2 closed.
#[cfg(unix)]
fn redirect_fd(target: libc::c_int) -> Option<(File, File)> {
    use std::os::fd::FromRawFd;
    let mut ends = [0; 2];
    // SAFETY: plain descriptor calls on descriptors this function owns; on any failure
    // `target` is left as it was.
    unsafe {
        #[cfg(target_os = "linux")]
        if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return None;
        }
        #[cfg(not(target_os = "linux"))]
        {
            if libc::pipe(ends.as_mut_ptr()) != 0 {
                return None;
            }
            if libc::fcntl(ends[0], libc::F_SETFD, libc::FD_CLOEXEC) < 0 || libc::fcntl(ends[1], libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
                libc::close(ends[0]);
                libc::close(ends[1]);
                return None;
            }
        }
        let real = libc::fcntl(target, libc::F_DUPFD_CLOEXEC, 0 as libc::c_int);
        if real < 0 || libc::dup2(ends[1], target) < 0 {
            if real >= 0 {
                libc::close(real);
            }
            libc::close(ends[0]);
            libc::close(ends[1]);
            return None;
        }
        libc::close(ends[1]);
        Some((File::from_raw_fd(ends[0]), File::from_raw_fd(real)))
    }
}

// The same through SetStdHandle, which every later `eprintln!` reads. A GUI-subsystem
// process has no stderr: then the lines only go to the log.
#[cfg(windows)]
fn capture_stderr() {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, SetStdHandle},
            Pipes::CreatePipe,
        },
    };
    // SAFETY: plain handle calls on handles this function owns; on any failure stderr is
    // left as it was. The real stderr is kept open for the rest of the process.
    let (from, real) = unsafe {
        let real = GetStdHandle(STD_ERROR_HANDLE);
        let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
        if CreatePipe(&mut read, &mut write, std::ptr::null(), 0) == 0 {
            return;
        }
        if SetStdHandle(STD_ERROR_HANDLE, write) == 0 {
            CloseHandle(read);
            CloseHandle(write);
            return;
        }
        let real = (!real.is_null() && real != INVALID_HANDLE_VALUE).then_some(real);
        if let Some(real) = real {
            crash_win::STDERR.store(real, std::sync::atomic::Ordering::Relaxed);
        }
        (File::from_raw_handle(read), real.map(|r| File::from_raw_handle(r)))
    };
    pass_on(from, real);
}

fn level_of(line: &[u8]) -> (char, std::borrow::Cow<'_, str>) {
    match line.strip_prefix(ERROR.as_bytes()) {
        Some(rest) => ('C', String::from_utf8_lossy(rest)),
        None => ('W', String::from_utf8_lossy(line)),
    }
}

fn pass_on(mut from: File, mut real: Option<File>) {
    use std::io::Read;
    let _ = std::thread::Builder::new().name("log-stderr".into()).spawn(move || {
        let mut buf = [0u8; 4096];
        let mut line = Vec::new();
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 {
                break;
            }
            if let Some(real) = &mut real {
                let _ = real.write_all(&buf[..n]);
            }
            for &b in &buf[..n] {
                if b != b'\n' {
                    line.push(b);
                } else if !line.is_empty() {
                    let (level, text) = level_of(&line);
                    record(level, "", &text);
                    line.clear();
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(line: &str) -> String {
        redact(line, "/home/tester", "tester")
    }

    // DiagRedactTest.cpp.
    #[test]
    fn secrets_and_the_home_folder_are_taken_out() {
        assert_eq!(r("saved /home/tester/Pictures/shot.png"), "saved ~/Pictures/shot.png");
        let out = r("headers: Authorization: Client-ID abc123def");
        assert!(!out.contains("abc123def") && out.contains(MARKER) && out.contains("Authorization"), "{out}");
        let out = r(r#"{"client_secret": "s3cr3tvalue", "url": "https://x.test"}"#);
        assert!(!out.contains("s3cr3tvalue") && out.contains("https://x.test"), "{out}");
        assert!(!r("sending Bearer eyJhbGciOiJIUzI1NiJ9").contains("eyJhbGciOiJIUzI1NiJ9"));
        let user = r("ftp://bob:hunter2@files.test/upload");
        assert!(!user.contains("hunter2") && user.contains("files.test"), "{user}");
        let query = r("GET https://api.test/upload?key=abc123&t=9");
        assert!(!query.contains("abc123") && query.contains("https://api.test/upload"), "{query}");
        let plain = "portal ScreenCast: stream 42 ready 2560x1440";
        assert_eq!(r(plain), plain);
        let lines = r("first\nAuthorization: Bearer s3cret\nlast");
        assert!(!lines.contains("s3cret") && lines.contains(MARKER), "{lines}");
        assert_eq!((lines.lines().count(), lines.lines().next(), lines.lines().last()), (3, Some("first"), Some("last")));
        let once = r("Authorization: Bearer abcdefghijkl and /home/tester/x");
        assert_eq!(r(&once), once);
    }

    #[test]
    fn the_ring_keeps_the_newest_lines_and_counts_repeats() {
        let mut log = Log::default();
        log.record("00:00:00.000", 'W', "", "one\ntwo");
        log.record("00:00:00.001", 'W', "", "two");
        log.record("00:00:00.002", 'W', "", "two");
        log.record("00:00:00.003", 'I', "ffmpeg", "three");
        assert_eq!(
            log.recent(500),
            "00:00:00.000 W one\n00:00:00.000 W two\n00:00:00.003 . (previous line repeated 2 more times)\n00:00:00.003 I [ffmpeg] three"
        );
        assert_eq!(log.recent(1), "00:00:00.003 I [ffmpeg] three");
        assert_eq!(log.recent(500).chars().nth(13), Some('W'));
        for i in 0..600 {
            log.record("00:00:01.000", 'D', "", &format!("line {i}"));
        }
        assert_eq!((log.ring.len(), log.revision), (500, 604));
        assert!(log.recent(500).starts_with("00:00:01.000 D line 100\n"));
        log.record("00:00:02.000", 'W', "", &"x".repeat(1200));
        let last = log.ring.back().unwrap();
        assert!(last.ends_with("x ...[truncated]") && last.len() == 15 + 1000 + 15, "{}", last.len());
    }

    #[test]
    fn an_error_is_told_apart_from_other_stderr_lines_and_reaches_the_listener() {
        assert_eq!(level_of(format!("{ERROR}no space left").as_bytes()), ('C', "no space left".into()));
        assert_eq!(level_of(b"unisic-record: nvenc is not there"), ('W', "unisic-record: nvenc is not there".into()));
        let heard = std::sync::Arc::new(Mutex::new(Vec::new()));
        record('C', "", "before anyone listened");
        let to = heard.clone();
        // It reads the log, as the app's does: `tell` with the log locked would hang here.
        on_error(move |text| to.lock().unwrap().push((text.to_string(), buffered() > 0)));
        record('W', "", "a warning");
        record('C', "", "first line\nsecond line");
        let heard: Vec<_> = heard.lock().unwrap().iter().map(|(text, read)| (text.clone(), *read)).collect();
        assert_eq!(heard, [("before anyone listened".into(), true), ("first line".to_string(), true)]);
    }

    #[test]
    fn the_file_takes_earlier_lines_rotates_and_stays_under_its_cap() {
        let dir = std::env::temp_dir().join(format!("unisic-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut log = Log::default();
        log.record("00:00:00.000", 'I', "", "before the file");
        let path = log.open(&dir, "=== first ===").unwrap();
        log.record("00:00:00.001", 'W', "", "after");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "=== first ===\n00:00:00.000 I before the file\n00:00:00.001 W after\n");
        // A second and a third run: the first run's file ends as .2.
        Log::default().open(&dir, "=== second ===").unwrap();
        let mut third = Log::default();
        third.open(&dir, "=== third ===").unwrap();
        assert!(std::fs::read_to_string(dir.join("unisic.log.2")).unwrap().starts_with("=== first ==="));
        assert_eq!(std::fs::read_to_string(dir.join("unisic.log.1")).unwrap(), "=== second ===\n");
        let long = "y".repeat(900);
        for i in 0..3000 {
            third.record("00:00:00.000", 'D', "", &format!("{i} {long}"));
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.len() as u64 <= MAX_FILE_BYTES && text.starts_with("\n=== log size cap reached"), "{}", text.len());
        assert!(text.ends_with(&format!("2999 {long}\n")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_previous_run_is_told_by_its_crash_report_or_its_last_line() {
        let dir = std::env::temp_dir().join(format!("unisic-log-previous-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(previous_in(&dir), PreviousRun::Unknown);
        std::fs::write(dir.join("unisic.log.1"), "=== unisic ===\nlines\n=== clean exit 2026-01-01T00:00:00 reason=quit ===\n").unwrap();
        assert_eq!(previous_in(&dir), PreviousRun::Clean);
        std::fs::write(dir.join("unisic.log.1"), "=== unisic ===\nlines\n").unwrap();
        assert_eq!(previous_in(&dir), PreviousRun::Killed);
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            let file = owner_only(&dir.join(CRASH_FILE)).unwrap();
            let mut frames = [std::ptr::null_mut(); 8];
            // SAFETY: a buffer of the length passed.
            let count = unsafe { libc::backtrace(frames.as_mut_ptr(), 8) } as usize;
            crash::report(std::os::fd::AsRawFd::as_raw_fd(&file), libc::SIGSEGV, 0x10, &frames[..count]);
            let PreviousRun::Crashed { signal, report } = previous_in(&dir) else { panic!("{:?}", previous_in(&dir)) };
            assert_eq!(signal, "11 SIGSEGV (invalid memory access)");
            assert!(report.contains("fault address: 0x10\n") && report.trim_end().ends_with("=== end crash report ==="), "{report}");
            assert!(report.lines().count() > 8, "no frames: {report}");
        }
        // A report from before the previous run's log speaks for an older run.
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::write(dir.join(CRASH_FILE), "signal: 11\n").unwrap();
        std::fs::File::options().write(true).open(dir.join(CRASH_FILE)).unwrap().set_modified(old).unwrap();
        assert_eq!(previous_in(&dir), PreviousRun::Killed);
        assert_eq!(key("a crash"), key("a crash"));
        assert_ne!(key("a crash"), key("another crash"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_stderr_pipe_and_saved_descriptor_are_close_on_exec() {
        use std::io::Read;
        use std::os::fd::{AsRawFd, FromRawFd};
        let mut dummy = [0; 2];
        assert_eq!(unsafe { libc::pipe(dummy.as_mut_ptr()) }, 0);
        let _sink = unsafe { File::from_raw_fd(dummy[0]) };
        let mut target = unsafe { File::from_raw_fd(dummy[1]) };
        let (mut from, real) = redirect_fd(target.as_raw_fd()).expect("redirected");
        let cloexec = |fd: libc::c_int| unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC != 0;
        assert!(cloexec(from.as_raw_fd()), "pipe read end must be close-on-exec");
        assert!(cloexec(real.as_raw_fd()), "saved real stderr must be close-on-exec");
        assert!(!cloexec(target.as_raw_fd()), "target fd stays inheritable");
        target.write_all(b"hi").unwrap();
        drop(target);
        let mut got = String::new();
        from.read_to_string(&mut got).unwrap();
        assert_eq!(got, "hi");
    }
}
