// Uploads of captures, after AppContext::uploadFromHistory, uploadFromNotification and
// afterUploadActions: one file to the active server (or one picked by hand), its link
// kept in the history entry, copied and opened as the settings say.

use crate::files;
use gpui::{App, AppContext, Global};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use unisic_kit::{feedback::show_toast, settings};
use unisic_upload::{Job, Links, Payload, Uploads};

/// Where the upload of one file stands, for whoever draws it (the card).
#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    /// 0..1 once curl says; None before.
    Uploading(Option<f32>),
    Done(String),
    Failed(String),
}

enum Upload {
    Running(Arc<Job>),
    Ended(Status),
}

/// The uploads of this run by file.
#[derive(Default)]
struct Uploaded(HashMap<PathBuf, Upload>);

impl Global for Uploaded {}

pub fn status(file: &Path, cx: &App) -> Option<Status> {
    Some(match cx.try_global::<Uploaded>()?.0.get(file)? {
        Upload::Running(job) => Status::Uploading(job.progress()),
        Upload::Ended(status) => status.clone(),
    })
}

/// The servers to pick from, the active one first. Reads upload.json.
pub fn servers() -> Vec<String> {
    Uploads::open_default().map(|u| u.names()).unwrap_or_default()
}

/// History's Upload (App.uploadFromHistory): says so, then uploads to the active server.
pub fn upload_file(file: &Path, cx: &mut App) {
    show_toast(cx, format!("Uploading {}…", files::file_name(file)), false);
    start(file, None, false, cx);
}

