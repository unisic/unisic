// Capture history after unisic/src/history/HistoryStore.cpp: history.json, the entries
// newest first, and thumbs/, one small PNG per entry, in this app's own data directory.
// Ported so far: adding a saved screenshot, loading, and the startup reconciliation.
// Everything here blocks; call it off the UI thread.

pub mod label;

use image::{
    RgbaImage,
    imageops::{self, FilterType},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// HistoryStore's cap: past it the oldest entry goes, with its thumbnail.
pub const LIMIT: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub file: PathBuf,
    /// A PNG in thumbs/; None when there is none, or it was found missing.
    pub thumb: Option<PathBuf>,
    /// "image", "gif" or "video".
    pub kind: String,
    #[serde(rename = "ts")]
    pub time: jiff::Timestamp,
    pub width: u32,
    pub height: u32,
    /// Bytes, when the capture was saved.
    pub size: u64,
    /// The link of the last upload, and the link that deletes it; empty when none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, rename = "deleteUrl", skip_serializing_if = "String::is_empty")]
    pub delete_url: String,
}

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
            url: String::new(),
            delete_url: String::new(),
        }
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

    /// UNISIC_GPUI_DATA when set, for dev runs; else ~/.local/share/app.unisic.UnisicGpui
    /// (the platform's data folder elsewhere), apart from the C++ Unisic's history.
    pub fn default_location() -> io::Result<Self> {
        let dir = std::env::var_os("UNISIC_GPUI_DATA")
            .map(PathBuf::from)
            .or_else(|| dirs::data_dir().map(|d| d.join("app.unisic.UnisicGpui")))
            .ok_or_else(|| io::Error::other("no data folder"))?;
        Ok(Self::new(std::path::absolute(dir)?))
    }

    fn json(&self) -> PathBuf {
        self.dir.join("history.json")
    }

    fn thumbs(&self) -> PathBuf {
        self.dir.join("thumbs")
    }

    /// The entries, newest first, reconciled with the disk as HistoryStore does at startup.
    pub fn load(&self) -> io::Result<Vec<Entry>> {
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.read()?;
        if reconcile(&mut entries, &self.thumbs()) {
            self.write(&entries)?;
        }
        Ok(entries)
    }

    /// Records the capture just saved at `file`, its thumbnail made from `image`, the
    /// picture still in memory, so the file is never read back.
    pub fn add(&self, file: &Path, image: &RgbaImage) -> io::Result<Entry> {
        self.insert(Entry::new(file, image), Some(image))
    }

    /// Records the recording just finished at `file`: `kind` is "gif" or "video", the size
    /// is the recording's own and `poster` is a frame of it for the thumbnail, if there is one.
    pub fn add_media(&self, file: &Path, kind: &str, width: u32, height: u32, poster: Option<&RgbaImage>) -> io::Result<Entry> {
        let entry = Entry { kind: kind.into(), width, height, ..Entry::new(file, &RgbaImage::new(0, 0)) };
        self.insert(entry, poster)
    }

    fn insert(&self, mut entry: Entry, image: Option<&RgbaImage>) -> io::Result<Entry> {
        if let Some(image) = image {
            let mut png = Vec::new();
            make_thumb(image).write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(io::Error::other)?;
            fs::create_dir_all(self.thumbs())?;
            let thumb = self.thumbs().join(format!("{}.png", entry.time.as_nanosecond()));
            fs::OpenOptions::new().write(true).create_new(true).open(&thumb)?.write_all(&png)?;
            entry.thumb = Some(thumb);
        }

        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.read()?;
        entries.insert(0, entry.clone());
        let evicted = entries.split_off(entries.len().min(LIMIT));
        self.write(&entries)?;
        for thumb in evicted.into_iter().filter_map(|e| e.thumb) {
            let _ = fs::remove_file(thumb);
        }
        Ok(entry)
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

    fn read(&self) -> io::Result<Vec<Entry>> {
        let raw = match fs::read(self.json()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            raw => raw?,
        };
        if raw.trim_ascii().is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_slice(&raw).or_else(|e| {
            // Set aside rather than overwritten with a list that has lost every entry.
            let aside = self.dir.join(format!("history.json.broken-{}", jiff::Timestamp::now().as_second()));
            fs::rename(self.json(), &aside)?;
            eprintln!("unisic-gpui: history.json unreadable ({e}), kept as {}; a new history starts", aside.display());
            Ok(Vec::new())
        })
    }

    /// Atomic, like QSaveFile: a crash mid-write leaves the old list, never half of one.
    fn write(&self, entries: &[Entry]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let json = serde_json::to_vec(entries).map_err(io::Error::other)?;
        let tmp = self.dir.join(format!("history.json.{}.tmp", std::process::id()));
        let written = fs::File::create(&tmp)
            .and_then(|mut f| f.write_all(&json).and_then(|()| f.sync_all()))
            .and_then(|()| fs::rename(&tmp, self.json()));
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written
    }
}

