//! The Developer pane's buttons that open a window or leave something behind, after the
//! original's devTest* slots (src/diag/SmokeTests.cpp): page_settings::dev runs them by name.

use super::{dev_image, pause, png, test_encoder};
use gpui::{App, AppContext};
use page_settings::dev::Button;
use std::path::PathBuf;
use unisic_i18n::{arg, tr};
use unisic_kit::settings;

pub const BUTTONS: &[(&str, Button)] = &[
    ("filename", filename),
    ("save dialog", save_dialog),
    ("history entry", |cx| history_entry(false, cx)),
    ("starred history entry", |cx| history_entry(true, cx)),
    ("copy as", copy_as),
    ("hotkey binds", hotkey_binds),
    ("show in folder", show_in_folder),
    ("upload", upload),
    ("QR preview", |cx| page_capture::preview::show_qr("https://example.invalid/unisic-qr-test", cx)),
    ("QR of text", |cx| page_capture::preview::show_qr("Unisic QR code from plain text, no link", cx)),
    ("pin preview", pin_preview),
    ("watermark preview", watermark_preview),
    ("print", print),
    ("first monitor", first_monitor),
    ("record border", record_border),
    #[cfg(target_os = "linux")]
    ("KWin record", kwin_record),
    ("freeze recorder", freeze_recorder),
    ("trim recording", trim_recording),
    ("record countdown", |cx| countdown(false, cx)),
    ("full-screen countdown", |cx| countdown(true, cx)),
    ("emulate game", emulate_game),
];

// A button's answer goes to the log too: a toast is gone in four seconds.
fn toast(text: impl Into<String>, cx: &mut App) {
    let text = text.into();
    unisic_log::info(&format!("[dev] {text}"));
    unisic_shell::toast(text, cx)
}

fn error(text: impl Into<String>, cx: &mut App) {
    let text = text.into();
    unisic_log::warn(&format!("[dev] {text}"));
    unisic_kit::feedback::show_toast(cx, text, true)
}

// One file per button: a second press overwrites it.
fn cache_file(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

/// devTestFilename: where the next capture goes.
fn filename(cx: &mut App) {
    let (s, (dir, name)) = (settings::get(cx), page_capture::next_file(true, cx));
    let said = next_file(&dir.to_string_lossy(), &name, s.filename_counter(), s.date_subfolders(), s.strip_metadata());
    toast(said, cx);
}

fn next_file(dir: &str, name: &str, counter: i32, subfolders: bool, strip: bool) -> String {
    arg(tr("Dev: next file = %1/%2 (counter=%3, subfolders=%4, stripMeta=%5)"), &[&dir, &name, &counter, &subfolders, &strip])
}

/// devTestSaveDialog: the save dialog over the save folder and the next name.
fn save_dialog(cx: &mut App) {
    let image = unisic_capture::Image::from_pixel(320, 200, unisic_capture::image::Rgba([0x2E, 0x23, 0x6C, 255]));
    let (options, (dir, name)) = (page_capture::options(cx), page_capture::next_file(false, cx));
    let chosen = cx.prompt_for_new_path(&dir, Some(&name));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(to))) = chosen.await else { return cx.update(|cx| toast(tr("Dev: save dialog canceled"), cx)) };
        let saved = cx.background_spawn(async move { unisic_after::save::save_chosen(&image, &to, &options.format, options.quality) }).await;
        cx.update(|cx| match saved {
            Ok(saved) => toast(arg(tr("Dev: saved to %1"), &[&saved.path.display()]), cx),
            Err(_) => error(tr("Dev: save FAILED"), cx),
        });
    })
    .detach();
}

/// devTestHistory and devTestFavoriteHistory: a pathless entry, left in the list.
fn history_entry(starred: bool, cx: &mut App) {
    let added = cx.background_spawn(async move {
        let store = unisic_history::Store::default_location()?;
        let id = store.add_link(&dev_image(), "", "")?.id();
        if starred { store.set_favorite(&[id], true) } else { Ok(()) }
    });
    cx.spawn(async move |cx| {
        let added = added.await;
        cx.update(|cx| match added {
            Ok(()) if starred => toast(tr("Dev: added a STARRED history entry; try Clear all / delete on it"), cx),
            Ok(()) => toast(tr("Dev: added a test history entry"), cx),
            Err(e) => error(format!("Dev: history entry: {e}"), cx),
        });
    })
    .detach();
}

