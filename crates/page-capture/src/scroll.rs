//! Scrolling screenshots, after the original's ScrollCaptureController and
//! ScrollCaptureOverlay.qml. The region is picked on the frozen overlays; then stills of it
//! are taken one after another while the user scrolls, and stitched. The frame and the
//! controls sit outside the region, so no still holds them. Where the badge has no room
//! outside, the rows it covers are left out until Finish hides it.

pub mod page;
#[cfg(target_os = "linux")]
pub(crate) mod shape;

use crate::{region, selection::Rect};
use gpui::{
    App, AppContext, AsyncApp, Bounds, ClickEvent, Context, Div, FocusHandle, FontWeight, KeyDownEvent, ObjectFit,
    Pixels, Render, RenderImage, Task, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowId,
    WindowOptions, canvas, div, img, point, prelude::*, px, size,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};
use unisic_capture::{
    AreaGrabber, Image, Monitor,
    image::{Frame, imageops},
    stitch::{self, Outcome, ScrollStitcher},
};
use unisic_i18n::{arg, tr};
use unisic_kit::{kit, theme::*};
#[cfg(any(target_os = "linux", windows))]
use unisic_record::source::{Frame as Received, FrameSource, PixelFormat};

pub use region::Picked;

/// ScrollCaptureController::kBadgeRoom: logical px the badge needs above or below the region.
const BADGE_ROOM: i32 = 58;
/// The original samples its stream every 33 ms.
const TICK: Duration = Duration::from_millis(33);
const BORDER: f32 = 3.;
/// The stream sources' rate, the original's for them.
#[cfg(any(target_os = "linux", windows))]
const FPS: u32 = 30;
/// The preview card's picture box (108 x 268 logical px at its tallest), at twice that.
const PREVIEW: [u32; 2] = [216, 536];
#[cfg(not(windows))]
fn unsupported() -> String {
    tr("scrolling capture needs KWin, an X11 session or a compositor with a layer shell, it is not supported on this desktop yet").into()
}

/// Where the selection was confirmed: its monitor, and the rectangle in that monitor's
/// image pixels. Geometry is in root pixels on X11.
#[derive(Clone)]
pub(crate) struct Spot {
    pub name: String,
    pub geometry: [i32; 4],
    pub size: (u32, u32),
    pub rect: Rect,
    /// `rect` is the window a click picked, not an area.
    pub window: bool,
    /// Every monitor's geometry: the portal's answer is checked against them.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub monitors: Vec<[i32; 4]>,
}

/// Picks a region on the frozen `monitors`, captures it while the user scrolls, and calls
/// `done` once: the stitched image, `None` when cancelled or nothing was captured.
pub fn open(monitors: Vec<Monitor>, owner: Option<WindowId>, cx: &mut App, done: impl FnOnce(Picked, &mut App) + 'static) {
    region::open(region::Purpose::Scroll, monitors, owner, cx, done);
}

/// Whether this desktop can take the stills and draw the overlay, for the Scrolling tile.
pub fn supported(cx: &App) -> Task<bool> {
    let compositor = cx.compositor_name();
    cx.background_spawn(async move {
        match compositor {
            "X11" => cfg!(target_os = "linux"),
            "Wayland" => AreaGrabber::open().is_ok() || portal(),
            // capX11Capture: the desktop grabber is always there on Windows, and
            // screencapture on macOS.
            _ => cfg!(any(windows, target_os = "macos")),
        }
    })
}

/// A Wayland desktop with no layer shell (GNOME) and no X server for the helper to draw
/// the overlay on, as a Flatpak without --socket=x11 is.
pub fn without_x() -> bool {
    #[cfg(target_os = "linux")]
    return std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("DISPLAY").is_none() && !unisic_shell::dialogs::capable("layer-shell");
    #[cfg(not(target_os = "linux"))]
    false
}

/// The ScreenCast portal, with a layer shell for the overlay or, without one (GNOME), the
/// helper process on XWayland.
fn portal() -> bool {
    #[cfg(target_os = "linux")]
    return (unisic_shell::dialogs::capable("layer-shell") || crate::helper::wanted("Wayland")) && unisic_shell::dialogs::capable("screencast-portal");
    #[cfg(not(target_os = "linux"))]
    false
}

pub(crate) fn start(spot: Spot, cx: &mut App, done: impl FnOnce(Picked, &mut App) + 'static) {
    // The stitcher refuses frames below this, so the capture would end with nothing.
    if spot.rect.width() < ScrollStitcher::MIN_WIDTH as i32 || spot.rect.height() < ScrollStitcher::MIN_HEIGHT as i32 {
        return done(Err(tr("Selection is too small for scrolling capture").into()), cx);
    }
    unisic_shell::forceblur::note();
    cx.spawn(async move |cx| {
        let result = run(spot, cx).await;
        cx.update(|cx| done(result, cx));
    })
    .detach();
}

/// The region in the pixels its monitor's geometry counts in (see `unit`), rounded outwards
/// as ScrollCaptureController::start does, and the bottom rows the badge covers when it has
/// no room above or below.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Region {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    covered: i32,
}

impl Region {
    /// `k` of those pixels to a logical one: the badge is drawn in logical pixels.
    fn new(spot: &Spot, k: f32) -> Self {
        let [_, _, gw, gh] = spot.geometry;
        let room = (BADGE_ROOM as f32 * k).round() as i32;
        let (sx, sy) = (spot.size.0 as f64 / gw.max(1) as f64, spot.size.1 as f64 / gh.max(1) as f64);
        let r = spot.rect;
        let (left, top) = ((r.left as f64 / sx).floor() as i32, (r.top as f64 / sy).floor() as i32);
        let right = (r.right as f64 / sx).ceil() as i32;
        let bottom = ((r.bottom as f64 / sy).ceil() as i32).min(gh);
        let covered = if top < room && gh - bottom < room { bottom - (gh - room) } else { 0 };
        Region { x: left, y: top, w: right - left, h: bottom - top, covered }
    }
}

/// What a step of the capture came to: going on (with the stitcher's verdict on a new
/// still, if one was taken), or done with this image.
enum Step {
    Go(Option<Outcome>),
    Done(Option<Image>),
}

/// ScrollCaptureController's sampling without the stream and the window: what each tick
/// does with the newest still.
struct Controller {
    stitcher: ScrollStitcher,
    /// Rows of the region under the badge, and the region's height, in logical px.
    covered: i32,
    height: i32,
    controls: bool,
    finishing: bool,
    lost: bool,
    full: bool,
    unmatched: i32,
    wait: i32,
    /// `wait` at the latest start frame.
    start_tick: i32,
    /// The covered rows of the frame the image started from, for a capture scrolled up.
    start_rows: Option<Image>,
    /// The covered rows of the last finishing sample.
    finish_rows: Option<Image>,
}

