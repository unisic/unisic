//! The smoke test's steps on history, imports, the clipboard, the main window and uploads.

use super::{dev_image, pause, png, scratch};
use gpui::{AnyWindowHandle, App, AppContext, AsyncApp, ClipboardEntry, ClipboardItem, ClipboardKind, Task};
use page_settings::dev::keep_window;
use std::{
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use unisic_history::{Id, Store, filter::Filter};
use unisic_upload::{Destination, Job, Uploads};

const FULL: &str = "SKIP (history is full, the fixture would evict a capture)";

/// historyFilterCheck: four scratch entries, one per filter. Only they are asserted, the
/// user's history shares the list and matches the same filters. Pathless, so removing
/// them sends nothing to the trash, and they go whatever happened in between.
pub fn history_filters() -> String {
    let store = match Store::default_location() {
        Ok(store) => store,
        Err(e) => return format!("FAIL ({e})"),
    };
    let mut seeded = Vec::new();
    let checked = filters(&store, &mut seeded);
    let _ = store.set_favorite(&seeded, false);
    let _ = store.remove(&seeded);
    let left = store.load().map(|all| all.iter().any(|e| seeded.contains(&e.id())));
    let mut fails = match checked {
        Ok(None) => return FULL.into(),
        Ok(Some(fails)) => fails,
        Err(e) => return format!("FAIL ({e})"),
    };
    if !matches!(left, Ok(false)) {
        fails.push("removeByIds");
    }
    if fails.is_empty() {
        "PASS (kind, replay, uploaded, starred, search, batch delete)".into()
    } else {
        format!("FAIL ({})", fails.join(", "))
    }
}

fn filters(store: &Store, seeded: &mut Vec<Id>) -> io::Result<Option<Vec<&'static str>>> {
    if store.load()?.len() + 4 > unisic_history::LIMIT {
        return Ok(None);
    }
    let (img, none) = (dev_image(), Path::new(""));
    let mut seed = |entry: io::Result<unisic_history::Entry>| -> io::Result<Id> {
        let id = entry?.id();
        seeded.push(id);
        Ok(id)
    };
    let image = seed(store.add_link(&img, "", ""))?;
    let rec = seed(store.add_recording(none, "gif", "", Some(&img)))?;
    let replay = seed(store.add_recording(none, "video", "replay", Some(&img)))?;
    let uploaded = seed(store.add_link(&img, "https://example.invalid/smoke-xyzzy.png", ""))?;
    let all = [image, rec, replay, uploaded];
    let mut fails = Vec::new();
    let mut expect = |what, filter: Filter, want: &[Id]| -> io::Result<()> {
        let seen = filter.ids(&store.load()?);
        if all.iter().any(|id| seen.contains(id) != want.contains(id)) {
            fails.push(what);
        }
        Ok(())
    };
    let kind = |kind: &str| Filter { kind: kind.into(), ..Default::default() };
    expect("kind=gif", kind("gif"), &[rec])?;
    expect("kind=replay", kind("replay"), &[replay])?;
    expect("kind=image", kind("image"), &[image, uploaded])?;
    expect("uploadedOnly", Filter { uploaded: true, ..Default::default() }, &[uploaded])?;
    store.set_favorite(&[image], true)?;
    expect("favoritesOnly", Filter { favorites: true, ..Default::default() }, &[image])?;
    store.set_favorite(&[image], false)?;
    expect("search", Filter { search: "xyzzy".into(), ..Default::default() }, &[uploaded])?;
    expect("no filter", Filter::default(), &all)?;
    Ok(Some(fails))
}

/// The history favorite step: star a pathless entry, read it back, unstar. The entry
/// goes again, where the original leaves it in the list.
pub fn history_favorite() -> String {
    let result = (|| -> io::Result<String> {
        let store = Store::default_location()?;
        if store.load()?.len() >= unisic_history::LIMIT {
            return Ok(FULL.into());
        }
        let id = store.add_link(&dev_image(), "", "")?.id();
        let set = store.set_favorite(&[id], true);
        let fav = set.is_ok() && store.load().is_ok_and(|all| all.iter().any(|e| e.id() == id && e.favorite));
        // A starred entry stays through `remove`.
        store.set_favorite(&[id], false)?;
        store.remove(&[id])?;
        Ok(super::word(fav))
    })();
    result.unwrap_or_else(|e| format!("FAIL ({e})"))
}

