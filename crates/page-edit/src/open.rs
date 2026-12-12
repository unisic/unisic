//! The open router after AppContext::openPath(): the Edit page's Open button, a drop on the
//! main window and Ctrl+V all end here. An image goes to the editor; anything else gets a
//! toast that says why not.

use crate::editor::{self, ops};
use gpui::{App, ClipboardEntry, FontWeight, Global, PathPromptOptions, div, prelude::*, px, rgb};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use unisic_kit::{kit::*, theme::*};

/// The sentence at the bottom of the main window, and which showing of it this is.
#[derive(Default)]
pub struct Toast {
    text: String,
    serial: u64,
}

impl Global for Toast {}

const TOAST_TIME: Duration = Duration::from_millis(3200);

pub fn show_toast(text: impl Into<String>, cx: &mut App) {
    let toast = cx.default_global::<Toast>();
    (toast.text, toast.serial) = (text.into(), toast.serial + 1);
    let serial = toast.serial;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(TOAST_TIME).await;
        cx.update(|cx| {
            // A later toast has its own timer.
            if cx.global::<Toast>().serial == serial {
                cx.global_mut::<Toast>().text.clear();
            }
        });
    })
    .detach();
}

/// The toast as the main window's last child; it redraws by observing the `Toast` global.
pub fn toast(cx: &App) -> Option<impl IntoElement + use<>> {
    let text = cx.try_global::<Toast>().map(|t| t.text.clone()).filter(|t| !t.is_empty())?;
    Some(
        div().absolute().left_0().right_0().bottom(px(SPACING_L)).flex().justify_center().child(
            div()
                .min_h(px(46.))
                .max_w(relative_width())
                .px(px(22.))
                .py(px(12.))
                .flex()
                .items_center()
                .rounded(px(23.))
                .bg(rgb(SURFACE_HI))
                .border_1()
                .border_color(DIVIDER)
                .shadow(drop_shadow(SHADOW, 4., 24.))
                .child(txt(FONT_M).font_weight(FontWeight::MEDIUM).child(text)),
        ),
    )
}

fn relative_width() -> gpui::DefiniteLength {
    gpui::relative(0.9)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Refusal {
    Missing,
    Folder,
    Type,
}

/// What `path` is to the router: Ok for a still image this build decodes.
pub fn check(path: &Path) -> Result<(), Refusal> {
    let meta = std::fs::metadata(path).map_err(|_| Refusal::Missing)?;
    if meta.is_dir() {
        return Err(Refusal::Folder);
    }
    // What the file is decides, not its name. An animated GIF is a recording, which goes
    // to the trim window in the original and nowhere yet here.
    if !ops::is_image(path) || frames_over_one(path) {
        return Err(Refusal::Type);
    }
    Ok(())
}

fn frames_over_one(path: &Path) -> bool {
    use image::AnimationDecoder;
    let open = || std::fs::File::open(path).ok().map(std::io::BufReader::new);
    let is_gif = open().is_some_and(|mut f| {
        let mut head = [0; 6];
        std::io::Read::read_exact(&mut f, &mut head).is_ok() && &head[..3] == b"GIF"
    });
    is_gif && open().and_then(|f| image::codecs::gif::GifDecoder::new(f).ok()).is_some_and(|d| d.into_frames().take(2).count() > 1)
}

fn refusal_text(path: &Path, why: Refusal) -> String {
    match why {
        Refusal::Missing => format!("Can't find {}", path.file_name().unwrap_or_default().to_string_lossy()),
        Refusal::Folder => "Unisic opens files, not folders".into(),
        Refusal::Type => "Unisic cannot edit this file type".into(),
    }
}

/// Opens `path` in the editor as the file it edits, or says why not.
pub fn open_path(path: PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        let loading = path.clone();
        let loaded = cx.background_spawn(async move { check(&loading).map_err(|why| refusal_text(&loading, why)).and_then(|()| ops::load(&loading).map_err(|_| refusal_text(&loading, Refusal::Type))) }).await;
        cx.update(|cx| match loaded {
            Ok(image) => editor::open_in_editor(image, Some(path), cx),
            Err(text) => show_toast(text, cx),
        });
    })
    .detach();
}

