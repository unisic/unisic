//! ToolPropsBar.qml: the options of the active tool, the same cells on the overlay's pill and
//! in the editor.

use crate::{Drawing, Tool};
use gpui::{AnyElement, App, Div, Window, div, prelude::*, px};
use std::rc::Rc;
use unisic_annotate::Head;
use unisic_kit::{combo::combo_box, kit::*, theme::*};

/// What a chip or an option asks of the drawing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Pick(Tool),
    Shapes,
    Undo,
    Redo,
    Color(u32),
    Width(f32),
    SpotRound(bool),
    MeasureBox(bool),
    Head(Head),
    Fill(bool),
    StepSize(f32),
}

pub type Act = Rc<dyn Fn(Action, &mut Window, &mut App)>;

pub const CHIP: f32 = 40.;
pub const GAP: f32 = 5.;
/// overlayIconSize's default.
pub const ICON: f32 = 24.;
/// ToolPropsBar's Flow and Row spacing.
const PROPS_GAP: f32 = 6.;
/// UValueCombo's stroke widths.
const WIDTHS: [f32; 14] = [1., 2., 3., 4., 6., 8., 10., 12., 16., 20., 24., 32., 48., 64.];
const WIDTH_LABELS: [&str; 14] =
    ["1 px", "2 px", "3 px", "4 px", "6 px", "8 px", "10 px", "12 px", "16 px", "20 px", "24 px", "32 px", "48 px", "64 px"];
/// UValueCombo's step marker sizes.
const STEP_SIZES: [f32; 12] = [16., 18., 20., 22., 26., 32., 40., 48., 56., 64., 80., 96.];
const STEP_LABELS: [&str; 12] = ["16 px", "18 px", "20 px", "22 px", "26 px", "32 px", "40 px", "48 px", "56 px", "64 px", "80 px", "96 px"];
const HEADS: [Head; 3] = [Head::Filled, Head::Open, Head::Both];

pub fn divider() -> Div {
    div().w(px(1.)).h(px(28.)).flex_none().bg(DIVIDER)
}

/// A tool's chip, its shortcut in the label.
pub fn tool_chip_for(t: Tool, active: bool, act: &Act) -> AnyElement {
    let s = t.spec();
    let label = match s.key {
        Some(k) => format!("{} ({})", s.label, k.to_ascii_uppercase()),
        None => s.label.to_string(),
    };
    let act = act.clone();
    tool_chip(s.icon, ICON, label, active, true).on_click(move |_, w, cx| act(Action::Pick(t), w, cx)).into_any_element()
}

/// ToolPropsBar's overlay variant as far as this port goes, cell by cell with a divider
/// between: the spotlight's shape, the swatches and the colour picker (inert until there is
/// a colour dialog), and for a tool with a width its combo under the "Stroke" caption.
/// With its size, for the pill's.
pub fn props(state: &Drawing, act: &Act) -> Option<(AnyElement, (f32, f32))> {
    let tool = state.tools.active;
    let [r, g, b, _] = state.color();
    let color = u32::from_be_bytes([0, r, g, b]);
    let mut cells: Vec<(AnyElement, (f32, f32))> = Vec::new();
    // A two-way choice as a pair of chips: (icon, label) for off and for on.
    let pair = |on: bool, chips: [(&'static str, &'static str); 2], action: fn(bool) -> Action| {
        let chip = |i: usize| {
            let act = act.clone();
            tool_chip(chips[i].0, ICON, chips[i].1, on == (i == 1), true).on_click(move |_, w, cx| act(action(i == 1), w, cx))
        };
        (div().flex().gap(px(4.)).child(chip(0)).child(chip(1)).into_any_element(), (2. * CHIP + 4., CHIP))
    };
    if tool == Tool::Spotlight {
        cells.push(pair(state.spot_round, [("line-rect", "Rectangle"), ("line-ellipse", "Ellipse")], Action::SpotRound));
    }
    if tool == Tool::Measure {
        cells.push(pair(state.measure_box, [("line-ruler", "Distance"), ("line-rect", "Size box")], Action::MeasureBox));
    }
    if tool.has_stroke() {
        let dots = SWATCHES.iter().enumerate().map(|(i, &c)| {
            let act = act.clone();
            color_dot(("swatch", i), c, c == color).on_click(move |_, w, cx| act(Action::Color(c), w, cx))
        });
        let strip = div()
            .flex()
            .items_center()
            .gap(px(PROPS_GAP))
            .children(dots)
            .child(icon_button_inert("more-colors", "color-picker", 16.).size(px(30.)).aria_label("More colors"));
        cells.push((strip.into_any_element(), (SWATCHES.len() as f32 * (26. + PROPS_GAP) + 30., 30.)));
    }
    // A value combo under its caption (UValueCombo, 86 wide).
    let value_combo = |id: &'static str, name: &'static str, caption: String, labels: &'static [&'static str], at: usize, action: fn(usize) -> Action| {
        let act = act.clone();
        let combo = combo_box(id, labels, at).w(px(86.)).h(px(28.)).aria_label(name).on_select(move |&i, w, cx| act(action(i), w, cx));
        let caption = txt(10.).text_color(TEXT_TERTIARY).child(caption);
        let cell = div().flex().flex_col().items_center().gap(px(2.)).child(caption).child(combo);
        (cell.into_any_element(), (86., (10. * LINE_HEIGHT).ceil() + 2. + 28.))
    };
    if tool.has_width() {
        // shortcut: the combo lists presets only, so a typed width between two of them shows
        // in the caption over the preset below it; give the kit an editable combo to fix that.
        let at = WIDTHS.iter().rposition(|&w| w <= state.width).unwrap_or(0);
        let caption = if WIDTHS[at] == state.width { "Stroke".into() } else { format!("Stroke {} px", state.width) };
        cells.push(value_combo("stroke-width", "Stroke width", caption, &WIDTH_LABELS, at, |i| Action::Width(WIDTHS[i])));
    }
    if tool == Tool::Arrow {
        let at = HEADS.iter().position(|&h| h == state.head).unwrap_or(0);
        let act = act.clone();
        let combo = combo_box("arrow-head", &["Filled head", "Open head", "Double head"], at)
            .w(px(150.))
            .h(px(28.))
            .aria_label("Arrow head")
            .on_select(move |&i, w, cx| act(Action::Head(HEADS[i]), w, cx));
        cells.push((combo.into_any_element(), (150., 28.)));
    }
    if tool == Tool::Step {
        let at = STEP_SIZES.iter().position(|&s| s == state.step_size).unwrap_or(3);
        cells.push(value_combo("step-size", "Step marker size", "Size".into(), &STEP_LABELS, at, |i| Action::StepSize(STEP_SIZES[i])));
    }
    if tool.has_fill() {
        let (act, fill) = (act.clone(), state.fill);
        let chip = tool_chip("fill-color", ICON, "Fill shapes", fill, true).on_click(move |_, w, cx| act(Action::Fill(!fill), w, cx));
        cells.push((chip.into_any_element(), (CHIP, CHIP)));
    }
    if cells.is_empty() {
        return None;
    }
    let mut strip = div().flex().items_center().gap(px(PROPS_GAP));
    let mut size = (-(2. * PROPS_GAP + 1.), 0f32);
    for (i, (cell, (w, h))) in cells.into_iter().enumerate() {
        strip = strip.when(i > 0, |s| s.child(divider())).child(cell);
        size = (size.0 + w + 2. * PROPS_GAP + 1., size.1.max(h));
    }
    Some((strip.into_any_element(), size))
}