fn main_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<crate::Main>().and_then(|main| main.window).map(Into::into)
}

pub fn scroll_handoff(cx: &mut App) -> Task<String> {
    let owner = main_window(cx).map(|w| w.window_id());
    Task::ready(page_capture::region::handoff_check(owner, cx))
}

/// hideOnCaptureCheck.
pub fn hide_while_capturing(cx: &mut App) -> Task<String> {
    match main_window(cx) {
        Some(owner) => page_capture::hide_check(owner, cx),
        None => Task::ready("SKIP (main window not open)".into()),
    }
}

fn editors(cx: &App) -> Vec<AnyWindowHandle> {
    cx.windows().into_iter().filter(|w| w.downcast::<page_edit::editor::Editor>().is_some()).collect()
}

/// Runs `act`, then gives the editor a moment to come up: true when `want` more editor
/// windows are open, and no more than that. A refusal (`want` 0) gets a second in which
/// nothing may open.
async fn opens(cx: &AsyncApp, want: usize, act: impl FnOnce(&mut App)) -> bool {
    let before = cx.update(|cx| {
        let before = editors(cx).len();
        act(cx);
        before
    });
    for _ in 0..if want == 0 { 10 } else { 30 } {
        pause(cx, 100).await;
        if want > 0 && cx.update(|cx| editors(cx).len()) >= before + want {
            // One too many would be up a moment later.
            pause(cx, 300).await;
            break;
        }
    }
    cx.update(|cx| editors(cx).len()) == before + want
}

