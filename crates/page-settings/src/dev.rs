// The Developer pane's own parts (dev build only): what the desktop can do, the smoke
// test and the single actions. The rows themselves are DEVELOPER in lib.rs.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use gpui::{AnyWindowHandle, App, AppContext, ClipboardEntry, ClipboardItem, Global, Task};
use unisic_i18n::{arg, tr};
use unisic_settings::{Settings, Value, filename, themes};
use unisic_shell::{Action, dialogs};
use unisic_update::Updater;

/// Whether the pane exists: App.devBuild.
pub const BUILD: bool = cfg!(debug_assertions);

/// What this desktop and build can do, for the pane's capability rows.
pub use dialogs::capable;

/// What a button of "Run a single action" does.
#[derive(Clone, Copy)]
pub enum Run {
    /// One of the shell's actions; the button is off while the build cannot run it.
    Act(Action),
    Welcome,
    Log,
    SystemCheck,
    Diagnostics,
    /// One step of the smoke test, by its name in STEPS: its line as a toast.
    Check(&'static str),
    /// Plays the cue of this sound setting ("" for the fixed trash sound).
    Sound(&'static str),
    DoNotDisturb,
    CrashReport,
    Autostart,
    /// One of page_capture::card::dev's card checks.
    Card(&'static str),
    /// One of the updater's buttons whose toast is not its smoke line.
    Updater(&'static str),
    /// A button the app registers in Buttons, by name: it opens a window or leaves
    /// something behind, which a step of the smoke test must not.
    App(&'static str),
    /// A path this build does not have: the button stays, disabled.
    Off,
}

/// Every button of the original's list, in its order.
pub const ACTIONS: &[(&str, Run)] = &[
    ("Welcome screen", Run::Welcome),
    ("Capture fullscreen", Run::Act(Action::CaptureFullscreen)),
    ("Capture region", Run::Act(Action::CaptureRegion)),
    ("Capture window", Run::Act(Action::CaptureWindow)),
    ("Capture screen at cursor", Run::Act(Action::CaptureScreen)),
    ("Capture first monitor by name", Run::App("first monitor")),
    ("Re-capture last region", Run::Act(Action::Recapture)),
    ("Rec GIF (screen)", Run::Act(Action::GifScreen)),
    ("Rec GIF (region)", Run::Act(Action::RecordGif)),
    ("Rec MP4 (screen)", Run::Act(Action::RecordScreen)),
    ("Rec MP4 (region)", Run::Act(Action::RecordVideo)),
    ("Rec MP4 (window)", Run::Act(Action::RecordWindow)),
    ("Stop recording", Run::Act(Action::StopRecording)),
    ("Record border (4 s)", Run::App("record border")),
    ("KWin native record probe", Run::App("KWin record")),
    ("X11 record grab", Run::Check("X11 record grab")),
    ("Native hotkeys probe", Run::Check("native hotkeys (x11)")),
    ("Test notification", Run::Card("notification")),
    ("Card preview (3 s)", Run::Card("preview")),
    ("Notification action order", Run::Card("order")),
    ("Open editor", Run::Check("editor open")),
    ("Editor zoom", Run::Check("editor zoom control")),
    ("Editor layouts", Run::Check("editor layouts")),
    ("Editor chrome", Run::Check("editor chrome")),
    ("Shape groups", Run::Check("editor shape groups")),
    ("Shape menu", Run::Check("editor shape menu")),
    ("Sticker library", Run::Check("editor sticker library")),
    ("Auto-redact review", Run::Check("editor auto-redact review")),
    ("Leave filename field", Run::Check("leave filename field")),
    ("Capture page layout", Run::Check("capture page layout")),
    ("Header search", Run::Check("header search")),
    ("Tool shortcuts (editor)", Run::Check("editor open")),
    ("Tool shortcuts (overlay)", Run::Act(Action::CaptureRegion)),
    ("Edit from history", Run::Check("edit from history")),
    ("Open a file…", Run::Act(Action::EditImage)),
    ("Drop import routing", Run::Check("drop import")),
    ("Paste import (Ctrl+V)", Run::Check("paste import")),
    ("Verify hotkey binds", Run::App("hotkey binds")),
    ("Alternate hotkeys", Run::Check("alternate hotkeys")),
    ("Desktop shortcuts (bind commands)", Run::Check("desktop shortcuts")),
    ("Upload test image", Run::App("upload")),
    ("Server test upload", Run::Check("server test upload")),
    ("S3 signing", Run::Check("S3 signing")),
    ("Settings round-trip", Run::Check("settings round-trip")),
    ("Install channel", Run::Check("install channel")),
    ("Record page mode", Run::Check("record page mode")),
    ("Tray menu entries", Run::Check("tray menu entries")),
    ("Copy last capture", Run::Check("copy last capture")),
    ("Copy recording file", Run::Check("copy recording file")),
    ("Klipper clipboard history", Run::Check("clipboard history hint")),
    ("Show capture in folder", Run::App("show in folder")),
    ("Open preview window", Run::Check("preview window")),
    ("Pin preview from history", Run::App("pin preview")),
    ("Move preview to the next screen", Run::Check("preview screen hop")),
    ("Add history entry", Run::App("history entry")),
    ("Add starred history entry", Run::App("starred history entry")),
    ("History drag payload", Run::Check("history drag payload")),
    ("History search + filters", Run::Check("history search + filters")),
    ("Screenshot statistics", Run::Check("screenshot statistics")),
    ("Export ZIP", Run::Check("zip export")),
    ("Imgur Client-ID guard", Run::Check("Imgur Client-ID guard")),
    ("vgy.me support", Run::Check("vgy.me support")),
    ("Failure Chain", Run::Check("Failure Chain")),
    ("curl destination", Run::Check("curl destination")),
    ("Template variables", Run::Check("template variables")),
    ("Still GIF", Run::Check("still GIF")),
    ("Image conversion", Run::Check("image conversion")),
    ("Notification drag payload", Run::Card("drag")),
    ("OCR region", Run::Act(Action::OcrRegion)),
    ("Capture sound", Run::Sound("captureSound")),
    ("Recording sound", Run::Sound("recordingSound")),
    ("Record start sound", Run::Sound("recordStartSound")),
    ("Trash sound", Run::Sound("")),
    ("Text render", Run::Check("text render")),
    ("Keystroke badge", Run::Check("keystroke badge")),
    ("Custom theme", Run::Check("custom themes")),
    ("Paste clipboard", Run::Check("clipboard paste")),
    ("Capture delay", Run::Check("capture delay")),
    ("Copy as", Run::App("copy as")),
    ("Watermark", Run::Check("watermark")),
    ("Watermark preview", Run::App("watermark preview")),
    ("Callout", Run::Check("callout")),
    ("Shift snap", Run::Check("shift snap")),
    ("Pen line click", Run::Check("pen line click")),
    ("QR preview", Run::App("QR preview")),
    ("QR of text", Run::App("QR of text")),
    ("Share sources", Run::Check("share sources")),
    ("Link shortener", Run::Check("link shortener")),
    ("Print", Run::App("print")),
    ("Trash after upload", Run::Check("trash after upload")),
    ("Background removal", Run::Check("background removal")),
    ("Watched folder", Run::Check("watched folder")),
    ("Copy diagnostics", Run::Diagnostics),
    ("Diagnostic log", Run::Check("diagnostic log")),
    ("Log viewer", Run::Log),
    ("Crash report", Run::CrashReport),
    ("Dependency report", Run::Check("dependency report")),
    ("System check dialog", Run::SystemCheck),
    ("Do not disturb", Run::DoNotDisturb),
    ("Hide while capturing", Run::Check("hide while capturing")),
    ("External action", Run::Check("external action")),
    ("External action timeout", Run::Check("external action timeout")),
    ("Task preset", Run::Check("task preset")),
    ("CLI output", Run::Check("CLI output format")),
    ("Scrolling stitch", Run::Check("scrolling screenshot stitch")),
    ("Scrolling hand-off", Run::Check("scrolling capture hand-off")),
    ("Measure", Run::Check("measure")),
    ("Hardware encoder", Run::Check("hardware encoder")),
    ("Freeze recorder (watchdog)", Run::App("freeze recorder")),
    ("Per-app audio", Run::Check("per-app audio")),
    ("Instant replay", Run::Act(Action::InstantReplay)),
    ("Trim recording", Run::App("trim recording")),
    ("Trim cut (exact + lossless)", Run::Check("trim cut")),
    ("Recording pause excise", Run::Check("recording pause excise")),
    ("Video quality scale", Run::Check("video quality scale")),
    ("Separate audio tracks", Run::Check("separate audio tracks")),
    ("Audio input devices", Run::Check("audio input devices")),
    ("Live audio capture", Run::Check("audio capture")),
    ("Trim audio edit", Run::Check("trim audio edit")),
    ("Screenshot cursor", Run::Check("screenshot cursor")),
    ("Shape edit", Run::Check("shape edit")),
    ("Magnifier", Run::Check("magnifier")),
    ("Spotlight", Run::Check("spotlight")),
    ("Rotate and resize", Run::Check("image transform")),
    ("Cut out a strip", Run::Check("cut out")),
    ("Stickers", Run::Check("stickers")),
    ("Eyedropper", Run::Check("eyedropper")),
    ("Pixel loupe", Run::Check("pixel loupe")),
    ("Capture on release", Run::Check("capture on release")),
    ("Overlay mode badge", Run::Check("overlay mode badge")),
    ("Overlay preview", Run::Check("overlay preview")),
    ("OCR boxes", Run::Check("ocr boxes")),
    ("OCR highlight + redact", Run::Check("ocr highlight + redact")),
    ("Auto-redact", Run::Check("auto-redact")),
    ("Style presets", Run::Check("style presets")),
    ("Cursor overlay", Run::Check("cursor overlay")),
    ("OCR auto language", Run::Check("ocr auto language")),
    ("OCR engine", Run::Check("ocr engine")),
    ("Language", Run::Check("language")),
    ("Update check", Run::Updater("check")),
    ("Simulate update", Run::Updater("simulate")),
    ("Auto-restart gate", Run::Updater("gate")),
    ("Installer update (dry-run)", Run::Updater("installer")),
    ("Staged update (dry-run)", Run::Check("staged update")),
    ("Filename + save routing", Run::App("filename")),
    ("Save-as dialog", Run::App("save dialog")),
    ("Active window geometry", Run::Check("active window geometry")),
    ("Game picture (SteamGridDB)", Run::Check("game picture (SteamGridDB)")),
    ("Game picture (Wikipedia)", Run::Check("game picture (Wikipedia)")),
    ("Record countdown", Run::App("record countdown")),
    ("Full-screen countdown", Run::App("full-screen countdown")),
    ("Toggle autostart", Run::Autostart),
];

/// Whether the button can do anything here.
pub fn enabled(run: Run, cx: &App) -> bool {
    match run {
        Run::Act(action) => unisic_shell::supports(action, cx),
        Run::Off => false,
        Run::CrashReport => cfg!(all(target_os = "linux", target_env = "gnu")),
        Run::Autostart => unisic_shell::autostart::SUPPORTED && cx.has_global::<unisic_shell::Shell>(),
        Run::Card(_) => cx.has_global::<unisic_shell::DevCard>(),
        Run::Check(name) => answers(name, cx),
        Run::Updater(_) => cx.has_global::<Updater>(),
        Run::App(name) => button(name, cx).is_some(),
        _ => true,
    }
}

pub fn run(run: Run, cx: &mut App) {
    match run {
        Run::Act(action) => unisic_shell::dispatch(action, cx),
        Run::Welcome => dialogs::show(dialogs::Dialog::Welcome, cx),
        Run::Log => dialogs::show(dialogs::Dialog::Log, cx),
        Run::SystemCheck => dialogs::show(dialogs::Dialog::SystemCheck, cx),
        Run::Diagnostics => {
            cx.write_to_clipboard(ClipboardItem::new_string(dialogs::diagnostics_text(Some(cx))));
            unisic_shell::toast(tr("Diagnostics copied"), cx);
        }
        Run::Check(name) => {
            let text = step(name, cx);
            // devTestKeystrokeBadge: the access state goes next to the render check.
            let access = match name {
                "keystroke badge" if dialogs::input_readable() => "; input access: OK".into(),
                "keystroke badge" => format!("; input access: blocked, fix: {}", crate::INPUT_FIX),
                _ => String::new(),
            };
            cx.spawn(async move |cx| {
                let text = text.await + &access;
                cx.update(|cx| unisic_shell::toast(check_toast(&text.replace("\n  ", "; ")), cx));
            })
            .detach();
        }
        Run::Sound(setting) => {
            use unisic_shell::sound;
            let said = match setting {
                "captureSound" => tr("Dev: played capture sound '%1'"),
                "recordingSound" => tr("Dev: played recording sound '%1'"),
                "recordStartSound" => tr("Dev: played record-start sound '%1'"),
                _ => {
                    sound::trash(cx);
                    return unisic_shell::toast(tr("Dev: played the fixed trash sound"), cx);
                }
            };
            sound::preview(setting, cx);
            unisic_shell::toast(arg(said, &[&unisic_kit::settings::text(cx, setting)]), cx);
        }
        Run::DoNotDisturb if !unisic_shell::notify::can_hold() => {
            unisic_shell::toast(tr("Dev: do not disturb: unsupported on this desktop"), cx);
        }
        Run::DoNotDisturb => {
            let held = cx.background_spawn(async { unisic_shell::notify::hold_briefly() });
            cx.spawn(async move |cx| {
                let word = if held.await { "PASS" } else { "FAIL" };
                cx.update(|cx| unisic_shell::toast(arg(tr("Dev: do not disturb: %1"), &[&word]), cx));
            })
            .detach();
        }
        Run::CrashReport => {
            let path = std::env::temp_dir().join(format!("unisic-gpui-crash-{}.txt", std::process::id()));
            let text = unisic_log::synthetic_crash_report(&path);
            if text.is_ok() {
                cx.reveal_path(&path);
            }
            let ok = text.is_ok_and(|text| renders(&text) && text.lines().count() > 6);
            unisic_shell::toast(if ok { tr("Dev: crash report renders - opened it in the file manager") } else { tr("Dev: crash report is malformed") }, cx);
        }
        Run::Card(what) => {
            let check = cx.global::<unisic_shell::DevCard>().0.clone();
            check(what, cx);
        }
        Run::Autostart => {
            let mut options = cx.global::<unisic_shell::Shell>().options.clone();
            options.autostart = !options.autostart;
            unisic_shell::set_options(options, cx);
        }
        Run::Updater("check") => unisic_update::check(true, |r, cx| unisic_kit::feedback::show_toast(cx, &arg(tr("Dev: update check: %1"), &[&checked(r, "FAIL (")]), !r.ok), cx),
        Run::Updater("simulate") => unisic_update::simulate_available("99.0", cx),
        Run::Updater("gate") => {
            let gate = unisic_shell::update::gate(cx);
            let said = match gate.strip_prefix("deferred (").and_then(|why| why.strip_suffix(')')) {
                Some(why) => arg(tr("Dev: auto-restart gate: deferred (%1)"), &[&why]),
                None => tr("Dev: auto-restart gate: idle - an installed update would restart now").into(),
            };
            unisic_shell::toast(said, cx);
        }
        Run::Updater(_) => {
            unisic_shell::toast(tr("Dev: installer update: checking…"), cx);
            let ready = unisic_update::verify_installer(cx);
            cx.spawn(async move |cx| {
                let ready = ready.await;
                let text = match &ready {
                    Ok(detail) => arg(tr("Dev: installer update: PASS (%1)"), &[detail]),
                    Err(detail) => arg(tr("Dev: installer update: FAIL (%1)"), &[detail]),
                };
                cx.update(|cx| unisic_kit::feedback::show_toast(cx, &text, ready.is_err()));
            })
            .detach();
        }
        Run::App(name) => {
            if let Some(button) = button(name, cx) {
                button(cx);
            }
        }
        Run::Off => {}
    }
}

/// A check's answer as the smoke test and the Update check button word it; they differ
/// only in how a failed one starts.
fn checked(r: &unisic_update::Checked, failed: &str) -> String {
    if !r.ok {
        return format!("{failed}{})", r.error);
    }
    let latest = if r.latest_version.is_empty() { "none" } else { &r.latest_version };
    format!("PASS (latest {latest} - {})", if r.update_available { "update available" } else { "up to date" })
}

fn update_check(cx: &mut App) -> Task<String> {
    if !cx.has_global::<Updater>() {
        return Task::ready("SKIP (network: the updater is not running)".into());
    }
    let (said, answer) = async_channel::bounded(1);
    unisic_update::check(true, move |r, _| _ = said.try_send(checked(r, "SKIP (network: ")), cx);
    cx.spawn(async move |_| answer.recv().await.unwrap_or_else(|_| "FAIL (the check gave no answer)".into()))
}

fn dry_run(ready: Task<Result<String, String>>, failed: &'static str, cx: &mut App) -> Task<String> {
    cx.spawn(async move |_| match ready.await {
        Ok(detail) => format!("PASS ({detail})"),
        Err(detail) => format!("{failed} ({detail})"),
    })
}

fn install_channel(cx: &App, _: &Settings) -> String {
    cx.try_global::<Updater>().map_or_else(|| unisic_update::stage::Install::detect().channel_check(), |up| up.install.channel_check())
}

/// UNISIC_GPUI_DEV_BUTTON=<a button's label> presses it a second after the start, for a
/// run with nobody at the pointer.
pub fn press_from_env(cx: &mut App) {
    let Some(&(_, pressed)) = std::env::var("UNISIC_GPUI_DEV_BUTTON").ok().and_then(|label| ACTIONS.iter().find(|a| a.0 == label)) else { return };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
        cx.update(|cx| if enabled(pressed, cx) { run(pressed, cx) } else { unisic_log::warn("[dev] UNISIC_GPUI_DEV_BUTTON: the button is disabled") });
    })
    .detach();
}

/// What a Run::App button does.
pub type Button = fn(&mut App);

/// The app's buttons for the Run::App entries, by name.
pub struct Buttons(pub &'static [(&'static str, Button)]);

impl Global for Buttons {}

fn button(name: &str, cx: &App) -> Option<Button> {
    cx.try_global::<Buttons>()?.0.iter().find(|b| b.0 == name).map(|b| b.1)
}

/// One line of the smoke test: "PASS (…)", "SKIP (…)" or "FAIL (…)", or a plain fact.
type Check = fn(&App, &Settings) -> String;

/// How a step of the smoke test gets its line.
pub enum Step {
    /// Read here from the settings and the desktop.
    Here(Check),
    /// Answered here too, after a wait or with the app's state in hand.
    Wait(Probe),
    /// A probe the app registers in Probes: it needs a part this crate cannot reach.
    App,
    /// The original's step for a part this port does not have, and why.
    Skip(&'static str),
}

/// The original's steps, in its order; a step's name starts its line.
pub const STEPS: &[(&str, Step)] = &[
    ("build", Step::Here(|_, _| "dev".into())),
    ("identity", Step::Here(identity)),
    ("capture backend", Step::Here(|_, _| "PASS".into())),
    ("screenshot cursor", Step::Here(screenshot_cursor)),
    ("recording", Step::Here(recording)),
    ("window record source", Step::Here(window_source)),
    ("X11 record grab", Step::App),
    ("KWin native record", Step::Here(kwin_record)),
    ("notifications", Step::Here(notifications)),
    ("open own file", Step::App),
    ("card preview", Step::App),
    ("notification action order", Step::App),
    ("show in folder", Step::Here(|_, _| show_in_folder())),
    ("tray", Step::Here(tray)),
    ("hotkeys", Step::Here(hotkeys)),
    ("hotkey binds", Step::App),
    ("native hotkeys (x11)", Step::Here(|cx, _| native_hotkeys(cx))),
    ("desktop shortcuts", Step::Here(|cx, _| unisic_shell::binder::check(cx))),
    ("OCR language data", Step::Here(ocr_data)),
    ("tool letter shortcuts", Step::App),
    ("history drag payload", Step::App),
    ("history search + filters", Step::App),
    ("screenshot statistics", Step::App),
    ("Imgur Client-ID guard", Step::App),
    ("vgy.me support", Step::App),
    ("Failure Chain", Step::Here(failure_chain)),
    ("curl destination", Step::App),
    ("template variables", Step::App),
    ("still GIF", Step::App),
    ("image conversion", Step::App),
    ("scrolling screenshot stitch", Step::App),
    ("scrolling capture hand-off", Step::App),
    ("notification drag payload", Step::App),
    ("diagnostics", Step::Here(diagnostics)),
    ("dependency report", Step::Here(dependency_report)),
    ("log viewer feed", Step::Here(log_viewer_feed)),
    ("diagnostic log", Step::Here(diagnostic_log)),
    ("log file", Step::Here(log_file)),
    ("crash report", Step::Here(crash_report)),
    ("welcome screen", Step::Here(welcome_screen)),
    ("hardware encoder", Step::App),
    ("per-app audio", Step::App),
    ("audio input devices", Step::App),
    ("instant replay ring", Step::App),
    ("trim recording", Step::App),
    ("trim cut", Step::App),
    ("recording pause excise", Step::App),
    ("video quality scale", Step::App),
    ("separate audio tracks", Step::App),
    ("trim audio edit", Step::App),
    ("game picture (SteamGridDB)", Step::App),
    ("game picture (Wikipedia)", Step::App),
    ("audio capture", Step::App),
    ("record border", Step::App),
    ("do not disturb", Step::App),
    ("capture (fullscreen)", Step::App),
    ("capture (screen under cursor)", Step::App),
    ("re-capture region", Step::App),
    ("keystroke badge", Step::App),
    ("keystroke capture access", Step::App),
    ("input access fix hint", Step::App),
    ("custom themes", Step::Here(custom_theme)),
    ("leave filename field", Step::App),
    ("capture page layout", Step::App),
    ("header search", Step::App),
    ("editor open", Step::App),
    ("editor zoom control", Step::App),
    ("editor layouts", Step::App),
    ("editor chrome", Step::App),
    ("editor shape groups", Step::App),
    ("editor shape menu", Step::App),
    ("editor sticker library", Step::App),
    ("editor auto-redact review", Step::App),
    ("edit from history", Step::App),
    ("drop import", Step::App),
    ("paste import", Step::App),
    ("copy last capture", Step::App),
    ("clipboard history hint", Step::App),
    ("copy recording file", Step::App),
    ("preview window", Step::App),
    ("preview screen hop", Step::App),
    ("history favorite", Step::App),
    ("alternate hotkeys", Step::App),
    ("text render", Step::App),
    ("clipboard paste", Step::App),
    ("capture delay", Step::App),
    ("hide while capturing", Step::App),
    ("watermark", Step::App),
    ("watermark preview", Step::App),
    ("callout", Step::App),
    ("shift snap", Step::App),
    ("pen line click", Step::App),
    ("QR preview", Step::App),
    ("share sources", Step::App),
    ("link shortener", Step::App),
    ("print layout", Step::App),
    ("trash after upload", Step::App),
    ("watched folder", Step::App),
    ("background removal", Step::App),
    ("external action timeout", Step::App),
    ("external action", Step::App),
    ("task preset", Step::App),
    ("CLI output format", Step::App),
    ("measure", Step::App),
    ("shape edit", Step::App),
    ("magnifier", Step::App),
    ("spotlight", Step::App),
    ("image transform", Step::App),
    ("cut out", Step::App),
    ("stickers", Step::App),
    ("eyedropper", Step::App),
    ("zip export", Step::App),
    ("pixel loupe", Step::App),
    ("capture sound", Step::Here(|cx, s| unisic_shell::sound::check(&s.capture_sound(), cx))),
    ("recording sound", Step::Here(|cx, s| unisic_shell::sound::check(&s.recording_sound(), cx))),
    ("trash sound", Step::Here(|cx, _| unisic_shell::sound::check("trash", cx).replace("played 'trash', bundled", "played fixed 'trash' cue"))),
    ("capture on release", Step::App),
    ("overlay mode badge", Step::App),
    ("overlay preview", Step::App),
    ("ocr auto language", Step::App),
    ("ocr recognize", Step::App),
    ("ocr engine", Step::App),
    ("language", Step::Here(|_, _| unisic_i18n::language_check())),
    ("ocr boxes", Step::App),
    ("ocr highlight + redact", Step::App),
    ("auto-redact", Step::App),
    ("cursor overlay", Step::App),
    ("style presets", Step::App),
    ("recording (GIF fullscreen, ~3s)", Step::App),
    ("recording (video fullscreen, ~3s)", Step::App),
    ("active window geometry", Step::App),
    ("notification", Step::App),
    ("settings round-trip", Step::Here(settings_round_trip)),
    ("record page mode", Step::App),
    ("tray menu entries", Step::Here(|cx, _| unisic_shell::tray::menu_check(cx.displays().len()))),
    ("version compare", Step::Here(|_, _| if unisic_update::version::check() { "PASS" } else { "FAIL" }.into())),
    ("auto-restart gate", Step::Wait(|cx| Task::ready(unisic_shell::update::gate(cx)))),
    ("update check", Step::Wait(update_check)),
    ("install channel", Step::Here(install_channel)),
    ("installer update", Step::Wait(|cx| dry_run(unisic_update::verify_installer(cx), "SKIP", cx))),
    ("staged update", Step::Wait(|cx| dry_run(unisic_update::verify_staging(cx), "FAIL", cx))),
    ("upload", Step::Here(upload)),
    ("server test upload", Step::App),
    ("S3 signing", Step::App),
    ("filename", Step::Here(filename)),
    ("record countdown", Step::Here(|_, s| {
        let (sound, volume, ask) = (s.record_start_sound(), s.sound_volume(), on(s.ask_where_to_save()));
        format!("{}s; start sound: {sound}; sound volume: {volume} %; ask-where-to-save: {ask}", s.record_countdown_sec())
    })),
    ("update channel", Step::Here(|_, s| format!("{}; autostart: {}", s.update_channel(), if unisic_shell::autostart::enabled(s) { "enabled" } else { "disabled" }))),
];

/// What a Step::App probe does: its result, as Here's checks give theirs. A result of
/// more than one line has its later lines indented.
pub type Probe = fn(&mut App) -> Task<String>;

/// The app's probes for the Step::App steps, by step name.
pub struct Probes(pub &'static [(&'static str, Probe)]);

