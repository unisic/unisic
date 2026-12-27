// What happens to a capture once it exists, after AppContext::finishCapture in
// unisic/src/AppContext.cpp: save, clipboard, upload, editor, each on its own, none
// waiting for another. The card that reports it is card.rs.

use gpui::{App, AppContext, ClipboardItem, Entity, TaskExt as _};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};
use unisic_after::{Options, clipboard, save, template};
use unisic_capture::Image;
use unisic_history::{Entry, label::Zoned};
use unisic_i18n::{arg, tr};
use unisic_kit::feedback::show_toast;
use unisic_shell::Action;

/// How long a scratch PNG outlives its card: a program it was dropped on may read it only
/// when the user sends it.
const KEEP: Duration = Duration::from_secs(10 * 60);

/// A finished capture, as the hooks and the card get it.
#[derive(Clone)]
pub struct Capture {
    pub image: Arc<Image>,
    /// Where it was saved; None with "Save to disk" off or after a failed save.
    pub file: Option<PathBuf>,
    /// Its history entry; every capture has one, a saved one or not.
    pub entry: Option<Entry>,
    /// Its file name from the template, which an upload of an unsaved capture takes.
    pub name: String,
}

/// The card's Upload button: the capture's pixels in the upload format, to `server`
/// alone or to the active one and its failure chain.
pub fn upload(capture: &Capture, server: Option<String>, cx: &mut gpui::App) {
    let only = server.is_some();
    crate::upload::start(crate::upload::Send { server, only, ..capture.send() }, cx);
}

/// The editor `open_in_editor` opened last, and the capture in it. Weak: it keeps no
/// pixels alive, and while it lives no later capture gets the same address.
struct Editing(std::sync::Weak<Image>, gpui::WindowHandle<page_edit::editor::Editor>);

impl gpui::Global for Editing {}

