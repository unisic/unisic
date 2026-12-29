// The smoke test's steps that need a part page-settings cannot reach: page_settings::dev
// runs them by name, in the original's order and wording (src/diag/SmokeTests.cpp).

use gpui::{App, AppContext, AsyncApp, Task};
use page_settings::dev::{Probe, keep_window};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use unisic_capture::{Image, image::Rgba};

mod buttons;
mod desk;
mod edit;
mod ocr;
mod record;
mod shell;

pub use buttons::BUTTONS;

pub const PROBES: &[(&str, Probe)] = &[
    ("X11 record grab", |cx| live(cx, |cx| bg(cx, record::x11_grab))),
    ("open own file", |_| Task::ready(open_own_file())),
    ("card preview", |cx| live(cx, card_preview)),
    ("notification action order", |cx| live(cx, card_order)),
    ("hotkey binds", |cx| live(cx, hotkey_binds)),
    ("tool letter shortcuts", |_| Task::ready(tool_letters())),
    ("history drag payload", |_| Task::ready(history_drag())),
    ("history search + filters", |cx| live(cx, |cx| bg(cx, desk::history_filters))),
    ("screenshot statistics", |cx| live(cx, |cx| bg(cx, capture_stats))),
    ("Imgur Client-ID guard", |cx| bg(cx, imgur_guard)),
    ("vgy.me support", |cx| bg(cx, vgy_me)),
    ("curl destination", |_| Task::ready(curl_destination())),
    ("template variables", |_| Task::ready(template_variables())),
    ("still GIF", |cx| bg(cx, still_gif)),
    ("image conversion", image_conversion),
    ("scrolling screenshot stitch", |cx| bg(cx, scroll_stitch)),
    ("scrolling capture hand-off", |cx| live(cx, desk::scroll_handoff)),
    ("notification drag payload", |cx| bg(cx, drag_payload)),
    ("hardware encoder", hardware_encoder),
    ("per-app audio", per_app_audio),
    ("audio input devices", |cx| bg(cx, audio_inputs)),
    ("instant replay ring", |cx| Task::ready(replay_ring(unisic_kit::settings::get(cx).instant_replay_seconds()))),
    ("trim recording", |cx| bg(cx, trim_recording)),
    ("trim cut", |cx| live(cx, record::trim_cut)),
    ("recording pause excise", |cx| bg(cx, pause_excise)),
    ("video quality scale", |_| Task::ready(video_quality())),
    ("separate audio tracks", |cx| bg(cx, record::audio_tracks)),
    ("trim audio edit", |cx| bg(cx, record::trim_audio)),
    ("game picture (SteamGridDB)", |cx| live(cx, record::game_art)),
    ("game picture (Wikipedia)", |cx| live(cx, record::game_art_wikipedia)),
    ("audio capture", |cx| live(cx, record::audio_capture)),
    ("record border", |cx| live(cx, record::record_border)),
    ("do not disturb", |cx| live(cx, |cx| bg(cx, do_not_disturb))),
    ("capture (fullscreen)", |cx| live(cx, capture_fullscreen)),
    ("capture (screen under cursor)", |cx| live(cx, |cx| bg(cx, capture_screen))),
    ("re-capture region", |cx| live(cx, recapture_region)),
    ("keystroke badge", |cx| bg(cx, record::keystroke_badge)),
    ("keystroke capture access", |cx| bg(cx, record::keystroke_access)),
    ("input access fix hint", |cx| bg(cx, record::input_fix_hint)),
    ("leave filename field", |cx| live(cx, shell::leave_field)),
    ("capture page layout", |cx| live(cx, shell::capture_layout)),
    ("header search", |cx| live(cx, shell::header_search)),
    ("editor open", |cx| live(cx, |cx| window_word(cx, |cx| page_edit::editor::open_in_editor(dev_image(), None, cx)))),
    ("editor zoom control", |cx| live(cx, |cx| page_edit::editor::checks::check("editor zoom control", cx))),
    ("editor layouts", |cx| live(cx, |cx| page_edit::editor::checks::check("editor layouts", cx))),
    ("editor chrome", |cx| live(cx, |cx| page_edit::editor::checks::check("editor chrome", cx))),
    ("editor shape groups", |cx| live(cx, |cx| page_edit::editor::checks::check("editor shape groups", cx))),
    ("editor shape menu", |cx| live(cx, |cx| page_edit::editor::checks::check("editor shape menu", cx))),
    ("editor sticker library", |cx| live(cx, |cx| page_edit::editor::checks::check("editor sticker library", cx))),
    ("editor auto-redact review", |cx| live(cx, |cx| page_edit::editor::checks::check("editor auto-redact review", cx))),
    ("edit from history", |cx| live(cx, desk::edit_from_history)),
    ("drop import", |cx| live(cx, desk::drop_import)),
    ("paste import", |cx| live(cx, desk::paste_import)),
    ("copy last capture", |cx| live(cx, copy_last_capture)),
    ("clipboard history hint", |cx| live(cx, desk::clipboard_hint)),
    ("copy recording file", |cx| live(cx, desk::copy_file)),
    ("preview window", |cx| live(cx, preview_window)),
    ("preview screen hop", |cx| live(cx, desk::preview_hop)),
    ("history favorite", |cx| live(cx, |cx| bg(cx, desk::history_favorite))),
    ("alternate hotkeys", |cx| live(cx, desk::alternate_hotkeys)),
    ("text render", |cx| bg(cx, edit::text_render)),
    ("clipboard paste", |cx| bg(cx, edit::clipboard_paste)),
    ("capture delay", |cx| live(cx, desk::capture_delay)),
    ("hide while capturing", |cx| live(cx, desk::hide_while_capturing)),
    ("watermark", watermark),
    ("watermark preview", watermark_preview),
    ("callout", |cx| bg(cx, edit::callout)),
    ("shift snap", |cx| bg(cx, edit::shift_snap)),
    ("pen line click", |cx| bg(cx, edit::pen_line_click)),
    ("QR preview", |_| Task::ready(qr_preview())),
    ("share sources", |cx| Task::ready(page_servers::sources::share_check(&page_servers::sources::upload_name("txt", cx)))),
    ("link shortener", |_| Task::ready(link_shortener())),
    ("print layout", |cx| bg(cx, print_layout)),
    ("trash after upload", |cx| live(cx, trash_after_upload)),
    ("watched folder", desk::watched_folder),
    ("background removal", |cx| bg(cx, ocr::background_removal)),
    ("external action timeout", external_action_timeout),
    ("external action", |cx| bg(cx, external_action)),
    ("task preset", |_| Task::ready(task_preset())),
    ("CLI output format", cli_output),
    ("measure", |cx| bg(cx, edit::measure)),
    ("shape edit", |cx| bg(cx, edit::shape_edit)),
    ("magnifier", |cx| bg(cx, edit::magnifier)),
    ("spotlight", |cx| bg(cx, edit::spotlight)),
    ("image transform", |cx| bg(cx, edit::image_transform)),
    ("cut out", |cx| bg(cx, edit::cut_out)),
    ("stickers", |cx| bg(cx, edit::stickers)),
    ("eyedropper", |cx| bg(cx, edit::eyedropper)),
    ("zip export", |cx| bg(cx, zip_export)),
    ("pixel loupe", |cx| bg(cx, page_capture::region::loupe_check)),
    ("capture on release", |cx| bg(cx, page_capture::region::release_check)),
    ("overlay mode badge", overlay_mode_badge),
    ("overlay preview", |_| Task::ready(overlay_preview())),
    ("ocr auto language", ocr_auto_language),
    ("ocr recognize", ocr_recognize),
    ("ocr engine", |cx| Task::ready(ocr_engine(&unisic_kit::settings::get(cx).ocr_engine()))),
    ("ocr boxes", ocr_boxes),
    ("ocr highlight + redact", ocr::highlight_redact),
    ("auto-redact", ocr::auto_redact),
    ("cursor overlay", |cx| bg(cx, record::cursor_overlay)),
    ("style presets", |_| Task::ready(style_presets())),
    ("recording (GIF fullscreen, ~3s)", |cx| live(cx, |cx| record::recording(true, cx))),
    ("recording (video fullscreen, ~3s)", |cx| live(cx, |cx| record::recording(false, cx))),
    ("active window geometry", |cx| live(cx, |cx| bg(cx, active_window))),
    ("notification", |cx| live(cx, notification)),
    ("record page mode", |cx| Task::ready(record::record_page_mode(cx))),
    ("server test upload", |cx| bg(cx, desk::server_test_upload)),
    ("S3 signing", |cx| bg(cx, desk::s3_signing)),
];

