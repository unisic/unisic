// Strona Capture wg unisic/qml/pages/CapturePage.qml: kafle po lewej, inspektor po prawej.
pub mod action;
pub mod after;
pub mod upload;
pub mod card;
pub mod files;
#[cfg(target_os = "linux")]
pub mod helper;
pub mod preview;
pub mod region;
pub mod scroll;
pub mod through;
mod selection;

/// Held by the tests that point `UNISIC_DATA`, one for the process, at a folder of their own.
#[cfg(test)]
static DATA_FOLDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

use unisic_capture::{Image, Show, Target};
use unisic_history::{Entry, label};
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{kit::*, settings, theme::*};
use unisic_shell::Action;
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, BorderStyle, Bounds, Canvas, ClickEvent, Context, Div, Entity, Font, FontWeight, Global, LineCap,
    LineJoin, PathBuilder, PathStyle, Pixels, Point, Rgba, ShapedLine, SharedString, StrokeOptions, TextAlign,
    TextRun, AsyncWindowContext, WeakEntity, Window, canvas, div, fill, point, prelude::*, px, quad, size,
};
use std::{path::Path, time::Duration};

/// What the captures under way have the main window do (src/main.rs follows it).
pub struct HiddenForCapture {
    now: Aside,
    /// What it goes back to: a shot may take down the window a recording only left out.
    beneath: Aside,
}

impl HiddenForCapture {
    pub const NO: Self = Self { now: Aside::Stays, beneath: Aside::Stays };
}

impl Global for HiddenForCapture {}

/// What a capture does with the main window, see `aside`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aside {
    Stays,
    /// In its place on the user's screen, kept out of the picture by the system.
    LeftOut,
    /// Off the screen.
    Down,
}

/// The last `step_aside`'s answer, which `set_aside(true)` carries out. It is kept after
/// that: a recording and a shot that switches to scrolling do so again on one answer.
struct Answer {
    how: Aside,
    in_front: bool,
}

impl Global for Answer {}

/// What the capture under way asks of the main window.
pub fn asked_aside(cx: &App) -> Aside {
    cx.try_global::<HiddenForCapture>().map_or(Aside::Stays, |hidden| hidden.now)
}

/// Has the main window step aside as `step_aside` answered, or ends the last of it.
pub fn set_aside(on: bool, cx: &mut App) {
    let HiddenForCapture { now, beneath } = *cx.try_global::<HiddenForCapture>().unwrap_or(&HiddenForCapture::NO);
    let how = cx.try_global::<Answer>().map_or(Aside::Stays, |answer| answer.how);
    let next = match on {
        true if how == now || how == Aside::Stays => return,
        true => HiddenForCapture { now: how, beneath: now },
        false => HiddenForCapture { now: beneath, beneath: Aside::Stays },
    };
    cx.set_global(next);
}

/// For the scrolling capture a shot turned into, the window being back by now: aside again
/// as for the shot. One that was in front goes down whatever the setting says, or it would
/// take the scrolling. False when nothing is left to do.
fn aside_again(cx: &mut App) -> bool {
    let now = asked_aside(cx);
    let Some(answer) = cx.try_global::<Answer>() else { return false };
    let how = if answer.in_front { Aside::Down } else { answer.how };
    if now == Aside::Down || how == now || how == Aside::Stays {
        return false;
    }
    cx.global_mut::<Answer>().how = how;
    true
}

/// UNISIC_OPTIONS for this run: "key=value;..." laid over the settings, see Options::set.
#[derive(Default)]
struct DevOptions(String);

impl Global for DevOptions {}

/// What the capture and the steps after it follow: the settings, read now.
pub fn options(cx: &App) -> unisic_after::Options {
    let (flag, int, text) = (|n| settings::flag(cx, n), |n| settings::int(cx, n).max(0) as u32, |n| settings::text(cx, n));
    let (format, quality) = unisic_after::save::from_settings(settings::get(cx), None);
    let mut o = unisic_after::Options {
        save: flag("autoSave"),
        copy: flag("copyToClipboard"),
        upload: flag("uploadAfterCapture"),
        copy_link: flag("afterUploadCopyLink"),
        open_editor: flag("openEditor"),
        folder: Some(text("saveDirectory")).filter(|d| !d.is_empty()).map(Into::into),
        date_subfolders: flag("dateSubfolders"),
        template: text("filenameTemplate"),
        counter: settings::int(cx, "filenameCounter"),
        format: format.into(),
        quality,
        delay_ms: int("captureDelayMs"),
        cursor: flag("includeCursor"),
        hide_window: flag("hideWindowOnCapture"),
        fullscreen_scope: text("fullscreenScope"),
        popup: flag("showCapturePopup"),
        popup_position: text("capturePopupPosition"),
        popup_on_primary: text("capturePopupScreen") == "primary",
        popup_secs: int("capturePopupDurationSec"),
        popup_margin: int("capturePopupMargin"),
        popup_over_dock: flag("capturePopupOverDock"),
        popup_style: text("capturePopupStyle"),
        popup_hidden_actions: text("hiddenNotifActions"),
        popup_action_order: text("notificationActionOrder"),
        last_region: None,
        server: None,
        ask_where: flag("askWhereToSave"),
        open_after_save: flag("openAfterSave"),
    };
    // "<screen>|x,y,w,h"; one that does not parse is no region.
    let _ = o.set("last_region", &text("lastCaptureRegion"));
    if let Some(dev) = cx.try_global::<DevOptions>()
        && let Err(e) = o.set_all(&dev.0)
    {
        eprintln!("UNISIC_OPTIONS: {e}");
    }
    o
}

/// Where the next saved capture goes and under which name: the save folder (in its
/// yyyy-MM subfolder when `dated` and dateSubfolders is on) and makeFileName.
pub fn next_file(dated: bool, cx: &App) -> (std::path::PathBuf, String) {
    let (mut options, now) = (options(cx), unisic_history::label::Zoned::now());
    options.date_subfolders &= dated;
    let dir = unisic_after::save::folder(&options, unisic_capture::default_folder().as_deref(), &now).unwrap_or_default();
    (dir, settings::get(cx).file_name(&now))
}

/// `options` for a capture a hotkey started (`task`), which follows that hotkey's task
/// preset and upload server, as dispatchHotkey sets them.
pub fn options_for(task: Option<Action>, cx: &App) -> unisic_after::Options {
    let mut options = options(cx);
    let key = match task {
        Some(Action::CaptureFullscreen) => "fullScreenTask",
        Some(Action::CaptureRegion) => "regionTask",
        Some(Action::CaptureWindow) => "windowTask",
        _ => return options,
    };
    options.apply_task(&settings::text(cx, key), &settings::text(cx, &format!("{key}Destination")));
    options
}

/// Whether a recording runs, whether its file is being written, and whether the
/// instant replay runs, as the recorder last said.
#[derive(Clone, Copy, PartialEq)]
struct Recording(bool, bool, bool);

impl gpui::Global for Recording {}

/// The recorder tells the tray what runs; called on every change of its state.
pub fn set_recording_state(recording: bool, encoding: bool, replay: bool, cx: &mut App) {
    let now = Recording(recording, encoding, replay);
    if cx.try_global::<Recording>() != Some(&now) {
        cx.set_global(now);
        tray_state(cx);
    }
}

pub fn dev_options(cx: &mut App) {
    if let Ok(list) = std::env::var("UNISIC_OPTIONS") {
        cx.set_global(DevOptions(list));
    }
    after::sweep_scratch(cx);
    tray_state(cx);
}

/// Tells the tray what only this crate knows: whether there is a region to repeat,
/// and the screens for its "Capture monitor" submenu.
fn tray_state(cx: &mut App) {
    let screens = cx.background_spawn(async { unisic_capture::screens() });
    cx.spawn(async move |cx| {
        // shortcut: logical sizes, so the submenu's label is off on a scaled screen.
        let screens = screens.await;
        cx.update(|cx| {
            // Read only now: of two calls close together the older may end last, and would
            // put back the state from before the replay started.
            let has_last_region = options(cx).last_region.is_some();
            let Recording(recording, encoding, replay) = cx.try_global::<Recording>().copied().unwrap_or(Recording(false, false, false));
            unisic_shell::set_tray_state(unisic_shell::tray::Dynamic { recording, encoding, replay, has_last_region, screens }, cx)
        });
    })
    .detach();
}

/// The region just confirmed on a screen, kept for Repeat last region. `rect` is in
/// the pixels of the screen's image, `image_width` wide over `geometry`'s logical width.
pub(crate) fn remember_region(screen: &str, geometry: [i32; 4], image_width: u32, rect: [i32; 4], cx: &mut App) {
    let scale = image_width as f64 / geometry[2].max(1) as f64;
    let [x, y, w, h] = rect.map(|v| (v as f64 / scale).round() as i32);
    if !screen.is_empty() && w > 1 && h > 1 {
        settings::set(cx, "lastCaptureRegion", format!("{screen}|{x},{y},{w},{h}"));
        tray_state(cx);
    }
}

/// `rect`, in the monitor's logical pixels, out of its image; cut to what is on it.
fn crop_logical(monitor: &unisic_capture::Monitor, rect: [i32; 4]) -> Result<Image, String> {
    let (w, h) = monitor.image.dimensions();
    let scale = w as f64 / monitor.geometry[2].max(1) as f64;
    let [x, y, right, bottom] = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]].map(|v| (v as f64 * scale).round().max(0.) as u32);
    let (right, bottom) = (right.min(w), bottom.min(h));
    if x >= right || y >= bottom {
        return Err(tr("The stored region no longer fits that screen").into());
    }
    Ok(unisic_capture::image::imageops::crop_imm(&monitor.image, x, y, right - x, bottom - y).to_image())
}

/// AppContext::recaptureLastRegion: the same rectangle of the same screen, no overlay.
pub fn recapture(screen: &str, rect: [i32; 4], show: Show) -> Result<Image, String> {
    let frozen = region::freeze(show);
    region::discard_active_window();
    let monitors = frozen.map_err(|e| e.to_string())?;
    let monitor = monitors.iter().find(|m| m.name == screen).ok_or(tr("The screen that region was on is no longer connected"))?;
    crop_logical(monitor, rect)
}