/// "Open the editor", and the card's Edit button: a fresh capture, Save writes a new file.
/// The editor "Open the editor" put up for this capture comes forward instead of a second.
pub fn open_in_editor(capture: &Capture, cx: &mut gpui::App) {
    let open = cx.try_global::<Editing>().filter(|e| std::ptr::eq(e.0.as_ptr(), Arc::as_ptr(&capture.image))).map(|e| e.1);
    if open.is_some_and(|window| window.update(cx, |_, window, _| window.activate_window()).is_ok()) {
        return;
    }
    let opened = page_edit::editor::open(capture.image.clone(), None, cx);
    let image = Arc::downgrade(&capture.image);
    cx.spawn(async move |cx| {
        let window = opened.await?;
        cx.update(|cx| cx.set_global(Editing(image, window)));
        gpui::Result::<()>::Ok(())
    })
    .detach_and_log_err(cx);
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
    /// What an upload of this capture is found by: its file, else its scratch PNG's path.
    pub fn key(&self) -> PathBuf {
        self.file.clone().unwrap_or_else(|| self.scratch())
    }

    /// Where `handover_file` writes the scratch PNG, named by the history entry. The image's
    /// address alone is reused once it is freed, and a later capture there would take this
    /// one's PNG and upload state. `scratch_pid` reads the name back.
    fn scratch(&self) -> PathBuf {
        let id = self.entry.as_ref().map_or(0, Entry::id);
        std::env::temp_dir().join(format!("unisic-capture-{}-{id}-{:p}.png", std::process::id(), Arc::as_ptr(&self.image)))
    }

    /// The card of this capture is gone: its scratch PNG goes once it has been out of use,
    /// no preview showing it, for all of `KEEP`.
    pub(crate) fn drop_scratch(&self, cx: &mut App) {
        let file = self.scratch();
        if !file.exists() {
            return;
        }
        cx.spawn(async move |cx| {
            loop {
                let used = cx.update(|cx| crate::preview::shows(&file, cx));
                cx.background_executor().timer(KEEP).await;
                if !used && !cx.update(|cx| crate::preview::shows(&file, cx)) {
                    break;
                }
            }
            let _ = std::fs::remove_file(file);
        })
        .detach();
    }

    /// The upload of this capture to the active server: its pixels, under its file's
    /// name, the link on its entry. A recording goes up as its file; its image is the poster.
    pub fn send(&self) -> crate::upload::Send {
        let name = self.file.as_deref().map_or_else(|| self.name.clone(), crate::files::file_name);
        let still = self.entry.as_ref().is_none_or(|e| e.kind == "image") || self.file.is_none();
        crate::upload::Send {
            key: self.key(),
            image: still.then(|| (self.image.clone(), name)),
            entry: self.entry.as_ref().map(Entry::id),
            server: None,
            only: false,
            trash: false,
        }
    }

    /// The capture as a file: its own when it was saved (true), else a scratch PNG,
    /// as CaptureNotification::dragUri writes.
    // shortcut: the scratch PNG is encoded on the calling thread, some 100 ms for a 4K
    // shot; move it off when that is felt.
    pub fn handover_file(&self) -> Option<(PathBuf, bool)> {
        if let Some(file) = self.file.clone().filter(|f| f.exists()) {
            return Some((file, true));
        }
        let file = self.scratch();
        if !file.exists() {
            let mut open = std::fs::OpenOptions::new();
            open.write(true).create_new(true);
            // The temp folder is world-listable: the frame is the owner's alone, as in dragUri.
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
            let png = save::encode(&self.image, "png", 100).ok()?.bytes;
            if open.open(&file).ok()?.write_all(&png).is_err() {
                let _ = std::fs::remove_file(&file);
                return None;
            }
        } else if let Ok(png) = std::fs::File::options().write(true).open(&file) {
            // Handed over again: `sweep` spares it for another `KEEP`.
            let _ = png.set_modified(std::time::SystemTime::now());
        }
        Some((file, false))
    }

    /// CaptureNotification::save: an image that was not saved gets its file now (Open and
    /// Show in folder need it), on the history entry it already has. False when there is
    /// none, which a toast says when the save failed.
    pub fn save(&mut self, history: &Entity<Vec<Entry>>, cx: &mut gpui::App) -> bool {
        // A recording's image is only its poster frame, never the recording.
        if self.file.is_some() || self.entry.as_ref().is_some_and(|e| e.kind != "image") {
            return self.file.is_some();
        }
        let options = Options { save: true, ..crate::options(cx) };
        let stem = Path::new(&self.name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(file) = save_file(&self.image, &options, &stem, None, None).0 else {
            show_toast(cx, tr("Could not save the capture. Check the save folder in Settings"), true);
            return false;
        };
        if let Some(entry) = &mut self.entry {
            let id = entry.id();
            if let Err(e) = unisic_history::Store::default_location().and_then(|store| store.set_file_by_id(id, &file)) {
                eprintln!("unisic: capture history: {e}");
            }
            entry.file = file.clone();
            history.update(cx, |list, cx| {
                list.iter_mut().filter(|e| e.id() == id).for_each(|e| e.file = file.clone());
                cx.notify();
            });
        }
        show_toast(cx, arg(tr("Saved %1"), &[&file.display()]), false);
        self.file = Some(file);
        true
    }

    /// CaptureNotification::deleteCapture: the file to the trash, unless History has it
    /// starred, which a toast says (false).
    pub fn delete(&self, history: &Entity<Vec<Entry>>, cx: &mut gpui::App) -> bool {
        let Some(entry) = self.entry.as_ref().filter(|_| self.file.is_some()) else { return true };
        if history.read(cx).iter().any(|e| e.id() == entry.id() && e.favorite) {
            unisic_kit::feedback::show_toast(cx, tr("Not deleted: this capture is starred in History (unstar it first)"), true);
            return false;
        }
        crate::delete(vec![entry.clone()], history.clone(), cx);
        true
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
/// The trim window reads no WebP.
pub fn trims(file: &Path) -> bool {
    file.extension().is_none_or(|e| !e.eq_ignore_ascii_case("webp"))
}

/// Opens the trim window on this recording (App.openTrimRecording), through the router.
pub const TRIM_FILE: FileHook = Some(|file, cx| page_edit::open::open_path(file.into(), cx));
/// HOOK: pin this image as a floating preview (App.previewFromHistory).
pub const PREVIEW_FILE: FileHook = None;
/// Copies the text found in this image (App.ocrFile).
pub const OCR_FILE: FileHook = Some(page_edit::editor::session::ocr_file);
/// Prints this image (App.printFromHistory).
pub const PRINT_FILE: FileHook = Some(page_edit::print::print_file);

/// The capture on disk, as saveImageAuto (into the save folder) or saveImageExact (the
/// file the dialog picked) save it, then over the size limit converted, and its history
/// entry, which an unsaved capture gets too. Err is the toast that says what failed.
fn save_step(image: &Image, options: &Options, stem: &str, chosen: Option<&Path>, png: &Png) -> (Entry, Vec<(String, bool)>) {
    let (file, said) = save_file(image, options, stem, chosen, Some(png));
    // Counted before the history entry: the Statistics row reads the file again when the
    // capture lands in the history.
    unisic_history::stats::count();
    // The thumbnail is made here too, while the picture is still in memory.
    (unisic_history::record(file.as_deref().unwrap_or(Path::new("")), image), said)
}

/// `save_step` without the history entry: the file, and the toasts that go with it. With a
/// `png` it may wait for another step's encode, so the UI thread passes None.
fn save_file(image: &Image, options: &Options, stem: &str, chosen: Option<&Path>, png: Option<&Png>) -> (Option<PathBuf>, Vec<(String, bool)>) {
    let mut said = Vec::new();
    let saved = if !options.save {
        None
    } else if let Some(chosen) = chosen {
        save::save_chosen(image, chosen, &options.format, options.quality)
            .inspect_err(|e| {
                unisic_log::error(format_args!("save to {}: {e}", chosen.display()));
                said.push((arg(tr("Could not save to %1"), &[&chosen.display()]), true))
            })
            .ok()
    } else {
        let folder = options.folder.clone().or_else(unisic_capture::default_folder).unwrap_or_default();
        let mut dir = folder.clone();
        if options.date_subfolders {
            dir.push(Zoned::now().strftime("%Y-%m").to_string());
        }
        let named = match png.filter(|_| template::save_format(&options.format) == "png") {
            Some(png) => encode_once(image, png)
                .map_err(std::io::Error::other)
                .and_then(|png| save::write_named(&png, &dir, stem, "png"))
                .map(|path| save::Saved { path, note: None }),
            None => save::save_named(image, &dir, stem, &options.format, options.quality),
        };
        named
            .inspect_err(|e| {
                unisic_log::error(format_args!("save to {}: {e}", dir.display()));
                said.push((arg(tr("Could not save to %1. Check the save folder in Settings"), &[&folder.display()]), true))
            })
            .ok()
    };
    let file = saved.map(|saved| {
        said.extend(saved.note.map(|note| (note, false)));
        saved.path
    });
    (file, said)
}

/// One capture's PNG, which the clipboard, the file and "Copy last capture" share.
type Png = OnceLock<Result<Arc<[u8]>, String>>;

/// The PNG of `image`, encoded by whichever step asks first. The others wait for it, so
/// never on the UI thread.
fn encode_once(image: &Image, png: &Png) -> Result<Arc<[u8]>, String> {
    png.get_or_init(|| save::encode(image, "png", 100).map(|png| png.bytes.into()).map_err(|e| e.to_string())).clone()
}

/// Ok(None) when a backend of ours took it, Ok(Some(png)) for gpui's clipboard to try.
pub fn copy_step(image: &Image) -> Result<Option<Vec<u8>>, String> {
    copy_shared(image, &Png::new())
}

fn copy_shared(image: &Image, png: &Png) -> Result<Option<Vec<u8>>, String> {
    let png = encode_once(image, png).map_err(|e| arg(tr("Could not copy the capture: %1"), &[&e]))?;
    Ok(clipboard::copy_image(png.to_vec()).err().map(|_| png.to_vec()))
}

/// The newest capture as a PNG, for "Copy last capture" (m_lastCaptureData): the bytes,
/// not a 4K picture held whole in memory.
struct LastCapture(Arc<[u8]>);

impl gpui::Global for LastCapture {}

/// The PNG "Copy last capture" copies, None before the first capture.
pub fn last_capture(cx: &gpui::App) -> Option<Arc<[u8]>> {
    cx.try_global::<LastCapture>().map(|last| last.0.clone())
}

pub fn set_last_capture(png: Arc<[u8]>, cx: &mut gpui::App) {
    cx.set_global(LastCapture(png));
}

/// AppContext::copyLastCapture.
pub fn copy_last(cx: &mut gpui::App) {
    let Some(png) = cx.try_global::<LastCapture>().map(|last| last.0.clone()) else {
        return show_toast(cx, tr("No capture to copy yet"), true);
    };
    cx.spawn(async move |cx| {
        let left = cx.background_spawn(async move { clipboard::copy_image(png.to_vec()).err().map(|_| png.to_vec()) }).await;
        cx.update(|cx| {
            copy_fallback(left, cx);
            show_toast(cx, tr("Copied to clipboard"), false);
        });
    })
    .detach();
}

/// The other half of `copy_step`, on the UI thread.
pub fn copy_fallback(png: Option<Vec<u8>>, cx: &mut gpui::App) {
    if let Some(png) = png {
        // No backend of ours here (Windows, macOS, X11): the platform clipboard.
        cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(gpui::ImageFormat::PNG, png)));
    }
}

fn copy_done(copied: Result<Option<Vec<u8>>, String>, cx: &mut gpui::App) {
    match copied {
        Ok(png) => copy_fallback(png, cx),
        Err(e) => show_toast(cx, e, true),
    }
}

/// finishCapture: runs the steps that are switched on, each saying what went wrong in a
/// toast. `task` is the capture action a hotkey started, whose task preset applies. The
/// capture joins `history` whether it was saved or not. `inhibited`: the desktop held
/// notifications back when the capture began.
pub async fn finish(image: Image, history: &Entity<Vec<Entry>>, task: Option<Action>, inhibited: bool, cx: &mut impl AppContext) {
    let (options, stamp) = history.update(cx, |_, cx| {
        // The shutter the moment it lands: a full screen shot shows nothing else.
        unisic_shell::sound::capture(cx);
        let mut options = crate::options_for(task, cx);
        if options.template.contains("%i%") {
            unisic_kit::settings::set(cx, "filenameCounter", options.counter.saturating_add(1));
        }
        let front = cx.try_global::<crate::Front>().and_then(|f| f.0.clone()).unwrap_or_default();
        options.template = template::with_app(&options.template, &front.title, &front.process);
        options.copy |= cx.try_global::<crate::region::CopyAsked>().is_some_and(|c| c.0);
        cx.set_global(crate::region::CopyAsked(false));
        (options, watermark(cx))
    });
    // Once, before the steps fan out: each of them gets the stamped picture.
    let image = match stamp {
        Some(stamp) => cx.background_spawn(async move { stamp(image) }).await,
        None => image,
    };
    let image = Arc::new(image);
    let shared = Arc::new(Png::new());
    let last = {
        let (image, shared) = (image.clone(), shared.clone());
        cx.background_spawn(async move { encode_once(&image, &shared).ok() })
    };
    let made = history.update(cx, |_, cx| crate::card::make_ready(&image, &options, cx));
    // One name per capture: the save and the upload must agree.
    let stem = template::expand(&options.template, options.counter, &Zoned::now());
    let name = format!("{stem}.{}", template::extension_for(&options.format));
    let mut copy = options.copy.then(|| {
        let (image, shared) = (image.clone(), shared.clone());
        cx.background_spawn(async move { copy_shared(&image, &shared) })
    });
    // The dialog's Cancel skips the save without a word; the capture stays in the history.
    let chosen = match options.save && options.ask_where {
        true => {
            let mut dir = options.folder.clone().or_else(unisic_capture::default_folder).unwrap_or_default();
            if options.date_subfolders {
                dir.push(Zoned::now().strftime("%Y-%m").to_string());
            }
            let _ = std::fs::create_dir_all(&dir);
            let asked = history.update(cx, |_, cx| {
                let asked = cx.prompt_for_new_path_with(&dir, Some(&name), Some(tr("Save capture")), &unisic_kit::dialog::name_filters(tr("Images (*.png *.jpg *.jpeg *.webp)")));
                cx.spawn(async move |_, cx| unisic_kit::dialog::answer(asked, cx).await)
            });
            Some(asked.await)
        }
        false => None,
    };
    let saving = Options { save: options.save && chosen.as_ref().is_none_or(Option::is_some), ..options.clone() };
    let (entry, said) = {
        let image = image.clone();
        cx.background_spawn(async move { save_step(&image, &saving, &stem, chosen.flatten().as_deref(), &shared) }).await
    };
    // An upload may put its link on the clipboard, which has to land after the picture.
    let first = match copy.take_if(|_| options.upload) {
        Some(copy) => Some(copy.await),
        None => None,
    };
    history.update(cx, |list, cx| {
        let file = Some(entry.file.clone()).filter(|f| !f.as_os_str().is_empty());
        let capture = Capture { image, file, entry: Some(entry.clone()), name };
        for (text, important) in said {
            show_toast(cx, text, important);
        }
        if let Some(path) = capture.file.as_ref().filter(|_| options.open_after_save) {
            cx.open_with_system(path);
        }
        if let Some(copied) = first {
            copy_done(copied, cx);
        }
        list.insert(0, entry);
        unisic_history::cap(list);
        cx.notify();
        page_settings::stats_changed(cx);
        crate::action::run(capture.file.as_deref(), Some(capture.image.clone()), cx);
        present(capture.clone(), cx.entity(), &options, inhibited, made, cx);
        if options.upload {
            let trash = capture.file.is_some();
            crate::upload::start(crate::upload::Send { server: options.server.clone(), trash, ..capture.send() }, cx);
        } else if let Some(path) = &capture.file {
            show_toast(cx, arg(tr("Saved %1"), &[&path.display()]), false);
        }
        if options.open_editor {
            open_in_editor(&capture, cx);
        }
        unisic_shell::forceblur::warn(cx);
    });
    // After the card, which has no need to wait for the clipboard.
    if let Some(copy) = copy {
        let copied = copy.await;
        history.update(cx, |_, cx| copy_done(copied, cx));
    }
    if let Some(png) = last.await {
        history.update(cx, |_, cx| cx.set_global(LastCapture(png)));
    }
}

/// The scratch PNGs no card is left to remove: those of dead processes now, this one's at
/// its quit.
pub(crate) fn sweep_scratch(cx: &mut App) {
    cx.background_spawn(async { sweep(&std::env::temp_dir(), KEEP, |pid| !unisic_settings::alive(pid)) }).detach();
    cx.on_app_quit(|_| {
        sweep(&std::env::temp_dir(), KEEP, |pid| pid == std::process::id());
        async {}
    })
    .detach();
}

/// Removes the scratch PNGs in `dir` of every process that is `gone`, but none written
/// within `keep`: one dropped on a program just before the quit may still be read, and the
/// next start takes it.
fn sweep(dir: &Path, keep: Duration, gone: impl Fn(u32) -> bool) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = || entry.metadata().is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|age| age >= keep)));
        if entry.file_name().to_str().and_then(scratch_pid).is_some_and(&gone) && old() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The process a scratch PNG is named after, None for any other file.
