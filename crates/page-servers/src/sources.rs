//! The uploads that are not captures, after unisic/src/upload/UploadSources.cpp: a file
//! from disk, whatever is on the clipboard, each new file of the watched folder, and a
//! QR code of the copied text. `upload_path` is also the upload of a capture's file:
//! what the after-capture step and a History tile call.

use gpui::{App, AppContext, ClipboardEntry, ClipboardItem, ClipboardKind, Global};
use image::{Rgba, RgbaImage};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{settings, toast::show_toast};
use unisic_upload::{
    Job, Links, Options, Payload, Uploads, upload_payload_with,
    watch::{self, FolderWatch},
};

/// Told the link of an uploaded file, so a History tile that is on screen shows it.
/// The history file itself is written here.
type Linked = fn(&Path, &str, &str, &mut App);

struct Hook {
    linked: Linked,
    /// The watched folder's loop is running.
    watching: bool,
}

impl Global for Hook {}

/// Starts the watched folder. `linked` runs after each upload of a file.
pub fn init(linked: Linked, cx: &mut App) {
    cx.set_global(Hook { linked, watching: false });
    if let Ok(uploads) = Uploads::open_default() {
        crate::funic::refresh(&uploads, cx);
    }
    // The watch runs only while a folder is set: with none, nothing wakes every second.
    let follow = |cx: &mut App| {
        if !cx.global::<Hook>().watching && !Options::of(settings::get(cx)).watch_folder.is_empty() {
            cx.global_mut::<Hook>().watching = true;
            watch_folder(cx);
        }
    };
    follow(cx);
    settings::observe(cx, follow).detach();
}

/// Uploads of the watched folder at once: each holds a background thread until its
/// transfer ends.
const WATCH_UPLOADS: usize = 2;

/// Scans the folder of the setting every `SETTLE` until nothing is watched: the
/// setting emptied or naming no folder. `Hook::watching` goes false as it ends.
// ponytail: a path that is no folder is tried again on any settings change, one read_dir each.
fn watch_folder(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut watch = FolderWatch::default();
        // The setting as last applied.
        let mut asked = String::new();
        // Uploads of the watched folder that may still be running.
        let mut jobs: Vec<Arc<Job>> = Vec::new();
        loop {
            cx.background_executor().timer(watch::SETTLE).await;
            let folder = cx.update(|cx| Options::of(settings::get(cx)).watch_folder);
            if folder == asked && watch.path().as_os_str().is_empty() {
                // Read and cleared in one update: a change after it finds the flag down.
                let stop = cx.update(|cx| {
                    let stop = Options::of(settings::get(cx)).watch_folder == asked;
                    if stop {
                        cx.global_mut::<Hook>().watching = false;
                    }
                    stop
                });
                if stop {
                    return;
                }
                continue;
            }
            let apply = (folder != asked).then(|| folder.clone());
            asked = folder;
            // An upload holds its job until it is over.
            jobs.retain(|job| Arc::strong_count(job) > 1);
            let room = WATCH_UPLOADS.saturating_sub(jobs.len());
            let scanned = cx.background_spawn(async move {
                let before = watch.canonical_path().to_owned();
                if let Some(folder) = apply {
                    watch.set_path(&folder);
                }
                let moved = watch.canonical_path() != before;
                let mut ready = watch.scan(room);
                // A capture saved into the watched folder is in History already, and
                // "Upload to the server" decides its upload: not twice.
                if !ready.is_empty()
                    && let Ok(known) = unisic_history::Store::default_location().and_then(|store| store.load())
                {
                    ready.retain(|path| !known.iter().any(|entry| entry.file == *path));
                }
                (watch, ready, moved)
            });
            let (back, ready, moved) = scanned.await;
            watch = back;
            // Turned off or pointed elsewhere: what the old folder handed over is not
            // sent, and a transfer under way ends.
            if moved {
                jobs.drain(..).for_each(|job| job.cancel());
            }
            let dir = watch.canonical_path().to_owned();
            for path in ready {
                eprintln!("unisic: watched folder: uploading {}", path.display());
                jobs.push(cx.update(|cx| start_file(path, Some(dir.clone()), cx)));
            }
        }
    })
    .detach();
}

