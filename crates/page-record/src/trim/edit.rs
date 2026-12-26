//! What the trim window edits: the clips on the timeline, the frame and the track volumes.
//! Plain data, so undo is a list of copies and the rules are tested without a window.

use unisic_record::trim::{self, Clip, Look, MAX_CLIPS, Region};

/// A region narrower than this, in seconds, is dropped: nothing a hand can aim at.
pub const MIN_REGION: f64 = 0.05;

/// No clip plays shorter than this, in seconds of the saved file.
pub const MIN_CLIP: f64 = 0.1;

/// The aspect's id as `trim::crop_rect` takes it, in the order of the combo box.
pub const ASPECTS: [(&str, &str); 5] = [("original", "As recorded"), ("16:9", "Landscape 16:9"), ("9:16", "Vertical 9:16"), ("1:1", "Square 1:1"), ("custom", "Custom")];
/// The aspect that is `Edit::custom`, drawn by hand.
pub const CUSTOM: usize = 4;
/// No side of a crop drawn by hand gets shorter, in px.
const MIN_CROP: u32 = 32;
/// The output's shorter side in px (0 = as recorded), in the order of the combo box.
pub const SIZES: [(u32, &str); 4] = [(0, "As recorded"), (1080, "1080p"), (720, "720p"), (480, "480p")];

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// What is saved, in the order it plays: each a stretch of the recording at its own speed.
    /// Never empty, never longer than `MAX_CLIPS`.
    pub clips: Vec<Clip>,
    pub aspect: usize,
    pub crop_pos: f64,
    /// The crop drawn by hand: x, y, width and height in px of the picture, none until the
    /// first one. Kept while another aspect is on, and made even only by `crop`.
    pub custom: Option<[u32; 4]>,
    pub short_side: usize,
    /// How much smaller the file gets, an index into `COMPRESSION`.
    pub level: usize,
    pub look: Look,
    /// Seconds of the saved clip its start and its end fade over.
    pub fades: (f64, f64),
    /// One volume factor per audio track (1 = untouched) and whether it is left out.
    pub gains: Vec<f64>,
    pub muted: Vec<bool>,
    /// Per track, the stretches played louder or quieter, apart and ascending. Tied to the
    /// recording's time, not to the timeline: moving or splitting a clip does not move them.
    pub regions: Vec<Vec<Region>>,
}

impl Edit {
    pub fn new(duration: f64) -> Self {
        Self { clips: vec![Clip { from: 0., to: duration, speed: 1. }], aspect: 0, crop_pos: 0.5, custom: None, short_side: 0, level: 0, look: Look::default(), fades: (0., 0.), gains: Vec::new(), muted: Vec::new(), regions: Vec::new() }
    }

    /// Seconds the saved clip plays.
    pub fn length(&self) -> f64 {
        trim::length_of(&self.clips)
    }

    /// Where the clip `ix` starts on the timeline.
    pub fn start_of(&self, ix: usize) -> f64 {
        trim::length_of(&self.clips[..ix])
    }

    /// The clip playing at `at` seconds of the timeline and the second of the recording it
    /// shows then. A cut belongs to the clip after it, the end to the last clip.
    pub fn locate(&self, at: f64) -> (usize, f64) {
        let (mut start, last) = (0., self.clips.len() - 1);
        for (ix, clip) in self.clips.iter().enumerate() {
            if ix == last || at < start + clip.length() - 1e-6 {
                return (ix, (clip.from + (at - start).max(0.) * clip.speed).min(clip.to));
            }
            start += clip.length();
        }
        unreachable!("an edit has a clip")
    }

    /// The timeline second at which the clip `ix` shows `source` seconds of the recording.
    pub fn place(&self, ix: usize, source: f64) -> f64 {
        let clip = self.clips[ix];
        self.start_of(ix) + (source.clamp(clip.from, clip.to) - clip.from) / clip.speed
    }

    pub fn full(&self) -> bool {
        self.clips.len() >= MAX_CLIPS
    }

    /// Whether `split` would cut at `at`: not next to a cut or an end, nor past `MAX_CLIPS`.
    pub fn can_split(&self, at: f64) -> bool {
        let ix = self.locate(at).0;
        let into = at - self.start_of(ix);
        !self.full() && into >= MIN_CLIP - 1e-6 && self.clips[ix].length() - into >= MIN_CLIP - 1e-6
    }

