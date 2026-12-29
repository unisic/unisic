//! The Sticker tool's art and its library (StickerPopup): the mouse pointer and every
//! emoji, one Unicode group at a time or all of them through the search, in the skin tone
//! picked under the grid.
//! The art is Twemoji's (assets/stickers, CC BY 4.0), the same on every machine.

use gpui::{AnyElement, App, FontWeight, IntoElement, RenderImage, img, KeyDownEvent, MouseButton, ScrollStrategy, SharedString, UniformListScrollHandle, Window, deferred, div, prelude::*, px, uniform_list};
use resvg::tiny_skia as sk;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use unisic_annotate::{Item, Picture, Shape, TextStyle, composite};
use unisic_i18n::{arg, tr};
use unisic_kit::{anim::*, input::text_field, kit::*, theme::*};
use unisic_tools::draw::Drawing;

/// The sticker key of the mouse pointer; every other key is the emoji itself.
pub const POINTER: &str = "pointer";
/// The quick row before anything has been picked from the library: pointing hands,
/// verdicts and attention marks, what a screenshot gets stamped with.
pub const TONE_NAMES: [&str; 6] = ["No skin tone", "Light skin tone", "Medium-light skin tone", "Medium skin tone", "Medium-dark skin tone", "Dark skin tone"];
const COLUMNS: usize = 9;
const CELL: f32 = 44.;
const ROWS: f32 = 7.;
const EMOJI_FONTS: &str = "Noto Color Emoji, Segoe UI Emoji, Apple Color Emoji";

/// stickerCatalog: the emoji in Unicode's order.
pub struct Catalog {
    pub groups: Vec<String>,
    pub emoji: Vec<String>,
    /// Each one's index into `groups`.
    pub group: Vec<usize>,
    /// Each one's five skin tones, empty when it has none.
    pub tones: Vec<Vec<String>>,
    pub names: Vec<String>,
    /// Name and search words, lower case.
    search: Vec<String>,
}

/// The names and search words in each language but English, as the CLDR has them.
const NAMES: [(&str, &str); 7] = [
    ("de", include_str!("../../assets/stickers/names.de.json")),
    ("es", include_str!("../../assets/stickers/names.es.json")),
    ("fr", include_str!("../../assets/stickers/names.fr.json")),
    ("it", include_str!("../../assets/stickers/names.it.json")),
    ("pl", include_str!("../../assets/stickers/names.pl.json")),
    ("ru", include_str!("../../assets/stickers/names.ru.json")),
    ("zh_CN", include_str!("../../assets/stickers/names.zh_CN.json")),
];

/// The catalogue in the interface's language.
pub fn catalog() -> &'static Catalog {
    catalog_in(unisic_i18n::language())
}

/// Each language's catalogue is read on its first use and held for the run.
fn catalog_in(code: &str) -> &'static Catalog {
    static CATALOGS: [OnceLock<Catalog>; NAMES.len() + 1] = [const { OnceLock::new() }; NAMES.len() + 1];
    let own = NAMES.iter().position(|(c, _)| *c == code);
    let read = || Catalog::parse(include_str!("../../assets/stickers/catalog.json"), include_str!("../../assets/stickers/names.en.json"), own.map(|i| NAMES[i].1));
    CATALOGS[own.map_or(0, |i| i + 1)].get_or_init(read)
}

