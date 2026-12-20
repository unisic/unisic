//! The drawing side the overlay and the editor share: the tool's options, the tool keys, the
//! marks dragged out with the pointer, and the cache of the layer that shows them.

use crate::{Action, Tool, Tools};
use gpui::{Keystroke, RenderImage, Window};
use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;
use unisic_annotate::{
    Annotations, Arrange, Color, DEFAULT_COLOR, Outside, DEFAULT_WIDTH, FILL_COLOR, GRIP_DISTANCE, HANDLE_REACH, HIGHLIGHT_COLOR, Head, Item, Layout, Mods, Picture, Point, SIZE, Shape, TextStyle,
    ocr::{Glyph, text_highlight},
};

/// What a press on the selection took hold of.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hold {
    /// A press on the selection's body: a move once the pointer goes 4 px.
    Move,
    Handle(usize),
    Rotate,
}

/// What the pointer is over on the selection: the rotation grip, or a handle with the
/// direction it drags along, in degrees (0 points right, 90 down).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Over {
    Grip,
    Handle(f32),
    /// A mark the Edit tool would pick up and move.
    Body,
}

impl Over {
    /// The pointer for it; `held` while the drag is on.
    pub fn cursor(self, held: bool) -> gpui::CursorStyle {
        use gpui::CursorStyle as C;
        match self {
            Over::Grip if !held => C::PointingHand,
            // gpui has no four-way move cursor (Qt's SizeAll); the open hand says "grab".
            Over::Body if !held => C::OpenHand,
            Over::Grip | Over::Body => C::ClosedHand,
            // The axis the handle drags along, in steps of 45 degrees; y grows downwards.
            Over::Handle(deg) => match (deg.rem_euclid(180.) / 45.).round() as u32 % 4 {
                0 => C::ResizeLeftRight,
                1 => C::ResizeUpLeftDownRight,
                2 => C::ResizeUpDown,
                _ => C::ResizeUpRightDownLeft,
            },
        }
    }
}

/// The selection while it is dragged: the press, the marks as they were, and whether
/// anything changed yet.
struct Grab {
    hold: Hold,
    start: Point,
    originals: Vec<(usize, Item)>,
    changed: bool,
    /// A Shift press on a selected mark: released without a drag, it leaves the selection.
    deselect: Option<usize>,
}

/// What the canvas draws around the selection: each mark's box as it stands, and for a
/// single mark its handles and rotation grip. Also the marquee being dragged and the boxes
/// of the redactions switched off in the review (shown dashed, never exported).
pub struct Chrome {
    pub outlines: Vec<[Point; 4]>,
    pub handles: Vec<Point>,
    pub grip: Option<Point>,
    pub marquee: Option<[f32; 4]>,
    pub uncovered: Vec<[Point; 4]>,
    /// The text being typed: its box and the caret (x, top, bottom), so typing shows
    /// whatever the text's color against the picture.
    pub typing: Option<([Point; 4], [f32; 3])>,
    /// Whether the caret is in the shown half of its blink.
    pub caret: bool,
}

/// highlightMode, in its order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum HighlightMode {
    Freehand,
    Rect,
    /// A stroke over recognised text becomes bands on its lines; elsewhere it stays a stroke.
    #[default]
    Text,
    /// The same snap, drawn as a solid line under each line (the band's `fill`).
    Underline,
}

impl HighlightMode {
    /// highlightMode's numbers, in its order.
    pub const ALL: [HighlightMode; 4] = [HighlightMode::Freehand, HighlightMode::Rect, HighlightMode::Text, HighlightMode::Underline];

    /// Whether a stroke snaps to the recognised text.
    pub fn snaps(self) -> bool {
        matches!(self, HighlightMode::Text | HighlightMode::Underline)
    }
}

/// A style change (the canvas's property setters). With marks selected it goes to them.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    Color(Color),
    FillColor(Color),
    Fill(bool),
    Width(f32),
    FontSize(f32),
    Family(String),
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Outline(bool),
    OutlineColor(Color),
    TextBg(bool),
    TextBgColor(Color),
    StepSize(f32),
    Head(Head),
}

/// A row of annotationList.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// None for a pasted picture, which no tool draws.
    pub tool: Option<Tool>,
    pub color: Color,
    pub text: String,
    /// A step marker's number, else 0.
    pub number: u32,
    pub redact_kind: String,
    pub selected: bool,
}

/// What a selection replaces while it lasts: the options as they were.
#[derive(Clone)]
struct Style {
    color: Option<Color>,
    fill_color: Color,
    fill: bool,
    width: f32,
    font_size: f32,
    step_size: f32,
    head: Head,
    text: TextStyle,
}

/// The tool that draws `shape` (selectedAnnotTool); None for a pasted picture.
pub fn tool_of(shape: &Shape) -> Option<Tool> {
    Some(match shape {
        Shape::Pen(..) => Tool::Pen,
        Shape::Highlight(..) | Shape::Band(..) => Tool::Highlight,
        Shape::Line(..) => Tool::Line,
        Shape::Arrow(..) => Tool::Arrow,
        Shape::Rect(..) => Tool::Rect,
        Shape::Ellipse(..) => Tool::Ellipse,
        Shape::Step { .. } => Tool::Step,
        Shape::Blur(..) => Tool::Blur,
        Shape::Pixelate(..) => Tool::Pixelate,
        Shape::Spotlight { .. } => Tool::Spotlight,
        Shape::Magnify { .. } => Tool::Magnify,
        Shape::Measure { .. } => Tool::Measure,
        Shape::Erase(..) => Tool::SmartErase,
        Shape::Text { .. } => Tool::Text,
        Shape::Callout { .. } => Tool::Callout,
        Shape::Sticker { .. } => Tool::Sticker,
        Shape::CutOut(..) => Tool::CutOut,
        Shape::Image { .. } => return None,
    })
}

/// Which colour a popup edits (the four UColorPopups of the hosts).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Stroke,
    Fill,
    Outline,
    TextBg,
}

impl Target {
    /// showAlpha: the fill and the text background may be see-through.
    pub fn has_alpha(self) -> bool {
        matches!(self, Target::Fill | Target::TextBg)
    }
}

/// The custom colour popup: whose colour it edits, hue 0 to 360, saturation, value and
/// opacity 0 to 1, and the hex digits typed so far.
#[derive(Clone, PartialEq, Debug)]
pub struct Picker {
    pub target: Target,
    pub hsv: [f32; 3],
    pub alpha: f32,
    pub typed: String,
}

impl Picker {
    fn of(target: Target, color: Color) -> Self {
        Picker { target, hsv: crate::color::to_hsv(color), alpha: if target.has_alpha() { color[3] as f32 / 255. } else { 1. }, typed: String::new() }
    }

    pub fn color(&self) -> Color {
        let [r, g, b, _] = crate::color::from_hsv(self.hsv);
        [r, g, b, (self.alpha * 255.).round() as u8]
    }
}

pub struct Drawing {
    pub tools: Tools,
    /// None until the user picks one, so the highlighter can bring its own yellow.
    pub color: Option<Color>,
    pub width: f32,
    /// Whether a spotlight is an ellipse (spotlightShape).
    pub spot_round: bool,
    /// How the outside every spotlight shares looks (spotlightBlur, and how dark and soft).
    pub spot: Outside,
    /// Whether Measure draws a size box instead of a distance (measureMode).
    pub measure_box: bool,
    pub head: Head,
    /// Whether a rectangle, an ellipse or a callout gets its inside filled.
    pub fill: bool,
    pub fill_color: Color,
    pub step_size: f32,
    /// A text's and a callout's font size in pixels.
    pub font_size: f32,
    /// What a new text is set in.
    pub text_style: TextStyle,
    pub highlight_mode: HighlightMode,
    /// The sticker to stamp and whether it is the pointer (smaller, its tip on the click).
    /// The host rasterises it; without one the Sticker tool does nothing.
    pub sticker: Option<(Arc<Picture>, bool)>,
    /// canvas.sticker: "pointer" or an emoji, the chip that is lit. `Action::Sticker` sets
    /// it; the host then rasterises it into `sticker`.
    pub sticker_name: String,
    /// The picture's recognised glyphs, when the host has them, for the highlighter's Text mode.
    pub glyphs: Option<Vec<Glyph>>,
    /// A finished cut out drag for the host to take: whether it removes columns (else
    /// rows), and from where to where in whole pixels.
    pub cut: Option<(bool, i32, i32)>,
    /// The width typed so far with the digit keys.
    typed: Option<u32>,
    /// Image pixels per screen pixel, so handles keep their reach on screen at any zoom.
    pub reach: f32,
    /// Whether a stroke colour the popup leaves joins the recent ones: the editor's do,
    /// the overlay keeps none.
    pub keeps_recent: bool,
    /// The mark being dragged out and where it was pressed.
    current: Option<(Point, Item)>,
    /// A press with a drawing tool that has not moved 4 px yet: a click selects, a drag draws.
    armed: Option<Point>,
    /// While Shift or Ctrl holds a freehand stroke straight: the index of the point it runs from.
    straight: Option<usize>,
    /// The text or callout being typed into, and the caret as a byte offset into its words.
    /// Not a mark until committed.
    editing: Option<(Item, usize)>,
    /// For the callout typed into: the image bounds it grows within, and its corners
    /// before it grew, which Escape puts back.
    grow: ([f32; 4], [Point; 2]),
    /// The input method's preedit inside `editing`'s words: shown as typed, replaced by
    /// whatever comes next.
    marked: Option<Range<usize>>,
    /// The selection's other end in `editing`'s words, the caret being the end that moves.
    anchor: Option<usize>,
    /// A press in the words being typed drags the caret out into a selection.
    text_drag: bool,
    /// The placed mark `editing` was taken from, to put back or replace.
    reedit: Option<(usize, Item)>,
    /// The selected marks, the last one the primary.
    selected: Vec<usize>,
    /// The selection is the mark just drawn: its handles work, its body draws anew.
    drawn: bool,
    /// The options as they were before a mark was selected and they took its values.
    backup: Option<Style>,
    grab: Option<Grab>,
    /// Presses so far: a drag's layer of the marks it leaves alone is made once per press.
    presses: u64,
    /// The Edit tool's rubber band: its press and the pointer.
    marquee: Option<(Point, Point)>,
    /// The custom colour popup, while it is open.
    picker: Option<Picker>,
    /// colorPicking: the popup's eyedropper is waiting for a press on the picture, which
    /// reopens the popup for this target with the pixel under it.
    picking: Option<Target>,
    /// Bumped on every change to the marks, so whoever shows them knows its layer is stale.
    rev: u64,
}

impl Default for Drawing {
    fn default() -> Self {
        Drawing {
            tools: Tools::default(),
            color: None,
            width: DEFAULT_WIDTH,
            spot_round: false,
            spot: Outside::default(),
            measure_box: false,
            head: Head::Filled,
            fill: false,
            fill_color: FILL_COLOR,
            step_size: SIZE,
            font_size: SIZE,
            text_style: TextStyle::default(),
            highlight_mode: HighlightMode::default(),
            sticker: None,
            sticker_name: crate::presets::POINTER.into(),
            glyphs: None,
            cut: None,
            typed: None,
            reach: 1.,
            keeps_recent: true,
            current: None,
            armed: None,
            straight: None,
            editing: None,
            grow: Default::default(),
            marked: None,
            anchor: None,
            text_drag: false,
            reedit: None,
            selected: Vec::new(),
            drawn: false,
            backup: None,
            grab: None,
            presses: 0,
            marquee: None,
            picker: None,
            picking: None,
            rev: 0,
        }
    }
}

/// The undo coalescing key of an arrow-key nudge or a turn (PGeometry); a style change's is
/// its `Set`'s place in the enum.
const GEOMETRY: u32 = 100;
/// How far, in screen pixels, a press travels before it is a drag.
const DRAG: f32 = 4.;

