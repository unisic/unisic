//! ToolPropsBar.qml: the options of the active tool, the same cells on the overlay's pill and
//! in the editor.

use crate::{
    Drawing, Prop, Tool,
    draw::{HighlightMode, Picker, Target},
    presets,
};
use gpui::{
    AnyElement, App, DispatchPhase, Div, FontWeight, KeyDownEvent, Stateful, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, RenderImage, Rgba, SharedString, Window, canvas, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};
use std::{
    rc::Rc,
    sync::{Arc, OnceLock},
};
use unisic_annotate::{BLUR, Color, Head, Outside};
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{anim::*, combo::combo_box, kit::*, number::number_field, theme::*};

/// What a chip or an option asks of the drawing. `Drawing::act` carries out all of them
/// but the two a host owns (`AllStickers`, `PictureFile`); after `Sticker` the host
/// rasterises `Drawing::sticker_name`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Pick(Tool),
    Shapes,
    Undo,
    Redo,
    /// A palette or a recent dot: the stroke colour.
    Color(u32),
    /// Opens the stroke colour popup.
    MoreColors,
    /// Opens the popup for a fill, a text outline or a text background (or the stroke).
    Colors(Target),
    /// The popup's pick: hue in degrees, saturation, value.
    Hsv(f32, f32, f32),
    /// The popup's opacity, 0 to 1.
    Alpha(f32),
    /// The popup's eyedropper: it closes and the next press on the picture picks.
    Eyedrop,
    /// The popup's Done, and a press outside it or Escape.
    PickerDone,
    PickerClose,
    /// How opaque lines are, in percent.
    Opacity(f32),
    /// How opaque the fill is, in percent; asking for one turns the fill on.
    FillOpacity(f32),
    Width(f32),
    SpotRound(bool),
    SpotBlur(bool),
    /// How dark the spotlights' outside is, in percent.
    SpotDim(f32),
    /// How soft its blur; asking for one turns the blur on.
    SpotSoft(f32),
    MeasureBox(bool),
    HighlightMode(HighlightMode),
    Head(Head),
    Fill(bool),
    StepSize(f32),
    Zoom(f32),
    Blur(f32),
    Radius(f32),
    /// An index into `sticker_choices`: the pointer, then the quick stickers.
    Sticker(usize),
    /// "All stickers…": the host opens its sticker library.
    AllStickers,
    /// "Picture from a file…": the host asks for a file and inserts it.
    PictureFile,
    /// An index into `fonts`, 0 the default font.
    Font(usize),
    FontSize(f32),
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Outline(bool),
    TextBg(bool),
    PresetSave,
    PresetApply(usize),
    PresetRemove(usize),
}

pub type Act = Rc<dyn Fn(Action, &mut Window, &mut App)>;

pub const CHIP: f32 = 40.;
pub const GAP: f32 = 5.;
/// The overlay toolbar's glyph size.
pub const OVERLAY_ICON: f32 = 24.;
/// ToolChip's own icon size, which the bar's chips keep.
const CHIP_ICON: f32 = 18.;
const DOT: f32 = 26.;
/// ToolPropsBar's Flow and Row spacing.
const PROPS_GAP: f32 = 6.;
/// arrowHeadStyle's order, the bar combo's.
const HEADS: [Head; 4] = [Head::Filled, Head::Open, Head::Both, Head::BothOpen];
const HEAD_LABELS: [&str; 4] = ["Filled head", "Open head", "Double head", "Double open head"];
/// The segmented controls' order: Open, Filled, Both.
const HEAD_SEGMENTS: [(Head, &str, &str); 4] =
    [(Head::Open, "Open", "line-arrow"), (Head::Filled, "Filled", "line-head-filled"), (Head::Both, "Both", "line-head-both-filled"), (Head::BothOpen, "Both open", "line-head-both")];
/// The pill's Thin, Medium, Thick: the width and the height of the bar drawn for it.
const WIDTH_SEGMENTS: [(f32, &str, f32); 3] = [(2., "Thin", 2.), (4., "Medium", 4.), (8., "Thick", 7.)];
/// Every limit's floor.
const FLOOR: f32 = 160.;
/// A titled cell's title line (fontM), the gap under it and the gap under the cell.
const TITLE_H: f32 = 20.;
const TITLE_GAP: f32 = 10.;
const TITLE_BOTTOM: f32 = 12.;

pub fn divider() -> Div {
    div().w(px(1.)).h(px(28.)).flex_none().bg(DIVIDER)
}

/// A tool's chip with an `icon` px glyph from `icons`, its shortcut in the label.
pub fn tool_chip_for(t: Tool, icons: &crate::tools::Icons, icon: f32, active: bool, act: &Act) -> AnyElement {
    let act = act.clone();
    icons.chip(t, icon, t.spec().label_with_shortcut(), active, true).on_click(move |_, w, cx| act(Action::Pick(t), w, cx)).into_any_element()
}

/// Where the bar sits, which decides how a width, an arrowhead and the colour opener look.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Variant {
    /// The overlay's sub-bar and the editor's top layout.
    Bar,
    /// The editor's floating layout.
    Pill,
    /// The editor's panels layout: titled sections, a slider for the width.
    Inspector,
}

/// What a host says about the bar it wants.
pub struct Bar<'a> {
    pub variant: Variant,
    /// The room across, 0 for as wide as the cells are.
    pub max_width: f32,
    /// What a group of dots or stickers wraps to (the same room, before any balancing).
    pub group_limit: f32,
    /// Whether the recent colours follow the palette (the editor; the overlay has none).
    pub recent: bool,
    /// The sticker row after the pointer: `presets::quick_stickers()`.
    pub quick_stickers: &'a [String],
    /// stickerArt: a picture for each of `quick_stickers`, None (or none at all) for the
    /// emoji as the font draws it.
    pub sticker_art: &'a [Option<Arc<RenderImage>>],
    /// `fonts(cx)`.
    pub fonts: &'static [&'static str],
    /// The host's stickers, swatches and presets rings, kept over frames: each group is
    /// then one Tab stop. None leaves every item a stop of its own.
    pub rings: Option<&'a [Rc<Ring>; 3]>,
}

static FONTS: OnceLock<Vec<&'static str>> = OnceLock::new();

/// The font combo's list: "Default font", then the system's families by name.
pub fn fonts(cx: &App) -> &'static [&'static str] {
    FONTS.get_or_init(|| {
        let mut names = cx.text_system().all_font_names();
        names.sort_unstable();
        names.dedup();
        // Leaked once: the kit's combo lists static strings.
        std::iter::once("Default font").chain(names.into_iter().map(|n| &*n.leak())).collect()
    })
}

/// The family `Action::Font(index)` means, "" for the default.
pub(crate) fn family_at(index: usize) -> Option<String> {
    if index == 0 { Some(String::new()) } else { FONTS.get()?.get(index).map(|f| (*f).to_owned()) }
}

/// The sticker chips in order: the pointer, then the quick row.
pub fn sticker_choices(quick: &[String]) -> impl Iterator<Item = &str> {
    std::iter::once(presets::POINTER).chain(quick.iter().map(String::as_str))
}

/// showWidth: the highlighter has a width only while it draws freehand.
pub fn show_width(props: &[Prop], mode: HighlightMode) -> bool {
    props.contains(&Prop::Width) && (!props.contains(&Prop::HighlightMode) || mode == HighlightMode::Freehand)
}

/// The highlighter only rounds in Rect mode, and a spotlight only when rectangular.
pub fn show_radius(props: &[Prop], mode: HighlightMode, spot_round: bool) -> bool {
    props.contains(&Prop::Radius) && (!props.contains(&Prop::HighlightMode) || mode == HighlightMode::Rect) && (!props.contains(&Prop::SpotlightShape) || !spot_round)
}

/// presetsVisible: anything but a spotlight's shape, a blur's strength, corner radius alone
/// and the stickers can go in a preset.
pub fn presets_visible(props: &[Prop]) -> bool {
    props.iter().any(|p| !matches!(p, Prop::SpotlightShape | Prop::Blur | Prop::Sticker | Prop::Radius))
}

/// The bar's cells, each one unit of wrapping, in their order.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cell {
    MeasureMode,
    SpotlightShape,
    SpotlightOutside,
    Stickers,
    StickerMore,
    HighlightMode,
    Color,
    Opacity,
    WidthSlider,
    ArrowSegments,
    PillStroke,
    BarStroke,
    StepSize,
    Zoom,
    Blur,
    Fill,
    Radius,
    Font,
    FontStyle,
    TextDress,
    Presets,
}

