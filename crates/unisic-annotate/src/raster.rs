//! drawAnnot's paint rules on tiny-skia, in image pixels at DPR 1.

mod effects;

use crate::{Color, Item, Point, Shape, arrow_head_len, arrow_parts, bent_arrow_parts, callout_tail_height, step_leader, step_radius, text};
use resvg::tiny_skia::{self as sk, BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

/// Draws `items` antialiased onto `rgba` (straight alpha, `width` x `height`), whose
/// top-left pixel is at `origin` in item coordinates.
pub fn composite<'a>(rgba: &mut [u8], width: u32, height: u32, origin: Point, items: impl IntoIterator<Item = &'a Item>) {
    let items: Vec<&Item> = items.into_iter().collect();
    if items.is_empty() {
        return;
    }
    premultiply(rgba);
    // The picture before any mark, for the marks that sample it.
    let base = items.iter().any(|i| effects::samples_base(&i.shape)).then(|| rgba.to_vec());
    paint_all(rgba, width, height, origin, base.as_deref(), items);
}

/// `composite` onto `rgba`, with the marks that sample the picture reading `under` (straight
/// alpha, the same size) instead: a layer of a few marks over a clear picture, whose blur
/// still reads what lies under it.
pub fn composite_over<'a>(rgba: &mut [u8], width: u32, height: u32, origin: Point, under: &[u8], items: impl IntoIterator<Item = &'a Item>) {
    let items: Vec<&Item> = items.into_iter().collect();
    if items.is_empty() {
        return;
    }
    premultiply(rgba);
    let mut base = under.to_vec();
    premultiply(&mut base);
    paint_all(rgba, width, height, origin, Some(&base), items);
}

/// Draws `items` on premultiplied `rgba`, then makes it straight again.
fn paint_all(rgba: &mut [u8], width: u32, height: u32, origin: Point, base: Option<&[u8]>, items: Vec<&Item>) {
    let base = base.and_then(|b| sk::PixmapRef::from_bytes(b, width, height));
    if let Some(mut pixmap) = PixmapMut::from_bytes(rgba, width, height) {
        let at = Transform::from_translate(-origin[0], -origin[1]);
        effects::spotlights(&mut pixmap, &items, at, base);
        // A redaction switched off in the review stays out of what is exported.
        for item in items.into_iter().filter(|i| !i.redact.as_ref().is_some_and(|r| r.off)) {
            if overlaps(item) { draw_layered(&mut pixmap, item, at) } else { draw(&mut pixmap, item, at, BlendMode::SourceOver) }
            effects::draw(&mut pixmap, item, at, base, origin);
        }
    }
    demultiply(rgba);
}

/// A see-through mark whose parts lie on each other: an arrow's head on its shaft, a border
/// on its fill. Painted straight on the picture they would show darker where they meet.
/// A redaction's bar stays solid up to its edge and so is never one.
fn overlaps(item: &Item) -> bool {
    item.color[3] < 255
        && item.redact.is_none()
        && match item.shape {
            Shape::Arrow(..) | Shape::Measure { .. } | Shape::Step { .. } => true,
            Shape::Rect(..) | Shape::Ellipse(..) | Shape::Callout { .. } => item.fill,
            _ => false,
        }
}

/// Draws the mark on a clear layer, each part of its ink replacing what lies under it, and
/// the layer on the picture. Costs four bytes a pixel of the mark's box while it draws; a
/// measure has no such box and takes the whole picture's.
fn draw_layered(pixmap: &mut PixmapMut, item: &Item, at: Transform) {
    let (w, h) = (pixmap.width() as f32, pixmap.height() as f32);
    let [l, t, r, b] = item.ink_bounds().map_or([0., 0., w, h], |[l, t, r, b]| [l + at.tx, t + at.ty, r + at.tx, b + at.ty]);
    let (l, t, r, b) = (l.floor().max(0.), t.floor().max(0.), r.ceil().min(w), b.ceil().min(h));
    let Some(mut layer) = (r > l && b > t).then(|| sk::Pixmap::new((r - l) as u32, (b - t) as u32)).flatten() else { return };
    draw(&mut layer.as_mut(), item, at.post_translate(-l, -t), BlendMode::Source);
    pixmap.draw_pixmap(l as i32, t as i32, layer.as_ref(), &sk::PixmapPaint::default(), Transform::identity(), None);
}

