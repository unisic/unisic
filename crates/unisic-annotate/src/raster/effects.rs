//! The marks that work on the picture itself: blur, pixelate and the magnifier read the
//! untouched image (m_base), never the other marks, and the spotlights share one dim.

use super::{box_of, paint, stroke};
use crate::{Item, Point, Shape};
use resvg::tiny_skia::{
    BlendMode, FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, PathBuilder, Pattern, Pixmap, PixmapMut, PixmapRef,
    Rect, SpreadMode, Stroke, StrokeDash, Transform,
};

pub(super) fn samples_base(shape: &Shape) -> bool {
    matches!(shape, Shape::Blur(..) | Shape::Pixelate(..) | Shape::Magnify { src: Some(_), .. })
}

/// drawSpotlights: one dim under every other mark, each spotlight a hole in it. Dimmed
/// one by one, a second spotlight would darken the first one's hole.
pub(super) fn spotlights(pixmap: &mut PixmapMut, items: &[&Item], at: Transform) {
    let holes = items.iter().filter_map(|i| match i.shape {
        Shape::Spotlight { a, b, round } => {
            let r = box_of(a, b)?;
            if round { PathBuilder::from_oval(r) } else { Some(PathBuilder::from_rect(r)) }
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
    if any {
        mask.invert();
        pixmap.fill_rect(all, &paint([0, 0, 0, 150]), Transform::identity(), Some(&mask));
    }
}

pub(super) fn draw(pixmap: &mut PixmapMut, item: &Item, at: Transform, base: Option<PixmapRef>, origin: Point) {
    match item.shape {
        Shape::Blur(a, b) => {
            let Some((base, [x, y, w, h])) = base.zip(aligned(a, b, origin, pixmap)) else { return };
            // Down to a tenth, up to a fifth, up to full size, smooth each time.
            let small = shrink(base, [x, y, w, h], ((w / 10).max(1), (h / 10).max(1)), true);
            let Some((small, mut mid)) = small.zip(Pixmap::new((w / 5).max(1), (h / 5).max(1))) else { return };
            let (mw, mh) = (mid.width(), mid.height());
            blit(&mut mid.as_mut(), small.as_ref(), [0, 0, mw, mh], FilterQuality::Bilinear);
            blit(pixmap, mid.as_ref(), [x, y, w, h], FilterQuality::Bilinear);
        }
        Shape::Pixelate(a, b) => {
            let Some((base, [x, y, w, h])) = base.zip(aligned(a, b, origin, pixmap)) else { return };
            let cell = (item.width as u32 * 3).max(8);
            if let Some(small) = shrink(base, [x, y, w, h], ((w / cell).max(1), (h / cell).max(1)), false) {
                blit(pixmap, small.as_ref(), [x, y, w, h], FilterQuality::Nearest);
            }
        }
        Shape::Magnify { a, b, src: None } => {
            // Still being dragged: the rect is the source being picked out.
            let dash = StrokeDash::new(vec![4. * item.width, 2. * item.width], 0.);
            let dashed = Stroke { width: item.width, line_cap: LineCap::Round, line_join: LineJoin::Round, dash, ..Default::default() };
            stroke(pixmap, box_of(a, b).map(PathBuilder::from_rect), &paint(item.color), &dashed, at);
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
            let loupe = Paint { shader: Pattern::new(base, SpreadMode::Pad, quality, 1., from_src), ..Default::default() };
            pixmap.fill_rect(dest, &loupe, at, None);
            // A halo under the border separates the loupe from identical content.
            let frame = |width| Stroke { width, line_join: LineJoin::Miter, ..Default::default() };
            let edge = Some(PathBuilder::from_rect(dest));
            stroke(pixmap, edge.clone(), &paint([0, 0, 0, 90]), &frame(item.width + 2.), at);
            stroke(pixmap, edge, &paint(item.color), &frame(item.width), at);
        }
        _ => {}
    }
}

/// The box in whole canvas pixels, clipped to the canvas; None when 4 px or less a side.
fn aligned(a: Point, b: Point, origin: Point, pixmap: &PixmapMut) -> Option<[u32; 4]> {
    let span = |i: usize, size: u32| {
        let lo = (a[i].min(b[i]) - origin[i]).floor().max(0.);
        let hi = (a[i].max(b[i]) - origin[i]).ceil().min(size as f32);
        (hi - lo > 4.).then_some((lo as u32, (hi - lo) as u32))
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
    for (i, p) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (ox, oy) = (i as u32 % to.0, i as u32 / to.0);
        let (x0, x1) = (ox * w / to.0, ((ox + 1) * w / to.0).max(ox * w / to.0 + 1));
        let (y0, y1) = (oy * h / to.1, ((oy + 1) * h / to.1).max(oy * h / to.1 + 1));
        if !average {
            let from = at((x0 + x1) / 2, (y0 + y1) / 2);
            p.copy_from_slice(&data[from..from + 4]);
            continue;
        }
        let mut sum = [0u32; 4];
        for py in y0..y1 {
            let row = &data[at(x0, py)..at(x1 - 1, py) + 4];
            for q in row.chunks_exact(4) {
                (0..4).for_each(|c| sum[c] += q[c] as u32);
            }
        }
        let n = (x1 - x0) * (y1 - y0);
        (0..4).for_each(|c| p[c] = ((sum[c] + n / 2) / n) as u8);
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
