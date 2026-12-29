// What History, the capture card and the floating preview do with a capture that is
// already a file, after AppContext's copyImageFromHistory, copyAsFromHistory and
// copyText. Each says how it went in a toast, in the original's words.

use crate::after;
use gpui::{App, AppContext, ClipboardItem, ClipboardKind};
use std::path::{Path, PathBuf};
use unisic_after::clipboard;
use unisic_i18n::{arg, tr, trc};
use unisic_kit::feedback::show_toast;

pub fn file_name(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The picture in `file` onto the clipboard.
pub fn copy_image(file: PathBuf, cx: &mut App) {
    let copy = cx.background_spawn(async move {
        let image = unisic_capture::image::open(&file).map_err(|_| arg(tr("Can't open %1 to copy"), &[&file_name(&file)]))?;
        after::copy_step(&image.into_rgba8())
    });
    cx.spawn(async move |cx| {
        let copied = copy.await;
        cx.update(|cx| match copied {
            Ok(png) => {
                after::copy_fallback(png, cx);
                show_toast(cx, tr("Image copied"), false);
            }
            Err(e) => show_toast(cx, e, true),
        });
    })
    .detach();
}

/// `file` itself onto the clipboard, as a file manager's Copy: a recording goes as
/// the file, never as its bytes.
pub fn copy_file(file: PathBuf, cx: &mut App) {
    let copy = cx.background_spawn(async move { clipboard::copy_file(&file).map_err(|_| file) });
    cx.spawn(async move |cx| {
        let copied = copy.await;
        cx.update(|cx| {
            if let Err(file) = copied {
                // No backend of ours here: the path, which is what a text field gets anyway.
                cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(file.to_string_lossy().into_owned()));
            }
            show_toast(cx, tr("Copied to clipboard"), false);
        });
    })
    .detach();
}

/// A history entry's file: a still as a picture, a recording as the file.
pub fn copy_entry(e: &unisic_history::Entry, cx: &mut App) {
    if e.file.as_os_str().is_empty() {
        return;
    }
    if e.kind == "image" { copy_image(e.file.clone(), cx) } else { copy_file(e.file.clone(), cx) }
}

/// An upload's link.
pub fn copy_link(url: String, cx: &mut App) {
    copy_text(url, cx);
    show_toast(cx, trc("HistoryPage", "Link copied"), false);
}

/// App.copyText. Says nothing: the caller words its own toast.
pub fn copy_text(text: String, cx: &mut App) {
    let copy = cx.background_spawn(async move { clipboard::copy_text(&text).map_err(|_| text) });
    cx.spawn(async move |cx| {
        if let Err(text) = copy.await {
            cx.update(|cx| cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(text)));
        }
    })
    .detach();
}
