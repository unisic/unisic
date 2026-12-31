// Region capture after unisic's OverlayController and OverlayWindow.qml: every monitor is
// frozen first, then each gets a fullscreen overlay showing its frozen image dimmed, with
// the selection left clear. The crop comes from the frozen image itself, in its pixels.

use crate::{Aside, selection::{Hit, Selection, scale}};
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, BorderStyle, Bounds, Context, CursorStyle, DispatchPhase, DisplayEvent, Entity,
    FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, PlatformDisplay,
    Point, RenderImage, ScrollEvent, Subscription, TextAlign, TextRun, Window, WindowBackgroundAppearance, WindowBounds,
    WindowId, WindowKind, WindowOptions, canvas, div, fill, point, prelude::*, px, quad, size,
};
use std::{cell::Cell, rc::Rc, sync::Arc, time::{Duration, Instant}};
use unisic_capture::{Image, Monitor, image::Frame};
use unisic_i18n::{arg, tr};
use unisic_kit::{settings, theme::*};
use uuid::Uuid;

mod detect;
mod dev;
mod drawing;
mod keys;
mod loupe;
mod mode;
mod span;
mod toolbar;

pub use dev::freeze;
pub use keys::window_selection;
pub(crate) use keys::{CopyAsked, ReadTextAsked};
pub use mode::Purpose;

/// The confirmed crop, None when cancelled.
type Done = Box<dyn FnOnce(Picked, &mut App)>;

pub type Picked = Result<Option<Image>, String>;

/// Handle reach and handle radius, in logical pixels (hitHandle, paintSelection).
const REACH: f64 = 12.;
const HANDLE: f32 = 5.;

struct Screen {
    /// BGRA, as gpui paints it; uploaded once, then every frame reuses the atlas copy.
    image: Arc<RenderImage>,
    size: (u32, u32),
    name: String,
    geometry: [i32; 4],
    selection: Selection,
    /// What is drawn on this screen, in its image pixels.
    marks: unisic_annotate::Annotations,
}

struct Session {
    screens: Vec<Screen>,
    windows: Vec<AnyWindowHandle>,
    done: Option<Done>,
    _watch: [Subscription; 3],
    /// The tool options from and back to the editor defaults (OverlayWindow.qml 423-459).
    memory: unisic_tools::memory::Memory,
    /// When the overlays were all up, kept in dev mode to report how long they stayed.
    shown: Option<Instant>,
    drawing: unisic_tools::Drawing,
    /// Where the selection was when the session ended in a scrolling capture.
    spot: Rc<Cell<Option<crate::scroll::Spot>>>,
    purpose: Purpose,
    /// This desktop can take a scrolling capture, so the toolbar offers the switch.
    scroll_ok: bool,
    /// Where the window active before the overlays was, in logical desktop pixels, once
    /// KWin has said; W selects it.
    active_window: Option<[i32; 4]>,
    /// The secondary button went down on an overlay, not on its toolbar or on a mark.
    secondary_down: bool,
    /// With capture on release, the screen drawn on while nothing is selected; see `draw_here`.
    early: Option<usize>,
    /// Whether a drag past a screen's edge goes on onto the next one.
    spans: bool,
    /// A selection over more than one screen, in place of a screen's own.
    span: Option<span::Span>,
}

/// The active window, asked for while the screens freeze: once an overlay is up, it is
/// the active one (OverlayController::begin).
static ACTIVE_WINDOW: std::sync::Mutex<Option<std::sync::mpsc::Receiver<Option<[i32; 4]>>>> = std::sync::Mutex::new(None);

fn ask_active_window(own: bool) {
    let (answer, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || answer.send(unisic_capture::active_window(own)));
    if let Ok(mut slot) = ACTIVE_WINDOW.lock() {
        *slot = Some(asked);
    }
}

/// Discards the window request when a frozen screen is used without a region overlay.
pub(crate) fn discard_active_window() {
    if let Ok(mut slot) = ACTIVE_WINDOW.lock() {
        slot.take();
    }
}

/// A rectangle picked for something that is not a shot (a recording).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// The monitor it is on, or the one of several it is told from: its name and logical geometry.
    pub screen: String,
    pub geometry: [i32; 4],
    /// x, y, width, height in the desktop's logical layout.
    pub rect: [i32; 4],
    /// Image pixels per logical pixel on that monitor.
    pub scale: f64,
}

/// The overlays with the plain selection only, no drawing tools, named for `purpose`
/// (a recording). A bare click on one of `windows` (desktop frames, the front one first)
/// selects it, and with `spans` a drag goes on over other screens. Calls `done` once with the place and, when a click picked a window and the
/// selection is still that, the window's desktop frame; None when cancelled.
pub fn pick(
    purpose: Purpose,
    spans: bool,
    monitors: Vec<Monitor>,
    windows: Vec<[i32; 4]>,
    owner: Option<WindowId>,
    cx: &mut App,
    done: impl FnOnce(Result<Option<(Place, Option<[i32; 4]>)>, String>, &mut App) + 'static,
) {
    let frames = windows.clone();
    open_with(purpose, spans, monitors, windows, owner, cx, move |picked, spot, cx| {
        let place = picked.map(|_| {
            spot.map(|s| {
                let [gx, gy, gw, gh] = s.geometry;
                let (sx, sy) = (s.size.0 as f64 / gw.max(1) as f64, s.size.1 as f64 / gh.max(1) as f64);
                let r = s.rect;
                let rect = [
                    gx + (r.left as f64 / sx).round() as i32,
                    gy + (r.top as f64 / sy).round() as i32,
                    (r.width() as f64 / sx).round() as i32,
                    (r.height() as f64 / sy).round() as i32,
                ];
                let window = s.window.then(|| frames.iter().copied().find(|&w| window_selection(w, s.geometry, s.size) == [r.left, r.top, r.right, r.bottom])).flatten();
                (Place { screen: s.name, geometry: s.geometry, rect, scale: sx }, window)
            })
        });
        done(place, cx)
    })
}

/// Opens one overlay per frozen monitor, named for `purpose`, and calls `done` once with
/// what was picked. Closing `owner` (the window that asked) or any overlay cancels.
pub fn open(
    purpose: Purpose,
    monitors: Vec<Monitor>,
    owner: Option<WindowId>,
    cx: &mut App,
    done: impl FnOnce(Picked, &mut App) + 'static,
) {
    // A scrolling capture takes one screen.
    open_with(purpose, purpose.tools(), monitors, Vec::new(), owner, cx, move |picked, spot, cx| hand_off(purpose, owner, picked, spot, cx, done))
}