/// Deletes history entries: out of the store, the files to the trash, then out of `history`.
pub fn delete(entries: Vec<Entry>, history: Entity<Vec<Entry>>, cx: &mut App) {
    let ids: Vec<_> = entries.iter().map(Entry::id).collect();
    // One that plays would hold the file on Windows and end at its next round elsewhere.
    preview::close_videos(|_, file| entries.iter().any(|e| e.file == file), cx);
    let gone = cx.background_spawn(async move { unisic_history::delete(&ids) });
    cx.spawn(async move |cx| match gone.await {
        Ok(gone) => history.update(cx, |list, cx| {
            list.retain(|e| !gone.contains(&e.id()));
            cx.notify();
            // One cue for the batch.
            if !gone.is_empty() {
                unisic_shell::sound::trash(cx);
            }
        }),
        Err(e) => eprintln!("unisic: capture history: {e}"),
    })
    .detach();
}

#[derive(Clone, PartialEq)]
enum Shot {
    Now(Target),
    /// The overlays: a shot, a measure or text to read.
    Region(region::Purpose),
    /// Repeat last region.
    Last,
}

/// m_captureInFlight with the overlay's active(): from the press until the shot or the
/// picked region arrives, wherever the capture started, and while a recording's region is
/// picked. One more meanwhile is dropped.
#[derive(Default)]
struct InFlight(bool);

impl Global for InFlight {}

pub fn in_flight(cx: &mut App) -> bool {
    cx.default_global::<InFlight>().0
}

pub fn set_in_flight(on: bool, cx: &mut App) {
    cx.set_global(InFlight(on));
    unisic_shell::instance::CAPTURING.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub struct CapturePage {
    strip_top: [f32; 1],
    // The capture history, newest first, shared with History.
    history: Entity<Vec<Entry>>,
    // A dev hook asks for a capture at startup, as if its tile was clicked: a region
    // hook (see region::dev_hooks), or UNISIC_SHOOT=fullscreen|window|region|last.
    dev_shot: Option<Shot>,
    // This desktop can take a scrolling capture; the tile is disabled until that is known.
    scroll_ok: bool,
    // It cannot because the overlay needs an X server that is not there (#148).
    scroll_no_x: bool,
    // The upload servers by name, the active one first, and which of them are curl commands.
    servers: &'static [&'static str],
    curl: Vec<bool>,
    // The status line's backend and whether it draws the pointer, and whether recording works;
    // read once per visit to the page, off the UI thread.
    backend: Option<(String, bool, bool)>,
    // The tile column and the option column, and where the last frame put the two rows
    // of tiles: what `layout_check` reads.
    scrolls: [gpui::ScrollHandle; 2],
    tiles: [std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>; 2],
    // RecentStrip's minute timer, stopped with the page.
    _ages: gpui::Task<()>,
}

