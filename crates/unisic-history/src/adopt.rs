//! Recordings Unisic did not list itself: clips copied by hand into its folders, or a
//! folder another clip recorder filled. `find` looks, `Store::adopt` lists them.
use crate::{Entry, LIMIT, Store, thumb_png};
use image::RgbaImage;
use std::{collections::HashSet, fs, io::{self, Write as _}, path::{Path, PathBuf}, time::Duration};

/// How deep a folder is searched: Medal keeps clips at Clips/<game>/, the month folders
/// add one more.
const DEPTH: usize = 4;
/// The most files and folders one search looks at.
const VISITS: usize = 20_000;
/// A younger file may still be written, or be a recording about to be listed.
const SETTLED: Duration = Duration::from_secs(60);
/// What Medal keeps beside the clips: its working files, not recordings.
const WORK_DIRS: [&str; 8] = ["edits", "editor", "reels", "temp", "tmp", "thumbnails", "projects", "cache"];

/// The videos and GIFs in `folders`, without thumbnails. The flag says the folder is for
/// clips alone. A folder in `shared` (Videos, the home folder) holds other things too:
/// only the names Unisic and Medal give count there.
pub fn find(folders: &[(PathBuf, bool)], shared: &[PathBuf]) -> Vec<Entry> {
    let mut visits = VISITS;
    let (mut found, mut seen) = (Vec::new(), HashSet::new());
    for (folder, clips) in folders {
        let strict = folder.parent().is_none() || shared.contains(folder);
        walk(folder, *clips, strict, DEPTH, &mut visits, &mut seen, &mut found);
    }
    found
}

/// The user's own folders, which hold more than captures.
pub fn shared_folders() -> Vec<PathBuf> {
    [dirs::home_dir(), dirs::picture_dir(), dirs::video_dir(), dirs::desktop_dir(), dirs::download_dir(), dirs::document_dir()].into_iter().flatten().collect()
}

fn walk(dir: &Path, clips: bool, strict: bool, depth: usize, visits: &mut usize, seen: &mut HashSet<PathBuf>, found: &mut Vec<Entry>) {
    for item in fs::read_dir(dir).into_iter().flatten().flatten() {
        if *visits == 0 {
            return;
        }
        *visits -= 1;
        let name = item.file_name().to_string_lossy().into_owned();
        // A linked folder is not followed: it may lead back here.
        let Ok(kind) = item.file_type() else { continue };
        let path = item.path();
        if kind.is_dir() {
            // $RECYCLE.BIN and .Trash hold what was deleted.
            let skip = name.starts_with(['.', '$']) || WORK_DIRS.contains(&name.to_lowercase().as_str());
            if depth > 0 && !skip {
                walk(&path, clips, strict, depth - 1, visits, seen, found);
            }
        } else if let Some(entry) = recording(&path, &name, clips, strict) && seen.insert(path) {
            found.push(entry);
        }
    }
}

