// The one recording of the app: picks the source, starts unisic_record on it, shows the
// frame around a region and reports the end. The Record page, the CLI and (later) the
// global hotkeys and the tray all go through start, stop and toggle_pause here.

use crate::border::{self, Mode};
use gpui::{AnyWindowHandle, App, AppContext, AsyncApp, Entity, Global};
use page_capture::{after::Capture, region};
use page_settings::previews::Tone;
use std::{path::PathBuf, sync::Arc, time::Duration};
use unisic_capture::{Image, Monitor};
use unisic_history::Entry;
use unisic_i18n::{arg, tr};
use unisic_kit::settings;
use unisic_record::{
    audio::Audio,
    Finished, Options, Output, Phase, Recorder,
    source::{self, Backend, Target},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Screen,
    Region,
    Window,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub kind: Kind,
    pub output: Output,
    pub options: Options,
    /// None: a dated name in the captures folder.
    pub path: Option<PathBuf>,
    pub backend: Backend,
    /// Region only: this rectangle (logical desktop layout) instead of asking the user.
    pub area: Option<[i32; 4]>,
    /// Screen only: the monitor's name; None is the first one.
    pub screen: Option<String>,
}

/// What a recording ended with: the file, None when it was cancelled.
pub type Ended = Result<Option<Finished>, String>;

#[derive(Default)]
pub struct Session {
    /// From the click until the recorder runs: picking the region, opening the source.
    preparing: bool,
    recorder: Option<Recorder>,
    output: Option<Output>,
    /// The number the countdown shows; 0 when none runs.
    countdown: u32,
    /// Which `start` this state belongs to.
    run: u64,
}

impl Session {
    /// Clears what the recording `run` left, but not the state of one started since: the
    /// recorder is gone, so `status` says idle, while `run` still waits for its file.
    fn end(&mut self, run: u64) -> bool {
        let own = self.run == run;
        if own {
            *self = Session { run, ..Session::default() };
        }
        own
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub phase: Phase,
    pub elapsed: Duration,
    pub output: Output,
}

/// The capture history the pages show; a finished recording is put in front of it.
struct History(Entity<Vec<unisic_history::Entry>>);

impl Global for History {}

/// Names the list a finished recording is added to (the file's entry in the history on
/// disk is written either way). The app calls this once at start.
pub fn set_history(history: Entity<Vec<unisic_history::Entry>>, cx: &mut App) {
    cx.set_global(History(history));
}

/// AppContext::onRecordingFinished: a poster frame, then the entry in the history.
/// `origin` as in the history's entry: "replay" for a saved clip, else empty.
/// `poster_at`: the second the poster is taken from.
pub(crate) async fn remember_file(file: PathBuf, kind: &'static str, origin: &'static str, poster_at: f64, cx: &mut AsyncApp) -> (Entry, Option<Image>) {
    let (entry, poster) = cx
        .background_spawn(async move {
            let poster = unisic_record::poster(&file, poster_at);
            (unisic_history::record_recording(&file, kind, origin, poster.as_ref()), poster)
        })
        .await;
    cx.update(|cx| {
        // The encode may have taken a while: this says the file is ready.
        unisic_shell::sound::recording(cx);
        if let Some(history) = cx.try_global::<History>().map(|h| h.0.clone()) {
            history.update(cx, |list, cx| {
                list.insert(0, entry.clone());
                unisic_history::cap(list);
                cx.notify();
            });
        }
    });
    (entry, poster)
}

/// The same plus finishRecordingEntry, for any finished file of ours in the app: a
/// recording, a clip, a kept session or a trimmed copy.
pub(crate) async fn finished(file: PathBuf, kind: &'static str, origin: &'static str, poster_at: f64, cx: &mut AsyncApp) {
    let (entry, poster) = remember_file(file, kind, origin, poster_at, cx).await;
    let inhibited = cx.background_spawn(async { unisic_shell::notify::inhibited() }).await;
    cx.update(|cx| after(entry, poster, origin, inhibited, cx));
}

/// A kept session is up to an hour of everything on screen: only ever sent by hand.
fn uploads(origin: &str, upload_after_capture: bool, clip_upload: bool) -> bool {
    (upload_after_capture && origin != "session") || (origin == "replay" && clip_upload)
}

/// HistoryStore::categoryOfFile as the trim window files its cut: a cut of a clip or a
/// session stays a clip instead of turning into a plain video.
pub(crate) fn cut_origin(source: &std::path::Path, entries: &[Entry]) -> &'static str {
    match entries.iter().find(|e| e.file == source).map(Entry::category) {
        Some("replay" | "session") => "clip",
        _ => "",
    }
}

