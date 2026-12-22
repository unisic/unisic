// What the recorder draws into a frame itself: the pointer with its halo and click
// ripples (unisic/src/record/CursorOverlayPainter.cpp, CursorSmoother.cpp) and the
// keystroke badge (KeystrokeOverlayPainter.cpp). A stream asked for the pointer as
// metadata carries no pointer in its pictures, so this is then the only thing that shows it.

use crate::source::{Frame, PixelFormat};
use resvg::{tiny_skia as sk, usvg};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

/// Premultiplied RGBA, rows tightly packed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sprite {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// The pointer as a stream reported it with one buffer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerSample {
    /// CLOCK_MONOTONIC, the clock the input events use too.
    pub t_ns: i64,
    /// Frame pixels.
    pub x: f64,
    pub y: f64,
    pub visible: bool,
    /// 0: no pointer data came with this buffer.
    pub shape: u32,
    /// A new picture for `shape`, with its hotspot; sent whenever the pointer changes look.
    pub bitmap: Option<(Sprite, [i32; 2])>,
}

/// CLOCK_MONOTONIC now, in nanoseconds.
pub fn now_ns() -> i64 {
    #[cfg(target_os = "linux")]
    {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: ts is a valid timespec to fill.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        ts.tv_sec as i64 * 1_000_000_000 + ts.tv_nsec as i64
    }
    #[cfg(not(target_os = "linux"))]
    {
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_nanos() as i64
    }
}

/// Byte offsets of red, green and blue in a pixel of `format`.
fn order(format: PixelFormat) -> [usize; 3] {
    match format {
        PixelFormat::Rgba | PixelFormat::Rgbx => [0, 1, 2],
        PixelFormat::Bgra | PixelFormat::Bgrx => [2, 1, 0],
    }
}

/// `rgb` over the pixel at x, y with coverage `a` (0..1); outside the frame is nothing.
fn put(frame: &mut Frame, x: i32, y: i32, rgb: [u8; 3], a: f32) {
    if x < 0 || y < 0 || x >= frame.width as i32 || y >= frame.height as i32 || a <= 0. {
        return;
    }
    let at = (y as usize * frame.width as usize + x as usize) * 4;
    let order = order(frame.format);
    let a = a.min(1.);
    for (c, o) in rgb.iter().zip(order) {
        let dst = &mut frame.data[at + o];
        *dst = (*c as f32 * a + *dst as f32 * (1. - a)).round() as u8;
    }
}

/// `sprite` over the frame with its top-left at x, y, faded by `opacity`.
pub(crate) fn blit(frame: &mut Frame, sprite: &Sprite, x: i32, y: i32, opacity: f32) {
    let order = order(frame.format);
    for sy in 0..sprite.height as i32 {
        let fy = y + sy;
        if fy < 0 || fy >= frame.height as i32 {
            continue;
        }
        for sx in 0..sprite.width as i32 {
            let fx = x + sx;
            if fx < 0 || fx >= frame.width as i32 {
                continue;
            }
            let src = &sprite.data[(sy as usize * sprite.width as usize + sx as usize) * 4..][..4];
            if src[3] == 0 {
                continue;
            }
            let at = (fy as usize * frame.width as usize + fx as usize) * 4;
            let keep = 1. - src[3] as f32 / 255. * opacity;
            for (c, o) in src[..3].iter().zip(order) {
                let dst = &mut frame.data[at + o];
                *dst = (*c as f32 * opacity + *dst as f32 * keep).round().min(255.) as u8;
            }
        }
    }
}

/// A one-euro filter for one axis: a low-pass whose cutoff rises with speed, so a
/// resting pointer does not twitch and a fast move is followed closely.
#[derive(Default)]
struct OneEuro {
    value: Option<f64>,
    speed: Option<f64>,
    raw: f64,
}

