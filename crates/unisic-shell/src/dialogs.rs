// The System check dialog, after USystemCheck.qml and AppContext::dependencyReport.
// shortcut: the Welcome dialog (UWelcome.qml) is not ported; Dialog gets a variant when it is.

use gpui::{AnyElement, App, ClipboardItem, MouseButton, div, prelude::*, px, rgb};
use unisic_kit::kit::{Variant, button};
use unisic_kit::theme::*;

use crate::Shell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    SystemCheck,
}

// RuntimeTools::required. The QtMultimedia and OCR rows have no counterpart here yet.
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
    TOOLS.into_iter().map(row).collect()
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
        cx.global_mut::<Shell>().dialog = dialog;
        cx.refresh_windows();
    }
}

/// UNISIC_GPUI_DIALOG=system-check opens it at startup, for a look without a click.
pub(crate) fn from_env() -> Option<Dialog> {
    (std::env::var("UNISIC_GPUI_DIALOG").ok()? == "system-check").then_some(Dialog::SystemCheck)
}

/// The open dialog with its scrim, to lay over the whole window as the last child.
pub fn overlay(cx: &App) -> Option<AnyElement> {
    let Dialog::SystemCheck = cx.try_global::<Shell>()?.dialog?;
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
    // shortcut: closes on a press outside or "Got it", not on Escape; the dialog takes
    // no focus. Give it a focus handle when the kit grows a shared modal.
    Some(
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(SPACING_XL))
            .bg(MODAL_SCRIM)
            .on_mouse_down(MouseButton::Left, |_, _, cx| set(None, cx))
            .child(card)
            .into_any_element(),
    )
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