/// The Servers page's list, read when the page is built as that page reads it.
// shortcut: the names are leaked, once per visit to the page, since the kit's combo wants static labels.
fn servers() -> (&'static [&'static str], Vec<bool>) {
    let destinations = unisic_upload::Uploads::open_default().map(|u| u.destinations).unwrap_or_default();
    let (names, curl): (Vec<&'static str>, _) = destinations.into_iter().map(|d| (&*d.name.leak(), d.kind.eq_ignore_ascii_case("curl"))).unzip();
    (names.leak(), curl)
}

impl CapturePage {
    pub fn new(history: Entity<Vec<Entry>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        let dev_shot = match std::env::var("UNISIC_SHOOT").as_deref() {
            Ok("fullscreen") => Some(Shot::Now(Target::FullScreen)),
            Ok("window") => Some(Shot::Now(Target::ActiveWindow)),
            Ok("monitor") => Some(Shot::Now(Target::ActiveScreen)),
            Ok("last") => Some(Shot::Last),
            Ok("region") => Some(Shot::Region(region::Purpose::Shot)),
            Ok("measure") => Some(Shot::Region(region::Purpose::Measure)),
            Ok("ocr") => Some(Shot::Region(region::Purpose::Ocr)),
            Ok(other) => {
                eprintln!("UNISIC_SHOOT: want fullscreen, window, region, measure, ocr or last, got {other:?}");
                None
            }
            Err(_) => (region::dev_mode() || scroll::dev_mode()).then_some(Shot::Region(region::Purpose::Shot)),
        };
        let supported = scroll::supported(cx);
        cx.spawn(async move |this, cx| {
            let ok = supported.await;
            let no_x = !ok && cx.background_spawn(async { scroll::without_x() }).await;
            let _ = this.update(cx, |this, cx| {
                (this.scroll_ok, this.scroll_no_x) = (ok, no_x);
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async {
                    let (name, cursor) = unisic_capture::next_backend();
                    (name, cursor, unisic_shell::dialogs::recording_available())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.backend = Some(found);
                cx.notify();
            });
        })
        .detach();
        let (servers, curl) = servers();
        Self {
            strip_top: [0.],
            history,
            dev_shot,
            scroll_ok: false,
            scroll_no_x: false,
            servers,
            curl,
            backend: None,
            scrolls: Default::default(),
            tiles: Default::default(),
            _ages: minute_redraw(cx),
        }
    }

    /// The combo's pick becomes the active server: the top of the list, as the Servers
    /// page orders it, and the setting that names it.
    fn pick_server(&mut self, name: &str, cx: &mut Context<Self>) {
        let moved = unisic_upload::Uploads::open_default().and_then(|mut u| u.set_active(name));
        if let Err(e) = moved {
            unisic_kit::feedback::show_toast(cx, arg(tr("Couldn't save the upload servers: %1"), &[&e]), true);
        }
        settings::set(cx, "activeDestination", name.to_string());
        (self.servers, self.curl) = servers();
        cx.notify();
    }

    /// What `unisic_shell::dispatch` ends in while this page is up: the tiles, the tray
    /// and the hotkeys all start a capture here.
    pub fn run(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match shot_of(action, cx) {
            Some(shot) => self.shoot(shot, window, cx),
            None if action == Action::CaptureScroll => self.scroll(window, cx),
            None => {}
        }
    }

    /// A region picked as for a shot, then captured while the user scrolls it. Our window
    /// stays down and lets clicks through until the capture ends, as the original's
    /// scroll isolation keeps it.
    fn scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scroll_no_x {
            return unisic_kit::feedback::show_toast(cx, tr("Needs XWayland (Flatpak: --socket=x11)"), true);
        }
        let (delay, _) = delay_now(cx);
        if in_flight(cx) {
            return;
        }
        set_in_flight(true, cx);
        let inhibited = unisic_shell::notify::capture_begins(cx);
        let owner = window.window_handle();
        let history = self.history.clone();
        let tray = unisic_shell::from_tray(cx);
        cx.spawn_in(window, async move |this, cx| {
            wait(delay, cx).await;
            // In front it goes down whatever the setting says, or it would take the scrolling.
            let hide = cx
                .update(|window, cx| {
                    let hide_window = options(cx).hide_window || window.is_window_active();
                    step_aside(window, hide_window, false, tray, cx)
                })
                .unwrap_or(false);
            if hide {
                AsyncApp::update(cx, |cx| hide_owner(Some(owner), true, cx));
                cx.background_executor().timer(Duration::from_millis(180)).await;
            }
            let frozen = cx.background_spawn(async { region::freeze(Show::default()) }).await;
            // Through the app, not the window: a window closed meanwhile must not leave the capture in flight.
            AsyncApp::update(cx, |cx| {
                let done = move |picked, cx: &mut App| {
                    if hide {
                        hide_owner(Some(owner), false, cx);
                    }
                    cx.spawn(async move |cx| keep(this, history, None, picked, inhibited, cx).await).detach()
                };
                match frozen {
                    Ok(monitors) => scroll::open(monitors, Some(owner.window_id()), cx, done),
                    Err(e) => done(Err(e.to_string()), cx),
                }
            });
        })
        .detach();
    }

    /// A region is every monitor frozen, then picked from on the overlays.
    fn shoot(&mut self, shot: Shot, window: &mut Window, cx: &mut Context<Self>) {
        let (delay, task) = delay_now(cx);
        if in_flight(cx) {
            return;
        }
        let options = options_for(task, cx);
        let last = match (&shot, &options.last_region) {
            (Shot::Last, None) => {
                return unisic_kit::feedback::show_toast(cx, tr("No region to re-capture yet - take a region screenshot first"), true);
            }
            (Shot::Last, Some(last)) => Some(last.clone()),
            _ => None,
        };
        set_in_flight(true, cx);
        let inhibited = unisic_shell::notify::capture_begins(cx);
        // The last capture's card would be in this one.
        let card = card::dismiss(cx);
        let owner = window.window_handle().window_id();
        let history = self.history.clone();
        let tray = unisic_shell::from_tray(cx);
        cx.spawn_in(window, async move |this, cx| {
            let quiet = delay < 1000;
            // A wait under a second shows nothing: the window goes down first, and the wait
            // is its settle time too, instead of the two one after the other.
            if !quiet {
                wait(delay, cx).await;
            }
            // AppContext::hideOwnWindowForCapture: the main window sees the flag and steps
            // aside (src/main.rs).
            let of_active = shot == Shot::Now(Target::ActiveWindow);
            let hide = cx.update(|window, cx| step_aside(window, options.hide_window, of_active, tray, cx)).unwrap_or(false);
            if hide {
                AsyncApp::update(cx, |cx| hide_owner(None, true, cx));
            }
            // kSelfHideSettleMs: let the compositor show a frame without us, or without the
            // tray menu the click came from, which fades out. KWin and Mutter animate a
            // window away; macOS and Windows (transitions off) take it at once.
            let gone = if cfg!(target_os = "linux") { 180 } else { 50 };
            // A card just closed fades the same way, and shows when our windows do.
            let settle = if tray { 180 } else if hide || (card && !options.hide_window) { gone } else { 0 };
            let left = if quiet { delay.max(settle) } else { settle };
            cx.background_executor().timer(Duration::from_millis(left.into())).await;
            // After our own window stepped aside, or it would be the one in front.
            note_front(of_active && !options.hide_window, cx).await;
            // Through the app: the page or the window may be gone by now, the flag must clear.
            let unhide = |cx: &mut AsyncWindowContext| AsyncApp::update(cx, |cx| hide_owner(None, false, cx));
            let show = shows(&options);
            let shot = match (shot, last) {
                (Shot::Now(target), _) => cx.background_spawn(async move { taken(unisic_capture::capture_with(target, show)) }),
                (Shot::Last, Some((screen, rect))) => cx.background_spawn(async move { recapture(&screen, rect, show).map(Some) }),
                (shot, _) => {
                    let purpose = match shot {
                        Shot::Region(purpose) => purpose,
                        _ => region::Purpose::Shot,
                    };
                    let frozen = cx.background_spawn(async move { region::freeze(Show { cursor: show.cursor && purpose.remembered(), ..show }) }).await;
                    if hide {
                        unhide(cx);
                    }
                    match frozen {
                        Err(e) => keep(this, history, task, Err(e.to_string()), inhibited, cx).await,
                        Ok(monitors) => {
                            AsyncApp::update(cx, |cx| {
                                region::open(purpose, monitors, Some(owner), cx, move |picked, cx| {
                                    let picked = to_editor(read_text_of(purpose, picked, cx), cx);
                                    cx.spawn(async move |cx| keep(this, history, task, picked, inhibited, cx).await).detach()
                                })
                            });
                        }
                    }
                    return;
                }
            }
            .await;
            if hide {
                unhide(cx);
            }
            keep(this, history, task, shot, inhibited, cx).await;
        })
        .detach();
    }
}

/// The actions this crate runs: `CapturePage::run` and `headless` take the shots, and
/// `after::copy_last` copies the last one.
pub const ACTIONS: &[Action] = &[
    Action::CopyLast,
    Action::CaptureFullscreen,
    Action::CaptureRegion,
    Action::CaptureWindow,
    Action::CaptureScroll,
    Action::CaptureScreen,
    Action::CaptureMonitor,
    Action::Recapture,
    Action::Measure,
    Action::OcrRegion,
];

/// The shot an action stands for; None for one that is not a plain shot (scrolling).
fn shot_of(action: Action, cx: &mut App) -> Option<Shot> {
    Some(match action {
        Action::CaptureFullscreen if options(cx).fullscreen_scope == "screen" => Shot::Now(Target::ActiveScreen),
        Action::CaptureFullscreen => Shot::Now(Target::FullScreen),
        Action::CaptureWindow => Shot::Now(Target::ActiveWindow),
        Action::CaptureScreen => Shot::Now(Target::ActiveScreen),
        // The tray's submenu left the screen's name with the shell.
        Action::CaptureMonitor => match cx.try_global::<unisic_shell::Shell>().and_then(|s| s.picked_monitor.clone()) {
            Some(name) => Shot::Now(Target::Screen(name)),
            None => Shot::Now(Target::ActiveScreen),
        },
        Action::CaptureRegion => Shot::Region(region::Purpose::Shot),
        // AppContext::captureMeasure and captureRegionOcr: the same overlays, named for them.
        Action::Measure => Shot::Region(region::Purpose::Measure),
        Action::OcrRegion => Shot::Region(region::Purpose::Ocr),
        Action::Recapture => Shot::Last,
        _ => return None,
    })
}

/// The wait before the capture starting now (a `--delay` given for it, else
/// captureDelayMs) and the hotkey that started it, if one did. A refused capture takes
/// them too, so they never carry over.
pub fn delay_now(cx: &mut App) -> (u32, Option<Action>) {
    let (once, task) = match cx.has_global::<unisic_shell::Shell>() {
        true => {
            let shell = cx.global_mut::<unisic_shell::Shell>();
            (shell.next_delay_ms.take(), shell.next_task.take())
        }
        false => (None, None),
    };
    (once.unwrap_or_else(|| options(cx).delay_ms), task)
}

/// AppContext::withDelay: under a second waits quietly; from a second up the toast counts
/// down once a second, so the wait is rounded up to whole seconds.
pub async fn wait(delay_ms: u32, cx: &gpui::AsyncApp) {
    if delay_ms < 1000 {
        cx.background_executor().timer(Duration::from_millis(delay_ms.into())).await;
    } else {
        for left in (1..=delay_ms.div_ceil(1000)).rev() {
            cx.update(|cx| unisic_kit::feedback::show_toast(cx, arg(tr("Capture in %1…"), &[&left]), false));
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }
    }
    note_front(false, cx).await;
}

/// Keeps the window in front when the shot is taken, ours only with `own`, asked only for
/// a template that names it.
async fn note_front(own: bool, cx: &gpui::AsyncApp) {
    let template = cx.update(|cx| settings::text(cx, "filenameTemplate"));
    let front = match template.contains("%window%") || template.contains("%process%") {
        true => cx.background_spawn(async move { unisic_capture::focused_app(own) }).await,
        false => None,
    };
    cx.update(|cx| cx.set_global(Front(front)));
}

/// The window in front at the last capture, for %window% and %process% in its file name.
pub struct Front(pub Option<unisic_capture::Focused>);

impl Global for Front {}

/// A capture with no Capture page to run it: the window is closed to the tray, or shows
/// another page (`owner`, hidden for the shot as the page hides it). A failure goes to
/// the toast and stderr.
pub fn headless(action: Action, history: Entity<Vec<Entry>>, owner: Option<AnyWindowHandle>, cx: &mut App) {
    #[cfg(target_os = "linux")]
    if action == Action::CaptureScroll && scroll::without_x() {
        return unisic_kit::feedback::show_toast(cx, tr("Needs XWayland (Flatpak: --socket=x11)"), true);
    }
    let page = WeakEntity::new_invalid();
    let shot = shot_of(action, cx);
    let (delay, task) = delay_now(cx);
    if in_flight(cx) {
        return;
    }
    if shot == Some(Shot::Last) && options(cx).last_region.is_none() {
        return unisic_kit::feedback::show_toast(cx, tr("No region to re-capture yet - take a region screenshot first"), true);
    }
    set_in_flight(true, cx);
    let inhibited = unisic_shell::notify::capture_begins(cx);
    let card = card::dismiss(cx);
    alone(action, shot, delay, owner, card, cx, move |picked, cx| {
        let picked = to_editor(picked, cx);
        cx.spawn(async move |cx| keep(page, history, task, picked, inhibited, cx).await).detach()
    });
}

/// AppContext's m_otherWindowFocused and the exposed check: the main window is on screen
/// (`visible`: not minimized, not covered whole) and has the focus, or no window of ours
/// has it and the tray menu asked, whose user is looking at Unisic too.
fn fronted(visible: bool, active: bool, ours_active: bool, tray: bool) -> bool {
    visible && (active || (!ours_active && tray))
}

/// AppContext::hideOwnWindowForCapture's condition: with the setting on the main window
/// goes down when it is in front (`fronted`). Behind another window it would come back on
/// top of the user's work, so there it is only left out of the picture, where the system
/// can do that. `now` is what a recording under way has it do already: nothing is added to
/// that, but a window only left out may have come to the front since, and then goes down.
/// Window (`of_active`) takes whatever is `active`, which is ours after a click on its
/// tile: ours goes down for the one under it, or with the setting off is the one taken.
fn aside(now: Aside, hide_window: bool, of_active: bool, in_front: bool, active: bool, can_leave_out: bool) -> Aside {
    if now == Aside::Down || !hide_window || (of_active && !active) {
        Aside::Stays
    } else if of_active || in_front {
        Aside::Down
    } else if can_leave_out && now == Aside::Stays {
        Aside::LeftOut
    } else {
        Aside::Stays
    }
}

/// What a shot shows by the settings: our windows too, when they are not to hide.
fn shows(options: &unisic_after::Options) -> Show {
    Show { cursor: options.cursor, own: !options.hide_window }
}

/// Whether `window`, the main one, has to step aside for a capture, and notes how for the
/// `set_aside(true)` that is to follow.
pub fn step_aside(window: &Window, hide_window: bool, of_active: bool, tray: bool, cx: &mut App) -> bool {
    let active = window.is_window_active();
    let in_front = fronted(window.is_visible(), active, cx.active_window().is_some(), tray);
    let how = aside(asked_aside(cx), hide_window, of_active, in_front, active, unisic_kit::chrome::can_leave_out());
    cx.set_global(Answer { how, in_front });
    how != Aside::Stays
}

/// The smoke test's hide while capturing step on `owner`, the open main window: never
/// taken down behind another window of ours, otherwise down for the settle time and back.
pub fn hide_check(owner: AnyWindowHandle, cx: &mut App) -> gpui::Task<String> {
    let hide_window = options(cx).hide_window;
    if !hide_window {
        return gpui::Task::ready("SKIP (hide while capturing is off)".into());
    }
    if aside(Aside::Stays, hide_window, false, false, false, unisic_kit::chrome::can_leave_out()) == Aside::Down {
        return gpui::Task::ready("FAIL (window hidden while another Unisic window had focus)".into());
    }
    let down = |cx: &App| asked_aside(cx) == Aside::Down;
    cx.set_global(Answer { how: Aside::Down, in_front: true });
    hide_owner(Some(owner), aside(Aside::Stays, hide_window, false, true, false, false) == Aside::Down, cx);
    let went_down = down(cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(180)).await;
        cx.update(|cx| {
            hide_owner(Some(owner), false, cx);
            let back = !down(cx);
            match went_down && back {
                true => "PASS (left alone while another Unisic window has focus; otherwise down and back)".into(),
                false => format!("FAIL (down={} back={})", went_down as u8, back as u8),
            }
        })
    })
}