impl OneEuro {
    // minCutoff 1 Hz, beta 0.007 Hz per px/s, dCutoff 1 Hz: the original's tuning.
    fn filter(&mut self, x: f64, dt: f64) -> f64 {
        let alpha = |cutoff: f64| 1. / (1. + 1. / (std::f64::consts::TAU * cutoff) / dt);
        let Some(prev) = self.value else {
            (self.value, self.raw) = (Some(x), x);
            return x;
        };
        let speed = (x - self.raw) / dt;
        self.raw = x;
        let speed = match self.speed {
            Some(s) => alpha(1.) * speed + (1. - alpha(1.)) * s,
            None => speed,
        };
        self.speed = Some(speed);
        let a = alpha(1. + 0.007 * speed.abs());
        let out = a * x + (1. - a) * prev;
        self.value = Some(out);
        out
    }
}

#[derive(Default)]
pub struct Smoother {
    x: OneEuro,
    y: OneEuro,
    last: Option<(i64, [f64; 2])>,
}

impl Smoother {
    /// The first sample comes back as it is; a timestamp that did not advance holds the last answer.
    pub fn filter(&mut self, x: f64, y: f64, t_ns: i64) -> [f64; 2] {
        let dt = match self.last {
            None => 1.,
            Some((t, at)) if t_ns <= t => return at,
            Some((t, _)) => (t_ns - t) as f64 / 1e9,
        };
        let at = [self.x.filter(x, dt), self.y.filter(y, dt)];
        self.last = Some((t_ns, at));
        at
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerStyle {
    pub halo: bool,
    pub halo_color: [u8; 3],
    pub ripple: bool,
    /// Off only for a recording that is meant to have no pointer.
    pub draw_pointer: bool,
}

const HALO_RADIUS: f32 = 26.;
const RIPPLE_RADIUS: f32 = 46.;
const MAX_SHAPES: usize = 64;
/// How long a click's ripple lives.
pub const RIPPLE_MS: i64 = 450;

pub struct Pointer {
    pub style: PointerStyle,
    shapes: HashMap<u32, (Sprite, [i32; 2])>,
    /// Click time and the pointer's place at that time, so a ripple stays where the click was.
    ripples: Vec<(i64, [f64; 2])>,
    at: Option<[f64; 2]>,
    visible: bool,
    shape: u32,
    smoother: Smoother,
    fallback: Option<Sprite>,
}

impl Pointer {
    pub fn new(style: PointerStyle) -> Self {
        Self { style, shapes: HashMap::new(), ripples: Vec::new(), at: None, visible: false, shape: 0, smoother: Smoother::default(), fallback: None }
    }

    pub fn feed(&mut self, sample: PointerSample) {
        self.at = Some(self.smoother.filter(sample.x, sample.y, sample.t_ns));
        self.visible = sample.visible;
        if sample.shape != 0 {
            self.shape = sample.shape;
            if let Some(bitmap) = sample.bitmap {
                if !self.shapes.contains_key(&sample.shape) && self.shapes.len() == MAX_SHAPES {
                    if let Some(oldest) = self.shapes.keys().next().copied() { self.shapes.remove(&oldest); }
                }
                self.shapes.insert(sample.shape, bitmap);
            }
        }
    }

    pub fn click(&mut self, t_ns: i64) {
        if let (true, Some(at)) = (self.style.ripple, self.at) {
            self.ripples.push((t_ns, at));
        }
    }

    pub fn has_content(&self, now_ns: i64) -> bool {
        self.at.is_some()
            && ((self.visible && (self.style.halo || self.style.draw_pointer)) || self.ripples.iter().any(|(t, _)| (0..=RIPPLE_MS).contains(&((now_ns - t) / 1_000_000))))
    }

    pub fn paint(&mut self, frame: &mut Frame, now_ns: i64) {
        let Some([px, py]) = self.at else { return };
        self.ripples.retain(|(t, _)| (0..=RIPPLE_MS).contains(&((now_ns - t) / 1_000_000)));
        // The halo first: it is the pointer's backdrop.
        if self.visible && self.style.halo {
            disc(frame, [px as f32, py as f32], HALO_RADIUS, |d| {
                // Alpha 170 in the middle, 110 at 55% of the radius, 0 at the rim.
                let t = d / HALO_RADIUS;
                let a = if t < 0.55 { 170. - 60. * t / 0.55 } else { 110. * (1. - (t - 0.55) / 0.45) };
                (self.style.halo_color, a / 255.)
            });
        }
        for (t, [rx, ry]) in &self.ripples {
            let t = ((now_ns - t) / 1_000_000) as f32 / RIPPLE_MS as f32;
            // Ease-out, so a quick click still reads.
            let radius = RIPPLE_RADIUS * (1. - (1. - t) * (1. - t));
            if radius <= 0.5 {
                continue;
            }
            let pen = (RIPPLE_RADIUS * 0.06).max(1.5);
            let (ring, fill) = ((1. - t) * 0.85, (1. - t) * 0.25);
            disc(frame, [*rx as f32, *ry as f32], radius + pen / 2., |d| {
                let on_ring = (pen / 2. - (d - radius).abs() + 0.5).clamp(0., 1.);
                let inside = (radius - d + 0.5).clamp(0., 1.);
                // The ring is stroked over the fill.
                ([255; 3], on_ring * ring + (1. - on_ring * ring) * inside * fill)
            });
        }
        if self.visible && self.style.draw_pointer {
            match self.shapes.get(&self.shape) {
                // Snapped to whole pixels: a bitmap at a fractional place is resampled and goes soft.
                Some((sprite, hot)) => blit(frame, sprite, px.round() as i32 - hot[0], py.round() as i32 - hot[1], 1.),
                None => {
                    let sprite = self.fallback.get_or_insert_with(vector_pointer);
                    blit(frame, sprite, px.round() as i32 - 2, py.round() as i32 - 2, 1.);
                }
            }
        }
    }
}

/// GifRecorder::setOwnFrame: the frame the app draws around a recorded region, for a
/// replay ring of the same screen whose source leaves the app's windows out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnFrame {
    /// x, y, width, height in logical pixels from the recorded screen's top-left.
    pub rect: [f64; 4],
    /// The recorded screen's logical width: a frame pixel per logical one follows from it.
    pub screen_width: f64,
    pub accent: [u8; 4],
    pub contrast: [u8; 4],
}

impl OwnFrame {
    /// compositeCursorOverlay's bands outside the region, in logical pixels scaled to the
    /// frame: 1 of contrast, 2 of accent, 1 of contrast.
    pub(crate) fn paint(&self, frame: &mut Frame) {
        if self.screen_width <= 0. {
            return;
        }
        let unit = frame.width as f64 / self.screen_width;
        let [x, y, w, h] = self.rect.map(|v| v * unit);
        for (out, width, color) in [(4., 1., self.contrast), (3., 3., self.accent), (1., 1., self.contrast)] {
            let (out, width) = (out * unit, width * unit);
            let outer = [x - out, y - out, x + w + out, y + h + out];
            let inner = [outer[0] + width, outer[1] + width, outer[2] - width, outer[3] - width];
            let ([ox0, oy0, ox1, oy1], [ix0, iy0, ix1, iy1]) = (outer.map(|v| v.round() as i32), inner.map(|v| v.round() as i32));
            for [x0, y0, x1, y1] in [[ox0, oy0, ox1, iy0], [ox0, iy1, ox1, oy1], [ox0, iy0, ix0, iy1], [ix1, iy0, ox1, iy1]] {
                fill(frame, [x0, y0, x1, y1], color);
            }
        }
    }
}

/// `rgba` (straight alpha) over the pixels from x0, y0 up to x1, y1, clipped to the frame.
fn fill(frame: &mut Frame, [x0, y0, x1, y1]: [i32; 4], [r, g, b, a]: [u8; 4]) {
    for y in y0.max(0)..y1.min(frame.height as i32) {
        for x in x0.max(0)..x1.min(frame.width as i32) {
            put(frame, x, y, [r, g, b], a as f32 / 255.);
        }
    }
}

/// Calls `shade` with the distance from `center` for every pixel within `radius` and blends what it returns.
fn disc(frame: &mut Frame, center: [f32; 2], radius: f32, shade: impl Fn(f32) -> ([u8; 3], f32)) {
    let (x0, x1) = ((center[0] - radius).floor() as i32, (center[0] + radius).ceil() as i32);
    let (y0, y1) = ((center[1] - radius).floor() as i32, (center[1] + radius).ceil() as i32);
    for y in y0.max(0)..=y1.min(frame.height as i32 - 1) {
        for x in x0.max(0)..=x1.min(frame.width as i32 - 1) {
            let d = (x as f32 + 0.5 - center[0]).hypot(y as f32 + 0.5 - center[1]);
            if d <= radius {
                let (rgb, a) = shade(d);
                put(frame, x, y, rgb, a);
            }
        }
    }
}

fn sprite_of(pixmap: sk::Pixmap) -> Sprite {
    Sprite { width: pixmap.width(), height: pixmap.height(), data: pixmap.take() }
}

/// Unisic's own pointer, for the moment before the compositor sent a bitmap: white with a
/// black outline and a shadow, the tip 2 px in from the sprite's corner.
fn vector_pointer() -> Sprite {
    let mut pixmap = sk::Pixmap::new(17, 24).expect("a fixed, non-zero size");
    let points = [[0., 16.5], [4.2, 12.6], [6.9, 18.6], [9.6, 17.4], [6.9, 11.6], [12.3, 11.4]];
    let mut path = sk::PathBuilder::new();
    path.move_to(0., 0.);
    for [x, y] in points {
        path.line_to(x, y);
    }
    path.close();
    let path = path.finish().expect("a closed polygon");
    let paint = |c: [u8; 4]| {
        let mut paint = sk::Paint { anti_alias: true, ..Default::default() };
        paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
        paint
    };
    let at = sk::Transform::from_translate(2., 2.);
    pixmap.fill_path(&path, &paint([0, 0, 0, 60]), sk::FillRule::Winding, at.pre_translate(0.9, 1.2), None);
    pixmap.fill_path(&path, &paint([255; 4]), sk::FillRule::Winding, at, None);
    pixmap.stroke_path(&path, &paint([0, 0, 0, 255]), &sk::Stroke { width: 1.4, ..Default::default() }, at, None);
    sprite_of(pixmap)
}

// linux/input-event-codes.h
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_RIGHTSHIFT: u32 = 54;
const KEY_LEFTALT: u32 = 56;
const KEY_RIGHTCTRL: u32 = 97;
const KEY_RIGHTALT: u32 = 100;
const KEY_LEFTMETA: u32 = 125;
const KEY_RIGHTMETA: u32 = 126;

pub fn is_modifier(code: u32) -> bool {
    matches!(code, KEY_LEFTCTRL | KEY_RIGHTCTRL | KEY_LEFTSHIFT | KEY_RIGHTSHIFT | KEY_LEFTALT | KEY_RIGHTALT | KEY_LEFTMETA | KEY_RIGHTMETA)
}

/// The legend of the physical key (US layout: an evdev code says nothing of the layout
/// in use); None for keys a badge does not show, such as media keys.
pub fn key_name(code: u32) -> Option<&'static str> {
    const ROWS: [(u32, &[&str]); 5] = [
        (2, &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "Backspace", "Tab"]),
        (16, &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "Enter", "Ctrl"]),
        (30, &["A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'", "`", "Shift", "\\"]),
        (44, &["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/", "Shift", "Num*", "Alt", "Space", "CapsLock"]),
        (59, &["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "NumLock", "ScrollLock"]),
    ];
    for (first, names) in ROWS {
        if let Some(name) = code.checked_sub(first).and_then(|i| names.get(i as usize)) {
            return Some(name);
        }
    }
    Some(match code {
        1 => "Esc",
        71 => "Num7",
        72 => "Num8",
        73 => "Num9",
        74 => "Num-",
        75 => "Num4",
        76 => "Num5",
        77 => "Num6",
        78 => "Num+",
        79 => "Num1",
        80 => "Num2",
        81 => "Num3",
        82 => "Num0",
        83 => "Num.",
        86 => "<",
        87 => "F11",
        88 => "F12",
        96 => "Enter",
        KEY_RIGHTCTRL => "Ctrl",
        98 => "Num/",
        99 => "PrtSc",
        KEY_RIGHTALT => "AltGr",
        102 => "Home",
        103 => "↑",
        104 => "PgUp",
        105 => "←",
        106 => "→",
        107 => "End",
        108 => "↓",
        109 => "PgDn",
        110 => "Ins",
        111 => "Del",
        119 => "Pause",
        KEY_LEFTMETA | KEY_RIGHTMETA => "Meta",
        127 | 139 => "Menu",
        _ => return None,
    })
}

