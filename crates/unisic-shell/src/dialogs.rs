// The System check dialog, after USystemCheck.qml and AppContext::dependencyReport, and
// the Ctrl+/ list after UShortcutsHelp.qml. The Welcome tour's body is in welcome.rs, the
// activity log's in logview.rs and the release notes' in notes.rs; all share the overlay
// and its keys.

use unisic_i18n::{arg, tr, trc};
use std::sync::OnceLock;

use gpui::{AnyElement, App, ClipboardItem, ClipboardKind, KeyDownEvent, MouseButton, Window, div, prelude::*, px};
use unisic_kit::kit::{Variant, button, icon};
use unisic_kit::theme::*;

use crate::Shell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    SystemCheck,
    Welcome,
    /// ULogViewer: General > Activity log > View log.
    Log,
    /// UPatchNotes: a click on the version.
    Notes,
    /// UShortcutsHelp: Ctrl+/ in the main window.
    Shortcuts,
}

/// Main.qml's shortcutsHelp model; keep it in step with the window's key bindings.
pub const SHORTCUTS: [(&[&str], &str); 8] = [
    (&[unisic_kit::kit::CMD, "/"], "Show / hide this list"),
    (&[unisic_kit::kit::CMD, "W"], "Hide window to tray"),
    (&[unisic_kit::kit::CMD, "Q"], "Quit Unisic"),
    (&["F11"], "Toggle full screen"),
    (&[unisic_kit::kit::CMD, "V"], "Paste an image into the editor"),
    (&[unisic_kit::kit::CMD, ","], "Open Settings"),
    (&[unisic_kit::kit::CMD, "K"], "Search actions, settings and captures"),
    (&[unisic_kit::kit::CMD, "1"], "Jump to a page (Ctrl+1 \u{2026} Ctrl+7)"),
];

/// Ctrl+/: opens the list, or closes it when it is the open dialog. Another dialog
/// stays as it is: there is one dialog at a time here.
pub fn toggle_shortcuts(cx: &mut App) {
    match cx.try_global::<Shell>().map(|s| s.dialog) {
        Some(None) => show(Dialog::Shortcuts, cx),
        Some(Some(Dialog::Shortcuts)) => close(cx),
        _ => {}
    }
}

// RuntimeTools::required. No QtMultimedia row: there is no Qt here to miss.
#[cfg(not(any(windows, target_os = "macos")))]
const TOOLS: &[(&str, &[&str])] = &[
    ("ffmpeg / ffprobe", &["ffmpeg", "ffprobe"]),
    ("wl-clipboard", &["wl-copy"]),
    ("curl", &["curl"]),
    ("zip", &["zip"]),
    ("grim", &["grim"]),
    ("PipeWire tools", &["pw-record", "pw-dump", "pw-play"]),
];
// RuntimeTools_win.cpp: curl comes in System32, ffmpeg beside the exe
// (packaging/windows/ffmpeg.sh); the rest goes through the system's own APIs.
#[cfg(windows)]
const TOOLS: &[(&str, &[&str])] = &[("ffmpeg / ffprobe", &["ffmpeg", "ffprobe"]), ("curl", &["curl"])];
// macOS: ffmpeg beside the binary in the app bundle, else Homebrew's; screencapture, curl
// and zip come with the system.
#[cfg(target_os = "macos")]
const TOOLS: &[(&str, &[&str])] = &[("ffmpeg / ffprobe", &["ffmpeg", "ffprobe"]), ("curl", &["curl"]), ("zip", &["zip"])];

fn find(name: &str, path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path).map(|dir| dir.join(&file)).find(|p| p.is_file())
}

/// (label, ok, detail) per tool group.
pub fn report(path: &std::ffi::OsStr) -> Vec<(&'static str, bool, String)> {
    let row = |(label, tools): (&'static str, &[&str])| {
        let missing: Vec<&str> = tools.iter().copied().filter(|t| find(t, path).is_none()).collect();
        let detail = if missing.is_empty() { tr("Found.").into() } else { arg(tr("Missing from this install: %1."), &[&missing.join(", ")]) };
        (label, missing.is_empty(), detail)
    };
    let mut rows: Vec<_> = TOOLS.iter().copied().map(row).collect();
    // Windows and the Flatpak run PaddleOCR only, from the bundle, and macOS Vision, part of the
    // system: a missing Tesseract pack is no gap there.
    if cfg!(any(windows, target_os = "macos")) || std::env::var_os("FLATPAK_ID").is_some() {
        return rows;
    }
    let packs = tessdata();
    let langs = packs.iter().any(|p| p != "osd" && p != "equ");
    rows.push((
        tr("OCR language pack"),
        langs,
        if langs { tr("Found - text recognition (OCR) is ready.") } else { tr("Missing. OCR is built in but no Tesseract language pack is installed. Install one, e.g. \"tesseract-langpack-eng\".") }.into(),
    ));
    if langs {
        let osd = packs.iter().any(|p| p == "osd");
        rows.push((
            tr("OCR auto-language (osd)"),
            osd,
            if osd { tr("Found - OCR detects the script of each capture automatically.") } else { tr("Missing from this install. The Tesseract \"osd\" pack is required for OCR script detection.") }.into(),
        ));
    }
    rows
}