fn draw(pixmap: &mut PixmapMut, item: &Item, at: Transform, ink: BlendMode) {
    let w = item.width;
    let at = match item.angle {
        a if a != 0. && item.can_rotate() => {
            let c = item.center();
            at.pre_concat(Transform::from_rotate_at(a, c[0], c[1]))
        }
        _ => at,
    };
    let round = Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    let paint = Paint { blend_mode: ink, ..paint(item.color) };
    match &item.shape {
        Shape::Pen(points) => stroke_points(pixmap, points, &paint, w, at),
        Shape::Highlight(points) => stroke_points(pixmap, points, &marker(item.color), w.max(1.), at),
        Shape::Line(a, b) => stroke(pixmap, item.curve().map_or_else(|| polyline(&[*a, *b]), curved), &paint, &round, at),
        Shape::Arrow(tail, tip) => {
            let both = item.head.both();
            let (shaft, heads) = if let Some(curve) = item.curve() {
                let (shaft, heads) = bent_arrow_parts(curve, w, both);
                (shaft.and_then(curved), heads)
            } else {
                let (shaft, head) = arrow_parts(*tail, *tip, w);
                let (back_shaft, back) = if both { arrow_parts(*tip, *tail, w) } else { (None, None) };
                // With a head at each end the shaft stops short of both, and needs room for the two.
                let shaft = match (shaft, back_shaft) {
                    (Some((_, end)), Some((_, start))) if crate::dist(*tail, *tip) > arrow_head_len(w) * 1.8 => Some((start, end)),
                    (shaft, _) if !both => shaft,
                    _ => None,
                };
                (shaft.and_then(|(a, b)| polyline(&[a, b])), [head, back])
            };
            stroke(pixmap, shaft, &paint, &Stroke { line_cap: LineCap::Butt, ..round.clone() }, at);
            for h in heads.into_iter().flatten() {
                if item.head.open() {
                    stroke(pixmap, polyline(&[h[1], h[0], h[2]]), &paint, &round, at);
                } else {
                    fill(pixmap, polygon(&h), &paint, at);
                }
            }
        }
        Shape::Rect(a, b) | Shape::Ellipse(a, b) | Shape::Callout { a, b, .. } => {
            let path = match (box_of(*a, *b), &item.shape) {
                (Some(r), Shape::Rect(..)) => rounded_rect(r, item.radius, None),
                (Some(r), Shape::Callout { .. }) => callout_path(r),
                (Some(r), _) => PathBuilder::from_oval(r),
                // Flat: Qt still draws the line it collapses to.
                (None, _) => polyline(&[*a, *b]),
            };
            if item.fill {
                fill(pixmap, path.clone(), &self::paint(item.fill_color), at);
            }
            stroke(pixmap, path, &paint, &round, at);
            text::draw_callout_text(pixmap, at, item);
        }
        Shape::Measure { a, b, boxed } => {
            let font = (w * 4.).floor().max(12.);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let mid = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
            let len = dx.hypot(dy);
            if len < 1. {
                return;
            }
            if *boxed {
                let frame = box_of(*a, *b).map(PathBuilder::from_rect).or_else(|| polyline(&[*a, *b]));
                stroke(pixmap, frame, &paint, &round, at);
                return label(pixmap, at, &format!("{} × {}", dx.abs().round(), dy.abs().round()), mid, font);
            }
            // A tick across each end, and the label beside the line, off its middle.
            let tick = (w * 2.5).max(8.) / 2.;
            let half = [dy / len * tick, -dx / len * tick];
            let across = |p: Point| [[p[0] - half[0], p[1] - half[1]], [p[0] + half[0], p[1] + half[1]]];
            for ends in [[*a, *b], across(*a), across(*b)] {
                stroke(pixmap, polyline(&ends), &paint, &round, at);
            }
            // Counter-clockwise, -180 to 180: rising to the right is positive.
            let angle = (-dy).atan2(dx).to_degrees().round() + 0.;
            label(pixmap, at, &format!("{} px · {angle}°", len.round()), [mid[0] - half[0] * 1.8, mid[1] - half[1] * 1.8], font);
        }
        Shape::Text { at: origin, text } => text::draw_text(pixmap, at, *origin, text, item.size, item.color, &item.style),
        Shape::Step { at: c, n, source } => {
            let r = step_radius(item.size);
            if let Some(leader) = source.and_then(|s| step_leader(*c, s, r)) {
                fill(pixmap, polygon(&leader), &paint, at);
            }
            let circle = PathBuilder::from_circle(c[0], c[1], r);
            fill(pixmap, circle.clone(), &paint, at);
            stroke(pixmap, circle, &self::paint([255, 255, 255, 230]), &Stroke { width: 2., ..Default::default() }, at);
            // Qt sets the pixel size to int(r); the baseline sits about half a digit height
            // below the centre.
            let size = r.floor();
            text::draw(pixmap, at, &[([c[0], c[1] + 0.36 * size], &n.to_string())], size, [255; 4], true, false);
        }
        // Underline: a solid line just below the snapped text line.
        Shape::Band(a, b) if item.fill => {
            let Some(r) = box_of(*a, *b) else { return };
            let t = (r.height() * 0.1).max(2.);
            let line = sk::Rect::from_xywh(r.left(), r.bottom() + t * 0.5, r.width(), t).map(PathBuilder::from_rect);
            fill(pixmap, line, &self::paint([item.color[0], item.color[1], item.color[2], 255]), at);
        }
        Shape::Band(a, b) => fill(pixmap, box_of(*a, *b).and_then(|r| rounded_rect(r, item.radius, None)), &marker(item.color), at),
        Shape::Image { a, b, picture, src } => picture_into(pixmap, at, box_of(*a, *b), picture, *src, item.radius),
        Shape::Sticker { a, b, picture } => {
            // fitCentred: the largest box of the picture's aspect inside the drag, centred.
            let ((pw, ph), Some(r)) = (picture.size(), box_of(*a, *b)) else { return };
            let k = (r.width() / pw as f32).min(r.height() / ph as f32);
            let (w, h) = (pw as f32 * k, ph as f32 * k);
            picture_into(pixmap, at, sk::Rect::from_xywh(r.left() + (r.width() - w) / 2., r.top() + (r.height() - h) / 2., w, h), picture, None, 0.);
        }
        Shape::CutOut(a, b) => {
            // The whole height (or width) of the canvas between the drag's two edges.
            let columns = (b[0] - a[0]).abs() >= (b[1] - a[1]).abs();
            let (i, view_lo, view_hi) = if columns {
                (0, -at.ty, -at.ty + pixmap.height() as f32)
            } else {
                (1, -at.tx, -at.tx + pixmap.width() as f32)
            };
            let (lo, hi) = (a[i].min(b[i]), a[i].max(b[i]));
            // Snap the start to the 14 px dash period so dashes stay aligned across origins.
            const PERIOD: f32 = 14.;
            let (start, end) = (((view_lo - PERIOD) / PERIOD).floor() * PERIOD, view_hi + PERIOD);
            let band = if columns { sk::Rect::from_ltrb(lo, start, hi, end) } else { sk::Rect::from_ltrb(start, lo, end, hi) };
            fill(pixmap, band.map(PathBuilder::from_rect), &self::paint([0, 0, 0, 150]), at);
            let dashed = Stroke { width: 2., dash: sk::StrokeDash::new(vec![8., 6.], 0.), ..Default::default() };
            for edge in [lo, hi] {
                let ends = if columns { [[edge, start], [edge, end]] } else { [[start, edge], [end, edge]] };
                stroke(pixmap, polyline(&ends), &self::paint([255; 4]), &dashed, at);
            }
        }
        Shape::Blur(..) | Shape::Pixelate(..) | Shape::Spotlight { .. } | Shape::Magnify { .. } | Shape::Erase(..) => {}
    }
}

/// drawImage: the `src` part of the picture (all of it when None) scaled into `r`.
fn picture_into(pixmap: &mut PixmapMut, at: Transform, r: Option<sk::Rect>, picture: &crate::Picture, src: Option<[f32; 4]>, radius: f32) {
    let (pw, ph) = picture.size();
    let [sl, st, sr, sb] = src.unwrap_or([0., 0., pw as f32, ph as f32]);
    let (Some(r), Some(pixels)) = (r, sk::PixmapRef::from_bytes(picture.data(), pw, ph)) else { return };
    if sr - sl <= 0. || sb - st <= 0. {
        return;
    }
    let (kx, ky) = (r.width() / (sr - sl), r.height() / (sb - st));
    let fit = Transform::from_row(kx, 0., 0., ky, r.left() - sl * kx, r.top() - st * ky);
    let shader = sk::Pattern::new(pixels, sk::SpreadMode::Pad, sk::FilterQuality::Bilinear, 1., fit);
    let paint = Paint { shader, anti_alias: true, ..Default::default() };
    if radius > 0. {
        fill(pixmap, rounded_rect(r, radius, None), &paint, at);
    } else {
        pixmap.fill_rect(r, &paint, at, None);
    }
}

/// Measure's label: white bold text on a dark rounded plate, centred on `center`.
fn label(pixmap: &mut PixmapMut, at: Transform, text: &str, center: Point, size: f32) {
    let [w, ascent, h] = text::measure(text, size);
    let plate = sk::Rect::from_xywh(center[0] - w / 2. - 5., center[1] - h / 2. - 3., w + 10., h + 6.);
    fill(pixmap, plate.and_then(|r| rounded_rect(r, 4., None)), &paint([23, 21, 59, 220]), at);
    text::draw(pixmap, at, &[([center[0], center[1] - h / 2. + ascent], text)], size, [255; 4], true, false);
}

fn paint(c: Color) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
    paint
}

/// The highlighter's ink, multiplied into the picture like a marker's. A near-white one
/// would change nothing that way (white times any color is that color), so it screens at
/// half strength instead and lightens dark ground.
fn marker(c: Color) -> Paint<'static> {
    let light = c[..3].iter().all(|&v| v > 200);
    let mut paint = paint([c[0], c[1], c[2], if light { 128 } else { 255 }]);
    paint.blend_mode = if light { BlendMode::Screen } else { BlendMode::Multiply };
    paint
}

/// A single point is a tap: a dot as wide as the stroke, since a 1-point path paints nothing.
fn stroke_points(pixmap: &mut PixmapMut, points: &[Point], paint: &Paint, w: f32, at: Transform) {
    match points {
        [] => {}
        [p] => fill(pixmap, PathBuilder::from_circle(p[0], p[1], w.max(1.) / 2.), paint, at),
        _ => {
            let round = Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            stroke(pixmap, polyline(points), paint, &round, at);
        }
    }
}