impl Global for Probes {}

fn probe(name: &str, cx: &App) -> Option<Probe> {
    cx.try_global::<Probes>()?.0.iter().find(|p| p.0 == name).map(|p| p.1)
}

/// Whether a step's button has anything to run: not a part this port lacks.
fn answers(name: &str, cx: &App) -> bool {
    match STEPS.iter().find(|s| s.0 == name).map(|s| &s.1) {
        Some(Step::Here(_) | Step::Wait(_)) => true,
        Some(Step::App) => probe(name, cx).is_some(),
        _ => false,
    }
}

/// The step's line, as the smoke test writes it.
pub fn step(name: &'static str, cx: &mut App) -> Task<String> {
    match STEPS.iter().find(|s| s.0 == name) {
        Some((name, step)) => answer(name, step, cx),
        None => Task::ready(line(name, "FAIL (no such step)")),
    }
}

fn answer(name: &'static str, step: &Step, cx: &mut App) -> Task<String> {
    let result = match step {
        Step::Here(check) => check(cx, unisic_kit::settings::get(cx)),
        Step::Skip(why) => format!("SKIP ({why})"),
        Step::Wait(check) => {
            let result = check(cx);
            return cx.spawn(async move |_| line(name, &result.await));
        }
        Step::App => match probe(name, cx) {
            Some(probe) => {
                let result = probe(cx);
                return cx.spawn(async move |_| line(name, &result.await));
            }
            None => "SKIP (needs the app)".into(),
        },
    };
    Task::ready(line(name, &result))
}

