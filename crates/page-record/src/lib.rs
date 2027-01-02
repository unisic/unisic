// Strona Record wg unisic/qml/pages/RecordPage.qml: zrodla po lewej, opcje w inspektorze.
// Geometria zawsze z galezi `compact` QML, jak na Capture.
const COMPACT: bool = true;

pub mod adopt;
mod border;
pub mod osd;
pub mod cli;
pub mod game;
pub mod replay;
mod saves;
pub mod session;
mod stamp;
pub mod trim;

/// The helper processes' flags, the first argument of each.
pub const HELPERS: [&str; 3] = [osd::HELPER, border::HELPER, page_capture::card::HELPER];

/// A helper process: `flag` with its arguments. See `page_capture::helper`.
#[cfg(target_os = "linux")]
pub fn run_helper(flag: &str, args: &[String], cx: &mut gpui::App) {
    page_capture::helper::enter();
    match flag {
        osd::HELPER => osd::run_helper(args, cx),
        border::HELPER if args.get(9).is_some_and(|a| a == "scroll") => page_capture::scroll::run_helper(args, cx),
        border::HELPER => border::run_helper(args, cx),
        _ => page_capture::card::run_helper(args, cx),
    }
}

use page_capture::{Art, recent_act, recent_item, tile_art};
use unisic_kit::{kit::*, low_spec, settings, theme::*};
use unisic_i18n::{arg, tr, trc};
use gpui::{
    AnyWindowHandle, App, AsyncApp, ClickEvent, Context, Div, Entity, FontWeight, Image, ImageFormat, SharedString, Stateful, WeakEntity,
    Window, div, img, prelude::*, px,
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use session::{Kind, Request};
pub use border::clock;
pub use saves::saving;
pub use unisic_record::Phase as RecordPhase;
pub use unisic_record::replay::game_tag;
use unisic_shell::Action;
use unisic_record::{
    Options, Output, Phase, art,
    audio::{self, AppEntry, Audio},
    source::Backend,
};

/// UNISIC_RECORD="gif|video:screen|region|window[:seconds[:source]]" starts that
/// recording when the page opens; the seconds replace the page's duration limit.
/// UNISIC_TRIM="<file>" opens that recording in the trim window at start, and
/// UNISIC_TRIM_DO="seek:1,s,delete,save,state,..." then drives it, a step every 400 ms.
static ISOLATED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn init(cx: &mut gpui::App) {
    // AppContext's ScreenCast probe: optimistic until the portal answers.
    cx.spawn(async |cx| {
        // Started with the session, Unisic may be up before the portal: asked again for a while.
        for attempt in 0..10 {
            let present = cx.background_spawn(async { unisic_shell::dialogs::screencast_portal() }).await;
            let settled = present || unisic_shell::dialogs::x11_session();
            if attempt == 0 && !settled {
                eprintln!("unisic: no ScreenCast portal backend on this desktop, recording disabled (install a backend such as xdg-desktop-portal-wlr, -kde or -gnome)");
            }
            cx.update(|cx| {
                cx.set_global(Portal(present));
                cx.refresh_windows();
            });
            if settled {
                break;
            }
            cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
        }
    })
    .detach();
    // Recordings opened anywhere (History, a drop, Open) land in the trim window.
    page_edit::open::set_recordings(|path, cx| trim::open(path, cx, |e, cx| unisic_kit::feedback::show_toast(cx, e, true)), cx);
    // A watermark setting changed while recording: the mark is drawn again.
    settings::observe(cx, |cx| {
        stamp::refresh(cx);
        replay::update_dot(cx);
        replay::settings_changed(cx);
        replay::follow_games(cx);
        game::update(cx);
        game::art_settings_changed(cx);
        adopt::folders_changed(cx);
    })
    .detach();
    replay::follow_games(cx);
    osd::follow_displays(cx);
    // The tray's Stop and Save rows follow the recorder and the ring.
    let tray = |cx: &mut gpui::App| {
        let (status, replay) = (session::status(cx), replay::replay(cx).read(cx).active());
        // applyTrayIcon: the dot while recording now, gone as soon as the file is written.
        let written = status.as_ref().is_some_and(|s| matches!(s.phase, Phase::Encoding | Phase::Done));
        page_capture::set_recording_state(status.is_some(), written, replay, cx);
        unisic_upload::activity::begin();
        // beginCaptureIsolation from the trigger (share dialog and countdown included) to
        // the encoding or the failure; never for the ring, which rolls open-ended.
        let isolated = status.is_some() && !written;
        if ISOLATED.swap(isolated, std::sync::atomic::Ordering::Relaxed) != isolated {
            match isolated {
                true => _ = unisic_shell::notify::capture_begins(cx),
                false => unisic_shell::notify::capture_ends(),
            }
        }
    };
    let (session, ring) = (session::session(cx), replay::replay(cx));
    cx.observe(&session, move |_, cx| {
        tray(cx);
        game::presence(cx);
    })
    .detach();
    cx.observe(&ring, move |ring, cx| {
        let active = ring.read(cx).running();
        if cx.try_global::<page_settings::ReplayActive>().is_none_or(|r| r.0 != active) {
            cx.set_global(page_settings::ReplayActive(active));
        }
        tray(cx);
        replay::update_dot(cx);
        game::update(cx);
    })
    .detach();
    // Settings::instantReplayAuto: "launch" starts the ring now, "game" the detector.
    game::init(cx);
    game::update(cx);
    if let Some(path) = std::env::var_os("UNISIC_TRIM") {
        trim::open(path.into(), cx, |e, _| eprintln!("unisic: {e}"));
    }
    replay::dev(cx);
}

struct Portal(bool);

impl gpui::Global for Portal {}

/// capScreenCastPortal: the ScreenCast portal answered at start. It also picks a single
/// window (capRecordWindowSource).
pub fn portal(cx: &App) -> bool {
    cx.try_global::<Portal>().is_none_or(|p| p.0)
}

/// App.recordingAvailable: something can hand over the screen, the portal or on an X11
/// session the X server itself.
pub fn available(cx: &App) -> bool {
    portal(cx) || unisic_shell::dialogs::x11_session()
}

/// A strip's "Open History" link (page.openPage(3)).
pub fn open_history(window: &mut Window, cx: &mut App) {
    if let Ok(action) = cx.build_action("unisic::ShowHistory", None) {
        window.dispatch_action(action, cx);
    }
}

fn dev_request() -> Option<(bool, Kind, Option<u32>, Backend)> {
    let spec = std::env::var("UNISIC_RECORD").ok()?;
    let parsed = (|| {
        let mut parts = spec.split(':');
        let gif = match parts.next()? {
            "gif" => true,
            "video" => false,
            _ => return None,
        };
        let kind = match parts.next()? {
            "screen" => Kind::Screen,
            "region" => Kind::Region,
            "window" => Kind::Window,
            _ => return None,
        };
        let secs = parts.next().map(|s| s.parse().ok()).unwrap_or(Some(0))?;
        let backend = parts.next().map_or(Some(Backend::Auto), Backend::parse)?;
        Some((gif, kind, (secs > 0).then_some(secs), backend))
    })();
    if parsed.is_none() {
        eprintln!("UNISIC_RECORD: want gif|video:screen|region|window[:seconds[:source]], got {spec:?}");
    }
    parsed
}

const FPS: [&str; 4] = ["15 FPS", "30 FPS", "45 FPS", "60 FPS"];
// The UComboBox and UValueCombo lists of RecordPage.qml.
const GIF_QUALITY: &[&str] = &["Fast / small", "Balanced", "Best"];
const GIF_MAX: &[&str] = &["No limit", "5 s", "10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s"];
const VIDEO_MAX: &[&str] = &["No limit", "10 s", "30 s", "60 s", "120 s", "300 s", "600 s", "1800 s", "3600 s"];

const GIF_TIPS: [&str; 3] = [
    "GIF has no audio track. For a clip with sound, switch to Video mode and record an MP4 or WebM instead.",
    "File size grows quickly with area, frame rate and duration. A small region at 15-30 FPS usually looks great and stays easy to share.",
    "Every recording is converted in two passes (a color palette first, then the frames), so colors stay crisp - the trade-off is a short encode after you stop.",
];

/// Takes the place of the last of `GIF_TIPS`, which is about the palette.
const WEBP_TIP: &str = "WebP files are smaller, but some programs show only the first picture.";

pub struct RecordPage {
    // The capture history, newest first; Recent shows its recordings of the mode's kind.
    history: Entity<Vec<unisic_history::Entry>>,
    /// UAppAudioPicker's `seen`: in first-seen order; streams 0 is one gone quiet.
    seen: Vec<AppEntry>,
    /// The picker showed at the last draw (Video mode); hidden, it forgets `seen`.
    picker_shown: bool,
    // Asks for the picker's applications; kept only while the picker shows.
    apps_poll: Option<gpui::Task<()>>,
    /// The chips' icons by icon name, each read once while the picker shows; None for none.
    icons: HashMap<String, Option<AppIcon>>,
    app_audio: bool,
    strip_top: [f32; 1],
    dev: Option<(bool, Kind, Option<u32>, Backend)>,
    // RecentStrip's minute timer, stopped with the page.
    _ages: gpui::Task<()>,
}

/// The actions `run` takes: the recording branch of AppContext::dispatchHotkey.
pub const ACTIONS: &[Action] = &[
    Action::RecordVideo,
    Action::RecordGif,
    Action::RecordScreen,
    Action::GifScreen,
    Action::RecordWindow,
    Action::PauseRecording,
    Action::StopRecording,
    Action::InstantReplay,
    Action::ReplayToggle,
    Action::Clip(0),
    Action::Clip(1),
    Action::Clip(2),
    Action::Clip(3),
    Action::Mark,
];

/// A hotkey, a tray row or a second launch for the recorder or the ring. A hotkey that
/// starts a recording stops the running one instead; a tray row only starts, and the
/// tray's Stop ends the recording before the ring. `owner` is the main window, when the
/// user is in it: it steps aside while a region is picked.
pub fn run(action: Action, owner: Option<AnyWindowHandle>, cx: &mut App) {
    let tray = unisic_shell::from_tray(cx);
    let phase = session::status(cx).map(|s| s.phase);
    let ring = replay::replay(cx).read(cx);
    for step in plan(action, tray, phase, ring.running(), ring.active()) {
        match step {
            Step::Stop => session::stop(cx),
            Step::Pause => session::toggle_pause(cx),
            Step::StopRing => replay::stop(cx),
            Step::StartRing => replay::start(cx),
            Step::Mark => replay::mark(cx),
            Step::SaveClip => match action {
                Action::Clip(slot) => replay::save_last(replay::slot_seconds(slot, cx), cx),
                _ => replay::save(cx),
            },
            Step::Record(kind, gif) => record(kind, gif, owner, cx),
        }
    }
}

#[derive(Debug, PartialEq)]
enum Step {
    Stop,
    Pause,
    StopRing,
    StartRing,
    Mark,
    SaveClip,
    Record(Kind, bool),
}

/// What `run` does, from the recorder's phase (None: idle) and the ring's state.
fn plan(action: Action, tray: bool, phase: Option<Phase>, running: bool, active: bool) -> Vec<Step> {
    let recording = phase.is_some();
    match action {
        // The emergency stop: everything that records, a ring still starting included.
        Action::StopRecording if tray && recording => vec![Step::Stop],
        Action::StopRecording if recording => vec![Step::Stop, Step::StopRing],
        Action::StopRecording => vec![Step::StopRing],
        Action::PauseRecording if matches!(phase, Some(Phase::Recording | Phase::Paused)) => vec![Step::Pause],
        Action::InstantReplay | Action::Clip(_) if running => vec![Step::SaveClip],
        Action::InstantReplay | Action::Clip(_) => vec![Step::StartRing],
        Action::ReplayToggle if active => vec![Step::StopRing],
        Action::ReplayToggle => vec![Step::StartRing],
        Action::Mark => vec![Step::Mark],
        _ if recording && !tray && ACTIONS[..5].contains(&action) => vec![Step::Stop],
        _ if recording => vec![],
        Action::RecordVideo => vec![Step::Record(Kind::Region, false)],
        Action::RecordGif => vec![Step::Record(Kind::Region, true)],
        Action::RecordScreen => vec![Step::Record(Kind::Screen, false)],
        Action::GifScreen => vec![Step::Record(Kind::Screen, true)],
        Action::RecordWindow => vec![Step::Record(Kind::Window, false)],
        _ => vec![],
    }
}

/// Starts a recording with the recording settings: a GIF or the chosen video format.
pub fn record(kind: Kind, gif: bool, owner: Option<AnyWindowHandle>, cx: &mut App) {
    record_with(kind, gif, None, Backend::Auto, owner, cx, |_, _| {})
}

/// `record` of the whole screen, with `then` told how it ended: the file, None when it
/// was cancelled, or the failure. The smoke test's recordings.
pub fn record_screen_then(gif: bool, cx: &mut App, then: impl FnOnce(Result<Option<std::path::PathBuf>, String>, &mut App) + 'static) {
    record_with(Kind::Screen, gif, None, Backend::Auto, None, cx, then)
}

/// The smoke test's record border step: the frame a region recording shows, around the
/// middle of the screen at `geometry`. The caller removes it.
pub fn show_border(geometry: [i32; 4], cx: &mut App) -> gpui::Task<Result<border::Frame, String>> {
    let [x, y, w, h] = geometry;
    let place = page_capture::region::Place { screen: String::new(), geometry, rect: [x + w * 3 / 10, y + h * 3 / 10, w * 2 / 5, h * 2 / 5], scale: 1. };
    let session = session::session(cx);
    cx.spawn(async move |cx| border::open(place, border::Mode::Frame, None, session, cx).await)
}

pub use session::freeze_encoder as dev_freeze_encoder;

/// devTestCountdown and devTestFullscreenCountdown: the countdown of a recording with
/// nothing recorded. It ticks inside the frame of `show_border`'s region, or (`whole`) as
/// the number alone in the middle of the screen at `geometry`, and is gone 1.2 s after
/// zero. False when no overlay could open, or a recording owns the countdown.
pub fn dev_countdown(whole: bool, secs: u32, geometry: [i32; 4], cx: &mut App) -> gpui::Task<bool> {
    if session::status(cx).is_some() || session::countdown(cx) > 0 {
        return gpui::Task::ready(false);
    }
    let [x, y, w, h] = geometry;
    let rect = if whole { geometry } else { [x + w * 3 / 10, y + h * 3 / 10, w * 2 / 5, h * 2 / 5] };
    let place = page_capture::region::Place { screen: String::new(), geometry, rect, scale: 1. };
    let session = session::session(cx);
    session::set_countdown(secs, cx);
    cx.spawn(async move |cx| {
        let frame = border::open(place, if whole { border::Mode::Countdown } else { border::Mode::Frame }, None, session, cx).await.ok();
        for left in (0..secs).rev() {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            // A recording that began meanwhile counts for itself.
            if cx.update(|cx| session::status(cx).is_some()) {
                break;
            }
            cx.update(|cx| session::set_countdown(left, cx));
        }
        cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
        let shown = frame.is_some();
        if let Some(frame) = frame {
            frame.remove(cx);
        }
        shown
    })
}

fn record_with(
    kind: Kind,
    gif: bool,
    limit: Option<u32>,
    backend: Backend,
    owner: Option<AnyWindowHandle>,
    cx: &mut App,
    then: impl FnOnce(Result<Option<std::path::PathBuf>, String>, &mut App) + 'static,
) {
    // startVideoWindow: the tray and the hotkey reach here too, not only the disabled tile.
    if kind == Kind::Window && !portal(cx) {
        let text = tr("Recording a single window needs a window picker this desktop does not provide - record the screen or a region instead.");
        return unisic_kit::feedback::show_toast(cx, text, true);
    }
    let mut options = options(cx);
    let output = if gif { options.gif_format } else { options.video_format };
    if let Some(secs) = limit {
        (options.gif_max_secs, options.video_max_secs) = (secs, secs);
    }
    let request = Request { kind, output, options, path: None, backend, area: None, screen: None };
    session::start(request, owner, cx, |ended, cx| {
        then(ended.as_ref().map(|done| done.as_ref().map(|done| done.path.clone())).map_err(Clone::clone), cx);
        match ended {
            Ok(Some(done)) => {
                eprintln!(
                    "unisic: recorded {} {}x{} {} frames {:.2} s {} bytes {}",
                    done.path.display(),
                    done.width,
                    done.height,
                    done.frames,
                    done.duration.as_secs_f64(),
                    done.bytes,
                    done.note.as_deref().unwrap_or_default()
                );
                let kind = done.kind();
                cx.spawn(async move |cx| session::finished(done.path, kind, "", 0., cx).await).detach();
            }
            Ok(None) => {}
            Err(e) if e == "cancelled" => {}
            Err(e) => unisic_kit::feedback::show_toast(cx, arg(tr("Recording failed: %1"), &[&e]), true),
        }
    });
}

/// "#RRGGBB" as the recorder takes a colour.
fn rgb_of(hex: &str) -> Option<[u8; 3]> {
    let n = u32::from_str_radix(hex.strip_prefix('#').filter(|h| h.len() == 6)?, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// A theme colour as the recorder paints it: straight RGBA bytes.
pub(crate) fn rgba8(c: gpui::Rgba) -> [u8; 4] {
    [c.r, c.g, c.b, c.a].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
}

/// Video quality, no higher than the automatic compression level leaves it.
fn video_quality(cx: &App) -> u32 {
    unisic_record::trim::level_quality(settings::int(cx, "videoCompression").max(0) as usize, settings::int(cx, "videoQualityPercent").max(0) as u32)
}

/// The recording settings as the recorder takes them: the one place they are read.
pub fn options(cx: &App) -> Options {
    let int = |name| settings::int(cx, name).max(0) as u32;
    let flag = |name| settings::flag(cx, name);
    let defaults = Options::default();
    Options {
        gif_format: if settings::text(cx, "gifFormat") == "webp" { Output::WebP } else { Output::Gif },
        gif_fps: low_spec::effective(cx, "gifFps").max(0) as u32,
        gif_quality: low_spec::effective(cx, "gifQuality").max(0) as u32,
        gif_max_secs: int("gifMaxDurationSec"),
        video_fps: low_spec::effective(cx, "videoFps").max(0) as u32,
        video_format: if settings::text(cx, "videoFormat") == "webm" { Output::WebM } else { Output::Mp4 },
        video_quality_percent: video_quality(cx),
        level: int("videoCompression") as usize,
        video_max_secs: int("videoMaxDurationSec"),
        include_cursor: flag("includeCursor"),
        cursor_highlight: flag("cursorHighlight"),
        cursor_halo: flag("cursorHighlightHalo"),
        cursor_halo_color: rgb_of(&settings::text(cx, "cursorHighlightColor")).unwrap_or(defaults.cursor_halo_color),
        cursor_click_ripple: flag("cursorClickRipple"),
        keystrokes: flag("recordKeystrokes"),
        // AppContext's keystroke theme provider: the badge in the theme's keystrokeBg and keystrokeText.
        keystroke_colors: (rgba8(KEYSTROKE_BG.rgba()), rgba8(KEYSTROKE_TEXT.rgba())),
        countdown_secs: int("recordCountdownSec"),
        audio: Audio {
            system: flag("recordSystemAudio"),
            // One system sound volume for recordings and clips, under the clips' key.
            system_volume: Some(int("clipSystemVolume")),
            microphone: flag("recordMicrophone"),
            mic_source: settings::text(cx, "microphoneSource"),
            // One microphone volume for recordings and clips.
            mic_volume: Some(int("clipMicrophoneVolume")),
            apps: settings::get(cx).record_app_audio_apps(),
            separate_tracks: flag("separateAudioTracks"),
            ..Audio::default()
        },
        replay_secs: int("instantReplaySeconds"),
        video_encoder: settings::text(cx, "videoEncoder"),
        encode_once: flag("lowSpecMode"),
        stamp: {
            stamp::refresh(cx);
            Some(stamp::stamp())
        },
        ..defaults
    }
}

/// A toast when the microphone a recording or the replay ring is about to use sends only
/// silence: the recording goes on, but the voice track would stay empty without a word.
pub(crate) fn warn_silent_mic(audio: &Audio, cx: &mut App) {
    if audio.microphone {
        let source = audio.mic_source.clone();
        cx.spawn(async move |cx| {
            if cx.background_spawn(async move { audio::mic_silent(&source) }).await == Some(true) {
                let text = tr("The microphone sends only silence. Check that it is plugged in, switched on and not muted in the system's sound settings");
                cx.update(|cx| unisic_kit::feedback::show_toast(cx, text, true));
            }
        })
        .detach();
    }
}

impl RecordPage {
    pub fn new(history: Entity<Vec<unisic_history::Entry>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        let session = session::session(cx);
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        let app_audio = audio::app_list_available();
        Self {
            history,
            seen: Vec::new(),
            picker_shown: false,
            apps_poll: None,
            icons: HashMap::new(),
            app_audio,
            strip_top: [0.],
            dev: dev_request(),
            _ages: minute_redraw(cx),
        }
    }

    /// UAppAudioPicker.onVisibleChanged: hidden, it forgets what it saw. True when it has
    /// just shown, to ask at once (triggeredOnStart).
    fn picker_shows(&mut self, shown: bool) -> bool {
        if shown == self.picker_shown {
            return false;
        }
        self.picker_shown = shown;
        if !shown {
            self.seen.clear();
            self.icons.clear();
            self.apps_poll = None;
        }
        shown
    }

    fn record(&mut self, kind: Kind, limit: Option<u32>, backend: Backend, window: &mut Window, cx: &mut Context<Self>) {
        let gif = settings::int(cx, "recordPageMode") == 1;
        let hide = settings::flag(cx, "hideWindowOnCapture");
        let owner = page_capture::step_aside(window, hide, false, false, cx).then(|| window.window_handle());
        record_with(kind, gif, limit, backend, owner, cx, |_, _| {});
    }

    // A switch over the bool setting `name`.
    fn switch_row(id: &'static str, label: &'static str, sub: &'static str, name: &'static str, cx: &mut Context<Self>) -> Div {
        let switch = mini_switch(id, settings::flag(cx, name))
            .aria_label(label)
            .on_click(|_: &ClickEvent, _, cx| settings::toggle(cx, name));
        inspector_row(label, sub, switch)
    }
}

// A SegmentedControl over the four frame rates, lit on the one nearest the stored rate.
fn fps(id: &'static str, name: &'static str, cx: &mut Context<RecordPage>) -> impl IntoElement + use<> {
    segmented(id, &FPS, Some(settings::nearest(&FPS, settings::int(cx, name))), move |ix: &usize, _, cx| {
        settings::set(cx, name, settings::number(FPS[*ix]))
    })
    .aria_label(tr("Frame rate"))
}

/// Under a frame rate that the mode for weaker computers holds lower.
fn limit_line(name: &str, cx: &App) -> Option<Div> {
    low_spec::limited(cx, name).map(|text| div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(text))
}

impl Render for RecordPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((gif, kind, limit, backend)) = self.dev.take() {
            settings::set(cx, "recordPageMode", gif as i32);
            cx.defer_in(window, move |this, window, cx| this.record(kind, limit, backend, window, cx));
        }
        // The mode lives in the settings (recordPageMode), so it is the same after a restart.
        let gif = settings::int(cx, "recordPageMode") == 1;
        if self.app_audio && self.picker_shows(!gif) {
            self.apps_poll = Some(poll_while_visible(Duration::from_secs(3), window, cx, poll_apps));
        }
        let status = session::status(cx);
        let (available, window_source) = (available(cx), portal(cx));
        let idle = available && status.is_none();
        let (page_w, page_h) = page_size(window);
        let w = (page_w - INSPECTOR_W - 2. * 40.).max(0.);
        // Zrodla trzy w rzedzie albo jedno pod drugim, sterowanie zawsze w trzech kolumnach, jak w QML.
        let cell_w = ((w - 2. * 14.) / 3.).floor();
        let card_w = if w >= 3. * 130. + 2. * 14. { cell_w } else { w.floor() };

        let header = div()
            .flex()
            // A narrow window puts the switch under the title.
            .flex_wrap()
            .items_start()
            .gap(px(24.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(270.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(page_title(if gif { tr("GIF recording") } else { tr("Screen recording") }))
                    .child(txt(13.).text_color(if available { TEXT_SECONDARY.rgba() } else { rgb(DANGER) }).child(if !available {
                        tr("Recording is unavailable: this desktop has no ScreenCast portal backend, so nothing can hand Unisic the screen. A running PipeWire process is not enough - the portal is what asks you for permission and opens the stream. Cinnamon, MATE and XFCE ship no such backend yet.")
                    } else if gif && settings::text(cx, "gifFormat") == "webp" {
                        tr("Press Screen or Region to start recording an animated .webp.")
                    } else if gif {
                        tr("Press Screen or Region to start recording an optimized .gif.")
                    } else if window_source {
                        tr("Press Screen, Region or Window to start recording to a video file.")
                    } else {
                        tr("Press Screen or Region to start recording to a video file. Recording a single window needs a window picker this desktop does not provide, so that source stays unavailable here.")
                    })),
            )
            .child(
                segmented(
                    "mode",
                    &[tr("Video"), tr("GIF")],
                    Some(gif as usize),
                    |ix: &usize, _, cx| {
                        // The mode names what the running recording saves; it stays put until that ends.
                        if session::status(cx).is_none() {
                            settings::set(cx, "recordPageMode", *ix as i32);
                        }
                    },
                )
                .aria_label(tr("Recording mode"))
                .w(px(180.))
                .mt(px(2.)),
            );

        // Kafle stoja w miejscu; tryb zmienia tylko podpis, skrot i to, czy sa wlaczone.
        let sources = [
            (
                "screen",
                Art::FullScreen,
                SourceTile {
                    title: tr("Screen"),
                    sub: (if gif { tr("Record the monitor with the mouse to a GIF") } else { tr("Record the monitor with the mouse to a video") }).into(),
                    hotkey: settings::keys(cx, if gif { "hotkeyGifScreen" } else { "hotkeyRecordScreen" }),
                    bindable: true,
                    hotkey_search: if gif { tr("GIF of the full screen") } else { tr("Video of the full screen") },
                    sub_lines: 2,
                    enabled: idle,
                },
            ),
            (
                "region",
                Art::Region,
                SourceTile {
                    title: tr("Region"),
                    sub: (if gif { tr("Record a selected region to a GIF") } else { tr("Record a selected region to a video") }).into(),
                    hotkey: settings::keys(cx, if gif { "hotkeyGif" } else { "hotkeyRecord" }),
                    bindable: true,
                    hotkey_search: "",
                    sub_lines: 2,
                    enabled: idle,
                },
            ),
            (
                "window",
                Art::Window,
                SourceTile {
                    title: tr("Window"),
                    sub: (if gif {
                        tr("Unavailable: GIF has no single-window source")
                    } else if !window_source {
                        tr("Unavailable: this desktop has no window picker")
                    } else {
                        tr("Record a single window to a video")
                    })
                    .into(),
                    hotkey: if gif { vec![] } else { settings::keys(cx, "hotkeyRecordWindow") },
                    bindable: !gif,
                    hotkey_search: tr("Video of a window"),
                    sub_lines: 2,
                    enabled: !gif && window_source && idle,
                },
            ),
        ]
        .map(|(id, art, t)| {
            let enabled = t.enabled;
            let tile = source_tile(id, t, move |_k| div().size_full().child(tile_art(art, true).size_full()), card_w, COMPACT, window);
            let kind = match id {
                "screen" => Kind::Screen,
                "region" => Kind::Region,
                _ => Kind::Window,
            };
            if enabled {
                tile.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.record(kind, None, Backend::Auto, window, cx)))
            } else {
                tile
            }
        });

        // Without a recording pause and stop have nothing to act on, so they are disabled.
        let phase = status.map(|s| s.phase);
        let live = matches!(phase, Some(Phase::Recording | Phase::Paused));
        let paused = phase == Some(Phase::Paused);
        let secs = status.map_or(0, |s| s.elapsed.as_secs());
        let clock = format!("{:02}:{:02}", secs / 60, secs % 60);
        let pause_sub = match phase {
            None | Some(Phase::Done) => tr("Not recording").to_string(),
            Some(Phase::Starting) => trc("RecordPage", "Recording").into(),
            Some(Phase::Armed) => arg(tr("Recording in %1…"), &[&session::countdown(cx).max(1)]),
            Some(Phase::Recording) => format!("{} {clock}", trc("RecordPage", "Recording")),
            Some(Phase::Paused) => format!("{} {clock}", tr("Paused")),
            Some(Phase::Encoding) => tr("Encoding…").into(),
        };
        let control_w = ((w - 14.) / 2.).floor();
        let controls = [
            ("pause", if paused { "play" } else { "pause" }, rgb(ACCENT), if paused { tr("Resume") } else { tr("Pause") }, pause_sub, "hotkeyPauseRecording", live),
            ("stop", "stop", rgb(DANGER), trc("RecordPage", "Stop"), tr("Save the file").to_string(), "", live),
        ]
        .map(|(id, icon, icon_color, title, sub, hotkey, enabled)| {
            let t = Tile { icon, icon_color, title, sub: sub.into(), hotkey: settings::keys(cx, hotkey), enabled };
            let tile = action_tile(id, t, control_w, COMPACT, window);
            match id {
                "pause" if enabled => tile.on_click(cx.listener(|_, _: &ClickEvent, _, cx| session::toggle_pause(cx))),
                "stop" if enabled => tile.on_click(cx.listener(|_, _: &ClickEvent, _, cx| session::stop(cx))),
                _ => tile,
            }
        });

        // HistoryFilterModel with one kind per mode: recordings in Video mode, GIFs in GIF mode.
        let now = unisic_history::label::Zoned::now();
        let kind = if gif { "gif" } else { "video" };
        let entries: Vec<&unisic_history::Entry> = self.history.read(cx).iter().filter(|e| e.category() == kind).collect();
        // A recording opens where clickOpens says, as everywhere else.
        let files: Vec<std::path::PathBuf> = entries.iter().map(|e| e.file.clone()).collect();
        let act = recent_act(self.history.clone());
        let recent: Vec<Recent> = entries.iter().map(|e| recent_item(e, &now, &act)).collect();
        let col = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(header)
            .child(section(tr("Source"), div().flex().flex_wrap().gap(px(14.)).children(sources)))
            .child(section(tr("While recording"), div().flex().gap(px(14.)).children(controls)))
            .child(recent_strip_on(
                "recordRecentGrid",
                tr("Recent"),
                tr("Recent recordings"),
                if gif { tr("Your GIFs will show up here.") } else { tr("Your recordings will show up here.") },
                &recent,
                w,
                page_h - 2. * 20. - self.strip_top[0],
                qt_line(window),
                move |item, window, cx| match item {
                    Some(i) if !files[i].as_os_str().is_empty() => page_capture::open_capture(&files[i], cx),
                    Some(_) => {}
                    None => open_history(window, cx),
                },
            ));
        // watch_tops mierzy dzieci podanej kolumny, wiec ta siedzi w kolumnie main_column.
        let main = main_column("record-main", [watch_tops(col, cx, [3], |p: &mut Self| &mut p.strip_top)]);

        // Tryb podmienia cale grupy wierszy, nigdy pojedyncze wiersze w grupie, ktora zostaje.
        let options = inspector_section(COMPACT, true).child(section_label(if gif { tr("GIF options") } else { tr("Video options") }));
        let options = if gif {
            options
                .child(inspector_row(
                    tr("Format"),
                    "",
                    segmented(
                        "gif-format",
                        &["GIF", "WebP"],
                        Some((settings::text(cx, "gifFormat") == "webp") as usize),
                        |ix: &usize, _, cx| settings::set(cx, "gifFormat", ["gif", "webp"][*ix]),
                    )
                    .aria_label(tr("Format"))
                    .w(px(140.)),
                ))
                .child(labeled(
                    tr("Frame rate"),
                    fps("gif-fps", "gifFps", cx),
                ).children(limit_line("gifFps", cx)))
                .child(inspector_row_full(tr("Quality"), low_spec::limited(cx, "gifQuality").unwrap_or_default(), combo_box("gif-quality", GIF_QUALITY, (settings::int(cx, "gifQuality").max(0) as usize).min(2))
                        .label(|_, l| trc("RecordPage", l)).on_select(|ix: &usize, _, cx| settings::set(cx, "gifQuality", *ix as i32))
                        .w(px(150.)).aria_label(tr("Quality"))))
                .child(inspector_row(
                    tr("Maximum duration"),
                    "",
                    settings::value_combo("gif-max", cx, "gifMaxDurationSec", GIF_MAX).w(px(104.)).aria_label(tr("Maximum duration")),
                ))
        } else {
            options
                .child(inspector_row(
                    tr("Format"),
                    "",
                    segmented(
                        "format",
                        &["MP4", "WebM"],
                        Some((settings::text(cx, "videoFormat") == "webm") as usize),
                        |ix: &usize, _, cx| settings::set(cx, "videoFormat", ["mp4", "webm"][*ix]),
                    )
                    .aria_label(tr("Format"))
                    .w(px(140.)),
                ))
                .child(labeled(
                    tr("Frame rate"),
                    fps("video-fps", "videoFps", cx),
                ).children(limit_line("videoFps", cx)))
                .child(inspector_row(
                    tr("Quality"),
                    tr("Higher is sharper and bigger. 50% is the balanced default."),
                    settings::value_combo("video-quality", cx, "videoQualityPercent", settings::VIDEO_QUALITY)
                        .w(px(104.)).aria_label(tr("Quality")),
                ))
                .child(inspector_row(
                    tr("Maximum duration"),
                    "",
                    settings::value_combo("video-max", cx, "videoMaxDurationSec", VIDEO_MAX).w(px(104.)).aria_label(tr("Maximum duration")),
                ))
        };
        let options =
            options.child(Self::switch_row("cursor", trc("RecordPage", "Include mouse cursor"), "", "includeCursor", cx));

        let more = inspector_section(COMPACT, false).child(section_label(if gif { tr("Good to know") } else { trc("SettingsPage", "Audio") }));
        let more = if gif {
            more.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children([GIF_TIPS[0], GIF_TIPS[1], if settings::text(cx, "gifFormat") == "webp" { WEBP_TIP } else { GIF_TIPS[2] }].map(|t| txt(12.).text_color(TEXT_SECONDARY).child(tr(t)))),
            )
        } else {
            // A ticked application that has not played since the page opened still needs a chip to untick.
            let apps = settings::get(cx).record_app_audio_apps();
            let quiet = apps.iter().filter(|id| !self.seen.iter().any(|e| &e.id == *id));
            let entries: Vec<AppEntry> =
                self.seen.iter().cloned().chain(quiet.map(|id| AppEntry { id: id.clone(), label: id.clone(), icon: String::new(), streams: 0 })).collect();
            let picker = if entries.is_empty() {
                txt(12.).text_color(TEXT_TERTIARY).child(if self.app_audio {
                    tr("No application is playing audio. Start playback and it appears here.")
                } else if cfg!(windows) {
                    tr("Requires Windows 10 version 2004 or later.")
                } else {
                    tr("Requires the pw-dump and pw-record helpers.")
                })
            } else {
                div().flex().flex_wrap().gap(px(SPACING_S)).children(entries.into_iter().map(|e| {
                    let checked = apps.contains(&e.id);
                    let label = if e.streams > 1 { arg(tr("%1 (%2 streams)"), &[&e.label, &e.streams]) } else { e.label.clone() };
                    let id = e.id.clone();
                    let icon = self.icons.get(&e.icon).cloned().flatten().map(|[plain, on]| if checked { on } else { plain });
                    filter_chip(SharedString::from(format!("app-{}", e.id)), label, checked, icon)
                        .when(e.streams == 0, |d| d.opacity(0.6).aria_description(tr("Not playing audio right now")))
                        .on_click(move |_: &ClickEvent, _, cx| {
                            let mut apps = settings::get(cx).record_app_audio_apps();
                            match apps.iter().position(|a| *a == id) {
                                Some(at) => drop(apps.remove(at)),
                                None => apps.push(id.clone()),
                            }
                            settings::update(cx, |s| s.set_record_app_audio_apps(apps));
                        })
                }))
            };
            more.child(Self::switch_row("system-audio", tr("Record system audio"), "", "recordSystemAudio", cx))
            .child(Self::switch_row("mic", tr("Record microphone"), "", "recordMicrophone", cx))
            .child(labeled(tr("Record chosen apps"), picker))
            .child(Self::switch_row(
                "tracks",
                tr("Separate audio tracks"),
                tr("Keeps every source on its own named track for editing, behind a first track with the full mix. Needs two sources or more, otherwise the recording has one track anyway."),
                "separateAudioTracks",
                cx,
            ))
        };

        page(
            main,
            inspector("record-aside")
                .aria_label(tr("Recording options"))
                .child(options)
                .child(inspector_divider())
                .child(more),
        )
    }
}