/// How long a chord shows in full, and its fade after that.
pub const BADGE_MS: i64 = 1400;
pub const FADE_MS: i64 = 300;

/// The keystroke badge: the last chord for a moment ("Ctrl+Shift+T", "V ×3"), else the
/// modifiers held right now. What shows is worked out when painting, so a lost event
/// cannot leave it stuck.
pub struct Keystrokes {
    /// Background and text, straight RGBA.
    pub colors: ([u8; 4], [u8; 4]),
    held: HashSet<u32>,
    chord: String,
    chord_ns: Option<i64>,
    repeat: u32,
    /// The badge as last drawn: its text and the frame height it was sized for.
    drawn: Option<(String, u32, Sprite)>,
}

impl Keystrokes {
    pub fn new(colors: ([u8; 4], [u8; 4])) -> Self {
        Self { colors, held: HashSet::new(), chord: String::new(), chord_ns: None, repeat: 1, drawn: None }
    }

    fn held_text(&self) -> String {
        let holds = |codes: &[u32]| codes.iter().any(|c| self.held.contains(c));
        // Meta, Ctrl, Alt, Shift: the order a shortcut is written in.
        [
            (holds(&[KEY_LEFTMETA, KEY_RIGHTMETA]), "Meta"),
            (holds(&[KEY_LEFTCTRL, KEY_RIGHTCTRL]), "Ctrl"),
            (holds(&[KEY_LEFTALT]), "Alt"),
            (holds(&[KEY_RIGHTALT]), "AltGr"),
            (holds(&[KEY_LEFTSHIFT, KEY_RIGHTSHIFT]), "Shift"),
        ]
        .iter()
        .filter_map(|(on, name)| on.then_some(*name))
        .collect::<Vec<_>>()
        .join("+")
    }