/// Uploads the file at `path` to the default server, down the failure chain, then
/// copies, opens and announces the link as the settings say, and puts it on the file's
/// History entry when it has one.
pub fn upload_path(path: &Path, cx: &mut App) {
    match refusal(path) {
        Some(why) => show_toast(why, cx),
        None => drop(start_file(std::path::absolute(path).unwrap_or_else(|_| path.into()), None, cx)),
    }
}

/// Why `path` is not uploaded: a folder, or nothing there.
fn refusal(path: &Path) -> Option<String> {
    if path.is_dir() {
        Some(tr("Unisic uploads files, not folders").into())
    } else if !path.is_file() {
        Some(arg(tr("Can't find %1"), &[&path.file_name().unwrap_or_default().to_string_lossy()]))
    } else {
        None
    }
}

fn start_file(path: PathBuf, watched: Option<PathBuf>, cx: &mut App) -> Arc<Job> {
    show_toast(arg(tr("Uploading %1…"), &[&path.file_name().unwrap_or_default().to_string_lossy()]), cx);
    start(Payload::File(path.clone()), Some(path), watched, cx)
}

/// AppContext::uploadImageFormat as an extension, and the quality a save uses; None
/// leaves a file as it is.
pub fn upload_format(cx: &App) -> Option<(&'static str, u8)> {
    let s = settings::get(cx);
    unisic_after::template::upload_format(&s.upload_format()).map(|ext| (ext, s.image_quality().clamp(1, 100) as u8))
}

/// What goes on the wire: a still picture re-encoded to `format`, the rest as it is.
/// Blocking, a large picture takes a while.
pub fn in_format(payload: Payload, format: Option<(&str, u8)>) -> Payload {
    let Some((ext, quality)) = format else { return payload };
    let sent = match &payload {
        Payload::File(path) => unisic_after::save::file_for_upload(path, ext, quality),
        Payload::Data { bytes, name, .. } => unisic_after::save::for_upload(bytes, name, ext, quality),
    };
    sent.map_or(payload, |(bytes, name, mime)| Payload::Data { bytes, name, mime: mime.into() })
}

fn start(payload: Payload, file: Option<PathBuf>, watched: Option<PathBuf>, cx: &mut App) -> Arc<Job> {
    let options = Options::of(settings::get(cx));
    let quality = settings::get(cx).image_quality().clamp(1, 100) as u8;
    // A picture with no file goes up as a capture would: in the save format unless an
    // upload format is set.
    let unsaved = upload_format(cx).or(Some((unisic_after::template::save_format(&settings::get(cx).image_format()), quality)));
    let format = if file.is_some() { upload_format(cx) } else { unsaved };
    let job = Arc::new(Job::default());
    let quiet_cancel = watched.is_some();
    let work = cx.background_spawn({
        let (job, file) = (job.clone(), file.clone());
        async move {
            // Checked again at upload time: an entry swapped for a link after the scan
            // would send a file from outside the chosen folder. Quiet, as in the original.
            if let (Some(file), Some(dir)) = (&file, &watched)
                && !watch::still_inside(file, dir)
            {
                return Err(String::new());
            }
            let mut uploads = Uploads::open_default().map_err(|e| e.to_string())?;
            // The settings in memory are ahead of the file.
            uploads.options = options;
            let picture = match &payload {
                Payload::Data { bytes, mime, .. } if mime.starts_with("image/") => image::load_from_memory(bytes).ok(),
                _ => None,
            };
            let links = upload_payload_with(&uploads, &in_format(payload, format), &job)?;
            let stored = unisic_history::Store::default_location().and_then(|store| match (&file, picture) {
                (Some(file), _) => store.set_links(file, &links.url, &links.delete_url).map(drop),
                (None, Some(picture)) if !links.url.is_empty() => store.add_link(&picture.into_rgba8(), links.link(), &links.delete_url).map(drop),
                _ => Ok(()),
            });
            if let Err(e) = stored {
                eprintln!("unisic: capture history: {e}");
            }
            Ok(links)
        }
    });
    cx.spawn({
        let job = job.clone();
        async move |cx| {
            let result = work.await;
            // A watched upload whose watch was cleared or moved since stays quiet.
            let quiet = quiet_cancel && job.canceled();
            cx.update(|cx| finish(result, file.as_deref(), quiet, cx));
        }
    })
    .detach();
    job
}

