// The watermark stamp, after unisic/src/editor/ImageEffects.cpp: one prepared stamp
// painted in the pattern's places. The Settings previews render through here; the
// after-capture step and the recorder are to call the same functions once they stamp.
//
// shortcut: a text is measured by usvg, not by Qt's font metrics; a stamp can be a pixel
// or two off the original's.

use crate::color;
use resvg::{
    tiny_skia::{self as sk, FilterQuality, Pixmap, PixmapPaint, Transform},
    usvg,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::SystemTime,
};

// A backstop against a one-letter text at a tiny size, not a limit the presets reach.
const MAX_STAMPS: f32 = 1024.;
// Bottom-left to top-right, the way a document watermark runs.
const DIAGONAL_DEGREES: f32 = -30.;
// Below 8 px a stamp paints nothing on a minimal font set.
const MIN_STAMP_PX: i64 = 8;

pub struct Mark<'a> {
    pub text: &'a str,
    /// Used instead of the text when there is one.
    pub logo: Option<&'a Pixmap>,
    /// The text's "#RRGGBB"; anything else is white.
    pub color: &'a str,
    /// The text's font family; empty is the default one.
    pub font: &'a str,
    pub opacity: i32,
    pub position: &'a str,
    pub pattern: &'a str,
    pub scale: i32,
}

fn is_tiled(pattern: &str) -> bool {
    matches!(pattern, "tile" | "diagonal")
}

// The Size setting multiplies what the pattern picked, so 100 is the pattern's own size.
fn apply_scale(px: i32, scale: i32, hard_max: i32) -> i32 {
    (px as i64 * scale.clamp(10, 400) as i64 / 100).clamp(MIN_STAMP_PX, (hard_max as i64).max(MIN_STAMP_PX)) as i32
}

fn text_pixel_size(pattern: &str, short_side: i32, scale: i32) -> i32 {
    let px = match pattern {
        "band" => (short_side / 8).clamp(24, 400),
        "tile" | "diagonal" => (short_side / 42).clamp(12, 40),
        "corners" => (short_side / 34).clamp(12, 48),
        _ => (short_side / 26).clamp(14, 64),
    };
    apply_scale(px, scale, 2000)
}

fn logo_max_side(pattern: &str, short_side: i32, diagonal: i32, scale: i32) -> i32 {
    let side = match pattern {
        "band" => (diagonal * 3 / 5).clamp(64, 4096),
        "tile" | "diagonal" => (short_side / 9).clamp(24, 192),
        "corners" => (short_side / 6).clamp(32, 320),
        _ => (short_side / 4).clamp(48, 512),
    };
    apply_scale(side, scale, 8192)
}

fn options() -> usvg::Options<'static> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let fontdb = FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone();
    usvg::Options { fontdb, ..Default::default() }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn text_svg(w: i32, h: i32, size: i32, font: &str, body: &str) -> Option<usvg::Tree> {
    let families = unisic_annotate::font_families(font);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" font-family="{families}" font-weight="bold" font-size="{size}">{body}</svg>"#
    );
    usvg::Tree::from_str(&svg, &options()).ok()
}