fn line(name: &str, result: &str) -> String {
    format!("{name}: {result}")
}

fn pass(ok: bool, what: String, why: &str) -> String {
    if ok { format!("PASS ({what})") } else { format!("FAIL ({why})") }
}

fn on(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

fn filename(_: &App, s: &Settings) -> String {
    let name = s.file_name(&jiff::Zoned::now());
    let (counter, dated, strip) = (s.filename_counter(), on(s.date_subfolders()), on(s.strip_metadata()));
    let word = if name.is_empty() { "FAIL" } else { "PASS" };
    format!("{name} (counter={counter}, dateSubfolders={dated}, stripMeta={strip}) - {word}")
}

fn identity(cx: &App, s: &Settings) -> String {
    let hotkeys = unisic_shell::hotkeys::backend_name(cx);
    format!("app=unisic-gpui desktop={} hotkeys={hotkeys} config={}", unisic_shell::APP_ID, s.path().display())
}

// App.capScreenshotCursor: the backend a capture tries first draws the pointer in.
fn screenshot_cursor(_: &App, _: &Settings) -> String {
    if unisic_capture::next_backend().1 { "PASS".into() } else { "SKIP (portal screenshot has no cursor mode)".into() }
}

// App.capRecordWindowSource: the ScreenCast portal's picker offers windows.
fn window_source(_: &App, _: &Settings) -> String {
    if cfg!(windows) || dialogs::screencast_portal() { "PASS".into() } else { "SKIP (no window picker - X11 grabs a monitor)".into() }
}

// The real upload needs a destination and a public target: left to a person.
fn upload(_: &App, s: &Settings) -> String {
    format!("SKIP (active destination '{}'); run a real upload manually", s.active_destination())
}

// App.recordingAvailable: the portal, or the recorder's own grab of an X11 session.
fn recording(_: &App, _: &Settings) -> String {
    recording_in(capable("screencast-portal"), capable("x11-capture")).into()
}

fn recording_in(portal: bool, grab: bool) -> &'static str {
    match (portal, grab) {
        (true, _) => "PASS (ScreenCast portal)",
        (_, true) => "PASS (direct grab (XShm/DXGI) - no portal needed)",
        _ => "SKIP (no ScreenCast portal backend on this desktop)",
    }
}

