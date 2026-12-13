// The Developer pane's own parts (dev build only): what the desktop can do, the smoke
// test and the single actions. The rows themselves are DEVELOPER in lib.rs.

use std::sync::{Mutex, OnceLock, PoisonError};

use gpui::{App, ClipboardItem};
use unisic_settings::{Settings, filename, themes};
use unisic_shell::{Action, dialogs};

/// Whether the pane exists: App.devBuild.
pub const BUILD: bool = cfg!(debug_assertions);

/// The rows of "Developer", by the name their `Ctl::Cap` carries. Asked once.
pub fn capable(what: &str) -> bool {
    static CAPS: OnceLock<[bool; 5]> = OnceLock::new();
    let [notifications, layer_shell, border, kwin, portal] = *CAPS.get_or_init(|| {
        let globals = wayland_globals();
        let has = |name: &str| globals.as_ref().is_some_and(|g| g.iter().any(|i| i == name));
        let layer_shell = has("zwlr_layer_shell_v1");
        // capRecordBorder: layer-shell, an X11 session, KWin's fullscreen fallback or XWayland.
        let border = layer_shell || globals.is_none() || dialogs::on_session_bus("org.kde.KWin") || std::env::var_os("DISPLAY").is_some();
        [
            dialogs::on_session_bus("org.freedesktop.Notifications"),
            layer_shell,
            border,
            // shortcut: the global is offered; whether KWin grants it to this app shows only on a recording.
            has("zkde_screencast_unstable_v1"),
            cfg!(target_os = "linux") && dialogs::recording_available(),
        ]
    });
    match what {
        "notifications" => notifications,
        "layer-shell" => layer_shell,
        "record-border" => border,
        "kwin-record" => kwin,
        "screencast-portal" => portal,
        // "x11-capture" and "video-preview": this build has no XShm or DXGI frame source
        // and no video preview in a trim editor.
        _ => false,
    }
}

// The interfaces the compositor offers; None when this is not a Wayland session.
#[cfg(target_os = "linux")]
fn wayland_globals() -> Option<Vec<String>> {
    use wayland_client::{
        Connection, Dispatch, QueueHandle,
        globals::{GlobalListContents, registry_queue_init},
        protocol::wl_registry::{Event, WlRegistry},
    };
    struct Nothing;
    impl Dispatch<WlRegistry, GlobalListContents> for Nothing {
        fn event(_: &mut Self, _: &WlRegistry, _: Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }
    let conn = Connection::connect_to_env().ok()?;
    let (globals, _) = registry_queue_init::<Nothing>(&conn).ok()?;
    Some(globals.contents().with_list(|list| list.iter().map(|g| g.interface.clone()).collect()))
}

#[cfg(not(target_os = "linux"))]
fn wayland_globals() -> Option<Vec<String>> {
    None
}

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
    ("Native hotkeys probe", Run::Off),
    ("Test notification", Run::Off),
    ("Card preview (3 s)", Run::Off),
    ("Notification action order", Run::Off),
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
    ("Verify hotkey binds", Run::Off),
    ("Alternate hotkeys", Run::Off),
    ("Desktop shortcuts (bind commands)", Run::Off),
    ("Upload test image", Run::Off),
    ("Server test upload", Run::Off),
    ("S3 signing", Run::Off),
    ("Settings round-trip", Run::Check("Settings round-trip")),
    ("Install channel", Run::Off),
    ("Record page mode", Run::Off),
    ("Tray menu entries", Run::Off),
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
    ("Failure Chain", Run::Off),
    ("curl destination", Run::Off),
    ("Template variables", Run::Check("Template variables")),
    ("Still GIF", Run::Off),
    ("Image conversion", Run::Off),
    ("Notification drag payload", Run::Off),
    ("OCR region", Run::Act(Action::OcrRegion)),
    ("Capture sound", Run::Off),
    ("Recording sound", Run::Off),
    ("Record start sound", Run::Off),
    ("Trash sound", Run::Off),
    ("Text render", Run::Off),
    ("Keystroke badge", Run::Off),
    ("Custom theme", Run::Check("Custom theme")),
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
    ("Diagnostic log", Run::Check("Diagnostic log")),
    ("Log viewer", Run::Log),
    ("Crash report", Run::Off),
    ("Dependency report", Run::Check("Dependency report")),
    ("System check dialog", Run::SystemCheck),
    ("Do not disturb", Run::Off),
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
];