/// The three texts devTestCopyAs wants on the clipboard, in its order.
fn copy_as_wanted(path: &str, url: &str) -> [(&'static str, String); 3] {
    [("path", path.into()), ("markdown", format!("![]({url})")), ("html", format!("<img src=\"{url}\" alt=\"\">"))]
}

/// devTestCopyAs: each format through the clipboard and back.
fn copy_as(cx: &mut App) {
    let path = std::env::temp_dir().join("unisic-copy-as-test.png");
    let url = "https://example.invalid/capture.png";
    cx.spawn(async move |cx| {
        let mut ok = true;
        for (format, want) in copy_as_wanted(&path.to_string_lossy(), url) {
            let text = page_history::actions::copy_as_text(&path, url, format).unwrap_or_default();
            cx.update(|cx| page_capture::files::copy_text(text, cx));
            let mut got = false;
            for _ in 0..20 {
                pause(cx, 50).await;
                got = cx.update(|cx| cx.read_clipboard(gpui::ClipboardKind::Standard).and_then(|i| i.text())).as_deref() == Some(&want);
                if got {
                    break;
                }
            }
            ok &= got;
        }
        cx.update(|cx| toast(arg(tr("Dev: copy as: %1"), &[&super::word(ok)]), cx));
    })
    .detach();
}

/// devTestHotkeyBinds.
fn hotkey_binds(cx: &mut App) {
    let checked = unisic_shell::hotkeys::verify(cx);
    cx.spawn(async move |cx| {
        let status = checked.await;
        cx.update(|cx| {
            let Some(status) = status else {
                return toast(arg(tr("Dev: KGlobalAccel not available (backend: %1)"), &[&unisic_shell::hotkeys::backend_name(cx).trim_matches(['(', ')'])]), cx);
            };
            unisic_log::info(&format!("[dev] hotkey binds:\n{}", status.lines.join("\n")));
            match (status.conflicts, status.unbound, status.lines.len()) {
                (0, 0, all) => toast(arg(tr("Hotkeys: all %1 bound in the daemon"), &[&all]), cx),
                (0, bad, all) => error(arg(tr("Hotkeys: %1 of %2 were unbound and have been re-asserted (details in the log)"), &[&bad, &all]), cx),
                (n, ..) => error(arg(tr("Dev: %1 hotkey conflicts, %2 rows marked on the Hotkeys pane (details in the log)"), &[&n, &n]), cx),
            }
        })
    })
    .detach();
}

/// devTestShowInFolder.
fn show_in_folder(cx: &mut App) {
    let file = cache_file("unisic-dev-show-in-folder.png");
    if dev_image().save(&file).is_err() {
        return error(tr("Dev: couldn't save the test image"), cx);
    }
    cx.reveal_path(&file);
    toast(tr("Dev: show in folder: check the file is selected in the file manager"), cx);
}

/// devTestUpload: the test image to the active server, then its failure chain.
fn upload(cx: &mut App) {
    toast(arg(tr("Dev: uploading a test image to '%1'…"), &[&settings::get(cx).active_destination()]), cx);
    let payload = unisic_upload::Payload::Data { name: "unisic-dev-test.png".into(), mime: "image/png".into(), bytes: png(&dev_image()) };
    let sent = cx.background_spawn(async move {
        let uploads = unisic_upload::Uploads::open_default().map_err(|e| e.to_string())?;
        unisic_upload::upload_payload_to(&uploads, "", &payload, &unisic_upload::Job::default())
    });
    cx.spawn(async move |cx| {
        let sent = sent.await;
        cx.update(|cx| match sent {
            Ok(links) => toast(arg(tr("Dev: upload OK: %1"), &[&links.link()]), cx),
            Err(e) => error(arg(tr("Dev: upload failed: %1"), &[&e]), cx),
        });
    })
    .detach();
}

/// devTestPreviewFromHistory: the test image saved as a capture is, in the history, then
/// in a preview with every action.
fn pin_preview(cx: &mut App) {
    let options = page_capture::options(cx);
    let saved = cx.background_spawn(async move {
        let dir = options.folder.clone().or_else(unisic_capture::default_folder)?;
        let image = dev_image();
        let saved = unisic_after::save::save_named(&image, &dir, "devtest-preview", "png", options.quality).ok()?;
        unisic_history::record(&saved.path, &image);
        Some(saved.path)
    });
    cx.spawn(async move |cx| {
        let saved = saved.await;
        cx.update(|cx| match saved {
            Some(file) => page_capture::preview::open(&file, cx),
            None => error(tr("Dev: couldn't save the test image"), cx),
        });
    })
    .detach();
}

/// devTestWatermarkPreview: the step's line, and the stamped sample at twice the
/// Settings size in a preview.
fn watermark_preview(cx: &mut App) {
    let line = page_settings::dev::step("watermark preview", cx);
    let file = cache_file("unisic-dev-watermark-preview.png");
    let shown = super::with_mark(cx, |on, _, mark| {
        use page_settings::watermark::{mock_capture, preview};
        if on { preview((880, 520), mark) } else { mock_capture(880, 520) }.and_then(|p| p.encode_png().ok())
    });
    cx.spawn(async move |cx| {
        let (line, shown) = (line.await, shown.await);
        cx.update(|cx| {
            if shown.is_some_and(|png| std::fs::write(&file, png).is_ok()) {
                page_capture::preview::open_with(&file, false, cx);
            }
            toast(page_settings::dev::check_toast(&line), cx);
        });
    })
    .detach();
}

/// devTestPrint: the layout step's line, then the print dialog over the test image.
fn print(cx: &mut App) {
    let line = page_settings::dev::step("print layout", cx);
    cx.spawn(async move |cx| {
        let line = line.await;
        cx.update(|cx| {
            toast(page_settings::dev::check_toast(&line.replacen("print layout", "print", 1)), cx);
            page_edit::print::print(dev_image(), "Unisic dev test".into(), cx);
        });
    })
    .detach();
}

fn first_screen(cx: &App) -> Option<[i32; 4]> {
    let b = cx.primary_display().or_else(|| cx.displays().into_iter().next())?.bounds();
    Some([b.origin.x, b.origin.y, b.size.width, b.size.height].map(|v| f32::from(v) as i32))
}

/// devTestRecordBorder: the frame for 4 s; a recording that began meanwhile keeps its own.
fn record_border(cx: &mut App) {
    let Some(geometry) = first_screen(cx).filter(|_| unisic_shell::dialogs::capable("record-border")) else {
        return error(tr("Dev: record border: unsupported on this compositor"), cx);
    };
    let shown = page_record::show_border(geometry, cx);
    cx.spawn(async move |cx| match shown.await {
        Ok(frame) => {
            cx.update(|cx| toast(tr("Dev: record border shown for 4 s"), cx));
            pause(cx, 4000).await;
            frame.remove(cx);
        }
        Err(_) => cx.update(|cx| error(tr("Dev: record border FAILED to show"), cx)),
    })
    .detach();
}

/// The pane's "Capture first monitor by name": captureScreenNamed of the first screen the
/// compositor lists; where the session lists none, the screen under the pointer.
fn first_monitor(cx: &mut App) {
    let asked = cx.background_spawn(async { unisic_capture::screens().into_iter().next().map(|s| s.0) });
    cx.spawn(async move |cx| {
        let name = asked.await;
        cx.update(|cx| {
            if cx.has_global::<unisic_shell::Shell>() {
                cx.global_mut::<unisic_shell::Shell>().picked_monitor = name;
            }
            unisic_shell::dispatch(unisic_shell::Action::CaptureMonitor, cx);
        })
    })
    .detach();
}

/// devTestKWinRecord: one stream of the first screen, closed as soon as KWin answers.
#[cfg(target_os = "linux")]
fn kwin_record(cx: &mut App) {
    let Some(rect) = first_screen(cx).filter(|_| unisic_shell::dialogs::capable("kwin-record")) else {
        return error(tr("Dev: KWin record: interface not granted (desktop file / not KWin)"), cx);
    };
    let asked = cx.background_spawn(async move { unisic_record::kwin_cast::probe(rect) });
    cx.spawn(async move |cx| {
        let node = asked.await;
        cx.update(|cx| match node {
            Ok(node) => toast(arg(tr("Dev: KWin record OK - PipeWire node %1, no portal dialog"), &[&node]), cx),
            Err(e) => error(arg(tr("Dev: KWin record failed: %1"), &[&e]), cx),
        })
    })
    .detach();
}

/// The sample clip devTestTrimRecording builds: 8 s of test pattern, a keyframe a second.
fn trim_clip_args(out: &str) -> Vec<String> {
    let mut args = super::args(&["-y", "-nostats", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=30:duration=8", "-g", "30"]);
    args.extend(test_encoder().iter().map(|s| s.to_string()));
    args.push(out.into());
    args
}

/// devTestTrimRecording: a sample clip, then the trim window on it.
fn trim_recording(cx: &mut App) {
    let Ok(ffmpeg) = unisic_record::ffmpeg::find() else { return toast(tr("Dev: trim recording: ffmpeg unavailable"), cx) };
    let clip = std::env::temp_dir().join("unisic-trim-dev.mp4");
    let out = clip.clone();
    let built = cx.background_spawn(async move { super::run_quiet(&ffmpeg, &trim_clip_args(&out.to_string_lossy())) });
    cx.spawn(async move |cx| {
        let built = built.await;
        cx.update(|cx| match built {
            true => page_record::trim::open(clip, cx, |why, cx| error(format!("Dev: trim recording: {why}"), cx)),
            false => error(tr("Dev: trim recording: FAIL"), cx),
        });
    })
    .detach();
}

/// devTestFreezeRecorder.
fn freeze_recorder(cx: &mut App) {
    if page_record::dev_freeze_encoder(cx) {
        toast(tr("Dev: recording encoder frozen (SIGSTOP) - press Stop to exercise the watchdog"), cx)
    } else {
        toast(tr("Dev: no live recording encoder to freeze - start a recording first"), cx)
    }
}

/// devTestCountdown and devTestFullscreenCountdown.
fn countdown(whole: bool, cx: &mut App) {
    let secs = settings::get(cx).record_countdown_sec();
    if secs <= 0 {
        return toast(tr("Dev: countdown is 0s (off) - set it in Recording settings"), cx);
    }
    let overlay = first_screen(cx).filter(|_| unisic_shell::dialogs::capable("record-border"));
    let secs = secs.clamp(1, 10) as u32;
    let shown = match overlay {
        Some(geometry) => page_record::dev_countdown(whole, secs, geometry, cx),
        None => cx.spawn(async move |cx| {
            pause(cx, u64::from(secs) * 1000 + 1200).await;
            false
        }),
    };
    cx.spawn(async move |cx| {
        let shown = shown.await;
        cx.update(|cx| match (whole, shown) {
            (false, _) => toast(tr("Dev: countdown finished - recording would start now"), cx),
            (true, true) => toast(tr("Dev: full-screen countdown finished - recording would start now"), cx),
            (true, false) => error(tr("Dev: full-screen countdown fell back to a toast (no record-border support)"), cx),
        });
    })
    .detach();
}

/// Counter-Strike 2 counts as running, for "while a game is running", the clips' names,
/// "Recently played" and Discord with no game installed; a second press ends it.
fn emulate_game(cx: &mut App) {
    let game = unisic_record::game::Game { name: "Counter-Strike 2".into(), pid: 0, cover: String::new(), steam_app: 730 };
    match page_record::game::emulate(game, cx) {
        true => toast(tr("Dev: emulating Counter-Strike 2 - Discord shows it while instant replay runs"), cx),
        false => toast(tr("Dev: game emulation off"), cx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use page_settings::dev::{ACTIONS, Run};

    #[test]
    fn every_app_button_of_the_pane_is_registered_and_every_one_registered_is_used() {
        let mut used: Vec<&str> = ACTIONS.iter().filter_map(|a| if let Run::App(name) = a.1 { Some(name) } else { None }).collect();
        let mut have: Vec<&str> = BUTTONS.iter().map(|b| b.0).collect();
        used.sort_unstable();
        have.sort_unstable();
        // Off Linux the KWin probe is not registered, and its button stays disabled.
        have.extend((!cfg!(target_os = "linux")).then_some("KWin record"));
        have.sort_unstable();
        assert_eq!(used, have);
    }

    #[test]
    fn the_filename_toast_is_the_originals() {
        assert_eq!(next_file("/p/2026-12", "a.png", 7, true, false), "Dev: next file = /p/2026-12/a.png (counter=7, subfolders=true, stripMeta=false)");
    }

    #[test]
    fn copy_as_wants_what_the_history_menu_copies() {
        let (path, url) = (std::path::Path::new("/tmp/unisic-copy-as-test.png"), "https://example.invalid/capture.png");
        for (format, want) in copy_as_wanted("/tmp/unisic-copy-as-test.png", url) {
            assert_eq!(page_history::actions::copy_as_text(path, url, format).as_deref(), Ok(want.as_str()), "{format}");
        }
    }

    #[test]
    fn the_trim_sample_is_eight_seconds_with_a_keyframe_a_second() {
        let args = trim_clip_args("/tmp/out.mp4");
        assert!(args.contains(&"testsrc=size=320x180:rate=30:duration=8".to_owned()));
        assert_eq!(args.iter().position(|a| a == "-g").map(|i| args[i + 1].as_str()), Some("30"));
        assert_eq!(args.last().map(String::as_str), Some("/tmp/out.mp4"));
    }
}
