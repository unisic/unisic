// Uploads of captures, after AppContext::uploadFromHistory, uploadFromNotification,
// finishCapture and afterUploadActions: one file or capture to the active server (or
// one picked), its link kept in the history entry, copied and opened as the settings say.

use crate::files;
use gpui::{App, AppContext, Global};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use unisic_after::{save, template};
use unisic_capture::Image;
use unisic_history::Id;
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
    start(Send::file(file), cx);
}

/// One upload, as `start` takes it.
pub struct Send {
    /// What the card and History find the upload by: the file, or a capture's stand-in.
    pub key: PathBuf,
    /// A capture still in memory, encoded now under this name; None sends the file `key`.
    pub image: Option<(Arc<Image>, String)>,
    /// The history entry that takes the link; None finds it by `key`.
    pub entry: Option<Id>,
    /// A server to try first, then the failure chain; None is the active one.
    pub server: Option<String>,
    /// `server` alone, no chain behind it (the card's server menu).
    pub only: bool,
    /// afterUploadTrashFile applies: `key` is the saved capture.
    pub trash: bool,
}

impl Send {
    pub fn file(file: &Path) -> Send {
        Send { key: file.into(), image: None, entry: None, server: None, only: false, trash: false }
    }
}

/// Starts `send`; one already on its way under the same key is left alone. The bytes
/// are in the upload format when one is set: a capture is encoded in it (or in the
/// save format), a still image file is re-encoded when it is in another; the file on
/// disk is never touched.
pub fn start(send: Send, cx: &mut App) {
    let uploads = cx.default_global::<Uploaded>();
    if matches!(uploads.0.get(&send.key), Some(Upload::Running(_))) {
        return;
    }
    let job = Arc::new(Job::default());
    uploads.0.insert(send.key.clone(), Upload::Running(job.clone()));
    let wanted = template::upload_format(&settings::text(cx, "uploadFormat"));
    let format = wanted.unwrap_or_else(|| template::extension_for(&settings::text(cx, "imageFormat")));
    let quality = settings::int(cx, "imageQuality").clamp(1, 100) as u8;
    let Send { key, image, entry, server, only, trash } = send;
    let (path, picked) = (key.clone(), server.clone());
    let upload = cx.background_spawn(async move {
        let encoded = |image: &Image, name: &str| -> Result<Payload, String> {
            let e = save::encode(image, format, quality).map_err(|e| format!("Could not encode {name} for upload: {e}"))?;
            Ok(Payload::Data { name: template::with_extension(name, e.ext), mime: template::mime_for(e.ext).into(), bytes: e.bytes })
        };
        let payload = match &image {
            Some((image, name)) => encoded(image, name)?,
            None => page_servers::sources::in_format(Payload::File(path.clone()), wanted.map(|w| (w, quality))),
        };
        let uploads = Uploads::open_default().map_err(|e| e.to_string())?;
        let links = match picked {
            Some(name) if only => {
                let done = unisic_upload::upload_to(&uploads.destinations, &[name], &payload, &job)?;
                Links { url: done.url, delete_url: done.delete_url, thumbnail_url: done.thumbnail_url, server: done.server, ..Default::default() }
            }
            picked => unisic_upload::upload_payload_to(&uploads, picked.as_deref().unwrap_or(""), &payload, &job)?,
        };
        // The link belongs to the tile of the capture it came from; the page hears of it
        // through the watch on history.json.
        if let Ok(store) = unisic_history::Store::default_location() {
            let _ = match entry {
                Some(id) => store.set_links_by_id(id, links.link(), &links.delete_url),
                None => store.set_links(&path, links.link(), &links.delete_url),
            };
        }
        Ok::<_, String>(links)
    });
    cx.spawn(async move |cx| {
        let result = upload.await;
        cx.update(|cx| {
            let status = match result {
                Ok(links) => {
                    after_upload(&links, cx);
                    if trash {
                        trash_after_upload(&key, cx);
                    }
                    Status::Done(links.link().into())
                }
                Err(e) => {
                    let said = match server.filter(|_| only) {
                        None => format!("Upload failed: {e}"),
                        Some(server) => format!("Upload to {server} failed: {e}"),
                    };
                    show_toast(cx, said, true);
                    Status::Failed(e)
                }
            };
            cx.default_global::<Uploaded>().0.insert(key, Upload::Ended(status));
            cx.refresh_windows();
        });
    })
    .detach();
}

