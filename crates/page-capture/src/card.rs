// The card that reports a finished capture, after unisic/qml/NotificationPopup.qml and
// src/notify: a layer-shell surface in a screen corner that never takes the keyboard,
// with the capture's thumbnail and what can be done with it next.
//
// Kept from the original: the five layouts, the corner and margin, the order and the
// hiding of actions, the auto-hide that waits while the pointer is on the card, the
// floating preview on a thumbnail click, the drag of the file out, and the upload with
// its progress, its link and the choice of a server, the QR code and OCR, and for a
// recording its kind badge, Copy file and Trim.
//
// Where the helper process draws it (crate::helper: X11, and GNOME through XWayland),
// the card of that process shows what the app's lines tell it and writes the original's
// token for every click; the app runs the action on the capture, which only it holds.

use crate::{
    after::{self, Capture},
    upload::{self, Status},
};
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, ClickEvent, Context, DispatchPhase, Entity, FileDropEvent, FocusHandle, FontWeight, Global,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseUpEvent, ObjectFit, Pixels, Point, RenderImage, Size, WeakEntity, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, canvas, div, img, linear_color_stop, linear_gradient, point,
    popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity, PopupOptions},
    prelude::*,
    px, relative, size,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use unisic_after::Options;
use unisic_capture::image::{Frame, imageops};
use unisic_history::Entry;
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{kit::*, theme::*};

/// NotifCard::kPad: a clear gutter around the card so its shadow is not cut off.
const PAD: f32 = 16.;
const TICK: Duration = Duration::from_millis(100);
/// hoverExitTimer: a pointer that only grazes the edge does not restart the countdown.
const GRACE: Duration = Duration::from_millis(140);

/// UNISIC_CARD=window puts the card in an ordinary window, which a window shot
/// can take; UNISIC_CARD=<action> (edit, copy, folder, upload or delete) clicks
/// that button half a second after the card is up.
const DEV_CARD: &str = "UNISIC_CARD";

/// `--notification-helper <screen> <x> <y> <w> <h> <style> <hidden> <order> <secs>
/// <position> <margin> <kind> <thumbPath>`: the card in the helper process.
pub const HELPER: &str = "--notification-helper";

/// The card on screen: one at a time, a new capture replaces it. Its window, or the
/// card that stands behind the helper's.
#[derive(Default)]
struct Shown(Option<AnyWindowHandle>, Option<Entity<Card>>);

impl Global for Shown {}

struct Card {
    capture: Capture,
    history: Entity<Vec<Entry>>,
    thumb: Arc<RenderImage>,
    style: String,
    /// Options::popup_hidden_actions and popup_action_order.
    hidden: String,
    order: String,
    /// Auto-hide: the whole time and what is left of it; None stays until closed.
    hide: Option<(Duration, Duration)>,
    /// gpui's hit test on the card: see `inside`.
    hovered: bool,
    /// When the pointer left the card.
    exited: Option<Instant>,
    /// When the countdown last went down a tick; None while it waits.
    drained: Option<Instant>,
    /// From a press on the thumbnail until its release, or the end of its drag out.
    dragging: bool,
    /// Ticks left of the checkmark on Copy, and on Copy link.
    copied: u8,
    linked: u8,
    /// The file the Upload button sent, whose progress and link the card shows.
    sent: Option<std::path::PathBuf>,
    /// The servers, while the Upload button's menu of them is up.
    menu: Option<Vec<String>>,
    /// That menu as a popup window of the card, where the platform has popups.
    popup: Option<AnyWindowHandle>,
    /// More than one server: Upload offers the choice on a right click.
    can_pick: bool,
    /// In the helper process: what the app said of the capture.
    remote: Option<Remote>,
}

struct Remote {
    kind: String,
    status: Option<Status>,
}

/// The helper's token for each action, as NotificationHelper.cpp writes them.
const TOKENS: [(&str, &str); 9] = [
    ("edit", "edit"),
    ("copy", "copy-image"),
    ("link", "copy-url"),
    ("qr", "qr"),
    ("folder", "folder"),
    ("upload", "upload"),
    ("ocr", "ocr"),
    ("trim", "trim"),
    ("delete", "delete"),
];

fn say(token: &str) {
    #[cfg(target_os = "linux")]
    crate::helper::say(token);
    #[cfg(not(target_os = "linux"))]
    let _ = token;
}

/// A field of the state line: no bar and no line end inside it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn escape(text: &str) -> String {
    text.replace('%', "%25").replace('|', "%7C").replace('\n', "%0A")
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn unescape(text: &str) -> String {
    text.replace("%0A", "\n").replace("%7C", "|").replace("%25", "%")
}

/// `state:<uploading>|<url>|<uploadError>|<filePath>`, the original's line; `uploading`
/// is 0, 1, or 1:<fraction> once curl says how far it is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn state_line(status: Option<&Status>, file: Option<&std::path::Path>) -> String {
    let (uploading, url, error) = match status {
        Some(Status::Uploading(done)) => (done.map_or("1".into(), |d| format!("1:{d}")), String::new(), String::new()),
        Some(Status::Done(url)) => ("0".into(), escape(url), String::new()),
        // An error with no text is still an error.
        Some(Status::Failed(e)) => ("0".into(), String::new(), if e.is_empty() { " ".into() } else { escape(e) }),
        None => ("0".into(), String::new(), String::new()),
    };
    format!("state:{uploading}|{url}|{error}|{}", file.map(|f| f.display().to_string()).unwrap_or_default())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_state(line: &str) -> Option<(Option<Status>, Option<std::path::PathBuf>)> {
    let mut fields = line.strip_prefix("state:")?.splitn(4, '|');
    let (uploading, url, error, file) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
    let status = if let Some(done) = uploading.strip_prefix('1') {
        Some(Status::Uploading(done.strip_prefix(':').and_then(|d| d.parse().ok())))
    } else if !error.is_empty() {
        Some(Status::Failed(unescape(error).trim().to_string()))
    } else {
        (!url.is_empty()).then(|| Status::Done(unescape(url)))
    };
    Some((status, (!file.is_empty()).then(|| file.into())))
}

/// The countdown and the checkmarks, ten times a second while the card is up.
fn ticking(dev: Option<String>, window: &mut Window, cx: &mut Context<Card>) {
    cx.spawn_in(window, async move |this, cx| {
        let mut ticks = 0;
        loop {
            cx.background_executor().timer(TICK).await;
            ticks += 1;
            let click = dev.clone().filter(|_| ticks == 5);
            if this.update_in(cx, |this, window, cx| this.tick(click, window, cx)).is_err() {
                break;
            }
        }
    })
    .detach();
}

/// The picture as gpui draws it.
fn rendered(mut image: unisic_capture::Image) -> Arc<RenderImage> {
    image.pixels_mut().for_each(|p| p.0.swap(0, 2));
    Arc::new(RenderImage::new([Frame::new(image)]))
}

