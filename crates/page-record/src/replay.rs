//! Instant replay: its own recorder beside the one of `session`, so a recording and the
//! ring can run together. The Record and Clips pages and (later) the hotkeys and the tray
//! all go through start, stop and save here. AppContext::startInstantReplay and friends.

use crate::session;
use gpui::{App, AppContext, Entity, Global};
use unisic_kit::settings;
use page_edit::open::show_toast;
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
}

impl Replay {
    pub fn active(&self) -> bool {
        self.recorder.is_some() || self.starting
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
    let replay = cx.new(|_| Replay { recorder: None, starting: false, saving: false, ring_seconds: 0 });
    cx.set_global(Handle(replay.clone()));
    replay
}

/// Starts the ring on the first screen.
/// shortcut: clipSource "window" (the game's window, by GameDetector) is not ported, the
/// screen is recorded; add it with game detection.
pub fn start(cx: &mut App) {
    let replay = replay(cx);
    if replay.read(cx).active() {
        return;
    }
    replay.update(cx, |r, cx| {
        r.starting = true;
        cx.notify();
    });
    // The ring takes the recording settings, with the clips' own sound switches.
    let mut options = crate::options(cx);
    options.audio = Audio {
        system: settings::flag(cx, "clipSystemAudio"),
        microphone: settings::flag(cx, "clipMicrophone"),
        mic_source: options.audio.mic_source,
        ..Audio::default()
    };
    let seconds = options.replay_secs;
    // GifRecorder::clipDirectory: the clips' folder, else the videos', else the captures'.
    let clips = ["clipSaveDirectory", "videoSaveDirectory"].iter().map(|name| settings::text(cx, name)).find(|d| !d.is_empty()).map(std::path::PathBuf::from);
    cx.spawn(async move |cx| {
        let started = async {
            let monitors = cx.background_spawn(async { unisic_capture::capture_monitors() }).await.map_err(|e| e.to_string())?;
            let monitor = monitors.first().ok_or("no screen")?;
            let scale = monitor.image.width() as f64 / monitor.geometry[2].max(1) as f64;
            let target = Target::Area { rect: dev_area().unwrap_or(monitor.geometry), screen: monitor.geometry, scale };
            let clips = clips.or_else(unisic_capture::default_folder).ok_or("no pictures folder")?;
            let (cursor, fps) = (options.pointer(), options.fps(Output::Replay));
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
                    show_toast(format!("Instant replay did not start: {e}"), cx);
                });
            }
        };
        replay.update(cx, |r, cx| {
            (r.starting, r.recorder, r.ring_seconds) = (false, Some(recorder.clone()), seconds.clamp(10, 3600));
            cx.notify();
        });
        // The ring ends by `stop`, or by itself when its source goes away.
        while recorder.phase() != Phase::Done {
            cx.background_executor().timer(Duration::from_millis(200)).await;
        }
        replay.update(cx, |r, cx| {
            (r.recorder, r.ring_seconds) = (None, 0);
            cx.notify();
        });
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
        if let Err(e) = ended {
            eprintln!("unisic-gpui: instant replay: {e}");
            cx.update(|cx| show_toast(format!("Instant replay stopped: {e}"), cx));
        }
    })
    .detach();
}

pub fn stop(cx: &mut App) {
    if let Some(recorder) = &replay(cx).read(cx).recorder {
        recorder.stop();
    }
}

/// Saves the ring's last seconds as a clip, into the history and (later) the Clips list.
pub fn save(cx: &mut App) {
    let replay = replay(cx);
    let Some(recorder) = replay.read(cx).recorder.clone() else { return show_toast("Start instant replay first", cx) };
    if replay.read(cx).saving {
        return;
    }
    replay.update(cx, |r, cx| {
        r.saving = true;
        cx.notify();
    });
    show_toast("Saving instant replay…", cx);
    cx.spawn(async move |cx| {
        let saved = cx
            .background_spawn(async move {
                // shortcut: no game in the name; GameDetector is not ported.
                recorder.save_replay("")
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
                    if settings::flag(cx, "clipOpenReplay") {
                        crate::trim::open(path, cx, |e, cx| show_toast(e, cx));
                    }
                }
                Err(e) => show_toast(format!("Clip not saved: {e}"), cx),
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
