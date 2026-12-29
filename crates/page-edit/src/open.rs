//! The open router after AppContext::openPath(): the Edit page's Open tiles, a drop on the
//! main window and Ctrl+V all end here. An image goes to the editor; anything else gets a
//! toast that says why not.

use crate::editor;
use gpui::{App, ClipboardEntry, ClipboardItem, ClipboardKind, ExternalData, FontWeight, Global, div, prelude::*, px};
use image::RgbaImage;
use std::path::{Path, PathBuf};
use unisic_i18n::{arg, tr};
use unisic_kit::{kit::*, theme::*};

/// The sentence at the bottom of the main window: the kit's toast, the one every crate shares.
pub fn show_toast(text: impl Into<String>, cx: &mut App) {
    unisic_kit::feedback::show_toast(cx, text.into(), false)
}

/// Where a recording goes (AppContext::openTrimRecording): the trim window, named by the
/// crate that has it, which sits above this one.
struct Recordings(fn(PathBuf, &mut App));

impl Global for Recordings {}

pub fn set_recordings(open: fn(PathBuf, &mut App), cx: &mut App) {
    cx.set_global(Recordings(open));
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Image,
    Video,
}

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "avif"];
const VIDEO_EXT: &[&str] = &["mp4", "webm", "gif", "mkv", "mov"];

/// Main.qml's urlKind: the window a name's extension says, a GIF guessed as a recording.
/// Everything after the last dot counts, as QFileInfo::suffix has it.
fn name_kind(path: &Path) -> Option<Kind> {
    let name = path.file_name()?.to_string_lossy();
    let ext = name.rsplit_once('.')?.1.to_lowercase();
    if IMAGE_EXT.contains(&&*ext) {
        Some(Kind::Image)
    } else {
        VIDEO_EXT.contains(&&*ext).then_some(Kind::Video)
    }
}

/// AppContext::editableKindFor: the name decides, except that a GIF of one frame is a
/// still, and an animated WebP a recording. A GIF that cannot be read stays a recording.
pub fn editable_kind(path: &Path) -> Option<Kind> {
    use image::AnimationDecoder;
    let kind = name_kind(path)?;
    if unisic_history::animated_webp(path) {
        return Some(Kind::Video);
    }
    let gif = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    let one_frame = || {
        let file = std::fs::File::open(path).ok().map(std::io::BufReader::new)?;
        Some(image::codecs::gif::GifDecoder::new(file).ok()?.into_frames().take(2).count() == 1)
    };
    if gif && one_frame() == Some(true) { Some(Kind::Image) } else { Some(kind) }
}

/// Reads an image file the way QImage(path) does: by content, turned as its EXIF
/// orientation says.
pub fn load(path: &Path) -> Result<RgbaImage, String> {
    use image::ImageDecoder;
    let reader = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let turn = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(turn);
    Ok(image.into_rgba8())
}

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

/// What openPath does with `path`: the image to open, or the sentence that says why not.
fn route(path: &Path) -> Result<RgbaImage, String> {
    let Ok(meta) = std::fs::metadata(path) else { return Err(arg(tr("Can't find %1"), &[&file_name(path)])) };
    if meta.is_dir() {
        return Err(tr("Unisic opens files, not folders").into());
    }
    match editable_kind(path) {
        Some(Kind::Video) => Err(tr("Trimming a recording is not part of this build yet").into()),
        // shortcut: no AVIF decoder in this build (the image crate needs the native dav1d),
        // so an .avif lands on this refusal where the original opens it.
        Some(Kind::Image) => load(path).map_err(|_| arg(tr("Can't open %1 for editing"), &[&file_name(path)])),
        None => Err(tr("Unisic cannot edit this file type").into()),
    }
}