/// Twice the thumbnail box, so it stays sharp on a 2x screen, in the capture's own
/// proportions: the box crops it (Cover), a squeeze to 244 by 264 would distort it.
fn card_thumb(image: &unisic_capture::Image) -> Arc<RenderImage> {
    let (w, h) = (image.width().max(1), image.height().max(1));
    let scale = (244. / w as f32).max(264. / h as f32).min(1.);
    rendered(imageops::thumbnail(image, ((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1)))
}

/// What the card on screen says of itself, None while none is up.
fn shown<R>(cx: &App, read: impl FnOnce(&Card) -> R) -> Option<R> {
    let shown = cx.try_global::<Shown>()?;
    match &shown.1 {
        Some(card) => Some(read(card.read(cx))),
        None => shown.0?.downcast::<Card>()?.read(cx).ok().map(read),
    }
}

/// Style -> card size, NotifCard::sizeForStyle.
fn card_size(style: &str) -> (f32, f32) {
    match style {
        "compact" => (380., 96.),
        "small" => (380., 52.),
        "minimal" => (300., 36.),
        "thumbnail" => (240., 150.),
        _ => (400., 150.),
    }
}

/// Closes the card, true if one was up. Not from inside the card: it closes itself.
pub fn dismiss(cx: &mut App) -> bool {
    let shown = cx.default_global::<Shown>();
    let up = shown.0.is_some() || shown.1.is_some();
    // Dropped, its loop ends and the helper with it.
    shown.1 = None;
    if let Some(window) = shown.0.take().and_then(|w| w.downcast::<Card>()) {
        let _ = window.update(cx, |card, window, cx| card.close(window, cx));
    }
    up
}

/// The action order of the card on screen, None while none is up.
pub fn shown_order(cx: &App) -> Option<String> {
    shown(cx, |card| card.order.clone())
}

/// What a card needs before its window opens: the screen it goes to, the thumbnail, and
/// whether there is a server to pick.
pub type Ready = (Option<(String, [i32; 4], f32)>, Arc<RenderImage>, bool);

/// Begins that while the capture is still being saved, so the card does not wait for the one
/// after the other. None where no card of this process will come.
pub fn make_ready(image: &Arc<unisic_capture::Image>, options: &Options, cx: &App) -> Option<gpui::Task<Ready>> {
    #[cfg(target_os = "linux")]
    if crate::helper::wanted(cx.compositor_name()) {
        return None;
    }
    (options.popup && unisic_kit::settings::flag(cx, "showNotifications")).then(|| ready(image.clone(), options.popup_on_primary, cx))
}

/// NotificationManager::screenUnderCursor: the card comes up where the pointer is.
/// The thumbnail of a 4K capture alone takes 11 ms, so it is made in the same go.
fn ready(image: Arc<unisic_capture::Image>, on_primary: bool, cx: &App) -> gpui::Task<Ready> {
    cx.background_spawn(async move {
        let spot = if on_primary { unisic_capture::primary_screen() } else { unisic_capture::pointer_screen() };
        (spot, card_thumb(&image), upload::servers().len() > 1)
    })
}

/// Shows the card for `capture`, in place of the one before it.
pub fn show(capture: Capture, history: Entity<Vec<Entry>>, options: &Options, made: Option<gpui::Task<Ready>>, cx: &mut App) {
    dismiss(cx);
    let plain = std::env::var(DEV_CARD).is_ok_and(|v| v == "window");
    #[cfg(target_os = "linux")]
    if !plain && crate::helper::wanted(cx.compositor_name()) && show_in_helper(&capture, &history, options, cx) {
        return;
    }
    let (style, hidden, order) = (options.popup_style.clone(), options.popup_hidden_actions.clone(), options.popup_action_order.clone());
    let (w, h) = card_size(&style);
    let window_size = size(px(w + 2. * PAD), px(h + 2. * PAD));
    let hide = (options.popup_secs > 0).then(|| Duration::from_secs(options.popup_secs.into())).map(|d| (d, d));
    let dev = std::env::var(DEV_CARD).ok();
    // "Upload to the server" has sent the capture already: the card follows that one.
    let sent = Some(capture.key()).filter(|key| upload::status(key, cx).is_some());
    let made = made.unwrap_or_else(|| ready(capture.image.clone(), options.popup_on_primary, cx));
    let native = (capture.clone(), history.clone(), options.clone());
    let build = move |thumb: Arc<RenderImage>, can_pick: bool, window: &mut Window, cx: &mut App| {
        // Only the card takes the pointer; the gutter lets clicks through.
        window.set_input_region(Some(&[Bounds::new(point(px(PAD), px(PAD)), size(px(w), px(h)))]));
        #[cfg(windows)]
        {
            crate::through::no_frame(window);
            crate::through::no_activate(window);
        }
        cx.new(|cx: &mut Context<Card>| {
            ticking(dev, window, cx);
            cx.on_release(|card, cx| card.capture.drop_scratch(cx)).detach();
            Card { capture, history, thumb, style, hidden, order, hide, hovered: false, exited: None, drained: None, dragging: false, copied: 0, linked: 0, sent, menu: None, popup: None, can_pick, remote: None }
        })
    };
    // CardSurface_win.cpp: the work area, so the taskbar stays clear. gpui's pop-up is the
    // tool window kept on top and shown without activation. The screen is set below.
    let options_for = |kind, origin| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, window_size))),
        display_id: None,
        kind,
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
    let position = options.popup_position.as_str();
    let edge = options.popup_margin as f32;
    let layer = cfg!(target_os = "linux") && cx.compositor_name() == "Wayland" && !plain;
    // Without layer shell and without the helper, a pop-up window in the screen's corner,
    // which Windows and X11 place as asked and a Wayland compositor places where it likes.
    let over_dock = options.popup_over_dock;
    let screen = cx.primary_display().map(|d| work_area(&*d, over_dock)).unwrap_or_default();
    let at = origin(position, edge, screen, window_size);
    let mut fallback = options_for(if plain { WindowKind::Normal } else { WindowKind::PopUp }, at);
    #[cfg(target_os = "linux")]
    let mut layered = {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let (top, left, right) = (position.starts_with("top"), position.ends_with("left"), position.ends_with("right"));
        let kind = WindowKind::LayerShell(LayerShellOptions {
            namespace: "unisic-notification".into(),
            layer: Layer::Overlay,
            // No side anchor centres the card across the screen.
            anchor: if top { Anchor::TOP } else { Anchor::BOTTOM }
                | if left { Anchor::LEFT } else { Anchor::empty() }
                | if right { Anchor::RIGHT } else { Anchor::empty() },
            // Reserves no space and never takes the keyboard.
            exclusive_zone: Some(px(0.)),
            margin: Some((px(edge), px(edge), px(edge), px(edge))),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        });
        options_for(kind, point(px(0.), px(0.)))
    };
    #[cfg(not(target_os = "linux"))]
    let mut layered = options_for(WindowKind::PopUp, at);
    let position = position.to_string();
    cx.spawn(async move |cx| {
        let (spot, thumb, can_pick) = made.await;
        let build = move |window: &mut Window, cx: &mut App| build(thumb, can_pick, window, cx);
        if let Some((name, geometry, _)) = spot {
            let display = cx.update(|cx| crate::region::display_for(&name, geometry, &cx.displays()));
            layered.display_id = display.as_ref().map(|d| d.id());
            fallback.display_id = layered.display_id;
            // gpui knows X11 as one display, so there a monitor beside others is its geometry.
            let [x, y, w, h] = geometry.map(|v| px(v as f32));
            let screen = display.map_or(Bounds::new(point(x, y), size(w, h)), |d| work_area(&*d, over_dock));
            fallback.window_bounds = Some(WindowBounds::Windowed(Bounds::new(origin(&position, edge, screen, window_size), window_size)));
        }
        let mut opened = Err(None);
        if layer {
            opened = cx.update(|cx| cx.open_window(layered, build.clone())).await.map_err(Some);
        }
        if let Err(e) = &opened {
            if let Some(e) = e {
                eprintln!("unisic: no layer shell for the capture card ({e}), it opens as a window");
            }
            // capNotificationHelper: without layer shell the card needs an X server, as the
            // original's helper does; with none the desktop's own notification shows it.
            if layer && std::env::var_os("DISPLAY").is_none() {
                let (capture, history, options) = native;
                return cx.update(|cx| notify(capture, history, &options, cx));
            }
            opened = cx.update(|cx| cx.open_window(fallback, build)).await.map_err(Some);
        }
        match opened {
            Ok(window) => cx.update(|cx| {
                // A card that came up while this one was opening.
                dismiss(cx);
                cx.default_global::<Shown>().0 = Some(window.into());
            }),
            Err(e) => unisic_log::error(format_args!("the capture card: {}", e.map(|e| e.to_string()).unwrap_or_default())),
        }
    })
    .detach();
}