/// CheckWindowCollector: the editors a check opened close with it, and its fixtures go.
async fn tidy(cx: &AsyncApp, had: Vec<AnyWindowHandle>, dir: &Path) {
    cx.update(|cx| {
        for window in editors(cx).into_iter().filter(|w| !had.contains(w)) {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    });
    let _ = std::fs::remove_dir_all(dir);
}

fn fixtures(dir: &Path, png_name: &str, txt_name: &str) -> Option<(PathBuf, PathBuf)> {
    let (png, txt) = (dir.join(png_name), dir.join(txt_name));
    (dev_image().save(&png).is_ok() && std::fs::write(&txt, "not an image\n").is_ok()).then_some((png, txt))
}

/// The edit from history step: a saved capture with a history entry opens in the editor
/// by the History page's Edit, over its file.
pub fn edit_from_history(cx: &mut App) -> Task<String> {
    let options = page_capture::options(cx);
    cx.spawn(async move |cx| {
        let saved = cx
            .background_spawn(async move {
                let dir = options.folder.or_else(unisic_capture::default_folder)?;
                let (img, file) = (dev_image(), dir.join("smoketest-edit.png"));
                std::fs::create_dir_all(&dir).ok()?;
                unisic_after::save::save_exact(&img, &file, "png", options.quality).ok()?;
                unisic_history::record(&file, &img);
                Some(file)
            })
            .await;
        let Some(file) = saved else { return "FAIL (couldn't save source)".into() };
        let had = cx.update(|cx| editors(cx));
        let opened = opens(cx, 1, |cx| page_capture::after::EDIT_FILE.iter().for_each(|edit| edit(&file, cx))).await;
        cx.update(|cx| editors(cx).into_iter().filter(|w| !had.contains(w)).for_each(keep_window));
        if opened { "PASS (overwrite editor)".into() } else { "FAIL".into() }
    })
}

/// importDropCheck.
pub fn drop_import(cx: &mut App) -> Task<String> {
    use page_edit::open::{open_dropped, open_path};
    let dir = scratch("drop");
    if std::fs::create_dir_all(&dir).is_err() {
        return Task::ready("FAIL (no scratch dir)".into());
    }
    let had = editors(cx);
    cx.spawn(async move |cx| {
        let verdict = async {
            let (png2, gone) = (dir.join("unisic-drop-2.png"), dir.join("gone.png"));
            let Some((png, txt)) = fixtures(&dir, "unisic-drop.png", "unisic-drop.txt").filter(|_| dev_image().save(&png2).is_ok()) else {
                return "FAIL (couldn't write the fixture)";
            };
            if !opens(cx, 1, |cx| open_dropped(&[png.clone()], false, cx)).await {
                return "FAIL (a dropped image did not open the editor)";
            }
            if !opens(cx, 0, |cx| open_dropped(&[], true, cx)).await {
                return "FAIL (a remote url was not refused)";
            }
            if !opens(cx, 0, |cx| open_dropped(&[txt.clone()], false, cx)).await {
                return "FAIL (an unsupported file was not refused)";
            }
            if !opens(cx, 0, |cx| open_path(gone, cx)).await {
                return "FAIL (a missing file was not refused)";
            }
            let folder = |cx: &mut App| {
                open_dropped(&[dir.clone()], false, cx);
                open_path(dir.clone(), cx);
            };
            if !opens(cx, 0, folder).await {
                return "FAIL (a dropped folder was not refused)";
            }
            let several = |cx: &mut App| {
                open_dropped(&[txt, png.clone()], false, cx);
                open_dropped(&[png, png2], false, cx);
            };
            if !opens(cx, 2, several).await {
                return "FAIL (a multi-file drop opened the wrong number of windows)";
            }
            // A drag out of a browser carries pixels, not a path.
            let mut data = false;
            if !opens(cx, 1, |cx| data = page_edit::open::open_image_data(&super::png(&dev_image()), cx)).await || !data {
                return "FAIL (dropped image data did not open the editor)";
            }
            if cx.update(|cx| page_edit::open::open_image_data(b"definitely not a PNG", cx)) {
                return "FAIL (junk bytes were accepted as an image)";
            }
            "PASS (file, pixels, multi-drop; remote/unsupported/missing/folder refused)"
        }
        .await;
        tidy(cx, had, &dir).await;
        verdict.into()
    })
}

/// clipboardImportCheck: what Ctrl+V does with each kind of clipboard, handed over as an
/// item, so the system clipboard is neither read nor written.
pub fn paste_import(cx: &mut App) -> Task<String> {
    use page_edit::open::paste_item;
    let dir = scratch("paste");
    if std::fs::create_dir_all(&dir).is_err() {
        return Task::ready("FAIL (no scratch dir)".into());
    }
    let had = editors(cx);
    let files = |paths: Vec<PathBuf>| ClipboardItem { entries: vec![ClipboardEntry::ExternalPaths(gpui::ExternalPaths(paths.into()))] };
    cx.spawn(async move |cx| {
        let verdict = async {
            let pixels = ClipboardItem::new_image(&gpui::Image::from_bytes(gpui::ImageFormat::PNG, png(&dev_image())));
            if !opens(cx, 1, |cx| paste_item(Some(pixels), cx)).await {
                return "FAIL (a clipboard image did not open the editor)";
            }
            let Some((png, txt)) = fixtures(&dir, "unisic-paste.png", "unisic-paste.txt") else {
                return "FAIL (couldn't write the fixture)";
            };
            if !opens(cx, 1, |cx| paste_item(Some(files(vec![png.clone()])), cx)).await {
                return "FAIL (a copied file did not open the editor)";
            }
            if !opens(cx, 1, |cx| paste_item(Some(files(vec![txt, png])), cx)).await {
                return "FAIL (a multi-file paste skipped the openable file)";
            }
            let text = ClipboardItem::new_string("Unisic paste import check".into());
            if !opens(cx, 0, |cx| paste_item(Some(text), cx)).await {
                return "FAIL (plain text was opened as a capture)";
            }
            if !opens(cx, 0, |cx| paste_item(None, cx)).await {
                return "FAIL (an empty clipboard opened something)";
            }
            "PASS (image, copied file, multi-file copy; plain text and an empty clipboard refused)"
        }
        .await;
        tidy(cx, had, &dir).await;
        verdict.into()
    })
}

/// The clipboard history hint step: the test image is copied as a capture is, and the
/// offer for a picture carries the mark that makes Klipper keep it.
pub fn clipboard_hint(cx: &mut App) -> Task<String> {
    let copied = cx.background_spawn(async { page_capture::after::copy_step(&dev_image()) });
    cx.spawn(async move |cx| {
        if let Ok(left) = copied.await {
            cx.update(|cx| page_capture::after::copy_fallback(left, cx));
        }
        let blue = unisic_capture::Image::from_pixel(8, 8, unisic_capture::image::Rgba([0, 0, 255, 255]));
        let offers = unisic_after::clipboard::image_offers(png(&blue));
        let has = |mime: &str| offers.iter().any(|(m, _)| *m == mime);
        if has("image/png") && has("x-kde-force-image-copy") { "PASS (Klipper history hint attached)" } else { "FAIL (hint missing)" }.into()
    })
}

/// copyFileCheck: the offer for a file is its url, its path as text and the GTK list, and
/// copying it leaves it on the clipboard.
// shortcut: gpui reads a foreign offer back as text or a picture only, so what is read
// back is the path, not the url list. Check the urls once gpui hands them over.
pub fn copy_file(cx: &mut App) -> Task<String> {
    use unisic_after::clipboard::{file_offers, file_uri};
    let path = std::env::temp_dir().join("unisic copy ż.gif");
    let (uri, text) = (file_uri(&path), path.to_string_lossy().into_owned());
    let offers = file_offers(&path);
    let offer = |mime: &str| offers.iter().find(|(m, _)| *m == mime).map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned());
    let built = offer("text/uri-list").is_some_and(|urls| urls.lines().eq([uri.as_str()]))
        && offer("text/plain;charset=utf-8").as_deref() == Some(text.as_str())
        && offer("x-special/gnome-copied-files") == Some(format!("copy\n{uri}"));
    page_capture::files::copy_file(path, cx);
    cx.spawn(async move |cx| {
        let mut landed = false;
        for _ in 0..20 {
            pause(cx, 100).await;
            landed = cx.update(|cx| cx.read_clipboard(ClipboardKind::Standard).and_then(|item| item.text())).is_some_and(|got| got.trim_end() == text);
            if landed {
                break;
            }
        }
        if built && !landed && cx.update(|cx| cx.active_window().is_none()) {
            return super::UNFOCUSED.into();
        }
        if built && landed { "PASS (file, path text and GTK list)".into() } else { format!("FAIL (offer={} clipboard={})", built as u8, landed as u8) }
    })
}

