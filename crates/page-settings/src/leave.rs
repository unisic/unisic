// The Developer pane's "Leave filename field", after SmokeTests.cpp leaveFieldCheck: the
// file name template in After capture gives the keyboard back to Escape, to Enter and to
// a press anywhere else, and a press that ends it does not also work the control under it.
use super::{SettingsPage, Spots, TABS};
use gpui::{
    App, Bounds, Entity, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, Window, point, px,
};
use unisic_kit::settings;

const FIELD: &str = "filenameTemplate";
const SWITCH: &str = "openAfterSave";

fn draw(window: &mut Window, cx: &mut App) {
    window.draw(cx).clear(cx);
}

fn down(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let event = MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false };
    window.dispatch_event(PlatformInput::MouseDown(event), cx);
}

fn up(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let event = MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 };
    window.dispatch_event(PlatformInput::MouseUp(event), cx);
    draw(window, cx);
}

/// Runs in the window that shows `page`, from outside any update of its views: the
/// check draws frames of its own. The pane, its scroll and the switch end as they were.
pub fn leave_field_check(page: &Entity<SettingsPage>, window: &mut Window, cx: &mut App) -> String {
    let Some(tab) = TABS.iter().position(|t| t.0 == "After capture") else { return "FAIL (no After capture pane)".into() };
    let spots = Spots::default();
    spots.0.borrow_mut().extend([FIELD, SWITCH].map(|name| (name.to_owned(), Bounds::default())));
    cx.set_global(spots.clone());
    // The template is an advanced row.
    let (was_tab, was_query, was_advanced) = page.update(cx, |p, cx| {
        cx.notify();
        (std::mem::replace(&mut p.tab, tab), std::mem::take(&mut p.query), std::mem::replace(&mut p.advanced, [true; 10]))
    });
    let scroll = page.read(cx).scroll[tab].clone();
    let (was_offset, was_on) = (scroll.offset(), settings::flag(cx, SWITCH));
    let result = steps(page, &spots, &scroll, window, cx);
    if settings::flag(cx, SWITCH) != was_on {
        settings::set(cx, SWITCH, was_on);
    }
    scroll.set_offset(was_offset);
    page.update(cx, |p, cx| {
        (p.tab, p.query, p.advanced) = (was_tab, was_query, was_advanced);
        cx.notify();
    });
    cx.remove_global::<Spots>();
    result
}

fn steps(page: &Entity<SettingsPage>, spots: &Spots, scroll: &gpui::ScrollHandle, window: &mut Window, cx: &mut App) -> String {
    let spot = |name: &str| spots.0.borrow().get(name).copied().unwrap_or_default();
    // The first frame lays the pane out, the second draws it where a scroll put it.
    draw(window, cx);
    draw(window, cx);
    if spot(FIELD).size.width <= px(0.) || spot(SWITCH).size.width <= px(0.) {
        return "FAIL (the template field or the switch under it is not in the pane)".into();
    }
    // The template is an advanced row, drawn after the switch and further than a pane's
    // height from it: each is scrolled into view before it is pressed. The field keeps
    // the keyboard when it scrolls away, so the switch half can still leave it.
    let reveal = |name: &str, window: &mut Window, cx: &mut App| {
        let (at, view) = (spot(name), scroll.bounds());
        let shift = if at.top() - px(40.) < view.top() {
            view.top() - at.top() + px(40.)
        } else if at.bottom() + px(8.) > view.bottom() {
            view.bottom() - at.bottom() - px(8.)
        } else {
            px(0.)
        };
        if shift != px(0.) {
            scroll.set_offset(point(scroll.offset().x, scroll.offset().y + shift));
            draw(window, cx);
            draw(window, cx);
        }
        spot(name)
    };
    let field = reveal(FIELD, window, cx);
    // The note over the field: the variable bar covers what is under it.
    let beside = point(field.center().x, field.top() - px(10.));
    let input = page.read(cx).template.clone();
    let focus = |window: &mut Window, cx: &mut App| {
        input.update(cx, |i, cx| i.focus_all(window, cx));
        draw(window, cx);
        input.read(cx).focused(window)
    };
    let left = |window: &Window, cx: &App| !input.read(cx).focus_handle().is_focused(window);
    if !focus(window, cx) {
        return "SKIP (window inactive, the field cannot take focus)".into();
    }
    for (key, fail) in [("escape", "FAIL (Escape did not leave the field)"), ("enter", "FAIL (Enter did not leave the field)")] {
        focus(window, cx);
        let Ok(key) = Keystroke::parse(key) else { return fail.into() };
        window.dispatch_keystroke(key, cx);
        draw(window, cx);
        if !left(window, cx) {
            return fail.into();
        }
    }
    focus(window, cx);
    down(beside, window, cx);
    up(beside, window, cx);
    if !left(window, cx) {
        return "FAIL (a click beside the field did not leave it)".into();
    }
    let on = settings::flag(cx, SWITCH);
    focus(window, cx);
    let switch = reveal(SWITCH, window, cx);
    // Beside the switch now: the field is off screen and its note with it.
    let beside = point(switch.left() - px(16.), switch.center().y);
    down(switch.center(), window, cx);
    let drag = MouseMoveEvent { position: beside, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() };
    window.dispatch_event(PlatformInput::MouseMove(drag), cx);
    up(beside, window, cx);
    if settings::flag(cx, SWITCH) != on {
        return "FAIL (the switch toggled, the test changed a setting)".into();
    }
    if !left(window, cx) {
        return "FAIL (a press on a switch did not leave the field)".into();
    }
    for want in [!on, on] {
        down(switch.center(), window, cx);
        up(switch.center(), window, cx);
        if settings::flag(cx, SWITCH) != want {
            return "FAIL (a click no longer reaches the switch)".into();
        }
    }
    "PASS (Escape, Enter, click beside, press on a switch, switch still clicks)".into()
}
