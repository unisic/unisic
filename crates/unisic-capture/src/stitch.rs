// Scrolling screenshots: the frames of a region the user scrolls, stitched into one
// tall image. A port of unisic/src/capture/ScrollStitcher.cpp, rule for rule.
//
// Alignment is pixel-exact: a per-row luminance profile proposes candidate shifts and
// each is verified row by row against the real pixels. Rows are copied verbatim, never
// resampled. Rows that stay put while the content moves (sticky headers and footers,
// overlays pinned to the view, columns that do not scroll) are left out of the matching
// and kept once. The view is tracked in document rows, so scrolling up extends the top.

use crate::Image;

/// Tolerance of a matching pixel of the smoothed pictures: absorbs two ways of drawing
/// the same glyph, far below the contrast a misaligned glyph edge makes.
const TOL: i32 = 24;
/// Contrast inside a row that makes it carry information; flat rows match any shift.
const FLAT: i32 = 24;
/// An overlay pinned to the view is the same bytes in every frame, give or take rounding.
const STILL: i32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The first frame, or a replacement before the first scroll.
    Started,
    /// New rows were added.
    Stitched,
    /// No scroll: identical, or only a small part changed.
    Unchanged,
    /// The content moved but no shift fits: scrolled too fast.
    Unmatched,
    /// The size cap is reached.
    Full,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shift {
    /// Most of the area between the sticky bands changed.
    pub changed: bool,
    /// A verified shift was found.
    pub ok: bool,
    /// Above 0 the content moved up (scrolled down).
    pub dy: i32,
    /// Top rows that did not move, or hold something pinned to the view.
    pub header: i32,
    pub footer: i32,
    /// The part of header and footer owed to pinned overlays (a floating bar, a badge).
    pub pinned_top: i32,
    pub pinned_bottom: i32,
    /// Overlapping rows of the newer frame that differ from the older one.
    pub stale_rows: Vec<i32>,
}

#[inline]
fn near(a: &[u8], b: &[u8], tol: i32) -> bool {
    (a[0] as i32 - b[0] as i32).abs() <= tol
        && (a[1] as i32 - b[1] as i32).abs() <= tol
        && (a[2] as i32 - b[2] as i32).abs() <= tol
}

/// Rows of the smoothed pictures compared over some columns.
struct Rows<'a> {
    prev: &'a [u8],
    curr: &'a [u8],
    n: usize,
    cols: &'a [usize],
    /// Mismatching pixels a row may have (a scrollbar thumb, a caret).
    allowed: usize,
}

impl Rows<'_> {
    fn equal(&self, prev_row: usize, curr_row: usize) -> bool {
        let (a, b) = (&self.prev[prev_row * self.n..], &self.curr[curr_row * self.n..]);
        let mut bad = 0;
        for &i in self.cols {
            if (a[i] as i32 - b[i] as i32).abs() > TOL {
                bad += 1;
                if bad > self.allowed {
                    return false;
                }
            }
        }
        true
    }

    fn informative(&self, curr_row: usize) -> bool {
        let b = &self.curr[curr_row * self.n..];
        let first = b[self.cols[0]] as i32;
        self.cols.iter().any(|&i| (b[i] as i32 - first).abs() > FLAT)
    }
}

/// The picture alignment is judged on: n columns, every sx pixels, each the luminance
/// averaged over the 3 pixels around it in its row, one gray byte. A browser draws the
/// same text with coloured sub-pixel fringes at one moment and plain gray at the next;
/// averaging along the row removes the fringes and keeps the vertical resolution.
fn smoothed(src: &Image, sx: usize, n: usize) -> Vec<u8> {
    let w = src.width() as usize;
    let mut out = vec![0; n * src.height() as usize];
    let mut l = vec![0u32; w + 2];
    for (row, o) in src.as_raw().chunks_exact(w * 4).zip(out.chunks_exact_mut(n)) {
        for (x, p) in row.chunks_exact(4).enumerate() {
            l[x + 1] = p[0] as u32 + 2 * p[1] as u32 + p[2] as u32;
        }
        l[0] = l[1];
        l[w + 1] = l[w];
        for (i, v) in o.iter_mut().enumerate() {
            *v = ((l[i * sx] + l[i * sx + 1] + l[i * sx + 2]) / 12) as u8;
        }
    }
    out
}