fn dist(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn words(item: &Item) -> &str {
    match &item.shape {
        Shape::Text { text, .. } | Shape::Callout { text, .. } => text,
        _ => "",
    }
}

/// The grapheme boundary in `line` of the laid out words nearest to `x`.
fn nearest(layout: &Layout, text: &str, line: Range<usize>, x: f32) -> usize {
    let off = |at: usize| (layout.caret(at)[0] - x).abs();
    let ends = text.get(line.clone()).unwrap_or_default().grapheme_indices(true).map(|(i, _)| line.start + i).chain([line.end]);
    ends.min_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap_or(line.start)
}

/// Up or Down from `caret`: the place on the next line nearest under it, if there is one.
fn line_step(item: &Item, caret: usize, down: bool) -> Option<usize> {
    let layout = Layout::of(item)?;
    let line = layout.line_of(caret);
    let to = if down { line + 1 } else { line.checked_sub(1)? };
    Some(nearest(&layout, words(item), layout.lines().get(to)?.clone(), layout.caret(caret)[0]))
}

/// A digit typed with a tool that has a width: it goes on the number being typed while
/// that stays a width (1 to 64), else it starts a new one.
fn type_width(typed: Option<u32>, digit: u32) -> Option<u32> {
    let v = typed.map_or(digit, |t| t * 10 + digit);
    Some(if v > 64 { digit } else { v }).filter(|&v| v > 0)
}

/// The marks a drag changes, drawn alone; see `Drawing::live`.
pub struct Live {
    /// The press that started the drag: the rest of the marks stay as they were until it ends.
    pub press: u64,
    /// Where they are in the marks, to leave out of the layer under them.
    pub skip: Vec<usize>,
    pub items: Vec<Item>,
    bounds: [f32; 4],
    /// One of them reads the picture under it (blur, pixelate): `image` needs that part.
    reads: bool,
}

impl Live {
    /// Whole pixels of `clip` (left, top, right, bottom) the marks can reach, if any.
    pub fn area(&self, clip: [f32; 4]) -> Option<[f32; 4]> {
        let [l, t, r, b] = self.bounds;
        let (l, t, r, b) = (l.max(clip[0]).floor(), t.max(clip[1]).floor(), r.min(clip[2]).ceil(), b.min(clip[3]).ceil());
        (r > l && b > t).then_some([l, t, r, b])
    }

    /// The marks on a clear picture covering `area`. Marks that read the picture read
    /// `picture(x, y, w, h)`: the untouched picture's pixels there, asked for only then.
    pub fn image(&self, [l, t, r, b]: [f32; 4], picture: impl FnOnce([u32; 4]) -> image::RgbaImage) -> image::RgbaImage {
        let (w, h) = ((r - l) as u32, (b - t) as u32);
        let mut image = image::RgbaImage::new(w, h);
        match self.reads.then(|| picture([l as u32, t as u32, w, h])).filter(|under| under.dimensions() == (w, h)) {
            Some(under) => unisic_annotate::composite_over(&mut image, w, h, [l, t], &under, &self.items),
            None => unisic_annotate::composite(&mut image, w, h, [l, t], &self.items),
        }
        image
    }
}

/// A drag remakes the layer at most this often (30 a second); pointer moves in between
/// show the last one.
const DRAG_FRAME: Duration = Duration::from_millis(33);

/// The last picture of the marks, with what it was made for and when.
pub struct Layer<K>(Option<(K, Instant, Arc<RenderImage>)>);

impl<K> Default for Layer<K> {
    fn default() -> Self {
        Layer(None)
    }
}

impl<K: PartialEq> Layer<K> {
    /// The last layer made, if any.
    pub fn last(&self) -> Option<Arc<RenderImage>> {
        self.0.as_ref().map(|(_, _, image)| image.clone())
    }

    pub fn clear(&mut self, window: &mut Window) {
        if let Some((_, _, old)) = self.0.take() {
            let _ = window.drop_image(old);
        }
    }

    /// The layer for `key`, from `make` (RGBA) unless the last one still stands. While
    /// `dragging`, a layer `same` says is for the same place is kept for a frame.
    // ponytail: a drag of marks that read the picture under them (blur, highlighter,
    // spotlight) still remakes the whole layer, at most 30 times a second; the rest go
    // on a layer of their own, see `Drawing::live`.
    pub fn get(&mut self, key: K, dragging: bool, same: impl Fn(&K, &K) -> bool, window: &mut Window, make: impl FnOnce() -> image::RgbaImage) -> Arc<RenderImage> {
        if let Some((k, made, image)) = &self.0 {
            if *k == key {
                return image.clone();
            }
            if dragging && same(k, &key) && made.elapsed() < DRAG_FRAME {
                // The next frame catches up, so a drag that stops still ends up exact.
                window.request_animation_frame();
                return image.clone();
            }
        }
        let mut image = make();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let image = Arc::new(RenderImage::new([image::Frame::new(image)]));
        if let Some((_, _, old)) = self.0.replace((key, Instant::now(), image.clone())) {
            let _ = window.drop_image(old);
        }
        image
    }
}

impl Drawing {
    pub fn color(&self) -> Color {
        self.color.unwrap_or(if self.tools.active == Tool::Highlight { HIGHLIGHT_COLOR } else { DEFAULT_COLOR })
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Whether the pointer is drawing or moving a mark right now.
    pub fn dragging(&self) -> bool {
        self.current.is_some() || self.grab.is_some() || self.marquee.is_some()
    }

    /// The marks a drag changes, to draw on their own over a layer of the rest that stays
    /// put, so the drag costs their area and not the picture's; None when nothing is
    /// dragged or one of them needs the picture under it.
    pub fn live<B: Clone>(&self, marks: &Annotations<B>) -> Option<Live> {
        let (skip, items): (Vec<usize>, Vec<Item>) = match (&self.grab, &self.current) {
            (Some(grab), _) => grab.originals.iter().filter_map(|(i, _)| Some((*i, marks.items().get(*i)?.clone()))).unzip(),
            (None, Some((_, item))) => (Vec::new(), vec![item.clone()]),
            (None, None) => return None,
        };
        // A blur or pixelate drawn over its own part of the untouched picture covers whatever
        // lies under it there, as it does burned in; one moved from under other marks hides
        // them until the drag ends.
        let bounds = items.iter().try_fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |[l, t, r, b], i| {
            let [il, it, ir, ib] = i.ink_bounds().or_else(|| i.picture_bounds())?;
            Some([l.min(il), t.min(it), r.max(ir), b.max(ib)])
        })?;
        let reads = items.iter().any(|i| i.picture_bounds().is_some());
        Some(Live { press: self.presses, skip, items, bounds, reads })
    }

    /// What goes over the marks: the one being dragged out, and the text being typed (its
    /// caret is the chrome's, so it can blink).
    pub fn pending(&self) -> impl Iterator<Item = Item> {
        self.current.as_ref().map(|(_, item)| item.clone()).into_iter().chain(self.shown())
    }

    /// The text being typed.
    fn shown(&self) -> Option<Item> {
        self.editing.as_ref().map(|e| e.0.clone())
    }

    /// Whether a text box is open.
    pub fn editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn has_pending(&self) -> bool {
        self.current.is_some() || self.editing.is_some()
    }

    /// `n` screen pixels in image pixels; 1 / max(0.05, scale) as AnnotationCanvas has it.
    fn px(&self, n: f32) -> f32 {
        n * self.reach.min(20.)
    }

    fn freehand(&self) -> bool {
        match self.tools.active {
            Tool::Pen => true,
            Tool::Highlight => self.highlight_mode != HighlightMode::Rect,
            _ => false,
        }
    }

    /// `bounds` (left, top, right, bottom) is where marks may go: the overlay's selection,
    /// the editor's whole picture.
    pub fn act<B: Clone>(&mut self, action: Action, marks: &mut Annotations<B>, bounds: [f32; 4]) {
        // The popup's own actions leave a text being typed alone.
        let popup = matches!(action, Action::Hsv(..) | Action::Alpha(_) | Action::MoreColors | Action::Colors(_) | Action::Eyedrop | Action::PickerDone | Action::PickerClose);
        if !popup {
            self.edit_commit(marks, bounds);
        }
        self.typed = None;
        if !popup && !matches!(action, Action::Color(_)) {
            self.close_picker();
        }
        self.picking = None;
        match action {
            Action::MoreColors => self.picker = Some(Picker::of(Target::Stroke, self.color())),
            Action::Colors(target) => self.picker = Some(Picker::of(target, self.target_color(target))),
            Action::Hsv(h, s, v) => {
                let picker = self.picker.get_or_insert(Picker::of(Target::Stroke, [0, 0, 0, 255]));
                (picker.hsv, picker.typed) = ([h, s, v], String::new());
                self.picked_color(marks);
            }
            Action::Alpha(a) => {
                if let Some(picker) = self.picker.as_mut().filter(|p| p.target.has_alpha()) {
                    (picker.alpha, picker.typed) = (a.clamp(0., 1.), String::new());
                    self.picked_color(marks);
                }
            }
            Action::Eyedrop => self.picking = self.picker.take().map(|p| p.target),
            Action::PickerDone => {
                self.picked_color(marks);
                self.close_picker();
            }
            Action::PickerClose => self.close_picker(),
            Action::HighlightMode(mode) => self.highlight_mode = mode,
            Action::Sticker(i) => {
                if let Some(name) = crate::props::sticker_choices(&crate::presets::quick_stickers()).nth(i) {
                    self.sticker_name = name.to_owned();
                }
            }
            // The host's own: the sticker library and the file dialog.
            Action::AllStickers | Action::PictureFile => {}
            Action::Font(i) => {
                if let Some(family) = crate::props::family_at(i) {
                    self.set(marks, Set::Family(family));
                }
            }
            Action::FontSize(size) => self.set(marks, Set::FontSize(size)),
            Action::Bold(on) => self.set(marks, Set::Bold(on)),
            Action::Italic(on) => self.set(marks, Set::Italic(on)),
            Action::Underline(on) => self.set(marks, Set::Underline(on)),
            Action::Outline(on) => self.set(marks, Set::Outline(on)),
            Action::TextBg(on) => self.set(marks, Set::TextBg(on)),
            Action::PresetSave => crate::presets::save(self.preset()),
            Action::PresetApply(i) => {
                if let Some(preset) = crate::presets::list().get(i) {
                    self.apply_preset(marks, preset);
                }
            }
            Action::PresetRemove(i) => crate::presets::remove(i),
            Action::Pick(tool) => self.pick(marks, tool),
            Action::Shapes => {
                self.tools.toggle_shapes();
                self.picked(marks);
            }
            Action::Undo => self.history(marks, Annotations::undo),
            Action::Redo => self.history(marks, Annotations::redo),
            Action::Color(c) => {
                self.set(marks, Set::Color([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]));
                if self.picker.as_ref().is_some_and(|p| p.target == Target::Stroke) {
                    self.picker = Some(Picker::of(Target::Stroke, self.color()));
                }
            }
            Action::Width(w) => self.set(marks, Set::Width(w)),
            Action::SpotRound(round) => self.spot_round = round,
            Action::SpotBlur(blur) => self.set_spot(marks, Outside { blur, ..self.spot }),
            Action::SpotDim(dim) => self.set_spot(marks, Outside { dim: dim.clamp(Outside::DIM.0 as f32, Outside::DIM.1 as f32) as u8, ..self.spot }),
            // A softness asked for is a blur asked for.
            Action::SpotSoft(soft) => self.set_spot(marks, Outside { blur: true, soft: soft.clamp(Outside::SOFT.0 as f32, Outside::SOFT.1 as f32) as u8, ..self.spot }),
            Action::MeasureBox(boxed) => self.measure_box = boxed,
            Action::Head(head) => self.set(marks, Set::Head(head)),
            Action::Fill(fill) => self.set(marks, Set::Fill(fill)),
            Action::StepSize(size) => self.set(marks, Set::StepSize(size)),
        }
    }

    /// setTool.
    pub fn pick<B: Clone>(&mut self, marks: &mut Annotations<B>, tool: Tool) {
        self.tools.pick(tool);
        self.picked(marks);
    }

    /// Any tool but Edit drops the selection; one made later by a click lasts until the next switch.
    fn picked<B: Clone>(&mut self, marks: &mut Annotations<B>) {
        (self.armed, self.marquee, self.grab) = (None, None, None);
        if self.tools.active != Tool::Edit {
            self.select(marks, None);
        }
    }

    /// A style setter: the option changes, and with marks selected so do they, as one undo
    /// step for a run of changes to one option. The primary takes every option as it now
    /// stands, the others only the one that changed.
    pub fn set<B: Clone>(&mut self, marks: &mut Annotations<B>, set: Set) {
        let prop = match &set {
            Set::Color(_) => 0,
            Set::FillColor(_) => 1,
            Set::Fill(_) => 2,
            Set::Width(_) => 3,
            Set::FontSize(_) => 4,
            Set::Family(_) => 5,
            Set::Bold(_) => 6,
            Set::Italic(_) => 7,
            Set::Underline(_) => 8,
            Set::Outline(_) => 9,
            Set::OutlineColor(_) => 10,
            Set::TextBg(_) => 11,
            Set::TextBgColor(_) => 12,
            Set::StepSize(_) => 13,
            Set::Head(_) => 14,
        };
        let before = self.style();
        self.apply(&set);
        let now = self.style();
        let same = |a: &Style, b: &Style| (a.color, a.fill_color, a.fill, a.width, a.font_size, a.step_size, a.head, &a.text) == (b.color, b.fill_color, b.fill, b.width, b.font_size, b.step_size, b.head, &b.text);
        let Some(&primary) = self.selected.last().filter(|_| !same(&before, &now)) else { return };
        let (color, selected) = (self.color(), self.selected.clone());
        let items = marks.edit_coalesced(prop, primary);
        for i in selected {
            let Some(item) = items.get_mut(i) else { continue };
            if i == primary {
                Drawing { color: Some(color), ..Drawing::styled(&now) }.dress(item);
            } else {
                let mut own = Drawing::styled(&Drawing::seeded(item));
                own.apply(&set);
                own.dress(item);
            }
        }
        self.rev += 1;
    }

    fn apply(&mut self, set: &Set) {
        match set.clone() {
            Set::Color(c) => self.color = Some(c),
            Set::FillColor(c) => self.fill_color = c,
            Set::Fill(on) => self.fill = on,
            Set::Width(w) => self.width = w,
            Set::FontSize(s) => self.font_size = s,
            Set::Family(f) => self.text_style.family = f,
            Set::Bold(on) => self.text_style.bold = on,
            Set::Italic(on) => self.text_style.italic = on,
            Set::Underline(on) => self.text_style.underline = on,
            Set::Outline(on) => self.text_style.outlined = on,
            Set::OutlineColor(c) => self.text_style.outline_color = c,
            Set::TextBg(on) => self.text_style.background = on,
            Set::TextBgColor(c) => self.text_style.background_color = c,
            Set::StepSize(s) => self.step_size = s,
            Set::Head(h) => self.head = h,
        }
    }

    fn style(&self) -> Style {
        Style { color: self.color, fill_color: self.fill_color, fill: self.fill, width: self.width, font_size: self.font_size, step_size: self.step_size, head: self.head, text: self.text_style.clone() }
    }

    /// Options alone, for dressing a mark.
    fn styled(s: &Style) -> Drawing {
        Drawing { color: s.color, fill_color: s.fill_color, fill: s.fill, width: s.width, font_size: s.font_size, step_size: s.step_size, head: s.head, text_style: s.text.clone(), ..Default::default() }
    }

    /// applyStyleToSelected: the options onto a mark. A redaction bar keeps its black
    /// inside, and only a rectangle, an ellipse or a callout has a fill to switch.
    fn dress(&self, item: &mut Item) {
        item.color = self.color.unwrap_or(item.color);
        if item.redact.is_none() {
            item.fill_color = self.fill_color;
            if matches!(item.shape, Shape::Rect(..) | Shape::Ellipse(..) | Shape::Callout { .. }) {
                item.fill = self.fill;
            }
        }
        (item.width, item.head, item.style) = (self.width, self.head, self.text_style.clone());
        item.size = if matches!(item.shape, Shape::Step { .. }) { self.step_size } else { self.font_size };
    }

    /// The options a mark would seed (selectAnnot).
    fn seeded(item: &Item) -> Style {
        let d = Drawing::default();
        let step = matches!(item.shape, Shape::Step { .. });
        Style {
            color: Some(item.color),
            fill_color: item.fill_color,
            fill: item.fill,
            width: item.width,
            font_size: if step { d.font_size } else { item.size },
            step_size: if step { item.size } else { d.step_size },
            head: item.head,
            text: item.style.clone(),
        }
    }

    /// selectAnnot: one mark selected (or none). The options take the mark's values while
    /// it is selected and come back after.
    pub fn select<B: Clone>(&mut self, marks: &mut Annotations<B>, index: Option<usize>) {
        self.drawn = false;
        let index = index.filter(|&i| i < marks.items().len());
        if index.is_some() && self.selected.last().copied() == index {
            self.selected = index.into_iter().collect();
            self.rev += 1;
            return;
        }
        marks.break_run();
        match index {
            Some(i) => {
                if self.selected.is_empty() {
                    self.backup = Some(self.style());
                }
                self.selected = vec![i];
                self.seed(&marks.items()[i]);
            }
            None if self.selected.is_empty() => return,
            None => {
                self.selected.clear();
                self.restore();
            }
        }
        self.rev += 1;
    }

    fn seed(&mut self, item: &Item) {
        let s = Drawing::seeded(item);
        // Sizes a mark does not have stay what they were.
        let (font, step) = (matches!(item.shape, Shape::Text { .. } | Shape::Callout { .. }), matches!(item.shape, Shape::Step { .. }));
        (self.color, self.fill_color, self.fill, self.width, self.head, self.text_style) = (s.color, s.fill_color, s.fill, s.width.floor(), s.head, s.text);
        if font {
            self.font_size = s.font_size;
        }
        if step {
            self.step_size = s.step_size;
        }
    }

    fn restore(&mut self) {
        if let Some(s) = self.backup.take() {
            (self.color, self.fill_color, self.fill, self.width, self.font_size, self.step_size, self.head, self.text_style) = (s.color, s.fill_color, s.fill, s.width, s.font_size, s.step_size, s.head, s.text);
        }
    }

    /// selectDrawn: a box just drawn is selected for its handles, but a press on its body
    /// draws the next one.
    fn select_drawn<B: Clone>(&mut self, marks: &mut Annotations<B>) {
        let last = marks.items().len().checked_sub(1);
        if last.is_some_and(|i| marks.items()[i].can_rotate()) {
            self.select(marks, last);
            (self.drawn, self.backup) = (true, None);
        }
    }

    /// toggleAnnotSelected: Shift's click.
    pub fn toggle<B: Clone>(&mut self, marks: &mut Annotations<B>, index: usize) {
        match self.selected.iter().position(|&s| s == index) {
            _ if self.selected.is_empty() => return self.select(marks, Some(index)),
            Some(_) if self.selected.len() == 1 => return self.select(marks, None),
            // The primary leaves: the last extra takes its place. An extra just leaves.
            Some(at) => _ = self.selected.remove(at),
            None => self.selected.insert(self.selected.len() - 1, index),
        }
        self.drawn = false;
        marks.break_run();
        self.rev += 1;
    }

    /// selectAllAnnots: the topmost the primary. Not in the middle of a drag.
    pub fn select_all<B: Clone>(&mut self, marks: &mut Annotations<B>) {
        let n = marks.items().len();
        if n == 0 || self.grab.is_some() {
            return;
        }
        self.select(marks, Some(n - 1));
        self.selected = (0..n).collect();
    }

    /// selectAnnotAt: what a right click does before its menu opens. `keep_group`: a mark
    /// that is already selected leaves the selection as it is.
    pub fn select_at<B: Clone>(&mut self, marks: &mut Annotations<B>, p: Point, keep_group: bool) {
        let hit = self.mark_at(marks, p);
        if !(keep_group && hit.is_some_and(|i| self.selected.contains(&i))) {
            self.select(marks, hit);
        }
    }

    /// annotAt: the mark under `p`, within 6 screen pixels.
    pub fn mark_at<B: Clone>(&self, marks: &Annotations<B>, p: Point) -> Option<usize> {
        marks.hit_within(p, self.px(6.))
    }

    /// selectAnnotIndex: a row of the list clicked.
    pub fn select_index<B: Clone>(&mut self, marks: &mut Annotations<B>, index: usize, toggle: bool) {
        if index >= marks.items().len() {
            return;
        }
        if toggle { self.toggle(marks, index) } else { self.select(marks, Some(index)) }
    }

    /// The selected marks, the last one the primary.
    pub fn selection(&self) -> &[usize] {
        &self.selected
    }

    /// selectedAnnotTool.
    pub fn selected_tool<B: Clone>(&self, marks: &Annotations<B>) -> Option<Tool> {
        self.selected.last().and_then(|&i| marks.items().get(i)).and_then(|i| tool_of(&i.shape))
    }

    /// annotationList: the marks bottom first.
    pub fn list<B: Clone>(&self, marks: &Annotations<B>) -> Vec<Listed> {
        let row = |(i, item): (usize, &Item)| Listed {
            tool: tool_of(&item.shape),
            color: item.color,
            text: match &item.shape {
                Shape::Text { text, .. } | Shape::Callout { text, .. } => text.clone(),
                _ => item.redact.as_ref().map(|r| r.text.clone()).unwrap_or_default(),
            },
            number: if let Shape::Step { n, .. } = item.shape { n } else { 0 },
            redact_kind: item.redact.as_ref().map(|r| r.kind.clone()).unwrap_or_default(),
            selected: self.selected.contains(&i),
        };
        marks.items().iter().enumerate().map(row).collect()
    }

    /// Selects the topmost mark: the one just inserted.
    pub fn select_last<B: Clone>(&mut self, marks: &mut Annotations<B>) {
        self.select(marks, marks.items().len().checked_sub(1));
    }

    /// removeSelectedAnnot.
    pub fn delete_selected<B: Clone>(&mut self, marks: &mut Annotations<B>) -> bool {
        let mut gone = self.selected.clone();
        if gone.is_empty() {
            return false;
        }
        // From the top down, so the places below stay what they were.
        gone.sort_unstable_by(|a, b| b.cmp(a));
        let items = marks.edit_all(true);
        gone.into_iter().filter(|&i| i < items.len()).collect::<Vec<_>>().into_iter().for_each(|i| _ = items.remove(i));
        self.select(marks, None);
        self.rev += 1;
        true
    }

    /// nudgeSelectedAnnot: an arrow key's step, a held key one undo step.
    pub fn nudge<B: Clone>(&mut self, marks: &mut Annotations<B>, d: Point) -> bool {
        let Some(&primary) = self.selected.last() else { return false };
        let items = marks.edit_coalesced(GEOMETRY, primary);
        for &i in &self.selected {
            if let Some(item) = items.get_mut(i) {
                item.move_by(d);
            }
        }
        self.rev += 1;
        true
    }

    /// rotateSelectedAnnot: each selected box by `deg` about its own middle.
    pub fn rotate_selected<B: Clone>(&mut self, marks: &mut Annotations<B>, deg: f32) -> bool {
        let turns = |i: &usize| marks.items().get(*i).is_some_and(Item::can_rotate);
        let (Some(&primary), true) = (self.selected.last(), deg.abs() > 1e-6 && self.selected.iter().any(turns)) else { return false };
        let items = marks.edit_coalesced(GEOMETRY, primary);
        for &i in &self.selected {
            if let Some(item) = items.get_mut(i).filter(|i| i.can_rotate()) {
                item.angle = (item.angle + deg) % 360.;
            }
        }
        self.rev += 1;
        true
    }

    /// duplicateSelected: the copies 16 screen pixels down and right, on top, selected.
    pub fn duplicate_selected<B: Clone>(&mut self, marks: &mut Annotations<B>) -> bool {
        let copies = marks.duplicate(&self.selected, (16. * self.reach).round().max(1.));
        if copies.is_empty() {
            return false;
        }
        marks.break_run();
        (self.selected, self.drawn) = (copies, false);
        self.rev += 1;
        true
    }

    /// arrangeSelected: the selection up or down the stack as a block.
    pub fn arrange_selected<B: Clone>(&mut self, marks: &mut Annotations<B>, to: Arrange) -> bool {
        let Some(went) = marks.arrange(&self.selected, to) else { return false };
        self.selected.iter_mut().for_each(|i| *i = went[*i]);
        self.rev += 1;
        true
    }

    /// The popup's keys, Delete, the arrows and Ctrl+A on the selection, the width digits,
    /// undo and redo, and the tool shortcuts `letters` knows. Whether the key was taken.
    pub fn key<B: Clone>(&mut self, key: &Keystroke, letters: fn(&str) -> Option<Tool>, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let m = &key.modifiers;
        if self.picker_key(key, marks) {
            return true;
        }
        if matches!(key.key.as_str(), "delete" | "backspace") && self.delete_selected(marks) {
            return true;
        }
        // The arrows nudge the selected marks: a pixel, ten with Shift.
        let step = if m.shift { 10. } else { 1. };
        let nudge = match key.key.as_str() {
            "left" => Some([-step, 0.]),
            "right" => Some([step, 0.]),
            "up" => Some([0., -step]),
            "down" => Some([0., step]),
            _ => None,
        };
        if let Some(d) = nudge.filter(|_| !m.control && !m.alt)
            && self.nudge(marks, d)
        {
            return true;
        }
        if key.key == "a" && unisic_kit::kit::cmd(m) && !marks.is_empty() {
            self.act(Action::Pick(Tool::Edit), marks, bounds);
            self.select_all(marks);
            return true;
        }
        // shortcut: the digits are the width field, as there is no text field on the overlay
        // to type it in; replace with an editable combo when the kit has one.
        if !m.modified()
            && self.tools.active.has_width()
            && let Some(digit) = key.key.parse::<u32>().ok().filter(|d| *d < 10)
        {
            self.typed = type_width(self.typed, digit);
            if let Some(w) = self.typed {
                self.set(marks, Set::Width(w as f32));
            }
            return true;
        }
        let action = match key.key.as_str() {
            "z" if unisic_kit::kit::cmd(m) => Some(if m.shift { Action::Redo } else { Action::Undo }),
            "y" if unisic_kit::kit::cmd(m) => Some(Action::Redo),
            k if !m.modified() => letters(k).map(Action::Pick),
            _ => None,
        };
        action.inspect(|&a| self.act(a, marks, bounds)).is_some()
    }

    /// A key while a text is typed: Ctrl+Enter commits (Enter breaks the line), Escape
    /// drops what was typed, the arrows, Home and End move the caret, Backspace and Delete
    /// take a whole grapheme (an emoji with its modifiers, a letter with its accents),
    /// anything printable goes in at the caret. With Shift the caret keys select, Ctrl+A
    /// selects all, and what is typed replaces the selection. Every key is taken then, so a
    /// letter never switches the tool mid-word.
    pub fn edit_key<B: Clone>(&mut self, key: &Keystroke, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let selected = self.edit_selection().map(|(r, _)| r);
        let Some((item, caret)) = &mut self.editing else { return false };
        let vertical = matches!(key.key.as_str(), "up" | "down").then(|| line_step(item, *caret, key.key == "down")).flatten();
        let Some(text) = item.shape.text_mut() else { return false };
        let m = &key.modifiers;
        // The grapheme boundaries before and after the caret.
        let before = text[..*caret].grapheme_indices(true).next_back().map_or(0, |(i, _)| i);
        let after = text[*caret..].graphemes(true).next().map_or(*caret, |g| *caret + g.len());
        let (mut typed, mut commit, mut to) = (None, false, None);
        // Windows reports AltGr as Ctrl+Alt: a character it makes (Polish AltGr+A is ą) is
        // typed, not taken for Ctrl+A. A real Ctrl+Alt shortcut makes none, or the key's own.
        let altgr = m.control && m.alt && key.key_char.as_deref().is_some_and(|c| c != key.key);
        match key.key.as_str() {
            _ if altgr => typed = key.key_char.as_deref(),
            "escape" => {
                // cancelTextEdit: a placed mark goes back as it was, with no undo step.
                if let Some((at, original)) = self.reedit.take() {
                    let at = at.min(marks.items().len());
                    marks.edit_all(false).insert(at, original);
                    self.editing = None;
                    self.rev += 1;
                    return true;
                }
                text.clear();
                if let Shape::Callout { a, b, .. } = &mut item.shape {
                    [*a, *b] = self.grow.1;
                }
                (*caret, commit) = (0, true);
            }
            "enter" if unisic_kit::kit::cmd(m) => commit = true,
            "enter" => typed = Some("\n"),
            "backspace" | "delete" if selected.is_some() => typed = Some(""),
            "backspace" => {
                text.replace_range(before..*caret, "");
                *caret = before;
            }
            "delete" => _ = text.replace_range(*caret..after, ""),
            "a" if unisic_kit::kit::cmd(m) => (self.anchor, *caret) = (Some(0), text.len()),
            // Without Shift a selection's arrow goes to its edge.
            "left" => to = Some(selected.filter(|_| !m.shift).map_or(before, |r| r.start)),
            "right" => to = Some(selected.filter(|_| !m.shift).map_or(after, |r| r.end)),
            "home" => to = Some(text[..*caret].rfind('\n').map_or(0, |i| i + 1)),
            "end" => to = Some(text[*caret..].find('\n').map_or(text.len(), |i| *caret + i)),
            "up" | "down" => to = vertical,
            _ if !m.control && !m.platform => typed = key.key_char.as_deref(),
            _ => {}
        }
        if let Some(to) = to {
            self.anchor = if m.shift { Some(self.anchor.unwrap_or(*caret)) } else { None };
            *caret = to;
        }
        if let Some(typed) = typed {
            self.edit_type(typed);
        }
        if commit {
            self.edit_commit(marks, bounds);
        }
        self.rev += 1;
        true
    }

    pub fn edit_type(&mut self, typed: &str) {
        self.edit_replace(typed);
        self.marked = None;
    }

    /// The input method's preedit: in place of the last one, or at the caret.
    pub fn edit_mark(&mut self, preedit: &str) {
        self.marked = self.edit_replace(preedit).filter(|r| !r.is_empty());
    }

    /// The preedit, now plain text.
    pub fn edit_unmark(&mut self) {
        self.marked = None;
    }

    /// The text or callout being typed, the caret in its words and the preedit there.
    pub fn typing(&self) -> Option<(&Item, usize, Option<Range<usize>>)> {
        self.editing.as_ref().map(|(item, caret)| (item, *caret, self.marked.clone()))
    }

    /// What is selected in the words being typed, and where.
    pub fn edit_selection(&self) -> Option<(Range<usize>, &str)> {
        let (item, caret) = self.editing.as_ref()?;
        let r = self.anchor.filter(|a| a != caret).map(|a| a.min(*caret)..a.max(*caret))?;
        Some((r.clone(), words(item).get(r)?))
    }

    /// Where a stretch of the typed words is drawn, a box per line; an empty stretch is the
    /// caret's place, a line high.
    pub fn edit_boxes(&self, range: Range<usize>) -> Vec<[f32; 4]> {
        let Some(layout) = self.shown().and_then(|i| Layout::of(&i)) else { return Vec::new() };
        let (a, b) = (range.start, range.end);
        if a >= b {
            let [x, t, btm] = layout.caret(a);
            return vec![[x, t, x, btm]];
        }
        let line = |r: Range<usize>| {
            let (s, e) = (a.max(r.start), b.min(r.end));
            (s < e).then(|| [layout.caret(s)[0], layout.caret(s)[1], layout.caret(e)[0], layout.caret(s)[2]])
        };
        layout.lines().into_iter().filter_map(line).collect()
    }

    /// The byte of the typed words a click at `p` puts the caret before.
    pub fn edit_index_at(&self, p: Point) -> Option<usize> {
        let item = self.shown()?;
        let layout = Layout::of(&item)?;
        Some(nearest(&layout, words(&item), layout.lines().get(layout.line_at(p[1]))?.clone(), p[0]))
    }

    /// A press on the words being typed puts the caret there: with Shift the selection goes
    /// to it, a double click selects the word, and a drag selects from it. Whether it was on
    /// them.
    pub fn edit_press(&mut self, p: Point, shift: bool, clicks: usize) -> bool {
        let reach = self.px(6.);
        let on = |[l, t, r, b]: [f32; 4]| p[0] >= l - reach && p[0] <= r + reach && p[1] >= t - reach && p[1] <= b + reach;
        let Some(at) = self.edit_index_at(p).filter(|_| self.shown().is_some_and(|i| on(i.bounds()))) else { return false };
        let Some((item, caret)) = &mut self.editing else { return false };
        if clicks == 2 {
            let text = words(item);
            let word = text.split_word_bound_indices().find(|(i, w)| at < i + w.len()).or_else(|| text.split_word_bound_indices().last());
            (self.anchor, *caret) = word.map_or((None, at), |(i, w)| (Some(i), i + w.len()));
        } else {
            self.anchor = Some(if shift { self.anchor.unwrap_or(*caret) } else { at });
            *caret = at;
            self.text_drag = true;
        }
        self.rev += 1;
        true
    }

    /// `typed` in place of the preedit, or of the selection, or at the caret, which goes
    /// after it; the range it took.
    fn edit_replace(&mut self, typed: &str) -> Option<Range<usize>> {
        let selected = self.edit_selection().map(|(r, _)| r);
        self.anchor = None;
        let (item, caret) = self.editing.as_mut()?;
        let text = item.shape.text_mut()?;
        let at = self.marked.take().filter(|r| text.get(r.clone()).is_some()).or(selected).unwrap_or(*caret..*caret);
        text.replace_range(at.clone(), typed);
        *caret = at.start + typed.len();
        // previewCalloutText: the bubble grows as its words are typed, not at commit.
        unisic_annotate::fit_callout(item, self.grow.0);
        self.rev += 1;
        Some(at.start..*caret)
    }

    fn start_typing(&mut self, item: Item, caret: usize, bounds: [f32; 4]) {
        if let Shape::Callout { a, b, .. } = &item.shape {
            self.grow = (bounds, [*a, *b]);
        }
        self.editing = Some((item, caret));
        (self.marked, self.anchor, self.text_drag) = (None, None, false);
    }

    /// Turns what was typed into a mark: a callout grown around its words (kept even when
    /// empty, as a drawn bubble), a text only when it has any. A placed mark that was
    /// reopened is replaced as one undo step (a text left blank is removed), or put back
    /// untouched when nothing changed in a callout. Whether a text was open.
    pub fn edit_commit<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let Some((mut item, _)) = self.editing.take() else { return false };
        unisic_annotate::fit_callout(&mut item, bounds);
        self.rev += 1;
        let Some((at, original)) = self.reedit.take() else {
            let callout = matches!(item.shape, Shape::Callout { .. });
            if marks.add(item) && callout {
                self.select_drawn(marks);
            }
            return true;
        };
        let at = at.min(marks.items().len());
        let (blank, is_text) = (item.is_tiny(), matches!(item.shape, Shape::Text { .. }));
        let same = !is_text && item.shape == original.shape;
        marks.edit_all(false).insert(at, original);
        if blank && is_text {
            marks.remove(at);
            self.select(marks, None);
        } else if !same {
            marks.edit_all(true)[at] = item;
        }
        true
    }

    /// A double click with the Edit tool on a text or a callout (else on the primary, when
    /// it is one) opens its words again. Whether it did.
    pub fn double_click<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point) -> bool {
        if self.tools.active != Tool::Edit {
            return false;
        }
        self.edit_commit(marks, bounds);
        let wordy = |i: &usize| marks.items().get(*i).is_some_and(|i| matches!(i.shape, Shape::Text { .. } | Shape::Callout { .. }));
        let Some(i) = marks.hit_within(p, self.px(6.)).or(self.selected.last().copied()).filter(wordy) else { return false };
        self.select(marks, Some(i));
        self.grab = None;
        // Out of the marks while it is typed into, so it is not drawn twice; no undo step yet.
        let item = marks.edit_all(false).remove(i);
        let caret = item.shape.clone().text_mut().map_or(0, |t| t.len());
        self.reedit = Some((i, item.clone()));
        self.start_typing(item, caret, bounds);
        // Reopened words come back selected, so typing replaces them.
        self.anchor = Some(0);
        self.rev += 1;
        true
    }

    /// What to draw around the selection.
    pub fn chrome<B: Clone>(&self, marks: &Annotations<B>) -> Option<Chrome> {
        let items: Vec<&Item> = self.selected.iter().filter_map(|&i| marks.items().get(i)).collect();
        let single = (items.len() == 1).then(|| items[0]);
        let uncovered: Vec<[Point; 4]> = marks.items().iter().filter(|i| i.redact.as_ref().is_some_and(|r| r.off)).map(Item::outline).collect();
        let marquee = self.marquee.map(|(a, b)| [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
        let typing = self.shown().zip(self.editing.as_ref()).and_then(|(shown, (_, caret))| {
            let [x, t, b] = Layout::of(&shown)?.caret(*caret);
            let pad = self.px(4.);
            let [l, top, r, bottom] = shown.bounds();
            let mut padded = shown.clone();
            padded.shape = Shape::Rect([l - pad, top - pad], [r + pad, bottom + pad]);
            Some((padded.outline(), [x, t, b]))
        });
        (!items.is_empty() || marquee.is_some() || !uncovered.is_empty() || typing.is_some()).then(|| Chrome {
            outlines: items.iter().map(|i| i.outline()).collect(),
            handles: single.map(Item::handles).unwrap_or_default(),
            grip: single.and_then(|i| i.grip(self.px(GRIP_DISTANCE))),
            marquee,
            uncovered,
            typing,
            caret: true,
        })
    }

    fn history<B: Clone>(&mut self, marks: &mut Annotations<B>, step: fn(&mut Annotations<B>) -> bool) {
        // The marks an undo brings back are not the ones the selection counted.
        self.select(marks, None);
        if step(marks) {
            self.rev += 1;
            // syncSpotlightBlur: the drawn spotlights decide the shared outside; with none
            // left the option stays for the next one.
            if let Some(outside) = marks.items().iter().find_map(|i| match i.shape {
                Shape::Spotlight { outside, .. } => Some(outside),
                _ => None,
            }) {
                self.spot = outside;
            }
        }
    }

    /// setSpotlightBlur: the outside is one area every spotlight shares, so its look is one
    /// option that restyles the drawn ones too, as one undo step.
    fn set_spot<B: Clone>(&mut self, marks: &mut Annotations<B>, look: Outside) {
        if self.spot == look {
            return;
        }
        self.spot = look;
        if !marks.items().iter().any(|i| matches!(i.shape, Shape::Spotlight { .. })) {
            return;
        }
        for item in marks.edit_all(true) {
            if let Shape::Spotlight { outside, .. } = &mut item.shape {
                *outside = look;
            }
        }
        self.rev += 1;
    }

    /// The handle or grip of a single selected mark at `p`; the nearest of them wins.
    fn hold_at<B: Clone>(&self, marks: &Annotations<B>, p: Point) -> Option<Hold> {
        let reach = self.px(HANDLE_REACH);
        let single = match self.selected[..] {
            [i] => marks.items().get(i)?,
            _ => return None,
        };
        let grip = single.grip(self.px(GRIP_DISTANCE)).map(|g| dist(g, p)).filter(|d| *d <= reach);
        // A small box's handles would cover all of it: inside, they reach a quarter of its
        // shorter side, so its middle still moves it.
        let [l, t, r, b] = single.bounds();
        let q = single.turned(p, true);
        let inside = single.handles().len() > 2 && q[0] > l && q[0] < r && q[1] > t && q[1] < b;
        let reach_in = if inside { reach.min((r - l).min(b - t) / 4.) } else { reach };
        let handle = single.handle_at(p, reach_in).map(|h| (h, dist(single.handles()[h], p)));
        match (grip, handle) {
            (Some(g), Some((_, d))) if g <= d => Some(Hold::Rotate),
            (_, Some((h, _))) => Some(Hold::Handle(h)),
            (Some(_), None) => Some(Hold::Rotate),
            (None, None) => None,
        }
    }

    /// What the pointer at `p` is over (or, mid-drag, holds), for its shape.
    pub fn over<B: Clone>(&self, marks: &Annotations<B>, p: Point) -> Option<Over> {
        if matches!(self.tools.active, Tool::Select | Tool::Crop) {
            return None;
        }
        let hold = match (&self.grab, self.hold_at(marks, p)) {
            (Some(grab), _) => grab.hold,
            (None, Some(hold)) => hold,
            (None, None) => return (self.tools.active == Tool::Edit && self.marquee.is_none() && marks.hit_within(p, self.px(6.)).is_some()).then_some(Over::Body),
        };
        let item = marks.items().get(*self.selected.first()?)?;
        match hold {
            Hold::Move => Some(Over::Body),
            Hold::Rotate => Some(Over::Grip),
            Hold::Handle(h) => {
                let handles = item.handles();
                if let [a, b] = handles[..] {
                    return Some(Over::Handle((b[1] - a[1]).atan2(b[0] - a[0]).to_degrees()));
                }
                // A corner drags along its diagonal whatever the box's shape, an edge across it.
                let axis = match h {
                    0 | 7 => 45.,
                    2 | 5 => 135.,
                    1 | 6 => 90.,
                    _ => 0.,
                };
                Some(Over::Handle(axis + item.angle))
            }
        }
    }

    /// Takes hold of the selection at `p`: a handle or the grip of a single mark, else
    /// (with `body`) the selection itself to move.
    fn grab_at<B: Clone>(&mut self, marks: &Annotations<B>, p: Point, body: bool, deselect: Option<usize>) -> bool {
        let items = marks.items();
        let hold = match self.hold_at(marks, p) {
            Some(hold) => hold,
            None if body => Hold::Move,
            None => return false,
        };
        let originals: Vec<(usize, Item)> = self.selected.iter().filter_map(|&i| Some((i, items.get(i)?.clone()))).collect();
        self.grab = (!originals.is_empty()).then_some(Grab { hold, start: p, originals, changed: false, deselect });
        self.grab.is_some()
    }

    /// With a drawing tool, a press starts a mark (also outside `bounds`, as in
    /// AnnotationCanvas; only the part inside is kept). `pixel` is the picture's colour at a
    /// point, for the eyedropper. Whether the press was taken.
    pub fn press<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point, mods: Mods, pixel: impl Fn(Point) -> Option<Color>) -> bool {
        self.presses += 1;
        self.typed = None;
        // The popup's eyedropper: this press only reads the pixel and brings the popup back.
        if let Some(target) = self.picking.take() {
            self.picker = Some(Picker::of(target, pixel(p).unwrap_or(self.target_color(target))));
            return true;
        }
        self.close_picker();
        // A click away from the text being typed ends it, and only that.
        if self.edit_commit(marks, bounds) {
            return true;
        }
        let tool = self.tools.active;
        let color = self.color();
        match tool {
            Tool::Select | Tool::Crop => return false,
            Tool::Eyedropper => {
                // The pixel under the pointer becomes the colour every tool draws with.
                if let Some(c) = pixel(p) {
                    self.set(marks, Set::Color(c));
                }
                return true;
            }
            Tool::Text => {
                let mut item = Item::new(Shape::Text { at: p, text: String::new() }, color, self.width);
                (item.size, item.style) = (self.font_size, self.text_style.clone());
                self.start_typing(item, 0, bounds);
                self.rev += 1;
                return true;
            }
            Tool::Step => {
                let mut item = Item::new(Shape::Step { at: p, n: marks.next_step(), source: Some(p) }, color, 2.);
                item.size = self.step_size;
                self.current = Some((p, item));
                self.rev += 1;
                return true;
            }
            _ => {}
        }
        let hit = marks.hit_within(p, self.px(6.));
        if tool == Tool::Edit {
            // A handle or the grip of a single selected mark first, then whichever mark is
            // under the pointer: Shift adds it to the selection or takes it out, a press on
            // one of several keeps them all (to move together), on nothing starts a marquee.
            if self.grab_at(marks, p, false, None) {
                return true;
            }
            match (hit, mods.shift) {
                (None, shift) => {
                    if !shift {
                        self.select(marks, None);
                    }
                    self.marquee = Some((p, p));
                    self.rev += 1;
                }
                (Some(i), true) if self.selected.contains(&i) => _ = self.grab_at(marks, p, true, Some(i)),
                (Some(i), shift) => {
                    if shift {
                        self.toggle(marks, i);
                    } else if !self.selected.contains(&i) {
                        self.select(marks, Some(i));
                    }
                    if self.selected.contains(&i) {
                        self.grab_at(marks, p, true, None);
                    }
                }
            }
            return true;
        }
        // Held straight from the first point: before the selection gets a say.
        if !(self.freehand() && (mods.shift || mods.ctrl)) && !self.selected.is_empty() {
            if self.grab_at(marks, p, false, None) {
                return true;
            }
            if !self.drawn && hit.is_some_and(|i| self.selected.contains(&i)) {
                return self.grab_at(marks, p, true, None);
            }
        }
        if self.freehand() {
            self.begin(marks, p, p);
        } else {
            self.armed = Some(p);
        }
        true
    }

    /// beginDraw: the mark of the active tool from `start` to `to`.
    fn begin<B: Clone>(&mut self, _marks: &Annotations<B>, start: Point, to: Point) {
        let (tool, p) = (self.tools.active, start);
        let shape = match tool {
            Tool::Pen => Shape::Pen(vec![p]),
            Tool::Highlight if self.highlight_mode == HighlightMode::Rect => Shape::Band(p, to),
            Tool::Highlight => Shape::Highlight(vec![p]),
            Tool::Line => Shape::Line(p, to),
            Tool::Arrow => Shape::Arrow(p, to),
            Tool::Rect => Shape::Rect(p, to),
            Tool::Ellipse => Shape::Ellipse(p, to),
            Tool::Blur => Shape::Blur(p, to),
            Tool::Pixelate => Shape::Pixelate(p, to),
            Tool::Spotlight => Shape::Spotlight { a: p, b: to, round: self.spot_round, outside: self.spot },
            Tool::Magnify => Shape::Magnify { a: p, b: to, src: None },
            Tool::Measure => Shape::Measure { a: p, b: to, boxed: self.measure_box },
            Tool::SmartErase => Shape::Erase(p, to),
            Tool::Callout => Shape::Callout { a: p, b: to, text: String::new() },
            Tool::CutOut => Shape::CutOut(p, to),
            Tool::Sticker => match &self.sticker {
                Some((picture, _)) => Shape::Sticker { a: p, b: to, picture: picture.clone() },
                None => return,
            },
            _ => return,
        };
        let mut item = Item::new(shape, self.color(), self.width);
        (item.fill, item.fill_color, item.head, item.size) = (self.fill && tool.has_fill(), self.fill_color, self.head, self.font_size);
        (self.current, self.straight) = (Some((start, item)), None);
        self.rev += 1;
    }

    /// Drags the mark being drawn to `p`; with the button up, the release was missed
    /// (outside the window) and this is it. Whether a mark was being drawn.
    pub fn move_to<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point, held: bool, mods: Mods) -> bool {
        if self.text_drag {
            self.text_drag = held;
            if let (Some(at), true) = (self.edit_index_at(p), held) {
                self.editing.as_mut().map(|e| e.1 = at);
                self.rev += 1;
            }
            return held;
        }
        if !held && (self.grab.is_some() || self.marquee.is_some() || self.armed.is_some() || self.current.is_some()) {
            return self.release(marks, bounds, p, mods);
        }
        let drag = self.px(DRAG);
        if let Some(grab) = &mut self.grab {
            let mut d = [p[0] - grab.start[0], p[1] - grab.start[1]];
            if grab.hold == Hold::Move {
                if !grab.changed && d[0].hypot(d[1]) < drag {
                    return true;
                }
                // Shift keeps the move on the axis it mostly goes along.
                if mods.shift {
                    d = if d[0].abs() >= d[1].abs() { [d[0], 0.] } else { [0., d[1]] };
                }
            }
            // From the marks as they were, so a box dragged through itself flips and comes back.
            let items = marks.edit_all(!grab.changed);
            for (i, original) in &grab.originals {
                let mut item = original.clone();
                match grab.hold {
                    Hold::Handle(h) => item = original.resized(h, d, mods),
                    Hold::Rotate => item.angle = original.rotated(grab.start, p, mods.shift),
                    Hold::Move => item.move_by(d),
                }
                if let Some(mark) = items.get_mut(*i) {
                    *mark = item;
                }
            }
            (grab.changed, self.drawn) = (true, false);
            self.rev += 1;
            return true;
        }
        if let Some((_, to)) = &mut self.marquee {
            *to = p;
            self.rev += 1;
            return true;
        }
        if let Some(start) = self.armed.filter(|s| dist(*s, p) >= drag) {
            // A drag draws: whatever was selected lets go.
            self.armed = None;
            self.select(marks, None);
            self.begin(marks, start, start);
        }
        let straight = mods.shift || mods.ctrl;
        match &mut self.current {
            None => return self.armed.is_some(),
            Some((_, Item { shape: Shape::Pen(points) | Shape::Highlight(points), .. })) if straight => {
                // One segment from the last point drawn freely to the pointer, at any angle.
                let anchor = *self.straight.get_or_insert(points.len() - 1);
                points.truncate(anchor + 1);
                points.push(p);
            }
            Some((start, item)) => {
                // Letting go of the key keeps the segment's end and goes on freehand.
                self.straight = None;
                item.drag_to(*start, p, mods);
            }
        }
        self.rev += 1;
        true
    }

    pub fn release<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point, mods: Mods) -> bool {
        if std::mem::take(&mut self.text_drag) {
            return true;
        }
        let hit = |d: &Drawing, marks: &Annotations<B>, p: Point| marks.hit_within(p, d.px(6.));
        if let Some(grab) = self.grab.take() {
            // Pressed and let go without a move: Shift's click takes the mark out, a plain
            // click on one of several narrows the selection to it.
            if !grab.changed && grab.hold == Hold::Move {
                if let Some(i) = grab.deselect {
                    self.toggle(marks, i);
                } else if self.selected.len() > 1 && !mods.shift {
                    self.select(marks, hit(self, marks, grab.start));
                } else {
                    self.drawn = false;
                }
            }
            return true;
        }
        if let Some((a, b)) = self.marquee.take() {
            self.rev += 1;
            let [l, t, r, btm] = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])];
            if r - l < self.px(DRAG) && btm - t < self.px(DRAG) {
                return true;
            }
            // Touching the band is enough; a spotlight by its hole, not the dim it shares.
            let touched = |i: &Item| {
                let [il, it, ir, ib] = if matches!(i.shape, Shape::Spotlight { .. }) { i.bounds() } else { i.reach_bounds() };
                il <= r && ir >= l && it <= btm && ib >= t
            };
            let picked: Vec<usize> = (0..marks.items().len()).filter(|&i| touched(&marks.items()[i])).collect();
            if mods.shift && !self.selected.is_empty() {
                let at = self.selected.len() - 1;
                let new: Vec<usize> = picked.into_iter().filter(|i| !self.selected.contains(i)).collect();
                self.selected.splice(at..at, new);
            } else if let Some(&top) = picked.last() {
                self.select(marks, Some(top));
                self.selected = picked;
            }
            return true;
        }
        if let Some(start) = self.armed.take() {
            // A click with a drawing tool: on nothing a callout or a sticker lands there,
            // else it selects what is under it (or nothing).
            match (hit(self, marks, start), self.tools.active) {
                (None, Tool::Callout) => {
                    let mut item = Item::new(Shape::Callout { a: start, b: start, text: String::new() }, self.color(), self.width);
                    (item.fill, item.fill_color, item.size) = (self.fill, self.fill_color, self.font_size);
                    if let Shape::Callout { a, b, .. } = &mut item.shape {
                        (*a, *b) = unisic_annotate::callout_at(start, item.width, item.size, bounds);
                    }
                    self.select(marks, None);
                    self.start_typing(item, 0, bounds);
                    self.rev += 1;
                }
                (None, Tool::Sticker) => self.stamp(marks, bounds, start),
                (hit, _) => self.select(marks, hit),
            }
            return true;
        }
        let Some((start, mut item)) = self.current.take() else { return false };
        self.rev += 1;
        let held_straight = (mods.shift || mods.ctrl) && self.straight.take().is_some();
        item.release_at(start, p, mods);
        let pen = matches!(item.shape, Shape::Pen(_));
        if let Shape::Pen(points) | Shape::Highlight(points) = &mut item.shape {
            // A click with the key held joins on from the end of the last stroke of this tool.
            let last = marks.items().last().and_then(|l| match &l.shape {
                Shape::Pen(pts) if pen => pts.last().copied(),
                Shape::Highlight(pts) if !pen => pts.last().copied(),
                _ => None,
            });
            if let (true, Some(from)) = ((held_straight || mods.shift || mods.ctrl) && points.iter().all(|q| dist(*q, start) < self.px(DRAG)), last) {
                *points = vec![from, p];
            }
        }
        item.place(bounds);
        match &item.shape {
            Shape::CutOut(a, b) => {
                let columns = (b[0] - a[0]).abs() >= (b[1] - a[1]).abs();
                let i = if columns { 0 } else { 1 };
                self.cut = Some((columns, a[i].min(b[i]).round() as i32, a[i].max(b[i]).round() as i32));
            }
            Shape::Sticker { a, b, picture } if !item.is_tiny() => {
                // fitCentred, as it was previewed.
                let ((pw, ph), [l, t, r, btm]) = (picture.size(), [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
                let k = ((r - l) / pw as f32).min((btm - t) / ph as f32);
                let (w, h) = (pw as f32 * k, ph as f32 * k);
                let at = [l + (r - l - w) / 2., t + (btm - t - h) / 2.];
                marks.add(Item::new(Shape::Image { a: at, b: [at[0] + w, at[1] + h], picture: picture.clone(), src: None }, DEFAULT_COLOR, 1.));
            }
            Shape::Sticker { .. } => {}
            Shape::Highlight(points) if self.highlight_mode.snaps() => {
                let lines = self.glyphs.as_deref().and_then(|g| text_highlight(g, points, item.width));
                let underline = self.highlight_mode == HighlightMode::Underline;
                let band = |[l, t, r, b]: [f32; 4]| Item { fill: underline, ..Item::new(Shape::Band([l, t], [r, b]), item.color, item.width) };
                match lines {
                    Some(lines) => marks.add_all(lines.into_iter().map(band).collect()),
                    None => _ = marks.add(item),
                }
            }
            Shape::Callout { .. } if !item.is_tiny() => self.start_typing(item, 0, bounds),
            _ => {
                if marks.add(item) {
                    self.select_drawn(marks);
                }
            }
        }
        true
    }

    /// stampSticker: the sticker at a click, sized by the picture. The pointer's tip lands
    /// on the click, an emoji is centred on it.
    fn stamp<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point) {
        let Some((picture, pointer)) = self.sticker.clone() else { return };
        let (side, (pw, ph)) = ((bounds[2] - bounds[0]).min(bounds[3] - bounds[1]), picture.size());
        let h = if pointer { (side / 30.).clamp(24., 96.) } else { (side / 8.).clamp(32., 192.) };
        let w = h * pw as f32 / ph as f32;
        let at = if pointer { p } else { [p[0] - w / 2., p[1] - h / 2.] };
        self.select(marks, None);
        marks.add(Item::new(Shape::Image { a: at, b: [at[0] + w, at[1] + h], picture, src: None }, DEFAULT_COLOR, 1.));
        self.rev += 1;
    }
}