    /// Cuts the clip at `at` in two. Returns the second half's place.
    pub fn split(&mut self, at: f64) -> Option<usize> {
        if !self.can_split(at) {
            return None;
        }
        let (ix, source) = self.locate(at);
        let clip = self.clips[ix];
        self.clips[ix].to = source;
        self.clips.insert(ix + 1, Clip { from: source, ..clip });
        Some(ix + 1)
    }

    /// Takes the clip out; the ones after it close the gap. The last one left stays.
    pub fn remove(&mut self, ix: usize) -> bool {
        let gone = self.clips.len() > 1;
        if gone {
            self.clips.remove(ix);
        }
        gone
    }

    pub fn duplicate(&mut self, ix: usize) -> bool {
        let room = !self.full();
        if room {
            self.clips.insert(ix + 1, self.clips[ix]);
        }
        room
    }

    /// Puts the clip `ix` into the gap before the clip `gap` (the count for the end). Returns
    /// its new place.
    pub fn reorder(&mut self, ix: usize, gap: usize) -> usize {
        let to = if gap > ix { gap - 1 } else { gap };
        let clip = self.clips.remove(ix);
        self.clips.insert(to, clip);
        to
    }

    /// Moves an edge of the clip `ix` to `source` seconds of the recording, as far as the
    /// recording and `MIN_CLIP` let it.
    pub fn trim(&mut self, ix: usize, end: bool, source: f64, duration: f64) {
        let clip = &mut self.clips[ix];
        let least = MIN_CLIP * clip.speed;
        if end {
            clip.to = source.min(duration).max(clip.from + least);
        } else {
            clip.from = source.max(0.).min(clip.to - least);
        }
    }

    /// Whether the clip `ix` is still long enough to see at `speed`.
    pub fn can_play_at(&self, ix: usize, speed: f64) -> bool {
        Clip { speed, ..self.clips[ix] }.length() >= MIN_CLIP - 1e-6
    }

    /// Keeps only what plays before `at`, or with `after` only what plays from it on. Nothing
    /// happens where less than `MIN_CLIP` would stay.
    pub fn keep_side(&mut self, at: f64, after: bool) -> bool {
        let left = if after { self.length() - at } else { at };
        if left < MIN_CLIP || left > self.length() - 1e-6 {
            return false;
        }
        let (ix, source) = self.locate(at);
        if after {
            self.clips.drain(..ix);
            self.clips[0].from = source;
        } else {
            self.clips.truncate(ix + 1);
            self.clips[ix].to = source;
        }
        // A sliver beside a cut goes too.
        self.clips.retain(|c| c.length() >= MIN_CLIP - 1e-6);
        !self.clips.is_empty()
    }

    /// The crop's frame on a picture of `size`: what the preview shows and the handles move.
    pub fn frame(&self, size: (u32, u32)) -> Option<[u32; 4]> {
        if self.aspect == CUSTOM { self.custom } else { trim::crop_rect(ASPECTS[self.aspect].0, size.0, size.1, self.crop_pos) }
    }

    /// The crop as it is saved: even, and None where nothing is cut off.
    pub fn crop(&self, size: (u32, u32)) -> Option<[u32; 4]> {
        self.frame(size).map(|r| r.map(|v| v & !1)).filter(|[_, _, w, h]| *w < size.0 & !1 || *h < size.1 & !1)
    }

    /// Goes on with a crop drawn by hand: from the frame shown, else the last one drawn,
    /// else the whole picture.
    pub fn free_crop(&mut self, size: (u32, u32)) {
        if size.0 > 0 && size.1 > 0 {
            self.custom = self.frame(size).or(self.custom).or(Some([0, 0, size.0, size.1]));
            self.aspect = CUSTOM;
        }
    }

    /// Turns the picture of `w` x `h` px a quarter, and the crop drawn by hand with it.
    pub fn turn(&mut self, clockwise: bool, (w, h): (u32, u32)) {
        self.look.turn(clockwise);
        self.custom = self.custom.map(|[x, y, cw, ch]| if clockwise { [h - y - ch, x, ch, cw] } else { [y, w - x - cw, ch, cw] });
    }