/// Pure alignment of two equally sized frames.
pub fn find_shift(prev_img: &Image, curr_img: &Image) -> Shift {
    let mut out = Shift::default();
    if prev_img.width() == 0 || prev_img.dimensions() != curr_img.dimensions() {
        return out;
    }
    let (w, h) = (curr_img.width() as usize, curr_img.height() as usize);
    if w < 8 || h < 32 {
        return out;
    }
    let (raw_prev, raw_curr) = (prev_img.as_raw(), curr_img.as_raw());
    // A page standing still, the usual state, needs none of the work below.
    if raw_prev == raw_curr {
        return out;
    }

    // At most ~640 columns: enough of each row to tell text lines apart.
    let sx = (w / 640).max(1);
    // The right edge is skipped: the scrollbar thumb moves at its own pace.
    let scrollbar = (w / 16).clamp(8, 40);
    let n = (w - scrollbar + sx - 1) / sx;
    if n < 4 {
        return out;
    }
    let prev = smoothed(prev_img, sx, n);
    let curr = smoothed(curr_img, sx, n);

    // Columns that did not change at all do not scroll (sidebar, blank margin).
    let mut moved = vec![false; n];
    let mut left = n;
    for (a, b) in prev.chunks_exact(n).zip(curr.chunks_exact(n)) {
        if left == 0 {
            break;
        }
        for i in 0..n {
            if !moved[i] && (a[i] as i32 - b[i] as i32).abs() > TOL {
                moved[i] = true;
                left -= 1;
            }
        }
    }
    let mut cols: Vec<usize> = (0..n).filter(|&i| moved[i]).collect();
    if cols.len() < 4 {
        return out; // identical, or a few pixels flickered
    }

    // Changes far apart span as many rows as a scroll does, yet nothing moved (a hovered
    // link plus a highlighted contents entry). In a scroll nearly every informative row
    // of a block of columns differs in place, here a few percent do. Blocks that stay
    // put leave the comparison, and no block with text left means nothing scrolled. That
    // keeps a sticky sidebar out of the way too, but only when the moving blocks are at
    // least half of the columns: otherwise a panel scrolling by itself would pass for the page.
    {
        let gap = (12.max(2 * sx) + sx - 1) / sx;
        let mut moving = Vec::new();
        let (mut text, mut text_moved) = (false, false);
        let mut i = 0;
        while i < cols.len() {
            let mut j = i + 1;
            while j < cols.len() && cols[j] - cols[j - 1] <= gap {
                j += 1;
            }
            let block = &cols[i..j];
            let br = Rows { prev: &prev, curr: &curr, n, cols: block, allowed: (block.len() / 50).max(1) };
            let (mut inf, mut changed) = (0, 0);
            for y in 0..h {
                if br.informative(y) {
                    inf += 1;
                    changed += !br.equal(y, y) as usize;
                }
            }
            text |= inf > 0;
            if inf == 0 || changed * 2 >= inf {
                moving.extend_from_slice(block);
                text_moved |= inf > 0;
            }
            i = j;
        }
        if moving.is_empty() || (text && !text_moved) {
            return out;
        }
        if moving.len() >= 4 && moving.len() * 2 >= cols.len() {
            cols = moving;
        }
    }

    // A row still matches with a few differing pixels (a blinking caret). Any looser and
    // the ascender rows of a misaligned text line, a handful of ink pixels, would pass.
    let rows = Rows { prev: &prev, curr: &curr, n, cols: &cols, allowed: (cols.len() / 50).max(1) };

    // Sticky rows: identical at the same position in both frames.
    let mut header = 0;
    while header < h && rows.equal(header, header) {
        header += 1;
    }
    if header == h {
        return out;
    }
    let mut footer = 0;
    while footer < h - header && rows.equal(h - 1 - footer, h - 1 - footer) {
        footer += 1;
    }
    out.header = header as i32;
    out.footer = footer as i32;

    // A scroll moves nearly everything between the sticky bands; a change confined to a
    // small band is an animation, a hover or a caret.
    let (area_top, area_bottom) = (header as i32, (h - footer) as i32);
    let area_h = area_bottom - area_top;
    if area_h < 32.max(h as i32 / 4) {
        return out;
    }
    out.changed = true;
    let min_overlap = 16.max(area_h / 8);
    let max_shift = area_h - min_overlap;
    if max_shift < 1 {
        return out;
    }
    // Rows of the newer frame that the older one shows `d` rows further down.
    let overlap = |d: i32| if d > 0 { (area_top, area_bottom - d) } else { (area_top - d, area_bottom) };

    // Coarse search: row luminance sums over the sampled columns.
    let sums = |pic: &[u8]| -> Vec<i64> {
        pic.chunks_exact(n).map(|r| cols.iter().map(|&i| 4 * r[i] as i64).sum()).collect()
    };
    let (pp, pc) = (sums(&prev), sums(&curr));
    // One changed row (a loaded image) cannot push the true shift out of the candidates.
    let cap = cols.len() as i64 * 4 * 16;
    let mut cands: Vec<(i32, f64)> = (-max_shift..=max_shift)
        .filter(|&d| d != 0)
        .map(|d| {
            let (y0, y1) = overlap(d);
            let sum: i64 = (y0..y1).map(|y| cap.min((pc[y as usize] - pp[(y + d) as usize]).abs())).sum();
            (d, sum as f64 / (y1 - y0) as f64)
        })
        .collect();
    cands.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut check = Vec::new();
    for &(c, _) in cands.iter().take(6) {
        for d in c - 1..=c + 1 {
            if d != 0 && d.abs() <= max_shift && !check.contains(&d) {
                check.push(d);
            }
        }
    }

    // Exact verification. At least 75 % of the informative rows must match, not counting
    // one window of rows that differ: a hover card or a picture that finishes loading
    // covers part of the view for a few frames and would make the true shift fail.
    let (mut best_inf, mut best_bad, mut best_d) = (None, 0, 0i32);
    let mut miss = Vec::new();
    let mut flags = Vec::new(); // per row of the overlap: bit 0 informative, bit 1 matching
    'verify: for &d in &check {
        let (y0, y1) = overlap(d);
        let (y0, y1) = (y0 as usize, y1 as usize);
        let len = y1 - y0;
        let window = len / 3;
        let (mut inf, mut inf_ok, mut bad) = (0, 0, 0);
        miss.clear();
        flags.clear();
        flags.resize(len, 0u8);
        for y in y0..y1 {
            let ok = rows.equal((y as i32 + d) as usize, y);
            let info = rows.informative(y);
            flags[y - y0] = info as u8 | (ok as u8) << 1;
            inf += info as usize;
            inf_ok += (info && ok) as usize;
            bad += !ok as usize;
            if info && !ok {
                miss.push(y);
                if miss.len() > window + len / 4 {
                    continue 'verify; // cannot reach 75 % any more
                }
            }
        }
        if inf_ok < 6 {
            continue;
        }
        let mut fits = inf_ok * 4 >= inf * 3;
        if !fits && inf_ok * 2 >= inf {
            let (mut first, mut covered, mut lo, mut hi) = (0, 0, 0, None);
            for last in 0..miss.len() {
                while miss[last] - miss[first] >= window {
                    first += 1;
                }
                if last - first + 1 > covered {
                    (covered, lo, hi) = (last - first + 1, first, Some(last));
                }
            }
            let (mut win_inf, mut win_ok) = (0, 0);
            if let Some(hi) = hi {
                for &f in &flags[miss[lo] - y0..=miss[hi] - y0] {
                    win_inf += (f & 1) as usize;
                    win_ok += (f == 3) as usize;
                }
            }
            let (rest_inf, rest_ok) = (inf - win_inf, inf_ok - win_ok);
            fits = rest_ok >= 6 && rest_ok * 4 >= rest_inf * 3;
        }
        if !fits {
            continue;
        }
        let better = match best_inf {
            None => true,
            Some(b) => inf_ok > b || (inf_ok == b && (bad < best_bad || (bad == best_bad && d.abs() < best_d.abs()))),
        };
        if better {
            (best_inf, best_bad, best_d) = (Some(inf_ok), bad, d);
        }
    }
    if best_inf.is_none() {
        return out;
    }
    out.ok = true;
    out.dy = best_d;

    let quarter = h / 4;
    let mut mid_changed = false;
    let (y0, y1) = overlap(best_d);
    for y in y0 as usize..y1 as usize {
        if !rows.equal((y as i32 + best_d) as usize, y) {
            out.stale_rows.push(y as i32);
            mid_changed |= y >= quarter && y < h - quarter;
        }
    }

    // Overlays pinned to the view that leave no whole row standing still: a navigation
    // bar floating below the top edge and narrower than the view, a badge in a corner of
    // the margin. Their pixels keep their bytes while the page behind them moved, so they
    // differ from what the shift brings there; a scrolled pixel matches its shifted self.
    // Only the outer quarters can hold such a band; a column like that in the middle is
    // static content. A pair whose middle changed too (a hover card, a loading picture)
    // is left out: a page pixel matching in place would pass for an overlay.
    if !mid_changed {
        let d = best_d;
        fn line(pic: &[u8], y: usize, len: usize) -> &[u8] {
            &pic[y * len..(y + 1) * len]
        }
        let row = |pic, y| line(pic, y, n);
        let raw = |img, y| line(img, y, w * 4);
        let shifted = |y: usize, by: i32| -> Option<usize> {
            let t = y as i32 + by;
            (0..h as i32).contains(&t).then_some(t as usize)
        };
        // Seeds of row y, handed to on_seed(i) until it returns true. A seed is a pixel
        // whose bytes did not change, on an edge that stood still too, against a
        // neighbour that kept its value, and that differs from the pixel the shift brings
        // to it on every side the frames have.
        let seeds = |y: usize, on_seed: &mut dyn FnMut(usize) -> bool| {
            let (fwd, back) = (shifted(y, d), shifted(y, -d));
            if fwd.is_none() && back.is_none() {
                return;
            }
            let (c, p) = (row(&curr, y), row(&prev, y));
            let up = (y > 0).then(|| (row(&curr, y - 1), row(&prev, y - 1)));
            let down = (y + 1 < h).then(|| (row(&curr, y + 1), row(&prev, y + 1)));
            let pf = fwd.map(|f| row(&prev, f));
            let cb = back.map(|b| row(&curr, b));
            let (rc, rp) = (raw(raw_curr, y), raw(raw_prev, y));
            for i in 0..n {
                let v = c[i] as i32;
                if (v - p[i] as i32).abs() > STILL
                    || pf.is_some_and(|pf| (v - pf[i] as i32).abs() <= TOL)
                    || cb.is_some_and(|cb| (p[i] as i32 - cb[i] as i32).abs() <= TOL)
                {
                    continue;
                }
                let edge_to = |(cq, pq): (&[u8], &[u8]), o: usize| {
                    (v - cq[o] as i32).abs() > FLAT && (cq[o] as i32 - pq[o] as i32).abs() <= STILL
                };
                if !((i > 0 && edge_to((c, p), i - 1))
                    || (i + 1 < n && edge_to((c, p), i + 1))
                    || up.is_some_and(|q| edge_to(q, i))
                    || down.is_some_and(|q| edge_to(q, i)))
                {
                    continue;
                }
                let x = i * sx * 4;
                if near(&rp[x..], &rc[x..], STILL) && on_seed(i) {
                    return;
                }
            }
        };
        let mut static_col = vec![false; n];
        for y in quarter..h - quarter {
            seeds(y, &mut |i| {
                static_col[i] = true;
                false
            });
        }
        // Two pixels, so a single noisy one cannot make a band.
        let pinned = |y: usize| {
            let (mut found, mut two) = (0, false);
            seeds(y, &mut |i| {
                two = !static_col[i] && {
                    found += 1;
                    found == 2
                };
                two
            });
            two
        };
        let mut top = 0;
        for y in (0..quarter).rev() {
            if pinned(y) {
                top = y + 1;
                break;
            }
        }
        let mut bottom = 0;
        for y in h - quarter..h {
            if pinned(y) {
                bottom = h - y;
                break;
            }
        }
        // The band goes on over rows of the overlay that hold no seed (its border or
        // shadow, a dark badge on a dark margin), only in columns that never moved: in
        // the page a pixel of background between lines of text does that too.
        let edge_row = |y: usize| {
            let (fwd, back) = (shifted(y, d), shifted(y, -d));
            if let Some(f) = fwd
                && !rows.equal(f, y)
            {
                return true;
            }
            if fwd.is_none() && back.is_none() {
                return false;
            }
            let (rc, rp) = (raw(raw_curr, y), raw(raw_prev, y));
            let rf = fwd.map(|f| raw(raw_prev, f));
            let rb = back.map(|b| raw(raw_curr, b));
            (0..n).any(|i| {
                let x = i * sx * 4;
                !moved[i]
                    && !static_col[i]
                    && near(&rp[x..], &rc[x..], STILL)
                    && rf.is_none_or(|rf| !near(&rc[x..], &rf[x..], STILL))
                    && rb.is_none_or(|rb| !near(&rp[x..], &rb[x..], STILL))
            })
        };
        if top > 0 {
            while top < quarter && edge_row(top) {
                top += 1;
            }
        }
        if bottom > 0 {
            while bottom < quarter && edge_row(h - 1 - bottom) {
                bottom += 1;
            }
        }
        out.pinned_top = top as i32;
        out.pinned_bottom = bottom as i32;
        out.header = out.header.max(top as i32);
        out.footer = out.footer.max(bottom as i32);
    }
    out
}

