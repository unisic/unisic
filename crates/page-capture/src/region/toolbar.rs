//! The floating capture toolbar of OverlayWindow.qml: the tool chips with the Shapes group
//! folded into one, undo and redo, Capture and cancel, and the sub-row the active tool opens.
//! It follows the selection (below it, above when there is no room, over its bottom edge
//! when neither fits) or keeps the place overlayToolbarPosition names.

use gpui::{
    AnyElement, App, CursorStyle, DispatchPhase, FontWeight, MouseDownEvent, Rgba, Window, canvas, div, linear_color_stop, linear_gradient,
    prelude::*, px,
};
use std::rc::Rc;
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{kit::*, theme::*};
use unisic_tools::{
    Chip, Drawing, main_row,
    props::{self, CHIP, GAP, divider, tool_chip_for},
    shapes,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    /// A tool, undo or redo, or an option of the active tool.
    Draw(props::Action),
    Confirm,
    /// Capture the selection as a scrolling screenshot instead.
    Scroll,
    /// Open the selection in the editor with its text selection started.
    ReadText,
    Cancel,
    /// The selected marks go (the Delete shape chip).
    Delete,
}

type Act = Rc<dyn Fn(Action, &mut Window, &mut App)>;

/// The pill is its column plus 24 wide and 14 high.
const PAD: (f32, f32) = (12., 7.);
const ROW_GAP: f32 = 4.;
const ICON_BUTTON: f32 = 38.;
/// From the selection, and the least from the screen edge.
const MARGIN: f32 = 12.;
const EDGE: f32 = 8.;
pub struct State<'a> {
    pub drawing: &'a Drawing,
    /// The options the bar shows: the selected mark's, else the active tool's.
    pub props: &'static [unisic_tools::Prop],
    pub fonts: &'static [&'static str],
    pub can_undo: bool,
    pub can_redo: bool,
    /// Picking for a scrolling capture: no tools, and the button says what it starts.
    pub scroll: bool,
    pub confirm: &'static str,
    pub can_scroll: bool,
    /// A screenshot's Read text button (not for Measure, Read text or a scrolling pick).
    pub read_text: bool,
    /// The glyph size, `props::OVERLAY_ICON`.
    pub icon: f32,
    /// editorIconStyle.
    pub icons: unisic_tools::tools::Icons,
    /// hiddenTools.
    pub hidden: &'a str,
    /// overlayToolbarPosition.
    pub position: &'a str,
}