/// The cells `props` shows for these options.
pub fn cell_list(props: &[Prop], variant: Variant, mode: HighlightMode, spot_round: bool) -> Vec<Cell> {
    let has = |p| props.contains(&p);
    let width = show_width(props, mode);
    let (bar, pill, inspector) = (variant == Variant::Bar, variant == Variant::Pill, variant == Variant::Inspector);
    [
        (Cell::MeasureMode, has(Prop::MeasureMode)),
        (Cell::SpotlightShape, has(Prop::SpotlightShape)),
        (Cell::SpotlightOutside, has(Prop::SpotlightShape)),
        (Cell::Stickers, has(Prop::Sticker)),
        (Cell::StickerMore, has(Prop::Sticker)),
        (Cell::HighlightMode, has(Prop::HighlightMode)),
        (Cell::Color, has(Prop::Stroke)),
        // The highlighter's ink blends with the picture instead.
        (Cell::Opacity, has(Prop::Stroke) && !has(Prop::HighlightMode)),
        (Cell::WidthSlider, inspector && width),
        (Cell::ArrowSegments, inspector && has(Prop::Arrowhead)),
        (Cell::PillStroke, pill && (width || has(Prop::Arrowhead))),
        (Cell::BarStroke, bar && (width || has(Prop::Arrowhead) || (has(Prop::Width) && has(Prop::Fill)))),
        (Cell::StepSize, has(Prop::StepSize)),
        (Cell::Zoom, has(Prop::Zoom)),
        (Cell::Blur, has(Prop::Blur)),
        (Cell::Fill, has(Prop::Fill)),
        (Cell::Radius, show_radius(props, mode, spot_round)),
        (Cell::Font, has(Prop::Font)),
        (Cell::FontStyle, has(Prop::Font)),
        (Cell::TextDress, has(Prop::Font)),
        (Cell::Presets, presets_visible(props)),
    ]
    .into_iter()
    .filter_map(|(cell, shown)| shown.then_some(cell))
    .collect()
}

/// Whether a cell has a divider before it and after it. One at a line's edge is not
/// drawn but keeps its place (see `props`).
pub fn dividers(cell: Cell, props: &[Prop], variant: Variant, mode: HighlightMode, spot_round: bool) -> (bool, bool) {
    let has = |p| props.contains(&p);
    let inspector = variant == Variant::Inspector;
    match cell {
        // The inspector's titled sections stand apart without one.
        Cell::SpotlightShape => (false, !inspector),
        Cell::SpotlightOutside => (false, !inspector && show_radius(props, mode, spot_round)),
        Cell::MeasureMode | Cell::Stickers | Cell::StickerMore | Cell::HighlightMode | Cell::FontStyle => (false, true),
        Cell::Color if has(Prop::HighlightMode) => (false, !inspector && (show_width(props, mode) || show_radius(props, mode, spot_round))),
        Cell::Color => (false, false),
        Cell::Opacity => (false, !inspector && (show_width(props, mode) || has(Prop::Fill))),
        Cell::PillStroke | Cell::BarStroke => (false, has(Prop::Width) && has(Prop::Fill)),
        Cell::StepSize | Cell::Zoom | Cell::Font => (!inspector && has(Prop::Stroke), false),
        Cell::Presets => (!inspector, false),
        Cell::WidthSlider | Cell::ArrowSegments | Cell::Blur | Cell::Fill | Cell::Radius | Cell::TextDress => (false, false),
    }
}

/// Where a Flow puts items of these widths: the line and the x of each, the widest line
/// and how many lines.
#[derive(Clone, PartialEq, Debug)]
pub struct Flow {
    pub at: Vec<(usize, f32)>,
    pub width: f32,
    pub lines: usize,
}

/// wrappedWidth's walk: an item goes on the line unless it would pass `limit` and is not
/// the line's first, so one wider than the limit sits alone and sticks out.
pub fn flow(widths: &[f32], gap: f32, limit: f32) -> Flow {
    let (mut at, mut line, mut x, mut width) = (Vec::with_capacity(widths.len()), 0, 0f32, 0f32);
    for (i, &w) in widths.iter().enumerate() {
        if i > 0 {
            if x + gap + w > limit {
                (line, x) = (line + 1, 0.);
            } else {
                x += gap;
            }
        }
        at.push((line, x));
        x += w;
        width = width.max(x);
    }
    Flow { at, width, lines: if widths.is_empty() { 0 } else { line + 1 } }
}

/// The narrowest flow with as many lines as `limit` gives (flowBalanced, and a balanced
/// DotGroup: 5, 5, 3 rather than 6, 6, 1).
pub fn balanced(widths: &[f32], gap: f32, limit: f32) -> Flow {
    let wide = flow(widths, gap, limit);
    // A narrower flow's width is some run of items, so those are the only candidates.
    let mut runs: Vec<f32> = (0..widths.len()).flat_map(|a| (a..widths.len()).map(move |b| widths[a..=b].iter().sum::<f32>() + gap * (b - a) as f32)).collect();
    runs.sort_by(f32::total_cmp);
    runs.into_iter().filter(|&w| w < wide.width).map(|w| flow(widths, gap, w)).find(|f| f.lines == wide.lines).unwrap_or(wide)
}

/// A DotGroup's limit: the group limit (no less than 160) less what shares its cell.
fn group_room(group_limit: f32, reserve: f32) -> f32 {
    if group_limit <= 0. { f32::INFINITY } else { group_limit.max(FLOOR) - reserve }
}

fn percent(opacity: u8) -> f32 {
    (f32::from(opacity) / 2.55).round()
}

fn rgb_of([r, g, b, _]: Color) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

/// A Figma/Paper-style numeric scrub field: click to type, drag horizontally to scrub,
/// scroll wheel or Up/Down arrows to step.
fn num_field(id: &'static str, name: &'static str, value: f32, range: (f32, f32), unit: &'static str, action: fn(f32) -> Action, act: &Act) -> unisic_kit::number::NumberField {
    let act = act.clone();
    number_field(id, value, range)
        .unit(unit)
        .named(name)
        .on_change(move |v, w, cx| act(action(v), w, cx))
}

/// One control with its width and height.
type Item = (AnyElement, f32, f32);

struct Built {
    items: Vec<Item>,
    /// The inspector's section title, the value at its right and a color swatch before it.
    title: Option<(&'static str, Option<String>, Option<u32>)>,
}

/// One item of a group: a control the keyboard reaches, or the rule between two runs.
enum Dot {
    Stop(Animated<Stateful<Div>>),
    Rule(AnyElement),
}

/// A group's ring with the item Tab lands on, and what a screen reader says of the group.
struct Roving<'a> {
    ring: Option<&'a Rc<Ring>>,
    entry: usize,
    name: &'static str,
    hint: &'static str,
}

/// Items laid where `flow` put them, lines `pitch` apart. DotGroup's keys: Left and Right
/// walk the keyboard along the items and stop at the ends; Space picks, the item's own key.
/// With a ring the group is one Tab stop, entered at `entry`.
fn group(items: Vec<Dot>, roving: Roving, flow: &Flow, item_h: f32) -> Item {
    let h = flow.lines as f32 * (item_h + PROPS_GAP) - PROPS_GAP;
    let n = items.iter().filter(|d| matches!(d, Dot::Stop(_))).count();
    if let Some(ring) = roving.ring {
        ring.keep(n);
    }
    let entry = roving.entry.min(n.saturating_sub(1));
    let mut i = 0;
    let placed: Vec<Div> = items
        .into_iter()
        .zip(&flow.at)
        .map(|(dot, &(line, x))| {
            let cell = div().absolute().left(px(x)).top(px(line as f32 * (item_h + PROPS_GAP)));
            let stop = match dot {
                Dot::Rule(rule) => return cell.child(rule),
                Dot::Stop(stop) => stop,
            };
            let (at, ring) = (i, roving.ring.cloned());
            i += 1;
            cell.child(match &ring {
                Some(ring) => stop.in_ring(ring, at, at == entry),
                None => stop,
            })
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                if e.keystroke.modifiers.modified() {
                    return;
                }
                let by = match e.keystroke.key.as_str() {
                    "left" => -1,
                    "right" => 1,
                    _ => return,
                };
                match &ring {
                    Some(ring) => ring.step(at, by, window, cx),
                    None if by < 0 && at > 0 => window.focus_prev(cx),
                    None if by > 0 && at + 1 < n => window.focus_next(cx),
                    None => {}
                }
                cx.stop_propagation();
            })
        })
        .collect();
    let all = div().id(roving.name).role(gpui::Role::Group).aria_label(roving.name).aria_description(roving.hint).relative().flex_none().w(px(flow.width)).h(px(h.max(0.))).children(placed);
    (all.into_any_element(), flow.width, h.max(0.))
}