/// The card in the helper process, and behind it a card with no window that runs what
/// the helper's is asked to do. False when the helper did not start.
#[cfg(target_os = "linux")]
fn show_in_helper(capture: &Capture, history: &Entity<Vec<Entry>>, options: &Options, cx: &mut App) -> bool {
    use crate::helper::{Helper, PRIMARY, screen_args};
    let Some(thumb) = thumb_file(capture) else { return false };
    let kind = capture.entry.as_ref().map_or("image", |e| e.kind.as_str()).to_string();
    let card = [&options.popup_style, &options.popup_hidden_actions, &options.popup_action_order, &options.popup_secs.to_string(), &options.popup_position, &options.popup_margin.to_string(), &kind, &thumb.display().to_string()];
    // No screen named: the helper takes the one under the pointer.
    let screen = options.popup_on_primary.then_some((PRIMARY, [0; 4]));
    let args = std::iter::once(HELPER.to_string()).chain(screen_args(screen)).chain(card.map(String::clone));
    let mut helper = match Helper::spawn(args) {
        Ok(helper) => helper,
        Err(e) => {
            eprintln!("unisic: {e}");
            let _ = std::fs::remove_file(thumb);
            return false;
        }
    };
    let (capture, history, options) = (capture.clone(), history.clone(), options.clone());
    let sent = Some(capture.key()).filter(|key| upload::status(key, cx).is_some());
    let card = cx.new(|cx: &mut Context<Card>| {
        cx.spawn(async move |this, cx| {
            let mut state = String::new();
            loop {
                let (tokens, alive) = helper.poll();
                let heard = this.update(cx, |card, cx| {
                    let mut open = tokens.iter().fold(alive, |open, token| open && card.heard(token, cx));
                    let line = state_line(card.upload_status(cx).as_ref(), card.capture.file.as_deref().filter(|f| f.exists()));
                    if open && line != state {
                        open = helper.send(&line);
                        state = line;
                    }
                    if !open {
                        let own = cx.entity();
                        cx.default_global::<Shown>().1.take_if(|card| *card == own);
                    }
                    open
                });
                if !heard.is_ok_and(|open| open) {
                    break;
                }
                cx.background_executor().timer(TICK).await;
            }
            let _ = std::fs::remove_file(thumb);
        })
        .detach();
        cx.on_release(|card, cx| card.capture.drop_scratch(cx)).detach();
        Card {
            capture,
            history,
            thumb: rendered(unisic_capture::Image::new(1, 1)),
            style: options.popup_style,
            hidden: options.popup_hidden_actions,
            order: options.popup_action_order,
            hide: None,
            hovered: false,
            exited: None,
            drained: None,
            dragging: false,
            copied: 0,
            linked: 0,
            sent,
            menu: None,
            popup: None,
            can_pick: false,
            remote: None,
        }
    });
    cx.default_global::<Shown>().1 = Some(card);
    true
}

/// `--notification-helper`: the card of `args` on the screen they name, until the app
/// says `close`, the card is dismissed, or stdin ends.
#[cfg(target_os = "linux")]
pub fn run_helper(args: &[String], cx: &mut App) {
    use crate::helper;
    let fail = |e: String, cx: &mut App| {
        eprintln!("unisic: helper: {e}");
        cx.quit()
    };
    let monitor = match helper::work_area(args) {
        Ok(monitor) => monitor.map(|v| px(v as f32)),
        Err(e) => return fail(e, cx),
    };
    let Some([style, hidden, order, secs, position, margin, kind, thumb]) = args.get(5..13).and_then(|a| <[String; 8]>::try_from(a.to_vec()).ok()) else {
        return fail("the card's arguments are short".into(), cx);
    };
    let image = match unisic_capture::image::open(&thumb) {
        Ok(image) => Arc::new(image.to_rgba8()),
        Err(e) => return fail(format!("the card's thumbnail: {e}"), cx),
    };
    let (w, h) = card_size(&style);
    let margin = margin.parse().unwrap_or(0.);
    let hide = secs.parse().ok().filter(|s| *s > 0).map(|s| (Duration::from_secs(s), Duration::from_secs(s)));
    let place = move |k: f32| {
        let window = size(px((w + 2. * PAD) * k), px((h + 2. * PAD) * k));
        let screen = Bounds::new(point(monitor[0], monitor[1]), size(monitor[2], monitor[3]));
        let at = origin(&position, margin * k, screen, window);
        [at.x, at.y, window.width, window.height].map(|v| f32::from(v).round() as i32)
    };
    let opened = helper::open(cx, place, move |shape, geometry, window, cx| {
        let k = window.scale_factor();
        // The gutter shows the shadow and lets clicks through.
        shape.set(&[helper::whole(geometry)], &[Bounds::new(point(px(PAD * k), px(PAD * k)), size(px(w * k), px(h * k)))], 1.);
        cx.new(|cx: &mut Context<Card>| {
            ticking(None, window, cx);
            Card {
                capture: Capture { image: image.clone(), file: None, entry: None, name: String::new() },
                history: cx.new(|_| Vec::new()),
                thumb: rendered((*image).clone()),
                style,
                hidden,
                order,
                hide,
                hovered: false,
                exited: None,
                drained: None,
                dragging: false,
                copied: 0,
                linked: 0,
                sent: None,
                menu: None,
                popup: None,
                can_pick: upload::servers().len() > 1,
                remote: Some(Remote { kind, status: None }),
            }
        })
    });
    cx.spawn(async move |cx| {
        let Some(window) = opened.await else { return };
        cx.update(|cx| {
            helper::lifeline(cx, move |line, cx| {
                if line == "close" {
                    return cx.quit();
                }
                let Some((status, file)) = parse_state(line) else { return };
                let _ = window.update(cx, |card, _, cx| {
                    card.capture.file = file;
                    if let Some(remote) = &mut card.remote {
                        remote.status = status;
                    }
                    cx.notify();
                });
            })
        });
    })
    .detach();
}

/// The capture as the desktop's own notification (DesktopNotifier), when the card is
/// off or has nowhere to go: Open, Copy, Upload and Delete, and a click on it opens.
pub fn notify(mut capture: Capture, history: Entity<Vec<Entry>>, options: &Options, cx: &mut App) {
    dismiss(cx);
    // Only Linux's notifications take a picture.
    let thumb = if cfg!(target_os = "linux") { thumb_file(&capture) } else { None };
    let note = unisic_shell::notify::Capture {
        thumb: thumb.as_deref().map(unisic_after::clipboard::file_uri),
        file: capture.file.as_deref().map(unisic_after::clipboard::file_uri),
        name: capture.file.as_deref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        secs: options.popup_secs,
    };
    let act = move |key: &str, cx: &mut App| match key {
        "open" | "default" => {
            if capture.save(&history, cx)
                && let Some(file) = &capture.file
            {
                crate::open_capture(file, cx);
            }
        }
        "copy" => {
            let image = capture.image.clone();
            let copy = cx.background_spawn(async move { after::copy_step(&image) });
            cx.spawn(async move |cx| match copy.await {
                Ok(png) => cx.update(|cx| {
                    after::copy_fallback(png, cx);
                    unisic_kit::feedback::show_toast(cx, tr("Copied to clipboard"), false);
                }),
                Err(e) => eprintln!("unisic: {e}"),
            })
            .detach();
        }
        "upload" => after::upload(&capture, None, cx),
        "delete" => {
            capture.delete(&history, cx);
        }
        _ => {}
    };
    let closed = move || {
        if let Some(thumb) = thumb {
            let _ = std::fs::remove_file(thumb);
        }
    };
    unisic_shell::notify::show_capture(note, act, closed, cx);
}

/// The Developer pane's card buttons, as AppContext::devTestNotification ("notification"),
/// devTestCardPreview ("preview"), devTestNotificationOrder ("order") and
/// devTestNotificationDrag ("drag"), on devTestImage's flat 320 by 200 frame.
pub fn dev(what: &str, history: Entity<Vec<Entry>>, cx: &mut App) {
    let toast = |text: &str, error: bool, cx: &mut App| unisic_kit::feedback::show_toast(cx, text, error);
    let image = dev_image();
    let capture = Capture { image: image.clone(), file: None, entry: None, name: String::new() };
    let mut options = crate::options(cx);
    let notifications = unisic_kit::settings::flag(cx, "showNotifications");
    match what {
        "notification" if !notifications => toast(tr("Dev: ALL notifications are disabled in Settings (Preferences → Show notifications)"), true, cx),
        "notification" => {
            if !options.popup {
                toast(tr("Dev: stylized cards are off - falling back to a native desktop notification"), false, cx);
            }
            let inhibited = cx.background_spawn(async { unisic_shell::notify::inhibited() });
            cx.spawn(async move |cx| {
                let inhibited = inhibited.await;
                cx.update(|cx| {
                    let muted = inhibited && unisic_kit::settings::flag(cx, "muteOnFullscreen");
                    if muted {
                        toast(tr("Dev: cards are currently muted (fullscreen / Do Not Disturb inhibition is active)"), true, cx);
                    }
                    match after::shown_as(true, options.popup, muted) {
                        Some(true) => show(capture, history, &options, None, cx),
                        Some(false) => notify(capture, history, &options, cx),
                        None => {}
                    }
                })
            })
            .detach();
        }
        "preview" | "order" if !(options.popup && notifications) => {
            toast(tr("Dev: card preview needs the stylized card enabled (Preferences → Show notifications / capture card)"), true, cx);
        }
        "preview" | "order" => {
            let secs = if what == "order" {
                options.popup_action_order = "folder,upload,copy,edit,link,qr,ocr,trim,delete".into();
                options.popup_hidden_actions.clear();
                options.popup_secs = 6;
                6
            } else {
                toast(tr("Dev: card preview - withdrawing in 3 s"), false, cx);
                3
            };
            show(capture, history, &options, None, cx);
            // hideCapturePopupPreview: only this card, not a capture's that came since.
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(secs)).await;
                cx.update(|cx| {
                    if shown(cx, |card| Arc::ptr_eq(&card.capture.image, &image)) == Some(true) {
                        dismiss(cx);
                    }
                })
            })
            .detach();
        }
        "drag" => {
            let ok = drag_payload_check();
            toast(&arg(tr("Dev: notification drag payload: %1"), &[&ok]), !ok.starts_with("PASS"), cx);
        }
        _ => {}
    }
}