/// Installed Tesseract packs by name.
// shortcut: looks in the usual tessdata folders instead of asking Tesseract, which is
// not linked here; ask the OCR engine once it is ported.
pub fn tessdata() -> Vec<String> {
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("TESSDATA_PREFIX").into_iter().map(Into::into).collect();
    dirs.extend(["/usr/share/tesseract/tessdata", "/usr/share/tessdata", "/usr/local/share/tessdata", "/opt/homebrew/share/tessdata"].map(Into::into));
    if let Ok(versions) = std::fs::read_dir("/usr/share/tesseract-ocr") {
        dirs.extend(versions.flatten().map(|v| v.path().join("tessdata")));
    }
    let files = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|d| d.flatten());
    files.filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".traineddata")?.to_owned())).collect()
}

/// AppContext::systemDiagnostics. Plain English keys on purpose: it is pasted into bug
/// reports. No Qt line. `blur` is what Better Blur does to us when KWin is on the bus,
/// `cursor` whether a screenshot draws the pointer in and whether a recording gets it
/// apart from the picture.
fn diagnostics(path: &std::ffi::OsStr, backend: &str, config: &std::path::Path, blur: Option<&str>, cursor: [bool; 2]) -> String {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "(unset)".into());
    let yn = |b: bool| if b { "yes" } else { "no" };
    let mut out = format!("Unisic {} (build {})\n", env!("CARGO_PKG_VERSION"), crate::notes::build_number());
    if let Some(date) = crate::notes::build_date() {
        out += &format!("Build date: {date}\n");
    }
    out += &format!("App id: {}  ·  config: {}\n", crate::APP_ID, config.display());
    out += &format!(
        "\n[Desktop]\nXDG_CURRENT_DESKTOP: {}\nXDG_SESSION_TYPE: {}\nWayland display: {}\nKWin on bus: {}\n",
        env("XDG_CURRENT_DESKTOP"),
        env("XDG_SESSION_TYPE"),
        if std::env::var_os("WAYLAND_DISPLAY").is_some() { "yes" } else { "(none)" },
        yn(blur.is_some()),
    );
    if let Some(blur) = blur {
        out += &format!("Force blur (Better Blur): {blur}\n");
    }
    let card = capable("custom-card");
    let why_no_card = if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        " (no layer-shell on X11 and no X display for the helper)"
    } else if env("XDG_CURRENT_DESKTOP").to_lowercase().contains("cosmic") {
        " (layer-shell disabled on COSMIC (compositor bug))"
    } else {
        " (compositor does not offer wlr-layer-shell)"
    };
    out += "\n[Capabilities]\n";
    out += &format!("Recording (ScreenCast): {}\n", yn(recording_available()));
    out += &format!("ScreenCast portal backend: {}\n", yn(capable("screencast-portal")));
    out += &format!("KWin-native screencast: {}\n", yn(capable("kwin-record")));
    out += &format!("Direct capture (XShm/DXGI): {}\n", yn(capable("x11-capture")));
    out += &format!("Native notifications: {}\n", yn(capable("notifications")));
    out += &format!("Custom notification card: {}{}\n", yn(card), if card { "" } else { why_no_card });
    out += &format!("Record region frame: {}\n", yn(capable("record-border")));
    out += &format!("Screenshot cursor: {}\n", yn(cursor[0]));
    out += &format!("Cursor metadata: {}\n", yn(cursor[1]));
    out += &format!("Video playback: {}\n", yn(find("ffmpeg", path).is_some()));
    out += &format!("Do not disturb: {}\n", yn(crate::notify::can_hold()));
    out += &format!("Input device access (click/key overlays): {}\n", yn(input_readable()));
    out += &format!("Global hotkey backend: {backend}\n");
    out += "\n[External tools]\n";
    for tool in TOOLS.iter().flat_map(|(_, tools)| tools.iter()) {
        let at = find(tool, path).map_or("MISSING".into(), |p| p.display().to_string());
        out += &format!("{tool}: {at}\n");
        if *tool == "ffmpeg" && let Some(version) = find(tool, path).and_then(|exe| first_line(&exe)) {
            out += &format!("  {version}\n");
        }
    }
    let packs = tessdata();
    let mut langs: Vec<&str> = Vec::new();
    for pack in packs.iter().map(String::as_str).filter(|p| *p != "osd" && *p != "equ") {
        if !langs.contains(&pack) {
            langs.push(pack);
        }
    }
    // Tesseract weights the first language most; English is the safe primary.
    langs.sort_by_key(|l| *l != "eng");
    out += &format!("Tesseract langpacks: {}\n", if langs.is_empty() { "(none installed)".into() } else { langs.join("+") });
    out += &format!("OCR script-detect (osd): {}\n", yn(packs.iter().any(|p| p == "osd")));
    let file = unisic_log::file_path().map_or("(memory only)".into(), |p| p.display().to_string());
    let previous = match unisic_log::previous_run() {
        unisic_log::PreviousRun::Crashed { signal, .. } => &format!("crashed ({signal})"),
        unisic_log::PreviousRun::Clean => "clean exit",
        unisic_log::PreviousRun::Killed => "ended without a clean exit (kill/OOM/power)",
        unisic_log::PreviousRun::Unknown => "unknown (no earlier log)",
    };
    out += &format!("\n[Log]\nFile: {file}\nBuffered lines: {}\nPrevious run: {previous}\n", unisic_log::buffered());
    let tail = unisic_log::previous_tail(40);
    if !tail.is_empty() {
        out += &format!("{PREVIOUS_LOG}{tail}\n");
    }
    out
}

