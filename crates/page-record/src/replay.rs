//! Instant replay: its own recorder beside the one of `session`, so a recording and the
//! ring can run together. The Record and Clips pages and (later) the hotkeys and the tray
//! all go through start, stop and save here. AppContext::startInstantReplay and friends.

use crate::{game, osd, session};
use gpui::{App, AppContext, Entity, Global};
use unisic_i18n::{arg, tr, trn};
use unisic_kit::{low_spec, settings, theme::*};
use unisic_shell::Action;
use page_capture::region::Place;
use page_settings::previews::{self, Tone};
use std::{path::{Path, PathBuf}, sync::Arc, time::Duration};
use unisic_record::{
    Output, Phase, Recorder,
    audio::Audio,
    events,
    marks::{self, MarkKind},
    overlay::OwnFrame,
    shrink::Limits,
    source::{self, Backend, Target},
    trim::{self, Clip, Export},
};

/// The lengths both pages offer, in seconds.
pub const LENGTHS: [u32; 9] = [10, 15, 30, 60, 120, 300, 600, 1800, 3600];

/// How far the clip of a mark reaches either way, in seconds.
const AROUND_MARK: f64 = 15.;

/// An automatic start that failed is tried again this often and at most so many times: at
/// login the screens, the portal or the encoder may not be ready yet.
const AUTO_RETRY: Duration = Duration::from_secs(5);
const AUTO_TRIES: u8 = 10;

pub struct Replay {
    recorder: Option<Arc<Recorder>>,
    starting: bool,
    saving: bool,
    /// What the running ring holds: the longest of Clip length and the clip hotkeys in
    /// use. A longer Clip length starts the ring again (`outdated`).
    ring_seconds: u32,
    /// Started by Settings::instantReplayAuto, not by the user: only such a ring is
    /// stopped when the game ends or the mode is switched off.
    auto: bool,
    /// The failed automatic starts since something asked for one.
    auto_tries: u8,
    /// Counts the stops, so a start still waiting for its window knows it was cancelled.
    stops: u64,
    /// The logical geometry of the screen the running ring records whole.
    screen: Option<[i32; 4]>,
    /// Where a recording's region frame shows, on each screen it is on: GifRecorder::setOwnFrame,
    /// kept across ring restarts.
    frame: Vec<Place>,
    /// The RING_KEYS values the running ring was started with.
    started_with: Vec<String>,
    /// The ring was stopped to start again with changed settings.
    restart: bool,
    /// Counts the settings changes, so only the last of a burst (a slider drag) restarts.
    changes: u64,
}

impl Replay {
    pub fn active(&self) -> bool {
        self.recorder.is_some() || self.starting
    }

    fn paint_frame(&self) {
        if let Some(recorder) = &self.recorder {
            recorder.set_own_frame(self.screen.and_then(|screen| self.frame.iter().find_map(|place| own_frame(place, screen))));
        }
    }

    /// Started by the game detector or at launch, not by the user.
    pub fn auto(&self) -> bool {
        self.auto
    }

    /// The ring is buffering (instantReplayActive): not while it still looks for its window.
    pub fn running(&self) -> bool {
        self.recorder.is_some()
    }

    /// What a clip saved now would hold: the running ring's length, capped by the setting.
    pub fn clip_seconds(&self, cx: &App) -> u32 {
        let seconds = seconds(cx);
        if self.ring_seconds > 0 { seconds.min(self.ring_seconds) } else { seconds }
    }

    /// The running ring is shorter than the length now chosen.
    pub fn length_pending(&self, cx: &App) -> bool {
        self.ring_seconds > 0 && seconds(cx) > self.ring_seconds
    }

    pub fn ring_seconds(&self) -> u32 {
        self.ring_seconds
    }
}

/// One mechanism for every sentence at the bottom of the window: the kit's toast.
fn show_toast(text: impl Into<String>, cx: &mut App) {
    unisic_kit::feedback::show_toast(cx, text.into(), false)
}

/// A problem: the log keeps it too.
fn show_error(text: impl Into<String>, cx: &mut App) {
    unisic_kit::feedback::show_toast(cx, text.into(), true)
}

/// AppContext::updateReplayDot: the corner dot follows the ring and its three settings.
pub fn update_dot(cx: &mut App) {
    let on = settings::flag(cx, "clipStatusDot") && replay(cx).read(cx).recorder.is_some();
    let look = on.then(|| (settings::text(cx, "clipStatusCorner"), previews::dot_color(&settings::text(cx, "clipStatusColor"))));
    osd::set_status_dot(look, cx);
}