fn dev_image() -> Arc<unisic_capture::Image> {
    Arc::new(unisic_capture::Image::from_pixel(320, 200, unisic_capture::image::Rgba([0x2E, 0x23, 0x6C, 255])))
}

/// forgetFile: a file the upload sent to the trash is gone from the card.
pub fn keeps_file(capture: &Capture) -> bool {
    capture.file.as_ref().is_some_and(|f| f.exists())
}

/// What the thumbnail hands a drop target: a saved capture its own file, one that was
/// not saved a private scratch PNG.
pub fn drag_payload_check() -> String {
    let image = dev_image();
    let path = std::env::temp_dir().join(format!("unisic drag test {}.png", std::process::id()));
    let saved = image.save(&path).is_ok()
        && Capture { image: image.clone(), file: Some(path.clone()), entry: None, name: String::new() }.handover_file() == Some((path.clone(), true));
    let _ = std::fs::remove_file(&path);
    let unsaved = Capture { image, file: None, entry: None, name: String::new() }.handover_file();
    let unsaved_ok = unsaved.as_ref().is_some_and(|(f, own)| !own && f.exists());
    if let Some((f, _)) = unsaved {
        let _ = std::fs::remove_file(f);
    }
    if saved && unsaved_ok { "PASS".into() } else { format!("FAIL (saved={saved} unsaved={unsaved_ok})") }
}