/// Rows `from..to` of a frame's pixels, `w` wide.
fn rows_of(img: &Image, from: i32, to: i32) -> Vec<u8> {
    let rb = img.width() as usize * 4;
    img.as_raw()[from as usize * rb..to as usize * rb].to_vec()
}

#[derive(Default)]
pub struct ScrollStitcher {
    /// The last aligned frame.
    prev: Image,
    /// Document row of prev's row 0.
    pos: i32,
    /// A scroll has been stitched since the first frame.
    moved: bool,
    full: bool,
    /// Body rows, document row r at canvas row r - canvas_top.
    canvas: Vec<u8>,
    canvas_top: i32,
    /// Body range [top, bottom) in document rows.
    top: i32,
    bottom: i32,
    /// Sticky header shown above the body and footer below it, rows of the frame width.
    head: Vec<u8>,
    tail: Vec<u8>,
    /// Document row of head's first row, and the row just past tail.
    head_pos: i32,
    tail_end: i32,
    /// Largest pinned bands seen in this capture: an overlay pinned to the view stays for all of it.
    pin_top: i32,
    pin_bottom: i32,
    /// Rows of `prev` near its top or bottom edge that changed in place when it came in:
    /// a picture that loaded, or a bar that had just pinned itself there. The next frame
    /// tells which, so they wait for it.
    pending: Vec<i32>,
    frame_count: i32,
}

impl ScrollStitcher {
    /// Smaller frames are refused (add_frame says Unchanged), so a region below this can
    /// never produce an image.
    pub const MIN_WIDTH: u32 = 8;
    pub const MIN_HEIGHT: u32 = 32;
    /// Upper bound for the stitched image. A 1920 px wide region gets ~34000 rows.
    pub const MAX_BYTES: usize = 256 * 1024 * 1024;

    pub fn new() -> Self {
        Self::default()
    }

    fn row_bytes(&self) -> usize {
        self.prev.width() as usize * 4
    }

    fn rows(&self, band: &[u8]) -> i32 {
        (band.len() / self.row_bytes().max(1)) as i32
    }

    /// The width every frame of this capture has.
    pub fn width(&self) -> u32 {
        self.prev.width()
    }

    pub fn height(&self) -> u32 {
        if self.frame_count == 0 {
            return 0;
        }
        (self.rows(&self.head) + (self.bottom - self.top) + self.rows(&self.tail)) as u32
    }

    pub fn frame_count(&self) -> i32 {
        self.frame_count
    }

    pub fn is_full(&self) -> bool {
        self.full
    }

    pub fn is_empty(&self) -> bool {
        self.frame_count == 0
    }

    /// Document row of the newest aligned frame; the image started from row 0.
    pub fn frame_pos(&self) -> i32 {
        self.pos
    }

    pub fn last_frame(&self) -> &Image {
        &self.prev
    }

    fn restart(&mut self, frame: Image) {
        let h = frame.height() as i32;
        *self = Self { prev: frame, tail_end: h, frame_count: 1, ..Self::default() };
        if self.ensure_canvas(0, h) {
            self.canvas[..self.prev.as_raw().len()].copy_from_slice(self.prev.as_raw());
        }
        self.bottom = h;
    }

    fn ensure_canvas(&mut self, top: i32, bottom: i32) -> bool {
        let rb = self.row_bytes();
        let max_rows = (Self::MAX_BYTES / rb) as i32;
        if bottom - top > max_rows {
            return false;
        }
        let cap = (self.canvas.len() / rb) as i32;
        if !self.canvas.is_empty() && top >= self.canvas_top && bottom <= self.canvas_top + cap {
            return true;
        }
        let need = bottom - top;
        let new_cap = max_rows.min((need + 2048).max(cap * 3 / 2));
        // Headroom goes where the growth happened: below for scrolling down, above for up.
        let new_top = if !self.canvas.is_empty() && top < self.canvas_top { bottom - new_cap } else { top };
        let mut bigger = Vec::new();
        if bigger.try_reserve_exact(new_cap as usize * rb).is_err() {
            return false;
        }
        bigger.resize(new_cap as usize * rb, 0);
        let (from, to) = ((self.top - self.canvas_top) as usize * rb, (self.bottom - self.canvas_top) as usize * rb);
        let at = (self.top - new_top) as usize * rb;
        bigger[at..at + to - from].copy_from_slice(&self.canvas[from..to]);
        self.canvas = bigger;
        self.canvas_top = new_top;
        true
    }

    fn write_row(&mut self, doc_row: i32, src: &Image, src_row: i32) {
        let rb = self.row_bytes();
        let at = (doc_row - self.canvas_top) as usize * rb;
        let from = src_row as usize * rb;
        self.canvas[at..at + rb].copy_from_slice(&src.as_raw()[from..from + rb]);
    }