/// Starts the last part of the diagnostics.
pub(crate) const PREVIOUS_LOG: &str = "\n[Previous run log, last lines]\n";

// ffmpegVersionLine: "ffmpeg version 7.1 ...", or None when it fails or takes over 1.5 s.
fn first_line(exe: &std::path::Path) -> Option<String> {
    let mut command = std::process::Command::new(exe);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command
        .arg("-version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let start = std::time::Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > std::time::Duration::from_millis(1500) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let out = child.wait_with_output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().next().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty())
}

/// What "Copy diagnostics" puts on the clipboard. Without the app (a smoke check) the
/// hotkey backend reads "(none)".
pub fn diagnostics_text(cx: Option<&App>) -> String {
    gather_diagnostics(cx)()
}

/// "Copy diagnostics" and, `with_log`, "Copy with log": gathered off the app's thread,
/// then put on the clipboard and said in a toast.
pub fn copy_diagnostics(with_log: bool, cx: &mut App) {
    let gather = gather_diagnostics(Some(cx));
    cx.spawn(async move |cx| {
        let text = cx.background_spawn(async move { if with_log { crate::logview::with_log(gather()) } else { gather() } }).await;
        cx.update(|cx| {
            cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(text));
            crate::toast(if with_log { tr("Diagnostics and log copied") } else { tr("Diagnostics copied") }, cx);
        });
    })
    .detach();
}

/// `diagnostics_text` as the part that asks the bus and ffmpeg, to run off the app's
/// thread: only what needs the app is read here.
pub(crate) fn gather_diagnostics(cx: Option<&App>) -> impl FnOnce() -> String + Send + 'static {
    let backend = cx.map_or("(none)", crate::hotkeys::backend_name);
    let config = cx.map_or_else(|| unisic_settings::config_dir().join("unisic.conf"), |cx| unisic_kit::settings::get(cx).path().to_owned());
    move || {
        let blur = on_session_bus("org.kde.KWin").then(|| match crate::forceblur::loaded_group() {
            Some(group) => crate::forceblur::blurs(group, capable("layer-shell")).unwrap_or_else(|| "loaded, leaves Unisic alone".into()),
            None => "not loaded".into(),
        });
        // capCursorMetadata: Linux has a recording source to ask, Windows reads the pointer itself.
        #[cfg(target_os = "linux")]
        let metadata = unisic_record::portal::cursor_metadata();
        #[cfg(not(target_os = "linux"))]
        let metadata = cfg!(windows);
        let cursor = [unisic_capture::next_backend().1, metadata];
        diagnostics(&std::env::var_os("PATH").unwrap_or_default(), backend, &config, blur.as_deref(), cursor)
    }
}

/// Opens a dialog on request (Settings): closing it latches nothing.
pub fn show(dialog: Dialog, cx: &mut App) {
    open(dialog, false, cx);
}

fn open(dialog: Dialog, mark_seen: bool, cx: &mut App) {
    if !cx.has_global::<Shell>() {
        return;
    }
    if dialog == Dialog::Welcome {
        // The portal may take seconds to start: the last answer stands until this one.
        cx.spawn(async |cx| {
            let present = cx.background_spawn(async { recording_available() }).await;
            cx.update(|cx| {
                cx.global_mut::<Shell>().recording_available = present;
                cx.refresh_windows();
            });
        })
        .detach();
    }
    let opening = if dialog == Dialog::Welcome { crate::opening::Opening::start(cx) } else { None };
    let shell = cx.global_mut::<Shell>();
    shell.opening = opening;
    (shell.dialog, shell.mark_seen, shell.step, shell.imported, shell.importable) = (Some(dialog), mark_seen, 0, None, crate::migrate::found());
    if dialog == Dialog::SystemCheck {
        shell.system_rows = path_report();
    }
    cx.refresh_windows();
}

/// The main window went away (to the tray): the activity log stops reloading every
/// second for nobody, and the open dialog builds it again when the window is back.
pub fn window_closed(cx: &mut App) {
    if cx.has_global::<Shell>() {
        cx.global_mut::<Shell>().log = None;
    }
}

/// Not on a dev run: UNISIC_DIALOG=first-run asks for the first-run dialogs there.
fn first_run_enabled() -> bool {
    std::env::var("UNISIC_DIALOG").is_ok_and(|v| v == "first-run") || crate::desktop_enabled("first-run")
}