/// CaptureNotification's thumbnail: 320 by 200 at most, as a file the server can read.
/// Leftovers of a run that did not end well go when the first one is made.
fn thumb_file(capture: &Capture) -> Option<std::path::PathBuf> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = unisic_log::paths::cache_dir()?;
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if n == 0 {
        let stale = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("notif-"));
        stale.for_each(|e| drop(std::fs::remove_file(e.path())));
    }
    std::fs::create_dir_all(&dir).ok()?;
    let (w, h) = (capture.image.width().max(1), capture.image.height().max(1));
    let scale = (320. / w as f32).min(200. / h as f32);
    let small = imageops::thumbnail(&*capture.image, ((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let file = dir.join(format!("notif-{}-{n}.png", std::process::id()));
    small.save(&file).ok().map(|_| file)
}

/// Where a window holding the card goes: the window sits `edge` from the screen's edge
/// and the card `PAD` inside it, as the original's helper places it.
// The area the card is placed in: the screen less its panels, or with capturePopupOverDock
// (macOS) only less the menu bar, so the Dock's strip across the whole width does not lift it.
fn work_area(display: &dyn gpui::PlatformDisplay, over_dock: bool) -> Bounds<Pixels> {
    let visible = display.visible_bounds();
    if !over_dock {
        return visible;
    }
    let full = display.bounds();
    Bounds::from_corners(point(full.left(), visible.top()), full.bottom_right())
}

fn origin(position: &str, edge: f32, screen: Bounds<Pixels>, window: Size<Pixels>) -> Point<Pixels> {
    let x = if position.ends_with("left") {
        screen.left() + px(edge)
    } else if position.ends_with("right") {
        screen.right() - window.width - px(edge)
    } else {
        screen.left() + (screen.size.width - window.width) / 2.
    };
    let y = if position.starts_with("top") { screen.top() + px(edge) } else { screen.bottom() - window.height - px(edge) };
    point(x, y)
}

impl Card {
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The menu goes with the card, before it.
        self.close_menu(cx);
        cx.default_global::<Shown>().0.take_if(|w| w.window_id() == window.window_handle().window_id());
        window.remove_window();
        if self.remote.is_some() {
            say("dismiss");
            cx.quit();
        }
    }

    /// A token of the helper's card, run on the capture. False when the card is over.
    #[cfg(target_os = "linux")]
    fn heard(&mut self, token: &str, cx: &mut Context<Self>) -> bool {
        if let Some(server) = token.strip_prefix("upload-to:") {
            self.upload(Some(server.to_string()), cx);
            return true;
        }
        match token {
            "dismiss" => false,
            "preview" => !self.open(cx),
            _ => !TOKENS.iter().any(|(id, name)| *name == token && self.act(id, cx)),
        }
    }

    /// A click on the picture: what clickOpens asks for (see `crate::open_capture`), the
    /// editor as the Edit button opens it. True when the card is done.
    fn open(&mut self, cx: &mut Context<Self>) -> bool {
        if self.remote.is_some() {
            // The token keeps its old name: the helper and the app may be of two builds.
            say("preview");
            return false;
        }
        let image = self.kind() == "image";
        match unisic_kit::settings::text(cx, "clickOpens").as_str() {
            "preview" if image => {
                if let Some((file, own)) = self.file_for_handover() {
                    crate::preview::open_with(&file, own, cx);
                }
                false
            }
            opens @ ("system" | "preview") => {
                if self.capture.save(&self.history, cx)
                    && let Some(file) = &self.capture.file
                {
                    if opens == "preview" { crate::preview::open(file, cx) } else { cx.open_with_system(file) }
                }
                false
            }
            _ if !image && let Some(file) = self.capture.file.as_deref().filter(|f| !after::trims(f)) => {
                cx.open_with_system(file);
                false
            }
            _ => self.act(if image { "edit" } else { "trim" }, cx),
        }
    }

    fn tick(&mut self, dev_click: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.copied = self.copied.saturating_sub(1);
        self.linked = self.linked.saturating_sub(1);
        if let Some(id) = dev_click
            && self.act(&id, cx)
        {
            return self.close(window, cx);
        }
        // The pointer left the window while gpui's hit test still calls the card hovered.
        let inside = self.inside(window);
        if inside {
            self.exited = None;
        } else if self.hovered && self.exited.is_none() {
            self.exited = Some(Instant::now());
        }
        let waits = waits(inside, self.exited, self.dragging, self.held(cx), Instant::now());
        self.drained = None;
        if let Some((_, left)) = &mut self.hide
            && !waits
        {
            *left = left.saturating_sub(TICK);
            self.drained = Some(Instant::now());
            if left.is_zero() {
                return self.close(window, cx);
            }
        }
        cx.notify();
    }

    /// The server menu is up, or the upload runs: the card must not leave before its link.
    /// gpui keeps the last pointer spot after MouseExited, so its hit test still calls the card
    /// hovered and sends no new hover when the pointer comes back: only a window that has the
    /// pointer counts, asked each time rather than stored.
    fn inside(&self, window: &Window) -> bool {
        self.hovered && has_pointer(window)
    }

    fn held(&self, cx: &App) -> bool {
        self.menu.is_some() || matches!(self.upload_status(cx), Some(Status::Uploading(_)))
    }

    fn upload_status(&self, cx: &App) -> Option<Status> {
        if let Some(remote) = &self.remote {
            return remote.status.clone();
        }
        upload::status(self.sent.as_deref()?, cx)
    }

    fn url(&self, cx: &App) -> Option<String> {
        match self.upload_status(cx) {
            Some(Status::Done(url)) if !url.is_empty() => Some(url),
            _ => None,
        }
    }

    /// "image", or "video" and "gif" for a recording.
    fn kind(&self) -> &str {
        if let Some(remote) = &self.remote {
            return &remote.kind;
        }
        self.capture.entry.as_ref().map_or("image", |e| e.kind.as_str())
    }

    fn available(&self, id: &str, cx: &App) -> bool {
        let uploading = matches!(self.upload_status(cx), Some(Status::Uploading(_)));
        (id != "trim" || self.capture.file.as_deref().is_none_or(after::trims)) && offered(id, self.kind(), keeps_file(&self.capture), self.url(cx).is_some(), uploading)
    }

    /// popUploadMenu: the servers at the pointer, in a menu of the card's own that may
    /// hang past its edge. A platform with no popups (macOS) gets them listed over the card.
    fn servers_menu(&mut self, servers: Vec<String>, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let widest = servers.iter().map(|s| text_width(window, s, FONT_M, FontWeight::NORMAL, Some(FONT_FAMILY))).fold(0., f32::max);
        let n = servers.len() as f32;
        let popup_size = size(px((widest + 2. * (MENU_PAD + ROW_PAD) + 2.).ceil()), px(n * ROW_H + (n - 1.).max(0.) * ROW_GAP + 2. * MENU_PAD + 2.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), popup_size))),
            kind: WindowKind::AnchoredPopup(PopupOptions {
                parent: window.window_handle(),
                anchor_rect: Bounds::new(at, size(px(1.), px(1.))),
                anchor: PopupAnchor::TopLeft,
                gravity: PopupGravity::BottomRight,
                constraint_adjustment: PopupConstraintAdjustment::SLIDE_X
                    | PopupConstraintAdjustment::SLIDE_Y
                    | PopupConstraintAdjustment::FLIP_X
                    | PopupConstraintAdjustment::FLIP_Y
                    | PopupConstraintAdjustment::RESIZE_Y,
                offset: point(px(0.), px(0.)),
                grab: true,
            }),
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some(unisic_shell::DESKTOP_ID.into()),
            titlebar: None,
            ..Default::default()
        };
        let card = cx.weak_entity();
        let listed = servers.clone();
        let build = move |window: &mut Window, cx: &mut App| {
            #[cfg(windows)]
            crate::through::no_frame(window);
            let own = window.window_handle();
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let _ = card.update(cx, |card, cx| {
                card.popup = Some(own);
                card.menu = Some(listed.clone());
                cx.notify();
            });
            cx.new(|cx: &mut Context<Servers>| {
                // aboutToHide -> menuClosed, however it closes: a pick, Escape, a press
                // elsewhere, or the card going.
                cx.on_release(move |this: &mut Servers, cx| {
                    let _ = this.card.update(cx, |card, cx| {
                        if card.popup == Some(own) {
                            card.popup = None;
                            card.menu = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
                Servers { card, servers: listed, focus }
            })
        };
        let open = cx.open_window(options, build);
        cx.spawn(async move |this, cx| match open.await {
            Err(_) => {
                let _ = this.update(cx, |card, cx| {
                    card.menu = Some(servers);
                    cx.notify();
                });
            }
            // The card went while its menu was opening.
            Ok(popup) if this.upgrade().is_none() => {
                let _ = popup.update(cx, |_, window, _| window.remove_window());
            }
            Ok(_) => {}
        })
        .detach();
    }

    /// A press anywhere on the card closes the menu's popup, as a press outside a menu does.
    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(popup) = self.popup.take() {
            self.menu = None;
            let _ = popup.update(cx, |_, window, _| window.remove_window());
            cx.notify();
        }
    }

    /// The Upload button, or a server of its menu: `server` None is the active one.
    fn upload(&mut self, server: Option<String>, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
        if self.remote.is_some() {
            return say(&server.map_or("upload".into(), |name| format!("upload-to:{name}")));
        }
        self.sent = Some(self.capture.key());
        after::upload(&self.capture, server, cx);
    }

    /// Runs the action `id`; true when the card closes after it.
    fn act(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if !self.available(id, cx) {
            return false;
        }
        if self.remote.is_some() {
            if let Some((_, token)) = TOKENS.iter().find(|(known, _)| *known == id) {
                say(token);
            }
            // The checkmark is the card's own; the app shows the toast.
            match id {
                "copy" => self.copied = 9,
                "link" => self.linked = 9,
                _ => {}
            }
            cx.notify();
            return false;
        }
        match id {
            "edit" => {
                after::open_in_editor(&self.capture, cx);
                return true;
            }
            "copy" if self.kind() != "image" => {
                crate::files::copy_file(self.capture.file.clone().unwrap_or_default(), cx);
                self.copied = 9;
                cx.notify();
            }
            "copy" => {
                let image = self.capture.image.clone();
                let copy = cx.background_spawn(async move { after::copy_step(&image) });
                cx.spawn(async move |this, cx| {
                    let copied = copy.await;
                    let _ = this.update(cx, |this, cx| match copied {
                        Ok(png) => {
                            after::copy_fallback(png, cx);
                            unisic_kit::feedback::show_toast(cx, tr("Copied to clipboard"), false);
                            // 900 ms of checkmark, as actionConfirmTimer.
                            this.copied = 9;
                            cx.notify();
                        }
                        Err(e) => eprintln!("unisic: {e}"),
                    });
                })
                .detach();
            }
            "folder" => {
                if self.capture.save(&self.history, cx)
                    && let Some(file) = &self.capture.file
                {
                    cx.reveal_path(file);
                }
                cx.notify();
            }
            "upload" => self.upload(None, cx),
            "qr" => {
                if let Some(url) = self.url(cx) {
                    crate::preview::show_qr(&url, cx);
                }
            }
            "ocr" => after::read_text(self.capture.image.clone(), cx),
            "link" => {
                if let Some(url) = self.url(cx) {
                    crate::files::copy_text(url, cx);
                    unisic_kit::feedback::show_toast(cx, trc("CaptureNotification", "Link copied"), false);
                    self.linked = 9;
                    cx.notify();
                }
            }
            "trim" => {
                if let (Some(trim), Some(file)) = (after::TRIM_FILE, &self.capture.file) {
                    trim(file, cx);
                }
                return true;
            }
            "delete" => return self.capture.delete(&self.history, cx),
            _ => {}
        }
        false
    }

    /// The helper holds no capture, only the file of a saved one: one that was not
    /// saved is not dragged out of it, as in the original.
    fn file_for_handover(&self) -> Option<(std::path::PathBuf, bool)> {
        if self.remote.is_some() {
            return self.capture.file.clone().filter(|f| f.exists()).map(|f| (f, true));
        }
        self.capture.handover_file()
    }

    /// The buttons in the user's order, only those that can run now (ActionRow).
    fn action_ids(&self, cx: &App) -> Vec<&'static str> {
        ordered(&self.order).into_iter().filter(|id| !self.hidden.split(',').any(|h| h == *id) && self.available(id, cx)).collect()
    }

    fn actions(&self, button: f32, icon_size: f32, gap: f32, cx: &mut Context<Self>) -> gpui::Div {
        div().flex().flex_none().gap(px(gap)).children(self.action_ids(cx).into_iter().map(|id| {
            let (glyph, name) = match id {
                "edit" => ("edit", tr("Edit")),
                "copy" => (if self.copied > 0 { "checkmark" } else { "edit-copy" }, if self.kind() == "image" { tr("Copy image") } else { tr("Copy file") }),
                "link" => (if self.linked > 0 { "checkmark" } else { "globe" }, tr("Copy link")),
                "qr" => ("view-preview", tr("Show QR code")),
                "folder" => ("folder-open", tr("Show in folder")),
                "upload" if self.can_pick => ("upload-cloud", tr("Upload (right-click to choose the server)")),
                "upload" => ("upload-cloud", tr("Upload")),
                "ocr" => ("ocr", tr("Copy text (OCR)")),
                "trim" => ("cut", trc("NotificationPopup", "Trim recording")),
                _ => ("edit-delete", tr("Delete")),
            };
            icon_button(id, glyph, icon_size, false)
                .size(px(button))
                .aria_label(name)
                .tooltip(unisic_kit::feedback::tip(name))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if this.act(id, cx) {
                        this.close(window, cx);
                    }
                }))
                // Right-click: the servers as a menu; the one picked gets the capture,
                // with no failure chain behind it.
                .when(id == "upload" && self.can_pick, |d| {
                    d.on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(|this, e: &MouseDownEvent, window, cx| this.servers_menu(upload::servers(), e.position, window, cx)),
                    )
                })
        }))
    }
}