fn scratch_pid(name: &str) -> Option<u32> {
    let mut parts = name.strip_prefix("unisic-capture-")?.strip_suffix(".png")?.splitn(3, '-');
    let pid = parts.next()?.parse().ok()?;
    parts.next()?.parse::<i128>().ok()?;
    u64::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok()?;
    Some(pid)
}

/// AppContext::showCaptureNotification's choice: Some(true) the card, Some(false) the
/// desktop's notification, None nothing. The master switch silences both; only the
/// card keeps off a fullscreen app (`muted`), the server judges its own.
pub(crate) fn shown_as(notifications: bool, card: bool, muted: bool) -> Option<bool> {
    (notifications && !(card && muted)).then_some(card)
}

/// Shows `capture` as `shown_as` decides, for a capture and a finished recording alike.
/// `made`: what `card::make_ready` has begun for it.
pub fn present(capture: Capture, history: Entity<Vec<Entry>>, options: &Options, inhibited: bool, made: Option<gpui::Task<crate::card::Ready>>, cx: &mut App) {
    let flag = |name| unisic_kit::settings::flag(cx, name);
    match shown_as(flag("showNotifications"), options.popup, inhibited && flag("muteOnFullscreen")) {
        Some(true) => crate::card::show(capture, history, options, made, cx),
        Some(false) => crate::card::notify(capture, history, options, cx),
        None => {}
    }
}