/// One UAppAudioPicker refresh: merges what plays now into `seen`, then reads the icons
/// of names not met yet. False once the page is gone.
async fn poll_apps(page: &WeakEntity<RecordPage>, cx: &mut AsyncApp) -> bool {
    let live = cx.background_spawn(async { audio::playing() }).await;
    let Ok(unread) = page.update(cx, |page, cx| {
        // An answer that comes after the picker hid is dropped with the rest.
        if !page.picker_shown {
            return Vec::new();
        }
        if merge_apps(&mut page.seen, live) {
            cx.notify();
        }
        unread_icons(&page.seen, &mut page.icons)
    }) else {
        return false;
    };
    if unread.is_empty() {
        return true;
    }
    // UFilterChip's icon colours: textSecondary (textPrimary, dimmed by the chip), textOnAccent on a checked chip.
    let colours = [TEXT_PRIMARY, TEXT_ON_ACCENT].map(rgb24);
    let read: Vec<_> = cx.background_spawn(async move { unread.into_iter().map(|i| { let icon = app_icon(art::icon_png(&i), colours); (i, icon) }).collect() }).await;
    page.update(cx, |page, cx| {
        if page.picker_shown {
            page.icons.extend(read);
            cx.notify();
        }
    })
    .is_ok()
}

/// An application's icon on a chip that is not checked, and on a checked one.
type AppIcon = [Arc<Image>; 2];