/// Uploads `file` to `server`, or to the active one and down its failure chain.
/// A file already on its way is left alone. `trash`: the capture's own upload of the
/// file it saved, after which "Move to the trash after upload" may take the file.
/// A still goes up in the "Upload format"; the file on disk is never touched.
pub fn start(file: &Path, server: Option<String>, trash: bool, cx: &mut App) {
    let uploads = cx.default_global::<Uploaded>();
    if matches!(uploads.0.get(file), Some(Upload::Running(_))) {
        return;
    }
    let job = Arc::new(Job::default());
    uploads.0.insert(file.into(), Upload::Running(job.clone()));
    let (path, picked, format) = (file.to_path_buf(), server.clone(), page_servers::sources::upload_format(cx));
    let upload = cx.background_spawn(async move {
        let uploads = Uploads::open_default().map_err(|e| e.to_string())?;
        let payload = page_servers::sources::in_format(Payload::File(path.clone()), format);
        let links = match picked {
            None => unisic_upload::upload_payload_with(&uploads, &payload, &job)?,
            Some(name) => {
                let done = unisic_upload::upload_to(&uploads.destinations, &[name], &payload, &job)?;
                Links { url: done.url, delete_url: done.delete_url, thumbnail_url: done.thumbnail_url, server: done.server, ..Default::default() }
            }
        };
        // The link belongs to the tile of the file it came from; the page hears of it
        // through the watch on history.json.
        if let Ok(store) = unisic_history::Store::default_location() {
            let _ = store.set_links(&path, links.link(), &links.delete_url);
        }
        Ok::<_, String>(links)
    });
    let file = file.to_path_buf();
    cx.spawn(async move |cx| {
        let result = upload.await;
        cx.update(|cx| {
            let status = match result {
                Ok(links) => {
                    after_upload(&links, cx);
                    if trash && trashes(cx) {
                        trash_after_upload(&file, cx);
                    }
                    Status::Done(links.link().into())
                }
                Err(e) => {
                    let said = match &server {
                        None => format!("Upload failed: {e}"),
                        Some(server) => format!("Upload to {server} failed: {e}"),
                    };
                    show_toast(cx, said, true);
                    Status::Failed(e)
                }
            };
            cx.default_global::<Uploaded>().0.insert(file, Upload::Ended(status));
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Whether an upload the capture made by itself sends its file to the trash: never
/// while an after-capture program is set, which got the path and may still be reading it.
fn trashes(cx: &App) -> bool {
    settings::flag(cx, "afterUploadTrashFile")
        && !(settings::flag(cx, "externalActionEnabled") && !settings::text(cx, "externalActionCommand").trim().is_empty())
}

/// AppContext::trashAfterUpload: the file to the trash, its History entry keeps the link.
fn trash_after_upload(file: &Path, cx: &mut App) {
    if unisic_history::Store::default_location().and_then(|store| store.trash_uploaded(file)).is_err() {
        show_toast(cx, format!("Uploaded, but {} could not be moved to the trash", file.display()), true);
    }
}

/// AppContext::afterUploadActions.
fn after_upload(links: &Links, cx: &mut App) {
    let (url, fell_back) = (links.link().to_string(), !links.note.is_empty());
    // A file server with no public address gives no link: copying "" would only wipe the clipboard.
    if url.is_empty() {
        return show_toast(cx, if fell_back { links.note.clone() } else { "Uploaded".into() }, fell_back);
    }
    let copy = settings::flag(cx, "afterUploadCopyLink");
    if copy {
        files::copy_text(url.clone(), cx);
    }
    show_toast(cx, toast_text(&url, &links.note, copy), fell_back);
    // The link came from the server's answer: only a web link is opened, never a
    // scheme wired to a local handler.
    let web = ["http://", "https://"].iter().any(|s| url.to_ascii_lowercase().starts_with(s));
    if settings::flag(cx, "afterUploadOpenInBrowser") && web {
        cx.open_url(&url);
    }
}

/// `note` is unisic-upload's word on a fallback or a shortener that did not answer.
fn toast_text(url: &str, note: &str, copied: bool) -> String {
    match (copied, note.is_empty()) {
        (true, true) => "Uploaded, link copied".into(),
        (true, false) => format!("{note} Link copied."),
        (false, true) => format!("Uploaded: {url}"),
        (false, false) => format!("{note} {url}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toast_says_what_happened_to_the_link() {
        assert_eq!(toast_text("https://h/a", "", true), "Uploaded, link copied");
        assert_eq!(toast_text("https://h/a", "", false), "Uploaded: https://h/a");
        assert_eq!(toast_text("https://h/a", "A failed, uploaded to B. A: 500", true), "A failed, uploaded to B. A: 500 Link copied.");
        assert_eq!(toast_text("https://h/a", "A failed, uploaded to B. A: 500", false), "A failed, uploaded to B. A: 500 https://h/a");
    }

    #[gpui::test]
    fn the_trash_waits_for_its_switch_and_never_takes_a_file_a_program_reads(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-page-capture-trash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("settings.json")));
            assert!(!trashes(cx));
            settings::set(cx, "afterUploadTrashFile", true);
            assert!(trashes(cx));
            settings::set(cx, "externalActionEnabled", true);
            assert!(trashes(cx), "switched on with no command: nothing reads the file");
            settings::set(cx, "externalActionCommand", "cat %f");
            assert!(!trashes(cx));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Answers every request on a free loopback port with `body`, and hands over what
    // each one sent.
    fn serve(status: u16, body: &'static str) -> (String, std::sync::mpsc::Receiver<Vec<u8>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (sent, got) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut line, mut length, mut expect) = (String::new(), 0, false);
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    let lower = line.to_ascii_lowercase();
                    if let Some(l) = lower.strip_prefix("content-length:") {
                        length = l.trim().parse().unwrap_or(0);
                    }
                    expect |= lower.starts_with("expect: 100");
                    line.clear();
                }
                if expect {
                    let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
                }
                let mut request = vec![0; length];
                let _ = reader.read_exact(&mut request);
                let _ = sent.send(request);
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (url, got)
    }

    // Real curl against a server of the test's own, a data folder of the test's own,
    // and "copy the link" off so the user's clipboard is never touched.
    #[gpui::test]
    fn an_upload_ends_in_the_history_entry_and_a_failure_names_the_picked_server(cx: &mut gpui::TestAppContext) {
        if unisic_upload::find_curl().is_none() {
            return eprintln!("skipped: no curl");
        }
        cx.executor().allow_parking();
        let dir = std::env::temp_dir().join(format!("unisic-page-capture-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        unsafe { std::env::set_var("UNISIC_GPUI_DATA", &dir) };
        let dest = |name: &str, url: String| -> unisic_upload::Destination {
            serde_json::from_value(serde_json::json!({ "name": name, "requestUrl": url, "fileFormName": "file", "urlPath": "$json:url$" })).unwrap()
        };
        let mut uploads = Uploads::open_default().unwrap();
        let (good, got) = serve(200, r#"{"url":"https://h.test/shot"}"#);
        uploads.save_destination(dest("Good", good), "").unwrap();
        uploads.save_destination(dest("Bad", serve(500, "no").0), "").unwrap();
        uploads.set_active("Good").unwrap();
        let file = dir.join("shot.png");
        // Opaque: a JPEG cannot hold transparency, and that one would go up as a PNG.
        let image = unisic_capture::Image::from_pixel(4, 4, unisic_capture::image::Rgba([40, 90, 200, 255]));
        image.save(&file).unwrap();
        let store = unisic_history::Store::default_location().unwrap();
        store.add(&file, &image).unwrap();
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("settings.json")));
            settings::set(cx, "afterUploadCopyLink", false);
            // The active server leads; the built-in ones are listed too.
            assert_eq!(servers()[0], "Good");
            assert!(servers().contains(&"Bad".to_string()));
            start(&file, None, false, cx);
            assert!(matches!(status(&file, cx), Some(Status::Uploading(_))));
            // A second press while it runs starts nothing.
            start(&file, None, false, cx);
        });
        let wait = |cx: &mut gpui::TestAppContext| {
            for _ in 0..600 {
                cx.run_until_parked();
                if !matches!(cx.update(|cx| status(&file, cx)), Some(Status::Uploading(_))) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        };
        wait(cx);
        assert_eq!(cx.update(|cx| status(&file, cx)), Some(Status::Done("https://h.test/shot".into())));
        assert_eq!(store.load().unwrap()[0].url, "https://h.test/shot");
        let has = |body: &[u8], part: &[u8]| body.windows(part.len()).any(|w| w == part);
        let body = got.recv().unwrap();
        assert!(has(&body, b"filename=\"shot.png\"") && has(&body, b"\x89PNG"), "no upload format: the file as it is");
        // An upload format: the bytes sent are a JPEG named for it, the file stays a PNG.
        cx.update(|cx| {
            settings::set(cx, "uploadFormat", "jpg");
            start(&file, None, false, cx);
        });
        wait(cx);
        let body = got.recv().unwrap();
        assert!(has(&body, b"filename=\"shot.jpg\"") && has(&body, b"\xff\xd8\xff"));
        assert!(std::fs::read(&file).unwrap().starts_with(b"\x89PNG"));
        // A copied picture has no file: History gets a tile with its link alone.
        unsafe { std::env::set_var("UNISIC_GPUI_CLIPBOARD", format!("image:{}", file.display())) };
        cx.update(page_servers::sources::upload_clipboard);
        unsafe { std::env::remove_var("UNISIC_GPUI_CLIPBOARD") };
        let linked = (0..600).find_map(|_| {
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(50));
            store.load().unwrap().into_iter().find(|e| e.file.as_os_str().is_empty())
        });
        assert_eq!(linked.map(|e| (e.url, e.width)), Some(("https://h.test/shot".into(), 4)));
        let body = got.recv().unwrap();
        assert!(has(&body, b".jpg\"") && has(&body, b"\xff\xd8\xff"));
        // A server picked by hand has no chain behind it: Bad fails and Good is not tried.
        cx.update(|cx| start(&file, Some("Bad".into()), false, cx));
        wait(cx);
        assert!(matches!(cx.update(|cx| status(&file, cx)), Some(Status::Failed(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
