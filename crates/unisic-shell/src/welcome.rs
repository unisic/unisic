// The first-run tour, after UWelcome.qml: eight steps over the whole window, the clips one
// the port's own.
// shortcut: a new step fades in without the old one fading out.

use unisic_i18n::{arg, tr, trc};
use gpui::{AnyElement, AnyView, App, Div, FontWeight, Global, SharedString, div, img, prelude::*, px};
use std::time::Duration;
use unisic_kit::anim::AnimateExt;
use unisic_kit::combo::combo_box;
use unisic_kit::kit::{Variant, button, disabled, field_label, icon, shortcut_list, switch};
use unisic_kit::{low_spec, settings};
use unisic_kit::theme::*;

use crate::{Action, Shell, hotkeys};

pub(crate) const STEPS: usize = 8;
/// The step headings, also read out in the dialog's description.
pub(crate) const TITLES: [&str; STEPS] = [
    "Welcome to Unisic",
    "Make it yours",
    "What happens after a capture",
    "How Unisic behaves",
    "The capture card",
    "Your shortcuts",
    "Save what just happened",
    "You're all set",
];
/// The middle steps' heading tiles.
const ICONS: [&str; STEPS] = ["", "line-palette", "line-camera", "line-sliders", "line-card", "line-keyboard", "line-film", ""];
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
    /// Settings::instantReplayAuto, an index in `REPLAY_AUTO`.
    pub replay_auto: usize,
    pub clip_microphone: bool,
    pub gamepad: bool,
    pub discord_presence: bool,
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
            replay_auto: 0,
            clip_microphone: false,
            gamepad: true,
            discord_presence: true,
        }
    }
}

pub const LANGUAGES: &[&str] = &["System", "English", "Polski", "Español", "Italiano", "Français", "Русский", "Deutsch", "简体中文"];
pub const POPUP_STYLES: &[&str] = &["Casual", "Compact", "Small", "Minimal", "Thumbnail"];
pub const REPLAY_AUTO: &[&str] = &["Off", "When Unisic starts", "While a game is running"];
pub const POPUP_CORNERS: &[&str] = &["Top left", "Top center", "Top right", "Bottom left", "Bottom center", "Bottom right"];

const KEYS: [(Action, &str, &str); 4] = [
    (Action::CaptureFullscreen, "line-monitor", "Capture the full screen"),
    (Action::CaptureRegion, "line-crop", "Capture a region"),
    (Action::CaptureWindow, "line-window", "Capture a window"),
    (Action::RecordVideo, "line-record", "Record video (start and stop)"),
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

/// SettingRow's icon tile, 32 px, or larger for a step's heading.
fn tile(name: &'static str, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if size > 32. { RADIUS_M } else { RADIUS_S }))
        .bg(ACCENT_14)
        .child(icon(name, size * 0.56).text_color(rgb(ACCENT)))
}

/// A middle step's heading, its icon tile beside the title, and the line under it.
fn heading(text: &'static str, sub: impl Into<SharedString>) -> Div {
    let icon = ICONS[TITLES.iter().position(|t| *t == text).unwrap_or(0)];
    div()
        .pb(px(SPACING_S))
        .flex()
        .flex_col()
        .gap(px(SPACING_M))
        .child(div().flex().items_center().gap(px(SPACING_M)).child(tile(icon, 40.)).child(title(trc("UWelcome", text), FONT_XL)))
        .child(div().text_color(TEXT_SECONDARY).child(sub.into()))
}

/// Settings rows sharing one card, a hairline between them: a column of separate cards
/// would not fit the window.
fn group(rows: Vec<Div>) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(RADIUS_M))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .children(rows.into_iter().enumerate().map(|(i, row)| row.when(i > 0, |d| d.border_t_1().border_color(DIVIDER))))
}

fn note(text: impl Into<SharedString>) -> Div {
    div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(text.into())
}

/// A card that only tells something: what this desktop cannot do.
fn info(icon: &'static str, text: impl Into<SharedString>) -> Div {
    div()
        .p(px(SPACING_M))
        .flex()
        .items_center()
        .gap(px(SPACING_M))
        .rounded(px(RADIUS_M))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .child(tile(icon, 32.))
        .child(div().flex_1().min_w_0().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(text.into()))
}

fn sub(text: impl Into<SharedString>) -> Div {
    div().text_color(TEXT_SECONDARY).child(text.into())
}

/// A row of a `group`, up to its control.
fn row(icon: &'static str, label: &'static str, detail: impl Into<SharedString>) -> Div {
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(label))
        .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(detail.into()));
    div()
        .w_full()
        .min_h(px(56.))
        .px(px(SPACING_M))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(SPACING_M))
        .child(tile(icon, 32.))
        .child(text)
}

