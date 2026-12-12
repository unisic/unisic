//! The watched folder after unisic/src/upload/FolderWatch.cpp: each file that appears
//! in one folder is handed over once it has stopped changing. What was there when the
//! watch started is never handed over, nor are dotfiles, subfolders, symbolic links or
//! a browser's partial download.
// shortcut: no inotify, the owner calls `scan` every SETTLE; one read_dir a second of
// one folder. Move to a file watcher if that ever shows in a profile.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// How long a new file must hold still, and how often to call `scan`.
pub const SETTLE: Duration = Duration::from_millis(1000);
/// At most this many files per scan, the rest wait for the next one: a folder of a
/// thousand files moved in at once must not start a thousand uploads in one second.
pub const PER_TICK: usize = 4;

#[derive(Default)]
pub struct FolderWatch {
    path: PathBuf,
    canonical: PathBuf,
    // In the folder already, or handed over.
    known: HashSet<OsString>,
    // New, waiting to hold still: size and time of the last look.
    pending: HashMap<OsString, (u64, Option<SystemTime>)>,
}

impl FolderWatch {
    /// Empty stops watching. False, and nothing is watched, when `path` is not a folder.
    pub fn set_path(&mut self, path: &str) -> bool {
        *self = Self::default();
        if path.is_empty() {
            return true;
        }
        let Ok(abs) = std::path::absolute(path) else { return false };
        let (Ok(entries), Ok(canonical)) = (fs::read_dir(&abs), fs::canonicalize(&abs)) else { return false };
        self.known = entries.flatten().map(|e| e.file_name()).collect();
        (self.path, self.canonical) = (abs, canonical);
        true
    }

    /// The watched folder; empty when nothing is watched.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The folder as it resolved when the watch started, links included: what an
    /// upload from it is held to.
    pub fn canonical_path(&self) -> &Path {
        &self.canonical
    }

    /// The files that have held still since the last scan, oldest name first.
    pub fn scan(&mut self) -> Vec<PathBuf> {
        if self.path.as_os_str().is_empty() {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(&self.path) else { return Vec::new() };
        let mut present = HashSet::new();
        let mut files: Vec<_> = entries.flatten().collect();
        files.sort_by_key(|e| e.file_name());
        let mut ready = Vec::new();
        for entry in files {
            let name = entry.file_name();
            present.insert(name.clone());
            // DirEntry::metadata does not follow a link: one would hand over a file
            // from outside the chosen folder.
            let Ok(meta) = entry.metadata() else { continue };
            let text = name.to_string_lossy();
            if !meta.is_file() || text.starts_with('.') || self.known.contains(&name) || is_partial_download(&text) {
                continue;
            }
            let now = (meta.len(), meta.modified().ok());
            // An empty file is one still being created: it waits until something is in it.
            if self.pending.get(&name) != Some(&now) || now.0 == 0 || ready.len() == PER_TICK {
                self.pending.insert(name, now);
                continue;
            }
            self.pending.remove(&name);
            self.known.insert(name);
            ready.push(entry.path());
        }
        // A name that left the folder is forgotten, so both sets stay bounded by what
        // is in it and a file moved out and back in counts as new.
        self.known.retain(|name| present.contains(name));
        self.pending.retain(|name, _| present.contains(name));
        ready
    }
}

fn is_partial_download(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [".part", ".crdownload", ".download", ".tmp", "~"].iter().any(|suffix| name.ends_with(suffix))
}

/// Whether `path` may still be sent as a file of the watched folder `canonical`: a
/// regular file, no link, and its folder still resolves to where the watch started.
/// shortcut: checked by path just before curl opens it, not held as one handle the way
/// the original's openRegularFile does; a swap in between is not caught. Upgrade by
/// staging the bytes when curl is fed from memory.
pub fn still_inside(path: &Path, canonical: &Path) -> bool {
    let regular = fs::symlink_metadata(path).is_ok_and(|m| m.is_file());
    regular && path.parent().and_then(|dir| fs::canonicalize(dir).ok()).is_some_and(|dir| dir == canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    // SmokeTests.cpp's watchFolderCheck, without the waiting: a scan is a settle tick.
    #[test]
    fn hands_over_new_files_once_they_hold_still() {
        let dir = std::env::temp_dir().join(format!("unisic-watch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("old.png"), b"x").unwrap();

        let mut watch = FolderWatch::default();
        assert!(!watch.set_path(dir.join("old.png").to_str().unwrap()), "a file is not a folder");
        assert!(watch.path().as_os_str().is_empty());
        assert!(watch.set_path(dir.to_str().unwrap()));

        for name in ["new.png", ".hidden", "half.part", "half.CRDOWNLOAD", "sub/inner.png", "b.txt"] {
            fs::write(dir.join(name), b"data").unwrap();
        }
        fs::write(dir.join("empty.bin"), b"").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hostname", dir.join("link.txt")).unwrap();

        assert!(watch.scan().is_empty(), "the first look only notes them");
        assert_eq!(watch.scan(), [dir.join("b.txt"), dir.join("new.png")]);
        assert!(watch.scan().is_empty(), "handed over once");

        // Still growing: not yet. Then it holds still.
        fs::write(dir.join("empty.bin"), b"now it has bytes").unwrap();
        assert!(watch.scan().is_empty());
        assert_eq!(watch.scan(), [dir.join("empty.bin")]);

        // Moved out and back in counts as new; the file from before the watch never does.
        fs::remove_file(dir.join("new.png")).unwrap();
        watch.scan();
        fs::write(dir.join("new.png"), b"again").unwrap();
        watch.scan();
        assert_eq!(watch.scan(), [dir.join("new.png")]);

        // No more than PER_TICK at once.
        for i in 0..PER_TICK + 2 {
            fs::write(dir.join(format!("many-{i}")), b"x").unwrap();
        }
        watch.scan();
        assert_eq!(watch.scan().len(), PER_TICK);
        assert_eq!(watch.scan().len(), 2);

        assert!(still_inside(&dir.join("b.txt"), watch.canonical_path()));
        assert!(!still_inside(&dir.join("sub/inner.png"), watch.canonical_path()));
        #[cfg(unix)]
        assert!(!still_inside(&dir.join("link.txt"), watch.canonical_path()));

        assert!(watch.set_path(""));
        assert!(watch.scan().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
