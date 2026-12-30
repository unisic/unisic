//! The questions links of a Funic server bring up: one on the page of a file (`unisic://copy/…`,
//! `unisic://edit/…`), with the download into the captures after a yes, and the one in the
//! panel (`unisic://connect/…`), with Connect Funic on the Servers page after a yes.
use crate::Main;
use gpui::{AnyElement, App, FocusHandle, FontWeight, Global, ScrollHandle, Window, div, prelude::*, px};
use page_edit::open::{Kind, editable_kind, load, open_path, show_toast};
use std::path::{Path, PathBuf};
use unisic_history::Entry;
use unisic_i18n::{arg, tr};
use unisic_kit::{kit::*, theme::*, tiles::sheet};
use unisic_shell::{ConnectLink, FileLink};
use unisic_upload::{
    Job,
    funic::{Link, ours},
};

#[derive(Clone)]
struct Sheet {
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// What the keyboard was on before.
    before: Option<FocusHandle>,
}

impl Global for Sheet {}

pub fn question(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let link = cx.try_global::<FileLink>().and_then(|l| l.0.clone());
    let server = cx.try_global::<ConnectLink>().and_then(|l| l.0.clone());
    if link.is_none() && server.is_none() {
        return None;
    }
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
    let height = f32::from(window.viewport_size().height);
    let Some(link) = link else { return Some(connect(server?, (&focus, &scroll), height, cx)) };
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
    Some(sheet(title, div().text_color(TEXT_SECONDARY).child(text), buttons, (&focus, &scroll), height, close))
}

/// Any page can carry the link, so the server's whole name stands alone and large, what it
/// would get is said, and until a yes nothing is sent to it.
fn connect(host: String, at: (&FocusHandle, &ScrollHandle), height: f32, cx: &App) -> AnyElement {
    let now = unisic_kit::settings::text(cx, "activeDestination");
    let line = |text: String| div().text_color(TEXT_SECONDARY).child(text);
    let body = div()
        .flex()
        .flex_col()
        .gap(px(SPACING_M))
        .child(line(tr("A page in your browser asks Unisic to connect to this server:").into()))
        .child(div().text_size(px(FONT_XL)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).child(host.clone()))
        .when(!ours(&host), |body| body.child(line(tr("Whoever runs it sees everything you upload there. Connect only if it is yours or you trust them.").into())))
        .when(!now.is_empty(), |body| body.child(line(arg(tr("Your uploads keep going to %1 until you make this server the default."), &[&now]))));
    let buttons = div()
        .flex()
        .justify_end()
        .gap(px(SPACING_S))
        .child(button("link-cancel", tr("Cancel"), "", Variant::Ghost, true).on_click(|_, window, cx| close(window, cx)))
        .child(button("link-ok", tr("Connect"), "", Variant::Filled, true).on_click(move |_, window, cx| {
            close(window, cx);
            cx.set_global(page_servers::Offered(Some(host.clone())));
            show_page("Servers", window, cx);
        }));
    sheet(tr("Connect to this server?"), body, buttons, at, height, close)
}

fn close(window: &mut Window, cx: &mut App) {
    // One question at a time: the file's first, then the server's.
    match cx.try_global::<FileLink>().is_some_and(|l| l.0.is_some()) {
        true => cx.set_global(FileLink(None)),
        false => cx.set_global(ConnectLink(None)),
    }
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
