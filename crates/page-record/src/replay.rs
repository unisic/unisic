//! Instant replay: its own recorder beside the one of `session`, so a recording and the
//! ring can run together. The Record and Clips pages and (later) the hotkeys and the tray
//! all go through start, stop and save here. AppContext::startInstantReplay and friends.

use crate::{game, osd, session};
use gpui::{App, AppContext, Entity, Global};
use unisic_kit::settings;
use page_settings::previews::Tone;
use std::{sync::Arc, time::Duration};
use unisic_record::{
    Output, Phase, Recorder,
    audio::Audio,
    source::{self, Backend, Target},
};

/// The lengths both pages offer, in seconds.
pub const LENGTHS: [u32; 9] = [10, 15, 30, 60, 120, 300, 600, 1800, 3600];

pub struct Replay {
    recorder: Option<Arc<Recorder>>,
    starting: bool,
    saving: bool,
    /// The length the running ring was started with; a change applies from its next start.
    ring_seconds: u32,
    /// Started by Settings::instantReplayAuto, not by the user: only such a ring is
    /// stopped when the game ends or the mode is switched off.
    auto: bool,
    /// Counts the stops, so a start still waiting for its window knows it was cancelled.
    stops: u64,
}

impl Replay {
    pub fn active(&self) -> bool {
        self.recorder.is_some() || self.starting
    }

