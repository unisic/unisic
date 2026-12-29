//! The captures in the system's trash. What leaves the list is written down first
//! (`Store::keep_trashed`), so a restored one gets back its links, kind, time and
//! thumbnail; one nothing was written down for is told from its file.
//! macOS lets no app list its trash: there nothing is kept and nothing is listed.
use crate::{Entry, ORPHAN_AGE, Store, replace, thumb_png};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::Duration,
};
use trash::TrashItem;

/// Whether this system lets the captures in its trash be listed.
pub const LISTED: bool = cfg!(not(target_os = "macos"));

/// The most deleted captures written down; the oldest deletions go first.
const KEPT: usize = 2000;
/// A record this young may be of a file still on its way to the trash.
const MOVING: Duration = Duration::from_secs(600);
/// How far the time of the record and the one of the trash may be apart, in seconds.
const APART: i64 = 3600;
/// How long a record waits for a drive that is not there, and its trash with it.
const AWAY: Duration = Duration::from_secs(30 * 24 * 3600);
/// How many files are restored between two writes of the list.
const BATCH: usize = 20;

/// One read-modify-write of trashed.json at a time. Taken under the list's lock by
/// `keep_trashed`, so never the other way round.
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Record {
    /// The path the trash knows the file by.
    path: PathBuf,
    deleted: jiff::Timestamp,
    /// As it was in the list; the thumbnail is in trashed/.
    entry: Entry,
}

/// A capture in the trash.
#[derive(Clone, Debug)]
pub struct Item {
    /// Its own on this list, and the same on the next one.
    pub key: u64,
    /// `file` is where it was, and where a restore puts it.
    pub entry: Entry,
    /// Where the file is now.
    pub held: PathBuf,
    pub deleted: jiff::Timestamp,
    record: (PathBuf, jiff::Timestamp),
    trash: TrashItem,
}

/// What `Store::trashed` found.
#[derive(Debug, Default)]
pub struct Trashed {
    /// The last deleted first.
    pub items: Vec<Item>,
    /// A file just deleted is not in the trash yet.
    pub moving: bool,
}

#[cfg(not(target_os = "macos"))]
mod system {
    use std::io;
    use trash::{Error, TrashItem, os_limited};

    pub fn list() -> io::Result<Vec<TrashItem>> {
        os_limited::list().map_err(io::Error::other)
    }