/// What follows the pointer while the thumbnail is dragged.
struct Ghost(Arc<RenderImage>);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        img(self.0.clone()).w(px(120.)).h(px(75.)).rounded(px(6.)).object_fit(ObjectFit::Cover).opacity(0.85)
    }
}

const ACTIONS: [&str; 9] = ["edit", "copy", "link", "qr", "folder", "upload", "ocr", "trim", "delete"];

/// actionAvailable: whether `id` can run now for a capture of `kind` ("image", "video",
/// "gif"). A recording's poster is not the recording: without its file there is nothing.
fn offered(id: &str, kind: &str, file: bool, url: bool, uploading: bool) -> bool {
    let image = kind == "image";
    match id {
        "edit" => image,
        "copy" => image || file,
        "upload" => !url && !uploading && (image || file),
        "link" => url,
        "trim" => file && matches!(kind, "video" | "gif"),
        // Show in folder saves an unsaved image first.
        "folder" => image || file,
        "delete" => file,
        "qr" => url,
        "ocr" => image,
        _ => false,
    }
}

/// normalizedActionOrder: the ids `csv` names, once each, then the rest in their own order.
fn ordered(csv: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for id in csv.split(',').filter_map(|id| ACTIONS.iter().find(|a| **a == id)).chain(&ACTIONS) {
        if !out.contains(id) {
            out.push(id);
        }
    }
    out
}

impl Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (w, h) = card_size(&self.style);
        let name = self.capture.file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned());
        let sent = self.upload_status(cx);
        let uploading = matches!(sent, Some(Status::Uploading(_)));
        // StatusText's line and its colour: None is the caller's own secondary.
        let (line, line_color): (String, Option<gpui::Hsla>) = match &sent {
            Some(Status::Uploading(Some(done))) => (arg(tr("Uploading… %1%"), &[&(done * 100.).round()]), None),
            Some(Status::Uploading(None)) => (trc("NotificationPopup", "Uploading…").into(), None),
            Some(Status::Done(url)) if !url.is_empty() => (url.clone(), Some(rgb(ACCENT).into())),
            Some(Status::Failed(e)) => (arg(trc("NotificationPopup", "Upload failed: %1"), &[e]), Some(rgb(DANGER).into())),
            _ => (name.clone().unwrap_or_else(|| tr("Not saved").into()), None),
        };
        // Accessible.name of the whole card.
        let card_name = match &sent {
            Some(Status::Uploading(_)) => tr("Uploading a capture").to_string(),
            Some(Status::Done(url)) if !url.is_empty() => arg(tr("Capture uploaded: %1"), &[url]),
            Some(Status::Failed(e)) => arg(trc("NotificationPopup", "Upload failed: %1"), &[e]),
            _ => name.as_ref().map_or(trc("NotificationPopup", "Capture ready").into(), |n| arg(tr("Capture ready: %1"), &[n])),
        };
        // StatusText, elided in the middle to `width`.
        let status = |width: f32, color: gpui::Hsla, window: &mut Window| {
            div()
                .w(px(width))
                .flex_none()
                .text_size(px(FONT_S))
                .text_color(line_color.unwrap_or(color))
                .whitespace_nowrap()
                .overflow_hidden()
                .child(elide_middle(window, &line, width, FONT_S, FontWeight::NORMAL, None))
        };
        // Over the thumbnail: the picture under a button must not take its press as a click.
        let own_press = |d: gpui::Div| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let secondary: gpui::Hsla = TEXT_SECONDARY.into();
        let still = self.kind() == "image";
        let previews = unisic_kit::settings::text(cx, "clickOpens") == "preview";
        let opens = still || self.capture.file.is_some() || self.remote.is_some();
        let picture = |radius: f32| img(self.thumb.clone()).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover);
        // DragThumb: a click opens what clickOpens names, a drag past the card's edge
        // hands the file to another app.
        let drag_thumb = |cx: &mut Context<Self>| {
            let ghost = self.thumb.clone();
            let picture = unisic_kit::kit::DragPicture::default();
            let slot = picture.clone();
            let card = cx.entity();
            div()
                .id("thumb")
                .absolute()
                .inset_0()
                .when(opens, |d| d.cursor_pointer())
                .role(gpui::Role::Button)
                .aria_label(tr("Capture thumbnail"))
                .aria_description(if previews {
                    tr("Opens the floating preview. Drag it to another app to hand over the file.")
                } else {
                    tr("Drag it to another app to hand over the file.")
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.dragging = true;
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    if this.open(cx) {
                        this.close(window, cx);
                    }
                }))
                .on_drag((), move |_: &(), _, _, cx| {
                    let thumb = ghost.clone();
                    slot.load(cx, move || {
                        let size = thumb.size(0);
                        unisic_kit::kit::drag_picture(size.width.0 as u32, size.height.0 as u32, thumb.as_bytes(0)?, true)
                    });
                    cx.new(|_| Ghost(ghost.clone()))
                })
                .external_drag_payload(move |_: &(), _, cx| {
                    let card = card.read(cx);
                    if card.kind() != "image" && card.capture.file.is_none() {
                        return None;
                    }
                    let (file, _) = card.file_for_handover()?;
                    Some(picture.files(file))
                })
        };
        let glyph = unisic_kit::settings::click_glyph(cx);
        let thumb = |width: f32, radius: f32, cx: &mut Context<Self>| {
            div()
                .relative()
                .w(px(width))
                .flex_none()
                .rounded(px(radius))
                .bg(rgb(BACKGROUND))
                .overflow_hidden()
                .child(picture(radius))
                // Always there, not only under the pointer: the thumbnail is a control.
                .when(still, |d| {
                    d.child(
                        div().absolute().inset_0().rounded(px(radius)).bg(alpha(MEDIA_BASE, 0.32)).flex().items_center().justify_center().child(
                            icon(glyph, 22f32.min((if width < 40. { 36f32 } else { 100. } * 0.4).round())).text_color(rgb(MEDIA_TEXT)),
                        ),
                    )
                })
                .child(drag_thumb(cx))
        };
        let close = |size: f32, icon_size: f32, cx: &mut Context<Self>| {
            icon_button("dismiss", "close", icon_size, false)
                .size(px(size))
                .flex_none()
                .aria_label(tr("Dismiss"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close(window, cx)))
        };
        // The 1 px border takes layout space here and not in QML, so insets are one less.
        let body = match self.style.as_str() {
            "compact" => {
                let text_w = w - 16. - 76. - 8. - 20.;
                div().absolute().inset(px(7.)).flex().gap(px(8.)).child(thumb(76., RADIUS_M, cx).h_full()).child(
                    div().w(px(text_w)).flex().flex_col().justify_center().gap(px(3.)).child(status(text_w, secondary, window)).child(self.actions(28., 15., 1., cx)),
                )
            }
            "small" => {
                let actions = self.actions(24., 14., 0., cx);
                let text_w = (w - 16. - 36. - 8. - 6. - 24. * self.action_ids(cx).len() as f32 - 2. - 22.).max(0.);
                div()
                    .absolute()
                    .inset(px(7.))
                    .flex()
                    .items_center()
                    .child(thumb(36., 6., cx).h(px(36.)))
                    .child(div().w(px(8.)).flex_none())
                    .child(status(text_w, secondary, window))
                    .child(div().w(px(6.)).flex_none())
                    .child(actions)
                    .child(div().w(px(2.)).flex_none())
                    .child(close(22., 11., cx))
            }
            "minimal" => div()
                .absolute()
                .inset(px(5.))
                .flex()
                .items_center()
                // The pill itself is the action: a click opens the floating preview.
                .child(
                    div()
                        .id("pill")
                        .h_full()
                        .flex()
                        .items_center()
                        .when(opens, |d| d.cursor_pointer())
                        .role(gpui::Role::Button)
                        .aria_label(if previews { tr("Open the floating preview") } else { trc("DesktopNotifier", "Open") })
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    if this.open(cx) {
                        this.close(window, cx);
                    }
                }))
                        .child(div().ml(px(4.)).size(px(8.)).flex_none().rounded_full().bg(rgb(if uploading { DANGER } else { ACCENT })))
                        .child(div().w(px(8.)).flex_none())
                        .child(status(w - 12. - 12. - 8. - 6. - 20., secondary, window))
                        .child(div().w(px(6.)).flex_none()),
                )
                .child(close(20., 10., cx)),
            "thumbnail" => div()
                .absolute()
                .inset_0()
                .rounded(px(RADIUS_L - 1.))
                .bg(rgb(BACKGROUND))
                .overflow_hidden()
                // Placed by its insets: sized by the image's own ratio, it ran past the bottom
                // edge and the clip squared off the lower corners.
                .child(picture(RADIUS_L - 1.).absolute().inset_0())
                .child(drag_thumb(cx))
                // The picture alone until the pointer comes: the original keeps the actions up.
                .when(self.inside(window), |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(RADIUS_L - 1.))
                            .bg(alpha(MEDIA_BASE, 0.45))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(own_press(self.actions(30., 16., 1., cx))),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(26.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded_b(px(RADIUS_L - 1.))
                        .bg(alpha(MEDIA_BASE, 0.55))
                        .child(status(w - 2. - 16., rgb(MEDIA_TEXT).into(), window)),
                ),
            _ => {
                let text_w = w - 20. - 132.;
                // The kind on a recording's thumbnail: VIDEO or GIF.
                let badge = (!still).then(|| {
                    div()
                        .absolute()
                        .top(px(5.))
                        .right(px(5.))
                        .h(px(18.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(px(9.))
                        .bg(rgb(ACCENT))
                        .text_size(px(9.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT_ON_ACCENT))
                        .child(self.kind().to_uppercase())
                });
                div().absolute().inset(px(9.)).flex().gap(px(10.)).child(thumb(122., RADIUS_M, cx).h_full().children(badge)).child(
                    div()
                        .w(px(text_w))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(div().text_size(px(FONT_M)).font_weight(FontWeight::BOLD).text_color(rgb(TEXT_PRIMARY)).child(trc("NotificationPopup", "Capture ready")))
                        .child(status(text_w, secondary, window))
                        .child(self.actions(32., 16., 1., cx)),
                )
            }
        };
        let corner_close = ["casual", "compact", "thumbnail"].contains(&self.style.as_str());
        // The countdown drain, or the upload's progress while it uploads.
        let progress = match sent {
            Some(Status::Uploading(Some(done))) => Some(done),
            _ => None,
        };
        let paused = waits(self.inside(window), self.exited, self.dragging, self.held(cx), Instant::now());
        // Between ticks the bar follows the clock, a frame at a time, so it slides rather than steps.
        let since = self.drained.filter(|_| !paused).map(|t| t.elapsed().min(TICK));
        let drain = progress.or(self.hide.map(|(all, left)| left.saturating_sub(since.unwrap_or_default()).as_secs_f32() / all.as_secs_f32()));
        if progress.is_none() && since.is_some() && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        // shortcut: with no popup (macOS), the servers are listed over the card; more than fit scroll.
        let menu = self.menu.clone().filter(|_| self.popup.is_none()).map(|servers| {
            div()
                .id("servers")
                .role(gpui::Role::Menu)
                .aria_label(tr("Upload to"))
                .absolute()
                .inset_0()
                .rounded(px(RADIUS_L - 1.))
                .bg(rgb(PRIMARY))
                .p(px(4.))
                .overflow_y_scroll()
                // A press beside the rows closes it, as a click outside a menu does.
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.menu = None;
                    cx.notify();
                }))
                .children(servers.into_iter().enumerate().map(|(i, server)| {
                    let pick = server.clone();
                    div()
                        .id(("server", i))
                        .role(gpui::Role::MenuItem)
                        .h(px(26.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(RADIUS_M))
                        .cursor_pointer()
                        .text_size(px(FONT_S))
                        .text_color(rgb(TEXT_PRIMARY))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .hover_fade(|s| s.bg(alpha(ACCENT, 0.16)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.upload(Some(pick.clone()), cx);
                        }))
                        .child(server)
                }))
        });
        let card = div()
            .id("card")
            .role(gpui::Role::Alert)
            .aria_label(card_name)
            .relative()
            .w(px(w))
            .h(px(h))
            .rounded(px(RADIUS_L))
            .bg(linear_gradient(180., linear_color_stop(lighter(PRIMARY, 1.22), 0.), linear_color_stop(rgb(PRIMARY), 1.)))
            .border_1()
            .border_color(DIVIDER)
            .shadow(drop_shadow(SHADOW, 4., 14.))
            .line_height(gpui::relative(1.36))
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.close_menu(cx)))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hovered = *hovered;
                this.exited = (!*hovered).then(Instant::now);
                cx.notify();
            }))
            .child(body)
            .when(corner_close, |d| d.child(own_press(div().absolute().top(px(3.)).right(px(3.))).child(close(24., 12., cx))))
            .children(drain.map(|drain| {
                // The bottom border of a card-shaped layer, over the card's own border: it runs
                // along the edge and bends with both corners. A clip cut to the drain's width
                // shortens it, so its shape never changes.
                div().absolute().top(px(-1.)).bottom(px(-1.)).left(px(-1.)).w(px(w * drain)).overflow_hidden().child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(w))
                        .rounded_b(px(RADIUS_L))
                        .border_b(px(3.))
                        .border_color(alpha(ACCENT, if paused { 0.9 } else { 0.5 })),
                )
            }))
            .children(menu);
        // The drag out leaves the window: its end comes as the platform's FileDropEvent::Ended.
        let release = self.dragging.then(|| {
            let card = cx.weak_entity();
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let up = card.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = up.update(cx, |this, _| this.dragging = false);
                        }
                    });
                    window.on_mouse_event(move |e: &FileDropEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && matches!(e, FileDropEvent::Ended) {
                            let _ = card.update(cx, |this, _| this.dragging = false);
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        div().size_full().p(px(PAD)).font_family(FONT_FAMILY).child(card).children(release)
    }
}

