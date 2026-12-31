//! The marks that work on the picture itself: blur, pixelate and the magnifier read the
//! untouched image (m_base), never the other marks, and the spotlights share one dim.

use super::{box_of, fill, paint, rounded_rect, stroke};
use crate::{BLUR, Item, Outside, Point, Shape};
use resvg::tiny_skia::{
    BlendMode, FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, PathBuilder, Pattern, Pixmap, PixmapMut, PixmapRef,
    Rect, SpreadMode, Stroke, StrokeDash, Transform,
};

pub(super) fn samples_base(shape: &Shape) -> bool {
    matches!(shape, Shape::Blur(..) | Shape::Pixelate(..) | Shape::Erase(..) | Shape::Magnify { src: Some(_), .. })
        || matches!(shape, Shape::Spotlight { outside, .. } if outside.blur)
}

/// drawSpotlights: one dim under every other mark, each spotlight a hole in it. Dimmed
/// one by one, a second spotlight would darken the first one's hole. The outside is one
/// area with one look, the first spotlight's (the drawing keeps them all the same).
pub(super) fn spotlights(pixmap: &mut PixmapMut, items: &[&Item], at: Transform, base: Option<PixmapRef>) {
    let Some(look) = items.iter().find_map(|i| match i.shape {
        Shape::Spotlight { outside, .. } => Some(outside),
        _ => None,
    }) else {
        return;
    };
    let holes = items.iter().filter_map(|i| match i.shape {
        Shape::Spotlight { a, b, round, .. } => {
            let r = box_of(a, b)?;
            if round { PathBuilder::from_oval(r) } else { rounded_rect(r, i.radius, None) }
        }
        _ => None,
    });
    let (w, h) = (pixmap.width(), pixmap.height());
    let (Some(mut mask), Some(all)) = (Mask::new(w, h), Rect::from_xywh(0., 0., w as f32, h as f32)) else { return };
    let mut any = false;
    for hole in holes {
        mask.fill_path(&hole, FillRule::Winding, true, at);
        any = true;
    }
    if !any {
        return;
    }
    mask.invert();
    // Down to 1/soft (a twelfth by default) and smoothly back up, as the original's two
    // scaled() calls. One such copy per composite: under 1 MB for 4K at a twelfth, 8 MB at
    // the softest setting allowed below (a half).
    let soft = look.soft.clamp(Outside::SOFT.0, Outside::SOFT.1) as u32;
    let small = base.filter(|_| look.blur).and_then(|base| shrink(base, [0, 0, w, h], ((w / soft).max(1), (h / soft).max(1)), true));
    if let Some(small) = &small {
        let up = Transform::from_scale(w as f32 / small.width() as f32, h as f32 / small.height() as f32);
        let soft = Paint { shader: Pattern::new(small.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1., up), ..Default::default() };
        pixmap.fill_rect(all, &soft, Transform::identity(), Some(&mask));
    }
    // Blurred, the original dims less: 90 for 150.
    let dim = look.dim.min(Outside::DIM.1) as f32 * 2.55 * if small.is_some() { 0.6 } else { 1. };
    pixmap.fill_rect(all, &paint([0, 0, 0, dim.round() as u8]), Transform::identity(), Some(&mask));
}

