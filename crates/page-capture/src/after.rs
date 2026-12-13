// What happens to a capture once it exists, after AppContext::finishCapture in
// unisic/src/AppContext.cpp: save, clipboard, upload, editor, each on its own, none
// waiting for another. The card that reports it is card.rs.

use crate::options;
use gpui::{AppContext, ClipboardItem, Entity};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use unisic_after::{Options, clipboard, save};
use unisic_capture::Image;
use unisic_history::{Entry, label::Zoned};

/// A finished capture, as the hooks and the card get it.
#[derive(Clone)]
pub struct Capture {
    pub image: Arc<Image>,
    /// Where it was saved; None with "Save to disk" off or after a failed save.
    pub file: Option<PathBuf>,
    /// Its history entry, when it was saved.
    pub entry: Option<Entry>,
}

/// "Upload to the server", and the card's Upload button: the saved file goes up, or a
/// scratch PNG of a capture that was not saved. `server` None is the active one; `auto`
/// is the capture's own step, the one whose saved file may go to the trash after.
pub fn upload(capture: &Capture, server: Option<String>, auto: bool, cx: &mut gpui::App) {
    match capture.handover_file() {
        Some((file, saved)) => crate::upload::start(&file, server, auto && saved, cx),
        None => unisic_kit::feedback::show_toast(cx, "Upload failed: the capture could not be written", true),
    }
}

/// "Open the editor", and the card's Edit button: a fresh capture, Save writes a new file.
pub fn open_in_editor(capture: &Capture, cx: &mut gpui::App) {
    page_edit::editor::open_in_editor((*capture.image).clone(), None, cx);
}

/// AppContext::ocrImage: the text in `image`, a barcode's payload first, to the clipboard,
/// with the toasts the editor's Copy text shows.
pub fn read_text(image: impl Into<std::sync::Arc<Image>>, cx: &mut gpui::App) {
    let image = image.into();
    use page_edit::editor::session::{copy_text_blocking, copy_text_done, copy_text_started};
    let toast = |after: page_edit::editor::session::After, important: bool, cx: &mut gpui::App| {
        if let Some(text) = after.copy {
            crate::files::copy_text(text, cx);
        }
        if let Some(text) = after.toast {
            unisic_kit::feedback::show_toast(cx, text, important);
        }
    };
    toast(copy_text_started(), false, cx);
    let options = page_edit::editor::session::ocr_options(cx);
    let read = cx.background_spawn(async move { copy_text_blocking(&image, &options) });
    cx.spawn(async move |cx| {
        let result = read.await;
        let failed = result.is_err();
        cx.update(|cx| toast(copy_text_done(result), failed, cx));
    })
    .detach();
}

impl Capture {
    /// The capture as a file: its own when it was saved (true), else a scratch PNG,
    /// as CaptureNotification::dragUri writes.
    // shortcut: the scratch PNG is encoded on the calling thread, some 100 ms for a 4K
    // shot; move it off when that is felt.
    pub fn handover_file(&self) -> Option<(PathBuf, bool)> {
        if let Some(file) = self.file.clone().filter(|f| f.exists()) {
            return Some((file, true));
        }
        let file = std::env::temp_dir().join(format!("unisic-capture-{}-{:p}.png", std::process::id(), Arc::as_ptr(&self.image)));
        if !file.exists() {
            self.image.save(&file).ok()?;
        }
        Some((file, false))
    }
}

/// A HOOK for a capture already on disk (History, the card): None until its session
/// ports the feature, and the controls that need it are drawn disabled until then.
pub type FileHook = Option<fn(&Path, &mut gpui::App)>;

