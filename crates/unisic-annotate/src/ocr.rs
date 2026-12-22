//! The recognised text of the picture, after AnnotationCanvas's OCR pick mode: the glyphs
//! grouped into line segments, a caret selection made with the pointer, and the marks made
//! from it (highlight bands, redaction bars, the auto-redaction of findings).

use crate::{Annotations, Color, Item, Point, Redact, Shape};

/// One recognised glyph (OcrWord), in reading order.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    /// Left, top, right, bottom in image pixels.
    pub rect: [f32; 4],
    pub text: String,
    /// The recogniser's line.
    pub line: i32,
    pub space_before: bool,
}

/// A run of glyphs of one line with no wide gap: `first..=last` and the box around them.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub first: usize,
    pub last: usize,
    pub band: [f32; 4],
}

/// What a detector found in `Ocr::all_text`: `len` bytes from byte `start`.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub start: usize,
    pub len: usize,
    /// secret, email, iban, card, mac, ip or number.
    pub kind: String,
}

/// One finding's bars, as the review lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct Redaction {
    pub group: u32,
    pub kind: String,
    pub text: String,
    pub covered: bool,
}

#[derive(Default)]
pub struct Ocr {
    glyphs: Vec<Glyph>,
    segments: Vec<Segment>,
    /// The selection's carets, each 0 to the glyph count: anchor and active.
    carets: Option<(usize, usize)>,
    /// A press not yet released: where, its caret, and whether it became a drag.
    press: Option<(Point, Option<usize>, bool)>,
    /// The segment under the pointer.
    pub hover: Option<usize>,
}

fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn rtl(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(|c| matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF))
}

impl Ocr {
    /// rebuildOcrLines. Per line: a glyph much taller than the line's median (a bracket, a
    /// misread rule) is cut to the height of the others, and a gap over 4 median heights
    /// starts a new segment (two columns the recogniser read as one line).
    pub fn new(mut glyphs: Vec<Glyph>) -> Ocr {
        let mut segments = Vec::new();
        let mut from = 0;
        while from < glyphs.len() {
            let to = (from..glyphs.len()).find(|&i| glyphs[i].line != glyphs[from].line).unwrap_or(glyphs.len());
            let mut heights: Vec<f32> = glyphs[from..to].iter().map(|g| g.rect[3] - g.rect[1]).collect();
            heights.sort_by(f32::total_cmp);
            let median = heights[heights.len() / 2].max(1.);
            let tall = |g: &Glyph| g.rect[3] - g.rect[1] > 1.6 * median;
            let normal = glyphs[from..to].iter().filter(|g| !tall(g)).fold(None, |r: Option<(f32, f32)>, g| {
                Some(r.map_or((g.rect[1], g.rect[3]), |(t, b)| (t.min(g.rect[1]), b.max(g.rect[3]))))
            });
            if let Some((top, bottom)) = normal {
                for g in glyphs[from..to].iter_mut().filter(|g| tall(g) && g.rect[1] < bottom && g.rect[3] > top) {
                    (g.rect[1], g.rect[3]) = (g.rect[1].max(top), g.rect[3].min(bottom));
                }
            }
            let mut seg = Segment { first: from, last: from, band: glyphs[from].rect };
            for i in from + 1..to {
                if glyphs[i].rect[0] - glyphs[i - 1].rect[2] > 4. * median {
                    segments.push(std::mem::replace(&mut seg, Segment { first: i, last: i, band: glyphs[i].rect }));
                } else {
                    (seg.last, seg.band) = (i, union(seg.band, glyphs[i].rect));
                }
            }
            segments.push(seg);
            from = to;
        }
        Ocr { glyphs, segments, ..Default::default() }
    }