/// How a session ends: a shot goes to `done`, a spot starts the scrolling capture, which
/// calls `done` when it ends.
fn hand_off(
    purpose: Purpose,
    owner: Option<WindowId>,
    picked: Picked,
    spot: Option<crate::scroll::Spot>,
    cx: &mut App,
    done: impl FnOnce(Picked, &mut App) + 'static,
) {
    match (picked, spot) {
        (Ok(_), Some(spot)) => {
            // A shot that switched to scrolling: the asking window is back by now and may lie
            // over the region, so it steps aside again until the capture ends.
            let aside = purpose != Purpose::Scroll && crate::aside_again(cx);
            let owner = cx.windows().into_iter().find(|w| aside && Some(w.window_id()) == owner);
            if owner.is_some() {
                crate::hide_owner(owner, true, cx);
            }
            crate::scroll::start(spot, cx, move |picked, cx| {
                if owner.is_some() {
                    crate::hide_owner(owner, false, cx);
                }
                done(picked, cx)
            })
        }
        (picked, _) => done(picked, cx),
    }
}

/// The smoke test's scrolling capture hand-off step, with no frozen screen: a shot and a
/// selection the stitcher would refuse every frame of each call `done` once, the second
/// with no capture started and `owner` back up.
pub fn handoff_check(owner: Option<WindowId>, cx: &mut App) -> String {
    use std::cell::RefCell;
    use unisic_capture::stitch::ScrollStitcher;
    if crate::in_flight(cx) {
        return "SKIP (a capture is in progress)".into();
    }
    // In front with the setting off: down for the scrolling all the same.
    cx.set_global(crate::Answer { how: Aside::Stays, in_front: true });
    let calls: Rc<RefCell<Vec<Picked>>> = Rc::default();
    let done = || {
        let calls = calls.clone();
        move |picked: Picked, _: &mut App| calls.borrow_mut().push(picked)
    };
    hand_off(Purpose::Shot, owner, Ok(Some(Image::new(300, 400))), None, cx, done());
    let shot = calls.take();
    if !matches!(shot.as_slice(), [Ok(Some(image))] if image.dimensions() == (300, 400)) {
        return format!("FAIL (region callback called {} times)", shot.len());
    }
    let (narrow, short) = (ScrollStitcher::MIN_WIDTH as i32 - 1, ScrollStitcher::MIN_HEIGHT as i32 - 1);
    for (width, height, what) in [(narrow, 400, "narrow"), (300, short, "short")] {
        let rect = crate::selection::Rect { left: 10, top: 20, right: 10 + width, bottom: 20 + height };
        let spot = crate::scroll::Spot { name: String::new(), geometry: [0, 0, 1920, 1080], size: (1920, 1080), rect, window: false, monitors: Vec::new() };
        hand_off(Purpose::Shot, owner, Ok(None), Some(spot), cx, done());
        if !matches!(calls.take().as_slice(), [Err(_)]) {
            return format!("FAIL (a too-{what} selection started a scroll)");
        }
    }
    if crate::asked_aside(cx) != Aside::Stays {
        return "FAIL (refused scroll kept the window down)".into();
    }
    "PASS (one callback per path, tiny selection refused, window back up)".into()
}

/// Converts desktop-space window frames to image-pixel rects on one monitor.
fn monitor_windows(windows: &[[i32; 4]], geometry: [i32; 4], size: (u32, u32)) -> Vec<crate::selection::Rect> {
    windows
        .iter()
        .map(|&w| window_selection(w, geometry, size))
        .filter(|[l, t, r, b]| r - l > 2 && b - t > 2)
        .map(|[left, top, right, bottom]| crate::selection::Rect { left, top, right, bottom })
        .collect()
}

/// `done` also gets where the selection was when the session ended on a spot, not a crop.
fn open_with(
    purpose: Purpose,
    spans: bool,
    monitors: Vec<Monitor>,
    windows: Vec<[i32; 4]>,
    owner: Option<WindowId>,
    cx: &mut App,
    done: impl FnOnce(Picked, Option<crate::scroll::Spot>, &mut App) + 'static,
) {
    let detect_windows = windows.is_empty() && purpose != Purpose::Measure && settings::flag(cx, "detectWindows");
    let detect_controls = detect_windows && matches!(settings::text(cx, "detectControls").as_str(), "auto" | "system");
    let screens: Vec<Screen> = monitors
        .into_iter()
        .map(|Monitor { name, geometry, mut image }| {
            for p in image.pixels_mut() {
                p.0.swap(0, 2);
            }
            let size = image.dimensions();
            let mut selection = Selection::new(size.0, size.1);
            selection.click_selects_all = purpose.tools();
            selection.windows = monitor_windows(&windows, geometry, size);
            // The ruler starts on the whole screen, so the first drag measures.
            if purpose == Purpose::Measure {
                selection.select_all();
            } else if purpose.tools() && settings::flag(cx, "rememberRegion") {
                last_region(&settings::text(cx, "lastCaptureRegion"), &name, geometry, size, &mut selection);
            }
            Screen { image: Arc::new(RenderImage::new([Frame::new(image)])), size, name, geometry, selection, marks: Default::default() }
        })
        .collect();
    let spot = Rc::new(Cell::new(None));
    let taken = spot.clone();
    let done = move |picked: Picked, cx: &mut App| done(picked, taken.take(), cx);
    let session = cx.new(|cx: &mut Context<Session>| {
        let (drawing, memory) = new_drawing(purpose, cx);
        Session { screens, windows: Vec::new(), done: Some(Box::new(done)), _watch: watch(owner, cx), memory, shown: None, drawing, spot, purpose, scroll_ok: false, active_window: None, secondary_down: false, early: None, spans, span: None }
    });
    cx.set_global(CopyAsked(false));
    cx.set_global(ReadTextAsked(false));
    if detect_windows {
        let session = session.downgrade();
        cx.spawn(async move |cx| {
            let found = cx.background_spawn(async move { unisic_capture::visible_regions(detect_controls) }).await;
            if found.is_empty() {
                return;
            }
            let _ = session.update(cx, |s, cx| {
                for screen in &mut s.screens {
                    screen.selection.windows = monitor_windows(&found, screen.geometry, screen.size);
                }
                cx.notify();
            });
        })
        .detach();
    }
    if let Some(asked) = ACTIVE_WINDOW.lock().ok().and_then(|mut slot| slot.take()) {
        let session = session.downgrade();
        cx.spawn(async move |cx| {
            let rect = cx.background_spawn(async move { asked.recv_timeout(Duration::from_secs(3)).ok().flatten() }).await;
            let _ = session.update(cx, |s, cx| {
                s.active_window = rect;
                cx.notify();
            });
        })
        .detach();
    }
    if purpose.tools() {
        let supported = crate::scroll::supported(cx);
        let session = session.downgrade();
        cx.spawn(async move |cx| {
            let ok = supported.await;
            let _ = session.update(cx, |s, cx| {
                s.scroll_ok = ok;
                cx.notify();
            });
        })
        .detach();
    }

    // gpui opens windows in a task, so the session goes on from one too.
    cx.spawn(async move |cx| {
        let count = cx.update(|cx| session.read(cx).screens.len());
        let mut failed = Vec::new();
        for index in 0..count {
            match open_window(&session, index, cx).await {
                Ok(window) => cx.update(|cx| {
                    session.update(cx, |s, _| s.windows.push(window));
                    // Cancelled while this one was opening (its owner closed).
                    if session.read(cx).done.is_none() {
                        let _ = window.update(cx, |_, window, _| window.remove_window());
                    }
                }),
                Err(e) => failed.push(e),
            }
        }
        cx.update(|cx| {
            if session.read(cx).windows.is_empty() {
                let why = if failed.is_empty() { "no monitor to select on".into() } else { failed.join("; ") };
                session.update(cx, |s, cx| s.finish(Err(why), cx));
                return;
            }
            for e in failed {
                unisic_log::error(format_args!("region overlay: {e}"));
            }
            // The first keys (Esc, Enter, W) belong to the overlay under the pointer.
            #[cfg(windows)]
            for window in session.read(cx).windows.clone() {
                let _ = window.update(cx, |_, window, _| if crate::through::under_pointer(window) { crate::through::take_keyboard(window) });
            }
            dev_hooks(&session, cx);
        });
    })
    .detach();
}