/// Has the main window step aside for a capture as `step_aside` noted, clicks passing
/// through one that goes down, or brings it back.
fn hide_owner(owner: Option<AnyWindowHandle>, on: bool, cx: &mut App) {
    set_aside(on, cx);
    let down = asked_aside(cx) == Aside::Down;
    if let Some(owner) = owner {
        let _ = owner.update(cx, |_, window, _| window.set_input_region(if down { Some(&[]) } else { None }));
    }
    cx.refresh_windows();
}

/// `--output`: the shot `run` names, after its `--delay` or captureDelayMs, with no
/// window and none of the after-capture steps; `done` gets it.
pub fn cli_shot(run: unisic_shell::instance::Run, cx: &mut App, done: impl FnOnce(region::Picked, &mut App) + 'static) {
    let shot = match run.screen {
        Some(name) => Some(Shot::Now(Target::Screen(name))),
        None => shot_of(run.action, cx),
    };
    let delay = run.delay_ms.unwrap_or_else(|| options(cx).delay_ms);
    unisic_shell::notify::capture_begins(cx);
    alone(run.action, shot, delay, None, false, cx, |picked, cx| {
        unisic_shell::notify::capture_ends();
        // Read text has no editor to go to here; the run ends as a cancel, as the original's.
        let asked = cx.try_global::<region::ReadTextAsked>().is_some_and(|r| r.0);
        done(if asked { Ok(None) } else { picked }, cx)
    })
}

/// The wait, then the shot, or the overlay it is picked on (a region, or a scrolling
/// capture for `Action::CaptureScroll`).
/// `owner`, the main window open on another page, is hidden as the Capture page hides it;
/// `card`: one was up until now.
fn alone(
    action: Action,
    shot: Option<Shot>,
    delay: u32,
    owner: Option<AnyWindowHandle>,
    card: bool,
    cx: &mut App,
    done: impl FnOnce(region::Picked, &mut App) + 'static,
) {
    let options = options(cx);
    let tray = unisic_shell::from_tray(cx);
    cx.spawn(async move |cx| {
        wait(delay, cx).await;
        let of_active = shot == Some(Shot::Now(Target::ActiveWindow));
        let hide = cx.update(|cx| {
            let asks = |window: &mut Window, cx: &mut App| {
                // In front of a scrolling capture it goes down whatever the setting says, as the page's does.
                let hide_window = options.hide_window || (action == Action::CaptureScroll && window.is_window_active());
                step_aside(window, hide_window, of_active, tray, cx)
            };
            owner.is_some_and(|w| w.update(cx, |_, window, cx| asks(window, cx)).unwrap_or(false))
        });
        let hidden = |on: bool, cx: &gpui::AsyncApp| cx.update(|cx| hide_owner(owner, on, cx));
        if hide {
            hidden(true, cx);
        }
        if hide || (card && !options.hide_window) {
            cx.background_executor().timer(Duration::from_millis(180)).await;
        }
        if of_active {
            note_front(!options.hide_window, cx).await;
        }
        let show = shows(&options);
        let shot = match (shot, options.last_region) {
            (Some(Shot::Now(target)), _) => cx.background_spawn(async move { taken(unisic_capture::capture_with(target, show)) }).await,
            (Some(Shot::Last), Some((screen, rect))) => cx.background_spawn(async move { recapture(&screen, rect, show).map(Some) }).await,
            (Some(Shot::Last), None) => Err(tr("No region to re-capture yet - take a region screenshot first").into()),
            (shot, _) => {
                let purpose = match shot {
                    Some(Shot::Region(purpose)) => purpose,
                    _ => region::Purpose::Scroll,
                };
                let frozen = cx.background_spawn(async move { region::freeze(Show { cursor: show.cursor && purpose.remembered(), ..show }) }).await;
                // A scrolling capture keeps the window aside until it ends, as the page's does.
                let down = hide && action == Action::CaptureScroll;
                if hide && !down {
                    hidden(false, cx);
                }
                let done = move |picked, cx: &mut App| {
                    if down {
                        hide_owner(owner, false, cx);
                    }
                    let picked = read_text_of(purpose, picked, cx);
                    done(picked, cx)
                };
                return cx.update(|cx| match frozen {
                    Ok(monitors) => region::open(purpose, monitors, owner.map(|w| w.window_id()), cx, done),
                    Err(e) => done(Err(e.to_string()), cx),
                });
            }
        };
        if hide {
            hidden(false, cx);
        }
        cx.update(|cx| done(shot, cx));
    })
    .detach();
}

