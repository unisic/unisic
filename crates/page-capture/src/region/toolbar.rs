//! The floating capture toolbar of OverlayWindow.qml: the tool chips with the Shapes group
//! folded into one, undo and redo, Capture and cancel, and the sub-row the active tool opens.
//! It follows the selection: below it, above when there is no room, and over its bottom
//! edge when neither fits.

use super::tools::{Chip, Tool, Tools, main_row, shapes};
use gpui::{
    AnyElement, App, CursorStyle, DispatchPhase, Div, FontWeight, MouseDownEvent, Rgba, Window, canvas, div, linear_color_stop, linear_gradient,
    prelude::*, px, };
use std::rc::Rc;
use unisic_annotate::Head;
use unisic_kit::{kit::*, theme::*};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Pick(Tool),
    Shapes,
    Undo,
    Redo,
    Confirm,
    /// Capture the selection as a scrolling screenshot instead.
    Scroll,
    Cancel,
    Color(u32),
    Width(f32),
    SpotRound(bool),
    MeasureBox(bool),
    Head(Head),
    Fill(bool),
    StepSize(f32),
}

type Act = Rc<dyn Fn(Action, &mut Window, &mut App)>;

const CHIP: f32 = 40.;
const GAP: f32 = 5.;
/// overlayIconSize's default.
const ICON: f32 = 24.;
/// The pill is its column plus 24 wide and 14 high.
const PAD: (f32, f32) = (12., 7.);
const ROW_GAP: f32 = 4.;
const ICON_BUTTON: f32 = 38.;
/// From the selection, and the least from the screen edge.
const MARGIN: f32 = 12.;
const EDGE: f32 = 8.;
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

pub struct State<'a> {
    pub tools: &'a Tools,
    pub can_undo: bool,
    pub can_redo: bool,
    /// What the active tool draws with, 0xRRGGBB.
    pub color: u32,
    pub width: f32,
    /// Picking for a scrolling capture: no tools, and the button says what it starts.
    pub scroll: bool,
    pub can_scroll: bool,
    pub spot_round: bool,
    pub measure_box: bool,
    pub head: Head,
    pub fill: bool,
    pub step_size: f32,
}

/// Where the pill of size `bar` goes for the selection `sel` (left, top, right, bottom)
/// on a `screen`, all in logical pixels (toolbarX, toolbarY with "follow").
pub fn place(sel: [f32; 4], bar: (f32, f32), screen: (f32, f32)) -> (f32, f32) {
    let clamp = |v: f32, bar: f32, size: f32| v.min(size - bar - EDGE).max(EDGE);
    let x = clamp((sel[0] + sel[2] - bar.0) / 2., bar.0, screen.0);
    let (below, above) = (sel[3] + MARGIN, sel[1] - bar.1 - MARGIN);
    let y = if below + bar.1 <= screen.1 - EDGE {
        below
    } else if above >= EDGE {
        above
    } else {
        clamp(screen.1 - bar.1 - EDGE, bar.1, screen.1)
    };
    (x.round(), y.round())
}

/// How many lines a Flow of these item widths wraps into at `width`.
fn lines(items: &[f32], width: f32) -> usize {
    let (mut lines, mut x) = (1, 0.);
    for &w in items {
        if x > 0. && x + w > width {
            lines += 1;
            x = 0.;
        }
        x += w + GAP;
    }
    lines
}

fn natural(items: &[f32]) -> f32 {
    items.iter().sum::<f32>() + GAP * items.len().saturating_sub(1) as f32
}

fn flow_height(lines: usize) -> f32 {
    lines as f32 * CHIP + (lines - 1) as f32 * GAP
}

