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
/// scratch PNG of a capture that was not saved. `server` None is the active one.
pub fn upload(capture: &Capture, server: Option<String>, cx: &mut gpui::App) {
    match capture.handover_file() {
        Some((file, _)) => crate::upload::start(&file, server, cx),
        None => unisic_kit::feedback::show_toast(cx, "Upload failed: the capture could not be written", true),
    }
}

/// "Open the editor", and the card's Edit button: a fresh capture, Save writes a new file.
pub fn open_in_editor(capture: &Capture, cx: &mut gpui::App) {
    page_edit::editor::open_in_editor((*capture.image).clone(), None, cx);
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
            let mut open = std::fs::OpenOptions::new();
            open.write(true).create_new(true);
            // The temp folder is world-listable: the frame is the owner's alone, as in dragUri.
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
            let mut out = std::io::BufWriter::new(open.open(&file).ok()?);
            if self.image.write_to(&mut out, unisic_capture::image::ImageFormat::Png).is_err() || out.into_inner().is_err() {
                let _ = std::fs::remove_file(&file);
                return None;
            }
        }
        Some((file, false))
    }

    /// CaptureNotification::save: one that was not saved gets its file now (Open and Show
    /// in folder need it). False when that failed, which a toast says.
    pub fn save(&mut self, history: &Entity<Vec<Entry>>, cx: &mut gpui::App) -> bool {
        if self.file.is_some() {
            return true;
        }
        let options = options(cx);
        match save_step(&self.image, &options) {
            Ok((entry, _)) => {
                unisic_kit::feedback::show_toast(cx, format!("Saved {}", entry.file.display()), false);
                history.update(cx, |list, cx| remember(&entry, &options, list, cx));
                self.file = Some(entry.file.clone());
                self.entry = Some(entry);
                true
            }
            Err(e) => {
                eprintln!("unisic-gpui: {e}");
                unisic_kit::feedback::show_toast(cx, "Could not save the capture. Check the save folder in Settings", true);
                false
            }
        }
    }

    /// CaptureNotification::deleteCapture: to the trash, unless History has it starred,
    /// which a toast says (false).
    pub fn delete(&self, history: &Entity<Vec<Entry>>, cx: &mut gpui::App) -> bool {
        let Some(entry) = &self.entry else { return true };
        if history.read(cx).iter().any(|e| e.id() == entry.id() && e.favorite) {
            unisic_kit::feedback::show_toast(cx, "Not deleted: this capture is starred in History (unstar it first)", true);
            return false;
        }
        crate::delete(vec![entry.clone()], history.clone(), cx);
        true
    }
}

/// A saved capture joins the history list.
fn remember(entry: &Entry, options: &Options, list: &mut Vec<Entry>, cx: &mut gpui::Context<Vec<Entry>>) {
    list.insert(0, entry.clone());
    list.truncate(unisic_history::LIMIT);
    cx.notify();
    // %i% counts the captures saved under it.
    if options.template.contains("%i%") {
        unisic_kit::settings::set(cx, "filenameCounter", options.counter.saturating_add(1));
    }
}

/// A HOOK for a capture already on disk (History, the card): None until its session
/// ports the feature, and the controls that need it are drawn disabled until then.
pub type FileHook = Option<fn(&Path, &mut gpui::App)>;

/// History's Upload (App.uploadFromHistory).
pub const UPLOAD_FILE: FileHook = Some(crate::upload::upload_file);
/// HOOK, uploads session: show the QR code of an upload's link (App.showQr).
pub const SHOW_QR: Option<fn(&str, &mut gpui::App)> = None;
/// Opens this image in the editor, saving over it (App.editFromHistory).
pub const EDIT_FILE: FileHook = Some(|file, cx| page_edit::open::open_path(file.into(), cx));
/// Opens the trim window on this recording (App.openTrimRecording), through the router.
pub const TRIM_FILE: FileHook = Some(|file, cx| page_edit::open::open_path(file.into(), cx));
/// HOOK: pin this image as a floating preview (App.previewFromHistory).
pub const PREVIEW_FILE: FileHook = None;
/// HOOK: copy the text found in this image (App.ocrFile).
pub const OCR_FILE: FileHook = None;
/// HOOK: print this image (App.printFromHistory).
pub const PRINT_FILE: FileHook = None;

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
/// The capture joins `history` as soon as it is saved. `inhibited`: the desktop held
/// notifications back when the capture began.
pub async fn finish(image: Image, history: &Entity<Vec<Entry>>, inhibited: bool, cx: &mut impl AppContext) -> Option<String> {
    // The shutter the moment it lands: a full screen shot shows nothing else.
    let options = history.read_with(cx, |_, cx| {
        unisic_shell::sound::capture(cx);
        options(cx)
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
            remember(entry, &options, list, cx);
        }
        copy_fallback(png, cx);
        if options.upload {
            upload(&capture, None, cx);
        }
        if options.open_editor {
            open_in_editor(&capture, cx);
        }
        let flag = |name| unisic_kit::settings::flag(cx, name);
        match shown_as(flag("showNotifications"), options.popup, inhibited && flag("muteOnFullscreen")) {
            Some(true) => crate::card::show(capture, cx.entity(), &options, cx),
            Some(false) => crate::card::notify(capture, cx.entity(), &options, cx),
            None => {}
        }
    });
    (!problems.is_empty()).then(|| problems.join("; "))
}

/// AppContext::showCaptureNotification's choice: Some(true) the card, Some(false) the
/// desktop's notification, None nothing. The master switch silences both; only the
/// card keeps off a fullscreen app (`muted`), the server judges its own.
pub(crate) fn shown_as(notifications: bool, card: bool, muted: bool) -> Option<bool> {
    (notifications && !(card && muted)).then_some(card)
}

#[test]
fn an_unsaved_capture_is_handed_over_as_a_png_only_its_owner_reads() {
    let capture = Capture { image: Arc::new(Image::from_pixel(3, 2, unisic_capture::image::Rgba([9, 8, 7, 255]))), file: None, entry: None };
    let (file, own) = capture.handover_file().unwrap();
    assert!(!own);
    assert_eq!(unisic_capture::image::open(&file).unwrap().to_rgba8(), *capture.image);
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
    assert_eq!(capture.handover_file().unwrap().0, file);
    std::fs::remove_file(file).unwrap();
}

#[test]
fn the_master_switch_silences_both_and_a_fullscreen_app_only_the_card() {
    assert_eq!([shown_as(false, true, false), shown_as(false, false, false)], [None, None]);
    assert_eq!([shown_as(true, true, false), shown_as(true, false, false)], [Some(true), Some(false)]);
    assert_eq!([shown_as(true, true, true), shown_as(true, false, true)], [None, Some(false)]);
}

/// `--output` on the command line: exactly that file (see save_exact), and the history.
pub fn save_cli(image: &Image, output: &Path, format: &str) -> Result<PathBuf, String> {
    let path = save::save_exact(image, output, format).map_err(|e| e.to_string())?;
    unisic_history::record(&path, image);
    Ok(path)
}
