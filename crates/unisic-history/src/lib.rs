// Capture history after unisic/src/history/HistoryStore.cpp: history.json, the entries
// newest first, and thumbs/, one small PNG per entry, in this app's own data directory.
// Every change is one read-modify-write of the file, so a capture another process
// (the CLI) added meanwhile is kept. Everything here blocks; call it off the UI thread.

pub mod adopt;
pub mod filter;
pub mod label;
pub mod stats;
pub mod trashed;

use image::{
    RgbaImage,
    imageops::{self, FilterType},
};
use serde::{Deserialize, Serialize};
use unisic_i18n::{arg, tr};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
    time::Duration,
};

/// HistoryStore's cap: past it the oldest entry that is not starred goes, with its thumbnail.
pub const LIMIT: usize = 2000;

static PROBLEM: OnceLock<Box<dyn Fn(String) + Send + Sync>> = OnceLock::new();

/// Where HistoryStore's problem and fileTrashFailed go: a damaged list set aside, a list
/// that cannot be saved, a file the trash would not take. The window process toasts
/// them; until it says so they go to stderr. The first call wins.
pub fn on_problem(report: impl Fn(String) + Send + Sync + 'static) {
    let _ = PROBLEM.set(Box::new(report));
}

fn problem(text: String) {
    match PROBLEM.get() {
        Some(report) => report(text),
        None => eprintln!("unisic: {text}"),
    }
}

/// Holds `entries` (newest first) to LIMIT the way HistoryStore::addEntry does: the oldest
/// unstarred entry goes first, and a list of starred ones only may run past the cap.
/// Returns what went.
pub fn cap(entries: &mut Vec<Entry>) -> Vec<Entry> {
    let mut gone = Vec::new();
    while entries.len() > LIMIT {
        let Some(victim) = entries.iter().rposition(|e| !e.favorite) else { break };
        gone.push(entries.remove(victim));
    }
    gone
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The original on Windows writes it with forward slashes; it reads back native.
    #[serde(deserialize_with = "native")]
    pub file: PathBuf,
    /// A PNG in thumbs/; None when there is none, or it was found missing.
    pub thumb: Option<PathBuf>,
    /// "image", "gif" or "video"; the C++ Unisic reads a missing one as "image".
    #[serde(default = "image")]
    pub kind: String,
    /// The epoch while read when the list has no time it can read; `read` puts in the
    /// file's own.
    #[serde(default, rename = "ts", serialize_with = "local", deserialize_with = "timestamp_or_local")]
    pub time: jiff::Timestamp,
    /// The C++ Unisic's list has no sizes: 0 until `read_file`.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Bytes, when the capture was saved; `read_file` puts in what the file has now.
    #[serde(default)]
    pub size: u64,
    /// Starred: Delete and Clear all keep the entry and its file. Builds up to 0.9.0-beta
    /// wrote `favorite`.
    #[serde(default, rename = "fav", alias = "favorite")]
    pub favorite: bool,
    /// Where an upload put it; empty until one finishes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// "replay", "clip" or "session" for what the recorder saved by itself; else empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
    /// The link that deletes the last upload; empty when none.
    #[serde(default, rename = "deleteUrl", skip_serializing_if = "String::is_empty")]
    pub delete_url: String,
}

fn image() -> String {
    "image".into()
}

/// A timestamp, or the C++ Unisic's local time without an offset (Qt::ISODate); the
/// epoch for anything else, as Qt keeps an entry whose time it cannot read.
fn native<'de, D: serde::Deserializer<'de>>(de: D) -> Result<PathBuf, D::Error> {
    let file = String::deserialize(de)?;
    Ok(if cfg!(windows) { file.replace('/', "\\") } else { file }.into())
}

fn timestamp_or_local<'de, D: serde::Deserializer<'de>>(de: D) -> Result<jiff::Timestamp, D::Error> {
    let serde_json::Value::String(text) = serde_json::Value::deserialize(de)? else { return Ok(jiff::Timestamp::UNIX_EPOCH) };
    Ok(text
        .parse::<jiff::Timestamp>()
        .or_else(|_| text.parse::<jiff::civil::DateTime>().and_then(|t| t.to_zoned(jiff::tz::TimeZone::system())).map(|z| z.timestamp()))
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH))
}

/// Local time without an offset, as the C++ Unisic writes it, with the nanoseconds the id
/// needs: Qt::ISODate reads the fraction to the millisecond.
// ponytail: in the hour a DST change repeats, a time reads back as the earlier of the two.
fn local<S: serde::Serializer>(time: &jiff::Timestamp, se: S) -> Result<S::Ok, S::Error> {
    se.collect_str(&time.to_zoned(jiff::tz::TimeZone::system()).datetime())
}

/// What addresses an entry across reloads and filters: its time, in nanoseconds.
pub type Id = i128;

impl Entry {
    /// A screenshot just saved at `file`, without a thumbnail.
    pub fn new(file: &Path, image: &RgbaImage) -> Self {
        Self {
            file: std::path::absolute(file).unwrap_or_else(|_| file.into()),
            thumb: None,
            kind: "image".into(),
            time: jiff::Timestamp::now(),
            width: image.width(),
            height: image.height(),
            size: fs::metadata(file).map_or(0, |m| m.len()),
            favorite: false,
            url: String::new(),
            origin: String::new(),
            delete_url: String::new(),
        }
    }

    /// The size, and a picture's size in pixels, as the file is now: HistoryStore reads
    /// both from the file when the tile asks, so a capture edited in place shows its new
    /// ones. A file that is gone has neither; a picture whose header this build cannot
    /// read keeps the size it was saved with.
    pub fn read_file(&mut self) {
        self.size = fs::metadata(&self.file).map_or(0, |m| m.len());
        if self.kind == "image" {
            match image::image_dimensions(&self.file) {
                Ok((w, h)) => (self.width, self.height) = (w, h),
                Err(_) if self.size == 0 => (self.width, self.height) = (0, 0),
                Err(_) => {}
            }
        }
    }

    pub fn id(&self) -> Id {
        self.time.as_nanosecond()
    }

    /// HistoryStore::categoryOf, the chip an entry is filed under: its kind, except
    /// that a replay and a session are recordings told apart by where they came from.
    pub fn category(&self) -> &str {
        let name = self.file.file_name().unwrap_or_default().to_string_lossy();
        match self.origin.as_str() {
            "replay" | "clip" => "replay",
            "session" => "session",
            // Entries from before the origin was kept: the name every replay export gets.
            _ if self.kind == "video" && name.starts_with("Unisic_Replay_") => "replay",
            _ => &self.kind,
        }
    }
}

/// HistoryStore::fileIsForGame: whether a replay or session file was recorded in the
/// game `tag`. The whole game field after the stamp, so "Eternal" does not match
/// "..._Doom_Eternal"; then the endings a name can grow: "-<n>" on a clash and
/// "-trimmed" on a clip cut from it.
pub fn file_is_for_game(file: &Path, tag: &str) -> bool {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let Some(rest) = stem.strip_prefix("Unisic_Replay_").or_else(|| stem.strip_prefix("Unisic_Session_")) else { return false };
    // "2026-12-04_16-09-30_" and then the game.
    let stamp = "dddd-dd-dd_dd-dd-dd_";
    let stamped = rest.len() > stamp.len()
        && rest.is_char_boundary(stamp.len())
        && rest.bytes().zip(stamp.bytes()).all(|(c, s)| if s == b'd' { c.is_ascii_digit() } else { c == s });
    if tag.is_empty() || !stamped {
        return false;
    }
    let game = &rest[stamp.len()..];
    let unnumbered = |name: &str| -> String {
        let digits = name.trim_end_matches(|c: char| c.is_ascii_digit());
        match digits.strip_suffix('-') {
            Some(base) if digits.len() < name.len() => base.into(),
            _ => name.into(),
        }
    };
    let is = |name: &str| name == tag || unnumbered(name) == tag;
    is(game) || unnumbered(game).strip_suffix("-trimmed").or_else(|| game.strip_suffix("-trimmed")).is_some_and(is)
}

/// HistoryStore's validate timer: a capture folder that changed is looked at once it has
/// been quiet this long, since a save fires a burst of changes.
pub const SETTLE: Duration = Duration::from_millis(250);