/// What the overlay shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Status {
    controls: bool,
    finishing: bool,
    lost: bool,
    full: bool,
    frames: i32,
    width: u32,
    height: u32,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl Status {
    /// The helper's line: `s`, the four flags, then the frames and the image's size.
    fn line(&self) -> String {
        let flags: String = [self.controls, self.finishing, self.lost, self.full].map(|f| if f { '1' } else { '0' }).into_iter().collect();
        format!("s{flags} {} {} {}", self.frames, self.width, self.height)
    }

    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.strip_prefix('s')?.split(' ');
        let flags: Vec<bool> = fields.next()?.chars().map(|c| c == '1').collect();
        let [controls, finishing, lost, full] = flags[..] else { return None };
        Some(Status { controls, finishing, lost, full, frames: fields.next()?.parse().ok()?, width: fields.next()?.parse().ok()?, height: fields.next()?.parse().ok()? })
    }
}

/// What draws the frame and the badge: a window of this process, or the helper's.
enum Host {
    Window(WindowHandle<Overlay>),
    #[cfg(target_os = "linux")]
    Helper(crate::helper::Helper),
}

/// The helper's arguments after its flag: the screen, the region and the rows the badge
/// covers as fractions of the monitor, around the word that names this mode.
#[cfg(target_os = "linux")]
fn helper_args(spot: &Spot, region: Region) -> Vec<String> {
    let [_, _, gw, gh] = spot.geometry.map(|v| f64::from(v.max(1)));
    let fractions = [region.x as f64 / gw, region.y as f64 / gh, region.w as f64 / gw, region.h as f64 / gh];
    let mut args = crate::helper::screen_args(Some((&spot.name, spot.geometry)));
    args.extend(fractions.map(|f| f.to_string()));
    args.extend(["scroll".to_string(), (region.covered as f64 / gh).to_string()]);
    args
}

/// The region those arguments give on a monitor `w` by `h` pixels.
#[cfg(target_os = "linux")]
fn helper_region(args: &[String], w: i32, h: i32) -> Option<Region> {
    let f = |i: usize| args.get(i)?.parse::<f64>().ok().filter(|f| f.is_finite());
    let on = |f: f64, side: i32| (f * f64::from(side)).round() as i32;
    Some(Region { x: on(f(5)?, w), y: on(f(6)?, h), w: on(f(7)?, w), h: on(f(8)?, h), covered: on(f(10)?, h) })
}

/// The flag this mode shares with the recording frame's helper, as the original's.
#[cfg(target_os = "linux")]
const HELPER: &str = "--record-border-helper";

/// The helper's process: the frame and the badge on its monitor. The status comes as
/// lines of stdin; Finish and the cross answer `finish` and `cancel`. No preview card
/// and no keys, as the original's.
#[cfg(target_os = "linux")]
pub fn run_helper(args: &[String], cx: &mut App) {
    let parsed = crate::helper::monitor(args).and_then(|monitor| Ok((monitor, helper_region(args, monitor[2], monitor[3]).ok_or("the scrolling capture's region is missing")?)));
    let (monitor, region) = match parsed {
        Ok(parsed) => parsed,
        Err(e) => {
            eprintln!("unisic-gpui: helper: {e}");
            return cx.quit();
        }
    };
    cx.spawn(async move |cx| {
        let window = match open_window("", monitor, 1., region, true, cx).await {
            Ok(window) => window,
            Err(e) => {
                eprintln!("unisic-gpui: helper: {e}");
                return cx.update(|cx| cx.quit());
            }
        };
        cx.update(|cx| {
            crate::helper::lifeline(cx, move |line, cx| {
                if let Some(status) = Status::parse(line) {
                    let _ = window.update(cx, |o, _, cx| {
                        o.status = status;
                        cx.notify();
                    });
                }
            })
        });
        while let Ok(asked) = window.update(cx, |o, _, _| o.ask.take()) {
            match asked {
                Some(Ask::Finish) => crate::helper::say("finish"),
                Some(Ask::Cancel) => crate::helper::say("cancel"),
                None => {}
            }
            cx.background_executor().timer(crate::helper::POLL).await;
        }
    })
    .detach();
}

impl Controller {
    fn new(region: Region) -> Self {
        Controller {
            stitcher: ScrollStitcher::new(),
            covered: region.covered,
            height: region.h.max(1),
            controls: false,
            finishing: false,
            lost: false,
            full: false,
            unmatched: 0,
            wait: 0,
            start_tick: 0,
            start_rows: None,
            finish_rows: None,
        }
    }

    fn status(&self) -> Status {
        Status {
            controls: self.controls,
            finishing: self.finishing,
            lost: self.lost,
            full: self.full,
            frames: self.stitcher.frame_count(),
            width: self.stitcher.width(),
            height: self.stitcher.height(),
        }
    }

    fn set(&mut self, lost: bool, full: bool) {
        (self.lost, self.full) = (lost, full);
    }

    /// The start of sampleTick. A badge over the region waits until the start frame has
    /// stood for ~0.15 s (before the first scroll a restart replaces it), or a second
    /// without one; only the rows under it are lost then.
    fn tick(&mut self) -> Step {
        if !self.controls && !self.finishing {
            self.wait += 1;
            if self.wait >= 30 || (self.start_rows.is_some() && self.wait - self.start_tick >= 5) {
                self.controls = true;
            }
        }
        if self.finishing {
            self.wait += 1;
            if self.wait >= 45 {
                eprintln!("unisic-gpui: scroll capture: no frame after hiding the badge");
                return Step::Done(self.complete(false));
            }
        }
        Step::Go(None)
    }

    /// The rest of sampleTick, with the still just taken.
    fn frame(&mut self, frame: Image) -> Step {
        // Nothing of ours is over the region: the frame and the badge show from the first still.
        if self.covered == 0 {
            self.controls = true;
        }
        let (w, h) = frame.dimensions();
        // Rows of the still under the badge, rounded up so none of it is stitched.
        let cut = ((h as i32 * self.covered + self.height - 1) / self.height).clamp(0, h as i32) as u32;
        if self.finishing {
            return self.finish_tick(&frame, cut);
        }
        let rows = (cut > 0).then(|| imageops::crop_imm(&frame, 0, h - cut, w, cut).to_image());
        let body = if cut > 0 { imageops::crop_imm(&frame, 0, 0, w, h - cut).to_image() } else { frame };
        let outcome = self.stitcher.add_frame(body);
        if outcome == Outcome::Started && rows.is_some() {
            // Clean only while the badge is not drawn yet: a restart later may have it in them.
            self.start_rows = if self.controls { None } else { rows };
            self.start_tick = self.wait;
        }
        match outcome {
            Outcome::Started | Outcome::Stitched => {
                self.unmatched = 0;
                self.set(false, false);
            }
            Outcome::Unchanged => {
                self.unmatched = 0;
                let full = self.stitcher.is_full();
                self.set(false, full);
            }
            // ~0.3 s of stills that moved but fit nowhere: scrolled further than the
            // region between two of them.
            Outcome::Unmatched => {
                self.unmatched += 1;
                if self.unmatched >= 10 {
                    self.set(true, false);
                }
            }
            Outcome::Full => self.set(false, true),
        }
        Step::Go(Some(outcome))
    }