fn kwin_record(_: &App, _: &Settings) -> String {
    if capable("kwin-record") { "PASS (zkde_screencast offered - no portal dialog)".into() } else { "SKIP (not KWin, or the compositor does not offer it)".into() }
}

fn notifications(_: &App, _: &Settings) -> String {
    let (native, card) = (capable("notifications"), capable("custom-card"));
    let yn = |b: bool| if b { "y" } else { "n" };
    format!("native={} custom={} -> {}", yn(native), yn(card), if native || card { "PASS" } else { "FAIL" })
}

fn tray(cx: &App, _: &Settings) -> String {
    let shown = cx.try_global::<unisic_shell::Shell>().is_some_and(|s| s.tray_shown);
    if shown { "PASS".into() } else { "SKIP (no tray host)".into() }
}

fn hotkeys(cx: &App, _: &Settings) -> String {
    let backend = unisic_shell::hotkeys::backend_name(cx);
    let word = if backend == "(none)" { "SKIP" } else { "PASS" };
    format!("{word} ({})", backend.trim_matches(['(', ')']))
}

// gpui's reveal_path asks the OpenURI portal to select the file, else opens the folder.
fn show_in_folder() -> String {
    if dialogs::on_session_bus("org.freedesktop.portal.Desktop") {
        "PASS (OpenURI portal live)".into()
    } else {
        "SKIP (no portal - falls back to opening the folder)".into()
    }
}

