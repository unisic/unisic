//! TrimWindow.qml: cut a recording down to a selection, drop parts from it, reframe it,
//! set the volume of its tracks and of parts of them, and save the result as a copy next to the source.

mod edit;

use crate::session;
use edit::{ASPECTS, CUSTOM, Edit, MIN_REGION, SIZES};
use gpui::{
    App, Bounds, Context, CursorStyle, FocusHandle, FontWeight, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, Pixels, Point, Render, RenderImage, ScrollEvent, TitlebarOptions, Window, WindowBounds,
    WindowOptions, canvas, div, fill, img, point, prelude::*, px, size,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use unisic_capture::image::{self, Frame, RgbaImage};
use unisic_kit::{
    anim::AnimateExt,
    combo::combo_box,
    feedback::tip,
    input::text_field,
    kit::{self, Variant},
    settings,
    theme::*,
};
use unisic_i18n::{arg, tr, trc};
use unisic_record::preview::Player;
use unisic_record::trim::{self, Export, Fades, Look, Probe, Region, Temp, Track};

const TOP_H: f32 = 44.;
const INSPECTOR_W: f32 = 320.;
/// The dock: 16 above, the transport row (32), 12, the timeline (64), 22 below.
const DOCK_H: f32 = 146.;
const TRACK_H: f32 = 64.;
/// A track's lane under the timeline; many tracks share LANES_H between them.
const LANE_H: f32 = 36.;
const LANE_GAP: f32 = 6.;
const LANES_H: f32 = 168.;
/// Thinner than this a lane shows and takes nothing: more tracks make the dock taller, up to
/// LANES_MAX lanes, which still leave a preview in the smallest window. The inspector has the rest.
const LANE_MIN: f32 = 8.;
const LANES_MAX: usize = 16;
const SPEEDS: [f64; 8] = [0.25, 0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.];
const SPEED_NAMES: &[&str] = &["0.25×", "0.5×", "0.75×", "1×", "1.25×", "1.5×", "1.75×", "2×"];
const HAIRLINE: Tint = ACCENT_10;

const SHORTCUTS: &[(&[&str], &str)] = &[
    (&["Space"], "Play or pause"),
    (&["K"], "Play or pause"),
    (&["J"], "Back 10 seconds"),
    (&["L"], "Forward 10 seconds"),
    (&["←"], "Back 5 seconds"),
    (&["→"], "Forward 5 seconds"),
    (&[","], "Previous frame"),
    (&["."], "Next frame"),
    (&["<"], "Slower preview"),
    (&[">"], "Faster preview"),
    (&["Home"], "Jump to the start of the selection"),
    (&["End"], "Jump to the end of the selection"),
    (&["I"], "Set start at the playhead"),
    (&["O"], "Set end at the playhead"),
    (&["S"], "Split at the playhead"),
    (&["Del"], "Remove or restore the part under the playhead"),
    (&["↑", "↓"], "Raise or lower the selected part of a track"),
    (&["R"], "Loop the selection"),
    (&["C"], "Crop freely, or stop cropping"),
    (&["F"], "Open this frame in the editor"),
    (&["+"], "Zoom in on the timeline"),
    (&["-"], "Zoom out"),
    (&["0"], "Show the whole timeline"),
    (&[kit::CMD, "Z"], "Undo"),
    (&[kit::CMD, "Shift", "Z"], "Redo"),
    (&[kit::CMD, "S"], "Save trimmed copy"),
    (&[kit::CMD, "W"], "Close"),
    (&["?"], "Show / hide this list"),
];

/// The outputs of exports still running: a second one must not pick the same name.
static EXPORTING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// AppContext::openTrimRecording: reads the file's length and size, then opens the window.
/// What went wrong (no file, no ffprobe) goes to `failed`.
pub fn open(path: PathBuf, cx: &mut App, failed: impl FnOnce(String, &mut App) + 'static) {
    cx.spawn(async move |cx| {
        let file = path.clone();
        let probe = cx.background_spawn(async move { trim::probe(&file) }).await;
        let opened = cx.update(|cx| match probe {
            Ok(probe) => {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1100.), px(720.)), cx))),
                    window_min_size: Some(size(px(960.), px(600.))),
                    // Frameless like the editor window unless useSystemDecoration; a compositor
                    // that refuses gets its own title bar.
                    window_decorations: Some(unisic_kit::chrome::decorations(settings::get(cx).use_system_decoration())),
                    window_background: unisic_kit::chrome::background(),
                    titlebar: Some(TitlebarOptions {
                        title: Some(trc("TrimWindow", "Trim recording").into()),
                        appears_transparent: unisic_kit::chrome::hide_system_title(),
                        traffic_light_position: Some(unisic_kit::chrome::TRAFFIC_LIGHTS),
                    }),
                    app_owns_titlebar_drag: true,
                    app_id: Some(unisic_shell::DESKTOP_ID.into()),
                    ..Default::default()
                };
                Ok(cx.open_window(options, move |window, cx| {
                    let view = cx.new(|cx| Trim::new(path, probe, window, cx));
                    let asked = view.clone();
                    window.on_window_should_close(cx, move |_, cx| asked.update(cx, |t, cx| t.may_close(cx)));
                    view
                }))
            }
            Err(e) => Err(e),
        });
        let opened = match opened {
            Ok(window) => window.await.map(|_| ()).map_err(|e| e.to_string()),
            Err(e) => Err(e),
        };
        if let Err(e) = opened {
            cx.update(|cx| failed(e, cx));
        }
    })
    .detach();
}

enum Loaded<T> {
    Idle,
    Busy,
    Ready(T),
    Failed,
}

#[derive(Clone)]
enum Drag {
    Scrub,
    /// Pressed inside the selection: moves it once the pointer has gone 5 px.
    Selection { press_x: f32, before: Edit, moving: bool },
    Handle { start: bool },
    Playhead,
    Crop { press: f32, pos: f64 },
    /// A handle of the crop's frame, by the side it sits on, or (0, 0) for the frame itself.
    Frame { grab: (i8, i8), press: Point<Pixels>, before: [u32; 4] },
    /// Pressed on a lane outside its parts: draws a cut part once the pointer has gone 4 px.
    Paint { track: usize, anchor: f64, press_x: f32, before: Vec<Region> },
    /// Pressed inside a part: its level follows the pointer, 100 px for 100%.
    Level { track: usize, index: usize, press_y: f32, level: f64 },
    Edge { track: usize, index: usize, start: bool },
}

struct Saving {
    state: Edit,
    progress: Arc<AtomicU32>,
}

pub struct Trim {
    path: PathBuf,
    probe: Probe,
    gif: bool,
    focus: FocusHandle,
    edit: Edit,
    history: Vec<Edit>,
    index: usize,
    /// The loaded state, apart from history[0] because the 200-step cap shifts that out.
    origin: Edit,
    /// The edit the history last looked at, and when it changed: a step is recorded once
    /// it has rested for 400 ms, so a drag is one step.
    seen: Edit,
    /// The fades the player has.
    faded: Fades,
    unsettled: Option<Instant>,
    player: Player,
    picture: Option<Arc<RenderImage>>,
    playhead: f64,
    was_playing: bool,
    /// Set by every pause we ask for: a stop near the out-point is then not taken for the file's end.
    pause_asked: bool,
    pending_seek: Option<f64>,
    last_seek: Instant,
    loop_selection: bool,
    speed: usize,
    lossless: bool,
    keyframes: Loaded<Vec<f64>>,
    strip: Loaded<(Temp, u32)>,
    tracks: Loaded<Vec<Track>>,
    /// Per track the loudest sample of each bin, against the loudest of the file.
    peaks: Loaded<Arc<Vec<Vec<f32>>>>,
    /// Per track, silent through the whole clip (an app that made no sound): not shown,
    /// unless every track is.
    silent: Vec<bool>,
    /// The part of a track the inspector and the arrow keys act on: (track, index).
    selected: Option<(usize, usize)>,
    view_start: f64,
    view_len: f64,
    drag: Option<Drag>,
    name: String,
    saving: Option<Saving>,
    confirm: bool,
    /// The question before the clip goes to the trash is open.
    trash: bool,
    close_confirmed: bool,
    /// useSystemDecoration as last asked of the compositor.
    system_decoration: bool,
    /// windowGlass as last asked of the platform.
    glass: unisic_kit::chrome::Backdrop,
    /// Where the header was pressed: the window moves once the pointer has gone 6 px.
    press: Option<Point<Pixels>>,
    /// A finished save closes the window at the next tick, which has the window to close.
    closing: bool,
    help: bool,
}