    /// Ends now, or first hides the badge so a still can give the rows under it.
    fn finish(&mut self) -> Step {
        if self.finishing {
            return Step::Go(None);
        }
        if self.covered > 0 && !self.stitcher.is_empty() {
            self.finishing = true;
            self.wait = 0;
            return Step::Go(None);
        }
        Step::Done(self.complete(false))
    }

    /// Finishing with the badge hidden: a settled still without it gives the rows it covered.
    fn finish_tick(&mut self, frame: &Image, cut: u32) -> Step {
        let (w, h) = frame.dimensions();
        let rows = imageops::crop_imm(frame, 0, h - cut, w, cut).to_image();
        let settled = self.finish_rows.as_ref() == Some(&rows);
        // The compositor drops the badge a frame or two after the hide, or fades it out
        // over a few: ~0.3 s, then two stills that agree, or whatever is there after a second.
        if self.wait < 10 || (!settled && self.wait < 30) {
            self.finish_rows = Some(rows);
            return Step::Go(None);
        }
        // Below the newest stitched frame, if the page has not moved since.
        let body = imageops::crop_imm(frame, 0, 0, w, h - cut).to_image();
        let added = !stitch::find_shift(self.stitcher.last_frame(), &body).changed
            && self.stitcher.append_below(self.stitcher.frame_pos(), &rows);
        Step::Done(self.complete(added))
    }

    /// completeFinish: scrolled up, the image ends with the frame it started from.
    fn complete(&mut self, added: bool) -> Option<Image> {
        if self.covered > 0 && !added && !self.start_rows.as_ref().is_some_and(|rows| self.stitcher.append_below(0, rows)) {
            eprintln!("unisic-gpui: scroll capture: the rows under the badge are missing (finished away from the bottom of the image)");
        }
        self.finishing = false;
        // The canvas can be hundreds of MB.
        std::mem::replace(&mut self.stitcher, ScrollStitcher::new()).image()
    }
}

/// Timings and outcomes, printed after a dev run.
#[derive(Default)]
struct Stats {
    grab_ms: Vec<f32>,
    stitch_ms: Vec<f32>,
    outcomes: [u32; 5],
}

impl Stats {
    fn report(&self, ticks: u32, elapsed: Duration) -> String {
        let pick = |v: &[f32], at: f32| {
            let mut v = v.to_vec();
            v.sort_by(f32::total_cmp);
            v.get(((v.len() as f32 - 1.) * at).round().max(0.) as usize).copied().unwrap_or(0.)
        };
        let [started, stitched, unchanged, unmatched, full] = self.outcomes;
        format!(
            "{ticks} ticks in {} ms ({:.1} ms each); still median {:.1} ms, max {:.1}; stitch median {:.1} ms, max {:.1}; \
             started {started}, stitched {stitched}, unchanged {unchanged}, unmatched {unmatched}, full {full}",
            elapsed.as_millis(),
            elapsed.as_secs_f32() * 1000. / ticks.max(1) as f32,
            pick(&self.grab_ms, 0.5),
            pick(&self.grab_ms, 1.),
            pick(&self.stitch_ms, 0.5),
            pick(&self.stitch_ms, 1.),
        )
    }
}

/// Where the stills come from: KWin's ScreenShot2, or one of the recorder's frame sources
/// (an X11 session's screen, the ScreenCast portal's stream) with the frame it gave last.
enum Frames {
    #[cfg_attr(windows, allow(dead_code))]
    Kwin(AreaGrabber),
    #[cfg(any(target_os = "linux", windows))]
    Stream(Box<dyn FrameSource>, Received),
}

impl Frames {
    /// ScrollCaptureController's grabber order: the X server's screen on X11, KWin's
    /// stills, then the portal and its dialog. None when the dialog was cancelled.
    fn open(x11: bool, area: [i32; 4], spot: &Spot) -> Result<Option<Self>, String> {
        #[cfg(target_os = "linux")]
        {
            use unisic_record::source::{self, Backend, Pointer, Target};
            let stream = |s: Box<dyn FrameSource>| Some(Frames::Stream(s, Received::default()));
            if x11 {
                return unisic_record::x11::Grab::open(None, area, spot.geometry, false, FPS).map(|g| stream(Box::new(g)));
            }
            if let Ok(grabber) = AreaGrabber::open() {
                return Ok(Some(Frames::Kwin(grabber)));
            }
            if !portal() {
                return Err(unsupported());
            }
            let scale = spot.size.0 as f64 / spot.geometry[2].max(1) as f64;
            let target = Target::Area { rect: area, screen: spot.geometry, scale, name: spot.name.clone(), monitors: spot.monitors.clone() };
            match source::open(&target, Backend::Portal, Pointer::Hidden, FPS) {
                Ok(s) => Ok(stream(s)),
                Err(e) if e == "cancelled" => Ok(None),
                Err(e) => Err(e),
            }
        }
        // The recorder's grabber at its 30 fps, without the pointer, as the original's.
        #[cfg(windows)]
        {
            let _ = (x11, spot);
            unisic_record::win::grab::Grab::open(area, false, FPS).map(|g| Some(Frames::Stream(Box::new(g), Received::default())))
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = (x11, area, spot);
            AreaGrabber::open().map(|g| Some(Frames::Kwin(g))).map_err(|_| unsupported())
        }
    }

    /// The newest still of `area`; None when the stream has none newer, unless `again`
    /// asks for its last one once more (finishing reads every tick: the page may not change).
    fn grab(&mut self, area: [i32; 4], again: bool) -> Result<Option<Image>, String> {
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = again;
        match self {
            Frames::Kwin(grabber) => grabber.grab(area).map(Some),
            #[cfg(any(target_os = "linux", windows))]
            Frames::Stream(source, frame) => Ok(if source.latest(frame)? || again { still(frame) } else { None }),
        }
    }
}