/// Opens `path` in the editor as the file it edits, or says why not.
pub fn open_path(path: PathBuf, cx: &mut App) {
    if path.as_os_str().is_empty() {
        return;
    }
    if let Some(open) = cx.try_global::<Recordings>().map(|r| r.0)
        && path.is_file()
        && editable_kind(&path) == Some(Kind::Video)
    {
        return open(path, cx);
    }
    cx.spawn(async move |cx| {
        let loading = path.clone();
        let routed = cx.background_spawn(async move { route(&loading) }).await;
        cx.update(|cx| match routed {
            Ok(image) => editor::open_in_editor(image, Some(path), cx),
            Err(text) => show_toast(text, cx),
        });
    })
    .detach();
}

/// What a drop of `paths` does, short of opening: the note to show and the file to hand
/// to `open_path`. `remote` says the drop also carried urls that are not local files;
/// those are never fetched.
fn route_drop(paths: &[PathBuf], remote: bool) -> (Option<String>, Option<&PathBuf>) {
    if paths.is_empty() {
        let why = if remote { tr("Unisic can only open files from this computer") } else { tr("Nothing to open in that drop") };
        return (Some(why.into()), None);
    }
    let openable: Vec<&PathBuf> = paths.iter().filter(|p| editable_kind(p).is_some()).collect();
    let Some(&chosen) = openable.first() else {
        let folder = paths.iter().any(|p| p.is_dir());
        return (Some(if folder { tr("Unisic opens files, not folders") } else { tr("Unisic cannot edit this file type") }.into()), None);
    };
    // A stale drag whose file is gone gets "Can't find" from open_path, not this note too.
    let note = (paths.len() > 1 && chosen.exists()).then(|| {
        let name = file_name(chosen);
        if openable.len() > 1 {
            arg(tr("Opened %1. Drop one file at a time to open the others."), &[&name])
        } else {
            arg(tr("Opened %1. Nothing else in that drop is a file Unisic can open."), &[&name])
        }
    });
    (note, Some(chosen))
}

/// A drop of files: the first one that can open wins, and a note says where the rest went.
pub fn open_dropped(paths: &[PathBuf], remote: bool, cx: &mut App) {
    cx.default_global::<DragOver>().verdict = None;
    let (note, chosen) = route_drop(paths, remote);
    if let Some(note) = note {
        show_toast(note, cx);
    }
    if let Some(chosen) = chosen {
        open_path(chosen.clone(), cx);
    }
}

/// Main.qml's payloadVerdict for a drag with no local file: links are never fetched,
/// pixels always go to the editor.
pub fn data_verdict(data: &ExternalData) -> Verdict {
    match data {
        ExternalData::RemoteUrls => Verdict::No,
        ExternalData::Image(_) => Verdict::Image,
    }
}

/// What a drop with no local file gives: the image to open, or the note saying why not.
fn route_data(data: &ExternalData) -> Result<RgbaImage, &'static str> {
    match data {
        ExternalData::RemoteUrls => Err(tr("Unisic can only open files from this computer")),
        ExternalData::Image(bytes) => decode(bytes).ok_or_else(|| tr("Unisic cannot open what you dropped")),
    }
}

fn decode(data: &[u8]) -> Option<RgbaImage> {
    Some(image::load_from_memory(data).ok()?.into_rgba8())
}

/// A drop of links or of image bytes: the bytes open as a fresh capture, like a paste.
pub fn open_dropped_data(data: &ExternalData, cx: &mut App) {
    cx.default_global::<DragOver>().verdict = None;
    match route_data(data) {
        Ok(image) => editor::open_in_editor(image, None, cx),
        Err(why) => show_toast(why, cx),
    }
}

/// AppContext::openImageData: encoded pixels with no file behind them (a clipboard image,
/// a drag out of a browser) open as a fresh capture. False when they are no picture.
pub fn open_image_data(data: &[u8], cx: &mut App) -> bool {
    let Some(image) = decode(data) else { return false };
    editor::open_in_editor(image, None, cx);
    true
}