/// gpui names a display only through `uuid()`: UUIDv5 (DNS namespace) of the Wayland
/// output name, or of the GDI device name as 32 big-endian UTF-16 units on Windows. So
/// the name is matched that way, and the logical bounds only when no name matches
/// (X11, a compositor without output names). gpui's Wayland bounds divide by the integer
/// scale, so they are wrong at fractional scales and are not tried first.
pub fn display_for(name: &str, geometry: [i32; 4], displays: &[Rc<dyn PlatformDisplay>]) -> Option<Rc<dyn PlatformDisplay>> {
    let ids = name_ids(name);
    let by_name = displays.iter().find(|d| !name.is_empty() && d.uuid().is_ok_and(|id| ids.contains(&id)));
    let by_bounds = || {
        displays.iter().find(|d| {
            let b = d.bounds();
            [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from) == geometry.map(|v| v as f32)
        })
    };
    by_name.or_else(by_bounds).cloned()
}

fn name_ids(name: &str) -> [Uuid; 2] {
    let mut device = [0u16; 32];
    for (unit, c) in device.iter_mut().zip(name.encode_utf16()) {
        *unit = c;
    }
    let device: Vec<u8> = device.iter().flat_map(|c| c.to_be_bytes()).collect();
    [Uuid::new_v5(&Uuid::NAMESPACE_DNS, name.as_bytes()), Uuid::new_v5(&Uuid::NAMESPACE_DNS, &device)]
}

/// A layer-shell surface on the overlay layer where the compositor has one: it covers
/// panels and fullscreen windows and takes the keyboard. Elsewhere, a fullscreen window.
async fn open_window(session: &Entity<Session>, index: usize, cx: &mut AsyncApp) -> Result<AnyWindowHandle, String> {
    let (name, [x, y, w, h], display) = cx.update(|cx| {
        let screen = &session.read(cx).screens[index];
        let name = if screen.name.is_empty() { format!("monitor {}", index + 1) } else { screen.name.clone() };
        (name, screen.geometry, display_for(&screen.name, screen.geometry, &cx.displays()))
    });
    let logical = size(px(w as f32), px(h as f32));
    // gpui knows X11 as one display, so a monitor beside others is placed by its geometry:
    // root pixels, over the scale of gpui's windows.
    let k = match &display {
        Some(_) => 1.,
        None => cx.background_spawn(async { unisic_capture::primary_screen() }).await.map_or(1., |(.., scale)| scale),
    };
    let bounds = display.as_ref().map_or(Bounds::new(point(px(x as f32 / k), px(y as f32 / k)), size(px(w as f32 / k), px(h as f32 / k))), |d| d.bounds());
    let options = |kind, window_bounds| WindowOptions {
        window_bounds: Some(window_bounds),
        kind,
        display_id: display.as_ref().map(|d| d.id()),
        focus: true,
        show: true,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some(unisic_shell::DESKTOP_ID.into()),
        titlebar: None,
        ..Default::default()
    };
    let build = || {
        let session = session.clone();
        move |window: &mut Window, cx: &mut App| {
            #[cfg(windows)]
            crate::through::no_frame(window);
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                cx.observe(&session, |_, _, cx| cx.notify()).detach();
                Overlay::new(session, index, focus)
            })
        }
    };
    #[cfg(target_os = "linux")]
    if cx.update(|cx| cx.compositor_name()) == "Wayland" && dev::fake().is_none() {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let kind = WindowKind::LayerShell(LayerShellOptions {
            namespace: "unisic-overlay".into(),
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: Some(px(-1.)),
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            ..Default::default()
        });
        // The logical size from the capture side; gpui's own can be off, see display_for.
        let opened = cx.update(|cx| cx.open_window(options(kind, WindowBounds::Windowed(Bounds::new(bounds.origin, logical))), build()));
        match opened.await {
            Ok(window) => return Ok(window.into()),
            // GNOME has no layer shell; a fullscreen toplevel is the next best.
            Err(e) => eprintln!("unisic: {name}: no layer shell ({e}), the overlay goes fullscreen"),
        }
    }
    // Windows: a pop-up over the whole monitor, the tool window kept on top, with no task
    // bar button and no opening animation, as the original's frameless overlay. macOS: the
    // same, at the pop-up level over the menu bar; a fullscreen window there gets a Space
    // of its own with the menu bar above it.
    #[cfg(any(windows, target_os = "macos"))]
    if dev::fake().is_none() {
        // A windowed pop-up on Windows keeps a caption style: its outermost pixels were that
        // frame, and a drag begun in the corner of the screen moved the overlay.
        let covering = if cfg!(windows) { WindowBounds::Fullscreen(bounds) } else { WindowBounds::Windowed(bounds) };
        let opened = cx.update(|cx| cx.open_window(options(WindowKind::PopUp, covering), build()));
        return opened.await.map(Into::into).map_err(|e| format!("{name}: {e}"));
    }
    let fullscreen = dev::fake().is_none();
    let half = Bounds::new(bounds.origin, bounds.size / 2.);
    let first = match &display {
        _ if !fullscreen => WindowBounds::Windowed(Bounds::new(bounds.origin, logical)),
        Some(_) => WindowBounds::Fullscreen(bounds),
        None => WindowBounds::Windowed(half),
    };
    let opened = cx.update(|cx| cx.open_window(WindowOptions { is_resizable: fullscreen, ..options(WindowKind::Normal, first) }, build()));
    let window: AnyWindowHandle = opened.await.map(Into::into).map_err(|e| format!("{name}: {e}"))?;
    // gpui on X11 only sizes a window to Fullscreen bounds; the window manager is never
    // asked, so it adds a title bar and keeps its panels above. A window manager refuses
    // fullscreen to a window that cannot resize, hence is_resizable above, and may miss what
    // it is asked before the window is up. It also opens every window on the monitor with the
    // pointer, and fullscreen stays where the window is: one for another monitor is moved
    // first, and starts smaller, as one the size of the monitor gets maximized and stays put.
    if fullscreen {
        for _ in 0..200 {
            if window.update(cx, |_, window, _| window.is_visible()).unwrap_or(true) { break }
            cx.background_executor().timer(Duration::from_millis(10)).await;
        }
        window.update(cx, |_, window, _| if !window.is_fullscreen() {
            if display.is_none() { window.set_bounds(half, None) }
            window.toggle_fullscreen()
        }).ok();
    }
    Ok(window)
}