pub(super) fn draw(pixmap: &mut PixmapMut, item: &Item, at: Transform, base: Option<PixmapRef>, origin: Point) {
    match item.shape {
        Shape::Blur(a, b, block) => {
            let Some((base, [x, y, w, h])) = base.zip(aligned(a, b, origin, pixmap, 5.)) else { return };
            // Down to one pixel a block (a tenth by default), up to twice that, up to full
            // size, smooth each time.
            let block = block.max(BLUR) as u32;
            let small = shrink(base, [x, y, w, h], ((w / block).max(1), (h / block).max(1)), true);
            let Some((small, mut mid)) = small.zip(Pixmap::new((w / (block / 2)).max(1), (h / (block / 2)).max(1))) else { return };
            let (mw, mh) = (mid.width(), mid.height());
            blit(&mut mid.as_mut(), small.as_ref(), [0, 0, mw, mh], FilterQuality::Bilinear);
            blit_rounded(pixmap, mid.as_ref(), [x, y, w, h], box_of(a, b), item.radius, at, FilterQuality::Bilinear);
        }
        Shape::Pixelate(a, b) => {
            let Some((base, [x, y, w, h])) = base.zip(aligned(a, b, origin, pixmap, 5.)) else { return };
            let cell = (item.width as u32 * 3).max(8);
            if let Some(small) = shrink(base, [x, y, w, h], ((w / cell).max(1), (h / cell).max(1)), false) {
                blit_rounded(pixmap, small.as_ref(), [x, y, w, h], box_of(a, b), item.radius, at, FilterQuality::Nearest);
            }
        }
        Shape::Erase(a, b) => {
            let Some((base, rect)) = base.zip(aligned(a, b, origin, pixmap, 2.)) else { return };
            if let Some(patch) = erase_patch(base, rect) {
                blit_rounded(pixmap, patch.as_ref(), rect, box_of(a, b), item.radius, at, FilterQuality::Bilinear);
            }
        }
        Shape::Magnify { a, b, src: None } => {
            // Still being dragged: the rect is the source being picked out.
            let dash = StrokeDash::new(vec![4. * item.width, 2. * item.width], 0.);
            let dashed = Stroke { width: item.width, line_cap: LineCap::Round, line_join: LineJoin::Round, dash, ..Default::default() };
            stroke(pixmap, box_of(a, b).and_then(|r| rounded_rect(r, item.radius, None)), &paint(item.color), &dashed, at);
        }
        Shape::Magnify { a, b, src: Some([l, t, r, btm]) } => {
            let Some((base, dest)) = base.zip(box_of(a, b)) else { return };
            if dest.width() < 2. || dest.height() < 2. {
                return;
            }
            // Nearest while enlarging: smooth sampling blurs the pixels it is meant to blow up.
            let quality = if dest.width() < r - l { FilterQuality::Bilinear } else { FilterQuality::Nearest };
            let from_src = Transform::from_translate(origin[0] - l, origin[1] - t)
                .post_scale(dest.width() / (r - l), dest.height() / (btm - t))
                .post_translate(dest.left(), dest.top());
            let edge = rounded_rect(dest, item.radius, None);
            if item.radius > 0. {
                let loupe = Paint { shader: Pattern::new(base, SpreadMode::Pad, quality, 1., from_src), anti_alias: true, ..Default::default() };
                fill(pixmap, edge.clone(), &loupe, at);
            } else {
                let loupe = Paint { shader: Pattern::new(base, SpreadMode::Pad, quality, 1., from_src), ..Default::default() };
                pixmap.fill_rect(dest, &loupe, at, None);
            }
            // A halo under the border separates the loupe from identical content.
            let join = if item.radius > 0. { LineJoin::Round } else { LineJoin::Miter };
            let frame = |width| Stroke { width, line_join: join, ..Default::default() };
            stroke(pixmap, edge.clone(), &paint([0, 0, 0, 90]), &frame(item.width + 2.), at);
            stroke(pixmap, edge, &paint(item.color), &frame(item.width), at);
        }
        _ => {}
    }
}

/// The box in whole canvas pixels, clipped to the canvas; None under `min` px a side.
fn aligned(a: Point, b: Point, origin: Point, pixmap: &PixmapMut, min: f32) -> Option<[u32; 4]> {
    let span = |i: usize, size: u32| {
        let lo = (a[i].min(b[i]) - origin[i]).floor().max(0.);
        let hi = (a[i].max(b[i]) - origin[i]).ceil().min(size as f32);
        (hi - lo >= min).then_some((lo as u32, (hi - lo) as u32))
    };
    let ((x, w), (y, h)) = (span(0, pixmap.width())?, span(1, pixmap.height())?);
    Some([x, y, w, h])
}