/// Presses and drags of the left button over the parent, as a point in it and its size.
/// `stop` keeps every press from what lies under (the canvas under a popup).
fn pointer_area(stop: bool, on: impl Fn((f32, f32), (f32, f32), bool, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let on = Rc::new(on);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let local = move |p: Point<Pixels>| (f32::from(p.x - bounds.origin.x), f32::from(p.y - bounds.origin.y));
            let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let down = on.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && bounds.contains(&e.position) {
                    if stop {
                        cx.stop_propagation();
                    }
                    if e.button == MouseButton::Left {
                        down(local(e.position), size, true, window, cx);
                    }
                }
            });
            let drag = on.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && bounds.contains(&e.position) && e.pressed_button == Some(MouseButton::Left) {
                    if stop {
                        cx.stop_propagation();
                    }
                    drag(local(e.position), size, false, window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

enum Face {
    Icon(&'static str),
    /// A bar this high, the pill's picture of a width.
    Line(f32),
}

/// ToolPropsBar's Segmented. Icons only (the pill): 38x32 buttons in a 38 high tray, the
/// label as the tip. Labelled and `fill` wide (the inspector): icon and label in 30 high
/// buttons that share a 36 high tray.
fn segments(id: &'static str, name: &'static str, options: Vec<(Face, &'static str, Action)>, current: Option<usize>, fill: Option<f32>, act: &Act) -> Item {
    let n = options.len() as f32;
    let (button_w, button_h, tray_h) = match fill {
        Some(fill) => ((fill - 6. - 2. * (n - 1.)) / n, 30., 36.),
        None => (38., 32., 38.),
    };
    let w = fill.unwrap_or(6. + n * 38. + 2. * (n - 1.));
    // Too narrow for icon and label side by side (four heads in the inspector): the icon,
    // and the label as the tip.
    let labelled = fill.is_some() && button_w >= 76.;
    let count = options.len();
    let radius = if fill.is_some() { 6. } else { 9. };
    let buttons = options.into_iter().enumerate().map(move |(ix, (face, label, action))| {
        let on = current == Some(ix);
        let act = act.clone();
        let ink = if on { rgb(TEXT_PRIMARY) } else { TEXT_SECONDARY.rgba() };
        let face = match face {
            Face::Icon(name) => icon(name, 15.).text_color(ink).into_any_element(),
            Face::Line(h) => div().w(px(16.)).h(px(h)).rounded(px(h / 2.)).bg(ink).into_any_element(),
        };
        div()
            .id((id, ix))
            .role(gpui::Role::RadioButton)
            .aria_label(label)
            .aria_selected(on)
            .relative()
            .w(px(button_w))
            .h(px(button_h))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded(px(radius))
            .cursor_pointer()
            .child(face)
            .when(labelled, |d| d.child(txt(FONT_S).text_color(ink).when(on, |t| t.font_weight(FontWeight::SEMIBOLD)).child(label)))
            .on_click(move |_, w, cx| act(action, w, cx))
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                if e.keystroke.modifiers.modified() {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "left" if ix > 0 => {
                        window.focus_prev(cx);
                        cx.stop_propagation();
                    }
                    "right" if ix + 1 < count => {
                        window.focus_next(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            })
            .fade((id, ix), f32::from(u8::from(on)), ANIM_FAST, move |d, t, h| {
                d.bg(state_bg(t, h, rgb(if fill.is_some() { SECONDARY } else { TERTIARY }), ACCENT_10.rgba())).when(h > 0. && !labelled, |d| d.child(hover_tip(label.into(), h)))
            })
            .tab_stop(0., radius)
    });
    let tray = div()
        .id(id)
        .role(gpui::Role::RadioGroup)
        .aria_label(name)
        .w(px(w))
        .h(px(tray_h))
        .p(px(3.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .map(|d| if fill.is_some() { d.rounded(px(9.)).bg(rgb(PRIMARY)).border_1().border_color(ACCENT_10).p(px(2.)) } else { d.rounded(px(RADIUS_M)).bg(alpha(BACKGROUND_DEEP, 0.55)) })
        .children(buttons);
    (tray.into_any_element(), w, tray_h)
}

/// One cell's controls, each with its size.
fn build(cell: Cell, state: &Drawing, props: &[Prop], bar: &Bar, act: &Act) -> Built {
    let inspector = bar.variant == Variant::Inspector;
    let text = &state.text_style;
    let chip = |icon: &'static str, label: &'static str, active: bool, action: Action| -> Item {
        let act = act.clone();
        (tool_chip(icon, CHIP_ICON, label, active, true).on_click(move |_, w, cx| act(action, w, cx)).into_any_element(), CHIP, CHIP)
    };
    let glyph = |glyph: &'static str, label: &'static str, active: bool, action: Action| -> Item {
        let act = act.clone();
        (glyph_chip(glyph, glyph, label, active).on_click(move |_, w, cx| act(action, w, cx)).into_any_element(), CHIP, CHIP)
    };
    // Chips of one choice sit 4 apart.
    let modes = |chips: Vec<Item>| -> Item {
        let w = chips.len() as f32 * (CHIP + 4.) - 4.;
        (div().flex().flex_none().gap(px(4.)).children(chips.into_iter().map(|c| c.0)).into_any_element(), w, CHIP)
    };
    // A colour's dot that opens its popup; the ring says the colour is in use.
    let opener = |id: &'static str, name: &'static str, color: Color, on: bool, target: Target| -> Item {
        let act = act.clone();
        let dot = color_dot(id, rgb_of(color), on).aria_label(arg(name, &[&crate::color::to_hex(color)])).on_click(move |_, w, cx| act(Action::Colors(target), w, cx));
        (dot.into_any_element(), DOT, DOT)
    };
    // A numeric scrub field under its caption (86x28), for Bar and Pill layouts.
    let captioned = |id: &'static str, name: &'static str, caption: &'static str, value: f32, range: (f32, f32), unit: &'static str, action: fn(f32) -> Action| -> Item {
        let field = num_field(id, name, value, range, unit, action, act).w(px(86.)).h(px(28.));
        let caption = txt(10.).text_color(TEXT_TERTIARY).child(caption);
        let cell = div().flex().flex_col().flex_none().items_center().gap(px(2.)).child(caption).child(field);
        (cell.into_any_element(), 86., (10. * LINE_HEIGHT).ceil() + 2. + 28.)
    };
    let opacity = |id: &'static str, name: &'static str, value: u8, action: fn(f32) -> Action| captioned(id, name, tr("Opacity"), percent(value), (0., 100.), "%", action);
    let untitled = |items: Vec<Item>| Built { items, title: None };
    // A compact Figma/Paper inspector row: label on the left, numeric scrub field on the right.
    let inspector_num = |id: &'static str, label: &'static str, name: &'static str, value: f32, range: (f32, f32), unit: &'static str, action: fn(f32) -> Action| {
        let w = bar.max_width.max(FLOOR);
        let field = num_field(id, name, value, range, unit, action, act).w(px(88.)).h(px(30.));
        let row = div()
            .w(px(w))
            .h(px(34.))
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(txt(FONT_M).font_weight(FontWeight::MEDIUM).text_color(rgb(TEXT_PRIMARY)).child(label))
            .child(field);
        untitled(vec![(row.into_any_element(), w, 34.)])
    };
    match cell {
        Cell::MeasureMode => untitled(vec![modes(vec![
            chip(Tool::Measure.spec().icon, tr("Distance"), !state.measure_box, Action::MeasureBox(false)),
            chip(Tool::Rect.spec().icon, trc("ToolPropsBar", "Size"), state.measure_box, Action::MeasureBox(true)),
        ])]),
        Cell::SpotlightShape if inspector => {
            let options = vec![(Face::Icon(Tool::Rect.spec().icon), tr("Rectangle"), Action::SpotRound(false)), (Face::Icon(Tool::Ellipse.spec().icon), tr("Ellipse"), Action::SpotRound(true))];
            let shape = segments("spot-shape", tr("Spotlight shape"), options, Some(usize::from(state.spot_round)), Some(bar.max_width.max(FLOOR)), act);
            Built { items: vec![shape], title: Some((tr("Shape"), None, None)) }
        }
        Cell::SpotlightShape => untitled(vec![modes(vec![
            chip(Tool::Rect.spec().icon, tr("Rectangle"), !state.spot_round, Action::SpotRound(false)),
            chip(Tool::Ellipse.spec().icon, tr("Ellipse"), state.spot_round, Action::SpotRound(true)),
        ])]),
        // The inspector has the room for words: labelled segments, then the two values side
        // by side under captions as large as the other sections' text.
        Cell::SpotlightOutside if inspector => {
            let (spot, (dim_lo, dim_hi), (soft_lo, soft_hi)) = (state.spot, Outside::DIM, Outside::SOFT);
            let w = bar.max_width.max(FLOOR);
            let options = vec![(Face::Icon(Tool::Spotlight.spec().icon), tr("Darken"), Action::SpotBlur(false)), (Face::Icon(Tool::Blur.spec().icon), tr("Darken and blur"), Action::SpotBlur(true))];
            let mode = segments("spot-outside", tr("Outside the spotlight"), options, Some(usize::from(spot.blur)), Some(w), act);
            let half = (w - 8.) / 2.;
            let field = |caption: &'static str, input: unisic_kit::number::NumberField| {
                div().flex().flex_col().gap(px(4.)).w(px(half)).child(txt(FONT_S).text_color(TEXT_SECONDARY).child(caption)).child(input.w(px(half)).h(px(30.)))
            };
            let dim = num_field("spot-dim", tr("How dark the outside is"), spot.dim as f32, (dim_lo as f32, dim_hi as f32), "%", Action::SpotDim, act);
            let soft = num_field("spot-soft", tr("How soft the outside's blur is"), spot.soft as f32, (soft_lo as f32, soft_hi as f32), "", Action::SpotSoft, act);
            let row = div().flex().gap(px(8.)).w(px(w)).child(field(tr("Darkness"), dim)).child(field(tr("Blur"), soft));
            let h = mode.2 + 10. + (FONT_S * LINE_HEIGHT).ceil() + 4. + 30.;
            let column = div().flex().flex_col().gap(px(10.)).w(px(w)).child(mode.0).child(row);
            Built { items: vec![(column.into_any_element(), w, h)], title: Some((tr("Outside"), None, None)) }
        }
        // The outside every spotlight shares: its own cell, after a divider.
        Cell::SpotlightOutside => {
            let (spot, (dim_lo, dim_hi), (soft_lo, soft_hi)) = (state.spot, Outside::DIM, Outside::SOFT);
            untitled(vec![
                modes(vec![
                    chip(Tool::Spotlight.spec().icon, tr("Darken outside"), !spot.blur, Action::SpotBlur(false)),
                    chip(Tool::Blur.spec().icon, tr("Darken and blur outside"), spot.blur, Action::SpotBlur(true)),
                ]),
                captioned("spot-dim", tr("How dark the outside is"), tr("Darkness"), spot.dim as f32, (dim_lo as f32, dim_hi as f32), "%", Action::SpotDim),
                captioned("spot-soft", tr("How soft the outside's blur is"), tr("Blur"), spot.soft as f32, (soft_lo as f32, soft_hi as f32), "", Action::SpotSoft),
            ])
        }
        Cell::Stickers => {
            let chips: Vec<Dot> = sticker_choices(bar.quick_stickers)
                .enumerate()
                .map(|(i, name)| {
                    let (act, on) = (act.clone(), state.sticker_name == name);
                    let chip = match bar.sticker_art.get(i.wrapping_sub(1)).cloned().flatten() {
                        _ if i == 0 => tool_chip("line-cursor", CHIP_ICON, tr("Mouse pointer"), on, true),
                        Some(art) => picture_chip(("sticker", i), art, "", on).aria_label(name.to_owned()),
                        None => glyph_chip(("sticker", i), name.to_owned(), "", on).aria_label(name.to_owned()),
                    };
                    Dot::Stop(chip.on_click(move |_, w, cx| act(Action::Sticker(i), w, cx)))
                })
                .collect();
            let entry = sticker_choices(bar.quick_stickers).position(|name| state.sticker_name == name).unwrap_or(0);
            let roving = Roving { ring: bar.rings.map(|r| &r[0]), entry, name: tr("Sticker"), hint: tr("Left and right arrows move between the stickers, Space picks one") };
            let flow = balanced(&vec![CHIP; chips.len()], PROPS_GAP, group_room(bar.group_limit, 7.));
            untitled(vec![group(chips, roving, &flow, CHIP)])
        }
        Cell::StickerMore => {
            untitled(vec![modes(vec![chip("view-more", tr("All stickers…"), false, Action::AllStickers), chip("line-image", tr("Picture from a file…"), false, Action::PictureFile)])])
        }
        Cell::HighlightMode => {
            let mode = |tool: Tool, label, m| chip(tool.spec().icon, label, state.highlight_mode == m, Action::HighlightMode(m));
            let under = glyph("U", tr("Underline"), state.highlight_mode == HighlightMode::Underline, Action::HighlightMode(HighlightMode::Underline));
            untitled(vec![modes(vec![mode(Tool::Pen, tr("Freehand"), HighlightMode::Freehand), mode(Tool::Rect, tr("Rectangle"), HighlightMode::Rect), mode(Tool::Text, tr("Text"), HighlightMode::Text), under])])
        }
        Cell::Color => {
            let color = rgb_of(state.color());
            let dot = if bar.variant == Variant::Pill { 24. } else { DOT };
            let palette = swatches();
            let recent = if bar.recent { crate::color::shown_recent(&crate::color::recent(), &palette) } else { Vec::new() };
            let mut widths = vec![dot; palette.len()];
            if !recent.is_empty() {
                widths.push(1.);
                widths.extend(vec![dot; recent.len()]);
            }
            let flow = flow(&widths, PROPS_GAP, group_room(bar.group_limit, if inspector { 34. } else { 43. }));
            let a_dot = |id: (&'static str, usize), name: &'static str, c: u32| {
                let act = act.clone();
                Dot::Stop(color_dot_sized(id, c, c == color, dot).aria_label(arg(name, &[&format!("#{c:06x}")])).on_click(move |_, w, cx| act(Action::Color(c), w, cx)))
            };
            let mut dots: Vec<Dot> = palette.iter().enumerate().map(|(i, &c)| a_dot(("swatch", i), tr("Stroke color %1"), c)).collect();
            if !recent.is_empty() {
                // The line between the palette and the recent colours, gone where it would
                // start a line or leave no room for a dot after it.
                let x = flow.at[palette.len()].1;
                let shown = x > 0. && x + 1. + PROPS_GAP + dot <= flow.width;
                dots.push(Dot::Rule(div().w(px(1.)).h(px(dot)).flex().items_center().child(div().w(px(1.)).h(px(16.)).when(shown, |d| d.bg(DIVIDER))).into_any_element()));
                dots.extend(recent.iter().enumerate().map(|(i, &c)| a_dot(("recent", i), tr("Recent stroke color %1"), c)));
            }
            let more = act.clone();
            let open = move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| more(Action::MoreColors, w, cx);
            let opener: Item = if inspector {
                let plus = div()
                    .id("more-colors")
                    .role(gpui::Role::Button)
                    .aria_label(tr("More colors"))
                    .size(px(DOT))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_dashed()
                    .border_color(alpha(ACCENT, 0.5))
                    .cursor_pointer()
                    .child(icon("line-plus", 14.).text_color(TEXT_SECONDARY))
                    .on_click(open)
                    .fade("more-colors", 0., ANIM_FAST, |d, _, h| d.bg(mix(clear(ACCENT_10.rgba()), ACCENT_10.rgba(), h)))
                    .tab_stop(0., DOT / 2.);
                (plus.into_any_element(), DOT, DOT)
            } else {
                let picking = state.picker().is_some_and(|p| p.target == Target::Stroke);
                (icon_button("more-colors", "color-picker", 16., picking).size(px(30.)).aria_label(tr("More colors")).on_click(open).into_any_element(), 30., 30.)
            };
            // The ring enters on the swatch of the colour in use, the first when the picker gave it.
            let entry = palette.iter().chain(&recent).position(|&c| c == color).unwrap_or(0);
            let roving = Roving { ring: bar.rings.map(|r| &r[1]), entry, name: tr("Line color"), hint: tr("Left and right arrows move between the swatches, Space picks one") };
            Built { items: vec![group(dots, roving, &flow, dot), opener], title: inspector.then_some((tr("Color"), Some(format!("#{color:06X}")), Some(color))) }
        }
        Cell::Opacity if inspector => inspector_num("stroke-opacity", tr("Line opacity"), tr("Line opacity"), percent(state.opacity), (0., 100.), "%", Action::Opacity),
        Cell::Opacity => untitled(vec![opacity("stroke-opacity", tr("Line opacity"), state.opacity, Action::Opacity)]),
        Cell::WidthSlider => inspector_num("stroke-width", tr("Width"), tr("Width"), state.width, (1., 64.), "px", Action::Width),
        Cell::ArrowSegments | Cell::PillStroke => {
            let heads = || {
                let options = HEAD_SEGMENTS.iter().map(|&(head, label, icon)| (Face::Icon(icon), trc("ToolPropsBar", label), Action::Head(head))).collect();
                let fill = (cell == Cell::ArrowSegments).then(|| bar.max_width.max(FLOOR));
                segments("arrow-head", tr("Arrow head"), options, HEAD_SEGMENTS.iter().position(|s| s.0 == state.head), fill, act)
            };
            if cell == Cell::ArrowSegments {
                return Built { items: vec![heads()], title: Some((tr("Arrowhead"), None, None)) };
            }
            let mut items = Vec::new();
            if show_width(props, state.highlight_mode) {
                let options = WIDTH_SEGMENTS.iter().map(|&(w, label, bar)| (Face::Line(bar), tr(label), Action::Width(w))).collect();
                items.push(segments("stroke-width", tr("Line thickness"), options, WIDTH_SEGMENTS.iter().position(|s| s.0 == state.width), None, act));
            }
            if props.contains(&Prop::Arrowhead) {
                items.push(heads());
            }
            untitled(items)
        }
        Cell::BarStroke => {
            let mut items = Vec::new();
            if show_width(props, state.highlight_mode) {
                items.push(captioned("stroke-width", tr("Line thickness"), tr("Stroke"), state.width, (1., 64.), "px", Action::Width));
            }
            if props.contains(&Prop::Arrowhead) {
                let at = HEADS.iter().position(|&h| h == state.head).unwrap_or(0);
                let act = act.clone();
                let combo =
                    combo_box("arrow-head", &HEAD_LABELS, at).label(|_, head| tr(head)).w(px(150.)).aria_label(tr("Arrow head")).on_select(move |&i, w, cx| act(Action::Head(HEADS[i]), w, cx));
                items.push((combo.into_any_element(), 150., 40.));
            }
            untitled(items)
        }
        Cell::StepSize if inspector => inspector_num("step-size", trc("ToolPropsBar", "Size"), tr("Step marker size"), state.step_size, (16., 128.), "px", Action::StepSize),
        Cell::StepSize => untitled(vec![captioned("step-size", tr("Step marker size"), trc("ToolPropsBar", "Size"), state.step_size, (16., 128.), "px", Action::StepSize)]),
        Cell::Zoom if inspector => inspector_num("magnify-zoom", tr("Zoom"), tr("Zoom"), state.zoom, (2., 10.), "x", Action::Zoom),
        Cell::Zoom => untitled(vec![captioned("magnify-zoom", tr("Zoom"), tr("Zoom"), state.zoom, (2., 10.), "x", Action::Zoom)]),
        Cell::Blur if inspector => inspector_num("blur-strength", tr("Blur"), tr("Blur"), state.blur, (BLUR, 100.), "px", Action::Blur),
        Cell::Blur => untitled(vec![captioned("blur-strength", tr("Blur"), tr("Blur"), state.blur, (BLUR, 100.), "px", Action::Blur)]),
        Cell::Fill => {
            let mut items = vec![
                chip("fill-color", tr("Fill shapes"), state.fill, Action::Fill(!state.fill)),
                opener("fill-dot", tr("Shape fill color %1"), state.fill_color, state.fill, Target::Fill),
            ];
            if inspector {
                let w = bar.max_width.max(FLOOR);
                let field = num_field("fill-opacity", tr("Fill opacity"), percent(state.fill_color[3]), (0., 100.), "%", Action::FillOpacity, act).w(px(88.)).h(px(30.));
                let left = div().flex().items_center().gap(px(8.)).children(items.into_iter().map(|i| i.0));
                let row = div().w(px(w)).h(px(CHIP)).flex().flex_none().items_center().justify_between().child(left).child(field);
                return Built { items: vec![(row.into_any_element(), w, CHIP)], title: Some((tr("Fill opacity"), None, None)) };
            }
            items.push(opacity("fill-opacity", tr("Fill opacity"), state.fill_color[3], Action::FillOpacity));
            untitled(items)
        }
        Cell::Radius if inspector => inspector_num("corner-radius", tr("Corners"), tr("Corner radius"), state.radius, (0., 200.), "px", Action::Radius),
        Cell::Radius => untitled(vec![captioned("corner-radius", tr("Corner radius"), tr("Corners"), state.radius, (0., 200.), "px", Action::Radius)]),
        Cell::Font => {
            // A family this system lacks shows as the default.
            let at = bar.fonts.iter().skip(1).position(|f| *f == text.family).map_or(0, |i| i + 1);
            let pick = act.clone();
            let family = combo_box("font-family", bar.fonts, at).label(|i, family| if i == 0 { tr(family) } else { family }).searchable().font_preview().w(px(150.)).aria_label(tr("Font")).on_select(move |&i, w, cx| pick(Action::Font(i), w, cx));
            let size = num_field("font-size", tr("Font size"), state.font_size, (8., 144.), "px", Action::FontSize, act).w(px(88.)).h(px(40.));
            untitled(vec![(family.into_any_element(), 150., 40.), (size.into_any_element(), 88., 40.)])
        }
        Cell::FontStyle => untitled(vec![
            glyph("B", tr("Bold"), text.bold, Action::Bold(!text.bold)),
            glyph("I", tr("Italic"), text.italic, Action::Italic(!text.italic)),
            glyph("U", tr("Underline"), text.underline, Action::Underline(!text.underline)),
        ]),
        Cell::TextDress => untitled(vec![
            chip("text-outline", tr("Text outline"), text.outlined, Action::Outline(!text.outlined)),
            opener("outline-dot", tr("Text outline color %1"), text.outline_color, text.outlined, Target::Outline),
            chip("text-background", tr("Text background"), text.background, Action::TextBg(!text.background)),
            opener("background-dot", tr("Text background color %1"), text.background_color, text.background, Target::TextBg),
        ]),
        Cell::Presets => {
            let list = presets::list();
            let mut items = Vec::new();
            if !list.is_empty() {
                let dots: Vec<Dot> = list
                    .iter()
                    .enumerate()
                    .map(|(i, preset)| {
                        let color = preset.get("stroke").and_then(|v| v.as_str()).and_then(crate::color::parse_hex).map_or(swatches()[0], rgb_of);
                        let width = preset.get("width").and_then(|v| v.as_f64()).unwrap_or(0.);
                        let (apply, remove) = (act.clone(), act.clone());
                        let name = arg(tr("Style preset %1, %2 px"), &[&(i + 1), &width]);
                        let dot = preset_dot(i, color, width as f32, state.matches_preset(preset), name.clone(), act)
                            .aria_label(format!("{name}. {}", tr("Right-click or Delete removes this preset")))
                            .on_click(move |_, w, cx| apply(Action::PresetApply(i), w, cx))
                            .on_key_down({
                                let remove = remove.clone();
                                move |e: &KeyDownEvent, w, cx| {
                                    if !e.keystroke.modifiers.modified() && matches!(e.keystroke.key.as_str(), "delete" | "backspace") {
                                        remove(Action::PresetRemove(i), w, cx);
                                        cx.stop_propagation();
                                    }
                                }
                            })
                            .on_mouse_down(MouseButton::Right, {
                                let remove = remove.clone();
                                move |_, w, cx| remove(Action::PresetRemove(i), w, cx)
                            })
                            .on_mouse_down(MouseButton::Middle, move |_, w, cx| remove(Action::PresetRemove(i), w, cx));
                        Dot::Stop(dot)
                    })
                    .collect();
                let flow = flow(&vec![DOT; dots.len()], PROPS_GAP, group_room(bar.group_limit, 53.));
                let entry = list.iter().position(|preset| state.matches_preset(preset)).unwrap_or(0);
                let roving = Roving { ring: bar.rings.map(|r| &r[2]), entry, name: tr("Style presets"), hint: tr("Left and right arrows move between the presets, Space applies one") };
                items.push(group(dots, roving, &flow, DOT));
            }
            if list.len() < presets::MAX_PRESETS {
                items.push(chip("line-plus", tr("Save current style as a preset"), false, Action::PresetSave));
            }
            Built { items, title: inspector.then_some((tr("Style presets"), None, None)) }
        }
    }
}

/// A style preset: a rounded square, unlike the round color swatches, holding a dot of
/// its color as thick as its width (clamped to fit), so a preset reads as color plus
/// width. Hover shows its name and a close mark that removes it.
fn preset_dot(i: usize, color: u32, width: f32, active: bool, name: String, act: &Act) -> Animated<Stateful<Div>> {
    let inner = (4. + width * 0.9).clamp(6., DOT - 10.);
    let remove = act.clone();
    let tip: SharedString = name.into();
    div()
        .id(("preset", i))
        .relative()
        .flex_none()
        .size(px(DOT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_S))
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_toggled(if active { gpui::Toggled::True } else { gpui::Toggled::False })
        .child(div().size(px(inner)).rounded_full().bg(rgb(color)))
        .fade(("preset", i), f32::from(u8::from(active)), ANIM_FAST, move |d, t, h| {
            let close = div()
                .id(("preset-remove", i))
                .absolute()
                .top(px(-6.))
                .right(px(-6.))
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb(DANGER))
                .opacity(h)
                .cursor_pointer()
                .child(icon("line-close", 10.).text_color(rgb(DANGER_TEXT)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click({
                    let remove = remove.clone();
                    move |_, w, cx| {
                        cx.stop_propagation();
                        remove(Action::PresetRemove(i), w, cx)
                    }
                });
            d.border(px(if active { 2. } else { 1. }))
                .border_color(mix(mix(TEXT_25, TEXT_65, h), rgb(ACCENT), t))
                .bg(mix(clear(ACCENT_10.rgba()), ACCENT_10.rgba(), h.max(t)))
                .when(h > 0., |d| d.child(close).child(hover_tip(tip.clone(), h)))
        })
        .pressed(0.1)
        .tab_stop(0., RADIUS_S)
}

/// A cell's width with its dividers, its height, and whether it is a titled section,
/// from its controls' sizes: `sizes` of the controls, `dividers` it has.
fn cell_size(sizes: &[(f32, f32)], dividers: (bool, bool), titled: bool, max_width: f32) -> (f32, f32) {
    let gap = if titled { 8. } else { PROPS_GAP };
    let n = sizes.len() + usize::from(dividers.0) + usize::from(dividers.1);
    let w = sizes.iter().map(|s| s.0).sum::<f32>() + f32::from(u8::from(dividers.0) + u8::from(dividers.1)) + gap * n.saturating_sub(1) as f32;
    let h = sizes.iter().map(|s| s.1).fold(0., f32::max);
    if titled { (w.max(max_width), TITLE_H + TITLE_GAP + h + TITLE_BOTTOM) } else { (w, h) }
}

/// ToolPropsBar: the options `props` names (`tools::context_props`) for the drawing as it
/// stands, cell by cell, wrapped as whole cells to `bar.max_width`. With its size. None
/// when the tool has no options.
pub fn props(state: &Drawing, props: &[Prop], bar: &Bar, act: &Act) -> Option<(AnyElement, (f32, f32))> {
    let cells = cell_list(props, bar.variant, state.highlight_mode, state.spot_round);
    if cells.is_empty() {
        return None;
    }
    let built: Vec<(Built, (bool, bool))> = cells.iter().map(|&c| (build(c, state, props, bar, act), dividers(c, props, bar.variant, state.highlight_mode, state.spot_round))).collect();
    let sizes: Vec<(f32, f32)> =
        built.iter().map(|(b, d)| cell_size(&b.items.iter().map(|i| (i.1, i.2)).collect::<Vec<_>>(), *d, b.title.is_some(), bar.max_width)).collect();
    let widths: Vec<f32> = sizes.iter().map(|s| s.0).collect();
    let limit = if bar.max_width > 0. { bar.max_width.max(FLOOR) } else { f32::INFINITY };
    // The floating pill takes the narrowest width that keeps the line count (flowBalanced).
    let flow = if bar.variant == Variant::Pill && limit.is_finite() { balanced(&widths, PROPS_GAP, limit) } else { flow(&widths, PROPS_GAP, limit) };

    // cellHeight: the untitled cells of a line are all as high as its highest, 40 at least.
    let mut cell_h = vec![CHIP; flow.lines];
    for ((b, _), (&(line, _), s)) in built.iter().zip(flow.at.iter().zip(&sizes)) {
        if b.title.is_none() {
            cell_h[line] = cell_h[line].max(s.1);
        }
    }
    let mut lines: Vec<(Vec<Div>, f32)> = (0..flow.lines).map(|_| (Vec::new(), 0.)).collect();
    let count = built.len();
    for (i, ((cell, (lead, trail)), (w, h))) in built.into_iter().zip(sizes).enumerate() {
        let line = flow.at[i].0;
        // A divider at a line's edge keeps its place and is not drawn.
        let first = i == 0 || flow.at[i - 1].0 != line;
        let last = i + 1 == count || flow.at[i + 1].0 != line;
        let rule = |shown: bool| divider().when(!shown, |d| d.bg(gpui::transparent_black()));
        let titled = cell.title.is_some();
        let row = div()
            .flex()
            .items_center()
            .gap(px(if titled { 8. } else { PROPS_GAP }))
            .when(lead, |d| d.child(rule(!first)))
            .children(cell.items.into_iter().map(|i| i.0))
            .when(trail, |d| d.child(rule(!last)));
        let (el, h) = match cell.title {
            Some((title, value, swatch)) => {
                let head = div()
                    .h(px(TITLE_H))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(txt(FONT_M).font_weight(FontWeight::MEDIUM).text_color(rgb(TEXT_PRIMARY)).child(title))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            // A hex code alone says little: the color itself goes beside it.
                            .children(swatch.map(|c| div().size(px(12.)).rounded(px(3.)).bg(rgb(c)).border_1().border_color(alpha(TEXT_PRIMARY, 0.15))))
                            .children(value.map(|v| txt(FONT_S).font_family(FONT_MONO).text_color(TEXT_SECONDARY).child(v))),
                    );
                (div().w(px(w)).h(px(h)).flex_none().flex().flex_col().gap(px(TITLE_GAP)).child(head).child(row), h)
            }
            None => (row.w(px(w)).h(px(cell_h[line])).flex_none(), cell_h[line]),
        };
        lines[line].0.push(el);
        lines[line].1 = lines[line].1.max(h);
    }
    let height = lines.iter().map(|l| l.1).sum::<f32>() + PROPS_GAP * (lines.len() as f32 - 1.);
    // An id of its own, so a chip here and a tool's chip with the same icon keep apart.
    let bar = div().id("tool-props").flex().flex_col().flex_none().gap(px(PROPS_GAP)).children(lines.into_iter().map(|l| div().flex().items_start().gap(px(PROPS_GAP)).children(l.0)));
    Some((bar.into_any_element(), (flow.width, height)))
}

/// UColorPopup's parts in its own pixels, top to bottom: the saturation and value
/// square, the hue bar, the opacity bar (a fill and a text background have one), the
/// palette as squares, the row of eyedropper, preview and hex, and Done.
const POPUP_PAD: f32 = 20.;
/// The picker's own width; a row of more swatches than fit asks for more, never for less.
const POPUP_W: f32 = 240.;

/// The width of the popup's parts for `squares` swatches.
fn popup_w(squares: usize) -> f32 {
    POPUP_W.max(squares as f32 * (SQUARE + 6.) - 6.)
}

const POPUP_GAP: f32 = 12.;
const SV_H: f32 = 150.;
const BAR_H: f32 = 18.;
const SQUARE: f32 = 22.;
const ROW_H: f32 = 34.;
const DONE_W: f32 = 80.;
/// UColorPopup's own checkerboard under the opacity, not themed there either.
const CHECKER: (u32, u32) = (0xCCCCCC, 0x888888);

/// The tops of the hue bar, the opacity bar, the squares, the hex row and the footer.
fn popup_tops(alpha: bool) -> [f32; 5] {
    let hue = POPUP_PAD + SV_H + POPUP_GAP;
    let opacity = hue + BAR_H + POPUP_GAP;
    let squares = if alpha { opacity + BAR_H + POPUP_GAP } else { opacity };
    let row = squares + SQUARE + POPUP_GAP;
    [hue, opacity, squares, row, row + ROW_H + POPUP_GAP]
}

/// The popup's size, for the host that places it.
pub fn popup_size(alpha: bool) -> (f32, f32) {
    (popup_w(swatches().len()) + 2. * POPUP_PAD, popup_tops(alpha)[4] + ROW_H + POPUP_PAD)
}

/// What a press at `p` (from the popup's corner) does, or a drag when `press` is false:
/// a drag only moves the square and the bars.
fn popup_pick(p: (f32, f32), picker: &Picker, press: bool) -> Option<Action> {
    let alpha = picker.target.has_alpha();
    let [hue, opacity, squares, row, footer] = popup_tops(alpha);
    let (x, y) = (p.0 - POPUP_PAD, p.1);
    let palette = swatches();
    let width = popup_w(palette.len());
    let ratio = (x / width).clamp(0., 1.);
    let within = |top: f32, h: f32| (top..=top + h).contains(&y);
    let [h, s, v] = picker.hsv;
    if within(POPUP_PAD, SV_H) {
        return Some(Action::Hsv(h, ratio, 1. - (y - POPUP_PAD) / SV_H));
    }
    if within(hue, BAR_H) {
        // Just short of 360, which is red again and would jump the handle back to the left.
        return Some(Action::Hsv(ratio * 359.9, s, v));
    }
    if alpha && within(opacity, BAR_H) {
        return Some(Action::Alpha(ratio));
    }
    if !press || !(0. ..=width).contains(&x) {
        return None;
    }
    if within(squares, SQUARE) {
        let i = (x / (SQUARE + 6.)) as usize;
        let [_, r, g, b] = palette.get(i).filter(|_| x - i as f32 * (SQUARE + 6.) <= SQUARE)?.to_be_bytes();
        let [h, s, v] = crate::color::to_hsv([r, g, b, 255]);
        return Some(Action::Hsv(h, s, v));
    }
    if within(row, ROW_H) {
        return (x <= ROW_H).then_some(Action::Eyedrop);
    }
    (within(footer, ROW_H) && x >= width - DONE_W).then_some(Action::PickerDone)
}

/// The colour popup while one is open (UColorPopup, in the scene and not a dialog window:
/// the overlay must keep the keyboard), for the stroke, the fill, the text outline or the
/// text background, with its size. Every change goes to the colour as it is made. The
/// keyboard types the hex (`Drawing::key`).
pub fn color_popup(state: &Drawing, act: &Act) -> Option<(AnyElement, (f32, f32))> {
    let picker = state.picker()?.clone();
    let alpha_bar = picker.target.has_alpha();
    let [h, s, v] = picker.hsv;
    let color = picker.color();
    let solid = rgb(rgb_of(color));
    let hue = rgb(rgb_of(crate::color::from_hsv([h, 1., 1.])));
    let hex = if !picker.typed.is_empty() {
        format!("#{}", picker.typed)
    } else if alpha_bar {
        format!("#{:02X}{:06X}", color[3], rgb_of(color))
    } else {
        format!("#{:06X}", rgb_of(color))
    };
    let [hue_top, opacity_top, squares_top, row_top, footer_top] = popup_tops(alpha_bar);
    let size = popup_size(alpha_bar);
    let width = size.0 - 2. * POPUP_PAD;
    let at = |top: f32, h: f32| div().absolute().left(px(POPUP_PAD)).top(px(top)).w(px(width)).h(px(h));
    // A bar's handle: 6 wide, 2 px taller than the bar at both ends.
    let handle = |top: f32, ratio: f32| {
        div().absolute().left(px(POPUP_PAD + ratio * width - 3.)).top(px(top - 2.)).w(px(6.)).h(px(BAR_H + 4.)).rounded(px(3.)).bg(solid).border_2().border_color(rgb(MEDIA_TEXT))
    };
    // The rainbow as six runs between the pure hues.
    let stops = [0., 60., 120., 180., 240., 300., 360.].map(|h| rgb(rgb_of(crate::color::from_hsv([h, 1., 1.]))));
    let runs = stops.windows(2).map(|w| div().flex_1().h_full().bg(linear_gradient(90., linear_color_stop(w[0], 0.), linear_color_stop(w[1], 1.)))).collect::<Vec<_>>();
    let squares = swatches().into_iter().map(|c| {
        let on = c == rgb_of(color);
        div().size(px(SQUARE)).flex_none().rounded(px(RADIUS_S)).bg(rgb(c)).map(|d| if on { d.border_2().border_color(rgb(ACCENT)) } else { d.border_1().border_color(DIVIDER) })
    });
    let act = act.clone();
    let panel = div()
        .id("color-popup")
        .role(gpui::Role::Dialog)
        .aria_label(tr("Color picker"))
        .relative()
        .w(px(size.0))
        .h(px(size.1))
        .rounded(px(RADIUS_L))
        .shadow(drop_shadow(SHADOW, 5., 28.))
        .map(|d| unisic_kit::kit::menu_surface(d, rgb(SURFACE)))
        .cursor_pointer()
        .child(
            at(POPUP_PAD, SV_H)
                .rounded(px(RADIUS_S))
                .overflow_hidden()
                .bg(linear_gradient(90., linear_color_stop(rgb(MEDIA_TEXT), 0.), linear_color_stop(hue, 1.)))
                .child(div().size_full().bg(linear_gradient(180., linear_color_stop(gpui::transparent_black(), 0.), linear_color_stop(rgb(MEDIA_BASE), 1.)))),
        )
        .child(
            div()
                .absolute()
                .left(px(POPUP_PAD + s * width - 7.))
                .top(px(POPUP_PAD + (1. - v) * SV_H - 7.))
                .size(px(14.))
                .rounded_full()
                .border_2()
                .border_color(rgb(MEDIA_TEXT))
                .shadow(drop_shadow(alpha(MEDIA_BASE, 0.5), 0., 1.)),
        )
        .child(at(hue_top, BAR_H).rounded(px(9.)).overflow_hidden().flex().children(runs))
        .child(handle(hue_top, h / 360.))
        .when(alpha_bar, |d| {
            let across = (width / 6.).ceil() as usize;
            let dark = (0..across * 3).filter(|i| (i % across + i / across) % 2 == 1).map(move |i| div().absolute().left(px((i % across) as f32 * 6.)).top(px((i / across) as f32 * 6.)).size(px(6.)).bg(rgb(CHECKER.1)));
            let clear = Rgba { a: 0., ..solid };
            d.child(
                at(opacity_top, BAR_H)
                    .rounded(px(9.))
                    .overflow_hidden()
                    .bg(rgb(CHECKER.0))
                    .children(dark)
                    .child(div().absolute().inset_0().bg(linear_gradient(90., linear_color_stop(clear, 0.), linear_color_stop(solid, 1.)))),
            )
            .child(handle(opacity_top, picker.alpha))
        })
        .child(at(squares_top, SQUARE).flex().gap(px(6.)).children(squares))
        .child(
            at(row_top, ROW_H)
                .flex()
                .items_center()
                .gap(px(SPACING_S))
                .child(icon_button_inert("eyedropper", "color-picker", 16.).size(px(ROW_H)).opacity(1.).aria_label(tr("Pick a color from the screen")))
                .child(div().size(px(ROW_H)).flex_none().rounded(px(RADIUS_S)).bg(Rgba { a: f32::from(color[3]) / 255., ..solid }).border_1().border_color(DIVIDER))
                .child(
                    // The hex as a field would show it; the keys go to `Drawing::key`, as the
                    // overlay cannot hand its keyboard to a field.
                    div()
                        .flex_1()
                        .h(px(ROW_H))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(px(RADIUS_S))
                        .bg(rgb(SURFACE_HI))
                        .border_1()
                        .border_color(if picker.typed.is_empty() { DIVIDER } else { ACCENT_FULL })
                        .child(txt(FONT_S + 1.).font_family(FONT_MONO).text_color(rgb(TEXT_PRIMARY)).child(SharedString::from(hex))),
                ),
        )
        .child(at(footer_top, ROW_H).flex().justify_end().child(button("picker-done", tr("Done"), "", unisic_kit::kit::Variant::Filled, true).w(px(DONE_W))))
        // Over everything: presses and drags by position, and none of them reach the canvas
        // under the popup.
        .child(pointer_area(true, move |p, _, press, window, cx| {
            if let Some(a) = popup_pick(p, &picker, press) {
                act(a, window, cx);
            }
        }));
    Some((panel.into_any_element(), size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use crate::tools::context_props;
    use crate::draw::HighlightMode as Mode;
    use Cell::{HighlightMode as Modes, *};

    const TEXT: Mode = Mode::Text;

    #[test]
    fn every_label_is_translated() {
        let labels = HEAD_LABELS.into_iter().chain(HEAD_SEGMENTS.map(|s| s.1)).chain(WIDTH_SEGMENTS.map(|s| s.1)).chain(["Default font"]);
        for label in labels {
            assert!(unisic_i18n::known("ToolPropsBar", "", label), "{label}");
        }
    }

    fn cells(tool: Tool, variant: Variant) -> Vec<Cell> {
        cell_list(context_props(tool, None), variant, TEXT, false)
    }

    struct Dots(Vec<usize>, Option<Rc<Ring>>);

    impl Render for Dots {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let dots = (0..3).map(|i| Dot::Stop(color_dot(("dot", i), 0, false).on_click(cx.listener(move |v: &mut Dots, _, _, _| v.0.push(i))))).collect();
            let after = color_dot("after", 0, false).on_click(cx.listener(|v: &mut Dots, _, _, _| v.0.push(9)));
            let roving = Roving { ring: self.1.as_ref(), entry: 1, name: "Dots", hint: "" };
            div().size_full().child(group(dots, roving, &flow(&[DOT; 3], PROPS_GAP, 1000.), DOT).0).child(after)
        }
    }

    fn press(keys: &'static str, cx: &mut gpui::VisualTestContext) {
        for key in keys.split(' ') {
            match key {
                "tab" => cx.update(|window, cx| window.focus_next(cx)),
                "back" => cx.update(|window, cx| window.focus_prev(cx)),
                _ => {
                    cx.simulate_keystrokes(key);
                    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
                }
            }
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn left_and_right_walk_a_group_and_stop_at_its_ends(cx: &mut gpui::TestAppContext) {
        let (view, ref mut cx) = cx.add_window_view(|_, _| Dots(vec![], None));
        press("tab right right right space left space left left space", cx);
        assert_eq!(view.read_with(cx, |v, _| v.0.clone()), [2, 1, 0]);
    }

    // Tab lands on the entry item and next leaves the group, from whichever item the arrows
    // reached; coming back lands on the entry item again.
    #[gpui::test]
    fn a_group_with_a_ring_is_one_tab_stop(cx: &mut gpui::TestAppContext) {
        let (view, ref mut cx) = cx.add_window_view(|_, _| Dots(vec![], Some(Rc::default())));
        press("tab space left space left space tab space back space right right space tab space", cx);
        assert_eq!(view.read_with(cx, |v, _| v.0.clone()), [1, 0, 0, 9, 1, 2, 9]);
    }

    struct Widths(f32, Rc<RefCell<Vec<Action>>>);

    impl Render for Widths {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let log = self.1.clone();
            let act: Act = Rc::new(move |a, _, _| log.borrow_mut().push(a));
            div().size_full().child(num_field("w", "Width", self.0, (1., 64.), "px", Action::Width, &act).w(px(86.)))
        }
    }

    // Up and Down arrows step the numeric field directly.
    #[gpui::test]
    fn number_field_steps_with_arrow_keys(cx: &mut gpui::TestAppContext) {
        let log = Rc::new(RefCell::new(vec![]));
        let (_view, ref mut cx) = cx.add_window_view(|_, _| Widths(5., log.clone()));
        cx.update(|window, cx| window.focus_next(cx));
        cx.simulate_keystrokes("up");
        cx.simulate_keystrokes("down");
        assert_eq!(*log.borrow(), [Action::Width(6.), Action::Width(4.)]);
    }

    #[test]
    fn each_tool_shows_its_cells_in_every_variant() {
        use Variant::*;
        // tools.md 2.4, as (tool, bar, pill, inspector).
        let table: [(Tool, &[Cell], &[Cell], &[Cell]); 12] = [
            (Tool::Pen, &[Color, Opacity, BarStroke, Presets], &[Color, Opacity, PillStroke, Presets], &[Color, Opacity, WidthSlider, Presets]),
            (Tool::Line, &[Color, Opacity, BarStroke, Presets], &[Color, Opacity, PillStroke, Presets], &[Color, Opacity, WidthSlider, Presets]),
            (Tool::Magnify, &[Color, Opacity, BarStroke, Zoom, Radius, Presets], &[Color, Opacity, PillStroke, Zoom, Radius, Presets], &[Color, Opacity, WidthSlider, Zoom, Radius, Presets]),
            (Tool::Arrow, &[Color, Opacity, BarStroke, Presets], &[Color, Opacity, PillStroke, Presets], &[Color, Opacity, WidthSlider, ArrowSegments, Presets]),
            (Tool::Measure, &[MeasureMode, Color, Opacity, BarStroke, Presets], &[MeasureMode, Color, Opacity, PillStroke, Presets], &[MeasureMode, Color, Opacity, WidthSlider, Presets]),
            (Tool::Rect, &[Color, Opacity, BarStroke, Fill, Radius, Presets], &[Color, Opacity, PillStroke, Fill, Radius, Presets], &[Color, Opacity, WidthSlider, Fill, Radius, Presets]),
            (Tool::Ellipse, &[Color, Opacity, BarStroke, Fill, Presets], &[Color, Opacity, PillStroke, Fill, Presets], &[Color, Opacity, WidthSlider, Fill, Presets]),
            (Tool::Text, &[Color, Opacity, Font, FontStyle, TextDress, Presets], &[Color, Opacity, Font, FontStyle, TextDress, Presets], &[Color, Opacity, Font, FontStyle, TextDress, Presets]),
            (Tool::Highlight, &[Modes, Color, Presets], &[Modes, Color, Presets], &[Modes, Color, Presets]),
            (Tool::Pixelate, &[BarStroke, Radius, Presets], &[PillStroke, Radius, Presets], &[WidthSlider, Radius, Presets]),
            (Tool::Eyedropper, &[Color, Opacity, Presets], &[Color, Opacity, Presets], &[Color, Opacity, Presets]),
            (Tool::Step, &[Color, Opacity, StepSize, Presets], &[Color, Opacity, StepSize, Presets], &[Color, Opacity, StepSize, Presets]),
        ];
        for (tool, bar, pill, inspector) in table {
            assert_eq!((cells(tool, Bar), cells(tool, Pill), cells(tool, Inspector)), (bar.to_vec(), pill.to_vec(), inspector.to_vec()), "{tool:?}");
        }
        for v in [Bar, Pill, Inspector] {
            assert_eq!(cells(Tool::Spotlight, v), [SpotlightShape, SpotlightOutside, Radius], "rectangular spotlight has radius, no presets");
            assert_eq!(cell_list(context_props(Tool::Spotlight, None), v, TEXT, true), [SpotlightShape, SpotlightOutside], "ellipse spotlight hides radius");
            assert_eq!(cells(Tool::Sticker, v), [Stickers, StickerMore], "nor for a sticker");
            assert_eq!(cells(Tool::Blur, v), [Blur, Radius], "blur has radius, no presets");
            assert_eq!(cells(Tool::SmartErase, v), [Radius], "smart erase has radius, no presets");
            for tool in [Tool::Select, Tool::Edit, Tool::Crop, Tool::CutOut] {
                assert_eq!(cells(tool, v), [], "{tool:?}");
            }
        }
        // The highlighter has a width only freehand, and corner radius only in Rect mode.
        let hl = context_props(Tool::Highlight, None);
        assert_eq!(cell_list(hl, Bar, Mode::Freehand, false), [Modes, Color, BarStroke, Presets]);
        assert_eq!(cell_list(hl, Inspector, Mode::Rect, false), [Modes, Color, Radius, Presets]);
        // A selected mark shows its own tool's cells under the Edit tool.
        assert_eq!(cell_list(context_props(Tool::Edit, Some(Tool::Arrow)), Pill, TEXT, false), [Color, Opacity, PillStroke, Presets]);
    }

    #[test]
    fn dividers_follow_the_cells_beside_them() {
        use Variant::*;
        let of = |tool: Tool, cell, v| dividers(cell, context_props(tool, None), v, TEXT, false);
        assert_eq!((of(Tool::Pen, Color, Bar), of(Tool::Pen, Opacity, Bar)), ((false, false), (false, true)));
        assert_eq!(of(Tool::Pen, Opacity, Inspector), (false, false), "the inspector has none");
        assert_eq!(of(Tool::Eyedropper, Opacity, Bar), (false, false), "nothing follows but the presets, which bring their own");
        assert_eq!(of(Tool::Highlight, Color, Pill), (false, false), "no width in Text mode");
        assert_eq!(dividers(Color, context_props(Tool::Highlight, None), Pill, Mode::Freehand, false), (false, true));
        assert_eq!(dividers(Color, context_props(Tool::Highlight, None), Pill, Mode::Rect, false), (false, true));
        assert_eq!((of(Tool::Pen, BarStroke, Bar), of(Tool::Rect, BarStroke, Bar), of(Tool::Rect, PillStroke, Pill)), ((false, false), (false, true), (false, true)));
        assert_eq!((of(Tool::Step, StepSize, Bar), of(Tool::Text, Font, Bar)), ((true, false), (true, false)));
        assert_eq!((of(Tool::Step, StepSize, Inspector), of(Tool::Magnify, Zoom, Inspector), of(Tool::Text, Font, Inspector)), ((false, false), (false, false), (false, false)));
        assert_eq!((of(Tool::Pen, Presets, Bar), of(Tool::Pen, Presets, Pill), of(Tool::Pen, Presets, Inspector)), ((true, false), (true, false), (false, false)));
        assert_eq!(of(Tool::Spotlight, SpotlightShape, Bar), (false, true));
    }

    #[test]
    fn a_flow_wraps_whole_items_and_reports_its_widest_line() {
        let f = flow(&[100., 50., 80., 30.], 6., 170.);
        assert_eq!(f, Flow { at: vec![(0, 0.), (0, 106.), (1, 0.), (1, 86.)], width: 156., lines: 2 });
        assert_eq!(flow(&[100., 50., 80.], 6., f32::INFINITY).width, 242., "natural: the widths and the gaps");
        // Exactly at the limit still fits; a hair under does not.
        assert_eq!((flow(&[100., 50.], 6., 156.).lines, flow(&[100., 50.], 6., 155.9).lines), (1, 2));
        // One wider than the limit overflows alone.
        assert_eq!(flow(&[40., 300., 40.], 6., 160.), Flow { at: vec![(0, 0.), (1, 0.), (2, 0.)], width: 300., lines: 3 });
        assert_eq!(flow(&[], 6., 100.), Flow { at: vec![], width: 0., lines: 0 });
    }

    #[test]
    fn a_balanced_group_is_the_narrowest_with_the_same_lines() {
        // Thirteen sticker chips where six fit: 5, 5, 3 and not 6, 6, 1.
        let chips = [CHIP; 13];
        let limit = 6. * CHIP + 5. * PROPS_GAP;
        let line = |f: &Flow, n: usize| f.at.iter().filter(|a| a.0 == n).count();
        let plain = flow(&chips, PROPS_GAP, limit);
        assert_eq!((line(&plain, 0), line(&plain, 1), line(&plain, 2)), (6, 6, 1));
        let even = balanced(&chips, PROPS_GAP, limit);
        assert_eq!((line(&even, 0), line(&even, 1), line(&even, 2), even.width), (5, 5, 3, 5. * CHIP + 4. * PROPS_GAP));
        // One line stays as it is.
        assert_eq!(balanced(&[CHIP; 3], PROPS_GAP, 500.), flow(&[CHIP; 3], PROPS_GAP, 500.));
    }

    #[test]
    fn limits_have_a_floor_and_a_reserve() {
        assert_eq!(group_room(0., 43.), f32::INFINITY, "no limit, no wrapping");
        assert_eq!((group_room(100., 43.), group_room(300., 34.)), (FLOOR - 43., 266.));
    }

    #[test]
    fn a_cell_is_its_controls_gaps_and_dividers() {
        // Two mode chips (84) and a trailing divider: 84 + 6 + 1.
        assert_eq!(cell_size(&[(84., 40.)], (false, true), false, 0.), (91., 40.));
        // Fill: chip, dot.
        assert_eq!(cell_size(&[(40., 40.), (26., 26.)], (false, false), false, 0.), (72., 40.));
        // A titled cell takes the whole width, its controls 8 apart, under the title.
        assert_eq!(cell_size(&[(190., 26.), (26., 26.)], (false, false), true, 260.), (260., TITLE_H + TITLE_GAP + 26. + TITLE_BOTTOM));
        assert_eq!(cell_size(&[(190., 26.), (26., 26.)], (false, false), true, 0.).0, 224.);
    }

    #[test]
    fn the_popup_picks_by_position() {
        let picker = Picker { target: Target::Stroke, hsv: [200., 0.5, 0.5], alpha: 1., typed: String::new() };
        let [hue, opacity, squares, row, footer] = popup_tops(false);
        assert_eq!(popup_pick((POPUP_PAD, POPUP_PAD), &picker, true), Some(Action::Hsv(200., 0., 1.)));
        assert_eq!(popup_pick((POPUP_PAD + POPUP_W + 50., POPUP_PAD + SV_H), &picker, false), Some(Action::Hsv(200., 1., 0.)), "past the edge is the edge");
        assert_eq!(popup_pick((POPUP_PAD + POPUP_W / 2., hue + 4.), &picker, true), Some(Action::Hsv(359.9 / 2., 0.5, 0.5)));
        assert_eq!(opacity, squares, "no opacity bar for a stroke");
        // The second square is the second swatch; the gap after it is nothing.
        let [h, s, v] = crate::color::to_hsv([0xFF, 0xD8, 0x4D, 255]);
        assert_eq!(popup_pick((POPUP_PAD + 30., squares + 5.), &picker, true), Some(Action::Hsv(h, s, v)));
        assert_eq!(popup_pick((POPUP_PAD + 52., squares + 5.), &picker, true), None);
        assert_eq!(popup_pick((POPUP_PAD + 30., squares + 5.), &picker, false), None, "a drag across the squares picks none");
        assert_eq!(popup_pick((POPUP_PAD + 10., row + 10.), &picker, true), Some(Action::Eyedrop));
        assert_eq!(popup_pick((POPUP_PAD + 100., row + 10.), &picker, true), None, "the hex is typed, not pressed");
        assert_eq!(popup_pick((POPUP_PAD + POPUP_W - 10., footer + 10.), &picker, true), Some(Action::PickerDone));
        assert_eq!(popup_pick((POPUP_PAD + 10., footer + 10.), &picker, true), None);
        // With opacity: one more bar, and everything under it 30 lower.
        let fill = Picker { target: Target::Fill, ..picker };
        assert_eq!(popup_pick((POPUP_PAD + POPUP_W / 4., opacity + 9.), &fill, false), Some(Action::Alpha(0.25)));
        assert_eq!((popup_size(false), popup_size(true)), ((280., 346.), (280., 376.)));
        // Eight swatches still fit the picker's 240; a ninth widens it by one square and its gap.
        assert_eq!([7, 8, 9, 12].map(popup_w), [240., 240., 246., 330.]);
    }
}