fn toggle(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    detail: impl Into<SharedString>,
    value: bool,
    set: impl Fn(bool, &mut App) + 'static,
) -> Div {
    row(icon, label, detail).child(switch(id, value).aria_label(label).on_click(move |_, _, cx| set(!value, cx)))
}

fn pref(id: &'static str, icon: &'static str, label: &'static str, detail: impl Into<SharedString>, value: bool, field: fn(&mut Prefs) -> &mut bool) -> Div {
    toggle(id, icon, label, detail, value, move |v, cx| edit(cx, |s| *field(&mut s.welcome) = v))
}

fn picker(id: &'static str, label: &'static str, options: &'static [&'static str], at: usize, field: fn(&mut Prefs) -> &mut usize) -> Div {
    // The languages name themselves; only "System" is the interface's.
    let ours = move |ix: usize| ix == 0 || !std::ptr::eq(options, LANGUAGES);
    let combo = combo_box(id, options, at).label(move |ix, option| if ours(ix) { trc("UWelcome", option) } else { option }).on_select(move |&ix: &usize, _, cx| edit(cx, |s| *field(&mut s.welcome) = ix));
    div().flex_1().min_w_0().flex().flex_col().gap(px(8.)).child(field_label(label)).child(combo.w_full())
}

/// A global shortcut as a row of a `group`, like Settings › Hotkeys: the icon and label,
/// the recorder under the label and, when another app holds the key, the conflict.
fn keys(shell: &Shell, action: Action, icon: &'static str, label: &'static str) -> Div {
    let recording = shell.hotkeys.recording.as_ref().filter(|r| r.action == action);
    let conflict = shell.hotkeys.conflicts.get(&action).cloned();
    // The chips and the recorder carry the conflict line as their description.
    let name = conflict.as_ref().map_or(label.into(), |text| format!("{label}. {text}"));
    let list = shortcut_list(
        format!("welcome-keys-{}", action.id()),
        shell.hotkeys.binding(action),
        name,
        recording.map(|r| (&r.focus, r.held.as_str())),
        move |window, cx| hotkeys::record(action, window, cx),
        move |&i, _, cx| {
            let keys = &cx.global::<Shell>().hotkeys;
            keys.set(action, hotkeys::without(keys.binding(action), i));
        },
    )
    .on_modifiers_changed(|e, window, cx| hotkeys::modifiers_changed(&e.modifiers, window, cx));
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(label))
        .child(list)
        .children(conflict.map(|text| div().text_size(px(FONT_S)).text_color(rgb(DANGER)).child(text)));
    div().w_full().px(px(SPACING_M)).py(px(10.)).flex().items_start().gap(px(SPACING_M)).child(tile(icon, 32.)).child(text)
}

/// The button that asks where the captures of `setting` go; `start` is where they go now.
fn change(id: &'static str, label: &'static str, setting: &'static str, start: String) -> impl IntoElement {
    button(id, tr("Change…"), "", Variant::Tonal, true).aria_label(format!("{label}: {}", tr("Change…"))).debug_selector(|| id.into()).on_click(move |_, _, cx| {
        let asked = cx.prompt_for_paths(unisic_kit::dialog::open_folder(label, &start));
        cx.spawn(async move |cx| {
            let Ok(Ok(Some(paths))) = asked.await else { return };
            let Some(path) = paths.first() else { return };
            cx.update(|cx| {
                settings::set(cx, setting, path.to_string_lossy().into_owned());
                cx.refresh_windows();
            });
        })
        .detach();
    })
}