/// The Welcome tour on a fresh config, asked as the main window opens: the window is then
/// on the whole screen until the tour ends ([`first_tour`]).
pub fn welcome(cx: &mut App) -> bool {
    let shell = cx.global::<Shell>();
    if shell.show_welcome && shell.dialog.is_none() && first_run_enabled() {
        open(Dialog::Welcome, true, cx);
    }
    first_tour(cx)
}

/// Whether the tour of a first run is open, not one asked for in Settings.
pub fn first_tour(cx: &App) -> bool {
    let shell = cx.global::<Shell>();
    shell.mark_seen && shell.dialog == Some(Dialog::Welcome)
}

/// Where the tour is on the whole screen: in the middle, as large as the window it leaves
/// behind. None where it fills its window.
pub fn card(window: &Window, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
    (cx.global::<Shell>().dialog == Some(Dialog::Welcome)).then(|| crate::opening::card(window)).flatten()
}

/// Main.qml's first-run timer, less the tour ([`welcome`]): the System check once if
/// something is missing, else the crash notice once per crash, the only one for a start
/// hidden in the tray.
pub(crate) fn first_run(cx: &mut App) {
    if !first_run_enabled() {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
        cx.update(|cx| {
            let shell = cx.global::<Shell>();
            let hidden = cx.windows().is_empty();
            if !hidden && shell.dialog.is_some() {
            } else if !hidden && !shell.system_check_seen && has_warnings() {
                open(Dialog::SystemCheck, true, cx);
            } else {
                let key = unisic_log::previous_run_key();
                let text = tr("Unisic did not shut down properly last time. Settings \u{203A} General \u{203A} Activity log has the report.");
                if !key.is_empty() && unisic_kit::settings::get(cx).crash_notice_seen() != key && crate::notify::error(text.into(), cx) {
                    unisic_kit::settings::update(cx, |s| s.set_crash_notice_seen(&key));
                }
            }
        });
    })
    .detach();
}

/// Closes the open dialog. A first-run one latches, and the Welcome tour hands over
/// to the System check when something is missing.
pub(crate) fn close(cx: &mut App) {
    if !cx.has_global::<Shell>() {
        return;
    }
    // A first run's tour goes behind the shutter, which closes it once shut.
    let leave = if first_tour(cx) { crate::opening::Opening::leave(cx) } else { None };
    let left = leave.is_some();
    cx.global_mut::<Shell>().opening = leave;
    if left {
        return cx.refresh_windows();
    }
    finish(cx);
}

/// The end of [`close`], at once or behind the shutter.
pub(crate) fn finish(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    let closed = shell.dialog.take();
    // Each opening starts over: the log at its tail, the notes in the interface language.
    (shell.log, shell.notes) = (None, None);
    if shell.mark_seen {
        match closed {
            Some(Dialog::Welcome) => {
                shell.show_welcome = false;
                if !shell.system_check_seen {
                    let rows = path_report();
                    if rows.iter().any(|row| !row.1) {
                        (shell.dialog, shell.system_rows) = (Some(Dialog::SystemCheck), rows);
                    }
                }
            }
            Some(Dialog::SystemCheck) => shell.system_check_seen = true,
            _ => {}
        }
        crate::save(cx);
    }
    cx.refresh_windows();
}

fn has_warnings() -> bool {
    path_report().iter().any(|row| !row.1)
}

// Scanned when the check opens, not on every frame it is drawn: the rows stay as they
// were found until it is opened again (USystemCheck's onAboutToShow).
pub(crate) fn path_report() -> Vec<(&'static str, bool, String)> {
    report(&std::env::var_os("PATH").unwrap_or_default())
}

/// App.recordingAvailable: the ScreenCast portal is there, or an X11 session the recorder
/// grabs directly.
pub fn recording_available() -> bool {
    x11_session() || screencast_portal()
}

/// X11ShmGrabber::isAvailable, the rule unisic_record::x11::session follows: an X11 session.
pub fn x11_session() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("x11")) && std::env::var_os("DISPLAY").is_some()
}

/// App.capScreenCastPortal: the ScreenCast portal answers on the session bus.
#[cfg(target_os = "linux")]
pub fn screencast_portal() -> bool {
    let version = zbus::blocking::Connection::session().and_then(|bus| {
        let portal = ("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop");
        let args = ("org.freedesktop.portal.ScreenCast", "version");
        bus.call_method(Some(portal.0), portal.1, Some("org.freedesktop.DBus.Properties"), "Get", &args)
    });
    version.is_ok()
}

// shortcut: no recording backend off Linux to ask; the note about the portal stays hidden.
#[cfg(not(target_os = "linux"))]
pub fn screencast_portal() -> bool {
    true
}

