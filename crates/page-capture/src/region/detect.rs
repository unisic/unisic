//! Fast, bounded visual UI-box detector on the frozen BGRA monitor image.
//! Used when the user selects "Visual" or "Automatic" area detection (e.g. Electron/Chromium
//! or macOS windows where native child-control APIs are unavailable or disabled).
//!
//! Runs in O(width + height) raycasts from the pointer position (~20 µs), strictly bounded
//! inside `bounds` (the hovered window rect), and requires a clear four-sided visual boundary
//! so thin text strips or terminal TUI lines are ignored.

use crate::selection::Rect;

const MIN_W: i32 = 28;
const MIN_H: i32 = 24;
const MAX_RATIO: f64 = 0.94;
const BG_TOL: i32 = 14;
const PROBE_HALF: i32 = 24;
const EDGE_STEP_TOL: i32 = 18;

/// Finds a visually bounded UI card/field/panel containing `pt` inside `bounds` on a tightly
/// packed BGRA `bytes` buffer of `size`. Returns `None` if no crisp four-sided box is found.
pub(crate) fn box_at(bytes: &[u8], size: (u32, u32), bounds: Rect, pt: (f64, f64)) -> Option<Rect> {
    let (w, h) = (size.0 as i32, size.1 as i32);
    if w <= 0 || h <= 0 || bytes.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let bx0 = bounds.left.clamp(0, w - 1);
    let by0 = bounds.top.clamp(0, h - 1);
    let bx1 = bounds.right.clamp(bx0 + 1, w);
    let by1 = bounds.bottom.clamp(by0 + 1, h);
    let bw = bx1 - bx0;
    let bh = by1 - by0;
    if bw < MIN_W || bh < MIN_H {
        return None;
    }

    let px = (pt.0.round() as i32).clamp(bx0, bx1 - 1);
    let py = (pt.1.round() as i32).clamp(by0, by1 - 1);

    let bg = median_bg(bytes, w, bx0, by0, bx1, by1, px, py);

    // Raycast from (px, py) to find where the interior background ends.
    let left = scan_horiz(bytes, w, bg, px, py, bx0, -1)?;
    let right = scan_horiz(bytes, w, bg, px, py, bx1 - 1, 1)? + 1;
    let top = scan_vert(bytes, w, bg, px, py, by0, -1)?;
    let bottom = scan_vert(bytes, w, bg, px, py, by1 - 1, 1)? + 1;

    let rw = right - left;
    let rh = bottom - top;
    if rw < MIN_W || rh < MIN_H {
        return None;
    }
    if (rw as f64) >= (bw as f64) * MAX_RATIO && (rh as f64) >= (bh as f64) * MAX_RATIO {
        return None;
    }

    // Verify all four sides form a genuine visual boundary (at least 80% of sampled points
    // along each edge must contrast with the interior background or step across the edge).
    if !verify_perimeter(bytes, w, h, bg, left, top, right, bottom) {
        return None;
    }

    Some(Rect { left, top, right, bottom })
}

#[inline]
fn rgb_at(bytes: &[u8], stride: i32, x: i32, y: i32) -> [i32; 3] {
    let i = ((y * stride + x) * 4) as usize;
    [bytes[i + 2] as i32, bytes[i + 1] as i32, bytes[i] as i32]
}

#[inline]
fn dist(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs()).max((a[2] - b[2]).abs())
}