    pub fn restore(item: &TrashItem) -> io::Result<()> {
        os_limited::restore_all([item.clone()]).map_err(|e| match e {
            Error::RestoreCollision { .. } => io::ErrorKind::AlreadyExists.into(),
            e => io::Error::other(e),
        })
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::io;
    use trash::TrashItem;

    pub fn list() -> io::Result<Vec<TrashItem>> {
        Ok(Vec::new())
    }

    pub fn restore(_: &TrashItem) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl Store {
    fn trashed_json(&self) -> PathBuf {
        self.dir.join("trashed.json")
    }

    /// Apart from thumbs/, where a PNG the list does not name is swept.
    fn trashed_thumbs(&self) -> PathBuf {
        self.dir.join("trashed")
    }

    fn records(&self) -> io::Result<Vec<Record>> {
        match fs::read(self.trashed_json()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            // A damaged one is started over: the trash itself has the files.
            raw => Ok(serde_json::from_slice(&raw?).unwrap_or_default()),
        }
    }

    fn change_records<T>(&self, edit: impl FnOnce(&mut Vec<Record>) -> T) -> io::Result<T> {
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut records = self.records()?;
        let before = records.clone();
        let out = edit(&mut records);
        if records != before {
            records.sort_by_key(|r| std::cmp::Reverse(r.deleted));
            records.truncate(KEPT);
            replace(&self.trashed_json(), &serde_json::to_vec(&records).map_err(io::Error::other)?)?;
            let named: HashSet<&Path> = records.iter().filter_map(|r| r.entry.thumb.as_deref()).collect();
            for thumb in before.iter().filter_map(|r| r.entry.thumb.as_deref()).filter(|t| !named.contains(t)) {
                let _ = fs::remove_file(thumb);
            }
        }
        Ok(out)
    }

    /// Writes down the entries of `before` that `now` has no file for. Called with the list
    /// just written, before anyone deletes the thumbnails. A failure costs what a restore
    /// would have known, never the delete.
    pub(crate) fn keep_trashed(&self, before: &[Entry], now: &[Entry]) {
        if !LISTED {
            return;
        }
        let files: HashSet<&Path> = now.iter().map(|e| e.file.as_path()).collect();
        let gone: Vec<&Entry> = {
            let there: HashSet<_> = now.iter().filter(|e| !e.file.as_os_str().is_empty()).map(Entry::id).collect();
            before.iter().filter(|e| !e.file.as_os_str().is_empty() && !there.contains(&e.id()) && !files.contains(e.file.as_path())).collect()
        };
        if gone.is_empty() {
            return;
        }
        let deleted = jiff::Timestamp::now();
        let kept = fs::create_dir_all(self.trashed_thumbs()).and_then(|()| {
            let new: Vec<Record> = gone
                .into_iter()
                .enumerate()
                .map(|(i, old)| {
                    let mut entry = old.clone();
                    entry.thumb = old.thumb.as_ref().and_then(|thumb| {
                        let to = self.trashed_thumbs().join(format!("{}-{i}.png", deleted.as_nanosecond()));
                        fs::hard_link(thumb, &to).or_else(|_| fs::copy(thumb, &to).map(drop)).ok().map(|()| to)
                    });
                    Record { path: known_as(&old.file), deleted, entry }
                })
                .collect();
            self.change_records(|records| records.extend(new))
        });
        if let Err(e) = kept {
            unisic_log::error(format_args!("trashed.json: {e}"));
        }
    }

    /// The captures in the trash. Of the files nothing was written down for, those Unisic
    /// or Medal named count, and those from one of `folders` that is for captures alone.
    pub fn trashed(&self, folders: &[PathBuf]) -> io::Result<Trashed> {
        self.sort_out(system::list()?, Some(folders))
    }

    /// Forgets the captures the trash no longer has, and their thumbnails with them.
    pub fn prune_trashed(&self) -> io::Result<()> {
        if LISTED && self.trashed_json().exists() {
            self.sort_out(system::list()?, None)?;
        }
        Ok(())
    }

    /// `folders` is None when only what is written down is asked about.
    fn sort_out(&self, found: Vec<TrashItem>, folders: Option<&[PathBuf]>) -> io::Result<Trashed> {
        let shared = crate::adopt::shared_folders();
        let folders = folders.map(|dirs| {
            let own = dirs.iter().filter(|d| d.parent().is_some() && !shared.contains(d));
            own.flat_map(|d| [Some(d.clone()), fs::canonicalize(d).ok()]).flatten().collect::<Vec<_>>()
        });
        let found: Vec<(PathBuf, PathBuf, TrashItem)> =
            found.into_iter().map(|t| (t.original_path(), held(&t), t)).filter(|(path, held, _)| kind(path, held).is_some() && held.is_file()).collect();
        let mut by_path: HashMap<&Path, Vec<usize>> = HashMap::new();
        for (i, (path, ..)) in found.iter().enumerate() {
            by_path.entry(path).or_default().push(i);
        }
        let out = self.change_records(|records| {
            // Which record each file has: of one path deleted twice, the nearest in time.
            let mut whose: HashMap<usize, (i64, usize)> = HashMap::new();
            for (r, record) in records.iter().enumerate() {
                let apart = |i: usize| (found[i].2.time_deleted - record.deleted.as_second()).abs();
                let near = by_path.get(record.path.as_path()).into_iter().flatten().map(|&i| (apart(i), i)).min();
                if let Some((apart, i)) = near.filter(|n| n.0 <= APART)
                    && whose.get(&i).is_none_or(|w| apart < w.0)
                {
                    whose.insert(i, (apart, r));
                }
            }
            let mut items = Vec::new();
            for (i, (path, held, trash)) in found.iter().enumerate() {
                let mut record = match whose.get(&i) {
                    Some(&(_, r)) => records[r].clone(),
                    None if folders.as_ref().is_some_and(|f| ours(path, f)) => {
                        let Some(record) = told(path, held, trash.time_deleted) else { continue };
                        whose.insert(i, (0, records.len()));
                        records.push(record.clone());
                        record
                    }
                    None => continue,
                };
                record.entry.thumb = record.entry.thumb.filter(|t| t.exists());
                let deleted = jiff::Timestamp::from_second(trash.time_deleted).unwrap_or(record.deleted);
                items.push(Item { key: key(trash), entry: record.entry, held: held.clone(), deleted, record: (record.path, record.deleted), trash: trash.clone() });
            }
            let matched: HashSet<usize> = whose.values().map(|w| w.1).collect();
            let mut moving = false;
            let mut at = 0;
            records.retain(|r| {
                let age = Duration::try_from(jiff::Timestamp::now().duration_since(r.deleted)).unwrap_or_default();
                let away = r.path.parent().is_some_and(|dir| !dir.exists());
                let known = matched.contains(&at);
                at += 1;
                moving |= !known && age < MOVING;
                known || age < MOVING || (away && age < AWAY)
            });
            items.sort_by_key(|i| std::cmp::Reverse((i.deleted, i.entry.time)));
            let named: HashSet<PathBuf> = records.iter().filter_map(|r| r.entry.thumb.clone()).collect();
            // Left by a crash between a thumbnail and its record.
            for f in fs::read_dir(self.trashed_thumbs()).into_iter().flatten().flatten() {
                let old = f.metadata().and_then(|m| m.created().or_else(|_| m.modified())).is_ok_and(|t| t.elapsed().is_ok_and(|age| age > ORPHAN_AGE));
                if old && !named.contains(&f.path()) {
                    let _ = fs::remove_file(f.path());
                }
            }
            Trashed { items, moving }
        })?;
        Ok(out)
    }

    /// Draws the thumbnail of a picture that has none, and keeps it.
    pub fn draw_trashed(&self, item: &Item) -> io::Result<PathBuf> {
        let picture = image::ImageReader::open(&item.held)?.with_guessed_format()?.decode().map_err(io::Error::other)?.into_rgba8();
        let png = thumb_png(&picture)?;
        fs::create_dir_all(self.trashed_thumbs())?;
        let thumb = self.trashed_thumbs().join(format!("{}.png", jiff::Timestamp::now().as_nanosecond()));
        fs::write(&thumb, png)?;
        self.change_records(|records| records.iter_mut().find(|r| item.is(r)).map(|r| r.entry.thumb = Some(thumb.clone())))?.ok_or(io::ErrorKind::NotFound)?;
        Ok(thumb)
    }

    /// Puts the files back where they were and their entries back on the list. Never over
    /// a file that is there now. Returns what stayed in the trash, and why.
    pub fn restore(&self, items: &[Item]) -> Vec<(PathBuf, io::Error)> {
        let mut failed = Vec::new();
        for batch in items.chunks(BATCH) {
            let mut back = Vec::new();
            for item in batch {
                match bring_back(&item.trash, &item.held) {
                    Ok(()) => back.push(item),
                    Err(e) => failed.push((item.entry.file.clone(), e)),
                }
            }
            if let Err(e) = self.relist(&back) {
                unisic_log::error(format_args!("restored, not listed: {e}"));
                failed.extend(back.iter().map(|item| (item.entry.file.clone(), io::Error::new(e.kind(), e.to_string()))));
            }
        }
        failed
    }

    fn relist(&self, back: &[&Item]) -> io::Result<()> {
        fs::create_dir_all(self.thumbs())?;
        let mut restored: Vec<Entry> = back
            .iter()
            .map(|item| {
                let mut entry = item.entry.clone();
                entry.thumb = entry.thumb.and_then(|from| {
                    let to = self.thumbs().join(from.file_name()?);
                    // A copy is young, so the sweep of strays leaves it until the list names it.
                    fs::copy(&from, &to).ok().map(|_| to)
                });
                entry
            })
            .collect();
        self.change(|entries| {
            for mut new in restored.drain(..) {
                // An upload kept its entry for the link: it gets its file again.
                if let Some(e) = entries.iter_mut().find(|e| e.id() == new.id() && e.file.as_os_str().is_empty()) {
                    e.file = new.file;
                    e.thumb = e.thumb.take().or(new.thumb);
                    continue;
                }
                // The search of the folders (`adopt`) may have listed the recording first.
                entries.retain(|e| e.file != new.file);
                while entries.iter().any(|e| e.id() == new.id()) {
                    new.time -= jiff::SignedDuration::from_nanos(1);
                }
                let at = entries.iter().position(|e| e.id() < new.id()).unwrap_or(entries.len());
                entries.insert(at, new);
            }
        })?;
        self.change_records(|records| records.retain(|r| !back.iter().any(|item| item.is(r))))
    }
}

impl Item {
    fn is(&self, record: &Record) -> bool {
        record.path == self.record.0 && record.deleted == self.record.1
    }
}

fn key(item: &TrashItem) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    item.id.hash(&mut hash);
    hash.finish()
}

/// The path the trash writes down for `file`: on Linux with the links in its folder resolved.
fn known_as(file: &Path) -> PathBuf {
    let real = || Some(fs::canonicalize(file.parent()?).ok()?.join(file.file_name()?));
    if cfg!(windows) { file.into() } else { real().unwrap_or_else(|| file.into()) }
}

/// The file of an item: on Windows its id, elsewhere files/<name> beside info/<name>.trashinfo.
fn held(item: &TrashItem) -> PathBuf {
    let id = Path::new(&item.id);
    let beside = || Some(id.parent()?.parent()?.join("files").join(id.file_stem()?));
    if cfg!(windows) { id.into() } else { beside().unwrap_or_default() }
}

fn kind(path: &Path, held: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_string_lossy().to_lowercase().as_str() {
        "gif" => "gif",
        "webp" if crate::moving_webp(held) => "gif",
        "png" | "jpg" | "jpeg" | "webp" => "image",
        "mp4" | "webm" | "mkv" | "mov" => "video",
        _ => return None,
    })
}