    /// Started by the game detector or at launch, not by the user.
    pub fn auto(&self) -> bool {
        self.auto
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

/// AppContext::updateReplayDot: the corner dot follows the ring and its two settings.
pub fn update_dot(cx: &mut App) {
    let on = settings::flag(cx, "clipStatusDot") && replay(cx).read(cx).recorder.is_some();
    let corner = settings::text(cx, "clipStatusCorner");
    osd::set_status_dot(on, &corner, cx);
}

/// Settings::instantReplaySeconds.
fn seconds(cx: &App) -> u32 {
    settings::int(cx, "instantReplaySeconds").clamp(10, 3600) as u32
}

struct Handle(Entity<Replay>);

impl Global for Handle {}

/// The replay's entity, to observe; it notifies when the ring starts, stops or saves.
pub fn replay(cx: &mut App) -> Entity<Replay> {
    if let Some(handle) = cx.try_global::<Handle>() {
        return handle.0.clone();
    }
    let replay = cx.new(|_| Replay { recorder: None, starting: false, saving: false, ring_seconds: 0, auto: false, stops: 0 });
    cx.set_global(Handle(replay.clone()));
    replay
}

/// Whether this desktop can look a window up at all (KWin).
fn windows_known() -> bool {
    #[cfg(target_os = "linux")]
    return unisic_record::kwin_window::available();
    #[cfg(not(target_os = "linux"))]
    false
}

fn window_exists(pids: &[u32]) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return unisic_record::kwin_window::query(pids, Some(std::process::id())).map(drop);
    #[cfg(not(target_os = "linux"))]
    Err(format!("no window lookup for {} processes", pids.len()))
}

/// The user's start.
pub fn start(cx: &mut App) {
    begin(false, cx)
}

/// Settings::instantReplayAuto asks for the ring: nobody pressed anything.
pub fn start_auto(cx: &mut App) {
    begin(true, cx)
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
    if window && root.is_none() && cx.active_window().is_some() {
        return show_error("No window to record: instant replay did not start", cx);
    }
    let stops = replay.update(cx, |r, cx| {
        (r.starting, r.auto) = (true, auto);
        cx.notify();
        r.stops
    });
    // The ring takes the recording settings, with the clips' own sound switches.
    let mut options = crate::options(cx);
    // No countdown: the ring keeps what already happened. Its start cue stays.
    (options.countdown_secs, options.hold) = (0, unisic_shell::sound::has_start_cue(cx));
    let cue = options.hold;
    options.audio = Audio {
        system: settings::flag(cx, "clipSystemAudio"),
        microphone: settings::flag(cx, "clipMicrophone"),
        mic_source: options.audio.mic_source,
        ..Audio::default()
    };
    // GifRecorder::sessionDirectory: the sessions' folder, else the clips'.
    let keep_session = settings::flag(cx, "clipKeepSession");
    let sessions = Some(settings::text(cx, "clipSessionDirectory").trim().to_string()).filter(|d| !d.is_empty()).map(std::path::PathBuf::from);
    let seconds = if keep_session { 3600 } else { options.replay_secs };
    // GifRecorder::clipDirectory: the clips' folder, else the videos', else the captures'.
    let clips = ["clipSaveDirectory", "videoSaveDirectory"].iter().map(|name| settings::text(cx, name)).find(|d| !d.is_empty()).map(std::path::PathBuf::from);
    cx.spawn(async move |cx| {
        let started = async {
            let monitors = cx.background_spawn(async { unisic_capture::capture_monitors() }).await.map_err(|e| e.to_string())?;
            let monitor = monitors.first().ok_or("no screen")?;
            let scale = monitor.image.width() as f64 / monitor.geometry[2].max(1) as f64;
            let mut target = Target::Area { rect: dev_area().unwrap_or(monitor.geometry), screen: monitor.geometry, scale };
            if window && cx.background_spawn(async { windows_known() }).await {
                // An automatic start waits up to 30 s for a game still loading to open its window.
                let mut tries = 0;
                target = loop {
                    let pids = cx.background_spawn(async move { root.map(unisic_record::game::with_descendants).unwrap_or_default() }).await;
                    let asked = pids.clone();
                    let Err(e) = cx.background_spawn(async move { window_exists(&asked) }).await else {
                        break Target::Window { of: pids, skip: Some(std::process::id()) };
                    };
                    tries += 1;
                    if !auto || pids.is_empty() || tries > 10 {
                        eprintln!("unisic-gpui: instant replay: no window to record: {e}");
                        return Err("no window to record".to_string());
                    }
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                    // Stopped, switched off, or the game ended while waiting.
                    if replay.read_with(cx, |r, _| r.stops != stops) || !cx.update(game::auto_wanted) {
                        return Err(String::new());
                    }
                };
            }
            let clips = clips.or_else(unisic_capture::default_folder).ok_or("no pictures folder")?;
            let (cursor, fps) = (options.pointer(), options.fps(Output::Replay));
            let mut options = options;
            options.keep_session = keep_session.then(|| sessions.unwrap_or_else(|| clips.clone()));
            Ok::<_, String>(Recorder::start(move || source::open(&target, Backend::Auto, cursor, fps), Output::Replay, clips, options))
        }
        .await;
        let recorder = match started {
            Ok(recorder) => Arc::new(recorder),
            Err(e) => {
                return cx.update(|cx| {
                    replay.update(cx, |r, cx| {
                        r.starting = false;
                        cx.notify();
                    });
                    // Nothing to say about a start the user cancelled.
                    if !e.is_empty() {
                        show_error(format!("Instant replay did not start: {e}"), cx);
                    }
                });
            }
        };
        replay.update(cx, |r, cx| {
            (r.starting, r.recorder, r.ring_seconds) = (false, Some(recorder.clone()), seconds.clamp(10, 3600));
            // Stop was pressed while the source opened.
            if r.stops != stops {
                recorder.stop();
            }
            cx.notify();
        });
        if cue {
            while recorder.phase() == Phase::Starting {
                cx.background_executor().timer(Duration::from_millis(30)).await;
            }
            if recorder.phase() == Phase::Armed {
                let tail = cx.update(|cx| unisic_shell::sound::record_start(cx));
                cx.background_executor().timer(tail).await;
                recorder.commit();
            }
        }
        // A game found before the ring existed names its session.
        recorder.set_game(&cx.update(game::name));
        cx.update(|cx| {
            let secs = self::seconds(cx);
            let length = if secs < 60 { format!("{secs} s") } else { format!("{} min", secs / 60) };
            let detail = match settings::keys(cx, "hotkeyInstantReplay").first() {
                Some(keys) => format!("{keys} saves the last {length}"),
                None => format!("Keeping the last {length}"),
            };
            osd::show("Instant replay on", &detail, Tone::Rec, 2600, cx);
        });
        // The ring ends by `stop`, or by itself when its source goes away.
        while recorder.phase() != Phase::Done {
            cx.background_executor().timer(Duration::from_millis(200)).await;
        }
        replay.update(cx, |r, cx| {
            (r.recorder, r.ring_seconds) = (None, 0);
            cx.notify();
        });
        cx.update(|cx| osd::show("Instant replay off", "", Tone::Rec, 1800, cx));
        // A save in flight holds the other reference and ends with the ring.
        let ended = cx
            .background_spawn(async move {
                let mut recorder = recorder;
                loop {
                    match Arc::try_unwrap(recorder) {
                        Ok(recorder) => break recorder.finish(),
                        Err(shared) => recorder = shared,
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
            .await;
        match ended {
            // The session a ring kept, written out when it stopped.
            Ok(Some(session)) => {
                session::remember_file(session.path.clone(), "video", "session", cx).await;
                eprintln!("unisic-gpui: session saved {}", session.path.display());
                cx.update(|cx| {
                    show_toast(format!("Saved {}", session.path.display()), cx);
                    osd::show("Session saved", &session.path.file_name().unwrap_or_default().to_string_lossy(), Tone::Ok, 3500, cx);
                });
            }
            Ok(None) => {}
            Err(e) => {
                eprintln!("unisic-gpui: instant replay: {e}");
                cx.update(|cx| show_error(format!("Instant replay stopped: {e}"), cx));
            }
        }
    })
    .detach();
}

pub fn stop(cx: &mut App) {
    replay(cx).update(cx, |r, _| {
        r.stops += 1;
        if let Some(recorder) = &r.recorder {
            recorder.stop();
        }
    });
}

/// Saves the ring's last seconds as a clip, into the history and (later) the Clips list.
pub fn save(cx: &mut App) {
    let replay = replay(cx);
    let Some(recorder) = replay.read(cx).recorder.clone() else { return show_toast("Start instant replay first", cx) };
    let seconds = replay.read(cx).clip_seconds(cx);
    let game = game::name(cx);
    if replay.read(cx).saving {
        return;
    }
    replay.update(cx, |r, cx| {
        r.saving = true;
        cx.notify();
    });
    // Held until "Clip saved" or "Clip not saved"; the two minutes only matter if neither comes.
    osd::show("Saving clip…", "", Tone::Busy, 120_000, cx);
    show_toast("Saving instant replay…", cx);
    cx.spawn(async move |cx| {
        let saved = cx
            .background_spawn(async move {
                recorder.save_replay(&game, seconds)
            })
            .await;
        if let Ok(path) = &saved {
            session::remember_file(path.clone(), "video", "replay", cx).await;
        }
        cx.update(|cx| {
            replay.update(cx, |r, cx| {
                r.saving = false;
                cx.notify();
            });
            match saved {
                Ok(path) => {
                    eprintln!("unisic-gpui: clip saved {}", path.display());
                    show_toast(format!("Saved {}", path.display()), cx);
                    osd::show("Clip saved", &path.file_name().unwrap_or_default().to_string_lossy(), Tone::Ok, 3500, cx);
                    if settings::flag(cx, "clipOpenReplay") {
                        crate::trim::open(path, cx, |e, cx| show_toast(e, cx));
                    }
                }
                Err(e) => {
                    osd::show("Clip not saved", &e, Tone::Error, 4000, cx);
                    show_error(format!("Instant replay failed: {e}"), cx);
                }
            }
        });
    })
    .detach();
}

/// True for a history entry that is a saved clip.
pub fn is_clip(entry: &unisic_history::Entry) -> bool {
    entry.category() == "replay"
}

/// UNISIC_GPUI_REPLAY="x,y,w,h[:start[,save@<s>][,stop@<s>]]": the ring records that
/// rectangle of the first screen, not all of it, and the steps run by themselves.
fn dev_spec() -> Option<(Option<[i32; 4]>, String)> {
    let spec = std::env::var("UNISIC_GPUI_REPLAY").ok()?;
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
                other => eprintln!("UNISIC_GPUI_REPLAY: no step {other:?}"),
            });
        }
    })
    .detach();
}