/// Samples a small cross around `(px, py)` and takes the channel-wise median so hovering
/// directly over a letter or cursor icon still picks the surrounding panel background.
fn median_bg(bytes: &[u8], stride: i32, bx0: i32, by0: i32, bx1: i32, by1: i32, px: i32, py: i32) -> [i32; 3] {
    let mut rs = [0i32; 9];
    let mut gs = [0i32; 9];
    let mut bs = [0i32; 9];
    let mut n = 0usize;
    for dy in [-3, 0, 3] {
        for dx in [-3, 0, 3] {
            let x = (px + dx).clamp(bx0, bx1 - 1);
            let y = (py + dy).clamp(by0, by1 - 1);
            let [r, g, b] = rgb_at(bytes, stride, x, y);
            rs[n] = r;
            gs[n] = g;
            bs[n] = b;
            n += 1;
        }
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    [rs[4], gs[4], bs[4]]
}

/// Scans horizontally from `px` in `dir` (-1 or +1) until a vertical column of height
/// `2 * PROBE_HALF + 1` centered at `py` has fewer than 15% background-matching pixels
/// (ignoring text/icons on the scanline itself).
fn scan_horiz(bytes: &[u8], stride: i32, bg: [i32; 3], px: i32, py: i32, limit: i32, dir: i32) -> Option<i32> {
    let mut x = px;
    let y0 = (py - PROBE_HALF).max(0);
    let y1 = py + PROBE_HALF;
    let max_y = (bytes.len() / 4) as i32 / stride - 1;
    let y1 = y1.min(max_y);
    let mut last_bg = px;
    while (dir < 0 && x >= limit) || (dir > 0 && x <= limit) {
        let mut total = 0i32;
        let mut matches = 0i32;
        let mut y = y0;
        while y <= y1 {
            total += 1;
            if dist(rgb_at(bytes, stride, x, y), bg) <= BG_TOL {
                matches += 1;
            }
            y += 3;
        }
        if matches * 100 < total * 15 {
            return Some(last_bg);
        }
        last_bg = x;
        x += dir;
    }
    None
}

/// Scans vertically from `py` in `dir` (-1 or +1) until a horizontal probe strip around `px`
/// has fewer than 15% background-matching pixels.
fn scan_vert(bytes: &[u8], stride: i32, bg: [i32; 3], px: i32, py: i32, limit: i32, dir: i32) -> Option<i32> {
    let mut y = py;
    let x0 = (px - PROBE_HALF).max(0);
    let x1 = (px + PROBE_HALF).min(stride - 1);
    let mut last_bg = py;
    while (dir < 0 && y >= limit) || (dir > 0 && y <= limit) {
        let mut total = 0i32;
        let mut matches = 0i32;
        let mut x = x0;
        while x <= x1 {
            total += 1;
            if dist(rgb_at(bytes, stride, x, y), bg) <= BG_TOL {
                matches += 1;
            }
            x += 3;
        }
        if matches * 100 < total * 15 {
            return Some(last_bg);
        }
        last_bg = y;
        y += dir;
    }
    None
}

/// Checks that at least 80% of sampled points on each of the 4 sides show a boundary step
/// right outside the detected box.
fn verify_perimeter(bytes: &[u8], w: i32, h: i32, bg: [i32; 3], l: i32, t: i32, r: i32, b: i32) -> bool {
    let check_edge = |xs: i32, ys: i32, dx: i32, dy: i32, len: i32, ox: i32, oy: i32| -> bool {
        if len < 8 {
            return false;
        }
        let step = (len / 24).max(1);
        let mut total = 0i32;
        let mut hits = 0i32;
        let mut i = 2;
        while i < len - 2 {
            let x = (xs + dx * i).clamp(0, w - 1);
            let y = (ys + dy * i).clamp(0, h - 1);
            let nx = (x + ox).clamp(0, w - 1);
            let ny = (y + oy).clamp(0, h - 1);
            total += 1;
            let out_c = rgb_at(bytes, w, nx, ny);
            let in_c = rgb_at(bytes, w, x, y);
            if dist(out_c, bg) > BG_TOL || dist(out_c, in_c) >= EDGE_STEP_TOL {
                hits += 1;
            }
            i += step;
        }
        total > 0 && hits * 100 >= total * 80
    };

    check_edge(l, t, 1, 0, r - l, 0, -2)
        && check_edge(l, b - 1, 1, 0, r - l, 0, 2)
        && check_edge(l, t, 0, 1, b - t, -2, 0)
        && check_edge(r - 1, t, 0, 1, b - t, 2, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for px in buf.chunks_exact_mut(4) {
            px[0] = rgb[2];
            px[1] = rgb[1];
            px[2] = rgb[0];
            px[3] = 255;
        }
        buf
    }

    fn fill_rect(buf: &mut [u8], w: u32, r: Rect, rgb: [u8; 3]) {
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                let i = ((y as u32 * w + x as u32) * 4) as usize;
                buf[i] = rgb[2];
                buf[i + 1] = rgb[1];
                buf[i + 2] = rgb[0];
                buf[i + 3] = 255;
            }
        }
    }

    #[test]
    fn detects_crisp_card_inside_window() {
        let (w, h) = (400, 300);
        let mut buf = canvas(w, h, [24, 24, 30]);
        let card = Rect { left: 60, top: 80, right: 260, bottom: 180 };
        fill_rect(&mut buf, w, card, [48, 48, 60]);
        let whole = Rect { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        assert_eq!(box_at(&buf, (w, h), whole, (120., 120.)), Some(card));
    }

    #[test]
    fn rejects_thin_tui_strip() {
        let (w, h) = (400, 300);
        let mut buf = canvas(w, h, [10, 10, 14]);
        // Simulate a 208x20 dark gap between two text lines (like btop).
        let strip = Rect { left: 50, top: 100, right: 258, bottom: 120 };
        fill_rect(&mut buf, w, strip, [0, 0, 0]);
        let whole = Rect { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        assert_eq!(box_at(&buf, (w, h), whole, (150., 110.)), None);
    }

    #[test]
    fn returns_none_on_flat_window() {
        let (w, h) = (400, 300);
        let buf = canvas(w, h, [30, 30, 35]);
        let whole = Rect { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        assert_eq!(box_at(&buf, (w, h), whole, (200., 150.)), None);
    }
}