fn ours(path: &Path, folders: &[PathBuf]) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.starts_with("Unisic_") || name.starts_with("MedalTV") || folders.iter().any(|dir| path.starts_with(dir))
}

/// What the file itself says of a capture nothing was written down for.
fn told(path: &Path, held: &Path, deleted: i64) -> Option<Record> {
    let kind = kind(path, held)?;
    let modified = fs::metadata(held).and_then(|m| m.modified()).ok()?;
    let name = path.file_name()?.to_string_lossy();
    let origin = match () {
        _ if kind != "video" => "",
        _ if name.starts_with("Unisic_Session_") => "session",
        _ if name.starts_with("MedalTV") => "clip",
        _ => "",
    };
    let mut entry = Entry { time: jiff::Timestamp::try_from(modified).ok()?, kind: kind.into(), origin: origin.into(), ..Entry::new(held, &RgbaImage::new(0, 0)) };
    if kind == "image" {
        let size = image::ImageReader::open(held).and_then(|r| r.with_guessed_format()).ok().and_then(|r| r.into_dimensions().ok());
        (entry.width, entry.height) = size.unwrap_or_default();
    }
    entry.file = path.into();
    Some(Record { path: path.into(), deleted: jiff::Timestamp::from_second(deleted).ok()?, entry })
}