/// A shot from the backends; a closed portal dialog is a cancel, as Esc on the overlay.
fn taken(shot: Result<Image, unisic_capture::CaptureError>) -> Result<Option<Image>, String> {
    match shot {
        Ok(image) => Ok(Some(image)),
        Err(e) if e.cancelled() => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// AppContext::captureErrorGuidance: the failure, and where it looks like a missing
/// backend or a refusal, what to do about it on `desktop` (XDG_CURRENT_DESKTOP).
fn guidance(err: &str, desktop: &str) -> String {
    let text = arg(tr("Capture failed: %1"), &[&err]);
    if !cfg!(target_os = "linux") || !(err.to_lowercase().contains("portal") || err.contains("NoAuthorized") || err.to_lowercase().contains("denied")) {
        return text;
    }
    let desktop = desktop.to_uppercase();
    // The port writes its desktop entry itself, so KDE needs no install step, and it has
    // wlr-screencopy built in where the original sends people to grim.
    let advice = if desktop.contains("KDE") {
        tr(". Launch Unisic from the application menu so KDE authorizes it, and check that xdg-desktop-portal-kde is running.")
    } else if desktop.contains("GNOME") {
        tr(". GNOME is blocking silent screenshots for Unisic - run \"flatpak permission-reset screenshot\" and retry, and check that xdg-desktop-portal-gnome is running.")
    } else {
        tr(". Install an xdg-desktop-portal backend for your desktop.")
    };
    text + advice
}

/// Read text ends in the clipboard (AppContext::ocrImage), not in the after-capture steps:
/// its crop is taken here and the rest goes on as a cancel would.
fn read_text_of(purpose: region::Purpose, picked: region::Picked, cx: &mut App) -> region::Picked {
    match picked {
        Ok(Some(image)) if purpose == region::Purpose::Ocr => {
            after::read_text(image, cx);
            Ok(None)
        }
        picked => picked,
    }
}

/// The overlay's Read text button (#159): the shot opens in the editor's text pick and
/// none of the after-capture steps run.
fn to_editor(picked: region::Picked, cx: &mut App) -> region::Picked {
    if !cx.try_global::<region::ReadTextAsked>().is_some_and(|r| r.0) {
        return picked;
    }
    cx.set_global(region::ReadTextAsked(false));
    match picked {
        Ok(Some(image)) => {
            page_edit::editor::open_to_read_text(image, cx);
            Ok(None)
        }
        picked => picked,
    }
}

/// Runs the after-capture steps on a shot, or shows why it failed. `None` was
/// cancelled and only frees the page for the next one.
async fn keep(
    this: WeakEntity<CapturePage>,
    history: Entity<Vec<Entry>>,
    task: Option<Action>,
    shot: Result<Option<Image>, String>,
    inhibited: bool,
    cx: &mut impl AppContext,
) {
    unisic_shell::notify::capture_ends();
    history.update(cx, |_, cx| set_in_flight(false, cx));
    match shot {
        Ok(Some(image)) => after::finish(image, &history, task, inhibited, cx).await,
        Ok(None) => {}
        Err(e) => history.update(cx, |_, cx| {
            let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
            unisic_kit::feedback::show_toast(cx, guidance(&e, &desktop), true)
        }),
    }
    let _ = this.update(cx, |_, cx| cx.notify());
}

// (etykieta, podpis, czy to czesc kroku powyzej)
// The setting each step's switch keeps, in the order of STEPS.
const STEP_SETTINGS: [&str; 5] = ["autoSave", "copyToClipboard", "uploadAfterCapture", "afterUploadCopyLink", "openEditor"];
// The Delay presets, in ms; the first is "Off".
const DELAYS: [i32; 4] = [0, 3000, 5000, 10000];

const STEPS: [(&str, &str, bool); 5] = [
    ("Save to disk automatically", "/home/user/Pictures/Unisic", false),
    ("Copy image to clipboard", "Ready to paste anywhere", false),
    ("Upload to the server", "To catbox.moe", false),
    ("Copy link to clipboard", "When the upload finishes", true),
    ("Open the editor", "Annotate and share from there", false),
];

pub use page_edit::recent_item;

/// What the buttons over a recent capture do, on every page that shows some, so nothing
/// has to be looked up in the History.
pub fn recent_act(history: Entity<Vec<Entry>>) -> RecentAct {
    std::rc::Rc::new(move |act, file, cx| {
        let entry = |cx: &App| history.read(cx).iter().find(|e| e.file == file).cloned();
        match act {
            FileAct::Float => preview::open(file, cx),
            FileAct::Copy => {
                if let Some(e) = entry(cx) {
                    files::copy_entry(&e, cx);
                }
            }
            FileAct::Upload => upload::upload_file(file, cx),
            FileAct::Link(url) => files::copy_link(url.to_string(), cx),
            FileAct::Delete => delete(entry(cx).into_iter().collect(), history.clone(), cx),
        }
    })
}

/// A click on a saved capture (a History tile, a recent one, the desktop notification):
/// clickOpens. The editor takes a recording to the trim window.
pub fn open_capture(file: &Path, cx: &mut App) {
    match settings::text(cx, "clickOpens").as_str() {
        "system" => cx.open_with_system(file),
        "preview" => preview::open(file, cx),
        _ => page_edit::open::open_path(file.into(), cx),
    }
}

// The tile column's width between its margins, the page's height, and whether the page
// is the compact one: the default 1060x700 window is, a roomy page spaces everything out.
fn column(window: &Window) -> (f32, f32, bool) {
    let (page_w, page_h) = page_size(window);
    let w = (page_w - INSPECTOR_W - 2. * 40.).max(0.);
    (w, page_h, page_h < 760. || w < 4. * 200. + 3. * 14.)
}

impl CapturePage {
    fn tile_row(&self, row: usize) -> Div {
        let tiles = self.tiles[row].clone();
        div().flex().flex_wrap().on_children_prepainted(move |bounds, _, _| *tiles.borrow_mut() = bounds)
    }

    /// The page as the last frame drew it, after SmokeTests.cpp capturePageCheck: the
    /// tiles inside their column, Recent in whole rows with no room for another left
    /// empty, and nothing to scroll where the page is meant to fit.
    pub fn layout_check(&self, window: &Window, cx: &App) -> String {
        let (w, page_h, compact) = column(window);
        let view = window.viewport_size();
        let col = self.scrolls[0].bounds();
        let tiles: Vec<Bounds<Pixels>> = self.tiles.iter().flat_map(|row| row.borrow().clone()).collect();
        if tiles.len() != 8 {
            return format!("FAIL ({} tiles drawn, not 4 and 4)", tiles.len());
        }
        let (left, right) = (col.left() + px(39.5), col.right() - px(39.5));
        if tiles.iter().any(|t| t.left() < left || t.right() > right || t.size.width <= px(0.)) {
            return "FAIL (a tile is outside the column)".into();
        }
        let count = self.history.read(cx).len();
        let col_y = if compact { 20. } else { 28. };
        let (per_row, _, thumb_h, rows) = recent_grid(w, page_h - 2. * col_y - self.strip_top[0], qt_line(window), count);
        let shown = count.min((per_row * rows) as usize);
        let scrolls = self.scrolls.each_ref().map(|s| s.max_offset().y > px(0.5));
        if rows > 1. && scrolls[0] {
            return format!("FAIL (the page scrolls with {rows} rows of recent)");
        }
        if view.width >= px(1060.) && view.height >= px(700.) {
            if scrolls[0] {
                return format!("FAIL (the page scrolls at {}x{} by {})", f32::from(view.width), f32::from(view.height), self.scrolls[0].max_offset().y);
            }
            if scrolls[1] {
                return format!("FAIL (the right column scrolls at {}x{} by {})", f32::from(view.width), f32::from(view.height), self.scrolls[1].max_offset().y);
            }
        }
        // The column's content ends with its bottom margin; a row is a tile and the gap.
        let room = self.scrolls[0].bounds_for_item(0).map_or(px(0.), |content| col.bottom() - content.bottom());
        if shown < count && room >= px(thumb_h + 8. + 40. + 14.) {
            return format!("FAIL (room for another row of recent left empty: {room})");
        }
        format!("PASS ({}x{}: {rows} row(s) of {count} recent, tiles inside the column)", f32::from(view.width), f32::from(view.height))
    }
}

impl Render for CapturePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(shot) = self.dev_shot.take() {
            cx.defer_in(window, |this, window, cx| if scroll::dev_mode() { this.scroll(window, cx) } else { this.shoot(shot, window, cx) });
        }
        let (w, page_h, compact) = column(window);
        let (min_card, spacing) = if compact { (130., 12.) } else { (200., 14.) };
        // Only a count of tiles per row that divides the four, as in QML.
        let fits = ((w + spacing) / (min_card + spacing)).floor();
        let per_row: f32 = if fits >= 4. { 4. } else if fits >= 2. { 2. } else { 1. };
        let card_w = ((w - (per_row - 1.) * spacing) / per_row).floor();
        let header = div()
            .flex()
            // A narrow window puts the buttons under the title.
            .flex_wrap()
            .items_end()
            .gap(px(24.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(page_title(trc("CapturePage", "Capture")))
                    .child(
                        txt(13.)
                            .text_color(TEXT_SECONDARY)
                            .child(tr("Screenshots open in the editor, where you annotate, then save, copy or upload.")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(header_button("openImage", tr("Open image"), "line-image", "").on_click(|_, _, cx| page_edit::open::open_dialog(page_edit::open::OpenKind::Image, cx)))
                    .child(
                        header_button("paste", tr("Paste"), "line-clipboard", format!("{} V", unisic_kit::kit::CMD))
                            .aria_description(tr("Open the image on the clipboard in the editor, Ctrl+V"))
                            .on_click(|_, _, cx| page_edit::open::paste(cx)),
                    ),
            );

        let full_sub = if settings::text(cx, "fullscreenScope") == "screen" {
            tr("The monitor under the cursor")
        } else {
            tr("Every monitor at once")
        };
        let scroll_sub = match self.scroll_no_x {
            true => tr("Needs XWayland (Flatpak: --socket=x11)"),
            false => tr("A long page in one picture"),
        };
        let shots: [(&str, Art, &str, &str, &str); 4] = [
            ("fullScreen", Art::FullScreen, trc("CapturePage", "Full screen"), full_sub, "hotkeyFullScreen"),
            ("region", Art::Region, tr("Region"), tr("Select, then annotate live"), "hotkeyRegion"),
            ("window", Art::Window, tr("Window"), tr("Active window with frame"), "hotkeyWindow"),
            ("scroll", Art::Scroll, tr("Scrolling"), scroll_sub, "hotkeyScroll"),
        ];
        let scroll_ok = self.scroll_ok;
        let shots = shots.map(|(id, art, title, sub, hotkey)| {
            let enabled = id != "scroll" || scroll_ok;
            let t = SourceTile { title, sub: sub.into(), hotkey: settings::keys(cx, hotkey), bindable: true, hotkey_search: "", sub_lines: if compact { 2 } else { 1 }, enabled };
            let tile =
                source_tile(id, t, move |_k| div().size_full().child(tile_art(art, false).size_full()), card_w, compact, window);
            let action = match id {
                "fullScreen" => Action::CaptureFullscreen,
                "window" => Action::CaptureWindow,
                "region" => Action::CaptureRegion,
                "scroll" if enabled => Action::CaptureScroll,
                _ => return tile,
            };
            // The same door the tray and the hotkeys use; it comes back to `run`.
            tile.on_click(move |_: &ClickEvent, _, cx| unisic_shell::dispatch(action, cx))
        });

        let gif_sub = match settings::int(cx, "gifMaxDurationSec") {
            0 => tr("Region, no time limit").to_owned(),
            s => arg(tr("Region, up to %1 s"), &[&s]),
        };
        let video_sub = arg(tr("Region, %1"), &[&settings::text(cx, "videoFormat").to_uppercase()]);
        let more: [(&str, &str, &str, String, &str); 4] = [
            ("copyText", "line-text-scan", tr("Copy text"), tr("OCR from a region").into(), "hotkeyOcr"),
            ("measure", "line-ruler", tr("Measure"), tr("Distances and angles").into(), "hotkeyMeasure"),
            ("recordGif", "line-film", tr("Record GIF"), gif_sub, "hotkeyGif"),
            ("recordVideo", "line-record", tr("Record video"), video_sub, "hotkeyRecord"),
        ];
        let more = more.map(|(id, icon, title, sub, hotkey)| {
            let t = Tile { icon, icon_color: rgb(ACCENT), title, sub: sub.into(), hotkey: settings::keys(cx, hotkey), enabled: true };
            let action = match id {
                "copyText" => Action::OcrRegion,
                "measure" => Action::Measure,
                "recordGif" => Action::RecordGif,
                _ => Action::RecordVideo,
            };
            // A record tile only starts: pressed while one records it does nothing, where
            // the hotkey stops it.
            let door: fn(Action, &mut App) = if id.starts_with("record") { unisic_shell::start } else { unisic_shell::dispatch };
            action_tile(id, t, card_w, compact, window).on_click(move |_: &ClickEvent, _, cx| door(action, cx))
        });

        let history = self.history.read(cx);
        let now = label::Zoned::now();
        let act = recent_act(self.history.clone());
        let recent: Vec<Recent> = history.iter().map(|e| recent_item(e, &now, &act)).collect();
        let opens: Vec<_> = history.iter().map(|e| e.file.clone()).collect();
        let col_y = if compact { 20. } else { 28. };
        let col = div()
            .flex()
            .flex_col()
            .gap(px(if compact { 18. } else { 30. }))
            .child(header)
            .child(section(tr("Screenshot"), self.tile_row(0).gap(px(spacing)).children(shots)))
            .child(section(tr("More ways to capture"), self.tile_row(1).gap(px(spacing)).children(more)))
            .child(recent_strip_on(
                "captureRecentGrid",
                tr("Recent"),
                tr("Recent captures"),
                tr("Your captures will show up here."),
                &recent,
                w,
                page_h - 2. * col_y - self.strip_top[0],
                qt_line(window),
                move |item, window, cx| match item.map(|i| &opens[i]) {
                    Some(file) if !file.as_os_str().is_empty() => open_capture(file, cx),
                    Some(_) => {}
                    None => show_page("History", window, cx),
                },
            ));
        // watch_tops mierzy dzieci podanej kolumny, wiec ta siedzi w kolumnie main_column.
        let main = main_column_at("capture-main", [watch_tops(col, cx, [3], |p: &mut Self| &mut p.strip_top)], col_y).track_scroll(&self.scrolls[0]);

        let mut number = 0;
        let steps = STEP_SETTINGS.map(|name| settings::flag(cx, name));
        let save_dir = settings::text(cx, "saveDirectory");
        let server = self.servers.first().map_or_else(|| tr("No server yet").into(), |name| arg(tr("To %1"), &[name]));
        let step_rows = STEPS.iter().enumerate().map(|(i, &(label, sub, part))| {
            let sub: SharedString = match i {
                0 => save_dir.clone().into(),
                2 => server.clone().into(),
                _ => trc("CapturePage", sub).into(),
            };
            let on = steps[i];
            // Wiersz-czesc czeka na krok tuz nad nim i nie dostaje numeru.
            let enabled = !part || steps[i - 1];
            if !part {
                number += 1;
            }
            let marker = if part {
                div().w(px(24.)).flex_none().pl(px(7.)).child(step_marker(on, 10., None))
            } else {
                step_marker(on, 24., Some(number))
            };
            let sub_text = txt(12.).text_color(TEXT_SECONDARY).overflow_hidden().whitespace_nowrap();
            // Folder zapisu zachowuje oba konce sciezki.
            let sub_text = if i == 0 { sub_text.text_ellipsis_middle() } else { sub_text.text_ellipsis() };
            let label = trc("CapturePage", label);
            let name: SharedString = if part { label.into() } else { arg(tr("Step %1, %2"), &[&number, &label]).into() };
            let switch = if enabled {
                mini_switch(("step", i), on).aria_label(name).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    settings::toggle(cx, STEP_SETTINGS[i]);
                }))
            } else {
                mini_switch_inert(("step", i), on).aria_label(name)
            };
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .py(px(if compact { 6. } else { 9. }))
                .when(!enabled, |d| disabled(d, 0.5))
                .child(marker)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(field_label(label))
                        .child(sub_text.child(sub)),
                )
                .child(switch)
        });

        let after = inspector_section(compact, true)
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        txt(14.)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(tr("After capture")),
                    )
                    .child(
                        txt(12.)
                            .text_color(TEXT_SECONDARY)
                            .child(tr("Runs top to bottom after every screenshot.")),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .absolute()
                            .left(px(11.))
                            .top(px(22.))
                            .bottom(px(22.))
                            .w(px(2.))
                            .bg(alpha(ACCENT, 0.16)),
                    )
                    .children(step_rows),
            );

        let delay = settings::int(cx, "captureDelayMs");
        // lastCaptureRegion is "screen|x,y,w,h"; the row shows w×h and is dim while there is none.
        let last_region = settings::text(cx, "lastCaptureRegion");
        let region_size = (!last_region.is_empty()).then(|| {
            let g: Vec<&str> = last_region.split('|').nth(1).unwrap_or("").split(',').collect();
            if g.len() == 4 { format!("{}×{}", g[2], g[3]) } else { String::new() }
        });
        let capture = inspector_section(compact, false)
            .child(section_label(trc("CapturePage", "Capture")))
            .child(labeled(
                tr("Delay"),
                segmented(
                    "delay",
                    &DELAYS.map(|ms| if ms == 0 { trc("CapturePage", "Off").to_owned() } else { arg(tr("%1 s"), &[&(ms / 1000)]) }),
                    // "Off" is none: the shot starts on the press. A value set in Settings lights nothing.
                    DELAYS.iter().position(|&d| d == delay),
                    cx.listener(move |_, ix: &usize, _, cx| settings::set(cx, "captureDelayMs", DELAYS[*ix])),
                )
                .aria_label(tr("Delay")),
            ))
            .child(inspector_row(
                trc("CapturePage", "Include mouse cursor"),
                "",
                mini_switch("cursor", settings::flag(cx, "includeCursor")).aria_label(trc("CapturePage", "Include mouse cursor")).on_click(
                    cx.listener(|_, _: &ClickEvent, _, cx| {
                        settings::toggle(cx, "includeCursor");
                    }),
                ),
            )
            .when(self.backend.as_ref().is_some_and(|b| !b.1) && !page_settings::dev::BUILD, |row| disabled(row, 0.5)))
            // Wylaczone, dopoki nie ma zapamietanego regionu (domyslnie pusty).
            .child(
                div()
                    .id("repeat-region")
                    .role(gpui::Role::Button)
                    .aria_label(tr("Repeat last region"))
                    .aria_disabled(region_size.is_none())
                    .h(px(38.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(11.))
                    .pr(px(11.))
                    .rounded(px(8.))
                    .bg(control_fill(rgb(PRIMARY)))
                    .border_1()
                    .border_color(alpha(ACCENT, 0.12))
                    .map(|d| {
                        if region_size.is_none() {
                            return d.opacity(0.5);
                        }
                        // The same door the tray's "Re-capture last region" uses.
                        d.cursor_pointer().on_click(|_: &ClickEvent, _, cx| unisic_shell::dispatch(Action::Recapture, cx))
                    })
                    .hover_fade({
                        let none = region_size.is_none();
                        move |s| if none { s } else { s.bg(control_fill(rgb(SURFACE_TOP))) }
                    })
                    .when(region_size.is_some(), |d| d.tab_stop(1., 7.))
                    .child(icon("line-repeat", 16.).text_color(rgb(ACCENT)))
                    .child(field_label(tr("Repeat last region")).flex_1().min_w_0().truncate())
                    .children(region_size.map(|s| txt(11.).font_family(FONT_MONO).text_color(TEXT_SECONDARY).child(s))),
            );

        let (name, kind) = match self.curl.first() {
            None => (tr("No server yet"), tr("Add one on the Servers page")),
            Some(&curl) => (self.servers[0], if curl { tr("curl command") } else { tr("HTTP upload") }),
        };
        let upload = inspector_section(compact, false)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_label(tr("Upload to")))
                    .child(link("manage", tr("Manage")).aria_description(tr("Open the Servers page")).on_click(|_, window, cx| show_page("Servers", window, cx))),
            )
            .child(
                // Lico narysowane na combo, jak w QML: kolor okna, nie karty.
                combo_box("destination", self.servers, 0)
                    .face(alpha(ACCENT, 0.12), alpha(ACCENT, 0.5), move |hover| {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .pl(px(11.))
                            .pr(px(11.))
                            .rounded(px(7.))
                            .bg(control_fill(mix(rgb(PRIMARY), rgb(SURFACE_TOP), hover)))
                            .child(
                                div()
                                    .size(px(28.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(7.))
                                    .bg(control_fill(rgb(SECONDARY)))
                                    .child(icon("line-upload", 16.).text_color(rgb(ACCENT))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(field_label(name).truncate())
                                    .child(txt(12.).text_color(TEXT_SECONDARY).truncate().child(kind)),
                            )
                            .child(icon("line-chevron-down", 16.).text_color(TEXT_SECONDARY))
                    })
                    .on_select(cx.listener({
                        let servers = self.servers;
                        move |this, &ix: &usize, _, cx| this.pick_server(servers[ix], cx)
                    }))
                    .aria_label(tr("Upload server"))
                    .w_full()
                    .h(px(48.))
                    .p_0()
                    .rounded(px(8.))
                    .map(|combo| match self.servers.is_empty() {
                        // enabled: model.length > 0, and a disabled UComboBox looks the same.
                        true => disabled(div().w_full().child(combo.inert(true)), 1.).into_any_element(),
                        false => combo.into_any_element(),
                    }),
            );

        let session = match cx.compositor_name() {
            _ if cfg!(windows) => "Windows",
            _ if cfg!(target_os = "macos") => "macOS",
            "X11" => "X11",
            _ => "Wayland",
        };
        let (title, backends, dot) = match &self.backend {
            None => (String::new(), String::new(), TEXT_SECONDARY.rgba()),
            Some((name, _, true)) => (arg(tr("Ready on %1"), &[&session]), format!("{name} · {}", if cfg!(windows) { "DXGI" } else if cfg!(target_os = "macos") { "AVFoundation" } else { "PipeWire" }), rgb(SUCCESS)),
            Some((name, _, false)) => (arg(tr("Screenshots only on %1"), &[&session]), name.clone(), TEXT_SECONDARY.rgba()),
        };
        let status = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(20.))
            .py(px(if compact { 10. } else { 16. }))
            .border_t_1()
            .border_color(alpha(ACCENT, 0.10))
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(gpui::Rgba { a: dot.a * 0.14, ..dot })
                    .child(div().size(px(8.)).rounded_full().bg(dot)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        txt(12.)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(TEXT_PRIMARY))
                            .truncate()
                            .child(title),
                    )
                    .child(
                        txt(11.)
                            .font_family(FONT_MONO)
                            .text_color(TEXT_SECONDARY)
                            .truncate()
                            .child(backends),
                    ),
            );

        page(
            main,
            // The status stays pinned under the sections, which scroll when the window is short.
            inspector("capture-aside")
                .overflow_hidden()
                .aria_label(tr("Capture options"))
                .child(
                    div()
                        .id("capture-aside-sections")
                        .track_scroll(&self.scrolls[1])
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .child(after)
                        .child(inspector_divider())
                        .child(capture)
                        .child(inspector_divider())
                        .child(upload),
                )
                .child(status),
        )
    }
}