#[test]
fn an_unsaved_capture_is_handed_over_as_a_png_only_its_owner_reads() {
    let capture = Capture { image: Arc::new(Image::from_pixel(3, 2, unisic_capture::image::Rgba([9, 8, 7, 255]))), file: None, entry: None, name: String::new() };
    let (file, own) = capture.handover_file().unwrap();
    assert!(!own);
    assert_eq!(unisic_capture::image::open(&file).unwrap().to_rgba8(), *capture.image);
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
    let png = std::fs::File::options().write(true).open(&file).unwrap();
    png.set_modified(std::time::SystemTime::now() - KEEP * 2).unwrap();
    assert_eq!(capture.handover_file().unwrap().0, file);
    assert!(png.metadata().unwrap().modified().unwrap().elapsed().unwrap() < KEEP, "a second drag keeps it from the sweep");
    std::fs::remove_file(file).unwrap();
}

#[gpui::test]
fn a_scratch_png_outlives_its_card_by_a_while_and_a_saved_file_for_good(cx: &mut gpui::TestAppContext) {
    let image = Arc::new(Image::from_pixel(3, 2, unisic_capture::image::Rgba([9, 8, 7, 255])));
    let mut capture = Capture { image, file: None, entry: None, name: String::new() };
    let (scratch, _) = capture.handover_file().unwrap();
    // Saved after it was handed over.
    let saved = std::env::temp_dir().join(format!("unisic saved capture test {}.png", std::process::id()));
    std::fs::copy(&scratch, &saved).unwrap();
    capture.file = Some(saved.clone());
    cx.update(|cx| capture.drop_scratch(cx));
    cx.run_until_parked();
    cx.executor().advance_clock(KEEP - Duration::from_secs(1));
    assert!(scratch.exists());
    cx.executor().advance_clock(Duration::from_secs(2));
    assert!(!scratch.exists() && saved.exists());
    // A saved file that is gone is not written again in its place.
    std::fs::remove_file(&saved).unwrap();
    assert_eq!(capture.handover_file().unwrap(), (scratch.clone(), false));
    assert!(!saved.exists());
    std::fs::remove_file(scratch).unwrap();
}