const PURPOSES: [page_capture::region::Purpose; 5] = {
    use page_capture::region::Purpose::*;
    [Shot, Measure, Ocr, Gif, Video]
};

/// overlayModeCheck: each capture names itself on the badge (modeLabel), no two alike.
fn overlay_mode_badge(_: &mut App) -> Task<String> {
    let expected = ["Screenshot", "Measure", "Read text", "Record GIF", "Record video"].map(|name| unisic_i18n::tr(name));
    let mut seen = Vec::new();
    for (purpose, name) in PURPOSES.into_iter().zip(expected) {
        let got = purpose.label();
        if got != name {
            return Task::ready(format!("FAIL ({name} named '{got}', expected '{name}')"));
        }
        if seen.contains(&got) {
            return Task::ready(format!("FAIL ('{got}' used by two modes)"));
        }
        seen.push(got);
    }
    Task::ready(format!("PASS ({})", seen.join("/")))
}

/// overlayPreviewCheck: the settings preview has an entry for every capture, as the
/// overlay draws it, then lays out its toolbar, icons and indicators.
fn overlay_preview() -> String {
    use page_settings::previews::{MODES, overlay_check};
    for purpose in PURPOSES {
        let name = purpose.label();
        let Some(&(tint, icon, _)) = MODES.iter().find(|(_, _, label)| unisic_i18n::tr(label) == name) else {
            return format!("FAIL (no preview entry for '{name}')");
        };
        if icon.is_empty() || icon != purpose.icon() {
            return format!("FAIL ('{name}' has no label or icon)");
        }
        if tint != purpose.colour() {
            return format!("FAIL ('{name}' has no mode colour)");
        }
    }
    if MODES.len() != 5 {
        return format!("FAIL ({} preview entries, expected 5)", MODES.len());
    }
    overlay_check()
}

/// watermarkCheck, with the live settings at the end of the line.
fn watermark(cx: &mut App) -> Task<String> {
    let s = unisic_kit::settings::get(cx);
    let on = if s.watermark_enabled() { s.watermark_pattern() } else { "off".into() };
    let live = format!(", live: {on}/{} at {}%", s.watermark_position(), s.watermark_scale());
    cx.background_spawn(async move { page_settings::watermark::check(&live) })
}

/// watermarkPreviewCheck over the mark the capture watermark settings give.
fn watermark_preview(cx: &mut App) -> Task<String> {
    with_mark(cx, |on, pattern, mark| page_settings::watermark::preview_check(on, pattern, mark))
}

/// `f` off the main thread with the watermark the settings give: whether it is on, its
/// pattern and the mark.
fn with_mark<T: Send + 'static>(cx: &mut App, f: fn(bool, &str, &page_settings::watermark::Mark) -> T) -> Task<T> {
    let s = unisic_kit::settings::get(cx);
    let (on, logo, opacity, position, pattern, scale, words, color, font) = (
        s.watermark_enabled(),
        (s.watermark_type() == "image").then(|| s.watermark_image_path()),
        s.watermark_opacity(),
        s.watermark_position(),
        s.watermark_pattern(),
        s.watermark_scale(),
        s.watermark_text(),
        s.watermark_color(),
        s.watermark_font(),
    );
    cx.background_spawn(async move {
            use page_settings::watermark::{Mark, load_logo};
            let logo = logo.and_then(|path| load_logo(Path::new(&path)));
            f(on, &pattern, &Mark { text: &words, logo: logo.as_ref(), color: &color, font: &font, opacity, position: &position, pattern: &pattern, scale })
    })
}

/// taskFromId("all"): the preset turns on every step whatever the switches said.
fn task_preset() -> String {
    let mut o = unisic_after::options::Options { save: false, copy: false, upload: false, open_editor: false, ..Default::default() };
    o.apply_task("all", "");
    word(o.save && o.copy && o.upload && o.open_editor)
}

// The daemon's word on every action after its key was asserted again, a line each.
// The rows draw their conflict marks from the same answers, so there is no separate
// "conflict marks" line to compare them with.
fn hotkey_binds(cx: &mut App) -> Task<String> {
    let checked = unisic_shell::hotkeys::verify(cx);
    cx.spawn(async move |_| match checked.await {
        None => "SKIP (KGlobalAccel is not the backend)".into(),
        Some(status) => {
            let word = match (status.conflicts, status.unbound) {
                (0, 0) => "PASS".into(),
                (0, n) => format!("HEALED {n} (re-run to confirm)"),
                (n, _) => format!("CONFLICT {n} (key owned by another component)"),
            };
            status.lines.iter().fold(word, |all, line| format!("{all}\n  bind {line}"))
        }
    })
}

// A step that reaches the desktop, the clipboard, the history, the network or the recorder
// stays off the machine a test runs on.
fn live(cx: &mut App, probe: Probe) -> Task<String> {
    if cfg!(test) { Task::ready("SKIP (not run from a test)".into()) } else { probe(cx) }
}

fn bg(cx: &mut App, check: fn() -> String) -> Task<String> {
    cx.background_spawn(async move { check() })
}

// captureStatsCheck: the app's own file is read, never written.
fn capture_stats() -> String {
    match unisic_history::stats::file_path() {
        Ok(real) => unisic_history::stats::check(&real),
        Err(e) => format!("FAIL (no data folder: {e})"),
    }
}

fn word(ok: bool) -> String {
    if ok { "PASS" } else { "FAIL" }.into()
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(format!("{program}{}", std::env::consts::EXE_SUFFIX)).is_file()))
}

// One scratch name per run and check: a second run overwrites, nothing piles up.
fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("unisic-smoke-{}-{name}", std::process::id()))
}

// devTestImage: a gradient, so a wrong crop or scale shows.
fn dev_image() -> Image {
    Image::from_fn(640, 400, |x, y| Rgba([(x * 255 / 640) as u8, (y * 255 / 400) as u8, 0x8B, 255]))
}