/// What the desktop can do, by the name a Developer pane row carries. Asked once.
pub fn capable(what: &str) -> bool {
    static CAPS: OnceLock<[bool; 5]> = OnceLock::new();
    let [notifications, layer_shell, border, kwin, portal] = *CAPS.get_or_init(|| {
        let globals = unisic_kit::chrome::wayland_globals();
        let has = |name: &str| globals.as_ref().is_some_and(|g| g.iter().any(|i| i == name));
        let layer_shell = has("zwlr_layer_shell_v1");
        // capRecordBorder: layer-shell, an X11 session, KWin's fullscreen fallback or XWayland.
        let border = layer_shell || globals.is_none() || on_session_bus("org.kde.KWin") || std::env::var_os("DISPLAY").is_some();
        [
            on_session_bus("org.freedesktop.Notifications"),
            layer_shell,
            border,
            // capKWinRecord: KWin lists this global only to an app whose desktop file is granted it.
            has("zkde_screencast_unstable_v1"),
            cfg!(target_os = "linux") && screencast_portal(),
        ]
    });
    match what {
        "notifications" => notifications,
        "layer-shell" => layer_shell,
        // capCustomNotification: layer shell, an X server for the helper's card, or the pop-up
        // window Windows and macOS put where it is asked for.
        "custom-card" => !cfg!(target_os = "linux") || layer_shell || std::env::var_os("DISPLAY").is_some(),
        "record-border" => border,
        "kwin-record" => kwin,
        "screencast-portal" => portal,
        // capX11Capture: the recorder's XShm grabber, and on Windows its DXGI one.
        "x11-capture" => cfg!(windows) || x11_session(),
        // capVideoPlayback: the trim window plays its preview through an ffmpeg child.
        "video-preview" => find("ffmpeg", &std::env::var_os("PATH").unwrap_or_default()).is_some(),
        _ => false,
    }
}

/// InputPermission::probe: the click and key overlays can read the input devices.
// shortcut: any readable event device counts, the original asks libinput for one with a pointer; the same answer unless only some devices are readable.
pub fn input_readable() -> bool {
    // Windows reads them through a low-level hook; macOS has no reader here yet.
    if !cfg!(target_os = "linux") {
        return cfg!(windows);
    }
    std::fs::read_dir("/dev/input").is_ok_and(|dir| {
        dir.flatten().any(|e| e.file_name().to_string_lossy().starts_with("event") && std::fs::File::open(e.path()).is_ok())
    })
}