#[test]
fn the_sweep_takes_only_old_scratch_pngs_of_processes_that_are_gone() {
    let dir = std::env::temp_dir().join(format!("unisic-page-capture-sweep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ours = "unisic-capture-7-1790000000000000000-0x7f00aa.png";
    let kept = ["unisic-capture-8-0-0x7f00aa.png", "unisic-capture-7-notes.png", "unisic-capture-test-7", "unisic-capture-7-0-0x7f00aa.png.bak", "shot.png"];
    for name in kept.into_iter().chain([ours]) {
        std::fs::write(dir.join(name), "x").unwrap();
    }
    sweep(&dir, KEEP, |pid| pid == 7);
    assert!(dir.join(ours).exists(), "just written");
    sweep(&dir, Duration::ZERO, |pid| pid == 7);
    assert!(!dir.join(ours).exists());
    assert!(kept.iter().all(|name| dir.join(name).exists()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_master_switch_silences_both_and_a_fullscreen_app_only_the_card() {
    assert_eq!([shown_as(false, true, false), shown_as(false, false, false)], [None, None]);
    assert_eq!([shown_as(true, true, false), shown_as(true, false, false)], [Some(true), Some(false)]);
    assert_eq!([shown_as(true, true, true), shown_as(true, false, true)], [None, Some(false)]);
}

/// AppContext::stampWatermark, the one place the capture watermark settings are read;
/// None while it is off. A logo that does not load falls back to the text.
pub fn watermark(cx: &gpui::App) -> Option<impl FnOnce(Image) -> Image + Send + use<>> {
    use unisic_kit::settings::{flag, int, text};
    if !flag(cx, "watermarkEnabled") {
        return None;
    }
    let logo = (text(cx, "watermarkType") == "image").then(|| text(cx, "watermarkImagePath"));
    let (color, font) = (text(cx, "watermarkColor"), text(cx, "watermarkFont"));
    let (words, opacity, position, pattern, scale) =
        (text(cx, "watermarkText"), int(cx, "watermarkOpacity"), text(cx, "watermarkPosition"), text(cx, "watermarkPattern"), int(cx, "watermarkScale"));
    Some(move |mut image: Image| {
        use page_settings::watermark::{Mark, load_logo, stamp_image};
        let logo = logo.and_then(|path| load_logo(Path::new(&path)));
        stamp_image(&mut image, &Mark { text: &words, logo: logo.as_ref(), color: &color, font: &font, opacity, position: &position, pattern: &pattern, scale });
        image
    })
}

/// `--output` on the command line: exactly that file (see save_exact), or the bytes on
/// stdout for `-`. Nothing else: setNextCaptureOutput keeps a CLI shot out of the history.
pub fn save_cli(image: Image, output: &Path, format: &str, cx: &mut gpui::App) -> Result<(), String> {
    let quality = crate::options(cx).quality;
    let image = &match watermark(cx) {
        Some(stamp) => stamp(image),
        None => image,
    };
    if output != Path::new("-") {
        let path = save::save_exact(image, output, format, quality).map_err(|e| e.to_string())?;
        // Not cx.open_with_system: its thread would not outlive the quit that follows.
        if unisic_kit::settings::flag(cx, "openAfterSave") {
            let _ = std::process::Command::new(if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(&path).spawn();
        }
        return Ok(());
    }
    let want = unisic_after::template::extension_for(format);
    let encoded = save::encode(image, want, quality).map_err(|e| e.to_string())?;
    if encoded.ext != want {
        return Err(format!("Could not encode the capture as {want}: {}", encoded.note.unwrap_or_default()));
    }
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&encoded.bytes).and_then(|()| stdout.flush()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use unisic_kit::settings;

    #[gpui::test]
    fn a_capture_is_stamped_only_with_the_watermark_on(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-page-capture-watermark-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let grey = Image::from_pixel(300, 200, unisic_capture::image::Rgba([90, 90, 90, 255]));
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf")));
            assert!(watermark(cx).is_none());
            settings::set(cx, "watermarkEnabled", true);
            settings::set(cx, "watermarkPattern", "band".to_string());
            let stamped = watermark(cx).unwrap()(grey.clone());
            assert_eq!(stamped.dimensions(), (300, 200));
            assert!(stamped.pixels().filter(|p| p.0[0] > 200).count() > 100);
            // A logo that is not there falls back to the text, never to no mark.
            settings::set(cx, "watermarkType", "image".to_string());
            settings::set(cx, "watermarkImagePath", dir.join("gone.png").to_string_lossy().into_owned());
            assert_eq!(watermark(cx).unwrap()(grey.clone()), stamped);
        });
    }

    #[test]
    fn the_steps_of_a_capture_share_one_png() {
        let dir = std::env::temp_dir().join(format!("unisic-page-capture-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let image = Image::from_pixel(3, 2, unisic_capture::image::Rgba([9, 8, 7, 255]));
        // Not what an encoder writes: a file that holds it came from the cell.
        let marked = Png::from(Ok(Arc::from(*b"encoded before")));
        let save = |format: &str, folder: &Path, chosen: Option<&Path>, png: &Png| {
            let options = Options { save: true, folder: Some(folder.into()), date_subfolders: false, format: format.into(), ..Options::default() };
            save_file(&image, &options, "shot", chosen, Some(png)).0.map(|file| std::fs::read(file).unwrap())
        };
        let chosen = dir.join("chosen.png");
        let [png, jpg, picked] = [("png", None), ("jpg", None), ("png", Some(chosen.as_path()))].map(|(format, chosen)| save(format, &dir, chosen, &marked).unwrap());
        // A failed save leaves the PNG to the clipboard.
        let cell = Png::new();
        let failed = save("png", &chosen, None, &cell);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(png, b"encoded before");
        assert!(jpg.starts_with(&[0xff, 0xd8]) && picked.starts_with(b"\x89PNG"));
        assert_eq!(failed, None);
        let kept = cell.get().unwrap().clone().unwrap();
        assert!(Arc::ptr_eq(&kept, &encode_once(&image, &cell).unwrap()));
        assert_eq!(unisic_capture::image::load_from_memory(&kept).unwrap().to_rgba8(), image);
    }

    #[gpui::test]
    fn copy_last_before_any_capture_says_so(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            copy_last(cx);
            assert_eq!(unisic_kit::feedback::toast_text(cx).as_deref(), Some("No capture to copy yet"));
        });
    }
}
