// The first-run tour, after UWelcome.qml: nine steps over the whole window, named in a rail
// on the left that also jumps between them.
// shortcut: a new step fades in without the old one fading out.

use unisic_i18n::{arg, tr, trc};
use gpui::{AnyElement, AnyView, App, Div, FontWeight, Global, Role, SharedString, div, img, prelude::*, px};
use std::time::Duration;
use unisic_kit::anim::{AnimateExt, state_bg};
use unisic_kit::combo::combo_box;
use unisic_kit::kit::{Variant, button, disabled, field_label, icon, shortcut_list, switch};
use unisic_kit::{low_spec, settings};
use unisic_kit::theme::*;

use crate::{Action, Shell, hotkeys};

pub(crate) const STEPS: usize = 9;
/// The step headings, also the rail's names and read out in the dialog's description.
pub(crate) const TITLES: [&str; STEPS] = [
    "Welcome to Unisic",
    "After a screenshot",
    "The capture card",
    "Screenshot shortcuts",
    "Recording the screen",
    "Clips of what just happened",
    "Sharing with a link",
    "How Unisic behaves",
    "You're all set",
];
const ICONS: [&str; STEPS] =
    ["line-sparkle", "line-camera", "line-card", "line-keyboard", "line-record", "line-film", "line-link", "line-sliders", "line-check-circle"];
const RAIL: f32 = 232.;
/// Under this window width the dots stand in for the rail, so a step keeps its 520 px.
pub(crate) const RAIL_FROM: f32 = 820.;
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
/// Presets of the pickers the tour shares with Settings.
pub const REPLAY_LENGTHS: &[&str] = &["10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s", "1800 s", "3600 s"];
pub const COUNTDOWNS: &[&str] = &["Off", "1 s", "2 s", "3 s", "5 s", "10 s"];
pub const FRAME_RATES: &[&str] = &["15 FPS", "30 FPS", "45 FPS", "60 FPS"];
pub const POPUP_CORNERS: &[&str] = &["Top left", "Top center", "Top right", "Bottom left", "Bottom center", "Bottom right"];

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
fn heading(step: usize, sub: impl Into<SharedString>) -> Div {
    div()
        .pb(px(SPACING_S))
        .flex()
        .flex_col()
        .gap(px(SPACING_M))
        .child(div().flex().items_center().gap(px(SPACING_M)).child(tile(ICONS[step], 40.)).child(title(trc("UWelcome", TITLES[step]), FONT_XL)))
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

/// A switch over a setting `Prefs` has no copy of.
fn setting(id: &'static str, icon: &'static str, label: &'static str, detail: impl Into<SharedString>, name: &'static str, cx: &App) -> Div {
    toggle(id, icon, label, detail, settings::flag(cx, name), move |v, cx| {
        settings::set(cx, name, v);
        cx.refresh_windows();
    })
}

/// A picker under its name, sharing a line with its neighbors.
fn field(label: &'static str, control: impl IntoElement) -> Div {
    div().flex_1().min_w_0().flex().flex_col().gap(px(8.)).child(field_label(label)).child(control)
}

fn picker(id: &'static str, label: &'static str, options: &'static [&'static str], at: usize, set: fn(&mut Prefs) -> &mut usize) -> Div {
    // The languages name themselves; only "System" is the interface's.
    let ours = move |ix: usize| ix == 0 || !std::ptr::eq(options, LANGUAGES);
    let combo = combo_box(id, options, at).label(move |ix, option| if ours(ix) { trc("UWelcome", option) } else { option }).on_select(move |&ix: &usize, _, cx| edit(cx, |s| *set(&mut s.welcome) = ix));
    field(label, combo.w_full())
}