/// Settings::instantReplaySeconds.
fn seconds(cx: &App) -> u32 {
    settings::int(cx, "instantReplaySeconds").clamp(10, 3600) as u32
}

/// The length of the clips the hotkey of `slot` saves.
pub(crate) fn slot_seconds(slot: u8, cx: &App) -> u32 {
    settings::int(cx, ["clipLength1", "clipLength2", "clipLength3", "clipLength4"][slot as usize]).clamp(10, 3600) as u32
}

/// The longest clip a clip hotkey in use asks for, 0 when none has keys.
fn slots_need(cx: &App) -> u32 {
    let used = (0..4).filter(|&n| Action::Clip(n).setting().is_some_and(|keys| !settings::text(cx, keys).is_empty()));
    used.map(|n| slot_seconds(n, cx)).max().unwrap_or(0)
}

/// How much the ring has to keep: the chosen Clip length, or a longer clip hotkey's.
fn ring_need(cx: &App) -> u32 {
    seconds(cx).max(slots_need(cx))
}

struct Handle(Entity<Replay>);

impl Global for Handle {}

/// The replay's entity, to observe; it notifies when the ring starts, stops or saves.
pub fn replay(cx: &mut App) -> Entity<Replay> {
    if let Some(handle) = cx.try_global::<Handle>() {
        return handle.0.clone();
    }
    let replay = cx.new(|_| Replay {
        recorder: None,
        starting: false,
        saving: false,
        ring_seconds: 0,
        auto: false,
        auto_tries: 0,
        stops: 0,
        screen: None,
        frame: Vec::new(),
        started_with: Vec::new(),
        restart: false,
        changes: 0,
    });
    cx.set_global(Handle(replay.clone()));
    replay
}

/// Whether this desktop can look a window up at all (KWin, Windows).
fn windows_known() -> bool {
    #[cfg(target_os = "linux")]
    return unisic_record::kwin_window::available();
    #[cfg(not(target_os = "linux"))]
    cfg!(windows)
}

fn window_exists(pids: &[u32]) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return unisic_record::kwin_window::query(pids, Some(std::process::id())).map(drop);
    #[cfg(windows)]
    return unisic_capture::window_area(pids).map(drop);
    #[cfg(not(any(target_os = "linux", windows)))]
    Err(format!("no window lookup for {} processes", pids.len()))
}

/// What the ring takes from the settings when it starts and cannot change while it runs.
const RING_KEYS: [&str; 13] = ["clipSystemAudio", "clipMicrophone", "clipSystemVolume", "clipMicrophoneVolume", "microphoneSource", "recordAppAudioApps", "separateAudioTracks", "clipKeystrokes", "clipSource", "replayShortSide", "videoQualityPercent", "videoCompression", "videoEncoder"];

fn ring_settings(cx: &App) -> Vec<String> {
    let mut all: Vec<String> = RING_KEYS.iter().map(|name| format!("{:?}", settings::get(cx).get(name))).collect();
    // As the ring uses it, so the mode for weaker computers applies to a running ring too.
    all.push(low_spec::effective(cx, "videoFps").to_string());
    // The pointer as the ring draws it: a halo color means nothing while there is no halo.
    let options = crate::options(cx);
    all.push(format!("{:?} {:?}", options.pointer(), options.drawn_pointer(true)));
    all.push(format!("{:?}", settings::flag(cx, "clipKeepSession").then(|| (session_folder(cx), settings::flag(cx, "clipAutoMarks")))));
    all
}

/// GifRecorder::clipDirectory: the clips' folder, else the videos', else the captures'.
pub(crate) fn clip_folder(cx: &App) -> Option<PathBuf> {
    first_folder(&["clipSaveDirectory", "videoSaveDirectory"], cx)
}

/// GifRecorder::sessionDirectory: the sessions' folder, else the clips'.
pub(crate) fn session_folder(cx: &App) -> Option<PathBuf> {
    first_folder(&["clipSessionDirectory", "clipSaveDirectory", "videoSaveDirectory"], cx)
}

pub fn first_folder(names: &[&str], cx: &App) -> Option<PathBuf> {
    names.iter().map(|name| settings::text(cx, name).trim().to_string()).find(|d| !d.is_empty()).map(PathBuf::from).or_else(unisic_capture::default_folder)
}