/// The recorder's frame as an opaque RGBA still; None before the first one.
#[cfg(any(target_os = "linux", windows))]
fn still(frame: &Received) -> Option<Image> {
    let len = frame.width as usize * frame.height as usize * 4;
    let mut data = frame.data.get(..len).filter(|_| len > 0)?.to_vec();
    let bgr = matches!(frame.format, PixelFormat::Bgra | PixelFormat::Bgrx);
    for p in data.chunks_exact_mut(4) {
        if bgr {
            p.swap(0, 2);
        }
        // The x formats leave the fourth byte undefined; a screen is opaque anyway.
        p[3] = 255;
    }
    Image::from_raw(frame.width, frame.height, data)
}

/// The controller with its source of stills, on a thread of its own: the recorder's
/// sources stay on the thread that opened them.
struct Worker {
    frames: Frames,
    /// The region in the desktop's logical layout.
    area: [i32; 4],
    ctl: Controller,
    stats: Stats,
}

struct Tick {
    done: Option<Picked>,
    status: Status,
    preview: Option<Arc<RenderImage>>,
}

impl Tick {
    fn end(picked: Picked) -> Self {
        Tick { done: Some(picked), status: Status::default(), preview: None }
    }
}

impl Worker {
    fn tick(&mut self, finish: bool) -> Tick {
        let mut step = if finish { self.ctl.finish() } else { Step::Go(None) };
        if let Step::Go(_) = step {
            step = self.ctl.tick();
        }
        if let Step::Go(_) = step {
            let t = Instant::now();
            match self.frames.grab(self.area, self.ctl.finishing) {
                Ok(None) => {}
                Ok(Some(frame)) => {
                    let grabbed = t.elapsed();
                    step = self.ctl.frame(frame);
                    if let Step::Go(Some(outcome)) = step {
                        if self.stats.grab_ms.len() == 256 {
                            self.stats.grab_ms.remove(0);
                            self.stats.stitch_ms.remove(0);
                        }
                        self.stats.grab_ms.push(grabbed.as_secs_f32() * 1000.);
                        self.stats.stitch_ms.push((t.elapsed() - grabbed).as_secs_f32() * 1000.);
                        self.stats.outcomes[outcome as usize] += 1;
                    }
                }
                // Refused from the start (KWin did not authorize us): nothing to finish.
                Err(e) if self.ctl.stitcher.is_empty() => return Tick::end(Err(e)),
                // A stream that failed is gone for good: what was stitched is the image.
                Err(e) if !matches!(self.frames, Frames::Kwin(_)) => {
                    eprintln!("unisic-gpui: scroll capture: {e}");
                    step = Step::Done(self.ctl.complete(false));
                }
                Err(e) => eprintln!("unisic-gpui: scroll capture: {e}"),
            }
        }
        match step {
            Step::Done(image) => Tick::end(Ok(image)),
            Step::Go(outcome) => {
                let grew = matches!(outcome, Some(Outcome::Started | Outcome::Stitched));
                let preview = (grew && self.ctl.stitcher.frame_count() > 1).then(|| self.preview()).flatten();
                Tick { done: None, status: self.ctl.status(), preview }
            }
        }
    }

    /// ScrollPreviewProvider's default size.
    fn preview(&self) -> Option<Arc<RenderImage>> {
        self.ctl.stitcher.preview(PREVIEW[0], PREVIEW[1]).map(render_image)
    }
}

/// BGRA for gpui.
fn render_image(mut image: Image) -> Arc<RenderImage> {
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([Frame::new(image)]))
}

/// Starts the worker's thread: it opens its frames (the portal's dialog shows before the
/// overlay does), answers once, `done` set when that failed, then once a tick for every
/// ask, until the asking side is dropped. With `dev` it prints the run's timings.
fn spawn(open: impl FnOnce() -> Result<Option<Frames>, String> + Send + 'static, area: [i32; 4], region: Region, dev: bool) -> Result<(SyncSender<bool>, Receiver<Tick>), String> {
    let (ask, asks) = mpsc::sync_channel::<bool>(1);
    let (answer, answers) = mpsc::sync_channel::<Tick>(1);
    let work = move || {
        let frames = match open() {
            Ok(Some(frames)) => frames,
            failed => return drop(answer.send(Tick::end(failed.map(|_| None)))),
        };
        let mut worker = Worker { frames, area, ctl: Controller::new(region), stats: Stats::default() };
        if answer.send(Tick { done: None, status: Status::default(), preview: None }).is_err() {
            return;
        }
        let began = Instant::now();
        let mut ticks = 0u32;
        while let Ok(finish) = asks.recv() {
            let tick = worker.tick(finish);
            ticks += 1;
            let done = tick.done.is_some();
            if done && dev {
                eprintln!("unisic-gpui: scroll capture: {}", worker.stats.report(ticks, began.elapsed()));
            }
            if answer.send(tick).is_err() || done {
                break;
            }
        }
    };
    std::thread::Builder::new().name("scroll-capture".into()).spawn(work).map_err(|e| format!("scrolling capture: {e}"))?;
    Ok((ask, answers))
}

/// The worker's next answer, waited for off the main thread.
async fn answer(answers: Receiver<Tick>, cx: &AsyncApp) -> (Receiver<Tick>, Tick) {
    cx.background_spawn(async move {
        let tick = answers.recv().unwrap_or_else(|_| Tick::end(Err("the scrolling capture stopped".into())));
        (answers, tick)
    })
    .await
}

/// How many pixels of a monitor's `geometry` make a logical one: Windows gives geometry in
/// physical pixels, X11 in root pixels, Wayland and macOS in logical ones.
async fn unit(spot: &Spot, x11: bool, cx: &mut AsyncApp) -> f32 {
    if cfg!(windows) {
        let display = cx.update(|cx| region::display_for(&spot.name, spot.geometry, &cx.displays()));
        display.map_or(1., |d| spot.geometry[2] as f32 / f32::from(d.bounds().size.width))
    } else if x11 {
        cx.background_spawn(async { unisic_capture::primary_screen() }).await.map_or(1., |(.., scale)| scale)
    } else {
        1.
    }
}

/// `rect` in logical pixels, `k` of its own to each.
fn logical(rect: [i32; 4], k: f32) -> Bounds<Pixels> {
    let [x, y, w, h] = rect.map(|v| px(v as f32 / k));
    Bounds::new(point(x, y), size(w, h))
}