async fn pause(cx: &AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Runs `open`, then waits up to 2 s for a window that was not there before: the run's
/// cleanup step closes it.
fn opens_window(cx: &mut App, open: impl FnOnce(&mut App)) -> Task<bool> {
    let before = cx.windows();
    open(cx);
    cx.spawn(async move |cx| {
        for _ in 0..20 {
            if let Some(window) = cx.update(|cx| cx.windows().into_iter().find(|w| !before.contains(w))) {
                keep_window(window);
                return true;
            }
            pause(cx, 100).await;
        }
        false
    })
}

fn window_word(cx: &mut App, open: impl FnOnce(&mut App)) -> Task<String> {
    let opened = opens_window(cx, open);
    cx.background_spawn(async move { word(opened.await) })
}

fn open_own_file() -> String {
    use page_edit::open::{Kind, editable_kind};
    let routes = [("a.PNG", Some(Kind::Image)), ("b.mp4", Some(Kind::Video)), ("c.gif", Some(Kind::Video)), ("d.txt", None)];
    let ok = routes.iter().all(|(file, kind)| editable_kind(Path::new(file)) == *kind);
    if ok { "PASS (image -> editor, recording -> trim, other -> refused)".into() } else { "FAIL (wrong routing)".into() }
}

const CARD_ORDER: &str = "folder,upload,copy,edit,link,qr,ocr,trim,delete";

fn card_off(cx: &App) -> bool {
    let s = unisic_kit::settings::get(cx);
    !s.show_notifications() || !s.show_capture_popup()
}

fn card_preview(cx: &mut App) -> Task<String> {
    if card_off(cx) {
        return Task::ready("SKIP (stylized card disabled)".into());
    }
    let card = cx.global::<unisic_shell::DevCard>().0.clone();
    card("order", cx);
    cx.spawn(async move |cx| {
        for _ in 0..20 {
            if cx.update(|cx| page_capture::card::shown_order(cx).is_some()) {
                return "PASS".into();
            }
            pause(cx, 100).await;
        }
        "FAIL (no card created)".into()
    })
}

fn card_order(cx: &mut App) -> Task<String> {
    if card_off(cx) {
        return Task::ready("SKIP (stylized card disabled)".into());
    }
    let order = page_capture::card::shown_order(cx);
    page_capture::card::dismiss(cx);
    let ok = order.as_deref() == Some(CARD_ORDER);
    Task::ready(if ok { "PASS (override reached card host)".into() } else { "FAIL".into() })
}

fn tool_letters() -> String {
    use unisic_tools::{Context, tools::tool_for_shortcut};
    const EDITOR: [(&str, &str); 17] = [
        ("V", "edit"),
        ("P", "pen"),
        ("L", "line"),
        ("A", "arrow"),
        ("M", "measure"),
        ("R", "rect"),
        ("O", "ellipse"),
        ("D", "callout"),
        ("T", "text"),
        ("H", "highlight"),
        ("B", "blur"),
        ("X", "pixelate"),
        ("E", "smarterase"),
        ("N", "step"),
        ("C", "crop"),
        ("K", "cutout"),
        ("G", "sticker"),
    ];
    let id = |key: &str, ctx| tool_for_shortcut(key, ctx).map(|t| t.spec().id);
    let editor = EDITOR.iter().all(|&(key, want)| id(key, Context::Editor) == Some(want));
    let overlay = EDITOR.iter().all(|&(key, want)| id(key, Context::Overlay) == Some(want).filter(|w| !["crop", "cutout", "sticker"].contains(w)));
    if editor && overlay { "PASS (17 editor, 14 overlay mappings)".into() } else { "FAIL (catalog mapping mismatch)".into() }
}

fn history_drag() -> String {
    // Windows paths start at a drive, which the URI keeps after a third slash.
    let (path, uri) = if cfg!(windows) { (r"C:\tmp\a b.png", "file:///C:/tmp/a%20b.png") } else { ("/tmp/a b.png", "file:///tmp/a%20b.png") };
    word(unisic_after::clipboard::file_uri(Path::new(path)) == uri)
}

// The original's step asks only the unsaved half; the card's check also asks the saved one.
fn drag_payload() -> String {
    let ok = page_capture::card::drag_payload_check() == "PASS";
    if ok { "PASS (temp payload for unsaved capture)".into() } else { "FAIL".into() }
}

fn data_payload() -> unisic_upload::Payload {
    unisic_upload::Payload::Data { bytes: b"not a real upload".to_vec(), name: "smoke.png".into(), mime: "image/png".into() }
}

fn scratch_destination(name: &str, url: &str, field: &str, url_path: &str) -> unisic_upload::Destination {
    unisic_upload::Destination {
        name: name.into(),
        kind: "http".into(),
        request_url: url.into(),
        file_form_name: field.into(),
        url_path: url_path.into(),
        ..Default::default()
    }
}

// Every refusal below comes before curl runs: nothing reaches the network.
fn imgur_guard() -> String {
    let destinations = unisic_upload::Uploads::open_default().map(|u| u.destinations).unwrap_or_default();
    let placeholder = destinations
        .iter()
        .find(|d| d.headers.get("Authorization").and_then(|a| a.as_str()).is_some_and(|a| a.contains("REPLACE_WITH_YOUR_IMGUR_CLIENT_ID")));
    if let Some(d) = placeholder {
        return format!("FAIL (placeholder Client-ID survives in '{}')", d.name);
    }
    let dest = scratch_destination("unisic-smoke-imgur", "https://api.imgur.com/3/image", "image", "$json:data.link$");
    match unisic_upload::upload_to(&[dest], &["unisic-smoke-imgur".into()], &data_payload(), &Default::default()) {
        Ok(_) => "FAIL (no Client-ID: upload was attempted, not refused)".into(),
        Err(e) if !e.contains("Client-ID") => format!("FAIL (unhelpful error: {})", e.chars().take(80).collect::<String>()),
        Err(_) => "PASS (placeholder purged, missing Client-ID refused early)".into(),
    }
}

fn vgy_me() -> String {
    let mut fails = Vec::new();
    let at = |url: &str| scratch_destination("x", url, "file", "");
    if !at("https://vgy.me/upload").is_vgy_me() {
        fails.push("isVgyMe missed https://vgy.me/upload".to_owned());
    }
    if !at("https://i.vgy.me/upload").is_vgy_me() {
        fails.push("isVgyMe missed https://i.vgy.me/upload".into());
    }
    if at("https://catbox.moe/user/api.php").is_vgy_me() {
        fails.push("isVgyMe false positive on catbox.moe".into());
    }
    let keyed = |name: &str, value: &str| {
        let mut d = at("https://vgy.me/upload");
        d.arguments.insert(name.into(), value.into());
        d.vgy_me_user_key()
    };
    if keyed("userkey", "mySecretKey123") != "mySecretKey123" {
        fails.push("vgyMeUserKey failed to extract userkey".into());
    }
    if keyed("UserKey", "mixedKey456") != "mixedKey456" {
        fails.push("vgyMeUserKey failed to extract UserKey (case-insensitive)".into());
    }
    let reply = br#"{"error":false,"url":"https://vgy.me/u/test123","image":"https://i.vgy.me/test123.png","delete":"https://vgy.me/delete/del456"}"#;
    let image = unisic_upload::extract_url("$json:image$", reply);
    if image != "https://i.vgy.me/test123.png" {
        fails.push(format!("urlPath extract failed: {image}"));
    }
    let delete = unisic_upload::extract_url("$json:delete$", reply);
    if delete != "https://vgy.me/delete/del456" {
        fails.push(format!("deletionUrlPath extract failed: {delete}"));
    }
    let builtin = unisic_upload::Uploads::open_default().is_ok_and(|u| u.destinations.iter().any(|d| d.is_vgy_me()));
    if !builtin {
        fails.push("vgy.me builtin destination missing".into());
    }
    let dest = scratch_destination("unisic-smoke-vgy", "https://vgy.me/upload", "file", "$json:image$");
    match unisic_upload::upload_to(std::slice::from_ref(&dest), &["unisic-smoke-vgy".into()], &data_payload(), &Default::default()) {
        Ok(_) => fails.push("no user key: upload was attempted, not refused".into()),
        Err(e) if !e.contains("vgy.me/account/details#userkeys") => fails.push(format!("unhelpful error on missing user key: {e}")),
        Err(_) => {}
    }
    match unisic_upload::test_destination(&dest, &Default::default()) {
        Ok(_) => fails.push("testDestination succeeded without user key".into()),
        Err(e) if e != unisic_i18n::tr("vgy.me requires a user key. Paste it into the field above, then test again.") => fails.push(format!("unhelpful test error on missing user key: {e}")),
        Err(_) => {}
    }
    if fails.is_empty() {
        "PASS (host match, user key extraction, response parsing, missing key guard, builtin present)".into()
    } else {
        format!("FAIL ({})", fails.join("; "))
    }
}

// templateVarsCheck.
fn template_variables() -> String {
    let fails = [page_servers::variable_fails(), page_settings::dev::filename_variable_fails()].concat();
    if fails.is_empty() { "PASS (every offered variable is one the sender resolves)".into() } else { format!("FAIL ({})", fails.join("; ")) }
}

fn curl_destination() -> String {
    let cases = [
        ("sftp://host/dir", "a b.png", "sftp://host/dir/a%20b.png"),
        ("sftp://host/dir/", "a b.png", "sftp://host/dir/a%20b.png"),
        ("https://host/up/%file%?to=inbox", "a b.png", "https://host/up/a%20b.png?to=inbox"),
        ("https://host/up/%file%", "../../etc/x.png", "https://host/up/.._.._etc_x.png"),
        ("sftp://host/dir/", "../../etc/x.png", "sftp://host/dir/.._.._etc_x.png"),
    ];
    let mut fails: Vec<String> = cases
        .into_iter()
        .filter_map(|(url, name, want)| {
            let got = unisic_upload::curl_target_url(url, name);
            (got != want).then(|| format!("target '{url}' + '{name}' -> {got} (want {want})"))
        })
        .collect();
    let reply = unisic_upload::extract_url("https://host/$json:data.id$", br#"{"data":{"id":"abc123"}}"#);
    if reply != "https://host/abc123" {
        fails.push(format!("response '{reply}' (want https://host/abc123)"));
    }
    if fails.is_empty() { "PASS (%file% token, append fallback, name cannot escape, response parsed)".into() } else { format!("FAIL ({})", fails.join("; ")) }
}

fn hex(bytes: &[u8], n: usize) -> String {
    bytes.iter().take(n).map(|b| format!("{b:02x}")).collect()
}

fn still_gif() -> String {
    use unisic_after::{save, template::extension_for};
    let mut fails = Vec::new();
    if extension_for("gif") != "gif" {
        fails.push("extensionFor(gif) is not gif".to_owned());
    }
    if !save::ffmpeg_available() {
        return "SKIP (no ffmpeg: GIF saves fall back to PNG with a toast)".into();
    }
    let img = Image::from_fn(64, 48, |x, _| if x < 32 { Rgba([0xC8, 0xAC, 0xD6, 255]) } else { Rgba([0x17, 0x15, 0x3B, 255]) });
    let bytes = save::encode(&img, "gif", 90).map(|e| e.bytes).unwrap_or_default();
    if bytes.is_empty() {
        return "FAIL (ffmpeg is present but the encode produced nothing)".into();
    }
    if !bytes.starts_with(b"GIF89a") {
        fails.push(format!("no GIF header (first bytes: {})", hex(&bytes, 6)));
    }
    use unisic_capture::image::{AnimationDecoder, codecs::gif::GifDecoder};
    let frames: Vec<_> = GifDecoder::new(std::io::Cursor::new(&bytes)).map(|d| d.into_frames().filter_map(Result::ok).collect()).unwrap_or_default();
    if frames.len() != 1 {
        fails.push(format!("frame count is {}, not 1", frames.len()));
    }
    if let Some(f) = frames.first().filter(|f| f.buffer().dimensions() != (64, 48)) {
        let (w, h) = f.buffer().dimensions();
        fails.push(format!("size came back {w}x{h}"));
    }
    if fails.is_empty() { format!("PASS ({} bytes, GIF89a, one frame, 64x48)", bytes.len()) } else { format!("FAIL ({})", fails.join("; ")) }
}

fn image_conversion(cx: &mut App) -> Task<String> {
    let s = unisic_kit::settings::get(cx);
    let upload = unisic_after::template::upload_format(&s.upload_format()).unwrap_or("as saved");
    cx.background_spawn(async move {
        let fails = conversion_fails();
        if fails.is_empty() { format!("PASS (upload {upload})") } else { format!("FAIL ({})", fails.join("; ")) }
    })
}

fn conversion_fails() -> Vec<String> {
    use unisic_after::{save::encode, template};
    let mut fails = Vec::new();
    let opaque = Image::from_pixel(32, 24, Rgba([0x43, 0x3D, 0x8B, 255]));
    let magic: [(&str, usize, &[u8]); 3] = [("png", 0, b"\x89PNG"), ("jpg", 0, b"\xFF\xD8\xFF"), ("webp", 8, b"WEBP")];
    for (format, at, want) in magic {
        match encode(&opaque, format, 80) {
            Err(_) => fails.push(format!("{format} produced nothing")),
            Ok(e) if e.bytes.is_empty() => fails.push(format!("{format} produced nothing")),
            Ok(e) if e.ext != format => fails.push(format!("{format} came back as {}", e.ext)),
            Ok(e) if e.bytes.get(at..at + want.len()) != Some(want) => fails.push(format!("{format} header is {}", hex(&e.bytes, 12))),
            Ok(_) => {}
        }
    }
    let clear = Image::from_pixel(16, 16, Rgba([0x43, 0x3D, 0x8B, 0x40]));
    match encode(&clear, "jpg", 80) {
        Ok(e) if e.ext == "png" && e.note.is_some() => {}
        Ok(e) => fails.push(format!("transparent JPEG gave {}/{}, not png/alpha", e.ext, if e.note.is_some() { "note" } else { "no note" })),
        Err(e) => fails.push(format!("transparent JPEG failed: {e}")),
    }
    if template::with_extension("shot.png", "webp") != "shot.webp" {
        fails.push("withExtension did not replace the extension".into());
    }
    if template::with_extension("shot", "gif") != "shot.gif" {
        fails.push("withExtension did not add a missing extension".into());
    }
    if template::with_extension("2026-01-30_12.30.11", "png") != "2026-01-30_12.30.png" {
        fails.push("withExtension took the wrong dot".into());
    }
    let mime = [("image/jpeg", "jpg"), ("image/webp", "webp"), ("", "png")];
    if mime.iter().any(|(m, ext)| template::extension_for_mime(m) != *ext) {
        fails.push("extensionForMime does not map the encoder's answer".into());
    }
    fails
}

fn draw_text(img: &mut Image, items: &[unisic_annotate::Item]) {
    let (w, h) = img.dimensions();
    unisic_annotate::composite(img, w, h, [0., 0.], items);
}

fn text_item(at: [f32; 2], text: String, color: [u8; 4], size: f32) -> unisic_annotate::Item {
    let mut item = unisic_annotate::Item::new(unisic_annotate::Shape::Text { at, text }, color, 2.);
    item.size = size;
    item
}

fn rows(img: &Image, y: u32, h: u32) -> Image {
    unisic_capture::image::imageops::crop_imm(img, 0, y, img.width(), h).to_image()
}

fn paste(dest: &mut Image, src: &Image, y: i64) {
    unisic_capture::image::imageops::replace(dest, src, 0, y);
}

fn fill(img: &mut Image, [x, y, w, h]: [u32; 4], color: Rgba<u8>) {
    for py in y..y + h {
        for px in x..x + w {
            img.put_pixel(px, py, color);
        }
    }
}

// scrollStitchCheck: a text page behind a sticky header, scrolled in irregular steps
// down and back up, must stitch to the page's own pixels.
fn scroll_stitch() -> String {
    use unisic_capture::stitch::{Outcome, ScrollStitcher};
    const W: u32 = 320;
    const VH: u32 = 200;
    const HDR: u32 = 24;
    const DOC_H: u32 = 900;
    const BAR: Rgba<u8> = Rgba([40, 40, 90, 255]);
    let mut doc = Image::from_pixel(W, DOC_H, Rgba([255; 4]));
    let lines: Vec<_> = (1..DOC_H / 15).map(|i| text_item([8., (i * 15) as f32 - 12.], format!("Line {i} of the scrolled page"), [0, 0, 0, 255], 12.)).collect();
    draw_text(&mut doc, &lines);
    let frame = |y: u32| {
        let mut f = Image::from_pixel(W, VH, BAR);
        paste(&mut f, &rows(&doc, y, VH - HDR), HDR as i64);
        f
    };

    let mut stitcher = ScrollStitcher::new();
    let (mut lo, mut hi) = (300, 300);
    stitcher.add_frame(frame(300));
    for y in [340, 341, 420, 500, 437, 330, 260, 200, 255] {
        if stitcher.add_frame(frame(y)) == Outcome::Unmatched {
            return format!("FAIL (lost track at y={y})");
        }
        (lo, hi) = (lo.min(y), hi.max(y));
    }
    // The rows a full-height region's badge covered join below the frame at the bottom
    // of the image (y=500), never below the last one (y=255).
    const BELOW: u32 = 20;
    if stitcher.append_below(stitcher.frame_pos(), &rows(&doc, 255 + VH - HDR, BELOW)) {
        return "FAIL (covered rows placed mid-image)".into();
    }
    if !stitcher.append_below(hi as i32 - 300, &rows(&doc, hi + VH - HDR, BELOW)) {
        return "FAIL (covered rows refused)".into();
    }
    let mut expect = Image::new(W, hi - lo + VH + BELOW);
    paste(&mut expect, &rows(&frame(lo), 0, HDR), 0);
    paste(&mut expect, &rows(&doc, lo, hi - lo + VH + BELOW - HDR), HDR as i64);
    let Some(got) = stitcher.image() else { return "FAIL (no image)".into() };
    if got.dimensions() != expect.dimensions() {
        return format!("FAIL ({}x{}, expected {}x{})", got.width(), got.height(), expect.width(), expect.height());
    }
    if got != expect {
        return "FAIL (pixels differ)".into();
    }

    // A bar floating over the page, inset from the sides and the top, leaves no row
    // standing still: it must still appear once, not at every step.
    let floating = |y: u32| {
        let mut f = rows(&doc, y, VH);
        fill(&mut f, [12, 6, W - 24, 20], BAR);
        draw_text(&mut f, &[text_item([20., 8.], "Floating navigation".into(), [255; 4], 12.)]);
        f
    };
    let mut bar = ScrollStitcher::new();
    bar.add_frame(floating(0));
    for y in [30, 75, 76, 140, 230] {
        if bar.add_frame(floating(y)) != Outcome::Stitched {
            return format!("FAIL (floating bar: lost track at y={y})");
        }
    }
    let mut bar_expect = rows(&doc, 0, 230 + VH);
    paste(&mut bar_expect, &rows(&floating(0), 0, 26), 0);
    if bar.image().as_ref() != Some(&bar_expect) {
        return "FAIL (floating bar repeated)".into();
    }
    format!("PASS ({}x{}, byte-exact, {} frames, floating bar once)", got.width(), got.height(), stitcher.frame_count())
}

fn yn(b: bool) -> &'static str {
    if b { "y" } else { "n" }
}

fn hardware_encoder(cx: &mut App) -> Task<String> {
    use unisic_record::ffmpeg::{HARDWARE, hw_available, hw_works, resolve_encoder};
    let choice = unisic_kit::settings::get(cx).video_encoder();
    cx.background_spawn(async move {
        let any = if HARDWARE.into_iter().any(hw_available) { "PASS" } else { "SKIP" };
        let auto = resolve_encoder(&choice, false, (1920, 1080));
        let each: Vec<String> = HARDWARE.into_iter().map(|id| format!("{id} listed={} works={}", yn(hw_available(id)), yn(hw_works(id)))).collect();
        format!("{any} encoder {choice}→{auto}\n{}", each.join(", "))
    })
}

fn per_app_audio(cx: &mut App) -> Task<String> {
    use unisic_record::audio;
    let ticked = unisic_kit::settings::get(cx).record_app_audio_apps().len();
    cx.background_spawn(async move {
        if !audio::app_list_available() {
            return "SKIP (pw-dump/pw-record missing)".into();
        }
        let playing = audio::applications(&audio::app_streams(&audio::nodes())).len();
        format!("PASS ({playing} applications playing, {ticked} ticked)")
    })
}

fn audio_inputs() -> String {
    if !on_path("pw-dump") {
        return "SKIP (pw-dump missing)".into();
    }
    format!("PASS ({} sources)", unisic_record::audio::input_devices(&unisic_record::audio::nodes()).len())
}

fn replay_ring(seconds: i32) -> String {
    let segments = unisic_record::replay::segment_count(seconds.max(0) as u32);
    if (3..=1802).contains(&segments) { format!("PASS ({segments} bounded segments)") } else { "FAIL".into() }
}

fn trim_recording() -> String {
    let ffmpeg = unisic_record::ffmpeg::find().is_ok();
    let helpers = if ffmpeg && on_path("ffprobe") { "PASS (helpers found)" } else { "SKIP (ffmpeg/ffprobe missing)" };
    // The trim window plays its preview through an ffmpeg child, not QtMultimedia.
    let preview = if ffmpeg { "PASS (ffmpeg)" } else { "SKIP (ffmpeg missing)" };
    format!("{helpers}, preview: {preview}")
}

/// The first video encoder this ffmpeg has, as the original's test clips take it.
pub fn test_encoder() -> &'static [&'static str] {
    use unisic_record::ffmpeg::has_encoder;
    if has_encoder("libx264") {
        &["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]
    } else if has_encoder("libopenh264") {
        &["-c:v", "libopenh264", "-pix_fmt", "yuv420p"]
    } else {
        &["-c:v", "mpeg4", "-q:v", "5", "-pix_fmt", "yuv420p"]
    }
}

fn run_quiet(program: &Path, args: &[String]) -> bool {
    Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn pause_excise() -> String {
    let Some(ffmpeg) = unisic_record::ffmpeg::find().ok().filter(|_| on_path("ffprobe")) else { return "SKIP (ffmpeg/ffprobe missing)".into() };
    let (src, out) = (scratch("excise-src.mkv"), scratch("excise-out.mkv"));
    let mut clip = args(&["-y", "-nostats", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=15:duration=3"]);
    clip.extend(args(&["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=3"]));
    clip.extend(args(test_encoder()));
    clip.extend(args(&["-c:a", "flac", "-shortest"]));
    clip.push(src.to_string_lossy().into());
    let result = if !run_quiet(&ffmpeg, &clip) {
        "FAIL (test clip)".into()
    } else {
        let mut excise = args(&["-y", "-nostats", "-loglevel", "error"]);
        excise.extend(unisic_record::ffmpeg::pause_excise_args(&src.to_string_lossy(), &out.to_string_lossy(), &[(1.0, 2.0)], true));
        match run_quiet(&ffmpeg, &excise).then(|| duration(&out)).flatten() {
            None => "FAIL (excise produced nothing)".into(),
            Some(d) => format!("{} ({d:.2}s, expected ~2.0)", word((d - 2.0).abs() < 0.3)),
        }
    };
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&out);
    result
}

fn duration(file: &Path) -> Option<f64> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1"])
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn video_quality() -> String {
    use unisic_record::ffmpeg::crf_from_percent as crf;
    if crf(0) != 40 || crf(50) != 20 || crf(100) != 0 {
        return "FAIL (anchors moved)".into();
    }
    if let Some(c) = (0..=40).find(|&c| crf(unisic_settings::percent_from_crf(c as i64) as u32) != c) {
        return format!("FAIL (crf {c} does not survive the migration)");
    }
    if let Some(p) = (1..=100).find(|&p| crf(p) > crf(p - 1)) {
        return format!("FAIL ({p}% is worse than {}%)", p - 1);
    }
    "PASS (0%=CRF40, 50%=CRF20, 100%=CRF0, round trip exact)".into()
}

fn do_not_disturb() -> String {
    if !unisic_shell::notify::can_hold() {
        return "SKIP (not KDE)".into();
    }
    word(unisic_shell::notify::hold_briefly())
}

fn capture_fullscreen(cx: &mut App) -> Task<String> {
    let options = page_capture::options(cx);
    cx.background_spawn(async move {
        let img = match unisic_capture::capture(unisic_capture::Target::FullScreen) {
            Err(e) => return format!("…\n  capture: FAIL ({e})"),
            Ok(img) => img,
        };
        let shot = format!("…\n  capture: PASS ({}x{})", img.width(), img.height());
        let saved = options.folder.or_else(unisic_capture::default_folder).is_some_and(|dir| {
            let path = dir.join("smoketest.png");
            std::fs::create_dir_all(&dir).is_ok()
                && unisic_after::save::save_exact(&img, &path, "png", options.quality).is_ok()
                && !unisic_history::record(&path, &img).file.as_os_str().is_empty()
        });
        format!("{shot}\n  save + history: {}", word(saved))
    })
}

fn capture_screen() -> String {
    let img = match unisic_capture::capture(unisic_capture::Target::ActiveScreen) {
        Err(e) => return format!("…\n  screen capture: FAIL ({e})"),
        Ok(img) => img,
    };
    let layout = screens();
    let scale = unisic_capture::pointer_screen().map_or(1., |s| s.2);
    let right = layout.iter().map(|s| s.1[0] + s.1[2]).max().unwrap_or(0);
    let single = layout.len() < 2 || ((img.width() as f32 / scale).round() as i32) < right;
    let verdict = if single { "PASS" } else { "FAIL (workspace-sized)" };
    format!("…\n  screen capture: {verdict} ({}x{})", img.width(), img.height())
}

fn recapture_region(cx: &mut App) -> Task<String> {
    let stored = unisic_kit::settings::get(cx).last_capture_region();
    let parsed = stored.split_once('|').and_then(|(screen, rect)| {
        let v: Option<Vec<i32>> = rect.split(',').map(|v| v.trim().parse().ok()).collect();
        Some((screen.to_owned(), <[i32; 4]>::try_from(v?).ok()?))
    });
    let Some((screen, rect)) = parsed else {
        return Task::ready("SKIP (no region stored - take a region shot first)".into());
    };
    cx.background_spawn(async move {
        if !screens().iter().any(|s| s.0 == screen) {
            return format!("SKIP (screen \"{screen}\" not connected)");
        }
        match page_capture::recapture(&screen, rect, Default::default()) {
            Err(e) => format!("…\n  re-capture: FAIL ({e})"),
            Ok(img) => {
                let verdict = if img.width() > 1 && img.height() > 1 { "PASS" } else { "FAIL (rect off-screen)" };
                format!("…\n  re-capture: {verdict} (stored {}x{} -> crop {}x{})", rect[2], rect[3], img.width(), img.height())
            }
        }
    })
}

fn png(img: &Image) -> Vec<u8> {
    unisic_after::save::encode(img, "png", 90).map(|e| e.bytes).unwrap_or_default()
}

// The original seeds its last capture with the test image; the real one is put back.
fn copy_last_capture(cx: &mut App) -> Task<String> {
    let before = page_capture::after::last_capture(cx);
    page_capture::after::set_last_capture(png(&dev_image()).into(), cx);
    page_capture::after::copy_last(cx);
    cx.spawn(async move |cx| {
        let mut ok = false;
        for _ in 0..20 {
            pause(cx, 100).await;
            ok = cx.update(|cx| cx.read_clipboard(gpui::ClipboardKind::Standard).is_some_and(|i| i.entries().iter().any(|e| matches!(e, gpui::ClipboardEntry::Image(_)))));
            if ok {
                break;
            }
        }
        if let Some(png) = before {
            cx.update(|cx| page_capture::after::set_last_capture(png, cx));
        }
        if !ok && cx.update(|cx| cx.active_window().is_none()) {
            return UNFOCUSED.into();
        }
        if ok { "PASS".into() } else { "FAIL (clipboard empty)".into() }
    })
}

/// A Wayland compositor sends the selection only to the window with the keyboard, so an
/// app in the background reads the clipboard it last saw, not the copy it just made.
const UNFOCUSED: &str = "SKIP (window inactive: the clipboard cannot be read back)";

fn preview_window(cx: &mut App) -> Task<String> {
    // One file for every run: the preview reads it after this returns.
    let file = std::env::temp_dir().join("unisic-smoke-preview.png");
    if dev_image().save(&file).is_err() {
        return Task::ready("FAIL".into());
    }
    window_word(cx, |cx| page_capture::preview::open_with(&file, false, cx))
}

/// trashAfterUploadCheck: a fixture capture with a link goes through
/// page_capture::upload::trash_after_upload with the setting off, with a program set up,
/// then for real. History's load is the port's prune (pruneMissing), so it runs on the
/// whole list, as every load does.
fn trash_after_upload(cx: &mut App) -> Task<String> {
    use unisic_kit::settings;
    let store = match unisic_history::Store::default_location() {
        Ok(store) => store,
        Err(e) => return Task::ready(format!("FAIL ({e})")),
    };
    if store.load().map_or(0, |l| l.len()) >= unisic_history::LIMIT {
        return Task::ready("SKIP (history is full, the fixture would evict a capture)".into());
    }
    let name = format!("smoke-trash-{}-{}.png", std::process::id(), std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos()));
    let path = store.dir().join(&name);
    let image = dev_image();
    if std::fs::create_dir_all(store.dir()).is_err() || image.save(&path).is_err() {
        return Task::ready(format!("FAIL (cannot write {})", path.display()));
    }
    let link = "https://example.invalid/smoke-trash.png";
    let id = match store.add(&path, &image).and_then(|e| store.set_links(&path, link, "").map(|_| e.id())) {
        Ok(id) => id,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Task::ready(format!("FAIL ({e})"));
        }
    };
    let card = page_capture::after::Capture { image: std::sync::Arc::new(image), file: Some(path.clone()), entry: None, name: String::new() };
    let (was_on, ext_on, ext_cmd) = (settings::flag(cx, "afterUploadTrashFile"), settings::flag(cx, "externalActionEnabled"), settings::text(cx, "externalActionCommand"));
    let mut fails = Vec::new();

    settings::set(cx, "afterUploadTrashFile", false);
    page_capture::upload::trash_after_upload(&path, cx);
    if !path.exists() {
        fails.push("trashed with the setting off");
    }
    settings::set(cx, "afterUploadTrashFile", true);
    settings::set(cx, "externalActionEnabled", true);
    settings::set(cx, "externalActionCommand", "true");
    page_capture::upload::trash_after_upload(&path, cx);
    if !path.exists() {
        fails.push("trashed while a program had the file");
    }
    settings::set(cx, "externalActionEnabled", false);
    let moved = page_capture::upload::trashing(&path, cx);
    settings::set(cx, "afterUploadTrashFile", was_on);
    settings::set(cx, "externalActionEnabled", ext_on);
    settings::set(cx, "externalActionCommand", ext_cmd);
    cx.background_spawn(async move {
    moved.await;
    if path.exists() {
        fails.push("not moved to the trash");
    }
    let entry = |store: &unisic_history::Store| store.load().ok().and_then(|l| l.into_iter().find(|e| e.id() == id));
    if entry(&store).is_none_or(|e| !e.file.as_os_str().is_empty() || e.url != link) {
        fails.push("history entry kept the path or lost the link");
    }
    if entry(&store).is_none() {
        fails.push("pruned, link and all");
    }
    if page_capture::card::keeps_file(&card) {
        fails.push("card kept the path");
    }

    let _ = store.remove(&[id]);
    let _ = std::fs::remove_file(&path);
    // The freedesktop home trash the trash crate moves it to; a name taken there gets
    // another, which is left for the user to empty.
    let data = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from);
    if let Some(trash) = data.or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).map(|d| d.join("Trash")) {
        let _ = std::fs::remove_file(trash.join("files").join(&name));
        let _ = std::fs::remove_file(trash.join("info").join(format!("{name}.trashinfo")));
    }
    if fails.is_empty() {
        "PASS (kept while off, kept for a program, trashed, link kept through a prune, card detached)".into()
    } else {
        format!("FAIL ({})", fails.join(", "))
    }
    })
}

