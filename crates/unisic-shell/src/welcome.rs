// The first-run tour, after UWelcome.qml: seven steps over the whole window.
// shortcut: a new step fades in without the old one fading out.

use gpui::{AnyElement, AnyView, App, Div, FontWeight, Global, SharedString, div, img, prelude::*, px};
use std::time::Duration;
use unisic_kit::anim::AnimateExt;
use unisic_kit::combo::combo_box;
use unisic_kit::kit::{Variant, button, disabled, shortcut_list, switch};
use unisic_kit::theme::*;

use crate::{Action, Shell, hotkeys};

pub(crate) const STEPS: usize = 7;
/// The step headings, also read out in the dialog's description.
pub(crate) const TITLES: [&str; STEPS] = [
    "Welcome to Unisic",
    "Make it yours",
    "What happens after a capture",
    "How Unisic behaves",
    "The capture card",
    "Your shortcuts",
    "You're all set",
];
const DOT: Duration = Duration::from_millis(140);
const FADE: Duration = Duration::from_millis(160);

/// What the tour edits besides the shell's own options, a copy of the settings (store.rs).
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// The theme's id, one of `Shell::themes` or one that is gone.
    pub theme: String,
    pub language: usize,
    pub system_decoration: bool,
    pub auto_save: bool,
    pub copy_to_clipboard: bool,
    pub open_editor: bool,
    pub ask_where_to_save: bool,
    pub show_capture_popup: bool,
    pub popup_style: usize,
    pub popup_corner: usize,
}

impl Default for Prefs {
    // Settings.h defaults: system language, casual card, bottom right.
    fn default() -> Self {
        Self {
            theme: "system".into(),
            language: 0,
            system_decoration: false,
            auto_save: true,
            copy_to_clipboard: true,
            open_editor: true,
            ask_where_to_save: false,
            show_capture_popup: true,
            popup_style: 0,
            popup_corner: 5,
        }
    }
}

pub const LANGUAGES: &[&str] = &["System", "English", "Polski", "Español", "Italiano", "Français", "Русский", "Deutsch", "简体中文"];
pub const POPUP_STYLES: &[&str] = &["Casual", "Compact", "Small", "Minimal", "Thumbnail"];
pub const POPUP_CORNERS: &[&str] = &["Top left", "Top center", "Top right", "Bottom left", "Bottom center", "Bottom right"];

const KEYS: [(Action, &str); 4] = [
    (Action::CaptureFullscreen, "Capture the full screen"),
    (Action::CaptureRegion, "Capture a region"),
    (Action::CaptureWindow, "Capture a window"),
    (Action::RecordVideo, "Record video (start and stop)"),
];

fn edit(cx: &mut App, f: impl FnOnce(&mut Shell)) {
    let shell = cx.global_mut::<Shell>();
    f(shell);
    crate::save(cx);
    cx.refresh_windows();
}

/// Next on the last step closes, like the "Start using Unisic" button.
pub(crate) fn go(delta: isize, cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    match shell.step.checked_add_signed(delta) {
        Some(step) if step < STEPS => shell.step = step,
        Some(_) => return crate::dialogs::close(cx),
        None => {}
    }
    cx.refresh_windows();
}

fn title(text: &'static str, size: f32) -> Div {
    div().text_size(px(size)).font_weight(FontWeight::BOLD).child(text)
}

fn note(text: impl Into<SharedString>) -> Div {
    div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(text.into())
}

fn sub(text: impl Into<SharedString>) -> Div {
    div().text_color(TEXT_SECONDARY).child(text.into())
}

fn toggle(
    id: &'static str,
    label: &'static str,
    detail: impl Into<SharedString>,
    value: bool,
    set: impl Fn(bool, &mut App) + 'static,
) -> Div {
    div()
        .w_full()
        .p(px(SPACING_M))
        .flex()
        .items_center()
        .gap(px(SPACING_M))
        .rounded(px(RADIUS_M))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .child(div().flex_1().min_w_0().child(label).child(note(detail)))
        .child(switch(id, value).aria_label(label).on_click(move |_, _, cx| set(!value, cx)))
}