/// The running ring was started with other settings, or is too short for the clips now asked for.
/// Not one that is ending: it was stopped, and writing a kept session takes a while.
fn outdated(r: &Replay, cx: &App) -> bool {
    let ending = r.recorder.as_ref().is_some_and(|recorder| matches!(recorder.phase(), Phase::Encoding | Phase::Done));
    !ending && (ring_settings(cx) != r.started_with || ring_need(cx) > r.ring_seconds)
}

/// A setting the running ring was started with changed: the ring starts again with it once
/// the changes settle, so a switch or a volume applies at once instead of at the next start.
/// What the old ring held is not kept: its sound tracks differ from the new ring's.
pub fn settings_changed(cx: &mut App) {
    let replay = replay(cx);
    let r = replay.read(cx);
    if r.recorder.is_none() || r.restart || !outdated(r, cx) {
        return;
    }
    let change = replay.update(cx, |r, _| {
        r.changes += 1;
        r.changes
    });
    cx.spawn(async move |cx| {
        let known = cx.background_spawn(async { windows_known() }).await;
        loop {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let wait = cx.update(|cx| {
                let r = replay.read(cx);
                if r.changes != change || r.recorder.is_none() || r.restart || !outdated(r, cx) {
                    return false;
                }
                // Changed in this window, with the window in front recorded: the ring goes on
                // as it is until there is another one to start again on.
                if known && ours_in_front(cx) {
                    return true;
                }
                stop(cx);
                replay.update(cx, |r, _| r.restart = true);
                false
            });
            if !wait {
                break;
            }
        }
    })
    .detach();
}

/// Clips take the window in front, no game runs to take instead, and Unisic is in front.
fn ours_in_front(cx: &mut App) -> bool {
    waits_for_window(cx) && cx.active_window().is_some()
}

/// The ring records the window in front: it starts again only once that is not Unisic.
pub fn waits_for_window(cx: &mut App) -> bool {
    settings::text(cx, "clipSource") == "window" && dev_area().is_none() && game::current(cx).is_none_or(|g| g.pid == 0)
}

/// The user's start.
pub fn start(cx: &mut App) {
    begin(false, cx)
}

/// Settings::instantReplayAuto asks for the ring: nobody pressed anything.
pub fn start_auto(cx: &mut App) {
    replay(cx).update(cx, |r, _| r.auto_tries = 0);
    begin(true, cx)
}

fn no_window() -> &'static str {
    tr("No window to record: instant replay did not start")
}

/// The ring did not start, or ended in an error: says so, or for an automatic one tries again
/// in a moment. `stops` is from when it began, so a stop since then ends the tries.
fn failed(e: &str, stops: u64, cx: &mut App) {
    // Nothing to say about a start the user cancelled.
    if e.is_empty() || e == "cancelled" {
        return;
    }
    eprintln!("unisic: instant replay: {e}");
    let replay = replay(cx);
    let r = replay.read(cx);
    if !(r.auto && r.stops == stops && r.auto_tries < AUTO_TRIES && game::auto_wanted(cx)) {
        return show_error(if e == no_window() { e.into() } else { arg(tr("Instant replay failed: %1"), &[&e]) }, cx);
    }
    replay.update(cx, |r, _| r.auto_tries += 1);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(AUTO_RETRY).await;
        cx.update(|cx| {
            // Stopped, started by hand, switched off, or the game ended while waiting.
            let r = replay.read(cx);
            if r.auto && r.stops == stops && game::auto_wanted(cx) {
                begin(true, cx);
            }
        });
    })
    .detach();
}

/// The mode was switched off or the game ended: stops the ring it started, no other.
pub fn stop_auto(cx: &mut App) {
    if replay(cx).read(cx).auto {
        stop(cx);
    }
}

/// GifRecorder::setReplayGame for the running ring.
pub fn set_game(name: &str, cx: &mut App) {
    if let Some(recorder) = &replay(cx).read(cx).recorder {
        recorder.set_game(name);
    }
}