/// Ctrl+V and the Edit page's Paste: an image on the clipboard opens as a fresh capture (it
/// has no file to overwrite), a copied file goes through `open_path`.
pub fn paste(cx: &mut App) {
    let item = cx.read_clipboard(ClipboardKind::Standard);
    paste_item(item, cx);
}

/// `paste` of what the clipboard held.
pub fn paste_item(item: Option<ClipboardItem>, cx: &mut App) {
    let Some(item) = item else { return show_toast(tr("The clipboard is empty"), cx) };
    let entries = item.entries();
    if entries.iter().any(|e| matches!(e, ClipboardEntry::Image(i) if open_image_data(&i.bytes, cx))) {
        return;
    }
    let files: Vec<&PathBuf> = entries
        .iter()
        .filter_map(|e| match e {
            ClipboardEntry::ExternalPaths(p) => Some(p.paths().iter()),
            _ => None,
        })
        .flatten()
        .collect();
    // The first file that can open wins; with none, the first one goes on to be refused.
    match files.iter().find(|p| editable_kind(p).is_some()).or(files.first()) {
        Some(&path) => open_path(path.clone(), cx),
        None => show_toast(tr("The clipboard holds no image to paste"), cx),
    }
}

/// Which files openFileForEditing's dialog lists first; what the picked file is still
/// decides where it opens.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum OpenKind {
    Image,
    Video,
    Any,
}

const IMAGES: &str = "Images (*.png *.jpg *.jpeg *.webp *.bmp *.tif *.tiff *.avif)";
const VIDEOS: &str = "Recordings (*.mp4 *.webm *.gif *.mkv *.mov)";
const BOTH: &str = "Images and recordings (*.png *.jpg *.jpeg *.webp *.bmp *.tif *.tiff *.avif *.mp4 *.webm *.gif *.mkv *.mov)";
const ANY_FILE: &str = "All files (*)";

/// openFileForEditing's title and name filters for `kind`.
fn open_dialog_texts(kind: OpenKind) -> (&'static str, String) {
    match kind {
        OpenKind::Image => (tr("Open an image to edit"), [IMAGES, VIDEOS, ANY_FILE].map(tr).join(";;")),
        OpenKind::Video => (tr("Open a recording to trim"), [VIDEOS, IMAGES, ANY_FILE].map(tr).join(";;")),
        OpenKind::Any => (tr("Open image or recording"), [BOTH, IMAGES, VIDEOS, ANY_FILE].map(tr).join(";;")),
    }
}

/// openFileForEditing: the system's file dialog, named and filtered for `kind` and
/// starting in the save folder, then `open_path`.
pub fn open_dialog(kind: OpenKind, cx: &mut App) {
    let (title, filters) = open_dialog_texts(kind);
    let chosen = cx.prompt_for_paths(unisic_kit::dialog::open_file(title, unisic_kit::dialog::save_folder(cx), &filters));
    cx.spawn(async move |cx| {
        if let Some(paths) = unisic_kit::dialog::answer(chosen, cx).await
            && let Some(path) = paths.into_iter().next()
        {
            cx.update(|cx| open_path(path, cx));
        }
    })
    .detach();
}

/// What the drop overlay may promise about the files held over the window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verdict {
    Image,
    Video,
    No,
    Maybe,
}

/// Main.qml's payloadVerdict: the first file whose name the router takes settles it, as
/// the drop opens that one and ignores the rest.
pub fn verdict(paths: &[PathBuf]) -> Verdict {
    if paths.is_empty() {
        return Verdict::Maybe;
    }
    match paths.iter().find_map(|p| name_kind(p)) {
        Some(Kind::Image) => Verdict::Image,
        Some(Kind::Video) => Verdict::Video,
        None => Verdict::No,
    }
}

/// The verdict on the drag now over the main window; `pinned` keeps it up with no drag
/// (the dev switch).
#[derive(Default)]
struct DragOver {
    verdict: Option<Verdict>,
    pinned: bool,
}