fn step(shell: &Shell, preview: Option<AnyView>, cx: &App) -> Vec<AnyElement> {
    let p = &shell.welcome;
    let o = &shell.options;
    let keys_on = shell.hotkeys.backend != hotkeys::Backend::None;
    let mut v: Vec<AnyElement> = Vec::new();
    let mut add = |e: Div| v.push(e.into_any_element());
    match shell.step {
        0 => {
            add(div().flex().justify_center().child(img("unisic.svg").size(px(96.)).grayscale(cfg!(debug_assertions))));
            add(title(trc("UWelcome", TITLES[0]), 30.).text_center());
            add(div().text_size(px(FONT_L)).text_color(TEXT_SECONDARY).text_center().child(tr("Screenshots, screen recording and clips.")));
            add(div().pt(px(SPACING_S)).text_center().text_color(TEXT_TERTIARY).child(
                tr("Unisic already works with the settings it ships with. The next few steps just let you make it yours - skip them and the defaults stay, or change everything later in Settings."),
            ));
        }
        1 => {
            add(heading(TITLES[1], tr("Both apply as you pick them, so you can see the result right away.")));
            let (ids, names) = (&shell.themes.1, shell.themes.2);
            // Math.max(0, indexOf): a theme whose file is gone shows as the first entry.
            let at = ids.iter().position(|id| *id == p.theme).unwrap_or(0);
            let ids = ids.clone();
            let combo = combo_box("welcome-theme", names, at)
                .label(|ix, name| if ix < 4 { trc("UWelcome", name) } else { name })
                .on_select(move |&ix: &usize, _, cx| edit(cx, |s| s.welcome.theme = ids[ix].clone()));
            add(div()
                .flex()
                .gap(px(SPACING_M))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(8.)).child(field_label(tr("Theme"))).child(combo.w_full()))
                .child(picker("welcome-language", tr("Language"), LANGUAGES, p.language, |p| &mut p.language)));
            add(note(tr("Write your own as a small .json file - Settings › Appearance opens the folder.")));
            // Only a Linux compositor draws a title bar on request (Settings' "?decorations").
            if cfg!(target_os = "linux") {
                add(group(vec![pref(
                    "welcome-decoration",
                    "line-window",
                    tr("Use the system window decoration"),
                    tr("On: your desktop draws the title bar and buttons. Off: Unisic draws its own, matching the theme."),
                    p.system_decoration,
                    |p| &mut p.system_decoration,
                )]));
            }
        }
        2 => {
            add(heading(TITLES[2], tr("Each of these runs on its own, so you can have several at once.")));
            let (save, shots) = (p.auto_save, settings::text(cx, "saveDirectory"));
            add(group(vec![
                row("line-save", tr("Save it to a file"), shots.clone())
                    .child(change("welcome-shots", tr("Screenshots folder"), "saveDirectory", shots))
                    .child(switch("welcome-save", save).aria_label(tr("Save it to a file")).on_click(move |_, _, cx| edit(cx, |s| s.welcome.auto_save = !save))),
                pref(
                    "welcome-copy",
                    "line-clipboard",
                    tr("Copy it to the clipboard"),
                    tr("Ready to paste straight into a chat or document."),
                    p.copy_to_clipboard,
                    |p| &mut p.copy_to_clipboard,
                ),
                pref(
                    "welcome-editor",
                    "line-edit",
                    trc("UWelcome", "Open the editor"),
                    tr("Annotate with arrows, text, blur and more before you share it."),
                    p.open_editor,
                    |p| &mut p.open_editor,
                ),
            ]));
            if shell.recording_available {
                let videos = settings::text(cx, "videoSaveDirectory");
                let clips = settings::text(cx, "clipSaveDirectory");
                let (clips, shown) = if clips.trim().is_empty() { (videos.clone(), arg(tr("Same as recordings: %1"), &[&videos])) } else { (clips.clone(), clips) };
                add(group(vec![
                    row("line-record", tr("Recordings folder"), videos.clone()).child(change("welcome-videos", tr("Recordings folder"), "videoSaveDirectory", videos)),
                    row("line-film", tr("Clips folder"), shown).child(change("welcome-clips", tr("Clips folder"), "clipSaveDirectory", clips)),
                ]));
            }
        }
        3 => {
            add(heading(TITLES[3], tr("The few habits worth deciding on now.")));
            let options = o.clone();
            let tray = toggle(
                "welcome-tray",
                "line-tray",
                tr("Closing the window keeps Unisic in the tray"),
                tr("Off: closing the window quits, and the hotkeys stop working."),
                o.close_to_tray,
                move |v, cx| crate::set_options(crate::Options { close_to_tray: v, ..options.clone() }, cx),
            );
            let options = o.clone();
            let autostart = toggle(
                "welcome-autostart",
                "line-power",
                tr("Start Unisic at login"),
                tr("Starts hidden in the tray, so the capture hotkeys work right after you log in."),
                o.autostart,
                move |v, cx| {
                    if crate::autostart::SUPPORTED {
                        crate::set_options(crate::Options { autostart: v, ..options.clone() }, cx)
                    }
                },
            );
            add(group(vec![
                pref(
                    "welcome-ask",
                    "line-folder",
                    tr("Ask where to save every capture"),
                    tr("Off: files go straight to your captures folder with a generated name."),
                    p.ask_where_to_save,
                    |p| &mut p.ask_where_to_save,
                ),
                tray,
                if crate::autostart::SUPPORTED { autostart } else { disabled(autostart, 0.5) },
                toggle(
                    "welcome-low-spec",
                    "line-cpu",
                    tr(low_spec::LABEL),
                    format!("{} {}", tr(low_spec::HELP), low_spec::verdict()),
                    settings::flag(cx, "lowSpecMode"),
                    |v, cx| settings::set(cx, "lowSpecMode", v),
                ),
            ]));
        }
        4 => {
            add(heading(TITLES[4], tr("What pops up after each capture. The preview below is empty - nothing is being captured.")));
            // App.capCustomNotification: a desktop without it places the notification itself.
            let own_card = crate::dialogs::capable("custom-card");
            if let Some(preview) = preview {
                let shown = if p.show_capture_popup { 1. } else { 0.35 };
                add(div().child(div().child(preview).ease_to("welcome-preview", shown, Duration::from_millis(140), LINEAR, |d, o| d.opacity(o))));
            }
            add(note(if p.popup_style != 3 {
                tr("Hover an action to see what it does. Click one to remove it, click the faded one to put it back, or hold and drag to reorder. A button still only shows up when the capture can back it.")
            } else {
                tr("This style is just the filename, so it carries no action buttons.")
            }));
            add(group(vec![pref(
                "welcome-card",
                "line-card",
                tr("Show the card after each capture"),
                tr("Its thumbnail drags straight into another app, and it carries actions like save, upload and edit."),
                p.show_capture_popup,
                |p| &mut p.show_capture_popup,
            )]));
            let row = div()
                .flex()
                .gap(px(SPACING_M))
                .child(picker("welcome-style", tr("Style"), POPUP_STYLES, p.popup_style, |p| &mut p.popup_style))
                .child({
                    let corner = picker("welcome-corner", tr("Corner"), POPUP_CORNERS, p.popup_corner, |p| &mut p.popup_corner);
                    if own_card { corner } else { disabled(corner, 0.5) }
                });
            add(if p.show_capture_popup { row } else { disabled(row, 0.45) });
            if !own_card {
                add(note(tr("This desktop places notifications itself, so the corner is up to it.")));
            }
        }
        5 => {
            add(heading(
                TITLES[5],
                if keys_on { tr("These work anywhere, without the Unisic window open.") } else { tr("This desktop does not let Unisic register global shortcuts.") },
            ));
            if keys_on {
                add(group(KEYS.iter().map(|&(action, icon, label)| keys(shell, action, icon, trc("UWelcome", label))).collect()));
                add(note(tr("Add alternatives with “+ Add alternative”, or remove one with its ×. Everything else lives in Settings › Hotkeys.")));
            } else {
                add(info("line-info", tr("Bind the capture keys in your desktop's own keyboard settings instead. The tray icon and the Capture page work regardless.")));
            }
            if !shell.recording_available {
                add(info("line-record", tr("Screen recording is unavailable on this desktop - it needs the ScreenCast portal. Screenshots are unaffected.")));
            }
        }
        6 => {
            add(heading(TITLES[6], tr("Instant replay keeps the last moments of the screen in the background, so you can save a clip after something happened.")));
            if !shell.recording_available {
                add(info("line-info", trc("ClipsPage", "Instant replay is unavailable: this desktop has no ScreenCast portal backend, so nothing can hand Unisic the screen.")));
            }
            let combo = combo_box("welcome-replay", REPLAY_AUTO, p.replay_auto)
                .label(|_, option| trc("ClipsPage", option))
                .on_select(|&ix: &usize, _, cx| edit(cx, |s| s.welcome.replay_auto = ix));
            let start = div().flex_1().min_w_0().flex().flex_col().gap(px(8.)).child(field_label(tr("Start automatically"))).child(combo.w_full());
            let mut rows = Vec::new();
            if keys_on {
                rows.push(keys(shell, Action::InstantReplay, "line-film", tr("Save clip (instant replay)")));
            }
            rows.push(pref("welcome-clip-mic", "line-mic", tr("Record microphone"), tr("Your voice."), p.clip_microphone, |p| &mut p.clip_microphone));
            if cfg!(any(target_os = "linux", windows)) {
                rows.push(pref(
                    "welcome-pad",
                    "line-gamepad",
                    tr("Use a game controller"),
                    tr("Save a clip from the controller, even in a game: hold Home (the Xbox or PS button) and press a shoulder button."),
                    p.gamepad,
                    |p| &mut p.gamepad,
                ));
            }
            // Settings shows it only where the build carries a Discord app id.
            if crate::discord::available() {
                rows.push(pref(
                    "welcome-discord",
                    "line-globe",
                    tr("Show recording and clipping in Discord"),
                    tr("While you record the screen or instant replay runs, your Discord profile shows it, with the game you are clipping and for how long. Anyone who can see your profile sees this. Needs the Discord app on this computer."),
                    p.discord_presence,
                    |p| &mut p.discord_presence,
                ));
            }
            let all = div().flex().flex_col().gap(px(SPACING_M)).child(start).child(group(rows));
            if shell.recording_available {
                add(all);
                add(note(tr("Replay length, what to record and more live on the Clips page.")));
            } else {
                add(disabled(all, 0.45));
            }
        }
        _ => {
            add(div().flex().justify_center().child(
                div().size(px(88.)).rounded_full().bg(ACCENT_14).flex().items_center().justify_center().child(icon("line-check-circle", 44.).text_color(rgb(ACCENT))),
            ));
            add(title(trc("UWelcome", TITLES[7]), 30.).text_center());
            let region = shell.hotkeys.binding(Action::CaptureRegion);
            add(sub(if keys_on && !region.is_empty() {
                arg(tr("Press %1 to grab your first region - or use the tray icon and the Capture page."), &[&region])
            } else {
                tr("Take your first capture from the tray icon or the Capture page.").into()
            })
            .text_center());
            add(div().pt(px(SPACING_S)).text_center().text_color(TEXT_TERTIARY).child(tr("Enjoy Unisic.")));
        }
    }
    v
}

