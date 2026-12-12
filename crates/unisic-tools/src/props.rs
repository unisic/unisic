//! ToolPropsBar.qml: the options of the active tool, the same cells on the overlay's pill and
//! in the editor.

use crate::{Drawing, Tool};
use gpui::{
    AnyElement, App, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Window, canvas, div, linear_color_stop, linear_gradient,
    prelude::*, px, rgb,
};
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
    /// Opens the custom colour popup.
    MoreColors,
    /// The popup's pick: hue in degrees, saturation, value.
    Hsv(f32, f32, f32),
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
/// between: the spotlight's shape, the swatches, the recent colours and the colour picker,
/// and for a tool with a width its combo under the "Stroke" caption. With its size, for
/// the pill's.
pub fn props(state: &Drawing, act: &Act) -> Option<(AnyElement, (f32, f32))> {
    let cells = cells(state, act);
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

/// The cells of `props` each with its size, for a caller that lays them out itself (the
/// editor's inspector stacks them).
pub fn cells(state: &Drawing, act: &Act) -> Vec<(AnyElement, (f32, f32))> {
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
        // A recent colour that is also a swatch is already on offer a few dots to the left.
        let recent: Vec<u32> = crate::color::recent().into_iter().filter(|c| !SWATCHES.contains(c)).collect();
        let count = (SWATCHES.len() + recent.len()) as f32;
        let recent = recent.into_iter().enumerate().map(|(i, c)| {
            let act = act.clone();
            color_dot(("recent", i), c, c == color).on_click(move |_, w, cx| act(Action::Color(c), w, cx))
        });
        let more = act.clone();
        let strip = div().flex().flex_wrap().items_center().gap(px(PROPS_GAP)).children(dots).children(recent).child(
            icon_button("more-colors", "color-picker", 16., state.picker().is_some())
                .size(px(30.))
                .aria_label("More colors")
                .on_click(move |_, w, cx| more(Action::MoreColors, w, cx)),
        );
        cells.push((strip.into_any_element(), (count * (26. + PROPS_GAP) + 30., 30.)));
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
    cells
}

/// The popup's parts, in its own pixels: the padding, the saturation and value square, the
/// hue strip under it.
const POPUP_PAD: f32 = 12.;
const SV: (f32, f32) = (208., 130.);
const HUE_TOP: f32 = POPUP_PAD + SV.1 + 10.;
const HUE_H: f32 = 16.;
pub const POPUP: (f32, f32) = (SV.0 + 2. * POPUP_PAD, HUE_TOP + HUE_H + 10. + 26. + POPUP_PAD);

/// What a press or a drag at `p` (from the popup's corner) picks, given the hue it shows.
fn popup_pick(p: (f32, f32), hsv: [f32; 3]) -> Option<Action> {
    let x = ((p.0 - POPUP_PAD) / SV.0).clamp(0., 1.);
    if (POPUP_PAD..=POPUP_PAD + SV.1).contains(&p.1) {
        return Some(Action::Hsv(hsv[0], x, 1. - (p.1 - POPUP_PAD) / SV.1));
    }
    // Just short of 360, which is red again and would jump the knob back to the left.
    (HUE_TOP..=HUE_TOP + HUE_H).contains(&p.1).then(|| Action::Hsv(x * 359.9, hsv[1], hsv[2]))
}

/// The custom colour popup while it is open (UColorPopup, in the scene and not a dialog
/// window: the overlay must keep the keyboard): a saturation and value square, a hue
/// strip, and the colour as hex, which the keyboard types. `POPUP` is its size.
pub fn color_popup(state: &Drawing, act: &Act) -> Option<AnyElement> {
    let picker = state.picker()?;
    let hsv = picker.hsv;
    let [r, g, b, _] = state.color();
    let color = u32::from_be_bytes([0, r, g, b]);
    let [hr, hg, hb, _] = crate::color::from_hsv([hsv[0], 1., 1.]);
    let hue = u32::from_be_bytes([0, hr, hg, hb]);
    let hex = if picker.typed.is_empty() { format!("#{color:06X}") } else { format!("#{}", picker.typed) };
    let knob = |x: f32, y: f32| {
        div().absolute().left(px(x - 6.)).top(px(y - 6.)).size(px(12.)).rounded_full().border_2().border_color(rgb(THUMB_TOP)).shadow(drop_shadow(SHADOW, 1., 3.))
    };
    // The rainbow as six runs between the pure hues.
    let stops = [0., 60., 120., 180., 240., 300., 360.].map(|h| {
        let [r, g, b, _] = crate::color::from_hsv([h, 1., 1.]);
        rgb(u32::from_be_bytes([0, r, g, b]))
    });
    let runs = stops.windows(2).map(|w| div().flex_1().h_full().bg(linear_gradient(90., linear_color_stop(w[0], 0.), linear_color_stop(w[1], 1.)))).collect::<Vec<_>>();
    let act = act.clone();
    let panel = div()
        .id("color-popup")
        .relative()
        .w(px(POPUP.0))
        .h(px(POPUP.1))
        .rounded(px(RADIUS_M))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .shadow(drop_shadow(SHADOW, 5., 28.))
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .left(px(POPUP_PAD))
                .top(px(POPUP_PAD))
                .w(px(SV.0))
                .h(px(SV.1))
                .rounded(px(6.))
                .overflow_hidden()
                .bg(linear_gradient(90., linear_color_stop(rgb(0xFFFFFF), 0.), linear_color_stop(rgb(hue), 1.)))
                .child(div().size_full().bg(linear_gradient(180., linear_color_stop(gpui::transparent_black(), 0.), linear_color_stop(rgb(0x000000), 1.)))),
        )
        .child(knob(POPUP_PAD + hsv[1] * SV.0, POPUP_PAD + (1. - hsv[2]) * SV.1))
        .child(div().absolute().left(px(POPUP_PAD)).top(px(HUE_TOP)).w(px(SV.0)).h(px(HUE_H)).rounded(px(6.)).overflow_hidden().flex().children(runs))
        .child(knob(POPUP_PAD + hsv[0] / 360. * SV.0, HUE_TOP + HUE_H / 2.))
        .child(
            div()
                .absolute()
                .left(px(POPUP_PAD))
                .top(px(HUE_TOP + HUE_H + 10.))
                .w(px(SV.0))
                .h(px(26.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().size(px(22.)).flex_none().rounded_full().bg(rgb(color)).border_1().border_color(TEXT_25))
                .child(txt(FONT_S + 1.).font_family(FONT_MONO).text_color(rgb(TEXT_PRIMARY)).child(hex))
                .child(div().flex_1())
                .child(txt(FONT_S - 1.).text_color(TEXT_TERTIARY).child("Type a hex")),
        )
        // Over everything: presses and drags by position, and none of them reach the canvas
        // under the popup.
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let local = move |p: Point<Pixels>| (f32::from(p.x - bounds.origin.x), f32::from(p.y - bounds.origin.y));
                    let down = act.clone();
                    window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble && bounds.contains(&e.position) {
                            cx.stop_propagation();
                            if let Some(a) = popup_pick(local(e.position), hsv).filter(|_| e.button == MouseButton::Left) {
                                down(a, window, cx);
                            }
                        }
                    });
                    let drag = act.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble && bounds.contains(&e.position) && e.pressed_button == Some(MouseButton::Left) {
                            cx.stop_propagation();
                            if let Some(a) = popup_pick(local(e.position), hsv) {
                                drag(a, window, cx);
                            }
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        );
    Some(panel.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_popup_picks_by_position() {
        let hsv = [200., 0.5, 0.5];
        assert_eq!(popup_pick((POPUP_PAD, POPUP_PAD), hsv), Some(Action::Hsv(200., 0., 1.)));
        assert_eq!(popup_pick((POPUP_PAD + SV.0 + 50., POPUP_PAD + SV.1), hsv), Some(Action::Hsv(200., 1., 0.)), "past the edge is the edge");
        assert_eq!(popup_pick((POPUP_PAD + SV.0 / 2., HUE_TOP + 4.), hsv), Some(Action::Hsv(359.9 / 2., 0.5, 0.5)));
        assert_eq!(popup_pick((50., POPUP.1 - 4.), hsv), None, "the hex row picks nothing");
    }
}