impl Catalog {
    /// `own` is the names in a language other than English: they are the ones shown, and the
    /// search finds the English words besides.
    fn parse(catalog: &str, english: &str, own: Option<&str>) -> Catalog {
        use serde_json::Value;
        let json = |text: &str| serde_json::from_str::<Value>(text).unwrap_or_default();
        let c = json(catalog);
        let strings = |v: &Value| v.as_array().map(|a| a.iter().map(|s| s.as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>()).unwrap_or_default();
        let entries = c["emoji"].as_array().cloned().unwrap_or_default();
        let read = |text: &str| {
            let n = json(text);
            [strings(&n["names"]), strings(&n["keywords"])].map(|mut list| {
                list.resize(entries.len(), String::new());
                list
            })
        };
        let [mut names, mut words] = read(english);
        if let Some(own) = own {
            let [own_names, own_words] = read(own);
            // The CLDR leaves the odd one unnamed in a language.
            names = own_names.into_iter().zip(names).map(|(own, english)| if own.is_empty() { english } else { own }).collect();
            words = own_words.iter().zip(&words).map(|(own, english)| format!("{own} {english}")).collect();
        }
        Catalog {
            groups: strings(&c["groups"]),
            emoji: entries.iter().map(|e| e[0].as_str().unwrap_or_default().to_owned()).collect(),
            group: entries.iter().map(|e| e[1].as_u64().unwrap_or(0) as usize).collect(),
            tones: entries.iter().map(|e| strings(&e[2])).collect(),
            search: names.iter().zip(&words).map(|(n, w)| format!("{n} {w}").to_lowercase()).collect(),
            names,
        }
    }

    /// The entry that is `sticker`, in any tone.
    pub fn index_of(&self, sticker: &str) -> Option<usize> {
        (0..self.emoji.len()).find(|&i| self.emoji[i] == sticker || self.tones[i].iter().any(|t| t == sticker))
    }

    pub fn sticker_at(&self, i: usize, tone: usize) -> &str {
        match self.tones[i].get(tone.wrapping_sub(1)) {
            Some(toned) => toned,
            None => &self.emoji[i],
        }
    }

    /// The grid's entries: one group, or with a query every entry where each of its words
    /// starts a word of the name or the search words. A word start, not anywhere: "cat"
    /// left alone would bring "education" too.
    pub fn shown(&self, query: &str, category: usize) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return (0..self.emoji.len()).filter(|&i| self.group[i] == category).collect();
        }
        let words: Vec<String> = query.split_whitespace().map(|w| format!(" {w}")).collect();
        (0..self.emoji.len()).filter(|&i| words.iter().all(|w| format!(" {}", self.search[i]).contains(w.as_str()))).collect()
    }
}

pub fn group_name(group: &str) -> &'static str {
    match group {
        "Smileys & Emotion" => tr("Smileys"),
        "People & Body" => tr("People"),
        "Animals & Nature" => tr("Nature"),
        "Food & Drink" => tr("Food"),
        "Travel & Places" => tr("Travel"),
        "Activities" => tr("Activities"),
        "Objects" => tr("Objects"),
        "Symbols" => tr("Symbols"),
        _ => tr("Flags"),
    }
}

/// kStickerRaster: the side a sticker is drawn at, and with 3/4 of it a fallback glyph's font size.
const RASTER: u32 = 256;

/// stickerArtPath: the emoji's Twemoji drawing as SVG, None when Twemoji has none. The file
/// is named by the code points in hex; Twemoji keeps U+FE0F in most U+200D sequences and
/// drops it elsewhere, so both names are tried.
fn art(sticker: &str) -> Option<&'static str> {
    // Every drawing, about 8.5 MB, unpacked on the first use and held for the run.
    static ART: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
        let mut all = String::new();
        let packed: &[u8] = include_bytes!("../../assets/stickers/twemoji.gz");
        if std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(packed), &mut all).is_err() {
            return HashMap::new();
        }
        // name NUL svg NUL, and so on.
        // Boxed first: the string grew to 16 MiB, and a leaked one keeps its spare room.
        let mut parts = Box::leak(all.into_boxed_str()).split('\0');
        std::iter::from_fn(|| Some((parts.next()?, parts.next()?))).collect()
    });
    let name = |keep: bool| sticker.chars().filter(|&c| keep || c != '\u{FE0F}').map(|c| format!("{:x}", c as u32)).collect::<Vec<_>>().join("-");
    ART.get(name(true).as_str()).or_else(|| ART.get(name(false).as_str())).copied()
}

/// The drawing on a transparent square of `side` pixels, straight alpha.
fn drawn(svg: &str, side: u32) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).ok()?;
    let mut pixmap = sk::Pixmap::new(side, side)?;
    let size = tree.size();
    resvg::render(&tree, sk::Transform::from_scale(side as f32 / size.width(), side as f32 / size.height()), &mut pixmap.as_mut());
    Some(straight(&pixmap))
}

fn straight(pixmap: &sk::Pixmap) -> Vec<u8> {
    pixmap.pixels().iter().map(|p| p.demultiply()).flat_map(|c| [c.red(), c.green(), c.blue(), c.alpha()]).collect()
}

thread_local!(static CELLS: RefCell<HashMap<String, Arc<RenderImage>>> = RefCell::default());

/// A cell's picture of `sticker`, twice the drawn size so it is sharp on a 2x screen; None
/// when it has no art and the font draws it.
pub(super) fn cell_art(sticker: &str, window: &mut Window) -> Option<Arc<RenderImage>> {
    CELLS.with_borrow_mut(|cells| {
        if let Some(image) = cells.get(sticker) {
            return Some(image.clone());
        }
        let mut rgba = drawn(art(sticker)?, 56)?;
        // gpui's frames are BGRA.
        rgba.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        let image = Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::from_raw(56, 56, rgba)?)]));
        // A walk through every group in every tone would hold them all: start over.
        if cells.len() >= 512 {
            for (_, old) in cells.drain() {
                let _ = window.drop_image(old);
            }
        }
        cells.insert(sticker.to_owned(), image.clone());
        Some(image)
    })
}

