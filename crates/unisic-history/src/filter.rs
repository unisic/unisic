// What the History page shows of the list, after unisic/src/history/HistoryFilterModel.cpp.
// Rows are positions in the filtered view; anything kept across a filter change is an
// entry id, because a row means another entry once the filter moves.

use crate::{Entry, Id, file_is_for_game};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    /// Found in the file name or the upload link, whatever the case.
    pub search: String,
    /// An `Entry::category`, or empty for every kind.
    pub kind: String,
    /// Replays and sessions of this game only.
    pub game: String,
    pub favorites: bool,
    pub uploaded: bool,
}

impl Filter {
    pub fn filtering(&self) -> bool {
        !self.search.is_empty() || !self.kind.is_empty() || !self.game.is_empty() || self.favorites || self.uploaded
    }

    pub fn accepts(&self, e: &Entry) -> bool {
        // The name, not the path: every capture shares the folders, so matching them
        // would make most searches match everything.
        let name = e.file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let search = self.search.to_lowercase();
        (!self.favorites || e.favorite)
            && (!self.uploaded || !e.url.is_empty())
            && (self.kind.is_empty() || e.category() == self.kind)
            && (self.game.is_empty() || file_is_for_game(&e.file, &self.game))
            && (search.is_empty() || name.contains(&search) || e.url.to_lowercase().contains(&search))
    }

    /// The entries shown, as positions in `entries`, in its order.
    pub fn rows(&self, entries: &[Entry]) -> Vec<usize> {
        (0..entries.len()).filter(|&i| self.accepts(&entries[i])).collect()
    }

    pub fn ids(&self, entries: &[Entry]) -> Vec<Id> {
        self.rows(entries).into_iter().map(|i| entries[i].id()).collect()
    }
}

/// HistoryStore::gameThumbnail: the thumbnail of the newest replay, session or clip
/// recorded in the game `tag`.
pub fn game_thumbnail<'a>(entries: &'a [Entry], tag: &str) -> Option<&'a std::path::Path> {
    entries
        .iter()
        .filter(|e| matches!(e.origin.as_str(), "replay" | "session" | "clip") && file_is_for_game(&e.file, tag))
        .find_map(|e| e.thumb.as_deref())
}

/// entryIdsBetween: the rows from one to the other, whichever way a Shift-click drew
/// the range, cut to the `len` rows there are.
pub fn rows_between(from: isize, to: isize, len: usize) -> std::ops::Range<usize> {
    let lo = from.min(to).max(0) as usize;
    let hi = (from.max(to) + 1).clamp(0, len as isize) as usize;
    lo.min(hi)..hi
}

#[cfg(test)]
mod tests {
    // unisic/tests/HistoryFilterTest.cpp, on the list alone; what needs the file
    // (starred entries surviving a delete, the origin surviving a reload, the game
    // tag) is tested beside Store, and the size text in label.rs.
    use super::*;

    /// Adds as HistoryStore::addEntry does, newest first, and returns the id.
    fn add(list: &mut Vec<Entry>, file: &str, kind: &str, url: &str, origin: &str) -> Id {
        let mut e = Entry::new(file.as_ref(), &image::RgbaImage::new(8, 6));
        e.time = jiff::Timestamp::from_second(1_750_000_000 + list.len() as i64).unwrap();
        (e.kind, e.url, e.origin) = (kind.into(), url.into(), origin.into());
        list.insert(0, e);
        list[0].id()
    }