/// AppContext::afterUploadActions.
fn finish(result: Result<Links, String>, file: Option<&Path>, quiet: bool, cx: &mut App) {
    let links = match result {
        Ok(links) => links,
        Err(e) => {
            if !quiet && !e.is_empty() {
                show_toast(arg(trc("AppContext", "Upload failed: %1"), &[&e]), cx);
            }
            return;
        }
    };
    if let (Some(file), Some(hook)) = (file, cx.try_global::<Hook>()) {
        (hook.linked)(file, &links.url, &links.delete_url, cx);
    }
    let link = links.link().to_string();
    // No link (a file server with no public address): copying "" would wipe the clipboard.
    let copied = links.copy && !link.is_empty();
    if copied {
        cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(link.clone()));
    }
    show_toast(links.toast(copied), cx);
    if settings::get(cx).after_upload_open_in_browser() && links.opens_in_browser() {
        cx.open_url(&link);
    }
}

/// "Upload a file…".
pub fn upload_any_file(cx: &mut App) {
    let start = unisic_kit::settings::text(cx, "saveDirectory");
    let chosen = cx.prompt_for_paths(unisic_kit::dialog::open_file(tr("Upload a file"), start, tr("All files (*)")));
    cx.spawn(async move |cx| {
        if let Some(paths) = unisic_kit::dialog::answer(chosen, cx).await
            && let Some(path) = paths.into_iter().next()
        {
            cx.update(|cx| upload_path(&path, cx));
        }
    })
    .detach();
}

/// What a clipboard holds, as far as an upload cares.
#[derive(Debug, PartialEq)]
pub enum Copied {
    Files(Vec<PathBuf>),
    /// Encoded bytes, with their file extension and MIME type.
    Image(Vec<u8>, String, String),
    Text(String),
    Nothing,
}

/// AppContext::clipboardUploadKind. A copied file also offers its path as text, and
/// some file managers add a thumbnail as an image: the file itself is what was copied.
fn classify(item: Option<ClipboardItem>) -> Copied {
    let entries = item.map(|item| item.entries().to_vec()).unwrap_or_default();
    let files: Vec<PathBuf> = entries
        .iter()
        .filter_map(|e| match e {
            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths().to_vec()),
            _ => None,
        })
        .flatten()
        .collect();
    if !files.is_empty() {
        return Copied::Files(files);
    }
    let image = entries.iter().find_map(|e| match e {
        ClipboardEntry::Image(image) if !image.bytes.is_empty() => Some(image),
        _ => None,
    });
    if let Some(image) = image {
        let mime = image.format.mime_type();
        let ext = match mime.rsplit('/').next().unwrap_or("png") {
            "jpeg" => "jpg",
            "svg+xml" => "svg",
            other => other,
        };
        return Copied::Image(image.bytes.clone(), ext.into(), mime.into());
    }
    let text = entries.iter().find_map(|e| match e {
        ClipboardEntry::String(s) if !s.text().trim().is_empty() => Some(s.text().clone()),
        _ => None,
    });
    text.map_or(Copied::Nothing, Copied::Text)
}

/// The clipboard. UNISIC_CLIPBOARD=text:<text>, file:<path> or image:<png path>
/// stands in for it, so a run can be driven without touching the real one.
fn copied(cx: &App) -> Copied {
    let Ok(fake) = std::env::var("UNISIC_CLIPBOARD") else { return classify(cx.read_clipboard(ClipboardKind::Standard)) };
    match fake.split_once(':') {
        Some(("text", text)) if !text.trim().is_empty() => Copied::Text(text.into()),
        Some(("file", path)) => Copied::Files(vec![path.into()]),
        Some(("image", path)) => std::fs::read(path).map_or(Copied::Nothing, |bytes| Copied::Image(bytes, "png".into(), "image/png".into())),
        _ => Copied::Nothing,
    }
}

/// The name a capture would get now, with a copied payload's own extension.
pub fn upload_name(ext: &str, cx: &App) -> String {
    Path::new(&settings::get(cx).next_file_name()).with_extension(ext).to_string_lossy().into_owned()
}