impl Screen {
    fn spot(&self, all: &[Screen]) -> crate::scroll::Spot {
        let monitors = all.iter().map(|s| s.geometry).collect();
        crate::scroll::Spot { name: self.name.clone(), geometry: self.geometry, size: self.size, rect: self.selection.rect, window: self.selection.is_window(), monitors }
    }
}

/// The overlay's drawing: options from the editor defaults, no recent colours, and the
/// ruler armed for Measure.
fn new_drawing(purpose: Purpose, cx: &App) -> (unisic_tools::Drawing, unisic_tools::memory::Memory) {
    let mut drawing = unisic_tools::Drawing::default();
    drawing.keeps_recent = false;
    let memory = unisic_tools::memory::Memory::open(&mut drawing, cx);
    if purpose == Purpose::Measure {
        drawing.tools.pick(unisic_tools::Tool::Measure);
    }
    (drawing, memory)
}

/// What a session follows: its `owner` or one of its overlays closing and a monitor going
/// away (screenRemoved, which leaves the frozen screens wrong) cancel it, and its own
/// changes take the tool options to the settings.
fn watch(owner: Option<WindowId>, cx: &mut Context<Session>) -> [Subscription; 3] {
    let session = cx.weak_entity();
    let closed = cx.on_window_closed(move |cx, id| {
        let _ = session.update(cx, |s, cx| {
            if Some(id) == owner || s.windows.iter().any(|w| w.window_id() == id) {
                s.finish(Ok(None), cx);
            }
        });
    });
    let session = cx.weak_entity();
    let unplugged = cx.observe_displays(move |e, cx| {
        if matches!(e, DisplayEvent::Removed(_)) {
            let _ = session.update(cx, |s, cx| s.finish(Ok(None), cx));
        }
    });
    let options = cx.observe_self(|s, cx| s.memory.follow(&s.drawing, cx));
    [closed, unplugged, options]
}

impl Session {
    fn finish(&mut self, picked: Picked, cx: &mut Context<Self>) {
        let Some(done) = self.done.take() else { return };
        if let Some(shown) = self.shown {
            eprintln!("unisic: region overlays were up {} ms", shown.elapsed().as_millis());
        }
        let windows = std::mem::take(&mut self.windows);
        // Deferred: the overlay whose key or click ended the session is busy until then.
        cx.defer(move |cx| {
            for window in windows {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            }
            done(picked, cx);
        });
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        self.edit_commit();
        self.take_early();
        if let Some(spot) = self.span_spot().filter(|_| !self.purpose.tools()) {
            self.spot.set(Some(spot));
            return self.finish(Ok(None), cx);
        }
        if let Some(stitch) = self.stitch() {
            let Some(done) = self.done.take() else { return };
            self.done = Some(Box::new(move |_, cx| {
                cx.spawn(async move |cx| {
                    let picture = cx.background_spawn(async move { stitch() }).await;
                    cx.update(|cx| done(Ok(Some(picture)), cx));
                })
                .detach();
            }));
            return self.finish(Ok(None), cx);
        }
        let Some(screen) = self.screens.iter().find(|s| s.selection.exists()) else { return };
        let r = screen.selection.rect;
        if self.purpose.remembered() {
            crate::remember_region(&screen.name, screen.geometry, screen.size.0, [r.left, r.top, r.width(), r.height()], cx);
        }
        let picture = picture(&screen.image, screen.size.0, r, screen.marks.items());
        if !self.purpose.tools() {
            self.spot.set(Some(screen.spot(&self.screens)));
        }
        self.finish(Ok(Some(picture)), cx);
    }

    /// OverlayController::startScrollCapture: the shot is dropped, marks and all, and
    /// the selection is captured while the user scrolls it.
    fn scroll_instead(&mut self, cx: &mut Context<Self>) {
        self.take_early();
        let Some(screen) = self.screens.iter().find(|s| s.selection.exists()) else { return };
        self.spot.set(Some(screen.spot(&self.screens)));
        self.finish(Ok(None), cx);
    }

    /// The toolbar is up before anything is selected: what it does then takes the whole
    /// screen being drawn on, as a bare click does.
    fn take_early(&mut self) {
        if let Some(i) = self.drawn().filter(|&i| !self.screens[i].selection.exists()) {
            self.screens[i].selection.select_all();
        }
    }

    fn nudge(&mut self, dx: i32, dy: i32) {
        for screen in &mut self.screens {
            screen.selection.nudge(dx, dy);
        }
    }
}

/// captureOnRelease: a drag (or bare click) that made the selection captures it.
fn confirms_on_release(selection: &mut Selection, purpose: Purpose, on: bool) -> bool {
    selection.release() && purpose.tools() && on
}

/// The smoke test's pixel loupe step.
pub fn loupe_check() -> String {
    loupe::check()
}

/// The smoke test's capture on release step: a drag on a 100 by 100 screenshot overlay,
/// then, with the toggle off, a fresh drag outside the first selection.
pub fn release_check() -> String {
    let mut selection = Selection::new(100, 100);
    selection.click_selects_all = Purpose::Shot.tools();
    let mut drag = |from, to, on| {
        selection.press(from, REACH, false);
        selection.drag_to(to, false, false);
        confirms_on_release(&mut selection, Purpose::Shot, on)
    };
    let confirms = usize::from(drag((10., 10.), (80., 60.), true));
    if confirms != 1 {
        return format!("FAIL (drag release confirmed {confirms}x, expected once)");
    }
    if drag((85., 80.), (95., 95.), false) {
        return "FAIL (confirmed with the toggle off)".into();
    }
    "PASS (release confirms once; off = no confirm)".into()
}