impl Trim {
    fn new(path: PathBuf, probe: Probe, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let gif = trim::is_gif(&path);
        // TrimWindow.qml: the frame and the size start from Settings' clipAspect and clipShortSide.
        let mut edit = Edit::new(probe.duration);
        let (aspect, short) = (settings::text(cx, "clipAspect"), settings::int(cx, "clipShortSide"));
        edit.aspect = ASPECTS[..CUSTOM].iter().position(|a| a.0 == aspect).unwrap_or(0);
        edit.short_side = SIZES.iter().position(|s| s.0 as i32 == short).unwrap_or(0);
        let player = Player::new(&path, (probe.width, probe.height), probe.frame_duration, (1280, 720));
        player.seek(0.);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let this = Self {
            gif,
            focus,
            history: vec![edit.clone()],
            index: 0,
            origin: edit.clone(),
            seen: edit.clone(),
            faded: Fades::default(),
            unsettled: None,
            edit,
            player,
            picture: None,
            playhead: 0.,
            was_playing: false,
            pause_asked: false,
            pending_seek: None,
            last_seek: Instant::now(),
            loop_selection: true,
            speed: 3,
            lossless: false,
            keyframes: Loaded::Idle,
            strip: Loaded::Busy,
            tracks: if gif { Loaded::Ready(Vec::new()) } else { Loaded::Busy },
            peaks: Loaded::Idle,
            silent: Vec::new(),
            selected: None,
            view_start: 0.,
            view_len: probe.duration,
            drag: None,
            name: String::new(),
            saving: None,
            confirm: false,
            trash: false,
            close_confirmed: false,
            system_decoration: settings::get(cx).use_system_decoration(),
            glass: Default::default(),
            press: None,
            closing: false,
            help: false,
            probe,
            path,
        };
        // 48 tiles over-sample the strip: the timeline shows however many fit and a resize
        // never renders it again.
        let (file, duration) = (this.path.clone(), probe.duration);
        cx.spawn(async move |this, cx| {
            let strip = cx.background_spawn(async move { trim::filmstrip(&file, duration, 48, 72) }).await;
            this.update(cx, |this, cx| {
                this.strip = strip.map_or(Loaded::Failed, Loaded::Ready);
                cx.notify();
            })
        })
        .detach();
        if !gif {
            let file = this.path.clone();
            cx.spawn(async move |this, cx| {
                let probed = file.clone();
                let tracks = cx.background_spawn(async move { trim::audio_tracks(&probed) }).await;
                let count = tracks.as_ref().map_or(0, Vec::len);
                this.update(cx, |this, cx| {
                    if let Ok(tracks) = &tracks {
                        let n = tracks.len();
                        (this.edit.gains, this.edit.muted, this.edit.regions) = (vec![1.; n], vec![false; n], vec![Vec::new(); n]);
                        // What loading fills in is the starting point, not an edit.
                        let fill = |e: &mut Edit| {
                            if e.gains.len() != n {
                                (e.gains, e.muted, e.regions) = (vec![1.; n], vec![false; n], vec![Vec::new(); n]);
                            }
                        };
                        this.history.iter_mut().for_each(fill);
                        fill(&mut this.origin);
                        if this.edit == this.history[this.index] {
                            (this.seen, this.unsettled) = (this.edit.clone(), None);
                        }
                        this.player.set_gains(&this.edit.live_gains(), tracks.iter().position(|t| t.mix), &this.edit.regions);
                        this.peaks = if n > 0 { Loaded::Busy } else { Loaded::Idle };
                    }
                    this.tracks = tracks.map_or(Loaded::Failed, Loaded::Ready);
                    cx.notify();
                })?;
                if count == 0 {
                    return Ok(());
                }
                // About 50 bins a second: one per 2 px column at a 16 s view on a 760 px timeline.
                let bins = ((duration * 50.) as usize).clamp(100, 60_000);
                let peaks = cx
                    .background_spawn(async move {
                        let mut peaks = trim::peaks(&file, count, duration, bins)?;
                        // Under -60 dBFS all the way: nothing to hear or edit.
                        let mut silent: Vec<bool> = peaks.iter().map(|bins| bins.iter().all(|v| *v < 0.001)).collect();
                        if silent.iter().all(|s| *s) {
                            silent.fill(false);
                        }
                        let top = peaks.iter().flatten().fold(0.01f32, |m, v| m.max(*v));
                        peaks.iter_mut().flatten().for_each(|v| *v /= top);
                        Ok::<_, String>((silent, Arc::new(peaks)))
                    })
                    .await;
                this.update(cx, |this, cx| {
                    let peaks = peaks.map(|(silent, peaks)| {
                        this.silent = silent;
                        peaks
                    });
                    this.peaks = peaks.map_or(Loaded::Failed, Loaded::Ready);
                    cx.notify();
                })
            })
            .detach();
        }
        // onActiveChanged: leaving the window pauses. Paused, no decoder runs, so the
        // original's release after 4 s and reload on return have nothing to do here.
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                // Not through pause(): a seek's frame still being decoded is let land.
                this.pause_asked = true;
                if this.player.playing() {
                    this.player.pause();
                }
                cx.notify();
            }
        })
        .detach();
        if let Ok(script) = std::env::var("UNISIC_GPUI_TRIM_DO") {
            cx.spawn_in(window, async move |this, cx| {
                for step in script.split(',') {
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                    if this.update_in(cx, |this, window, cx| this.dev_step(step, window, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(15)).await;
                if this.update_in(cx, |this, window, cx| this.tick(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    fn duration(&self) -> f64 {
        self.probe.duration
    }

    /// One source frame in seconds; 30 fps when the file does not say.
    fn frame(&self) -> f64 {
        if self.probe.frame_duration > 0.0001 { self.probe.frame_duration } else { 1. / 30. }
    }

    /// ffmpeg's -t treats the out-point as the first frame left out, so "the last frame"
    /// previews half a frame before it.
    fn end_preview(&self) -> f64 {
        self.edit.start.max(self.edit.end - self.frame() / 2.)
    }

    /// The picture's size in px, as it is turned.
    fn size(&self) -> (u32, u32) {
        self.edit.look.size((self.probe.width, self.probe.height))
    }

    fn crop(&self) -> Option<[u32; 4]> {
        self.edit.crop(self.size())
    }

    fn toggle_crop(&mut self) {
        if self.edit.aspect == CUSTOM {
            self.edit.aspect = 0;
        } else {
            self.edit.free_crop(self.size());
        }
    }

    /// Takes the crop's frame `before` by its side `grab`; a fixed aspect becomes a custom one.
    fn drag_frame(&mut self, before: [u32; 4], grab: (i8, i8), by: (f64, f64)) {
        self.edit.custom = Some(edit::resized(before, grab, by, self.size()));
        self.edit.aspect = CUSTOM;
    }

    fn fades(&self) -> Fades {
        if self.edit.fades == (0., 0.) {
            return Fades::default();
        }
        let spans: Vec<(f64, f64)> = self.edit.kept().iter().map(|p| (p.start, p.end)).collect();
        Fades::new(&spans, self.edit.fades, SPEEDS[self.speed])
    }

    /// A stream copy cannot join parts, crop, scale, turn, color or fade.
    fn plain_cut(&self) -> bool {
        let short = SIZES[self.edit.short_side].0;
        self.edit.kept().len() == 1 && self.edit.look == Look::default() && self.edit.fades == (0., 0.) && self.crop().is_none() && (short == 0 || self.probe.width.min(self.probe.height) <= short)
    }

    fn keys(&self) -> Option<&[f64]> {
        match &self.keyframes {
            Loaded::Ready(keys) if self.lossless && self.plain_cut() && !self.gif => Some(keys),
            _ => None,
        }
    }

    fn tracks(&self) -> &[Track] {
        if let Loaded::Ready(tracks) = &self.tracks { tracks } else { &[] }
    }

    fn set_start(&mut self, t: f64) {
        let v = t.min(self.edit.end - 0.1).max(0.);
        self.edit.start = self.keys().map_or(v, |keys| trim::snap_start(keys, v, self.duration()));
    }

    fn set_end(&mut self, t: f64) {
        self.edit.end = t.max(self.edit.start + 0.1).min(self.duration());
    }

    fn set_view(&mut self, start: f64, len: f64) {
        let duration = self.duration();
        self.view_len = len.min(duration).max(duration.min(1.));
        self.view_start = start.min(duration - self.view_len).max(0.);
    }

    fn zoom_around(&mut self, t: f64, factor: f64) {
        self.set_view(t - (t - self.view_start) / factor, self.view_len / factor);
    }

    fn seek_to(&mut self, t: f64) {
        let t = t.clamp(0., self.duration());
        self.playhead = t;
        if self.player.playing() { self.player.play(t, SPEEDS[self.speed]) } else { self.player.seek(t) }
        self.last_seek = Instant::now();
    }

    /// A seek on every pointer move would out-run the decoder: one per 45 ms while dragging.
    fn scrub_to(&mut self, t: f64) {
        self.playhead = t.clamp(0., self.duration());
        self.pending_seek = Some(t);
    }

    fn pause(&mut self) {
        self.pause_asked = true;
        self.player.pause();
    }

    fn play_pause(&mut self) {
        if self.player.playing() {
            return self.pause();
        }
        // Play always previews the clip: land inside the selection first.
        let from = if self.playhead < self.edit.start - 0.05 || self.playhead > self.edit.end - 0.05 { self.edit.loop_start() } else { self.playhead };
        self.pause_asked = false;
        self.playhead = from;
        self.player.play(from, SPEEDS[self.speed]);
    }

    fn step_frame(&mut self, n: f64) {
        if self.player.playing() {
            self.pause();
        }
        self.seek_to(self.playhead + n * self.frame());
    }

    fn set_speed(&mut self, ix: usize) {
        self.speed = ix.min(SPEEDS.len() - 1);
        if self.player.playing() {
            self.player.play(self.playhead, SPEEDS[self.speed]);
        }
    }

    fn set_lossless(&mut self, on: bool, cx: &mut Context<Self>) {
        self.lossless = on;
        if !on || self.gif || !matches!(self.keyframes, Loaded::Idle) {
            return self.set_start(self.edit.start);
        }
        // Probed only once the user asks for a copy: it reads every packet of the file.
        self.keyframes = Loaded::Busy;
        let file = self.path.clone();
        cx.spawn(async move |this, cx| {
            let keys = cx.background_spawn(async move { trim::keyframes(&file) }).await;
            this.update(cx, |this, cx| {
                this.keyframes = keys.map_or(Loaded::Failed, Loaded::Ready);
                this.set_start(this.edit.start);
                cx.notify();
            })
        })
        .detach();
    }

    fn record_history(&mut self) {
        self.unsettled = None;
        if self.history[self.index] == self.edit {
            return;
        }
        self.history.truncate(self.index + 1);
        self.history.push(self.edit.clone());
        if self.history.len() > 200 {
            self.history.remove(0);
        }
        self.index = self.history.len() - 1;
    }

    fn restore(&mut self, index: Option<usize>) {
        let Some(edit) = index.and_then(|i| self.history.get(i)) else { return };
        self.edit = edit.clone();
        (self.seen, self.unsettled, self.index) = (self.edit.clone(), None, index.unwrap_or(0));
        self.selected = self.selected.filter(|&(track, i)| self.edit.regions.get(track).is_some_and(|r| i < r.len()));
    }

    fn undo(&mut self) {
        // An edit still settling is recorded first, so undo takes it back.
        self.record_history();
        self.restore(self.index.checked_sub(1));
    }

    fn redo(&mut self) {
        self.record_history();
        self.restore(Some(self.index + 1));
    }

    fn edited(&self) -> bool {
        self.edit != self.origin
    }

    /// Closing with edits asks first; a finished save closes freely.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.edited() && !self.close_confirmed {
            self.confirm = true;
            cx.notify();
            return false;
        }
        true
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(cx) {
            window.remove_window();
        }
    }

    /// The confirmed trash button: the clip itself goes, not a copy saved from it.
    fn trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.trash = false;
        self.pause();
        let file = self.path.clone();
        let gone = cx.background_spawn(async move { unisic_history::delete_file(&file) });
        cx.spawn_in(window, async move |this, cx| {
            let gone = gone.await;
            let _ = this.update_in(cx, |this, window, cx| match gone {
                Ok(true) => {
                    unisic_shell::sound::trash(cx);
                    this.close_confirmed = true;
                    window.remove_window();
                }
                Ok(false) => unisic_kit::feedback::show_toast(cx, tr("Starred. Unstar to allow deleting"), true),
                Err(e) => {
                    eprintln!("unisic-gpui: {}: not moved to the trash: {e}", this.path.display());
                    unisic_kit::feedback::show_toast(cx, arg(tr("Could not move %1 to trash; the file is still on disk"), &[&this.path.display()]), true);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn can_save(&self) -> bool {
        self.edit.kept_length() >= 0.1 && self.saving.is_none() && !matches!(self.tracks, Loaded::Busy)
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.can_save() {
            return;
        }
        let kept = self.edit.kept();
        let speed = SPEEDS[self.speed];
        if (kept.len() > 1 || speed != 1. || self.edit.fades != (0., 0.)) && matches!(self.tracks, Loaded::Failed) {
            // The graph of a cut in parts, a speed or a fade names every track: without the list it would drop the sound.
            return unisic_kit::feedback::show_toast(cx, tr("Can't join the parts: ffprobe could not read this file's audio tracks. Keep one part, or check that ffprobe is installed"), true);
        }
        let tracks = self.tracks();
        let first = kept[0].start;
        let quality_percent = settings::int(cx, "videoQualityPercent").max(0) as u32;
        let export = Export {
            path: self.path.clone(),
            segments: kept.iter().map(|p| (p.start, p.end)).collect(),
            // Only the in-point snaps: a part starting at a split copies only when that split sits on a keyframe.
            lossless: self.keys().is_some_and(|keys| (trim::snap_start(keys, first, self.duration()) - first).abs() < 0.001),
            gains: self.edit.live_gains(),
            regions: self.edit.regions.clone(),
            mix_track: tracks.iter().position(|t| t.mix),
            titles: tracks.iter().map(|t| t.label.clone()).collect(),
            // The speed picked for playback is the clip's speed.
            speed,
            look: self.edit.look,
            fades: self.edit.fades,
            crop: self.crop(),
            size: (self.probe.width, self.probe.height),
            short_side: SIZES[self.edit.short_side].0,
            name: self.name.trim().to_string(),
            quality_percent,
            max_kbps: self.probe.ceiling_kbps(&self.path, quality_percent),
            gif_quality: unisic_kit::low_spec::effective(cx, "gifQuality").max(0) as u32,
            encoder: settings::text(cx, "videoEncoder"),
        };
        let output = {
            let mut taken = EXPORTING.lock().unwrap();
            match export.output(&taken) {
                Ok(output) => {
                    taken.push(output.clone());
                    output
                }
                Err(e) => return unisic_kit::feedback::show_toast(cx, e, true),
            }
        };
        let progress = Arc::new(AtomicU32::new(0));
        self.saving = Some(Saving { state: self.edit.clone(), progress: progress.clone() });
        let kind = if self.gif { "gif" } else { "video" };
        let origin = if self.gif { "" } else { session::with_history(cx, |entries| session::cut_origin(&self.path, entries)) };
        unisic_kit::feedback::show_toast(cx, tr("Trimming recording…"), false);
        let fade_in = self.edit.fades.0;
        // The export outlives the window, as AppContext::trimGif's does: closing it lets the save finish.
        cx.spawn(async move |this, cx| {
            let file = output.clone();
            let done = cx
                .background_spawn(async move {
                    let save = crate::saves::Save::begin();
                    // runTrimStep: the pill reads 0% from the start, not an unknown amount.
                    save.set(0.);
                    let done = export.run(&file, &|f| {
                        progress.store((f * 100.) as u32, Relaxed);
                        save.set(f as f32);
                    }, &AtomicBool::new(false));
                    EXPORTING.lock().unwrap().retain(|p| *p != file);
                    // The saved size, which a crop or a scale changed.
                    done.map(|()| trim::probe(&file).unwrap_or_default())
                })
                .await;
            match &done {
                // The first frame of a clip that fades in is black.
                Ok(saved) => session::finished(output.clone(), kind, origin, fade_in.min(saved.duration / 2.), cx).await,
                Err(e) => cx.update(|cx| unisic_kit::feedback::show_toast(cx, e.clone(), true)),
            }
            let _ = this.update(cx, |this, cx| {
                let Some(saving) = this.saving.take() else { return };
                cx.notify();
                match done {
                    Err(_) => {}
                    // An edit made while it encoded is not in the file: the window then stays, and
                    // only what came after the export asks before closing.
                    Ok(_) if this.edit != saving.state => this.origin = saving.state,
                    Ok(_) => (this.close_confirmed, this.closing) = (true, true),
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The frame on screen, at full size, into the editor.
    fn grab_frame(&mut self, cx: &mut Context<Self>) {
        // ffmpeg's -ss takes the first frame at or after it: aim half a frame before the
        // shown frame's start so rounding cannot pick a neighbour.
        let frame = self.frame();
        let t = (((self.playhead / frame + 0.001).floor() - 0.5) * frame).max(0.);
        let (file, look) = (self.path.clone(), self.edit.look);
        cx.spawn(async move |_, cx| {
            let png = cx.background_spawn(async move { trim::frame_png(&file, t, look) }).await;
            let picture = png.and_then(|png| image::load_from_memory(&png).map_err(|e| e.to_string()));
            cx.update(|cx| match picture {
                Ok(picture) => page_edit::editor::open_in_editor(picture.to_rgba8(), None, cx),
                Err(_) => unisic_kit::feedback::show_toast(cx, tr("Could not read this frame"), true),
            });
        })
        .detach();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return window.remove_window();
        }
        let mut changed = false;
        let playing = self.player.playing();
        if let Some(frame) = self.player.take() {
            if let Some(picture) = RgbaImage::from_raw(frame.size.0, frame.size.1, frame.data)
                && let Some(old) = self.picture.replace(Arc::new(RenderImage::new([Frame::new(picture)])))
            {
                let _ = window.drop_image(old);
            }
            // While a handle is dragged the playhead is where the pointer put it.
            if playing && self.drag.is_none() {
                self.playhead = frame.at;
                self.follow_playback();
            }
            changed = true;
        }
        if self.was_playing && !playing && !self.pause_asked && self.drag.is_none() {
            // The file itself ended: that is the selection's end when it reaches the last frame.
            let at_end = self.playhead >= self.edit.end.min(self.duration()) - 0.25;
            if at_end && self.loop_selection {
                self.playhead = self.edit.loop_start();
                self.player.play(self.playhead, SPEEDS[self.speed]);
            }
        }
        changed |= self.was_playing != self.player.playing();
        self.was_playing = self.player.playing();
        if let Some(t) = self.pending_seek.filter(|_| self.last_seek.elapsed() >= Duration::from_millis(45)) {
            self.pending_seek = None;
            self.player.seek(t.clamp(0., self.duration()));
            self.last_seek = Instant::now();
        }
        // Playing takes a new start of the sound too, so a dragged slider restarts it less often.
        let pace = Duration::from_millis(if self.player.playing() { 300 } else { 45 });
        if self.edit.look != self.player.look && self.last_seek.elapsed() >= pace {
            self.player.look = self.edit.look;
            if self.player.playing() { self.player.play(self.playhead, SPEEDS[self.speed]) } else { self.player.seek(self.playhead) }
            self.last_seek = Instant::now();
        }
        let fades = self.fades();
        if fades != self.faded {
            self.player.set_fades(fades.clone());
            self.faded = fades;
        }
        if self.edit != self.seen {
            (self.seen, self.unsettled) = (self.edit.clone(), Some(Instant::now()));
            // VideoPreview's trackGains: heard live, through a new start when other tracks sound.
            let mix = if let Loaded::Ready(tracks) = &self.tracks { tracks.iter().position(|t| t.mix) } else { None };
            if self.player.set_gains(&self.edit.live_gains(), mix, &self.edit.regions) && self.player.playing() {
                self.player.play(self.playhead, SPEEDS[self.speed]);
            }
        }
        if self.drag.is_none() && self.unsettled.is_some_and(|at| at.elapsed() >= Duration::from_millis(400)) {
            self.record_history();
            changed = true;
        }
        if self.view_len < self.duration() && (self.playhead < self.view_start || self.playhead > self.view_start + self.view_len) {
            self.set_view(self.playhead - self.view_len * 0.1, self.view_len);
            changed = true;
        }
        if changed || self.saving.is_some() {
            cx.notify();
        }
    }

    /// Playback previews the cut, not the file: it skips dropped parts and stays inside the selection.
    fn follow_playback(&mut self) {
        let pos = self.playhead;
        let speed = SPEEDS[self.speed];
        match self.edit.part_at(pos) {
            Some(part) if !part.kept => {
                if let Some(next) = self.edit.next_kept_from(pos) {
                    self.playhead = next + 0.01;
                    return self.player.play(self.playhead, speed);
                }
            }
            _ if pos < self.edit.end - 0.02 => return,
            _ => {}
        }
        if self.loop_selection {
            self.playhead = self.edit.loop_start();
            self.player.play(self.playhead, speed);
        } else {
            self.pause();
            let last = self.edit.kept().last().map_or(self.end_preview(), |p| p.start.max(p.end - self.frame() / 2.));
            self.seek_to(last);
        }
    }

    fn key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let (m, k) = (key.modifiers, key.key.as_str());
        cx.notify();
        let cmd = kit::cmd(&m);
        let help_key = k == "?" || k == "/" && (cmd || m.shift);
        if self.help && help_key {
            return self.help = false;
        }
        if self.confirm || self.trash || self.help {
            if k == "escape" || k == "enter" && self.trash {
                (self.confirm, self.trash, self.help) = (false, false, false);
            }
            return;
        }
        match k {
            "w" if cmd => return self.close(window, cx),
            "s" if cmd => return self.save(cx),
            "z" if cmd && m.shift => return self.redo(),
            "y" if cmd => return self.redo(),
            "z" if cmd => return self.undo(),
            _ if help_key => return self.help = true,
            _ => {}
        }
        // The name field has the keys while it is being typed in.
        if m.control || m.alt || m.platform || !self.focus.is_focused(window) {
            return;
        }
        let at = self.playhead;
        match (k, m.shift) {
            ("space" | "k", _) => self.play_pause(),
            ("i", _) => self.set_start(at),
            ("o", _) => self.set_end(at),
            ("left", _) => self.seek_to(at - 5.),
            ("right", _) => self.seek_to(at + 5.),
            ("j", _) => self.seek_to(at - 10.),
            ("l", _) => self.seek_to(at + 10.),
            ("home", _) => self.seek_to(self.edit.start),
            ("end", _) => self.seek_to(self.end_preview()),
            ("r", _) => self.loop_selection = !self.loop_selection,
            ("s", _) => self.edit.split_at(at),
            ("delete" | "backspace", _) if self.selected.is_some() => self.remove_region(),
            ("delete" | "backspace", _) => self.edit.toggle_drop_at(at),
            ("up", _) => self.nudge_region(0.05),
            ("down", _) => self.nudge_region(-0.05),
            ("escape", _) => self.selected = None,
            ("c", _) => self.toggle_crop(),
            ("f", _) => self.grab_frame(cx),
            ("<", _) | (",", true) => self.set_speed(self.speed.saturating_sub(1)),
            (">", _) | (".", true) => self.set_speed(self.speed + 1),
            (",", false) => self.step_frame(-1.),
            (".", false) => self.step_frame(1.),
            ("+" | "=", _) => self.zoom_around(at, 2.),
            ("-", _) => self.zoom_around(at, 0.5),
            ("0", _) => self.set_view(0., self.duration()),
            _ => {}
        }
    }

    /// UNISIC_GPUI_TRIM_DO: one scripted step, a key by its name or "name:value".
    fn dev_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, value) = step.split_once(':').unwrap_or((step, ""));
        let number = value.parse::<f64>().unwrap_or(0.);
        match name {
            "seek" => self.seek_to(number),
            "aspect" => self.edit.aspect = (number as usize).min(ASPECTS.len() - 1),
            "size" => self.edit.short_side = (number as usize).min(SIZES.len() - 1),
            "crop" => self.edit.crop_pos = number.clamp(0., 1.),
            // frame:x:y:width:height
            "frame" => {
                let v: Vec<u32> = value.split(':').filter_map(|n| n.parse().ok()).collect();
                if let [x, y, w, h] = v[..] {
                    self.drag_frame([x, y, w, h], (0, 0), (0., 0.));
                }
            }
            "turn" => self.edit.turn(value != "left", self.size()),
            "flip" => self.edit.flip(value == "vertical", self.size()),
            // look:brightness:contrast:saturation
            "look" => {
                let v: Vec<i32> = value.split(':').filter_map(|n| n.parse().ok()).collect();
                if let [brightness, contrast, saturation] = v[..] {
                    self.edit.look = Look { brightness, contrast, saturation, ..self.edit.look };
                }
            }
            // fade:in:out in seconds
            "fade" => {
                if let Some((Ok(start), Ok(end))) = value.split_once(':').map(|(a, b)| (a.parse(), b.parse())) {
                    self.edit.fades = (start, end);
                }
            }
            "lossless" => self.set_lossless(true, cx),
            "gain" => self.edit.gains.iter_mut().for_each(|g| *g = number),
            // region:track:from:to:level
            "region" => {
                let v: Vec<f64> = value.split(':').filter_map(|n| n.parse().ok()).collect();
                if let [track, from, to, level] = v[..]
                    && let Some(regions) = self.edit.regions.get_mut(track as usize)
                {
                    self.selected = Some((track as usize, edit::paint(regions, from, to, level.clamp(0., 2.))));
                }
            }
            "name" => self.name = value.to_string(),
            "save" => self.save(cx),
            "undo" => self.undo(),
            "redo" => self.redo(),
            "close" => self.close(window, cx),
            "state" => eprintln!(
                "trim: {:.2}..{:.2} parts {:?} regions {:?} crop {:?} {:?} fades {:?} playhead {:.2} playing {} history {}/{} edited {} picture {} strip {} tracks {}",
                self.edit.start,
                self.edit.end,
                self.edit.parts().iter().map(|p| (p.start, p.end, p.kept)).collect::<Vec<_>>(),
                self.edit.regions.iter().map(|r| r.iter().map(|r| (r.from, r.to, r.level)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                self.crop(),
                self.edit.look,
                self.edit.fades,
                self.playhead,
                self.player.playing(),
                self.index,
                self.history.len(),
                self.edited(),
                self.picture.is_some(),
                matches!(self.strip, Loaded::Ready(_)),
                self.tracks().len(),
            ),
            // Anything else is a key, as typed: "space", "s", "delete", "i", "o".
            key => self.key(&Keystroke { key: key.into(), ..Default::default() }, window, cx),
        }
        cx.notify();
    }

    // Geometry. The layout is fixed against the window's size, so a pointer position maps
    // to the timeline without asking the elements where they ended up.

    fn track_w(window: &Window) -> f32 {
        (f32::from(window.viewport_size().width) - INSPECTOR_W - 40.).max(1.)
    }

    /// The picture's rectangle in the window: the source fitted into the preview box.
    fn picture_rect(&self, window: &Window) -> [f32; 4] {
        let (w, h) = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
        let (bw, bh) = ((w - INSPECTOR_W - 40.).max(1.), (h - TOP_H - self.dock_h() - 40.).max(1.));
        let (sw, sh) = (self.size().0.max(1) as f32, self.size().1.max(1) as f32);
        let fit = (bw / sw).min(bh / sh);
        [20. + (bw - sw * fit) / 2., TOP_H + 20. + (bh - sh * fit) / 2., sw * fit, sh * fit]
    }

    /// The tracks drawn as lanes: all but the mix, which the export rebuilds from them, and
    /// the silent ones.
    fn lanes(&self) -> Vec<usize> {
        self.tracks().iter().enumerate().filter(|&(i, t)| !t.mix && !self.silent.get(i).copied().unwrap_or(false)).map(|(i, _)| i).collect()
    }

    /// The lanes there is room for under the timeline.
    fn dock_lanes(&self) -> Vec<usize> {
        self.lanes().into_iter().take(LANES_MAX).collect()
    }

    fn lane_h(&self) -> f32 {
        let n = self.dock_lanes().len().max(1) as f32;
        ((LANES_H + LANE_GAP) / n - LANE_GAP).clamp(LANE_MIN, LANE_H).floor()
    }

    /// DOCK_H, and the lanes under the timeline after the dock's 12 px gap.
    fn dock_h(&self) -> f32 {
        match self.dock_lanes().len() as f32 {
            0. => DOCK_H,
            n => DOCK_H + 12. + n * self.lane_h() + (n - 1.) * LANE_GAP,
        }
    }

    fn time_at(&self, x: f32, window: &Window) -> f64 {
        (self.view_start + f64::from((x - 20.) / Self::track_w(window)) * self.view_len).clamp(0., self.duration())
    }

    fn x_of(&self, t: f64, window: &Window) -> f32 {
        if self.view_len > 0. { Self::track_w(window) * ((t - self.view_start) / self.view_len) as f32 } else { 0. }
    }

    fn press(&mut self, drag: Drag, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if matches!(drag, Drag::Handle { .. }) {
            self.pause();
        }
        self.drag = Some(drag);
        self.moved(at, window, cx);
    }

    fn moved(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let t = self.time_at(x, window);
        let Some(drag) = self.drag.clone() else { return };
        match drag {
            Drag::Scrub | Drag::Playhead => self.scrub_to(t),
            Drag::Handle { start: true } => {
                self.set_start(t);
                self.scrub_to(self.edit.start);
            }
            Drag::Handle { start: false } => {
                self.set_end(t);
                self.scrub_to(self.end_preview());
            }
            Drag::Selection { press_x, before, moving } => {
                if !moving && (x - press_x).abs() < 5. {
                    return;
                }
                let dt = f64::from((x - press_x) / Self::track_w(window)) * self.view_len;
                self.drag = Some(Drag::Selection { press_x, before: before.clone(), moving: true });
                self.player.pause();
                self.pause_asked = true;
                let length = before.end - before.start;
                let start = (before.start + dt).min(self.duration() - length).max(0.);
                let start = self.keys().map_or(start, |keys| trim::snap_start(keys, start, self.duration()));
                // The cuts travel with the selection they were made in.
                self.edit.shift_from(&before, start, self.duration());
                self.scrub_to(start);
            }
            Drag::Paint { track, anchor, press_x, before } => {
                let mut regions = before;
                self.selected = None;
                if (x - press_x).abs() >= 4. {
                    let (from, to) = (anchor.min(t), anchor.max(t));
                    if to - from >= MIN_REGION {
                        // A new part starts as recorded; the bar over it cuts it out or sets it louder or quieter.
                        self.selected = Some((track, edit::paint(&mut regions, from, to, 1.)));
                    }
                }
                if let Some(r) = self.edit.regions.get_mut(track) {
                    *r = regions;
                }
            }
            Drag::Level { track, index, press_y, level } => {
                if let Some(r) = self.edit.regions.get_mut(track).and_then(|r| r.get_mut(index)) {
                    r.level = (((level + f64::from(press_y - y) / 100.) * 20.).round() / 20.).clamp(0., 2.);
                }
            }
            Drag::Edge { track, index, start } => {
                let duration = self.duration();
                let Some(regions) = self.edit.regions.get_mut(track).filter(|r| index < r.len()) else { return };
                let before = if index > 0 { regions[index - 1].to } else { 0. };
                let after = regions.get(index + 1).map_or(duration, |r| r.from);
                let r = &mut regions[index];
                if start {
                    r.from = t.min(r.to - MIN_REGION).max(before);
                } else {
                    r.to = t.max(r.from + MIN_REGION).min(after);
                }
            }
            // A click that moves nothing keeps a fixed aspect.
            Drag::Frame { press, .. } if at == press && self.edit.aspect != CUSTOM => return,
            Drag::Frame { grab, press, before } => {
                let scale = f64::from(self.size().0) / f64::from(self.picture_rect(window)[2]);
                self.drag_frame(before, grab, (f64::from(at.x - press.x) * scale, f64::from(at.y - press.y) * scale));
            }
            Drag::Crop { press, pos } => {
                let [_, _, pw, ph] = self.picture_rect(window);
                let Some([_, _, cw, ch]) = self.crop() else { return };
                let fit = pw / self.size().0.max(1) as f32;
                let horizontal = cw < self.size().0;
                let slack = if horizontal { pw - cw as f32 * fit } else { ph - ch as f32 * fit };
                if slack > 0. {
                    self.edit.crop_pos = (pos + f64::from(((if horizontal { x } else { y }) - press) / slack)).clamp(0., 1.);
                }
            }
        }
        cx.notify();
    }

    fn released(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.time_at(f32::from(at.x), window);
        match self.drag.take() {
            Some(Drag::Handle { start }) => self.seek_to(if start { self.edit.start } else { self.end_preview() }),
            Some(Drag::Selection { moving: true, .. }) => self.seek_to(self.edit.start),
            Some(Drag::Selection { moving: false, .. }) => self.seek_to(t),
            Some(Drag::Playhead) => self.scrub_to(t),
            // A click on a lane, not a drag: it seeks, as one on the timeline does.
            Some(Drag::Paint { press_x, .. }) if (f32::from(at.x) - press_x).abs() < 4. => self.seek_to(t),
            _ => {}
        }
        cx.notify();
    }

    /// A press on a track's lane: an edge of a part resizes it, the part itself takes its
    /// level up or down, and anywhere else picks a new part.
    fn lane_press(&mut self, track: usize, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let x = f32::from(e.position.x) - 20.;
        let regions = self.edit.regions.get(track).cloned().unwrap_or_default();
        let span = |r: &Region| (self.x_of(r.from, window), self.x_of(r.to, window));
        // Edges first, at most a quarter of the part in so a narrow one still has a middle.
        let edge = regions.iter().enumerate().find_map(|(i, r)| {
            let (a, b) = span(r);
            let reach = ((b - a) / 4.).min(6.);
            if (x - a).abs() <= reach {
                Some((i, true))
            } else if (x - b).abs() <= reach {
                Some((i, false))
            } else {
                None
            }
        });
        let inside = regions.iter().position(|r| (span(r).0..=span(r).1).contains(&x));
        self.drag = Some(if let Some((index, start)) = edge {
            self.selected = Some((track, index));
            Drag::Edge { track, index, start }
        } else if let Some(index) = inside {
            self.selected = Some((track, index));
            Drag::Level { track, index, press_y: f32::from(e.position.y), level: regions[index].level }
        } else {
            self.selected = None;
            Drag::Paint { track, anchor: self.time_at(f32::from(e.position.x), window), press_x: f32::from(e.position.x), before: regions }
        });
        cx.notify();
    }

    fn region_mut(&mut self) -> Option<&mut Region> {
        let (track, i) = self.selected?;
        self.edit.regions.get_mut(track)?.get_mut(i)
    }

    fn remove_region(&mut self) {
        if let Some((track, i)) = self.selected.take()
            && let Some(regions) = self.edit.regions.get_mut(track)
            && i < regions.len()
        {
            regions.remove(i);
        }
    }

    fn toggle_cut(&mut self) {
        if let Some(r) = self.region_mut() {
            r.level = if r.level == 0. { 1. } else { 0. };
        }
    }

    /// Steps of 5%, 0 to 200%.
    fn nudge_region(&mut self, by: f64) {
        if let Some(r) = self.region_mut() {
            r.level = (((r.level + by) * 20.).round() / 20.).clamp(0., 2.);
        }
    }

    fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = e.delta.pixel_delta(px(120.));
        let (dx, dy) = (f32::from(delta.x) / 120., f32::from(delta.y) / 120.);
        // Shift+wheel pans, as a sideways wheel does; a plain wheel zooms around the pointer.
        let pan = if dx != 0. { dx } else if e.modifiers.shift { dy } else { 0. };
        if pan != 0. {
            self.set_view(self.view_start - f64::from(pan) * self.view_len * 0.1, self.view_len);
        } else if dy != 0. {
            self.zoom_around(self.time_at(f32::from(e.position.x), window), 1.25f64.powf(f64::from(dy)));
        }
        cx.notify();
    }
}

/// The gain slider: the section's width less the 40 px value and its 8 px gap.
/// The longest fade the sliders give, in seconds.
const FADE_MAX: f64 = 5.;
const GAIN_W: f32 = INSPECTOR_W - 1. - 40. - 48.;

fn fmt(s: f64) -> String {
    let s = if s.is_nan() { 0. } else { s.max(0.) };
    let m = (s / 60.).floor();
    // Hundredths: one frame at 30 to 60 fps is 0.02 to 0.03 s, so a frame step shows.
    format!("{m}:{:05.2}", s - m * 60.)
}

type Act = fn(&mut Trim, &mut Window, &mut Context<Trim>);

impl Trim {
    /// An icon button that stays where it is when it does not apply, dimmed and inert.
    #[allow(clippy::too_many_arguments)]
    fn tool(&self, icon: &'static str, icon_size: f32, (w, h): (f32, f32), tip: &'static str, enabled: bool, active: bool, cx: &mut Context<Self>, act: Act) -> gpui::AnyElement {
        if !enabled {
            return kit::icon_button_inert(icon, icon, icon_size).w(px(w)).h(px(h)).aria_label(tip).into_any_element();
        }
        kit::icon_button_tip(icon, icon, icon_size, active, tip, (w, h))
            .on_click(cx.listener(move |this, _, window, cx| {
                act(this, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn header(&self, frameless: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let file = self.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let saving = self.saving.as_ref().map(|s| s.progress.load(Relaxed));
        let save = kit::button("save", saving.map_or(tr("Save trimmed copy").to_string(), |p| format!("{} {p}%", tr("Saving…"))), "line-save", Variant::Filled, true)
            .h(px(30.))
            .rounded(px(7.))
            .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        let can_undo = self.index > 0 || self.edit != self.history[self.index];
        div()
            .h(px(TOP_H))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(unisic_kit::chrome::title_left(16.)))
            .pr(px(16.))
            .border_b_1()
            .border_color(HAIRLINE)
            // TrimWindow.qml's topBar: it moves the frameless window after 6 px, and a
            // double click maximizes. `chrome::own_title`: on macOS too.
            .when(frameless || cfg!(target_os = "macos"), |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, window, _| {
                        if e.click_count == 2 {
                            this.press = None;
                            unisic_kit::chrome::title_double_click(window);
                        } else {
                            this.press = Some(e.position);
                        }
                    }),
                )
                .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, _| {
                    if let Some(p) = this.press
                        && ((e.position.x - p.x).abs() > px(6.) || (e.position.y - p.y).abs() > px(6.))
                    {
                        this.press = None;
                        unisic_kit::chrome::start_move(window);
                    }
                }))
            })
            .when(!cfg!(target_os = "macos"), |d| d.child(img("unisic.svg").size(px(20.)).grayscale(cfg!(debug_assertions)).flex_none()))
            .child(kit::txt(13.).flex_none().font_weight(FontWeight::SEMIBOLD).child(trc("TrimWindow", "Trim recording")))
            .child(kit::txt(13.).flex_none().text_color(alpha(ACCENT, 0.35)).child("/"))
            .child(div().flex_1().min_w_0().flex().child({
                let tip: gpui::SharedString = self.path.to_string_lossy().into_owned().into();
                let line = (12. * LINE_HEIGHT).ceil();
                div().id("file").min_w_0().child(kit::txt(12.).font_family(FONT_MONO).overflow_hidden().whitespace_nowrap().text_ellipsis().child(file)).fade(
                    "file",
                    0.,
                    ANIM_FAST,
                    move |d, _, t| d.when(t > 0., |d| d.child(kit::hover_tip_over(tip.clone(), t, line))),
                )
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    // The controls take the press, so the bar under them does not move the window.
                    .occlude()
                    .child(self.tool("line-undo", 16., (34., 30.), tr("Undo (Ctrl+Z)"), can_undo, false, cx, |t, _, _| t.undo()))
                    .child(self.tool("line-redo", 16., (34., 30.), tr("Redo (Ctrl+Shift+Z)"), self.index + 1 < self.history.len(), false, cx, |t, _, _| t.redo()))
                    .child(self.tool("line-keyboard", 16., (34., 30.), tr("Keyboard shortcuts (?)"), true, false, cx, |t, _, _| t.help = true))
                    .child(self.tool("line-camera", 16., (34., 30.), tr("Open this frame in the editor (F)"), true, false, cx, |t, _, cx| t.grab_frame(cx)))
                    .child(self.tool("line-trash", 16., (34., 30.), tr("Delete (moves file to trash)"), self.saving.is_none(), false, cx, |t, _, _| t.trash = true))
                    .child(if self.can_save() { save.into_any_element() } else { kit::disabled(save, 0.4).into_any_element() })
                    .when(frameless, |d| {
                        d.child(
                            div()
                                .flex()
                                .gap(px(2.))
                                .child(self.tool("minus", 14., (34., 30.), tr("Minimize"), true, false, cx, |_, window, _| window.minimize_window()))
                                .child(self.tool("window", 13., (34., 30.), trc("TrimWindow", "Maximize"), true, false, cx, |_, window, _| window.zoom_window()))
                                .child(self.tool("close", 14., (34., 30.), tr("Close"), true, false, cx, |t, window, cx| t.close(window, cx))),
                        )
                    }),
            )
    }

    fn preview(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [px_, py, pw, ph] = self.picture_rect(window);
        let (bx, by) = (20., TOP_H + 20.);
        let fit = pw / self.size().0.max(1) as f32;
        let shade = alpha(MEDIA_BASE, 0.7);
        // Only while it plays: a still picture is there to be looked at.
        let black = (self.player.playing() && self.faded != Fades::default())
            .then(|| div().absolute().left(px(px_ - bx)).top(px(py - by)).w(px(pw)).h(px(ph)).bg(gpui::black()).opacity(1. - self.faded.level(self.playhead) as f32));
        let crop = self.edit.frame(self.size()).map(|before @ [cx_, cy, cw, ch]| {
            let (fx, fy, fw, fh) = (cx_ as f32 * fit, cy as f32 * fit, cw as f32 * fit, ch as f32 * fit);
            let (custom, horizontal) = (self.edit.aspect == CUSTOM, cw < self.size().0);
            let bar = |x: f32, y: f32, w: f32, h: f32| div().absolute().left(px(x)).top(px(y)).w(px(w.max(0.))).h(px(h.max(0.))).bg(shade);
            let dragging = matches!(self.drag, Some(Drag::Crop { .. } | Drag::Frame { grab: (0, 0), .. }));
            // Within a quarter of a small frame, so its middle still moves it.
            let reach = (fw.min(fh) / 4.).min(9.);
            // The corners after the edges: they win where the two meet.
            let handles = [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)].map(|grab: (i8, i8)| {
                let along = |g: i8, from: f32, length: f32| match g {
                    0 => (from, length),
                    g => (from + if g > 0 { length } else { 0. } - reach, reach * 2.),
                };
                let ((x, w), (y, h)) = (along(grab.0, fx, fw), along(grab.1, fy, fh));
                let mark = |g: i8, length: f32| (length - 8.) * f32::from(g + 1) / 2.;
                let label = match grab {
                    (-1, 0) => tr("Crop, left edge"),
                    (1, 0) => tr("Crop, right edge"),
                    (0, -1) => tr("Crop, top edge"),
                    (0, 1) => tr("Crop, bottom edge"),
                    _ => "",
                };
                let zone = div()
                    .id(("crop-handle", ((grab.0 + 1) * 3 + grab.1 + 1) as usize))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .cursor(match grab {
                        (0, _) => CursorStyle::ResizeUpDown,
                        (_, 0) => CursorStyle::ResizeLeftRight,
                        (a, b) if a == b => CursorStyle::ResizeUpLeftDownRight,
                        _ => CursorStyle::ResizeUpRightDownLeft,
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            // The frame under the handle would take the press for itself.
                            cx.stop_propagation();
                            this.press(Drag::Frame { grab, press: e.position, before }, e.position, window, cx);
                        }),
                    );
                let zone = if label.is_empty() {
                    zone
                } else {
                    let at = if grab.0 != 0 { cx_ + if grab.0 > 0 { cw } else { 0 } } else { cy + if grab.1 > 0 { ch } else { 0 } };
                    let step = |by: f64| {
                        let this = cx.weak_entity();
                        move |_: Option<&gpui::accesskit::ActionData>, _: &mut Window, cx: &mut App| {
                            let _ = this.update(cx, |this, cx| {
                                this.drag_frame(before, grab, (by, by));
                                cx.notify();
                            });
                        }
                    };
                    zone.role(gpui::Role::Slider)
                        .aria_label(label)
                        .aria_numeric_value(f64::from(at))
                        .on_a11y_action(gpui::AccessibleAction::Increment, step(10.))
                        .on_a11y_action(gpui::AccessibleAction::Decrement, step(-10.))
                };
                (zone, div().absolute().left(px(fx + mark(grab.0, fw))).top(px(fy + mark(grab.1, fh))).size(px(8.)).bg(rgb(ACCENT)))
            });
            let (zones, marks): (Vec<_>, Vec<_>) = handles.into_iter().unzip();
            div()
                .absolute()
                .left(px(px_ - bx))
                .top(px(py - by))
                .w(px(pw))
                .h(px(ph))
                .child(bar(0., 0., fx, ph))
                .child(bar(fx + fw, 0., pw - fx - fw, ph))
                .child(bar(fx, 0., fw, fy))
                .child(bar(fx, fy + fh, fw, ph - fy - fh))
                .child(
                    div()
                        .id("crop")
                        .absolute()
                        .left(px(fx))
                        .top(px(fy))
                        .w(px(fw))
                        .h(px(fh))
                        .border_2()
                        .border_color(rgb(ACCENT))
                        .cursor(if dragging { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                let press = f32::from(if horizontal { e.position.x } else { e.position.y });
                                let drag = if custom { Drag::Frame { grab: (0, 0), press: e.position, before } } else { Drag::Crop { press, pos: this.edit.crop_pos } };
                                this.press(drag, e.position, window, cx);
                            }),
                        ),
                )
                .children(marks)
                .children(zones)
        });
        let edge = match self.drag {
            Some(Drag::Handle { start: false }) => Some(arg(tr("Last frame · %1"), &[&fmt(self.edit.end)])),
            Some(Drag::Handle { start: true } | Drag::Selection { moving: true, .. }) => Some(arg(tr("First frame · %1"), &[&fmt(self.edit.start)])),
            _ => None,
        };
        div()
            .absolute()
            .left(px(bx))
            .top(px(20.))
            .right(px(20.))
            .bottom(px(self.dock_h() + 20.))
            .rounded(px(RADIUS_M))
            .bg(rgb(MEDIA_BASE))
            .overflow_hidden()
            .children(self.picture.clone().map(|p| img(p).absolute().left(px(px_ - bx)).top(px(py - by)).w(px(pw)).h(px(ph)).object_fit(ObjectFit::Fill)))
            .children(black)
            .children(crop)
            .children(edge.map(|text| {
                div().absolute().left_0().right_0().bottom(px(SPACING_M)).flex().justify_center().child(
                    div()
                        .px(px(SPACING_M))
                        .py(px(SPACING_S / 2.))
                        .rounded_full()
                        .bg(alpha(MEDIA_BASE, 0.72))
                        .child(kit::txt(FONT_S).font_weight(FontWeight::SEMIBOLD).text_color(rgb(ACCENT)).child(text)),
                )
            }))
    }

    fn transport(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (at, edit) = (self.playhead, &self.edit);
        let part = edit.part_at(at);
        let restores = part.is_some_and(|p| !p.kept);
        let can_drop = edit.parts().len() > 1 && part.is_some() && (restores || edit.kept().len() > 1);
        let can_split = at > edit.start + 0.1 && at < edit.end - 0.1;
        let speed = combo_box("speed", SPEED_NAMES, self.speed).w(px(76.)).h(px(30.)).on_select(cx.listener(|this, &ix: &usize, _, cx| {
            this.set_speed(ix);
            cx.notify();
        }));
        div()
            .h(px(32.))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(self.tool(if self.player.playing() { "pause" } else { "play" }, 18., (34., 32.), tr("Play the selection (Space, K)"), true, false, cx, |t, _, _| t.play_pause()))
                    .child(self.tool("media-repeat", 18., (34., 32.), tr("Loop the selection (R)"), true, self.loop_selection, cx, |t, _, _| t.loop_selection = !t.loop_selection))
                    .child(div().w(px(8.)))
                    .child(kit::txt(12.).font_family(FONT_MONO).child(arg(tr("%1 / %2"), &[&fmt(at), &fmt(self.duration())])))
                    .child(div().w(px(4.)))
                    .child(speed),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.tool("line-minus", 16., (30., 30.), tr("Zoom out (-)"), self.view_len < self.duration(), false, cx, |t, _, _| t.zoom_around(t.playhead, 0.5)))
                    .child(self.tool("line-plus", 16., (30., 30.), tr("Zoom in on the timeline (+, mouse wheel)"), self.view_len > self.duration().min(1.), false, cx, |t, _, _| t.zoom_around(t.playhead, 2.)))
                    .child(self.tool("line-crop", 16., (30., 30.), tr("Crop freely (C)"), self.size().0 > 0 && self.size().1 > 0, edit.aspect == CUSTOM, cx, |t, _, _| t.toggle_crop()))
                    .child(self.tool("line-cut", 16., (30., 30.), tr("Split at the playhead (S)"), can_split, false, cx, |t, _, _| t.edit.split_at(t.playhead)))
                    .child(self.tool(if restores { "line-undo" } else { "line-trash" }, 16., (30., 30.), if restores { tr("Restore this part (Del)") } else { tr("Remove this part (Del)") }, can_drop, false, cx, |t, _, _| t.edit.toggle_drop_at(t.playhead)))
                    .child(self.tool("line-mark-in", 16., (30., 30.), tr("Set start (I)"), true, false, cx, |t, _, _| t.set_start(t.playhead)))
                    .child(self.tool("line-mark-out", 16., (30., 30.), tr("Set end (O)"), true, false, cx, |t, _, _| t.set_end(t.playhead))),
            )
    }

    fn timeline(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = Self::track_w(window);
        let x = |t: f64| self.x_of(t, window);
        let (x0, x1) = (x(self.edit.start), x(self.edit.end));
        let in_view = |x: f32| (-1. ..=width + 1.).contains(&x);
        let band = |left: f32, w: f32| div().absolute().left(px(left)).top_0().w(px(w.max(0.))).h_full();

        // The strip's tiles are 72 px tall; each cell shows the tile nearest its own time.
        let cells: Vec<gpui::AnyElement> = match &self.strip {
            Loaded::Ready((strip, tiles)) => {
                let tile_w = (72. * self.probe.width.max(1) as f32 / self.probe.height.max(1) as f32).round();
                let cell_w = (tile_w * TRACK_H / 72.).round().max(16.);
                let source: Arc<Path> = strip.0.clone().into();
                (0..(width / cell_w).ceil() as usize)
                    .map(|i| {
                        let t = self.time_at(20. + (i as f32 + 0.5) * cell_w, window);
                        let tile = ((t / self.duration().max(0.001) * f64::from(*tiles)) as u32).min(tiles - 1);
                        let whole = img(source.clone()).absolute().left(px(-(tile as f32) * cell_w)).top_0().w(px(*tiles as f32 * cell_w)).h(px(TRACK_H));
                        div().absolute().left(px(i as f32 * cell_w)).top_0().w(px(cell_w)).h_full().overflow_hidden().child(whole).into_any_element()
                    })
                    .collect()
            }
            other => {
                let text = if matches!(other, Loaded::Failed) { tr("No thumbnails for this file") } else { tr("Loading thumbnails…") };
                vec![div().size_full().flex().items_center().justify_center().child(kit::txt(FONT_S).text_color(TEXT_TERTIARY).child(text)).into_any_element()]
            }
        };
        let parts = self.edit.parts();
        let dropped = parts.iter().filter(|p| !p.kept).map(|p| {
            band(x(p.start), x(p.end) - x(p.start))
                .bg(alpha(MEDIA_BASE, 0.78))
                .flex()
                .items_center()
                .justify_center()
                .child(div().w_full().mx(px(4.)).h(px(2.)).bg(alpha(ACCENT, 0.45)))
        });
        let cuts = parts.iter().skip(1).map(|p| band(x(p.start) - 1., 2.).bg(rgb(ACCENT)));
        // Keyframe ticks, thinned to one per 3 px.
        let mut last = -3.;
        let ticks: Vec<_> = self
            .keys()
            .unwrap_or(&[])
            .iter()
            .map(|k| x(*k))
            .take_while(|kx| *kx <= width)
            .filter(|kx| {
                let keep = *kx >= 0. && *kx - last >= 3.;
                if keep {
                    last = *kx;
                }
                keep
            })
            .map(|kx| div().absolute().left(px(kx)).bottom_0().w(px(1.)).h(px(7.)).bg(TEXT_SECONDARY).opacity(0.8))
            .collect();
        let moving = matches!(self.drag, Some(Drag::Selection { moving: true, .. }));
        // A screen reader's step on the playhead or a handle: a second, as the original.
        let me = cx.weak_entity();
        let step = move |f: Box<dyn Fn(&mut Self)>| {
            let me = me.clone();
            move |_: Option<&gpui::accesskit::ActionData>, _: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |this, cx| {
                    f(this);
                    cx.notify();
                });
            }
        };
        let track = div()
            .id("track")
            // The keys scrub at window level; this reports the value and names those keys.
            .role(gpui::Role::Slider)
            .aria_label(tr("Playhead"))
            .aria_description(arg(tr("%1 of %2 seconds. Arrow keys scrub, Home and End jump."), &[&format_args!("{:.1}", self.playhead), &format_args!("{:.1}", self.duration())]))
            .aria_numeric_value(self.playhead)
            .on_a11y_action(gpui::AccessibleAction::Increment, step(Box::new(|this| this.seek_to(this.playhead + 1.))))
            .on_a11y_action(gpui::AccessibleAction::Decrement, step(Box::new(|this| this.seek_to(this.playhead - 1.))))
            .absolute()
            .inset_0()
            .rounded(px(8.))
            .bg(card_fill(rgb(SURFACE_HI)))
            .overflow_hidden()
            .when(moving, |d| d.cursor(CursorStyle::ClosedHand))
            .children(cells)
            .child(band(0., x0).bg(alpha(MEDIA_BASE, 0.66)))
            .child(band(x1, width - x1).bg(alpha(MEDIA_BASE, 0.66)))
            .children(dropped)
            .child(band(x0, x1 - x0).border_2().border_color(rgb(ACCENT)).when(!moving, |d| d.cursor(CursorStyle::OpenHand)))
            .children(cuts)
            .children(ticks)
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| this.wheel(e, window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    let x = f32::from(e.position.x) - 20.;
                    let inside = x >= this.x_of(this.edit.start, window) && x <= this.x_of(this.edit.end, window);
                    // A selection that is the whole file has nowhere to move: the press scrubs.
                    if inside && this.edit.end - this.edit.start < this.duration() - 0.01 {
                        this.drag = Some(Drag::Selection { press_x: f32::from(e.position.x), before: this.edit.clone(), moving: false });
                        this.focus.focus(window, cx);
                    } else {
                        let t = this.time_at(f32::from(e.position.x), window);
                        this.seek_to(t);
                        this.press(Drag::Scrub, e.position, window, cx);
                    }
                }),
            );
        let head_x = x(self.playhead);
        let playhead = in_view(head_x).then(|| {
            div()
                .id("playhead")
                .absolute()
                .left(px(head_x - 8.))
                .top(px(-6.))
                .w(px(16.))
                .h(px(TRACK_H + 10.))
                .flex()
                .justify_center()
                .cursor(CursorStyle::ResizeLeftRight)
                .child(div().w(px(2.)).h_full().bg(rgb(TEXT_PRIMARY)))
                .child(div().absolute().top_0().left(px(3.)).size(px(10.)).rounded_full().bg(rgb(TEXT_PRIMARY)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.press(Drag::Playhead, e.position, window, cx);
                    }),
                )
        });
        let handles = [true, false].map(|start| {
            let hx = if start { x0 } else { x1 };
            let held = matches!(self.drag, Some(Drag::Handle { start: s }) if s == start);
            in_view(hx).then(|| {
                // A fat target around a thin handle.
                let (name, at, says) = if start {
                    (tr("Trim start"), self.edit.start, tr("%1 seconds. Press I to move it to the playhead."))
                } else {
                    (tr("Trim end"), self.edit.end, tr("%1 seconds. Press O to move it to the playhead."))
                };
                let by = |d: f64| step(Box::new(move |t: &mut Self| if start { t.set_start(t.edit.start + d) } else { t.set_end(t.edit.end + d) }));
                div()
                    .id(if start { "in" } else { "out" })
                    .role(gpui::Role::Slider)
                    .aria_label(name)
                    .aria_description(arg(says, &[&format_args!("{at:.1}")]))
                    .aria_numeric_value(at)
                    .on_a11y_action(gpui::AccessibleAction::Increment, by(1.))
                    .on_a11y_action(gpui::AccessibleAction::Decrement, by(-1.))
                    .absolute()
                    .left(px(hx - 12.))
                    .top(px(-10.))
                    .w(px(24.))
                    .h(px(TRACK_H + 20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .child(
                        div()
                            .w(px(12.))
                            .h(px(TRACK_H + 8.))
                            .rounded(px(4.))
                            .bg(if held { lighter(ACCENT, 1.2) } else { rgb(ACCENT) })
                            .border_1()
                            .border_color(rgb(BACKGROUND))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().w(px(2.)).h(px(16.)).rounded(px(1.)).bg(alpha(TEXT_ON_ACCENT, 0.7))),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.focus.focus(window, cx);
                            this.pause();
                            // The handle moves only once the pointer does: a press alone must not nudge it.
                            this.drag = Some(Drag::Handle { start });
                            cx.notify();
                        }),
                    )
            })
        });
        div().relative().w_full().h(px(TRACK_H)).child(track).children(playhead).children(handles.into_iter().flatten())
    }

    fn inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let section = |title: &str| {
            div().w_full().border_t_1().border_color(HAIRLINE).child(div().px(px(20.)).pt(px(16.)).pb(px(18.)).flex().flex_col().gap(px(12.)).child(kit::section_label(title)))
        };
        // Rows go into the padded column, the section's only child.
        let rows = |section: gpui::Div, rows: Vec<gpui::AnyElement>| {
            section.child(div().mt(px(-18.)).px(px(20.)).pb(px(18.)).flex().flex_col().gap(px(12.)).children(rows))
        };
        let time = |t: f64| kit::txt(12.).font_family(FONT_MONO).child(fmt(t));
        let me = cx.entity().downgrade();
        let name = text_field("clip-name", self.name.clone(), tr("Name (optional)"), "").w_full();
        let name = name.role(gpui::Role::TextInput).aria_label(tr("Clip name")).aria_description(tr("Becomes the file name, next to the recording."));
        let name = name.on_change(move |text, _, cx| {
            let _ = me.update(cx, |this, _| this.name = text.to_string());
        });
        let aspect = combo_box("aspect", &["As recorded", "Landscape 16:9", "Vertical 9:16", "Square 1:1", "Custom"], self.edit.aspect)
            .label(|_, l| tr(l))
            .w(px(170.))
            .on_select(cx.listener(|this, &ix: &usize, _, cx| {
                if ix == CUSTOM {
                    this.edit.free_crop(this.size());
                } else {
                    this.edit.aspect = ix;
                }
                cx.notify();
            }));
        let sizes = combo_box("size", &["As recorded", "1080p", "720p", "480p"], self.edit.short_side).label(|_, l| tr(l)).w(px(170.)).on_select(cx.listener(|this, &ix: &usize, _, cx| {
            this.edit.short_side = ix;
            cx.notify();
        }));
        // The kit's slider reports its share on a press and on every step of a drag.
        // The box around it carries the name, as the capture preview's opacity slider.
        let slide = |id: (&'static str, usize), name: String, ratio: f64, w: f32, set: fn(&mut Self, usize, f64), cx: &mut Context<Self>| {
            let (this, i) = (cx.weak_entity(), id.1);
            let slider = kit::slider(id, ratio as f32).w(px(w)).on_change(move |ratio, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    set(this, i, f64::from(ratio));
                    cx.notify();
                });
            });
            div().id((id.0, i + 1000)).role(gpui::Role::Slider).aria_label(name).aria_numeric_value(ratio).child(slider)
        };
        let has_size = self.probe.width > 0;
        let across = self.crop().is_some_and(|[_, _, cw, _]| cw < self.size().0);
        let frame = if across { tr("Frame position, left to right") } else { tr("Frame position, top to bottom") };
        let position = slide(("crop-pos", 0), frame.into(), self.edit.crop_pos, 150., |this, _, ratio| this.edit.crop_pos = (ratio * 100.).round() / 100., cx);
        // A crop drawn by hand is moved in the picture: it has two axes, not one.
        let custom = self.edit.custom.filter(|_| self.edit.aspect == CUSTOM);
        let position = match custom {
            Some([x, y, ..]) => kit::inspector_row(trc("TrimWindow", "Position"), "", kit::txt(12.).font_family(FONT_MONO).child(format!("{x}, {y}"))),
            None => kit::inspector_row(trc("TrimWindow", "Position"), "", position),
        };
        let cropped = custom.or(self.crop()).map_or(String::new(), |[_, _, w, h]| format!("{} × {}", w & !1, h & !1));
        let turns = div()
            .flex()
            .gap(px(4.))
            .child(self.tool("object-rotate-left", 16., (30., 30.), tr("Rotate left"), has_size, false, cx, |t, _, _| t.edit.turn(false, t.size())))
            .child(self.tool("object-rotate-right", 16., (30., 30.), tr("Rotate right"), has_size, false, cx, |t, _, _| t.edit.turn(true, t.size())))
            .child(self.tool("object-flip-horizontal", 16., (30., 30.), tr("Flip horizontally"), has_size, false, cx, |t, _, _| t.edit.flip(false, t.size())))
            .child(self.tool("object-flip-vertical", 16., (30., 30.), tr("Flip vertically"), has_size, false, cx, |t, _, _| t.edit.flip(true, t.size())));
        // A slider under its name, the value beside it.
        let labeled = |name: &'static str, slider: gpui::Stateful<gpui::Div>, value: String| {
            let value = kit::txt(12.).w(px(40.)).flex().justify_end().font_family(FONT_MONO).text_color(TEXT_SECONDARY).child(value);
            let row = div().w_full().flex().items_center().gap(px(8.)).child(slider).child(value);
            div().w_full().flex().flex_col().gap(px(6.)).child(kit::inspector_row(name, "", div())).child(row).into_any_element()
        };
        let look = self.edit.look;
        let mut colors: Vec<gpui::AnyElement> = [(tr("Brightness"), look.brightness), (tr("Contrast"), look.contrast), (tr("Saturation"), look.saturation)]
            .into_iter()
            .enumerate()
            .map(|(i, (name, value))| {
                let slider = slide(
                    ("look", i),
                    name.into(),
                    f64::from(value + 100) / 200.,
                    GAIN_W,
                    |this, i, ratio| {
                        let v = (ratio * 200. - 100.).round() as i32;
                        let look = &mut this.edit.look;
                        *[&mut look.brightness, &mut look.contrast, &mut look.saturation][i] = if v.abs() < 4 { 0 } else { v };
                    },
                    cx,
                );
                labeled(name, slider, if value > 0 { format!("+{value}") } else { value.to_string() })
            })
            .collect();
        let neutral = Look { brightness: 0, contrast: 0, saturation: 0, ..look };
        let reset = kit::button("look-reset", tr("Reset"), "", kit::Variant::Tonal, true);
        colors.push(if look == neutral {
            kit::disabled(reset, 0.4).into_any_element()
        } else {
            reset
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit.look = neutral;
                    cx.notify();
                }))
                .into_any_element()
        });
        let fades: Vec<gpui::AnyElement> = [(tr("Fade in"), self.edit.fades.0), (tr("Fade out"), self.edit.fades.1)]
            .into_iter()
            .enumerate()
            .map(|(i, (name, value))| {
                let slider = slide(
                    ("fade", i),
                    name.into(),
                    value / FADE_MAX,
                    GAIN_W,
                    |this, i, ratio| {
                        let v = (ratio * FADE_MAX * 10.).round() / 10.;
                        *[&mut this.edit.fades.0, &mut this.edit.fades.1][i] = v;
                    },
                    cx,
                );
                labeled(name, slider, format!("{value:.1} s"))
            })
            .collect();
        let plain = self.plain_cut();
        let lossless_sub = if self.gif {
            tr("A GIF is always re-rendered, so the cut lands on the exact frame.")
        } else if look != Look::default() || self.edit.fades != (0., 0.) {
            tr("Fades, a turned picture and changed colors are re-encoded, so this is off.")
        } else if !plain {
            tr("Removed parts, a frame or a size are re-encoded, so this is off.")
        } else if !self.lossless {
            tr("Off: the selection is re-encoded and starts on the exact frame.")
        } else {
            match self.keyframes {
                Loaded::Busy | Loaded::Idle => tr("Reading keyframes…"),
                Loaded::Ready(_) => tr("On: copies the streams, so the start snaps to a keyframe (ticks)."),
                Loaded::Failed => tr("No keyframes found - saving will re-encode instead."),
            }
        };
        let on = self.lossless && plain;
        let can_copy = !self.gif && plain;
        let switch = if can_copy {
            kit::mini_switch("lossless", on)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_lossless(!on, cx);
                    cx.notify();
                }))
                .into_any_element()
        } else {
            kit::mini_switch_inert("lossless", on).into_any_element()
        };
        let lossless = kit::inspector_row_full(tr("Fast lossless cut"), lossless_sub, switch);
        let tracks = self.tracks();
        let audio = (!tracks.is_empty()).then(|| {
            let mut list: Vec<gpui::AnyElement> = Vec::new();
            if tracks.iter().any(|t| t.mix) {
                list.push(kit::txt(FONT_S).text_color(TEXT_TERTIARY).child(tr("(the mix track is rebuilt from the tracks below)")).into_any_element());
            }
            let hint = match tracks.len() {
                1 => tr("Everything was recorded into one sound track. To edit the game, your voice and each app on a lane of its own, turn on Separate audio tracks before recording."),
                _ => tr("Drag across a track under the timeline to pick a part of it, then cut it out or make it louder or quieter with the buttons over it."),
            };
            list.push(kit::txt(FONT_S).text_color(TEXT_TERTIARY).child(hint).into_any_element());
            for (i, track) in self.lanes().into_iter().map(|i| (i, &tracks[i])) {
                let kept = !self.edit.muted.get(i).copied().unwrap_or(false);
                let gain = self.edit.gains.get(i).copied().unwrap_or(1.);
                let toggle = kit::mini_switch(("track", i), kept).aria_label(arg(tr("Keep track %1"), &[&track.label])).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(muted) = this.edit.muted.get_mut(i) {
                        *muted = kept;
                    }
                    cx.notify();
                }));
                let slider = slide(
                    ("gain", i),
                    arg(tr("Volume of %1"), &[&track.label]),
                    gain / 2.,
                    GAIN_W,
                    |this, i, ratio| {
                        if let Some(gain) = this.edit.gains.get_mut(i) {
                            // Steps of 5%.
                            *gain = ((ratio * 2. / 0.05).round() * 5.).round() / 100.;
                        }
                    },
                    cx,
                );
                let value = kit::txt(12.).w(px(40.)).flex().justify_end().font_family(FONT_MONO).text_color(TEXT_SECONDARY);
                let value = value.child(if kept { format!("{}%", (gain * 100.).round()) } else { trc("TrimWindow", "off").to_string() });
                let row = div().w_full().flex().items_center().gap(px(8.));
                let row = if kept { row.child(slider).child(value) } else { row.child(kit::disabled(div().child(slider), 0.5)).child(value) };
                let part = self.selected.filter(|s| s.0 == i).and_then(|(_, index)| self.edit.regions.get(i)?.get(index).copied());
                let part = part.map(|r| {
                    let level = slide(
                        ("part", i),
                        arg(tr("Level of this part of %1"), &[&track.label]),
                        r.level / 2.,
                        GAIN_W - 34.,
                        |this, _, ratio| {
                            if let Some(r) = this.region_mut() {
                                r.level = ((ratio * 2. * 20.).round() / 20.).clamp(0., 2.);
                            }
                        },
                        cx,
                    );
                    let value = kit::txt(12.).w(px(40.)).flex().justify_end().font_family(FONT_MONO).text_color(TEXT_SECONDARY);
                    let value = value.child(if r.level == 0. { trc("TrimWindow", "off").to_string() } else { format!("{}%", (r.level * 100.).round()) });
                    let remove = self.tool("line-undo", 14., (26., 26.), tr("Restore this part (Del)"), true, false, cx, |t, _, _| t.remove_region());
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(kit::txt(12.).font_family(FONT_MONO).text_color(rgb(ACCENT)).child(arg(tr("%1 to %2"), &[&fmt(r.from), &fmt(r.to)])))
                        .child(div().w_full().flex().items_center().gap(px(8.)).child(level).child(value).child(remove))
                });
                list.push(div().w_full().flex().flex_col().gap(px(6.)).child(kit::inspector_row(track.label.clone(), "", toggle)).child(row).children(part).into_any_element());
            }
            rows(section(tr("Audio tracks")), list)
        });
        let head = div()
            .h(px(70.))
            .px(px(20.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().size(px(36.)).flex_none().rounded(px(9.)).bg(control_fill(rgb(SECONDARY))).flex().items_center().justify_center().child(kit::icon("line-cut", 18.).text_color(rgb(ACCENT))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(kit::txt(14.).font_weight(FontWeight::SEMIBOLD).child(tr("Selection")))
                    .child(kit::txt(FONT_S).text_color(TEXT_SECONDARY).child(arg(tr("%1 of %2"), &[&fmt(self.edit.kept_length()), &fmt(self.duration())]))),
            );
        div()
            .id("inspector")
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(INSPECTOR_W))
            .bg(bar(SURFACE))
            .border_l_1()
            .border_color(HAIRLINE)
            .overflow_y_scroll()
            .child(head)
            .child(rows(section(tr("Clip")), vec![name.into_any_element()]))
            .child(rows(
                section(tr("Frame")),
                vec![
                    kit::inspector_row(tr("Aspect"), cropped, if has_size { aspect.into_any_element() } else { kit::disabled(div().child(aspect.inert(true)), 1.).into_any_element() }).into_any_element(),
                    if custom.is_some() || self.crop().is_some() { position.into_any_element() } else { kit::disabled(position, 0.5).into_any_element() },
                    kit::inspector_row(trc("TrimWindow", "Size"), "", sizes).into_any_element(),
                    kit::inspector_row(tr("Rotate and flip"), "", turns).into_any_element(),
                ],
            ))
            .child(rows(section(tr("Colors")), colors))
            .child(rows(section(tr("Fades")), fades))
            .child(rows(
                section(tr("Range")),
                vec![kit::inspector_row(trc("TrimWindow", "Start"), "", time(self.edit.start)).into_any_element(), kit::inspector_row(tr("End"), "", time(self.edit.end)).into_any_element()],
            ))
            .child(rows(section(trc("TrimWindow", "Saving")), vec![if can_copy { lossless.into_any_element() } else { kit::disabled(lossless, 0.5).into_any_element() }]))
            .children(audio)
    }

    /// A lane per track under the timeline: its sound as recorded (faint) and as it will be
    /// saved, the parts cut or set louder or quieter, and the selection as the timeline shows it.
    fn lanes_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let lanes = self.dock_lanes();
        if lanes.is_empty() {
            return None;
        }
        let (width, h) = (Self::track_w(window), self.lane_h());
        let x = |t: f64| self.x_of(t, window);
        let (x0, x1) = (x(self.edit.start), x(self.edit.end));
        let band = |left: f32, w: f32| div().absolute().left(px(left)).top_0().w(px(w.max(0.))).h_full();
        let peaks = if let Loaded::Ready(peaks) = &self.peaks { Some(peaks.clone()) } else { None };
        let duration = self.duration().max(0.001);
        let head_x = x(self.playhead);
        let parts = self.edit.parts();
        let tracks = self.tracks();
        let me = cx.weak_entity();
        let bar = self.part_bar(&lanes, width, h, window, cx);
        let rows = lanes.into_iter().map(|track| {
            let label = tracks[track].label.clone();
            let regions = self.edit.regions.get(track).map_or(&[][..], Vec::as_slice);
            let muted = self.edit.muted.get(track).copied().unwrap_or(false);
            let gain = if muted { 0. } else { self.edit.gains.get(track).copied().unwrap_or(1.) };
            // 2 px columns, each the loudest bin under it, as recorded and as it will sound.
            let columns: Vec<(f32, f32)> = match peaks.as_ref().and_then(|p| p.get(track)).filter(|b| !b.is_empty()) {
                Some(bins) => {
                    let n = bins.len();
                    (0..(width / 2.).ceil() as usize)
                        .map(|c| {
                            let (a, b) = (self.time_at(20. + c as f32 * 2., window), self.time_at(22. + c as f32 * 2., window));
                            let i = ((a / duration * n as f64) as usize).min(n - 1);
                            let j = ((b / duration * n as f64).ceil() as usize).clamp(i + 1, n);
                            let peak = bins[i..j].iter().fold(0f32, |m, v| m.max(*v));
                            (peak, peak * (gain * trim::level_at(regions, (a + b) / 2.)) as f32)
                        })
                        .collect()
                }
                None => Vec::new(),
            };
            let wave = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let mid = f32::from(bounds.size.height) / 2.;
                    for (c, (raw, out)) in columns.iter().enumerate() {
                        let left = bounds.origin.x + px(c as f32 * 2.);
                        let mut bar = |v: f32, color: gpui::Rgba| {
                            let half = (v * mid).max(0.5).min(mid);
                            window.paint_quad(fill(Bounds::new(point(left, bounds.origin.y + px(mid - half)), size(px(1.5), px(half * 2.))), color));
                        };
                        bar(*raw, alpha(ACCENT, 0.18));
                        bar(*out, alpha(ACCENT, 0.8));
                    }
                },
            )
            .absolute()
            .inset_0();
            let shade = parts.iter().filter(|p| !p.kept).map(|p| band(x(p.start), x(p.end) - x(p.start)).bg(alpha(MEDIA_BASE, 0.6)));
            let bands = regions.iter().enumerate().map(|(i, r)| {
                let (a, b) = (x(r.from), x(r.to));
                let selected = self.selected == Some((track, i));
                let me = me.clone();
                let nudge = move |by: f64| {
                    let me = me.clone();
                    move |_: Option<&gpui::accesskit::ActionData>, _: &mut Window, cx: &mut App| {
                        let _ = me.update(cx, |this, cx| {
                            this.selected = Some((track, i));
                            this.nudge_region(by);
                            cx.notify();
                        });
                    }
                };
                let edge = |left: bool| div().absolute().top_0().h_full().w(px(6.)).when(left, |d| d.left(px(-3.))).when(!left, |d| d.right(px(-3.))).cursor(CursorStyle::ResizeLeftRight);
                let line = h * (1. - (r.level / 2.) as f32);
                let level = if r.level == 0. { trc("TrimWindow", "off").to_string() } else { format!("{}%", (r.level * 100.).round()) };
                band(a, b - a)
                    .id(("part", track * 10_000 + i))
                    .role(gpui::Role::Slider)
                    .aria_label(arg(tr("Part of %1, %2 to %3"), &[&label, &fmt(r.from), &fmt(r.to)]))
                    .aria_numeric_value(r.level * 100.)
                    .on_a11y_action(gpui::AccessibleAction::Increment, nudge(0.05))
                    .on_a11y_action(gpui::AccessibleAction::Decrement, nudge(-0.05))
                    .bg(if r.level < 1. { alpha(MEDIA_BASE, 0.45) } else { alpha(ACCENT, 0.16) })
                    .border_1()
                    .border_color(if selected { rgb(ACCENT) } else { alpha(ACCENT, 0.35) })
                    .cursor(CursorStyle::ResizeUpDown)
                    .child(div().absolute().left_0().right_0().top(px((line - 1.).min(h - 2.).max(0.))).h(px(2.)).bg(rgb(ACCENT)))
                    .when(b - a > 34., |d| d.child(div().absolute().left(px(4.)).top(px(1.)).child(kit::txt(10.).font_family(FONT_MONO).text_color(rgb(TEXT_PRIMARY)).child(level))))
                    .child(edge(true))
                    .child(edge(false))
            });
            let reading = matches!(self.peaks, Loaded::Busy).then(|| div().absolute().inset_0().flex().items_center().justify_center().child(kit::txt(10.).text_color(TEXT_TERTIARY).child(tr("Reading the sound…"))));
            div()
                .id(("lane", track))
                .role(gpui::Role::Group)
                .aria_label(arg(tr("Sound of %1 over time"), &[&label]))
                .relative()
                .w_full()
                .h(px(h))
                .rounded(px(6.))
                .bg(card_fill(rgb(SURFACE_HI)))
                .overflow_hidden()
                .cursor(CursorStyle::Crosshair)
                .when(regions.is_empty(), |d| d.tooltip(tip(arg(tr("Drag to pick a part of %1"), &[&label]))))
                .child(wave)
                .children(reading)
                .child(band(0., x0).bg(alpha(MEDIA_BASE, 0.6)))
                .child(band(x1, width - x1).bg(alpha(MEDIA_BASE, 0.6)))
                .children(shade)
                .children(bands)
                .when((0. ..=width).contains(&head_x), |d| d.child(band(head_x - 1., 2.).bg(rgb(TEXT_PRIMARY))))
                .child(div().absolute().right(px(6.)).top(px(1.)).px(px(4.)).rounded(px(3.)).bg(alpha(SURFACE, 0.8)).child(kit::txt(10.).text_color(TEXT_SECONDARY).child(label.clone())))
                .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| this.wheel(e, window, cx)))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, window, cx| this.lane_press(track, e, window, cx)))
        });
        Some(div().relative().w_full().flex().flex_col().gap(px(LANE_GAP)).children(rows.collect::<Vec<_>>()).children(bar))
    }

    /// What can be done to the selected part, over it: cut it out, quieter, louder, restore.
    fn part_bar(&self, lanes: &[usize], width: f32, h: f32, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        const BAR_W: f32 = 4. * 26. + 44. + 4. * 2. + 6.;
        let (track, i) = self.selected?;
        let row = lanes.iter().position(|t| *t == track)?;
        let r = *self.edit.regions.get(track)?.get(i)?;
        let mid = (self.x_of(r.from, window) + self.x_of(r.to, window)) / 2.;
        let level = if r.level == 0. { trc("TrimWindow", "off").to_string() } else { format!("{}%", (r.level * 100.).round()) };
        Some(
            div()
                .absolute()
                .left(px((mid - BAR_W / 2.).clamp(0., (width - BAR_W).max(0.))))
                .top(px(row as f32 * (h + LANE_GAP) - 32.))
                .w(px(BAR_W))
                .h(px(30.))
                .px(px(3.))
                .flex()
                .items_center()
                .gap(px(2.))
                .rounded(px(RADIUS_M))
                .bg(control_fill(rgb(SURFACE)))
                .border_1()
                .border_color(alpha(ACCENT, 0.35))
                .shadow(kit::drop_shadow(SHADOW, 2., 8.))
                .occlude()
                .child(self.tool("line-cut", 14., (26., 26.), tr("Cut out this part"), true, r.level == 0., cx, |t, _, _| t.toggle_cut()))
                .child(self.tool("line-minus", 14., (26., 26.), tr("Quieter (↓)"), r.level > 0., false, cx, |t, _, _| t.nudge_region(-0.1)))
                .child(kit::txt(12.).w(px(44.)).flex().justify_center().font_family(FONT_MONO).text_color(TEXT_SECONDARY).child(level))
                .child(self.tool("line-plus", 14., (26., 26.), tr("Louder (↑)"), r.level < 2., false, cx, |t, _, _| t.nudge_region(0.1)))
                .child(self.tool("line-undo", 14., (26., 26.), tr("Restore this part (Del)"), true, false, cx, |t, _, _| t.remove_region()))
                .into_any_element(),
        )
    }

    fn modal(&self, body: impl IntoElement) -> gpui::Stateful<gpui::Div> {
        div().id("scrim").absolute().inset_0().occlude().bg(MODAL_SCRIM).flex().items_center().justify_center().child(body)
    }
}