/// What woke a `Watch`.
#[derive(Debug, PartialEq)]
pub enum Change {
    /// history.json was written.
    List,
    /// A file came, went or was written in a capture folder: entries may point at
    /// files that are gone.
    Folder,
}

/// Tells when history.json is replaced, by this process or another, and when a file in
/// a folder that holds captures comes or goes, as HistoryStore's QFileSystemWatcher.
/// Sleeps in the kernel between changes, or polls when no kernel watch is available.
pub struct Watch {
    #[cfg(target_os = "linux")]
    inotify: Option<std::os::fd::OwnedFd>,
    // The data folder's watch.
    #[cfg(target_os = "linux")]
    list: i32,
    // One per folder that holds a capture; the kernel drops them all with the descriptor.
    #[cfg(target_os = "linux")]
    folders: std::collections::HashMap<PathBuf, i32>,
    round: u32,
}

impl Watch {
    /// A poll-based watch, used off Linux and when the kernel refuses an inotify watch.
    pub fn polling() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            inotify: None,
            #[cfg(target_os = "linux")]
            list: -1,
            #[cfg(target_os = "linux")]
            folders: Default::default(),
            round: 0,
        }
    }

    // Off Linux, and on Linux when inotify is unavailable: the list's time every second
    // and the capture folders every fifth (a load and a stat a file, about a millisecond
    // for a thousand entries); FindFirstChangeNotificationW per folder if that ever shows.
    fn poll_wait(&mut self) -> io::Result<Change> {
        std::thread::sleep(Duration::from_secs(1));
        let round = self.round;
        self.round = self.round.wrapping_add(1);
        Ok(if round % 5 == 4 { Change::Folder } else { Change::List })
    }

    /// HistoryStore::rebuildWatches: watches the folders the files of `entries` are in and
    /// lets go of those no entry is in any more. A folder that is not there now (an
    /// unmounted drive) is tried again on the next call.
    pub fn follow(&mut self, entries: &[Entry]) {
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
            let Some(fd) = self.inotify.as_ref().map(AsRawFd::as_raw_fd) else { return };
            let wanted: HashSet<&Path> = entries.iter().filter_map(|e| e.file.parent()).filter(|d| !d.as_os_str().is_empty()).collect();
            self.folders.retain(|dir, wd| {
                let keep = wanted.contains(dir.as_path());
                if !keep {
                    unsafe { libc::inotify_rm_watch(fd, *wd) };
                }
                keep
            });
            let events = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_ONLYDIR;
            for dir in wanted {
                if self.folders.contains_key(dir) {
                    continue;
                }
                let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { continue };
                let wd = unsafe { libc::inotify_add_watch(fd, path.as_ptr(), events) };
                // The data folder holding captures too keeps the one watch it has.
                if wd >= 0 && wd != self.list {
                    self.folders.insert(dir.to_path_buf(), wd);
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = entries;
    }

    /// Blocks until the list on disk was written again, or a capture folder changed and
    /// has then been quiet for SETTLE.
    pub fn wait(&mut self) -> io::Result<Change> {
        #[cfg(target_os = "linux")]
        if self.inotify.is_some() {
            let mut folder = false;
            loop {
                if folder && !self.ready(SETTLE)? {
                    return Ok(Change::Folder);
                }
                let (list, changed) = self.read()?;
                folder |= changed;
                // The load the list brings checks the folders too.
                if list {
                    return Ok(if folder { Change::Folder } else { Change::List });
                }
            }
        }
        self.poll_wait()
    }
}

#[cfg(target_os = "linux")]
impl Watch {
    // Whether an event is waiting, within `timeout`.
    fn ready(&self, timeout: Duration) -> io::Result<bool> {
        use std::os::fd::AsRawFd;
        let Some(fd) = self.inotify.as_ref().map(AsRawFd::as_raw_fd) else { return Ok(false) };
        let mut poll = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        loop {
            let n = unsafe { libc::poll(&mut poll, 1, timeout.as_millis() as i32) };
            if n >= 0 {
                return Ok(n > 0);
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }

    // One read of the events waiting: whether history.json was written, whether a
    // capture folder changed.
    fn read(&mut self) -> io::Result<(bool, bool)> {
        use std::os::fd::AsRawFd;
        let Some(fd) = self.inotify.as_ref().map(AsRawFd::as_raw_fd) else { return Ok((false, false)) };
        // Room for a few events; each is a 16 byte header and the file's name.
        let mut events = [0u8; 4096];
        let n = loop {
            let n = unsafe { libc::read(fd, events.as_mut_ptr().cast(), events.len()) };
            if n >= 0 {
                break n as usize;
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        };
        let (mut list, mut folder) = (false, false);
        let mut at = 0;
        while at + 16 <= n {
            let wd = i32::from_ne_bytes(events[at..at + 4].try_into().unwrap());
            let mask = u32::from_ne_bytes(events[at + 4..at + 8].try_into().unwrap());
            let len = u32::from_ne_bytes(events[at + 12..at + 16].try_into().unwrap()) as usize;
            let name = events.get(at + 16..at + 16 + len).unwrap_or_default();
            if wd == self.list {
                if mask & libc::IN_IGNORED != 0 {
                    return Err(io::Error::new(io::ErrorKind::NotFound, "history folder watch dropped"));
                }
                // The write is a rename onto history.json; the .tmp before it is not news.
                list |= name.split(|&b| b == 0).next() == Some(b"history.json");
            } else if mask & libc::IN_IGNORED != 0 {
                // A watch let go in `follow` is already gone from `folders`; one the kernel
                // dropped (deleted folder, remounted drive) is forgotten so `follow` retries.
                let before = self.folders.len();
                self.folders.retain(|_, v| *v != wd);
                folder |= self.folders.len() < before;
            } else {
                folder = true;
            }
            at += 16 + len;
        }
        Ok((list, folder))
    }
}

/// One history.json and its thumbs/ folder.
pub struct Store {
    dir: PathBuf,
}

// One read-modify-write of history.json at a time in this process.
static LOCK: Mutex<()> = Mutex::new(());

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The data folder shared with the original app (unisic_log::paths::data_dir).
    // ponytail: the lock is per process; two apps writing in the same moment can lose one
    // entry. A flock on history.json would close it.
    pub fn default_location() -> io::Result<Self> {
        let dir = unisic_log::paths::data_dir().ok_or_else(|| io::Error::other("no data folder"))?;
        Ok(Self::new(std::path::absolute(dir)?))
    }

    /// The folder of the list, its thumbnails and the captures kept with it.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn json(&self) -> PathBuf {
        self.dir.join("history.json")
    }

    /// When the list was last written; None before the first capture.
    pub fn modified(&self) -> Option<std::time::SystemTime> {
        fs::metadata(self.json()).and_then(|m| m.modified()).ok()
    }

    fn thumbs(&self) -> PathBuf {
        self.dir.join("thumbs")
    }

    /// The entries, newest first, reconciled with the disk as HistoryStore does at startup.
    pub fn load(&self) -> io::Result<Vec<Entry>> {
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.read()?;
        // No list, or one just set aside as damaged: its thumbnails are not strays, the
        // list kept aside still names them.
        // A list that cannot be saved is said by `write`, and is still the one to show.
        if self.json().exists() && reconcile(&mut entries, &self.thumbs()) {
            let _ = self.write(&entries);
        }
        Ok(entries)
    }

    /// A watch on the list. Take it before `load`, so a write in between is not missed.
    pub fn watch(&self) -> io::Result<Watch> {
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
            fs::create_dir_all(&self.dir)?;
            let dir = std::ffi::CString::new(self.dir.as_os_str().as_bytes()).map_err(io::Error::other)?;
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let inotify = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
            let list = unsafe { libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE) };
            if list < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Watch { inotify: Some(inotify), list, folders: Default::default(), round: 0 })
        }
        #[cfg(not(target_os = "linux"))]
        Ok(Watch::polling())
    }

    /// Records the capture just saved at `file`, its thumbnail made from `image`, the
    /// picture still in memory, so the file is never read back.
    pub fn add(&self, file: &Path, image: &RgbaImage) -> io::Result<Entry> {
        self.add_entry(Entry::new(file, image), Some(image))
    }

    /// HistoryStore::addEntry with no path: a picture uploaded but never saved, whose
    /// tile holds the thumbnail and the link alone.
    pub fn add_link(&self, image: &RgbaImage, url: &str, delete_url: &str) -> io::Result<Entry> {
        let mut entry = Entry::new(Path::new(""), image);
        (entry.file, entry.url, entry.delete_url) = (PathBuf::new(), url.into(), delete_url.into());
        self.add_entry(entry, Some(image))
    }

    /// Records a GIF or a recording just saved at `file`: `kind` is "gif" or "video",
    /// `origin` as in `Entry`, and `poster` a frame of it for the thumbnail, when the
    /// recorder has one. The size in pixels is the poster's.
    pub fn add_recording(&self, file: &Path, kind: &str, origin: &str, poster: Option<&RgbaImage>) -> io::Result<Entry> {
        let mut entry = Entry::new(file, poster.unwrap_or(&RgbaImage::new(0, 0)));
        entry.kind = kind.into();
        entry.origin = origin.into();
        self.add_entry(entry, poster)
    }

    /// HistoryStore::refreshEntry, for a capture saved over in place: the newest entry of
    /// `file` gets a thumbnail of `image` under a new name, so no image cache shows the
    /// old one, and the old one goes. A file the history does not have is added.
    pub fn refresh(&self, file: &Path, image: &RgbaImage) -> io::Result<Entry> {
        let file = std::path::absolute(file)?;
        let png = thumb_png(image)?;
        let now = Entry::new(&file, image);
        let thumbs = self.thumbs();
        let found = self.change(|entries| -> io::Result<_> {
            let Some(entry) = entries.iter_mut().find(|e| e.file == file) else { return Ok(None) };
            // Written under the list's lock: a load in between would sweep it as a stray.
            fs::create_dir_all(&thumbs)?;
            let thumb = thumbs.join(format!("{}.png", jiff::Timestamp::now().as_nanosecond()));
            fs::OpenOptions::new().write(true).create_new(true).open(&thumb)?.write_all(&png)?;
            let old = entry.thumb.replace(thumb);
            (entry.width, entry.height, entry.size) = (now.width, now.height, now.size);
            Ok(Some((entry.clone(), old)))
        })??;
        match found {
            Some((entry, old)) => {
                if let Some(old) = old {
                    let _ = fs::remove_file(old);
                }
                Ok(entry)
            }
            None => self.add(&file, image),
        }
    }

    fn add_entry(&self, mut entry: Entry, picture: Option<&RgbaImage>) -> io::Result<Entry> {
        if let Some(picture) = picture.filter(|p| p.width() > 0 && p.height() > 0) {
            let png = thumb_png(picture)?;
            fs::create_dir_all(self.thumbs())?;
            let thumb = self.thumbs().join(format!("{}.png", entry.id()));
            fs::OpenOptions::new().write(true).create_new(true).open(&thumb)?.write_all(&png)?;
            entry.thumb = Some(thumb);
        }
        let added = entry.clone();
        let evicted = self.change(move |entries| {
            // A search of the folders (`adopt`) may have listed the recording first.
            let (mut gone, kept): (Vec<_>, _) = std::mem::take(entries).into_iter().partition(|e| entry.kind != "image" && e.file == entry.file);
            *entries = kept;
            entries.insert(0, entry);
            gone.extend(cap(entries));
            gone
        })?;
        for thumb in evicted.into_iter().filter_map(|e| e.thumb) {
            let _ = fs::remove_file(thumb);
        }
        Ok(added)
    }

    /// One read-modify-write of the list.
    fn change<T>(&self, edit: impl FnOnce(&mut Vec<Entry>) -> T) -> io::Result<T> {
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.read()?;
        let before = entries.clone();
        let out = edit(&mut entries);
        if entries != before {
            self.write(&entries)?;
            self.keep_trashed(&before, &entries);
        }
        Ok(out)
    }

    /// HistoryStore::removeByIds: drops the entries and their thumbnails and hands the
    /// entries back, for the caller to move the files to the trash. A starred one stays.
    pub fn remove(&self, ids: &[Id]) -> io::Result<Vec<Entry>> {
        let removed = self.change(|entries| {
            let (gone, kept) = std::mem::take(entries).into_iter().partition(|e| !e.favorite && ids.contains(&e.id()));
            *entries = kept;
            gone
        })?;
        for thumb in removed.iter().filter_map(|e: &Entry| e.thumb.as_ref()) {
            let _ = fs::remove_file(thumb);
        }
        Ok(removed)
    }

    /// Delete, as an editor does it with the file it shows: the file goes to the trash,
    /// then its entry leaves the history. False when the entry is starred, and nothing
    /// went. The file moves first, so a failure leaves both.
    pub fn delete_file(&self, file: &Path) -> io::Result<bool> {
        let entry = self.load()?.into_iter().find(|e| e.file == file || same_file(&e.file, file));
        if entry.as_ref().is_some_and(|e| e.favorite) {
            return Ok(false);
        }
        // Windows will not move a file a preview's ffmpeg still holds; it is on its way out.
        let mut tries = 0;
        while let Err(e) = trash(file) {
            if tries == 10 || !file.exists() {
                return Err(e);
            }
            tries += 1;
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        if let Some(entry) = entry {
            self.remove(&[entry.id()])?;
        }
        Ok(true)
    }

    pub fn set_favorite(&self, ids: &[Id], favorite: bool) -> io::Result<()> {
        self.change(|entries| entries.iter_mut().filter(|e| ids.contains(&e.id())).for_each(|e| e.favorite = favorite))
    }

    /// Renames `file` within its folder, and its entry when it has one; returns the new
    /// path. `name` is a file name, not a path, and the file keeps its extension, so a
    /// rename cannot turn a PNG into something nothing opens. Never replaces another file.
    pub fn rename(&self, file: &Path, name: &str) -> io::Result<PathBuf> {
        let file = std::path::absolute(file)?;
        let to = renamed(&file, name).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file name"))?;
        self.change(|entries| {
            if to != file {
                // Only the case changes and the target is the source itself (case-insensitive
                // volume): hard_link would see AlreadyExists, whereas on a case-sensitive
                // volume a different file with the other case must not be replaced.
                let case_only = to.to_string_lossy().to_lowercase() == file.to_string_lossy().to_lowercase() && same_file(&file, &to);
                if case_only {
                    fs::rename(&file, &to)?;
                } else {
                    // hard_link then remove: unlike rename it fails when `to` exists.
                    fs::hard_link(&file, &to).or_else(|e| match e.kind() {
                        io::ErrorKind::AlreadyExists => Err(e),
                        // A filesystem without hard links (FAT, some network shares).
                        _ if !to.exists() => fs::rename(&file, &to),
                        _ => Err(e),
                    })?;
                    let _ = fs::remove_file(&file);
                }
            }
            entries.iter_mut().filter(|e| e.file == file).for_each(|e| e.file = to.clone());
            Ok(to)
        })?
    }

    /// HistoryStore::setUrl: the links of an upload, on the newest entry of `file`.
    /// False when the file is not in the history.
    pub fn set_links(&self, file: &Path, url: &str, delete_url: &str) -> io::Result<bool> {
        let file = std::path::absolute(file)?;
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.read()?;
        let Some(entry) = entries.iter_mut().find(|e| e.file == file) else { return Ok(false) };
        (entry.url, entry.delete_url) = (url.into(), delete_url.into());
        self.write(&entries).map(|()| true)
    }

    /// HistoryStore::setUrlById: the links of an upload on the entry `id`, which may have
    /// no file. False when it is gone.
    pub fn set_links_by_id(&self, id: Id, url: &str, delete_url: &str) -> io::Result<bool> {
        self.change(|entries| entries.iter_mut().find(|e| e.id() == id).map(|e| (e.url, e.delete_url) = (url.into(), delete_url.into())).is_some())
    }

    /// Forgets the links of the uploads whose deletion link is in `delete_urls`: their files
    /// are off the server. An entry that was nothing but its link goes too, unless it is
    /// starred. Hands back the entries as they were, for `relink`.
    pub fn unlink(&self, delete_urls: &[String]) -> io::Result<Vec<Entry>> {
        let before = self.change(|entries| {
            let mut before = Vec::new();
            entries.retain_mut(|e| {
                if !delete_urls.contains(&e.delete_url) {
                    return true;
                }
                before.push(e.clone());
                (e.url, e.delete_url) = Default::default();
                e.favorite || !e.file.as_os_str().is_empty()
            });
            before
        })?;
        // Young again, so the sweep of strays leaves the thumbnails there while Undo is offered.
        for thumb in before.iter().filter_map(|e| e.thumb.as_ref()) {
            let _ = fs::OpenOptions::new().write(true).open(thumb).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        }
        Ok(before)
    }

    /// Takes an `unlink` back: the links on the entries still here, the entries that went in
    /// their place by time.
    pub fn relink(&self, before: &[Entry]) -> io::Result<()> {
        self.change(|entries| {
            for old in before {
                match entries.iter_mut().find(|e| e.id() == old.id()) {
                    Some(e) => (e.url, e.delete_url) = (old.url.clone(), old.delete_url.clone()),
                    // One with a file was deleted in the meantime.
                    None if !old.file.as_os_str().is_empty() => {}
                    None => {
                        let at = entries.iter().position(|e| e.id() < old.id()).unwrap_or(entries.len());
                        entries.insert(at, old.clone());
                    }
                }
            }
        })
    }

    /// HistoryStore::setFilePathById: a capture saved after the fact gets its file on the
    /// entry it already has. False when that entry is gone.
    pub fn set_file_by_id(&self, id: Id, file: &Path) -> io::Result<bool> {
        let file = std::path::absolute(file)?;
        self.change(|entries| entries.iter_mut().find(|e| e.id() == id).map(|e| e.file = file).is_some())
    }

    /// AppContext::trashAfterUpload's move: `file` goes to the trash, never a hard delete
    /// (the link may die, and then the trash holds the only copy), and its entry keeps
    /// the link alone (setFilePathById with no path). Under the list's lock, so a load in
    /// between never sees the file gone and drops the entry.
    pub fn trash_uploaded(&self, file: &Path) -> io::Result<()> {
        self.move_out(file, |f| trash::delete(f).map_err(io::Error::other))
    }

    fn move_out(&self, file: &Path, mover: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
        let file = std::path::absolute(file)?;
        self.change(|entries| {
            mover(&file)?;
            if let Some(entry) = entries.iter_mut().find(|e| e.file == file) {
                entry.file = PathBuf::new();
            }
            Ok(())
        })?
    }

    fn read(&self) -> io::Result<Vec<Entry>> {
        let raw = match fs::read(self.json()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            raw => raw?,
        };
        if raw.trim_ascii().is_empty() {
            return Ok(Vec::new());
        }
        let entries = serde_json::from_slice::<Vec<serde_json::Value>>(&raw).map(|list| {
            let total = list.len();
            let mut entries: Vec<Entry> = list.into_iter().filter_map(|e| serde_json::from_value(e).ok()).collect();
            let partial = entries.len() < total;
            if partial {
                // The rest stays in use and is written back at once, or every reload
                // would keep another copy; the list as it was is kept first.
                let aside = self.dir.join(format!("history.json.broken-{}", jiff::Timestamp::now().as_second()));
                let _ = fs::write(&aside, &raw);
                unisic_log::error(format_args!("{} history entries unreadable, list kept as {}", total - entries.len(), aside.display()));
            }
            for e in &mut entries {
                if e.time == jiff::Timestamp::UNIX_EPOCH {
                    let modified = fs::metadata(&e.file).and_then(|m| m.modified()).ok();
                    e.time = modified.and_then(|t| jiff::Timestamp::try_from(t).ok()).unwrap_or(e.time);
                }
            }
            if partial {
                let _ = self.write(&entries);
            }
            entries
        });
        // The C++ Unisic's times are whole seconds; two captures in one second would share an id.
        let entries = entries.map(|mut entries| {
            let mut seen = HashSet::new();
            for e in &mut entries {
                while !seen.insert(e.time) {
                    e.time -= jiff::SignedDuration::from_nanos(1);
                }
            }
            entries
        });
        entries.or_else(|e| {
            // Set aside rather than overwritten with a list that has lost every entry.
            let aside = self.dir.join(format!("history.json.broken-{}", jiff::Timestamp::now().as_second()));
            fs::rename(self.json(), &aside)?;
            unisic_log::error(format_args!("history.json unreadable: {e}"));
            problem(arg(tr("Your capture history was damaged. It was kept as %1 and a new history started."), &[&aside.display()]));
            Ok(Vec::new())
        })
    }

    fn write(&self, entries: &[Entry]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let json = serde_json::to_vec(entries).map_err(io::Error::other)?;
        // A link (a dotfiles checkout) is written through, as QSaveFile does: renaming over
        // it would put a plain file where the link was.
        let path = self.json();
        let written = replace(&fs::canonicalize(&path).unwrap_or(path), &json);
        if let Err(e) = &written {
            problem(arg(tr("Couldn't save the capture history: %1"), &[&e]));
        }
        written
    }
}

