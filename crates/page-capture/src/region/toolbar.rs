//! The floating capture toolbar of OverlayWindow.qml: the tool chips with the Shapes group
//! folded into one, undo and redo, Capture and cancel, and the sub-row the active tool opens.
//! It follows the selection (below it, above when there is no room, over its bottom edge
//! when neither fits) or keeps the place overlayToolbarPosition names.

use gpui::{
    AnyElement, App, Bounds, CursorStyle, DispatchPhase, Div, FontWeight, MouseDownEvent, Pixels, Rgba, Role, Stateful, Toggled, Window, canvas, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};
use std::{cell::RefCell, rc::Rc};
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{kit::*, settings, theme::*};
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
    /// A switch of `SOUND`, by its setting.
    Sound(&'static str),
}

/// The Record page's two sound switches: glyph off and on, name and setting.
pub const SOUND: [([&str; 2], &str, &str); 2] = [
    (["line-volume-off", "line-volume"], "Record system audio", "recordSystemAudio"),
    (["line-mic-off", "line-mic"], "Record microphone", "recordMicrophone"),
];

/// `SOUND`'s states where the Record page has the switches: for a video. A GIF has no sound.
pub fn sound(purpose: super::Purpose, cx: &App) -> Option<[bool; 2]> {
    (purpose == super::Purpose::Video).then(|| SOUND.map(|(_, _, name)| settings::flag(cx, name)))
}