/// The chip's pictures from an icon's PNG: a line glyph in each of the chip's `colours`,
/// a filled icon as it is in both.
fn app_icon(png: Option<Vec<u8>>, colours: [u32; 2]) -> Option<AppIcon> {
    let png = png?;
    let picture = |bytes| Arc::new(Image::from_bytes(ImageFormat::PNG, bytes));
    Some(match colours.map(|c| art::tinted_png(&png, c)) {
        [Some(plain), Some(on)] => [picture(plain), picture(on)],
        _ => {
            let own = picture(png);
            [own.clone(), own]
        }
    })
}

/// The icon names in `seen` not read yet, each marked as read so a name is read once.
fn unread_icons(seen: &[AppEntry], icons: &mut HashMap<String, Option<AppIcon>>) -> Vec<String> {
    let mut unread = Vec::new();
    for e in seen {
        if !e.icon.is_empty() && !icons.contains_key(&e.icon) {
            icons.insert(e.icon.clone(), None);
            unread.push(e.icon.clone());
        }
    }
    unread
}

/// UAppAudioPicker.merge: chips never reorder or vanish, an application that went quiet
/// stays with no streams and a new one is appended. True when the list changed.
fn merge_apps(seen: &mut Vec<AppEntry>, live: Vec<AppEntry>) -> bool {
    let before = seen.clone();
    for e in seen.iter_mut() {
        match live.iter().find(|l| l.id == e.id) {
            Some(l) => *e = l.clone(),
            None => e.streams = 0,
        }
    }
    for l in live {
        if !seen.iter().any(|e| e.id == l.id) {
            seen.push(l);
        }
    }
    *seen != before
}