async fn run(spot: Spot, cx: &mut AsyncApp) -> Picked {
    let x11 = cx.update(|cx| cx.compositor_name()) == "X11";
    let k = unit(&spot, x11, cx).await;
    let region = Region::new(&spot, k);
    let [gx, gy, ..] = spot.geometry;
    let area = [gx + region.x, gy + region.y, region.w, region.h];
    let dev = dev_end();
    let at = spot.clone();
    let (ask, answers) = spawn(move || Frames::open(x11, area, &at), area, region, dev.is_some())?;
    let (mut answers, ready) = answer(answers, cx).await;
    if let Some(done) = ready.done {
        return done;
    }
    // On a Wayland compositor with no layer shell (GNOME) the helper draws the overlay.
    #[cfg(target_os = "linux")]
    let helped = !x11 && crate::helper::wanted("Wayland");
    #[cfg(not(target_os = "linux"))]
    let helped = false;
    let mut host = if helped {
        #[cfg(target_os = "linux")]
        {
            Host::Helper(crate::helper::Helper::spawn(std::iter::once(HELPER.to_string()).chain(helper_args(&spot, region)))?)
        }
        #[cfg(not(target_os = "linux"))]
        unreachable!()
    } else {
        Host::Window(open_window(&spot.name, spot.geometry, k, region, x11, cx).await?)
    };
    let began = Instant::now();
    let mut ticks = 0u32;
    #[cfg(target_os = "linux")]
    let mut told = None;
    let result = loop {
        let at = Instant::now();
        // A closed overlay cancels, like its Cancel button.
        let asked = match &host {
            Host::Window(window) => window.update(cx, |o, _, _| o.ask.take()).unwrap_or(Some(Ask::Cancel)),
            #[cfg(target_os = "linux")]
            Host::Helper(helper) => {
                let (tokens, alive) = helper.poll();
                let asked = tokens.iter().find_map(|t| match t.as_str() {
                    "finish" => Some(Ask::Finish),
                    "cancel" => Some(Ask::Cancel),
                    _ => None,
                });
                asked.or((!alive).then_some(Ask::Cancel))
            }
        };
        if asked == Some(Ask::Cancel) {
            break Ok(None);
        }
        let finish = asked == Some(Ask::Finish) || dev.is_some_and(|end| end.reached(ticks, began.elapsed()));
        let tick;
        (answers, tick) = if ask.send(finish).is_ok() { answer(answers, cx).await } else { (answers, Tick::end(Err("the scrolling capture stopped".into()))) };
        ticks += 1;
        if let Some(done) = tick.done {
            break done;
        }
        match &mut host {
            Host::Window(window) => {
                let _ = window.update(cx, |o, window, cx| {
                    if o.status != tick.status {
                        o.status = tick.status;
                        cx.notify();
                    }
                    if let Some(preview) = tick.preview {
                        if let Some(old) = o.preview.replace(preview) {
                            let _ = window.drop_image(old);
                        }
                        cx.notify();
                    }
                });
            }
            #[cfg(target_os = "linux")]
            Host::Helper(helper) => {
                if told != Some(tick.status) {
                    helper.send(&tick.status.line());
                    told = Some(tick.status);
                }
            }
        }
        cx.background_executor().timer(TICK.saturating_sub(at.elapsed())).await;
    };
    // A helper goes with its handle.
    #[cfg_attr(not(target_os = "linux"), allow(irrefutable_let_patterns))]
    if let Host::Window(window) = host {
        let _ = window.update(cx, |o, window, _| {
            if let Some(old) = o.preview.take() {
                let _ = window.drop_image(old);
            }
            window.remove_window();
        });
    }
    result
}

/// A transparent layer surface over the whole monitor, on top of everything, that takes
/// input only on the badge and the preview card. The keyboard only after a click on them,
/// so the scrolled window keeps it otherwise. On X11 an override-redirect window, which
/// XShape cuts down instead. `k` is `unit`'s; Shape::new places an X11 window by itself.
async fn open_window(screen: &str, geometry: [i32; 4], k: f32, region: Region, x11: bool, cx: &mut AsyncApp) -> Result<WindowHandle<Overlay>, String> {
    let display = cx.update(|cx| region::display_for(screen, geometry, &cx.displays()));
    #[cfg(target_os = "linux")]
    let kind = if x11 {
        gpui::WindowKind::PopUp
    } else {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        gpui::WindowKind::LayerShell(LayerShellOptions {
            // KWin types a layer surface by its namespace, and the Better Blur forks skip a
            // dock; any other type they blur, and with it the region under this frame.
            namespace: "dock".into(),
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: Some(px(-1.)),
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            ..Default::default()
        })
    };
    #[cfg(not(target_os = "linux"))]
    let kind = gpui::WindowKind::PopUp;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(logical(geometry, k))),
        kind,
        display_id: display.map(|d| d.id()),
        focus: false,
        show: true,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(unisic_shell::DESKTOP_ID.into()),
        titlebar: None,
        ..Default::default()
    };
    let opened = cx.update(|cx| {
        cx.open_window(options, move |window, cx| {
            #[cfg(windows)]
            crate::through::no_frame(window);
            #[cfg(target_os = "linux")]
            let shape = x11.then(|| shape::Shape::new(window, geometry).map(Rc::new));
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                Overlay {
                    region,
                    device: x11 || cfg!(windows),
                    status: Status::default(),
                    preview: None,
                    ask: None,
                    focus,
                    parts: Rc::new(Cell::new([None; 2])),
                    input: Rc::new(RefCell::new(None)),
                    #[cfg(target_os = "linux")]
                    shape,
                }
            })
        })
    });
    let window = opened.await.map_err(|e| e.to_string())?;
    // Without its shape an X11 overlay would take every click meant for the page.
    #[cfg(target_os = "linux")]
    if let Ok(Some(Err(e))) = window.update(cx, |o, _, _| o.shape.clone()) {
        let _ = window.update(cx, |_, window, _| window.remove_window());
        return Err(e);
    }
    Ok(window)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    Finish,
    Cancel,
}

struct Overlay {
    region: Region,
    /// The region is in device pixels, not logical ones.
    device: bool,
    status: Status,
    preview: Option<Arc<RenderImage>>,
    ask: Option<Ask>,
    focus: FocusHandle,
    /// The badge and the preview card as last laid out, the only parts that take input.
    parts: Rc<Cell<[Option<Bounds<Pixels>>; 2]>>,
    /// The input region last given to the compositor, and whether the frame showed then.
    input: Rc<RefCell<Option<(bool, Vec<Bounds<Pixels>>)>>>,
    /// The X11 window's shape; an error when it could not be had.
    #[cfg(target_os = "linux")]
    shape: Option<Result<Rc<shape::Shape>, String>>,
}