    pub fn add_frame(&mut self, frame: Image) -> Outcome {
        if frame.width() < Self::MIN_WIDTH || frame.height() < Self::MIN_HEIGHT {
            return Outcome::Unchanged;
        }
        if self.full {
            return Outcome::Full;
        }
        if self.frame_count == 0 || frame.dimensions() != self.prev.dimensions() {
            if self.frame_count != 0 && self.moved {
                return Outcome::Unchanged; // geometry changed mid-capture: keep what we have
            }
            self.restart(frame);
            return Outcome::Started;
        }

        let s = find_shift(&self.prev, &frame);
        if !s.changed {
            return Outcome::Unchanged;
        }
        if !s.ok {
            // Before the first scroll the newest frame is the truth: the region overlay
            // may still have been fading out, or the page was settling.
            if !self.moved {
                self.restart(frame);
                return Outcome::Started;
            }
            return Outcome::Unmatched;
        }

        let (w, h) = (frame.width(), frame.height() as i32);
        // A pinned overlay seen once is there for the whole capture.
        self.pin_top = self.pin_top.max(s.pinned_top);
        self.pin_bottom = self.pin_bottom.max(s.pinned_bottom);
        let head_rows = s.header.max(self.pin_top);
        let foot_rows = s.footer.max(self.pin_bottom);

        // The head covers document rows [head_pos, top), the tail [bottom, tail_end).
        // When prev's sticky band is bigger than what is filed as head or tail (the first
        // frame went in whole), move those rows out of the body.
        if self.head_pos == self.pos && self.top < self.pos + head_rows {
            self.top = self.pos + head_rows;
            self.head = rows_of(&self.prev, 0, head_rows);
        }
        if self.tail_end == self.pos + h && self.bottom > self.pos + h - foot_rows {
            self.bottom = self.pos + h - foot_rows;
            self.tail = rows_of(&self.prev, h - foot_rows, h);
        }

        // What changed in place at an edge of prev and now scrolled on with the page was
        // content; what stayed is a bar that appeared mid-capture and belongs in no row.
        if !self.pending.is_empty() {
            let prev = self.prev.clone();
            for y in std::mem::take(&mut self.pending) {
                let r = self.pos + y;
                if y >= head_rows && y < h - foot_rows && r >= self.top && r < self.bottom {
                    self.write_row(r, &prev, y);
                }
            }
        }

        let pos = self.pos + s.dy;
        let a_top = pos + head_rows;
        let a_bottom = pos + h - foot_rows;
        if a_top > self.bottom || a_bottom < self.top {
            return Outcome::Unmatched; // cannot happen with a verified overlap
        }

        // Grow upwards only when this frame also replaces the whole head, downwards only
        // when it replaces the whole tail; otherwise rows in the head or tail would be
        // lost or doubled.
        let up_ok = pos <= self.head_pos;
        let down_ok = pos + h >= self.tail_end;
        let mut new_top = if up_ok { self.top.min(a_top) } else { self.top };
        let mut new_bottom = if down_ok { self.bottom.max(a_bottom) } else { self.bottom };

        // Clamp the growth to the size cap, keeping the body contiguous.
        let max_rows = (Self::MAX_BYTES / (w as usize * 4)) as i32 - self.rows(&self.head) - self.rows(&self.tail);
        let mut clamped = false;
        if new_bottom - new_top > max_rows {
            clamped = true;
            new_bottom = self.bottom.max(new_top + max_rows);
            new_top = self.top.min(new_bottom - max_rows);
        }
        if !self.ensure_canvas(new_top, new_bottom) {
            self.full = true;
            return Outcome::Full;
        }

        for r in (new_top..self.top).chain(self.bottom..new_bottom) {
            self.write_row(r, &frame, r - pos);
        }
        // Rows that changed in place (an image finished loading) take the newer pixels,
        // except in a band: there they are the pinned overlay, and a row of it painted
        // into the page would stay.
        for &y in &s.stale_rows {
            let r = pos + y;
            if y < head_rows || y >= h - foot_rows {
                continue;
            }
            if y < h / 4 || y >= h - h / 4 {
                self.pending.push(y);
            } else if r >= self.top && r < self.bottom {
                self.write_row(r, &frame, y);
            }
        }

        let grew = new_top < self.top || new_bottom > self.bottom;
        if clamped {
            // The capped edge no longer meets this frame's sticky band.
            if new_top < self.top || a_top < new_top {
                self.head.clear();
                self.head_pos = new_top;
            }
            if new_bottom > self.bottom || a_bottom > new_bottom {
                self.tail.clear();
                self.tail_end = new_bottom;
            }
        } else {
            // This frame reaches past the head (tail), so its rows above (below) the body
            // become the new head (tail): usually its sticky band, or the part of it
            // outside the body.
            if up_ok {
                self.head = rows_of(&frame, 0, (new_top - pos).max(0));
                self.head_pos = pos;
            }
            if down_ok {
                let rows = (pos + h - new_bottom).max(0);
                self.tail = rows_of(&frame, h - rows, h);
                self.tail_end = pos + h;
            }
        }
        self.top = new_top;
        self.bottom = new_bottom;
        self.prev = frame;
        self.pos = pos;
        self.moved = true;
        self.full = clamped;

        if grew {
            self.frame_count += 1;
            return Outcome::Stitched;
        }
        if clamped { Outcome::Full } else { Outcome::Unchanged }
    }

    /// Rows that lie right below the frame at document row `pos` on screen but were never
    /// in a frame (the capture controls covered them). Added only when that frame reaches
    /// the bottom of the image, where they belong.
    pub fn append_below(&mut self, pos: i32, rows: &Image) -> bool {
        if self.frame_count == 0
            || rows.height() == 0
            || rows.width() != self.prev.width()
            || pos + self.prev.height() as i32 != self.tail_end
        {
            return false;
        }
        self.tail.extend_from_slice(rows.as_raw());
        self.tail_end += rows.height() as i32;
        true
    }

    /// The whole stitched image, at the frames' native resolution.
    pub fn image(&self) -> Option<Image> {
        if self.frame_count == 0 {
            return None;
        }
        let rb = self.row_bytes();
        let body = &self.canvas[(self.top - self.canvas_top) as usize * rb..(self.bottom - self.canvas_top) as usize * rb];
        let mut out = Vec::new();
        out.try_reserve_exact(self.head.len() + body.len() + self.tail.len()).ok()?;
        out.extend_from_slice(&self.head);
        out.extend_from_slice(body);
        out.extend_from_slice(&self.tail);
        // No later frame said what the last one's edge rows were; content is the usual case.
        for &y in &self.pending {
            let r = self.pos + y;
            if r >= self.top && r < self.bottom {
                let at = self.head.len() + (r - self.top) as usize * rb;
                out[at..at + rb].copy_from_slice(&self.prev.as_raw()[y as usize * rb..][..rb]);
            }
        }
        Image::from_raw(self.width(), self.height(), out)
    }

    /// A preview of the body around the newest frame, in the aspect of a `max_w` x `max_h`
    /// box and filtered down to fit it: the whole of a long capture would be a sliver.
    pub fn preview(&self, max_w: u32, max_h: u32) -> Option<Image> {
        if self.frame_count == 0 || self.bottom <= self.top || max_w == 0 || max_h == 0 {
            return None;
        }
        let w = self.width();
        let body = self.bottom - self.top;
        let rows = (w as u64 * max_h as u64 / max_w as u64).clamp(1, body as u64) as i32;
        let middle = self.pos + self.prev.height() as i32 / 2;
        let first = (middle - rows / 2).clamp(self.top, self.bottom - rows);
        let rb = self.row_bytes();
        let at = (first - self.canvas_top) as usize * rb;
        let view = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(w, rows as u32, &self.canvas[at..at + rows as usize * rb])?;
        let scale = (max_w as f64 / w as f64).min(max_h as f64 / rows as f64).min(1.);
        let (tw, th) = (((w as f64 * scale).round() as u32).max(1), ((rows as f64 * scale).round() as u32).max(1));
        Some(shrink(&view, tw, th))
    }
}

