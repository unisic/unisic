//! drawAnnot's paint rules on tiny-skia, in image pixels at DPR 1.

mod effects;

use crate::{Color, Item, Point, Shape, arrow_parts, step_leader, step_radius};
use resvg::tiny_skia::{self as sk, BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};
use resvg::usvg;
use std::sync::{Arc, OnceLock};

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
    let base = base.as_deref().and_then(|b| sk::PixmapRef::from_bytes(b, width, height));
    if let Some(mut pixmap) = PixmapMut::from_bytes(rgba, width, height) {
        let at = Transform::from_translate(-origin[0], -origin[1]);
        effects::spotlights(&mut pixmap, &items, at);
        for item in items {
            draw(&mut pixmap, item, at);
            effects::draw(&mut pixmap, item, at, base, origin);
        }
    }
    demultiply(rgba);
}

fn draw(pixmap: &mut PixmapMut, item: &Item, at: Transform) {
    let w = item.width;
    let round = Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    let paint = paint(item.color);
    match &item.shape {
        Shape::Pen(points) => stroke_points(pixmap, points, &paint, w, at),
        Shape::Highlight(points) => {
            let mut paint = self::paint([item.color[0], item.color[1], item.color[2], 255]);
            paint.blend_mode = BlendMode::Multiply;
            stroke_points(pixmap, points, &paint, w.max(1.), at);
        }
        Shape::Line(a, b) => stroke(pixmap, polyline(&[*a, *b]), &paint, &round, at),
        Shape::Arrow(tail, tip) => {
            let (shaft, head) = arrow_parts(*tail, *tip, w);
            if let Some((a, b)) = shaft {
                let flat = Stroke { line_cap: LineCap::Butt, ..round.clone() };
                stroke(pixmap, polyline(&[a, b]), &paint, &flat, at);
            }
            if let Some(head) = head {
                fill(pixmap, polygon(&head), &paint, at);
            }
        }
        Shape::Rect(a, b) | Shape::Ellipse(a, b) => {
            let path = match (box_of(*a, *b), &item.shape) {
                (Some(r), Shape::Rect(..)) => rounded_rect(r, 2.),
                (Some(r), _) => PathBuilder::from_oval(r),
                // Flat: Qt still draws the line it collapses to.
                (None, _) => polyline(&[*a, *b]),
            };
            stroke(pixmap, path, &paint, &round, at);
        }
        Shape::Step { at: c, n, source } => {
            let r = step_radius();
            if let Some(leader) = source.and_then(|s| step_leader(*c, s, r)) {
                fill(pixmap, polygon(&leader), &paint, at);
            }
            let circle = PathBuilder::from_circle(c[0], c[1], r);
            fill(pixmap, circle.clone(), &paint, at);
            stroke(pixmap, circle, &self::paint([255, 255, 255, 230]), &Stroke { width: 2., ..Default::default() }, at);
            draw_number(pixmap, *c, r, *n, at);
        }
        Shape::Blur(..) | Shape::Pixelate(..) | Shape::Spotlight { .. } | Shape::Magnify { .. } => {}
    }
}

fn paint(c: Color) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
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

fn rounded_rect(r: sk::Rect, radius: f32) -> Option<sk::Path> {
    let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
    let q = radius.min(r.width() / 2.).min(r.height() / 2.);
    // Cubic handle length for a quarter circle.
    let k = q * (1. - 0.552_284_8);
    let mut p = PathBuilder::new();
    p.move_to(l + q, t);
    p.line_to(rt - q, t);
    p.cubic_to(rt - k, t, rt, t + k, rt, t + q);
    p.line_to(rt, b - q);
    p.cubic_to(rt, b - k, rt - k, b, rt - q, b);
    p.line_to(l + q, b);
    p.cubic_to(l + k, b, l, b - k, l, b - q);
    p.line_to(l, t + q);
    p.cubic_to(l, t + k, l + k, t, l + q, t);
    p.close();
    p.finish()
}

