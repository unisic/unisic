//! Marks in a kept session: moments the user, or the game itself, pointed at. They travel in
//! the session's MP4 as chapters, so they stay with the file wherever it is moved or renamed.

use std::path::Path;

/// More marks than anyone sets in the longest session; the later ones are dropped.
pub(crate) const MOST: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// Set by the user's key.
    Mark,
    Kill,
    Death,
    Round,
    /// By the player's own team.
    Goal,
}

impl MarkKind {
    /// The chapter's title in the file, in every language, and the English of the label shown.
    pub const fn title(self) -> &'static str {
        match self {
            MarkKind::Mark => "Mark",
            MarkKind::Kill => "Kill",
            MarkKind::Death => "Death",
            MarkKind::Round => "End of the round",
            MarkKind::Goal => "Goal",
        }
    }

    fn from_title(title: &str) -> Option<Self> {
        [MarkKind::Mark, MarkKind::Kill, MarkKind::Death, MarkKind::Round, MarkKind::Goal].into_iter().find(|k| k.title() == title)
    }
}

/// A moment `at` seconds into the session.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub at: f64,
    pub kind: MarkKind,
}

/// Seconds gone from the start of a session of `recorded` seconds, whose ring of `ring`
/// two-second segments holds `written` of them: 0 until it has gone round.
pub(crate) fn overwritten(recorded: f64, written: usize, ring: usize) -> f64 {
    if written < ring {
        return 0.;
    }
    ((recorded / 2.) as usize + 1).saturating_sub(written) as f64 * 2.
}

/// The marks as ffmpeg's metadata file, `lost` seconds into the recording being the file's
/// start; None when none is left. ffmpeg moves the first chapter to 0, so that one is ours.
pub(crate) fn chapters(marks: &[Mark], lost: f64) -> Option<String> {
    let mut times: Vec<(u64, &str)> = marks.iter().filter(|m| m.at >= lost).map(|m| (((m.at - lost) * 1000.) as u64, m.kind.title())).collect();
    if times.is_empty() {
        return None;
    }
    times.sort_by_key(|t| t.0);
    times.insert(0, (0, "Start"));
    let mut out = String::from(";FFMETADATA1\n");
    for (i, (from, title)) in times.iter().enumerate() {
        let to = times.get(i + 1).map_or(from + 1, |next| next.0);
        out.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={from}\nEND={to}\ntitle={title}\n"));
    }
    Some(out)
}

/// The marks in a video, in order; chapters of another program are left out.
pub fn read(path: &Path) -> Vec<Mark> {
    crate::trim::ffprobe(&["-show_entries", "chapter=start_time:chapter_tags=title", "-of", "json"], path).map(|said| parse(&said)).unwrap_or_default()
}

fn parse(said: &str) -> Vec<Mark> {
    let said: serde_json::Value = serde_json::from_str(said).unwrap_or_default();
    let mark = |c: &serde_json::Value| Some(Mark { at: c["start_time"].as_str()?.parse().ok()?, kind: MarkKind::from_title(c["tags"]["title"].as_str()?)? });
    said["chapters"].as_array().into_iter().flatten().filter_map(mark).take(MOST).collect()
}

/// A clip around each mark, `around` seconds either way, those that overlap joined into one:
/// (from, to, the first mark's time).
pub fn clips(marks: impl IntoIterator<Item = f64>, around: f64, duration: f64) -> Vec<(f64, f64, f64)> {
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    for at in marks.into_iter().filter(|at| *at < duration) {
        let (from, to) = ((at - around).max(0.), (at + around).min(duration));
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = to,
            _ => out.push((from, to, at)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_that_went_round_moves_the_marks() {
        assert_eq!(overwritten(9., 5, 5), 0., "five segments, none written over");
        assert_eq!(overwritten(10.5, 5, 5), 2.);
        assert_eq!(overwritten(100., 4, 5), 0.);
        let marks = [Mark { at: 1., kind: MarkKind::Mark }, Mark { at: 5.25, kind: MarkKind::Kill }];
        let text = chapters(&marks, 2.).unwrap();
        assert!(text.contains("START=0\nEND=3250\ntitle=Start\n") && text.ends_with("START=3250\nEND=3251\ntitle=Kill\n"), "{text}");
        assert!(!text.contains("title=Mark"), "written over");
        assert_eq!(chapters(&marks, 6.), None);
    }

    #[test]
    fn only_our_chapters_are_marks() {
        let said = r#"{"chapters":[{"start_time":"0.000000","tags":{"title":"Start"}},{"start_time":"5.250000","tags":{"title":"Kill"}},{"start_time":"6.0"},{"start_time":"7.0","tags":{"title":"Chapter 2"}}]}"#;
        assert_eq!(parse(said), [Mark { at: 5.25, kind: MarkKind::Kill }]);
        assert_eq!(parse("{}"), []);
    }

    #[test]
    fn clips_that_overlap_are_one() {
        assert_eq!(clips([5., 25., 60., 95.], 15., 100.), [(0., 40., 5.), (45., 75., 60.), (80., 100., 95.)]);
        assert_eq!(clips([120.], 15., 100.), []);
    }
}