/// Atomic, like QSaveFile: a crash mid-write leaves the old file, never half of one.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let written = fs::File::create(&tmp).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all())).and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Delete, as the History page and the capture card do it: the entries leave the
/// default store and their files go to the trash. Returns the ids that went; a starred
/// entry stays, and a file the trash will not take stays on disk, said as a problem.
pub fn delete(ids: &[Id]) -> io::Result<Vec<Id>> {
    let removed = Store::default_location()?.remove(ids)?;
    for entry in removed.iter().filter(|e| e.file.exists()) {
        if let Err(e) = trash::delete(&entry.file) {
            eprintln!("unisic: {}: not moved to the trash: {e}", entry.file.display());
            problem(arg(tr("Could not move %1 to trash; the file is still on disk"), &[&entry.file.display()]));
        }
    }
    Ok(removed.iter().map(Entry::id).collect())
}

/// `Store::delete_file` on the default store. It may wait 2 s: not for the UI thread.
pub fn delete_file(file: &Path) -> io::Result<bool> {
    Store::default_location()?.delete_file(file)
}

/// Moves a file that is no capture, such as a theme, to the trash.
pub fn trash(file: &Path) -> io::Result<()> {
    trash::delete(file).map_err(io::Error::other)
}

/// trashAfterUpload: `file` goes to the trash, never deleted (the link may die, and the
/// trash then holds the only copy), and its entry keeps the link without it.
pub fn trash_uploaded(file: &Path) -> io::Result<()> {
    Store::default_location()?.trash_uploaded(file)
}