fn pref(id: &'static str, label: &'static str, detail: impl Into<SharedString>, value: bool, field: fn(&mut Prefs) -> &mut bool) -> Div {
    toggle(id, label, detail, value, move |v, cx| edit(cx, |s| *field(&mut s.welcome) = v))
}

fn picker(id: &'static str, label: &'static str, options: &'static [&'static str], at: usize, field: fn(&mut Prefs) -> &mut usize) -> Div {
    let combo = combo_box(id, options, at).on_select(move |&ix: &usize, _, cx| edit(cx, |s| *field(&mut s.welcome) = ix));
    div().flex_1().min_w_0().flex().flex_col().gap(px(6.)).child(label).child(combo.w_full())
}

fn step(shell: &Shell, preview: Option<AnyView>) -> Vec<AnyElement> {
    let p = &shell.welcome;
    let o = &shell.options;
    let keys_on = shell.hotkeys.backend != hotkeys::Backend::None;
    let gap = || div().h(px(SPACING_S));
    let mut v: Vec<AnyElement> = Vec::new();
    let mut add = |e: Div| v.push(e.into_any_element());
    match shell.step {
        0 => {
            add(div().flex().justify_center().child(img("unisic.svg").size(px(112.))));
            add(title(TITLES[0], 30.).text_center());
            add(sub("Screenshots and screen recording, built for Wayland.").text_size(px(FONT_L)).text_center());
            add(gap());
            add(div().text_center().text_color(TEXT_TERTIARY).child(
                "Unisic already works with the settings it ships with. The next few steps just let you make it yours - skip them and the defaults stay, or change everything later in Settings.",
            ));
        }
        1 => {
            add(title(TITLES[1], FONT_XL));
            add(sub("Both apply as you pick them, so you can see the result right away."));
            add(gap());
            let (ids, names) = (&shell.themes.1, shell.themes.2);
            // Math.max(0, indexOf): a theme whose file is gone shows as the first entry.
            let at = ids.iter().position(|id| *id == p.theme).unwrap_or(0);
            let ids = ids.clone();
            let combo = combo_box("welcome-theme", names, at)
                .on_select(move |&ix: &usize, _, cx| edit(cx, |s| s.welcome.theme = ids[ix].clone()));
            add(div().flex_1().min_w_0().flex().flex_col().gap(px(6.)).child("Theme").child(combo.w_full())
                .child(note("Write your own as a small .json file - Settings › Appearance opens the folder.")));
            add(picker("welcome-language", "Language", LANGUAGES, p.language, |p| &mut p.language));
            add(pref(
                "welcome-decoration",
                "Use the system window decoration",
                "On: your desktop draws the title bar and buttons. Off: Unisic draws its own, matching the theme.",
                p.system_decoration,
                |p| &mut p.system_decoration,
            ));
        }
        2 => {
            add(title(TITLES[2], FONT_XL));
            add(sub("Each of these runs on its own, so you can have several at once."));
            add(gap());
            let folder = std::env::var("UNISIC_GPUI_PICTURES").ok().or_else(|| Some(dirs::picture_dir()?.join("Unisic").display().to_string()));
            add(pref("welcome-save", "Save it to a file", folder.unwrap_or_default(), p.auto_save, |p| &mut p.auto_save));
            add(pref(
                "welcome-copy",
                "Copy it to the clipboard",
                "Ready to paste straight into a chat or document.",
                p.copy_to_clipboard,
                |p| &mut p.copy_to_clipboard,
            ));
            add(pref(
                "welcome-editor",
                "Open the editor",
                "Annotate with arrows, text, blur and more before you share it.",
                p.open_editor,
                |p| &mut p.open_editor,
            ));
        }
        3 => {
            add(title(TITLES[3], FONT_XL));
            add(sub("The few habits worth deciding on now."));
            add(gap());
            add(pref(
                "welcome-ask",
                "Ask where to save every capture",
                "Off: files go straight to your captures folder with a generated name.",
                p.ask_where_to_save,
                |p| &mut p.ask_where_to_save,
            ));
            let options = o.clone();
            add(toggle(
                "welcome-tray",
                "Closing the window keeps Unisic in the tray",
                "Off: closing the window quits, and the hotkeys stop working.",
                o.close_to_tray,
                move |v, cx| crate::set_options(crate::Options { close_to_tray: v, ..options.clone() }, cx),
            ));
            let options = o.clone();
            let autostart = toggle(
                "welcome-autostart",
                "Start Unisic at login",
                "Starts hidden in the tray, so the capture hotkeys work right after you log in.",
                o.autostart,
                move |v, cx| {
                    if crate::autostart::SUPPORTED {
                        crate::set_options(crate::Options { autostart: v, ..options.clone() }, cx)
                    }
                },
            );
            add(if crate::autostart::SUPPORTED { autostart } else { disabled(autostart, 0.5) });
        }
        4 => {
            add(title(TITLES[4], FONT_XL));
            add(sub("What pops up after each capture. The preview below is empty - nothing is being captured."));
            // App.capCustomNotification: a desktop with neither places the notification itself.
            let own_card = crate::dialogs::capable("layer-shell") || std::env::var_os("DISPLAY").is_some();
            if let Some(preview) = preview {
                let shown = if p.show_capture_popup { 1. } else { 0.35 };
                add(div().child(div().child(preview).ease_to("welcome-preview", shown, Duration::from_millis(140), LINEAR, |d, o| d.opacity(o))));
            }
            add(note(if p.popup_style != 3 {
                "Hover an action to see what it does. Click one to remove it, click the faded one to put it back, or hold and drag to reorder. A button still only shows up when the capture can back it."
            } else {
                "This style is just the filename, so it carries no action buttons."
            }));
            add(pref(
                "welcome-card",
                "Show the card after each capture",
                "Its thumbnail drags straight into another app, and it carries actions like save, upload and edit.",
                p.show_capture_popup,
                |p| &mut p.show_capture_popup,
            ));
            let row = div()
                .flex()
                .gap(px(SPACING_M))
                .child(picker("welcome-style", "Style", POPUP_STYLES, p.popup_style, |p| &mut p.popup_style))
                .child({
                    let corner = picker("welcome-corner", "Corner", POPUP_CORNERS, p.popup_corner, |p| &mut p.popup_corner);
                    if own_card { corner } else { disabled(corner, 0.5) }
                });
            add(if p.show_capture_popup { row } else { disabled(row, 0.45) });
            if !own_card {
                add(note("This desktop places notifications itself, so the corner is up to it."));
            }
        }
        5 => {
            add(title(TITLES[5], FONT_XL));
            add(sub(if keys_on {
                "These work anywhere, without the Unisic window open."
            } else {
                "This desktop does not let Unisic register global shortcuts."
            }));
            add(gap());
            for (action, label) in KEYS.into_iter().filter(|_| keys_on) {
                let recording = shell.hotkeys.recording.as_ref().filter(|r| r.action == action);
                let list = shortcut_list(
                    ("welcome-keys", action as usize),
                    shell.hotkeys.binding(action),
                    label,
                    recording.map(|r| (&r.focus, r.held.as_str())),
                    move |window, cx| hotkeys::record(action, window, cx),
                    move |&i, _, cx| {
                        let keys = &cx.global::<Shell>().hotkeys;
                        keys.set(action, hotkeys::without(keys.binding(action), i));
                    },
                )
                .on_modifiers_changed(|e, window, cx| hotkeys::modifiers_changed(&e.modifiers, window, cx));
                let conflict = shell.hotkeys.conflicts.get(&action).cloned();
                add(div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(label)
                    .child(list)
                    .children(conflict.map(|text| div().text_size(px(FONT_S)).text_color(rgb(DANGER)).child(text))));
            }
            add(note(if keys_on {
                "Add alternatives with “+ Add shortcut”, or remove one with its ×. Everything else lives in Settings › Hotkeys."
            } else {
                "Bind the capture keys in your desktop's own keyboard settings instead. The tray icon and the Capture page work regardless."
            }));
            if !shell.recording_available {
                add(div().p(px(SPACING_M)).rounded(px(RADIUS_M)).bg(rgb(SURFACE)).border_1().border_color(DIVIDER).child(
                    sub("Screen recording is unavailable on this desktop - it needs the ScreenCast portal. Screenshots are unaffected.")
                        .text_size(px(FONT_S)),
                ));
            }
        }
        _ => {
            add(title(TITLES[6], 30.).text_center());
            let region = shell.hotkeys.binding(Action::CaptureRegion);
            add(sub(if keys_on && !region.is_empty() {
                format!("Press {region} to grab your first region - or use the tray icon and the Capture page.")
            } else {
                "Take your first capture from the tray icon or the Capture page.".into()
            })
            .text_center());
            add(gap());
            add(div().text_center().text_color(TEXT_TERTIARY).child("Enjoy Unisic."));
        }
    }
    v
}

