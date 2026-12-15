//! AnnotationCanvas's pixel loupe: the frozen pixels around the pointer, magnified on a
//! grid beside it, the pixel under it outlined, and its position and colour below. Painted
//! on the overlay only, so never part of the capture.

use gpui::{App, BorderStyle, Bounds, Pixels, Point, RenderImage, TextAlign, TextRun, Window, fill, point, px, quad, size};
use unisic_kit::theme::{FONT_FAMILY, LINE_HEIGHT, MEDIA_BASE, MEDIA_TEXT, alpha, rgb};

/// setPixelLoupeZoom's range; scrolling out past the floor hides the loupe instead.
const MIN_ZOOM: i32 = 5;
const MAX_ZOOM: i32 = 16;
/// The readout bar under the grid, and the gap between the pointer and the panel.
const BAR: f32 = 20.;
const OFFSET: f32 = 24.;

/// The stored pixelLoupeZoom, as the overlay uses it.
pub(super) fn zoom(stored: i32) -> i32 {
    stored.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// One wheel notch on the loupe: up zooms in, down zooms out, and down at the floor hides
/// it until the next notch up. The new zoom and whether it is hidden.
pub(super) fn wheel(zoom: i32, hidden: bool, up: bool) -> (i32, bool) {
    match (hidden, up) {
        (true, up) => (zoom, !up),
        (false, false) if zoom <= MIN_ZOOM => (zoom, true),
        (false, up) => (self::zoom(zoom + if up { 1 } else { -1 }), false),
    }
}

/// loupeGridCells: source pixels per side, odd so the middle cell is the pointer's pixel,
/// and about 132 logical pixels across at any zoom.
fn cells(zoom: i32) -> i32 {
    ((132 / zoom.max(1)) | 1).max(5)
}

/// loupePixel: the image pixel under the logical point `p`.
pub(super) fn pixel(p: (f32, f32), scale: (f64, f64), size: (u32, u32)) -> (u32, u32) {
    let at = |v: f32, s: f64, n: u32| ((f64::from(v) * s).floor().max(0.) as u32).min(n.saturating_sub(1));
    (at(p.0, scale.0, size.0), at(p.1, scale.1, size.1))
}

/// The colour of pixel (`x`, `y`) of a BGRA `image` `width` pixels wide, as 0xRRGGBB.
fn colour(image: &RenderImage, width: u32, (x, y): (i64, i64)) -> Option<u32> {
    if x < 0 || y < 0 || x >= i64::from(width) {
        return None;
    }
    let i = (y as usize * width as usize + x as usize) * 4;
    let &[b, g, r, _] = image.as_bytes(0)?.get(i..i + 4)?.as_array()?;
    Some(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
}

/// loupeColorHex: the pixel's colour as C copies it.
pub(super) fn hex(image: &RenderImage, width: u32, (x, y): (u32, u32)) -> String {
    format!("#{:06X}", colour(image, width, (x.into(), y.into())).unwrap_or(0))
}

/// pixelLoupeRect: left, top, width and height of the panel for pointer `p` in a `view`,
/// below and right of it, flipped on each axis that would run off the screen.
fn panel(p: (f32, f32), zoom: i32, view: (f32, f32)) -> [f32; 4] {
    let body = (cells(zoom) * zoom) as f32;
    let (w, h) = (body + 2., body + BAR + 2.);
    let place = |at: f32, len: f32, room: f32| {
        let v = if at + OFFSET + len > room { at - OFFSET - len } else { at + OFFSET };
        v.clamp(0., (room - len).max(0.)).round()
    };
    [place(p.0, w, view.0), place(p.1, h, view.1), w, h]
}

/// The smoke test's pixel loupe step, on the overlay's own state: the pointer, the zoom
/// and whether the wheel hid it. The panel and the colour C copies show only while the
/// loupe does, as Overlay::render and loupe_colour have them.
pub(super) fn check() -> String {
    use unisic_capture::image::Rgba;
    let (w, h) = (500, 400);
    let mut base = unisic_capture::Image::from_pixel(w, h, Rgba([255; 4]));
    base.put_pixel(50, 50, Rgba([0x12, 0xAB, 0xEF, 255]));
    let mut bgra = base.clone();
    bgra.pixels_mut().for_each(|p| p.0.swap(0, 2));
    let image = RenderImage::new([unisic_capture::image::Frame::new(bgra)]);
    let view = (w as f32, h as f32);
    let (mut pointer, mut zoom, mut hidden) = (None::<(f32, f32)>, self::zoom(8), false);
    let rect = |pointer: Option<(f32, f32)>, zoom, hidden: bool| pointer.filter(|_| !hidden).map(|p| panel(p, zoom, view));
    let copies = |pointer: Option<(f32, f32)>, hidden: bool| pointer.filter(|_| !hidden).map(|p| hex(&image, w, pixel(p, (1., 1.), (w, h))));
    if rect(pointer, zoom, hidden).is_some() || copies(pointer, hidden).is_some() {
        return "FAIL (loupe visible before any hover)".into();
    }
    pointer = Some((50., 50.));
    if !rect(pointer, zoom, hidden).is_some_and(|[x, y, ..]| x > 50. && y > 50.) {
        return "FAIL (loupe not offset below-right of the cursor)".into();
    }
    let hovered = copies(pointer, hidden).unwrap_or_default();
    if hovered != "#12ABEF" {
        return format!("FAIL (C would copy {hovered}, not the hovered #12ABEF)");
    }
    pointer = Some((490., 390.));
    if !rect(pointer, zoom, hidden).is_some_and(|[x, y, pw, ph]| x + pw < 490. && y + ph < 390.) {
        return "FAIL (loupe does not flip away from the item edge)".into();
    }
    (zoom, hidden) = wheel(zoom, hidden, true);
    if zoom != 9 {
        return "FAIL (scroll did not raise the zoom by one)".into();
    }
    for _ in 0..20 {
        (zoom, hidden) = wheel(zoom, hidden, false);
    }
    if zoom != 5 {
        return "FAIL (zoom did not clamp at 5)".into();
    }
    if rect(pointer, zoom, hidden).is_some() {
        return "FAIL (loupe did not collapse when scrolled out)".into();
    }
    if copies(pointer, hidden).is_some() {
        return "FAIL (C still copies a colour with the loupe collapsed)".into();
    }
    (zoom, hidden) = wheel(zoom, hidden, true);
    if rect(pointer, zoom, hidden).is_none() {
        return "FAIL (scroll up did not revive the collapsed loupe)".into();
    }
    let mut all = crate::selection::Selection::new(w, h);
    all.select_all();
    if super::crop(&image, w, all.rect) != base {
        return "FAIL (loupe leaked into the exported render)".into();
    }
    "PASS (follows hover, edge flip, scroll 5-16, collapse/revive, C copies hex, not exported)".into()
}

/// What one frame of the loupe shows.
#[derive(Clone, Copy)]
pub(super) struct Loupe {
    pub pointer: (f32, f32),
    pub view: (f32, f32),
    pub zoom: i32,
    pub pixel: (u32, u32),
    pub accent: u32,
}

impl Loupe {
    pub(super) fn paint(self, origin: Point<Pixels>, image: &RenderImage, width: u32, window: &mut Window, cx: &mut App) {
        let (z, n) = (self.zoom, cells(self.zoom));
        let [x, y, w, h] = panel(self.pointer, z, self.view);
        let rect = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)) + origin, size(px(w), px(h)));
        let outline = |r: Bounds<Pixels>, colour: gpui::Rgba| quad(r, px(0.), gpui::transparent_black(), px(1.), colour, BorderStyle::Solid);
        let accent = rgb(self.accent);
        window.paint_quad(fill(rect(x, y, w, h), alpha(0x14122D, 240. / 255.)));
        // Pixels off the image stay the panel's colour, as QImage::copy fills them.
        let (body_x, body_y, zf) = (x + 1., y + 1., z as f32);
        let (cx_, cy_) = (i64::from(self.pixel.0), i64::from(self.pixel.1));
        for j in 0..n {
            for i in 0..n {
                let src = (cx_ - i64::from(n / 2) + i64::from(i), cy_ - i64::from(n / 2) + i64::from(j));
                if let Some(c) = colour(image, width, src) {
                    window.paint_quad(fill(rect(body_x + (i * z) as f32, body_y + (j * z) as f32, zf, zf), rgb(c)));
                }
            }
        }
        let body = (n * z) as f32;
        if z >= 6 {
            let line = alpha(MEDIA_BASE, 70. / 255.);
            for i in 1..n {
                let at = (i * z) as f32;
                window.paint_quad(fill(rect(body_x + at, body_y, 1., body), line));
                window.paint_quad(fill(rect(body_x, body_y + at, body, 1.), line));
            }
        }
        // The pointer's row and column, and its cell outlined white inside the accent.
        let (cell_x, cell_y) = (body_x + ((n / 2) * z) as f32, body_y + ((n / 2) * z) as f32);
        let band = alpha(self.accent, 45. / 255.);
        window.paint_quad(fill(rect(cell_x, body_y, zf, body), band));
        window.paint_quad(fill(rect(body_x, cell_y, body, zf), band));
        window.paint_quad(outline(rect(cell_x + 1., cell_y + 1., zf - 2., zf - 2.), alpha(MEDIA_TEXT, 230. / 255.)));
        window.paint_quad(outline(rect(cell_x, cell_y, zf, zf), accent));
        // Readout: a swatch, then "x, y  #RRGGBB".
        let bar_y = y + h - BAR;
        let hex = hex(image, width, self.pixel);
        let swatch = rect(x + 6., bar_y + 5., 11., 11.);
        window.paint_quad(quad(swatch, px(0.), rgb(colour(image, width, (cx_, cy_)).unwrap_or(0)), px(1.), alpha(MEDIA_TEXT, 120. / 255.), BorderStyle::Solid));
        let text = format!("{}, {}  {hex}", self.pixel.0, self.pixel.1);
        let run = TextRun { len: text.len(), font: gpui::font(FONT_FAMILY), color: rgb(MEDIA_TEXT).into(), background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(text.into(), px(11.), &[run], None);
        let line_h = (11. * LINE_HEIGHT).ceil();
        let _ = line.paint(point(px(x + 22.), px(bar_y + (BAR - line_h) / 2.)) + origin, px(line_h), TextAlign::Left, None, window, cx);
        window.paint_quad(outline(rect(x, y, w, h), accent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pixel_loupe_check_passes() {
        assert_eq!(check(), "PASS (follows hover, edge flip, scroll 5-16, collapse/revive, C copies hex, not exported)");
    }

    #[test]
    fn the_grid_is_odd_and_about_132_pixels_at_every_zoom() {
        for z in MIN_ZOOM..=MAX_ZOOM {
            let n = cells(z);
            assert!(n % 2 == 1 && n >= 5 && (n * z - 132).abs() <= z, "zoom {z}: {n} cells");
        }
        assert_eq!((cells(5), cells(8), cells(16)), (27, 17, 9));
    }

    #[test]
    fn the_wheel_zooms_5_to_16_and_hides_past_the_floor() {
        assert_eq!(wheel(8, false, true), (9, false));
        assert_eq!(wheel(16, false, true), (16, false));
        assert_eq!(wheel(6, false, false), (5, false));
        assert_eq!(wheel(5, false, false), (5, true), "out past the floor hides it");
        assert_eq!(wheel(5, true, false), (5, true));
        assert_eq!(wheel(5, true, true), (5, false), "and the next notch up brings it back");
        assert_eq!((zoom(0), zoom(8), zoom(40)), (5, 8, 16));
    }

    #[test]
    fn the_panel_sits_below_right_and_flips_at_the_edges() {
        // Zoom 8: 17 cells, a 136 px body, so 138 by 158.
        assert_eq!(panel((100., 100.), 8, (1920., 1080.)), [124., 124., 138., 158.]);
        assert_eq!(panel((1900., 1070.), 8, (1920., 1080.)), [1900. - 24. - 138., 1070. - 24. - 158., 138., 158.]);
        // Flipped off the other side too, it is kept on the screen.
        assert_eq!(panel((100., 100.), 8, (150., 120.)), [0., 0., 138., 158.]);
    }

    #[test]
    fn the_centre_cell_is_the_pixel_under_the_pointer() {
        assert_eq!(pixel((10.6, 3.2), (1., 1.), (100, 100)), (10, 3));
        assert_eq!(pixel((10.6, 3.2), (2., 2.), (100, 100)), (21, 6));
        assert_eq!(pixel((-4., 500.), (1., 1.), (100, 100)), (0, 99));
    }

    #[test]
    fn c_copies_the_pixel_as_hex_and_off_the_image_is_nothing() {
        let bgra = unisic_capture::Image::from_raw(2, 1, vec![0x10, 0x20, 0x30, 255, 0xAA, 0xBB, 0xCC, 255]).unwrap();
        let image = RenderImage::new([unisic_capture::image::Frame::new(bgra)]);
        assert_eq!((hex(&image, 2, (0, 0)), hex(&image, 2, (1, 0))), ("#302010".into(), "#CCBBAA".into()));
        assert_eq!((colour(&image, 2, (-1, 0)), colour(&image, 2, (2, 0)), colour(&image, 2, (0, 1))), (None, None, None));
    }
}