/// Down to `tw` x `th`, each pixel the mean of a 2x2 grid of samples spread over its
/// source area: smooth like a filter, ~4 reads per pixel at any region size.
fn shrink<C: std::ops::Deref<Target = [u8]>>(view: &image::ImageBuffer<image::Rgba<u8>, C>, tw: u32, th: u32) -> Image {
    let (w, h) = (view.width() as u64, view.height() as u64);
    let at = |i: u32, n: u32, len: u64| ((2 * i as u64 + 1) * len / (4 * n as u64)).min(len - 1) as u32;
    Image::from_fn(tw, th, |x, y| {
        let (xs, ys) = ([at(2 * x, tw, w), at(2 * x + 1, tw, w)], [at(2 * y, th, h), at(2 * y + 1, th, h)]);
        let mut sum = [0u32; 4];
        for &sy in &ys {
            for &sx in &xs {
                for (s, c) in sum.iter_mut().zip(view.get_pixel(sx, sy).0) {
                    *s += c as u32;
                }
            }
        }
        image::Rgba(sum.map(|s| ((s + 2) / 4) as u8))
    })
}

#[cfg(test)]
mod tests {
    use super::Outcome as R;
    use super::*;
    use image::{Rgba, imageops};

    type Color = [u8; 4];

    fn rgb(r: u8, g: u8, b: u8) -> Color {
        [r, g, b, 255]
    }

    fn copy(img: &Image, x: u32, y: u32, w: u32, h: u32) -> Image {
        imageops::crop_imm(img, x, y, w, h).to_image()
    }

    fn blend(px: &mut Rgba<u8>, c: Color, a: u32) {
        for k in 0..3 {
            px.0[k] = ((c[k] as u32 * a + px.0[k] as u32 * (255 - a) + 127) / 255) as u8;
        }
    }

    /// QPainter::fillRect: source over, clipped to the image.
    fn fill(img: &mut Image, x: i32, y: i32, w: i32, h: i32, c: Color) {
        for yy in y.max(0)..(y + h).min(img.height() as i32) {
            for xx in x.max(0)..(x + w).min(img.width() as i32) {
                blend(img.get_pixel_mut(xx as u32, yy as u32), c, c[3] as u32);
            }
        }
    }