/// UNotifPreview for the card step; the settings page draws it, the app hands it over.
pub struct CardPreview(pub AnyView);

impl Global for CardPreview {}

pub(crate) fn body(shell: &Shell, preview: Option<AnyView>, cx: &App) -> Div {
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
                .pt(px(CHROME_TOP))
                .pb(px(SPACING_M))
                .px(px(SPACING_XL))
                .flex()
                .flex_col()
                .items_center()
                // The greeting and the send-off sit in the middle; the steps between
                // start at one height, so their headings do not jump from step to step.
                .when(at == 0 || last, |d| d.justify_center())
                // One tween walks from the old step's number to the new one's, so the
                // distance left is the fade: a fresh id would start at its target.
                .child(div().w(px(520.)).max_w_full().flex().flex_col().gap(px(SPACING_M)).children(step(shell, preview, cx)).ease_to(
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
                        .when(at > 0, |d| d.child(button("welcome-back", tr("Back"), "", Variant::Ghost, true).on_click(|_, _, cx| go(-1, cx))))
                        .child(
                            button("welcome-next", if last { tr("Start using Unisic") } else { tr("Next") }, "", Variant::Filled, true)
                                .on_click(|_, _, cx| go(1, cx)),
                        ),
                ),
        )
        .when(!last, |d| {
            d.child(
                div()
                    .id("welcome-skip")
                    .absolute()
                    .top(px(CHROME_TOP + 4.))
                    .right(px(SPACING_XL))
                    .text_size(px(FONT_S))
                    .text_color(TEXT_TERTIARY)
                    .hover_fade(|d| d.text_color(TEXT_SECONDARY))
                    .cursor_pointer()
                    .on_click(|_, _, cx| crate::dialogs::close(cx))
                    .child(tr("Skip setup")),
            )
        })
}