/// stickerImage: the sticker's pixels cropped to its ink, None when nothing draws it (no
/// art and no font has it). The last one is kept, so stamping it again shares its pixels.
pub fn picture(sticker: &str) -> Option<Arc<Picture>> {
    static LAST: Mutex<Option<(String, Option<Arc<Picture>>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((key, picture)) = &*last
        && key == sticker
    {
        return picture.clone();
    }
    let (w, h, rgba) = match art(sticker).and_then(|svg| drawn(svg, RASTER)) {
        _ if sticker == POINTER => themed_pointer().unwrap_or_else(pointer),
        Some(rgba) => (RASTER, RASTER, rgba),
        None => glyph(sticker),
    };
    let picture = cropped(w, h, &rgba).map(Arc::new);
    *last = Some((sticker.to_owned(), picture.clone()));
    picture
}

/// Makes `sticker` what the Sticker tool stamps; false when nothing can draw it.
pub fn choose(drawing: &mut Drawing, sticker: &str) -> bool {
    drawing.sticker = picture(sticker).map(|p| (p, sticker == POINTER));
    drawing.sticker.is_some()
}

/// The desktop's own arrow: the largest "default" of its Xcursor theme (XCURSOR_THEME, else
/// Plasma's cursorTheme), scaled up to the sticker side. None without one.
fn themed_pointer() -> Option<(u32, u32, Vec<u8>)> {
    let name = std::env::var("XCURSOR_THEME").ok().filter(|t| !t.is_empty()).or_else(|| {
        let rc = std::fs::read_to_string(dirs::config_dir()?.join("kcminputrc")).ok()?;
        rc.lines().find_map(|l| l.trim().strip_prefix("cursorTheme=")).map(str::to_owned).filter(|t| !t.is_empty())
    });
    let theme = xcursor::CursorTheme::load(name.as_deref().unwrap_or("default"));
    let path = theme.load_icon("default").or_else(|| theme.load_icon("left_ptr"))?;
    // A cursor file is a few hundred KB; a larger one is not a cursor.
    let bytes = std::fs::read(&path).ok().filter(|b| b.len() < 16 << 20)?;
    let largest = xcursor::parser::parse_xcursor(&bytes)?.into_iter().max_by_key(|i| i.width * i.height)?;
    let image = image::RgbaImage::from_raw(largest.width, largest.height, largest.pixels_rgba)?;
    // To its ink first, so the arrow, not the file's margin, fills the side.
    let [l, t, r, b] = ink(largest.width, largest.height, image.as_raw())?;
    let (iw, ih) = (r - l + 1, b - t + 1);
    let image = image::imageops::crop_imm(&image, l, t, iw, ih).to_image();
    let fit = RASTER as f32 / iw.max(ih) as f32;
    let (w, h) = (((iw as f32 * fit).round() as u32).max(1), ((ih as f32 * fit).round() as u32).max(1));
    let image = image::imageops::resize(&image, w, h, image::imageops::FilterType::CatmullRom);
    Some((w, h, image.into_raw()))
}

/// CursorOverlayPainter::drawVectorPointer, its tip near the top-left corner: white, a
/// black edge, and a shadow so it shows on a white document.
fn pointer() -> (u32, u32, Vec<u8>) {
    const PATH: [[f32; 2]; 7] = [[0., 0.], [0., 16.5], [4.2, 12.6], [6.9, 18.6], [9.6, 17.4], [6.9, 11.6], [12.3, 11.4]];
    let mut pixmap = sk::Pixmap::new(RASTER, RASTER).expect("a fixed, non-zero size");
    let mut b = sk::PathBuilder::new();
    b.move_to(PATH[0][0], PATH[0][1]);
    for p in &PATH[1..] {
        b.line_to(p[0], p[1]);
    }
    b.close();
    if let Some(path) = b.finish() {
        // The path is 12.3 x 18.6 units plus its shadow and pen.
        let s = RASTER as f32 / 20.;
        let at = sk::Transform::from_scale(s, s).pre_translate(0.8, 0.8);
        let paint = |r, g, b, a| {
            let mut p = sk::Paint::default();
            p.set_color_rgba8(r, g, b, a);
            p
        };
        pixmap.fill_path(&path, &paint(0, 0, 0, 60), sk::FillRule::Winding, at.pre_translate(0.9, 1.2), None);
        pixmap.fill_path(&path, &paint(255, 255, 255, 255), sk::FillRule::Winding, at, None);
        // Qt's default pen: bevel joins.
        let stroke = sk::Stroke { width: 1.4, line_join: sk::LineJoin::Bevel, ..Default::default() };
        pixmap.stroke_path(&path, &paint(0, 0, 0, 255), &stroke, at, None);
    }
    (RASTER, RASTER, straight(&pixmap))
}

/// A sticker without art, as a line of text in the emoji font: a colour font ignores the
/// black, a monochrome fallback glyph is drawn in it.
fn glyph(sticker: &str) -> (u32, u32, Vec<u8>) {
    let size = (RASTER * 3 / 4) as f32;
    // Room for a glyph wider than its font size, and for the ascent above it.
    let (w, h, pad) = (RASTER * 2, RASTER * 2, 64.);
    let mut item = Item::new(Shape::Text { at: [pad, pad], text: sticker.to_owned() }, [0, 0, 0, 255], 1.);
    item.size = size;
    // A clear plate: a text without one gets a contrast shadow, which is not the emoji's.
    item.style = TextStyle { family: EMOJI_FONTS.into(), bold: false, background: true, background_color: [0; 4], ..Default::default() };
    let mut rgba = vec![0; (w * h * 4) as usize];
    composite(&mut rgba, w, h, [0., 0.], [&item]);
    (w, h, rgba)
}

/// opaqueBounds and the copy of them: the sticker's box (its handles, its hit area) is the sticker.
fn cropped(w: u32, h: u32, rgba: &[u8]) -> Option<Picture> {
    let [left, top, right, bottom] = ink(w, h, rgba)?;
    let rows = (top..=bottom).flat_map(|y| &rgba[((y * w + left) * 4) as usize..((y * w + right + 1) * 4) as usize]);
    Picture::new(right - left + 1, bottom - top + 1, rows.copied().collect())
}

/// The box of the pixels that are not clear, inclusive; None when all are.
fn ink(w: u32, h: u32, rgba: &[u8]) -> Option<[u32; 4]> {
    let inked = |x: u32, y: u32| rgba[((y * w + x) * 4 + 3) as usize] != 0;
    let top = (0..h).find(|&y| (0..w).any(|x| inked(x, y)))?;
    let bottom = (top..h).rev().find(|&y| (0..w).any(|x| inked(x, y)))?;
    let left = (0..w).find(|&x| (top..=bottom).any(|y| inked(x, y)))?;
    let right = (left..w).rev().find(|&x| (top..=bottom).any(|y| inked(x, y)))?;
    Some([left, top, right, bottom])
}

/// The open library.
pub struct Library {
    pub category: usize,
    pub query: String,
    /// The cell Return picks, an index into what is shown.
    pub current: usize,
    /// The grid holds the keys, not the search field: the arrows walk the cells.
    pub grid: bool,
    /// Changes when the search field is to start empty again.
    field: usize,
    scroll: UniformListScrollHandle,
    /// stickerTone, an index into TONE_NAMES.
    pub tone: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StickerEvent {
    Close,
    Group(usize),
    Query(String),
    Tone(usize),
    /// A step of the current cell, in cells.
    Move(isize),
    /// The keys go to the grid (Down from the search field) or back to the field (a click on it).
    Grid(bool),
    /// A cell of what is shown; None is the current one.
    Pick(Option<usize>),
}

impl Library {
    /// openFor: on the group that holds `sticker` (in any tone), with it current.
    pub fn open_for(sticker: &str, tone: usize) -> Library {
        static OPENED: Mutex<usize> = Mutex::new(0);
        let field = OPENED.lock().map_or(0, |mut n| {
            *n += 1000;
            *n
        });
        let at = catalog().index_of(sticker);
        let category = at.map_or(0, |i| catalog().group[i]);
        let current = at.and_then(|i| catalog().shown("", category).iter().position(|&s| s == i)).unwrap_or(0);
        let library = Library { category, query: String::new(), current, grid: false, field, scroll: UniformListScrollHandle::new(), tone: tone.min(5) };
        library.scroll.scroll_to_item(current / COLUMNS, ScrollStrategy::Center);
        library
    }

    pub fn shown(&self) -> Vec<usize> {
        catalog().shown(&self.query, self.category)
    }

    /// Applies `event`. A pick returns the sticker: the window then closes the library,
    /// adds it to the quick row. `Close` is the window's to act on.
    pub fn handle(&mut self, event: &StickerEvent) -> Option<String> {
        match event {
            StickerEvent::Close => {}
            StickerEvent::Group(g) => {
                (self.category, self.current, self.field) = (*g, 0, self.field + 1);
                self.query.clear();
            }
            StickerEvent::Query(q) => {
                // The group chip's click empties the field, which reports that too.
                if q.trim() != self.query.trim() {
                    self.current = 0;
                }
                self.query = q.clone();
            }
            StickerEvent::Tone(t) => self.tone = (*t).min(5),
            StickerEvent::Grid(on) => self.grid = *on,
            StickerEvent::Move(by) => {
                let count = self.shown().len() as isize;
                let to = self.current as isize + by;
                if (0..count).contains(&to) {
                    self.current = to as usize;
                }
            }
            StickerEvent::Pick(cell) => return self.shown().get(cell.unwrap_or(self.current)).map(|&i| catalog().sticker_at(i, self.tone).to_owned()),
        }
        if !matches!(event, StickerEvent::Tone(_) | StickerEvent::Close | StickerEvent::Grid(_)) {
            self.scroll.scroll_to_item(self.current / COLUMNS, if matches!(event, StickerEvent::Move(_)) { ScrollStrategy::Nearest } else { ScrollStrategy::Top });
        }
        None
    }
}

type On = Rc<dyn Fn(StickerEvent, &mut Window, &mut App)>;

/// ToolChip with a sticker for its icon.
fn chip(id: (&'static str, usize), sticker: &str, label: SharedString, side: f32, art: f32, active: bool, ring: bool, event: StickerEvent, on: &On, window: &mut Window) -> impl IntoElement + use<> {
    let (on, tip) = (on.clone(), label.clone());
    let picture = cell_art(sticker, window);
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .size(px(side))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_M))
        .border_1()
        .border_color(if ring { rgb(ACCENT) } else { clear(rgb(ACCENT)) })
        .cursor_pointer()
        // No art: the emoji font draws it, as the canvas would.
        .text_size(px(art * 0.85))
        .line_height(px(side - 2.))
        .map(|d| match picture {
            Some(picture) => d.child(img(picture).size(px(art))),
            None => d.child(sticker.to_owned()),
        })
        .on_click(move |_, window, cx| on(event.clone(), window, cx))
        .fade(id, f32::from(u8::from(active)), ANIM_FAST, move |d, t, h| {
            // The kit's tip is laid out for a 40 px chip; the tone chips go without.
            d.bg(state_bg(t, h, rgb(ACCENT), alpha(ACCENT, 0.18))).when(h > 0. && side == 40., |d| d.child(hover_tip(tip, h)))
        })
        .pressed(0.1)
}

/// UFilterChip.
fn filter_chip(ix: usize, text: &'static str, checked: bool, on: &On) -> impl IntoElement + use<> {
    let on = on.clone();
    txt(FONT_S)
        .id(("sticker-group", ix))
        .role(gpui::Role::Button)
        .aria_label(text)
        .h(px(28.))
        .px(px(11.))
        .flex()
        .flex_none()
        .items_center()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if checked { rgb(TEXT_ON_ACCENT) } else { TEXT_SECONDARY.rgba() })
        .child(text)
        .on_click(move |_, window, cx| on(StickerEvent::Group(ix), window, cx))
        .fade(("sticker-group", ix), f32::from(u8::from(checked)), ANIM_FAST, |d, t, h| {
            d.bg(mix(mix(rgb(SURFACE), rgb(SURFACE_HI), h), rgb(ACCENT), t)).border_color(mix(DIVIDER, rgb(ACCENT), t))
        })
}