impl Render for Trim {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let system = settings::get(cx).use_system_decoration();
        if system != self.system_decoration {
            self.system_decoration = system;
            window.request_decorations(unisic_kit::chrome::decorations(system));
        }
        unisic_kit::chrome::follow_glass(window, &mut self.glass);
        // The compositor may refuse client decorations; then it draws the title bar and
        // the buttons, like the original with useSystemDecoration on.
        let frameless = unisic_kit::chrome::frameless(window);
        let resizable = frameless && !window.is_maximized() && !window.is_fullscreen();
        let stage = div()
            .absolute()
            .top_0()
            .left_0()
            .bottom_0()
            .right(px(INSPECTOR_W))
            .bg(rgb(BACKGROUND_DEEP))
            .child(self.preview(window, cx))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(self.dock_h()))
                    .bg(bar(SURFACE))
                    .border_t_1()
                    .border_color(HAIRLINE)
                    .px(px(20.))
                    .pt(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(self.transport(cx))
                    .child(self.timeline(window, cx))
                    .children(self.lanes_view(window, cx)),
            );
        let ask = if self.trash {
            let name = self.path.file_name().unwrap_or_default().to_string_lossy();
            Some((tr("Move to the trash?"), arg(tr("%1 goes to the trash. Changes you have not saved are lost."), &[&name]), tr("Delete")))
        } else {
            self.confirm.then(|| (tr("Discard your changes?"), tr("The cut, crop and audio changes are not saved. Close the trim window and discard them?").to_owned(), trc("TrimWindow", "Discard")))
        };
        let confirm = ask.map(|(title, text, accept)| {
            let card = div()
                .w(px(420.))
                .p(px(24.))
                .rounded(px(RADIUS_L))
                .bg(rgb(SURFACE))
                .flex()
                .flex_col()
                .gap(px(SPACING_M))
                .child(kit::txt(FONT_L).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(kit::txt(FONT_M).text_color(TEXT_SECONDARY).child(text))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(SPACING_S))
                        .child(kit::button("keep", tr("Cancel"), "", Variant::Ghost, false).on_click(cx.listener(|this, _, _, cx| {
                            (this.confirm, this.trash) = (false, false);
                            cx.notify();
                        })))
                        .child(kit::button("discard", accept, "", Variant::Danger, false).on_click(cx.listener(|this, _, window, cx| {
                            if this.trash {
                                return this.trash(window, cx);
                            }
                            this.close_confirmed = true;
                            window.remove_window();
                        }))),
                );
            kit::appear(self.modal(card), "trim-confirm", unisic_kit::theme::ANIM_MED, cx)
        });
        let help = self.help.then(|| {
            let row = |(keys, label): &(&'static [&'static str], &'static str)| {
                div().w(px(330.)).h(px(30.)).flex().items_center().gap(px(8.)).child(div().w(px(110.)).flex().gap(px(4.)).children(keys.iter().map(|k| kit::kbd(*k)))).child(kit::txt(FONT_S).child(trc("TrimWindow", label)))
            };
            let card = div()
                .w(px(720.))
                .p(px(24.))
                .rounded(px(RADIUS_L))
                .bg(rgb(SURFACE))
                .flex()
                .flex_col()
                .gap(px(SPACING_M))
                .child(kit::txt(FONT_L).font_weight(FontWeight::SEMIBOLD).child(tr("Keyboard shortcuts")))
                .child(div().flex().flex_wrap().gap_x(px(12.)).children(SHORTCUTS.iter().map(row)));
            let modal = self.modal(card).on_click(cx.listener(|this, _, _, cx| {
                this.help = false;
                cx.notify();
            }));
            kit::appear(modal, "trim-help", unisic_kit::theme::ANIM_MED, cx)
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(ground(PRIMARY))
            .text_color(rgb(TEXT_PRIMARY))
            .font_family(FONT_FAMILY)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| this.key(&e.keystroke, window, cx)))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                if this.drag.is_some() {
                    this.moved(e.position, window, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, e: &MouseUpEvent, window, cx| {
                this.press = None;
                this.released(e.position, window, cx)
            }))
            .child(self.header(frameless, cx))
            .child(div().relative().flex_1().w_full().child(stage).child(self.inspector(cx)))
            .children(confirm)
            .children(help)
            // WindowOutline and UWindowResizer.
            .when(resizable, |d| d.child(div().absolute().inset_0().border_1().border_color(alpha(ACCENT, 0.30))).children(page_edit::editor::resize_zones()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_in_the_catalogues() {
        for (_, text) in SHORTCUTS {
            assert!(unisic_i18n::known("TrimWindow", "", text), "{text}");
        }
        for text in ASPECTS.iter().map(|a| a.1).chain([SIZES[0].1]) {
            assert!(unisic_i18n::known("", "", text) && !unisic_i18n::needs_context(text), "{text}");
        }
    }

    #[gpui::test]
    fn leaving_the_window_pauses_the_preview(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 64, height: 36 };
        let none = std::env::temp_dir().join(format!("unisic-trim-none-{}.mp4", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        view.update(cx, |t, _| t.play_pause());
        assert!(!view.read_with(cx, |t, _| t.pause_asked));
        cx.deactivate_window();
        // The preview may have ended on its own (there is no file); it must not be playing.
        assert!(view.read_with(cx, |t, _| t.pause_asked && !t.player.playing()));
    }

    #[gpui::test]
    fn question_mark_and_ctrl_slash_toggle_the_shortcut_list(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 64, height: 36 };
        let none = std::env::temp_dir().join(format!("unisic-trim-keys-{}.mp4", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        for (key, open) in [("?", true), ("?", false), ("ctrl-/", true), ("ctrl-/", false), ("shift-/", true), ("escape", false)] {
            let stroke = Keystroke::parse(key).unwrap();
            cx.update(|window, cx| view.update(cx, |t, cx| t.key(&stroke, window, cx)));
            assert_eq!(view.read_with(cx, |t, _| t.help), open, "after {key}");
        }
    }

    #[gpui::test]
    fn the_crop_is_drawn_with_the_pointer(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 1920, height: 1080 };
        let none = std::env::temp_dir().join(format!("unisic-trim-crop-{}.mp4", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        cx.run_until_parked();
        let [x, y, w, h] = cx.update(|window, cx| view.read(cx).picture_rect(window));
        // Drags from one point of the picture to another, both as shares of it.
        let drag = |cx: &mut gpui::VisualTestContext, from: (f32, f32), to: (f32, f32)| {
            cx.run_until_parked();
            let at = |(a, b): (f32, f32)| point(px(x + a * w), px(y + b * h));
            cx.simulate_mouse_down(at(from), MouseButton::Left, Default::default());
            cx.simulate_mouse_move(at(to), MouseButton::Left, Default::default());
            cx.simulate_mouse_up(at(to), MouseButton::Left, Default::default());
            view.read_with(cx, |t, _| (t.edit.aspect, t.crop()))
        };
        let near = |got: Option<[u32; 4]>, want: [u32; 4]| got.is_some_and(|got| got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 4));

        cx.update(|window, cx| view.update(cx, |t, cx| t.key(&Keystroke::parse("c").unwrap(), window, cx)));
        assert_eq!(view.read_with(cx, |t, _| (t.edit.frame(t.size()), t.crop())), (Some([0, 0, 1920, 1080]), None));
        let (aspect, crop) = drag(cx, (0.998, 0.998), (0.5, 0.5));
        assert!(aspect == CUSTOM && near(crop, [0, 0, 960, 540]), "a corner: {crop:?}");
        let (_, crop) = drag(cx, (0.25, 0.25), (0.5, 0.5));
        assert!(near(crop, [480, 270, 960, 540]), "all of it: {crop:?}");
        let (_, crop) = drag(cx, (0.25, 0.4), (0.5, 0.9));
        assert!(near(crop, [960, 270, 480, 540]), "the left edge: {crop:?}");
        // A fixed aspect: a click on its handle keeps it, a drag goes on by hand.
        view.update(cx, |t, _| t.edit.aspect = 3);
        let corner = (1499. / 1920., 0.998);
        assert_eq!(drag(cx, corner, corner), (3, Some([420, 0, 1080, 1080])));
        let (aspect, crop) = drag(cx, corner, (1499. / 1920., 0.5));
        assert!(aspect == CUSTOM && near(crop, [420, 0, 1080, 540]), "{aspect} {crop:?}");
        view.update(cx, |t, _| t.toggle_crop());
        assert_eq!(view.read_with(cx, |t, _| t.crop()), None);
    }

    #[gpui::test]
    fn a_look_and_fades_reach_the_preview_and_undo_takes_them_back(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 1920, height: 1080 };
        let none = std::env::temp_dir().join(format!("unisic-trim-look-{}.mp4", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            view.update(cx, |t, cx| {
                assert!(t.plain_cut());
                let past = Instant::now() - Duration::from_secs(1);
                t.edit.turn(true, t.size());
                t.edit.look.contrast = 20;
                t.last_seek = past;
                t.tick(window, cx);
                assert!(t.size() == (1080, 1920) && t.player.look == t.edit.look && !t.plain_cut());
                t.edit.fades = (2., 0.);
                t.edit.look = Look::default();
                t.tick(window, cx);
                assert!(t.faded.level(1.) == 0.5 && !t.plain_cut());
                t.undo();
                t.last_seek = past;
                t.tick(window, cx);
                assert!(t.size() == (1920, 1080) && t.player.look == Look::default() && t.faded == Fades::default() && t.plain_cut());
            })
        });
    }

    #[gpui::test]
    fn any_number_of_tracks_draws(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 64, height: 36 };
        let none = std::env::temp_dir().join(format!("unisic-trim-lanes-{}.mp4", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        cx.run_until_parked();
        for n in [1, 5, 22, 25, 200] {
            view.update(cx, |t, cx| {
                t.tracks = Loaded::Ready((0..n).map(|i| Track { label: format!("App {i}"), mix: false }).collect());
                t.peaks = Loaded::Ready(Arc::new(vec![vec![0.5; 100]; n]));
                (t.edit.gains, t.edit.muted) = (vec![1.; n], vec![false; n]);
                t.edit.regions = vec![vec![Region { from: 2., to: 4., level: 0.5 }]; n];
                assert!(t.lane_h() >= LANE_MIN && t.lanes().len() == n);
                // The smallest window keeps a strip of the picture over the dock.
                assert!(600. - TOP_H - t.dock_h() - 40. > 100.);
                cx.notify();
            });
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn undo_steps_back_at_the_cap_and_an_end_stays_in_the_file(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 1000., frame_duration: 0., width: 64, height: 36 };
        let none = std::env::temp_dir().join(format!("unisic-trim-undo-{}.mp4", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        view.update(cx, |t, _| {
            for i in 0..250 {
                t.set_end(900. - i as f64);
                t.record_history();
            }
            assert_eq!(t.history.len(), 200);
            t.set_end(500.);
            t.undo();
            assert_eq!(t.edit.end, 651.);
            t.redo();
            assert_eq!(t.edit.end, 500.);
            t.probe.duration = 0.05;
            t.edit.start = 0.;
            t.set_end(5.);
            assert_eq!(t.edit.end, 0.05);
        });
    }

    #[gpui::test]
    fn a_save_waits_for_the_audio_tracks(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 64, height: 36 };
        let none = std::env::temp_dir().join(format!("unisic-trim-busy-{}.mp4", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        view.update(cx, |t, _| {
            t.tracks = Loaded::Busy;
            assert!(!t.can_save());
            t.tracks = Loaded::Ready(Vec::new());
            assert!(t.can_save());
        });
    }

    /// The test platform decorates the window itself, the original's useSystemDecoration
    /// case; the frameless header is checked in a nested KWin (UNISIC_GPUI_TRIM).
    #[gpui::test]
    fn a_decorated_window_has_no_buttons_of_its_own(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 64, height: 36 };
        let none = std::env::temp_dir().join(format!("unisic-trim-bar-{}.mp4", std::process::id()));
        let (_view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let tree = cx.update(|window, _| window.debug_a11y_tree_json()).unwrap_or_default();
        assert!(tree.contains("Undo (Ctrl+Z)"), "{tree}");
        for name in ["Minimize", "Maximize"] {
            assert!(!tree.contains(name), "{name} in {tree}");
        }
    }

    #[gpui::test]
    fn a_screen_reader_hears_the_playhead_the_handles_and_the_inspector(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 64, height: 36 };
        let none = std::env::temp_dir().join(format!("unisic-trim-a11y-{}.mp4", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, window, cx));
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let tree = cx.update(|window, _| window.debug_a11y_tree_json()).unwrap_or_default();
        for name in ["Playhead", "0.0 of 10.0 seconds. Arrow keys scrub", "Trim start", "Trim end", "Press O to move it", "Clip name", "Frame position, top to bottom", "Rotate left", "Flip vertically", "Brightness", "Saturation", "Fade out"] {
            assert!(tree.contains(name), "{name} missing from {tree}");
        }
        view.update(cx, |t, cx| {
            t.toggle_crop();
            cx.notify();
        });
        cx.run_until_parked();
        let tree = cx.update(|window, _| window.debug_a11y_tree_json()).unwrap_or_default();
        for name in ["Crop, left edge", "Crop, right edge", "Crop, top edge", "Crop, bottom edge"] {
            assert!(tree.contains(name), "{name} missing from {tree}");
        }
    }
}
