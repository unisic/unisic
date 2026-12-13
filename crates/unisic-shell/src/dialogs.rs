// The System check dialog, after USystemCheck.qml and AppContext::dependencyReport, and
// the Ctrl+/ list after UShortcutsHelp.qml. The Welcome tour's body is in welcome.rs, the
// activity log's in logview.rs and the release notes' in notes.rs; all share the overlay
// and its keys.

use gpui::{AnyElement, App, ClipboardItem, KeyDownEvent, MouseButton, Window, div, prelude::*, px};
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
pub const SHORTCUTS: [(&[&str], &str); 7] = [
    (&["Ctrl", "/"], "Show / hide this list"),
    (&["Ctrl", "W"], "Hide window to tray"),
    (&["Ctrl", "Q"], "Quit Unisic"),
    (&["Ctrl", "V"], "Paste an image into the editor"),
    (&["Ctrl", ","], "Open Settings"),
    (&["Ctrl", "K"], "Search actions, settings and captures"),
    (&["Ctrl", "1"], "Jump to a page (Ctrl+1 \u{2026} Ctrl+7)"),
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
const TOOLS: [(&str, &[&str]); 6] = [
    ("ffmpeg / ffprobe", &["ffmpeg", "ffprobe"]),
    ("wl-clipboard", &["wl-copy"]),
    ("curl", &["curl"]),
    ("zip", &["zip"]),
    ("grim", &["grim"]),
    ("PipeWire tools", &["pw-record", "pw-dump", "pw-play"]),
];

fn find(name: &str, path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    std::env::split_paths(path).map(|dir| dir.join(name)).find(|p| p.is_file())
}

/// (label, ok, detail) per tool group.
fn report(path: &std::ffi::OsStr) -> Vec<(&'static str, bool, String)> {
    let row = |(label, tools): (&'static str, &[&str])| {
        let missing: Vec<&str> = tools.iter().copied().filter(|t| find(t, path).is_none()).collect();
        let detail = if missing.is_empty() { "Found.".into() } else { format!("Missing from this install: {}.", missing.join(", ")) };
        (label, missing.is_empty(), detail)
    };
    let mut rows: Vec<_> = TOOLS.into_iter().map(row).collect();
    let packs = tessdata();
    let langs = packs.iter().any(|p| p != "osd" && p != "equ");
    rows.push((
        "OCR language pack",
        langs,
        if langs { "Found - text recognition (OCR) is ready." } else { "Missing. OCR is built in but no Tesseract language pack is installed. Install one, e.g. \"tesseract-langpack-eng\"." }.into(),
    ));
    if langs {
        let osd = packs.iter().any(|p| p == "osd");
        rows.push((
            "OCR auto-language (osd)",
            osd,
            if osd { "Found - OCR detects the script of each capture automatically." } else { "Missing from this install. The Tesseract \"osd\" pack is required for OCR script detection." }.into(),
        ));
    }
    rows
}

/// Installed Tesseract packs by name.
// shortcut: looks in the usual tessdata folders instead of asking Tesseract, which is
// not linked here; ask the OCR engine once it is ported.
fn tessdata() -> Vec<String> {
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("TESSDATA_PREFIX").into_iter().map(Into::into).collect();
    dirs.extend(["/usr/share/tesseract/tessdata", "/usr/share/tessdata", "/usr/local/share/tessdata"].map(Into::into));
    if let Ok(versions) = std::fs::read_dir("/usr/share/tesseract-ocr") {
        dirs.extend(versions.flatten().map(|v| v.path().join("tessdata")));
    }
    let files = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|d| d.flatten());
    files.filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".traineddata")?.to_owned())).collect()
}

/// Plain English keys on purpose: it is pasted into bug reports.
fn diagnostics(path: &std::ffi::OsStr) -> String {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "(unset)".into());
    let mut out = format!(
        "Unisic GPUI {}\n\n[Desktop]\nXDG_CURRENT_DESKTOP: {}\nXDG_SESSION_TYPE: {}\nWayland display: {}\n\n[Tools]\n",
        env!("CARGO_PKG_VERSION"),
        env("XDG_CURRENT_DESKTOP"),
        env("XDG_SESSION_TYPE"),
        if std::env::var_os("WAYLAND_DISPLAY").is_some() { "yes" } else { "(none)" },
    );
    for tool in TOOLS.iter().flat_map(|(_, tools)| tools.iter()) {
        let at = find(tool, path).map_or("MISSING".into(), |p| p.display().to_string());
        out += &format!("{tool}: {at}\n");
    }
    let file = unisic_log::file_path().map_or("(memory only)".into(), |p| p.display().to_string());
    let previous = match unisic_log::previous_run() {
        unisic_log::PreviousRun::Crashed { signal, .. } => &format!("crashed ({signal})"),
        unisic_log::PreviousRun::Clean => "clean exit",
        unisic_log::PreviousRun::Killed => "ended without a clean exit (kill/OOM/power)",
        unisic_log::PreviousRun::Unknown => "unknown (no earlier log)",
    };
    out += &format!("\n[Log]\nFile: {file}\nBuffered lines: {}\nPrevious run: {previous}\n", unisic_log::buffered());
    out
}

