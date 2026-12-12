//! The activity log (DiagLog in the original): the last 500 lines of this run in memory,
//! and the same lines in <data>/logs/unisic.log so a crash leaves something to attach.
//! Secrets and the home folder are taken out of a line before it is kept.
//!
//! - `install()` once, in the window process: opens the file and, on Unix, takes in
//!   everything written to stderr, so every crate's `eprintln!` is a log line without
//!   knowing about this crate. Such lines are level W.
//! - `info`, `warn`, `record` for a line of a chosen level.
//! - `recent`, `revision`, `buffered`, `file_path`, `dir` for the log viewer and diagnostics.
//! - `mark_clean_exit` on quit.
//!
//! A line is "HH:MM:SS.mmm L text": the level is the char at index 13.
//! Not ported: the crash handler and the report of how the previous run ended.

use regex::Regex;
use std::{
    fs::File,
    io::{Seek, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, PoisonError},
};

const RING_LINES: usize = 500;
const MAX_LINE_CHARS: usize = 1000;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MARKER: &str = "<redacted>";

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
        self.file = Some((File::create(&path)?, path.clone()));
        self.written = 0;
        // What was logged before the file existed goes in first.
        let early: String = self.ring.iter().map(|l| format!("{l}\n")).collect();
        self.write(format!("{header}\n{early}").as_bytes());
        Ok(path)
    }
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
            rule(format!(r"(?i)\b({NAMES})(\s*:\s*).*$"), format!("${{1}}${{2}}{MARKER}")),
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
    static HOME: LazyLock<(String, String)> = LazyLock::new(|| {
        let home = dirs::home_dir().map(|h| h.display().to_string()).unwrap_or_default();
        (home, std::env::var("USER").unwrap_or_default())
    });
    let text = redact(text, &HOME.0, &HOME.1);
    let stamp = jiff::Zoned::now().strftime("%H:%M:%S%.3f").to_string();
    log().record(&stamp, level, tag, &text);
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

/// <data>/logs, where <data> is UNISIC_GPUI_DATA or the app's data folder, as the history's.
pub fn dir() -> PathBuf {
    std::env::var_os("UNISIC_GPUI_DATA")
        .map(PathBuf::from)
        .or_else(|| dirs::data_dir().map(|d| d.join("app.unisic.UnisicGpui")))
        .unwrap_or_default()
        .join("logs")
}

fn now() -> String {
    jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string()
}

/// Opens the log file (not with UNISIC_GPUI_LOG=0) and starts taking in stderr.
/// For the window process only: a batch mode's stderr is its output.
pub fn install() {
    if std::env::var("UNISIC_GPUI_LOG").as_deref() != Ok("0") {
        let header = format!("=== unisic-gpui {} pid={} started {} ===", env!("CARGO_PKG_VERSION"), std::process::id(), now());
        // No file: the log stays in memory and nothing else changes.
        let _ = log().open(&dir(), &header);
    }
    #[cfg(unix)]
    capture_stderr();
    info(&format!("unisic-gpui {} started", env!("CARGO_PKG_VERSION")));
}

/// The last line of a run that ended on its own: a log without it ended in a crash or a kill.
pub fn mark_clean_exit(reason: &str) {
    let mut log = log();
    let reason = if reason.is_empty() { "external (nothing in the app asked to quit)" } else { reason };
    log.write(format!("=== clean exit {} reason={reason} ===\n", now()).as_bytes());
    if let Some((file, _)) = &log.file {
        let _ = file.sync_all();
    }
}

// Stderr becomes a pipe; a thread passes what arrives on to the real stderr and keeps it
// as log lines. The thread never writes to fd 2 itself, or it would feed its own pipe.
#[cfg(unix)]
fn capture_stderr() {
    use std::{io::Read, os::fd::FromRawFd};
    let mut ends = [0; 2];
    // SAFETY: plain descriptor calls on descriptors this function owns; on any failure
    // stderr is left as it was.
    let (mut from, mut real) = unsafe {
        if libc::pipe(ends.as_mut_ptr()) != 0 {
            return;
        }
        let real = libc::dup(2);
        if real < 0 || libc::dup2(ends[1], 2) < 0 {
            libc::close(ends[0]);
            libc::close(ends[1]);
            return;
        }
        libc::close(ends[1]);
        (File::from_raw_fd(ends[0]), File::from_raw_fd(real))
    };
    let _ = std::thread::Builder::new().name("log-stderr".into()).spawn(move || {
        let mut buf = [0u8; 4096];
        let mut line = Vec::new();
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 {
                break;
            }
            let _ = real.write_all(&buf[..n]);
            for &b in &buf[..n] {
                if b != b'\n' {
                    line.push(b);
                } else if !line.is_empty() {
                    warn(&String::from_utf8_lossy(&line));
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
}