/// The entries the app shows, for `cut_origin`.
pub(crate) fn with_history<T>(cx: &App, f: impl FnOnce(&[Entry]) -> T) -> T {
    f(cx.try_global::<History>().map(|h| h.0.read(cx).as_slice()).unwrap_or_default())
}

// The finish sound (playRecordingSound) is in remember_file.
fn after(entry: Entry, poster: Option<Image>, origin: &str, inhibited: bool, cx: &mut App) {
    let file = entry.file.clone();
    unisic_kit::feedback::show_toast(cx, arg(tr("Saved %1"), &[&file.display()]), false);
    let options = page_capture::options(cx);
    if options.copy {
        let path = file.clone();
        let copy = cx.background_spawn(async move { unisic_after::clipboard::copy_file(&path).map_err(|_| path) });
        cx.spawn(async move |cx| {
            if let Err(path) = copy.await {
                // No backend of ours here: the path, which is what a text field gets anyway.
                cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.to_string_lossy().into_owned())));
            }
        })
        .detach();
    }
    page_capture::action::run(Some(&file), None, cx);
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match origin {
        "replay" => {
            crate::osd::show(tr("Clip saved"), &name, Tone::Ok, 3500, cx);
            if settings::flag(cx, "clipOpenReplay") {
                crate::trim::open(file.clone(), cx, |e, cx| unisic_kit::feedback::show_toast(cx, e, false));
            }
        }
        "session" => crate::osd::show(tr("Session saved"), &name, Tone::Ok, 3500, cx),
        _ => {}
    }
    if uploads(origin, options.upload, settings::flag(cx, "clipUpload")) {
        // finishRecordingEntry: a recording's own upload may send its file to the trash too.
        page_capture::upload::start(page_capture::upload::Send { trash: true, ..page_capture::upload::Send::file(&file) }, cx);
    }
    if let Some(history) = cx.try_global::<History>().map(|h| h.0.clone()) {
        // The poster stands for the recording; without one the card shows a blank thumbnail.
        let image = Arc::new(poster.unwrap_or_else(|| Image::new(1, 1)));
        let capture = Capture { image, file: Some(file), entry: Some(entry), name: String::new() };
        page_capture::after::present(capture, history, &options, inhibited, None, cx);
    }
}

struct Handle(Entity<Session>);

impl Global for Handle {}

/// devTestFreezeRecorder: whether a live recording's encoder was frozen.
pub fn freeze_encoder(cx: &mut App) -> bool {
    session(cx).read(cx).recorder.as_ref().is_some_and(Recorder::freeze_encoder)
}

/// The session's entity, to observe; it notifies on every change of `status`.
pub fn session(cx: &mut App) -> Entity<Session> {
    if let Some(handle) = cx.try_global::<Handle>() {
        return handle.0.clone();
    }
    let session = cx.new(|_| Session::default());
    cx.set_global(Handle(session.clone()));
    session
}

/// None when nothing is being recorded or prepared.
pub fn status(cx: &mut App) -> Option<Status> {
    let session = session(cx);
    let s = session.read(cx);
    match (&s.recorder, s.output) {
        (Some(recorder), Some(output)) => Some(Status { phase: recorder.phase(), elapsed: recorder.elapsed(), output }),
        (None, Some(output)) if s.preparing => Some(Status { phase: Phase::Starting, elapsed: Duration::ZERO, output }),
        _ => None,
    }
}

/// Whether the recording leaves the app's own windows out. Windows leaves the frame's out
/// of every capture (border::open).
pub(crate) fn hides_own_windows(cx: &mut App) -> bool {
    cfg!(windows) || session(cx).read(cx).recorder.as_ref().and_then(Recorder::hides_own_windows) == Some(true)
}

/// The seconds left before the recording begins; 0 when no countdown runs.
pub fn countdown(cx: &mut App) -> u32 {
    session(cx).read(cx).countdown
}

/// The number the frame shows, for a countdown with no recording behind it.
pub(crate) fn set_countdown(left: u32, cx: &mut App) {
    session(cx).update(cx, |s, cx| {
        s.countdown = left;
        cx.notify();
    });
}

/// Ends the running recording; its file is then encoded and `start`'s callback gets it.
pub fn stop(cx: &mut App) {
    if let Some(recorder) = &session(cx).read(cx).recorder {
        recorder.stop();
    }
}

pub fn toggle_pause(cx: &mut App) {
    let session = session(cx);
    if let Some(recorder) = &session.read(cx).recorder {
        recorder.set_paused(!recorder.paused());
    }
    session.update(cx, |_, cx| cx.notify());
}