/// Starts the ring: on the first screen, or with Settings::clipSource "window" on the
/// game's window when a game runs, else the window in front. AppContext::startReplayRing.
fn begin(auto: bool, cx: &mut App) {
    let replay = replay(cx);
    if replay.read(cx).active() {
        return;
    }
    let window = settings::text(cx, "clipSource") == "window" && dev_area().is_none();
    let root = game::current(cx).map(|g| g.pid).filter(|pid| *pid > 0);
    // No game and Unisic itself in front (Start pressed in this window): the "window in
    // front" would be Unisic. Where windows can be looked up nothing widens to the screen:
    // that would put every unrelated window into the buffer.
    let ours = ours_in_front(cx);
    let started_with = ring_settings(cx);
    let stops = replay.update(cx, |r, cx| {
        (r.starting, r.auto) = (true, auto);
        cx.notify();
        r.stops
    });
    // The ring takes the recording settings, with the clips' own sound switches, volumes and keys.
    let mut options = crate::options(cx);
    // No countdown: the ring keeps what already happened. Its start cue stays.
    (options.countdown_secs, options.hold) = (0, unisic_shell::sound::has_start_cue(cx));
    let volume = |name| Some(settings::int(cx, name).max(0) as u32);
    options.audio = Audio {
        system: settings::flag(cx, "clipSystemAudio"),
        microphone: settings::flag(cx, "clipMicrophone"),
        system_volume: volume("clipSystemVolume"),
        mic_volume: volume("clipMicrophoneVolume"),
        ..options.audio
    };
    crate::warn_silent_mic(&options.audio, cx);
    options.keystrokes = settings::flag(cx, "clipKeystrokes");
    options.replay_secs = ring_need(cx);
    let short_side = settings::int(cx, "replayShortSide").max(0) as u32;
    let (keep_session, auto_marks) = (settings::flag(cx, "clipKeepSession"), settings::flag(cx, "clipAutoMarks"));
    let (clips, sessions) = (clip_folder(cx), session_folder(cx));
    let seconds = if keep_session { 3600 } else { options.replay_secs };
    cx.spawn(async move |cx| {
        let started = async {
            let monitors = cx.background_spawn(async { crate::session::screens() }).await?;
            let monitor = monitors.first().ok_or_else(|| tr("No screen is available to record"))?;
            let scale = monitor.image.width() as f64 / monitor.geometry[2].max(1) as f64;
            let (name, all) = (monitor.name.clone(), monitors.iter().map(|m| m.geometry).collect());
            let mut target = Target::Area { rect: dev_area().unwrap_or(monitor.geometry), screen: monitor.geometry, scale, name, monitors: all };
            if window && cx.background_spawn(async { windows_known() }).await {
                if ours {
                    return Err(no_window().into());
                }
                let pids = cx.background_spawn(async move { root.map(unisic_record::game::with_descendants).unwrap_or_default() }).await;
                let asked = pids.clone();
                if let Err(e) = cx.background_spawn(async move { window_exists(&asked) }).await {
                    eprintln!("unisic: instant replay: no window to record: {e}");
                    return Err(no_window().into());
                }
                target = Target::Window { of: pids, skip: Some(std::process::id()), at: None };
            }
            let clips = clips.ok_or("no pictures folder")?;
            let (cursor, fps) = (options.pointer(), options.fps(Output::Replay));
            let mut options = options;
            options.keep_session = sessions.filter(|_| keep_session);
            options.auto_marks = auto_marks;
            let screen = match &target {
                Target::Area { rect, screen, .. } if rect == screen => Some(*screen),
                _ => None,
            };
            // Only a picture that can be that wide asks for the encoder's limit, as asking
            // starts ffmpeg. A window can reach across all the screens.
            let widest = match &target {
                Target::Area { rect, scale, .. } => (f64::from(rect[2].max(rect[3])) * scale).round() as u32,
                _ => monitors.iter().map(|m| m.image.width() * m.geometry[2].max(m.geometry[3]) as u32 / m.geometry[2].max(1) as u32).sum(),
            };
            let encoder = options.video_encoder.clone();
            let open = move || {
                let long = unisic_record::replay::longest_side(&encoder, widest);
                source::open(&target, Backend::Auto, cursor, fps, Limits { short: short_side, long })
            };
            Ok::<_, String>((Recorder::start(open, Output::Replay, clips, options), screen))
        }
        .await;
        let (recorder, screen) = match started {
            Ok((recorder, screen)) => (Arc::new(recorder), screen),
            Err(e) => {
                return cx.update(|cx| {
                    replay.update(cx, |r, cx| {
                        r.starting = false;
                        cx.notify();
                    });
                    failed(&e, stops, cx);
                });
            }
        };
        replay.update(cx, |r, cx| {
            (r.starting, r.recorder, r.ring_seconds, r.screen) = (false, Some(recorder.clone()), seconds.clamp(10, 3600), screen);
            r.started_with = started_with;
            r.paint_frame();
            // Stop was pressed while the source opened.
            if r.stops != stops {
                recorder.stop();
            }
            cx.notify();
        });
        // A setting changed while the source opened had no ring to restart yet.
        cx.update(|cx| {
            if replay.read(cx).stops == stops {
                settings_changed(cx);
            }
        });
        while recorder.phase() == Phase::Starting {
            cx.background_executor().timer(Duration::from_millis(30)).await;
        }
        if recorder.phase() == Phase::Armed {
            let tail = cx.update(|cx| unisic_shell::sound::record_start(cx));
            cx.background_executor().timer(tail).await;
            recorder.commit();
        }
        // A source that did not open, or a canceled share dialog: the ring was never on.
        let on = recorder.phase() != Phase::Done;
        // A game found before the ring existed names its session.
        recorder.set_game(&cx.update(game::name));
        cx.update(|cx| {
            if !on {
                return;
            }
            let secs = self::seconds(cx);
            let length = arg(tr("%1 s"), &[&secs]);
            let keys = settings::keys(cx, "hotkeyInstantReplay");
            let detail = if keys.is_empty() {
                arg(tr("Keeping the last %1"), &[&length])
            } else {
                arg(tr("%1 saves the last %2"), &[&unisic_kit::kit::chord(&keys), &length])
            };
            osd::show(tr("Instant replay on"), &detail, Tone::Rec, 2600, cx);
        });
        // The ring ends by `stop`, or by itself when its source goes away.
        while recorder.phase() != Phase::Done {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            recorder.take_problems().into_iter().for_each(|text| cx.update(|cx| show_error(text, cx)));
        }
        let restart = replay.update(cx, |r, cx| {
            (r.recorder, r.ring_seconds) = (None, 0);
            cx.notify();
            std::mem::take(&mut r.restart)
        });
        // A restart says "on" again when the new ring runs; a ring the source ended stays off.
        cx.update(|cx| match restart {
            true => begin(auto, cx),
            false if on => osd::show(tr("Instant replay off"), "", Tone::Rec, 1800, cx),
            false => {}
        });
        let (kinds, folder) = cx.update(|cx| (mark_clips(cx), clip_folder(cx)));
        // A save in flight holds the other reference and ends with the ring.
        let ended = cx
            .background_spawn(async move {
                let _save = keep_session.then(crate::saves::Save::begin);
                let mut recorder = recorder;
                loop {
                    match Arc::try_unwrap(recorder) {
                        // Cut before anything else has the session: what follows it may move the file.
                        Ok(recorder) => {
                            break recorder.finish().map(|session| {
                                session.map(|session| {
                                    let cut = cut_marks(&session.path, folder.as_deref(), &kinds);
                                    (session, cut)
                                })
                            });
                        }
                        Err(shared) => recorder = shared,
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
            .await;
        match ended {
            // The session a ring kept, written out when it stopped.
            Ok(Some((session, (clips, failed)))) => {
                eprintln!("unisic: session saved {}, {} clips", session.path.display(), clips.len());
                let count = clips.len() as i64;
                for (clip, poster_at) in clips {
                    session::remember_file(clip, "video", "clip", poster_at, cx).await;
                }
                session::finished(session.path, "video", "session", 0., cx).await;
                cx.update(|cx| {
                    if count > 0 {
                        osd::show(tr("Session saved"), &trn("%n clip(s) cut from your marks", count), Tone::Ok, 3500, cx);
                    }
                    if let Some(e) = failed {
                        show_error(e, cx);
                    }
                });
            }
            Ok(None) => {}
            Err(e) => cx.update(|cx| failed(&e, stops, cx)),
        }
    })
    .detach();
}

/// AppContext::showRecordBorder and hideRecordBorder: a recorded region's frame is the
/// app's own window, which KWin's screencast leaves out, so a ring of that screen paints
/// it in. No places when the frame closes.
pub fn set_frame(places: Vec<Place>, cx: &mut App) {
    replay(cx).update(cx, |r, _| {
        r.frame = places;
        r.paint_frame();
    });
}

/// GifRecorder::ownFrameInEncoded: the frame of the region at `place` in a ring of the
/// whole screen `screen`, nothing on another screen.
fn own_frame(place: &Place, screen: [i32; 4]) -> Option<OwnFrame> {
    let [x, y, w, h] = place.rect;
    (place.geometry == screen).then(|| OwnFrame {
        rect: [x - screen[0], y - screen[1], w, h].map(f64::from),
        screen_width: f64::from(screen[2]),
        accent: crate::rgba8(rgb(ACCENT)),
        contrast: crate::rgba8(RECORD_FRAME_CONTRAST.rgba()),
    })
}

pub fn stop(cx: &mut App) {
    replay(cx).update(cx, |r, _| {
        r.stops += 1;
        // Neither a restart under way nor one still settling brings a stopped ring back.
        r.restart = false;
        r.changes += 1;
        if let Some(recorder) = &r.recorder {
            recorder.stop();
        }
    });
}

/// Marks this moment in the session the ring keeps, or says why there is none to mark.
pub fn mark(cx: &mut App) {
    let recorder = replay(cx).read(cx).recorder.clone();
    if recorder.as_ref().is_some_and(|r| r.mark(MarkKind::Mark)) {
        let at = recorder.map(|r| r.elapsed().as_secs()).unwrap_or_default();
        osd::show(tr("Moment marked"), &crate::border::clock(at), Tone::Ok, 1500, cx);
    } else if settings::flag(cx, "clipKeepSession") {
        show_toast(tr("Start instant replay first"), cx);
    } else {
        show_error(tr("Marks need the whole session: turn on Keep the whole session in Settings > Clips"), cx);
    }
}

/// The marks that get a clip of their own when the session ends.
fn mark_clips(cx: &App) -> Vec<MarkKind> {
    // Not clipAutoMarks: turned off, it ends a session whose kills are marked already.
    [("clipMarkClips", MarkKind::Mark), ("clipKillClips", MarkKind::Kill), ("clipKillClips", MarkKind::Goal)].into_iter().filter(|(name, _)| settings::flag(cx, name)).map(|(_, kind)| kind).collect()
}

/// The games are told to report, or no longer: they read that only when they start, so this
/// does not wait for the ring.
pub fn follow_games(cx: &mut App) {
    events::set_war_thunder_name(&settings::text(cx, "clipWarThunderName"));
    if !events::want(settings::flag(cx, "clipKeepSession") && settings::flag(cx, "clipAutoMarks")) {
        return;
    }
    cx.spawn(async |cx| {
        if let (_, Some(e)) = cx.background_spawn(async { events::set_up() }).await {
            cx.update(|cx| show_error(e, cx));
        }
    })
    .detach();
}

/// Cuts a clip around each mark of `kinds` in `session` into `folder`, without encoding
/// again: the new files, each with the second its mark is at, and the first failure.
fn cut_marks(session: &Path, folder: Option<&Path>, kinds: &[MarkKind]) -> (Vec<(PathBuf, f64)>, Option<String>) {
    let marks: Vec<f64> = marks::read(session).into_iter().filter(|m| kinds.contains(&m.kind)).map(|m| m.at).collect();
    if marks.is_empty() {
        return Default::default();
    }
    let (mut cut, mut failed) = (Vec::new(), None);
    let probe = match trim::probe(session) {
        Ok(probe) => probe,
        Err(e) => return (cut, Some(e)),
    };
    let folder = folder.or(session.parent()).unwrap_or(Path::new("."));
    if let Err(e) = std::fs::create_dir_all(folder) {
        return (cut, Some(e.to_string()));
    }
    let stem = session.file_stem().unwrap_or_default().to_string_lossy();
    let mut names = (1..).map(|n| folder.join(format!("{stem}-clip-{n}.mp4"))).filter(|file| !file.exists());
    for (from, to, at) in marks::clips(marks, AROUND_MARK, probe.duration) {
        let done = trim::keyframe_before(session, from).and_then(|from| {
            let export = Export { path: session.into(), clips: vec![Clip { from, to, speed: 1. }], lossless: true, size: (probe.width, probe.height), frame_duration: probe.frame_duration, ..Default::default() };
            let file = names.next().unwrap_or_default();
            export.run(&file, &|_| (), &Default::default())?;
            Ok((file, at - from))
        });
        match done {
            Ok(clip) => cut.push(clip),
            Err(e) => {
                eprintln!("unisic: clip of the mark at {at:.1} s: {e}");
                failed.get_or_insert(e);
            }
        }
    }
    (cut, failed)
}

/// Saves a clip of Clip length.
pub fn save(cx: &mut App) {
    save_last(seconds(cx), cx)
}

/// Saves the last `seconds`, or all the ring holds of them, as a clip into the history.
pub(crate) fn save_last(seconds: u32, cx: &mut App) {
    let replay = replay(cx);
    let Some(recorder) = replay.read(cx).recorder.clone() else { return show_toast(tr("Start instant replay first"), cx) };
    let seconds = seconds.min(replay.read(cx).ring_seconds);
    let game = game::name(cx);
    // Read now, not when the ring started: a folder chosen since takes the next clip.
    let Some(folder) = clip_folder(cx) else { return show_error("no pictures folder", cx) };
    if replay.read(cx).saving {
        return;
    }
    replay.update(cx, |r, cx| {
        r.saving = true;
        cx.notify();
    });
    // Held until "Clip saved" or "Clip not saved"; the two minutes only matter if neither comes.
    osd::show(tr("Saving clip…"), "", Tone::Busy, 120_000, cx);
    show_toast(tr("Saving instant replay…"), cx);
    cx.spawn(async move |cx| {
        let saved = cx
            .background_spawn(async move {
                let _save = crate::saves::Save::begin();
                recorder.save_replay(&game, seconds, &folder)
            })
            .await;
        cx.update(|cx| {
            replay.update(cx, |r, cx| {
                r.saving = false;
                cx.notify();
            });
            match saved {
                Ok(path) => {
                    eprintln!("unisic: clip saved {}", path.display());
                    cx.spawn(async move |cx| session::finished(path, "video", "replay", 0., cx).await).detach();
                }
                Err(e) => {
                    osd::show(tr("Clip not saved"), &e, Tone::Error, 4000, cx);
                    show_error(arg(tr("Instant replay failed: %1"), &[&e]), cx);
                }
            }
        });
    })
    .detach();
}

/// UNISIC_REPLAY="x,y,w,h[:start[,save@<s>][,mark@<s>][,stop@<s>][,<setting>=<value>@<s>]]": the
/// ring records that rectangle of the first screen, not all of it, and the steps run by
/// themselves; a setting step changes it as its control would.
fn dev_spec() -> Option<(Option<[i32; 4]>, String)> {
    let spec = std::env::var("UNISIC_REPLAY").ok()?;
    let (area, steps) = spec.split_once(':').unwrap_or((&spec, ""));
    let numbers: Vec<i32> = area.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    Some((<[i32; 4]>::try_from(numbers).ok(), steps.to_string()))
}

fn dev_area() -> Option<[i32; 4]> {
    dev_spec()?.0
}

pub fn dev(cx: &mut App) {
    let Some((_, steps)) = dev_spec() else { return };
    cx.spawn(async move |cx| {
        let began = std::time::Instant::now();
        for step in steps.split(',').filter(|s| !s.is_empty()) {
            let (name, at) = step.split_once('@').unwrap_or((step, "0"));
            let at = Duration::from_secs_f64(at.parse().unwrap_or(0.));
            cx.background_executor().timer(at.saturating_sub(began.elapsed())).await;
            cx.update(|cx| match name {
                "start" => start(cx),
                "save" => save(cx),
                "stop" => stop(cx),
                "mark" => mark(cx),
                other => match other.split_once('=') {
                    Some((setting, value)) => _ = settings::update(cx, |s| s.set(setting, value.into())),
                    None => eprintln!("UNISIC_REPLAY: no step {other:?}"),
                },
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_frame_goes_into_a_ring_of_its_screen_only() {
        let place = Place { screen: "B".into(), geometry: [1920, 0, 1280, 720], rect: [2020, 50, 300, 200], scale: 1.5 };
        let own = own_frame(&place, [1920, 0, 1280, 720]).unwrap();
        assert_eq!((own.rect, own.screen_width), ([100., 50., 300., 200.], 1280.));
        assert_eq!(own_frame(&place, [0, 0, 1920, 1080]), None);
        // Over the edge: each screen's ring gets the frame where that screen shows it.
        let over = Place { rect: [1820, 50, 300, 200], ..place };
        assert_eq!(own_frame(&over, [1920, 0, 1280, 720]).unwrap().rect, [-100., 50., 300., 200.]);
    }

    #[gpui::test]
    fn a_stop_cancels_the_restart_after_a_changed_setting(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let replay = replay(cx);
            replay.update(cx, |r, _| (r.restart, r.changes) = (true, 1));
            stop(cx);
            let r = replay.read(cx);
            // `changes` past the pending change's own number ends its wait too.
            assert!(!r.restart && r.changes != 1);
        });
    }

    #[gpui::test]
    fn a_longer_replay_length_restarts_the_ring_and_a_shorter_one_does_not(cx: &mut gpui::TestAppContext) {
        let _turn = crate::stamp::TURN.lock().unwrap();
        let file = std::env::temp_dir().join(format!("unisic-replay-length-{}.conf", std::process::id()));
        let _ = std::fs::remove_file(&file);
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(file.clone()));
            settings::set(cx, "instantReplaySeconds", 30);
            let replay = replay(cx);
            let started_with = ring_settings(cx);
            replay.update(cx, |r, _| (r.started_with, r.ring_seconds) = (started_with, 30));
            assert!(!outdated(replay.read(cx), cx));
            settings::set(cx, "instantReplaySeconds", 60);
            assert!(outdated(replay.read(cx), cx));
            settings::set(cx, "instantReplaySeconds", 15);
            assert!(!outdated(replay.read(cx), cx));
            assert_eq!(replay.read(cx).clip_seconds(cx), 15);
            // What the ring reads once at its start restarts it, what it does not use does not.
            for (name, value, restarts) in [
                ("cursorHighlightColor", "#00ff00", false),
                ("includeCursor", "true", true),
                ("cursorHighlight", "true", true),
                ("cursorHighlightColor", "#0000ff", true),
                ("videoQualityPercent", "71", true),
                ("replayShortSide", "720", true),
                ("clipShortSide", "720", false),
                ("videoCompression", "3", true),
                ("videoEncoder", "software", true),
                ("clipSessionDirectory", "/a", false),
                ("clipKeepSession", "true", true),
                ("clipSessionDirectory", "/b", true),
                ("clipMarkClips", "false", false),
                ("clipAutoMarks", "true", true),
                ("clipKillClips", "true", false),
                ("clipWarThunderName", "me", false),
                ("clipSaveDirectory", "/c", false),
                ("gifFps", "20", false),
            ] {
                let was = ring_settings(cx);
                replay.update(cx, |r, _| r.started_with = was);
                settings::update(cx, |s| s.set(name, value.into()));
                assert_eq!(outdated(replay.read(cx), cx), restarts, "{name}");
            }
            // The next clip goes to the folder chosen now.
            assert_eq!(clip_folder(cx), Some("/c".into()));
        });
        let _ = std::fs::remove_file(&file);
    }

    #[gpui::test]
    fn a_failed_automatic_start_is_tried_again_until_someone_decides_otherwise(cx: &mut gpui::TestAppContext) {
        let _turn = crate::stamp::TURN.lock().unwrap();
        let file = std::env::temp_dir().join(format!("unisic-replay-auto-{}.conf", std::process::id()));
        let _ = std::fs::remove_file(&file);
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(file.clone()));
            settings::set(cx, "instantReplayAuto", "launch".to_string());
            let replay = replay(cx);
            let tries = |auto: bool, stops: u64, e: &str, cx: &mut App| {
                let before = replay.update(cx, |r, _| {
                    r.auto = auto;
                    r.auto_tries
                });
                failed(e, stops, cx);
                replay.read(cx).auto_tries - before
            };
            assert_eq!(tries(true, 0, "no screen", cx), 1);
            assert_eq!(tries(true, 0, "cancelled", cx), 0);
            assert_eq!(tries(false, 0, "no screen", cx), 0, "started by hand");
            stop(cx);
            assert_eq!(tries(true, 0, "no screen", cx), 0, "stopped since");
            assert_eq!((0..20).map(|_| tries(true, 1, "no screen", cx)).sum::<u8>(), AUTO_TRIES - 1);
            replay.update(cx, |r, _| r.auto_tries = 0);
            settings::set(cx, "instantReplayAuto", "off".to_string());
            assert_eq!(tries(true, 1, "no screen", cx), 0, "switched off");
        });
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn every_setting_the_ring_restarts_on_exists() {
        // A misspelt key reads as None before and after a change and never restarts the ring.
        for name in RING_KEYS {
            assert!(unisic_settings::DEFS.iter().any(|d| d.name == name), "{name}");
        }
    }
}