/// The `[x, y, w, h]` part of `src` scaled down to `to`: each pixel the average of the
/// block it covers, or that block's middle pixel.
fn shrink(src: PixmapRef, [x, y, w, h]: [u32; 4], to: (u32, u32), average: bool) -> Option<Pixmap> {
    let mut out = Pixmap::new(to.0, to.1)?;
    let (data, stride) = (src.data(), src.width() as usize * 4);
    let at = |px: u32, py: u32| (y + py) as usize * stride + (x + px) as usize * 4;
    let span = |o: u32, len: u32, dst: u32| {
        let lo = (o as u64 * len as u64 / dst as u64) as u32;
        let hi = (((o as u64 + 1) * len as u64 / dst as u64) as u32).max(lo + 1);
        (lo, hi)
    };
    for (i, p) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (ox, oy) = (i as u32 % to.0, i as u32 / to.0);
        let (x0, x1) = span(ox, w, to.0);
        let (y0, y1) = span(oy, h, to.1);
        if !average {
            let from = at(x0 + (x1 - x0) / 2, y0 + (y1 - y0) / 2);
            p.copy_from_slice(&data[from..from + 4]);
            continue;
        }
        let mut sum = [0u64; 4];
        for py in y0..y1 {
            let row = &data[at(x0, py)..at(x1 - 1, py) + 4];
            for q in row.chunks_exact(4) {
                (0..4).for_each(|c| sum[c] += q[c] as u64);
            }
        }
        let n = (x1 - x0) as u64 * (y1 - y0) as u64;
        (0..4).for_each(|c| p[c] = ((sum[c] + n / 2) / n) as u8);
    }
    Some(out)
}

/// smartErasePatch: the background a box is filled with, guessed from the ring around it.
/// Each ring sample is the median of a window just outside the box (3 px out, 5 along the
/// edge), so what pokes through the edge does not tint it; samples far from the ring's own
/// median are the erased object itself and are bridged from their neighbours; then a Coons
/// patch spans the four sides, so a gradient goes on through the box. At most 192 px a side:
/// the patch is smooth, the caller stretches it.
fn erase_patch(base: PixmapRef, [x, y, w, h]: [u32; 4]) -> Option<Pixmap> {
    let (pw, ph) = (w.clamp(2, 192) as usize, h.clamp(2, 192) as usize);
    let (bw, bh, data) = (base.width() as i32, base.height() as i32, base.data());
    let boundary = |x: i32, y: i32, nx: i32, ny: i32| -> [u8; 3] {
        let mut window = [[0u8; 15]; 3];
        for (n, (d, t)) in (1..=3).flat_map(|d| (-2..=2).map(move |t| (d, t))).enumerate() {
            let sx = (x + nx * d + if nx == 0 { t } else { 0 }).clamp(0, bw - 1);
            let sy = (y + ny * d + if ny == 0 { t } else { 0 }).clamp(0, bh - 1);
            let i = (sy * bw + sx) as usize * 4;
            (0..3).for_each(|k| window[k][n] = data[i + k]);
        }
        window.map(|mut c| {
            c.sort_unstable();
            c[7]
        })
    };
    let (l, t, r, b) = (x as i32, y as i32, (x + w) as i32 - 1, (y + h) as i32 - 1);
    let along = |i: usize, n: usize, len: u32| ((i as f32 + 0.5) * len as f32 / n as f32) as i32;
    let mut strips: [Vec<[u8; 3]>; 4] = [
        (0..pw).map(|i| boundary(l + along(i, pw, w), t, 0, -1)).collect(),
        (0..pw).map(|i| boundary(l + along(i, pw, w), b, 0, 1)).collect(),
        (0..ph).map(|j| boundary(l, t + along(j, ph, h), -1, 0)).collect(),
        (0..ph).map(|j| boundary(r, t + along(j, ph, h), 1, 0)).collect(),
    ];

    let median = |mut v: Vec<i32>| {
        v.sort_unstable();
        v[v.len() / 2]
    };
    let med: [i32; 3] = std::array::from_fn(|k| median(strips.iter().flatten().map(|c| c[k] as i32).collect()));
    let deviation = |c: &[u8; 3]| (0..3).map(|k| (c[k] as i32 - med[k]).abs()).max().unwrap_or(0);
    // 1.4826 MAD is about sigma; 3 of them keep texture and a gradient's spread.
    let limit = (3. * 1.4826 * median(strips.iter().flatten().map(deviation).collect()) as f32).max(24.);
    for strip in &mut strips {
        let ok: Vec<bool> = strip.iter().map(|c| deviation(c) as f32 <= limit).collect();
        if !ok.contains(&true) {
            strip.fill(med.map(|v| v as u8));
            continue;
        }
        let mut i = 0;
        while i < strip.len() {
            if ok[i] {
                i += 1;
                continue;
            }
            let end = (i..strip.len()).find(|&e| ok[e]).unwrap_or(strip.len());
            let (lo, hi) = (i.checked_sub(1), (end < strip.len()).then_some(end));
            for g in i..end {
                let bridged = match (lo, hi) {
                    (Some(lo), Some(hi)) => {
                        let t = (g - lo) as f32 / (hi - lo) as f32;
                        std::array::from_fn(|k| ((1. - t) * strip[lo][k] as f32 + t * strip[hi][k] as f32).round() as u8)
                    }
                    (Some(e), None) | (None, Some(e)) => strip[e],
                    (None, None) => strip[g],
                };
                strip[g] = bridged;
            }
            i = end;
        }
    }

    let [top, bottom, left, right] = &strips;
    let corner = |a: [u8; 3], b: [u8; 3], k: usize| (a[k] as f32 + b[k] as f32) / 2.;
    let mut out = Pixmap::new(pw as u32, ph as u32)?;
    for (i, p) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (px, py) = (i % pw, i / pw);
        let (u, v) = ((px as f32 + 0.5) / pw as f32, (py as f32 + 0.5) / ph as f32);
        for k in 0..3 {
            let sides = (1. - v) * top[px][k] as f32 + v * bottom[px][k] as f32 + (1. - u) * left[py][k] as f32 + u * right[py][k] as f32;
            let corners = (1. - u) * (1. - v) * corner(top[0], left[0], k)
                + u * (1. - v) * corner(top[pw - 1], right[0], k)
                + (1. - u) * v * corner(bottom[0], left[ph - 1], k)
                + u * v * corner(bottom[pw - 1], right[ph - 1], k);
            p[k] = (sides - corners).round().clamp(0., 255.) as u8;
        }
        p[3] = 255;
    }
    Some(out)
}