/// The library over everything else, as the last child of the window's root. `selected` is
/// the sticker the tool holds.
pub fn render(library: &Library, selected: &str, window: &mut Window, on: impl Fn(StickerEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    let on: On = Rc::new(on);
    let c = catalog();
    let view = window.viewport_size();
    let tone = library.tone;
    let shown = Rc::new(library.shown());
    let searching = !library.query.trim().is_empty();
    let width = COLUMNS as f32 * CELL;

    let (typed, clicked) = (on.clone(), on.clone());
    let search = text_field(("sticker-search", library.field), "", tr("Search stickers…"), "line-search")
        .w(px(width))
        .autofocus()
        .on_change(move |text, window, cx| typed(StickerEvent::Query(text.to_owned()), window, cx));
    let search = div().on_mouse_down(MouseButton::Left, move |_, window, cx| clicked(StickerEvent::Grid(false), window, cx)).child(search);
    let tabs = div().w(px(width)).flex().flex_wrap().gap(px(6.)).children(
        c.groups.iter().enumerate().map(|(i, g)| filter_chip(i, group_name(g), !searching && library.category == i, &on)),
    );

    let (cells, current, held, cell_on) = (shown.clone(), library.current, SharedString::from(selected.to_owned()), on.clone());
    let list = uniform_list("sticker-grid", shown.len().div_ceil(COLUMNS), move |range, window, _| {
        range
            .map(|row| {
                div().h(px(CELL)).flex().children((row * COLUMNS..((row + 1) * COLUMNS).min(cells.len())).map(|cell| {
                    let i = cells[cell];
                    let sticker = c.sticker_at(i, tone);
                    let active = *sticker == *held;
                    // The id is the entry, so a chip's fade does not pass to another on a new page.
                    div().size(px(CELL)).flex_none().child(chip(("sticker", i), sticker, c.names[i].clone().into(), 40., 28., active, cell == current, StickerEvent::Pick(Some(cell)), &cell_on, window))
                }))
            })
            .collect()
    })
    .track_scroll(&library.scroll)
    .size_full();
    let none = (shown.is_empty() && searching)
        .then(|| div().absolute().inset_0().flex().items_center().justify_center().child(txt(FONT_S).text_color(TEXT_SECONDARY).child(arg(tr("No sticker matches \"%1\""), &[&library.query.trim()]))));
    // Fixed, so a short group or search never resizes the popup; a short window squeezes it.
    let grid = div().relative().w(px(width)).h(px(ROWS * CELL)).min_h(px(CELL)).flex_shrink(1.).child(list).children(none);

    let hand = c.index_of("✋");
    let tones = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .child(txt(FONT_S).pr(px(SPACING_S)).text_color(TEXT_SECONDARY).child(tr("Skin tone")))
        .children(hand.into_iter().flat_map(|hand| (0..6).map(move |t| (hand, t))).map(|(hand, t)| chip(("sticker-tone", t), c.sticker_at(hand, t), tr(TONE_NAMES[t]).into(), 32., 20., tone == t, false, StickerEvent::Tone(t), &on, window)).collect::<Vec<_>>());

    let (close, keys, walk, walking) = (on.clone(), on.clone(), on.clone(), library.grid);
    let card = div()
        .id("sticker-library")
        .role(gpui::Role::Group)
        .aria_label(tr("Stickers"))
        .occlude()
        .max_h(view.height - px(16.))
        .p(px(SPACING_L - 1.))
        .flex()
        .flex_col()
        .gap(px(SPACING_M))
        .rounded(px(RADIUS_L))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
        // In the search field Return picks the current cell and Down walks into the grid.
        .on_key_down(move |e: &KeyDownEvent, window, cx| {
            let event = match e.keystroke.key.as_str() {
                "enter" => StickerEvent::Pick(None),
                "down" => StickerEvent::Grid(true),
                "escape" => StickerEvent::Close,
                _ => return,
            };
            cx.stop_propagation();
            keys(event, window, cx);
        })
        // In the grid the arrows walk the cells and Space or Return picks; the field, which
        // keeps the focus, gets no key.
        .when(walking, |d| {
            d.capture_key_down(move |e: &KeyDownEvent, window, cx| {
                let event = match e.keystroke.key.as_str() {
                    "left" => StickerEvent::Move(-1),
                    "right" => StickerEvent::Move(1),
                    "up" => StickerEvent::Move(-(COLUMNS as isize)),
                    "down" => StickerEvent::Move(COLUMNS as isize),
                    "space" | "enter" => StickerEvent::Pick(None),
                    "escape" => StickerEvent::Close,
                    "tab" => return,
                    _ => return cx.stop_propagation(),
                };
                cx.stop_propagation();
                walk(event, window, cx);
            })
        })
        .child(search)
        .child(tabs)
        .child(grid)
        .child(tones);
    deferred(
        div()
            .id("sticker-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(MEDIA_BASE, 0.25))
            .on_any_mouse_down(move |_, window, cx| close(StickerEvent::Close, window, cx))
            .child(card),
    )
    .with_priority(2)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_holds_every_emoji_with_its_group_tones_and_name() {
        let c = catalog();
        assert_eq!((c.emoji.len(), c.groups.len()), (1914, 9));
        assert!(c.group.len() == 1914 && c.tones.len() == 1914 && c.names.len() == 1914 && c.search.len() == 1914);
        assert_eq!(c.groups.iter().map(|g| group_name(g)).collect::<Vec<_>>(), ["Smileys", "People", "Nature", "Food", "Travel", "Activities", "Objects", "Symbols", "Flags"]);
        assert_eq!((c.emoji[0].as_str(), c.group[0], c.names[0].as_str()), ("😀", 0, "grinning face"));
        assert!(c.tones[0].is_empty());
        let hand = c.index_of("✋").unwrap();
        assert_eq!((c.tones[hand].len(), c.sticker_at(hand, 0), c.sticker_at(hand, 2)), (5, "✋", "✋🏼"));
        // A toned one is found as its entry, and one without tones ignores the tone.
        assert_eq!((c.index_of("✋🏿"), c.sticker_at(0, 3), c.index_of("x")), (Some(hand), "😀", None));
        // Every default of the quick row is in it, so the library opens on its group.
        assert!(unisic_tools::presets::quick_stickers().iter().all(|s| c.index_of(s).is_some()));
    }

    #[test]
    fn a_search_word_must_start_a_word_of_the_name_or_keywords() {
        let c = catalog();
        let names = |q: &str| c.shown(q, 0).iter().map(|&i| c.names[i].as_str()).collect::<Vec<_>>();
        // No query: the group, in Unicode's order.
        assert_eq!(c.shown("  ", 8).len(), c.group.iter().filter(|&&g| g == 8).count());
        assert_eq!(c.shown("", 0)[0], 0);
        let cats = names("cat");
        assert!(cats.contains(&"cat face") && cats.contains(&"cat"));
        // Mid-word is no match: "at" is inside "cat" but starts no word of it.
        assert!(!names("at").contains(&"cat face"));
        // Every word has to match, in any order and case, whatever the group.
        assert_eq!(names("FACE grin big"), ["grinning face with big eyes"]);
        assert_eq!(names("big  grin fa"), ["grinning face with big eyes"]);
        assert!(names("grinning zzz").is_empty());
        // A search word that is not in the name.
        assert!(names("yay").contains(&"grinning face with big eyes"));
    }

    #[test]
    fn stickers_are_named_and_found_in_the_interface_language() {
        let c = catalog_in("pl");
        let found = |q: &str| c.shown(q, 0).iter().map(|&i| c.names[i].as_str()).collect::<Vec<_>>();
        let cat = c.index_of("🐱").unwrap();
        assert_eq!(c.names[cat], "głowa kota");
        assert!(c.shown("głowa kot", 0).contains(&cat));
        // A word start, not anywhere, and the English search words find it too.
        assert!(!found("łowa").contains(&"głowa kota"));
        assert!(c.shown("cat", 0).contains(&cat));
        for code in unisic_i18n::LANGUAGES {
            let c = catalog_in(code);
            assert!(c.names.len() == 1914 && c.names.iter().all(|n| !n.is_empty()) && c.search.len() == 1914, "{code}");
            assert_eq!(c.names == catalog_in("en").names, code == "en", "{code} has names of its own");
        }
        // One without a name in a language keeps the English one.
        let gap = Catalog::parse(r#"{"emoji":[["a",0],["b",0]]}"#, r#"{"names":["one","two"],"keywords":["x","y"]}"#, Some(r#"{"names":["jeden",""],"keywords":["Z",""]}"#));
        assert_eq!((gap.names, gap.search), (vec!["jeden".to_owned(), "two".into()], vec!["jeden z x".to_owned(), "two  y".into()]));
    }

    #[test]
    fn the_library_s_labels_are_translated() {
        assert!(TONE_NAMES.iter().all(|name| unisic_i18n::known("", "", name)));
    }

    #[test]
    fn the_library_opens_on_the_stickers_group_and_walks_it() {
        let c = catalog();
        let mut l = Library::open_for("✋🏽", 0);
        assert_eq!((c.groups[l.category].as_str(), c.emoji[l.shown()[l.current]].as_str()), ("People & Body", "✋"));
        assert_eq!(Library::open_for(POINTER, 0).category, 0);
        let at = l.current as isize;
        assert_eq!(l.handle(&StickerEvent::Move(9)), None);
        assert_eq!(l.current as isize, at + 9);
        l.handle(&StickerEvent::Move(-100));
        assert_eq!(l.current as isize, at + 9, "no step off the grid");
        assert!(!l.grid);
        l.handle(&StickerEvent::Grid(true));
        assert_eq!((l.grid, l.current as isize), (true, at + 9), "Down from the field moves no cell");
        l.handle(&StickerEvent::Query("grinning face with big".into()));
        assert_eq!((l.current, l.shown().len()), (0, 1));
        assert_eq!(l.handle(&StickerEvent::Pick(None)).as_deref(), Some("😃"));
        assert_eq!(l.handle(&StickerEvent::Pick(Some(5))), None, "no such cell");
        let field = l.field;
        l.handle(&StickerEvent::Group(2));
        assert!(l.query.is_empty() && l.category == 2 && l.field != field, "a group empties the search");
        assert_eq!(l.handle(&StickerEvent::Pick(Some(0))).as_deref(), Some(c.emoji[c.shown("", 2)[0]].as_str()));
    }

    #[test]
    fn the_library_picks_in_the_saved_tone() {
        let mut l = Library::open_for("✋", 2);
        assert_eq!(l.handle(&StickerEvent::Pick(None)).as_deref(), Some("✋🏼"));
        l.handle(&StickerEvent::Tone(9));
        assert_eq!(l.tone, 5);
    }

    #[test]
    fn stickers_are_cropped_to_their_ink_and_kept() {
        // The pointer: 12.3 x 18.6 units and its pen and shadow at 12.8 px a unit.
        let (w, h, rgba) = pointer();
        let (w, h) = cropped(w, h, &rgba).unwrap().size();
        assert!((168..=180).contains(&w) && (248..=256).contains(&h), "{w}x{h}");
        let p = picture(POINTER).unwrap();
        assert!(Arc::ptr_eq(&p, &picture(POINTER).unwrap()), "the same sticker shares its pixels");
        let mut d = Drawing::default();
        assert!(choose(&mut d, POINTER) && d.sticker.as_ref().is_some_and(|s| s.1), "the pointer stamps tip first");
        // An emoji fills its square but for the art's own margin, and takes the slot.
        assert_eq!(picture("😀").unwrap().size(), (256, 256));
        assert!(choose(&mut d, "😀") && d.sticker.as_ref().is_some_and(|s| !s.1));
        assert!(!Arc::ptr_eq(&p, &picture(POINTER).unwrap()), "another sticker took the slot");
        let (w, h) = picture("✋🏽").unwrap().size();
        assert!(w < h && h > 240, "a hand is taller than wide: {w}x{h}");
        assert!(!choose(&mut d, "") && d.sticker.is_none(), "nothing draws an empty sticker");
        assert!(cropped(2, 2, &[0; 16]).is_none(), "nothing drawn, no sticker");
        let dot = cropped(3, 2, &[0, 0, 0, 0, 9, 9, 9, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!(dot.size(), (1, 1));
    }

    #[test]
    fn the_desktop_s_pointer_fills_the_sticker_side() {
        // Without a cursor theme the drawn arrow stands in; nothing to check then.
        if let Some((w, h, rgba)) = themed_pointer() {
            assert_eq!((w.max(h), rgba.len()), (RASTER, (w * h * 4) as usize));
            assert!(h > w, "an arrow is taller than wide: {w}x{h}");
            assert!(cropped(w, h, &rgba).is_some(), "the theme's arrow has no ink");
        }
    }

    #[gpui::test]
    fn only_the_sticker_options_draw_the_art(cx: &mut gpui::TestAppContext) {
        use unisic_tools::Tool;
        let dir = std::env::temp_dir().join(format!("unisic-edit-art-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        CELLS.with_borrow_mut(HashMap::clear);
        let (view, ref mut cx) = cx.add_window_view(|window, cx| crate::editor::Editor::new(image::RgbaImage::new(400, 300), None, window, cx));
        let mut drawn_with = |tool| {
            view.update(cx, |e, cx| {
                e.drawing.tools.active = tool;
                cx.notify();
            });
            cx.run_until_parked_with_frame();
            CELLS.with_borrow(HashMap::len)
        };
        assert_eq!([Tool::Edit, Tool::Pen].map(&mut drawn_with), [0, 0], "an editor without stickers unpacks none");
        assert_eq!(drawn_with(Tool::Sticker), unisic_tools::presets::quick_stickers().len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_sticker_of_the_catalogue_has_its_art() {
        let c = catalog();
        let missing: Vec<&str> = c.emoji.iter().chain(c.tones.iter().flatten()).map(String::as_str).filter(|s| art(s).is_none()).collect();
        assert!(missing.is_empty(), "no art for {missing:?}");
        // The name with U+FE0F where Twemoji keeps it, without where it drops it.
        assert!(art("⚠️").is_some() && art("👁️‍🗨️").is_some() && art("🏳️‍🌈").is_some());
        assert!(art(POINTER).is_none() && art("x").is_none());
        // A drawing covers its square: the flag's corners are rounded, its middle is not clear.
        let flag = drawn(art("🇵🇱").unwrap(), 56).unwrap();
        assert_eq!((flag.len(), flag[3], flag[(28 * 56 + 28) * 4 + 3]), (56 * 56 * 4, 0, 255));
    }
}
