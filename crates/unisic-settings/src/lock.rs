//! QLockFile, as QSettings::sync takes it around its read-merge-write of unisic.conf:
//! `<file>.lock` beside the path as given (not a link's target), made exclusively, with
//! the lines Qt 6 writes: pid, program name, host name, machine id, boot id. The original
//! waits on a lock this writes, and this waits on one of the original's.

use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// QLockFile's default stale time: a lock older than this is taken over.
const STALE: Duration = Duration::from_secs(30);
/// How long a save waits for the other app before it writes regardless. QSettings holds
/// the lock only for the few milliseconds of one sync.
const PATIENCE: Duration = Duration::from_secs(3);

/// Held while it lives; the file goes when it is dropped.
pub(crate) struct Lock {
    path: PathBuf,
    // Open without delete sharing on Windows: that open handle is what the original
    // reads as a live lock there, and why it is closed before the file can go.
    file: Option<fs::File>,
}

impl Drop for Lock {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}

/// The lock of `conf`, waited for up to [`PATIENCE`] in 20 ms steps. None when it could
/// not be had: another app kept it, or the folder takes no new file.
pub(crate) fn take(conf: &Path) -> Option<Lock> {
    let mut path = conf.as_os_str().to_owned();
    path.push(".lock");
    let path = PathBuf::from(path);
    let start = Instant::now();
    loop {
        match create(&path) {
            Ok(mut file) => {
                let _ = file.write_all(content().as_bytes()).and_then(|()| file.flush());
                return Some(Lock { path, file: Some(file) });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                // One that will not go waits out PATIENCE like a live one.
                if stale(&path) && fs::remove_file(&path).is_ok() {
                    continue;
                }
            }
            Err(_) => return None,
        }
        if start.elapsed() > PATIENCE {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn create(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    options.open(path)
}

fn content() -> String {
    let name = std::env::current_exe().ok().and_then(|e| e.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    let read = |p: &str| fs::read_to_string(p).map(|s| s.trim().to_owned()).unwrap_or_default();
    format!("{}\n{name}\n{}\n{}\n{}\n", std::process::id(), host(), read("/etc/machine-id"), read("/proc/sys/kernel/random/boot_id"))
}

/// QLockFilePrivate::isApparentlyStale, without the program-name check: this machine's
/// lock of a process that is gone, or any lock past [`STALE`].
fn stale(path: &Path) -> bool {
    let old = fs::metadata(path).and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|age| age > STALE));
    let Ok(text) = fs::read_to_string(path) else { return old };
    let mut lines = text.lines();
    let pid = lines.next().and_then(|l| l.trim().parse::<u32>().ok());
    let here = lines.nth(1).is_some_and(|h| h == host());
    old || (here && pid.is_some_and(|pid| !alive(pid)))
}

fn host() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        // SAFETY: the buffer is valid for its length; gethostname writes at most that.
        if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            return String::from_utf8_lossy(&buf[..end]).into_owned();
        }
        String::new()
    }
    #[cfg(windows)]
    {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    }
}

pub fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: signal 0 only asks whether the process exists.
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, STILL_ACTIVE},
            System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        };
        // SAFETY: the handle is checked before use and closed after.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut code = 0;
            let running = GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE as u32;
            CloseHandle(handle);
            running
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_lock_holds_and_a_dead_ones_is_taken_over() {
        let dir = std::env::temp_dir().join(format!("unisic-lock-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let conf = dir.join("unisic.conf");
        let held = take(&conf).unwrap();
        let text = fs::read_to_string(dir.join("unisic.conf.lock")).unwrap();
        assert!(text.starts_with(&format!("{}\n", std::process::id())) && text.lines().count() == 5);
        assert!(!stale(&dir.join("unisic.conf.lock")));
        drop(held);
        assert!(!dir.join("unisic.conf.lock").exists());
        // A process that is gone: pid_max is at most 2^22.
        fs::write(dir.join("unisic.conf.lock"), format!("{}\nx\n{}\n\n\n", 1 << 23, host())).unwrap();
        let t = Instant::now();
        assert!(take(&conf).is_some() && t.elapsed() < Duration::from_secs(1));
        fs::remove_dir_all(&dir).unwrap();
    }

    // A directory of that name: it exists, it is old, and remove_file refuses it.
    #[cfg(unix)]
    #[test]
    fn a_stale_lock_that_will_not_go_is_given_up_on() {
        let dir = std::env::temp_dir().join(format!("unisic-stuck-lock-{}", std::process::id()));
        let lock = dir.join("unisic.conf.lock");
        fs::create_dir_all(&lock).unwrap();
        fs::File::open(&lock).unwrap().set_modified(SystemTime::now() - STALE * 2).unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let conf = dir.join("unisic.conf");
        std::thread::spawn(move || tell.send(take(&conf).is_none()));
        assert_eq!(told.recv_timeout(PATIENCE * 3), Ok(true));
        fs::remove_dir_all(&dir).unwrap();
    }
}