/// Adds a capture just saved at `file` to the default store. A failure is printed on
/// stderr and never fails the capture, which is on disk already; the entry then comes
/// back without a thumbnail, for this session only.
/// True when `a` and `b` resolve to the same existing file (as two case variants of
/// one name do on a case-insensitive volume).
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        matches!((fs::symlink_metadata(a), fs::symlink_metadata(b)), (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino())
    }
    #[cfg(not(unix))]
    {
        matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
    }
}

/// `name` as a file beside `file`, with `file`'s extension unless it already ends in it.
fn renamed(file: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty()
        || name.starts_with('.')
        || name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control())
    {
        return None;
    }
    let ext = file.extension().map(|e| e.to_string_lossy()).unwrap_or_default();
    let has = ext.is_empty() || Path::new(name).extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(&ext));
    Some(file.with_file_name(if has { name.to_owned() } else { format!("{name}.{ext}") }))
}

pub fn record(file: &Path, image: &RgbaImage) -> Entry {
    Store::default_location().and_then(|store| store.add(file, image)).unwrap_or_else(|e| {
        eprintln!("unisic: capture history: {e}");
        Entry::new(file, image)
    })
}

/// `Store::refresh` on the default store, for a capture the editor saved over. A failure
/// is printed on stderr and leaves the old thumbnail.
pub fn refresh(file: &Path, image: &RgbaImage) {
    if let Err(e) = Store::default_location().and_then(|store| store.refresh(file, image)) {
        eprintln!("unisic: capture history: {e}");
    }
}

/// Whether `file` is a WebP that moves, from its first bytes.
pub fn animated_webp(file: &Path) -> bool {
    file.extension().is_some_and(|e| e.eq_ignore_ascii_case("webp")) && moving_webp(file)
}