impl Drawing {
    pub fn picker(&self) -> Option<&Picker> {
        self.picker.as_ref()
    }

    /// The target the popup's eyedropper is waiting to pick for: the host shows a cross
    /// cursor meanwhile, and the next `press` takes the pixel.
    pub fn picking(&self) -> Option<Target> {
        self.picking
    }

    /// The overlay's Escape while the eyedropper waits: the popup comes back instead of
    /// the capture ending. Whether the eyedropper was waiting.
    pub fn back_to_picker(&mut self) -> bool {
        let Some(target) = self.picking.take() else { return false };
        self.picker = Some(Picker::of(target, self.target_color(target)));
        true
    }

    pub fn target_color(&self, target: Target) -> Color {
        match target {
            Target::Stroke => self.color(),
            Target::Fill => self.fill_color,
            Target::Outline => self.text_style.outline_color,
            Target::TextBg => self.text_style.background_color,
        }
    }

    /// The popup's `picked`: its colour goes to its target, and switches a fill, an outline
    /// or a background on.
    fn picked_color<B: Clone>(&mut self, marks: &mut Annotations<B>) {
        let Some(picker) = &self.picker else { return };
        let c = picker.color();
        match picker.target {
            Target::Stroke => self.set(marks, Set::Color(c)),
            Target::Fill => {
                self.set(marks, Set::FillColor(c));
                self.set(marks, Set::Fill(true));
            }
            Target::Outline => {
                self.set(marks, Set::OutlineColor(c));
                self.set(marks, Set::Outline(true));
            }
            Target::TextBg => {
                self.set(marks, Set::TextBgColor(c));
                self.set(marks, Set::TextBg(true));
            }
        }
    }