    pub fn glyphs(&self) -> &[Glyph] {
        &self.glyphs
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// ocrLineAt: the segment nearest to `p`, vertical distance far outweighing horizontal.
    pub fn line_at(&self, p: Point) -> Option<usize> {
        let far = |s: &Segment| {
            let out = |v: f32, lo: f32, hi: f32| (lo - v).max(v - hi).max(0.);
            out(p[1], s.band[1], s.band[3]) * 4096. + out(p[0], s.band[0], s.band[2])
        };
        (0..self.segments.len()).min_by(|&a, &b| far(&self.segments[a]).total_cmp(&far(&self.segments[b])))
    }

    /// ocrOverLine: whether `p` is on segment `k`, with some room around its band.
    pub fn over_line(&self, p: Point, k: usize) -> bool {
        let [l, t, r, b] = self.segments[k].band;
        let (px, py) = (0.6 * (b - t), 0.35 * (b - t));
        p[0] >= l - px && p[0] <= r + px && p[1] >= t - py && p[1] <= b + py
    }

    /// The segment `p` is over, if any.
    pub fn line_under(&self, p: Point) -> Option<usize> {
        self.line_at(p).filter(|&k| self.over_line(p, k))
    }

    fn glyph_on_line(&self, k: usize, x: f32) -> usize {
        let s = &self.segments[k];
        let off = |i: usize| (self.glyphs[i].rect[0] - x).max(x - self.glyphs[i].rect[2]).max(0.);
        (s.first..=s.last).min_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap_or(s.first)
    }

    /// ocrCaretAt: the caret nearest to `p` on the nearest segment; a glyph's leading half
    /// puts it before the glyph (the right half for right-to-left text).
    pub fn caret_at(&self, p: Point) -> Option<usize> {
        let i = self.glyph_on_line(self.line_at(p)?, p[0]);
        let g = &self.glyphs[i];
        let left = p[0] < (g.rect[0] + g.rect[2]) / 2.;
        Some(if left != rtl(&g.text) { i } else { i + 1 })
    }

    /// The selected glyphs `lo..hi`, when there are any.
    pub fn selection(&self) -> Option<(usize, usize)> {
        self.carets.filter(|(a, b)| a != b).map(|(a, b)| (a.min(b), a.max(b)))
    }

    pub fn clear_selection(&mut self) {
        (self.carets, self.press) = (None, None);
    }

    pub fn select_all(&mut self) {
        self.carets = Some((0, self.glyphs.len()));
    }

    /// A press only arms: the selection stays until the pointer drags or is released.
    pub fn press(&mut self, p: Point) {
        self.press = Some((p, self.caret_at(p), false));
    }

    /// Past `threshold` (5 screen pixels in image pixels) from the press, the selection
    /// runs from the press's caret to the pointer's. Whether it changed.
    pub fn drag_to(&mut self, p: Point, threshold: f32) -> bool {
        let Some((start, Some(anchor), dragged)) = self.press else { return false };
        if !dragged && (p[0] - start[0]).hypot(p[1] - start[1]) < threshold {
            return false;
        }
        self.press = Some((start, Some(anchor), true));
        let before = self.carets;
        self.carets = self.caret_at(p).map(|c| (anchor, c));
        before != self.carets
    }

    /// A click on a line selects its segment; on nothing it leaves the selection alone.
    pub fn release(&mut self, p: Point) {
        if let Some((_, _, false)) = self.press.take()
            && let Some(k) = self.line_under(p)
        {
            self.carets = Some((self.segments[k].first, self.segments[k].last + 1));
        }
    }

    pub fn dragging(&self) -> bool {
        self.press.is_some_and(|p| p.2)
    }

    /// A double click on a line selects the word: out to a space or the line's end.
    pub fn double_click(&mut self, p: Point) {
        let Some(k) = self.line_under(p) else { return };
        let (mut lo, mut hi) = (self.glyph_on_line(k, p[0]), self.glyph_on_line(k, p[0]));
        let joined = |i: usize| !self.glyphs[i].space_before && self.glyphs[i].line == self.glyphs[i - 1].line;
        while lo > 0 && joined(lo) {
            lo -= 1;
        }
        while hi + 1 < self.glyphs.len() && joined(hi + 1) {
            hi += 1;
        }
        self.carets = Some((lo, hi + 1));
    }

    /// ocrSelectedText: a newline where the recogniser's line changes.
    pub fn selected_text(&self) -> String {
        let Some((lo, hi)) = self.selection() else { return String::new() };
        let mut out = String::new();
        for i in lo..hi {
            if i > lo && self.glyphs[i].line != self.glyphs[i - 1].line {
                out.push('\n');
            } else if i > lo && self.glyphs[i].space_before {
                out.push(' ');
            }
            out.push_str(&self.glyphs[i].text);
        }
        out
    }

    /// ocrAllText: everything, a newline where the segment changes (a column gap splits what
    /// a detector must not read as one string), with the glyph each byte belongs to.
    pub fn all_text(&self) -> (String, Vec<Option<usize>>) {
        let (mut text, mut map) = (String::new(), Vec::new());
        for (k, s) in self.segments.iter().enumerate() {
            for i in s.first..=s.last {
                if i == s.first && k > 0 {
                    text.push('\n');
                    map.push(None);
                } else if i > s.first && self.glyphs[i].space_before {
                    text.push(' ');
                    map.push(None);
                }
                text.push_str(&self.glyphs[i].text);
                map.resize(text.len(), Some(i));
            }
        }
        (text, map)
    }

    /// ocrGlyphBars: a box per run of neighbouring `glyphs` (ascending) on one segment, as
    /// tall as the segment's band; a redaction's a fifth of that larger all around.
    pub fn bars(&self, glyphs: &[usize], redact: bool) -> Vec<[f32; 4]> {
        let segment = |i: usize| self.segments.iter().position(|s| (s.first..=s.last).contains(&i));
        let mut bars: Vec<[f32; 4]> = Vec::new();
        let mut last: Option<(usize, Option<usize>)> = None;
        for &i in glyphs.iter().filter(|&&i| i < self.glyphs.len()) {
            let (k, g) = (segment(i), self.glyphs[i].rect);
            match (last, bars.last_mut()) {
                (Some((prev, pk)), Some(bar)) if prev + 1 == i && pk == k => (bar[0], bar[2]) = (bar[0].min(g[0]), bar[2].max(g[2])),
                _ => {
                    let band = k.map_or(g, |k| self.segments[k].band);
                    bars.push([g[0], band[1], g[2], band[3]]);
                }
            }
            last = Some((i, k));
        }
        if redact {
            for b in &mut bars {
                let grow = (b[3] - b[1]) / 5.;
                *b = [b[0] - grow, b[1] - grow, b[2] + grow, b[3] + grow];
            }
        }
        bars
    }

    /// The selection as one bar per segment, for the canvas to paint.
    pub fn selection_bars(&self) -> Vec<[f32; 4]> {
        self.selection().map_or(Vec::new(), |(lo, hi)| self.bars(&(lo..hi).collect::<Vec<_>>(), false))
    }

    /// highlightOcrSelection's marks. The caller adds them as one step and clears the
    /// selection (the mode stays on, so actions chain).
    pub fn highlight(&self, color: Color, width: f32) -> Vec<Item> {
        self.selection_bars().into_iter().map(|bar| overhang(bar, 1., 1.)).map(|[l, t, r, b]| Item::new(Shape::Band([l, t], [r, b]), color, width)).collect()
    }

    /// redactOcrSelection's marks: opaque black boxes.
    pub fn redact(&self, width: f32) -> Vec<Item> {
        let glyphs: Vec<usize> = self.selection().map_or(Vec::new(), |(lo, hi)| (lo..hi).collect());
        self.bars(&glyphs, true).into_iter().map(|bar| black_bar(bar, width)).collect()
    }
}

/// A recognized box hugs the glyphs' bodies; a slanted or swashed letter (an italic V)
/// reaches past it, so a mark over text grows with the line's height, at least `x` and `y`.
pub fn overhang([l, t, r, b]: [f32; 4], x: f32, y: f32) -> [f32; 4] {
    let h = b - t;
    let (x, y) = (x.max(h * 0.12), y.max(h * 0.08));
    [l - x, t - y, r + x, b + y]
}

fn black_bar([l, t, r, b]: [f32; 4], width: f32) -> Item {
    let mut item = Item::new(Shape::Rect([l, t], [r, b]), [0, 0, 0, 255], width);
    (item.fill, item.fill_color) = (true, [0, 0, 0, 255]);
    item
}

/// applyTextAwareHighlight: the lines of text a highlighter `stroke` ran over, each the box
/// around the glyphs it touched. None (the stroke stays freehand) under two glyphs.
pub fn text_highlight(glyphs: &[Glyph], stroke: &[Point], width: f32) -> Option<Vec<[f32; 4]>> {
    if stroke.len() < 2 {
        return None;
    }
    let hw = (width / 2.).max(2.);
    // Liang-Barsky: whether the segment a-b has any part in the box.
    let crosses = |[l, t, r, b]: [f32; 4], a: Point, c: Point| {
        let (mut t0, mut t1) = (0f32, 1f32);
        let d = [c[0] - a[0], c[1] - a[1]];
        for (p, q) in [(-d[0], a[0] - l), (d[0], r - a[0]), (-d[1], a[1] - t), (d[1], b - a[1])] {
            if p == 0. {
                if q < 0. {
                    return false;
                }
            } else if p < 0. {
                t0 = t0.max(q / p);
            } else {
                t1 = t1.min(q / p);
            }
        }
        t0 <= t1
    };
    let mut lines: Vec<(i32, [f32; 4])> = Vec::new();
    let mut hits = 0;
    for g in glyphs {
        let grown = [g.rect[0] - hw, g.rect[1] - hw, g.rect[2] + hw, g.rect[3] + hw];
        if !stroke.windows(2).any(|s| crosses(grown, s[0], s[1])) {
            continue;
        }
        hits += 1;
        match lines.iter_mut().find(|l| l.0 == g.line) {
            Some(l) => l.1 = union(l.1, g.rect),
            None => lines.push((g.line, g.rect)),
        }
    }
    (hits >= 2).then(|| lines.into_iter().map(|l| overhang(l.1, 1., 1.)).collect())
}

/// sensitiveCounts: how many findings of each kind, kinds in order of first appearance.
pub fn sensitive_counts(findings: &[Finding]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for f in findings {
        match counts.iter_mut().find(|c| c.0 == f.kind) {
            Some(c) => c.1 += 1,
            None => counts.push((f.kind.clone(), 1)),
        }
    }
    counts
}

impl<B: Clone> Annotations<B> {
    /// autoRedact: a group of black bars over each of `findings` (those of `kinds`, all when
    /// empty) in `ocr.all_text()`, as one undo step. A finding whose bars all lie inside
    /// redaction bars already there (switched off ones too) is skipped. How many it covered.
    pub fn auto_redact(&mut self, ocr: &Ocr, findings: &[Finding], kinds: &[&str], width: f32) -> usize {
        let (text, map) = ocr.all_text();
        let mut placed: Vec<Item> = Vec::new();
        let (mut group, mut covered) = (self.max_group(), 0);
        for f in findings.iter().filter(|f| kinds.is_empty() || kinds.contains(&f.kind.as_str())) {
            let Some(range) = map.get(f.start..f.start + f.len) else { continue };
            let mut glyphs: Vec<usize> = range.iter().flatten().copied().collect();
            glyphs.dedup();
            let bars = ocr.bars(&glyphs, true);
            let inside = |bar: &[f32; 4]| {
                self.items.iter().chain(&placed).filter(|i| i.redact.is_some()).map(Item::bounds).any(|o| o[0] <= bar[0] && o[1] <= bar[1] && o[2] >= bar[2] && o[3] >= bar[3])
            };
            if bars.is_empty() || bars.iter().all(inside) {
                continue;
            }
            group += 1;
            covered += 1;
            let matched = text.get(f.start..f.start + f.len).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            for bar in bars {
                let mut item = black_bar(bar, width);
                item.redact = Some(Redact { kind: f.kind.clone(), group, off: false, text: matched.clone() });
                placed.push(item);
            }
        }
        self.add_all(placed);
        covered
    }