fn recording(path: &Path, name: &str, clips: bool, strict: bool) -> Option<Entry> {
    let kind = match path.extension()?.to_string_lossy().to_lowercase().as_str() {
        "gif" => "gif",
        "webp" if crate::animated_webp(path) => "gif",
        "mp4" | "webm" | "mkv" | "mov" => "video",
        _ => return None,
    };
    let medal = name.starts_with("MedalTV");
    if name.starts_with('.') || (strict && !medal && !name.starts_with("Unisic_")) {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    if !meta.is_file() || meta.len() == 0 || modified.elapsed().is_ok_and(|age| age < SETTLED) {
        return None;
    }
    let origin = match () {
        _ if kind == "gif" => "",
        _ if name.starts_with("Unisic_Session_") => "session",
        _ if medal || clips => "clip",
        _ => "",
    };
    let time = medal.then(|| medal_time(path)).flatten().or_else(|| jiff::Timestamp::try_from(modified).ok())?;
    Some(Entry { time, kind: kind.into(), origin: origin.into(), size: meta.len(), ..Entry::new(path, &RgbaImage::new(0, 0)) })
}

/// MedalTV<Game><yyyymmddHHMMSSfff>.mp4, in local time. A copy often has a newer file time.
fn medal_time(path: &Path) -> Option<jiff::Timestamp> {
    let stem = path.file_stem()?.to_str()?;
    let digits = stem.get(stem.len().checked_sub(17)?..)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |from: usize, to: usize| digits[from..to].parse::<i16>().ok();
    let b = |from| n(from, from + 2).map(|v| v as i8);
    let time = jiff::civil::DateTime::new(n(0, 4)?, b(4)?, b(6)?, b(8)?, b(10)?, b(12)?, i32::from(n(14, 17)?) * 1_000_000).ok()?;
    Some(time.to_zoned(jiff::tz::TimeZone::system()).ok()?.timestamp())
}

impl Store {
    /// Lists what is not listed yet, in order of time, and returns how many there were and
    /// how many of them fit. A full list keeps every entry it has: the newest of the found
    /// ones take the free places, and nothing listed makes room for them.
    pub fn adopt(&self, mut found: Vec<Entry>) -> io::Result<(usize, usize)> {
        // The slow part, asking the disk where each path really leads, before the lock.
        let real = |file: &Path| fs::canonicalize(file).unwrap_or_else(|_| file.into());
        let known: HashSet<PathBuf> = self.load()?.iter().map(|e| real(&e.file)).collect();
        let mut seen = HashSet::new();
        found.retain(|e| {
            let file = real(&e.file);
            !known.contains(&file) && seen.insert(file)
        });
        if found.is_empty() {
            return Ok((0, 0));
        }
        found.sort_by_key(|e| std::cmp::Reverse(e.time));
        self.change(|entries| {
            let listed: HashSet<PathBuf> = entries.iter().map(|e| e.file.clone()).collect();
            found.retain(|e| !listed.contains(&e.file));
            let new = found.len();
            found.truncate(LIMIT.saturating_sub(entries.len()));
            let taken = found.len();
            entries.append(&mut found);
            entries.sort_by_key(|e| std::cmp::Reverse(e.time));
            (new, taken)
        })
    }

    /// Recordings without a thumbnail whose file is there, newest first.
    pub fn without_poster(&self) -> io::Result<Vec<PathBuf>> {
        Ok(self.load()?.into_iter().filter(|e| e.thumb.is_none() && e.kind != "image" && e.file.is_file()).map(|e| e.file).collect())
    }

    /// Gives the recordings at these paths their thumbnails, in one write of the list.
    /// Written under the lock, as in `refresh`: a load in between would sweep them.
    pub fn set_posters(&self, posters: &[(PathBuf, RgbaImage)]) -> io::Result<()> {
        let pngs = posters.iter().map(|(file, p)| Ok((file, p.dimensions(), thumb_png(p)?))).collect::<io::Result<Vec<_>>>()?;
        let thumbs = self.thumbs();
        fs::create_dir_all(&thumbs)?;
        self.change(|entries| {
            for (file, (width, height), png) in pngs {
                let Some(entry) = entries.iter_mut().find(|e| e.file == *file && e.thumb.is_none()) else { continue };
                let thumb = thumbs.join(format!("{}.png", jiff::Timestamp::now().as_nanosecond()));
                fs::OpenOptions::new().write(true).create_new(true).open(&thumb)?.write_all(&png)?;
                (entry.thumb, entry.width, entry.height) = (Some(thumb), width, height);
            }
            Ok(())
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-adopt-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A file last changed `age` seconds ago.
    fn file(path: PathBuf, age: u64) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let f = fs::File::create(&path).unwrap();
        (&f).write_all(b"x").unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(age)).unwrap();
        path
    }

    #[test]
    fn a_medal_folder_is_listed_once_with_the_times_in_the_names() {
        let root = dir("medal");
        let old = file(root.join("v/Clips/Elden Ring/MedalTVEldenRing20240131123456789.mp4"), 90);
        let twin = file(root.join("v/Clips/Doom/MedalTVDoom20240131123456789.mp4"), 90);
        let own = file(root.join("v/2026-12/Unisic_Session_2026-12-04_16-09-30.mkv"), 90);
        for skipped in ["v/Temp/a.mp4", "v/$RECYCLE.BIN/b.mp4", "v/.Trash-1000/c.mp4", "v/shot.png"] {
            file(root.join(skipped), 90);
        }
        file(root.join("v/being-written.mp4"), 1);
        let folders = [(root.join("v"), false), (root.join("v/Clips"), true)];
        let store = Store::new(root.join("store"));
        assert_eq!(store.adopt(find(&folders, &[])).unwrap(), (3, 3));
        let list = store.load().unwrap();
        assert_eq!(list.iter().map(|e| (e.file.clone(), e.category())).collect::<HashSet<_>>(), HashSet::from([(own, "session"), (old.clone(), "replay"), (twin.clone(), "replay")]));
        let time = list.iter().find(|e| e.file == old).unwrap().time.to_zoned(jiff::tz::TimeZone::system());
        assert!(time.datetime().to_string().starts_with("2024-01-31T12:34:56"), "{time}");
        let modified = store.modified();
        assert_eq!(store.adopt(find(&folders, &[])).unwrap(), (0, 0), "a second look finds nothing");
        assert_eq!(store.modified(), modified, "and writes nothing");

        // Both have the same time in their names; each gets its own picture.
        assert_eq!(store.without_poster().unwrap().len(), 3);
        store.set_posters(&[(old.clone(), RgbaImage::new(16, 9)), (twin.clone(), RgbaImage::new(4, 3))]).unwrap();
        let list = store.load().unwrap();
        let width = |f: &Path| list.iter().find(|e| e.file == f).map(|e| (e.width, e.thumb.is_some())).unwrap();
        assert_eq!((width(&old), width(&twin)), ((16, true), (4, true)));

        // The recorder lists its own file while the search already has: one entry.
        store.add_recording(&old, "video", "replay", None).unwrap();
        assert_eq!(store.load().unwrap().iter().filter(|e| e.file == old).count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_webp_that_moves_is_a_recording_and_a_still_one_is_not() {
        let root = dir("webp");
        for (name, flags, moves) in [("a.webp", 0x1A, true), ("b.webp", 0x18, false), ("c.webp", 0, false), ("d.png", 0x1A, false)] {
            let file = root.join(name);
            fs::write(&file, [&b"RIFF\0\0\0\0WEBPVP8X\x0A\0\0\0"[..], &[flags, 0, 0, 0]].concat()).unwrap();
            assert_eq!(crate::animated_webp(&file), moves, "{name}");
        }
        fs::write(root.join("e.webp"), b"RIFF").unwrap();
        assert!(!crate::animated_webp(&root.join("e.webp")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_shared_folder_gives_only_our_names_and_a_full_list_loses_nothing() {
        let root = dir("shared");
        let videos = root.join("Videos");
        file(videos.join("holiday.mp4"), 90);
        let ours = file(videos.join("Unisic_2026-12-04_16-09-30.mp4"), 90);
        let found = find(&[(videos.clone(), false)], std::slice::from_ref(&videos));
        assert_eq!(found.iter().map(|e| &e.file).collect::<Vec<_>>(), [&ours]);

        let store = Store::new(root.join("store"));
        // A folder that is not there: `load` keeps such entries.
        let now = jiff::Timestamp::now();
        let listed = |n: usize| Entry { time: now - jiff::SignedDuration::from_hours(1 + n as i64), ..Entry::new(Path::new(&format!("/nowhere/{n}.png")), &RgbaImage::new(1, 1)) };
        store.write(&(0..LIMIT).map(listed).collect::<Vec<_>>()).unwrap();
        assert_eq!(store.adopt(found.clone()).unwrap(), (1, 0));
        assert_eq!(store.load().unwrap().len(), LIMIT);
        store.write(&(0..LIMIT - 1).map(listed).collect::<Vec<_>>()).unwrap();
        assert_eq!(store.adopt(found).unwrap(), (1, 1));
        fs::remove_dir_all(root).unwrap();
    }
}