    fn chord_age_ms(&self, now_ns: i64) -> Option<i64> {
        self.chord_ns.map(|t| (now_ns - t) / 1_000_000).filter(|age| *age < BADGE_MS + FADE_MS)
    }

    pub fn key(&mut self, code: u32, pressed: bool, t_ns: i64) {
        if is_modifier(code) {
            if pressed {
                self.held.insert(code);
            } else {
                self.held.remove(&code);
            }
            return;
        }
        let Some(key) = key_name(code).filter(|_| pressed) else { return };
        let mods = self.held_text();
        let chord = if mods.is_empty() { key.to_string() } else { format!("{mods}+{key}") };
        self.repeat = if self.chord_age_ms(t_ns).is_some() && chord == self.chord { self.repeat + 1 } else { 1 };
        (self.chord, self.chord_ns) = (chord, Some(t_ns));
    }

    /// What the badge reads at `now_ns`; empty for no badge.
    pub fn text_at(&self, now_ns: i64) -> String {
        match self.chord_age_ms(now_ns) {
            Some(_) if self.repeat > 1 => format!("{} ×{}", self.chord, self.repeat),
            Some(_) => self.chord.clone(),
            None => self.held_text(),
        }
    }

    pub fn has_content(&self, now_ns: i64) -> bool {
        !self.text_at(now_ns).is_empty()
    }