    /// Mirrors the picture top to bottom or left to right: the crop stays on what it showed.
    pub fn flip(&mut self, vertical: bool, (w, h): (u32, u32)) {
        if self.aspect != CUSTOM && self.frame((w, h)).is_some_and(|[_, _, cw, _]| (cw < w) != vertical) {
            self.crop_pos = 1. - self.crop_pos;
        }
        self.look.flip(vertical);
        self.custom = self.custom.map(|[x, y, cw, ch]| if vertical { [x, h - y - ch, cw, ch] } else { [w - x - cw, y, cw, ch] });
    }

    /// One gain per track for the export, -1 for a track left out.
    pub fn live_gains(&self) -> Vec<f64> {
        self.gains.iter().zip(&self.muted).map(|(gain, muted)| if *muted { -1. } else { *gain }).collect()
    }
}

/// The crop `rect` after the pointer has gone `by` px with its handle on the side `grab`
/// (-1, 0 or 1 across and down) of a picture of `size`; (0, 0) moves all of it.
pub fn resized(rect: [u32; 4], grab: (i8, i8), by: (f64, f64), size: (u32, u32)) -> [u32; 4] {
    let axis = |at: u32, length: u32, grab: Option<i8>, by: f64, size: u32| {
        let (from, to, least) = (i64::from(at), i64::from(at + length), i64::from(MIN_CROP.min(size)));
        let (by, size) = (by.round() as i64, i64::from(size));
        let (from, to) = match grab {
            None => {
                let start = (from + by).min(size - (to - from)).max(0);
                (start, start + to - from)
            }
            Some(-1) => ((from + by).min(to - least).max(0), to),
            Some(1) => (from, (to + by).max(from + least).min(size)),
            Some(_) => (from, to),
        };
        (from as u32, (to - from) as u32)
    };
    let side = |g: i8| (grab != (0, 0)).then_some(g);
    let (x, w) = axis(rect[0], rect[2], side(grab.0), by.0, size.0);
    let (y, h) = axis(rect[1], rect[3], side(grab.1), by.1, size.1);
    [x, y, w, h]
}

/// `clips` as a stream copy can start them: each on the keyframe before it. A clip that goes
/// on where the last one ended needs none, and one whose keyframe is behind the end of another
/// clip stays: it would bring back what was cut out.
pub fn snapped(clips: &[Clip], keys: &[f64], duration: f64) -> Vec<Clip> {
    let mut out = clips.to_vec();
    for (ix, clip) in out.iter_mut().enumerate() {
        let key = trim::snap_start(keys, clip.from, duration);
        let goes_on = ix > 0 && (clips[ix - 1].to - clip.from).abs() < 1e-6;
        if !goes_on && key < clip.to && !clips.iter().any(|c| c.to <= clip.from + 1e-6 && c.to > key + 1e-6) {
            clip.from = key;
        }
    }
    out
}