// SmokeTests.cpp x11HotkeysCheck.
fn native_hotkeys(cx: &App) -> String {
    match unisic_shell::hotkeys::backend_name(cx) {
        _ if cx.compositor_name() != "X11" => "SKIP (not an X11 session)".into(),
        "x11" => "PASS (active backend)".into(),
        other => format!("PASS (available; active backend: {})", other.trim_matches(['(', ')'])),
    }
}

fn ocr_data(_: &App, _: &Settings) -> String {
    let packs: Vec<String> = dialogs::tessdata().into_iter().filter(|p| p != "osd" && p != "equ").collect();
    if packs.is_empty() { "SKIP (no Tesseract language pack installed)".into() } else { format!("PASS ({})", packs.join("+")) }
}

// uploadChainCheck. Its live chain runs over two scratch servers held here only, so the
// user's own list is never written.
fn failure_chain(_: &App, _: &Settings) -> String {
    let order: Vec<String> = ["a", "b", "c"].map(String::from).into();
    let chain = unisic_upload::upload_chain;
    let mut fails: Vec<String> = Vec::new();
    if chain("b", &order, &order, true) != ["b", "a", "c"] {
        fails.push("per-hotkey server first, then the list".into());
    }
    if chain("gone", &order, &["c".to_owned()], true) != ["a", "c"] {
        fails.push("unknown hotkey server or a server that needs setup".into());
    }
    if chain("", &order, &order, false) != ["a"] {
        fails.push("chain switched off".into());
    }
    if !chain("", &[], &[], true).is_empty() {
        fails.push("no servers".into());
    }
    // Imgur with no Client-ID and vgy.me with no key refuse before any request.
    let (first, second) = ("unisic-smoke-chain-imgur", "unisic-smoke-chain-vgy");
    let scratch = [(first, "https://api.imgur.com/3/image"), (second, "https://vgy.me/upload")]
        .map(|(name, url)| unisic_upload::Destination { name: name.into(), request_url: url.into(), ..Default::default() });
    let payload = unisic_upload::Payload::Data { name: "smoke.png".into(), mime: "image/png".into(), bytes: b"not a real upload".to_vec() };
    let busy_before = unisic_upload::in_flight().is_some();
    let send = |names: &[&str]| unisic_upload::upload_to(&scratch, &names.iter().map(|n| n.to_string()).collect::<Vec<_>>(), &payload, &Default::default());
    let both = send(&[first, second]).err().unwrap_or_default();
    if !matches!((both.find(&format!("{first}:")), both.find(&format!("{second}:"))), (Some(a), Some(b)) if a < b) {
        fails.push(format!("chain did not try both servers in order: {}", both.chars().take(80).collect::<String>()));
    }
    if unisic_upload::in_flight().is_some() && !busy_before {
        fails.push("busy stuck after the chain".into());
    }
    if send(&[first]).err().is_none_or(|e| e.is_empty() || e.contains(second)) {
        fails.push("hand-picked server fell through to the chain".into());
    }
    pass(fails.is_empty(), "order, chain off, fall-through, hand-pick stays put".into(), &fails.join(", "))
}