impl Global for DragOver {}

/// Call on every move of a file drag over the main window.
pub fn drag_over(verdict: Verdict, cx: &mut App) {
    let verdict = Some(verdict);
    if cx.default_global::<DragOver>().verdict != verdict {
        cx.global_mut::<DragOver>().verdict = verdict;
        cx.refresh_windows();
    }
}

/// The "drop to open" card over everything below the title bar, while files are dragged
/// over the window. A late child of the main window, under the toast.
pub fn drop_overlay(cx: &mut App) -> Option<impl IntoElement + use<>> {
    let dragging = cx.has_active_drag();
    let over = cx.default_global::<DragOver>();
    if !dragging && !over.pinned {
        // The drag left; a later drag of something else must not find this verdict.
        over.verdict = None;
    }
    let verdict = over.verdict?;
    let will_open = matches!(verdict, Verdict::Image | Verdict::Video);
    let (glyph, headline) = match verdict {
        Verdict::Image => ("image", tr("Drop to open in the editor")),
        Verdict::Video => ("play", tr("Drop to open in the trim window")),
        Verdict::No => ("close", tr("Unisic cannot open this")),
        Verdict::Maybe => ("image", tr("Drop to try opening it")),
    };
    // The 2 px border is inside QML's 32 px margin.
    let card = div()
        .w(px(460.))
        .max_w_full()
        .p(px(SPACING_XL - 2.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(SPACING_M))
        .rounded(px(RADIUS_XL))
        .bg(alpha(ACCENT, if will_open { 0.12 } else { 0.06 }))
        .border_2()
        .border_color(if will_open { ACCENT_FULL } else { DIVIDER })
        .child(icon(glyph, 44.).text_color(if will_open { ACCENT_FULL } else { TEXT_TERTIARY }))
        .child(txt(FONT_L).w_full().text_center().font_weight(FontWeight::SEMIBOLD).child(headline))
        .child(txt(FONT_M).w_full().text_center().text_color(TEXT_SECONDARY).child(tr("Images open in the editor, recordings in the trim window.")));
    Some(
        div()
            .absolute()
            .top(px(CHROME_TOP))
            .left_0()
            .right_0()
            .bottom_0()
            .px(px(SPACING_XL))
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(BACKGROUND_DEEP, 0.86))
            .child(card),
    )
}