/// The selection out of a screen's frozen image, with its marks burned in.
fn picture(image: &RenderImage, width: u32, r: crate::selection::Rect, marks: &[unisic_annotate::Item]) -> Image {
    let mut crop = crop(image, width, r);
    dev::save_plain(&crop);
    let (w, h) = crop.dimensions();
    unisic_annotate::composite(&mut crop, w, h, [r.left as f32, r.top as f32], marks);
    crop
}

/// The selection out of the BGRA frozen image, back to RGBA.
fn crop(image: &RenderImage, width: u32, r: crate::selection::Rect) -> Image {
    let bytes = image.as_bytes(0).unwrap_or_default();
    Image::from_fn(r.width() as u32, r.height() as u32, |x, y| {
        let at = (((r.top as u32 + y) * width + r.left as u32 + x) * 4) as usize;
        let [b, g, r, a] = bytes.get(at..at + 4).map_or([0; 4], |p| [p[0], p[1], p[2], p[3]]);
        unisic_capture::image::Rgba([r, g, b, a])
    })
}

const DEV_REGION: &str = "UNISIC_REGION";
const DEV_CANCEL: &str = "UNISIC_REGION_CANCEL";

/// Whether a dev hook is set; the Capture page then starts a region on its own.
pub fn dev_mode() -> bool {
    std::env::var_os(DEV_REGION).is_some() || std::env::var_os(DEV_CANCEL).is_some() || dev::fake().is_some()
}

/// UNISIC_REGION="x,y,w,h[@screen]" selects that logical rectangle on the named
/// screen (the first one without a name) and confirms; UNISIC_REGION_CANCEL=<ms>
/// cancels after that long. Either one also caps the overlay at 1.5 s, so a dev run can
/// never leave it stuck on screen.
fn dev_hooks(session: &Entity<Session>, cx: &mut App) {
    if !dev_mode() {
        return;
    }
    let region = std::env::var(DEV_REGION).ok();
    let cancel = std::env::var(DEV_CANCEL).ok();
    session.update(cx, |s, _| s.shown = Some(Instant::now()));
    let after = |ms: u64, cx: &mut App, f: fn(&mut Session, &mut Context<Session>)| {
        let session = session.downgrade();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(ms)).await;
            let _ = session.update(cx, f);
        })
        .detach();
    };
    let fake_ms = dev::fake().map(|(_, ms)| ms);
    after(fake_ms.map_or(1500, |ms| ms + 1100), cx, |s, cx| s.finish(Ok(None), cx));
    if let Some(spec) = region {
        match parse_region(&spec) {
            Some((rect, name)) => session.update(cx, |s, _| {
                let screen = match name {
                    Some(name) => s.screens.iter_mut().find(|s| s.name == name),
                    None => s.screens.first_mut(),
                };
                match screen {
                    Some(screen) => {
                        let (sx, sy) = scale(screen.size, (screen.geometry[2] as f64, screen.geometry[3] as f64));
                        let [x, y, w, h] = rect;
                        screen.selection.set((x * sx, y * sy), ((x + w) * sx, (y + h) * sy));
                    }
                    None => eprintln!("UNISIC_REGION: no screen named {spec:?}"),
                }
            }),
            None => eprintln!("UNISIC_REGION: want x,y,w,h[@screen], got {spec:?}"),
        }
        if let Ok(spec) = std::env::var(dev::DEV_DRAW) {
            session.update(cx, |s, cx| s.dev_draw(&spec, cx));
        }
        after(fake_ms.unwrap_or(400), cx, |s, cx| s.confirm(cx));
    }
    if let Some(ms) = cancel {
        after(ms.parse().unwrap_or(300), cx, |s, cx| s.finish(Ok(None), cx));
    }
}

/// Keep region between captures: "screen|x,y,w,h" in logical pixels of that screen, which
/// at `size` image pixels may be scaled.
fn last_region(stored: &str, name: &str, geometry: [i32; 4], size: (u32, u32), selection: &mut Selection) {
    let Some((screen, rect)) = stored.split_once('|').filter(|(s, _)| *s == name) else { return };
    let v: Option<Vec<i32>> = rect.split(',').map(|v| v.trim().parse().ok()).collect();
    if let Some(&[x, y, w, h]) = v.as_deref()
        && w > 2
        && h > 2
        && geometry[2] > 0
        && !screen.is_empty()
    {
        let s = f64::from(size.0) / f64::from(geometry[2]);
        selection.set((f64::from(x) * s, f64::from(y) * s), (f64::from(x + w) * s, f64::from(y + h) * s));
    }
}

/// "x,y,w,h" or "x,y,w,h@screen", in logical pixels of that screen.
fn parse_region(spec: &str) -> Option<([f64; 4], Option<&str>)> {
    let (rect, name) = spec.split_once('@').map_or((spec, None), |(r, n)| (r, Some(n)));
    let v: Vec<f64> = rect.split(',').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
    let [x, y, w, h] = v[..] else { return None };
    Some(([x, y, w, h], name))
}

struct Overlay {
    session: Entity<Session>,
    index: usize,
    focus: FocusHandle,
    /// Under the pointer when no button is held; fixed at the press while dragging.
    hover: Hit,
    /// The handle, grip or mark under the pointer while a drawing tool is armed.
    over: Option<unisic_tools::Over>,
    /// Image pixels per logical pixel, from the last layout.
    scale: (f64, f64),
    layer: drawing::Layer,
    /// The marks a drag changes, alone; see `Drawing::live`.
    live_layer: unisic_tools::Layer<u64>,
    /// Where the pointer is on this overlay, in logical pixels; None once it left.
    pointer: Option<(f32, f32)>,
    /// Scrolled out past the loupe's smallest zoom; a scroll up brings it back.
    loupe_hidden: bool,
    /// Where the bars that take the pointer are, from the last paint.
    bars: toolbar::Bars,
}

impl Overlay {
    fn new(session: Entity<Session>, index: usize, focus: FocusHandle) -> Self {
        Overlay { session, index, focus, hover: Hit::Outside, over: None, scale: (1., 1.), layer: Default::default(), live_layer: Default::default(), pointer: None, loupe_hidden: false, bars: Default::default() }
    }

    fn at(&self, p: Point<gpui::Pixels>) -> (f64, f64) {
        (f64::from(f32::from(p.x)) * self.scale.0, f64::from(f32::from(p.y)) * self.scale.1)
    }

    fn reach(&self) -> f64 {
        REACH * self.scale.0
    }