/// A global shortcut as a row of a `group`, like Settings › Hotkeys: the icon and label,
/// what it does, the recorder under them and, when another app holds the key, the conflict.
fn keys(shell: &Shell, action: Action, icon: &'static str, detail: &'static str) -> Div {
    let label = action.label();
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
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(label))
                .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(detail)),
        )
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
    let recording = shell.recording_available;
    let mut v: Vec<AnyElement> = Vec::new();
    let mut add = |e: Div| v.push(e.into_any_element());
    match shell.step {
        0 => {
            add(div().flex().justify_center().child(img("unisic.svg").size(px(96.)).grayscale(cfg!(debug_assertions))));
            add(title(trc("UWelcome", TITLES[0]), 30.).text_center());
            add(div().text_size(px(FONT_L)).text_color(TEXT_SECONDARY).text_center().child(tr("Screenshots, screen recording and clips.")));
            add(div().py(px(SPACING_S)).text_center().text_color(TEXT_TERTIARY).child(
                tr("Unisic already works with the settings it ships with. The next few steps just let you make it yours - skip them and the defaults stay, or change everything later in Settings."),
            ));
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
                .child(picker("welcome-language", tr("Language"), LANGUAGES, p.language, |p| &mut p.language))
                .child(field(tr("Theme"), combo.w_full())));
        }
        1 => {
            add(heading(1, tr("Each of these runs on its own, so you can have several at once.")));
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
                pref(
                    "welcome-ask",
                    "line-folder",
                    tr("Ask where to save every capture"),
                    tr("Off: files go straight to your captures folder with a generated name."),
                    p.ask_where_to_save,
                    |p| &mut p.ask_where_to_save,
                ),
            ]));
        }
        2 => {
            add(heading(2, tr("A small card shows up after every screenshot, with buttons for what to do next. This is an example.")));
            // App.capCustomNotification: a desktop without it places the notification itself.
            let own_card = crate::dialogs::capable("custom-card");
            if let Some(preview) = preview {
                let shown = if p.show_capture_popup { 1. } else { 0.35 };
                add(div().child(div().child(preview).ease_to("welcome-preview", shown, Duration::from_millis(140), LINEAR, |d, o| d.opacity(o))));
            }
            add(note(if p.popup_style != 3 {
                tr("Click a button to remove it, click a faded one to put it back, or hold and drag to change the order.")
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
        3 => {
            add(heading(
                3,
                if keys_on { tr("These work anywhere, without the Unisic window open.") } else { tr("This desktop does not let Unisic register global shortcuts.") },
            ));
            if keys_on {
                let all = settings::text(cx, "fullscreenScope") != "screen";
                add(group(vec![
                    keys(shell, Action::CaptureRegion, "line-crop", tr("Draw a rectangle, and only that part becomes the picture.")),
                    keys(shell, Action::CaptureFullscreen, "line-monitor", if all { tr("All monitors in one picture.") } else { tr("Only the monitor with the mouse, as chosen in Settings.") }),
                    keys(shell, Action::CaptureWindow, "line-window", tr("Only the window you are using, without the rest of the desktop.")),
                    keys(shell, Action::OcrRegion, "line-text-scan", tr("Select an area, and the text in it is copied, ready to paste.")),
                ]));
                add(note(tr("Add alternatives with “+ Add alternative”, or remove one with its ×. Everything else lives in Settings › Hotkeys.")));
            } else {
                add(info("line-info", tr("Bind the capture keys in your desktop's own keyboard settings instead. The tray icon and the Capture page work regardless.")));
            }
        }
        4 => {
            add(heading(4, tr("Make a video of an area, a window or a whole monitor.")));
            if !recording {
                add(info("line-record", tr("Screen recording is unavailable on this desktop - it needs the ScreenCast portal. Screenshots are unaffected.")));
            }
            let videos = settings::text(cx, "videoSaveDirectory");
            let mut rows = Vec::new();
            if keys_on {
                rows.push(keys(shell, Action::RecordVideo, "line-record", tr("Select an area and it is recorded. Press the same keys again to stop.")));
            }
            rows.extend([
                row("line-folder", tr("Recordings folder"), videos.clone()).child(change("welcome-videos", tr("Recordings folder"), "videoSaveDirectory", videos)),
                setting(
                    "welcome-video-sound",
                    "line-volume",
                    trc("SettingsPage", "Record system audio"),
                    trc("SettingsPage", "Records the sound the computer plays, such as games, music and calls."),
                    "recordSystemAudio",
                    cx,
                ),
                setting("welcome-video-mic", "line-mic", trc("SettingsPage", "Record microphone"), tr("Adds your voice to recordings."), "recordMicrophone", cx),
            ]);
            let fps = combo_box("welcome-fps", FRAME_RATES, settings::nearest(FRAME_RATES, settings::int(cx, "videoFps")))
                .on_select(|&ix: &usize, _, cx| settings::set(cx, "videoFps", settings::number(FRAME_RATES[ix])));
            let all = div().flex().flex_col().gap(px(SPACING_M)).child(group(rows)).child(
                div()
                    .flex()
                    .gap(px(SPACING_M))
                    .child(field(trc("SettingsPage", "Video frame rate"), fps.w_full()))
                    .child(field(trc("SettingsPage", "Countdown before recording"), settings::value_combo("welcome-countdown", cx, "recordCountdownSec", COUNTDOWNS).w_full())),
            );
            add(if recording { all } else { disabled(all, 0.45) });
        }
        5 => {
            add(heading(5, tr("Instant replay keeps the last moments of the screen in the background, so you can save a clip after something happened.")));
            if !recording {
                add(info("line-info", trc("ClipsPage", "Instant replay is unavailable: this desktop has no ScreenCast portal backend, so nothing can hand Unisic the screen.")));
            }
            let auto = combo_box("welcome-replay", REPLAY_AUTO, p.replay_auto)
                .label(|_, option| trc("ClipsPage", option))
                .on_select(|&ix: &usize, _, cx| edit(cx, |s| s.welcome.replay_auto = ix));
            let mut rows = Vec::new();
            if keys_on {
                rows.push(keys(shell, Action::InstantReplay, "line-film", tr("Press it right after something worth keeping. The clip is as long as chosen above.")));
            }
            let (videos, clips) = (settings::text(cx, "videoSaveDirectory"), settings::text(cx, "clipSaveDirectory"));
            let (clips, shown) = if clips.trim().is_empty() { (videos.clone(), arg(tr("Same as recordings: %1"), &[&videos])) } else { (clips.clone(), clips) };
            rows.push(row("line-folder", tr("Clips folder"), shown).child(change("welcome-clips", tr("Clips folder"), "clipSaveDirectory", clips)));
            rows.push(pref("welcome-clip-mic", "line-mic", tr("Record microphone"), tr("Adds your voice to clips."), p.clip_microphone, |p| &mut p.clip_microphone));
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
            let all = div()
                .flex()
                .flex_col()
                .gap(px(SPACING_M))
                .child(
                    div()
                        .flex()
                        .gap(px(SPACING_M))
                        .child(field(tr("Start instant replay automatically"), auto.w_full()))
                        .child(field(trc("SettingsPage", "Clip length"), settings::value_combo("welcome-length", cx, "instantReplaySeconds", REPLAY_LENGTHS).w_full())),
                )
                .child(group(rows));
            if recording {
                add(all);
                add(note(tr("Changing the length while instant replay runs starts it over, and what it kept so far is lost.")));
            } else {
                add(disabled(all, 0.45));
            }
        }
        6 => {
            add(heading(6, tr("Unisic can send a file to a server and give you a link to paste anywhere.")));
            let server = settings::text(cx, "activeDestination");
            let mut rows = vec![
                row("line-globe", tr("Files go to this server"), server).debug_selector(|| "welcome-server".into()),
                setting(
                    "welcome-upload",
                    "line-upload",
                    tr("Upload everything by itself"),
                    tr("On: every screenshot and recording is sent as soon as it is done, and anyone with the link can open it. Off: you choose, with the upload button on the card."),
                    "uploadAfterCapture",
                    cx,
                ),
                setting("welcome-link", "line-link", trc("SettingsPage", "Copy link to clipboard"), tr("The link is ready to paste as soon as the upload ends."), "afterUploadCopyLink", cx),
            ];
            if keys_on {
                rows.push(keys(shell, Action::UploadClipboard, "line-clipboard", tr("Sends the file, picture or text you copied, and gives you its link.")));
            }
            add(group(rows));
            add(note(tr("Another server, or your own, can be set up on the Servers page.")));
        }
        7 => {
            add(heading(7, tr("The few habits worth deciding on now.")));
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
            let mut rows = vec![
                tray,
                if crate::autostart::SUPPORTED { autostart } else { disabled(autostart, 0.5) },
                setting(
                    "welcome-hide",
                    "line-eye-off",
                    trc("SettingsPage", "Hide Unisic while capturing"),
                    tr("Keeps the Unisic window out of your screenshots and recordings."),
                    "hideWindowOnCapture",
                    cx,
                ),
                setting("welcome-low-spec", "line-cpu", tr(low_spec::LABEL), format!("{} {}", tr(low_spec::HELP), low_spec::verdict()), "lowSpecMode", cx),
            ];
            // Only a Linux compositor draws a title bar on request (Settings' "?decorations").
            if cfg!(target_os = "linux") {
                rows.push(pref(
                    "welcome-decoration",
                    "line-window",
                    tr("Use the system window decoration"),
                    tr("On: your desktop draws the title bar and buttons. Off: Unisic draws its own, matching the theme."),
                    p.system_decoration,
                    |p| &mut p.system_decoration,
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
            add(group(rows));
        }
        _ => {
            add(div().flex().justify_center().child(
                div().size(px(72.)).rounded_full().bg(ACCENT_14).flex().items_center().justify_center().child(icon("line-check-circle", 36.).text_color(rgb(ACCENT))),
            ));
            add(title(trc("UWelcome", TITLES[8]), 30.).text_center());
            let region = shell.hotkeys.binding(Action::CaptureRegion);
            add(sub(if keys_on && !region.is_empty() {
                arg(tr("Press %1 to grab your first region - or use the tray icon and the Capture page."), &[&region])
            } else {
                tr("Take your first capture from the tray icon or the Capture page.").into()
            })
            .text_center());
            add(div().pt(px(SPACING_S)).text_color(TEXT_SECONDARY).child(tr("Unisic can do more. You will find these in the tray icon's menu:")));
            let mut rows = vec![
                row("line-scroll", Action::CaptureScroll.label(), tr("Select an area and scroll. Everything you scroll past becomes one long picture.")),
                row("line-ruler", Action::Measure.label(), tr("Select an area and measure distances and angles in it.")),
            ];
            if recording {
                rows.push(row("line-film", Action::RecordGif.label(), tr("A short, silent animation that plays anywhere.")));
            }
            rows.push(row("line-qr", Action::QrClipboard.label(), tr("Copy a link, then scan it with your phone.")));
            add(group(rows));
        }
    }
    v
}

/// UNotifPreview for the card step; the settings page draws it, the app hands it over.
pub struct CardPreview(pub AnyView);

impl Global for CardPreview {}

/// The steps by name; a click goes straight to one.
fn rail(at: usize) -> Div {
    let steps = (0..STEPS).map(move |i| {
        let (active, name) = (i == at, trc("UWelcome", TITLES[i]));
        div()
            .id(("welcome-go", i))
            .debug_selector(move || format!("welcome-go-{i}"))
            .role(Role::ListItem)
            .aria_label(name)
            .aria_selected(active)
            .w_full()
            .min_h(px(38.))
            .px(px(SPACING_S))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(SPACING_S))
            .rounded(px(RADIUS_S))
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                cx.global_mut::<Shell>().step = i;
                cx.refresh_windows();
            })
            .child(icon(ICONS[i], 18.).map(|d| if active { d.text_color(rgb(ACCENT)) } else { d.text_color(TEXT_SECONDARY) }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .map(|d| if active { d.text_color(rgb(TEXT_PRIMARY)) } else { d.text_color(TEXT_SECONDARY) })
                    .child(name),
            )
            .fade(("welcome-go", i), f32::from(u8::from(active)), ANIM_FAST, |d, t, h| d.bg(state_bg(t, h, control_fill(rgb(SECONDARY)), control_fill(rgb(SURFACE_TOP)))))
            .tab_stop(1., RADIUS_S)
    });
    div()
        .w(px(RAIL))
        .h_full()
        .flex_none()
        .pt(px(CHROME_TOP + SPACING_S))
        .px(px(SPACING_M))
        .flex()
        .flex_col()
        .gap(px(2.))
        .border_r_1()
        .border_color(DIVIDER)
        .children(steps)
}

/// `wide`: the window has room for the rail beside a step.
pub(crate) fn body(shell: &Shell, preview: Option<AnyView>, wide: bool, cx: &App) -> Div {
    let at = shell.step;
    let dots = (0..STEPS).map(move |i| {
        div()
            .h(px(8.))
            .rounded(px(4.))
            .bg(if i == at { rgb(ACCENT) } else { DIVIDER.rgba() })
            .ease_to(("welcome-dot", i), f32::from(u8::from(i == at)), DOT, OUT_CUBIC, |d, t| d.w(px(8. + 12. * t)))
    });
    let last = at == STEPS - 1;
    // Keyed by the step: each one opens scrolled to its top.
    let stage = div().id(("welcome-stage", at)).size_full().overflow_y_scroll().pt(px(CHROME_TOP)).pb(px(SPACING_M)).px(px(SPACING_XL)).flex().flex_col().items_center().child(
        div()
            .w(px(520.))
            .max_w_full()
            .flex_none()
            // The greeting and the send-off sit in the middle; the steps between start at
            // one height, so their headings do not jump from step to step.
            .when(at == 0 || last, |d| d.my_auto())
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .children(step(shell, preview, cx)),
    );
    let main = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        // One tween walks from the old step's number to the new one's, so the distance
        // left is the fade: a fresh id would start at its target.
        .child(div().flex_1().min_h_0().child(stage).ease_to("welcome-step", at as f32, FADE, OUT_CUBIC, move |d, v| d.opacity(1. - (at as f32 - v).abs().min(1.))))
        .child(
            div()
                .pt(px(SPACING_M))
                .pb(px(SPACING_XL))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(SPACING_M))
                .when(!wide, |d| d.child(div().flex().items_center().gap(px(8.)).children(dots)))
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
        );
    div()
        .size_full()
        .relative()
        .flex()
        .bg(rgb(BACKGROUND))
        .when(wide, |d| d.child(rail(at)))
        .child(main)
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

    /// Every text the tour draws, read from this file, and every action's name.
    #[test]
    fn the_tour_is_translated() {
        let code = include_str!("welcome.rs").split("#[cfg(test)]").next().unwrap();
        let mut seen = 0;
        for text in code.split("tr(\"").skip(1).map(|t| t.split("\")").next().unwrap()) {
            assert!(known("", "", text) && !needs_context(text), "{text}");
            seen += 1;
        }
        assert!(seen > 60, "{seen}");
        for text in [
            unisic_kit::low_spec::LABEL,
            unisic_kit::low_spec::HELP,
            "Recommended for this computer (processor threads: %1, memory: %2 GB).",
            "Not needed on this computer (processor threads: %1, memory: %2 GB).",
        ] {
            assert!(known("", "", text) && !needs_context(text), "{text}");
        }
        for context in ["UWelcome", "SettingsPage", "ClipsPage"] {
            for text in code.split(&format!("trc(\"{context}\", \"")).skip(1).map(|t| t.split("\")").next().unwrap()) {
                assert!(known(context, "", text), "{context}: {text}");
            }
        }
        assert!(super::REPLAY_AUTO.iter().all(|t| known("ClipsPage", "", t)));
        assert!(super::TITLES.iter().chain(super::POPUP_STYLES).chain(super::POPUP_CORNERS).all(|t| known("UWelcome", "", t)));
        for action in crate::Action::ALL {
            let name = action.name();
            assert!(known("", "", name) && !needs_context(name), "{name}");
        }
    }
}