    /// Closes the colour popup; a stroke colour it leaves joins the recent ones.
    pub fn close_picker(&mut self) {
        if self.picker.take().is_some_and(|p| p.target == Target::Stroke) && self.keeps_recent {
            crate::color::remember(self.color());
        }
    }

    /// A key while the popup is open: hex digits type a colour, applied once it is whole
    /// (six digits, eight with opacity) or on Enter (which also takes the three digit
    /// form); Backspace takes one back; Enter with nothing typed is Done; Escape closes,
    /// and first of all cancels the eyedropper. Every key is taken while the popup is open.
    fn picker_key<B: Clone>(&mut self, key: &Keystroke, marks: &mut Annotations<B>) -> bool {
        if self.picking.is_some() {
            return key.key == "escape" && self.picking.take().is_some();
        }
        let Some(picker) = &mut self.picker else { return false };
        let whole = if picker.target.has_alpha() { 8 } else { 6 };
        let mut accept = false;
        match key.key.as_str() {
            "escape" => self.close_picker(),
            "enter" if picker.typed.is_empty() => {
                self.picked_color(marks);
                self.close_picker();
            }
            "enter" => accept = true,
            "backspace" => _ = picker.typed.pop(),
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_hexdigit() && !key.modifiers.modified() => {
                if picker.typed.len() >= whole {
                    picker.typed.clear();
                }
                picker.typed.push_str(&k.to_ascii_uppercase());
                accept = picker.typed.len() == whole;
            }
            _ => {}
        }
        if accept && let Some(picker) = &mut self.picker {
            let typed = std::mem::take(&mut picker.typed);
            // Something that is not a colour is dropped, as the field does.
            if let Some(c) = crate::color::parse_hex(&typed) {
                *picker = Picker::of(picker.target, c);
                self.picked_color(marks);
            }
        }
        true
    }
}