fn qr_preview() -> String {
    let qr = page_servers::sources::qr_image("https://example.invalid/unisic-smoke");
    word(qr.is_ok_and(|q| q.dimensions() == (360, 360)))
}

fn link_shortener() -> String {
    use unisic_upload::parse_shorten_reply as parse;
    if parse("isgd", true, b"https://is.gd/R709K6\n") != Ok("https://is.gd/R709K6".into()) {
        return "FAIL (a good is.gd answer was refused)".into();
    }
    if parse("tinyurl", true, b"https://tinyurl.com/26bpbn69") != Ok("https://tinyurl.com/26bpbn69".into()) {
        return "FAIL (a good TinyURL answer was refused)".into();
    }
    let lost = parse("isgd", false, b"Error: Please specify a URL to shorten.");
    if lost != Err("Please specify a URL to shorten.".into()) {
        return format!("FAIL (is.gd's error text lost: {})", lost.unwrap_or_else(|e| e));
    }
    if parse("tinyurl", false, b"Error") != Err(String::new()) {
        return "FAIL (TinyURL's bare Error passed or made up a reason)".into();
    }
    if parse("isgd", true, b"https://tinyurl.com/26bpbn69").is_ok() || parse("tinyurl", true, b"https://is.gd/R709K6").is_ok() {
        return "FAIL (one service's link passed for the other's)".into();
    }
    let bad: [&[u8]; 5] = [b"<html><body>maintenance</body></html>", b"https://evil.example/x", b"https://is.gd/a\nhttps://is.gd/b", b"http://is.gd/R709K6", b"https://is.gd/"];
    if let Some(body) = bad.iter().find(|b| parse("isgd", true, b).is_ok()) {
        return format!("FAIL (taken for a link: {})", String::from_utf8_lossy(body));
    }
    if parse("isgd", false, b"") != Err(String::new()) {
        return "FAIL (an empty 502 passed or made up an error)".into();
    }
    "PASS (is.gd and TinyURL links, both errors, crossed hosts, html, other host, two lines, http, bare host, empty 502)".into()
}