/// Whether the button can do anything here.
pub fn enabled(run: Run, cx: &App) -> bool {
    match run {
        Run::Act(action) => unisic_shell::supports(action, cx),
        Run::Off => false,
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
            cx.write_to_clipboard(ClipboardItem::new_string(dialogs::diagnostics_text()));
            unisic_shell::toast("Diagnostics copied", cx);
        }
        Run::Check(name) => {
            let check = CHECKS.iter().find(|c| c.0 == name).expect("a name from CHECKS");
            let result = check.1(unisic_kit::settings::get(cx));
            unisic_shell::toast(line(check.0, result), cx);
        }
        Run::Off => {}
    }
}

type Check = fn(&Settings) -> Result<String, String>;

// shortcut: the smoke test covers the checks that need no screen, portal or network;
// each subsystem adds its own here as it gets one.
const CHECKS: &[(&str, Check)] = &[
    ("Settings round-trip", settings_round_trip),
    ("Template variables", template_variables),
    ("Custom theme", custom_theme),
    ("Diagnostic log", diagnostic_log),
    ("Dependency report", dependency_report),
];

fn line(name: &str, result: Result<String, String>) -> String {
    match result {
        Ok(what) => format!("PASS {name}: {what}"),
        Err(why) => format!("FAIL {name}: {why}"),
    }
}

// An export read back by settings that start empty gives the same export.
fn settings_round_trip(s: &Settings) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("unisic-gpui-smoke-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = (|| {
        let first = s.export(&dir.join("first.json"))?;
        let mut fresh = Settings::open(dir.join("settings.json"));
        let imported = fresh.import(&first)?;
        let second = fresh.export(&dir.join("second.json"))?;
        let read = |p: &std::path::Path| std::fs::read_to_string(p).map_err(|e| e.to_string());
        if !imported.skipped.is_empty() {
            return Err(format!("skipped {}", imported.skipped.join(", ")));
        }
        // The one value an import may change: it disarms a command it brought in.
        if read(&first)? != read(&second)? && !imported.action_disarmed {
            return Err("the second export differs from the first".into());
        }
        Ok(format!("{} settings", imported.applied))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn template_variables(_: &Settings) -> Result<String, String> {
    let now = jiff::Zoned::now();
    let name = filename::expand("Shot_%date%_%time%_%i%", 7, &now);
    if name.contains('%') || name.contains(['/', '\\']) || !name.starts_with("Shot_") {
        return Err(format!("\"{name}\""));
    }
    Ok(name)
}

fn custom_theme(s: &Settings) -> Result<String, String> {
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

fn diagnostic_log(_: &Settings) -> Result<String, String> {
    let before = unisic_log::revision();
    unisic_log::info("smoke test: token=smoke-secret-12345");
    let tail = unisic_log::recent(1);
    if unisic_log::revision() == before || tail.contains("smoke-secret-12345") || !tail.contains("<redacted>") {
        return Err(format!("\"{tail}\""));
    }
    Ok(format!("{} lines kept", unisic_log::buffered()))
}

fn dependency_report(_: &Settings) -> Result<String, String> {
    let text = dialogs::diagnostics_text();
    if !text.contains("[Desktop]") {
        return Err("no [Desktop] section".into());
    }
    Ok(format!("{} lines", text.lines().count()))
}

static LOG: Mutex<String> = Mutex::new(String::new());

/// App.smokeTestLog: what the last smoke test wrote, "" before the first.
pub fn smoke_log() -> String {
    LOG.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// App.runSmokeTest: every check, its line in the log, and the tally as a toast.
pub fn run_smoke_test(cx: &mut App) {
    let s = unisic_kit::settings::get(cx);
    let results: Vec<_> = CHECKS.iter().map(|(name, check)| (name, check(s))).collect();
    let failed = results.iter().filter(|r| r.1.is_err()).count();
    let mut log: Vec<String> = results.into_iter().map(|(name, result)| line(name, result)).collect();
    let tally = format!("Smoke test: {} passed, {failed} failed", log.len() - failed);
    log.push(tally.clone());
    *LOG.lock().unwrap_or_else(PoisonError::into_inner) = log.join("\n");
    unisic_shell::toast(tally, cx);
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checks_pass_and_every_named_check_exists() {
        let mut s = Settings::defaults();
        // As after a first start whose themes were all deleted since.
        s.set_themes_seeded_files(["dracula", "nord", "gruvbox", "catppuccin-mocha", "catppuccin-latte"].map(|t| format!("{t}.json")).into());
        for (name, check) in CHECKS {
            assert!(check(&s).is_ok(), "{}", line(name, check(&s)));
        }
        for (label, run) in ACTIONS {
            if let Run::Check(name) = run {
                assert!(CHECKS.iter().any(|c| c.0 == *name), "{label}");
            }
        }
        assert_eq!(line("A", Err("b".into())), "FAIL A: b");
    }
}