/// The mode badge at the top of the screen, a video's with the sound switches in it: seen
/// before anything is selected, where the toolbar only comes with a selection.
pub fn badge(purpose: super::Purpose, sound: Option<[bool; 2]>, bars: &Bars, act: impl Fn(Action, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let tint = rgb(purpose.colour());
    let act = Rc::new(act);
    let height = BADGE[usize::from(sound.is_some())];
    let switch = |((icons, name, setting), on): ((_, &'static str, &'static str), bool)| {
        let act = act.clone();
        let icons: [&'static str; 2] = icons;
        div()
            .id(setting)
            .role(Role::Switch)
            .aria_label(tr(name))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .size(px(SWITCH))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(SWITCH / 2.))
            .cursor_pointer()
            .child(icon(icons[usize::from(on)], 20.).text_color(rgb(REC_BADGE_TEXT)))
            .fade(setting, f32::from(u8::from(on)), ANIM_FAST, move |d, t, h| {
                d.bg(alpha(REC_BADGE_TEXT, 0.22 * t + 0.12 * h)).when(h > 0., |d| d.child(hover_tip_over(tr(name).into(), h, SWITCH)))
            })
            .pressed(0.1)
            .tab_stop(2., SWITCH / 2. - 2.)
            .on_click(move |_, window, cx| act(Action::Sound(setting), window, cx))
            .debug_selector(|| setting.into())
    };
    div()
        .id("capture-mode")
        .h(px(height))
        .pl(px(12.))
        .pr(px(if sound.is_some() { (height - SWITCH) / 2. - 1. } else { 12. }))
        .gap(px(6.))
        .flex()
        .items_center()
        .rounded(px(height / 2.))
        .bg(REC_BADGE_BG)
        .border_1()
        .border_color(tint)
        .child(icon(purpose.icon(), 13.).text_color(tint))
        .child(txt(12.).font_weight(FontWeight::BOLD).text_color(rgb(REC_BADGE_TEXT)).child(purpose.label()))
        .when_some(sound, |d, on| {
            d.cursor(CursorStyle::Arrow).child(press_stop(bars)).child(div().ml(px(2.)).w(px(1.)).h(px(20.)).bg(alpha(REC_BADGE_TEXT, 0.25))).children(SOUND.into_iter().zip(on).map(switch))
        })
}

/// Where the overlay's bars were last painted.
pub type Bars = Rc<RefCell<Vec<Bounds<Pixels>>>>;

/// The overlay listens on the whole window; a press on what this is a child of must not
/// start a selection. By bounds, not by hover: a disabled chip occludes the bar under it,
/// and gpui calls nothing hovered after a key press until the pointer moves. Before the
/// chips, so they still get the press. Its place goes into `bars`.
fn press_stop(bars: &Bars) -> impl IntoElement {
    let bars = bars.clone();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            bars.borrow_mut().push(bounds);
            window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && bounds.contains(&e.position) {
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

type Act = Rc<dyn Fn(Action, &mut Window, &mut App)>;

/// The pill is its column plus 24 wide and 14 high.
const PAD: (f32, f32) = (12., 7.);
const ROW_GAP: f32 = 4.;
/// From the selection, and the least from the screen edge.
const MARGIN: f32 = 12.;
const EDGE: f32 = 8.;
/// The mode badge's top, and its height plain and with the sound switches in it.
pub const BADGE_TOP: f32 = 8.;
const BADGE: [f32; 2] = [28., 40.];
const SWITCH: f32 = 32.;
/// The highest place of the bar that leaves the badge clear.
pub const UNDER_BADGE: f32 = BADGE_TOP + BADGE[1] + EDGE;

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
    /// The badge has the sound switches, so the bar keeps off it.
    pub sound: bool,
    /// The glyph size, `props::OVERLAY_ICON`.
    pub icon: f32,
    /// editorIconStyle.
    pub icons: unisic_tools::tools::Icons,
    /// hiddenTools.
    pub hidden: &'a str,
    /// overlayToolbarPosition.
    pub position: &'a str,
    pub bars: &'a Bars,
}

/// Where the pill of size `bar` goes for the selection `sel` (left, top, right, bottom)
/// on a `screen`, all in logical pixels (toolbarX, toolbarY). `position` is "follow" or
/// a fixed place such as "top-left" or "middle-center"; only "follow" avoids the selection,
/// and goes above it no higher than `top`.
pub fn place(sel: [f32; 4], bar: (f32, f32), screen: (f32, f32), position: &str, top: f32) -> (f32, f32) {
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
        _ if follow && above >= top => above,
        _ if follow => screen.1 - bar.1 - EDGE,
        _ if position.contains("top") => UNDER_BADGE,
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

/// The buttons beside the tools with their gaps: Read text, Scrolling capture and a
/// divider, the `capture_w` wide confirm button and cancel.
fn ends(state: &State, capture_w: f32) -> f32 {
    let last = natural(&[capture_w, CHIP]);
    if state.scroll {
        return last;
    }
    GAP + if state.read_text { CHIP + GAP } else { 0. } + natural(&[CHIP, 1., last])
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
    let ends = ends(&state, capture_w);
    let flow_w = if state.scroll { 0. } else { natural(&flow_items).min(max_bar - ends).max(45.) };
    let flow_lines = lines(&flow_items, flow_w);
    let row = (flow_w + ends, flow_height(flow_lines).max(CHIP));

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
    let split = (tools.shapes_active() || (tools.active == unisic_tools::Tool::Edit && selected)) && !state.scroll;
    if split {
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
        // Options on a line of their own leave the divider nothing to divide.
        if split && natural(&sub.iter().map(|s| s.1).chain([w]).collect::<Vec<_>>()) > room {
            sub.pop();
        }
        sub.push((strip, w));
        line_h = line_h.max(h);
    }
    let sub_items: Vec<f32> = sub.iter().map(|s| s.1).collect();
    let sub_w = natural(&sub_items).min(room).max(sub_items.iter().copied().fold(0., f32::max));
    let sub_lines = lines(&sub_items, sub_w);
    let sub_h = if sub.is_empty() { 0. } else { sub_lines as f32 * (line_h + GAP) - GAP + ROW_GAP };

    let bar = ((row.0.max(sub_w) + 2. * PAD.0).ceil(), (row.1 + sub_h + 2. * PAD.1).ceil());
    let (x, y) = place(sel, bar, screen, state.position, if state.sound { UNDER_BADGE } else { EDGE });
    let shadow = SHADOW.rgba();
    let shadow = Rgba { a: shadow.a * 0.6, ..shadow };
    // The colour popup hangs under the pill, or sits over it where the screen ends.
    let popup = (!state.scroll).then(|| props::color_popup(state.drawing, &draw)).flatten().map(|(p, (w, h))| {
        let top = if y + bar.1 + 6. + h <= screen.1 - EDGE { y + bar.1 + 6. } else { (y - h - 6.).max(EDGE) };
        div().absolute().left(px((x + (bar.0 - w) / 2.).clamp(EDGE, (screen.0 - w - EDGE).max(EDGE)))).top(px(top)).cursor(CursorStyle::Arrow).child(press_stop(state.bars)).child(p)
    });
    let pill = div()
        .id("capture-toolbar")
        .debug_selector(|| "capture-toolbar".into())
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
        .child(press_stop(state.bars))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(GAP))
                .when(!state.scroll, |d| {
                    d.child(div().w(px(flow_w)).flex().flex_wrap().items_center().gap(px(GAP)).children(flow))
                        .when(state.read_text, |d| {
                            d.child(
                                tool_chip("ocr", state.icon, tr("Read text"), false, true)
                                    .aria_description(tr("Open the selection in the editor to select and copy its text"))
                                    .on_click(on(Action::ReadText)),
                            )
                        })
                        .child(
                            tool_chip("line-scroll", state.icon, tr("Scrolling capture"), false, state.can_scroll)
                                .aria_description(tr("Capture long screenshot by scrolling"))
                                .when(state.can_scroll, |c| c.on_click(on(Action::Scroll))),
                        )
                        .child(divider())
                })
                .child(button("capture", confirm, "checkmark", Variant::Filled, true).aria_description(tr("Space or Enter also confirms")).on_click(on(Action::Confirm)))
                .child(tool_chip("close", state.icon - 2., tr("Cancel"), false, true).aria_description(tr("Escape also cancels")).on_click(on(Action::Cancel))),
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
        place(sel, BAR, SCREEN, "follow", EDGE)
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
        let at = |position| place([500., 200., 1100., 600.], BAR, SCREEN, position, EDGE);
        assert_eq!(at("top-left"), (12., 56.));
        assert_eq!(at("top-center"), (510., 56.));
        assert_eq!(at("middle-right"), (1920. - 900. - 12., 513.));
        assert_eq!(at("bottom-center"), (510., 1080. - 54. - 12.));
        assert_eq!(at("middle-center"), at("nonsense"));
        // Wider than the screen allows: still 8 px in.
        assert_eq!(place([0.; 4], (1910., 54.), SCREEN, "top-right", EDGE).0, 8.);
    }

    #[test]
    fn a_bar_above_the_selection_keeps_off_the_sound_switches() {
        let above = |top: f32| place([500., 120., 1100., 1060.], BAR, SCREEN, "follow", top).1;
        assert_eq!((above(EDGE), above(UNDER_BADGE)), (54., 1080. - 54. - 8.));
        assert_eq!(place([500., 122., 1100., 1060.], BAR, SCREEN, "follow", UNDER_BADGE).1, UNDER_BADGE);
    }

    #[test]
    fn flow_wraps_like_qt() {
        assert_eq!(lines(&[40.; 5], 220.), 1);
        assert_eq!(lines(&[40.; 5], 219.), 2);
        assert_eq!(lines(&[40.; 5], 40.), 5);
        assert_eq!(natural(&[40., 40., 1.]), 91.);
    }
}