/// The menu's rows, as the app's other menus: History's tile menu.
const MENU_PAD: f32 = 5.;
const ROW_PAD: f32 = 10.;
const ROW_H: f32 = 36.;
const ROW_GAP: f32 = 2.;

/// The servers' menu in its popup window: a pick uploads the capture there.
struct Servers {
    card: WeakEntity<Card>,
    servers: Vec<String>,
    focus: FocusHandle,
}

impl Render for Servers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("servers")
            .role(gpui::Role::Menu)
            .aria_label(tr("Upload to"))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, e: &KeyDownEvent, window, _| {
                if e.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .size_full()
            .overflow_y_scroll()
            .p(px(MENU_PAD))
            .flex()
            .flex_col()
            .gap(px(ROW_GAP))
            .rounded(px(RADIUS_M))
            .bg(rgb(SURFACE_HI))
            .border_1()
            .border_color(DIVIDER)
            .font_family(FONT_FAMILY)
            .line_height(relative(1.36))
            .children(self.servers.iter().enumerate().map(|(i, server)| {
                let pick = server.clone();
                div()
                    .id(("server", i))
                    .role(gpui::Role::MenuItem)
                    .aria_label(server.clone())
                    .flex_none()
                    .h(px(ROW_H))
                    .px(px(ROW_PAD))
                    .flex()
                    .items_center()
                    .rounded(px(RADIUS_S))
                    .cursor_pointer()
                    .text_size(px(FONT_M))
                    .text_color(rgb(TEXT_PRIMARY))
                    .whitespace_nowrap()
                    .hover_fade(|s| s.bg(rgb(TERTIARY)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let server = pick.clone();
                        let _ = this.card.update(cx, |card, cx| card.upload(Some(server), cx));
                        window.remove_window();
                    }))
                    .child(server.clone())
            }))
    }
}

/// NotificationPopup.autoHidePaused: the pointer on the card or gone for less than
/// GRACE, the thumbnail held or dragged out, or the card `held` (Card::held).
/// On macOS gpui answers whether the window is active, which the card never is.
fn has_pointer(window: &Window) -> bool {
    cfg!(target_os = "macos") || window.is_window_hovered()
}