/// Notes where its parent is laid out, as part `i` of the input region.
fn measure(parts: &Rc<Cell<[Option<Bounds<Pixels>>; 2]>>, i: usize) -> impl IntoElement {
    let parts = parts.clone();
    canvas(
        move |bounds, _, _| {
            let mut p = parts.get();
            p[i] = Some(bounds);
            parts.set(p);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// One side of the frame: the accent between two contrast hairlines along its length.
fn bar([x, y, w, h]: [f32; 4], across: bool) -> Div {
    let line = || div().absolute().bg(RECORD_FRAME_CONTRAST);
    let (a, b) = if across {
        (line().top_0().left_0().w_full().h(px(1.)), line().bottom_0().left_0().w_full().h(px(1.)))
    } else {
        (line().left_0().top_0().h_full().w(px(1.)), line().right_0().top_0().h_full().w(px(1.)))
    };
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).bg(rgb(ACCENT)).child(a).child(b)
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = window.viewport_size();
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));
        // On X11 XShape stands in for the input region.
        #[cfg(target_os = "linux")]
        let shape = self.shape.as_ref().and_then(|s| s.as_ref().ok()).cloned();
        let k = if self.device { window.scale_factor() } else { 1. };
        let Region { x, y, w, h, covered } = self.region;
        let (at, covered) = (logical([x, y, w, h], k), covered as f32 / k);
        let [x, y, w, h] = [at.origin.x, at.origin.y, at.size.width, at.size.height].map(f32::from);
        let s = self.status;
        self.parts.set([None; 2]);
        // Finishing hides the whole window, as the original does.
        let controls = s.controls && !s.finishing;

        // Strictly outside the captured region.
        let sides = [
            ([x - BORDER, y - BORDER, w + 2. * BORDER, BORDER], true),
            ([x - BORDER, y + h, w + 2. * BORDER, BORDER], true),
            ([x - BORDER, y, BORDER, h], false),
            ([x + w, y, BORDER, h], false),
        ];
        let drawn: Vec<_> = sides.iter().filter(|_| controls).map(|([x, y, w, h], _)| Bounds::new(point(px(*x), px(*y)), size(px(*w), px(*h)))).collect();
        let frame = sides.map(|(r, across)| bar(r, across));

        let text = if s.lost {
            tr("Scrolled too far at once - scroll back a little").to_string()
        } else if s.full {
            tr("Size limit reached - press Finish").to_string()
        } else if s.frames <= 1 {
            tr("Scroll down to capture...").to_string()
        } else {
            arg(tr("%1 × %2 px (%3)"), &[&s.width, &s.height, &s.frames])
        };
        let badge = div()
            .id("scroll-badge")
            .flex_none()
            .h(px(38.))
            // QML draws the border inside the width; gpui adds it.
            .px(px(11.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded_full()
            .bg(rgb(PRIMARY))
            .border_1()
            .border_color(DIVIDER)
            .child(kit::icon("line-scroll", 16.).text_color(rgb(if s.lost { DANGER } else { ACCENT })))
            .child(
                kit::txt(FONT_M)
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .text_color(rgb(if s.lost { DANGER } else { TEXT_PRIMARY }))
                    .child(text),
            )
            .child(div().w(px(1.)).h(px(18.)).bg(DIVIDER))
            .child(
                kit::button("scroll-finish", tr("Finish"), "checkmark", kit::Variant::Filled, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, _| this.ask = Some(Ask::Finish))),
            )
            .child(
                kit::icon_button("scroll-cancel", "close", 18., false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, _| this.ask = Some(Ask::Cancel))),
            )
            .child(measure(&self.parts, 0));
        // A full-height region has no room outside: the badge sits over its bottom rows,
        // which the stills leave out.
        let above = covered == 0. && y - 38. - 10. >= 0.;
        // x = max(10, min(width - badge - 10, region x)): the spacer gives way at the edge.
        let badge_row = div()
            .absolute()
            .top(px(if above { y - 48. } else { y + h - covered + 10. }))
            .left(px(10.))
            .right(px(10.))
            .flex()
            .child(div().min_w_0().w(px((x - 10.).max(0.))))
            .child(badge);

        // Only beside the region: anywhere over it, the card would be stitched in.
        let card_h = if s.height > 0 { s.height as f32 * 100. / s.width.max(1) as f32 } else { 100. }.clamp(90., 300.);
        let right = x + w + 120. + 16. <= vw;
        let left = x - 120. - 16. >= 0.;
        let card = (!s.finishing && s.frames > 1 && (right || left)).then(|| {
            div()
                .id("scroll-preview")
                .absolute()
                .left(px(if right { x + w + 12. } else { x - 120. - 12. }))
                .top(px(y.min(vh - card_h - 10.).max(10.)))
                .w(px(120.))
                .h(px(card_h))
                .rounded(px(RADIUS_S))
                .bg(rgb(PRIMARY))
                .border_1()
                .border_color(rgb(ACCENT))
                .p(px(5.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .w_full()
                        .h(px(card_h - 32.))
                        .overflow_hidden()
                        .children(self.preview.clone().map(|p| img(p).size_full().object_fit(ObjectFit::Contain))),
                )
                .child(
                    kit::txt(FONT_S)
                        .font_weight(FontWeight::BOLD)
                        .text_color(TEXT_SECONDARY)
                        .text_center()
                        .child(arg(tr("%1 px"), &[&s.height])),
                )
                .child(measure(&self.parts, 1))
        });

        let (parts, input) = (self.parts.clone(), self.input.clone());
        div()
            .id("scroll-overlay")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                // The Enter that confirmed the region may still be down.
                if e.is_held {
                    return;
                }
                this.ask = match e.keystroke.key.as_str() {
                    "enter" | "space" => Some(Ask::Finish),
                    "escape" => Some(Ask::Cancel),
                    _ => return,
                };
                cx.stop_propagation();
            }))
            .when(controls, |d| d.children(frame).child(badge_row))
            .children(card)
            // Last, so the parts above are laid out by now.
            .child(
                canvas(
                    move |_, window, _cx| {
                        let now: Vec<_> = parts.get().into_iter().flatten().collect();
                        if input.borrow().as_ref().is_some_and(|(c, n)| *c == controls && *n == now) {
                            return;
                        }
                        #[cfg(target_os = "linux")]
                        let shaped = shape.map(|shape| shape.set(&[&drawn[..], &now[..]].concat(), &now, window.scale_factor())).is_some();
                        #[cfg(not(target_os = "linux"))]
                        let shaped = {
                            let _ = &drawn;
                            false
                        };
                        if !shaped {
                            window.set_input_region(Some(&now));
                        }
                        #[cfg(windows)]
                        if input.borrow().is_none() {
                            let input = input.clone();
                            crate::through::watch(window, _cx, move || input.borrow().as_ref().map(|(_, now)| now.clone()).unwrap_or_default());
                        }
                        *input.borrow_mut() = Some((controls, now));
                    },
                    |_, _, _, _| {},
                )
                .absolute(),
            )
    }
}