pub fn toolbar(
    sel: [f32; 4],
    screen: (f32, f32),
    state: State,
    window: &Window,
    act: impl Fn(Action, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let act: Act = Rc::new(act);
    let on = |a: Action| {
        let act = act.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| act(a, window, cx)
    };
    let tools = state.tools;
    let chip = |icon: &'static str, label: String, active: bool, enabled: bool, a: Action| -> AnyElement {
        let c = tool_chip(icon, ICON, label, active, enabled);
        if enabled { c.on_click(on(a)).into_any_element() } else { c.into_any_element() }
    };
    let tool_chip_for = |t: Tool| {
        let s = t.spec();
        let label = match s.key {
            Some(k) => format!("{} ({})", s.label, k.to_ascii_uppercase()),
            None => s.label.to_string(),
        };
        chip(s.icon, label, tools.active == t, true, Action::Pick(t))
    };

    // The main row's Flow: the tools, undo, redo and a divider in a chip-tall slot.
    let mut flow: Vec<AnyElement> = main_row()
        .map(|c| match c {
            Chip::Tool(t) => tool_chip_for(t),
            Chip::Shapes => chip("shapes", "Shapes tool group".into(), tools.shapes_active(), true, Action::Shapes),
        })
        .collect();
    flow.push(chip("edit-undo", "Undo".into(), false, state.can_undo, Action::Undo));
    flow.push(chip("edit-redo", "Redo".into(), false, state.can_redo, Action::Redo));
    let mut flow_items = vec![CHIP; flow.len()];
    flow.push(div().w(px(1.)).h(px(CHIP)).flex().items_center().child(divider()).into_any_element());
    flow_items.push(1.);
    if state.scroll {
        flow.clear();
        flow_items.clear();
    }
    let confirm = if state.scroll { "Start scrolling" } else { "Capture" };

    // UButton compact: 14 px sides, a 16 px icon, 7 px gap, 13 px semibold text.
    let capture_w = (14. + 16. + 7. + text_width(window, confirm, FONT_S + 1., FontWeight::SEMIBOLD, None) + 14.).ceil();
    let max_bar = (screen.0 - 40.).max(200.);
    let ends = if state.scroll { ICON_BUTTON + capture_w + GAP } else { 2. * ICON_BUTTON + capture_w + 3. * GAP };
    let flow_w = if state.scroll { 0. } else { natural(&flow_items).min(max_bar - ends).max(45.) };
    let flow_lines = lines(&flow_items, flow_w);
    let row = (flow_w + ends, flow_height(flow_lines).max(ICON_BUTTON));

    // The sub-row: the Shapes group's chips and a divider, then the tool's props.
    let mut sub: Vec<(AnyElement, f32)> = Vec::new();
    if tools.shapes_active() && !state.scroll {
        sub.extend(shapes().map(|t| (tool_chip_for(t), CHIP)));
        sub.push((divider().into_any_element(), 1.));
    }
    let mut line_h = CHIP;
    if !state.scroll
        && let Some((strip, (w, h))) = props(tools.active, &state, &act)
    {
        sub.push((strip, w));
        line_h = line_h.max(h);
    }
    let sub_items: Vec<f32> = sub.iter().map(|s| s.1).collect();
    let sub_w = natural(&sub_items).min(max_bar);
    let sub_lines = lines(&sub_items, sub_w);
    let sub_h = if sub.is_empty() { 0. } else { sub_lines as f32 * (line_h + GAP) - GAP + ROW_GAP };

    let bar = ((row.0.max(sub_w) + 2. * PAD.0).ceil(), (row.1 + sub_h + 2. * PAD.1).ceil());
    let (x, y) = place(sel, bar, screen);
    let shadow = SHADOW.rgba();
    let shadow = Rgba { a: shadow.a * 0.6, ..shadow };
    div()
        .id("capture-toolbar")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(bar.0))
        .h(px(bar.1))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(ROW_GAP))
        .rounded(px(27.))
        .bg(linear_gradient(180., linear_color_stop(lighter(PRIMARY, 1.25), 0.), linear_color_stop(rgb(PRIMARY), 1.)))
        .border_1()
        .border_color(DIVIDER)
        .shadow(drop_shadow(shadow, 5., 28.))
        .opacity(0.97)
        .cursor(CursorStyle::Arrow)
        // The overlay listens on the whole window; a press here must not start a selection.
        // By bounds, not by hover: a disabled chip occludes the bar under it, and gpui calls
        // nothing hovered after a key press until the pointer moves. First child, so the
        // chips still get the press.
        .child(
            canvas(
                |_, _, _| {},
                |bounds, _, window, _| {
                    window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && bounds.contains(&e.position) {
                            cx.stop_propagation();
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(GAP))
                .when(!state.scroll, |d| {
                    d.child(div().w(px(flow_w)).flex().flex_wrap().items_center().gap(px(GAP)).children(flow))
                        .child(if state.can_scroll {
                            icon_button("scroll", "chevron-down", 15., false)
                                .aria_label("Scrolling capture")
                                .on_click(on(Action::Scroll))
                                .into_any_element()
                        } else {
                            icon_button_inert("scroll", "chevron-down", 15.).into_any_element()
                        })
                })
                .child(button("capture", confirm, "checkmark", Variant::Filled, true).on_click(on(Action::Confirm)))
                .child(icon_button("cancel", "close", 15., false).aria_label("Cancel").on_click(on(Action::Cancel))),
        )
        .when(!sub.is_empty(), |d| {
            d.child(div().w(px(sub_w)).flex().flex_wrap().justify_center().items_center().gap(px(GAP)).children(sub.into_iter().map(|s| s.0)))
        })
        .into_any_element()
}

fn divider() -> Div {
    div().w(px(1.)).h(px(28.)).flex_none().bg(DIVIDER)
}

/// ToolPropsBar's overlay variant as far as this port goes, cell by cell with a divider
/// between: the spotlight's shape, the swatches and the colour picker (inert until there is
/// a colour dialog), and for a tool with a width its combo under the "Stroke" caption.
/// With its size, for the pill's.
fn props(tool: Tool, state: &State, act: &Act) -> Option<(AnyElement, (f32, f32))> {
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
            color_dot(("swatch", i), c, c == state.color).on_click(move |_, w, cx| act(Action::Color(c), w, cx))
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

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (1920., 1080.);
    const BAR: (f32, f32) = (900., 54.);

    #[test]
    fn below_the_selection_and_centred() {
        assert_eq!(place([500., 200., 1100., 600.], BAR, SCREEN), (350., 612.));
    }

    #[test]
    fn flips_above_when_the_bottom_is_short() {
        assert_eq!(place([500., 300., 1100., 1050.], BAR, SCREEN), (350., 234.));
    }

    #[test]
    fn overlaps_the_bottom_edge_of_a_full_height_selection() {
        assert_eq!(place([0., 30., 1920., 1080.], BAR, SCREEN), (510., 1018.));
    }

    #[test]
    fn stays_on_the_screen_sideways() {
        assert_eq!(place([0., 100., 50., 200.], BAR, SCREEN).0, 8.);
        assert_eq!(place([1880., 100., 1920., 200.], BAR, SCREEN).0, 1920. - 900. - 8.);
    }

    #[test]
    fn flow_wraps_like_qt() {
        assert_eq!(lines(&[40.; 5], 220.), 1);
        assert_eq!(lines(&[40.; 5], 219.), 2);
        assert_eq!(lines(&[40.; 5], 40.), 5);
        assert_eq!(natural(&[40., 40., 1.]), 91.);
    }
}