/// `animated_webp` whatever the name: the trash may add a number after the extension.
fn moving_webp(file: &Path) -> bool {
    use std::io::Read;
    let mut head = [0; 21];
    fs::File::open(file).is_ok_and(|mut f| f.read_exact(&mut head).is_ok())
        && &head[8..16] == b"WEBPVP8X"
        && head[20] & 0x02 != 0
}

/// `record` for a recording, see `Store::add_recording`.
pub fn record_recording(file: &Path, kind: &str, origin: &str, poster: Option<&RgbaImage>) -> Entry {
    Store::default_location().and_then(|store| store.add_recording(file, kind, origin, poster)).unwrap_or_else(|e| {
        eprintln!("unisic: capture history: {e}");
        Entry { kind: kind.into(), origin: origin.into(), ..Entry::new(file, poster.unwrap_or(&RgbaImage::new(0, 0))) }
    })
}

/// How old a thumbnail no entry points at must be before it counts as left over.
const ORPHAN_AGE: std::time::Duration = std::time::Duration::from_secs(60);

/// HistoryStore's pruneMissing and sweepThumbs: drops an entry whose file is gone from a
/// folder that is still there (a missing folder may be an unmounted drive), forgets a
/// thumbnail that is gone, and deletes the PNGs in `thumbs` no entry points at, which a
/// crash between writing a thumbnail and the list leaves behind. True when an entry changed.
fn reconcile(entries: &mut Vec<Entry>, thumbs: &Path) -> bool {
    let before = entries.len();
    let mut dropped = Vec::new();
    entries.retain(|e| {
        let keep = e.file.exists() || !e.file.parent().is_some_and(Path::exists);
        if !keep {
            dropped.extend(e.thumb.clone());
        }
        keep
    });
    let mut changed = entries.len() != before;
    for e in entries.iter_mut() {
        if e.thumb.as_ref().is_some_and(|t| !t.exists()) {
            e.thumb = None;
            changed = true;
        }
    }
    let kept: HashSet<&Path> = entries.iter().filter_map(|e| e.thumb.as_deref()).collect();
    // An unknown one may be a capture whose entry is not in the list yet: the original
    // writes the list 500 ms after the PNG, and `add_entry` here writes the PNG first too.
    let settled = |f: &fs::DirEntry| f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age > ORPHAN_AGE));
    for f in fs::read_dir(thumbs).into_iter().flatten().flatten() {
        let path = f.path();
        let stray = dropped.contains(&path) || settled(&f);
        if stray && path.extension().is_some_and(|x| x == "png") && !kept.contains(path.as_path()) {
            let _ = fs::remove_file(path);
        }
    }
    changed
}

/// QImage::scaled(w, h, Qt::KeepAspectRatio) as QSize::scaled computes it: the largest size
/// with the image's aspect ratio inside the box, sides rounded down, at least 1. Small
/// images grow to fill it too.
fn fit(w: u32, h: u32, box_w: u32, box_h: u32) -> (u32, u32) {
    let (w, h, box_w, box_h) = (w as u64, h as u64, box_w as u64, box_h as u64);
    let by_height = box_h * w / h;
    let (nw, nh) = if by_height <= box_w { (by_height, box_h) } else { (box_w, box_w * h / w) };
    (nw.max(1) as u32, nh.max(1) as u32)
}

fn thumb_png(picture: &RgbaImage) -> io::Result<Vec<u8>> {
    let mut png = Vec::new();
    make_thumb(picture).write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(io::Error::other)?;
    Ok(png)
}

/// `imageops::resize` with FilterType::Nearest, to the pixel (hence its f32 sums), without
/// the f32 copy it makes on the way: 16.6 MB for a 1920x1080 capture.
fn nearest(src: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let pick = |from: u32, to: u32| -> Vec<u32> {
        let ratio = from as f32 / to as f32;
        (0..to).map(|at| (((at as f32 + 0.5) * ratio) as u32).min(from - 1)).collect()
    };
    let (columns, rows) = (pick(src.width(), w), pick(src.height(), h));
    RgbaImage::from_fn(w, h, |x, y| *src.get_pixel(columns[x as usize], rows[y as usize]))
}

/// makeThumb: within 480x300, first a nearest-neighbour pass to within 960x600 so the
/// smooth pass works on about half a megapixel instead of a whole screen.
fn make_thumb(src: &RgbaImage) -> RgbaImage {
    let fast;
    let src = if src.width() > 960 || src.height() > 600 {
        let (w, h) = fit(src.width(), src.height(), 960, 600);
        fast = nearest(src, w, h);
        &fast
    } else {
        src
    };
    let (w, h) = fit(src.width(), src.height(), 480, 300);
    imageops::resize(src, w, h, FilterType::Triangle)
}

#[cfg(test)]
mod tests {
    use super::*;