/// Starts a recording; `done` is called once when it ended. `owner` is the main window
/// when it is to step aside: it is off the screen while the region is picked and from
/// the first frame until the recording stops, as the original's capture isolation.
pub fn start(request: Request, owner: Option<AnyWindowHandle>, cx: &mut App, done: impl FnOnce(Ended, &mut App) + 'static) {
    let session = session(cx);
    if status(cx).is_some() {
        return done(Err(tr("a recording is already running").into()), cx);
    }
    // OverlayController::pickRegion: never over the overlay of a capture under way.
    if request.kind != Kind::Screen && page_capture::in_flight(cx) {
        return done(Ok(None), cx);
    }
    let id = session.update(cx, |s, cx| {
        (s.preparing, s.output, s.run) = (true, Some(request.output), s.run + 1);
        cx.notify();
        s.run
    });
    cx.spawn(async move |cx| {
        let ended = run(request, owner, &session, cx).await;
        // A newer recording has the main window aside for itself.
        if session.read_with(cx, |s, _| s.run == id) {
            hide(owner, false, cx);
        }
        cx.update(|cx| {
            session.update(cx, |s, cx| {
                if s.end(id) {
                    cx.notify();
                }
            });
            done(ended, cx)
        });
    })
    .detach();
}

/// Waits out one second of the countdown; false as soon as the recorder is `armed` no more.
async fn second(mut armed: impl FnMut(&mut AsyncApp) -> bool, cx: &mut AsyncApp) -> bool {
    for _ in 0..10 {
        cx.background_executor().timer(Duration::from_millis(100)).await;
        if !armed(cx) {
            return false;
        }
    }
    true
}

fn hide(owner: Option<AnyWindowHandle>, on: bool, cx: &mut AsyncApp) {
    if owner.is_some() {
        cx.update(|cx| page_capture::set_aside(on, cx));
    }
}

/// The whole of `monitor`.
fn screen_place(monitor: &Monitor) -> region::Place {
    region::Place { screen: monitor.name.clone(), geometry: monitor.geometry, rect: monitor.geometry, scale: scale_of(monitor) }
}

/// The recorded area on every one of `screens` it reaches onto, the picked one first. A
/// pixel over the edge is a fractional scale's rounding, not another screen.
fn reach(picked: region::Place, screens: &[region::Place]) -> Vec<region::Place> {
    let [x, y, w, h] = picked.rect;
    let on = |s: &&region::Place| {
        let [sx, sy, sw, sh] = s.geometry;
        s.geometry != picked.geometry && (x + w).min(sx + sw) - x.max(sx) > 1 && (y + h).min(sy + sh) - y.max(sy) > 1
    };
    let others: Vec<_> = screens.iter().filter(on).map(|s| region::Place { rect: picked.rect, ..s.clone() }).collect();
    std::iter::once(picked).chain(others).collect()
}

/// What to record for an area on `places`, as [`reach`] gives them.
fn area_target(places: &[region::Place], screens: &[region::Place]) -> Option<Target> {
    let first = places.first()?;
    let (screen, scale) = places.iter().fold((first.geometry, first.scale), |([x, y, w, h], scale), p| {
        let [px, py, pw, ph] = p.geometry;
        let (left, top) = (x.min(px), y.min(py));
        ([left, top, (x + w).max(px + pw) - left, (y + h).max(py + ph) - top], scale.max(p.scale))
    });
    Some(Target::Area { rect: first.rect, screen, scale, name: first.screen.clone(), monitors: screens.iter().map(|s| s.geometry).collect() })
}

/// The monitor `rect` starts on, else the first.
fn monitor_of(monitors: &[Monitor], rect: [i32; 4]) -> Option<&Monitor> {
    let holds = |m: &&Monitor| {
        let [x, y, w, h] = m.geometry;
        (x..x + w).contains(&rect[0]) && (y..y + h).contains(&rect[1])
    };
    monitors.iter().find(holds).or(monitors.first())
}

/// The screens, the one under the pointer first (QGuiApplication::screenAt(QCursor::pos())).
/// An X11 session asks the X server, where the screenshot backends may have no way in.
pub(crate) fn screens() -> Result<Vec<Monitor>, String> {
    #[cfg(target_os = "linux")]
    if unisic_record::x11::session() {
        // Root pixels at scale 1; scale_of reads the image's width only.
        let monitor = |(name, geometry): (String, [i32; 4])| Monitor { name, geometry, image: Image::new(geometry[2] as u32, 1) };
        return Ok(unisic_record::x11::monitors(None)?.into_iter().map(monitor).collect());
    }
    let mut monitors = unisic_capture::capture_monitors(Default::default()).map_err(|e| e.to_string())?;
    pointer_first(&mut monitors, unisic_capture::pointer_screen().map(|(name, ..)| name).as_deref());
    Ok(monitors)
}