/// Opens a dialog on request (Settings): closing it latches nothing.
/// What "Copy diagnostics" puts on the clipboard.
pub fn diagnostics_text() -> String {
    diagnostics(&std::env::var_os("PATH").unwrap_or_default())
}

pub fn show(dialog: Dialog, cx: &mut App) {
    open(dialog, false, cx);
}

fn open(dialog: Dialog, mark_seen: bool, cx: &mut App) {
    if !cx.has_global::<Shell>() {
        return;
    }
    let recording = dialog != Dialog::Welcome || recording_available();
    let shell = cx.global_mut::<Shell>();
    (shell.dialog, shell.mark_seen, shell.step, shell.recording_available) = (Some(dialog), mark_seen, 0, recording);
    cx.refresh_windows();
}

/// Main.qml's first-run timer: the Welcome tour on a fresh config, else the System
/// check once if something is missing, else the crash notice once per crash. Not on a
/// start hidden in the tray, and not on a dev run (UNISIC_GPUI_DIALOG=first-run asks
/// for it there).
pub(crate) fn first_run(cx: &mut App) {
    let asked = std::env::var("UNISIC_GPUI_DIALOG").is_ok_and(|v| v == "first-run");
    if !asked && !crate::desktop_enabled("first-run") {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
        cx.update(|cx| {
            let shell = cx.global::<Shell>();
            if cx.windows().is_empty() || shell.dialog.is_some() {
            } else if shell.show_welcome {
                open(Dialog::Welcome, true, cx);
            } else if !shell.system_check_seen && has_warnings() {
                open(Dialog::SystemCheck, true, cx);
            } else {
                let key = unisic_log::previous_run_key();
                // A toast, not a dialog: the run is over and there is nothing to decide.
                if !key.is_empty() && unisic_kit::settings::get(cx).crash_notice_seen() != key {
                    let text = "Unisic did not shut down properly last time. Settings \u{203A} General \u{203A} Activity log has the report.";
                    unisic_kit::feedback::show_toast(cx, text, true);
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
    let shell = cx.global_mut::<Shell>();
    let closed = shell.dialog.take();
    // Each opening starts over: the log at its tail, the notes in the interface language.
    (shell.log, shell.notes) = (None, None);
    if shell.mark_seen {
        match closed {
            Some(Dialog::Welcome) => {
                shell.show_welcome = false;
                if !shell.system_check_seen && has_warnings() {
                    shell.dialog = Some(Dialog::SystemCheck);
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
    report(&std::env::var_os("PATH").unwrap_or_default()).iter().any(|row| !row.1)
}

/// App.recordingAvailable: the ScreenCast portal is there.
#[cfg(target_os = "linux")]
pub fn recording_available() -> bool {
    let version = zbus::blocking::Connection::session().and_then(|bus| {
        let portal = ("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop");
        let args = ("org.freedesktop.portal.ScreenCast", "version");
        bus.call_method(Some(portal.0), portal.1, Some("org.freedesktop.DBus.Properties"), "Get", &args)
    });
    version.is_ok()
}

// shortcut: no recording backend off Linux to ask; the note about the portal stays hidden.
#[cfg(not(target_os = "linux"))]
pub fn recording_available() -> bool {
    true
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

/// UNISIC_GPUI_DIALOG=system-check, welcome[:<step>], log, notes or shortcuts opens it at startup,
/// for a look without a click.
pub(crate) fn from_env() -> (Option<Dialog>, usize) {
    let spec = std::env::var("UNISIC_GPUI_DIALOG").unwrap_or_default();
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

/// The open dialog, to lay over the whole window as the last child.
pub fn overlay(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let shell = cx.try_global::<Shell>()?;
    let dialog = shell.dialog?;
    let focus = shell.dialog_focus.clone();
    // Modal: keys go to the dialog, except while a shortcut recorder inside it listens.
    if shell.hotkeys.recording.is_none() && !focus.contains_focused(window, cx) {
        window.focus(&focus, cx);
    }
    let body = match dialog {
        Dialog::SystemCheck => system_check(),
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
            crate::welcome::body(cx.global::<Shell>()).into_any_element()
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
    Some(
        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(name)
            .when_some(about, |d, about| d.aria_description(about))
            .track_focus(&focus)
            .on_key_down(move |e, window, cx| key(dialog, e, window, cx))
            .absolute()
            .inset_0()
            // The tour leaves the title bar free (Main.qml: topMargin chromeTop).
            .when(dialog == Dialog::Welcome, |d| d.top(px(CHROME_TOP)))
            .occlude()
            .child(body)
            .into_any_element(),
    )
}

/// The screen reader's name for the dialog, and for the tour where it is.
fn identity(dialog: Dialog, step: usize) -> (String, Option<String>) {
    match dialog {
        Dialog::SystemCheck => ("System check".into(), None),
        Dialog::Shortcuts => ("Keyboard shortcuts".into(), None),
        Dialog::Log => ("Activity log".into(), None),
        Dialog::Notes => (format!("What's new in Unisic {}", crate::notes::version()), None),
        Dialog::Welcome => {
            let (n, title) = (crate::welcome::STEPS, crate::welcome::TITLES[step]);
            ("Welcome to Unisic".into(), Some(format!("Setup step {} of {n}: {title}", step + 1)))
        }
    }
}

fn system_check() -> AnyElement {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let rows = report(&path).into_iter().map(|(label, ok, detail)| {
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
        .child(div().text_size(px(FONT_L)).font_weight(gpui::FontWeight::SEMIBOLD).child("System check"))
        .child(
            div()
                .text_color(TEXT_SECONDARY)
                .child("Every packaged tool should be present. A missing item means this install is incomplete."),
        )
        .child(
            div()
                .id("system-check-docs")
                .text_size(px(FONT_S))
                .text_color(rgb(ACCENT))
                .cursor_pointer()
                .on_click(|_, _, cx| cx.open_url("https://unisic.app/docs/dependencies"))
                .child("How to install these →"),
        )
        .child(div().flex().flex_col().gap(px(SPACING_S)).children(rows))
        .child(
            div()
                .pt(px(SPACING_S))
                .flex()
                .justify_end()
                .gap(px(SPACING_S))
                .child(button("system-check-copy", "Copy diagnostics", "", Variant::Ghost, true).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(diagnostics(&path)));
                }))
                .child(button("system-check-close", "Got it", "", Variant::Filled, true).on_click(|_, _, cx| close(cx))),
        );
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(SPACING_XL))
        .bg(MODAL_SCRIM)
        .on_mouse_down(MouseButton::Left, |_, _, cx| close(cx))
        .child(card)
        .into_any_element()
}

fn shortcuts() -> AnyElement {
    let rows = SHORTCUTS.into_iter().map(|(keys, label)| {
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
                .child(div().text_size(px(FONT_L)).font_weight(gpui::FontWeight::SEMIBOLD).child("Keyboard shortcuts")),
        )
        .child(div().h(px(1.)).flex_none().bg(DIVIDER))
        .child(div().flex().flex_col().gap(px(SPACING_S)).children(rows))
        .child(
            div()
                .pt(px(SPACING_S))
                .text_center()
                .text_size(px(FONT_S))
                .text_color(TEXT_TERTIARY)
                .child("Press Ctrl+/ or Esc to close"),
        );
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(SPACING_XL))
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
        assert_eq!((name.as_str(), about.as_deref()), ("Welcome to Unisic", Some("Setup step 4 of 7: How Unisic behaves")));
    }

    #[test]
    fn report_names_what_is_missing() {
        let dir = std::env::temp_dir().join(format!("unisic-syscheck-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for tool in ["ffmpeg", "curl"] {
            std::fs::write(dir.join(tool), "").unwrap();
        }
        let rows = report(dir.as_os_str());
        assert_eq!(rows[0], ("ffmpeg / ffprobe", false, "Missing from this install: ffprobe.".into()));
        assert_eq!(rows[2], ("curl", true, "Found.".into()));
        let text = diagnostics(dir.as_os_str());
        assert!(text.contains("zip: MISSING\n") && text.contains(&format!("curl: {}\n", dir.join("curl").display())), "{text}");
        assert!(text.contains("\n\n[Log]\nFile: (memory only)\nBuffered lines: ") && text.contains("\nPrevious run: "), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