#[cfg(test)]
mod tests {
    use unisic_i18n::{known, needs_context};

    #[test]
    fn the_clips_step_is_translated() {
        let plain = [
            "Screenshots, screen recording and clips.",
            "Instant replay keeps the last moments of the screen in the background, so you can save a clip after something happened.",
            "Start automatically",
            "Save clip (instant replay)",
            "Record microphone",
            "Your voice.",
            "Use a game controller",
            "Save a clip from the controller, even in a game: hold Home (the Xbox or PS button) and press a shoulder button.",
            "Show recording and clipping in Discord",
            "While you record the screen or instant replay runs, your Discord profile shows it, with the game you are clipping and for how long. Anyone who can see your profile sees this. Needs the Discord app on this computer.",
            "Replay length, what to record and more live on the Clips page.",
            // The row of the step before it.
            unisic_kit::low_spec::LABEL,
            unisic_kit::low_spec::HELP,
            "Recommended for this computer (processor threads: %1, memory: %2 GB).",
            "Not needed on this computer (processor threads: %1, memory: %2 GB).",
        ];
        for text in plain {
            assert!(known("", "", text) && !needs_context(text), "{text}");
        }
        for text in super::REPLAY_AUTO.iter().chain(&["Instant replay is unavailable: this desktop has no ScreenCast portal backend, so nothing can hand Unisic the screen."]) {
            assert!(known("ClipsPage", "", text), "{text}");
        }
        assert!(super::TITLES.iter().all(|t| known("UWelcome", "", t)));
    }
}