/// Adds a capture just saved at `file` to the default store. A failure is printed on
/// stderr and never fails the capture, which is on disk already; the entry then comes
/// back without a thumbnail, for this session only.
pub fn record(file: &Path, image: &RgbaImage) -> Entry {
    Store::default_location().and_then(|store| store.add(file, image)).unwrap_or_else(|e| {
        eprintln!("unisic-gpui: capture history: {e}");
        Entry::new(file, image)
    })
}

/// `record` for a recording, see `Store::add_media`.
pub fn record_media(file: &Path, kind: &str, width: u32, height: u32, poster: Option<&RgbaImage>) -> Entry {
    Store::default_location().and_then(|store| store.add_media(file, kind, width, height, poster)).unwrap_or_else(|e| {
        eprintln!("unisic-gpui: capture history: {e}");
        Entry { kind: kind.into(), width, height, ..Entry::new(file, &RgbaImage::new(0, 0)) }
    })
}

/// HistoryStore's pruneMissing and sweepThumbs: drops an entry whose file is gone from a
/// folder that is still there (a missing folder may be an unmounted drive), forgets a
/// thumbnail that is gone, and deletes the PNGs in `thumbs` no entry points at, which a
/// crash between writing a thumbnail and the list leaves behind. True when an entry changed.
fn reconcile(entries: &mut Vec<Entry>, thumbs: &Path) -> bool {
    let before = entries.len();
    entries.retain(|e| e.file.exists() || !e.file.parent().is_some_and(Path::exists));
    let mut changed = entries.len() != before;
    for e in entries.iter_mut() {
        if e.thumb.as_ref().is_some_and(|t| !t.exists()) {
            e.thumb = None;
            changed = true;
        }
    }
    let kept: HashSet<&Path> = entries.iter().filter_map(|e| e.thumb.as_deref()).collect();
    for path in fs::read_dir(thumbs).into_iter().flatten().flatten().map(|f| f.path()) {
        if path.extension().is_some_and(|x| x == "png") && !kept.contains(path.as_path()) {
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

/// makeThumb: within 480x300, first a nearest-neighbour pass to within 960x600 so the
/// smooth pass works on about half a megapixel instead of a whole screen.
fn make_thumb(src: &RgbaImage) -> RgbaImage {
    let fast;
    let src = if src.width() > 960 || src.height() > 600 {
        let (w, h) = fit(src.width(), src.height(), 960, 600);
        fast = imageops::resize(src, w, h, FilterType::Nearest);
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

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-history-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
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
            url: String::new(),
            delete_url: String::new(),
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

    #[test]
    fn json_round_trip_keeps_the_original_keys() {
        let dir = temp("json");
        let store = Store::new(&dir);
        let list = vec![entry(&dir.join("a.png"), Some(&dir.join("thumbs/1.png"))), entry(&dir.join("b.png"), None)];
        store.write(&list).unwrap();
        let back = store.read().unwrap();
        let raw = fs::read_to_string(store.json()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(back, list);
        for key in ["\"file\"", "\"thumb\"", "\"kind\"", "\"ts\":\"2025-06-14T12:32:08Z\""] {
            assert!(raw.contains(key), "{key} in {raw}");
        }
    }

    #[test]
    fn unreadable_json_is_set_aside() {
        let dir = temp("broken");
        let store = Store::new(&dir);
        fs::write(store.json(), "[{\"file\": ").unwrap();
        let back = store.read().unwrap();
        let aside = fs::read_dir(&dir).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("history.json.broken-"));
        fs::remove_dir_all(&dir).unwrap();
        assert!(back.is_empty() && aside);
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
        let files = (left(&kept_thumb), left(&gone_thumb), left(&orphan), left(&other));
        fs::remove_dir_all(&dir).unwrap();
        assert!(changed && !again);
        assert_eq!(entries, [entry(&kept, Some(&kept_thumb)), entry(&dir.join("unmounted/x.png"), None), entry(&kept, None)]);
        assert_eq!(files, (true, false, false, true));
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
    fn a_recording_keeps_its_kind_and_size() {
        let dir = temp("media");
        let store = Store::new(dir.join("data"));
        let file = dir.join("a.mp4");
        fs::write(&file, b"12345").unwrap();
        let with = store.add_media(&file, "video", 1920, 1080, Some(&RgbaImage::new(960, 540))).unwrap();
        let without = store.add_media(&file, "gif", 400, 300, None).unwrap();
        let loaded = store.load().unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded, [without.clone(), with.clone()]);
        assert_eq!((with.kind.as_str(), with.width, with.height, with.size, with.thumb.is_some()), ("video", 1920, 1080, 5, true));
        assert_eq!((without.kind.as_str(), without.thumb), ("gif", None));
    }
}