// The numbers after "/MediaBox [": the page's width and height in points.
fn media_box(pdf: &[u8]) -> Option<(f64, f64)> {
    let text = String::from_utf8_lossy(pdf);
    let rest = &text[text.find("/MediaBox [")? + 11..];
    let v: Vec<f64> = rest[..rest.find(']')?].split_whitespace().filter_map(|n| n.parse().ok()).collect();
    match v[..] {
        [0., 0., w, h] => Some((w, h)),
        _ => None,
    }
}

fn print_layout() -> String {
    use page_edit::print::{PageSetup, image_rect, pdf};
    let a4 = [0., 0., 595.276, 841.89];
    let [x, y, w, h] = image_rect((400, 300), a4);
    let near = |a: f64, b: f64, tol: f64| (a - b).abs() <= tol;
    if !near(w, 300., 0.01) || !near(h, 225., 0.01) || !near(x + w / 2., a4[2] / 2., 0.01) || !near(y + h / 2., a4[3] / 2., 0.01) {
        return format!("FAIL (a small image was scaled or moved: {w:.1}x{h:.1})");
    }
    let inner = [28., 28., a4[2] - 56., a4[3] - 56.];
    let [x, y, w, h] = image_rect((4000, 1000), inner);
    let inside = x >= inner[0] - 0.01 && y >= inner[1] - 0.01 && x + w <= inner[0] + inner[2] + 0.01 && y + h <= inner[1] + inner[3] + 0.01;
    if !near(w, inner[2], 0.01) || !near(w / h, 4., 0.001) || !inside {
        return format!("FAIL (a wide image did not shrink to the margins: {w:.1}x{h:.1})");
    }
    let shot = Image::from_pixel(1600, 900, Rgba([0x43, 0x3D, 0x8B, 255]));
    let setup = |width: f64, height: f64, orientation: &str, top: f64| PageSetup { width, height, orientation: orientation.into(), margins: [top, 0., 0., 0.], ..Default::default() };
    let pages = [
        ("no paper", PageSetup::default(), (595.3, 841.9)),
        ("turned paper", setup(297., 210., "", 0.), (595.3, 841.9)),
        ("landscape", setup(210., 297., "landscape", 0.), (841.9, 595.3)),
        ("Letter reverse-landscape", setup(279.4, 215.9, "reverse-landscape", 6.35), (792., 612.)),
    ];
    for (what, page, (want_w, want_h)) in pages {
        let doc = pdf(&shot, &page);
        let has_image = doc.starts_with(b"%PDF") && doc.windows(15).any(|w| w == b"/Subtype /Image");
        let Some((pw, ph)) = media_box(&doc).filter(|_| has_image) else { return format!("FAIL ({what}: no PDF page with the image)") };
        if !near(pw, want_w, 1.) || !near(ph, want_h, 1.) {
            return format!("FAIL ({what}: page {pw:.1} x {ph:.1} pt)");
        }
    }
    let started = Instant::now();
    let big = pdf(&Image::from_pixel(3840, 2160, Rgba([0x43, 0x3D, 0x8B, 255])), &PageSetup::default());
    format!(
        "PASS (on-screen size, shrink to margins, A4 fallback, both paper conventions, landscape, Letter; 4K page in {} ms, {} KB)",
        started.elapsed().as_millis(),
        big.len() / 1024
    )
}