/// Stretches `src` over `[x, y, w, h]` of `dst`, replacing what is there.
fn blit(dst: &mut PixmapMut, src: PixmapRef, [x, y, w, h]: [u32; 4], quality: FilterQuality) {
    let scale = Transform::from_scale(w as f32 / src.width() as f32, h as f32 / src.height() as f32).post_translate(x as f32, y as f32);
    let paint = Paint {
        shader: Pattern::new(src, SpreadMode::Pad, quality, 1., scale),
        blend_mode: BlendMode::Source,
        anti_alias: false,
        ..Default::default()
    };
    if let Some(rect) = Rect::from_xywh(x as f32, y as f32, w as f32, h as f32) {
        dst.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

/// `blit` clipped to `rect` with rounded corners when `radius > 0`.
fn blit_rounded(dst: &mut PixmapMut, src: PixmapRef, [x, y, w, h]: [u32; 4], rect: Option<Rect>, radius: f32, at: Transform, quality: FilterQuality) {
    if radius <= 0. {
        return blit(dst, src, [x, y, w, h], quality);
    }
    let Some(path) = rect.and_then(|r| rounded_rect(r, radius, None)) else { return };
    let scale = Transform::from_scale(w as f32 / src.width() as f32, h as f32 / src.height() as f32)
        .post_translate(x as f32 - at.tx, y as f32 - at.ty);
    let paint = Paint {
        shader: Pattern::new(src, SpreadMode::Pad, quality, 1., scale),
        blend_mode: BlendMode::SourceOver,
        anti_alias: true,
        ..Default::default()
    };
    dst.fill_path(&path, &paint, FillRule::Winding, at, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrink_handles_tall_images_without_u32_overflow() {
        let h = 93_000u32;
        let mut src = Pixmap::new(1, h).unwrap();
        let data = src.data_mut();
        for y in 0..h as usize {
            let v = if y < h as usize / 2 { 40 } else { 200 };
            data[y * 4..y * 4 + 4].copy_from_slice(&[v, 0, 0, 255]);
        }
        for average in [true, false] {
            let small = shrink(src.as_ref(), [0, 0, 1, h], (1, h / 2), average).unwrap();
            let last = (h as usize / 2 - 1) * 4;
            assert_eq!(&small.data()[0..4], &[40, 0, 0, 255]);
            assert_eq!(&small.data()[last..last + 4], &[200, 0, 0, 255]);
        }
    }
}