/// Lays a region at `level` over `from..to` of `regions`: those it covers go, those it
/// overlaps are cut back or split around it. Returns where the new one sits.
pub fn paint(regions: &mut Vec<Region>, from: f64, to: f64, level: f64) -> usize {
    let mut out = Vec::with_capacity(regions.len() + 2);
    for r in regions.drain(..) {
        if r.to <= from || r.from >= to {
            out.push(r);
            continue;
        }
        if r.from < from {
            out.push(Region { to: from, ..r });
        }
        if r.to > to {
            out.push(Region { from: to, ..r });
        }
    }
    out.retain(|r| r.to - r.from >= MIN_REGION);
    let at = out.partition_point(|r| r.from < from);
    out.insert(at, Region { from, to, level });
    *regions = out;
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_go_to_keyframes_but_bring_nothing_back() {
        let clip = |from, to| Clip { from, to, speed: 1. };
        let at = |clips: &[Clip]| snapped(clips, &[0., 4., 8.], 10.).iter().map(|c| c.from).collect::<Vec<_>>();
        assert_eq!(at(&[clip(1., 3.), clip(5., 9.)]), [0., 4.], "a keyframe in the gap");
        assert_eq!(at(&[clip(0., 5.), clip(7., 9.)]), [0., 7.], "none in the gap");
        assert_eq!(at(&[clip(0., 5.), clip(5., 9.)]), [0., 5.], "a split");
        assert_eq!(at(&[clip(5., 6.), clip(5., 6.)]), [4., 4.], "a duplicate");
        assert_eq!(at(&[clip(8.5, 9.), clip(0., 5.)]), [8., 0.], "in another order");
        assert_eq!(at(&[clip(7., 9.), clip(0., 5.)]), [7., 0.], "nor where the cut part lies before a later clip");
    }

    #[test]
    fn a_crop_drawn_by_hand_stays_in_the_picture() {
        let (size, r) = ((1920, 1080), [100, 100, 400, 300]);
        assert_eq!(resized(r, (0, 0), (50., -20.), size), [150, 80, 400, 300], "moved");
        assert_eq!(resized(r, (0, 0), (9e9, -9e9), size), [1520, 0, 400, 300], "to a corner");
        assert_eq!(resized(r, (-1, -1), (10., 20.), size), [110, 120, 390, 280]);
        assert_eq!(resized(r, (1, 0), (7., 99.), size), [100, 100, 407, 300], "an edge moves across only");
        assert_eq!(resized(r, (1, 1), (9e9, 9e9), size), [100, 100, 1820, 980]);
        assert_eq!(resized(r, (-1, 0), (9e9, 0.), size), [468, 100, 32, 300], "never thinner than 32 px");
        assert_eq!(resized(r, (0, 1), (0., -9e9), size), [100, 100, 400, 32]);
        assert_eq!(resized([0, 0, 20, 20], (1, 1), (-5., -5.), (20, 20)), [0, 0, 20, 20], "a picture smaller than that");
    }

    #[test]
    fn a_free_crop_starts_from_the_frame_shown() {
        let size = (1921, 1081);
        let mut e = Edit::new(1.);
        e.free_crop((0, 0));
        assert_eq!((e.aspect, e.custom), (0, None), "no picture to crop");
        e.free_crop(size);
        assert_eq!((e.frame(size), e.crop(size)), (Some([0, 0, 1921, 1081]), None), "all of it cuts nothing off");
        e.custom = Some([11, 21, 301, 201]);
        assert_eq!(e.crop(size), Some([10, 20, 300, 200]), "saved even");
        e.aspect = 0;
        assert_eq!(e.crop(size), None);
        e.free_crop(size);
        assert_eq!(e.custom, Some([11, 21, 301, 201]), "the last one drawn is back");
        e.aspect = 3;
        let square = e.frame(size);
        e.free_crop(size);
        assert_eq!((e.aspect, e.custom), (CUSTOM, square));
    }

    #[test]
    fn a_crop_turns_and_flips_with_the_picture() {
        let mut e = Edit::new(1.);
        (e.aspect, e.custom, e.crop_pos) = (CUSTOM, Some([100, 200, 300, 400]), 0.25);
        let (before, size) = (e.clone(), (1920, 1080));
        e.turn(true, size);
        assert_eq!((e.look.size(size), e.custom), ((1080, 1920), Some([480, 100, 400, 300])));
        e.turn(false, (1080, 1920));
        assert_eq!(e, before);
        for n in 0..4 {
            e.turn(true, if n % 2 == 0 { size } else { (1080, 1920) });
        }
        assert_eq!(e, before, "a full turn");
        e.flip(false, size);
        assert_eq!(e.custom, Some([1520, 200, 300, 400]));
        e.flip(true, size);
        assert_eq!(e.custom, Some([1520, 480, 300, 400]));
        e.turn(true, size);
        e.turn(true, (1080, 1920));
        assert_eq!(e, before, "both flips and half a turn");
        // A square slides across a wide picture: only a flip left to right moves it.
        e.aspect = 3;
        e.flip(true, size);
        assert_eq!(e.crop_pos, 0.25);
        e.flip(false, size);
        assert_eq!(e.crop_pos, 0.75);
    }

    #[test]
    fn a_painted_region_cuts_back_splits_and_covers_the_ones_it_meets() {
        let r = |from, to, level| Region { from, to, level };
        let mut regions = vec![r(1., 3., 0.), r(4., 5., 2.), r(6., 9., 0.5)];
        assert_eq!(paint(&mut regions, 2., 4.5, 1.5), 1);
        assert_eq!(regions, [r(1., 2., 0.), r(2., 4.5, 1.5), r(4.5, 5., 2.), r(6., 9., 0.5)]);
        // Inside one: it splits in two around the new one.
        assert_eq!(paint(&mut regions, 7., 8., 0.), 4);
        assert_eq!(regions[3..], [r(6., 7., 0.5), r(7., 8., 0.), r(8., 9., 0.5)]);
        // Over everything, leaving slivers too thin to keep.
        assert_eq!(paint(&mut regions, 1.02, 8.99, 1.), 0);
        assert_eq!(regions, [r(1.02, 8.99, 1.)]);
    }

    fn clip(from: f64, to: f64, speed: f64) -> Clip {
        Clip { from, to, speed }
    }

    #[test]
    fn the_timeline_and_the_recording_map_onto_each_other() {
        let mut e = Edit::new(20.);
        e.clips = vec![clip(10., 14., 2.), clip(0., 1., 0.5), clip(10., 12., 1.)];
        assert_eq!((e.length(), e.start_of(1), e.start_of(2)), (6., 2., 4.));
        assert_eq!([-1., 0., 1., 2., 3., 4., 6., 9.].map(|t| e.locate(t)), [(0, 10.), (0, 10.), (0, 12.), (1, 0.), (1, 0.5), (2, 10.), (2, 12.), (2, 12.)]);
        // The same second of the recording twice: each clip has its own place for it.
        assert_eq!((e.place(0, 12.), e.place(2, 12.), e.place(1, 9.)), (1., 6., 4.));
    }

    #[test]
    fn clips_split_move_repeat_and_go() {
        let mut e = Edit::new(10.);
        assert_eq!((e.split(0.05), e.split(9.95), e.split(4.), e.split(4.05), e.split(7.)), (None, None, Some(1), None, Some(2)));
        assert_eq!(e.clips, [clip(0., 4., 1.), clip(4., 7., 1.), clip(7., 10., 1.)]);
        assert_eq!(e.reorder(0, 3), 2);
        assert_eq!(e.clips, [clip(4., 7., 1.), clip(7., 10., 1.), clip(0., 4., 1.)]);
        assert_eq!((e.reorder(2, 0), e.reorder(1, 1), e.reorder(1, 2)), (0, 1, 1), "back, and twice where it was");
        assert!(e.remove(1) && e.duplicate(0));
        assert_eq!(e.clips, [clip(0., 4., 1.), clip(0., 4., 1.), clip(7., 10., 1.)]);
        assert!(e.remove(0) && e.remove(0) && !e.remove(0), "the last one stays");
        while e.duplicate(0) {}
        assert_eq!((e.clips.len(), e.split(1.)), (MAX_CLIPS, None));
    }

    #[test]
    fn a_split_follows_the_speed_and_edges_stop_at_the_recording() {
        let mut e = Edit::new(10.);
        e.clips[0].speed = 2.;
        e.split(2.);
        assert_eq!(e.clips, [clip(0., 4., 2.), clip(4., 10., 2.)]);
        e.trim(0, true, 99., 10.);
        e.trim(1, false, -5., 10.);
        assert_eq!(e.clips, [clip(0., 10., 2.), clip(0., 10., 2.)], "each reaches past the cut");
        e.trim(0, true, -5., 10.);
        e.trim(1, false, 99., 10.);
        assert_eq!(e.clips, [clip(0., 0.2, 2.), clip(9.8, 10., 2.)], "never shorter than it takes to see");
        assert!(e.can_play_at(0, 1.) && !e.can_play_at(0, 4.));
    }

    #[test]
    fn one_side_of_the_playhead_goes() {
        let mut e = Edit::new(10.);
        e.split(4.);
        e.clips[0].speed = 0.5;
        assert_eq!(e.length(), 14.);
        let whole = e.clone();
        assert!(!e.keep_side(0., true) && !e.keep_side(14., false) && !e.keep_side(0.02, false));
        assert_eq!(e, whole);
        assert!(e.keep_side(2., true));
        assert_eq!(e.clips, [clip(1., 4., 0.5), clip(4., 10., 1.)]);
        assert!(e.keep_side(6., false));
        assert_eq!(e.clips, [clip(1., 4., 0.5)]);
        let mut e = whole;
        assert!(e.keep_side(8.05, false));
        assert_eq!(e.clips, [clip(0., 4., 0.5)], "the sliver after the cut goes with the rest");
        (e.gains, e.muted) = (vec![1., 0.5, 2.], vec![false, true, false]);
        assert_eq!(e.live_gains(), [1., -1., 2.]);
    }
}