/// Paints the selection's chrome: each mark's outline as it stands (turned with it), and
/// for a single mark its round handles and the rotation grip on a stalk. `to` maps image
/// pixels to the window's. Never part of the saved picture.
pub fn paint_chrome(chrome: &Chrome, to: impl Fn(Point) -> gpui::Point<gpui::Pixels>, window: &mut gpui::Window) {
    use gpui::{BorderStyle, Bounds, PathBuilder, px, quad, size};
    use unisic_kit::theme::{ACCENT, PRIMARY, rgb};
    let line = |from: Point, to_: Point, window: &mut gpui::Window| {
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(to(from));
        path.line_to(to(to_));
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(ACCENT));
        }
    };
    for o in &chrome.outlines {
        for i in 0..4 {
            line(o[i], o[(i + 1) % 4], window);
        }
    }
    let dot = |p: Point, window: &mut gpui::Window| {
        let (c, d) = (to(p), px(11.));
        let at = Bounds::new(gpui::point(c.x - d / 2., c.y - d / 2.), size(d, d));
        window.paint_quad(quad(at, d / 2., rgb(ACCENT), px(1.), rgb(PRIMARY), BorderStyle::Solid));
    };
    let dashed = |corners: [gpui::Point<gpui::Pixels>; 4], window: &mut gpui::Window| {
        let mut path = PathBuilder::stroke(px(1.)).dash_array(&[px(4.), px(2.)]);
        path.move_to(corners[0]);
        corners[1..].iter().for_each(|&c| path.line_to(c));
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(ACCENT));
        }
    };
    // The Edit tool's rubber band: a dashed accent edge over a faint accent fill.
    if let Some([l, t, r, b]) = chrome.marquee {
        let (a, z) = (to([l, t]), to([r, b]));
        window.paint_quad(gpui::fill(Bounds::from_corners(a, z), unisic_kit::theme::alpha(ACCENT, 40. / 255.)));
        dashed([a, gpui::point(z.x, a.y), z, gpui::point(a.x, z.y)], window);
    }
    // The text being typed: a dashed box round it and an accent caret on a dark edge.
    if let Some((corners, _)) = chrome.typing {
        dashed(corners.map(&to), window);
    }
    if let Some((_, [x, t, b])) = chrome.typing.filter(|_| chrome.caret) {
        let (top, bottom) = (to([x, t]), to([x, b]));
        let bar = |w: f32| Bounds::from_corners(gpui::point(top.x - px(w / 2.), top.y), gpui::point(top.x + px(w / 2.), bottom.y));
        window.paint_quad(gpui::fill(bar(4.), rgb(PRIMARY)));
        window.paint_quad(gpui::fill(bar(2.), rgb(ACCENT)));
    }
    if let (Some(grip), [o, ..]) = (chrome.grip, &chrome.outlines[..]) {
        line([(o[0][0] + o[1][0]) / 2., (o[0][1] + o[1][1]) / 2.], grip, window);
        dot(grip, window);
    }
    chrome.handles.iter().for_each(|&h| dot(h, window));
}