/// Whether somebody owns `name` on the session bus (QDBusConnectionInterface::isServiceRegistered).
#[cfg(target_os = "linux")]
pub fn on_session_bus(name: &str) -> bool {
    let owned = zbus::blocking::Connection::session().and_then(|bus| {
        let dbus = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
        bus.call_method(Some(dbus.0), dbus.1, Some(dbus.0), "NameHasOwner", &name)?.body().deserialize::<bool>()
    });
    owned.unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
pub fn on_session_bus(_: &str) -> bool {
    false
}

/// UNISIC_DIALOG=system-check, welcome[:<step>], log, notes or shortcuts opens it at startup,
/// for a look without a click.
pub(crate) fn from_env() -> (Option<Dialog>, usize) {
    let spec = std::env::var("UNISIC_DIALOG").unwrap_or_default();
    match spec.split_once(':').unwrap_or((&spec, "0")) {
        ("system-check", _) => (Some(Dialog::SystemCheck), 0),
        ("welcome", step) => (Some(Dialog::Welcome), step.parse().unwrap_or(0).min(crate::welcome::STEPS - 1)),
        ("log", _) => (Some(Dialog::Log), 0),
        ("notes", _) => (Some(Dialog::Notes), 0),
        ("shortcuts", _) => (Some(Dialog::Shortcuts), 0),
        _ => (None, 0),
    }
}

fn key(dialog: Dialog, e: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    // A listening recorder owns every key, Escape included.
    if cx.global::<Shell>().hotkeys.recording.is_some() {
        return;
    }
    if crate::opening::skip(cx) {
        return cx.stop_propagation();
    }
    let focus = cx.global::<Shell>().dialog_focus.clone();
    match (dialog, e.keystroke.key.as_str()) {
        (_, "escape") => close(cx),
        // Modal: Tab goes round the dialog's own stops.
        (_, "tab") if !e.keystroke.modifiers.control && !e.keystroke.modifiers.alt => {
            unisic_kit::kit::tab_within(&focus, e.keystroke.modifiers.shift, window, cx)
        }
        // A focused button takes its own Enter, as UButton accepts it before UWelcome sees it.
        (Dialog::Welcome, "enter") if focus.is_focused(window) => crate::welcome::go(1, cx),
        (Dialog::Welcome, "right") => crate::welcome::go(1, cx),
        (Dialog::Welcome, "left") => crate::welcome::go(-1, cx),
        // Home and End belong to the filter field while it has the keyboard.
        (Dialog::Log, key) if focus.is_focused(window) => {
            let Some(log) = cx.global::<Shell>().log.clone() else { return };
            if !log.update(cx, |log, cx| log.key(key, cx)) {
                return;
            }
        }
        _ => return,
    }
    cx.stop_propagation();
}

/// The shutter over the start and the end of the tour while it plays, to lay over
/// everything else. Asked for before [`overlay`]: it closes the tour.
pub fn shutter(window: &mut Window, cx: &mut App) -> Option<impl IntoElement + use<>> {
    cx.try_global::<Shell>()?;
    crate::opening::frame(window, cx)
}

/// The open dialog, to lay over the whole window.
pub fn overlay(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let shell = cx.try_global::<Shell>()?;
    let dialog = shell.dialog?;
    let focus = shell.dialog_focus.clone();
    // Modal: keys go to the dialog, except while a shortcut recorder inside it listens.
    if shell.hotkeys.recording.is_none() && !focus.contains_focused(window, cx) {
        window.focus(&focus, cx);
    }
    let body = match dialog {
        Dialog::SystemCheck => system_check(&cx.global::<Shell>().system_rows),
        Dialog::Shortcuts => shortcuts(),
        Dialog::Welcome => {
            let read = Some(unisic_kit::settings::theme_files(cx));
            if cx.global::<Shell>().themes.0 != read {
                // shortcut: the names are leaked, once per change in the themes folder while
                // the tour is open; give the combo owned options if that ever adds up.
                let (ids, names): (Vec<String>, Vec<&'static str>) =
                    unisic_settings::themes::list().into_iter().map(|(id, name)| (id, &*name.leak())).unzip();
                cx.global_mut::<Shell>().themes = (read, ids, names.leak());
            }
            let preview = cx.try_global::<crate::welcome::CardPreview>().map(|p| p.0.clone());
            let card = card(window, cx);
            let width = card.map_or(window.viewport_size().width, |c| c.size.width);
            let body = crate::welcome::body(cx.global::<Shell>(), preview, width >= px(crate::welcome::RAIL_FROM), card.is_some(), cx);
            match card {
                Some(card) => crate::opening::around(card, window)
                    .child(div().absolute().top(card.top()).left(card.left()).w(card.size.width).h(card.size.height).child(body))
                    .into_any_element(),
                None => body.into_any_element(),
            }
        }
        Dialog::Log => {
            let view = cx.global::<Shell>().log.clone().unwrap_or_else(|| cx.new(crate::logview::LogView::new));
            cx.global_mut::<Shell>().log = Some(view.clone());
            view.into_any_element()
        }
        Dialog::Notes => {
            let view = cx.global::<Shell>().notes.clone().unwrap_or_else(|| cx.new(crate::notes::Notes::new));
            cx.global_mut::<Shell>().notes = Some(view.clone());
            view.into_any_element()
        }
    };
    let (name, about) = identity(dialog, cx.global::<Shell>().step);
    let el = div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(name)
            .when_some(about, |d, about| d.aria_description(about))
            .track_focus(&focus)
            .on_key_down(move |e, window, cx| key(dialog, e, window, cx))
            .absolute()
            .inset_0()
            .occlude()
            .child(body);
    Some(unisic_kit::kit::appear(el, "dialog", ANIM_MED, cx).into_any_element())
}

/// The screen reader's name for the dialog, and for the tour where it is.
fn identity(dialog: Dialog, step: usize) -> (String, Option<String>) {
    match dialog {
        Dialog::SystemCheck => (tr("System check").into(), None),
        Dialog::Shortcuts => (tr("Keyboard shortcuts").into(), None),
        Dialog::Log => (trc("SettingsPage", "Activity log").into(), None),
        Dialog::Notes => (arg(tr("What's new in Unisic %1"), &[&crate::notes::version()]), None),
        Dialog::Welcome => {
            let (n, title) = (crate::welcome::STEPS, trc("UWelcome", crate::welcome::TITLES[step]));
            (tr("Welcome to Unisic").into(), Some(arg(tr("Setup step %1 of %2: %3"), &[&(step + 1), &n, &title])))
        }
    }
}

fn system_check(rows: &[(&'static str, bool, String)]) -> AnyElement {
    let rows = rows.iter().cloned().map(|(label, ok, detail)| {
        div()
            .flex()
            .gap(px(SPACING_S))
            .child(
                div()
                    .w(px(18.))
                    .flex_none()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(if ok { SUCCESS } else { DANGER }))
                    .child(if ok { "✓" } else { "!" }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(label))
                    .child(div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(detail)),
            )
    });
    let card = div()
        .id("system-check")
        .w(px(540.))
        .max_w_full()
        .max_h_full()
        .overflow_y_scroll()
        .p(px(SPACING_XL))
        .flex()
        .flex_col()
        .gap(px(SPACING_M))
        .rounded(px(RADIUS_L))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        // A press on the card must not reach the scrim, which closes.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().text_size(px(FONT_L)).font_weight(gpui::FontWeight::SEMIBOLD).child(tr("System check")))
        .child(
            div()
                .text_color(TEXT_SECONDARY)
                .child(tr("Every packaged tool should be present. A missing item means this install is incomplete.")),
        )
        .child(
            div()
                .id("system-check-docs")
                .text_size(px(FONT_S))
                .text_color(rgb(ACCENT))
                .cursor_pointer()
                .on_click(|_, _, cx| cx.open_url("https://unisic.app/docs/dependencies"))
                .child(tr("How to install these →")),
        )
        .child(div().flex().flex_col().gap(px(SPACING_S)).children(rows))
        .child(
            div()
                .pt(px(SPACING_S))
                .flex()
                .justify_end()
                .gap(px(SPACING_S))
                .child(button("system-check-copy", tr("Copy diagnostics"), "", Variant::Ghost, true).on_click(|_, _, cx| copy_diagnostics(false, cx)))
                .child(button("system-check-close", tr("Got it"), "", Variant::Filled, true).on_click(|_, _, cx| close(cx))),
        );
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .px(px(SPACING_XL))
        // Clear of the window buttons, which stay on top.
        .py(px(CHROME_TOP))
        .bg(MODAL_SCRIM)
        .on_mouse_down(MouseButton::Left, |_, _, cx| close(cx))
        .child(card)
        .into_any_element()
}

fn shortcuts() -> AnyElement {
    let rows = SHORTCUTS.into_iter().map(|(keys, label)| {
        let label = unisic_kit::kit::chords(trc("Main", label));
        let caps = keys.iter().enumerate().flat_map(|(i, key)| {
            let plus = (i > 0).then(|| div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child("+").into_any_element());
            let cap = div()
                .min_w(px(24.))
                .h(px(24.))
                .px(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_S))
                .bg(rgb(SURFACE_HI))
                .border_1()
                .border_color(DIVIDER)
                .text_size(px(FONT_S + 1.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(*key);
            plus.into_iter().chain([cap.into_any_element()])
        });
        div()
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(SPACING_M))
            .child(div().flex_1().min_w_0().truncate().text_color(TEXT_SECONDARY).child(label))
            .child(div().flex().flex_none().items_center().gap(px(4.)).children(caps))
    });
    let sheet = div()
        .id("shortcuts")
        .w(px(460.))
        .max_w_full()
        .max_h_full()
        .overflow_y_scroll()
        .p(px(SPACING_XL))
        .flex()
        .flex_col()
        .gap(px(SPACING_M))
        .rounded(px(RADIUS_L))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(SPACING_S))
                .child(icon("keyboard", 20.).text_color(rgb(ACCENT)))
                .child(div().text_size(px(FONT_L)).font_weight(gpui::FontWeight::SEMIBOLD).child(tr("Keyboard shortcuts"))),
        )
        .child(div().h(px(1.)).flex_none().bg(DIVIDER))
        .child(div().flex().flex_col().gap(px(SPACING_S)).children(rows))
        .child(
            div()
                .pt(px(SPACING_S))
                .text_center()
                .text_size(px(FONT_S))
                .text_color(TEXT_TERTIARY)
                .child(tr("Press Ctrl+/ or Esc to close")),
        );
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .px(px(SPACING_XL))
        // Clear of the window buttons, which stay on top.
        .py(px(CHROME_TOP))
        .bg(MODAL_SCRIM)
        .on_mouse_down(MouseButton::Left, |_, _, cx| close(cx))
        .child(sheet)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dialog_has_a_name_and_the_tour_says_where_it_is() {
        assert_eq!(identity(Dialog::SystemCheck, 0).0, "System check");
        assert_eq!(identity(Dialog::Log, 0).0, "Activity log");
        assert!(identity(Dialog::Notes, 0).0.starts_with("What's new in Unisic "));
        let (name, about) = identity(Dialog::Welcome, 3);
        assert_eq!((name.as_str(), about.as_deref()), ("Welcome to Unisic", Some("Setup step 4 of 9: Screenshot shortcuts")));
    }

    #[test]
    fn report_names_what_is_missing() {
        let dir = std::env::temp_dir().join(format!("unisic-syscheck-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Windows finds a tool only by its .exe name.
        let (ffmpeg, curl) = (dir.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX)), dir.join(format!("curl{}", std::env::consts::EXE_SUFFIX)));
        std::fs::write(&ffmpeg, "#!/bin/sh\necho 'ffmpeg version 9.9 test'\n").unwrap();
        std::fs::write(&curl, "").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&ffmpeg, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let rows = report(dir.as_os_str());
        assert_eq!(rows[0], ("ffmpeg / ffprobe", false, "Missing from this install: ffprobe.".into()));
        assert!(rows.contains(&("curl", true, "Found.".into())));
        assert_eq!(rows.iter().any(|row| row.0 == "OCR language pack"), !cfg!(any(windows, target_os = "macos")));
        let text = diagnostics(dir.as_os_str(), "portal", std::path::Path::new("/cfg/settings.json"), Some("not loaded"), [true, false]);
        assert!(text.contains("\nKWin on bus: yes\nForce blur (Better Blur): not loaded\n\n[Capabilities]\n"), "{text}");
        assert!(text.contains("\nScreenshot cursor: yes\nCursor metadata: no\nVideo playback: "), "{text}");
        // Windows and macOS put the card's window where it is asked for.
        #[cfg(not(target_os = "linux"))]
        assert!(text.contains("\nCustom notification card: yes\n"), "{text}");
        // Windows zips with its own code: no zip row there.
        assert!(text.contains("zip: MISSING\n") != cfg!(windows), "{text}");
        assert!(text.contains(&format!("curl: {}\n", curl.display())), "{text}");
        assert!(text.contains("\n\n[Log]\nFile: (memory only)\nBuffered lines: ") && text.contains("\nPrevious run: "), "{text}");
        assert!(text.starts_with(&format!("Unisic {} (build ", env!("CARGO_PKG_VERSION"))), "{text}");
        assert!(text.contains("config: /cfg/settings.json\n\n[Desktop]\n") && text.contains("\nKWin on bus: "), "{text}");
        assert!(text.contains("\n\n[Capabilities]\nRecording (ScreenCast): ") && text.contains("\nGlobal hotkey backend: portal\n\n[External tools]\n"), "{text}");
        #[cfg(unix)]
        assert!(text.contains(&format!("ffmpeg: {}\n  ffmpeg version 9.9 test\nffprobe: MISSING\n", ffmpeg.display())), "{text}");
        #[cfg(unix)]
        assert!(text.contains("\nVideo playback: yes\n"), "{text}");
        let bare = diagnostics(std::ffi::OsStr::new(""), "portal", std::path::Path::new("/cfg"), None, [false, true]);
        assert!(bare.contains("\nVideo playback: no\n") && bare.contains("\nKWin on bus: no\n\n[Capabilities]\n") && bare.contains("\nScreenshot cursor: no\nCursor metadata: yes\n"), "{bare}");
        assert!(text.contains("\nTesseract langpacks: ") && text.contains("\nOCR script-detect (osd): "), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui::test]
    fn the_check_scans_when_it_opens_and_the_log_goes_with_the_window(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-dialogs-idle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = cx.update(|cx| {
            Shell::install_for_test(&dir.join("unisic.conf"), cx);
            assert!(cx.global::<Shell>().system_rows.is_empty(), "scanned before anyone asked");
            show(Dialog::SystemCheck, cx);
            assert_eq!(cx.global::<Shell>().system_rows, path_report());
            close(cx);
            show(Dialog::Log, cx);
            let view = cx.new(crate::logview::LogView::new);
            cx.global_mut::<Shell>().log = Some(view.clone());
            view.downgrade()
        });
        cx.run_until_parked_with_frame();
        assert!(log.upgrade().is_some());
        cx.update(window_closed);
        cx.run_until_parked_with_frame();
        assert!(log.upgrade().is_none(), "the log view outlived the window and keeps polling");
        assert_eq!(cx.update(|cx| cx.global::<Shell>().dialog), Some(Dialog::Log), "the dialog is still open for the window's return");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[gpui::test]
    fn the_intro_changes_where_captures_are_saved(cx: &mut gpui::TestAppContext) {
        struct Page;
        impl Render for Page {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let shutter = shutter(window, cx);
                div().size_full().children(overlay(window, cx)).children(shutter)
            }
        }
        let dir = std::env::temp_dir().join(format!("unisic-dialogs-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (shots, clips) = (dir.join("shots"), dir.join("clips"));
        std::fs::create_dir_all(&shots).unwrap();
        cx.update(|cx| {
            Shell::install_for_test(&dir.join("unisic.conf"), cx);
            unisic_kit::settings::set(cx, "saveDirectory", shots.to_string_lossy().into_owned());
            show(Dialog::Welcome, cx);
            cx.global_mut::<Shell>().step = 1;
        });
        let (_, ref mut cx) = cx.add_window_view(|_, _| Page);
        cx.simulate_resize(gpui::size(px(1000.), px(800.)));
        cx.run_until_parked_with_frame();
        let press = |name: &'static str, cx: &mut gpui::VisualTestContext| {
            let b = cx.debug_bounds(name).expect(name);
            cx.simulate_click(b.center(), Default::default());
            cx.run_until_parked_with_frame();
            assert!(cx.platform().did_prompt_for_paths(), "{name}");
        };
        let saved = |name: &str, cx: &mut gpui::VisualTestContext| cx.update(|_, cx| unisic_kit::settings::text(cx, name));
        // The first click only ends the opening over the tour.
        assert!(cx.update(|_, cx| cx.global::<Shell>().opening.is_some()));
        let under = cx.debug_bounds("welcome-shots").expect("the tour under the opening");
        cx.simulate_click(under.center(), Default::default());
        cx.run_until_parked_with_frame();
        assert!(!cx.platform().did_prompt_for_paths() && cx.update(|_, cx| cx.global::<Shell>().opening.is_none()));
        // Canceled, nothing changes.
        press("welcome-shots", cx);
        cx.platform().simulate_path_prompt_response(|asked| {
            assert!(asked.directories && !asked.files && !asked.multiple);
            assert_eq!(asked.starting_directory.as_deref(), Some(shots.as_path()));
            None
        });
        cx.run_until_parked_with_frame();
        assert_eq!(saved("saveDirectory", cx), shots.to_string_lossy());
        let rail = cx.debug_bounds("welcome-go-5").expect("the rail");
        cx.simulate_click(rail.center(), Default::default());
        cx.run_until_parked_with_frame();
        press("welcome-clips", cx);
        cx.platform().simulate_path_prompt_response(|_| Some(vec![clips.clone()]));
        cx.run_until_parked_with_frame();
        assert_eq!(saved("clipSaveDirectory", cx), clips.to_string_lossy());
        assert_eq!(saved("saveDirectory", cx), shots.to_string_lossy());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