    /// The pointer is on the toolbar, its color popup or the badge's sound switches: no loupe
    /// and no window to pick there. A drag goes on over them.
    fn over_bar(&self, cx: &App) -> bool {
        let dragging = || self.session.read(cx).screens[self.index].selection.dragging();
        self.pointer.is_some_and(|(x, y)| self.bars.borrow().iter().any(|b| b.contains(&point(px(x), px(y))))) && !dragging()
    }

    /// loupeActive: switched on, no drawing tool armed and the pointer on this screen.
    /// Hidden by the wheel it is still active, so the wheel can bring it back.
    fn loupe_active(&self, cx: &App) -> bool {
        self.pointer.is_some() && !self.over_bar(cx) && settings::flag(cx, "pixelLoupe") && !self.session.read(cx).drawing_tool()
    }

    /// The colour C copies: the pixel in the middle of the loupe, while it shows.
    fn loupe_colour(&self, cx: &App) -> Option<String> {
        let p = self.pointer.filter(|_| !self.loupe_hidden && self.loupe_active(cx))?;
        let screen = &self.session.read(cx).screens[self.index];
        Some(loupe::hex(&screen.image, screen.size.0, loupe::pixel(p, self.scale, screen.size)))
    }

    fn track(&mut self, p: Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.draw_here(self.index, cx));
        let over_bar = self.over_bar(cx);
        let was = self.pointer.replace((f32::from(p.x), f32::from(p.y)));
        let img_p = self.at(p);
        let visual = settings::flag(cx, "detectWindows")
            && matches!(settings::text(cx, "detectControls").as_str(), "auto" | "visual");
        let index = self.index;
        let other_window = self.session.update(cx, |s, _| {
            let screen = &mut s.screens[index];
            if screen.selection.exists() || screen.selection.dragging() {
                return false;
            }
            let base = screen.selection.window_at(img_p);
            let next = if visual && !over_bar {
                let bounds = base.unwrap_or_else(|| screen.selection.whole());
                screen.image.as_bytes(0).and_then(|b| detect::box_at(b, screen.size, bounds, img_p)).or(base)
            } else {
                base
            };
            std::mem::replace(&mut screen.selection.hovered, next) != next
        });
        if was.is_none() || other_window || over_bar != self.over_bar(cx) || (!self.loupe_hidden && self.loupe_active(cx)) {
            cx.notify();
        }
    }

    /// The wheel zooms the loupe one step a notch, kept in pixelLoupeZoom.
    fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let dy = e.delta.pixel_delta(px(1.), gpui::size(px(1.), px(1.))).y;
        if dy == px(0.) || !self.loupe_active(cx) {
            return;
        }
        let (zoom, hidden) = loupe::wheel(loupe::zoom(settings::int(cx, "pixelLoupeZoom")), self.loupe_hidden, dy > px(0.));
        self.loupe_hidden = hidden;
        settings::set(cx, "pixelLoupeZoom", zoom);
        cx.notify();
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        if e.button != MouseButton::Left {
            let (p, index, reach) = (self.at(e.position), self.index, self.scale.0 as f32);
            self.session.update(cx, |s, cx| {
                let secondary = e.button == MouseButton::Right;
                let deleted = secondary && s.delete_at(index, p, reach);
                s.secondary_down = secondary && !deleted;
                if deleted {
                    cx.notify();
                }
            });
            return;
        }
        self.track(e.position, cx);
        let (p, reach, index, scale) = (self.at(e.position), self.reach(), self.index, self.scale.0 as f32);
        self.session.update(cx, |s, cx| {
            cx.notify();
            // Image pixels per logical one, so a mark's handles reach as far as the selection's.
            s.drawing.reach = scale;
            // Qt sends the second press of a double click as the double click alone.
            if e.click_count >= 2 {
                return s.double_click(index, p, cx);
            }
            // Inside a span there is nothing to grab; anywhere else a press starts over.
            if s.part(index).is_some_and(|r| r.contains(p)) {
                return;
            }
            s.span = None;
            // One selection across all monitors, so Enter on any overlay confirms it. A
            // press on a selected screen takes it first, as the ruler starts with all selected.
            let others = |s: &mut Session| s.screens.iter_mut().enumerate().filter(|(i, _)| *i != index).for_each(|(_, screen)| screen.selection.clear());
            if s.screens[index].selection.exists() {
                s.draw_on(index);
                others(s);
            }
            if s.draw_press(index, p, drawing::mods(&e.modifiers)) {
                return;
            }
            others(s);
            s.screens[index].selection.press(p, reach, unisic_kit::kit::cmd(&e.modifiers));
        });
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Mutter and sway refuse the activation a hotkey asks for, so the pointer entering
        // an overlay takes the keyboard, unless a text box would lose it.
        if self.pointer.is_none() && !window.is_window_active() && !self.session.read(cx).drawing.editing() {
            window.activate_window();
        }
        self.track(e.position, cx);
        let (p, reach, index) = (self.at(e.position), self.reach(), self.index);
        let held = e.pressed_button == Some(MouseButton::Left);
        let hover = self.session.update(cx, |s, cx| {
            // With nothing held, the marks of another screen are not under this pointer.
            let aim = if held || s.drawing.dragging() || s.drawn().is_none_or(|d| d == index) { p } else { (-1e9, -1e9) };
            if s.draw_move(aim, held, drawing::mods(&e.modifiers)) {
                cx.notify();
                return None;
            }
            let selection = &mut s.screens[index].selection;
            if !selection.dragging() {
                return Some(selection.hit(p, reach));
            }
            // A release we never saw (outside every overlay) ends the drag here.
            if held {
                let shift = e.modifiers.shift;
                selection.drag_to(p, unisic_kit::kit::cmd(&e.modifiers), shift);
                // A square stays on the screen it was started on.
                if shift { s.span = None } else { s.span_to(index, p) }
            } else {
                s.release(index, false);
            }
            cx.notify();
            None
        });
        let over = Some(self.session.read(cx)).filter(|s| held || s.drawn() == Some(index)).and_then(|s| s.draw_over(p));
        if std::mem::replace(&mut self.over, over) != over {
            cx.notify();
        }
        if let Some(hover) = hover
            && hover != self.hover
        {
            self.hover = hover;
            cx.notify();
        }
    }

    fn mouse_up(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        // The secondary button cancels when let go: gone at the press, the overlay would
        // leave the release to the window beneath, which opens its menu on it.
        self.session.update(cx, |s, cx| {
            if std::mem::take(&mut s.secondary_down) && e.button == MouseButton::Right {
                s.finish(Ok(None), cx);
            }
        });
        if e.button != MouseButton::Left {
            return;
        }
        let (p, index) = (self.at(e.position), self.index);
        self.session.update(cx, |s, cx| {
            if s.draw_release(p, drawing::mods(&e.modifiers)) {
                cx.notify();
            } else if s.screens[index].selection.dragging() {
                if s.release(index, settings::flag(cx, "captureOnRelease")) {
                    s.confirm(cx);
                }
                cx.notify();
            }
        });
    }

    fn key_down(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let (index, colour) = (self.index, self.loupe_colour(cx));
        self.session.update(cx, |s, cx| s.key(&e.keystroke, index, colour, cx));
    }
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = window.viewport_size();
        let layer = self.layer(window, cx);
        let session = self.session.read(cx);
        let screen = &session.screens[self.index];
        self.scale = scale(screen.size, (f64::from(f32::from(view.width)), f64::from(f32::from(view.height))));
        let (sx, sy) = (self.scale.0 as f32, self.scale.1 as f32);
        let image = screen.image.clone();
        let selection = &screen.selection;
        let part = session.part(self.index);
        let r = part.unwrap_or(selection.rect);
        let shown = (part.is_some() || selection.exists())
            .then(|| [r.left as f32 / sx, r.top as f32 / sy, r.right as f32 / sx, r.bottom as f32 / sy]);
        let outline = session.outline(self.index).map(|[l, t, r, b]| [l as f32 / sx, t as f32 / sy, r as f32 / sx, b as f32 / sy]);
        // With nothing selected, the control or window a click would pick shows as if it were.
        let picks = self
            .pointer
            .filter(|_| !self.over_bar(cx) && !selection.exists() && !selection.dragging())
            .and_then(|(x, y)| selection.hovered.or_else(|| selection.window_at((f64::from(x * sx), f64::from(y * sy)))));
        let painted = outline.or(shown).or(picks.map(|w| [w.left as f32 / sx, w.top as f32 / sy, w.right as f32 / sx, w.bottom as f32 / sy]));
        let r = picks.unwrap_or(r);
        // A span has its size and its bar on one screen, and no handles.
        let ends = session.span.is_none_or(|s| s.end == self.index);
        let (w, h) = session.span_size().unwrap_or((r.width() as u32, r.height() as u32));
        let label = if ends { format!("{w} × {h}") } else { String::new() };
        let handles = session.span.is_none();
        let hover = if selection.exists() && !session.drawing_tool() { self.hover } else { Hit::Outside };
        let purpose = session.purpose;
        let tint = rgb(purpose.colour());
        let accent = purpose.colour();
        let (drawing, measuring) = (session.drawing_tool(), session.drawing.tools.active == unisic_tools::Tool::Measure);
        let hint = mode::hint(
            purpose,
            measuring,
            session.active_window.is_some(),
            settings::flag(cx, "pixelLoupe") && !self.loupe_hidden,
        );
        let view = (f32::from(view.width), f32::from(view.height));
        let loupe = self.pointer.filter(|_| !self.loupe_hidden && self.loupe_active(cx)).map(|pointer| loupe::Loupe {
            pointer,
            view,
            zoom: loupe::zoom(settings::int(cx, "pixelLoupeZoom")),
            pixel: loupe::pixel(pointer, self.scale, screen.size),
            accent,
        });
        let width = screen.size.0;
        let cursor = match (self.over.filter(|_| session.drawing_tool()), hover) {
            (Some(over), _) => over.cursor(session.drawing.dragging()),
            (None, Hit::Handle(0 | 7)) => CursorStyle::ResizeUpLeftDownRight,
            (None, Hit::Handle(2 | 5)) => CursorStyle::ResizeUpRightDownLeft,
            (None, Hit::Handle(1 | 6)) => CursorStyle::ResizeUpDown,
            (None, Hit::Handle(_)) => CursorStyle::ResizeLeftRight,
            // gpui has no four-way move cursor (Qt's SizeAll); the open hand says "grab".
            (None, Hit::Inside) => CursorStyle::OpenHand,
            (None, Hit::Outside) => CursorStyle::Crosshair,
        };
        let chrome = session.chrome(self.index);
        // Drawn on before anything is selected: the bar goes by the whole screen, which is
        // clear while a tool is armed. It is out of the way of the drag that captures.
        let early = shown.is_none() && session.drawn() == Some(self.index);
        let clear = early && session.drawing_tool();
        let captures = session.early.is_some() && session.screens.iter().any(|s| s.selection.start().is_some());
        let bar = shown.or(early.then_some([0., 0., view.0, view.1])).filter(|_| ends && !captures).map(|sel| self.toolbar(sel, window, cx));
        let bar_on_top = bar.is_some() && settings::text(cx, "overlayToolbarPosition").contains("top");
        let sound = toolbar::sound(purpose, cx);
        let badge = {
            let session = self.session.clone();
            toolbar::badge(purpose, sound, &self.bars, move |a, _, cx| session.update(cx, |s, cx| s.act(a, cx)))
        };
        let sound = sound.is_some();
        let bars = self.bars.clone();
        let this = cx.entity();
        div()
            .id("region-overlay")
            .aria_label(arg(tr("Capture region, %1"), &[&purpose.label()]))
            .aria_description(tr("Drag to select. Space or Enter captures, Escape cancels, arrow keys nudge the selection."))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                // The font search has the letters, Space and Return, not the tools or the capture.
                if !unisic_kit::input::typing(window, cx) {
                    this.key_down(e, cx);
                }
            }))
            .size_full()
            .cursor(cursor)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        // Painted before the bars, which each put themselves back.
                        bars.borrow_mut().clear();
                        let _ = window.paint_image(bounds, bounds, Default::default(), image.clone(), 0, false);
                        if let Some((area, layer, live)) = layer {
                            for ([l, t, r, b], layer) in [(area, layer)].into_iter().chain(live) {
                                let at = Bounds::from_corners(point(px(l / sx), px(t / sy)), point(px(r / sx), px(b / sy))) + bounds.origin;
                                let _ = window.paint_image(at, at, Default::default(), layer, 0, false);
                            }
                        }
                        if !clear {
                            paint_selection(bounds, painted, handles.then_some(hover), accent, &label, window, cx);
                        }
                        // The selected mark: a dashed box and its handles. Not in the layer, so never saved.
                        if let Some(chrome) = &chrome {
                            unisic_tools::draw::paint_chrome(chrome, |p| point(px(p[0] / sx), px(p[1] / sy)) + bounds.origin, window);
                        }
                        if let Some(loupe) = loupe {
                            loupe.paint(bounds.origin, &image, width, window, cx);
                        }
                        // On the window, not a hitbox: a drag goes on past the overlay's edge.
                        let t = this.clone();
                        window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                t.update(cx, |this, cx| this.mouse_down(e, cx));
                            }
                        });
                        let t = this.clone();
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                t.update(cx, |this, cx| this.mouse_move(e, window, cx));
                            }
                        });
                        // The pointer went to another screen, whose overlay shows its own loupe.
                        let t = this.clone();
                        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                t.update(cx, |this, cx| {
                                    this.pointer = None;
                                    cx.notify();
                                });
                            }
                        });
                        let t = this.clone();
                        window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                t.update(cx, |this, cx| this.wheel(e, cx));
                            }
                        });
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                this.update(cx, |this, cx| this.mouse_up(e, cx));
                            }
                        });
                    },
                )
                .size_full(),
            )
            // Mode frame: the mode colour between two contrast hairlines, so it shows over
            // a light desktop and a dark one alike.
            .child(div().absolute().inset_0().border_1().border_color(RECORD_FRAME_CONTRAST))
            .child(div().absolute().inset(px(1.)).border_3().border_color(tint))
            .child(div().absolute().inset(px(4.)).border_1().border_color(RECORD_FRAME_CONTRAST))
            .child(div().absolute().top(px(toolbar::BADGE_TOP)).left_0().right_0().flex().justify_center().child(badge))
            // Hint bar, until this screen has a selection or is being drawn on. At the bottom
            // while the tools are at the top.
            .when(shown.is_none() && (!drawing || measuring), |d| {
                let hint_bar = div().absolute();
                let hint_bar = if bar_on_top { hint_bar.bottom(px(42.)) } else { hint_bar.top(px(if sound { toolbar::UNDER_BADGE } else { 42. })) };
                d.child(
                    hint_bar.left(px(36.)).right(px(36.)).flex().justify_center().child(
                        div()
                            .max_w_full()
                            .min_h(px(40.))
                            .px(px(20.))
                            .py(px(10.))
                            .flex()
                            .items_center()
                            .rounded(px(20.))
                            .bg(alpha(PRIMARY, 0.92))
                            .border_1()
                            .border_color(DIVIDER)
                            .child(unisic_kit::kit::txt(FONT_S + 1.).min_w_0().text_center().text_color(rgb(TEXT_PRIMARY)).child(hint)),
                    ),
                )
            })
            .children(bar)
    }
}

