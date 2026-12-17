//! Text through usvg, the way the step number goes: the Text mark's lines and the words
//! of a callout, measured with the same fonts that draw them.

use crate::{Color, Item, Point, Shape};
use resvg::{
    tiny_skia::{PixmapMut, Transform},
    usvg,
};
use std::{
    collections::HashMap,
    fmt::Write,
    sync::{Arc, LazyLock, Mutex, OnceLock},
};

const FAMILY: &str = "Noto Sans, DejaVu Sans, Segoe UI, Arial, sans-serif";
/// kCalloutMinTextWidth: what a click-placed bubble wraps into.
const CALLOUT_MIN_TEXT: f32 = 150.;

/// A Text mark's font and dressing (the Annot's font fields).
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// Empty: the default UI font.
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub outlined: bool,
    pub outline_color: Color,
    /// A rounded plate behind the lines.
    pub background: bool,
    pub background_color: Color,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle { family: String::new(), bold: true, italic: false, underline: false, outlined: false, outline_color: [0, 0, 0, 255], background: false, background_color: [0, 0, 0, 179] }
    }
}

impl TextStyle {
    /// The svg attributes that pick the face.
    fn face(&self) -> String {
        let family = if self.family.is_empty() { FAMILY.to_owned() } else { format!("{}, {FAMILY}", escape(&self.family).replace('"', "")) };
        format!(r#"font-family="{family}" font-weight="{}" font-style="{}""#, if self.bold { "bold" } else { "normal" }, if self.italic { "italic" } else { "normal" })
    }
}

/// The face of everything but a Text mark: the default family, bold.
fn plain() -> &'static str {
    static FACE: OnceLock<String> = OnceLock::new();
    FACE.get_or_init(|| TextStyle::default().face())
}

/// System fonts load once, on the first text drawn.
fn options() -> usvg::Options<'static> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let fontdb = FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone();
    let mut options = usvg::Options { fontdb, ..Default::default() };
    let first_found = usvg::FontResolver::default_fallback_selector();
    // The stock fallback takes the first face with the character, often the black and white
    // Noto Emoji: a color emoji face goes first.
    options.font_resolver.select_fallback = Box::new(move |c, used, fontdb| {
        let color = |face: &usvg::fontdb::FaceInfo| face.families.iter().any(|(name, _)| name.contains("Color Emoji") || name == "Segoe UI Emoji");
        let db: &usvg::fontdb::Database = fontdb;
        let found = db.faces().find(|face| color(face) && !used.contains(&face.id) && has_char(db, face.id, c)).map(|face| face.id);
        found.or_else(|| first_found(c, used, fontdb))
    });
    options
}

fn has_char(fontdb: &usvg::fontdb::Database, id: usvg::fontdb::ID, c: char) -> bool {
    let found = fontdb.with_face_data(id, |data, index| {
        let font = skrifa::FontRef::from_index(data, index).ok()?;
        skrifa::MetadataProvider::charmap(&font).map(c)
    });
    found.flatten().is_some()
}