/// shareSourcesCheck, on made-up clipboards: `text_name` is what copied text goes up as.
/// A link copied from a browser reaches the port as text only, so the original's remote
/// url is a string here, and a file list holds local paths alone.
pub fn share_check(text_name: &str) -> String {
    let string = |text: &str| ClipboardEntry::String(gpui::ClipboardString::new(text.into()));
    let item = |entries: Vec<ClipboardEntry>| Some(ClipboardItem { entries });
    let file = item(vec![ClipboardEntry::ExternalPaths(gpui::ExternalPaths(vec![PathBuf::from("/nonexistent/a.zip")].into())), string("/nonexistent/a.zip")]);
    let mut png = Vec::new();
    let pixels = RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255]));
    let _ = pixels.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
    let image = item(vec![ClipboardEntry::Image(gpui::Image::from_bytes(gpui::ImageFormat::PNG, png)), string("caption")]);
    if !matches!(classify(file), Copied::Files(_)) {
        return "FAIL (a copied file is not sent as the file)".into();
    }
    if !matches!(classify(image), Copied::Image(..)) {
        return "FAIL (copied pixels are not sent as an image)".into();
    }
    if !matches!(classify(item(vec![string("hello")])), Copied::Text(_)) {
        return "FAIL (copied text is not sent as text)".into();
    }
    if !matches!(classify(item(vec![string("https://example.invalid/a.png")])), Copied::Text(_)) {
        return "FAIL (a copied link is not sent as text)".into();
    }
    if classify(item(vec![string("  \n")])) != Copied::Nothing || classify(None) != Copied::Nothing {
        return "FAIL (blank text or nothing would be uploaded)".into();
    }
    if !text_name.ends_with(".txt") {
        return format!("FAIL (copied text goes up as {text_name})");
    }
    if qr_image("plain text, no link").is_err() {
        return "FAIL (no QR code for plain text)".into();
    }
    if qr_image(&"x".repeat(QR_MAX_BYTES + 1)).is_ok() {
        return format!("FAIL (QR code past the {QR_MAX_BYTES} byte cap)");
    }
    "PASS (file, image, text, link as text, refusals, .txt name, QR of text, QR cap)".into()
}

/// "Upload clipboard": the copied file, else the copied image, else the copied text.
pub fn upload_clipboard(cx: &mut App) {
    match copied(cx) {
        // One file per upload: every link is copied as it arrives, so a batch would
        // leave only the last one on the clipboard.
        Copied::Files(files) => upload_path(&files[0], cx),
        Copied::Image(bytes, ext, mime) => {
            show_toast(tr("Uploading the copied image…"), cx);
            start(Payload::Data { bytes, name: upload_name(&ext, cx), mime }, None, None, cx);
        }
        Copied::Text(text) => {
            show_toast(tr("Uploading the copied text…"), cx);
            start(Payload::Data { bytes: text.into_bytes(), name: upload_name("txt", cx), mime: "text/plain".into() }, None, None, cx);
        }
        Copied::Nothing => show_toast(tr("The clipboard is empty"), cx),
    }
}

/// "QR code of copied text".
/// `show` is the preview window's QR view, which lives in a crate that depends on this one.
pub fn qr_clipboard(show: fn(&str, &mut App), cx: &mut App) {
    match copied(cx) {
        Copied::Text(text) => show(text.trim(), cx),
        _ => show_toast(tr("Copy some text first, then make its QR code"), cx),
    }
}

/// Version 40 at level M holds 2331 bytes; the original stops a little short of it.
const QR_MAX_BYTES: usize = 2048;
const QR_SIDE: u32 = 360;