pub fn mods(m: &gpui::Modifiers) -> Mods {
    Mods { shift: m.shift, alt: m.alt, ctrl: m.control }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_type_a_width() {
        let typed = |keys: &[u32]| keys.iter().fold(None, |t, &d| type_width(t, d));
        assert_eq!((typed(&[1]), typed(&[1, 3]), typed(&[6, 4]), typed(&[0]), typed(&[1, 0])), (Some(1), Some(13), Some(64), None, Some(10)));
        assert_eq!((typed(&[6, 5]), typed(&[1, 3, 2]), typed(&[0, 7])), (Some(5), Some(2), Some(7)), "past 64 a new number starts");
    }

    #[test]
    fn a_small_mark_moves_from_its_middle_and_resizes_from_its_corners() {
        let (mut d, mut marks) = (Drawing::default(), <Annotations>::default());
        marks.add(Item::new(Shape::Rect([100., 100.], [116., 116.]), DEFAULT_COLOR, 4.));
        d.selected = vec![0];
        let unit = d.px(1.);
        assert!(d.hold_at(&marks, [108., 108.]).is_none(), "the middle of a 16 px box moves it");
        assert!(matches!(d.hold_at(&marks, [101., 101.]), Some(Hold::Handle(0))), "inside, by the corner, it still resizes");
        assert!(matches!(d.hold_at(&marks, [116. + 8. * unit, 116. + 8. * unit]), Some(Hold::Handle(7))), "outside, a handle reaches as far as ever");
    }

    #[test]
    fn the_spotlight_outside_is_one_option_for_every_spotlight() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let blurs = |marks: &Annotations| marks.items().iter().map(|i| matches!(i.shape, Shape::Spotlight { outside, .. } if outside.blur)).collect::<Vec<_>>();
        d.act(Action::SpotBlur(true), &mut marks, b);
        assert!(d.spot.blur && !marks.can_undo(), "with none drawn it is only the option");
        d.act(Action::Pick(Tool::Spotlight), &mut marks, b);
        for (from, to) in [([10., 10.], [50., 50.]), ([80., 80.], [120., 120.])] {
            d.press(&mut marks, b, from, Mods::default(), |_| None);
            d.move_to(&mut marks, b, to, true, Mods::default());
            d.release(&mut marks, b, to, Mods::default());
        }
        assert_eq!(blurs(&marks), [true, true]);
        d.act(Action::SpotBlur(false), &mut marks, b);
        assert_eq!(blurs(&marks), [false, false], "the drawn ones follow");
        d.act(Action::Undo, &mut marks, b);
        assert_eq!((blurs(&marks), d.spot.blur), (vec![true, true], true), "one undo step, and the option follows it");
        d.act(Action::SpotDim(200.), &mut marks, b);
        d.act(Action::SpotSoft(30.), &mut marks, b);
        let looks: Vec<_> = marks.items().iter().filter_map(|i| match i.shape {
            Shape::Spotlight { outside, .. } => Some(outside),
            _ => None,
        }).collect();
        assert_eq!(looks, [Outside { blur: true, dim: 90, soft: 30 }; 2], "darkness clamped, both restyled");
    }

    #[test]
    fn a_drag_becomes_a_mark_and_the_edit_tool_moves_it() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let none = |_| None;
        let m = Mods::default();
        assert!(!d.press(&mut marks, b, [5., 5.], m, none), "Select leaves the press to the caller");
        d.act(Action::Pick(Tool::Rect), &mut marks, b);
        assert!(d.press(&mut marks, b, [10., 10.], m, none) && d.move_to(&mut marks, b, [60., 40.], true, Mods::default()));
        assert!(d.dragging() && d.pending().count() == 1 && marks.is_empty());
        d.release(&mut marks, b, [60., 40.], Mods::default());
        assert_eq!(marks.items()[0].shape, Shape::Rect([10., 10.], [60., 40.]));

        d.act(Action::Pick(Tool::Edit), &mut marks, b);
        // On the top edge, out of every handle's reach: the mark just drawn is still selected.
        d.press(&mut marks, b, [47.5, 9.], m, none);
        d.move_to(&mut marks, b, [52.5, 19.], true, Mods::default());
        d.release(&mut marks, b, [52.5, 19.], Mods::default());
        assert_eq!(marks.items()[0].shape, Shape::Rect([15., 20.], [65., 50.]));
        assert!(d.chrome(&marks).is_some() && d.delete_selected(&mut marks) && marks.is_empty());

        d.act(Action::Pick(Tool::Eyedropper), &mut marks, b);
        d.press(&mut marks, b, [1., 1.], m, |_| Some([1, 2, 3, 255]));
        assert_eq!(d.color(), [1, 2, 3, 255]);
    }

    fn key(k: &str) -> Keystroke {
        Keystroke { key: k.into(), ..Default::default() }
    }

    #[test]
    fn a_callout_grows_as_it_is_typed_into_and_escape_puts_its_size_back() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 300., 220.]);
        let m = Mods::default();
        d.act(Action::Pick(Tool::Callout), &mut marks, b);
        d.press(&mut marks, b, [60., 200.], m, |_| None);
        d.release(&mut marks, b, [60., 200.], m);
        let placed = d.typing().unwrap().0.bounds();
        "A note long enough that the bubble has to grow around it".split_inclusive(' ').for_each(|word| d.edit_type(word));
        let grown = d.typing().unwrap().0.bounds();
        assert!(grown[1] < placed[1] && grown[3] == placed[3], "up from {placed:?} to {grown:?}, the tail left on its target");
        let (corners, [x, top, bottom]) = d.chrome(&marks).unwrap().typing.unwrap();
        assert!(corners[0][1] < grown[1] && x > grown[0] && x < grown[2] && top < bottom, "a box round the words and a caret in them");
        d.edit_key(&key("escape"), &mut marks, b);
        assert_eq!(marks.items()[0].bounds(), placed);
    }

    #[test]
    fn shift_selects_several_and_they_move_and_go_together() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let (none, m, shift) = (|_| None, Mods::default(), Mods { shift: true, ..Default::default() });
        for x in [10., 60., 110.] {
            marks.add(Item::new(Shape::Rect([x, 10.], [x + 30., 40.]), DEFAULT_COLOR, 4.));
        }
        d.act(Action::Pick(Tool::Edit), &mut marks, b);
        d.press(&mut marks, b, [10., 20.], m, none);
        d.release(&mut marks, b, [10., 20.], m);
        let one = d.chrome(&marks).unwrap();
        assert_eq!((one.outlines.len(), one.handles.len(), one.grip), (1, 8, Some([25., 10. - GRIP_DISTANCE])));
        d.press(&mut marks, b, [110., 20.], shift, none);
        d.release(&mut marks, b, [110., 20.], shift);
        let two = d.chrome(&marks).unwrap();
        assert!(two.outlines.len() == 2 && two.handles.is_empty() && two.grip.is_none(), "several: outlines only");
        // A drag on one of them moves both and leaves the third.
        d.press(&mut marks, b, [10., 20.], m, none);
        d.move_to(&mut marks, b, [10., 70.], true, m);
        d.release(&mut marks, b, [10., 70.], m);
        let tops: Vec<f32> = marks.items().iter().map(|i| i.bounds()[1]).collect();
        assert_eq!(tops, [60., 10., 60.]);
        assert!(d.key(&key("right"), Tool::for_key, &mut marks, b));
        assert_eq!(marks.items()[2].bounds()[0], 111.);
        // Shift on a selected one takes it out; Delete then removes the other only.
        d.press(&mut marks, b, [11., 70.], shift, none);
        d.release(&mut marks, b, [11., 70.], shift);
        assert!(d.delete_selected(&mut marks));
        assert_eq!(marks.items().iter().map(|i| i.bounds()[0]).collect::<Vec<_>>(), [11., 60.]);
        let all = Keystroke { modifiers: gpui::Modifiers { control: true, ..Default::default() }, ..key("a") };
        assert!(d.key(&all, Tool::for_key, &mut marks, b) && d.selection() == [0, 1]);
    }

    #[test]
    fn a_click_selects_and_lends_its_style_and_a_drag_draws() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 300., 300.]);
        let (none, m) = (|_| None, Mods::default());
        let mut blue = Item::new(Shape::Rect([10., 10.], [110., 60.]), [0, 0, 255, 255], 9.);
        blue.fill = true;
        marks.add(blue);
        marks.add(Item::new(Shape::Line([10., 100.], [110., 100.]), DEFAULT_COLOR, 2.));
        d.pick(&mut marks, Tool::Ellipse);
        let click = |d: &mut Drawing, marks: &mut Annotations, p: Point| {
            d.press(marks, b, p, m, none);
            d.release(marks, b, p, m);
        };
        click(&mut d, &mut marks, [60., 10.]);
        assert_eq!((d.selection(), d.color(), d.width, d.fill, d.selected_tool(&marks)), (&[0][..], [0, 0, 255, 255], 9., true, Some(Tool::Rect)));
        // Two quick changes of one option are one undo step, and reach the mark.
        d.set(&mut marks, Set::Width(5.));
        d.set(&mut marks, Set::Width(6.));
        assert_eq!(marks.items()[0].width, 6.);
        d.history(&mut marks, Annotations::undo);
        assert_eq!(marks.items()[0].width, 9.);
        assert_eq!((d.selection().len(), d.color(), d.width, d.fill), (0, DEFAULT_COLOR, DEFAULT_WIDTH, false), "the options come back");
        // A drag from a mark draws through it and lets the selection go.
        click(&mut d, &mut marks, [60., 10.]);
        click(&mut d, &mut marks, [200., 200.]);
        assert!(d.selection().is_empty());
        d.press(&mut marks, b, [60., 100.], m, none);
        d.move_to(&mut marks, b, [62., 101.], true, m);
        assert!(d.pending().count() == 0, "under 4 px it is still a click");
        d.move_to(&mut marks, b, [160., 200.], true, m);
        d.release(&mut marks, b, [160., 200.], m);
        assert_eq!(marks.items()[2].shape, Shape::Ellipse([60., 100.], [160., 200.]));
        // The new box is selected for its handles; a press on its body draws the next one.
        assert_eq!(d.chrome(&marks).unwrap().handles.len(), 8);
        d.press(&mut marks, b, [145., 115.], m, none);
        d.move_to(&mut marks, b, [145., 135.], true, m);
        d.release(&mut marks, b, [145., 135.], m);
        assert_eq!((marks.items().len(), marks.items()[2].bounds()[1]), (4, 100.));
    }

    #[test]
    fn a_marquee_takes_what_it_touches_and_the_block_is_arranged() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 300., 300.]);
        let (none, m) = (|_| None, Mods::default());
        for x in [10., 60., 210.] {
            marks.add(Item::new(Shape::Rect([x, 10.], [x + 30., 40.]), DEFAULT_COLOR, 4.));
        }
        d.pick(&mut marks, Tool::Edit);
        // A mark's reach (its stroke and padding) counts, so the band stays clear of the first.
        d.press(&mut marks, b, [100., 100.], m, none);
        d.move_to(&mut marks, b, [85., 35.], true, m);
        assert_eq!(d.chrome(&marks).unwrap().marquee, Some([85., 35., 100., 100.]));
        d.release(&mut marks, b, [85., 35.], m);
        assert_eq!(d.selection(), [1]);
        d.press(&mut marks, b, [150., 100.], m, none);
        d.move_to(&mut marks, b, [5., 30.], true, m);
        d.release(&mut marks, b, [5., 30.], m);
        assert_eq!(d.selection(), [0, 1]);
        assert!(d.arrange_selected(&mut marks, Arrange::ToFront) && d.selection() == [1, 2]);
        assert_eq!(marks.items()[0].bounds()[0], 210.);
        assert!(d.rotate_selected(&mut marks, 15.) && d.rotate_selected(&mut marks, 15.));
        assert_eq!((marks.items()[0].angle, marks.items()[2].angle), (0., 30.));
        assert!(d.duplicate_selected(&mut marks) && d.selection() == [3, 4] && marks.items()[4].bounds()[0] == 76.);
        let rows = d.list(&marks);
        assert!(rows.len() == 5 && rows[4].selected && !rows[0].selected && rows[0].tool == Some(Tool::Rect));
    }

    #[test]
    fn words_reopen_on_a_double_click_and_escape_puts_them_back() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 400., 400.]);
        marks.add(Item::new(Shape::Text { at: [10., 10.], text: "ab".into() }, DEFAULT_COLOR, 4.));
        assert!(!d.double_click(&mut marks, b, [15., 20.]), "only the Edit tool reopens");
        d.pick(&mut marks, Tool::Edit);
        assert!(d.double_click(&mut marks, b, [15., 20.]) && marks.is_empty() && d.has_pending());
        d.edit_type("c");
        d.edit_key(&key("escape"), &mut marks, b);
        assert_eq!(marks.items()[0].shape, Shape::Text { at: [10., 10.], text: "ab".into() });
        assert!(marks.undo() && marks.is_empty() && marks.redo(), "the cancel left no undo step of its own");
        d.double_click(&mut marks, b, [15., 20.]);
        assert_eq!(d.edit_selection().map(|(r, _)| r), Some(0..2), "reopened words come back selected");
        d.edit_key(&key("end"), &mut marks, b);
        d.edit_type("c");
        d.edit_commit(&mut marks, b);
        assert_eq!(marks.items()[0].shape, Shape::Text { at: [10., 10.], text: "abc".into() });
        // Emptied, the text goes; one undo brings back what it said.
        d.double_click(&mut marks, b, [15., 20.]);
        (0..3).for_each(|_| _ = d.edit_key(&key("backspace"), &mut marks, b));
        d.edit_commit(&mut marks, b);
        assert!(marks.is_empty() && d.selection().is_empty() && marks.undo());
        assert_eq!(marks.items()[0].shape, Shape::Text { at: [10., 10.], text: "abc".into() });
    }

    #[test]
    fn cut_out_stickers_and_the_text_highlighter() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 400., 400.]);
        let (none, m) = (|_| None, Mods::default());
        let drag = |d: &mut Drawing, marks: &mut Annotations, from: Point, to: Point| {
            d.press(marks, b, from, m, none);
            d.move_to(marks, b, to, true, m);
            d.release(marks, b, to, m);
        };
        d.pick(&mut marks, Tool::CutOut);
        drag(&mut d, &mut marks, [120.4, 50.], [40., 70.]);
        assert!(d.cut == Some((true, 40, 120)) && marks.is_empty(), "wider than tall: columns, and no mark");
        drag(&mut d, &mut marks, [40., 50.], [50., 90.]);
        assert_eq!(d.cut, Some((false, 50, 90)));

        d.pick(&mut marks, Tool::Sticker);
        drag(&mut d, &mut marks, [10., 10.], [50., 50.]);
        assert!(marks.is_empty(), "no sticker chosen");
        let picture = Arc::new(Picture::new(20, 10, vec![255; 800]).unwrap());
        d.sticker = Some((picture.clone(), false));
        d.press(&mut marks, b, [200., 200.], m, none);
        d.release(&mut marks, b, [200., 200.], m);
        // An emoji is a 1/8 of the short side high, centred on the click.
        assert_eq!(marks.items()[0].bounds(), [150., 175., 250., 225.]);
        d.sticker = Some((picture, true));
        d.press(&mut marks, b, [10., 300.], m, none);
        d.release(&mut marks, b, [10., 300.], m);
        assert_eq!(marks.items()[1].bounds(), [10., 300., 58., 324.], "the pointer's tip is on the click");
        drag(&mut d, &mut marks, [300., 10.], [340., 110.]);
        assert_eq!(marks.items()[2].bounds(), [300., 50., 340., 70.], "a drag fits it, centred");

        let g = |x: f32, text: &str| Glyph { rect: [x, 350., x + 8., 360.], text: text.into(), line: 0, space_before: false };
        d.glyphs = Some(vec![g(100., "a"), g(110., "b"), g(120., "c")]);
        d.pick(&mut marks, Tool::Highlight);
        drag(&mut d, &mut marks, [102., 355.], [126., 356.]);
        let [l, t, r, b] = unisic_annotate::ocr::overhang([100., 350., 128., 360.], 1., 1.);
        assert_eq!(marks.items()[3].shape, Shape::Band([l, t], [r, b]), "with room for a letter's overhang");
        drag(&mut d, &mut marks, [10., 380.], [60., 381.]);
        assert!(matches!(marks.items()[4].shape, Shape::Highlight(_)), "off the text it stays a stroke");
        d.highlight_mode = HighlightMode::Rect;
        drag(&mut d, &mut marks, [10., 100.], [60., 120.]);
        assert_eq!(marks.items()[5].shape, Shape::Band([10., 100.], [60., 120.]));
    }

    #[test]
    fn a_blur_drag_draws_on_its_own_part_of_the_picture() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let (none, m) = (|_| None, Mods::default());
        // Columns of changing gray, so a pixelate cell differs from the pixels around it.
        let picture = image::RgbaImage::from_fn(200, 200, |x, _| image::Rgba([x as u8, 0, 0, 255]));
        d.act(Action::Pick(Tool::Pixelate), &mut marks, b);
        d.press(&mut marks, b, [40., 40.], m, none);
        d.move_to(&mut marks, b, [140., 90.], true, m);
        let live = d.live(&marks).expect("a pixelate gets a layer of its own");
        let area = live.area(b).unwrap();
        assert_eq!(area, [40., 40., 140., 90.]);
        let image = live.image(area, |[x, y, w, h]| image::imageops::crop_imm(&picture, x, y, w, h).to_image());
        // Exactly what burning it into the whole picture gives there.
        let mut whole = picture.clone();
        unisic_annotate::composite(&mut whole, 200, 200, [0., 0.], &live.items);
        assert_eq!(image, image::imageops::crop_imm(&whole, 40, 40, 100, 50).to_image());
        assert_ne!(image, image::imageops::crop_imm(&picture, 40, 40, 100, 50).to_image());
    }

    #[test]
    fn a_drag_draws_what_it_changes_on_its_own() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let (none, m) = (|_| None, Mods::default());
        marks.add(Item::new(Shape::Rect([10., 10.], [30., 30.]), DEFAULT_COLOR, 2.));
        marks.add(Item::new(Shape::Rect([100., 60.], [180., 140.]), DEFAULT_COLOR, 2.));
        assert!(d.live(&marks).is_none(), "nothing dragged");
        d.act(Action::Pick(Tool::Edit), &mut marks, b);
        // On the left edge, between its handles.
        d.press(&mut marks, b, [100., 80.], m, none);
        d.move_to(&mut marks, b, [120., 80.], true, m);
        let live = d.live(&marks).unwrap();
        assert_eq!((live.skip.as_slice(), live.items[0].shape.clone()), (&[1][..], Shape::Rect([120., 60.], [200., 140.])));
        // Only round the moved mark, cut to the picture; its ink lands where it is.
        let area = live.area(b).unwrap();
        assert!(area[0] > 50. && area[2] == 200. && area[1] > 0., "{area:?}");
        let image = live.image(area, |_| unreachable!("no mark here reads the picture"));
        let at = |x: f32, y: f32| image.get_pixel((x - area[0]) as u32, (y - area[1]) as u32).0;
        assert_eq!((at(120., 100.), at(150., 100.)[3]), (DEFAULT_COLOR, 0));
        d.release(&mut marks, b, [120., 80.], m);
        assert!(d.live(&marks).is_none());
        // A highlighter multiplies with what is under it: no layer of its own.
        d.act(Action::Pick(Tool::Highlight), &mut marks, b);
        d.press(&mut marks, b, [10., 150.], m, none);
        d.move_to(&mut marks, b, [80., 150.], true, m);
        assert!(d.dragging() && d.live(&marks).is_none());
        d.release(&mut marks, b, [80., 150.], m);
        // A cut out's band spans the picture, but only its own strip.
        d.act(Action::Pick(Tool::CutOut), &mut marks, b);
        d.press(&mut marks, b, [5., 40.], m, none);
        d.move_to(&mut marks, b, [8., 70.], true, m);
        assert_eq!(d.live(&marks).and_then(|l| l.area(b)), Some([0., 38., 200., 72.]));
    }

    #[test]
    fn the_grip_turns_a_box() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let (none, m) = (|_| None, Mods::default());
        marks.add(Item::new(Shape::Rect([50., 90.], [150., 110.]), DEFAULT_COLOR, 4.));
        d.act(Action::Pick(Tool::Edit), &mut marks, b);
        d.press(&mut marks, b, [50., 100.], m, none);
        d.release(&mut marks, b, [50., 100.], m);
        let grip = d.chrome(&marks).unwrap().grip.unwrap();
        // The pointer tells the grip, a corner, an edge's middle and the body apart.
        let cursor = |d: &Drawing, p| d.over(&marks, p).map(|o| o.cursor(false));
        use gpui::CursorStyle as C;
        assert_eq!(
            [cursor(&d, grip), cursor(&d, [150., 110.]), cursor(&d, [100., 90.]), cursor(&d, [125., 110.]), cursor(&d, [5., 5.])],
            [Some(C::PointingHand), Some(C::ResizeUpLeftDownRight), Some(C::ResizeUpDown), Some(C::OpenHand), None]
        );
        d.press(&mut marks, b, grip, m, none);
        assert_eq!(d.over(&marks, [0., 0.]).map(|o| o.cursor(true)), Some(C::ClosedHand), "held, wherever the pointer is");
        d.move_to(&mut marks, b, [180., 100.], true, m);
        d.release(&mut marks, b, [180., 100.], m);
        assert_eq!(marks.items()[0].angle, 90.);
        // Turned a quarter, the top edge's handle now drags sideways.
        let top = marks.items()[0].handles()[1];
        assert_eq!(d.over(&marks, top).map(|o| o.cursor(false)), Some(C::ResizeLeftRight));
        assert!(marks.undo() && marks.items()[0].angle == 0., "one undo step");
    }

    #[test]
    fn the_caret_steps_over_whole_graphemes() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 400., 400.]);
        d.act(Action::Pick(Tool::Text), &mut marks, b);
        d.press(&mut marks, b, [10., 10.], Mods::default(), |_| None);
        // A family emoji (five scalars joined), then e with a combining acute.
        d.edit_type("a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}e\u{301}");
        assert!(d.edit_key(&key("backspace"), &mut marks, b));
        d.edit_key(&key("left"), &mut marks, b);
        d.edit_type("b");
        d.edit_key(&key("right"), &mut marks, b);
        d.edit_key(&key("backspace"), &mut marks, b);
        d.edit_key(&key("home"), &mut marks, b);
        d.edit_key(&key("delete"), &mut marks, b);
        d.edit_type("x");
        d.edit_key(&key("end"), &mut marks, b);
        d.edit_type("!");
        assert!(d.edit_key(&key("enter"), &mut marks, b));
        assert!(marks.is_empty(), "Enter breaks the line");
        d.edit_key(&key("backspace"), &mut marks, b);
        assert!(d.edit_key(&Keystroke::parse("ctrl-enter").unwrap(), &mut marks, b));
        assert_eq!(marks.items()[0].shape, Shape::Text { at: [10., 10.], text: "xb!".into() });
    }

    #[test]
    fn altgr_letters_type_and_ctrl_alt_shortcuts_do_not() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 400., 400.]);
        let ctrl_alt = |k: &str, c: Option<&str>| Keystroke {
            modifiers: gpui::Modifiers { control: true, alt: true, ..Default::default() },
            key: k.into(),
            key_char: c.map(Into::into),
        };
        d.act(Action::Pick(Tool::Text), &mut marks, b);
        d.press(&mut marks, b, [10., 10.], Mods::default(), |_| None);
        d.edit_type("x");
        // Windows: AltGr+A and AltGr+L on a Polish layout; Ctrl+Alt+B makes only its own key.
        for k in [ctrl_alt("a", Some("ą")), ctrl_alt("l", Some("ł")), ctrl_alt("b", Some("b"))] {
            d.edit_key(&k, &mut marks, b);
        }
        assert_eq!(d.typing().map(|(i, c, _)| (words(i).to_owned(), c)), Some(("xął".into(), 5)));
        assert!(d.edit_selection().is_none(), "AltGr+A is not Ctrl+A");
        // Ctrl+Alt+A on a US layout makes no letter: it stays the Ctrl+A shortcut.
        d.edit_key(&ctrl_alt("a", None), &mut marks, b);
        assert!(d.edit_selection().is_some());
    }

    #[test]
    fn typed_words_select_with_shift_ctrl_a_and_the_mouse() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 400., 400.]);
        let with = |k: &str, shift: bool, control: bool| Keystroke { modifiers: gpui::Modifiers { shift, control, ..Default::default() }, ..key(k) };
        let selected = |d: &Drawing| d.edit_selection().map(|(r, s)| (r, s.to_owned()));
        d.act(Action::Pick(Tool::Text), &mut marks, b);
        d.press(&mut marks, b, [10., 10.], Mods::default(), |_| None);
        d.edit_type("hello world");
        (0..5).for_each(|_| _ = d.edit_key(&with("left", true, false), &mut marks, b));
        assert_eq!(selected(&d), Some((6..11, "world".into())));
        let boxes = d.edit_boxes(6..11);
        assert!(boxes.len() == 1 && boxes[0][2] - boxes[0][0] > 20. && boxes[0][0] > 10., "one box over the word: {boxes:?}");
        d.edit_type("there");
        assert_eq!(d.typing().map(|(i, c, _)| (words(i).to_owned(), c)), Some(("hello there".into(), 11)));
        // Ctrl+A, the plain left arrow to the selection's start, then Shift+End to the line's end.
        d.edit_key(&with("a", false, true), &mut marks, b);
        assert_eq!(selected(&d).map(|s| s.0), Some(0..11));
        d.edit_key(&key("left"), &mut marks, b);
        assert!(selected(&d).is_none() && d.typing().unwrap().1 == 0);
        d.edit_key(&with("end", true, false), &mut marks, b);
        d.edit_key(&key("backspace"), &mut marks, b);
        d.edit_type("one\ntwo");
        // A press before the second line's word and a drag past its end select it; Down
        // from the first line lands under the caret.
        let at = |d: &Drawing, i: usize| d.edit_boxes(i..i)[0];
        let [x, t, _, bt] = at(&d, 4);
        assert!(d.edit_press([x, (t + bt) / 2.], false, 1));
        assert!(d.move_to(&mut marks, b, [x + 300., (t + bt) / 2.], true, Mods::default()));
        d.release(&mut marks, b, [x + 300., (t + bt) / 2.], Mods::default());
        assert_eq!(selected(&d), Some((4..7, "two".into())));
        // A double click takes the word under it, Shift with a click takes the selection on.
        let [x, t, _, bt] = at(&d, 1);
        assert!(d.edit_press([x, (t + bt) / 2.], false, 2));
        assert_eq!(selected(&d), Some((0..3, "one".into())));
        let [x, t, _, bt] = at(&d, 5);
        d.edit_press([x, (t + bt) / 2.], true, 1);
        d.release(&mut marks, b, [x, (t + bt) / 2.], Mods::default());
        assert_eq!(selected(&d).map(|s| s.0), Some(0..5));
        assert_eq!(d.edit_boxes(0..5).len(), 2, "a box on each line");
        d.edit_key(&key("home"), &mut marks, b);
        d.edit_key(&key("up"), &mut marks, b);
        d.edit_key(&with("down", true, false), &mut marks, b);
        assert_eq!(selected(&d).map(|s| s.0), Some(0..4));
        assert!(!d.edit_press([390., 390.], false, 1), "a press away from the words is not theirs");
        d.edit_type("x");
        d.edit_key(&Keystroke::parse("ctrl-enter").unwrap(), &mut marks, b);
        assert_eq!(marks.items()[0].shape, Shape::Text { at: [10., 10.], text: "xtwo".into() });
    }

    #[test]
    fn a_preedit_shows_until_what_is_committed_takes_its_place() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 400., 400.]);
        d.act(Action::Pick(Tool::Text), &mut marks, b);
        d.press(&mut marks, b, [10., 10.], Mods::default(), |_| None);
        d.edit_type("ab");
        d.edit_key(&key("left"), &mut marks, b);
        // A dead key, then the letter it composed (the platform sends that as a key).
        d.edit_mark("\u{b4}");
        assert_eq!(d.typing().map(|(_, caret, marked)| (caret, marked)), Some((3, Some(1..3))));
        d.edit_type("\u{e9}");
        // An input method's preedit growing, then committed as a word.
        d.edit_mark("ni");
        d.edit_mark("\u{4f60}");
        d.edit_type("\u{4f60}\u{597d}");
        d.edit_mark("x");
        d.edit_mark("");
        assert_eq!(d.typing().map(|(_, caret, marked)| (caret, marked)), Some((9, None)));
        d.edit_key(&Keystroke::parse("ctrl-enter").unwrap(), &mut marks, b);
        assert_eq!(marks.items()[0].shape, Shape::Text { at: [10., 10.], text: "a\u{e9}\u{4f60}\u{597d}b".into() });
    }

    #[test]
    fn the_popup_types_a_hex_and_its_colour_becomes_recent() {
        let _lists = crate::shared_lists();
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        d.act(Action::Pick(Tool::Rect), &mut marks, b);
        d.act(Action::MoreColors, &mut marks, b);
        for k in ["1", "2", "a", "b", "c", "d"] {
            assert!(d.key(&key(k), Tool::for_key, &mut marks, b), "the popup takes every key");
        }
        assert_eq!((d.color(), d.tools.active), ([0x12, 0xAB, 0xCD, 255], Tool::Rect));
        d.act(Action::Hsv(120., 1., 1.), &mut marks, b);
        assert!(d.picker().is_some() && d.color() == [0, 255, 0, 255]);
        d.key(&key("escape"), Tool::for_key, &mut marks, b);
        assert!(d.picker().is_none() && crate::color::recent().contains(&0x00FF00));
    }

    #[test]
    fn a_fill_popup_switches_the_fill_on_keeps_its_opacity_and_is_not_recent() {
        let _lists = crate::shared_lists();
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        d.act(Action::Colors(Target::Fill), &mut marks, b);
        let alpha = d.picker().unwrap().alpha;
        assert_eq!((alpha * 255.).round() as u8, d.fill_color[3]);
        d.act(Action::Hsv(240., 1., 1.), &mut marks, b);
        assert_eq!((d.fill, d.fill_color), (true, [0, 0, 255, FILL_COLOR[3]]));
        d.act(Action::Alpha(1.), &mut marks, b);
        assert_eq!(d.fill_color, [0, 0, 255, 255]);
        for k in ["8", "0", "1", "2", "3", "4", "5", "6"] {
            d.key(&key(k), Tool::for_key, &mut marks, b);
        }
        assert_eq!(d.fill_color, [0x12, 0x34, 0x56, 0x80], "AARRGGBB");
        for k in ["f", "0", "0", "enter"] {
            d.key(&key(k), Tool::for_key, &mut marks, b);
        }
        assert_eq!(d.fill_color, [255, 0, 0, 255], "RGB on Enter");
        assert!(d.picker().is_some());
        d.act(Action::PickerDone, &mut marks, b);
        assert!(d.picker().is_none() && !crate::color::recent().contains(&0xFF0000));
        d.act(Action::Colors(Target::Outline), &mut marks, b);
        d.act(Action::Hsv(0., 0., 1.), &mut marks, b);
        d.act(Action::Colors(Target::TextBg), &mut marks, b);
        d.act(Action::Hsv(120., 1., 1.), &mut marks, b);
        let t = &d.text_style;
        assert_eq!((t.outlined, t.outline_color, t.background, t.background_color), (true, [255; 4], true, [0, 255, 0, 179]));
    }

    #[test]
    fn the_popups_eyedropper_takes_a_pixel_and_reopens_the_popup() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        d.act(Action::Pick(Tool::Rect), &mut marks, b);
        d.act(Action::Colors(Target::Outline), &mut marks, b);
        d.act(Action::Eyedrop, &mut marks, b);
        assert!(d.picker().is_none() && d.picking() == Some(Target::Outline));
        assert!(d.press(&mut marks, b, [5., 5.], Mods::default(), |_| Some([9, 8, 7, 255])));
        assert!(marks.is_empty() && !d.has_pending(), "the press draws nothing");
        let p = d.picker().unwrap();
        assert_eq!((p.target, p.color(), d.picking()), (Target::Outline, [9, 8, 7, 255], None));
        assert_eq!(d.text_style.outline_color, [0, 0, 0, 255], "applied only by Done or a change");
        d.act(Action::PickerDone, &mut marks, b);
        assert_eq!((d.text_style.outline_color, d.text_style.outlined), ([9, 8, 7, 255], true));
        // Escape cancels the picking first, and nothing reopens.
        d.act(Action::MoreColors, &mut marks, b);
        d.act(Action::Eyedrop, &mut marks, b);
        assert!(d.key(&key("escape"), Tool::for_key, &mut marks, b));
        assert!(d.picking().is_none() && d.picker().is_none());
        // The overlay's Escape brings the popup back instead.
        d.act(Action::MoreColors, &mut marks, b);
        d.act(Action::Eyedrop, &mut marks, b);
        assert!(d.back_to_picker() && d.picking().is_none() && d.picker().is_some());
        assert!(!d.back_to_picker(), "only while the eyedropper waits");
    }
}
