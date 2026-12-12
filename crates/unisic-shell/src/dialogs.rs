// The System check dialog, after USystemCheck.qml and AppContext::dependencyReport.
// The Welcome tour's body is in welcome.rs; both share the overlay and its keys.

use gpui::{AnyElement, App, ClipboardItem, KeyDownEvent, MouseButton, Window, div, prelude::*, px, rgb};
use unisic_kit::kit::{Variant, button};
use unisic_kit::theme::*;

use crate::Shell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    SystemCheck,
    Welcome,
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
    out
}

pub fn show(dialog: Dialog, cx: &mut App) {
    set(Some(dialog), cx);
}

fn set(dialog: Option<Dialog>, cx: &mut App) {
    if cx.has_global::<Shell>() {
        let shell = cx.global_mut::<Shell>();
        shell.dialog = dialog;
        shell.step = 0;
        cx.refresh_windows();
    }
}

/// UNISIC_GPUI_DIALOG=system-check or welcome[:<step>] opens it at startup, for a
/// look without a click.
pub(crate) fn from_env() -> (Option<Dialog>, usize) {
    let spec = std::env::var("UNISIC_GPUI_DIALOG").unwrap_or_default();
    match spec.split_once(':').unwrap_or((&spec, "0")) {
        ("system-check", _) => (Some(Dialog::SystemCheck), 0),
        ("welcome", step) => (Some(Dialog::Welcome), step.parse().unwrap_or(0).min(crate::welcome::STEPS - 1)),
        _ => (None, 0),
    }
}

fn key(dialog: Dialog, e: &KeyDownEvent, cx: &mut App) {
    // A listening recorder owns every key, Escape included.
    if cx.global::<Shell>().hotkeys.recording.is_some() {
        return;
    }
    match (dialog, e.keystroke.key.as_str()) {
        (_, "escape") => set(None, cx),
        (Dialog::Welcome, "enter" | "right") => crate::welcome::go(1, cx),
        (Dialog::Welcome, "left") => crate::welcome::go(-1, cx),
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
    let shell = cx.global::<Shell>();
    let body = match dialog {
        Dialog::SystemCheck => system_check(),
        Dialog::Welcome => crate::welcome::body(shell).into_any_element(),
    };
    Some(
        div()
            .id("dialog")
            .track_focus(&focus)
            .on_key_down(move |e, _, cx| key(dialog, e, cx))
            .absolute()
            .inset_0()
            .occlude()
            .child(body)
            .into_any_element(),
    )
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
                .child(button("system-check-close", "Got it", "", Variant::Filled, true).on_click(|_, _, cx| set(None, cx))),
        );
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(SPACING_XL))
        .bg(MODAL_SCRIM)
        .on_mouse_down(MouseButton::Left, |_, _, cx| set(None, cx))
        .child(card)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        std::fs::remove_dir_all(dir).unwrap();
    }
}