fn waits(hovered: bool, exited: Option<Instant>, dragging: bool, held: bool, now: Instant) -> bool {
    hovered || dragging || held || exited.is_some_and(|t| now.duration_since(t) < GRACE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(style: &str, cx: &mut gpui::Context<Card>) -> Card {
        let history = cx.new(|_| Vec::new());
        let thumb = Arc::new(RenderImage::new([Frame::new((*dev_image()).clone())]));
        let capture = Capture { image: dev_image(), file: None, entry: None, name: String::new() };
        Card {
            capture,
            history,
            thumb,
            style: style.into(),
            hidden: String::new(),
            order: String::new(),
            hide: Some((Duration::from_secs(6), Duration::from_secs(6))),
            hovered: false,
            exited: None,
            drained: None,
            dragging: false,
            copied: 0,
            linked: 0,
            sent: None,
            menu: None,
            popup: None,
            can_pick: true,
            remote: None,
        }
    }

    // The X lies on the picture, whose own click opens the editor.
    #[gpui::test]
    fn the_x_over_the_thumbnail_closes_the_card_and_opens_nothing(cx: &mut gpui::TestAppContext) {
        let (card, cx) = cx.add_window_view(|_, cx| card("thumbnail", cx));
        cx.run_until_parked();
        let at = point(px(PAD + card_size("thumbnail").0 - 16.), px(PAD + 16.));
        cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
        cx.simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::none());
        assert!(!card.read_with(cx, |card, _| card.dragging), "the picture took the press");
        cx.simulate_mouse_up(at, MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(cx.cx.update(|cx| cx.windows().len()), 0);
    }

    #[gpui::test]
    fn the_servers_menu_is_a_popup_of_the_card_that_holds_the_countdown_until_it_closes(cx: &mut gpui::TestAppContext) {
        let (card, cx) = cx.add_window_view(|_, cx| card("casual", cx));
        cx.run_until_parked();
        let open = |cx: &mut gpui::VisualTestContext| {
            card.update_in(cx, |card, window, cx| card.servers_menu(vec!["Imgur".into(), "Mine".into()], point(px(300.), px(60.)), window, cx));
            cx.run_until_parked();
            let popup = card.read_with(cx, |card, _| card.popup).expect("the menu is a popup window");
            assert!(popup.downcast::<Servers>().is_some());
            assert_eq!(card.read_with(cx, |card, _| card.menu.clone()), Some(vec!["Imgur".to_string(), "Mine".to_string()]));
            assert_eq!(cx.update(|_, cx| cx.windows().len()), 2);
            popup
        };
        let closed = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            assert_eq!(card.read_with(cx, |card, _| (card.popup, card.menu.clone())), (None, None));
        };
        // A press on the card closes the menu, as a press outside a menu does.
        open(cx);
        cx.simulate_mouse_down(point(px(PAD + 200.), px(PAD + 20.)), MouseButton::Right, gpui::Modifiers::none());
        closed(cx);
        assert_eq!(cx.update(|_, cx| cx.windows().len()), 1);
        // Dismissed by the compositor: a click in another program, or Escape.
        let popup = open(cx);
        let _ = cx.update(|_, cx| popup.update(cx, |_, window, _| window.remove_window()));
        closed(cx);
        // The card going takes its menu with it.
        open(cx);
        card.update_in(cx, |card, window, cx| card.close(window, cx));
        cx.run_until_parked();
        assert_eq!(cx.cx.update(|cx| cx.windows().len()), 0);
    }

    #[gpui::test]
    fn the_countdown_holds_while_the_upload_runs(cx: &mut gpui::TestAppContext) {
        let history = cx.new(|_| Vec::new());
        let thumb = Arc::new(RenderImage::new([Frame::new((*dev_image()).clone())]));
        let file = std::path::PathBuf::from("/nonexistent/unisic card hold test.png");
        let capture = Capture { image: dev_image(), file: Some(file.clone()), entry: None, name: String::new() };
        let (card, cx) = cx.add_window_view(|_, _| Card {
            capture,
            history,
            thumb,
            style: "casual".into(),
            hidden: String::new(),
            order: String::new(),
            hide: Some((TICK * 3, TICK * 3)),
            hovered: false,
            exited: None,
            drained: None,
            dragging: false,
            copied: 0,
            linked: 0,
            sent: Some(file.clone()),
            menu: None,
            popup: None,
            can_pick: false,
            remote: None,
        });
        let ticks = |n, cx: &mut gpui::VisualTestContext| {
            for _ in 0..n {
                if cx.cx.update(|cx| cx.windows().is_empty()) {
                    break;
                }
                card.update_in(cx, |card, window, cx| card.tick(None, window, cx));
                cx.run_until_parked();
            }
        };
        cx.update(|_, cx| upload::set_status(&file, Status::Uploading(None), cx));
        ticks(10, cx);
        assert_eq!(cx.update(|_, cx| cx.windows().len()), 1, "closed mid-upload");
        cx.update(|_, cx| upload::set_status(&file, Status::Done("https://example.invalid/x".into()), cx));
        ticks(3, cx);
        assert_eq!(cx.cx.update(|cx| cx.windows().len()), 0, "the countdown runs again once the link is there");
    }

    #[test]
    fn the_state_line_carries_the_upload_and_the_file() {
        let file = std::path::Path::new("/tmp/a|b.png");
        for status in [None, Some(Status::Uploading(None)), Some(Status::Uploading(Some(0.5))), Some(Status::Done("https://x.test/a|b%20c".into())), Some(Status::Failed("no route\n100% lost".into()))] {
            let line = state_line(status.as_ref(), Some(file));
            assert!(!line.contains('\n'), "{line}");
            assert_eq!(parse_state(&line), Some((status, Some(file.to_path_buf()))), "{line}");
        }
        assert_eq!(state_line(Some(&Status::Done("https://x.test/a".into())), None), "state:0|https://x.test/a||");
        assert_eq!(parse_state("state:0|||"), Some((None, None)));
        assert_eq!(parse_state("state:0|"), None);
        assert_eq!(parse_state("close"), None);
    }

    #[test]
    fn every_action_has_a_token_of_its_own() {
        assert_eq!(TOKENS.map(|(id, _)| id), ACTIONS);
        let mut tokens = TOKENS.map(|(_, token)| token).to_vec();
        tokens.sort();
        tokens.dedup();
        assert_eq!(tokens.len(), ACTIONS.len());
    }

    #[test]
    fn the_drag_payload_check_passes_and_leaves_nothing_behind() {
        assert_eq!(drag_payload_check(), "PASS");
        assert!(!std::env::temp_dir().join(format!("unisic drag test {}.png", std::process::id())).exists());
    }

    #[test]
    fn action_order_takes_known_ids_once_and_appends_the_rest() {
        assert_eq!(ordered(""), ACTIONS);
        assert_eq!(ordered("delete,nope,copy,delete"), ["delete", "copy", "edit", "link", "qr", "folder", "upload", "ocr", "trim"]);
    }

    #[test]
    fn the_countdown_waits_a_moment_after_the_pointer_leaves_and_through_a_drag() {
        let now = Instant::now();
        let ago = |ms| Some(now - Duration::from_millis(ms));
        assert!(waits(false, ago(100), false, false, now));
        assert!(!waits(false, ago(150), false, false, now));
        assert!(!waits(false, None, false, false, now));
        assert!(waits(false, None, true, false, now) && waits(false, None, false, true, now) && waits(true, None, false, false, now));
    }

    #[test]
    fn the_margin_is_kept_outside_the_gutter_and_centres_are_centred() {
        let screen = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
        let window = size(px(400.), px(200.));
        assert_eq!(origin("top-left", 8., screen, window), point(px(8.), px(8.)));
        assert_eq!(origin("bottom-right", 8., screen, window), point(px(1512.), px(872.)));
        assert_eq!(origin("top-center", 8., screen, window), point(px(760.), px(8.)));
        assert_eq!(origin("bottom-center", 0., screen, window), point(px(760.), px(880.)));
    }

    #[test]
    fn a_recording_offers_its_file_and_trim_and_never_the_editor() {
        let shown = |kind, file, url, uploading| ACTIONS.into_iter().filter(|id| offered(id, kind, file, url, uploading)).collect::<Vec<_>>();
        assert_eq!(shown("video", true, false, false), ["copy", "folder", "upload", "trim", "delete"]);
        assert_eq!(shown("gif", true, true, false), ["copy", "link", "qr", "folder", "trim", "delete"]);
        // Moved to the trash after its upload: only the link is left.
        assert_eq!(shown("video", false, true, false), ["link", "qr"]);
        assert_eq!(shown("image", false, false, false), ["edit", "copy", "folder", "upload", "ocr"]);
        assert_eq!(shown("image", true, false, true), ["edit", "copy", "folder", "ocr", "delete"]);
    }
}