/// previewHopCheck's opening half; `hop_check` carries the preview over.
pub fn preview_hop(cx: &mut App) -> Task<String> {
    if !unisic_shell::dialogs::capable("layer-shell") {
        return Task::ready("SKIP (no layer-shell, the compositor moves the window)".into());
    }
    if cx.displays().len() < 2 {
        return Task::ready("SKIP (one screen)".into());
    }
    let file = scratch("hop.png");
    if dev_image().save(&file).is_err() {
        return Task::ready("FAIL (preview did not open)".into());
    }
    let had = cx.windows();
    page_capture::preview::open_with(&file, false, cx);
    cx.spawn(async move |cx| {
        // The file is read on a worker and the surface maps after it.
        pause(cx, 1500).await;
        let result = cx.update(page_capture::preview::hop_check).await;
        cx.update(|cx| cx.windows().into_iter().filter(|w| !had.contains(w)).for_each(keep_window));
        let _ = std::fs::remove_file(file);
        result
    })
}

/// altHotkeysCheck, where KGlobalAccel is the backend in use.
pub fn alternate_hotkeys(cx: &mut App) -> Task<String> {
    if unisic_shell::hotkeys::backend_name(cx) != "kglobalaccel" {
        return Task::ready("SKIP (no KGlobalAccel)".into());
    }
    #[cfg(target_os = "linux")]
    return cx.background_spawn(async { unisic_shell::hotkeys::alternates_check() });
    #[cfg(not(target_os = "linux"))]
    Task::ready("SKIP (no KGlobalAccel)".into())
}