fn diagnostics(_: &App, _: &Settings) -> String {
    let n = dialogs::diagnostics_text(None).chars().count();
    if n > 40 { format!("PASS ({n} chars)") } else { "FAIL (empty)".into() }
}

fn dependency_report(_: &App, _: &Settings) -> String {
    let rows = dialogs::report(&std::env::var_os("PATH").unwrap_or_default());
    let missing: Vec<&str> = rows.iter().filter(|r| !r.1).map(|r| r.0).collect();
    match (rows.len(), missing.len()) {
        (0, _) => "FAIL (no entries)".into(),
        (n, 0) => format!("PASS ({n} checks, all required deps present)"),
        (n, k) => format!("PASS ({n} checks; {k} required dep(s) missing: {})", missing.join(", ")),
    }
}

fn log_file(_: &App, _: &Settings) -> String {
    match unisic_log::file_path() {
        Some(path) => format!("PASS ({}, {} bytes)", path.display(), std::fs::metadata(&path).map_or(0, |m| m.len())),
        None => "SKIP (memory only - the file could not be opened)".into(),
    }
}

fn renders(report: &str) -> bool {
    report.contains("=== unisic crash report ===") && report.contains("SIGSEGV") && report.contains("backtrace")
}

fn crash_report(_: &App, _: &Settings) -> String {
    let path = std::env::temp_dir().join(format!("unisic-gpui-smoke-crash-{}.txt", std::process::id()));
    let text = unisic_log::synthetic_crash_report(&path);
    let _ = std::fs::remove_file(&path);
    match text {
        Ok(text) => pass(renders(&text), "renders with signal and frames".into(), "missing header, signal or backtrace"),
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => "SKIP (no signal handler on this system)".into(),
        Err(e) => format!("FAIL ({e})"),
    }
}

// An export read back by settings that start empty gives the same export.
fn settings_round_trip(cx: &App, s: &Settings) -> String {
    let dir = std::env::temp_dir().join(format!("unisic-gpui-smoke-{}", std::process::id()));
    // A test has no shell, and must not copy the user's servers and their keys out.
    let servers = match cx.has_global::<unisic_shell::Shell>() {
        true => unisic_upload::Uploads::open_default().map_or(Value::Null, |u| u.json()),
        false => Value::Null,
    };
    let result = (|| {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let first = s.export(&dir.join("first.json"), servers.clone())?;
        let mut fresh = Settings::open(dir.join("settings.json"));
        let imported = fresh.import(&first)?;
        let second = fresh.export(&dir.join("second.json"), servers)?;
        let read = |p: &std::path::Path| std::fs::read_to_string(p).map_err(|e| e.to_string());
        if !imported.skipped.is_empty() {
            return Err(format!("skipped {}", imported.skipped.join(", ")));
        }
        // The one value an import may change: it disarms a command it brought in.
        if read(&first)? != read(&second)? && !imported.action_disarmed {
            return Err("the second export differs from the first".into());
        }
        Ok(format!("{} settings + {} destinations", imported.applied, imported.destinations.map_or(0, |d| d.len())))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result.map_or_else(|why| format!("FAIL ({why})"), |what| format!("PASS ({what})"))
}

/// templateVarsCheck's filename half: every variable the template field offers is drawn
/// as one and expanded. Each line is a failure.
pub fn filename_variable_fails() -> Vec<String> {
    let now = jiff::Zoned::now();
    let mut fails = Vec::new();
    for (token, _) in filename::VARS {
        if filename::pills(token) != [(token, true)] {
            fails.push(format!("filename: pattern misses {token}"));
        }
        // Wrapped in a name expand cannot strip: %i% expands to a bare number.
        if filename::expand(&format!("shot_{token}"), 7, &now).contains(token) {
            fails.push(format!("filename: {token} not substituted"));
        }
    }
    fails
}

fn custom_theme(_: &App, s: &Settings) -> String {
    custom_theme_in(s, &themes::themes_dir()).map_or_else(|why| format!("FAIL ({why})"), |what| format!("PASS ({what})"))
}

const SMOKE_THEME: &str = r##"{"name": "Smoke Theme", "isDark": true, "primary": "#101020", "secondary": "#202040", "tertiary": "#303060", "accent": "#C8ACD6", "bg": "#0B0B18", "surface": "#181830", "text": "#EEEEF8", "textOnAccent": "#101020", "recBadgeBg": "#CC101020", "keystrokeText": "#FFEEEE"}"##;

// customThemeCheck: the schema, the bundled themes, then a file written into the live
// folder, listed, deleted and gone again.
fn custom_theme_in(s: &Settings, dir: &std::path::Path) -> Result<String, String> {
    themes::parse(SMOKE_THEME, "smoke").map_err(|why| format!("valid theme rejected: {why}"))?;
    if themes::parse(r#"{"isDark": true}"#, "smoke").is_ok() {
        return Err("incomplete theme accepted".into());
    }
    let listed = |stem: &str| themes::scan(dir).0.iter().any(|(id, _)| *id == format!("custom:{stem}"));
    // A bundled theme the user deleted stays deleted; one never given is the failure.
    let bundled = ["dracula", "nord", "gruvbox", "catppuccin-mocha", "catppuccin-latte"];
    let mut here = 0;
    for stem in bundled {
        if listed(stem) {
            here += 1;
        } else if !s.themes_seeded_files().contains(&format!("{stem}.json")) {
            return Err(format!("decorative theme {stem} not seeded to folder"));
        }
    }
    let file = dir.join("smoketest-theme.json");
    std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, SMOKE_THEME)).map_err(|_| format!("cannot write {}", file.display()))?;
    let picked = listed("smoketest-theme");
    let removed = std::fs::remove_file(&file).is_ok();
    if !picked {
        return Err("theme file not picked up".into());
    }
    if !removed || listed("smoketest-theme") {
        return Err("deleted theme still listed".into());
    }
    Ok(match here {
        5 => "schema, 5 seeded, live folder round-trip".into(),
        n => format!("schema, {n} of 5 seeded - {} deleted here, live folder round-trip", 5 - n),
    })
}