fn step_marker(on: bool, side: f32, number: Option<usize>) -> Div {
    div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(if on { rgb(ACCENT) } else { control_fill(rgb(SURFACE)) })
        .when(!on, |d| d.border(px(1.5)).border_color(rgb(TERTIARY)))
        .when_some(number, |d, n| {
            d.child(
                txt(11.)
                    .font_family(FONT_MONO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on { rgb(TEXT_ON_ACCENT) } else { TEXT_SECONDARY.rgba() })
                    .child(n.to_string()),
            )
        })
}

#[derive(Clone, Copy)]
pub enum Art {
    FullScreen,
    Region,
    Window,
    Scroll,
}

/// Scena 220x132 z TileArt.qml, pomniejszona i wysrodkowana jak Loader w SourceTile.qml.
/// Przycina ja overflow_hidden rodzica, prostokatnie jak clip w QML.
pub fn tile_art(art: Art, rec: bool) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let k = (w / 220.).min(h / 132.).min(1.);
            let pen = Pen {
                k,
                x: f32::from(bounds.origin.x) + (w - 220. * k) / 2.,
                y: f32::from(bounds.origin.y) + (h - 132. * k) / 2.,
            };
            pen.paint(art, rec, window, cx);
        },
    )
}

struct Pen {
    k: f32,
    x: f32,
    y: f32,
}