/// AppContext::showQr's checks and qrPreviewImage: black on white, 360 px, level M,
/// whole pixels per module, at least 2 px of margin.
pub fn qr_image(text: &str) -> Result<RgbaImage, String> {
    if text.trim().is_empty() {
        return Err(tr("Nothing to turn into a QR code").into());
    }
    if text.len() > QR_MAX_BYTES {
        return Err(arg(tr("Too long for a QR code: %1 bytes, at most %2"), &[&text.len(), &QR_MAX_BYTES]));
    }
    let failed = || tr("Could not create QR code").to_string();
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).map_err(|_| failed())?;
    let (modules, dark) = (code.width() as u32, code.to_colors());
    let scale = (QR_SIDE - 4) / modules;
    if scale == 0 {
        return Err(failed());
    }
    let edge = (QR_SIDE - modules * scale) / 2;
    Ok(RgbaImage::from_fn(QR_SIDE, QR_SIDE, |x, y| {
        let inside = x >= edge && y >= edge && (x - edge) / scale < modules && (y - edge) / scale < modules;
        let black = inside && dark[((y - edge) / scale * modules + (x - edge) / scale) as usize] == qrcode::Color::Dark;
        Rgba(if black { [0, 0, 0, 255] } else { [255; 4] })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn the_folder_watch_runs_only_while_a_folder_is_set(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-watch-loop-{}", std::process::id()));
        let folder = dir.join("watched");
        std::fs::create_dir_all(&folder).unwrap();
        let watching = |cx: &mut TestAppContext| cx.read(|cx| cx.global::<Hook>().watching);
        let tick = |cx: &mut TestAppContext| {
            cx.advance_clock(watch::SETTLE * 3);
            cx.run_until_parked_with_frame();
        };
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf")));
            init(|_, _, _, _| {}, cx);
        });
        tick(cx);
        assert!(!watching(cx), "no folder, no loop");
        cx.update(|cx| settings::set(cx, "watchFolder", folder.to_string_lossy().to_string()));
        tick(cx);
        assert!(watching(cx), "a folder keeps it running");
        cx.update(|cx| settings::set(cx, "watchFolder", "/no/such/folder"));
        tick(cx);
        assert!(!watching(cx), "a path that is no folder ends it");
        cx.update(|cx| settings::set(cx, "watchFolder", folder.to_string_lossy().to_string()));
        tick(cx);
        assert!(watching(cx), "set again, it starts again");
        cx.update(|cx| settings::set(cx, "watchFolder", ""));
        tick(cx);
        assert!(!watching(cx), "emptied, it ends");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_share_check_passes_and_names_a_wrong_text_name() {
        assert_eq!(share_check("Capture.txt"), "PASS (file, image, text, link as text, refusals, .txt name, QR of text, QR cap)");
        assert_eq!(share_check("Capture.png"), "FAIL (copied text goes up as Capture.png)");
    }

    #[test]
    fn a_folder_or_a_missing_file_is_refused_by_name() {
        let dir = std::env::temp_dir().join(format!("unisic-refusal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shot.png");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(refusal(&dir).as_deref(), Some("Unisic uploads files, not folders"));
        assert_eq!(refusal(&dir.join("gone.png")).as_deref(), Some("Can't find gone.png"));
        assert_eq!(refusal(&file), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn qr_code_or_the_reason() {
        assert_eq!(qr_image("  ").unwrap_err(), "Nothing to turn into a QR code");
        assert_eq!(qr_image(&"x".repeat(2049)).unwrap_err(), "Too long for a QR code: 2049 bytes, at most 2048");
        // The longest text still fits the canvas at one pixel a module or more.
        assert!(qr_image(&"x".repeat(2048)).is_ok());
        let qr = qr_image("plain text, no link").unwrap();
        assert_eq!(qr.dimensions(), (360, 360));
        // A white margin, and the finder pattern's black corner just inside it.
        let modules = 25; // version 2 holds 19 bytes at level M
        let scale = 356 / modules;
        let edge = (360 - modules * scale) / 2;
        assert_eq!(qr.get_pixel(0, 0).0, [255; 4]);
        assert_eq!(qr.get_pixel(edge - 1, edge - 1).0, [255; 4]);
        assert_eq!(qr.get_pixel(edge, edge).0, [0, 0, 0, 255]);
        assert_eq!(qr.get_pixel(edge + scale, edge + scale).0, [255; 4]);
    }

    #[test]
    fn clipboard_kinds() {
        assert_eq!(classify(None), Copied::Nothing);
        assert_eq!(classify(Some(ClipboardItem::new_string("  \n".into()))), Copied::Nothing);
        assert_eq!(classify(Some(ClipboardItem::new_string("hello".into()))), Copied::Text("hello".into()));
    }
}