/// UNISIC_GPUI_SCROLL_LOOK=going|lost|full|covered: the overlay in a plain window of ours
/// over a still of the dev page, so a window screenshot can show it.
pub fn look(state: &str, cx: &mut App) -> Result<(), String> {
    let region = match state {
        "covered" => Region { x: 200, y: 0, w: 500, h: 700, covered: BADGE_ROOM },
        _ => Region { x: 200, y: 120, w: 500, h: 450, covered: 0 },
    };
    let (w, h) = (region.w as u32, region.h as u32);
    let page = page::render(w);
    let mut ctl = Controller::new(region);
    for off in (0..=720).step_by(60) {
        let _ = ctl.frame(imageops::crop_imm(&page, 0, off, w, h).to_image());
    }
    let mut status = Status { controls: true, ..ctl.status() };
    match state {
        "going" | "covered" => {}
        "lost" => status.lost = true,
        "full" => status.full = true,
        _ => return Err(format!("want going, lost, full or covered, got {state:?}")),
    }
    let preview = ctl.stitcher.preview(PREVIEW[0], PREVIEW[1]).map(render_image);
    let still = render_image(imageops::crop_imm(&page, 0, 720, w, h).to_image());
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1060.), px(700.)), cx))),
        window_decorations: Some(gpui::WindowDecorations::Client),
        app_id: Some(unisic_shell::DESKTOP_ID.into()),
        ..Default::default()
    };
    let opened = cx.open_window(options, move |_, cx| {
        let overlay = cx.new(|cx| Overlay {
            region,
            device: false,
            status,
            preview,
            ask: None,
            focus: cx.focus_handle(),
            parts: Default::default(),
            input: Default::default(),
            #[cfg(target_os = "linux")]
            shape: None,
        });
        cx.new(|_| Look { overlay, still, region })
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            eprintln!("{DEV_LOOK}: {e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    Ok(())
}

pub const DEV_LOOK: &str = "UNISIC_GPUI_SCROLL_LOOK";

struct Look {
    overlay: gpui::Entity<Overlay>,
    still: Arc<RenderImage>,
    region: Region,
}

impl Render for Look {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Region { x, y, w, h, .. } = self.region;
        div()
            .size_full()
            .relative()
            .bg(rgb(BACKGROUND))
            .child(img(self.still.clone()).absolute().left(px(x as f32)).top(px(y as f32)).w(px(w as f32)).h(px(h as f32)))
            .child(div().absolute().inset_0().child(self.overlay.clone()))
    }
}

const DEV_SCROLL: &str = "UNISIC_GPUI_SCROLL";

/// Whether the dev hook is set; the Capture page then starts a scrolling capture on its own.
pub fn dev_mode() -> bool {
    std::env::var_os(DEV_SCROLL).is_some()
}

/// UNISIC_GPUI_SCROLL="<n>f" finishes a capture after n stills, "<n>ms" after that long;
/// UNISIC_GPUI_REGION picks its rectangle. The run's timings go to stderr.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DevEnd {
    Stills(u32),
    After(Duration),
}

impl DevEnd {
    fn reached(self, ticks: u32, elapsed: Duration) -> bool {
        match self {
            DevEnd::Stills(n) => ticks >= n,
            DevEnd::After(t) => elapsed >= t,
        }
    }
}

fn dev_end() -> Option<DevEnd> {
    let spec = std::env::var(DEV_SCROLL).ok()?;
    let end = parse_end(&spec);
    if end.is_none() {
        eprintln!("{DEV_SCROLL}: want <n>f or <n>ms, got {spec:?}");
    }
    end
}