/// AppContext::trashAfterUpload, for an uploaded capture's file (`file`), the recorder's
/// included. Off while an after-capture program is set up or still reads the file.
pub fn trash_after_upload(file: &Path, cx: &mut App) {
    let action = settings::flag(cx, "externalActionEnabled") && !settings::text(cx, "externalActionCommand").trim().is_empty()
        || crate::action::reads(file, cx);
    if !settings::flag(cx, "afterUploadTrashFile") || file.as_os_str().is_empty() || action {
        return;
    }
    if unisic_history::trash_uploaded(file).is_err() {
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

    // Answers every request on a free loopback port with `body`.
    fn serve(status: u16, body: &'static str) -> String {
        serve_into(status, body, Default::default())
    }

    // `serve` that keeps each request's body in `sink`.
    fn serve_into(status: u16, body: &'static str, sink: Arc<std::sync::Mutex<Vec<u8>>>) -> String {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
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
                let mut got = vec![0; length];
                let _ = reader.read_exact(&mut got);
                *sink.lock().unwrap() = got;
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        url
    }

    // Real curl against a server of the test's own, a data folder of the test's own,
    // and "copy the link" off so the user's clipboard is never touched.
    #[gpui::test]
    fn an_upload_ends_in_the_history_entry_in_the_upload_format(cx: &mut gpui::TestAppContext) {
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
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        uploads.save_destination(dest("Good", serve_into(200, r#"{"url":"https://h.test/shot"}"#, sent.clone())), "").unwrap();
        uploads.save_destination(dest("Bad", serve(500, "no")), "").unwrap();
        uploads.set_active("Good").unwrap();
        let file = dir.join("shot.png");
        // Opaque, or a JPEG of it would come back a PNG for its alpha.
        let image = unisic_capture::Image::from_pixel(4, 4, unisic_capture::image::Rgba([9, 9, 9, 255]));
        image.save(&file).unwrap();
        let store = unisic_history::Store::default_location().unwrap();
        store.add(&file, &image).unwrap();
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("settings.json")));
            settings::set(cx, "afterUploadCopyLink", false);
            // The active server leads; the built-in ones are listed too.
            assert_eq!(servers()[0], "Good");
            assert!(servers().contains(&"Bad".to_string()));
            start(Send::file(&file), cx);
            assert!(matches!(status(&file, cx), Some(Status::Uploading(_))));
            // A second press while it runs starts nothing.
            start(Send::file(&file), cx);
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
        // A server picked by hand has no chain behind it: Bad fails and Good is not tried.
        cx.update(|cx| start(Send { server: Some("Bad".into()), only: true, ..Send::file(&file) }, cx));
        wait(cx);
        assert!(matches!(cx.update(|cx| status(&file, cx)), Some(Status::Failed(_))));
        let said = |sent: &std::sync::Mutex<Vec<u8>>| String::from_utf8_lossy(&sent.lock().unwrap()).into_owned();
        assert!(said(&sent).contains("filename=\"shot.png\""), "{}", said(&sent));

        // An upload format re-encodes the file on the wire and leaves it on disk.
        let before = std::fs::read(&file).unwrap();
        cx.update(|cx| {
            settings::set(cx, "uploadFormat", "JPEG");
            start(Send::file(&file), cx);
        });
        wait(cx);
        assert!(said(&sent).contains("filename=\"shot.jpg\"") && said(&sent).contains("image/jpeg"), "{}", said(&sent));
        assert_eq!(std::fs::read(&file).unwrap(), before);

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
        assert!(said(&sent).contains(".jpg\"") && said(&sent).contains("image/jpeg"), "{}", said(&sent));

        // An unsaved capture goes up from its pixels and its link lands on its entry.
        let entry = store.add(Path::new(""), &image).unwrap();
        let key = dir.join("unsaved-capture");
        cx.update(|cx| {
            settings::set(cx, "uploadFormat", "");
            let send = Send { key: key.clone(), image: Some((Arc::new(image.clone()), "cap.webp".into())), entry: Some(entry.id()), server: None, only: false, trash: true };
            start(send, cx);
        });
        for _ in 0..600 {
            cx.run_until_parked();
            if !matches!(cx.update(|cx| status(&key, cx)), Some(Status::Uploading(_))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(cx.update(|cx| status(&key, cx)), Some(Status::Done("https://h.test/shot".into())));
        assert!(said(&sent).contains("filename=\"cap.png\""), "{}", said(&sent));
        assert!(store.load().unwrap().iter().any(|e| e.id() == entry.id() && e.url == "https://h.test/shot"));

        // trashAfterUpload's guards: off, or a program set up to read the file, keep it.
        cx.update(|cx| {
            trash_after_upload(&file, cx);
            settings::set(cx, "afterUploadTrashFile", true);
            settings::set(cx, "externalActionEnabled", true);
            settings::set(cx, "externalActionCommand", "true");
            trash_after_upload(&file, cx);
        });
        assert!(file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