/// The capture delay step: a one-off delay of 1100 ms holds the capture back a second.
pub fn capture_delay(cx: &mut App) -> Task<String> {
    if !cx.has_global::<unisic_shell::Shell>() {
        return Task::ready("SKIP (no shell)".into());
    }
    cx.global_mut::<unisic_shell::Shell>().next_delay_ms = Some(1100);
    let (delay, task) = page_capture::delay_now(cx);
    // The hotkey's task was not ours to take.
    cx.global_mut::<unisic_shell::Shell>().next_task = task;
    cx.spawn(async move |cx| {
        let start = Instant::now();
        page_capture::wait(delay, cx).await;
        if start.elapsed() >= Duration::from_millis(1000) { "PASS" } else { "FAIL (fired early)" }.into()
    })
}

/// watchFolderCheck: a file that was there, a dotfile and a partial download stay, a new
/// file is handed over once it has held still.
pub fn watched_folder(cx: &mut App) -> Task<String> {
    use unisic_upload::watch::{FolderWatch, SETTLE};
    cx.spawn(async move |cx| {
        let dir = scratch("watch");
        let write = |name: &str| std::fs::write(dir.join(name), "x").is_ok();
        if std::fs::create_dir_all(&dir).is_err() {
            return "SKIP (no temporary folder)".into();
        }
        let verdict = async {
            if !write("old.txt") {
                return format!("FAIL (could not write into {})", dir.display());
            }
            let mut watch = FolderWatch::default();
            if watch.set_path(&dir.join("old.txt").to_string_lossy()) || !watch.path().as_os_str().is_empty() {
                return "FAIL (a file was taken for a folder)".into();
            }
            if !watch.set_path(&dir.to_string_lossy()) {
                return "FAIL (a temporary folder could not be watched)".into();
            }
            let start = Instant::now();
            let _ = (write("new.txt"), write(".hidden"), write("download.part"));
            let mut got: Vec<String> = Vec::new();
            let mut after = None;
            // Up to 5 s for the first hand-over, then two settle periods more, so a second
            // one would show.
            let mut left = 5 + 2;
            while left > 0 {
                cx.background_executor().timer(SETTLE).await;
                got.extend(watch.scan(usize::MAX).iter().map(|file| page_capture::files::file_name(file)));
                if after.is_none() && !got.is_empty() {
                    (after, left) = (Some(start.elapsed().as_millis()), 3);
                }
                left -= 1;
                if after.is_none() && left == 2 {
                    break;
                }
            }
            match (got.as_slice(), after) {
                ([one], Some(after)) if one == "new.txt" => format!("PASS (new file after {after} ms; the old one, a dotfile and a .part stayed)"),
                _ => format!("FAIL (handed over: [{}])", got.join(", ")),
            }
        }
        .await;
        let _ = std::fs::remove_dir_all(&dir);
        verdict
    })
}

const REQUEST_LIMIT: usize = 64 * 1024;

/// Where a request's head ends and the body length it declares, once the head is in.
fn head_of(request: &[u8]) -> Option<(usize, usize)> {
    let end = request.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&request[..end]).to_lowercase();
    let length = head.lines().find_map(|line| line.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok());
    Some((end, length.unwrap_or(0)))
}

/// One request, read until its body is in (or the limit), then answered.
fn serve(socket: &mut TcpStream, reply: &str) -> Vec<u8> {
    let _ = socket.set_nonblocking(false);
    let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
    let mut request = Vec::new();
    let mut chunk = [0; 4096];
    while request.len() < REQUEST_LIMIT && !head_of(&request).is_some_and(|(end, length)| request.len() >= end + 4 + length) {
        match socket.read(&mut chunk) {
            Ok(n) if n > 0 => request.extend_from_slice(&chunk[..n.min(REQUEST_LIMIT - request.len())]),
            _ => break,
        }
    }
    let _ = socket.write_all(reply.as_bytes());
    request
}