fn stroke(pixmap: &mut PixmapMut, path: Option<sk::Path>, paint: &Paint, stroke: &Stroke, at: Transform) {
    if let Some(path) = path {
        pixmap.stroke_path(&path, paint, stroke, at, None);
    }
}

fn fill(pixmap: &mut PixmapMut, path: Option<sk::Path>, paint: &Paint, at: Transform) {
    if let Some(path) = path {
        pixmap.fill_path(&path, paint, FillRule::Winding, at, None);
    }
}

fn curved([from, control, to]: [Point; 3]) -> Option<sk::Path> {
    let mut path = PathBuilder::new();
    path.move_to(from[0], from[1]);
    path.quad_to(control[0], control[1], to[0], to[1]);
    path.finish()
}

fn polyline(points: &[Point]) -> Option<sk::Path> {
    let mut path = PathBuilder::new();
    path.move_to(points[0][0], points[0][1]);
    for p in &points[1..] {
        path.line_to(p[0], p[1]);
    }
    path.finish()
}

fn polygon(points: &[Point]) -> Option<sk::Path> {
    let mut path = PathBuilder::new();
    path.move_to(points[0][0], points[0][1]);
    for p in &points[1..] {
        path.line_to(p[0], p[1]);
    }
    path.close();
    path.finish()
}

fn box_of(a: Point, b: Point) -> Option<sk::Rect> {
    let r = sk::Rect::from_ltrb(a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1]))?;
    (r.width() > 0. && r.height() > 0.).then_some(r)
}

/// calloutPath: the bubble and the tail hanging off its bottom left, as one outline.
fn callout_path(r: sk::Rect) -> Option<sk::Path> {
    if r.width() < 2. || r.height() < 2. {
        return None;
    }
    let radius = (r.width().min(r.height()) / 4.).min(12.);
    if r.width() < 12. || r.height() < 12. {
        return rounded_rect(r, radius, None);
    }
    let tail_w = (r.width() * 0.24).clamp(12., 42.);
    let left = r.left() + radius.max(tail_w * 0.35);
    let right = (r.right() - radius).min(left + tail_w);
    let tip = [left - tail_w * 0.42, r.bottom() + callout_tail_height(r.height())];
    // The tail's base sits 1 px inside the bubble; this is where its sides cross the edge.
    let cross = |x: f32| (x + (tip[0] - x) / (tip[1] - r.bottom() + 1.)).max(r.left() + radius);
    rounded_rect(r, radius, Some([[cross(right), r.bottom()], tip, [cross(left), r.bottom()]]))
}

/// Clockwise from the top left; `tail` is a detour on the way back along the bottom edge.
pub(super) fn rounded_rect(r: sk::Rect, radius: f32, tail: Option<[Point; 3]>) -> Option<sk::Path> {
    if radius <= 0. && tail.is_none() {
        return Some(PathBuilder::from_rect(r));
    }
    let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
    let q = radius.max(0.).min(r.width() / 2.).min(r.height() / 2.);
    // Cubic handle length for a quarter circle.
    let k = q * (1. - 0.552_284_8);
    let mut p = PathBuilder::new();
    p.move_to(l + q, t);
    p.line_to(rt - q, t);
    p.cubic_to(rt - k, t, rt, t + k, rt, t + q);
    p.line_to(rt, b - q);
    p.cubic_to(rt, b - k, rt - k, b, rt - q, b);
    for t in tail.into_iter().flatten() {
        p.line_to(t[0], t[1]);
    }
    p.line_to(l + q, b);
    p.cubic_to(l + k, b, l, b - k, l, b - q);
    p.line_to(l, t + q);
    p.cubic_to(l, t + k, l + k, t, l + q, t);
    p.close();
    p.finish()
}

pub(crate) fn premultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] < 255) {
        for c in 0..3 {
            p[c] = ((p[c] as u32 * p[3] as u32 + 127) / 255) as u8;
        }
    }
}