    /// An anti-aliased 1 px line from (x0, y0) to (x1, y1), coverage by distance.
    fn line(img: &mut Image, (x0, y0): (f32, f32), (x1, y1): (f32, f32), c: Color) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        for y in (y0.min(y1) - 1.).floor() as i32..=(y0.max(y1) + 1.).ceil() as i32 {
            for x in (x0.min(x1) - 1.).floor() as i32..=(x0.max(x1) + 1.).ceil() as i32 {
                if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
                    continue;
                }
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let t = (((px - x0) * dx + (py - y0) * dy) / len2).clamp(0., 1.);
                let d = (px - x0 - t * dx).hypot(py - y0 - t * dy);
                let a = ((1. - d).clamp(0., 1.) * 255.).round() as u32;
                if a > 0 {
                    blend(img.get_pixel_mut(x as u32, y as u32), c, a);
                }
            }
        }
    }

    /// Stand-in for drawText that needs no fonts, after the original test: each
    /// character becomes a few anti-aliased strokes chosen from its code, so equal strings
    /// give equal pixels and different ones differ.
    fn glyphs(img: &mut Image, mut x: i32, baseline: i32, text: &str, c: Color) {
        const STROKES: [[f32; 4]; 9] = [
            [0., 0., 5., 0.],
            [0., 4., 5., 4.],
            [0., 8., 5., 8.],
            [0., 0., 0., 4.],
            [0., 4., 0., 8.],
            [5., 0., 5., 4.],
            [5., 4., 5., 8.],
            [0., 0., 5., 8.],
            [5., 0., 0., 8.],
        ];
        for ch in text.chars() {
            if ch != ' ' {
                let mut bits = (ch as u32).wrapping_mul(2654435761) >> 13 & 0x1ff;
                if bits.count_ones() < 2 {
                    bits |= 0x41;
                }
                let (ox, oy) = (x as f32 + 0.5, (baseline - 8) as f32 + 0.5);
                for (i, s) in STROKES.iter().enumerate() {
                    if bits >> i & 1 == 1 {
                        line(img, (s[0] + ox, s[1] + oy), (s[2] + ox, s[3] + oy), c);
                    }
                }
            }
            x += 8;
        }
    }

    /// Text-like content: dense lines, blank gaps and repeated identical lines, so a shift
    /// off by a row or matching a repeated line shows as a pixel difference.
    fn document(w: u32, h: u32) -> Image {
        let mut doc = Image::from_pixel(w, h, Rgba(rgb(250, 250, 250)));
        let ink = rgb(20, 20, 20);
        let mut line = 0;
        let mut y = 16;
        while y < h as i32 - 4 {
            if line % 7 != 3 {
                let text = if line % 5 == 0 {
                    "}".to_string()
                } else {
                    format!("{line}: the quick brown fox {} jumps over lazy dog", line * 37 % 1000)
                };
                glyphs(&mut doc, 12, y, &text, ink);
            }
            y += 18;
            line += 1;
        }
        doc
    }

    /// The same picture with coloured fringes on every edge, as sub-pixel text smoothing
    /// draws it: red and blue sampled a third of a pixel to either side of green.
    fn subpixel(gray: &Image) -> Image {
        let last = gray.width() - 1;
        Image::from_fn(gray.width(), gray.height(), |x, y| {
            let (p, l, r) = (gray.get_pixel(x, y), gray.get_pixel(x.saturating_sub(1), y), gray.get_pixel((x + 1).min(last), y));
            let mix = |a: u8, b: u8| ((2 * a as u32 + b as u32) / 3) as u8;
            Rgba([mix(p[0], l[0]), p[1], mix(p[2], r[2]), 255])
        })
    }

    fn paste(dst: &mut Image, src: &Image, y: i64) {
        imageops::replace(dst, src, 0, y);
    }

    #[test]
    fn first_frame_starts() {
        let doc = document(300, 600);
        let mut s = ScrollStitcher::new();
        assert!(s.is_empty());
        assert_eq!(s.add_frame(copy(&doc, 0, 0, 300, 200)), R::Started);
        assert_eq!(s.frame_count(), 1);
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, 300, 200)));
        let thumb = s.preview(100, 100).unwrap();
        assert!(thumb.width() <= 100 && thumb.height() <= 100);
    }

    #[test]
    fn identical_frame_is_unchanged() {
        let doc = document(300, 600);
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 300, 200));
        assert_eq!(s.add_frame(copy(&doc, 0, 0, 300, 200)), R::Unchanged);
        assert_eq!(s.height(), 200);
    }

    #[test]
    fn scroll_down_is_byte_exact() {
        let doc = document(360, 800);
        let sh = find_shift(&copy(&doc, 0, 0, 360, 250), &copy(&doc, 0, 50, 360, 250));
        assert!(sh.ok);
        assert_eq!(sh.dy, 50);
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 360, 250));
        assert_eq!(s.add_frame(copy(&doc, 0, 50, 360, 250)), R::Stitched);
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, 360, 300)));
    }

    #[test]
    fn irregular_steps_are_byte_exact() {
        let doc = document(420, 3000);
        let vh = 300;
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 420, vh));
        // 1 px steps (smooth scrolling), a wheel notch, and near the overlap limit.
        let mut y = 0;
        for d in [1, 1, 3, 54, 120, 7, 230, 18, 1, 90, 240, 2, 66] {
            y += d;
            assert_eq!(s.add_frame(copy(&doc, 0, y, 420, vh)), R::Stitched, "step {d} to {y}");
        }
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, 420, y + vh)));
    }

    /// A page between a fixed bar on top and a cookie banner at the bottom.
    fn banded(doc: &Image, w: u32, vh: u32, hdr: u32, ftr: u32, y: u32, labels: bool) -> Image {
        let mut f = Image::new(w, vh);
        paste(&mut f, &copy(doc, 0, y, w, vh - hdr - ftr), hdr as i64);
        fill(&mut f, 0, 0, w as i32, hdr as i32, rgb(30, 30, 60));
        if labels {
            glyphs(&mut f, 15, 22, "Fixed Top Navigation Bar", rgb(255, 255, 255));
        }
        fill(&mut f, 0, (vh - ftr) as i32, w as i32, ftr as i32, rgb(60, 30, 30));
        if labels {
            glyphs(&mut f, 15, vh as i32 - 9, "Cookie banner footer", rgb(255, 255, 255));
        }
        f
    }

    #[test]
    fn sticky_header_and_footer_appear_once() {
        let (w, vh, hdr, ftr) = (350, 260, 36, 28);
        let doc = document(w, 1200);
        let frame = |y| banded(&doc, w, vh, hdr, ftr, y, true);
        let mut s = ScrollStitcher::new();
        s.add_frame(frame(0));
        let mut y = 0;
        for d in [40, 75, 12, 120, 60] {
            y += d;
            assert_eq!(s.add_frame(frame(y)), R::Stitched);
        }
        let body = y + vh - hdr - ftr;
        let mut expect = Image::new(w, hdr + body + ftr);
        paste(&mut expect, &copy(&frame(y), 0, 0, w, hdr), 0);
        paste(&mut expect, &copy(&doc, 0, 0, w, body), hdr as i64);
        paste(&mut expect, &copy(&frame(y), 0, vh - ftr, w, ftr), (hdr + body) as i64);
        assert_eq!(s.image(), Some(expect));
    }

    /// A bar that pins itself to the top only once the page has scrolled past it (the
    /// file header of a repository page). It covers page rows from then on and must not be
    /// painted into them.
    #[test]
    fn header_that_pins_itself_mid_capture_stays_out() {
        let (w, vh, hdr) = (350, 260, 36);
        let doc = document(w, 1200);
        let frame = |y: u32, pinned: bool| {
            let mut f = copy(&doc, 0, y, w, vh);
            if pinned {
                fill(&mut f, 0, 0, w as i32, hdr as i32, rgb(30, 30, 60));
                glyphs(&mut f, 15, 22, "Pinned file header", rgb(255, 255, 255));
            }
            f
        };
        let mut s = ScrollStitcher::new();
        s.add_frame(frame(0, false));
        let mut y = 0;
        for (i, d) in [40, 75, 12, 120, 60, 33].into_iter().enumerate() {
            y += d;
            assert_eq!(s.add_frame(frame(y, i >= 2)), R::Stitched, "step {i}");
        }
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, w, y + vh)));
    }

    /// What a web page pins to the view without a full-width band at the frame edge: a
    /// navigation bar floating below the top, narrower than the view, and a small badge in
    /// a corner of the margin. The bar may be translucent, so the rows behind it change
    /// with the page while its text stays put.
    #[test]
    fn floating_overlays_appear_once() {
        for (bar_alpha, down) in [(255, true), (200, true), (255, false)] {
            let (margin, aw, vh, page_h) = (40, 380, 300, 1600);
            let w = margin + aw + margin;
            let mut page = Image::from_pixel(w, page_h, Rgba(rgb(17, 17, 17)));
            imageops::replace(&mut page, &document(aw, page_h), margin as i64, 0);
            let frame = |y| {
                let mut f = copy(&page, 0, y, w, vh);
                fill(&mut f, margin as i32 + 10, 14, aw as i32 - 20, 32, [40, 40, 46, bar_alpha]);
                glyphs(&mut f, margin as i32 + 20, 34, "AmpersandBot  CHANGELOG  SUPPORT", rgb(255, 255, 255));
                fill(&mut f, 8, vh as i32 - 44, 24, 24, rgb(0, 0, 0));
                glyphs(&mut f, 16, vh as i32 - 26, "N", rgb(255, 255, 255));
                f
            };
            let start = if down { 0 } else { page_h - vh };
            let mut s = ScrollStitcher::new();
            s.add_frame(frame(start));
            let mut y = start;
            for d in [40, 75, 12, 3, 120, 60, 1, 90] {
                y = if down { y + d } else { y - d };
                assert_eq!(s.add_frame(frame(y)), R::Stitched, "alpha {bar_alpha}, down {down}, y {y}");
            }
            // The page as the view showed it at the top (bar over it) down to where it
            // showed it at the bottom (badge over it); every row in between is the page.
            let (lo, hi) = (start.min(y), start.max(y));
            let (bar_end, badge_top) = (46, vh - 44);
            let mut expect = copy(&page, 0, lo, w, hi + vh - lo);
            paste(&mut expect, &copy(&frame(lo), 0, 0, w, bar_end), 0);
            paste(&mut expect, &copy(&frame(hi), 0, badge_top, w, vh - badge_top), (hi - lo + badge_top) as i64);
            assert!(s.image() == Some(expect), "alpha {bar_alpha}, down {down}");
        }
    }

    #[test]
    fn static_sidebar_and_scrollbar_do_not_break_alignment() {
        let (w, vh, side, bar) = (400, 280, 90, 12);
        let doc = document(w, 1500);
        let frame = |y: u32| {
            let mut f = copy(&doc, 0, y, w, vh);
            fill(&mut f, 0, 0, side, vh as i32, rgb(40, 44, 52));
            for i in 0..8 {
                glyphs(&mut f, 8, 24 + i * 30, &format!("Nav {i}"), rgb(255, 255, 255));
            }
            fill(&mut f, w as i32 - bar, 0, bar, vh as i32, rgb(220, 220, 220));
            fill(&mut f, w as i32 - bar + 2, 10 + y as i32 / 6, bar - 4, 50, rgb(90, 90, 90));
            f
        };
        let mut s = ScrollStitcher::new();
        s.add_frame(frame(0));
        let mut y = 0;
        for d in [30, 80, 5, 140] {
            y += d;
            assert_eq!(s.add_frame(frame(y)), R::Stitched);
        }
        let got = s.image().unwrap();
        assert_eq!(got.height(), y + vh);
        // The scrolling column is the document, row for row.
        let cols = (side as u32, w - side as u32 - bar as u32);
        assert!(copy(&got, cols.0, 0, cols.1, got.height()) == copy(&doc, cols.0, 0, cols.1, y + vh));
    }

    /// A sticky contents list beside the article: it does not scroll, yet the highlight
    /// of the current section moves between frames. Its columns leave the comparison
    /// because only a few of its rows differ in place, unlike the article's.
    #[test]
    fn changing_sticky_sidebar_does_not_break_alignment() {
        let (side, gap, aw, vh) = (110, 20, 390, 300);
        let w = side + gap + aw;
        let doc = document(aw, 1800);
        let frame = |y: u32| {
            let mut f = Image::from_pixel(w, vh, Rgba(rgb(255, 255, 255)));
            imageops::replace(&mut f, &copy(&doc, 0, y, aw, vh), (side + gap) as i64, 0);
            fill(&mut f, 4, 10 + (y as i32 / 90 % 8) * 30 - 14, side as i32 - 8, 22, rgb(200, 220, 255));
            for i in 0..8 {
                glyphs(&mut f, 8, 10 + i * 30, &format!("Section {i}"), rgb(0, 0, 0));
            }
            f
        };
        let mut s = ScrollStitcher::new();
        s.add_frame(frame(0));
        let mut y = 0;
        for d in [40, 75, 12, 120, 60, 90] {
            y += d;
            assert_eq!(s.add_frame(frame(y)), R::Stitched, "y {y}");
        }
        let got = s.image().unwrap();
        assert_eq!(got.height(), y + vh);
        assert!(copy(&got, side + gap, 0, aw, got.height()) == copy(&doc, 0, 0, aw, y + vh));
    }

    #[test]
    fn scrolling_up_extends_the_top() {
        let doc = document(350, 1400);
        let vh = 250;
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 900, 350, vh));
        let mut y = 900;
        for d in [40, 3, 150, 77] {
            y -= d;
            assert_eq!(s.add_frame(copy(&doc, 0, y, 350, vh)), R::Stitched);
        }
        assert_eq!(s.image(), Some(copy(&doc, 0, y, 350, 900 + vh - y)));
    }

    #[test]
    fn scrolling_back_and_forth_does_not_duplicate() {
        let doc = document(350, 2000);
        let vh = 250;
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 300, 350, vh));
        let (mut lo, mut hi) = (300, 300);
        for y in [400, 520, 450, 330, 200, 260, 420, 600, 700] {
            s.add_frame(copy(&doc, 0, y, 350, vh));
            (lo, hi) = (lo.min(y), hi.max(y));
        }
        assert_eq!(s.image(), Some(copy(&doc, 0, lo, 350, hi + vh - lo)));
    }

    /// A full-height region whose bottom rows sit under the capture controls: the frames
    /// leave them out, and the clean rows go in below the frame at the bottom of the
    /// image, never below one that is not.
    #[test]
    fn covered_rows_join_the_bottom() {
        let doc = document(350, 1400);
        let (vh, cut) = (250, 40);
        let part = |y| copy(&doc, 0, y, 350, vh - cut);
        let rows = |y| copy(&doc, 0, y + vh - cut, 350, cut);

        // Scrolled down: the last frame ends the image.
        let mut down = ScrollStitcher::new();
        down.add_frame(part(0));
        let mut y = 0;
        for d in [60, 90, 45] {
            y += d;
            assert_eq!(down.add_frame(part(y)), R::Stitched);
        }
        assert!(!down.append_below(0, &rows(0))); // the first frame is far up
        assert!(down.append_below(down.frame_pos(), &rows(y)));
        assert_eq!(down.image(), Some(copy(&doc, 0, 0, 350, y + vh)));

        // Scrolled up from the bottom: the first frame ends the image.
        let mut up = ScrollStitcher::new();
        up.add_frame(part(900));
        y = 900;
        for d in [70, 30, 110] {
            y -= d;
            assert_eq!(up.add_frame(part(y)), R::Stitched);
        }
        assert!(!up.append_below(up.frame_pos(), &rows(y)));
        assert!(up.append_below(0, &rows(900)));
        assert_eq!(up.image(), Some(copy(&doc, 0, y, 350, 900 + vh - y)));
    }

    #[test]
    fn too_fast_scroll_is_unmatched() {
        let doc = document(350, 2000);
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 350, 250));
        assert_eq!(s.add_frame(copy(&doc, 0, 40, 350, 250)), R::Stitched);
        // Jumped past the whole viewport: no overlap, nothing may be guessed.
        assert_eq!(s.add_frame(copy(&doc, 0, 600, 350, 250)), R::Unmatched);
        assert_eq!(s.height(), 290);
        // Scrolling back to where the overlap is resumes the capture.
        assert_eq!(s.add_frame(copy(&doc, 0, 150, 350, 250)), R::Stitched);
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, 350, 400)));
    }

    #[test]
    fn local_animation_is_unchanged() {
        let doc = document(350, 800);
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 350, 250));
        s.add_frame(copy(&doc, 0, 30, 350, 250));
        let mut f = copy(&doc, 0, 30, 350, 250);
        fill(&mut f, 20, 100, 120, 30, rgb(255, 0, 0)); // spinner, hover, caret
        assert_eq!(s.add_frame(f), R::Unchanged);
        assert_eq!(s.height(), 280);
    }

    /// A link underlined under the pointer and a highlighted contents entry, far apart:
    /// nothing scrolled, and a paused capture must not count up to "scrolled too far".
    #[test]
    fn scattered_small_changes_are_unchanged() {
        let doc = document(350, 1500);
        let vh = 300;
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 350, vh));
        assert_eq!(s.add_frame(copy(&doc, 0, 50, 350, vh)), R::Stitched);
        for i in 0..12 {
            let mut f = copy(&doc, 0, 50, 350, vh);
            fill(&mut f, 250, 8 + i % 3, 80, 14, rgb(200, 220, 255)); // highlight
            fill(&mut f, 12, 200, 170, 1, rgb(20, 20, 20)); // underline
            assert_eq!(s.add_frame(f), R::Unchanged, "{i}");
        }
        assert_eq!(s.add_frame(copy(&doc, 0, 110, 350, vh)), R::Stitched);
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, 350, 110 + vh)));
    }

    /// A card opened over a hovered link covers part of the view for a few frames: on a
    /// standing page it is no scroll, during one it must not make the true shift fail,
    /// and the rows it covered are repainted once it is gone.
    #[test]
    fn hover_card_over_the_view_does_not_block_the_shift() {
        let doc = document(350, 1500);
        let vh = 300;
        let with_card = |y| {
            let mut f = copy(&doc, 0, y, 350, vh);
            fill(&mut f, 30, 90, 280, 72, rgb(235, 235, 250));
            glyphs(&mut f, 40, 110, "Phelan, William (2012). What Is Sui Generis", rgb(60, 60, 120));
            glyphs(&mut f, 40, 130, "About the European Union? Costly Cooperation", rgb(60, 60, 120));
            f
        };
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 350, vh));
        assert_eq!(s.add_frame(with_card(0)), R::Unchanged);
        assert_eq!(s.add_frame(with_card(40)), R::Stitched);
        assert_eq!(s.add_frame(copy(&doc, 0, 100, 350, vh)), R::Stitched);
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, 350, 100 + vh)));
    }

    /// Columns are sampled every w/640 px, so on a region several monitors wide the
    /// sampled columns of one text block are further apart than any fixed gap.
    #[test]
    fn very_wide_frame_still_scrolls() {
        let doc = document(12000, 900);
        let vh = 250;
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 12000, vh));
        assert_eq!(s.add_frame(copy(&doc, 0, 40, 12000, vh)), R::Stitched);
        assert_eq!(s.add_frame(copy(&doc, 0, 130, 12000, vh)), R::Stitched);
        assert!(s.image() == Some(copy(&doc, 0, 0, 12000, 130 + vh)));
    }

    /// A browser redraws a block of text with sub-pixel smoothing at one moment and gray
    /// smoothing at the next: a page standing still must not look scrolled, and a scroll
    /// between the two kinds must still match.
    #[test]
    fn text_smoothing_change_is_not_a_change() {
        let doc = document(350, 1500);
        let vh = 300;
        let mut s = ScrollStitcher::new();
        s.add_frame(subpixel(&copy(&doc, 0, 0, 350, vh)));
        assert_eq!(s.add_frame(copy(&doc, 0, 0, 350, vh)), R::Unchanged);
        assert_eq!(s.add_frame(copy(&doc, 0, 3, 350, vh)), R::Stitched);
        assert_eq!(s.add_frame(subpixel(&copy(&doc, 0, 3, 350, vh))), R::Unchanged);
        assert_eq!(s.add_frame(subpixel(&copy(&doc, 0, 70, 350, vh))), R::Stitched);
        assert_eq!(s.add_frame(copy(&doc, 0, 150, 350, vh)), R::Stitched);
        assert_eq!(s.height(), 150 + vh);
    }

    #[test]
    fn late_loaded_content_takes_newer_pixels() {
        let mut doc = document(350, 900);
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 350, 250));
        // An image placeholder at document rows 150..175 loads between the frames.
        fill(&mut doc, 30, 150, 200, 25, rgb(0, 120, 200));
        assert_eq!(s.add_frame(copy(&doc, 0, 60, 350, 250)), R::Stitched);
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, 350, 310)));
    }

    #[test]
    fn replaces_base_before_first_scroll() {
        let doc = document(350, 900);
        let mut dimmed = copy(&doc, 0, 0, 350, 250);
        fill(&mut dimmed, 0, 0, 350, 250, [0, 0, 0, 120]); // selection overlay fading out
        let mut s = ScrollStitcher::new();
        s.add_frame(dimmed);
        assert_eq!(s.add_frame(copy(&doc, 0, 0, 350, 250)), R::Started);
        assert_eq!(s.add_frame(copy(&doc, 0, 70, 350, 250)), R::Stitched);
        assert_eq!(s.image(), Some(copy(&doc, 0, 0, 350, 320)));
    }

    #[test]
    fn size_cap_stops_growth() {
        // 8192 px wide: the 256 MiB cap is 8192 rows. Rows are made on demand, the whole
        // page would be another 290 MB.
        let (w, vh) = (8192u32, 300u32);
        let rows = |y0: u32, h: u32| {
            let mut f = Image::from_pixel(w, h, Rgba(rgb(255, 255, 255)));
            for y in y0..y0 + h {
                for x in (0..w).step_by(7) {
                    let px = Rgba(rgb((y * 31) as u8, (y * 7) as u8, (x * 3) as u8));
                    f.put_pixel((x + y * 13) % w, y - y0, px);
                }
            }
            f
        };
        let mut s = ScrollStitcher::new();
        s.add_frame(rows(0, vh));
        let mut last = R::Stitched;
        let mut y = 200;
        while y < 8800 && last != R::Full {
            last = s.add_frame(rows(y, vh));
            y += 200;
        }
        assert_eq!(last, R::Full);
        assert!(s.height() as usize * w as usize * 4 <= ScrollStitcher::MAX_BYTES);
        let got = s.image().unwrap();
        for y in (0..got.height()).step_by(500) {
            let h = 500.min(got.height() - y);
            assert!(copy(&got, 0, y, w, h) == rows(y, h), "rows from {y}");
        }
    }

    #[test]
    fn random_walk_is_byte_exact() {
        // Seeded random scrolling both ways, with a sticky header, a sticky footer, both or
        // neither: whatever range was visited must come out exact, sticky bands once.
        let doc = document(320, 2400);
        for seed in 1..=40u64 {
            let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut next = |bound: i32| {
                // xorshift64*, uniform enough for a walk
                rng ^= rng >> 12;
                rng ^= rng << 25;
                rng ^= rng >> 27;
                (rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as i32 % bound
            };
            let (w, vh) = (320, 240);
            let hdr = if seed % 2 == 1 { 30 } else { 0 };
            let ftr = if seed % 3 == 0 { 22 } else { 0 };
            let body = vh - hdr - ftr;
            let frame = |y| banded(&doc, w, vh, hdr, ftr, y, false);
            let mut s = ScrollStitcher::new();
            let (mut y, mut lo, mut hi) = (1000i32, 1000, 1000);
            s.add_frame(frame(y as u32));
            for i in 0..30 {
                let d = next(body as i32 + 1) - body as i32 / 2;
                let ny = (y + d).clamp(0, 2400 - body as i32);
                if ny == y {
                    continue;
                }
                let r = s.add_frame(frame(ny as u32));
                assert!(r == R::Stitched || r == R::Unchanged, "seed {seed} step {i}: {r:?}");
                y = ny;
                (lo, hi) = (lo.min(y), hi.max(y));
            }
            let (lo, hi) = (lo as u32, hi as u32);
            let mut expect = Image::new(w, hdr + hi + body - lo + ftr);
            paste(&mut expect, &copy(&frame(lo), 0, 0, w, hdr), 0);
            paste(&mut expect, &copy(&doc, 0, lo, w, hi + body - lo), hdr as i64);
            paste(&mut expect, &copy(&frame(hi), 0, vh - ftr, w, ftr), (hdr + hi + body - lo) as i64);
            assert!(s.image() == Some(expect), "seed {seed}");
        }
    }

    #[test]
    fn large_frame_cost() {
        // A 1920x1200 region scrolled by a wheel notch: the per-frame cost bounds the pace.
        let doc = document(1920, 4000);
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 1920, 1200));
        let frames: Vec<Image> = (1..=10).map(|i| copy(&doc, 0, 57 * i, 1920, 1200)).collect();
        let t = std::time::Instant::now();
        for f in frames {
            assert_eq!(s.add_frame(f), R::Stitched);
        }
        eprintln!("1920x1200 frame: {} ms per add_frame", t.elapsed().as_millis() / 10);
        let t = std::time::Instant::now();
        assert!(s.preview(216, 536).is_some());
        eprintln!("1920x1770 preview: {} us", t.elapsed().as_micros());
        assert!(s.image() == Some(copy(&doc, 0, 0, 1920, 570 + 1200)));
    }

    #[test]
    fn preview_of_a_long_capture_is_the_newest_part_at_the_box_aspect() {
        let doc = document(300, 3000);
        let mut s = ScrollStitcher::new();
        s.add_frame(copy(&doc, 0, 0, 300, 200));
        for y in (40..=2400).step_by(40) {
            assert_eq!(s.add_frame(copy(&doc, 0, y, 300, 200)), R::Stitched);
        }
        let t = std::time::Instant::now();
        let thumb = s.preview(216, 536).unwrap();
        eprintln!("300x2600 preview: {} us", t.elapsed().as_micros());
        // A 1 px checkerboard averages to gray instead of aliasing to black or white.
        let board = Image::from_fn(32, 32, |x, y| if (x + y) % 2 == 0 { Rgba([0, 0, 0, 255]) } else { Rgba([255, 255, 255, 255]) });
        assert!(shrink(&board, 16, 16).pixels().all(|p| p.0 == [128, 128, 128, 255]));
        // The whole 2600 rows would be 25 px wide; the box's aspect keeps the full width.
        assert_eq!(thumb.dimensions(), (216, 536));
        // Centered on the frame at 2400 it would pass the end: the last 744 rows of the
        // body, which stops at 2595 (the blank bottom margin is filed as a footer).
        assert_eq!(s.bottom, 2595);
        let around = shrink(&copy(&doc, 0, 2595 - 744, 300, 744), 216, 536);
        assert!(thumb == around);
    }
}