/// A drop of files: the first one that can open wins, and a note says where the rest went.
pub fn open_dropped(paths: &[PathBuf], cx: &mut App) {
    if paths.is_empty() {
        return show_toast("Nothing to open in that drop", cx);
    }
    let openable: Vec<&PathBuf> = paths.iter().filter(|p| check(p).is_ok()).collect();
    let Some(&chosen) = openable.first() else {
        let folder = paths.iter().any(|p| p.is_dir());
        return show_toast(if folder { "Unisic opens files, not folders" } else { "Unisic cannot edit this file type" }, cx);
    };
    if paths.len() > 1 {
        let name = chosen.file_name().unwrap_or_default().to_string_lossy();
        show_toast(
            if openable.len() > 1 {
                format!("Opened {name}. Drop one file at a time to open the others.")
            } else {
                format!("Opened {name}. Nothing else in that drop is a file Unisic can open.")
            },
            cx,
        );
    }
    open_path(chosen.clone(), cx);
}

/// Ctrl+V and the Edit page's Paste: an image on the clipboard opens as a fresh capture (it
/// has no file to overwrite), a copied file goes through `open_path`.
pub fn paste(cx: &mut App) {
    let Some(item) = cx.read_from_clipboard() else { return show_toast("The clipboard is empty", cx) };
    let entries = item.entries();
    let image = entries.iter().find_map(|e| match e {
        ClipboardEntry::Image(i) => image::load_from_memory(&i.bytes).ok().map(|i| i.into_rgba8()),
        _ => None,
    });
    if let Some(image) = image {
        return editor::open_in_editor(image, None, cx);
    }
    let files: Vec<&PathBuf> = entries
        .iter()
        .filter_map(|e| match e {
            ClipboardEntry::ExternalPaths(p) => Some(p.paths().iter()),
            _ => None,
        })
        .flatten()
        .collect();
    match files.iter().find(|p| check(p).is_ok()).or(files.first()) {
        Some(&path) => open_path(path.clone(), cx),
        None => show_toast("The clipboard holds no image to paste", cx),
    }
}

/// The Edit page's "Edit an image": the system's file dialog, then `open_path`.
// shortcut: gpui's portal call passes no title and no filters, so the dialog lists every
// file where the original lists images under "Open an image to edit"; open_path refuses
// the rest. Pass ops::OPEN_EXTENSIONS once PathPromptOptions takes filters.
pub fn open_dialog(cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open".into()) });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = chosen.await
            && let Some(path) = paths.into_iter().next()
        {
            cx.update(|cx| open_path(path, cx));
        }
    })
    .detach();
}

/// Dev switches for the router with no pointer: UNISIC_GPUI_DROP="<path>:<path>" is a
/// drop of those files on the main window, UNISIC_GPUI_PASTE=1 a Ctrl+V.
pub fn dev(cx: &mut App) {
    if let Some(paths) = std::env::var_os("UNISIC_GPUI_DROP") {
        open_dropped(&std::env::split_paths(&paths).collect::<Vec<_>>(), cx);
    }
    if std::env::var_os("UNISIC_GPUI_PASTE").is_some() {
        paste(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Frame, RgbaImage, codecs::gif::GifEncoder};

    #[test]
    fn the_router_takes_stills_and_says_why_not_for_the_rest() {
        let dir = std::env::temp_dir().join(format!("unisic-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let still = RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]));
        // A PNG under a name that says text still opens: the content decides.
        still.save_with_format(dir.join("shot.txt"), image::ImageFormat::Png).unwrap();
        still.save(dir.join("one.gif")).unwrap();
        let mut gif = GifEncoder::new(std::fs::File::create(dir.join("two.gif")).unwrap());
        for _ in 0..2 {
            gif.encode_frame(Frame::from_parts(still.clone(), 0, 0, Delay::from_numer_denom_ms(100, 1))).unwrap();
        }
        drop(gif);
        std::fs::write(dir.join("notes.png"), "not a picture").unwrap();
        assert_eq!(check(&dir.join("shot.txt")), Ok(()));
        assert_eq!(check(&dir.join("one.gif")), Ok(()));
        assert_eq!(check(&dir.join("two.gif")), Err(Refusal::Type));
        assert_eq!(check(&dir.join("notes.png")), Err(Refusal::Type));
        assert_eq!(check(&dir), Err(Refusal::Folder));
        assert_eq!(check(&dir.join("gone.png")), Err(Refusal::Missing));
        assert_eq!(refusal_text(&dir.join("gone.png"), Refusal::Missing), "Can't find gone.png");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