/// The screen under the pointer, for a countdown that has no screen of its own.
fn pointer_place() -> Option<region::Place> {
    #[cfg(target_os = "linux")]
    if unisic_record::x11::session() {
        let (screen, geometry) = unisic_record::x11::monitors(None).ok()?.into_iter().next()?;
        return Some(region::Place { screen, geometry, rect: geometry, scale: 1. });
    }
    let (screen, geometry, scale) = unisic_capture::pointer_screen()?;
    Some(region::Place { screen, geometry, rect: geometry, scale: scale.into() })
}

/// The monitor named `name` to the front, the others in their order.
fn pointer_first(monitors: &mut [Monitor], name: Option<&str>) {
    if let Some(i) = name.and_then(|name| monitors.iter().position(|m| m.name == name)) {
        monitors[..=i].rotate_right(1);
    }
}

fn scale_of(monitor: &Monitor) -> f64 {
    monitor.image.width() as f64 / monitor.geometry[2].max(1) as f64
}

/// The sound switches that went from `asked` to `now` while the area was picked (the
/// overlay's chips) count for this recording; one left alone keeps the request's (`--audio`).
fn switched(audio: &mut Audio, asked: &Audio, now: &Audio) {
    if asked.system != now.system {
        audio.system = now.system;
    }
    if asked.microphone != now.microphone {
        audio.microphone = now.microphone;
    }
}