    /// removeRedactions: takes the auto-redaction bars of `kind` (all kinds when empty) away
    /// as one undo step. How many bars went.
    pub fn remove_redactions(&mut self, kind: &str) -> usize {
        let goes = |i: &Item| i.redact.as_ref().is_some_and(|r| kind.is_empty() || r.kind == kind);
        let count = self.items.iter().filter(|i| goes(i)).count();
        if count > 0 {
            self.edit_all(true).retain(|i| !goes(i));
        }
        count
    }

    /// redactions: each group once, in stacking order.
    pub fn redactions(&self) -> Vec<Redaction> {
        let mut out: Vec<Redaction> = Vec::new();
        for r in self.items.iter().filter_map(|i| i.redact.as_ref()) {
            if !out.iter().any(|o| o.group == r.group) {
                out.push(Redaction { group: r.group, kind: r.kind.clone(), text: r.text.clone(), covered: !r.off });
            }
        }
        out
    }

    /// setRedactionCovered: switches a group's bars on or off, an undo step when any changes.
    pub fn set_redaction_covered(&mut self, group: u32, covered: bool) -> bool {
        let differs = |i: &Item| i.redact.as_ref().is_some_and(|r| r.group == group && r.off == covered);
        if !self.items.iter().any(differs) {
            return false;
        }
        for r in self.edit_all(true).iter_mut().filter_map(|i| i.redact.as_mut()).filter(|r| r.group == group) {
            r.off = !covered;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "ab cd" on line 0, a far column "ef" on the same line, "gh" on line 1.
    fn page() -> Ocr {
        let g = |x: f32, y: f32, text: &str, line: i32, space: bool| Glyph { rect: [x, y, x + 8., y + 10.], text: text.into(), line, space_before: space };
        Ocr::new(vec![
            g(0., 0., "a", 0, false),
            g(10., 0., "b", 0, false),
            g(24., 0., "c", 0, true),
            g(34., 0., "d", 0, false),
            g(200., 0., "e", 0, true),
            g(210., 0., "f", 0, false),
            g(0., 20., "g", 1, false),
            g(10., 20., "h", 1, false),
        ])
    }

    #[test]
    fn lines_split_at_wide_gaps_and_tall_glyphs_are_cut() {
        let ocr = page();
        let spans: Vec<(usize, usize)> = ocr.segments().iter().map(|s| (s.first, s.last)).collect();
        assert_eq!(spans, [(0, 3), (4, 5), (6, 7)]);
        assert_eq!(ocr.segments()[0].band, [0., 0., 42., 10.]);
        let mut glyphs = page().glyphs().to_vec();
        glyphs[1].rect = [10., -30., 18., 40.];
        assert_eq!(Ocr::new(glyphs).glyphs()[1].rect, [10., 0., 18., 10.]);
    }

    #[test]
    fn the_pointer_picks_carets_lines_and_words() {
        let mut ocr = page();
        assert_eq!((ocr.line_at([300., 2.]), ocr.line_at([5., 14.]), ocr.line_at([5., 16.])), (Some(1), Some(0), Some(2)));
        assert!(ocr.over_line([45., 12.], 0) && !ocr.over_line([60., 5.], 0));
        assert_eq!((ocr.caret_at([1., 5.]), ocr.caret_at([7., 5.]), ocr.caret_at([100., 5.])), (Some(0), Some(1), Some(4)));
        // A press alone selects nothing; a drag past the threshold runs from its caret.
        ocr.press([11., 5.]);
        assert!(!ocr.drag_to([13., 5.], 5.) && ocr.selection().is_none());
        assert!(ocr.drag_to([40., 5.], 5.) && ocr.dragging());
        assert_eq!((ocr.selection(), ocr.selected_text().as_str()), (Some((1, 4)), "b cd"));
        ocr.release([40., 5.]);
        assert_eq!(ocr.selection(), Some((1, 4)), "a drag's release keeps it");
        // A click takes the segment, a click on nothing leaves it, a double click the word.
        ocr.press([205., 5.]);
        ocr.release([205., 5.]);
        assert_eq!(ocr.selected_text(), "ef");
        ocr.press([100., 100.]);
        ocr.release([100., 100.]);
        assert_eq!(ocr.selected_text(), "ef");
        ocr.double_click([36., 5.]);
        assert_eq!((ocr.selection(), ocr.selected_text().as_str()), (Some((2, 4)), "cd"));
        ocr.select_all();
        assert_eq!(ocr.selected_text(), "ab cd ef\ngh");
        assert_eq!(ocr.all_text().0, "ab cd\nef\ngh");
        assert_eq!(ocr.all_text().1[..7], [Some(0), Some(1), None, Some(2), Some(3), None, Some(4)]);
    }

    #[test]
    fn a_selection_becomes_bands_or_grown_black_bars() {
        let mut ocr = page();
        ocr.select_all();
        assert_eq!(ocr.selection_bars(), [[0., 0., 42., 10.], [200., 0., 218., 10.], [0., 20., 18., 30.]]);
        let bands = ocr.highlight([255, 234, 112, 255], 4.);
        // A tenth of a 10 high line and more reaches past the glyphs: an italic's overhang.
        let [l, t, r, b] = overhang([0., 0., 42., 10.], 1., 1.);
        assert_eq!((bands.len(), &bands[0].shape, [l, t, r, b].map(|v| (v * 10.).round() / 10.)), (3, &Shape::Band([l, t], [r, b]), [-1.2, -1., 43.2, 11.]));
        let bars = ocr.redact(4.);
        assert_eq!(bars[1].shape, Shape::Rect([198., -2.], [220., 12.]));
        assert!(bars[1].fill && bars[1].color == [0, 0, 0, 255] && bars[1].fill_color == [0, 0, 0, 255] && bars[1].redact.is_none());
    }

    #[test]
    fn findings_are_redacted_in_groups_once() {
        let ocr = page();
        let finding = |start: usize, len: usize, kind: &str| Finding { start, len, kind: kind.into() };
        // "b cd" and "gh".
        let found = [finding(1, 4, "secret"), finding(9, 2, "email")];
        assert_eq!(sensitive_counts(&found), [("secret".to_owned(), 1), ("email".to_owned(), 1)]);
        let mut marks: Annotations = Annotations::default();
        assert_eq!(marks.auto_redact(&ocr, &found, &["email"], 4.), 1);
        assert_eq!(marks.auto_redact(&ocr, &found, &[], 4.), 1, "the email is covered already");
        assert_eq!(marks.items().len(), 2);
        assert_eq!(marks.redactions(), [
            Redaction { group: 1, kind: "email".into(), text: "gh".into(), covered: true },
            Redaction { group: 2, kind: "secret".into(), text: "b cd".into(), covered: true },
        ]);
        assert!(marks.set_redaction_covered(2, false) && !marks.set_redaction_covered(2, false));
        assert!(!marks.redactions()[1].covered);
        // Switched off, the bar stays out of the export.
        let mut img = vec![255u8; 60 * 40 * 4];
        crate::composite(&mut img, 60, 40, [0., 0.], marks.items());
        assert_eq!((img[(5 * 60 + 20) * 4], img[(25 * 60 + 5) * 4]), (255, 0));
        assert_eq!(marks.auto_redact(&ocr, &found, &[], 4.), 0, "a switched-off bar still counts as there");
        // A copy gets a group of its own.
        assert_eq!(marks.duplicate(&[0], 16.), [2]);
        assert_eq!(marks.redactions().len(), 3);
        assert_eq!((marks.remove_redactions("secret"), marks.remove_redactions(""), marks.items().len()), (1, 2, 0));
        assert!(marks.undo() && marks.items().len() == 2);
    }

    #[test]
    fn a_highlighter_stroke_snaps_to_the_text_it_crossed() {
        let ocr = page();
        let lines = text_highlight(ocr.glyphs(), &[[2., 5.], [38., 6.]], 4.).unwrap();
        assert_eq!(lines, [overhang([0., 0., 42., 10.], 1., 1.)]);
        let two = text_highlight(ocr.glyphs(), &[[14., 5.], [14., 25.]], 4.).unwrap();
        assert_eq!(two, [[10., 0., 18., 10.], [10., 20., 18., 30.]].map(|l| overhang(l, 1., 1.)));
        assert!(text_highlight(ocr.glyphs(), &[[2., 5.], [3., 5.]], 4.).is_none(), "one glyph is not text");
        assert!(text_highlight(ocr.glyphs(), &[[100., 50.], [150., 60.]], 4.).is_none());
    }
}