/// A test upload to a listener of ours on the loopback, so nothing leaves the machine:
/// what the upload answered within `limit` (None: it did not) and the request that came.
fn loopback_test(dest: impl FnOnce(u16) -> Destination, reply: &'static str, limit: Duration) -> io::Result<(Option<Result<String, String>>, Vec<u8>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let server = std::thread::spawn({
        let stop = stop.clone();
        move || {
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut socket, _)) => return serve(&mut socket, reply),
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
            Vec::new()
        }
    });
    let job = Arc::new(Job::default());
    let (tx, rx) = mpsc::channel();
    let upload = std::thread::spawn({
        let (job, dest) = (job.clone(), dest(port));
        move || {
            let _ = tx.send(unisic_upload::test_destination(&dest, &job));
        }
    });
    let answer = rx.recv_timeout(limit).ok();
    // A wedged curl must not stall the run: it is killed, and both threads end.
    job.cancel();
    let _ = upload.join();
    stop.store(true, Ordering::Relaxed);
    Ok((answer, server.join().unwrap_or_default()))
}

const TEST_NAME: &str = "unisic-dev-test-destination";

/// destinationTestCheck: an empty form is refused before anything is sent, a curl
/// destination puts the test picture on a listener of ours, and nothing is saved.
pub fn server_test_upload() -> String {
    let count = || Uploads::open_default().map(|u| (u.destinations.len(), u.find(TEST_NAME).is_some())).ok();
    let before = count();
    let guard = match unisic_upload::test_destination(&Destination::default(), &Job::default()) {
        Err(why) if !why.is_empty() => "PASS",
        _ => "FAIL (an empty form was not refused)",
    };
    if unisic_upload::find_curl().is_none() {
        return format!("guard {guard}, transport SKIP (curl missing)");
    }
    let dest = |port| Destination {
        name: TEST_NAME.into(),
        kind: "curl".into(),
        request_url: format!("http://127.0.0.1:{port}/unisic-dev"),
        public_url_base: "https://example.invalid/unisic-dev".into(),
        ..Default::default()
    };
    let Ok((answer, request)) = loopback_test(dest, "HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", Duration::from_secs(15)) else {
        return format!("guard {guard}, transport FAIL (no loopback listener)");
    };
    let Some(answer) = answer else { return format!("guard {guard}, transport FAIL (timed out)") };
    let (path, bytes) = put(&request);
    let transport = match &answer {
        Ok(url) if bytes > 0 && path == "/unisic-dev/unisic-test.png" && url.ends_with("unisic-test.png") => format!("PASS ({bytes} bytes uploaded, link built)"),
        Ok(_) => format!("FAIL (nothing reached the listener ({path}))"),
        Err(e) => format!("FAIL ({})", e.chars().take(80).collect::<String>()),
    };
    let clean = match (before, count()) {
        (Some(before), Some(after)) if before.0 == after.0 && !after.1 => "PASS",
        _ => "FAIL (the test saved the destination)",
    };
    format!("guard {guard}, transport {transport}, no side effects {clean}")
}

/// The path a request names and the body length it declares.
fn put(request: &[u8]) -> (String, usize) {
    let path = String::from_utf8_lossy(request).split(' ').nth(1).unwrap_or_default().to_string();
    (path, head_of(request).map_or(0, |(_, length)| length))
}

