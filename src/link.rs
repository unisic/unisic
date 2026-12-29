//! The question a link on the page of a Funic file brings up (`unisic://copy/…`,
//! `unisic://edit/…`), and the download into the captures after a yes.
use crate::Main;
use gpui::{AnyElement, App, FocusHandle, Global, ScrollHandle, Window, div, prelude::*, px};
use page_edit::open::{Kind, editable_kind, load, open_path, show_toast};
use std::path::{Path, PathBuf};
use unisic_history::Entry;
use unisic_i18n::{arg, tr};
use unisic_kit::{kit::*, theme::*, tiles::sheet};
use unisic_shell::FileLink;
use unisic_upload::{Job, funic::Link};

#[derive(Clone)]
struct Sheet {
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// What the keyboard was on before.
    before: Option<FocusHandle>,
}

impl Global for Sheet {}

pub fn question(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let link = cx.try_global::<FileLink>()?.0.clone()?;
    if !cx.has_global::<Sheet>() {
        let sheet = Sheet { focus: cx.focus_handle(), scroll: ScrollHandle::new(), before: None };
        cx.set_global(sheet);
    }
    if !cx.global::<Sheet>().focus.contains_focused(window, cx) {
        let before = window.focused(cx);
        let sheet = cx.global_mut::<Sheet>();
        sheet.before = before;
        let focus = sheet.focus.clone();
        window.focus(&focus, cx);
    }
    let Sheet { focus, scroll, .. } = cx.global::<Sheet>().clone();
    let (title, text) = match link.edit {
        true => (tr("Open this file in Unisic?"), tr("Unisic will download %1 from %2, add it to your captures and open it.")),
        false => (tr("Copy this file to Unisic?"), tr("Unisic will download %1 from %2 and add it to your captures.")),
    };
    let text = arg(text, &[&link.name, &link.host]);
    let buttons = div()
        .flex()
        .justify_end()
        .gap(px(SPACING_S))
        .child(button("link-cancel", tr("Cancel"), "", Variant::Ghost, true).on_click(|_, window, cx| close(window, cx)))
        .child(button("link-ok", tr("Download"), "", Variant::Filled, true).on_click(move |_, window, cx| {
            close(window, cx);
            download(link.clone(), cx);
        }));
    let height = f32::from(window.viewport_size().height);
    Some(sheet(title, div().text_color(TEXT_SECONDARY).child(text), buttons, (&focus, &scroll), height, close))
}

fn close(window: &mut Window, cx: &mut App) {
    cx.set_global(FileLink(None));
    if let Some(before) = cx.global_mut::<Sheet>().before.take() {
        window.focus(&before, cx);
    }
    window.refresh();
}

fn download(link: Link, cx: &mut App) {
    let folder = match link.video() {
        true => page_record::replay::first_folder(&["videoSaveDirectory"], cx),
        false => Some(unisic_kit::dialog::save_folder(cx)),
    };
    let Some(folder) = folder else { return show_toast(tr("The captures folder cannot be written"), cx) };
    show_toast(arg(tr("Downloading %1…"), &[&link.name]), cx);
    cx.spawn(async move |cx| {
        let (edit, name) = (link.edit, link.name.clone());
        let got = cx.background_spawn(async move { save(&link, &folder) }).await;
        cx.update(|cx| match got {
            Ok(entry) => {
                let file = entry.file.clone();
                cx.global::<Main>().history.clone().update(cx, |list, cx| {
                    list.insert(0, entry);
                    unisic_history::cap(list);
                    cx.notify();
                });
                match edit {
                    true => open_path(file, cx),
                    false => show_toast(arg(tr("Added %1 to your captures"), &[&name]), cx),
                }
            }
            Err(e) => show_toast(arg(tr("Could not download %1: %2"), &[&name, &e]), cx),
        });
    })
    .detach();
}

/// Downloads into `folder` and puts the file in the history on disk.
fn save(link: &Link, folder: &Path) -> Result<Entry, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    // Hidden until it is whole. The same link twice at once: the second one fails here.
    let part = folder.join(format!(".{}.{}.part", link.name, std::process::id()));
    std::fs::File::create_new(&part).map_err(|e| e.to_string())?;
    let kept = link.fetch(&part, &Job::default()).and_then(|()| {
        let file = free(folder, &link.name);
        std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
        Ok(file)
    });
    let file = kept.inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    if editable_kind(&file) == Some(Kind::Video) {
        let kind = if link.video() { "video" } else { "gif" };
        return Ok(unisic_history::record_recording(&file, kind, "", unisic_record::poster(&file, 0.).as_ref()));
    }
    match load(&file) {
        Ok(image) => Ok(unisic_history::record(&file, &image)),
        // This build cannot decode AVIF; ffmpeg can.
        Err(_) if link.name.ends_with(".avif") => Ok(unisic_history::record_recording(&file, "image", "", unisic_record::poster(&file, 0.).as_ref())),
        Err(e) => {
            let _ = std::fs::remove_file(&file);
            Err(e)
        }
    }
}

/// `name` in `folder`, numbered when it is taken. M4V is MP4 by another name, one the trim
/// window does not know.
fn free(folder: &Path, name: &str) -> PathBuf {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let ext = if ext == "m4v" { "mp4" } else { ext };
    let first = folder.join(format!("{stem}.{ext}"));
    std::iter::once(first).chain((1u32..).map(|n| folder.join(format!("{stem} ({n}).{ext}")))).find(|p| !p.exists()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_taken_name_gets_a_number_and_m4v_becomes_mp4() {
        let dir = std::env::temp_dir().join(format!("unisic-link-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::free(&dir, "ab.m4v"), dir.join("ab.mp4"));
        std::fs::write(dir.join("ab.mp4"), "").unwrap();
        assert_eq!(super::free(&dir, "ab.m4v"), dir.join("ab (1).mp4"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