/// UFilterChip of the kit, as a toggle, with the application's icon before the text
/// (UIcon at 13 px: a filled app icon keeps its colours and a line glyph comes in the
/// text's colour, both at the text's opacity).
fn filter_chip(id: SharedString, label: String, checked: bool, icon: Option<Arc<Image>>) -> unisic_kit::anim::Animated<Stateful<Div>> {
    div()
        .id(id)
        .role(gpui::Role::CheckBox)
        .aria_label(label.clone())
        .aria_toggled(if checked { gpui::Toggled::True } else { gpui::Toggled::False })
        .h(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .px(px(11.))
        .gap(px(5.))
        .rounded(px(14.))
        .border_1()
        .text_size(px(FONT_S))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .when(checked, |d| d.bg(rgb(ACCENT)).border_color(rgb(ACCENT)).text_color(rgb(TEXT_ON_ACCENT)))
        .when(!checked, |d| d.bg(control_fill(rgb(SURFACE))).border_color(DIVIDER).text_color(TEXT_SECONDARY))
        .hover_fade(move |s| if checked { s } else { s.bg(control_fill(rgb(SURFACE_HI))) })
        .children(icon.map(|i| img(i).flex_none().size(px(13.)).opacity(if checked { 1. } else { TEXT_SECONDARY.rgba().a })))
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn automatic_compression_reaches_the_recorder(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-page-record-compression-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf")));
            let made = |cx: &App| (options(cx).video_quality_percent, options(cx).level);
            assert_eq!(made(cx), (50, 0));
            settings::set(cx, "videoCompression", 3);
            assert_eq!(made(cx), (15, 3));
            settings::set(cx, "videoQualityPercent", 10);
            assert_eq!(made(cx), (10, 3), "never better than the setting beside it");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    async fn the_dev_countdown_ticks_to_zero_and_leaves_no_window(cx: &mut gpui::TestAppContext) {
        let ran = cx.update(|cx| dev_countdown(true, 2, [0, 0, 800, 600], cx));
        assert_eq!(cx.update(session::countdown), 2);
        // A second one while the first counts is refused.
        let second = cx.update(|cx| dev_countdown(false, 3, [0, 0, 800, 600], cx));
        cx.run_until_parked_with_frame();
        assert_eq!(cx.update(session::countdown), 2);
        cx.advance_clock(std::time::Duration::from_millis(1100));
        assert_eq!(cx.update(session::countdown), 1);
        cx.advance_clock(std::time::Duration::from_millis(2300));
        cx.run_until_parked_with_frame();
        assert_eq!(cx.update(session::countdown), 0);
        assert!(ran.await && !second.await);
        assert!(cx.update(|cx| cx.windows().is_empty()));
    }

    #[test]
    fn the_tables_are_in_the_catalogues() {
        for text in GIF_QUALITY {
            assert!(unisic_i18n::known("RecordPage", "", text), "{text}");
        }
        for text in GIF_TIPS.into_iter().chain([WEBP_TIP]) {
            assert!(unisic_i18n::known("", "", text) && !unisic_i18n::needs_context(text), "{text}");
        }
    }

    #[test]
    fn the_keystroke_badge_takes_the_theme_colours() {
        // The unisic theme: Qt.rgba(0, 0, 0, 0.69) behind white.
        assert_eq!((rgba8(KEYSTROKE_BG.rgba()), rgba8(KEYSTROKE_TEXT.rgba())), ([0, 0, 0, 176], [255; 4]));
        assert_eq!(rgba8(gpui::Rgba { r: 1., g: 0.5, b: -0.1, a: 1.2 }), [255, 128, 0, 255]);
    }

    #[test]
    fn hotkeys_toggle_and_the_tray_only_starts() {
        use Step::*;
        let rec = Some(Phase::Recording);
        assert_eq!(plan(Action::RecordVideo, false, None, false, false), [Record(Kind::Region, false)]);
        assert_eq!(plan(Action::GifScreen, true, None, false, false), [Record(Kind::Screen, true)]);
        // A running ring holds no recording back: the two record side by side.
        assert_eq!(plan(Action::RecordVideo, false, None, true, true), [Record(Kind::Region, false)]);
        // A second press stops; the tray's row does nothing while a recording runs.
        assert_eq!(plan(Action::RecordGif, false, rec, false, false), [Stop]);
        assert_eq!(plan(Action::RecordWindow, true, rec, false, false), []);
        assert_eq!(plan(Action::PauseRecording, false, rec, false, false), [Pause]);
        assert_eq!(plan(Action::PauseRecording, false, Some(Phase::Encoding), false, false), []);
        // The hotkey stops both, the tray the recording first.
        assert_eq!(plan(Action::StopRecording, false, rec, true, true), [Stop, StopRing]);
        assert_eq!(plan(Action::StopRecording, true, rec, true, true), [Stop]);
        assert_eq!(plan(Action::StopRecording, true, None, true, true), [StopRing]);
        // Save clip starts the ring when it is off; a ring still looking for its window is not saved.
        assert_eq!(plan(Action::InstantReplay, false, None, true, true), [SaveClip]);
        assert_eq!(plan(Action::InstantReplay, false, rec, false, true), [StartRing]);
        assert_eq!(plan(Action::Clip(2), false, rec, true, true), [SaveClip]);
        assert_eq!(plan(Action::Clip(2), false, None, false, false), [StartRing]);
        assert_eq!(plan(Action::ReplayToggle, false, None, false, true), [StopRing]);
        assert_eq!(plan(Action::ReplayToggle, true, rec, false, false), [StartRing]);
        assert_eq!(plan(Action::Mark, false, rec, true, true), [Mark]);
    }

    #[gpui::test]
    fn a_window_recording_without_a_picker_starts_nothing(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Portal(false));
            record(Kind::Window, false, None, cx);
            assert!(session::status(cx).is_none());
        });
    }

    #[gpui::test]
    fn a_hidden_picker_forgets_its_apps_and_asks_again_when_shown(cx: &mut gpui::TestAppContext) {
        let history = cx.new(|_| Vec::new());
        let page = cx.new(|cx| RecordPage::new(history, cx));
        page.update(cx, |p, _| {
            assert!(p.picker_shows(true));
            assert!(!p.picker_shows(true));
            p.seen.push(AppEntry { id: "a".into(), label: "A".into(), icon: "a".into(), streams: 1 });
            p.icons.insert("a".into(), None);
            assert!(!p.picker_shows(false));
            assert!(p.seen.is_empty() && p.icons.is_empty());
            assert!(p.picker_shows(true));
        });
    }

    #[test]
    fn a_line_glyph_is_tinted_for_each_chip_state() {
        use unisic_capture::image::{Rgba, RgbaImage};
        let png = |opaque_rows: u32| {
            let image = RgbaImage::from_fn(8, 8, |_, y| Rgba([200, 0, 0, if y < opaque_rows { 255 } else { 0 }]));
            let mut out = Vec::new();
            image.write_to(&mut std::io::Cursor::new(&mut out), unisic_capture::image::ImageFormat::Png).unwrap();
            out
        };
        let first = |icon: &Arc<Image>| unisic_capture::image::load_from_memory(icon.bytes()).unwrap().into_rgba8().get_pixel(0, 0).0;
        let [plain, on] = app_icon(Some(png(2)), [0x102030, 0x405060]).unwrap();
        assert_eq!((first(&plain), first(&on)), ([0x10, 0x20, 0x30, 255], [0x40, 0x50, 0x60, 255]));
        let [plain, on] = app_icon(Some(png(8)), [0x102030, 0x405060]).unwrap();
        assert!(Arc::ptr_eq(&plain, &on));
        assert_eq!(first(&plain), [200, 0, 0, 255]);
        assert!(app_icon(None, [0, 0]).is_none());
    }

    #[test]
    fn each_app_icon_is_read_once() {
        let app = |id: &str, icon: &str| AppEntry { id: id.into(), label: id.into(), icon: icon.into(), streams: 1 };
        let mut icons = HashMap::from([("known".to_string(), None)]);
        let seen = [app("a", "firefox"), app("b", ""), app("c", "firefox"), app("d", "known"), app("e", "mpv")];
        assert_eq!(unread_icons(&seen, &mut icons), ["firefox", "mpv"]);
        assert!(unread_icons(&seen, &mut icons).is_empty());
    }

    #[test]
    fn app_chips_keep_their_place() {
        let app = |id: &str, streams| AppEntry { id: id.into(), label: id.to_uppercase(), icon: String::new(), streams };
        let mut seen = Vec::new();
        assert!(merge_apps(&mut seen, vec![app("a", 1), app("b", 2)]));
        assert!(!merge_apps(&mut seen, vec![app("b", 2), app("a", 1)]));
        assert!(merge_apps(&mut seen, vec![app("c", 1), app("b", 3)]));
        assert_eq!(seen, [app("a", 0), app("b", 3), app("c", 1)]);
    }
}