async fn run(request: Request, owner: Option<AnyWindowHandle>, session: &Entity<Session>, cx: &mut AsyncApp) -> Ended {
    let Request { kind, output, mut options, path, backend, area, screen } = request;
    let asked = cx.update(|cx| crate::options(cx).audio);
    // Where the frame shows: a place for every screen the area is on.
    let mut places = Vec::new();
    // Where the countdown of a screen or window recording shows: that screen, else the first.
    let mut whole = None;
    let target = match kind {
        // macOS has no window picker of its own: the overlay picks one. A clicked window is
        // recorded by itself; W there, or a drawn rectangle, records that area of the screen.
        #[cfg(target_os = "macos")]
        Kind::Window if dev_window_pids().is_empty() => {
            let Some((picked, window, screens)) = pick_area(output, true, owner, cx).await? else { return Ok(None) };
            let target = match window {
                Some(at) => Some(Target::Window { of: Vec::new(), skip: Some(std::process::id()), at: Some(at) }),
                None => area_target(&picked, &screens),
            };
            places = picked;
            target.ok_or_else(|| tr("No screen is available to record"))?
        }
        // AppContext::startVideoWindow: the user picks it; the dev hook names its process instead.
        #[cfg(not(windows))]
        Kind::Window => match dev_window_pids() {
            pids if pids.is_empty() => Target::Picked,
            of => Target::Window { of, skip: Some(std::process::id()), at: None },
        },
        // On Windows the window in front is not picked: the window itself is recorded
        // (Windows.Graphics.Capture), with the frame around its place.
        #[cfg(windows)]
        Kind::Window => {
            let of = dev_window_pids();
            let pids = of.clone();
            let Ok((name, geometry, rect)) = cx.background_spawn(async move { unisic_capture::window_area(&pids) }).await else {
                cx.update(|cx| unisic_kit::feedback::show_toast(cx, tr("No window to record. Click the window first, then start the recording."), true));
                return Ok(None);
            };
            places = vec![region::Place { screen: name, geometry, rect, scale: 1. }];
            Target::Window { of, skip: Some(std::process::id()), at: None }
        }
        Kind::Screen => {
            let monitors = cx.background_spawn(async { screens() }).await?;
            let monitor = match &screen {
                Some(name) => monitors.iter().find(|m| &m.name == name).ok_or_else(|| format!("no screen named {name}"))?,
                None => monitors.first().ok_or_else(|| tr("No screen is available to record"))?,
            };
            whole = Some(screen_place(monitor));
            let all = monitors.iter().map(|m| m.geometry).collect();
            Target::Area { rect: monitor.geometry, screen: monitor.geometry, scale: scale_of(monitor), name: monitor.name.clone(), monitors: all }
        }
        Kind::Region => {
            let all;
            (places, all) = match area {
                Some(rect) => {
                    let (monitors, spans) = cx.background_spawn(async { (screens(), source::spans()) }).await;
                    let monitors = monitors?;
                    let monitor = monitor_of(&monitors, rect).ok_or_else(|| tr("No screen is available to record"))?;
                    let picked = region::Place { rect, ..screen_place(monitor) };
                    let screens: Vec<_> = monitors.iter().map(screen_place).collect();
                    (if spans { reach(picked, &screens) } else { vec![picked] }, screens)
                }
                None => match pick_area(output, false, owner, cx).await? {
                    Some((picked, _, screens)) => (picked, screens),
                    None => return Ok(None),
                },
            };
            area_target(&places, &all).ok_or_else(|| tr("No screen is available to record"))?
        }
    };
    cx.update(|cx| {
        switched(&mut options.audio, &asked, &crate::options(cx).audio);
        if output != Output::Gif {
            crate::warn_silent_mic(&options.audio, cx);
        }
    });
    let videos = cx.update(|cx| {
        use unisic_kit::settings::{flag, text};
        let month = jiff::Zoned::now().strftime("%Y-%m").to_string();
        folder(&text(cx, "videoSaveDirectory"), flag(cx, "dateSubfolders").then_some(&month))
    });
    let path = match path {
        Some(path) => path,
        None => unisic_record::default_path(output, videos)?,
    };
    let (cursor, fps, countdown) = (options.pointer(), options.fps(output), options.countdown_secs.min(10));
    let cue = cx.update(|cx| unisic_shell::sound::has_start_cue(cx));
    let options = Options { hold: cue, ..options };
    let recorder = Recorder::start(move || source::open(&target, backend, cursor, fps), output, path, options);
    session.update(cx, |s, cx| {
        (s.preparing, s.recorder) = (false, Some(recorder));
        cx.notify();
    });
    let open = async |place: region::Place, mode, reference, cx: &mut AsyncApp| {
        border::open(place, mode, reference, session.clone(), cx).await.inspect_err(|e| eprintln!("unisic-gpui: recording frame: {e}")).ok()
    };
    // The frame around an area, a window on every screen it is on; the first has the badge.
    let surround = async |places: &[region::Place], cx: &mut AsyncApp| {
        let mut frame = Vec::new();
        for (i, place) in places.iter().enumerate() {
            frame.extend(open(place.clone(), if i == 0 { Mode::Frame } else { Mode::Part }, None, cx).await);
        }
        // A helper's frame is no window of ours: KWin's frames hold it already.
        if frame.iter().any(border::Frame::own) {
            cx.update(|cx| crate::replay::set_frame(places.to_vec(), cx));
        }
        frame
    };
    let phase = |cx: &mut AsyncApp| cx.update(|cx| status(cx)).map(|s| s.phase);
    let mut frame = Vec::new();
    if countdown > 0 || cue {
        // The source first (a portal's share dialog), then the countdown and the start cue: startRecorderCountdown.
        while phase(cx) == Some(Phase::Starting) {
            cx.background_executor().timer(Duration::from_millis(30)).await;
        }
        if phase(cx) == Some(Phase::Armed) {
            let set = |n, cx: &mut AsyncApp| {
                session.update(cx, |s, cx| {
                    s.countdown = n;
                    cx.notify();
                })
            };
            set(countdown, cx);
            // A region counts down inside its frame; a screen or window has none, so the
            // number alone shows in the middle of the screen and goes before the first frame.
            let (over, shown) = match whole.clone() {
                // Only the start cue to wait for: no number to show anywhere.
                _ if countdown == 0 => (None, true),
                _ if !places.is_empty() => {
                    frame = surround(&places, cx).await;
                    (None, !frame.is_empty())
                }
                whole => {
                    // A window's place is unknown on Wayland: the disc shows on the screen under
                    // the pointer, sized to the window's stream.
                    let (whole, reference) = match whole {
                        Some(whole) => (Some(whole), None),
                        None => {
                            let whole = cx.background_spawn(async { pointer_place() }).await.or_else(|| {
                                let b = cx.update(|cx| cx.primary_display().map(|d| d.bounds()))?;
                                let geometry = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(|v| f32::from(v) as i32);
                                Some(region::Place { screen: String::new(), geometry, rect: geometry, scale: 1. })
                            });
                            let size = session.update(cx, |s, _| s.recorder.as_ref().and_then(Recorder::size));
                            let reference = whole.as_ref().zip(size).map(|(whole, (w, h))| [w, h].map(|v| (v as f64 / whole.scale).round() as f32));
                            (whole, reference)
                        }
                    };
                    let over = match whole {
                        Some(whole) => open(whole, Mode::Countdown, reference, cx).await,
                        None => None,
                    };
                    let shown = over.is_some();
                    (over, shown)
                }
            };
            // No overlay could open: toasts count down instead, as the original.
            let say = |left: u32, cx: &mut AsyncApp| {
                if !shown {
                    cx.update(|cx| unisic_kit::feedback::show_toast(cx, arg(tr("Recording in %1…"), &[&left]), false));
                }
            };
            say(countdown, cx);
            for left in (0..countdown).rev() {
                if !second(|cx| phase(cx) == Some(Phase::Armed), cx).await {
                    break;
                }
                set(left, cx);
                if left > 0 {
                    say(left, cx);
                }
            }
            if let Some(over) = over {
                over.remove(cx);
            }
            set(0, cx);
            // Canceled in the countdown: nothing starts.
            if phase(cx) == Some(Phase::Armed) {
                hide(owner, true, cx);
                // The compositor has to show a frame without the number before the first one is
                // taken, and the start cue has to end before it, or a recording of the system's
                // sound would have it.
                let tail = if cue { cx.update(|cx| unisic_shell::sound::record_start(cx)) } else { Duration::from_millis(150) };
                cx.background_executor().timer(tail).await;
                session.update(cx, |s, _| s.recorder.iter().for_each(Recorder::commit));
            }
        }
    }
    if phase(cx) != Some(Phase::Done) {
        // Not at the trigger: the countdown may show as a toast inside that window.
        hide(owner, true, cx);
        if frame.is_empty() {
            frame = surround(&places, cx).await;
        }
    }
    // A whole screen gets the badge alone, once the source says its frames leave the badge out.
    let mut badge = whole;
    // `save` keeps the header's Saving pill up until `finish` below has written the file.
    let (mut seen, mut save) = (None, None);
    loop {
        cx.background_executor().timer(Duration::from_millis(100)).await;
        let now = cx.update(|cx| status(cx));
        if now.is_none_or(|s| s.phase == Phase::Done) {
            break;
        }
        if badge.is_some() && now.is_some_and(|s| matches!(s.phase, Phase::Recording | Phase::Paused)) {
            if let (Some(whole), true) = (badge.take(), cx.update(hides_own_windows)) {
                frame.extend(open(whole, Mode::Badge, None, cx).await);
            }
        }
        let problems = session.update(cx, |s, _| s.recorder.as_ref().map(Recorder::take_problems));
        problems.into_iter().flatten().for_each(|text| cx.update(|cx| unisic_kit::feedback::show_toast(cx, text, true)));
        // The elapsed time shows whole seconds, so that is how often anything redraws.
        let shown = now.map(|s| (s.phase, s.elapsed.as_secs()));
        // An encode shorter than a poll goes unsaid; "Saved" follows it at once anyway.
        if shown.is_some_and(|(p, _)| p == Phase::Encoding) && seen.is_none_or(|(p, _)| p != Phase::Encoding) {
            hide(owner, false, cx);
            // Nothing is recorded any more: the frame and its badge go, the toast and then the
            // notification say how the file is coming along.
            close(&mut frame, cx);
            cx.update(|cx| unisic_kit::feedback::show_toast(cx, tr("Encoding…"), false));
            save.get_or_insert_with(crate::saves::Save::begin);
        }
        if shown != seen {
            seen = shown;
            session.update(cx, |_, cx| cx.notify());
        }
    }
    close(&mut frame, cx);
    let recorder = session.update(cx, |s, _| s.recorder.take());
    match recorder {
        // Joining a thread that has said it is done; still off the UI thread.
        Some(recorder) => cx.background_spawn(async move { recorder.finish() }).await,
        None => Ok(None),
    }
}

