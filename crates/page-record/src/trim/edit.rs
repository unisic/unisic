//! What the trim window edits: the selection, the cuts inside it, the frame and the track
//! volumes. Plain data, so undo is a list of copies and the rules are tested without a window.

use unisic_record::trim::Region;

/// A region narrower than this, in seconds, is dropped: nothing a hand can aim at.
pub const MIN_REGION: f64 = 0.05;

/// The aspect's id as `trim::crop_rect` takes it, in the order of the combo box.
pub const ASPECTS: [(&str, &str); 4] = [("original", "As recorded"), ("16:9", "Landscape 16:9"), ("9:16", "Vertical 9:16"), ("1:1", "Square 1:1")];
/// The output's shorter side in px (0 = as recorded), in the order of the combo box.
pub const SIZES: [(u32, &str); 4] = [(0, "As recorded"), (1080, "1080p"), (720, "720p"), (480, "480p")];

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub start: f64,
    pub end: f64,
    /// Split points in seconds, ascending: they divide the selection into parts.
    pub splits: Vec<f64>,
    /// The dropped parts, each by the split it starts at, or -1 for the first: it stays
    /// dropped while the in-point moves.
    pub dropped: Vec<f64>,
    pub aspect: usize,
    pub crop_pos: f64,
    pub short_side: usize,
    /// One volume factor per audio track (1 = untouched) and whether it is left out.
    pub gains: Vec<f64>,
    pub muted: Vec<bool>,
    /// Per track, the stretches played louder or quieter, apart and ascending. Tied to the
    /// recording's time, not to the selection: moving the clip does not move them.
    pub regions: Vec<Vec<Region>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub start: f64,
    pub end: f64,
    pub key: f64,
    pub kept: bool,
}

impl Edit {
    pub fn new(duration: f64) -> Self {
        Self { start: 0., end: duration, splits: Vec::new(), dropped: Vec::new(), aspect: 0, crop_pos: 0.5, short_side: 0, gains: Vec::new(), muted: Vec::new(), regions: Vec::new() }
    }

    pub fn parts(&self) -> Vec<Part> {
        let (mut out, mut from, mut key) = (Vec::new(), self.start, -1.);
        let part = |start, end, key| Part { start, end, key, kept: !self.dropped.contains(&key) };
        for &t in &self.splits {
            // A split the in-point has passed still names the part the in-point sits in.
            if t <= self.start + 0.05 {
                key = t;
            } else if t < self.end - 0.05 {
                out.push(part(from, t, key));
                (from, key) = (t, t);
            }
        }
        out.push(part(from, self.end, key));
        out
    }

    pub fn kept(&self) -> Vec<Part> {
        self.parts().into_iter().filter(|p| p.kept).collect()
    }

    pub fn kept_length(&self) -> f64 {
        self.kept().iter().map(|p| p.end - p.start).sum()
    }

    pub fn part_at(&self, t: f64) -> Option<Part> {
        self.parts().into_iter().find(|p| t >= p.start && t < p.end)
    }

    pub fn split_at(&mut self, t: f64) {
        if t <= self.start + 0.1 || t >= self.end - 0.1 || self.splits.iter().any(|s| (s - t).abs() < 0.1) {
            return;
        }
        // Splitting a dropped part drops both halves.
        if self.part_at(t).is_some_and(|p| !p.kept) {
            self.dropped.push(t);
        }
        self.splits.push(t);
        self.splits.sort_by(f64::total_cmp);
    }

    pub fn toggle_drop_at(&mut self, t: f64) {
        let Some(part) = self.part_at(t.min(self.end - 0.001).max(self.start)) else { return };
        if !part.kept {
            self.dropped.retain(|k| *k != part.key);
        } else if self.kept().len() > 1 {
            // The clip cannot become empty.
            self.dropped.push(part.key);
        }
    }

    /// Where playback goes from `t` inside a dropped part: the next kept part's start.
    pub fn next_kept_from(&self, t: f64) -> Option<f64> {
        self.kept().iter().find(|p| p.end > t + 0.02).map(|p| t.max(p.start))
    }

    pub fn loop_start(&self) -> f64 {
        self.kept().first().map_or(self.start, |p| p.start)
    }

    /// One gain per track for the export, -1 for a track left out.
    pub fn live_gains(&self) -> Vec<f64> {
        self.gains.iter().zip(&self.muted).map(|(gain, muted)| if *muted { -1. } else { *gain }).collect()
    }

    /// Moves the selection of `before` so it starts at `start`, its cuts with it.
    pub fn shift_from(&mut self, before: &Edit, start: f64, duration: f64) {
        let shift = start - before.start;
        self.start = start;
        self.end = (start + before.end - before.start).min(duration);
        self.splits = before.splits.iter().map(|t| t + shift).collect();
        self.dropped = before.dropped.iter().map(|k| if before.splits.contains(k) { k + shift } else { *k }).collect();
    }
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

    fn spans(edit: &Edit) -> Vec<(f64, f64, bool)> {
        edit.parts().iter().map(|p| (p.start, p.end, p.kept)).collect()
    }

    #[test]
    fn splits_make_parts_and_a_part_can_be_dropped_but_not_the_last() {
        let mut edit = Edit::new(10.);
        edit.split_at(4.);
        edit.split_at(4.05); // too near the first
        edit.split_at(0.05); // too near the in-point
        edit.split_at(7.);
        assert_eq!(spans(&edit), [(0., 4., true), (4., 7., true), (7., 10., true)]);
        edit.toggle_drop_at(5.);
        edit.toggle_drop_at(0.);
        assert_eq!(spans(&edit), [(0., 4., false), (4., 7., false), (7., 10., true)]);
        edit.toggle_drop_at(9.);
        assert_eq!(edit.kept().len(), 1, "the clip cannot become empty");
        assert_eq!((edit.kept_length(), edit.loop_start(), edit.next_kept_from(1.), edit.next_kept_from(9.99)), (3., 7., Some(7.), None));
        // Splitting a dropped part drops both halves; restoring one leaves the other.
        edit.split_at(5.5);
        assert_eq!(spans(&edit)[1..3], [(4., 5.5, false), (5.5, 7., false)]);
        edit.toggle_drop_at(6.);
        assert_eq!(spans(&edit)[1..3], [(4., 5.5, false), (5.5, 7., true)]);
    }

    #[test]
    fn a_dropped_part_stays_dropped_while_the_in_point_moves_past_a_split() {
        let mut edit = Edit::new(10.);
        edit.split_at(4.);
        edit.toggle_drop_at(5.);
        edit.start = 6.;
        assert_eq!(spans(&edit), [(6., 10., false)]);
        edit.start = 2.;
        assert_eq!(spans(&edit), [(2., 4., true), (4., 10., false)]);
    }

    #[test]
    fn moving_the_selection_takes_its_cuts_along() {
        let mut edit = Edit::new(10.);
        (edit.start, edit.end) = (1., 5.);
        edit.split_at(3.);
        edit.toggle_drop_at(4.);
        let before = edit.clone();
        edit.shift_from(&before, 4., 10.);
        assert_eq!(spans(&edit), [(4., 6., true), (6., 8., false)]);
        (edit.gains, edit.muted) = (vec![1., 0.5, 2.], vec![false, true, false]);
        assert_eq!(edit.live_gains(), [1., -1., 2.]);
    }
}