fn parse_end(spec: &str) -> Option<DevEnd> {
    if let Some(ms) = spec.strip_suffix("ms") {
        return ms.trim().parse().ok().map(|ms| DevEnd::After(Duration::from_millis(ms)));
    }
    spec.strip_suffix('f')?.trim().parse().ok().map(DevEnd::Stills)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(geometry: [i32; 4], size: (u32, u32), [left, top, right, bottom]: [i32; 4]) -> Spot {
        Spot { name: String::new(), geometry, size, rect: Rect { left, top, right, bottom }, window: false, monitors: vec![geometry] }
    }

    /// The part of `page` a region `h` rows tall shows scrolled to `off`.
    fn view(page: &Image, off: u32, h: u32) -> Image {
        imageops::crop_imm(page, 0, off, page.width(), h).to_image()
    }

    fn done(step: Step) -> Option<Image> {
        match step {
            Step::Done(image) => image,
            Step::Go(_) => panic!("still going"),
        }
    }

    #[test]
    fn the_helper_gets_the_status_and_the_region() {
        let status = Status { controls: true, finishing: false, lost: true, full: false, frames: 12, width: 800, height: 4200 };
        assert_eq!(status.line(), "s1010 12 800 4200");
        assert_eq!(Status::parse(&status.line()), Some(status));
        assert_eq!(Status::parse(&Status::default().line()), Some(Status::default()));
        assert_eq!(Status::parse("s10 1 2 3"), None);
        assert_eq!(Status::parse("c3"), None);
        #[cfg(target_os = "linux")]
        {
            let spot = Spot { name: "DP-1".into(), geometry: [1920, 0, 1000, 800], size: (1000, 800), rect: Rect { left: 0, top: 0, right: 1, bottom: 1 }, window: false, monitors: Vec::new() };
            let region = Region { x: 100, y: 200, w: 500, h: 400, covered: 58 };
            let args = helper_args(&spot, region);
            assert_eq!(args[..5], ["DP-1", "1920", "0", "1000", "800"]);
            assert_eq!(args[9], "scroll");
            assert_eq!(helper_region(&args, 1000, 800), Some(region));
            assert_eq!(helper_region(&args, 2000, 1600), Some(Region { x: 200, y: 400, w: 1000, h: 800, covered: 116 }), "an X server at twice the pixels");
            assert_eq!(helper_region(&args[..9], 1000, 800), None);
        }
    }

    #[test]
    fn region_rounds_outwards_and_covers_the_full_height() {
        let r = Region::new(&spot([0, 0, 1000, 800], (1250, 1000), [10, 20, 1011, 501]), 1.);
        assert_eq!(r, Region { x: 8, y: 16, w: 801, h: 385, covered: 0 });
        let r = Region::new(&spot([2560, 0, 1000, 800], (1000, 800), [100, 0, 600, 800]), 1.);
        assert_eq!(r, Region { x: 100, y: 0, w: 500, h: 800, covered: BADGE_ROOM });
        // Room below is enough.
        assert_eq!(Region::new(&spot([0, 0, 1000, 800], (1000, 800), [0, 0, 500, 700]), 1.).covered, 0);
    }

    /// Windows and X11 geometry is in device pixels: gpui, given the logical bounds, must land
    /// on the same ones, and the badge needs its room in them. Wayland and macOS are logical.
    #[test]
    fn device_pixel_geometry_survives_the_way_through_logical_bounds() {
        for k in [1., 1.25, 1.5, 1.75, 2.] {
            for rect in [[0, 0, 2560, 1440], [-1920, 37, 1921, 1079], [2560, -300, 3840, 2160]] {
                let back = logical(rect, k).to_device_pixels(k);
                assert_eq!([back.origin.x, back.origin.y, back.size.width, back.size.height].map(i32::from), rect, "at {k}");
            }
        }
        assert_eq!(logical([1920, 0, 1512, 982], 1.), Bounds::new(point(px(1920.), px(0.)), size(px(1512.), px(982.))));
        let tall = spot([2560, 0, 2560, 1440], (2560, 1440), [300, 60, 900, 1440]);
        assert_eq!(Region::new(&tall, 1.5), Region { x: 300, y: 60, w: 600, h: 1380, covered: 87 });
        assert_eq!(Region::new(&tall, 1.).covered, 0);
    }

    #[test]
    fn dev_end_spec() {
        assert_eq!(parse_end("40f"), Some(DevEnd::Stills(40)));
        assert_eq!(parse_end("2500ms"), Some(DevEnd::After(Duration::from_millis(2500))));
        assert_eq!(parse_end("40"), None);
        assert_eq!(parse_end("fast"), None);
    }

    #[test]
    fn scrolled_stills_give_the_page() {
        let page = page::render(400);
        let mut ctl = Controller::new(Region { x: 0, y: 100, w: 400, h: 300, covered: 0 });
        for off in (0..=900).step_by(45) {
            assert!(matches!(ctl.tick(), Step::Go(None)));
            assert!(matches!(ctl.frame(view(&page, off, 300)), Step::Go(Some(_))));
            assert!(ctl.controls);
        }
        assert_eq!(ctl.status().frames, 21);
        let image = done(ctl.finish()).expect("an image");
        assert!(image == view(&page, 0, 1200), "{:?}", image.dimensions());
    }

    #[test]
    fn rows_under_the_badge_come_from_a_still_without_it() {
        let page = page::render(400);
        let (h, covered) = (300, 58);
        let mut ctl = Controller::new(Region { x: 0, y: 0, w: 400, h, covered });
        let badged = |off: u32| {
            let mut v = view(&page, off, h as u32);
            for y in (h - covered) as u32..h as u32 {
                for x in 50..350 {
                    v.put_pixel(x, y, unisic_capture::image::Rgba([23, 21, 59, 255]));
                }
            }
            v
        };
        // The badge waits for the start frame to stand ~0.15 s.
        for i in 1..=6 {
            let _ = ctl.tick();
            let _ = ctl.frame(view(&page, 0, h as u32));
            assert_eq!(ctl.controls, i >= 6, "tick {i}");
        }
        for off in (40..=600).step_by(40) {
            let _ = ctl.tick();
            let _ = ctl.frame(badged(off));
        }
        assert_eq!(ctl.status().height, 600 + 300 - 58);
        assert!(matches!(ctl.finish(), Step::Go(None)));
        assert!(ctl.status().finishing);
        let mut ticks = 0;
        let image = loop {
            ticks += 1;
            assert!(matches!(ctl.tick(), Step::Go(None)));
            if let Step::Done(image) = ctl.frame(view(&page, 600, h as u32)) {
                break image.expect("an image");
            }
        };
        assert_eq!(ticks, 10);
        assert!(image == view(&page, 0, 900), "{:?}", image.dimensions());
    }

    #[test]
    fn too_fast_is_lost_track_and_coming_back_resumes() {
        let page = page::render(400);
        let mut ctl = Controller::new(Region { x: 0, y: 100, w: 400, h: 300, covered: 0 });
        for off in [0, 40] {
            let _ = ctl.frame(view(&page, off, 300));
        }
        for i in 1..=10 {
            assert!(matches!(ctl.frame(view(&page, 1500, 300)), Step::Go(Some(Outcome::Unmatched))));
            assert_eq!(ctl.status().lost, i >= 10);
        }
        assert!(matches!(ctl.frame(view(&page, 80, 300)), Step::Go(Some(Outcome::Stitched))));
        assert!(!ctl.status().lost);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn received_frames_become_opaque_rgba_stills() {
        let frame = |format, data: &[u8]| Received { width: 2, height: 1, format, data: data.to_vec() };
        let px = [10, 20, 30, 0, 40, 50, 60, 7];
        let image = |f| still(&frame(f, &px)).expect("a still").into_raw();
        assert_eq!(image(PixelFormat::Bgrx), [30, 20, 10, 255, 60, 50, 40, 255]);
        assert_eq!(image(PixelFormat::Bgra), [30, 20, 10, 255, 60, 50, 40, 255]);
        assert_eq!(image(PixelFormat::Rgbx), [10, 20, 30, 255, 40, 50, 60, 255]);
        // A source's spare bytes past the frame are not the image's.
        assert_eq!(still(&frame(PixelFormat::Rgba, &[px, px].concat())).expect("a still").into_raw(), [10, 20, 30, 255, 40, 50, 60, 255]);
        assert!(still(&frame(PixelFormat::Rgba, &px[..4])).is_none());
        assert!(still(&Received::default()).is_none());
    }

    /// A stream with no newer frame gives no still, except once more while finishing.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_stream_without_a_new_frame_repeats_only_when_asked() {
        struct Once(bool);
        impl FrameSource for Once {
            fn latest(&mut self, frame: &mut Received) -> Result<bool, String> {
                if std::mem::replace(&mut self.0, false) {
                    *frame = Received { width: 1, height: 1, format: PixelFormat::Rgba, data: vec![1, 2, 3, 4] };
                    return Ok(true);
                }
                Ok(false)
            }

            fn name(&self) -> &'static str {
                "once"
            }
        }
        let mut frames = Frames::Stream(Box::new(Once(true)), Received::default());
        let mut grab = |again| frames.grab([0; 4], again).expect("no error").map(Image::into_raw);
        assert_eq!(grab(false), Some(vec![1, 2, 3, 255]));
        assert_eq!(grab(false), None);
        assert_eq!(grab(true), Some(vec![1, 2, 3, 255]));
    }

    #[test]
    fn nothing_stitched_is_cancelled() {
        let mut ctl = Controller::new(Region { x: 0, y: 0, w: 400, h: 800, covered: BADGE_ROOM });
        assert!(done(ctl.finish()).is_none());
    }
}