    pub fn paint(&mut self, frame: &mut Frame, now_ns: i64) {
        let text = self.text_at(now_ns);
        let (fw, fh) = (frame.width as i32, frame.height as i32);
        if text.is_empty() || fw < 40 || fh < 40 {
            return;
        }
        // Only a chord fades; held modifiers go when they are released.
        let opacity = match self.chord_age_ms(now_ns) {
            Some(age) if age > BADGE_MS => 1. - (age - BADGE_MS) as f32 / FADE_MS as f32,
            _ => 1.,
        };
        if self.drawn.as_ref().is_none_or(|(t, h, _)| *t != text || *h != frame.height) {
            let Some(sprite) = badge(&text, (fh / 24).clamp(13, 64) as f32, self.colors) else { return };
            self.drawn = Some((text, frame.height, sprite));
        }
        let Some((_, _, sprite)) = &self.drawn else { return };
        let (bw, bh) = (sprite.width as i32, sprite.height as i32);
        blit(frame, sprite, (fw - bw) / 2, fh - bh - (fh / 26).max(12), opacity);
    }
}

/// System fonts load once, on the first badge.
fn svg_options() -> usvg::Options<'static> {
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

/// A pill of `colors.0` with `text` in bold `px` high letters of `colors.1`.
fn badge(text: &str, px: f32, colors: ([u8; 4], [u8; 4])) -> Option<Sprite> {
    let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let hex = |c: [u8; 4]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let label = |x: f32, y: f32| {
        format!(
            r#"<text xml:space="preserve" x="{x}" y="{y}" text-anchor="middle" fill="{}" fill-opacity="{}">{escaped}</text>"#,
            hex(colors.1),
            colors.1[3] as f32 / 255.
        )
    };
    let tree = |w: f32, h: f32, body: &str| {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" font-family="Noto Sans, DejaVu Sans, Segoe UI, Arial, sans-serif" font-weight="bold" font-size="{px}">{body}</svg>"#
        );
        usvg::Tree::from_str(&svg, &svg_options()).ok()
    };
    fn text_box(group: &usvg::Group) -> Option<usvg::Rect> {
        group.children().iter().find_map(|n| match n {
            usvg::Node::Text(t) => Some(t.bounding_box()),
            usvg::Node::Group(g) => text_box(g),
            _ => None,
        })
    }
    let measured = text_box(tree(1., 1., &label(0., 0.))?.root())?;
    let (pad_x, pad_y) = ((px * 0.8).floor(), (px * 0.4).floor());
    let (w, h) = ((measured.width() + 2. * pad_x).ceil(), (measured.height() + 2. * pad_y).ceil());
    let body = format!(
        r#"<rect width="{w}" height="{h}" rx="{r}" fill="{}" fill-opacity="{}"/>{}"#,
        hex(colors.0),
        colors.0[3] as f32 / 255.,
        label(w / 2., pad_y - measured.top()),
        r = h / 2.
    );
    let mut pixmap = sk::Pixmap::new(w as u32, h as u32)?;
    resvg::render(&tree(w, h, &body)?, sk::Transform::identity(), &mut pixmap.as_mut());
    Some(sprite_of(pixmap))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(format: PixelFormat) -> Frame {
        Frame { width: 200, height: 120, format, data: vec![0; 200 * 120 * 4] }
    }

    fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * frame.width + x) * 4) as usize;
        let o = order(frame.format);
        [frame.data[at + o[0]], frame.data[at + o[1]], frame.data[at + o[2]]]
    }

    const MS: i64 = 1_000_000;

    #[test]
    fn pointer_shape_cache_is_bounded() {
        let mut pointer = Pointer::new(PointerStyle { halo: false, halo_color: [0; 3], ripple: false, draw_pointer: true });
        for shape in 1..=(MAX_SHAPES as u32 + 1) {
            pointer.feed(PointerSample { shape, bitmap: Some((Sprite::default(), [0; 2])), ..PointerSample::default() });
        }
        assert_eq!(pointer.shapes.len(), MAX_SHAPES);
    }

    #[test]
    fn smoother_seeds_holds_and_follows() {
        let mut s = Smoother::default();
        assert_eq!(s.filter(10., 20., 5), [10., 20.]);
        // A timestamp that does not advance answers with the last position.
        assert_eq!(s.filter(500., 500., 5), [10., 20.]);
        // One pixel of jitter at rest is mostly damped; a long fast move is mostly followed.
        let [x, _] = s.filter(11., 20., 5 + 16 * MS);
        assert!(x > 10. && x < 10.2, "{x}");
        let mut at = [0.; 2];
        for i in 1..=30 {
            at = s.filter(11. + 30. * i as f64, 20., 5 + (16 + 16 * i) * MS);
        }
        assert!(at[0] > 800. && at[0] < 911., "{at:?}");
    }

    #[test]
    fn halo_ripple_and_pointer_land_in_either_byte_order() {
        for format in [PixelFormat::Bgrx, PixelFormat::Rgba] {
            let mut f = frame(format);
            let mut p = Pointer::new(PointerStyle { halo: true, halo_color: [255, 214, 0], ripple: true, draw_pointer: true });
            assert!(!p.has_content(0));
            p.paint(&mut f, 0);
            assert!(f.data.iter().all(|b| *b == 0), "nothing before the first sample");
            p.feed(PointerSample { t_ns: 0, x: 100., y: 60., visible: true, shape: 7, bitmap: None });
            assert!(p.has_content(0));
            p.paint(&mut f, 0);
            // The halo: yellow, strong near the pointer, gone at its rim. Blue stays 0.
            let near = pixel(&f, 90, 55);
            assert!(near[0] > 120 && near[1] > 100 && near[2] == 0, "{near:?}");
            assert_eq!(pixel(&f, 100 + 27, 60), [0, 0, 0]);
            // No bitmap came for shape 7, so the vector pointer stands in: white inside the arrow.
            assert_eq!(pixel(&f, 102, 66), [255, 255, 255]);

            // A ripple stays where the click was and is over after its lifetime.
            p.click(10 * MS);
            p.feed(PointerSample { t_ns: 20 * MS, x: 20., y: 20., visible: false, shape: 0, bitmap: None });
            let mut f = frame(format);
            p.paint(&mut f, 235 * MS);
            let ring = (0..200).filter(|x| pixel(&f, *x, 60)[2] > 60).count();
            assert!(ring > 2, "the ring crosses the click's row");
            assert!(p.has_content(400 * MS) && !p.has_content(500 * MS));
        }
    }

    #[test]
    fn a_bitmap_replaces_the_vector_pointer_at_its_hotspot() {
        let mut f = frame(PixelFormat::Bgra);
        let mut p = Pointer::new(PointerStyle { halo: false, halo_color: [0; 3], ripple: false, draw_pointer: true });
        let red = Sprite { width: 2, height: 2, data: [255, 0, 0, 255].repeat(4) };
        p.feed(PointerSample { t_ns: 0, x: 50.4, y: 50.4, visible: true, shape: 3, bitmap: Some((red, [1, 1])) });
        p.paint(&mut f, 0);
        assert_eq!(pixel(&f, 49, 49), [255, 0, 0]);
        assert_eq!(pixel(&f, 50, 50), [255, 0, 0]);
        assert_eq!(pixel(&f, 51, 51), [0, 0, 0]);
        // Hidden: nothing is drawn, and with the halo and ripples off there is nothing to do.
        p.feed(PointerSample { t_ns: MS, x: 50., y: 50., visible: false, shape: 0, bitmap: None });
        assert!(!p.has_content(MS));
    }

    #[test]
    fn chords_repeat_fade_and_fall_back_to_held_modifiers() {
        let mut k = Keystrokes::new(([0, 0, 0, 175], [255; 4]));
        assert_eq!(k.text_at(0), "");
        k.key(KEY_LEFTSHIFT, true, 0);
        k.key(KEY_LEFTCTRL, true, 0);
        assert_eq!(k.text_at(MS), "Ctrl+Shift");
        k.key(20, true, 10 * MS); // T
        assert_eq!(k.text_at(11 * MS), "Ctrl+Shift+T");
        k.key(20, false, 20 * MS);
        k.key(20, true, 30 * MS);
        assert_eq!(k.text_at(31 * MS), "Ctrl+Shift+T ×2");
        k.key(KEY_LEFTSHIFT, false, 40 * MS);
        k.key(KEY_LEFTCTRL, false, 40 * MS);
        assert_eq!(k.text_at(1700 * MS), "Ctrl+Shift+T ×2");
        assert_eq!(k.text_at(1731 * MS), "");
        // A new chord after the old one is gone starts counting again; unknown keys are ignored.
        k.key(47, true, 2000 * MS);
        k.key(113, true, 2001 * MS); // KEY_MUTE
        assert_eq!(k.text_at(2002 * MS), "V");
        assert_eq!((key_name(105), key_name(100), key_name(57), key_name(43), key_name(113)), (Some("←"), Some("AltGr"), Some("Space"), Some("\\"), None));
    }

    #[test]
    fn the_badge_is_a_pill_at_the_bottom_centre() {
        let mut f = Frame { width: 640, height: 360, format: PixelFormat::Bgrx, data: vec![200; 640 * 360 * 4] };
        let mut k = Keystrokes::new(([0, 0, 0, 175], [255; 4]));
        k.key(KEY_LEFTCTRL, true, 0);
        k.key(46, true, 0); // C
        k.paint(&mut f, MS);
        let dark = |x, y| pixel(&f, x, y)[0] < 120;
        let rows: Vec<u32> = (0..360).filter(|y| dark(320, *y)).collect();
        let (top, bottom) = (*rows.first().expect("a badge was drawn"), *rows.last().unwrap());
        // 360 / 26 = 13 px of room under it; a 15 px font makes it roughly 30 px high.
        assert_eq!(bottom, 360 - 13 - 1);
        assert!((24..=40).contains(&(bottom - top)), "{top}..{bottom}");
        let cols: Vec<u32> = (0..640).filter(|x| dark(*x, (top + bottom) / 2)).collect();
        let (left, right) = (*cols.first().unwrap(), *cols.last().unwrap());
        assert!((left + right).abs_diff(640) <= 2, "centred: {left}..{right}");
        assert!((0..640).any(|x| pixel(&f, x, (top + bottom) / 2)[0] > 240), "white letters");
        // Faded out completely by the end of its tail.
        let mut late = Frame { width: 640, height: 360, format: PixelFormat::Bgrx, data: vec![200; 640 * 360 * 4] };
        k.key(KEY_LEFTCTRL, false, 2 * MS);
        k.paint(&mut late, 1699 * MS);
        assert!(late.data.iter().all(|b| b.abs_diff(200) <= 2));
    }

    #[test]
    fn the_own_frame_is_painted_outside_the_region_in_logical_pixels() {
        let (accent, contrast) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        let own = |screen_width| OwnFrame { rect: [50., 30., 100., 60.], screen_width, accent, contrast };
        let mut f = frame(PixelFormat::Bgrx);
        own(200.).paint(&mut f);
        let row = |f: &Frame, xs: std::ops::RangeInclusive<u32>, y| xs.map(|x| pixel(f, x, y)).collect::<Vec<_>>();
        let (a, c, none) = ([255, 0, 0], [0, 0, 255], [0, 0, 0]);
        // From outside in up to the region's left and right edges, and its top.
        assert_eq!(row(&f, 45..=50, 60), [none, c, a, a, c, none]);
        assert_eq!(row(&f, 149..=154, 60), [none, c, a, a, c, none]);
        assert_eq!((25..=30).map(|y| pixel(&f, 100, y)).collect::<Vec<_>>(), [none, c, a, a, c, none]);
        // The corners are closed.
        assert_eq!(pixel(&f, 46, 26), c);
        // A screen half as wide in logical pixels: twice the frame pixels per logical one.
        let mut f = frame(PixelFormat::Rgbx);
        own(100.).paint(&mut f);
        assert_eq!(row(&f, 91..=100, 70), [none, c, c, a, a, a, a, c, c, none]);
        // A transparent contrast shows what is under it: the outer line the picture, the
        // inner one the accent band, which reaches the region.
        let mut f = frame(PixelFormat::Bgrx);
        OwnFrame { contrast: [9, 9, 9, 0], ..own(200.) }.paint(&mut f);
        assert_eq!(row(&f, 45..=50, 60), [none, none, a, a, a, none]);
    }
}