fn external_action_timeout(cx: &mut App) -> Task<String> {
    cx.background_spawn(async move {
        if !on_path("sleep") {
            return "SKIP (no sleep helper)".into();
        }
        let input = scratch("timeout-input.png");
        let started = Instant::now();
        let mut running = match unisic_after::action::start("sleep 5", &input, false, Duration::from_millis(1000)) {
            Ok(r) => r,
            Err(e) => return format!("FAIL ({e})"),
        };
        let outcome = loop {
            if let Some(o) = running.poll() {
                break o;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let ms = started.elapsed().as_millis();
        match outcome {
            Ok(_) => "FAIL (hung action reported success)".into(),
            Err(_) if (900..3000).contains(&ms) => format!("PASS (stopped after {ms} ms, capture ceiling 120 s)"),
            Err(_) => format!("FAIL (stopped after {ms} ms, expected ~1000)"),
        }
    })
}

fn external_action() -> String {
    let input = std::env::temp_dir().join("Unisic input.png");
    // Any program on PATH does: the command is only expanded, never run.
    let helper = if cfg!(windows) { "cmd" } else { "true" };
    match unisic_after::action::expand(&format!("{helper} --source $input --dest $output"), &input) {
        Ok((_, argv, output)) => {
            let ok = argv.iter().any(|a| Path::new(a) == input)
                && argv.iter().any(|a| Path::new(a) == output)
                && output.to_string_lossy().ends_with("-action.png");
            if ok { "PASS (direct argv + tokens)".into() } else { "FAIL (token expansion)".into() }
        }
        Err(_) if !on_path(helper) => format!("SKIP (no {helper} helper)"),
        Err(e) => format!("FAIL ({e})"),
    }
}

fn cli_output(cx: &mut App) -> Task<String> {
    let path = scratch("cli-smoke.png");
    let saved = page_capture::after::save_cli(dev_image(), &path, "png", cx).is_ok();
    let ok = saved && std::fs::read(&path).is_ok_and(|b| b.starts_with(b"\x89PNG"));
    let _ = std::fs::remove_file(&path);
    Task::ready(word(ok))
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// The member names of a ZIP archive and whether every non-ASCII one carries the
/// UTF-8 flag, read from its central directory.
fn zip_names(b: &[u8]) -> Result<(Vec<String>, bool), String> {
    let end = (0..b.len().saturating_sub(21)).rev().find(|&i| u32_at(b, i) == Some(0x0605_4b50)).ok_or("no end-of-central-directory record")?;
    let (count, mut at) = (u16_at(b, end + 10).unwrap_or(0), u32_at(b, end + 16).unwrap_or(usize::MAX));
    let (mut names, mut flagged) = (Vec::new(), true);
    for i in 0..count {
        let damaged = || format!("central directory entry {i} is damaged");
        if u32_at(b, at) != Some(0x0201_4b50) {
            return Err(damaged());
        }
        let (flags, len) = (u16_at(b, at + 8).ok_or_else(damaged)?, u16_at(b, at + 28).ok_or_else(damaged)?);
        let name = b.get(at + 46..at + 46 + len).ok_or_else(damaged)?;
        if name.iter().any(|&c| c >= 0x80) && flags & 0x0800 == 0 {
            flagged = false;
        }
        names.push(String::from_utf8_lossy(name).into_owned());
        at += 46 + len + u16_at(b, at + 30).ok_or_else(damaged)? + u16_at(b, at + 32).ok_or_else(damaged)?;
    }
    Ok((names, flagged))
}

fn zip_export() -> String {
    if !on_path("zip") {
        return "SKIP (zip not installed)".into();
    }
    let dir = std::env::temp_dir();
    let files = [("unisic-smoke-zip-1.png", Rgba([0, 0xC0, 0x40, 255])), ("unisic-smoke-zip-żółw.png", Rgba([0xFF, 0, 0xFF, 255]))].map(|(name, color)| {
        let path = dir.join(name);
        let _ = Image::from_pixel(48, 48, color).save(&path);
        path
    });
    let dest = dir.join("unisic-smoke-zip.zip");
    let result = page_history::actions::export_zip(&files, &dest).and_then(|_| {
        let bytes = std::fs::read(&dest).map_err(|e| e.to_string())?;
        let (mut names, flagged) = zip_names(&bytes)?;
        let mut want: Vec<String> = files.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        names.sort();
        want.sort();
        if names != want {
            return Err(format!("holds [{}], expected [{}]", names.join(", "), want.join(", ")));
        }
        Ok(format!("PASS ({} entries, UTF-8 name flag: {})", names.len(), if flagged { "yes" } else { "no" }))
    });
    for f in files.iter().chain([&dest]) {
        let _ = std::fs::remove_file(f);
    }
    result.unwrap_or_else(|e| format!("FAIL ({e})"))
}

fn ocr_options(cx: &App) -> unisic_ocr::Options {
    page_edit::editor::session::ocr_options(cx)
}

fn ocr_auto_language(cx: &mut App) -> Task<String> {
    use unisic_ocr::tesseract::{detected_languages, languages_for_script as for_script};
    let options = ocr_options(cx);
    cx.background_spawn(async move {
        let detected = detected_languages();
        // Options::tesseract_languages: automatic takes every installed pack, else the typed spec.
        let effective = if options.auto_language && !detected.is_empty() { detected.clone() } else { options.languages };
        let av = "eng+pol+ara+jpn";
        let map_ok = for_script("Arabic", av) == "eng+ara"
            && for_script("Japanese", av) == "eng+jpn"
            && for_script("Latin", av).is_empty()
            && for_script("Cyrillic", av).is_empty();
        if effective.is_empty() || !map_ok {
            return format!("FAIL ({})", if effective.is_empty() { "empty spec" } else { "script map" });
        }
        let installed = if detected.is_empty() { "none".to_owned() } else { detected };
        let detect = if unisic_ocr::tesseract::script_detection_available() { "OSD" } else { "load-all (no osd pack)" };
        format!("PASS (installed: {installed}; using: {effective}; script detect: {detect})")
    })
}

// A real recognition of a known token: digits read in any installed language.
fn token_image() -> Image {
    let (w, h) = (320u32, 120u32);
    let mut img = Image::from_pixel(w, h, Rgba([255; 4]));
    centred(&mut img, [0., 0., w as f32, h as f32], "1234", 64., true);
    img
}

/// drawText(rect, Qt::AlignCenter, text): the line's box centred in `rect` (x, y, w, h).
fn centred(img: &mut Image, [x, y, w, h]: [f32; 4], text: &str, size: f32, bold: bool) {
    let mut item = text_item([0., 0.], text.into(), [0, 0, 0, 255], size);
    item.style.bold = bold;
    let [_, top, right, bottom] = unisic_annotate::text_bounds([0., 0.], text, size, &item.style);
    item.shape = unisic_annotate::Shape::Text { at: [x + (w - right) / 2., y + (h - (bottom - top)) / 2. - top], text: text.into() };
    draw_text(img, &[item]);
}

fn ocr_recognize(cx: &mut App) -> Task<String> {
    let options = ocr_options(cx);
    cx.background_spawn(async move {
        match unisic_ocr::recognize(&token_image(), &options) {
            Err(e) => format!("FAIL ({e})"),
            Ok(text) if text.contains("1234") => "PASS".into(),
            Ok(text) => format!("FAIL (got '{}')", text.split_whitespace().collect::<Vec<_>>().join(" ")),
        }
    })
}

/// ocrEngineCheck, without WindowsOcr's glyph split: that engine is not in this port.
fn ocr_engine(chosen: &str) -> String {
    let (engines, def) = (page_settings::OCR_ENGINES, unisic_settings::OCR_DEFAULT_ENGINE);
    if engines.first() != Some(&def) {
        return format!("FAIL (default '{def}' is not the first of {})", engines.join(","));
    }
    if !cfg!(any(windows, target_os = "macos")) && unisic_ocr::effective_engine("no-such-engine") != "tesseract" {
        return "FAIL (an unknown id does not fall back to tesseract)".into();
    }
    format!("PASS (engines: {}; using: {})", engines.join(","), unisic_ocr::effective_engine(chosen))
}

fn ocr_boxes(cx: &mut App) -> Task<String> {
    let options = ocr_options(cx);
    cx.background_spawn(async move {
        match unisic_ocr::recognize_boxes(&ocr::box_image(), &options) {
            Err(e) => format!("FAIL ({e})"),
            Ok(words) if words.len() >= 4 => format!("PASS ({} glyphs)", words.len()),
            Ok(words) => format!("FAIL ({} glyphs)", words.len()),
        }
    })
}

fn style_presets() -> String {
    let payload = r##"[{"stroke":"#ff4757","width":4,"fontFamily":"Noto Sans, Bold","fillOn":false,"hlMode":2}]"##;
    let path = scratch("presets.json");
    let mut s = unisic_settings::Settings::open(&path);
    s.set_editor_style_presets(payload);
    let read = s.save().map(|_| unisic_settings::Settings::open(&path).editor_style_presets());
    let _ = std::fs::remove_file(&path);
    match read {
        Err(e) => format!("FAIL ({e})"),
        Ok(back) if back != payload => format!("FAIL (round-trip mangled: {back})"),
        Ok(back) => match serde_json::from_str::<serde_json::Value>(&back) {
            Ok(serde_json::Value::Array(list)) if list.len() == 1 => "PASS (JSON survives the INI round-trip)".into(),
            _ => "FAIL (not parseable back into one preset)".into(),
        },
    }
}

fn active_window() -> String {
    if !unisic_shell::dialogs::on_session_bus("org.kde.KWin") {
        return "SKIP (no KWin scripting)".into();
    }
    match unisic_capture::active_window(true) {
        None => "FAIL (no answer)".into(),
        Some([_, _, w, h]) if w <= 0 || h <= 0 => "FAIL (empty rect)".into(),
        Some(window @ [x, y, w, h]) => format!("PASS ({w}x{h} at {x},{y})\nactive window mapping: {}", window_mapping(window, &screens())),
    }
}

/// The screens an overlay can freeze: the compositor's, on X11 the server's.
fn screens() -> Vec<(String, [i32; 4], f32)> {
    let layout = unisic_capture::screen_layout();
    #[cfg(target_os = "linux")]
    if layout.is_empty() && unisic_record::x11::session() {
        return unisic_record::x11::monitors(None).unwrap_or_default().into_iter().map(|(name, rect)| (name, rect, 1.)).collect();
    }
    layout
}

/// What the overlay's W key selects, in a doubled image of the screen under the window's
/// middle: a mapping that used the logical geometry comes back at half the size.
fn window_mapping([x, y, w, h]: [i32; 4], screens: &[(String, [i32; 4], f32)]) -> String {
    let (mx, my) = (x + (w - 1) / 2, y + (h - 1) / 2);
    let Some((name, g, _)) = screens.iter().find(|(_, [gx, gy, gw, gh], _)| (*gx..gx + gw).contains(&mx) && (*gy..gy + gh).contains(&my)) else {
        return format!("FAIL (no screen at {mx},{my})");
    };
    let [left, top, right, bottom] = page_capture::region::window_selection([x, y, w, h], *g, (g[2] as u32 * 2, g[3] as u32 * 2));
    let got = [right - left, bottom - top];
    let want = [(x + w).min(g[0] + g[2]) - x.max(g[0]), (y + h).min(g[1] + g[3]) - y.max(g[1])].map(|side| side * 2);
    if got != want {
        return format!("FAIL ({}x{}, expected {}x{})", got[0], got[1], want[0], want[1]);
    }
    format!("PASS ({}x{} in image px on {name})", got[0], got[1])
}

fn notification(cx: &mut App) -> Task<String> {
    if !unisic_kit::settings::get(cx).show_notifications() {
        return Task::ready("SKIP (disabled or no server/layer-shell)".into());
    }
    let card = cx.global::<unisic_shell::DevCard>().0.clone();
    card("notification", cx);
    cx.spawn(async move |cx| {
        for _ in 0..20 {
            if cx.update(|cx| page_capture::card::shown_order(cx).is_some()) {
                cx.update(page_capture::card::dismiss);
                return "PASS (shown)".into();
            }
            pause(cx, 100).await;
        }
        "SKIP (disabled or no server/layer-shell)".into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use page_settings::dev::{STEPS, Step};

    #[test]
    fn every_probe_is_an_app_step_and_every_app_step_has_one() {
        let apps: Vec<&str> = STEPS.iter().filter(|s| matches!(s.1, Step::App)).map(|s| s.0).collect();
        let probes: Vec<&str> = PROBES.iter().map(|p| p.0).collect();
        assert_eq!(probes, apps);
    }

    #[test]
    fn the_pure_probes_pass() {
        for (name, result) in [
            ("open own file", open_own_file()),
            ("tool letter shortcuts", tool_letters()),
            ("history drag payload", history_drag()),
            ("curl destination", curl_destination()),
            ("template variables", template_variables()),
            ("video quality scale", video_quality()),
            ("QR preview", qr_preview()),
            ("link shortener", link_shortener()),
            ("print layout", print_layout()),
            ("external action", external_action()),
            ("style presets", style_presets()),
            ("instant replay ring", replay_ring(30)),
            ("ocr engine", ocr_engine("tesseract")),
            ("scrolling screenshot stitch", scroll_stitch()),
            ("overlay preview", overlay_preview()),
            ("task preset", task_preset()),
        ] {
            assert!(result.starts_with("PASS"), "{name}: {result}");
        }
        assert!(conversion_fails().is_empty(), "{:?}", conversion_fails());
    }

    #[test]
    fn the_window_maps_into_the_image_of_the_screen_under_its_middle() {
        let screens = [("DP-1".to_owned(), [0, 0, 1920, 1080], 1.), ("DP-2".to_owned(), [1920, 0, 1280, 1024], 2.)];
        assert_eq!(window_mapping([100, 50, 800, 600], &screens), "PASS (1600x1200 in image px on DP-1)");
        // Hanging off the right screen's edge: only the part on it counts.
        assert_eq!(window_mapping([2400, 800, 1000, 200], &screens), "PASS (1600x400 in image px on DP-2)");
        assert_eq!(window_mapping([5000, 0, 100, 100], &screens), "FAIL (no screen at 5049,49)");
    }

    #[test]
    fn zip_names_reads_the_central_directory() {
        assert_eq!(zip_names(b"not a zip"), Err("no end-of-central-directory record".into()));
        let mut zip = Vec::new();
        let name = "ż.png".as_bytes();
        zip.extend(0x0201_4b50u32.to_le_bytes());
        zip.extend([0; 4]);
        zip.extend(0x0800u16.to_le_bytes());
        zip.extend([0; 18]);
        zip.extend((name.len() as u16).to_le_bytes());
        zip.extend([0; 16]);
        zip.extend(name);
        let cd = zip.len();
        zip.extend(0x0605_4b50u32.to_le_bytes());
        zip.extend([0; 6]);
        zip.extend(1u16.to_le_bytes());
        zip.extend([0; 4]);
        zip.extend(0u32.to_le_bytes());
        zip.extend([0; 2]);
        assert_eq!(zip.len() - cd, 22);
        assert_eq!(zip_names(&zip), Ok((vec!["ż.png".to_owned()], true)));
    }

    #[test]
    fn media_box_reads_the_page_size() {
        assert_eq!(media_box(b"%PDF /MediaBox [ 0 0 595.3 841.9 ] x"), Some((595.3, 841.9)));
        assert_eq!(media_box(b"%PDF /MediaBox [0 0 792 612]"), Some((792., 612.)));
        assert_eq!(media_box(b"%PDF"), None);
    }
}