/// s3SigningCheck: curl signs the upload for the region (--aws-sigv4), the secret never
/// goes out in clear, and the link is the object's address.
pub fn s3_signing() -> String {
    let base = |port| format!("http://127.0.0.1:{port}/bucket/");
    let port = std::cell::Cell::new(0);
    let dest = |p| {
        port.set(p);
        Destination {
            kind: "curl".into(),
            request_url: base(p) + "%file%",
            user: "AKUNISICSMOKE:smoke-secret".into(),
            s3_region: "eu-central-1".into(),
            ..Default::default()
        }
    };
    let Ok((answer, request)) = loopback_test(dest, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", Duration::from_secs(20)) else {
        return "FAIL (no local port)".into();
    };
    match answer {
        None => "FAIL (no answer in 20 s)".into(),
        Some(Err(e)) => format!("FAIL ({e})"),
        Some(Ok(url)) => {
            let missing = signing_gaps(&request, &url, &(base(port.get()) + "unisic-test.png"));
            if missing.is_empty() { "PASS (signed for eu-central-1, link is the object address)".into() } else { format!("FAIL ({})", missing.join(", ")) }
        }
    }
}

/// What a signed upload's request and link lack.
fn signing_gaps(request: &[u8], url: &str, want: &str) -> Vec<String> {
    let end = head_of(request).map_or(request.len(), |(end, _)| end);
    let head = String::from_utf8_lossy(&request[..end]).to_lowercase();
    let mut missing = Vec::new();
    if !head.contains("authorization: aws4-hmac-sha256 credential=akunisicsmoke/") || !head.contains("/eu-central-1/s3/aws4_request") {
        missing.push("SigV4 Authorization".to_string());
    }
    if !head.contains("\r\nx-amz-content-sha256:") {
        missing.push("x-amz-content-sha256".into());
    }
    if !head.contains("\r\ncontent-type: image/png") {
        missing.push("Content-Type".into());
    }
    if request.windows(12).any(|w| w == b"smoke-secret") {
        missing.push("secret sent in clear".into());
    }
    if url != want {
        missing.push(format!("link '{url}'"));
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNED: &[u8] = b"PUT /bucket/unisic-test.png HTTP/1.1\r\nHost: 127.0.0.1\r\n\
        Authorization: AWS4-HMAC-SHA256 Credential=AKUNISICSMOKE/20260101/eu-central-1/s3/aws4_request, SignedHeaders=host, Signature=ab\r\n\
        X-Amz-Content-Sha256: 00\r\nContent-Type: image/png\r\nContent-Length: 3\r\n\r\nabc";

    #[test]
    fn a_request_is_whole_once_its_declared_body_is_in() {
        assert_eq!(head_of(b"PUT /a HTTP/1.1\r\nContent-Le"), None);
        assert_eq!(head_of(b"GET /a HTTP/1.1\r\nHost: x\r\n\r\n"), Some((24, 0)));
        let (end, length) = head_of(SIGNED).unwrap();
        assert_eq!((SIGNED.len() - end - 4, length), (3, 3));
        assert_eq!(put(SIGNED), ("/bucket/unisic-test.png".into(), 3));
        assert_eq!(put(b""), (String::new(), 0));
    }

    #[test]
    fn signing_gaps_names_each_thing_a_signed_upload_lacks() {
        let want = "http://127.0.0.1:1/bucket/unisic-test.png";
        assert_eq!(signing_gaps(SIGNED, want, want), Vec::<String>::new());
        let bare = b"PUT /bucket/x HTTP/1.1\r\nAuthorization: Basic smoke-secret\r\n\r\n";
        assert_eq!(
            signing_gaps(bare, "http://other/x", want),
            ["SigV4 Authorization", "x-amz-content-sha256", "Content-Type", "secret sent in clear", "link 'http://other/x'"]
        );
    }

    #[test]
    fn the_listener_answers_one_request_and_hands_it_over() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || serve(&mut listener.accept().unwrap().0, "HTTP/1.1 200 OK\r\n\r\n"));
        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        // The body in a second write: the listener waits for all of it.
        let (head, body) = SIGNED.split_at(SIGNED.len() - 3);
        client.write_all(head).unwrap();
        client.write_all(body).unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        assert_eq!(reply, "HTTP/1.1 200 OK\r\n\r\n");
        assert_eq!(server.join().unwrap(), SIGNED);
    }
}