impl Pen {
    fn paint(&self, art: Art, rec: bool, window: &mut Window, cx: &mut App) {
        let accent = rgb(ACCENT);
        // Under glass the shapes let the window through like the card around them.
        let glassy = |c: u32, o: f32| {
            let mut c = card_fill(rgb(c));
            c.a *= o;
            c
        };
        let secondary = glassy(SECONDARY, 1.);
        let tertiary = glassy(TERTIARY, 1.);
        match art {
            Art::FullScreen => {
                self.framed(window, [20., 28., 104., 66.], 4., 1.5, alpha(ACCENT, 0.16), accent);
                self.rect(window, [30., 38., 40., 5.], 2.5, alpha(ACCENT, 0.5));
                self.rect(window, [30., 50., 84., 34.], 3., tertiary);
                // Drugi monitor przygasa przy nagrywaniu; Item.opacity mnozy kazdy element osobno.
                let o = if rec { 0.4 } else { 1. };
                self.framed(window, [134., 38., 68., 48.], 4., 1.5, alpha(ACCENT, 0.16 * o), alpha(ACCENT, o));
                self.rect(window, [142., 46., 52., 30.], 3., glassy(TERTIARY, o));
                self.rect(window, [166.75, 84.75, 2.5, 22.5], 1.25, glassy(TERTIARY, o));
                self.rect(window, [154.75, 104.75, 26.5, 2.5], 1.25, glassy(TERTIARY, o));
                self.rect(window, [70.75, 92.75, 2.5, 14.5], 1.25, tertiary);
                self.rect(window, [56.75, 104.75, 30.5, 2.5], 1.25, tertiary);
                if rec {
                    self.rec_badge(window, cx, 20., 7.);
                }
            }
            Art::Region => {
                self.rect(window, [14., 14., 96., 64.], 4., secondary);
                self.rect(window, [96., 40., 110., 80.], 4., secondary);
                self.rect(window, [108., 54., 60., 5.], 2.5, tertiary);
                self.rect(window, [108., 66., 86., 40.], 3., tertiary);
                let dim = glassy(BACKGROUND_DEEP, 0.62);
                for r in [
                    [-2000., -2000., 4220., 2030.],
                    [-2000., 94., 4220., 2038.],
                    [-2000., 30., 2058., 64.],
                    [166., 30., 2054., 64.],
                ] {
                    self.rect(window, r, 0., dim);
                }
                for r in region_dashes() {
                    self.rect(window, r, 0., accent);
                }
                for (x, y) in [(55., 27.), (163., 27.), (55., 91.), (163., 91.)] {
                    self.framed(window, [x, y, 6., 6.], 0., 1.5, rgb(TEXT_PRIMARY), accent);
                }
                if rec {
                    self.rec_badge(window, cx, 58., 7.);
                } else {
                    let size_box = [84., 102., 56., 16.];
                    self.rect(window, size_box, 4., accent);
                    let line = self.shape(window, "1280×720", rgb(TEXT_ON_ACCENT));
                    let w = f32::from(line.width) / self.k;
                    self.text(window, cx, &line, 84. + (56. - w) / 2., 102. + 1.5);
                }
            }
            Art::Window => {
                let o = if rec { 0.3 } else { 0.55 };
                self.rect(window, [18., 16., 100., 70.], 5., glassy(SECONDARY, o));
                self.rect(window, [128., 62., 76., 56.], 5., glassy(SECONDARY, o));
                self.framed(window, [58., 34., 110., 78.], 6., 2., secondary, accent);
                self.rect(window, [58., 49.5, 110., 1.], 0., alpha(ACCENT, 0.4));
                self.rect(window, [65.5, 39.5, 5., 5.], 2.5, accent);
                self.rect(window, [74.5, 39.5, 5., 5.], 2.5, alpha(ACCENT, 0.5));
                self.rect(window, [68., 60., 54., 5.], 2.5, tertiary);
                self.rect(window, [68., 72., 90., 30.], 3., tertiary);
                if rec {
                    self.rec_badge(window, cx, 58., 12.);
                }
            }
            Art::Scroll => {
                self.rect(window, [70., -10., 80., 160.], 4., secondary);
                for (r, radius) in [
                    ([80., 4., 44., 5.], 2.5),
                    ([80., 16., 60., 22.], 3.),
                    ([80., 46., 52., 5.], 2.5),
                    ([80., 58., 60., 22.], 3.),
                    ([80., 88., 40., 5.], 2.5),
                    ([80., 100., 60., 22.], 3.),
                ] {
                    self.rect(window, r, radius, tertiary);
                }
                self.framed(window, [64., 40., 92., 50.], 3., 1.5, alpha(ACCENT, 0.14), accent);
                self.rect(window, [175.125, 35.125, 1.75, 59.75], 0.875, accent);
                // Grot: dwa paski 11.75x1.75 obrocone o +-53.13 st. wokol (173, 90) i (179, 90).
                self.stroke(window, [(170., 86.), (176., 94.), (182., 86.)], 1.75, accent);
            }
        }
    }

    fn pt(&self, (x, y): (f32, f32)) -> Point<Pixels> {
        point(px(self.x + x * self.k), px(self.y + y * self.k))
    }

    fn bounds(&self, [x, y, w, h]: [f32; 4]) -> Bounds<Pixels> {
        Bounds::new(self.pt((x, y)), size(px(w * self.k), px(h * self.k)))
    }

    /// Box z TileArt.qml.
    fn rect(&self, window: &mut Window, r: [f32; 4], radius: f32, color: Rgba) {
        // gpui rounds both edges to device pixels, so a side under one pixel (the frame's
        // dashes are 0.96 px in a small tile) vanishes or stays by where it falls: a whole
        // edge of the Region frame went missing. One device pixel always survives the rounding.
        let mut bounds = self.bounds(r);
        let least = px(1. / window.scale_factor());
        bounds.size.width = bounds.size.width.max(least);
        bounds.size.height = bounds.size.height.max(least);
        window.paint_quad(fill(bounds, color).corner_radii(px(radius * self.k)));
    }

    /// Framed z TileArt.qml: obrys wysrodkowany na krawedzi prostokata.
    fn framed(&self, window: &mut Window, [x, y, w, h]: [f32; 4], rx: f32, stroke: f32, inner: Rgba, border: Rgba) {
        let s = stroke / 2.;
        let radius = if rx > 0. { rx + s } else { 0. };
        window.paint_quad(quad(
            self.bounds([x - s, y - s, w + stroke, h + stroke]),
            px(radius * self.k),
            inner,
            px(stroke * self.k),
            border,
            BorderStyle::Solid,
        ));
    }