/// Where the pill of size `bar` goes for the selection `sel` (left, top, right, bottom)
/// on a `screen`, all in logical pixels (toolbarX, toolbarY). `position` is "follow" or
/// a fixed place such as "top-left" or "middle-center"; only "follow" avoids the selection.
pub fn place(sel: [f32; 4], bar: (f32, f32), screen: (f32, f32), position: &str) -> (f32, f32) {
    let clamp = |v: f32, bar: f32, size: f32| v.min(size - bar - EDGE).max(EDGE);
    let follow = position == "follow";
    let x = match () {
        _ if follow => (sel[0] + sel[2] - bar.0) / 2.,
        _ if position.contains("left") => MARGIN,
        _ if position.contains("right") => screen.0 - bar.0 - MARGIN,
        _ => (screen.0 - bar.0) / 2.,
    };
    let (below, above) = (sel[3] + MARGIN, sel[1] - bar.1 - MARGIN);
    let y = match () {
        _ if follow && below + bar.1 <= screen.1 - EDGE => below,
        _ if follow && above >= EDGE => above,
        _ if follow => screen.1 - bar.1 - EDGE,
        // Under the mode badge (top 8, 28 high).
        _ if position.contains("top") => MARGIN + 44.,
        _ if position.contains("bottom") => screen.1 - bar.1 - MARGIN,
        _ => (screen.1 - bar.1) / 2.,
    };
    (clamp(x, bar.0, screen.0).round(), clamp(y, bar.1, screen.1).round())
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
    let tools = &state.drawing.tools;
    // The shared cells speak the drawing's actions.
    let draw: props::Act = {
        let act = act.clone();
        Rc::new(move |a, w: &mut Window, cx: &mut App| act(Action::Draw(a), w, cx))
    };
    let chip = |icon: &'static str, label: String, active: bool, enabled: bool, a: Action| -> AnyElement {
        let c = tool_chip(icon, state.icon, label, active, enabled);
        if enabled { c.on_click(on(a)).into_any_element() } else { c.into_any_element() }
    };

    // The main row's Flow: the tools, undo, redo and a divider in a chip-tall slot.
    let mut flow: Vec<AnyElement> = main_row(state.hidden)
        .map(|c| match c {
            Chip::Tool(t) => tool_chip_for(t, &state.icons, state.icon, tools.active == t, &draw),
            Chip::Shapes => chip("shapes", arg(tr("%1 tool group"), &[&tr("Shapes")]), tools.shapes_active(), true, Action::Draw(props::Action::Shapes)),
        })
        .collect();
    flow.push(chip("edit-undo", tr("Undo").into(), false, state.can_undo, Action::Draw(props::Action::Undo)));
    flow.push(chip("edit-redo", trc("OverlayWindow", "Redo").into(), false, state.can_redo, Action::Draw(props::Action::Redo)));
    let mut flow_items = vec![CHIP; flow.len()];
    flow.push(div().w(px(1.)).h(px(CHIP)).flex().items_center().child(divider()).into_any_element());
    flow_items.push(1.);
    if state.scroll {
        flow.clear();
        flow_items.clear();
    }
    let confirm = state.confirm;

    // UButton compact: 14 px sides, a 16 px icon, 7 px gap, 13 px semibold text.
    let capture_w = (14. + 16. + 7. + text_width(window, confirm, FONT_S + 1., FontWeight::SEMIBOLD, None) + 14.).ceil();
    let max_bar = (screen.0 - 40.).max(200.);
    let ends = if state.scroll { ICON_BUTTON + capture_w + GAP } else { 2. * ICON_BUTTON + capture_w + 3. * GAP };
    let ends = ends + if state.read_text && !state.scroll { ICON_BUTTON + GAP } else { 0. };
    let flow_w = if state.scroll { 0. } else { natural(&flow_items).min(max_bar - ends).max(45.) };
    let flow_lines = lines(&flow_items, flow_w);
    let row = (flow_w + ends, flow_height(flow_lines).max(ICON_BUTTON));

    // The sub-row: the Shapes group's chips, Delete shape while a mark is selected and a
    // divider, then the tool's props.
    let mut sub: Vec<(AnyElement, f32)> = Vec::new();
    let selected = !state.drawing.selection().is_empty();
    if tools.shapes_active() && !state.scroll {
        sub.extend(shapes(state.hidden).map(|t| (tool_chip_for(t, &state.icons, state.icon, tools.active == t, &draw), CHIP)));
    }
    if selected && !state.scroll {
        sub.push((chip("edit-delete", tr("Delete shape").into(), false, true, Action::Delete), CHIP));
    }
    if (tools.shapes_active() || (tools.active == unisic_tools::Tool::Edit && selected)) && !state.scroll {
        sub.push((divider().into_any_element(), 1.));
    }
    // The tool's options wrap inside the main row's width, so the bar keeps its width from
    // tool to tool; only an option wider than the row on its own widens it.
    let room = row.0;
    let mut line_h = CHIP;
    if !state.scroll
        // The overlay's bar: no recent colours (the original passes none).
        && let Some((strip, (w, h))) = props::props(
            state.drawing,
            state.props,
            &props::Bar { variant: props::Variant::Bar, max_width: room, group_limit: room, recent: false, quick_stickers: &[], sticker_art: &[], fonts: state.fonts, rings: None },
            &draw,
        )
    {
        sub.push((strip, w));
        line_h = line_h.max(h);
    }
    let sub_items: Vec<f32> = sub.iter().map(|s| s.1).collect();
    let sub_w = natural(&sub_items).min(room).max(sub_items.iter().copied().fold(0., f32::max));
    let sub_lines = lines(&sub_items, sub_w);
    let sub_h = if sub.is_empty() { 0. } else { sub_lines as f32 * (line_h + GAP) - GAP + ROW_GAP };

    let bar = ((row.0.max(sub_w) + 2. * PAD.0).ceil(), (row.1 + sub_h + 2. * PAD.1).ceil());
    let (x, y) = place(sel, bar, screen, state.position);
    let shadow = SHADOW.rgba();
    let shadow = Rgba { a: shadow.a * 0.6, ..shadow };
    // The colour popup hangs under the pill, or sits over it where the screen ends.
    let popup = (!state.scroll).then(|| props::color_popup(state.drawing, &draw)).flatten().map(|(p, (w, h))| {
        let top = if y + bar.1 + 6. + h <= screen.1 - EDGE { y + bar.1 + 6. } else { (y - h - 6.).max(EDGE) };
        div().absolute().left(px((x + (bar.0 - w) / 2.).clamp(EDGE, (screen.0 - w - EDGE).max(EDGE)))).top(px(top)).cursor(CursorStyle::Arrow).child(p)
    });
    let pill = div()
        .id("capture-toolbar")
        .aria_label(tr("Capture tools"))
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
                        .when(state.read_text, |d| {
                            d.child(
                                icon_button("read-text", "ocr", 15., false)
                                    .aria_label("Read text")
                                    .aria_description("Open the selection in the editor to select and copy its text")
                                    .on_click(on(Action::ReadText)),
                            )
                        })
                        .child(if state.can_scroll {
                            icon_button("scroll", "chevron-down", 15., false)
                                .aria_label(tr("Scrolling capture"))
                                .aria_description(tr("Capture long screenshot by scrolling"))
                                .on_click(on(Action::Scroll))
                                .into_any_element()
                        } else {
                            icon_button_inert("scroll", "chevron-down", 15.).into_any_element()
                        })
                })
                .child(button("capture", confirm, "checkmark", Variant::Filled, true).aria_description(tr("Space or Enter also confirms")).on_click(on(Action::Confirm)))
                .child(icon_button("cancel", "close", 15., false).aria_label(tr("Cancel")).aria_description(tr("Escape also cancels")).on_click(on(Action::Cancel))),
        )
        .when(!sub.is_empty(), |d| {
            d.child(div().w(px(sub_w)).flex().flex_wrap().justify_center().items_center().gap(px(GAP)).children(sub.into_iter().map(|s| s.0)))
        });
    div().absolute().inset_0().child(pill).children(popup).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (1920., 1080.);
    const BAR: (f32, f32) = (900., 54.);

    fn follow(sel: [f32; 4]) -> (f32, f32) {
        place(sel, BAR, SCREEN, "follow")
    }

    #[test]
    fn below_the_selection_and_centred() {
        assert_eq!(follow([500., 200., 1100., 600.]), (350., 612.));
    }

    #[test]
    fn flips_above_when_the_bottom_is_short() {
        assert_eq!(follow([500., 300., 1100., 1050.]), (350., 234.));
    }

    #[test]
    fn overlaps_the_bottom_edge_of_a_full_height_selection() {
        assert_eq!(follow([0., 30., 1920., 1080.]), (510., 1018.));
    }

    #[test]
    fn stays_on_the_screen_sideways() {
        assert_eq!(follow([0., 100., 50., 200.]).0, 8.);
        assert_eq!(follow([1880., 100., 1920., 200.]).0, 1920. - 900. - 8.);
    }

    #[test]
    fn fixed_positions_keep_their_place_whatever_the_selection() {
        let at = |position| place([500., 200., 1100., 600.], BAR, SCREEN, position);
        assert_eq!(at("top-left"), (12., 56.));
        assert_eq!(at("top-center"), (510., 56.));
        assert_eq!(at("middle-right"), (1920. - 900. - 12., 513.));
        assert_eq!(at("bottom-center"), (510., 1080. - 54. - 12.));
        assert_eq!(at("middle-center"), at("nonsense"));
        // Wider than the screen allows: still 8 px in.
        assert_eq!(place([0.; 4], (1910., 54.), SCREEN, "top-right").0, 8.);
    }

    #[test]
    fn flow_wraps_like_qt() {
        assert_eq!(lines(&[40.; 5], 220.), 1);
        assert_eq!(lines(&[40.; 5], 219.), 2);
        assert_eq!(lines(&[40.; 5], 40.), 5);
        assert_eq!(natural(&[40., 40., 1.]), 91.);
    }
}