fn svg(size: f32, anchor: &str, face: &str, body: &str) -> Option<usvg::Tree> {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1" {face} font-size="{size}" text-anchor="{anchor}">{body}</svg>"#);
    usvg::Tree::from_str(&svg, &options()).ok()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Bold lines, each with its baseline's start (or middle, with `middle`) in item
/// coordinates; `shadow` puts the contrast shadow of a text without a background under them.
pub(crate) fn draw(pixmap: &mut PixmapMut, at: Transform, lines: &[(Point, &str)], size: f32, color: Color, middle: bool, shadow: bool) {
    let mut body = String::new();
    let mut run = |d: f32, fill: [u8; 3], alpha: u8| {
        for (p, text) in lines {
            let _ = write!(
                body,
                r##"<text xml:space="preserve" x="{}" y="{}" fill="#{:02x}{:02x}{:02x}" fill-opacity="{}">{}</text>"##,
                p[0] + d,
                p[1] + d,
                fill[0],
                fill[1],
                fill[2],
                alpha as f32 / 255.,
                escape(text)
            );
        }
    };
    if shadow {
        run(1.5, [0; 3], 160);
    }
    run(0., [color[0], color[1], color[2]], color[3]);
    if let Some(tree) = svg(size, if middle { "middle" } else { "start" }, plain(), &body) {
        resvg::render(&tree, at, pixmap);
    }
}

/// One line's advance width, ascent and height (ascent plus descent) at `size`.
pub fn measure(text: &str, size: f32) -> [f32; 3] {
    measure_in(text, size, plain())
}

fn measure_in(text: &str, size: f32, face: &str) -> [f32; 3] {
    static SEEN: LazyLock<Mutex<HashMap<(String, u32, String), [f32; 3]>>> = LazyLock::new(Default::default);
    let key = (text.to_owned(), size.to_bits(), face.to_owned());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = seen.get(&key) {
        return *m;
    }
    fn text_box(group: &usvg::Group) -> Option<usvg::Rect> {
        group.children().iter().find_map(|n| match n {
            usvg::Node::Text(t) => Some(t.bounding_box()),
            usvg::Node::Group(g) => text_box(g),
            _ => None,
        })
    }
    let layout = |text: &str| {
        let tree = svg(size, "start", face, &format!(r#"<text xml:space="preserve" x="0" y="0">{}</text>"#, escape(text)))?;
        text_box(tree.root())
    };
    // An empty line has no box of its own; any text gives the font's ascent and height.
    let m = match layout(text) {
        Some(b) => [b.right().max(0.), -b.top(), b.height()],
        None => layout("Ag").map_or([0., size * 0.8, size * 1.3], |b| [0., -b.top(), b.height()]),
    };
    if seen.len() > 4096 {
        seen.clear();
    }
    seen.insert(key, m);
    m
}

/// A Text mark: `at` is its top-left, the first baseline `size` below it (drawAnnot). Over
/// its plate when it has a background; outlined, or else with the contrast shadow a text
/// without a plate gets.
pub(crate) fn draw_text(pixmap: &mut PixmapMut, at: Transform, origin: Point, text: &str, size: f32, color: Color, style: &TextStyle) {
    let face = style.face();
    let line = measure_in("", size, &face)[2];
    let hex = |c: Color| format!(r##"#{:02x}{:02x}{:02x}"##, c[0], c[1], c[2]);
    let mut body = String::new();
    if style.background {
        let [l, t, r, b] = text_bounds(origin, text, size, style);
        let c = style.background_color;
        let _ = write!(body, r#"<rect x="{}" y="{}" width="{}" height="{}" rx="4" fill="{}" fill-opacity="{}"/>"#, l - 6., t - 4., r - l + 12., b - t + 8., hex(c), c[3] as f32 / 255.);
    }
    let underline = if style.underline { r#" text-decoration="underline""# } else { "" };
    let mut run = |d: f32, c: Color, more: &str| {
        for (i, l) in text.split('\n').enumerate() {
            let (x, y) = (origin[0] + d, origin[1] + size + i as f32 * line + d);
            let _ = write!(body, r#"<text xml:space="preserve" x="{x}" y="{y}" fill="{}" fill-opacity="{}"{underline}{more}>{}</text>"#, hex(c), c[3] as f32 / 255., escape(l));
        }
    };
    if style.outlined {
        let o = style.outline_color;
        // shortcut: the underline is outlined with the glyphs (Qt draws it plain); draw it
        // as its own rect if that shows.
        run(0., color, &format!(r#" stroke="{}" stroke-opacity="{}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round""#, hex(o), o[3] as f32 / 255., (size / 12.).max(1.)));
    } else {
        if !style.background {
            run(1.5, [0, 0, 0, 160], "");
        }
        run(0., color, "");
    }
    if let Some(tree) = svg(size, "start", &face, &body) {
        resvg::render(&tree, at, pixmap);
    }
}

/// A Text mark's box (left, top, right, bottom), as textBoundsImg.
pub fn text_bounds(origin: Point, text: &str, size: f32, style: &TextStyle) -> [f32; 4] {
    let face = style.face();
    let [_, ascent, line] = measure_in("", size, &face);
    let width = text.split('\n').map(|l| measure_in(l, size, &face)[0]).fold(0., f32::max);
    let top = origin[1] + size - ascent;
    [origin[0], top, origin[0] + width, top + text.split('\n').count() as f32 * line]
}

fn wrap(text: &str, size: f32, width: f32) -> Vec<String> {
    wrap_at(text, size, width).into_iter().map(|(line, _)| line).collect()
}

/// The lines a callout's words wrap into, each with the byte it starts at: a paragraph's
/// first line at the paragraph, the others at their first word.
fn wrap_at(text: &str, size: f32, width: f32) -> Vec<(String, usize)> {
    let mut lines = Vec::new();
    let mut from = 0;
    for paragraph in text.split('\n') {
        let (mut line, mut start) = (String::new(), from);
        for word in paragraph.split_whitespace() {
            let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if !line.is_empty() && measure(&longer, size)[0] > width {
                lines.push((std::mem::replace(&mut line, word.to_owned()), start));
                start = word.as_ptr() as usize - text.as_ptr() as usize;
            } else {
                line = longer;
            }
        }
        lines.push((line, start));
        from += paragraph.len() + 1;
    }
    lines
}

/// Where the words of a text or a callout lie as they are drawn, line by line, to put a
/// caret between letters and to mark a stretch of them.
pub struct Layout {
    text: String,
    /// Each drawn line's first byte, left end and baseline.
    lines: Vec<(usize, f32, f32)>,
    size: f32,
    face: String,
    ascent: f32,
    height: f32,
    /// A callout draws its lines as their words joined by single spaces.
    collapse: bool,
}

impl Layout {
    pub fn of(item: &Item) -> Option<Layout> {
        let (lines, size, face, text, collapse) = match &item.shape {
            Shape::Text { at, text } => {
                let face = item.style.face();
                let [_, _, line] = measure_in("", item.size, &face);
                let mut from = 0;
                let lines = text
                    .split('\n')
                    .enumerate()
                    .map(|(i, l)| {
                        let start = from;
                        from += l.len() + 1;
                        (start, at[0], at[1] + item.size + i as f32 * line)
                    })
                    .collect();
                (lines, item.size, face, text, false)
            }
            Shape::Callout { a, b, text } => {
                let [l, t, r, btm] = callout_text_box(sorted(*a, *b), item.width);
                let font = callout_font(text, item.size, [l, t, r, btm]);
                let [_, ascent, line] = measure("", font);
                let wrapped = wrap_at(text, font, (r - l).max(1.));
                let top = (t + btm - wrapped.len() as f32 * line) / 2.;
                let lines = wrapped.iter().enumerate().map(|(i, (s, start))| (*start, (l + r - measure(s, font)[0]) / 2., top + ascent + i as f32 * line)).collect();
                (lines, font, plain().to_owned(), text, true)
            }
            _ => return None,
        };
        let [_, ascent, height] = measure_in("", size, &face);
        Some(Layout { text: text.clone(), lines, size, face, ascent, height, collapse })
    }

    /// The bytes of each line, without the break that ends it.
    pub fn lines(&self) -> Vec<std::ops::Range<usize>> {
        let starts: Vec<usize> = self.lines.iter().map(|l| l.0).collect();
        let end = |i: usize| starts.get(i + 1).map_or(self.text.len(), |&next| self.text[..next].char_indices().next_back().map_or(0, |(c, _)| c));
        (0..starts.len()).map(|i| starts[i]..end(i).max(starts[i])).collect()
    }

    /// The line holding byte `at`.
    pub fn line_of(&self, at: usize) -> usize {
        self.lines.iter().rposition(|l| l.0 <= at).unwrap_or(0)
    }

    /// The line nearest `y`.
    pub fn line_at(&self, y: f32) -> usize {
        let first = self.lines.first().map_or(0., |l| l.2 - self.ascent);
        (((y - first) / self.height).floor().max(0.) as usize).min(self.lines.len().saturating_sub(1))
    }

    /// A caret before byte `at`: its x, top and bottom.
    pub fn caret(&self, at: usize) -> [f32; 3] {
        let Some(&(start, x, baseline)) = self.lines.get(self.line_of(at)) else { return [0.; 3] };
        let before = self.text.get(start..at.max(start)).unwrap_or_default();
        let width = if self.collapse {
            let mut words = before.split_whitespace().collect::<Vec<_>>().join(" ");
            if !words.is_empty() && before.ends_with(char::is_whitespace) {
                words.push(' ');
            }
            measure_in(&words, self.size, &self.face)[0]
        } else {
            measure_in(before, self.size, &self.face)[0]
        };
        let top = baseline - self.ascent;
        [x + width, top, top + self.height]
    }
}

fn block(lines: &[String], size: f32) -> (f32, f32) {
    (lines.iter().map(|l| measure(l, size)[0]).fold(0., f32::max), lines.len() as f32 * measure("", size)[2])
}

pub fn callout_tail_height(height: f32) -> f32 {
    (height * 0.25).clamp(10., 42.)
}

fn callout_pad(width: f32) -> f32 {
    10. + width / 2.
}

/// calloutTextRect: the bubble's body inset by the stroke and some room.
fn callout_text_box([l, t, r, b]: [f32; 4], width: f32) -> [f32; 4] {
    let pad = callout_pad(width).min((r - l).min(b - t) / 3.);
    [l + pad, t + pad, r - pad, b - pad]
}

fn sorted(a: Point, b: Point) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
}

/// drawCalloutText: the words wrapped and centred in the bubble, the font shrunk (to 8 px
/// at the least) when the bubble was made smaller than its words.
pub(crate) fn draw_callout_text(pixmap: &mut PixmapMut, at: Transform, item: &Item) {
    let Shape::Callout { a, b, text } = &item.shape else { return };
    let size = item.size;
    let [l, t, r, btm] = callout_text_box(sorted(*a, *b), item.width);
    if text.trim().is_empty() || r - l < 8. || btm - t < 8. {
        return;
    }
    let font = callout_font(text, size, [l, t, r, btm]);
    let lines = wrap(text, font, r - l);
    let [_, ascent, line] = measure("", font);
    let top = (t + btm - lines.len() as f32 * line) / 2.;
    let placed: Vec<(Point, &str)> = lines.iter().enumerate().map(|(i, s)| ([(l + r) / 2., top + ascent + i as f32 * line], s.as_str())).collect();
    draw(pixmap, at, &placed, font, item.color, true, !item.fill);
}

/// The size a callout's words are drawn at in its text box: theirs, shrunk to 8 px at the
/// least when they do not fit.
fn callout_font(text: &str, size: f32, [l, t, r, btm]: [f32; 4]) -> f32 {
    let (mut px, mut font) = (size.max(8.), 8.);
    for _ in 0..6 {
        font = px.floor().max(8.);
        let need = block(&wrap(text, font, r - l), font);
        let fit = ((r - l) / need.0.max(1.)).min((btm - t) / need.1.max(1.));
        if fit >= 1. || px <= 8. {
            break;
        }
        px = (px * fit.max(0.5)).max(8.);
    }
    font
}

/// placeCalloutAt: the empty bubble a click gives, above the click so its tail's tip is
/// about on it, pushed inside `bounds` (left, top, right, bottom) when it fits there.
pub fn callout_at(p: Point, width: f32, size: f32, bounds: [f32; 4]) -> (Point, Point) {
    let (w, h) = (CALLOUT_MIN_TEXT + 2. * callout_pad(width), (size * 2.6).max(64.));
    let keep = |v: f32, len: f32, lo: f32, hi: f32| if len <= hi - lo { v.min(hi - len).max(lo) } else { v };
    let (x, y) = (keep(p[0], w, bounds[0], bounds[2]), keep(p[1] - callout_tail_height(h) - h, h, bounds[1], bounds[3]));
    ([x, y], [x + w, y + h])
}

/// calloutFittedRect: grows a callout around its words when they do not fit, into a block
/// of about 2.5:1. Only ever grows, up and to the right, so the tail stays on its target.
pub fn fit_callout(item: &mut Item, bounds: [f32; 4]) {
    let (width, size) = (item.width, &item.size);
    let Shape::Callout { a, b, text } = &mut item.shape else { return };
    let [l, t, r, btm] = sorted(*a, *b);
    (*a, *b) = ([l, t], [r, btm]);
    if text.trim().is_empty() {
        return;
    }
    let inner = callout_text_box([l, t, r, btm], width);
    let (box_w, box_h) = (inner[2] - inner[0], inner[3] - inner[1]);
    let need = block(&wrap(text, *size, box_w.max(1.)), *size);
    if need.0 <= box_w && need.1 <= box_h {
        return;
    }
    let (full_w, full_h) = (bounds[2] - bounds[0], bounds[3] - bounds[1]);
    let long = measure(&text.replace('\n', " "), *size)[0] * measure("", *size)[2];
    let wrap_w = box_w.max((2.5 * long).max(1.).sqrt()).min(box_w.max(full_w * 0.7));
    let need = block(&wrap(text, *size, wrap_w), *size);
    let pad = 2. * callout_pad(width);
    let (w, h) = ((r - l).max(need.0 + pad).min(full_w), (btm - t).max(need.1 + pad).min(full_h));
    let left = if l + w > bounds[2] { bounds[2] - w } else { l };
    let top = (btm - h).max(bounds[1]);
    (*a, *b) = ([left, top], [left + w, top + h]);
}

#[cfg(test)]
mod emoji_tests {
    use super::*;

    #[test]
    fn an_emoji_takes_the_color_face_where_one_is_installed() {
        let fonts = options().fontdb;
        if !fonts.faces().any(|f| f.families.iter().any(|(name, _)| name.contains("Color Emoji"))) {
            return;
        }
        let mut pixmap = resvg::tiny_skia::Pixmap::new(80, 60).unwrap();
        draw_text(&mut pixmap.as_mut(), Transform::identity(), [4., 4.], "\u{1F600}", 32., [0, 0, 0, 255], &TextStyle::default());
        // Black text with a black shadow: only the emoji's own colors are not gray.
        let colored = pixmap.pixels().iter().filter(|p| p.alpha() > 200 && p.red().abs_diff(p.blue()) > 60).count();
        assert!(colored > 100, "{colored} colored pixels");
    }
}