/// Takes the recording's frame off every screen.
fn close(frame: &mut Vec<border::Frame>, cx: &mut AsyncApp) {
    if !frame.is_empty() {
        frame.drain(..).for_each(|part| part.remove(cx));
        cx.update(|cx| crate::replay::set_frame(Vec::new(), cx));
    }
}

/// GifRecorder::start: a GIF or a video into videoSaveDirectory (the captures' folder
/// when that is empty), in a yyyy-MM folder of it when dateSubfolders is on.
fn folder(videos: &str, month: Option<&String>) -> Option<PathBuf> {
    let dir = Some(PathBuf::from(videos)).filter(|_| !videos.is_empty()).or_else(unisic_capture::default_folder)?;
    Some(match month {
        Some(m) => dir.join(m),
        None => dir,
    })
}

/// The region overlays over the frozen screens, with the windows a click picks when
/// `windows`: the area on each screen it is on, the frame of the window a click picked, and
/// every screen; None when cancelled.
async fn pick_area(output: Output, windows: bool, owner: Option<AnyWindowHandle>, cx: &mut AsyncApp) -> Result<Option<(Vec<region::Place>, Option<[i32; 4]>, Vec<region::Place>)>, String> {
    // A capture may have begun since the start.
    if cx.update(page_capture::in_flight) {
        return Ok(None);
    }
    cx.update(|cx| page_capture::set_in_flight(true, cx));
    hide(owner, true, cx);
    // kSelfHideSettleMs: let the compositor show a frame without us.
    cx.background_executor().timer(Duration::from_millis(180)).await;
    let (frozen, windows, spans) = cx.background_spawn(async move { (region::freeze(Default::default()), if windows { listed_windows() } else { Vec::new() }, source::spans()) }).await;
    let (tx, rx) = futures_channel();
    let screens: Vec<_> = frozen.iter().flatten().map(screen_place).collect();
    let purpose = if matches!(output, Output::Gif) { region::Purpose::Gif } else { region::Purpose::Video };
    match frozen {
        Ok(monitors) => cx.update(|cx| region::pick(purpose, spans, monitors, windows, owner.map(|o| o.window_id()), cx, move |p, _| tx(p))),
        Err(e) => tx(Err(e.to_string())),
    }
    let picked = rx.await;
    cx.update(|cx| page_capture::set_in_flight(false, cx));
    hide(owner, false, cx);
    Ok(picked?.map(|(place, window)| (if spans { reach(place, &screens) } else { vec![place] }, window, screens)))
}