// What a line at the origin covers (left, top, right, bottom): the font's own line height
// and any ink outside it, as a script font has. Noto Sans is 1.069 of the size over the
// baseline and 0.293 under it.
fn text_bounds(text: &str, size: i32, font: &str) -> [f32; 4] {
    fn text_box(group: &usvg::Group) -> Option<[f32; 4]> {
        group.children().iter().find_map(|node| match node {
            usvg::Node::Text(t) => {
                let (line, ink) = (t.bounding_box(), t.flattened().abs_bounding_box());
                Some([line.left().min(ink.left()), line.top().min(ink.top()), line.right().max(ink.right()), line.bottom().max(ink.bottom())])
            }
            usvg::Node::Group(g) => text_box(g),
            _ => None,
        })
    }
    let body = format!(r#"<text xml:space="preserve" x="0" y="0">{}</text>"#, escape(text));
    text_svg(1, 1, size, font, &body).and_then(|t| text_box(t.root())).unwrap_or_default()
}

fn text_width(text: &str, size: i32, font: &str) -> f32 {
    let [left, _, right, _] = text_bounds(text, size, font);
    right - left.min(0.)
}

// The text cut with an ellipsis so that it is at most `max` wide: an imported setting
// must not lay out a line wider than the capture.
fn elided(text: &str, size: i32, font: &str, max: f32) -> String {
    if text_width(text, size, font) <= max {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |n: usize| chars[..n].iter().collect::<String>().trim_end().to_owned() + "…";
    let (mut fits, mut over) = (0, chars.len());
    while fits + 1 < over {
        let mid = (fits + over) / 2;
        if text_width(&cut(mid), size, font) <= max {
            fits = mid;
        } else {
            over = mid;
        }
    }
    if fits == 0 { String::new() } else { cut(fits) }
}

/// The text with its drop shadow on transparency, at full alpha: the opacity dims the
/// mark as a whole when it is painted.
fn text_stamp(text: &str, color: &str, font: &str, font_px: i32, max_width: i32) -> Option<Pixmap> {
    let label = elided(text.trim(), font_px, font, max_width.max(1) as f32);
    if label.is_empty() {
        return None;
    }
    let shadow = (font_px / 18).max(1);
    let [left, top, right, bottom] = text_bounds(&label, font_px, font);
    let left = left.min(0.);
    // A font's metrics are its author's: a broken one must not ask for a picture without end.
    let most = font_px * 8;
    let w = ((right - left).ceil() as i32).min(max_width.max(1)) + shadow + 2;
    let h = ((bottom - top).ceil() as i32).clamp(1, most) + shadow + 2;
    let (x, base) = (1. - left, 1. - top);
    let label = escape(&label);
    let color = color::parse(color).unwrap_or(0xFFFFFF);
    // 60% black under a light color, white under a dark one: readable over any capture.
    let light = 299 * (color >> 16) + 587 * (color >> 8 & 0xFF) + 114 * (color & 0xFF) >= 96_000;
    let under = if light { "#000" } else { "#fff" };
    let body = format!(
        r##"<text xml:space="preserve" x="{}" y="{}" fill="{under}" fill-opacity="0.6">{label}</text><text xml:space="preserve" x="{x}" y="{base}" fill="#{color:06x}">{label}</text>"##,
        x + shadow as f32,
        base + shadow as f32,
    );
    let tree = text_svg(w, h, font_px, font, &body)?;
    let mut stamp = Pixmap::new(w as u32, h as u32)?;
    resvg::render(&tree, Transform::identity(), &mut stamp.as_mut());
    Some(stamp)
}

// Where a single stamp sits; only "single" and "corners" place one, the rest cover the picture.
fn single_origin(canvas: (i32, i32), stamp: (i32, i32), position: &str, margin: i32) -> (i32, i32) {
    let x = match position {
        "top-center" | "bottom-center" | "center" => margin.max((canvas.0 - stamp.0) / 2),
        "top-right" | "bottom-right" => margin.max(canvas.0 - margin - stamp.0),
        _ => margin,
    };
    let y = match position {
        p if p.starts_with("top-") => margin,
        "center" => margin.max((canvas.1 - stamp.1) / 2),
        _ => canvas.1 - margin - stamp.1,
    };
    (x, y.max(0))
}

// The stamp's places over `area` (left, top, right, bottom): odd rows shifted half a
// step, since a straight grid reads as a table.
fn tile_places(stamp: (i32, i32), area: [f32; 4]) -> Vec<(f32, f32)> {
    let (mut step_x, mut step_y) = (stamp.0 as f32 * 1.8, stamp.1 as f32 * 3.);
    if step_x < 1. || step_y < 1. {
        return Vec::new();
    }
    let (w, h) = (area[2] - area[0] + 1., area[3] - area[1] + 1.);
    // Grow the spacing until the count fits, rather than stopping half way through.
    for _ in 0..8 {
        let count = (w / step_x + 1.) * (h / step_y + 1.);
        if count <= MAX_STAMPS {
            break;
        }
        let grow = (count / MAX_STAMPS).sqrt();
        step_x *= grow;
        step_y *= grow;
    }
    let mut places = Vec::new();
    let (mut y, mut row) = (area[1], 0);
    while y < area[3] {
        let mut x = area[0] - if row % 2 == 1 { step_x / 2. } else { 0. };
        while x < area[2] {
            places.push((x, y));
            x += step_x;
        }
        y += step_y;
        row += 1;
    }
    places
}

fn paint_stamps(out: &mut Pixmap, stamp: &Pixmap, opacity: i32, position: &str, pattern: &str) {
    let (w, h) = (out.width() as i32, out.height() as i32);
    let size = (stamp.width() as i32, stamp.height() as i32);
    let margin = (w.min(h) / 50).max(12);
    let paint = PixmapPaint { opacity: opacity.clamp(0, 100) as f32 / 100., quality: FilterQuality::Bilinear, ..Default::default() };
    let mut put = |x: f32, y: f32, at: Transform| out.draw_pixmap(0, 0, stamp.as_ref(), &paint, at.pre_translate(x, y), None);
    // QRect::center of the picture.
    let center = Transform::from_rotate(DIAGONAL_DEGREES).post_translate(((w - 1) / 2) as f32, ((h - 1) / 2) as f32);
    match pattern {
        "corners" => {
            let (right, bottom) = (margin.max(w - margin - size.0), margin.max(h - margin - size.1));
            for (x, y) in [(margin, margin), (right, margin), (margin, bottom), (right, bottom)] {
                put(x as f32, y as f32, Transform::identity());
            }
        }
        "band" => put(-size.0 as f32 / 2., -size.1 as f32 / 2., center),
        "tile" => {
            for (x, y) in tile_places(size, [margin as f32, margin as f32, (w - 1) as f32, (h - 1) as f32]) {
                put(x, y, Transform::identity());
            }
        }
        "diagonal" => {
            // Rotated about the centre, so the square on the picture's diagonal must be filled.
            let diag = ((w as f32).hypot(h as f32)) as i32 + 2;
            let half = (diag / 2) as f32;
            for (x, y) in tile_places(size, [-half, -half, -half + (diag - 1) as f32, -half + (diag - 1) as f32]) {
                put(x, y, center);
            }
        }
        _ => {
            let (x, y) = single_origin((w, h), size, position, margin);
            put(x as f32, y as f32, Transform::identity());
        }
    }
}

// Qt's scaled(side, side, KeepAspectRatio): the longer side becomes `side`, up or down.
fn scaled_to(logo: &Pixmap, side: i32) -> Option<Pixmap> {
    let k = side as f32 / logo.width().max(logo.height()) as f32;
    let (w, h) = (((logo.width() as f32 * k).round() as u32).max(1), ((logo.height() as f32 * k).round() as u32).max(1));
    let mut out = Pixmap::new(w, h)?;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() };
    out.draw_pixmap(0, 0, logo.as_ref(), &paint, Transform::from_scale(w as f32 / logo.width() as f32, h as f32 / logo.height() as f32), None);
    Some(out)
}

/// Stamps `mark` onto `out`. A logo that is missing falls back to the text: "watermark
/// on" must never quietly mean "watermark off".
pub fn stamp(out: &mut Pixmap, mark: &Mark) {
    if mark.opacity <= 0 {
        return;
    }
    let (w, h) = (out.width() as i32, out.height() as i32);
    let short_side = w.min(h);
    let prepared = match mark.logo {
        Some(logo) => scaled_to(logo, logo_max_side(mark.pattern, short_side, (w as f32).hypot(h as f32) as i32, mark.scale)),
        None => {
            let margin = (short_side / 50).max(12);
            // A tiled stamp is measured against a cell, not the whole picture.
            let max_width = if is_tiled(mark.pattern) { apply_scale((w / 3).max(1), mark.scale, w) } else { (w - 2 * margin).max(1) };
            text_stamp(mark.text, mark.color, mark.font, text_pixel_size(mark.pattern, short_side, mark.scale), max_width)
        }
    };
    if let Some(prepared) = prepared {
        paint_stamps(out, &prepared, mark.opacity, mark.position, mark.pattern);
    }
}

/// AppContext::stampWatermark on a capture, whose alpha is straight: the stamps are painted
/// on a layer of their own and laid over it, so a pixel they miss keeps its exact value.
pub fn stamp_image(image: &mut image::RgbaImage, mark: &Mark) {
    let Some(mut layer) = Pixmap::new(image.width(), image.height()) else { return };
    stamp(&mut layer, mark);
    for (p, s) in image.pixels_mut().zip(layer.data().chunks_exact(4)) {
        if s[3] == 0 {
            continue;
        }
        let keep = p.0[3] as f32 / 255. * (1. - s[3] as f32 / 255.);
        let alpha = s[3] as f32 / 255. + keep;
        for i in 0..3 {
            p.0[i] = ((s[i] as f32 + p.0[i] as f32 * keep) / alpha).round().min(255.) as u8;
        }
        p.0[3] = (alpha * 255.).round() as u8;
    }
}

/// The smoke test's watermark step (watermarkCheck): every pattern stamps a capture's own
/// pixels, as text and as a logo; a tiled pattern covers more than one stamp and the Size
/// setting grows the stamp. `live` ends the PASS line. stamp_image works in place, so the
/// original's "resized the image" lines cannot happen here.
pub fn check(live: &str) -> String {
    let base = image::RgbaImage::from_pixel(240, 140, image::Rgba([0, 0, 0, 255]));
    let Some(mut logo) = Pixmap::new(80, 40) else { return "FAIL (no logo)".into() };
    fill(&mut logo, [5, 5, 70, 30], 0xFFFFFF);
    let stamped = |mark: &Mark| {
        let mut out = base.clone();
        stamp_image(&mut out, mark);
        out
    };
    let marked = |out: &image::RgbaImage| out.pixels().zip(base.pixels()).filter(|(a, b)| a != b).count();
    let text = |pattern, opacity, scale| Mark { text: "Unisic", logo: None, color: "", font: "", opacity, position: "bottom-right", pattern, scale };
    let (mut single, mut tile) = (0, 0);
    for pattern in ["single", "tile", "diagonal", "corners", "band"] {
        let words = stamped(&text(pattern, 75, 100));
        let with_logo = stamped(&Mark { logo: Some(&logo), position: "top-left", ..text(pattern, 75, 100) });
        if words == base || with_logo == base {
            return format!("FAIL ({pattern} painted nothing)");
        }
        match pattern {
            "single" => single = marked(&words),
            "tile" => tile = marked(&words),
            _ => {}
        }
    }
    if tile <= single {
        return "FAIL (tiled covers no more than one stamp)".into();
    }
    let sized = |scale| marked(&stamped(&text("single", 100, scale)));
    let (small, normal, large) = (sized(50), sized(100), sized(200));
    if !(small < normal && normal < large) {
        return format!("FAIL (size {small}/{normal}/{large} is not monotonic)");
    }
    format!("PASS (5 patterns x 3 sizes, text + logo in image pixels{live})")
}

/// The image at `path` (PNG, SVG, JPEG, WebP), at most 1024 px a side and never scaled up.
/// shortcut: no EXIF rotation, which the original applies; add it with the capture pipeline.
pub fn load_logo(path: &Path) -> Option<Pixmap> {
    const MAX_SOURCE: u32 = 16384;
    const MAX_SIDE: f32 = 1024.;
    if path.as_os_str().is_empty() {
        return None;
    }
    let fit = |w: f32, h: f32| (MAX_SIDE / w.max(h)).min(1.);
    let svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz"));
    if svg {
        let tree = usvg::Tree::from_data(&std::fs::read(path).ok()?, &options()).ok()?;
        let (w, h) = (tree.size().width(), tree.size().height());
        if w > MAX_SOURCE as f32 || h > MAX_SOURCE as f32 {
            return None;
        }
        let k = fit(w, h);
        let mut out = Pixmap::new(((w * k).ceil() as u32).max(1), ((h * k).ceil() as u32).max(1))?;
        resvg::render(&tree, Transform::from_scale(k, k), &mut out.as_mut());
        return Some(out);
    }
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || w > MAX_SOURCE || h > MAX_SOURCE {
        return None;
    }
    let decoded = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let k = fit(w as f32, h as f32);
    let decoded = if k < 1. {
        // At least a pixel a side: a 4096x2 strip must not fit to a height of nothing.
        decoded.resize_exact(((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    let mut rgba = decoded.into_rgba8();
    for p in rgba.pixels_mut() {
        let a = p.0[3] as u32;
        for c in &mut p.0[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
    let size = sk::IntSize::from_wh(rgba.width(), rgba.height())?;
    Pixmap::from_vec(rgba.into_raw(), size)
}

/// The last logo loaded, with the file and time it was read at: None where it did not load.
pub type LogoCache = Option<(PathBuf, Option<SystemTime>, Option<Pixmap>)>;

/// `load_logo` through one slot, so a slider drag over the preview decodes nothing.
pub fn cached_logo<'a>(slot: &'a mut LogoCache, path: &Path) -> Option<&'a Pixmap> {
    let changed = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if slot.as_ref().is_none_or(|(was, at, _)| was != path || *at != changed) {
        *slot = Some((path.to_owned(), changed, load_logo(path)));
    }
    slot.as_ref()?.2.as_ref()
}

fn fill(out: &mut Pixmap, r: [i32; 4], color: u32) {
    let mut paint = sk::Paint::default();
    paint.set_color_rgba8((color >> 16) as u8, (color >> 8) as u8, color as u8, 255);
    if let Some(rect) = sk::Rect::from_xywh(r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32) {
        out.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

// Ragged line lengths: equal bars read as a table, and the point is to see the mark
// over text-sized detail.
fn text_bars(out: &mut Pixmap, area: [i32; 4], color: u32, rows: i32) {
    let gap = (area[3] / (rows * 3)).max(2);
    let bar = ((area[3] - gap * (rows - 1)) / rows).max(2);
    for i in 0..rows {
        let w = area[2] * (100 - (i * 17) % 45) / 100;
        fill(out, [area[0], area[1] + i * (bar + gap), w, bar], color);
    }
}

/// A sample capture: a window with a title bar, a sidebar and a page of text, and a dark
/// picture in the lower right, so one stamp is judged over light and dark at once. The
/// colours are picture content, the app's own palette, and do not follow the theme.
pub fn mock_capture(w: u32, h: u32) -> Option<Pixmap> {
    const INK: u32 = 0x17153B;
    const PANEL: u32 = 0x2E236C;
    const RAISED: u32 = 0x433D8B;
    const ACCENT: u32 = 0xC8ACD6;
    const PAPER: u32 = 0xF4F2F8;
    let (w, h) = (w.clamp(80, 1600) as i32, h.clamp(80, 1600) as i32);
    let mut out = Pixmap::new(w as u32, h as u32)?;
    fill(&mut out, [0, 0, w, h], PAPER);
    let bar = (h / 9).max(8);
    fill(&mut out, [0, 0, w, bar], INK);
    let dot = (bar / 3).max(3);
    for i in 0..3 {
        fill(&mut out, [dot + i * dot * 2, (bar - dot) / 2, dot, dot], RAISED);
    }
    let side = (w / 4).max(24);
    fill(&mut out, [0, bar, side, h - bar], PANEL);
    text_bars(&mut out, [side / 6, bar + h / 12, side * 2 / 3, h / 3], ACCENT, 5);
    text_bars(&mut out, [side + w / 20, bar + h / 10, w - side - w / 10, h / 3], 0x8A869E, 6);

    let photo = [side + w / 20, h * 6 / 10, w - side - w / 10, h * 3 / 10];
    let color = |c: u32| sk::Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255);
    let corner = |dx: i32, dy: i32| sk::Point::from_xy((photo[0] + dx) as f32, (photo[1] + dy) as f32);
    let stops = vec![sk::GradientStop::new(0., color(RAISED)), sk::GradientStop::new(1., color(INK))];
    let shader = sk::LinearGradient::new(corner(0, 0), corner(photo[2], photo[3]), stops, sk::SpreadMode::Pad, Transform::identity());
    if let (Some(shader), Some(rect)) = (shader, sk::Rect::from_xywh(photo[0] as f32, photo[1] as f32, photo[2] as f32, photo[3] as f32)) {
        out.fill_rect(rect, &sk::Paint { shader, ..Default::default() }, Transform::identity(), None);
    }
    Some(out)
}

/// WatermarkPreviewProvider: the sample capture at `size` with `mark` on it.
pub fn preview(size: (u32, u32), mark: &Mark) -> Option<Pixmap> {
    let mut picture = mock_capture(size.0, size.1)?;
    stamp(&mut picture, mark);
    Some(picture)
}

/// The smoke test's watermark preview step (watermarkPreviewCheck): the sample exists at
/// the size asked, the preview keeps it, and carries the mark while the watermark is on.
// shortcut: the port hides the preview while the watermark is off instead of showing the
// sample unmarked, and its card always asks a size, so neither of those lines is checked.
pub fn preview_check(on: bool, pattern: &str, mark: &Mark) -> String {
    let want = (440, 260);
    let Some(mock) = mock_capture(want.0, want.1).filter(|m| (m.width(), m.height()) == want) else {
        return "FAIL (mock capture missing)".into();
    };
    let Some(shown) = preview(want, mark).filter(|p| (p.width(), p.height()) == want) else {
        return "FAIL (preview resized the mock)".into();
    };
    if on && shown.data() == mock.data() {
        return "FAIL (watermark on, preview unmarked)".into();
    }
    format!("PASS ({}x{}, watermark {})", want.0, want.1, if on { pattern } else { "off" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white(p: &Pixmap, x: i32, y: i32, w: i32, h: i32) -> usize {
        let px = p.pixels();
        (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))).filter(|&(x, y)| px[(y * p.width() as i32 + x) as usize].red() > 250).count()
    }

    #[test]
    fn the_logo_is_decoded_again_only_for_another_file_or_time() {
        let file = std::env::temp_dir().join(format!("unisic-page-settings-logo-{}.png", std::process::id()));
        image::RgbaImage::new(4, 2).save(&file).unwrap();
        let mut slot = None;
        assert_eq!(cached_logo(&mut slot, &file).map(Pixmap::width), Some(4));
        // The slot's own picture answers while the file is as it was.
        slot.as_mut().unwrap().2 = Pixmap::new(7, 7);
        assert_eq!(cached_logo(&mut slot, &file).map(Pixmap::width), Some(7));
        slot.as_mut().unwrap().1 = None;
        assert_eq!(cached_logo(&mut slot, &file).map(Pixmap::width), Some(4));
        std::fs::remove_file(&file).unwrap();
        assert!(cached_logo(&mut slot, &file).is_none());
    }

    #[test]
    fn sizes_follow_the_pattern_and_the_scale() {
        assert_eq!((text_pixel_size("single", 1080, 100), text_pixel_size("band", 1080, 100), text_pixel_size("tile", 1080, 100)), (41, 135, 25));
        assert_eq!((text_pixel_size("corners", 260, 100), text_pixel_size("single", 260, 400), text_pixel_size("single", 260, 10)), (12, 56, 8));
        assert_eq!((logo_max_side("single", 1080, 2203, 100), logo_max_side("band", 1080, 2203, 100), logo_max_side("tile", 1080, 2203, 50)), (270, 1321, 60));
        assert_eq!(single_origin((400, 200), (100, 20), "top-right", 12), (288, 12));
        assert_eq!(single_origin((400, 200), (100, 20), "center", 12), (150, 90));
        assert_eq!(single_origin((400, 200), (100, 20), "bottom-left", 12), (12, 168));
        // A stamp wider than the picture stays inside the margin.
        assert_eq!(single_origin((80, 80), (100, 20), "bottom-right", 12), (12, 48));
    }

    #[test]
    fn tiles_are_staggered_and_capped() {
        let places = tile_places((50, 10), [0., 0., 199., 59.]);
        assert_eq!(places, [(0., 0.), (90., 0.), (180., 0.), (-45., 30.), (45., 30.), (135., 30.)]);
        assert!(tile_places((1, 1), [0., 0., 3999., 2999.]).len() <= 1100);
        assert!(tile_places((0, 0), [0., 0., 10., 10.]).is_empty());
    }

    #[test]
    fn a_logo_is_stamped_where_the_pattern_says() {
        let mut logo = Pixmap::new(10, 5).unwrap();
        logo.fill(sk::Color::WHITE);
        let dark = || {
            let mut p = Pixmap::new(400, 200).unwrap();
            p.fill(sk::Color::BLACK);
            p
        };
        let mark = |pattern: &'static str, position: &'static str| Mark { text: "x", logo: Some(&logo), color: "", font: "", opacity: 100, position, pattern, scale: 100 };
        // 200 / 4 = 50 px on the long side: 50 x 25, 12 px from the edges.
        let mut one = dark();
        stamp(&mut one, &mark("single", "top-right"));
        assert_eq!((white(&one, 0, 0, 400, 200), white(&one, 338, 12, 50, 25)), (1250, 1250));
        let mut four = dark();
        stamp(&mut four, &mark("corners", "center"));
        assert!(white(&four, 0, 0, 200, 100) > 0 && white(&four, 200, 100, 200, 100) > 0 && white(&four, 150, 80, 100, 40) == 0);
        let mut tiled = dark();
        stamp(&mut tiled, &mark("tile", ""));
        assert!(white(&tiled, 0, 0, 400, 200) > white(&four, 0, 0, 400, 200));
        let mut off = dark();
        stamp(&mut off, &Mark { opacity: 0, ..mark("single", "center") });
        assert_eq!(white(&off, 0, 0, 400, 200), 0);
    }

    #[test]
    fn a_capture_is_stamped_and_what_the_stamp_misses_is_left_exact() {
        let mut logo = Pixmap::new(10, 5).unwrap();
        logo.fill(sk::Color::WHITE);
        let mark = Mark { text: "x", logo: Some(&logo), color: "", font: "", opacity: 100, position: "top-right", pattern: "single", scale: 100 };
        // Opaque grey on the left half, a see-through red on the right.
        let picture = image::RgbaImage::from_fn(400, 200, |x, _| image::Rgba(if x < 200 { [90, 90, 90, 255] } else { [200, 0, 0, 77] }));
        let mut stamped = picture.clone();
        stamp_image(&mut stamped, &mark);
        // 50 x 25 at (338, 12), as on a Pixmap: white and opaque, whatever was under it.
        assert_eq!(stamped.get_pixel(360, 20).0, [255, 255, 255, 255]);
        for (x, y) in [(10, 10), (300, 100), (337, 20), (390, 40)] {
            assert_eq!(stamped.get_pixel(x, y), picture.get_pixel(x, y), "({x}, {y})");
        }
        let mut half = picture.clone();
        stamp_image(&mut half, &Mark { opacity: 50, ..mark });
        let [r, g, b, a] = half.get_pixel(360, 20).0;
        assert!(r > 200 && g > 150 && g == b && (140..=170).contains(&a), "{r} {g} {b} {a}");
    }

    #[test]
    fn a_text_is_stamped_white_with_a_shadow_and_cut_to_fit() {
        let stamp = text_stamp("Unisic", "#FFFFFF", "", 40, 1000).unwrap();
        // Bold at 40 px: a few letters wide, one line high, with white ink in it.
        assert!((90..220).contains(&stamp.width()) && stamp.height() == 55 + 2 + 2, "{}x{}", stamp.width(), stamp.height());
        assert!(white(&stamp, 0, 0, stamp.width() as i32, stamp.height() as i32) > 200);
        let cut = elided("A very long watermark text that cannot fit", 40, "", 300.);
        assert!(cut.ends_with('…') && cut.starts_with("A very") && text_width(&cut, 40, "") <= 300.);
        assert!(text_stamp("   ", "", "", 40, 1000).is_none());
        assert_eq!(elided("WWWW", 40, "", 1.), "");
    }

    #[test]
    fn a_text_takes_its_color_and_font() {
        let ink = |p: &Pixmap, want: [u8; 3]| p.pixels().iter().filter(|c| c.alpha() == 255 && [c.red(), c.green(), c.blue()] == want).count();
        let red = text_stamp("Unisic", "#FF4757", "", 40, 1000).unwrap();
        assert!(ink(&red, [0xFF, 0x47, 0x57]) > 200 && ink(&red, [255; 3]) == 0);
        // Black gets a light shadow, and what is no color is white.
        let black = text_stamp("Unisic", "#000000", "", 40, 1000).unwrap();
        assert!(ink(&black, [0; 3]) > 200 && black.pixels().iter().any(|c| c.red() > 140));
        assert!(ink(&text_stamp("Unisic", "red\"/>", "", 40, 1000).unwrap(), [255; 3]) > 200);
        // A font nobody has, however it is spelled, is the default one.
        let plain = text_stamp("Unisic", "", "", 40, 1000).unwrap();
        for font in ["No Such Font", "3 'odd', \"<name>"] {
            assert!(text_stamp("Unisic", "", font, 40, 1000).unwrap().data() == plain.data(), "{font}");
        }
        // Every font of this computer gives a stamp whose ink is inside it.
        let mut other = 0;
        for face in options().fontdb.faces().take(200) {
            let Some(p) = text_stamp("Ajgy", "", &face.families[0].0, 40, 1000) else { continue };
            other += usize::from(p.data() != text_stamp("Ajgy", "", "", 40, 1000).unwrap().data());
            assert!(p.height() <= 40 * 8 + 4 && p.width() <= 1004, "{}", face.families[0].0);
        }
        assert!(other > 0 || options().fontdb.len() < 10);
    }

    #[test]
    fn the_mock_capture_has_a_light_and_a_dark_half() {
        let p = mock_capture(440, 260).unwrap();
        let at = |x: u32, y: u32| p.pixel(x, y).unwrap();
        assert_eq!((at(430, 40).red(), at(5, 5).red(), at(5, 200).red()), (0xF4, 0x17, 0x2E));
        assert!(at(410, 228).red() < 0x30 && at(136, 158).red() > 0x38);
        assert_eq!(mock_capture(1, 99999).map(|p| (p.width(), p.height())), Some((80, 1600)));
    }

    #[test]
    fn the_watermark_checks_pass() {
        assert_eq!(check(""), "PASS (5 patterns x 3 sizes, text + logo in image pixels)");
        let mark = Mark { text: "Unisic", logo: None, color: "", font: "", opacity: 75, position: "bottom-right", pattern: "tile", scale: 100 };
        assert_eq!(preview_check(true, "tile", &mark), "PASS (440x260, watermark tile)");
        assert_eq!(preview_check(false, "tile", &mark), "PASS (440x260, watermark off)");
        assert_eq!(preview_check(true, "single", &Mark { opacity: 0, ..mark }), "FAIL (watermark on, preview unmarked)");
    }
}