/// paintSelection: the scrim outside the selection, a 1.5 px accent frame, eight round
/// handles unless `hover` is None, and above it the size badge of OverlayWindow.qml unless
/// `label` is empty.
fn paint_selection(bounds: Bounds<gpui::Pixels>, shown: Option<[f32; 4]>, hover: Option<Hit>, accent: u32, label: &str, window: &mut Window, cx: &mut App) {
    let scrim = alpha(PRIMARY, 150. / 255.);
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let rect = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), size(px(w.max(0.)), px(h.max(0.))));
    let Some([l, t, r, b]) = shown else {
        window.paint_quad(fill(bounds, scrim));
        return;
    };
    for part in [rect(0., 0., w, t), rect(0., b, w, h - b), rect(0., t, l, b - t), rect(r, t, w - r, b - t)] {
        window.paint_quad(fill(part, scrim));
    }
    // Qt strokes on the edge, half in and half out; a gpui border sits inside its box.
    let frame = rect(l - 0.75, t - 0.75, r - l + 1.5, b - t + 1.5);
    window.paint_quad(quad(frame, px(0.), gpui::transparent_black(), px(1.5), rgb(accent), BorderStyle::Solid));
    let (cx_, cy) = ((l + r) / 2., (t + b) / 2.);
    let handles = [(l, t), (cx_, t), (r, t), (l, cy), (r, cy), (l, b), (cx_, b), (r, b)];
    for (i, (x, y)) in handles.into_iter().enumerate().filter(|_| hover.is_some()) {
        let colour = if hover == Some(Hit::Handle(i)) { rgb(ACCENT_LIGHTER) } else { rgb(accent) };
        let d = 2. * HANDLE + 1.;
        let dot = rect(x - d / 2., y - d / 2., d, d);
        window.paint_quad(quad(dot, px(d / 2.), colour, px(1.), rgb(PRIMARY), BorderStyle::Solid));
    }

    if label.is_empty() {
        return;
    }
    let run = TextRun {
        len: label.len(),
        font: gpui::font(FONT_MONO),
        color: rgb(REC_BADGE_TEXT).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(label.to_owned().into(), px(12.), &[run], None);
    let badge_w = f32::from(line.width) + 22.;
    let (x, y) = ((l.min(w - badge_w - 8.).max(0.)).round(), (t - 28. - 10.).max(4.).round());
    window.paint_quad(quad(rect(x, y, badge_w, 28.), px(14.), REC_BADGE_BG, px(0.), gpui::transparent_black(), BorderStyle::Solid));
    let line_h = (12. * LINE_HEIGHT).ceil();
    let _ = line.paint(point(px(x + 11.), px(y + (28. - line_h) / 2.)), px(line_h), TextAlign::Left, None, window, cx);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_capture_on_release_check_passes() {
        assert_eq!(super::release_check(), "PASS (release confirms once; off = no confirm)");
    }

    use super::*;

    #[test]
    fn the_kept_region_opens_on_its_screen_at_its_scale() {
        let opened = |stored: &str, name: &str| {
            let mut s = Selection::new(400, 200);
            last_region(stored, name, [100, 0, 200, 100], (400, 200), &mut s);
            s.rect
        };
        assert_eq!(opened("DP-1|10,20,30,40", "DP-1"), crate::selection::Rect { left: 20, top: 40, right: 80, bottom: 120 });
        for (stored, name) in [("DP-1|10,20,30,40", "DP-2"), ("DP-1|10,20,2,40", "DP-1"), ("DP-1|10,20,30", "DP-1"), ("", "DP-1"), ("|1,2,30,40", "")] {
            assert_eq!(opened(stored, name), Default::default(), "{stored:?} on {name:?}");
        }
    }

    #[test]
    fn dev_region_spec() {
        assert_eq!(parse_region("10,20,300,200"), Some(([10., 20., 300., 200.], None)));
        assert_eq!(parse_region("0, 0, 64.5, 48@DP-3"), Some(([0., 0., 64.5, 48.], Some("DP-3"))));
        assert_eq!(parse_region("1,2,3"), None);
        assert_eq!(parse_region("1,2,3,4,5"), None);
        assert_eq!(parse_region("a,b,c,d"), None);
    }

    #[test]
    fn display_names_hash_like_gpui() {
        // Python's uuid.uuid5(uuid.NAMESPACE_DNS, ...) of the output name, and of the
        // device name as 32 big-endian UTF-16 units: what gpui's displays report.
        assert_eq!(name_ids("DP-3")[0].to_string(), "d4e537bd-c489-5538-aaea-0d1ebbc92180");
        assert_eq!(name_ids(r"\\.\DISPLAY1")[1].to_string(), "78692035-3a04-52f3-a2bf-1133155ae828");
    }
}