/// UNotifPreview for the card step; the settings page draws it, the app hands it over.
pub struct CardPreview(pub AnyView);

impl Global for CardPreview {}

pub(crate) fn body(shell: &Shell, preview: Option<AnyView>) -> Div {
    let at = shell.step;
    let dots = (0..STEPS).map(move |i| {
        div()
            .h(px(8.))
            .rounded(px(4.))
            .bg(if i == at { rgb(ACCENT) } else { DIVIDER.rgba() })
            .ease_to(("welcome-dot", i), f32::from(u8::from(i == at)), DOT, OUT_CUBIC, |d, t| d.w(px(8. + 12. * t)))
    });
    let last = at == STEPS - 1;
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .bg(rgb(BACKGROUND))
        .child(
            div()
                .id("welcome-stage")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pt(px(SPACING_XL))
                .px(px(SPACING_XL))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                // One tween walks from the old step's number to the new one's, so the
                // distance left is the fade: a fresh id would start at its target.
                .child(div().w(px(520.)).max_w_full().flex().flex_col().gap(px(SPACING_M)).children(step(shell, preview)).ease_to(
                    "welcome-step",
                    at as f32,
                    FADE,
                    OUT_CUBIC,
                    move |d, v| d.opacity(1. - (at as f32 - v).abs().min(1.)),
                )),
        )
        .child(
            div()
                .pt(px(SPACING_M))
                .pb(px(SPACING_XL))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(SPACING_M))
                .child(div().flex().items_center().gap(px(8.)).children(dots))
                .child(
                    div()
                        .flex()
                        .gap(px(SPACING_S))
                        .when(at > 0, |d| d.child(button("welcome-back", "Back", "", Variant::Ghost, true).on_click(|_, _, cx| go(-1, cx))))
                        .child(
                            button("welcome-next", if last { "Start using Unisic" } else { "Next" }, "", Variant::Filled, true)
                                .on_click(|_, _, cx| go(1, cx)),
                        ),
                ),
        )
        .when(!last, |d| {
            d.child(
                div()
                    .id("welcome-skip")
                    .absolute()
                    .top(px(SPACING_XL))
                    .right(px(SPACING_XL))
                    .text_size(px(FONT_S))
                    .text_color(TEXT_TERTIARY)
                    .hover_fade(|d| d.text_color(TEXT_SECONDARY))
                    .cursor_pointer()
                    .on_click(|_, _, cx| crate::dialogs::close(cx))
                    .child("Skip setup"),
            )
        })
}