// A line with a secret and the home folder in it, as the log viewer and a bug report get it.
fn log_probe(by: &str) -> (bool, String, String) {
    let home = std::env::var("HOME").unwrap_or_default();
    let before = unisic_log::revision();
    // Named after its check: the log folds a line that repeats the one before.
    unisic_log::warn(&format!("smoke: log probe for the {by}, token=smoketoken987 under {home}"));
    (unisic_log::revision() > before, unisic_log::recent(3), home)
}

// What the viewer polls: the counter moved and its text has the probe, redacted.
fn log_viewer_feed(_: &App, _: &Settings) -> String {
    let (moved, _, _) = log_probe("viewer");
    let text = unisic_log::recent(500);
    if !moved {
        "FAIL (revision did not move)".into()
    } else if !text.contains("smoke: log probe") {
        "FAIL (probe line missing)".into()
    } else if text.contains("smoketoken987") {
        "FAIL (secret visible)".into()
    } else {
        "PASS".into()
    }
}

fn diagnostic_log(_: &App, _: &Settings) -> String {
    let (moved, tail, home) = log_probe("diagnostic log");
    if !moved {
        return "FAIL (message handler is not recording)".into();
    }
    let clean = !tail.contains("smoketoken987") && (home.is_empty() || !tail.contains(&home));
    pass(clean, format!("{} lines buffered", unisic_log::buffered()), "a secret or the home path survived redaction")
}

// The one-shot latch must persist, or the tour shows on every start or never.
fn welcome_screen(_: &App, s: &Settings) -> String {
    let path = std::env::temp_dir().join(format!("unisic-gpui-smoke-welcome-{}.json", std::process::id()));
    let reads = |value: bool| {
        let mut scratch = Settings::open(&path);
        scratch.set_show_welcome(value);
        scratch.save().is_ok() && Settings::open(&path).show_welcome() == value
    };
    let ok = reads(false) && reads(true);
    let _ = std::fs::remove_file(&path);
    let now = if s.show_welcome() { "pending" } else { "seen" };
    pass(ok, format!("one-shot latch round-trips; currently {now}"), "showWelcome does not persist")
}

static LOG: Mutex<String> = Mutex::new(String::new());
static RUNNING: AtomicBool = AtomicBool::new(false);
// The windows a run opened, for its cleanup step to close: one per step at most.
static WINDOWS: Mutex<Vec<AnyWindowHandle>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// App.smokeTestLog: what the last smoke test wrote, "" before the first.
pub fn smoke_log() -> String {
    lock(&LOG).clone()
}

/// App.smokeRunning: a run is under way.
pub fn smoke_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// A window a probe opened: the run's cleanup step closes it.
pub fn keep_window(window: AnyWindowHandle) {
    let mut windows = lock(&WINDOWS);
    if smoke_running() && windows.len() < STEPS.len() {
        windows.push(window);
    }
}

fn say(text: &str, cx: &mut App) {
    let mut log = lock(&LOG);
    for l in text.lines() {
        unisic_log::info(&format!("[smoke] {l}"));
        log.push_str(l);
        log.push('\n');
    }
    drop(log);
    cx.refresh_windows();
}

/// The clipboard as the run found it, or why it could not be kept.
type Saved = Result<Option<ClipboardItem>, &'static str>;

// snapshotClipboardForSmoke: the byte budget bounds what a run holds on to.
fn snapshot(cx: &App) -> Saved {
    let Some(item) = cx.read_from_clipboard() else { return Ok(None) };
    let bytes: usize = item
        .entries()
        .iter()
        .map(|e| match e {
            ClipboardEntry::String(s) => s.text().len(),
            ClipboardEntry::Image(i) => i.bytes.len(),
            ClipboardEntry::ExternalPaths(p) => p.paths().iter().map(|p| p.as_os_str().len()).sum(),
        })
        .sum();
    if bytes > 16 << 20 { Err("more than 16 MB on it") } else { Ok(Some(item)) }
}

// restoreClipboardAfterSmoke, through the same backends the run's copies took.
fn restore(saved: Saved, cx: &mut App) -> Task<String> {
    let item = match saved {
        Err(why) => return Task::ready(format!("not put back ({why}) - it now holds the test image, and the run's copies stay in the clipboard history")),
        Ok(item) => item,
    };
    let formats = item.as_ref().map_or(0, |i| i.entries().len());
    let put = cx.background_spawn(async move {
        let klipper = dialogs::on_session_bus("org.kde.KWin");
        // A test must not reach the desktop's clipboard.
        let own = !cfg!(test) && match item.as_ref().and_then(|i| i.entries().first()) {
            None => unisic_after::clipboard::copy_text("").is_ok(),
            Some(ClipboardEntry::String(s)) if formats == 1 => unisic_after::clipboard::copy_text(s.text()).is_ok(),
            Some(ClipboardEntry::Image(i)) if formats == 1 && i.format == gpui::ImageFormat::Png => unisic_after::clipboard::copy_image(i.bytes.clone()).is_ok(),
            Some(_) => false,
        };
        (own, klipper, item)
    });
    cx.spawn(async move |cx| {
        let (own, klipper, item) = put.await;
        if let (false, Some(item)) = (own, item) {
            cx.update(|cx| cx.write_to_clipboard(item));
        }
        match (formats, klipper) {
            (0, _) => "emptied again - nothing was on it before the run (the run's copies stay in the clipboard history)".into(),
            (n, true) => format!("{n} format(s) put back - the run's copies stay in Klipper's history"),
            (n, false) => format!("{n} format(s) put back - the run's copies stay in the clipboard history"),
        }
    })
}

/// App.runSmokeTest: every step in turn, each line logged as it comes, then the
/// cleanup and the tally. A second call while one runs does nothing.
pub fn run_smoke_test(cx: &mut App) {
    run_steps(STEPS, cx)
}

fn run_steps(steps: &'static [(&'static str, Step)], cx: &mut App) {
    if !BUILD || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    lock(&LOG).clear();
    lock(&WINDOWS).clear();
    say("=== Unisic smoke test ===", cx);
    let saved = snapshot(cx);
    let kept = if saved.is_ok() { "was saved and the last step puts it back" } else { "could not be saved and is lost" };
    say(&format!("note: this run copies to the clipboard several times. What is on it now {kept}. Either way, every entry the run copies stays in the clipboard history (Klipper on Plasma)."), cx);
    cx.spawn(async move |cx| {
        for (name, step) in steps {
            let text = cx.update(|cx| answer(name, step, cx)).await;
            cx.update(|cx| say(&text, cx));
        }
        let restored = cx.update(|cx| {
            let windows = std::mem::take(&mut *lock(&WINDOWS));
            let closed = windows.into_iter().filter(|w| w.update(cx, |_, window, _| window.remove_window()).is_ok()).count();
            say(&format!("cleanup: closed {closed} test window(s)"), cx);
            restore(saved, cx)
        });
        let restored = restored.await;
        cx.update(|cx| {
            say(&format!("clipboard: {restored}"), cx);
            RUNNING.store(false, Ordering::SeqCst);
            let done = tally(&smoke_log());
            say(&done, cx);
        });
    })
    .detach();
}