fn listed_windows() -> Vec<[i32; 4]> {
    #[cfg(target_os = "macos")]
    return unisic_capture::windows();
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

/// UNISIC_GPUI_RECORD_WINDOW_PID=<pid>: the Window source records that process's biggest
/// window, not the active one, so a test can record a window of its own.
fn dev_window_pids() -> Vec<u32> {
    std::env::var("UNISIC_GPUI_RECORD_WINDOW_PID").ok().and_then(|v| v.trim().parse().ok()).into_iter().collect()
}

/// A one-value channel between a callback and a task, without a futures dependency.
fn futures_channel<T: 'static>() -> (impl FnOnce(T), impl Future<Output = T>) {
    use std::{cell::RefCell, rc::Rc, task::{Poll, Waker}};
    let slot = Rc::new(RefCell::new((None::<T>, None::<Waker>)));
    let theirs = slot.clone();
    let send = move |value| {
        let mut slot = theirs.borrow_mut();
        slot.0 = Some(value);
        if let Some(waker) = slot.1.take() {
            waker.wake();
        }
    };
    let receive = std::future::poll_fn(move |task| {
        let mut slot = slot.borrow_mut();
        match slot.0.take() {
            Some(value) => Poll::Ready(value),
            None => {
                slot.1 = Some(task.waker().clone());
                Poll::Pending
            }
        }
    });
    (send, receive)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_by_the_rect_origin() {
        let m = |name: &str, x| Monitor { name: name.into(), geometry: [x, 0, 2560, 1440], image: unisic_capture::Image::new(5120, 2880) };
        let monitors = [m("left", 0), m("right", 2560)];
        assert_eq!(monitor_of(&monitors, [2600, 10, 50, 50]).unwrap().name, "right");
        assert_eq!(monitor_of(&monitors, [2559, 1439, 50, 50]).unwrap().name, "left");
        assert_eq!(monitor_of(&monitors, [9000, 0, 1, 1]).unwrap().name, "left");
        assert_eq!(scale_of(&monitors[0]), 2.);
    }

    #[test]
    fn an_area_over_two_screens_has_a_place_on_each_and_one_target() {
        let screen = |name: &str, geometry: [i32; 4], scale| region::Place { screen: name.into(), geometry, rect: geometry, scale };
        let screens = [screen("A", [-1920, 357, 1920, 1080], 1.), screen("B", [0, 0, 2560, 1440], 1.5), screen("C", [2560, 0, 1920, 1080], 2.)];
        let on = |i: usize, rect| region::Place { rect, ..screens[i].clone() };
        let over = [-400, 600, 800, 300];
        let places = reach(on(1, over), &screens);
        assert_eq!(places, [on(1, over), on(0, over)], "the picked one first");
        let monitors = screens.iter().map(|s| s.geometry).collect::<Vec<_>>();
        let target = Target::Area { rect: over, screen: [-1920, 0, 4480, 1440], scale: 1.5, name: "B".into(), monitors: monitors.clone() };
        assert_eq!(area_target(&places, &screens), Some(target));

        // On one screen the target is that screen's, as before, also a rounding pixel past its edge.
        for rect in [[100, 100, 300, 200], [2261, 100, 300, 200], [0, 0, 2560, 1440]] {
            let places = reach(on(1, rect), &screens);
            assert_eq!(places, [on(1, rect)]);
            let target = Target::Area { rect, screen: screens[1].geometry, scale: 1.5, name: "B".into(), monitors: monitors.clone() };
            assert_eq!(area_target(&places, &screens), Some(target));
        }
        assert_eq!(area_target(&[], &screens), None);
    }

    #[gpui::test]
    fn a_sound_switch_turned_on_the_overlay_counts_for_the_recording(cx: &mut gpui::TestAppContext) {
        let _turn = crate::stamp::TURN.lock().unwrap();
        let file = std::env::temp_dir().join(format!("unisic-record-sound-{}.conf", std::process::id()));
        let _ = std::fs::remove_file(&file);
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(file.clone()));
            let mut audio = crate::options(cx).audio;
            let asked = audio.clone();
            assert!(audio.system && !audio.microphone, "the defaults");
            settings::toggle(cx, "recordSystemAudio");
            settings::toggle(cx, "recordMicrophone");
            let now = crate::options(cx).audio;
            switched(&mut audio, &asked, &now);
            assert!(!audio.system && audio.microphone);
            // --audio system with the switches left alone.
            let mut audio = Audio { system: true, ..Audio::default() };
            switched(&mut audio, &now, &now);
            assert!(audio.system && !audio.microphone);
        });
        let _ = std::fs::remove_file(&file);
    }

    #[gpui::test]
    async fn a_cancel_ends_the_countdown_within_its_second(cx: &mut gpui::TestAppContext) {
        let armed = std::rc::Rc::new(std::cell::Cell::new(true));
        let count = |cx: &mut gpui::TestAppContext| {
            let armed = armed.clone();
            cx.update(|cx| cx.spawn(async move |cx| second(|_| armed.get(), cx).await))
        };
        let whole = count(cx);
        cx.executor().advance_clock(Duration::from_millis(900));
        assert!(!whole.is_ready());
        cx.executor().advance_clock(Duration::from_millis(100));
        assert!(whole.await);
        let cut = count(cx);
        armed.set(false);
        cx.executor().advance_clock(Duration::from_millis(100));
        assert!(cut.is_ready() && !cut.await);
    }

    #[test]
    fn an_ended_recording_leaves_a_newer_ones_state() {
        let mut s = Session { preparing: true, output: Some(Output::Gif), run: 2, ..Session::default() };
        assert!(!s.end(1) && s.preparing && s.output.is_some());
        assert!(s.end(2) && !s.preparing && s.output.is_none() && s.run == 2);
    }

    #[test]
    fn the_screen_under_the_pointer_comes_first() {
        let m = |name: &str| Monitor { name: name.into(), geometry: [0, 0, 1, 1], image: unisic_capture::Image::new(1, 1) };
        let names = |monitors: &[Monitor]| monitors.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
        let mut monitors = [m("a"), m("b"), m("c")];
        pointer_first(&mut monitors, Some("c"));
        assert_eq!(names(&monitors), ["c", "a", "b"]);
        pointer_first(&mut monitors, Some("gone"));
        pointer_first(&mut monitors, None);
        assert_eq!(names(&monitors), ["c", "a", "b"]);
    }

    #[test]
    fn a_gif_goes_where_a_video_goes_in_its_month() {
        let month = "2026-12".to_string();
        assert_eq!(folder("/v", None), Some("/v".into()));
        assert_eq!(folder("/v", Some(&month)), Some("/v/2026-12".into()));
        assert_eq!(folder("", Some(&month)), unisic_capture::default_folder().map(|d| d.join("2026-12")));
    }

    #[test]
    fn what_follows_a_recording_matches_finish_recording_entry() {
        // uploadAfterCapture sends everything but a kept session; clipUpload only clips.
        assert!(uploads("", true, false) && uploads("clip", true, false) && uploads("replay", true, false));
        assert!(!uploads("session", true, true) && !uploads("", false, true) && !uploads("clip", false, true));
        assert!(uploads("replay", false, true) && !uploads("replay", false, false));
        let entry = |file: &str, origin: &str| Entry { origin: origin.into(), kind: "video".into(), ..Entry::new(file.as_ref(), &Image::new(1, 1)) };
        let entries = [entry("/v/a.mp4", ""), entry("/v/b.mp4", "replay"), entry("/v/c.mp4", "session"), entry("/v/Unisic_Replay_x.mp4", "")];
        // An entry holds its file made absolute, which on Windows adds the drive.
        let origin = |file: &str| cut_origin(&std::path::absolute(file).unwrap(), &entries);
        assert_eq!([origin("/v/a.mp4"), origin("/v/b.mp4"), origin("/v/c.mp4"), origin("/v/Unisic_Replay_x.mp4"), origin("/v/gone.mp4")], ["", "clip", "clip", "clip", ""]);
    }
}