/// History's Upload (App.uploadFromHistory).
pub const UPLOAD_FILE: FileHook = Some(crate::upload::upload_file);
/// Shows the QR code of an upload's link (App.showQr).
pub const SHOW_QR: Option<fn(&str, &mut gpui::App)> = Some(crate::preview::show_qr);
/// Opens this image in the editor, saving over it (App.editFromHistory).
pub const EDIT_FILE: FileHook = Some(|file, cx| page_edit::open::open_path(file.into(), cx));
/// Opens the trim window on this recording (App.openTrimRecording), through the router.
pub const TRIM_FILE: FileHook = Some(|file, cx| page_edit::open::open_path(file.into(), cx));
/// HOOK: pin this image as a floating preview (App.previewFromHistory).
pub const PREVIEW_FILE: FileHook = None;
/// Copies the text found in this image (App.ocrFile).
pub const OCR_FILE: FileHook = Some(page_edit::editor::session::ocr_file);
/// Prints this image (App.printFromHistory).
pub const PRINT_FILE: FileHook = Some(page_edit::print::print_file);

fn save_step(image: &Image, options: &Options) -> Result<(Entry, Option<String>), String> {
    let saved = save::save_auto(image, options, unisic_capture::default_folder().as_deref(), &Zoned::now())
        .map_err(|e| format!("Could not save the capture: {e}"))?;
    // The thumbnail is made here too, while the picture is still in memory.
    Ok((unisic_history::record(&saved.path, image), saved.note))
}

/// Ok(None) when a backend of ours took it, Ok(Some(png)) for gpui's clipboard to try.
pub fn copy_step(image: &Image) -> Result<Option<Vec<u8>>, String> {
    let png = save::encode(image, "png", 100).map_err(|e| format!("Could not copy the capture: {e}"))?.bytes;
    match clipboard::copy_image(png.clone()) {
        Ok(_) => Ok(None),
        Err(_) => Ok(Some(png)),
    }
}

/// The other half of `copy_step`, on the UI thread.
pub fn copy_fallback(png: Option<Vec<u8>>, cx: &mut gpui::App) {
    if let Some(png) = png {
        // No backend of ours here (Windows, macOS, X11): the platform clipboard.
        cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(gpui::ImageFormat::Png, png)));
    }
}

/// Runs the steps that are switched on and returns what went wrong, if anything.
/// The capture joins `history` as soon as it is saved.
pub async fn finish(image: Image, history: &Entity<Vec<Entry>>, cx: &mut impl AppContext) -> Option<String> {
    let options = history.update(cx, |_, cx| {
        let mut options = options(cx);
        options.copy |= cx.try_global::<crate::region::CopyAsked>().is_some_and(|c| c.0);
        cx.set_global(crate::region::CopyAsked(false));
        options
    });
    let image = Arc::new(image);
    // Both start now; neither waits for the other.
    let save = options.save.then(|| {
        let (image, options) = (image.clone(), options.clone());
        cx.background_spawn(async move { save_step(&image, &options) })
    });
    let copy = options.copy.then(|| {
        let image = image.clone();
        cx.background_spawn(async move { copy_step(&image) })
    });
    let mut problems = Vec::new();
    let mut capture = Capture { image, file: None, entry: None };
    match save {
        Some(save) => match save.await {
            Ok((entry, note)) => {
                problems.extend(note);
                capture.file = Some(entry.file.clone());
                capture.entry = Some(entry);
            }
            Err(e) => problems.push(e),
        },
        None => {}
    }
    let png = match copy {
        Some(copy) => copy.await.unwrap_or_else(|e| {
            problems.push(e);
            None
        }),
        None => None,
    };
    history.update(cx, |list, cx| {
        if let Some(entry) = &capture.entry {
            list.insert(0, entry.clone());
            unisic_history::cap(list);
            cx.notify();
            // %i% counts the captures saved under it.
            if options.template.contains("%i%") {
                unisic_kit::settings::set(cx, "filenameCounter", options.counter.saturating_add(1));
            }
        }
        copy_fallback(png, cx);
        if options.upload {
            upload(&capture, None, true, cx);
        }
        if options.open_editor {
            open_in_editor(&capture, cx);
        }
        if options.popup {
            crate::card::show(capture, cx.entity(), &options, cx);
        }
    });
    (!problems.is_empty()).then(|| problems.join("; "))
}

/// `--output` on the command line: exactly that file (see save_exact), and the history.
pub fn save_cli(image: &Image, output: &Path, format: &str) -> Result<PathBuf, String> {
    let path = save::save_exact(image, output, format).map_err(|e| e.to_string())?;
    unisic_history::record(&path, image);
    Ok(path)
}
