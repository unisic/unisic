// The Developer pane's own parts (dev build only): what the desktop can do, the smoke
// test and the single actions. The rows themselves are DEVELOPER in lib.rs.

use std::sync::{Mutex, PoisonError};

use gpui::{App, AppContext, ClipboardItem};
use unisic_settings::{Settings, Value, filename, themes};
use unisic_shell::{Action, dialogs};

/// Whether the pane exists: App.devBuild.
pub const BUILD: bool = cfg!(debug_assertions);

pub use unisic_shell::dialogs::capable;

/// What a button of "Run a single action" does.
#[derive(Clone, Copy)]
pub enum Run {
    /// One of the shell's actions; the button is off while the build cannot run it.
    Act(Action),
    Welcome,
    Log,
    SystemCheck,
    Diagnostics,
    /// One check of the smoke test, by its name in CHECKS.
    Check(&'static str),
    /// Plays the cue of this sound setting ("" for the fixed trash sound).
    Sound(&'static str),
    DoNotDisturb,
    CrashReport,
    Autostart,
    /// One of page_capture::card::dev's card checks.
    Card(&'static str),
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
    ("Capture first monitor by name", Run::Act(Action::CaptureMonitor)),
    ("Re-capture last region", Run::Act(Action::Recapture)),
    ("Rec GIF (screen)", Run::Act(Action::GifScreen)),
    ("Rec GIF (region)", Run::Act(Action::RecordGif)),
    ("Rec MP4 (screen)", Run::Act(Action::RecordScreen)),
    ("Rec MP4 (region)", Run::Act(Action::RecordVideo)),
    ("Rec MP4 (window)", Run::Act(Action::RecordWindow)),
    ("Stop recording", Run::Act(Action::StopRecording)),
    ("Record border (4 s)", Run::Off),
    ("KWin native record probe", Run::Off),
    ("X11 record grab", Run::Off),
    ("Native hotkeys probe", Run::Check("native hotkeys (x11)")),
    ("Test notification", Run::Card("notification")),
    ("Card preview (3 s)", Run::Card("preview")),
    ("Notification action order", Run::Card("order")),
    ("Open editor", Run::Off),
    ("Editor zoom", Run::Off),
    ("Editor layouts", Run::Off),
    ("Editor chrome", Run::Off),
    ("Shape groups", Run::Off),
    ("Shape menu", Run::Off),
    ("Sticker library", Run::Off),
    ("Auto-redact review", Run::Off),
    ("Leave filename field", Run::Off),
    ("Capture page layout", Run::Off),
    ("Header search", Run::Off),
    ("Tool shortcuts (editor)", Run::Off),
    ("Tool shortcuts (overlay)", Run::Act(Action::CaptureRegion)),
    ("Edit from history", Run::Off),
    ("Open a file…", Run::Act(Action::EditImage)),
    ("Drop import routing", Run::Off),
    ("Paste import (Ctrl+V)", Run::Off),
    ("Verify hotkey binds", Run::Check("hotkey binds")),
    ("Alternate hotkeys", Run::Off),
    ("Desktop shortcuts (bind commands)", Run::Check("desktop shortcuts")),
    ("Upload test image", Run::Off),
    ("Server test upload", Run::Off),
    ("S3 signing", Run::Off),
    ("Settings round-trip", Run::Check("settings round-trip")),
    ("Install channel", Run::Off),
    ("Record page mode", Run::Off),
    ("Tray menu entries", Run::Check("tray menu entries")),
    ("Copy last capture", Run::Off),
    ("Copy recording file", Run::Off),
    ("Klipper clipboard history", Run::Off),
    ("Show capture in folder", Run::Off),
    ("Open preview window", Run::Off),
    ("Pin preview from history", Run::Off),
    ("Move preview to the next screen", Run::Off),
    ("Add history entry", Run::Off),
    ("Add starred history entry", Run::Off),
    ("History drag payload", Run::Off),
    ("History search + filters", Run::Off),
    ("Screenshot statistics", Run::Off),
    ("Export ZIP", Run::Off),
    ("Imgur Client-ID guard", Run::Off),
    ("vgy.me support", Run::Off),
    ("Failure Chain", Run::Check("Failure Chain")),
    ("curl destination", Run::Off),
    ("Template variables", Run::Check("template variables")),
    ("Still GIF", Run::Off),
    ("Image conversion", Run::Off),
    ("Notification drag payload", Run::Card("drag")),
    ("OCR region", Run::Act(Action::OcrRegion)),
    ("Capture sound", Run::Sound("captureSound")),
    ("Recording sound", Run::Sound("recordingSound")),
    ("Record start sound", Run::Sound("recordStartSound")),
    ("Trash sound", Run::Sound("")),
    ("Text render", Run::Off),
    ("Keystroke badge", Run::Off),
    ("Custom theme", Run::Check("custom themes")),
    ("Paste clipboard", Run::Off),
    ("Capture delay", Run::Off),
    ("Copy as", Run::Off),
    ("Watermark", Run::Off),
    ("Watermark preview", Run::Off),
    ("Callout", Run::Off),
    ("Shift snap", Run::Off),
    ("Pen line click", Run::Off),
    ("QR preview", Run::Off),
    ("QR of text", Run::Off),
    ("Share sources", Run::Off),
    ("Link shortener", Run::Off),
    ("Print", Run::Off),
    ("Trash after upload", Run::Off),
    ("Background removal", Run::Off),
    ("Watched folder", Run::Off),
    ("Copy diagnostics", Run::Diagnostics),
    ("Diagnostic log", Run::Check("diagnostic log")),
    ("Log viewer", Run::Log),
    ("Crash report", Run::CrashReport),
    ("Dependency report", Run::Check("dependency report")),
    ("System check dialog", Run::SystemCheck),
    ("Do not disturb", Run::DoNotDisturb),
    ("Hide while capturing", Run::Off),
    ("External action", Run::Off),
    ("External action timeout", Run::Off),
    ("Task preset", Run::Off),
    ("CLI output", Run::Off),
    ("Scrolling stitch", Run::Off),
    ("Scrolling hand-off", Run::Off),
    ("Measure", Run::Off),
    ("Hardware encoder", Run::Off),
    ("Freeze recorder (watchdog)", Run::Off),
    ("Per-app audio", Run::Off),
    ("Instant replay", Run::Off),
    ("Trim recording", Run::Off),
    ("Trim cut (exact + lossless)", Run::Off),
    ("Recording pause excise", Run::Off),
    ("Video quality scale", Run::Off),
    ("Separate audio tracks", Run::Off),
    ("Audio input devices", Run::Off),
    ("Live audio capture", Run::Off),
    ("Trim audio edit", Run::Off),
    ("Screenshot cursor", Run::Off),
    ("Shape edit", Run::Off),
    ("Magnifier", Run::Off),
    ("Spotlight", Run::Off),
    ("Rotate and resize", Run::Off),
    ("Cut out a strip", Run::Off),
    ("Stickers", Run::Off),
    ("Eyedropper", Run::Off),
    ("Pixel loupe", Run::Off),
    ("Capture on release", Run::Off),
    ("Overlay mode badge", Run::Off),
    ("Overlay preview", Run::Off),
    ("OCR boxes", Run::Off),
    ("OCR highlight + redact", Run::Off),
    ("Auto-redact", Run::Off),
    ("Style presets", Run::Off),
    ("Cursor overlay", Run::Off),
    ("OCR auto language", Run::Off),
    ("OCR engine", Run::Off),
    ("Language", Run::Off),
    ("Update check", Run::Off),
    ("Simulate update", Run::Off),
    ("Auto-restart gate", Run::Off),
    ("Installer update (dry-run)", Run::Off),
    ("Staged update (dry-run)", Run::Off),
    ("Filename + save routing", Run::Off),
    ("Save-as dialog", Run::Off),
    ("Active window geometry", Run::Off),
    ("Game picture (SteamGridDB)", Run::Off),
    ("Game picture (Wikipedia)", Run::Off),
    ("Record countdown", Run::Off),
    ("Full-screen countdown", Run::Off),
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
            unisic_shell::toast("Diagnostics copied", cx);
        }
        Run::Check(name) => {
            let check = CHECKS.iter().find(|c| c.0 == name).expect("a name from CHECKS");
            let result = check.1(cx, unisic_kit::settings::get(cx));
            unisic_shell::toast(format!("Dev: {}", line(check.0, &result)), cx);
        }
        Run::Sound(setting) => {
            use unisic_shell::sound;
            let said = match setting {
                "captureSound" => "capture sound",
                "recordingSound" => "recording sound",
                "recordStartSound" => "record-start sound",
                _ => {
                    sound::trash(cx);
                    return unisic_shell::toast("Dev: played the fixed trash sound", cx);
                }
            };
            sound::preview(setting, cx);
            unisic_shell::toast(format!("Dev: played {said} '{}'", unisic_kit::settings::text(cx, setting)), cx);
        }
        Run::DoNotDisturb if !unisic_shell::notify::can_hold() => {
            unisic_shell::toast("Dev: do not disturb: unsupported on this desktop", cx);
        }
        Run::DoNotDisturb => {
            let held = cx.background_spawn(async { unisic_shell::notify::hold_briefly() });
            cx.spawn(async move |cx| {
                let word = if held.await { "PASS" } else { "FAIL" };
                cx.update(|cx| unisic_shell::toast(format!("Dev: do not disturb: {word}"), cx));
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
            unisic_shell::toast(if ok { "Dev: crash report renders - opened it in the file manager" } else { "Dev: crash report is malformed" }, cx);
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
        Run::Off => {}
    }
}

/// One line of the smoke test: "PASS (…)", "SKIP (…)" or "FAIL (…)", or a plain fact.
type Check = fn(&App, &Settings) -> String;

// shortcut: the original's offline lines and the ones that only read the desktop; the
// steps that capture, record, open windows or upload wait for those parts' own checks.
const CHECKS: &[(&str, Check)] = &[
    ("build", |_, _| "dev".into()),
    ("identity", identity),
    ("recording", recording),
    ("KWin native record", kwin_record),
    ("notifications", notifications),
    ("show in folder", |_, _| show_in_folder()),
    ("tray", tray),
    ("hotkeys", hotkeys),
    ("hotkey binds", hotkey_binds),
    ("native hotkeys (x11)", |cx, _| native_hotkeys(cx)),
    ("desktop shortcuts", |cx, _| unisic_shell::binder::check(cx)),
    ("OCR language data", ocr_data),
    ("Failure Chain", failure_chain),
    ("template variables", template_variables),
    ("diagnostics", diagnostics),
    ("dependency report", dependency_report),
    ("log viewer feed", log_viewer_feed),
    ("diagnostic log", diagnostic_log),
    ("log file", log_file),
    ("crash report", crash_report),
    ("welcome screen", welcome_screen),
    ("capture sound", |cx, s| unisic_shell::sound::check(&s.capture_sound(), cx)),
    ("recording sound", |cx, s| unisic_shell::sound::check(&s.recording_sound(), cx)),
    ("trash sound", |cx, _| unisic_shell::sound::check("trash", cx).replace("played 'trash', bundled", "played fixed 'trash' cue")),
    ("custom themes", custom_theme),
    ("tray menu entries", |cx, _| unisic_shell::tray::menu_check(cx.displays().len())),
    ("settings round-trip", settings_round_trip),
    ("filename", filename),
    ("record countdown", |_, s| {
        let (sound, volume, ask) = (s.record_start_sound(), s.sound_volume(), on(s.ask_where_to_save()));
        format!("{}s; start sound: {sound}; sound volume: {volume} %; ask-where-to-save: {ask}", s.record_countdown_sec())
    }),
    ("update channel", |_, s| format!("{}; autostart: {}", s.update_channel(), if unisic_shell::autostart::enabled(s) { "enabled" } else { "disabled" })),
];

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

fn recording(_: &App, _: &Settings) -> String {
    if dialogs::capable("screencast-portal") { "PASS (ScreenCast portal)".into() } else { "SKIP (no ScreenCast portal backend on this desktop)".into() }
}

fn kwin_record(_: &App, _: &Settings) -> String {
    if capable("kwin-record") { "PASS (zkde_screencast offered - no portal dialog)".into() } else { "SKIP (not KWin, or the compositor does not offer it)".into() }
}

fn notifications(_: &App, _: &Settings) -> String {
    let (native, card) = (capable("notifications"), capable("layer-shell"));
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

// The conflict marks the rows show: every key the desktop refused or gave to another.
fn hotkey_binds(cx: &App, _: &Settings) -> String {
    let Some(shell) = cx.try_global::<unisic_shell::Shell>().filter(|s| s.hotkeys.backend != unisic_shell::hotkeys::Backend::None) else {
        return "SKIP (no hotkey backend)".into();
    };
    match shell.hotkeys.conflicts.len() {
        0 => format!("PASS ({} actions bound)", shell.hotkeys.bindings.values().filter(|b| !b.is_empty()).count()),
        n => format!("CONFLICT {n} (key owned by another component)"),
    }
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

// The pure half of uploadChainCheck; its live chain over two scratch servers would
// write them into the user's own list.
fn failure_chain(_: &App, _: &Settings) -> String {
    let order: Vec<String> = ["a", "b", "c"].map(String::from).into();
    let chain = unisic_upload::upload_chain;
    let mut fails = Vec::new();
    if chain("b", &order, &order, true) != ["b", "a", "c"] {
        fails.push("per-hotkey server first, then the list");
    }
    if chain("gone", &order, &["c".to_owned()], true) != ["a", "c"] {
        fails.push("unknown hotkey server or a server that needs setup");
    }
    if chain("", &order, &order, false) != ["a"] {
        fails.push("chain switched off");
    }
    if !chain("", &[], &[], true).is_empty() {
        fails.push("no servers");
    }
    pass(fails.is_empty(), "order, fall-through, off, empty".into(), &fails.join(", "))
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

fn template_variables(_: &App, _: &Settings) -> String {
    let now = jiff::Zoned::now();
    let name = filename::expand("Shot_%date%_%time%_%i%", 7, &now);
    let ok = !name.contains('%') && !name.contains(['/', '\\']) && name.starts_with("Shot_");
    pass(ok, name.clone(), &format!("\"{name}\""))
}

fn custom_theme(_: &App, s: &Settings) -> String {
    custom_theme_in(s).map_or_else(|why| format!("FAIL ({why})"), |what| format!("PASS ({what})"))
}

fn custom_theme_in(s: &Settings) -> Result<String, String> {
    let list = themes::list();
    if themes::parse("{}", "smoke").is_ok() {
        return Err("a file with no colors was taken as a theme".into());
    }
    // A bundled theme the user deleted stays deleted; one never given is the failure.
    for stem in ["dracula", "nord", "gruvbox", "catppuccin-mocha", "catppuccin-latte"] {
        let listed = list.iter().any(|(id, _)| *id == format!("custom:{stem}"));
        if !listed && !s.themes_seeded_files().contains(&format!("{stem}.json")) {
            return Err(format!("bundled theme {stem} not seeded to the folder"));
        }
    }
    Ok(format!("{} themes", list.len()))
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

/// App.smokeTestLog: what the last smoke test wrote, "" before the first.
pub fn smoke_log() -> String {
    LOG.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// App.runSmokeTest: every check, its line in the log, and the tally as a toast.
pub fn run_smoke_test(cx: &mut App) {
    let s = unisic_kit::settings::get(cx);
    let mut log = vec!["=== Unisic smoke test ===".to_owned()];
    log.extend(CHECKS.iter().map(|(name, check)| line(name, &check(cx, s))));
    log.push(tally(&log.join("\n")));
    for l in &log {
        unisic_log::info(&format!("[smoke] {l}"));
    }
    *LOG.lock().unwrap_or_else(PoisonError::into_inner) = log.join("\n");
    cx.refresh_windows();
}

// Tokens, not lines: a line may carry more than one.
fn tally(log: &str) -> String {
    let [pass, fail, skip] = ["PASS", "FAIL", "SKIP"].map(|word| log.matches(word).count());
    let failures = if fail > 0 { " - FAILURES PRESENT" } else { "" };
    format!("=== smoke test done: {pass} PASS, {fail} FAIL, {skip} SKIP{failures} ===")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn the_checks_pass_and_every_named_check_exists(cx: &mut gpui::TestAppContext) {
        let mut s = Settings::defaults();
        // As after a first start whose themes were all deleted since.
        s.set_themes_seeded_files(["dracula", "nord", "gruvbox", "catppuccin-mocha", "catppuccin-latte"].map(|t| format!("{t}.json")).into());
        cx.update(|cx| {
            // The session bus a test run may not have, and sounds nobody should hear.
            let live = ["notifications", "capture sound", "recording sound", "trash sound"];
            for (name, check) in CHECKS.iter().filter(|c| !live.contains(&c.0)) {
                let result = check(cx, &s);
                assert!(!result.starts_with("FAIL") && !result.starts_with("CONFLICT"), "{}", line(name, &result));
            }
            assert!(identity(cx, &s).contains(" hotkeys=(none) config="), "{}", identity(cx, &s));
        });
        for (label, run) in ACTIONS {
            if let Run::Check(name) = run {
                assert!(CHECKS.iter().any(|c| c.0 == *name), "{label}");
            }
        }
        assert_eq!(line("A", "FAIL (b)"), "A: FAIL (b)");
        assert_eq!(tally("a: PASS\nb: FAIL (c)\nd: PASS, e: SKIP"), "=== smoke test done: 2 PASS, 1 FAIL, 1 SKIP - FAILURES PRESENT ===");
    }
}