/// Dev switches for the router with no pointer: UNISIC_DROP="<path>:<path>" is a
/// drop of those files on the main window (an entry that is not an absolute path counts
/// as a remote url), UNISIC_DRAG="<path>:<path>" holds them over it without
/// dropping (empty for a drag whose files are not known yet), UNISIC_PASTE=1 is a
/// Ctrl+V.
pub fn dev(cx: &mut App) {
    if let Some(paths) = std::env::var_os("UNISIC_DRAG") {
        let verdict = Some(verdict(&std::env::split_paths(&paths).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>()));
        cx.set_global(DragOver { verdict, pinned: true });
    }
    if let Some(paths) = std::env::var_os("UNISIC_DROP") {
        let (local, remote): (Vec<_>, Vec<_>) = std::env::split_paths(&paths).filter(|p| !p.as_os_str().is_empty()).partition(|p| p.is_absolute());
        open_dropped(&local, !remote.is_empty(), cx);
    }
    if std::env::var_os("UNISIC_PASTE").is_some() {
        paste(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Frame, Rgba, codecs::gif::GifEncoder};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-open-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn still() -> RgbaImage {
        RgbaImage::from_pixel(4, 4, Rgba([1, 2, 3, 255]))
    }

    #[test]
    fn a_drop_with_no_file_opens_its_pixels_and_refuses_links() {
        assert_eq!(route_data(&ExternalData::RemoteUrls), Err("Unisic can only open files from this computer"));
        assert_eq!(data_verdict(&ExternalData::RemoteUrls), Verdict::No);

        let mut png = Vec::new();
        still().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let pixels = ExternalData::Image(png.into());
        assert_eq!(route_data(&pixels), Ok(still()));
        assert_eq!(data_verdict(&pixels), Verdict::Image);

        let junk = ExternalData::Image(b"not an image".as_slice().into());
        assert_eq!(route_data(&junk), Err("Unisic cannot open what you dropped"));
    }

    fn two_frames(path: &Path) {
        let mut gif = GifEncoder::new(std::fs::File::create(path).unwrap());
        for _ in 0..2 {
            gif.encode_frame(Frame::from_parts(still(), 0, 0, Delay::from_numer_denom_ms(100, 1))).unwrap();
        }
    }

    #[test]
    fn the_file_filters_are_named_in_every_language() {
        assert!([IMAGES, VIDEOS, BOTH, ANY_FILE].iter().all(|filter| unisic_i18n::known("", "", filter)));
    }

    #[test]
    fn the_open_dialog_is_named_for_its_kind_and_lists_that_kind_first() {
        let first = |kind| {
            let (title, filters) = open_dialog_texts(kind);
            let filters = unisic_kit::dialog::name_filters(&filters);
            (title, filters[0].name.to_string(), filters.len(), filters.last().unwrap().patterns.clone())
        };
        assert_eq!(first(OpenKind::Image), ("Open an image to edit", "Images".into(), 3, vec!["*".into()]));
        assert_eq!(first(OpenKind::Video), ("Open a recording to trim", "Recordings".into(), 3, vec!["*".into()]));
        assert_eq!(first(OpenKind::Any), ("Open image or recording", "Images and recordings".into(), 4, vec!["*".into()]));
    }

    #[test]
    fn the_router_goes_by_the_name_and_says_why_not() {
        let dir = scratch("route");
        // The name decides, as in the original: a PNG called .txt is refused.
        still().save_with_format(dir.join("shot.txt"), image::ImageFormat::Png).unwrap();
        still().save(dir.join("shot.PNG")).unwrap();
        still().save(dir.join("one.gif")).unwrap();
        two_frames(&dir.join("two.gif"));
        std::fs::write(dir.join("notes.png"), "not a picture").unwrap();
        std::fs::write(dir.join("clip.mp4"), "").unwrap();

        assert_eq!(editable_kind(&dir.join("one.gif")), Some(Kind::Image));
        assert_eq!(editable_kind(&dir.join("two.gif")), Some(Kind::Video));
        assert_eq!(editable_kind(&dir.join("gone.gif")), Some(Kind::Video));
        // The header of an animated WebP, and of a still one.
        for (flags, kind) in [(0x02, Kind::Video), (0, Kind::Image)] {
            let head = [b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0".as_slice(), &[flags], &[0; 9]].concat();
            std::fs::write(dir.join("a.webp"), head).unwrap();
            assert_eq!(editable_kind(&dir.join("a.webp")), Some(kind));
        }
        assert_eq!(editable_kind(Path::new("/x/.png")), Some(Kind::Image));
        assert_eq!(editable_kind(Path::new("/x/photo.avif")), Some(Kind::Image));
        assert_eq!(editable_kind(Path::new("/x/archive.tar.gz")), None);
        assert_eq!(editable_kind(Path::new("/x.png/readme")), None);

        let why = |name: &str| route(&dir.join(name)).err();
        assert_eq!(why("shot.PNG"), None);
        assert_eq!(why("one.gif"), None);
        assert_eq!(why("shot.txt").unwrap(), "Unisic cannot edit this file type");
        assert_eq!(why("notes.png").unwrap(), "Can't open notes.png for editing");
        assert_eq!(why("gone.png").unwrap(), "Can't find gone.png");
        assert_eq!(why("two.gif").unwrap(), "Trimming a recording is not part of this build yet");
        assert_eq!(why("clip.mp4").unwrap(), "Trimming a recording is not part of this build yet");
        assert_eq!(route(&dir).err().unwrap(), "Unisic opens files, not folders");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_drop_opens_its_first_file_and_says_where_the_rest_went() {
        let dir = scratch("drop");
        for name in ["a.png", "b.png"] {
            still().save(dir.join(name)).unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        let p = |name: &str| dir.join(name);
        let drop = |names: &[&str], remote| {
            let paths: Vec<PathBuf> = names.iter().map(|n| p(n)).collect();
            let (note, chosen) = route_drop(&paths, remote);
            (note, chosen.cloned())
        };
        let note = |text: &str| Some(text.to_string());

        assert_eq!(drop(&[], false), (note("Nothing to open in that drop"), None));
        assert_eq!(drop(&[], true), (note("Unisic can only open files from this computer"), None));
        assert_eq!(drop(&["a.png"], true), (None, Some(p("a.png"))));
        assert_eq!(drop(&["notes.txt"], false), (note("Unisic cannot edit this file type"), None));
        assert_eq!(drop(&["notes.txt", ""], false), (note("Unisic opens files, not folders"), None));
        assert_eq!(drop(&["notes.txt", "b.png", "a.png"], false), (note("Opened b.png. Drop one file at a time to open the others."), Some(p("b.png"))));
        assert_eq!(drop(&["notes.txt", "a.png"], false), (note("Opened a.png. Nothing else in that drop is a file Unisic can open."), Some(p("a.png"))));
        // The chosen file is gone: open_path says so, and no note runs ahead of it.
        assert_eq!(drop(&["gone.png", "a.png"], false), (None, Some(p("gone.png"))));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_overlay_promises_what_the_first_openable_name_says() {
        let v = |names: &[&str]| verdict(&names.iter().map(PathBuf::from).collect::<Vec<_>>());
        assert_eq!(v(&[]), Verdict::Maybe);
        assert_eq!(v(&["/a/shot.JPEG"]), Verdict::Image);
        // A GIF is guessed as a recording here; the drop itself counts its frames.
        assert_eq!(v(&["/a/anim.gif"]), Verdict::Video);
        assert_eq!(v(&["/a/notes.txt", "/a/clip.mkv", "/a/shot.png"]), Verdict::Video);
        assert_eq!(v(&["/a/folder", "/a/notes.txt"]), Verdict::No);
    }

    #[test]
    fn a_jpeg_opens_turned_as_its_exif_orientation_says() {
        let dir = scratch("exif");
        // Red on the left, blue on the right, in whole 8 px blocks so JPEG keeps them apart.
        let wide = image::RgbImage::from_fn(16, 8, |x, _| if x < 8 { image::Rgb([255, 0, 0]) } else { image::Rgb([0, 0, 255]) });
        let mut jpeg = Vec::new();
        wide.write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
        // An APP1 segment right after SOI: a little-endian TIFF with one IFD entry,
        // Orientation (0x0112) = 6, "turn a quarter clockwise to show".
        let tiff = [b"II*\0".as_slice(), &[8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]].concat();
        let mut app1 = vec![0xFF, 0xE1];
        app1.extend(((2 + 6 + tiff.len()) as u16).to_be_bytes());
        app1.extend(b"Exif\0\0");
        app1.extend(tiff);
        jpeg.splice(2..2, app1);
        std::fs::write(dir.join("turned.jpg"), &jpeg).unwrap();

        let image = load(&dir.join("turned.jpg")).unwrap();
        assert_eq!(image.dimensions(), (8, 16));
        let (top, bottom) = (image.get_pixel(4, 3), image.get_pixel(4, 12));
        assert!(top[0] > 200 && top[2] < 60, "the left half ends on top: {top:?}");
        assert!(bottom[2] > 200 && bottom[0] < 60, "the right half ends below: {bottom:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