    #[cfg(target_os = "linux")]
    #[test]
    fn a_watch_wakes_when_the_list_is_written_and_not_before() {
        let dir = std::env::temp_dir().join(format!("unisic-history-watch-{}", std::process::id()));
        let store = Store::new(dir.clone());
        let mut watch = store.watch().unwrap();
        let (woke, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || woke.send(watch.wait().ok()));
        // Another file in the folder is not the list.
        fs::write(dir.join("other.json"), "[]").unwrap();
        assert!(heard.recv_timeout(std::time::Duration::from_millis(200)).is_err());
        store.write(&[]).unwrap();
        assert_eq!(heard.recv_timeout(std::time::Duration::from_secs(5)), Ok(Some(Change::List)));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_capture_deleted_elsewhere_wakes_the_watch_once_its_folder_settles() {
        let dir = temp("folder-watch");
        let store = Store::new(dir.join("store"));
        let shots = dir.join("shots");
        fs::create_dir_all(&shots).unwrap();
        let image = RgbaImage::new(4, 4);
        let file = shots.join("a.png");
        image.save(&file).unwrap();
        store.add(&file, &image).unwrap();
        let mut watch = store.watch().unwrap();
        let list = store.load().unwrap();
        watch.follow(&list);
        assert_eq!(watch.folders.len(), 1);
        // Let go once no entry is in it, and taken again.
        watch.follow(&[]);
        assert!(watch.folders.is_empty());
        watch.follow(&list);
        let (woke, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || woke.send(watch.wait().ok()));
        let at = std::time::Instant::now();
        fs::remove_file(&file).unwrap();
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(Some(Change::Folder)));
        assert!(at.elapsed() >= SETTLE);
        assert!(store.load().unwrap().is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_dropped_folder_watch_is_forgotten_and_readded() {
        let dir = temp("dropped-watch");
        let store = Store::new(dir.join("store"));
        let shots = dir.join("shots");
        fs::create_dir_all(&shots).unwrap();
        let image = RgbaImage::new(4, 4);
        let file = shots.join("a.png");
        image.save(&file).unwrap();
        store.add(&file, &image).unwrap();
        let mut watch = store.watch().unwrap();
        let list = store.load().unwrap();
        watch.follow(&list);
        assert_eq!(watch.folders.len(), 1);
        // Deleting the folder makes the kernel send IN_IGNORED and drop its watch.
        fs::remove_dir_all(&shots).unwrap();
        assert_eq!(watch.wait().unwrap(), Change::Folder);
        assert!(watch.folders.is_empty());
        // Recreating the folder lets follow() add a fresh watch that sees new changes.
        fs::create_dir_all(&shots).unwrap();
        image.save(&file).unwrap();
        watch.follow(&list);
        assert_eq!(watch.folders.len(), 1);
        let (woke, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || woke.send(watch.wait().ok()));
        fs::remove_file(&file).unwrap();
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(Some(Change::Folder)));
        let _ = fs::remove_dir_all(dir);
    }

    // What reached on_problem in this run, from every test that listens.
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn listen() {
        on_problem(|text| SAID.lock().unwrap_or_else(PoisonError::into_inner).push(text));
    }

    fn said(text: &str) -> bool {
        SAID.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|t| t.starts_with(text))
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-history-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_cpp_unisics_list_is_read_and_two_captures_in_one_second_stay_apart() {
        let dir = temp("cpp");
        let file = serde_json::to_string(&dir.join("a.png")).unwrap();
        let entry = |fav: bool| format!(r#"{{"deleteUrl":"","fav":{fav},"file":{file},"kind":"image","thumb":"","ts":"2026-12-16T18:39:14","url":""}}"#);
        fs::write(dir.join("history.json"), format!("[{},{}]", entry(true), entry(false))).unwrap();
        let entries = Store::new(&dir).read().unwrap();
        let local = "2026-12-16T18:39:14".parse::<jiff::civil::DateTime>().unwrap().to_zoned(jiff::tz::TimeZone::system()).unwrap().timestamp();
        assert_eq!(entries.iter().map(|e| (e.favorite, e.time)).collect::<Vec<_>>(), [(true, local), (false, local - jiff::SignedDuration::from_nanos(1))]);
        assert_eq!((entries[0].width, entries[0].size), (0, 0));
    }

    #[test]
    fn a_damaged_list_keeps_the_thumbnails_it_names() {
        let dir = temp("damaged");
        fs::create_dir_all(dir.join("thumbs")).unwrap();
        fs::write(dir.join("thumbs/1.png"), b"x").unwrap();
        fs::write(dir.join("history.json"), b"[{").unwrap();
        assert!(Store::new(&dir).load().unwrap().is_empty());
        assert!(dir.join("thumbs/1.png").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    fn entry(file: &Path, thumb: Option<&Path>) -> Entry {
        Entry {
            file: file.into(),
            thumb: thumb.map(Into::into),
            kind: "image".into(),
            time: "2025-06-14T12:32:08Z".parse().unwrap(),
            width: 1920,
            height: 1080,
            size: 1234,
            favorite: false,
            url: String::new(),
            origin: String::new(),
            delete_url: String::new(),
        }
    }

    #[test]
    fn the_nearest_pass_picks_the_pixels_image_would() {
        for (w, h) in [(1920, 1080), (2560, 1440), (1921, 1081), (3840, 2160), (961, 1), (1, 601), (1367, 769), (7680, 2160)] {
            // Every pixel names its place, so only the same pick is equal.
            let src = RgbaImage::from_fn(w, h, |x, y| image::Rgba((x | y << 16).to_le_bytes()));
            let (to_w, to_h) = fit(w, h, 960, 600);
            assert!(nearest(&src, to_w, to_h) == imageops::resize(&src, to_w, to_h, FilterType::Nearest), "{w}x{h}");
        }
    }

    #[test]
    fn thumb_size_follows_qt_keep_aspect_ratio() {
        assert_eq!(fit(1920, 1080, 480, 300), (480, 270));
        assert_eq!(fit(5120, 1440, 960, 600), (960, 270));
        assert_eq!(fit(1080, 1920, 480, 300), (168, 300));
        // Rounded down, as QSize::scaled's integer division: 960 * 768 / 1366 = 539.7.
        assert_eq!(fit(1366, 768, 960, 600), (960, 539));
        assert_eq!(fit(100, 50, 480, 300), (480, 240));
        assert_eq!(fit(1, 1000, 480, 300), (1, 300));
        assert_eq!(fit(5000, 1, 480, 300), (480, 1));
        assert_eq!(make_thumb(&RgbaImage::new(5120, 1440)).dimensions(), (480, 135));
        assert_eq!(make_thumb(&RgbaImage::new(800, 600)).dimensions(), (400, 300));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_deleted_data_folder_ends_the_watch() {
        let store = Store::new(temp("no-data"));
        let mut watch = store.watch().unwrap();
        fs::remove_dir_all(store.dir()).unwrap();
        let (woke, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || woke.send((watch.wait().is_err(), watch)));
        let (ended, _watch) = heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(ended);
        // The caller makes the next one while this one is still there.
        assert!(store.watch().is_ok());
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn json_round_trip_keeps_the_original_keys() {
        let dir = temp("json");
        let store = Store::new(&dir);
        let older = Entry { time: "2025-06-14T12:32:07Z".parse().unwrap(), ..entry(&dir.join("b.png"), None) };
        let list = vec![entry(&dir.join("a.png"), Some(&dir.join("thumbs/1.png"))), older];
        store.write(&list).unwrap();
        let back = store.read().unwrap();
        let raw = fs::read_to_string(store.json()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(back, list);
        let local = list[0].time.to_zoned(jiff::tz::TimeZone::system()).datetime();
        for key in ["\"file\"".to_string(), "\"thumb\"".into(), "\"kind\"".into(), "\"fav\":false".into(), format!("\"ts\":\"{local}\"")] {
            assert!(raw.contains(&key), "{key} in {raw}");
        }
    }

    #[test]
    fn an_entry_it_cannot_read_is_left_out_and_the_rest_kept() {
        let dir = temp("lenient");
        let shot = dir.join("a.png");
        fs::write(&shot, b"x").unwrap();
        let mtime = jiff::Timestamp::try_from(fs::metadata(&shot).unwrap().modified().unwrap()).unwrap();
        let file = serde_json::to_string(&shot).unwrap();
        let list = format!(r#"[{{"file":{file},"ts":""}},{{"file":{file},"ts":"2026-12-16T18:39:14","kind":"video"}},{{"ts":"2026-12-16T18:39:15"}}]"#);
        fs::write(dir.join("history.json"), &list).unwrap();
        let entries = Store::new(&dir).read().unwrap();
        let aside = fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).find(|f| f.to_string_lossy().contains("history.json.broken-"));
        let kept = aside.map(|a| fs::read_to_string(a).unwrap());
        let rewritten = fs::read_to_string(dir.join("history.json")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[0].kind.as_str(), entries[0].time), ("image", mtime));
        assert_eq!(entries[1].kind, "video");
        assert_eq!(kept.as_deref(), Some(list.as_str()));
        assert!(!rewritten.contains("18:39:15"));
    }

    #[test]
    fn unreadable_json_is_set_aside() {
        listen();
        let dir = temp("broken");
        let store = Store::new(&dir);
        fs::write(store.json(), "[{\"file\": ").unwrap();
        let back = store.read().unwrap();
        let aside = fs::read_dir(&dir).unwrap().flatten().map(|f| f.path()).find(|f| f.to_string_lossy().contains("history.json.broken-"));
        fs::remove_dir_all(&dir).unwrap();
        assert!(back.is_empty());
        let aside = aside.expect("set aside");
        assert!(said(&format!("Your capture history was damaged. It was kept as {} and a new history started.", aside.display())));
    }

    #[cfg(unix)]
    #[test]
    fn a_list_that_cannot_be_saved_is_said_and_still_loads() {
        use std::os::unix::fs::PermissionsExt;
        listen();
        let dir = temp("read-only");
        let store = Store::new(&dir);
        // Its folder is not there, so it stays; its thumbnail is gone, so a load would write.
        let kept = entry(&dir.join("unmounted/a.png"), Some(&dir.join("thumbs/gone.png")));
        store.write(std::slice::from_ref(&kept)).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let loaded = store.load();
        let starred = store.set_favorite(&[kept.id()], true);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded.unwrap(), [Entry { thumb: None, ..kept }]);
        assert!(starred.is_err());
        assert!(said("Couldn't save the capture history: "));
    }

    #[test]
    fn size_and_pixels_come_from_the_file_as_it_is_now() {
        let dir = temp("live");
        let file = dir.join("shot.png");
        RgbaImage::new(5, 3).save(&file).unwrap();
        let mut shot = entry(&file, None);
        shot.read_file();
        assert_eq!((shot.width, shot.height, shot.size), (5, 3, fs::metadata(&file).unwrap().len()));
        // A recording keeps its poster's size in pixels.
        let mut clip = Entry { kind: "video".into(), ..entry(&file, None) };
        clip.read_file();
        assert_eq!((clip.width, clip.height), (1920, 1080));
        // A header this build cannot read keeps the saved pixels; a file that is gone has nothing.
        fs::write(&file, b"not a png").unwrap();
        let mut odd = entry(&file, None);
        odd.read_file();
        assert_eq!((odd.width, odd.height, odd.size), (1920, 1080, 9));
        fs::remove_file(&file).unwrap();
        shot.read_file();
        assert_eq!((shot.width, shot.height, shot.size), (0, 0, 0));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_capture_saved_over_gets_a_new_thumbnail_and_an_unknown_file_an_entry() {
        let dir = temp("refresh");
        let store = Store::new(dir.join("store"));
        let file = dir.join("shot.png");
        let image = RgbaImage::new(4, 4);
        image.save(&file).unwrap();
        let old = store.add(&file, &image).unwrap().thumb.unwrap();
        let wider = RgbaImage::new(8, 2);
        wider.save(&file).unwrap();
        let saved = store.refresh(&file, &wider).unwrap();
        let thumb = saved.thumb.clone().unwrap();
        assert!(thumb != old && thumb.exists() && !old.exists());
        assert_eq!(image::image_dimensions(&thumb).unwrap(), fit(8, 2, 480, 300));
        assert_eq!((saved.width, saved.height), (8, 2));
        assert_eq!(store.load().unwrap(), [saved]);
        let other = dir.join("other.png");
        wider.save(&other).unwrap();
        store.refresh(&other, &wider).unwrap();
        assert_eq!(store.load().unwrap().len(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_uploaded_file_moved_out_leaves_its_entry_with_the_link_alone() {
        let dir = temp("moved-out");
        let store = Store::new(dir.join("store"));
        let file = dir.join("shot.png");
        let image = RgbaImage::new(4, 4);
        image.save(&file).unwrap();
        store.add(&file, &image).unwrap();
        store.set_links(&file, "https://h.test/x", "").unwrap();
        // A mover that fails leaves the file and the entry as they were.
        assert!(store.move_out(&file, |_| Err(io::Error::other("no trash"))).is_err());
        assert_eq!(store.load().unwrap()[0].file, file);
        store.move_out(&file, |f| fs::remove_file(f)).unwrap();
        let entries = store.load().unwrap();
        assert_eq!((entries.len(), entries[0].file.as_os_str().is_empty(), entries[0].url.as_str()), (1, true, "https://h.test/x"));
        // A picture that was never saved gets the same kind of entry, with a thumbnail.
        store.add_link(&image, "https://h.test/y", "https://h.test/del").unwrap();
        let entries = store.load().unwrap();
        let new = &entries[0];
        assert_eq!((entries.len(), new.file.as_os_str().is_empty(), new.url.as_str(), new.delete_url.as_str()), (2, true, "https://h.test/y", "https://h.test/del"));
        assert!(new.thumb.as_ref().is_some_and(|t| t.exists()) && (new.width, new.height) == (4, 4));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reconcile_drops_missing_files_and_stray_thumbs() {
        let dir = temp("reconcile");
        let thumbs = dir.join("thumbs");
        fs::create_dir_all(&thumbs).unwrap();
        let touch = |name: &str| {
            let p = dir.join(name);
            fs::write(&p, b"x").unwrap();
            p
        };
        let (kept, kept_thumb) = (touch("kept.png"), touch("thumbs/kept.png"));
        let gone_thumb = touch("thumbs/gone.png");
        let orphan = touch("thumbs/orphan.png");
        let old = std::time::SystemTime::now() - ORPHAN_AGE * 2;
        fs::File::options().write(true).open(&orphan).unwrap().set_modified(old).unwrap();
        // Written a moment ago, its entry not in the list yet: kept.
        let fresh = touch("thumbs/fresh.png");
        let other = touch("thumbs/notes.txt");
        let mut entries = vec![
            entry(&kept, Some(&kept_thumb)),
            // Deleted while the app was closed: the entry and its thumbnail go.
            entry(&dir.join("deleted.png"), Some(&gone_thumb)),
            // Its whole folder is missing, perhaps an unmounted drive: kept.
            entry(&dir.join("unmounted/x.png"), None),
            // Its thumbnail is gone: the entry stays without one.
            entry(&kept, Some(&thumbs.join("lost.png"))),
        ];
        let changed = reconcile(&mut entries, &thumbs);
        let again = reconcile(&mut entries.clone(), &thumbs);
        let left = |p: &Path| p.exists();
        let files = (left(&kept_thumb), left(&gone_thumb), left(&orphan), left(&fresh), left(&other));
        fs::remove_dir_all(&dir).unwrap();
        assert!(changed && !again);
        assert_eq!(entries, [entry(&kept, Some(&kept_thumb)), entry(&dir.join("unmounted/x.png"), None), entry(&kept, None)]);
        assert_eq!(files, (true, false, false, true, true));
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_list_stays_linked() {
        let dir = temp("linked");
        let (data, real) = (dir.join("data"), dir.join("dotfiles/history.json"));
        fs::create_dir_all(real.parent().unwrap()).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::write(&real, b"[]").unwrap();
        std::os::unix::fs::symlink(&real, data.join("history.json")).unwrap();
        let file = dir.join("a.png");
        let image = RgbaImage::new(4, 4);
        image.save(&file).unwrap();
        Store::new(data.clone()).add(&file, &image).unwrap();
        let linked = fs::symlink_metadata(data.join("history.json")).unwrap().file_type().is_symlink();
        let text = fs::read_to_string(&real).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(linked && text.contains("a.png"));
    }

    #[test]
    fn remove_star_and_rename_go_through_the_file() {
        let dir = temp("edit");
        let store = Store::new(dir.join("data"));
        let shot = |name: &str| {
            let file = dir.join(name);
            let image = RgbaImage::from_pixel(8, 6, image::Rgba([200, 40, 90, 255]));
            image.save(&file).unwrap();
            store.add(&file, &image).unwrap()
        };
        let (plain, starred) = (shot("plain.png"), shot("starred.png"));
        store.set_favorite(&[starred.id()], true).unwrap();
        assert!(!store.delete_file(&starred.file).unwrap() && starred.file.exists(), "an editor deletes no starred capture");
        assert!(store.delete_file(&dir.join("never.png")).is_err());
        // HistoryFilterTest::batchDeleteSkipsStarred.
        let removed = store.remove(&[plain.id(), starred.id()]).unwrap();
        let left = store.load().unwrap();
        let thumbs = (plain.thumb.as_ref().unwrap().exists(), starred.thumb.as_ref().unwrap().exists());
        // The entry goes, the file is the caller's to trash.
        let file_left = plain.file.exists();

        let renamed = store.rename(&starred.file, "kept").unwrap();
        let clash = shot("clash.png");
        let refused = store.rename(&clash.file, "kept.png");
        let bad = [store.rename(&clash.file, "../up.png").is_err(), store.rename(&clash.file, " ").is_err(), store.rename(&dir.join("gone.png"), "x.png").is_err()];
        // Outside the history the file is renamed all the same; a dot in the name is no extension.
        let loose = dir.join("loose.png");
        fs::write(&loose, b"x").unwrap();
        let loose = store.rename(&loose, "report v1.2").unwrap();
        let after = store.load().unwrap();
        let on_disk = (dir.join("kept.png").exists(), dir.join("starred.png").exists(), dir.join("clash.png").exists());
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(removed.iter().map(Entry::id).collect::<Vec<_>>(), [plain.id()]);
        assert_eq!(left.iter().map(|e| (e.id(), e.favorite)).collect::<Vec<_>>(), [(starred.id(), true)]);
        assert_eq!(thumbs, (false, true));
        assert!(file_left);
        assert_eq!((renamed, loose), (dir.join("kept.png"), dir.join("report v1.2.png")));
        assert!(refused.is_err() && bad == [true; 3]);
        assert_eq!(after.iter().map(|e| e.file.clone()).collect::<Vec<_>>(), [dir.join("clash.png"), dir.join("kept.png")]);
        assert_eq!(on_disk, (true, false, true));
    }

    #[test]
    fn a_recording_is_listed_with_its_kind_and_poster() {
        let dir = temp("recording");
        let store = Store::new(dir.join("data"));
        fs::write(dir.join("a.gif"), b"gif").unwrap();
        fs::write(dir.join("renamed-by-user.mp4"), b"mp4!").unwrap();
        let poster = RgbaImage::from_pixel(640, 360, image::Rgba([1, 2, 3, 255]));
        let gif = store.add_recording(&dir.join("a.gif"), "gif", "", Some(&poster)).unwrap();
        let clip = store.add_recording(&dir.join("renamed-by-user.mp4"), "video", "replay", None).unwrap();
        // HistoryFilterTest::replayOriginSurvivesReload.
        let loaded = store.load().unwrap();
        let thumb = image::open(gif.thumb.as_ref().unwrap()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded, [clip.clone(), gif.clone()]);
        assert_eq!((gif.kind.as_str(), gif.category(), gif.size, gif.width, gif.height), ("gif", "gif", 3, 640, 360));
        assert_eq!((thumb.width(), thumb.height()), (480, 270));
        assert_eq!((clip.kind.as_str(), clip.category(), clip.thumb.is_none(), clip.size), ("video", "replay", true, 4));
    }

    #[test]
    fn file_is_for_game_matches_the_whole_field() {
        let is = |file: &str, tag: &str| file_is_for_game(Path::new(file), tag);
        let doom_eternal = "/c/Unisic_Replay_2026-12-04_16-09-30_Doom Eternal.mp4";
        assert!(is(doom_eternal, "Doom Eternal"));
        assert!(!is(doom_eternal, "Eternal"));
        assert!(!is(doom_eternal, "Doom"));
        assert!(!is("/c/Unisic_Replay_2026-12-04_16-09-30_Super_Doom.mp4", "Doom"));
        assert!(is("/c/Unisic_Session_2026-12-04_16-09-30_Doom-2.mp4", "Doom"));
        assert!(is("/c/Unisic_Session_2026-12-04_16-09-30_Doom-2.mp4", "Doom-2"));
        assert!(is("/c/Unisic_Session_2026-12-04_16-09-30_Doom-trimmed-1.mp4", "Doom"));
        assert!(!is("/c/Unisic_Replay_2026-12-04_16-09-30.mp4", "Doom"));
        assert!(!is("/c/My clip_Doom.mp4", "Doom"));
        assert!(!is(doom_eternal, ""));
    }

    #[test]
    fn add_puts_the_newest_first_with_a_thumbnail() {
        let dir = temp("add");
        let store = Store::new(dir.join("data"));
        let shot = |name: &str, w, h| {
            let file = dir.join(name);
            let image = RgbaImage::from_pixel(w, h, image::Rgba([200, 40, 90, 255]));
            image.save(&file).unwrap();
            store.add(&file, &image).unwrap()
        };
        let a = shot("a.png", 1920, 1080);
        let b = shot("b.png", 640, 400);
        // An upload's links go on the entry of its file, and only there.
        assert!(store.set_links(&dir.join("a.png"), "https://h.test/a", "https://h.test/del").unwrap());
        assert!(!store.set_links(&dir.join("absent.png"), "x", "").unwrap());
        let a = Entry { url: "https://h.test/a".into(), delete_url: "https://h.test/del".into(), ..a };
        assert!(fs::read_to_string(store.json()).unwrap().contains("\"deleteUrl\":\"https://h.test/del\""));
        let loaded = store.load().unwrap();
        let thumb = image::open(b.thumb.as_ref().unwrap()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded, [b.clone(), a]);
        assert_eq!((b.width, b.height, b.kind.as_str()), (640, 400, "image"));
        assert!(b.size > 0);
        assert_eq!((thumb.width(), thumb.height()), (480, 300));
    }

    #[test]
    fn an_unsaved_capture_and_a_trashed_upload_keep_their_entry_for_the_link() {
        let dir = temp("unsaved");
        let store = Store::new(dir.join("data"));
        let image = RgbaImage::from_pixel(8, 6, image::Rgba([1, 2, 3, 255]));
        let unsaved = store.add(Path::new(""), &image).unwrap();
        let file = dir.join("up.png");
        image.save(&file).unwrap();
        let uploaded = store.add(&file, &image).unwrap();
        assert!(store.set_links_by_id(unsaved.id(), "https://h.test/u", "").unwrap());
        assert!(store.set_links(&file, "https://h.test/f", "").unwrap());
        // As trash_uploaded leaves it, without touching the user's trash.
        store.move_out(&file, |f| fs::remove_file(f)).unwrap();
        let loaded = store.load().unwrap();
        let gone = store.set_links_by_id(12345, "x", "").unwrap();
        // The card's save of the unsaved one lands on that same entry.
        image.save(&file).unwrap();
        assert!(store.set_file_by_id(unsaved.id(), &file).unwrap());
        let saved = store.load().unwrap().into_iter().find(|e| e.id() == unsaved.id()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((saved.file, saved.url.as_str()), (file, "https://h.test/u"));
        let links: Vec<_> = loaded.iter().map(|e| (e.file.clone(), e.url.as_str(), e.thumb.is_some())).collect();
        assert_eq!(links, [(PathBuf::new(), "https://h.test/f", true), (PathBuf::new(), "https://h.test/u", true)]);
        assert_eq!((unsaved.width, uploaded.id() != unsaved.id(), gone), (8, true, false));
    }

    #[test]
    fn unlink_forgets_an_upload_and_relink_brings_it_back() {
        let dir = temp("unlink");
        let store = Store::new(dir.join("data"));
        let image = RgbaImage::from_pixel(8, 6, image::Rgba([1, 2, 3, 255]));
        let file = dir.join("kept.png");
        image.save(&file).unwrap();
        store.add(&file, &image).unwrap();
        store.set_links(&file, "https://f.test/f/a.png", "https://f.test/app?delete=a.png").unwrap();
        store.add_link(&image, "https://f.test/f/b.png", "https://f.test/app?delete=b.png").unwrap();
        store.add_link(&image, "https://h.test/c", "").unwrap();
        let all = store.load().unwrap();
        for thumb in all.iter().filter_map(|e| e.thumb.as_ref()) {
            let old = std::time::SystemTime::now() - ORPHAN_AGE * 2;
            fs::OpenOptions::new().write(true).open(thumb).unwrap().set_modified(old).unwrap();
        }
        let gone = store.unlink(&["https://f.test/app?delete=a.png".into(), "https://f.test/app?delete=b.png".into()]).unwrap();
        let left: Vec<_> = store.load().unwrap().into_iter().map(|e| (e.file, e.url)).collect();
        store.relink(&gone).unwrap();
        let back = store.load().unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, [(PathBuf::new(), "https://h.test/c".to_string()), (file, String::new())]);
        // The thumbnail of the entry that went is still there.
        assert_eq!(back, all);
    }

    #[test]
    fn the_cap_spares_starred_entries() {
        let entry = |n: usize, favorite: bool| Entry { favorite, ..Entry::new(Path::new(&format!("/c/{n}.png")), &RgbaImage::new(1, 1)) };
        // Newest first: the two oldest are starred, so the oldest plain ones go instead.
        let mut list: Vec<Entry> = (0..LIMIT + 2).map(|n| entry(n, n >= LIMIT)).collect();
        let gone = cap(&mut list);
        assert_eq!(gone.iter().map(|e| e.file.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>(), [format!("{}.png", LIMIT - 1), format!("{}.png", LIMIT - 2)]);
        assert_eq!(list.len(), LIMIT);
        assert!(list[LIMIT - 2].favorite && list[LIMIT - 1].favorite);
        // HistoryStoreTest: everything starred runs past the cap.
        let mut starred: Vec<Entry> = (0..LIMIT + 3).map(|n| entry(n, true)).collect();
        assert!(cap(&mut starred).is_empty());
        assert_eq!(starred.len(), LIMIT + 3);
    }

    #[test]
    fn rename_rejects_cross_platform_invalid_chars_and_never_replaces_case_clash() {
        let dir = temp("rename-safe");
        let store = Store::new(dir.join("data"));
        let shot = dir.join("shot.png");
        fs::write(&shot, b"lower").unwrap();
        for bad in ["C:name", "a/b", "a\\b", "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b", "a\nb", ".hidden"] {
            assert!(renamed(&shot, bad).is_none(), "{bad} should be rejected");
            assert!(store.rename(&shot, bad).is_err(), "{bad} should fail");
        }
        let upper = dir.join("SHOT.png");
        if !same_file(&shot, &upper) {
            fs::write(&upper, b"upper").unwrap();
            assert!(store.rename(&shot, "SHOT").is_err());
            assert_eq!(fs::read(&shot).unwrap(), b"lower");
            assert_eq!(fs::read(&upper).unwrap(), b"upper");
        }
        let only = dir.join("only.png");
        fs::write(&only, b"one").unwrap();
        let renamed_only = store.rename(&only, "ONLY").unwrap();
        assert_eq!(renamed_only, dir.join("ONLY.png"));
        assert_eq!(fs::read(&renamed_only).unwrap(), b"one");
        fs::remove_dir_all(&dir).unwrap();
    }
}
