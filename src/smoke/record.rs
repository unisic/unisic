//! The recorder's steps of the smoke test.

use super::{args, duration, on_path, pause, run_quiet, scratch, test_encoder, word};
use gpui::{App, AppContext, Task};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
use unisic_record::{
    Phase, audio, ffmpeg, overlay,
    source::{Frame, PixelFormat},
    trim,
};

const MISSING: &str = "SKIP (ffmpeg/ffprobe missing)";
const QUIET: [&str; 4] = ["-y", "-nostats", "-loglevel", "error"];

fn tools() -> Option<PathBuf> {
    ffmpeg::find().ok().filter(|_| on_path("ffprobe"))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn remove(files: &[&Path]) {
    for file in files {
        let _ = std::fs::remove_file(file);
    }
}

/// x11RecordCheck: the X server hands over one whole frame of a screen within a second.
/// The screen is the recorder's own first choice, the one under the pointer.
#[cfg(not(target_os = "linux"))]
pub fn x11_grab() -> String {
    "SKIP (not an X11 or Windows session)".into()
}

#[cfg(target_os = "linux")]
pub fn x11_grab() -> String {
    use unisic_record::{source::FrameSource, x11};
    if !x11::session() {
        return "SKIP (not an X11 or Windows session)".into();
    }
    let Some((_, rect)) = x11::monitors(None).ok().and_then(|m| m.into_iter().next()) else { return "FAIL (no screen)".into() };
    let Ok(mut grab) = x11::Grab::open(None, rect, rect, false, 10) else { return "FAIL (grabber start)".into() };
    let (mut frame, started) = (Frame::default(), Instant::now());
    while !grab.latest(&mut frame).unwrap_or(false) && started.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let expected = rect[2] as usize * rect[3] as usize * 4;
    if frame.data.is_empty() {
        return "FAIL (no frame in 1s)".into();
    }
    if frame.data.len() != expected {
        return format!("FAIL (size {} != {expected})", frame.data.len());
    }
    let format = match frame.format {
        PixelFormat::Rgba => "rgba",
        PixelFormat::Bgra => "bgra",
        PixelFormat::Rgbx => "rgb0",
        PixelFormat::Bgrx => "bgr0",
    };
    format!("PASS ({}x{} {format})", rect[2], rect[3])
}

/// trimCutCheck: an exact cut, a stream copy, the filmstrip and the keyframe snap of a
/// 3 s clip, with the quality and encoder the trim window exports with. The cuts go
/// with their sources and into no history.
pub fn trim_cut(cx: &mut App) -> Task<String> {
    let (quality_percent, encoder) = (unisic_kit::settings::int(cx, "videoQualityPercent").max(0) as u32, unisic_kit::settings::text(cx, "videoEncoder"));
    cx.background_spawn(async move {
        let Some(ffmpeg) = tools() else { return MISSING.into() };
        let (src, copy) = (scratch("trimcheck.mp4"), scratch("trimcheck-copy.mp4"));
        let mut clip = args(&QUIET);
        clip.extend(args(&["-f", "lavfi", "-i", "testsrc=size=160x90:rate=30:duration=3", "-g", "15"]));
        clip.extend(args(test_encoder()));
        clip.push(text(&src));
        if !run_quiet(&ffmpeg, &clip) || std::fs::copy(&src, &copy).is_err() {
            remove(&[&src, &copy]);
            return "FAIL (test clip)".into();
        }
        let cut = |path: &Path, span: (f64, f64), lossless| {
            let export = trim::Export { path: path.into(), clips: vec![trim::Clip { from: span.0, to: span.1, speed: 1. }], lossless, size: (160, 90), quality_percent, encoder: encoder.clone(), ..Default::default() };
            let out = export.output(&[]).ok()?;
            let seconds = export.run(&out, &|_| (), &AtomicBool::new(false)).ok().and_then(|()| duration(&out));
            remove(&[&out]);
            seconds
        };
        let (exact, lossless) = (cut(&src, (0.5, 1.5), false).unwrap_or(-1.), cut(&copy, (0., 1.), true).unwrap_or(-1.));
        let strip = trim::filmstrip(&src, 3., 8, 48, false).is_ok();
        let keys = trim::keyframes(&src).unwrap_or_default();
        let snapped = keys.len() >= 2 && trim::snap_start(&keys, 1.2, 3.) <= 1.2 + 0.001;
        remove(&[&src, &copy]);
        format!(
            "exact {} ({exact:.2}s), lossless {} ({lossless:.2}s), filmstrip {}, keyframes {}",
            word((exact - 1.).abs() < 0.15),
            word((lossless - 1.).abs() < 0.25),
            word(strip),
            word(snapped)
        )
    })
}

const TITLES: [&str; 3] = ["Mix", "System audio", "Microphone"];

/// A 2 s clip with a 440 Hz and an 880 Hz track; `mix` puts their mix in front, each
/// track named as the recorder names it.
fn two_tracks(ffmpeg: &Path, src: &Path, mix: bool) -> bool {
    let mut clip = args(&QUIET);
    clip.extend(args(&["-f", "lavfi", "-i", "testsrc=size=160x120:rate=15:duration=2"]));
    for tone in [440, 880] {
        clip.extend(["-f".into(), "lavfi".into(), "-i".into(), format!("sine=frequency={tone}:sample_rate=48000:duration=2")]);
    }
    clip.extend(args(test_encoder()));
    if mix {
        clip.extend(args(&["-filter_complex", "[1:a][2:a]amix=inputs=2:duration=longest:normalize=0[mix]", "-map", "0:v:0", "-map", "[mix]", "-map", "1:a", "-map", "2:a"]));
        for (i, title) in TITLES.iter().enumerate() {
            clip.extend([format!("-metadata:s:a:{i}"), format!("title={title}")]);
        }
    } else {
        clip.extend(args(&["-map", "0:v:0", "-map", "1:a", "-map", "2:a"]));
    }
    clip.extend(args(&["-c:a", "flac", "-shortest"]));
    clip.push(text(src));
    run_quiet(ffmpeg, &clip)
}

/// One line per audio stream of `file`: what ffprobe prints for `entries`.
fn audio_lines(file: &Path, entries: &str, format: &str) -> Vec<String> {
    let out = Command::new("ffprobe").args(["-v", "error", "-select_streams", "a", "-show_entries", entries, "-of", format]).arg(file).stdin(Stdio::null()).output();
    let lines = out.map(|o| String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect());
    lines.unwrap_or_default()
}

fn named(tracks: &[String]) -> String {
    let list = if tracks.is_empty() { "no tracks".into() } else { tracks.join(" + ") };
    format!("{} ({list})", word(tracks == TITLES))
}

/// audioTracksCheck: the track names survive the pause excise and the MP4 conversion.
pub fn audio_tracks() -> String {
    let Some(ffmpeg) = tools() else { return MISSING.into() };
    let (src, excised, mp4) = (scratch("tracks-src.mkv"), scratch("tracks-excised.mkv"), scratch("tracks-out.mp4"));
    if !two_tracks(&ffmpeg, &src, true) {
        remove(&[&src]);
        return "FAIL (test clip)".into();
    }
    let mut excise = args(&QUIET);
    excise.extend(ffmpeg::pause_excise_args(&text(&src), &text(&excised), &[(0.5, 1.)], true));
    run_quiet(&ffmpeg, &excise);
    let kept = audio_lines(&excised, "stream_tags=title", "default=nw=1:nk=1");
    let mut convert = args(&QUIET);
    convert.extend(["-i".into(), text(if excised.exists() { &excised } else { &src })]);
    convert.extend(args(&["-c:v", "copy", "-map", "0:v:0"]));
    convert.extend(audio::final_args(false, &TITLES.map(|t| Some(t.to_string()))));
    convert.push(text(&mp4));
    run_quiet(&ffmpeg, &convert);
    let handlers = audio_lines(&mp4, "stream_tags=handler_name", "default=nw=1:nk=1");
    remove(&[&src, &excised, &mp4]);
    format!("excise {}, MP4 {}", named(&kept), named(&handlers))
}

/// trimAudioCheck: the trim's sound edit drops one track of two and keeps the other at
/// half volume, and its remix puts a mix in front of the tracks.
pub fn trim_audio() -> String {
    let Some(ffmpeg) = tools() else { return MISSING.into() };
    let (src, edit, remix) = (scratch("trimaudio-src.mkv"), scratch("trimaudio-out.mp4"), scratch("trimaudio-remix.mkv"));
    if !two_tracks(&ffmpeg, &src, false) {
        remove(&[&src]);
        return "FAIL (test clip)".into();
    }
    let streams = |out: &Path, audio: Vec<String>| {
        let mut cut = args(&QUIET);
        cut.extend(["-ss".into(), "0.000".into(), "-i".into(), text(&src)]);
        cut.extend(args(&["-t", "1.000", "-avoid_negative_ts", "make_zero", "-map", "0:v:0", "-c:v", "copy"]));
        cut.extend(audio);
        cut.push(text(out));
        run_quiet(&ffmpeg, &cut);
        if out.exists() { audio_lines(out, "stream=index", "csv=p=0").len() as i32 } else { -1 }
    };
    // The second track quieted for a stretch: the shaped filter has to run in both layouts.
    let quiet = [vec![], vec![trim::Region { from: 0.2, to: 0.6, level: 0.25 }]];
    let (edited, remixed) = (streams(&edit, trim::audio_edit_args(false, &[-1., 0.5], &quiet, 0.)), streams(&remix, trim::audio_remix_args(false, &[1., 0.5], &quiet, 0., 0, &[], "Mix")));
    remove(&[&src, &edit, &remix]);
    format!("edit {} ({edited} streams), remix {} ({remixed} streams)", word(edited == 1), word(remixed == 2))
}

/// gameArtResult.
fn art_result(found: Result<Option<PathBuf>, String>) -> String {
    let path = match found {
        Err(e) => return format!("FAIL ({e})"),
        Ok(path) => path.unwrap_or_default(),
    };
    match unisic_capture::image::image_dimensions(&path) {
        Ok((w, h)) => format!("PASS ({}, {w}x{h})", path.file_name().unwrap_or_default().to_string_lossy()),
        Err(_) => "FAIL (no picture)".into(),
    }
}

fn get(url: &str, headers: &[&str], limit: u64) -> Result<(u16, Vec<u8>), String> {
    unisic_upload::get(url, headers, limit)
}

/// gameArtCheck: SteamGridDB end to end with the user's key; a picture already in the
/// art folder answers from disk.
pub fn game_art(cx: &mut App) -> Task<String> {
    let key = unisic_kit::settings::text(cx, "steamGridDbKey");
    if key.trim().is_empty() {
        return Task::ready("SKIP (no SteamGridDB API key in Settings > Clips)".into());
    }
    cx.background_spawn(async move { art_result(unisic_record::art::GameArt::default().fetch(&get, &page_record::game::art_dir(), &key, "Portal 2")) })
}

/// gameArtWikipediaCheck: "Hades II" is an article of its own, "Celeste" a
/// disambiguation page the search has to resolve.
pub fn game_art_wikipedia(cx: &mut App) -> Task<String> {
    if !unisic_kit::settings::flag(cx, "gameArtWikipedia") {
        return Task::ready("SKIP (Game pictures from Wikipedia is off in Settings > Clips)".into());
    }
    cx.background_spawn(async {
        let (mut art, dir) = (unisic_record::art::GameArt::default(), page_record::game::art_dir());
        let direct = art.fetch_wikipedia(&get, &dir, "Hades II");
        if !matches!(direct, Ok(Some(_))) {
            return art_result(direct);
        }
        let second = art_result(art.fetch_wikipedia(&get, &dir, "Celeste"));
        if second.starts_with("PASS") { format!("{} + {second}", art_result(direct)) } else { second }
    })
}

/// One second of `input` into a wav, through the capture arguments a recording gives ffmpeg.
fn capture_second(ffmpeg: &Path, name: &str, input: Vec<String>) -> String {
    let wav = scratch(&format!("audiocapture-{name}.wav"));
    let log = scratch(&format!("audiocapture-{name}.log"));
    let started = Instant::now();
    let child = std::fs::File::create(&log).and_then(|out| {
        let mut command = Command::new(ffmpeg);
        command.args(QUIET).args(ffmpeg::supported(&input)).args(["-t", "1"]).arg(&wav).stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out);
        command.spawn()
    });
    let Ok(mut child) = child else {
        remove(&[&log]);
        return format!("{name} FAIL (ffmpeg did not start)");
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let ms = started.elapsed().as_millis();
    let seconds = duration(&wav);
    let said: String = std::fs::read_to_string(&log).unwrap_or_default().trim().chars().take(160).collect();
    remove(&[&wav, &log]);
    let ok = status.is_some_and(|s| s.success()) && seconds.is_some_and(|s| s > 0.95 && s < 1.05) && ms >= 900;
    let length = seconds.map_or("?".into(), |s| format!("{s:.3}"));
    let note = if ok || said.is_empty() { String::new() } else { format!(": {said}") };
    format!("{name} {} ({length} s in {ms} ms{note})", word(ok))
}

/// audioCaptureCheck: the system sound and the microphone each give one second of
/// audio in about a second.
pub fn audio_capture(cx: &mut App) -> Task<String> {
    // The PulseAudio inputs below are not how Windows records: WASAPI feeds ffmpeg a pipe,
    // which the video recording step runs.
    if cfg!(windows) {
        return Task::ready("SKIP (WASAPI, checked by the video recording)".into());
    }
    let mic_source = unisic_kit::settings::get(cx).microphone_source();
    cx.background_spawn(async move {
        let Some(ffmpeg) = tools() else { return MISSING.into() };
        let mut results = Vec::new();
        let mut sources = vec![("system", audio::Audio { system: true, ..Default::default() })];
        if on_path("pw-dump") && audio::input_devices(&audio::nodes()).is_empty() {
            results.push("microphone SKIP (no input device)".to_owned());
        } else {
            sources.push(("microphone", audio::Audio { microphone: true, mic_source, ..Default::default() }));
        }
        results.extend(sources.iter().map(|(name, audio)| capture_second(&ffmpeg, name, audio::capture_input(audio))));
        results.join(", ")
    })
}

/// The record border step: the frame of a region recording around the middle of the
/// first screen, up for 1.2 s.
pub fn record_border(cx: &mut App) -> Task<String> {
    if !unisic_shell::dialogs::capable("record-border") {
        return Task::ready("SKIP (no layer-shell/KWin/XWayland)".into());
    }
    let Some(display) = cx.displays().into_iter().next() else { return Task::ready("FAIL (no screen)".into()) };
    let b = display.bounds();
    let geometry = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(|v| f32::from(v) as i32);
    let host = if unisic_shell::dialogs::capable("layer-shell") { "layer-shell" } else { "pop-up window" };
    let shown = page_record::show_border(geometry, cx);
    cx.spawn(async move |cx| match shown.await {
        Ok(frame) => {
            pause(cx, 1200).await;
            let host = if frame.own() { host } else { "helper" };
            frame.remove(cx);
            format!("PASS ({host})")
        }
        Err(e) => format!("FAIL ({e})"),
    })
}

const MS: i64 = 1_000_000;

/// keystrokeBadgeCheck: a chord, its repeat counter, the badge painted and gone again.
pub fn keystroke_badge() -> String {
    // KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_T.
    let (ctrl, shift, t) = (29, 42, 20);
    let mut keys = overlay::Keystrokes::new(([0, 0, 0, 175], [255; 4]));
    for (i, code) in [ctrl, shift, t].into_iter().enumerate() {
        keys.key(code, true, i as i64 * MS);
    }
    let chord = keys.text_at(3 * MS);
    if chord != "Ctrl+Shift+T" {
        return format!("FAIL (chord text: {chord})");
    }
    keys.key(t, true, 100 * MS);
    let repeat = keys.text_at(101 * MS);
    if repeat != "Ctrl+Shift+T ×2" {
        return format!("FAIL (repeat counter: {repeat})");
    }
    let blank = [0x17, 0x15, 0x3B, 0xFF].repeat(640 * 360);
    let mut frame = Frame { width: 640, height: 360, format: PixelFormat::Rgba, data: blank.clone() };
    keys.paint(&mut frame, 102 * MS);
    if frame.data == blank {
        return "FAIL (paint drew nothing)".into();
    }
    keys.key(ctrl, false, 103 * MS);
    keys.key(shift, false, 103 * MS);
    if keys.has_content((102 + overlay::BADGE_MS + overlay::FADE_MS + 10) * MS) {
        return "FAIL (badge never expires)".into();
    }
    "PASS (chord, ×N, paint, expiry)".into()
}

/// The keystroke capture access step.
pub fn keystroke_access() -> String {
    if unisic_shell::dialogs::input_readable() { "PASS (input devices readable)".into() } else { format!("SKIP ({})", page_settings::KEYS_BLOCKED) }
}

/// The input access fix hint step: the settings offer the fix exactly when the
/// recorder cannot read the keys.
pub fn input_fix_hint() -> String {
    let (offered, wanted) = (!unisic_shell::dialogs::input_readable(), !input_available());
    if offered != wanted {
        return format!("FAIL (offered={}, wanted={})", offered as u8, wanted as u8);
    }
    format!("PASS ({})", if offered { page_settings::INPUT_FIX } else { "nothing to fix" })
}

fn black(w: u32, h: u32) -> Frame {
    Frame { width: w, height: h, format: PixelFormat::Bgrx, data: vec![0; (w * h * 4) as usize] }
}

/// cursorOverlayCheck without its last line: what the recorder paints over a frame for
/// the pointer, its halo and a click. None when all of it holds.
fn pointer_paint_fail() -> Option<String> {
    use overlay::{Pointer, PointerSample, PointerStyle, Sprite};
    const W: u32 = 200;
    const H: u32 = 120;
    let now = 1_000 * MS;
    let style = |halo, ripple, draw_pointer| PointerStyle { halo, halo_color: [255, 214, 0], ripple, draw_pointer };
    let at_centre = |shape, bitmap| PointerSample { t_ns: now, x: (W / 2).into(), y: (H / 2).into(), visible: true, shape, bitmap };
    let pixel = |frame: &Frame, x: u32, y: u32| frame.data[((y * W + x) * 4) as usize..][..3].to_vec();

    let (mut pointer, mut frame) = (Pointer::new(style(true, true, true)), black(W, H));
    pointer.paint(&mut frame, now);
    if frame.data != black(W, H).data {
        return Some("drew a cursor before one was known".into());
    }
    pointer.feed(at_centre(0, None));
    pointer.paint(&mut frame, now);
    if frame.data == black(W, H).data {
        return Some("pointer + halo drew nothing".into());
    }
    if pixel(&frame, W / 2 + 1, H / 2 + 4) == [0, 0, 0] {
        return Some("no pointer where the cursor is".into());
    }
    pointer.click(now);
    if !pointer.has_content(now) {
        return Some("ripple not live at t=0".into());
    }

    let after = now + (overlay::RIPPLE_MS + 50) * MS;
    let (mut ripple, mut frame) = (Pointer::new(style(false, true, false)), black(W, H));
    ripple.feed(at_centre(0, None));
    ripple.click(now);
    if ripple.has_content(after) {
        return Some("ripple outlived its lifetime".into());
    }
    ripple.paint(&mut frame, after);
    if frame.data != black(W, H).data {
        return Some("expired ripple still painted".into());
    }

    let (mut sprite, mut frame) = (Pointer::new(style(false, false, true)), black(W, H));
    sprite.feed(at_centre(1, Some((Sprite { width: 4, height: 4, data: vec![128; 64] }, [0, 0]))));
    sprite.paint(&mut frame, now);
    let red = pixel(&frame, W / 2, H / 2)[2];
    (red < 110).then(|| format!("cursor alpha double-premultiplied: {red}, want ~128"))
}

#[cfg(target_os = "linux")]
fn input_available() -> bool {
    unisic_record::input::available()
}

#[cfg(target_os = "linux")]
fn cursor_metadata() -> bool {
    unisic_record::portal::cursor_metadata()
}

// Off Linux the recorder has no portal and no evdev reader, and the settings offer no fix.
#[cfg(not(target_os = "linux"))]
fn input_available() -> bool {
    unisic_shell::dialogs::input_readable()
}

#[cfg(not(target_os = "linux"))]
fn cursor_metadata() -> bool {
    false
}

/// cursorOverlayCheck.
pub fn cursor_overlay() -> String {
    if let Some(fail) = pointer_paint_fail() {
        return format!("FAIL ({fail})");
    }
    let metadata = if cursor_metadata() { "yes" } else { "NO - would fall back to embedded" };
    let clicks = if input_available() { "yes" } else { "no (needs the input group)" };
    format!("PASS (portal metadata cursor: {metadata}, clicks: {clicks})")
}

/// A recording step: the whole screen for 3 s from the moment it records, then stopped
/// and encoded. The waits are capped so a run cannot hang on a dialog nobody answers.
pub fn recording(gif: bool, cx: &mut App) -> Task<String> {
    let label = if gif { "recording" } else { "video recording" };
    if !page_record::available(cx) {
        return Task::ready("SKIP".into());
    }
    let ended = Rc::new(RefCell::new(None));
    page_record::record_screen_then(gif, cx, {
        let ended = ended.clone();
        move |result, _| *ended.borrow_mut() = Some(result)
    });
    cx.spawn(async move |cx| {
        let (started, mut live, mut stopped) = (Instant::now(), None::<Instant>, false);
        let result = loop {
            if let Some(result) = ended.borrow_mut().take() {
                break match result {
                    Ok(Some(file)) => format!("PASS ({})", file.display()),
                    Ok(None) => "FAIL (cancelled)".into(),
                    Err(e) => format!("FAIL ({e})"),
                };
            }
            let recording = cx.update(|cx| page_record::session::status(cx)).is_some_and(|s| s.phase == Phase::Recording);
            if recording && live.is_none() {
                live = Some(Instant::now());
            }
            if !stopped && live.is_some_and(|t| t.elapsed() >= Duration::from_secs(3)) {
                cx.update(page_record::session::stop);
                stopped = true;
            }
            if live.is_none() && started.elapsed() > Duration::from_secs(30) {
                break "FAIL (did not start in 30 s)".into();
            }
            if live.is_some_and(|t| t.elapsed() > Duration::from_secs(90)) {
                cx.update(page_record::session::stop);
                break "FAIL (did not finish in 90 s)".into();
            }
            pause(cx, 100).await;
        };
        format!("…\n  {label}: {result}")
    })
}

/// recordPageModeCheck: the Record page's GIF or video choice round-trips.
pub fn record_page_mode(cx: &mut App) -> String {
    use unisic_kit::settings::{int, set};
    let was = int(cx, "recordPageMode");
    set(cx, "recordPageMode", 1);
    let gif = int(cx, "recordPageMode") == 1;
    set(cx, "recordPageMode", 0);
    let video = int(cx, "recordPageMode") == 0;
    set(cx, "recordPageMode", was);
    if !gif || !video || int(cx, "recordPageMode") != was {
        return "FAIL (the mode does not persist)".into();
    }
    format!("PASS (mode round-trips; currently {})", if was == 1 { "GIF" } else { "video" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_probes_pass() {
        assert_eq!(keystroke_badge(), "PASS (chord, ×N, paint, expiry)");
        assert_eq!(pointer_paint_fail(), None);
    }

    #[test]
    fn art_result_names_the_picture_or_the_failure() {
        assert_eq!(art_result(Err("HTTP 401".into())), "FAIL (HTTP 401)");
        assert_eq!(art_result(Ok(None)), "FAIL (no picture)");
        let file = scratch("art.png");
        super::super::dev_image().save(&file).unwrap();
        assert_eq!(art_result(Ok(Some(file.clone()))), format!("PASS ({}, 640x400)", file.file_name().unwrap().to_string_lossy()));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn named_passes_only_the_recorder_s_three_tracks_in_order() {
        assert_eq!(named(&TITLES.map(String::from)), "PASS (Mix + System audio + Microphone)");
        assert_eq!(named(&["Mix".to_owned()]), "FAIL (Mix)");
        assert_eq!(named(&[]), "FAIL (no tracks)");
    }
}