/// The marker's number in a bold system sans, white, centred in the circle. Qt sets the
/// pixel size to int(r); the baseline sits about half a digit height below the centre.
fn draw_number(pixmap: &mut PixmapMut, c: Point, r: f32, n: u32, at: Transform) {
    let size = r.floor();
    let d = 2. * r;
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{d}" height="{d}"><text x="{r}" y="{y}" font-family="Noto Sans, DejaVu Sans, Segoe UI, Arial, sans-serif" font-weight="bold" font-size="{size}" text-anchor="middle" fill="white">{n}</text></svg>"#,
        y = r + 0.36 * size,
    );
    let options = usvg::Options { fontdb: fonts(), ..Default::default() };
    if let Ok(tree) = usvg::Tree::from_str(&svg, &options) {
        resvg::render(&tree, at.pre_translate(c[0] - r, c[1] - r), pixmap);
    }
}

/// System fonts load once, on the first step marker.
fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

fn premultiply(rgba: &mut [u8]) {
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
    use crate::{Annotations, DEFAULT_COLOR, HIGHLIGHT_COLOR};

    const W: u32 = 120;

    fn canvas(grey: u8) -> Vec<u8> {
        [grey, grey, grey, 255].repeat((W * W) as usize)
    }

    fn px(img: &[u8], x: u32, y: u32) -> [u8; 4] {
        let i = ((y * W + x) * 4) as usize;
        img[i..i + 4].try_into().unwrap()
    }

    fn item(shape: Shape, width: f32) -> Item {
        Item { shape, color: DEFAULT_COLOR, width }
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
        let mut a = Annotations::default();
        a.add_step([60., 60.], DEFAULT_COLOR);
        let img = drawn(a.items(), [0., 0.]);
        let r = step_radius();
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
        let blur = item(Shape::Blur([20., 20.], [100., 100.]), 4.);
        let img = painted(halves, &[item(Shape::Line([0., 60.], [120., 60.]), 6.), blur.clone()]);
        let mid = px(&img, 60, 50)[0];
        assert!((90..160).contains(&mid), "the edge is smeared: {mid}");
        assert!(px(&img, 22, 50)[0] < 40 && px(&img, 98, 50)[0] > 210);
        assert_eq!(px(&img, 10, 30), [0, 0, 0, 255]);
        assert_eq!(px(&img, 10, 60), DEFAULT_COLOR);
        assert_eq!(px(&img, 30, 60)[1], 0, "the line under the blur is covered by blurred picture");
        let small = painted(halves, &[item(Shape::Blur([58., 20.], [62., 100.]), 4.)]);
        assert_eq!(px(&small, 60, 50)[0], 250, "4 px or less is left alone");
        let moved = { let mut i = painted(halves, &[]); composite(&mut i, W, W, [0., 0.], &[blur]); i };
        assert_eq!(px(&moved, 60, 50)[0], mid);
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
        let spot = |a, b, round| item(Shape::Spotlight { a, b, round }, 4.);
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
    fn magnifier_blows_its_source_up() {
        let dot = |x: u32, y: u32| if (58..62).contains(&x) && (58..62).contains(&y) { 200 } else { 0 };
        let mut loupe = item(Shape::Magnify { a: [50., 50.], b: [70., 70.], src: None }, 2.);
        let dragging = painted(dot, &[loupe.clone()]);
        assert_eq!(px(&dragging, 52, 50), DEFAULT_COLOR);
        assert_eq!(px(&dragging, 57, 57), [0, 0, 0, 255], "only a frame while the source is picked");
        let edge = (50..70).filter(|&x| px(&dragging, x, 50) == DEFAULT_COLOR).count();
        assert!((6..18).contains(&edge), "dashed: {edge} of 20");
        loupe.place([0., 0., 120., 120.]);
        let img = painted(dot, &[loupe]);
        // The 4 px dot is 8 px in the loupe, hard-edged.
        assert_eq!((px(&img, 55, 60)[0], px(&img, 56, 60)[0], px(&img, 63, 60)[0], px(&img, 64, 60)[0]), (0, 200, 200, 0));
        assert_eq!(px(&img, 40, 60), DEFAULT_COLOR);
        assert_eq!(px(&img, 30, 60), [0, 0, 0, 255]);
    }

    #[test]
    fn transparent_pixels_survive_the_round_trip() {
        let mut img = [10, 20, 30, 128].repeat((W * W) as usize);
        composite(&mut img, W, W, [0., 0.], &[item(Shape::Line([0., 0.], [1., 1.]), 1.)]);
        assert_eq!(px(&img, 100, 100), [10, 20, 30, 128]);
    }
}
