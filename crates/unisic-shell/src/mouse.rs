// Mouse buttons as shortcuts: the wheel click and the two side buttons, alone or with
// modifiers, run any action a hotkey can. The port's own; the original binds none.
//
// The hotkey recorder takes them from its window. The reader of the game controllers
// (gamepad.rs) fires them, each system in its own way, and only while one is bound: the
// press is watched, never taken, so the app under the pointer gets it too. The left and
// right buttons are not offered, they are how the desktop is used.
//
// They are stored in the row's list of controller buttons ("Home+RB, Ctrl+MouseBack").

use crate::Action;
use gpui::{App, Modifiers, MouseButton, MouseDownEvent, NavigationDirection};
use unisic_i18n::{arg, tr};
use unisic_kit::settings;

pub(crate) const MIDDLE: &str = "MouseMiddle";
pub(crate) const BACK: &str = "MouseBack";
pub(crate) const FORWARD: &str = "MouseForward";

fn name(button: MouseButton) -> Option<&'static str> {
    match button {
        MouseButton::Middle => Some(MIDDLE),
        MouseButton::Navigate(NavigationDirection::Back) => Some(BACK),
        MouseButton::Navigate(NavigationDirection::Forward) => Some(FORWARD),
        MouseButton::Left | MouseButton::Right => None,
    }
}

/// "Ctrl+MouseBack": the modifiers in the order the key chords are written in.
pub(crate) fn chord(modifiers: &Modifiers, button: &str) -> String {
    let held = crate::keys::held(modifiers);
    if held.is_empty() { button.to_owned() } else { format!("{held}+{button}") }
}

pub(crate) fn is_chord(text: &str) -> bool {
    matches!(text.rsplit('+').next(), Some(MIDDLE | BACK | FORWARD))
}

/// The chord as its chip shows it, "Ctrl+Mouse Back".
pub(crate) fn label(chord: &str) -> String {
    let (held, button) = chord.rsplit_once('+').map_or(("", chord), |(held, button)| (held, button));
    let button = match button {
        MIDDLE => tr("Wheel click"),
        BACK => tr("Mouse Back"),
        FORWARD => tr("Mouse Forward"),
        other => other,
    };
    if held.is_empty() { button.to_owned() } else { format!("{held}+{button}") }
}

/// Every action's mouse chords in the settings.
pub(crate) fn chords(cx: &App) -> Vec<(Action, String)> {
    let of = |action| crate::gamepad::setting(action).map(|name| settings::text(cx, name)).unwrap_or_default();
    Action::HOTKEYS.iter().flat_map(|&action| of(action).split(", ").filter(|c| is_chord(c)).map(move |c| (action, c.to_owned())).collect::<Vec<_>>()).collect()
}

/// A button pressed while a recorder listens is its chord, and nothing else in the
/// window sees the press.
pub(crate) fn record(event: &MouseDownEvent, window: &mut gpui::Window, cx: &mut App) {
    let Some(button) = name(event.button) else { return };
    let Some(action) = crate::hotkeys::recorded_elsewhere(cx) else { return };
    cx.stop_propagation();
    window.refresh();
    let chord = chord(&event.modifiers, button);
    if let Some((other, _)) = chords(cx).into_iter().find(|(a, c)| *a != action && *c == chord) {
        return crate::toast(arg(tr("%1 already runs “%2”. Pick another one."), &[&label(&chord), &other.label()]), cx);
    }
    crate::gamepad::add(action, &chord, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mouse_chord_is_a_button_with_its_modifiers() {
        let ctrl_shift = Modifiers { control: true, shift: true, ..Default::default() };
        assert_eq!(chord(&ctrl_shift, BACK), "Ctrl+Shift+MouseBack");
        assert_eq!(chord(&Modifiers::default(), MIDDLE), "MouseMiddle");
        assert_eq!((name(MouseButton::Left), name(MouseButton::Right)), (None, None));
        assert!(is_chord("Ctrl+MouseBack") && is_chord("MouseMiddle"));
        assert!(!is_chord("Home+RB") && !is_chord("") && !is_chord("MouseBack+A"));
        assert_eq!(label("Ctrl+MouseBack"), "Ctrl+Mouse Back");
    }

    #[gpui::test]
    fn the_one_recorder_takes_mouse_buttons_too(cx: &mut gpui::TestAppContext) {
        struct Row;
        impl gpui::Render for Row {
            fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
                crate::hotkeys::shortcuts("row", Action::CaptureRegion, "Region".into(), cx)
            }
        }
        let dir = std::env::temp_dir().join(format!("unisic-mouse-recorder-{}", std::process::id()));
        cx.update(|cx| crate::Shell::install_for_test(&dir.join("unisic.conf"), cx));
        let (_, ref mut cx) = cx.add_window_view(|_, _| Row);
        let (region, window) = (Action::CaptureRegion, Action::CaptureWindow);
        let back = MouseButton::Navigate(NavigationDirection::Back);
        let bound = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| crate::gamepad::binding(region, cx));
        // Far from the row: the press counts wherever the pointer is.
        let at = gpui::point(gpui::px(500.), gpui::px(400.));
        let press = |button, modifiers, listen: bool, cx: &mut gpui::VisualTestContext| {
            if listen {
                cx.update(|window, cx| crate::hotkeys::record(region, window, cx));
                cx.run_until_parked_with_frame();
            }
            cx.simulate_mouse_down(at, button, modifiers);
            cx.simulate_mouse_up(at, button, modifiers);
            cx.run_until_parked_with_frame();
        };
        press(back, Modifiers::default(), false, cx);
        assert_eq!(bound(cx), "", "nobody listens");
        press(back, Modifiers::default(), true, cx);
        assert_eq!(bound(cx), "MouseBack");
        press(MouseButton::Middle, Modifiers { control: true, ..Default::default() }, true, cx);
        assert_eq!(bound(cx), "MouseBack, Ctrl+MouseMiddle");
        // Another action's own button is not taken from it; with a modifier it is another one.
        cx.update(|_, cx| crate::gamepad::add(window, "MouseForward", cx));
        let forward = MouseButton::Navigate(NavigationDirection::Forward);
        press(forward, Modifiers::default(), true, cx);
        assert_eq!(bound(cx), "MouseBack, Ctrl+MouseMiddle");
        press(forward, Modifiers { shift: true, ..Default::default() }, true, cx);
        assert_eq!(bound(cx), "MouseBack, Ctrl+MouseMiddle, Shift+MouseForward");
        cx.update(|_, cx| {
            assert_eq!(chords(cx).len(), 4);
            crate::gamepad::remove(region, "Ctrl+MouseMiddle", cx);
        });
        assert_eq!(bound(cx), "MouseBack, Shift+MouseForward");
        let _ = std::fs::remove_dir_all(dir);
    }
}