fn demultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] < 255) {
        for c in 0..3 {
            p[c] = if p[3] == 0 { 0 } else { ((p[c] as u32 * 255 + p[3] as u32 / 2) / p[3] as u32).min(255) as u8 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Annotations, BLUR, DEFAULT_COLOR, HIGHLIGHT_COLOR, Head, Outside};

    const W: u32 = 120;

    fn canvas(grey: u8) -> Vec<u8> {
        [grey, grey, grey, 255].repeat((W * W) as usize)
    }

    fn px(img: &[u8], x: u32, y: u32) -> [u8; 4] {
        let i = ((y * W + x) * 4) as usize;
        img[i..i + 4].try_into().unwrap()
    }

    fn item(shape: Shape, width: f32) -> Item {
        Item::new(shape, DEFAULT_COLOR, width)
    }

    fn drawn(items: &[Item], origin: Point) -> Vec<u8> {
        let mut img = canvas(255);
        composite(&mut img, W, W, origin, items);
        img
    }

    #[test]
    fn rectangle_strokes_its_edge_only() {
        let img = drawn(&[item(Shape::Rect([20., 20.], [80., 60.]), 4.)], [0., 0.]);
        assert_eq!(px(&img, 20, 40), DEFAULT_COLOR);
        assert_eq!(px(&img, 50, 20), DEFAULT_COLOR);
        assert_eq!(px(&img, 50, 40), [255; 4]);
        assert_eq!(px(&img, 10, 10), [255; 4]);
        assert_eq!(px(&img, 85, 40), [255; 4]);
    }

    #[test]
    fn origin_shifts_items() {
        let img = drawn(&[item(Shape::Rect([120., 120.], [180., 160.]), 4.)], [100., 100.]);
        assert_eq!(px(&img, 20, 40), DEFAULT_COLOR);
        assert_eq!(px(&img, 50, 40), [255; 4]);
    }

    #[test]
    fn edges_are_antialiased() {
        let img = drawn(&[item(Shape::Line([10., 10.], [110., 50.]), 3.)], [0., 0.]);
        let partial = (0..W * W).map(|i| px(&img, i % W, i / W)).filter(|p| p[1] > 0x47 && p[1] < 255).count();
        assert!(partial > 50, "only {partial} blended edge pixels");
    }

    #[test]
    fn round_caps_reach_past_the_ends() {
        let img = drawn(&[item(Shape::Line([20., 60.], [100., 60.]), 10.)], [0., 0.]);
        assert_eq!(px(&img, 17, 60), DEFAULT_COLOR);
        assert_eq!(px(&img, 16, 55), [255; 4], "a round cap, not a square one");
    }

    #[test]
    fn highlight_multiplies() {
        let mut img = canvas(200);
        let mut marker = item(Shape::Highlight(vec![[10., 60.], [110., 60.]]), 20.);
        marker.color = HIGHLIGHT_COLOR;
        // The same stroke twice over itself in one path does not darken twice.
        marker.shape = Shape::Highlight(vec![[10., 60.], [110., 60.], [10., 60.]]);
        composite(&mut img, W, W, [0., 0.], &[marker]);
        let p = px(&img, 60, 60);
        assert!(p[0] == 200 && p[1].abs_diff(184) <= 1 && p[2].abs_diff(88) <= 1 && p[3] == 255, "{p:?}");
        assert_eq!(px(&img, 60, 30), [200, 200, 200, 255]);
    }

    #[test]
    fn a_white_highlight_lightens_dark_ground() {
        let mut img = canvas(0);
        let mut marker = item(Shape::Highlight(vec![[10., 60.], [110., 60.]]), 20.);
        marker.color = [255, 255, 255, 255];
        let mut band = item(Shape::Band([10., 90.], [110., 110.]), 1.);
        band.color = [255, 255, 255, 255];
        composite(&mut img, W, W, [0., 0.], &[marker, band]);
        for p in [px(&img, 60, 60), px(&img, 60, 100)] {
            assert!(p[0].abs_diff(128) <= 2 && p[0] == p[1] && p[1] == p[2] && p[3] == 255, "{p:?}");
        }
        assert_eq!(px(&img, 60, 30), [0, 0, 0, 255]);
    }

    #[test]
    fn arrow_head_is_filled_at_the_tip() {
        let img = drawn(&[item(Shape::Arrow([10., 60.], [110., 60.]), 4.)], [0., 0.]);
        assert_eq!(px(&img, 105, 60), DEFAULT_COLOR);
        // The head is 18 px long and spreads 26 degrees each side: ~7 px off the axis at its back.
        assert_eq!(px(&img, 94, 54), DEFAULT_COLOR);
        assert_eq!(px(&img, 50, 54), [255; 4]);
        assert_eq!(px(&img, 50, 60), DEFAULT_COLOR);
        // Flat cap: nothing before the tail.
        assert_eq!(px(&img, 8, 60), [255; 4]);
    }

    #[test]
    fn a_see_through_mark_is_one_shade() {
        let mut arrow = item(Shape::Arrow([10., 60.], [110., 60.]), 4.);
        arrow.color[3] = 128;
        // The mark reaches past the picture's right edge once shifted.
        for shift in [0., -30.] {
            let img = drawn(&[arrow.clone()], [shift, 0.]);
            let at = |x: f32| px(&img, (x - shift) as u32, 60);
            assert!(at(50.)[1] > 0x47 && at(50.)[1] < 255);
            // The shaft runs into the head at 95.
            assert_eq!((at(80.), at(86.)), (at(50.), at(50.)), "shift {shift}");
        }
        let img = drawn(&[arrow], [0., 0.]);
        assert_eq!(px(&img, 95, 60), px(&img, 50, 60));
        // The fill does not show under the inner half of the border.
        let mut rect = item(Shape::Rect([20., 20.], [100., 100.]), 10.);
        (rect.fill, rect.fill_color) = (true, [0, 0, 255, 255]);
        rect.color[3] = 128;
        let img = drawn(&[rect], [0., 0.]);
        assert_eq!((px(&img, 17, 60), px(&img, 60, 60)), (px(&img, 23, 60), [0, 0, 255, 255]));
    }

    #[test]
    fn arrow_heads_open_and_at_both_ends() {
        let arrow = |head| {
            let mut a = item(Shape::Arrow([10., 60.], [110., 60.]), 4.);
            a.head = head;
            drawn(&[a], [0., 0.])
        };
        let (filled, open, both) = (arrow(Head::Filled), arrow(Head::Open), arrow(Head::Both));
        // Inside the head, past the shaft's end: only a filled head has ink there.
        assert_eq!((px(&filled, 100, 61), px(&open, 100, 61), px(&both, 100, 61)), (DEFAULT_COLOR, [255; 4], DEFAULT_COLOR));
        assert_eq!((px(&open, 100, 55), px(&open, 100, 65), px(&open, 50, 60)), (DEFAULT_COLOR, DEFAULT_COLOR, DEFAULT_COLOR), "its two strokes and the shaft");
        // The tail: a head there only with both, and then the shaft starts after it.
        assert_eq!((px(&filled, 20, 64), px(&open, 20, 64), px(&both, 20, 64)), ([255; 4], [255; 4], DEFAULT_COLOR));
        assert_eq!((px(&both, 12, 60), px(&both, 60, 60), px(&both, 8, 60)), (DEFAULT_COLOR, DEFAULT_COLOR, [255; 4]));
        // Both open: strokes at each end, no fill inside either head.
        let both_open = arrow(Head::BothOpen);
        assert_eq!((px(&both_open, 100, 61), px(&both_open, 20, 61)), ([255; 4], [255; 4]));
        assert_eq!((px(&both_open, 100, 55), px(&both_open, 20, 55), px(&both_open, 20, 65)), (DEFAULT_COLOR, DEFAULT_COLOR, DEFAULT_COLOR));
        // Too short for two heads and a shaft: the heads alone.
        let mut short = item(Shape::Arrow([40., 60.], [70., 60.]), 4.);
        short.head = Head::Both;
        let short = drawn(&[short], [0., 0.]);
        assert_eq!((px(&short, 43, 60), px(&short, 67, 60), px(&short, 55, 70)), (DEFAULT_COLOR, DEFAULT_COLOR, [255; 4]));
    }

    #[test]
    fn a_bent_line_or_arrow_is_drawn_along_its_curve() {
        let mut line = item(Shape::Line([20., 90.], [100., 90.]), 4.);
        line.bend = [0., -50.];
        let img = drawn(&[line], [0., 0.]);
        assert_eq!((px(&img, 60, 40), px(&img, 60, 90), px(&img, 20, 90), px(&img, 99, 89)), (DEFAULT_COLOR, [255; 4], DEFAULT_COLOR, DEFAULT_COLOR));
        for head in [Head::Filled, Head::Open, Head::Both, Head::BothOpen] {
            let mut a = item(Shape::Arrow([20., 90.], [100., 90.]), 4.);
            (a.head, a.bend) = (head, [0., -50.]);
            let img = drawn(&[a], [0., 0.]);
            // Ink at its top, none on the line between its ends.
            assert_eq!((px(&img, 60, 40), px(&img, 60, 90)), (DEFAULT_COLOR, [255; 4]), "{head:?}");
        }
        // The head follows the curve down into the tip, not the line across.
        let mut a = item(Shape::Arrow([20., 90.], [100., 90.]), 4.);
        a.bend = [0., -50.];
        let img = drawn(&[a.clone()], [0., 0.]);
        assert_eq!((px(&img, 97, 82), px(&img, 86, 90)), (DEFAULT_COLOR, [255; 4]));
        // Whatever the bend, the ink stays in the box the live layer is cut to.
        let arrow: fn(Point, Point) -> Shape = Shape::Arrow;
        for (shape, width, bend, head) in [
            (arrow, 12., [0., -60.], Head::Both),
            (arrow, 20., [70., 30.], Head::Filled),
            (arrow, 3., [-90., 5.], Head::BothOpen),
            (arrow, 12., [0., 4.], Head::Both),
            (Shape::Line, 20., [70., 30.], Head::Filled),
        ] {
            let a = Item { bend, head, ..item(shape([200., 200.], [260., 230.]), width) };
            let [l, t, r, b] = a.ink_bounds().unwrap();
            let mut img = vec![255; 500 * 500 * 4];
            composite(&mut img, 500, 500, [0., 0.], [&a]);
            let ink: Vec<(f32, f32)> = (0..500 * 500).filter(|i| img[i * 4..i * 4 + 4] != [255; 4]).map(|i| ((i % 500) as f32, (i / 500) as f32)).collect();
            assert!(!ink.is_empty() && ink.iter().all(|&(x, y)| x >= l && x < r && y >= t && y < b), "{width} {bend:?}");
        }
    }

    #[test]
    fn pen_tap_is_a_dot() {
        let img = drawn(&[item(Shape::Pen(vec![[60., 60.]]), 8.)], [0., 0.]);
        assert_eq!(px(&img, 60, 60), DEFAULT_COLOR);
        assert_eq!(px(&img, 61, 61), DEFAULT_COLOR);
        assert_eq!(px(&img, 66, 60), [255; 4]);
    }

    #[test]
    fn ellipse_misses_its_corners() {
        let img = drawn(&[item(Shape::Ellipse([20., 20.], [100., 100.]), 4.)], [0., 0.]);
        assert_eq!(px(&img, 20, 60), DEFAULT_COLOR);
        assert_eq!(px(&img, 60, 100), DEFAULT_COLOR);
        assert_eq!(px(&img, 24, 24), [255; 4]);
    }

    #[test]
    fn step_marker_has_a_ring_and_a_number() {
        let mut a = <Annotations>::default();
        a.add_step([60., 60.], DEFAULT_COLOR);
        let img = drawn(a.items(), [0., 0.]);
        let r = step_radius(crate::SIZE);
        assert_eq!(px(&img, 60, (60. - r + 6.) as u32), DEFAULT_COLOR);
        // The outline straddles the edge, whiter than the fill.
        let ring = px(&img, 60, (60. + r) as u32);
        assert!(ring[1] > 0xC0, "ring {ring:?}");
        let digit = (40..80).flat_map(|y| (40..80).map(move |x| (x, y))).filter(|&(x, y)| {
            let p = px(&img, x, y);
            (x as f32 - 60.).hypot(y as f32 - 60.) < r - 3. && p[1] > 200
        });
        assert!(digit.count() > 20, "no white digit inside the marker");
    }

    #[test]
    fn dragged_step_marker_has_a_leader_to_its_source() {
        let step = |source| item(Shape::Step { at: [80., 60.], n: 1, source }, 2.);
        let img = drawn(&[step(Some([10., 60.]))], [0., 0.]);
        assert_eq!(px(&img, 22, 60), DEFAULT_COLOR, "the tip reaches the source");
        assert_eq!(px(&img, 50, 60), DEFAULT_COLOR);
        assert_eq!(px(&img, 14, 64), [255; 4], "and tapers towards it");
        assert_eq!(px(&img, 55, 64), DEFAULT_COLOR);
        assert_eq!(px(&img, 6, 60), [255; 4]);
        assert_eq!(drawn(&[step(None)], [0., 0.]), drawn(&[step(Some([82., 61.]))], [0., 0.]), "no leader under the circle");
    }

    fn painted(f: impl Fn(u32, u32) -> u8, items: &[Item]) -> Vec<u8> {
        let mut img: Vec<u8> = (0..W * W).flat_map(|i| [f(i % W, i / W), 0, 0, 255]).collect();
        composite(&mut img, W, W, [0., 0.], items);
        img
    }

    #[test]
    fn blur_smooths_the_picture_and_not_the_marks() {
        let halves = |x, _| if x < 60 { 0 } else { 250 };
        let blur = item(Shape::Blur([20., 20.], [100., 100.], BLUR), 4.);
        let img = painted(halves, &[item(Shape::Line([0., 60.], [120., 60.]), 6.), blur.clone()]);
        let mid = px(&img, 60, 50)[0];
        assert!((90..160).contains(&mid), "the edge is smeared: {mid}");
        assert!(px(&img, 22, 50)[0] < 40 && px(&img, 98, 50)[0] > 210);
        assert_eq!(px(&img, 10, 30), [0, 0, 0, 255]);
        assert_eq!(px(&img, 10, 60), DEFAULT_COLOR);
        assert_eq!(px(&img, 30, 60)[1], 0, "the line under the blur is covered by blurred picture");
        let small = painted(halves, &[item(Shape::Blur([58., 20.], [62., 100.], BLUR), 4.)]);
        assert_eq!(px(&small, 60, 50)[0], 250, "4 px or less is left alone");
        let moved = { let mut i = painted(halves, &[]); composite(&mut i, W, W, [0., 0.], &[blur]); i };
        assert_eq!(px(&moved, 60, 50)[0], mid);
    }

    #[test]
    fn a_stronger_blur_leaves_less_of_the_picture_and_a_weaker_one_is_the_default() {
        let stripes = |x, _| if x / 8 % 2 == 0 { 0 } else { 250 };
        let at = |strength| painted(stripes, &[item(Shape::Blur([20., 20.], [100., 100.], strength), 4.)]);
        let spread = |img: &[u8]| {
            let row: Vec<u8> = (30..90).map(|x| px(img, x, 60)[0]).collect();
            row.iter().max().unwrap() - row.iter().min().unwrap()
        };
        let (light, strong) = (spread(&at(BLUR)), spread(&at(30.)));
        assert!(strong < light / 2, "{strong} against {light}");
        assert!(at(1.) == at(BLUR) && at(f32::NAN) == at(BLUR), "never under the least");
        assert!(at(1000.) != at(BLUR), "wider than the box is one color");
    }

    #[test]
    fn pixelate_cells_follow_the_width() {
        let ramp = |x, _| (x * 2) as u8;
        let img = painted(ramp, &[item(Shape::Pixelate([0., 0.], [120., 120.]), 4.)]);
        // Width 4 gives 12 px cells, each the colour of its middle pixel.
        assert_eq!(px(&img, 0, 5)[0], px(&img, 11, 90)[0]);
        assert_eq!(px(&img, 12, 5)[0], px(&img, 23, 5)[0]);
        assert_eq!((px(&img, 3, 3)[0], px(&img, 14, 3)[0]), (12, 36));
        let fine = painted(ramp, &[item(Shape::Pixelate([0., 0.], [120., 120.]), 1.)]);
        assert_eq!((px(&fine, 7, 3)[0], px(&fine, 8, 3)[0]), (8, 24), "never under 8 px");
    }

    #[test]
    fn spotlights_share_one_dim() {
        let spot = |a, b, round| item(Shape::Spotlight { a, b, round, outside: Outside::default() }, 4.);
        let img = drawn(&[spot([20., 20.], [70., 70.], false), spot([50., 50.], [100., 100.], true)], [0., 0.]);
        let dim = [105, 105, 105, 255];
        assert_eq!(px(&img, 10, 10), dim);
        assert_eq!(px(&img, 30, 30), [255; 4]);
        assert_eq!(px(&img, 60, 60), [255; 4], "where two overlap the picture is not dimmed again");
        assert_eq!(px(&img, 80, 80), [255; 4]);
        assert_eq!(px(&img, 97, 97), dim, "the corner of a round one");
        // The dim lies under the other marks, whatever the order.
        let under = drawn(&[item(Shape::Line([0., 5.], [120., 5.]), 4.), spot([20., 20.], [70., 70.], false)], [0., 0.]);
        assert_eq!(px(&under, 100, 5), DEFAULT_COLOR);
    }

    #[test]
    fn a_blurring_spotlight_softens_the_whole_outside_and_dims_it_less() {
        // Stripes 1 px wide: blurred they average out to mid gray, dimmed by 90 of 255.
        let stripes = |x: u32, _: u32| if x % 2 == 0 { 255 } else { 0 };
        let spot = |blur| item(Shape::Spotlight { a: [40., 40.], b: [80., 80.], round: false, outside: Outside { blur, ..Outside::default() } }, 4.);
        let img = painted(stripes, &[spot(true)]);
        let (even, odd) = (px(&img, 10, 10)[0], px(&img, 11, 10)[0]);
        assert!(even.abs_diff(odd) < 30 && (70..100).contains(&even), "blurred and dimmed: {even} {odd}");
        assert_eq!((px(&img, 60, 60)[0], px(&img, 61, 60)[0]), (255, 0), "the hole stays sharp");
        // The shared outside takes the first spotlight's look.
        let both = painted(stripes, &[spot(true), item(Shape::Spotlight { a: [0., 0.], b: [10., 10.], round: false, outside: Outside::default() }, 4.)]);
        assert!(px(&both, 20, 20)[0].abs_diff(px(&both, 21, 20)[0]) < 30);
        let plain = painted(stripes, &[spot(false)]);
        assert_eq!((px(&plain, 10, 10)[0], px(&plain, 11, 10)[0]), (105, 0), "only dimmed");
    }

    #[test]
    fn the_outside_is_as_dark_and_as_soft_as_asked() {
        let stripes = |x: u32, _: u32| if x % 2 == 0 { 255 } else { 0 };
        let spot = |outside| item(Shape::Spotlight { a: [40., 40.], b: [80., 80.], round: false, outside }, 4.);
        let clear = painted(stripes, &[spot(Outside { dim: 0, ..Outside::default() })]);
        assert_eq!((px(&clear, 10, 10)[0], px(&clear, 11, 10)[0]), (255, 0), "no darkness, no blur: untouched");
        let dark = painted(stripes, &[spot(Outside { dim: 90, ..Outside::default() })]);
        assert_eq!(px(&dark, 10, 10)[0], 25, "90 % dark");
        // Taken down to a half, two 1 px stripes still average to gray; the edge of a block
        // 40 px wide stays sharper at a half than at a fortieth.
        let block = |x: u32, _: u32| if x < 60 { 255 } else { 0 };
        let soft = |soft| painted(block, &[item(Shape::Spotlight { a: [0., 100.], b: [10., 110.], round: false, outside: Outside { blur: true, dim: 0, soft } }, 4.)]);
        let (light, heavy) = (soft(2), soft(40));
        assert!(px(&light, 50, 50)[0] > px(&heavy, 50, 50)[0], "{} {}", px(&light, 50, 50)[0], px(&heavy, 50, 50)[0]);
    }

    #[test]
    fn magnifier_blows_its_source_up() {
        let dot = |x: u32, y: u32| if (58..62).contains(&x) && (58..62).contains(&y) { 200 } else { 0 };
        let mut loupe = item(Shape::Magnify { a: [50., 50.], b: [70., 70.], src: None }, 2.);
        let dragging = painted(dot, &[loupe.clone()]);
        assert_eq!(px(&dragging, 52, 50), DEFAULT_COLOR);
        assert_eq!(px(&dragging, 57, 57), [0, 0, 0, 255], "only a frame while the source is picked");
        let edge = (50..70).filter(|&x| px(&dragging, x, 50) == DEFAULT_COLOR).count();
        assert!((6..18).contains(&edge), "dashed: {edge} of 20");
        loupe.place([0., 0., 120., 120.], 2.);
        let img = painted(dot, &[loupe]);
        // The 4 px dot is 8 px in the loupe, hard-edged.
        assert_eq!((px(&img, 55, 60)[0], px(&img, 56, 60)[0], px(&img, 63, 60)[0], px(&img, 64, 60)[0]), (0, 200, 200, 0));
        assert_eq!(px(&img, 40, 60), DEFAULT_COLOR);
        assert_eq!(px(&img, 30, 60), [0, 0, 0, 255]);
    }

    fn ink(img: &[u8], [l, t, r, b]: [u32; 4], is: impl Fn([u8; 4]) -> bool) -> usize {
        (t..b).flat_map(|y| (l..r).map(move |x| (x, y))).filter(|&(x, y)| is(px(img, x, y))).count()
    }

    #[test]
    fn text_sits_below_its_origin_with_a_shadow() {
        let text = |s: &str| item(Shape::Text { at: [10., 20.], text: s.into() }, 4.);
        let img = drawn(&[text("Hi <&>\nyo")], [0., 0.]);
        let red = |p: [u8; 4]| p == DEFAULT_COLOR;
        let line = crate::measure("", crate::SIZE)[2];
        assert!(line > 22. && line < 40., "line height {line}");
        // The first baseline is 22 px under the origin, the second a line further.
        assert!(ink(&img, [10, 22, 110, 42], red) > 60);
        assert_eq!(ink(&img, [0, 0, 120, 20], red) + ink(&img, [0, 0, 9, 120], red), 0);
        assert!(ink(&img, [10, 44 + (line - 22.) as u32, 60, 46 + line as u32], red) > 30, "the second line");
        assert!(ink(&img, [0, 0, 120, 120], |p| p[0] < 120 && p[0] == p[1]) > 20, "the contrast shadow");
        let [l, t, r, b] = crate::text_bounds([10., 20.], "Hi <&>\nyo", crate::SIZE, &Default::default());
        assert!(l == 10. && t < 26. && t > 12. && r > 60. && r < 110. && (b - t - 2. * line).abs() < 0.01, "{:?}", [l, t, r, b]);
        assert!(crate::measure("a b", 22.)[0] > crate::measure("ab", 22.)[0] + 3., "spaces have a width");
        assert!(text("  ").is_tiny() && !text("a").is_tiny());
    }

    #[test]
    fn callout_is_a_bubble_with_a_tail_and_centred_words() {
        let bubble = |text: &str| item(Shape::Callout { a: [20., 20.], b: [110., 80.], text: text.into() }, 2.);
        let red = |p: [u8; 4]| p == DEFAULT_COLOR;
        let img = drawn(&[bubble("")], [0., 0.]);
        assert_eq!(px(&img, 65, 20), DEFAULT_COLOR);
        assert_eq!(px(&img, 20, 50), DEFAULT_COLOR);
        assert_eq!(px(&img, 21, 21), [255; 4], "rounded corners");
        // The tail: 15 px below the bubble at its tip, and open into the bubble above it.
        assert!(ink(&img, [15, 82, 50, 96], red) > 20);
        assert_eq!(ink(&img, [15, 97, 120, 120], red), 0);
        assert_eq!(px(&img, 38, 80), [255; 4], "no edge across the tail's base");
        assert_eq!(px(&img, 80, 80), DEFAULT_COLOR);
        assert_eq!(ink(&img, [24, 24, 106, 76], red), 0);
        let words = drawn(&[bubble("Hi")], [0., 0.]);
        let (left, right) = (ink(&words, [24, 24, 65, 76], red), ink(&words, [65, 24, 106, 76], red));
        assert!(left > 20 && right > 20 && left.abs_diff(right) < left, "centred: {left} and {right}");
        // Too many words for the bubble: the font shrinks, nothing leaves it.
        let full = drawn(&[bubble("one two three four five six seven eight nine ten")], [0., 0.]);
        let inked = |p: [u8; 4]| p[1] < 230;
        assert!(ink(&full, [24, 24, 106, 76], inked) > 100);
        assert_eq!(ink(&full, [0, 0, 120, 18], inked) + ink(&full, [112, 0, 120, 120], inked), 0);
        let mut filled = bubble("");
        filled.fill = true;
        assert_eq!(px(&drawn(&[filled], [0., 0.]), 65, 50), [255, 212, 215, 255]);
    }

    #[test]
    fn callout_grows_around_its_words_and_a_click_places_one() {
        let (a, b) = crate::callout_at([100., 200.], 4., 22., [0., 0., 400., 300.]);
        assert_eq!((a, b), ([100., 120.], [274., 184.]), "the tail's tip on the click");
        assert_eq!(crate::callout_at([390., 10.], 4., 22., [0., 0., 400., 300.]).0, [226., 0.]);
        let mut c = item(Shape::Callout { a: [100., 120.], b: [274., 184.], text: "ok".into() }, 4.);
        let before = c.clone();
        crate::fit_callout(&mut c, [0., 0., 400., 300.]);
        assert_eq!(c, before, "what fits is left alone");
        c.shape.text_mut().unwrap().push_str(" this is a rather long remark about the thing the tail points at");
        crate::fit_callout(&mut c, [0., 0., 400., 300.]);
        let Shape::Callout { a, b, .. } = c.shape else { unreachable!() };
        assert!(a[0] == 100. && b[1] == 184. && a[1] < 120. && b[0] >= 274. && b[0] <= 400. && a[1] >= 0., "{a:?} {b:?}");
    }

    #[test]
    fn measure_has_ticks_and_a_label() {
        let plate = |p: [u8; 4]| p[2] > 40 && p[0] < 60;
        let white = |p: [u8; 4]| p[1] > 180;
        let img = painted(|_, _| 128, &[item(Shape::Measure { a: [10., 90.], b: [110., 90.], boxed: false }, 2.)]);
        assert_eq!(px(&img, 13, 90), DEFAULT_COLOR);
        assert_eq!((px(&img, 10, 87), px(&img, 110, 93)), (DEFAULT_COLOR, DEFAULT_COLOR), "the ticks");
        // "100 px, 0 degrees" on its plate, 1.8 half ticks under a line drawn left to right.
        assert!(ink(&img, [20, 88, 100, 108], plate) > 300 && ink(&img, [20, 88, 100, 108], white) > 40);
        assert_eq!(ink(&img, [0, 0, 120, 80], plate), 0);
        let boxed = painted(|_, _| 128, &[item(Shape::Measure { a: [10., 10.], b: [110., 100.], boxed: true }, 2.)]);
        assert_eq!((px(&boxed, 10, 50), px(&boxed, 60, 100)), (DEFAULT_COLOR, DEFAULT_COLOR));
        assert!(ink(&boxed, [30, 45, 90, 65], plate) > 300 && ink(&boxed, [30, 45, 90, 65], white) > 40, "the size in the middle");
    }

    #[test]
    fn eraser_fills_with_the_background_around_it() {
        // A ramp left to right with a dark blot in the middle, and one that pokes out of the box.
        let blot = |x: u32, y: u32| if (50..70).contains(&x) && (50..110).contains(&y) { 10 } else { (60 + x) as u8 };
        let img = painted(blot, &[item(Shape::Erase([40., 40.], [80., 80.]), 4.)]);
        for (x, y) in [(41, 41), (60, 60), (60, 78), (78, 60)] {
            let got = px(&img, x, y)[0];
            assert!(got.abs_diff((60 + x) as u8) <= 3, "({x}, {y}) is {got}: the ramp goes on and the blot leaves no streak");
        }
        assert_eq!(px(&img, 60, 90)[0], 10, "outside the box nothing changes");
        assert_eq!(px(&img, 30, 60)[0], 90);
    }

    #[test]
    fn a_picture_fills_its_box_and_turns_with_it() {
        let picture = std::sync::Arc::new(crate::Picture::new(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap());
        assert!(crate::Picture::new(2, 2, vec![0; 4]).is_none());
        let mut pic = item(Shape::Image { a: [20., 40.], b: [80., 60.], picture, src: None }, 1.);
        let img = drawn(std::slice::from_ref(&pic), [0., 0.]);
        assert_eq!((px(&img, 25, 50), px(&img, 75, 50), px(&img, 50, 30)), ([255, 0, 0, 255], [0, 0, 255, 255], [255; 4]));
        // A quarter turn clockwise about (50, 50): the red left half is now on top.
        pic.angle = 90.;
        let img = drawn(&[pic], [0., 0.]);
        assert_eq!((px(&img, 50, 25), px(&img, 50, 75), px(&img, 25, 50)), ([255, 0, 0, 255], [0, 0, 255, 255], [255; 4]));
        let mut rect = item(Shape::Rect([20., 45.], [80., 55.]), 2.);
        rect.angle = 90.;
        let img = drawn(&[rect], [0., 0.]);
        assert!(px(&img, 50, 20)[0] > 200 && px(&img, 20, 50) == [255; 4]);
    }

    #[test]
    fn transparent_pixels_survive_the_round_trip() {
        let mut img = [10, 20, 30, 128].repeat((W * W) as usize);
        composite(&mut img, W, W, [0., 0.], &[item(Shape::Line([0., 0.], [1., 1.]), 1.)]);
        assert_eq!(px(&img, 100, 100), [10, 20, 30, 128]);
    }

    #[test]
    fn fill_has_its_own_colour_and_a_band_multiplies() {
        let mut rect = item(Shape::Rect([10., 10.], [60., 60.]), 2.);
        (rect.fill, rect.fill_color) = (true, [0, 0, 255, 255]);
        assert_eq!(px(&drawn(&[rect], [0., 0.]), 35, 35), [0, 0, 255, 255]);
        let band = Item::new(Shape::Band([10., 10.], [60., 30.]), [255, 234, 112, 40], 4.);
        let img = drawn(&[band], [0., 0.]);
        // Alpha is forced to 255: white times the yellow.
        assert_eq!((px(&img, 30, 20), px(&img, 30, 40)), ([255, 234, 112, 255], [255; 4]));
    }

    #[test]
    fn a_text_has_a_face_a_plate_and_an_outline() {
        let text = |f: &dyn Fn(&mut Item)| {
            // Arial's H and I are as wide in bold, its b is not.
            let mut t = Item::new(Shape::Text { at: [20., 20.], text: "HbH".into() }, [255, 0, 0, 255], 4.);
            t.size = 40.;
            f(&mut t);
            t
        };
        let bold = text(&|_| {});
        let thin = text(&|t| t.style.bold = false);
        assert!(thin.bounds()[2] < bold.bounds()[2], "{:?} {:?}", thin.bounds(), bold.bounds());
        let red = |img: &[u8], b: [f32; 4]| ink(img, [b[0] as u32, b[1] as u32, b[2] as u32 + 4, b[3] as u32 + 4], |p| p[0] > 200 && p[1] < 60);
        let (b, t) = (drawn(&[bold.clone()], [0., 0.]), drawn(&[thin.clone()], [0., 0.]));
        assert!(red(&b, bold.bounds()) > red(&t, bold.bounds()) && red(&t, bold.bounds()) > 0);
        // A plate behind the lines (6 x 4 around them) and then no shadow.
        let plate = text(&|t| (t.style.background, t.style.background_color) = (true, [0, 0, 255, 255]));
        let [l, top, r, bottom] = plate.bounds();
        let img = drawn(&[plate], [0., 0.]);
        assert_eq!((px(&img, l as u32 - 4, top as u32 + 2), px(&img, r as u32 + 4, bottom as u32 + 2)), ([0, 0, 255, 255], [0, 0, 255, 255]));
        assert_eq!(px(&img, l as u32 - 9, top as u32 + 2), [255; 4]);
        assert_eq!(ink(&img, [0, 0, 200, 100], |p| p[0] < 10 && p[1] < 10 && p[2] < 10), 0, "no shadow on a plate");
        // An outline in its own colour, and no shadow either.
        let lined = text(&|t| (t.style.outlined, t.style.outline_color) = (true, [0, 255, 0, 255]));
        let img = drawn(&[lined], [0., 0.]);
        assert!(ink(&img, [0, 0, 200, 100], |p| p[1] > 200 && p[0] < 60) > 50 && red(&img, bold.bounds()) > 0);
        let under = text(&|t| t.style.underline = true);
        assert!(red(&drawn(&[under], [0., 0.]), bold.bounds()) > red(&b, bold.bounds()));
    }

    #[test]
    fn a_cropped_picture_shows_its_part_and_previews_draw() {
        // Left half red, right half blue.
        let data: Vec<u8> = (0..4 * 2).flat_map(|i| if i % 4 < 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
        let picture = std::sync::Arc::new(crate::Picture::new(4, 2, data).unwrap());
        let part = item(Shape::Image { a: [20., 20.], b: [80., 60.], picture: picture.clone(), src: Some([2., 0., 4., 2.]) }, 1.);
        let img = drawn(&[part], [0., 0.]);
        assert_eq!((px(&img, 50, 40), px(&img, 76, 40), px(&img, 10, 40)), ([0, 0, 255, 255], [0, 0, 255, 255], [255; 4]));
        // A sticker keeps its 2:1 aspect, centred in the dragged box.
        let img = drawn(&[item(Shape::Sticker { a: [0., 0.], b: [100., 100.], picture }, 1.)], [0., 0.]);
        assert_eq!((px(&img, 10, 50), px(&img, 90, 50), px(&img, 50, 20), px(&img, 50, 80)), ([255, 0, 0, 255], [0, 0, 255, 255], [255; 4], [255; 4]));
        // A cut out dims the columns it takes, top to bottom.
        let img = drawn(&[item(Shape::CutOut([30., 40.], [60., 50.]), 1.)], [0., 0.]);
        assert!(px(&img, 45, 2)[0] < 120 && px(&img, 45, 98)[0] < 120 && px(&img, 20, 45) == [255; 4]);
        let img = drawn(&[item(Shape::CutOut([30., 40.], [35., 70.]), 1.)], [0., 0.]);
        assert!(px(&img, 2, 55)[0] < 120 && px(&img, 32, 20) == [255; 4]);
    }

    #[test]
    fn cut_out_dash_phase_stays_aligned_across_origins() {
        let mut full = canvas(100);
        let cut = item(Shape::CutOut([30., 40.], [60., 50.]), 1.);
        composite(&mut full, W, W, [0., 0.], std::slice::from_ref(&cut));
        let white = (0..W).filter(|&y| px(&full, 30, y)[0] > 200).count();
        assert!((50..85).contains(&white), "dashed vertical edge: {white} of {W}");
        let mut sub = [100, 100, 100, 255].repeat((W * 50) as usize);
        composite(&mut sub, W, 50, [0., 37.], &[cut]);
        let slice = &full[(37 * W * 4) as usize..(87 * W * 4) as usize];
        assert_eq!(sub, slice);

        let mut full_row = canvas(100);
        let row = item(Shape::CutOut([30., 40.], [35., 70.]), 1.);
        composite(&mut full_row, W, W, [0., 0.], std::slice::from_ref(&row));
        let mut sub_row = [100, 100, 100, 255].repeat((50 * W) as usize);
        composite(&mut sub_row, 50, W, [23., 0.], &[row]);
        for y in 0..W {
            let a = ((y * W + 23) * 4) as usize;
            let b = (y * 50 * 4) as usize;
            assert_eq!(&sub_row[b..b + 50 * 4], &full_row[a..a + 50 * 4]);
        }
    }

    #[test]
    fn rounded_corners_apply_to_all_rectangular_marks() {
        let mut rect = item(Shape::Rect([20., 20.], [100., 100.]), 4.);
        (rect.fill, rect.fill_color, rect.radius) = (true, [0, 0, 255, 255], 24.);
        let img = drawn(&[rect], [0., 0.]);
        assert_eq!(px(&img, 22, 22), [255; 4], "rounded rect misses its outer corner");
        assert_eq!(px(&img, 60, 20), DEFAULT_COLOR, "edge midpoint is stroked");
        assert_eq!(px(&img, 60, 60), [0, 0, 255, 255], "interior is filled");

        // Spotlight (rectangular) with rounded corners: the corner stays dimmed.
        let mut spot = item(Shape::Spotlight { a: [20., 20.], b: [100., 100.], round: false, outside: Outside::default() }, 4.);
        spot.radius = 24.;
        let img = drawn(&[spot], [0., 0.]);
        assert_eq!(px(&img, 22, 22), [105, 105, 105, 255], "rounded spotlight dims the corner");
        assert_eq!(px(&img, 60, 60), [255; 4], "spotlight center stays bright");

        // Blur & Pixelate with rounded corners: corner pixel keeps original unblurred color.
        let stripes = |x, _| if x % 2 == 0 { 0 } else { 250 };
        let mut blur = item(Shape::Blur([20., 20.], [100., 100.], BLUR), 4.);
        blur.radius = 24.;
        let img = painted(stripes, &[blur]);
        assert_eq!(px(&img, 21, 21)[0], 250, "blur corner is clipped");
        assert!((80..170).contains(&px(&img, 60, 60)[0]), "blur center is averaged");

        let mut pix = item(Shape::Pixelate([20., 20.], [100., 100.]), 4.);
        pix.radius = 24.;
        let img = painted(stripes, &[pix]);
        assert_eq!((px(&img, 20, 20)[0], px(&img, 21, 20)[0]), (0, 250), "pixelate corner is clipped");

        // Band (rect highlighter) with rounded corners.
        let mut band = item(Shape::Band([20., 20.], [100., 100.]), 4.);
        (band.color, band.radius) = (HIGHLIGHT_COLOR, 24.);
        let img = drawn(&[band], [0., 0.]);
        assert_eq!(px(&img, 22, 22), [255; 4], "band corner is clipped");
        assert_eq!(px(&img, 60, 60), HIGHLIGHT_COLOR, "band center is highlighted");

        // Pasted Image with rounded corners.
        let picture = std::sync::Arc::new(crate::Picture::new(1, 1, vec![0, 200, 0, 255]).unwrap());
        let mut pic = item(Shape::Image { a: [20., 20.], b: [100., 100.], picture, src: None }, 1.);
        pic.radius = 24.;
        let img = drawn(&[pic], [0., 0.]);
        assert_eq!(px(&img, 22, 22), [255; 4], "image corner is clipped");
        assert_eq!(px(&img, 60, 60), [0, 200, 0, 255], "image center is drawn");

        // Magnifier with rounded corners.
        let mut loupe = item(Shape::Magnify { a: [40., 40.], b: [80., 80.], src: None }, 2.);
        loupe.place([0., 0., 120., 120.], 2.);
        loupe.radius = 24.;
        let img = painted(|_, _| 50, &[loupe]);
        assert_eq!(px(&img, 21, 21), [50, 0, 0, 255], "magnifier corner is clipped");
        assert_eq!(px(&img, 60, 20), DEFAULT_COLOR, "magnifier border at midpoint");
    }
}