    #[test]
    fn filters() {
        let mut list = Vec::new();
        let shot = add(&mut list, "/tmp/unisic-alpha.png", "image", "", "");
        let clip = add(&mut list, "/tmp/unisic-beta.gif", "gif", "", "");
        let vid = add(&mut list, "/tmp/unisic-gamma.mp4", "video", "", "");
        let shared = add(&mut list, "/tmp/unisic-delta.png", "image", "https://example.invalid/zzz.png", "");
        let mut f = Filter::default();
        assert_eq!(f.rows(&list).len(), 4);
        assert!(!f.filtering());

        f.kind = "image".into();
        assert_eq!(f.ids(&list), [shared, shot]);
        assert!(f.filtering());
        f.kind = "gif".into();
        assert_eq!(f.ids(&list), [clip]);
        f.kind = "video".into();
        assert_eq!(f.ids(&list), [vid]);
        f.kind.clear();
        assert_eq!(f.rows(&list).len(), 4);

        f.uploaded = true;
        assert_eq!(f.ids(&list), [shared]);
        f.uploaded = false;

        f.favorites = true;
        assert!(f.ids(&list).is_empty());
        // Starring an entry pulls it into the filter.
        list.iter_mut().find(|e| e.id() == clip).unwrap().favorite = true;
        assert_eq!(f.ids(&list), [clip]);
        f.favorites = false;
        list.iter_mut().for_each(|e| e.favorite = false);

        // The file name and the upload link, whatever the case.
        f.search = "BETA".into();
        assert_eq!(f.ids(&list), [clip]);
        f.search = "zzz".into();
        assert_eq!(f.ids(&list), [shared]);
        // Not the folder.
        f.search = "/tmp/".into();
        assert!(f.ids(&list).is_empty());
        f.search.clear();
        assert!(!f.filtering());

        // Filters intersect.
        f.kind = "image".into();
        f.uploaded = true;
        assert_eq!(f.ids(&list), [shared]);
    }

    #[test]
    fn replay_is_its_own_category() {
        let mut list = Vec::new();
        let recording = add(&mut list, "/tmp/Unisic_2026-01-01.mp4", "video", "", "");
        let replay = add(&mut list, "/tmp/Unisic_Replay_2026-01-01.mp4", "video", "", "replay");
        // Written before the origin was kept: the replay export's file name stands in.
        let legacy = add(&mut list, "/tmp/Unisic_Replay_2025-12-31.mp4", "video", "", "");
        let session = add(&mut list, "/tmp/renamed.mkv", "video", "", "session");
        assert_eq!(list.iter().map(Entry::category).collect::<Vec<_>>(), ["session", "replay", "replay", "video"]);
        // The media kind itself does not change: a replay still plays as the video it is.
        assert!(list.iter().all(|e| e.kind == "video"));

        let mut f = Filter { kind: "replay".into(), ..Filter::default() };
        assert_eq!(f.ids(&list), [legacy, replay]);
        // The Recordings chip does not show them again.
        f.kind = "video".into();
        assert_eq!(f.ids(&list), [recording]);
        f.kind = "session".into();
        assert_eq!(f.ids(&list), [session]);
    }

    #[test]
    fn game_tag_narrows_replays() {
        let mut list = Vec::new();
        let doom = add(&mut list, "/c/Unisic_Replay_2026-12-04_16-09-30_Doom.mp4", "video", "", "replay");
        add(&mut list, "/c/Unisic_Replay_2026-12-04_16-10-30_Hades.mp4", "video", "", "replay");
        assert_eq!(Filter { game: "Doom".into(), ..Filter::default() }.ids(&list), [doom]);
        assert_eq!(game_thumbnail(&list, "Doom"), None);
        list[1].thumb = Some("/t/doom.png".into());
        add(&mut list, "/c/Unisic_Replay_2026-12-04_16-11-30_Doom.mp4", "video", "", "replay");
        list.insert(0, list[1].clone());
        list[0].origin = "upload".into();
        list[0].thumb = Some("/t/other.png".into());
        assert_eq!(game_thumbnail(&list, "Doom"), Some(std::path::Path::new("/t/doom.png")));
        assert_eq!(game_thumbnail(&list, ""), None);
    }

    #[test]
    fn range_selection() {
        // A Shift-click hands the range in whichever direction it was drawn.
        assert_eq!(rows_between(1, 3, 5), 1..4);
        assert_eq!(rows_between(3, 1, 5), 1..4);
        // Ends out of range are cut, not junk rows.
        assert_eq!(rows_between(-5, 99, 5), 0..5);
        assert!(rows_between(7, 9, 5).is_empty());
        assert!(rows_between(0, 0, 0).is_empty());
    }

    #[test]
    fn ids_survive_filtering() {
        let mut list = Vec::new();
        let png = add(&mut list, "/tmp/unisic-keep.png", "image", "", "");
        let gif = add(&mut list, "/tmp/unisic-drop.gif", "gif", "", "");
        // Row 0 is the gif unfiltered and the png once recordings are filtered out,
        // which is why the page selects by id and not by row.
        let mut f = Filter::default();
        assert_eq!(f.ids(&list)[0], gif);
        f.kind = "image".into();
        assert_eq!(f.ids(&list)[0], png);
    }
}