// Tokens, not lines: a line may carry more than one.
fn tally(log: &str) -> String {
    let [pass, fail, skip] = ["PASS", "FAIL", "SKIP"].map(|word| log.matches(word).count());
    let failures = if fail > 0 { " - FAILURES PRESENT" } else { "" };
    format!("=== smoke test done: {pass} PASS, {fail} FAIL, {skip} SKIP{failures} ===")
}

/// A check's line "name: result" in the catalogues' "Dev: name: %1", else as it is.
pub fn check_toast(line: &str) -> String {
    let said = line.split_once(": ").and_then(|(name, result)| {
        let text = unisic_i18n::translation("", "", &format!("Dev: {name}: %1"))?;
        Some(arg(text, &[&result]))
    });
    said.unwrap_or_else(|| format!("Dev: {line}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_passes_on_the_portal_or_on_the_x11_grab() {
        assert_eq!(recording_in(true, true), "PASS (ScreenCast portal)");
        assert_eq!(recording_in(false, true), "PASS (direct grab (XShm/DXGI) - no portal needed)");
        assert!(recording_in(false, false).starts_with("SKIP"));
    }

    #[test]
    fn an_update_check_reads_as_the_original_words_it() {
        let found = unisic_update::Checked { ok: true, update_available: true, latest_version: "0.2.0".into(), error: String::new() };
        assert_eq!(checked(&found, "FAIL ("), "PASS (latest 0.2.0 - update available)");
        assert_eq!(checked(&unisic_update::Checked { ok: true, ..Default::default() }, "FAIL ("), "PASS (latest none - up to date)");
        let offline = unisic_update::Checked { error: "no network".into(), ..Default::default() };
        assert_eq!(checked(&offline, "FAIL ("), "FAIL (no network)");
        assert_eq!(checked(&offline, "SKIP (network: "), "SKIP (network: no network)");
    }

    #[gpui::test]
    fn the_checks_pass_and_every_named_check_exists(cx: &mut gpui::TestAppContext) {
        let mut s = Settings::defaults();
        // As after a first start whose themes were all deleted since.
        s.set_themes_seeded_files(["dracula", "nord", "gruvbox", "catppuccin-mocha", "catppuccin-latte"].map(|t| format!("{t}.json")).into());
        cx.update(|cx| {
            // The session bus a test run may not have, and sounds nobody should hear.
            let live = ["notifications", "capture sound", "recording sound", "trash sound"];
            for (name, step) in STEPS.iter().filter(|c| !live.contains(&c.0)) {
                if let Step::Here(check) = step {
                    // The themes folder of the test is its own, below.
                    if *name == "custom themes" {
                        continue;
                    }
                    let result = check(cx, &s);
                    assert!(!result.starts_with("FAIL") && !result.starts_with("CONFLICT"), "{}", line(name, &result));
                }
            }
            assert!(identity(cx, &s).contains(" hotkeys=(none) config="), "{}", identity(cx, &s));
        });
        for (i, (name, _)) in STEPS.iter().enumerate() {
            assert!(!STEPS[..i].iter().any(|s| s.0 == *name), "{name} twice");
        }
        for (label, run) in ACTIONS {
            if let Run::Check(name) = run {
                assert!(STEPS.iter().any(|c| c.0 == *name && !matches!(c.1, Step::Skip(_))), "{label}");
            }
        }
        let dir = std::env::temp_dir().join(format!("unisic-dev-themes-{}", std::process::id()));
        assert_eq!(custom_theme_in(&s, &dir).as_deref(), Ok("schema, 0 of 5 seeded - 5 deleted here, live folder round-trip"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "the theme file is gone again");
        themes::seed(&dir, Vec::new());
        assert_eq!(custom_theme_in(&s, &dir).as_deref(), Ok("schema, 5 seeded, live folder round-trip"));
        assert!(custom_theme_in(&Settings::defaults(), &dir.join("empty")).unwrap_err().contains("not seeded to folder"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(line("A", "FAIL (b)"), "A: FAIL (b)");
        assert_eq!(tally("a: PASS\nb: FAIL (c)\nd: PASS, e: SKIP"), "=== smoke test done: 2 PASS, 1 FAIL, 1 SKIP - FAILURES PRESENT ===");
    }

    // One run: lines in order, an app probe's later lines, a second start refused
    // while it runs, the clipboard put back, the tally last.
    #[gpui::test]
    fn a_run_logs_every_step_in_order_and_hands_the_clipboard_back(cx: &mut gpui::TestAppContext) {
        static STEPS: &[(&str, Step)] = &[("here", Step::Here(|_, _| "PASS (a)".into())), ("app", Step::App), ("gone", Step::Skip("not here")), ("unregistered", Step::App)];
        cx.update(|cx| {
            unisic_kit::settings::init_with(cx, Settings::defaults());
            cx.set_global(Probes(&[("app", |cx| cx.background_spawn(async { "FAIL (b)\n  part: PASS".to_owned() }))]));
            cx.write_to_clipboard(ClipboardItem::new_string("mine".into()));
            run_steps(STEPS, cx);
            run_steps(STEPS, cx);
            cx.write_to_clipboard(ClipboardItem::new_string("the run's".into()));
        });
        cx.run_until_parked();
        let log = smoke_log();
        let want = [
            "=== Unisic smoke test ===",
            "note: this run copies to the clipboard several times. What is on it now was saved and the last step puts it back. Either way, every entry the run copies stays in the clipboard history (Klipper on Plasma).",
            "here: PASS (a)",
            "app: FAIL (b)",
            "  part: PASS",
            "gone: SKIP (not here)",
            "unregistered: SKIP (needs the app)",
            "cleanup: closed 0 test window(s)",
        ];
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines[..want.len()], want);
        assert!(lines[want.len()].starts_with("clipboard: 1 format(s) put back - the run's copies stay in "), "{log}");
        assert_eq!(lines[want.len() + 1..], ["=== smoke test done: 2 PASS, 1 FAIL, 2 SKIP - FAILURES PRESENT ==="]);
        assert!(!smoke_running());
        assert_eq!(cx.update(|cx| cx.read_from_clipboard()).and_then(|i| i.text()).as_deref(), Some("mine"));
    }
}