fn bring_back(item: &TrashItem, held: &Path) -> io::Result<()> {
    let to = item.original_path();
    if fs::symlink_metadata(&to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::create_dir_all(&item.original_parent)?;
    let Err(e) = system::restore(item) else { return Ok(()) };
    if e.kind() == io::ErrorKind::AlreadyExists {
        return Err(e);
    }
    if !held.exists() {
        // Moved, and only the trash's own note of it could not be removed.
        return if to.exists() { Ok(()) } else { Err(e) };
    }
    // The crate holds the place with an empty file, then renames over it, which fails when
    // the trash is on another drive.
    if fs::symlink_metadata(&to).is_ok_and(|m| m.is_file() && m.len() == 0) {
        fs::remove_file(&to)?;
    }
    if cfg!(windows) { Err(e) } else { copy_back(held, &to, Path::new(&item.id)) }
}

/// A move between drives: the trash lets go of the file once the copy is on the disk.
fn copy_back(held: &Path, to: &Path, info: &Path) -> io::Result<()> {
    let mut from = fs::File::open(held)?;
    let mut out = fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let copied = io::copy(&mut from, &mut out).and_then(|_| {
        out.set_modified(from.metadata()?.modified()?)?;
        out.sync_all()
    });
    if let Err(e) = copied {
        let _ = fs::remove_file(to);
        return Err(e);
    }
    fs::remove_file(held)?;
    fs::remove_file(info)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    struct Fake {
        dir: PathBuf,
        store: Store,
    }

    impl Fake {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("unisic-trashed-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            for sub in ["shots", "trash/files", "trash/info"] {
                fs::create_dir_all(dir.join(sub)).unwrap();
            }
            let dir = fs::canonicalize(dir).unwrap();
            Self { store: Store::new(dir.join("data")), dir }
        }

        fn shot(&self, name: &str) -> Entry {
            let file = self.dir.join("shots").join(name);
            let picture = RgbaImage::from_pixel(40, 20, image::Rgba([200, 10, 10, 255]));
            picture.save_with_format(&file, image::ImageFormat::Png).unwrap();
            self.store.add(&file, &picture).unwrap()
        }

        // As the trash takes a file, `ago` seconds back.
        fn throw(&self, file: &Path, ago: i64) -> TrashItem {
            let name = file.file_name().unwrap();
            let (mut held, mut n) = (name.to_owned(), 1);
            while self.dir.join("trash/files").join(&held).exists() {
                n += 1;
                held = format!("{}.{n}", name.to_string_lossy()).into();
            }
            let info = self.dir.join("trash/info").join(format!("{}.trashinfo", held.to_string_lossy()));
            fs::write(&info, "[Trash Info]\n").unwrap();
            fs::rename(file, self.dir.join("trash/files").join(&held)).unwrap();
            TrashItem { id: info.into(), name: name.into(), original_parent: file.parent().unwrap().into(), time_deleted: jiff::Timestamp::now().as_second() - ago }
        }

        fn list(&self, items: &[TrashItem]) -> Trashed {
            self.store.sort_out(items.to_vec(), Some(&[self.dir.join("shots")])).unwrap()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_deleted_capture_comes_back_as_it_was() {
        let t = Fake::new("back");
        let old = t.shot("a.png");
        let new = t.shot("b.png");
        t.store.set_links(&old.file, "https://x/a", "https://x/del").unwrap();
        let before = t.store.load().unwrap();

        t.store.remove(&[old.id()]).unwrap();
        assert!(t.list(&[]).moving, "the file is still on its way");
        let thrown = t.throw(&old.file, 0);
        let got = t.list(std::slice::from_ref(&thrown));
        assert_eq!((got.items.len(), got.moving), (1, false));
        assert_eq!(got.items[0].entry.url, "https://x/a");
        assert!(got.items[0].entry.thumb.as_ref().unwrap().exists());

        assert!(t.store.restore(&got.items).is_empty());
        let after = t.store.load().unwrap();
        assert_eq!(after.iter().map(Entry::id).collect::<Vec<_>>(), [new.id(), old.id()]);
        assert!(after[1].thumb.as_ref().unwrap().exists() && after[1].file.exists());
        assert_eq!(Entry { thumb: None, ..after[1].clone() }, Entry { thumb: None, ..before[1].clone() });
        assert!(t.store.records().unwrap().is_empty());
        assert_eq!(fs::read_dir(t.store.trashed_thumbs()).unwrap().count(), 0);
        assert!(!Path::new(&thrown.id).exists());
    }

    #[test]
    fn an_upload_gets_its_file_again_and_no_second_entry() {
        let t = Fake::new("upload");
        let e = t.shot("a.png");
        t.store.set_links(&e.file, "https://x/a", "").unwrap();
        let mut thrown = None;
        t.store.move_out(&e.file, |f| Ok(thrown = Some(t.throw(f, 0)))).unwrap();
        let got = t.list(&[thrown.unwrap()]);
        assert!(t.store.restore(&got.items).is_empty());
        let after = t.store.load().unwrap();
        assert_eq!((after.len(), &after[0].file, after[0].url.as_str()), (1, &e.file, "https://x/a"));
    }

    #[test]
    fn a_file_in_the_place_is_never_replaced() {
        let t = Fake::new("taken");
        let e = t.shot("a.png");
        t.store.remove(&[e.id()]).unwrap();
        let thrown = t.throw(&e.file, 0);
        fs::write(&e.file, "someone else's").unwrap();
        let got = t.list(&[thrown]);
        let failed = t.store.restore(&got.items);
        assert_eq!((failed.len(), failed[0].1.kind()), (1, io::ErrorKind::AlreadyExists));
        assert_eq!(fs::read(&e.file).unwrap(), b"someone else's");
        assert!(got.items[0].held.exists() && t.store.load().unwrap().is_empty());
        assert_eq!(t.store.records().unwrap().len(), 1);
    }

    #[test]
    fn a_name_deleted_twice_keeps_each_ones_own_data() {
        let t = Fake::new("twice");
        let mut thrown = Vec::new();
        for url in ["https://x/1", "https://x/2"] {
            let e = t.shot("a.png");
            t.store.set_links(&e.file, url, "").unwrap();
            t.store.remove(&[e.id()]).unwrap();
            thrown.push(t.throw(&e.file, 0));
            // The first one an hour and a half ago.
            if thrown.len() == 1 {
                thrown[0].time_deleted -= 5400;
                t.store.change_records(|r| r[0].deleted -= jiff::SignedDuration::from_secs(5400)).unwrap();
            }
        }
        let got = t.list(&thrown);
        assert_eq!(got.items.iter().map(|i| i.entry.url.as_str()).collect::<Vec<_>>(), ["https://x/2", "https://x/1"]);
        // Only one of the two can have the place.
        assert_eq!(t.store.restore(&got.items).len(), 1);
        assert_eq!(t.store.load().unwrap()[0].url, "https://x/2");
    }

    #[test]
    fn what_was_not_written_down_is_told_from_the_file_and_the_rest_left_out() {
        let t = Fake::new("told");
        let e = t.shot("a.png");
        let _ = fs::remove_file(t.store.json());
        let other = t.dir.join("holiday.png");
        fs::copy(&e.file, &other).unwrap();
        let text = t.dir.join("shots/notes.txt");
        fs::write(&text, "x").unwrap();
        let thrown = [t.throw(&e.file, 9000), t.throw(&other, 9000), t.throw(&text, 9000)];
        let got = t.list(&thrown).items;
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].entry.width, got[0].entry.height, got[0].entry.kind.as_str()), (40, 20, "image"));
        assert!(got[0].entry.thumb.is_none());
        let thumb = t.store.draw_trashed(&got[0]).unwrap();
        assert_eq!(t.list(&thrown).items[0].entry.thumb.as_ref(), Some(&thumb));

        // Emptied: nothing of it stays, the thumbnail neither.
        assert!(t.list(&[]).items.is_empty());
        assert!(t.store.records().unwrap().is_empty() && !thumb.exists());
    }

    #[test]
    fn a_copy_back_between_drives_keeps_the_time_and_empties_the_trash() {
        let t = Fake::new("copy");
        let e = t.shot("a.png");
        let time = fs::metadata(&e.file).unwrap().modified().unwrap();
        let thrown = t.throw(&e.file, 0);
        copy_back(&held(&thrown), &e.file, Path::new(&thrown.id)).unwrap();
        assert_eq!(fs::metadata(&e.file).unwrap().modified().unwrap(), time);
        assert!(!held(&thrown).exists() && !Path::new(&thrown.id).exists());
    }
}