    fn stroke(&self, window: &mut Window, pts: [(f32, f32); 3], width: f32, color: Rgba) {
        let w = width * self.k;
        let mut path = PathBuilder::stroke(px(w)).with_style(PathStyle::Stroke(StrokeOptions {
            line_width: w,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        }));
        path.move_to(self.pt(pts[0]));
        for p in &pts[1..] {
            path.line_to(self.pt(*p));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }

    /// Napisy sceny: 9 px DemiBold monospace, skalowane razem z nia.
    fn shape(&self, window: &Window, text: &'static str, color: Rgba) -> ShapedLine {
        let font = Font { weight: FontWeight::SEMIBOLD, ..gpui::font(FONT_MONO) };
        let run = TextRun {
            len: text.len(),
            font,
            color: color.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(text.into(), px(9. * self.k), &[run], None)
    }

    // 13 px to wysokosc Text 9 px w Qt.
    fn text(&self, window: &mut Window, cx: &mut App, line: &ShapedLine, x: f32, y: f32) {
        let _ = line.paint(self.pt((x, y)), px(13. * self.k), TextAlign::Left, None, window, cx);
    }

    /// RecBadge z TileArt.qml.
    fn rec_badge(&self, window: &mut Window, cx: &mut App, x: f32, y: f32) {
        let line = self.shape(window, "00:12", rgb(REC_BADGE_TEXT));
        let w = f32::from(line.width) / self.k;
        self.rect(window, [x, y, 6. + 4. + w + 12., 16.], 8., REC_BADGE_BG.rgba());
        self.rect(window, [x + 6., y + 5., 6., 6.], 3., rgb(REC_DOT));
        self.text(window, cx, &line, x + 16., y + 1.5);
    }
}

/// Przerywana ramka zaznaczenia z RegionArt: kreska 5, przerwa 4, liczone dalej przez narozniki.
fn region_dashes() -> Vec<[f32; 4]> {
    let edges = [
        (58., 30., 1., 0., 108.),
        (166., 30., 0., 1., 64.),
        (166., 94., -1., 0., 108.),
        (58., 94., 0., -1., 64.),
    ];
    let mut out = Vec::new();
    let mut s0: f32 = 0.;
    for (ex, ey, dx, dy, len) in edges {
        let mut k = (s0 / 9.).floor();
        while k * 9. < s0 + len {
            let a = (k * 9.).max(s0) - s0;
            let b = (k * 9. + 5.).min(s0 + len) - s0;
            k += 1.;
            if b <= a {
                continue;
            }
            let (x1, y1, x2, y2) = (ex + dx * a, ey + dy * a, ex + dx * b, ey + dy * b);
            out.push(if dy == 0. {
                [x1.min(x2), y1 - 0.75, (x2 - x1).abs(), 1.5]
            } else {
                [x1 - 0.75, y1.min(y2), 1.5, (y2 - y1).abs()]
            });
        }
        s0 += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_goes_down_only_in_front_and_behind_another_is_left_out_where_it_can_be() {
        assert!(fronted(true, true, true, false));
        // The tray menu took the focus from every window of ours.
        assert!(fronted(true, false, false, true));
        // A hotkey with another application in front, or the editor in front.
        assert!(!fronted(true, false, false, false));
        assert!(!fronted(true, false, true, true));
        // Minimized: show() afterwards would pull it out of the task bar.
        assert!(!fronted(false, true, true, false));
        assert!(!fronted(false, false, false, true));
        for can_leave_out in [false, true] {
            let during = |now, hide_window, of_active, in_front, active| aside(now, hide_window, of_active, in_front, active, can_leave_out);
            let how = |hide_window, of_active, in_front, active| during(Aside::Stays, hide_window, of_active, in_front, active);
            assert_eq!(how(true, false, true, true), Aside::Down);
            assert_eq!(how(false, false, true, true), Aside::Stays);
            // Behind another window: never down, it would come back on top.
            assert_eq!(how(true, false, false, false), if can_leave_out { Aside::LeftOut } else { Aside::Stays });
            assert_eq!(how(false, false, false, false), Aside::Stays);
            // Window: down only when ours is the active one; with the setting off it is taken itself.
            assert_eq!(how(false, true, true, true), Aside::Stays);
            assert_eq!(how(true, true, false, true), Aside::Down);
            assert_eq!(how(true, true, true, false), Aside::Stays);
            // A screenshot during a recording that has the window down must not end that.
            assert_eq!(during(Aside::Down, true, false, true, true), Aside::Stays);
            assert_eq!(during(Aside::Down, true, true, false, true), Aside::Stays);
            // One that only left it out: still so behind, down once it came to the front.
            assert_eq!(during(Aside::LeftOut, true, false, false, false), Aside::Stays);
            assert_eq!(during(Aside::LeftOut, true, false, true, true), Aside::Down);
            assert_eq!(during(Aside::LeftOut, true, true, false, true), Aside::Down);
        }
    }

    #[gpui::test]
    fn a_shot_during_a_recording_gives_the_window_back_as_the_recording_has_it(cx: &mut gpui::TestAppContext) {
        let answered = |how, in_front, cx: &mut App| cx.set_global(Answer { how, in_front });
        let after = |on, cx: &mut App| {
            set_aside(on, cx);
            asked_aside(cx)
        };
        cx.update(|cx| {
            answered(Aside::LeftOut, false, cx);
            assert_eq!(after(true, cx), Aside::LeftOut, "the recording");
            answered(Aside::Down, true, cx);
            assert_eq!(after(true, cx), Aside::Down, "the shot, the window being in front by now");
            assert_eq!(after(false, cx), Aside::LeftOut);
            assert_eq!(after(false, cx), Aside::Stays);
            assert_eq!(after(false, cx), Aside::Stays);
            // The shot turns into a scrolling one: down when it was in front, setting or not.
            answered(Aside::Stays, true, cx);
            assert_eq!(after(true, cx), Aside::Stays);
            assert!(aside_again(cx));
            assert_eq!(after(true, cx), Aside::Down);
            assert!(!aside_again(cx));
            assert_eq!(after(false, cx), Aside::Stays);
            answered(Aside::Stays, false, cx);
            assert!(!aside_again(cx));
        });
    }

    #[test]
    fn a_closed_portal_dialog_is_a_cancel_and_a_failure_says_what_to_do() {
        let failed = |tried: Vec<(&'static str, String)>| taken(Err(unisic_capture::CaptureError { tried }));
        assert_eq!(failed(vec![("KWin ScreenShot2", "denied".into()), ("xdg-desktop-portal Screenshot", "cancelled".into())]), Ok(None));
        let err = failed(vec![("xdg-desktop-portal Screenshot", "no reply".into())]).unwrap_err();
        assert_eq!(err, "screenshot failed; xdg-desktop-portal Screenshot: no reply");
        if cfg!(target_os = "linux") {
            assert!(guidance(&err, "KDE").ends_with("check that xdg-desktop-portal-kde is running."));
            assert!(guidance(&err, "ubuntu:GNOME").contains("flatpak permission-reset screenshot"));
            assert!(guidance(&err, "sway").ends_with(". Install an xdg-desktop-portal backend for your desktop."));
        }
        // Nothing about the desktop where nothing points at it.
        assert_eq!(guidance("The screen that region was on is no longer connected", "KDE"), "Capture failed: The screen that region was on is no longer connected");
    }

    #[test]
    fn the_after_capture_steps_are_translated() {
        for (label, sub, _) in STEPS {
            assert!(unisic_i18n::known("CapturePage", "", label), "{label}");
            // The two the page replaces with the folder and the server.
            assert!(sub.starts_with("/home") || sub.starts_with("To ") || unisic_i18n::known("CapturePage", "", sub), "{sub}");
        }
    }

    #[gpui::test]
    fn automatic_compression_reaches_every_capture(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-page-capture-compression-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf")));
            let made = |cx: &gpui::App| (options(cx).format, options(cx).quality);
            assert_eq!(made(cx), ("png".into(), 90));
            settings::set(cx, "imageCompression", 2);
            assert_eq!(made(cx), ("png8".into(), 50));
            settings::set(cx, "imageFormat", "webp");
            settings::set(cx, "imageQuality", 20);
            assert_eq!(made(cx), ("webp".into(), 20), "never better than the setting beside it");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_capture_asked_for_while_one_is_in_flight_is_dropped(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-page-capture-in-flight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let history = cx.new(|_| Vec::new());
        // Recapture with no region yet is refused at once with a toast, unless another runs.
        let ask = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| headless(Action::Recapture, history.clone(), None, cx));
            cx.advance_clock(Duration::from_millis(1));
            cx.run_until_parked_with_frame();
            cx.update(|cx| (unisic_kit::feedback::toast_text(cx), in_flight(cx)))
        };
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf")));
            settings::set(cx, "doNotDisturbWhileCapturing", false);
            settings::set(cx, "captureDelayMs", 0);
            cx.set_global(InFlight(true));
        });
        assert_eq!(ask(cx), (None, true));
        cx.update(|cx| cx.set_global(InFlight(false)));
        let refused = "No region to re-capture yet - take a region screenshot first";
        assert_eq!(ask(cx), (Some(refused.into()), false));
    }

    #[gpui::test]
    fn the_layout_check_reads_the_last_frame(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-page-capture-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        cx.update(|cx| settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let entry = |i: usize| Entry::new(Path::new(&format!("/nowhere/{i}.png")), &unisic_capture::image::RgbaImage::new(4, 3));
        let history = cx.new(|_| (0..40).map(entry).collect::<Vec<_>>());
        let (page, ref mut cx) = cx.add_window_view(|_, cx| CapturePage::new(history.clone(), cx));
        let check = |cx: &mut gpui::VisualTestContext| {
            // Two frames: the second has the Recent strip where the first measured it.
            cx.run_until_parked_with_frame();
            cx.update(|window, cx| window.draw(cx));
            cx.run_until_parked_with_frame();
            cx.update(|window, cx| page.read(cx).layout_check(window, cx))
        };
        // Taller than the default window: the test platform's font makes the option
        // column longer than the 700 px it fits with the real one.
        cx.simulate_resize(size(px(1200.), px(1000.)));
        let result = check(cx);
        assert!(result.starts_with("PASS (1200x1000: ") && result.ends_with(" of 40 recent, tiles inside the column)"), "{result}");
        // Too low for the option column: it scrolls, which a small window may.
        cx.simulate_resize(size(px(1060.), px(400.)));
        assert!(check(cx).starts_with("PASS (1060x400: 1 row(s)"), "{}", check(cx));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn the_delay_is_milliseconds_and_a_countdown_rounds_up(cx: &mut gpui::TestAppContext) {
        // (captureDelayMs, when the shot is taken): 200 ms waits 200 ms.
        for (ms, at) in [(0, 0), (200, 200), (999, 999), (1000, 1000), (1500, 2000)] {
            let done = std::rc::Rc::new(std::cell::Cell::new(false));
            let flag = done.clone();
            cx.spawn(async move |cx| {
                wait(ms, &cx).await;
                flag.set(true);
            })
            .detach();
            if at > 0 {
                cx.advance_clock(Duration::from_millis(at - 1));
                cx.run_until_parked_with_frame();
                assert!(!done.get(), "{ms} ms done early");
            }
            cx.advance_clock(Duration::from_millis(1));
            cx.run_until_parked_with_frame();
            assert!(done.get(), "{ms} ms not done at {at} ms");
        }
    }

    #[test]
    fn a_region_is_cropped_in_the_screens_logical_pixels() {
        // A 2x screen: 200x100 logical, 400x200 pixels, each pixel its own colour.
        let image = Image::from_fn(400, 200, |x, y| unisic_capture::image::Rgba([x as u8, y as u8, 0, 255]));
        let monitor = unisic_capture::Monitor { name: "A".into(), geometry: [1920, 0, 200, 100], image };
        let crop = crop_logical(&monitor, [10, 20, 30, 40]).unwrap();
        assert_eq!(crop.dimensions(), (60, 80));
        assert_eq!(crop.get_pixel(0, 0).0, [20, 40, 0, 255]);
        // Past the edge is cut off, wholly outside is an error.
        assert_eq!(crop_logical(&monitor, [190, 90, 50, 50]).unwrap().dimensions(), (20, 20));
        assert!(crop_logical(&monitor, [200, 0, 50, 50]).is_err());
    }

    #[gpui::test]
    fn read_text_takes_its_crop_and_the_others_go_on(cx: &mut gpui::TestAppContext) {
        use region::Purpose;
        // Empty, so the recognizer fails at once and nothing reaches the clipboard.
        let picked = || Ok(Some(Image::new(0, 0)));
        cx.update(|cx| {
            assert_eq!(read_text_of(Purpose::Shot, picked(), cx), picked());
            assert_eq!(read_text_of(Purpose::Measure, picked(), cx), picked());
            assert_eq!(read_text_of(Purpose::Ocr, picked(), cx), Ok(None));
            assert_eq!(read_text_of(Purpose::Ocr, Ok(None), cx), Ok(None));
            assert_eq!(read_text_of(Purpose::Ocr, Err("no".into()), cx), Err("no".into()));
        });
        cx.run_until_parked_with_frame();
    }

    #[test]
    fn dashes_run_on_through_corners() {
        let d = region_dashes();
        assert_eq!(d[0], [58., 29.25, 5., 1.5]);
        // Kreska zaczeta 1 px przed prawym dolnym naroznikiem konczy sie na dolnej krawedzi.
        assert!(d.contains(&[165.25, 93., 1.5, 1.]) && d.contains(&[162., 93.25, 4., 1.5]));
    }
}
