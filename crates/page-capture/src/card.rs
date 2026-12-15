// The card that reports a finished capture, after unisic/qml/NotificationPopup.qml and
// src/notify: a layer-shell surface in a screen corner that never takes the keyboard,
// with the capture's thumbnail and what can be done with it next.
//
// Kept from the original: the five layouts, the corner and margin, the order and the
// hiding of actions, the auto-hide that waits while the pointer is on the card, the
// floating preview on a thumbnail click, the drag of the file out, and the upload with
// its progress, its link and the choice of a server, the QR code and OCR, and for a
// recording its kind badge, Copy file and Trim.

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
use unisic_kit::{kit::*, theme::*};

/// NotifCard::kPad: a clear gutter around the card so its shadow is not cut off.
const PAD: f32 = 16.;
const TICK: Duration = Duration::from_millis(100);
/// hoverExitTimer: a pointer that only grazes the edge does not restart the countdown.
const GRACE: Duration = Duration::from_millis(140);

/// UNISIC_GPUI_CARD=window puts the card in an ordinary window, which a window shot
/// can take; UNISIC_GPUI_CARD=<action> (edit, copy, folder, upload or delete) clicks
/// that button half a second after the card is up.
const DEV_CARD: &str = "UNISIC_GPUI_CARD";

/// The card on screen: one at a time, a new capture replaces it.
#[derive(Default)]
struct Shown(Option<AnyWindowHandle>);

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
    hovered: bool,
    /// When the pointer left the card.
    exited: Option<Instant>,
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

/// Closes the card, if one is up. Not from inside the card: it closes itself.
pub fn dismiss(cx: &mut App) {
    if let Some(window) = cx.default_global::<Shown>().0.take().and_then(|w| w.downcast::<Card>()) {
        let _ = window.update(cx, |card, window, cx| card.close(window, cx));
    }
}

/// The action order of the card on screen, None while none is up.
pub fn shown_order(cx: &App) -> Option<String> {
    let window = cx.try_global::<Shown>()?.0?.downcast::<Card>()?;
    window.read(cx).ok().map(|card| card.order.clone())
}

/// Shows the card for `capture`, in place of the one before it.
pub fn show(capture: Capture, history: Entity<Vec<Entry>>, options: &Options, cx: &mut App) {
    dismiss(cx);
    let (style, hidden, order) = (options.popup_style.clone(), options.popup_hidden_actions.clone(), options.popup_action_order.clone());
    let (w, h) = card_size(&style);
    let window_size = size(px(w + 2. * PAD), px(h + 2. * PAD));
    // Twice the thumbnail box, so it stays sharp on a 2x screen.
    let mut small = imageops::thumbnail(&*capture.image, 244.min(capture.image.width()), 264.min(capture.image.height()));
    small.pixels_mut().for_each(|p| p.0.swap(0, 2));
    let thumb = Arc::new(RenderImage::new([Frame::new(small)]));
    let hide = (options.popup_secs > 0).then(|| Duration::from_secs(options.popup_secs.into())).map(|d| (d, d));
    let dev = std::env::var(DEV_CARD).ok();
    // "Upload to the server" has sent the capture already: the card follows that one.
    let sent = Some(capture.key()).filter(|key| upload::status(key, cx).is_some());
    let can_pick = upload::servers().len() > 1;
    let native = (capture.clone(), history.clone(), options.clone());
    let build = move |window: &mut Window, cx: &mut App| {
        // Only the card takes the pointer; the gutter lets clicks through.
        window.set_input_region(Some(&[Bounds::new(point(px(PAD), px(PAD)), size(px(w), px(h)))]));
        cx.new(|cx: &mut Context<Card>| {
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
            Card { capture, history, thumb, style, hidden, order, hide, hovered: false, exited: None, dragging: false, copied: 0, linked: 0, sent, menu: None, popup: None, can_pick }
        })
    };
    // CardSurface_win.cpp: the pointer's screen, and its work area so the taskbar stays
    // clear. gpui's pop-up is the tool window kept on top and shown without activation.
    #[cfg(windows)]
    let display = unisic_capture::pointer_display().and_then(|id| cx.find_display(gpui::DisplayId::new(id)));
    #[cfg(not(windows))]
    let display = None::<std::rc::Rc<dyn gpui::PlatformDisplay>>;
    let display_id = display.as_ref().map(|d| d.id());
    let options_for = |kind, origin| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, window_size))),
        display_id,
        kind,
        focus: false,
        show: true,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("app.unisic.UnisicGpui".into()),
        titlebar: None,
        ..Default::default()
    };
    let position = options.popup_position.as_str();
    let edge = options.popup_margin as f32;
    let plain = std::env::var(DEV_CARD).is_ok_and(|v| v == "window");
    let layer = cfg!(target_os = "linux") && cx.compositor_name() == "Wayland" && !plain;
    // shortcut: without layer shell, a pop-up window in the corner of the first screen,
    // which Windows and X11 place as asked and a Wayland compositor places where it
    // likes; a host of its own for GNOME (the original runs an X11 helper there) when
    // someone needs the card on it.
    let screen = display.map(|d| d.visible_bounds()).or_else(|| cx.primary_display().map(|d| d.bounds())).unwrap_or_default();
    let at = origin(position, edge, screen, window_size);
    let fallback = options_for(if plain { WindowKind::Normal } else { WindowKind::PopUp }, at);
    #[cfg(target_os = "linux")]
    let layered = {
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
    let layered = options_for(WindowKind::PopUp, at);
    cx.spawn(async move |cx| {
        let mut opened = Err(None);
        if layer {
            opened = cx.update(|cx| cx.open_window(layered, build.clone())).await.map_err(Some);
        }
        if let Err(e) = &opened {
            if let Some(e) = e {
                eprintln!("unisic-gpui: no layer shell for the capture card ({e}), it opens as a window");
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
            Err(e) => eprintln!("unisic-gpui: the capture card: {}", e.map(|e| e.to_string()).unwrap_or_default()),
        }
    })
    .detach();
}

/// The capture as the desktop's own notification (DesktopNotifier), when the card is
/// off or has nowhere to go: Open, Copy, Upload and Delete, and a click on it opens.
pub fn notify(mut capture: Capture, history: Entity<Vec<Entry>>, options: &Options, cx: &mut App) {
    dismiss(cx);
    let thumb = thumb_file(&capture);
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
                cx.open_with_system(file);
            }
        }
        "copy" => {
            let image = capture.image.clone();
            let copy = cx.background_spawn(async move { after::copy_step(&image) });
            cx.spawn(async move |cx| match copy.await {
                Ok(png) => cx.update(|cx| {
                    after::copy_fallback(png, cx);
                    unisic_kit::feedback::show_toast(cx, "Copied to clipboard", false);
                }),
                Err(e) => eprintln!("unisic-gpui: {e}"),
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
        "notification" if !notifications => toast("Dev: ALL notifications are disabled in Settings (Preferences → Show notifications)", true, cx),
        "notification" => {
            if !options.popup {
                toast("Dev: stylized cards are off - falling back to a native desktop notification", false, cx);
            }
            let inhibited = cx.background_spawn(async { unisic_shell::notify::inhibited() });
            cx.spawn(async move |cx| {
                let inhibited = inhibited.await;
                cx.update(|cx| {
                    let muted = inhibited && unisic_kit::settings::flag(cx, "muteOnFullscreen");
                    if muted {
                        toast("Dev: cards are currently muted (fullscreen / Do Not Disturb inhibition is active)", true, cx);
                    }
                    match after::shown_as(true, options.popup, muted) {
                        Some(true) => show(capture, history, &options, cx),
                        Some(false) => notify(capture, history, &options, cx),
                        None => {}
                    }
                })
            })
            .detach();
        }
        "preview" | "order" if !(options.popup && notifications) => {
            toast("Dev: card preview needs the stylized card enabled (Preferences → Show notifications / capture card)", true, cx);
        }
        "preview" | "order" => {
            let secs = if what == "order" {
                options.popup_action_order = "folder,upload,copy,edit,link,qr,ocr,trim,delete".into();
                options.popup_hidden_actions.clear();
                options.popup_secs = 6;
                6
            } else {
                toast("Dev: card preview - withdrawing in 3 s", false, cx);
                3
            };
            show(capture, history, &options, cx);
            // hideCapturePopupPreview: only this card, not a capture's that came since.
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(secs)).await;
                cx.update(|cx| {
                    let shown = cx.default_global::<Shown>().0.and_then(|w| w.downcast::<Card>());
                    if shown.is_some_and(|w| w.read(cx).is_ok_and(|card| Arc::ptr_eq(&card.capture.image, &image))) {
                        dismiss(cx);
                    }
                })
            })
            .detach();
        }
        "drag" => {
            let ok = drag_payload_check();
            toast(&format!("Dev: notification drag payload: {ok}"), !ok.starts_with("PASS"), cx);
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
    let dir = dirs::cache_dir()?.join("unisic-gpui");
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
    }

    fn tick(&mut self, dev_click: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.copied = self.copied.saturating_sub(1);
        self.linked = self.linked.saturating_sub(1);
        if let Some(id) = dev_click {
            self.act(&id, window, cx);
        }
        let waits = waits(self.hovered, self.exited, self.dragging, self.menu.is_some(), Instant::now());
        if let Some((_, left)) = &mut self.hide
            && !waits
        {
            *left = left.saturating_sub(TICK);
            if left.is_zero() {
                return self.close(window, cx);
            }
        }
        cx.notify();
    }

    fn upload_status(&self, cx: &App) -> Option<Status> {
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
        self.capture.entry.as_ref().map_or("image", |e| e.kind.as_str())
    }

    fn available(&self, id: &str, cx: &App) -> bool {
        let uploading = matches!(self.upload_status(cx), Some(Status::Uploading(_)));
        offered(id, self.kind(), keeps_file(&self.capture), self.url(cx).is_some(), uploading)
    }

    /// popUploadMenu: the servers at the pointer, in a menu of the card's own that may
    /// hang past its edge. A platform with no popups (X11) gets them listed over the card.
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
            app_id: Some("app.unisic.UnisicGpui".into()),
            titlebar: None,
            ..Default::default()
        };
        let card = cx.weak_entity();
        let listed = servers.clone();
        let build = move |window: &mut Window, cx: &mut App| {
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
        self.sent = Some(self.capture.key());
        after::upload(&self.capture, server, cx);
        cx.notify();
    }

    fn act(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.available(id, cx) {
            return;
        }
        match id {
            "edit" => {
                after::open_in_editor(&self.capture, cx);
                self.close(window, cx);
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
                            unisic_kit::feedback::show_toast(cx, "Copied to clipboard", false);
                            // 900 ms of checkmark, as actionConfirmTimer.
                            this.copied = 9;
                            cx.notify();
                        }
                        Err(e) => eprintln!("unisic-gpui: {e}"),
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
                    unisic_kit::feedback::show_toast(cx, "Link copied", false);
                    self.linked = 9;
                    cx.notify();
                }
            }
            "trim" => {
                if let (Some(trim), Some(file)) = (after::TRIM_FILE, &self.capture.file) {
                    trim(file, cx);
                }
                self.close(window, cx);
            }
            "delete" => {
                if self.capture.delete(&self.history, cx) {
                    self.close(window, cx);
                }
            }
            _ => {}
        }
    }

    fn file_for_handover(&self) -> Option<(std::path::PathBuf, bool)> {
        self.capture.handover_file()
    }

    /// The buttons in the user's order, only those that can run now (ActionRow).
    fn action_ids(&self, cx: &App) -> Vec<&'static str> {
        ordered(&self.order).into_iter().filter(|id| !self.hidden.split(',').any(|h| h == *id) && self.available(id, cx)).collect()
    }

    fn actions(&self, button: f32, icon_size: f32, gap: f32, cx: &mut Context<Self>) -> gpui::Div {
        div().flex().flex_none().gap(px(gap)).children(self.action_ids(cx).into_iter().map(|id| {
            let (glyph, name) = match id {
                "edit" => ("edit", "Edit"),
                "copy" => (if self.copied > 0 { "checkmark" } else { "edit-copy" }, if self.kind() == "image" { "Copy image" } else { "Copy file" }),
                "link" => (if self.linked > 0 { "checkmark" } else { "globe" }, "Copy link"),
                "qr" => ("view-preview", "Show QR code"),
                "folder" => ("folder-open", "Show in folder"),
                "upload" if self.can_pick => ("upload-cloud", "Upload (right-click to choose the server)"),
                "upload" => ("upload-cloud", "Upload"),
                "ocr" => ("ocr", "Copy text (OCR)"),
                "trim" => ("cut", "Trim recording"),
                _ => ("edit-delete", "Delete"),
            };
            icon_button(id, glyph, icon_size, false)
                .size(px(button))
                .aria_label(name)
                .tooltip(unisic_kit::feedback::tip(name))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.act(id, window, cx)))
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
            Some(Status::Uploading(Some(done))) => (format!("Uploading… {}%", (done * 100.).round()), None),
            Some(Status::Uploading(None)) => ("Uploading…".into(), None),
            Some(Status::Done(url)) if !url.is_empty() => (url.clone(), Some(rgb(ACCENT).into())),
            Some(Status::Failed(e)) => (format!("Upload failed: {e}"), Some(rgb(DANGER).into())),
            _ => (name.clone().unwrap_or_else(|| "Not saved".into()), None),
        };
        // Accessible.name of the whole card.
        let card_name = match &sent {
            Some(Status::Uploading(_)) => "Uploading a capture".to_string(),
            Some(Status::Done(url)) if !url.is_empty() => format!("Capture uploaded: {url}"),
            Some(Status::Failed(e)) => format!("Upload failed: {e}"),
            _ => name.as_ref().map_or("Capture ready".into(), |n| format!("Capture ready: {n}")),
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
        let secondary: gpui::Hsla = TEXT_SECONDARY.into();
        // A recording has no floating preview: its thumbnail only drags the file out.
        let still = self.kind() == "image";
        let picture = |radius: f32| img(self.thumb.clone()).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover);
        // DragThumb: a click opens the floating preview, a drag past the card's edge
        // hands the file to another app.
        let drag_thumb = |cx: &mut Context<Self>| {
            let ghost = self.thumb.clone();
            let card = cx.entity();
            div()
                .id("thumb")
                .absolute()
                .inset_0()
                .when(still || self.capture.file.is_some(), |d| d.cursor_pointer())
                .role(gpui::Role::Button)
                .aria_label("Capture thumbnail")
                .aria_description(if still {
                    "Opens the floating preview. Drag it to another app to hand over the file."
                } else {
                    "Drag it to another app to hand over the file."
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.dragging = true;
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !still {
                        return;
                    }
                    if let Some((file, own)) = this.file_for_handover() {
                        crate::preview::open_with(&file, own, cx);
                    }
                }))
                .on_drag((), move |_: &(), _, _, cx| cx.new(|_| Ghost(ghost.clone())))
                .external_drag_payload(move |_: &(), _, cx| {
                    let card = card.read(cx);
                    if card.kind() != "image" && card.capture.file.is_none() {
                        return None;
                    }
                    let (file, _) = card.file_for_handover()?;
                    Some(gpui::ExternalDragPayload::Files(gpui::FileDragPaths::new([(file, false)])))
                })
        };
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
                            icon("fullscreen", 22f32.min((if width < 40. { 36f32 } else { 100. } * 0.4).round())).text_color(rgb(MEDIA_TEXT)),
                        ),
                    )
                })
                .child(drag_thumb(cx))
        };
        let close = |size: f32, icon_size: f32, cx: &mut Context<Self>| {
            icon_button("dismiss", "close", icon_size, false)
                .size(px(size))
                .flex_none()
                .aria_label("Dismiss")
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
                        .when(still, |d| d.cursor_pointer())
                        .role(gpui::Role::Button)
                        .aria_label("Open the floating preview")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if !still {
                                return;
                            }
                            if let Some((file, own)) = this.file_for_handover() {
                                crate::preview::open_with(&file, own, cx);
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
                .child(picture(RADIUS_L - 1.))
                .child(drag_thumb(cx))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(RADIUS_L - 1.))
                        .bg(alpha(MEDIA_BASE, if self.hovered { 0.45 } else { 0.36 }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.actions(30., 16., 1., cx)),
                )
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
                        .child(div().text_size(px(FONT_M)).font_weight(FontWeight::BOLD).text_color(rgb(TEXT_PRIMARY)).child("Capture ready"))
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
        let paused = waits(self.hovered, self.exited, self.dragging, self.menu.is_some(), Instant::now()) || progress.is_some();
        let drain = progress.or(self.hide.map(|(all, left)| left.as_secs_f32() / all.as_secs_f32()));
        // shortcut: with no popup (X11), the servers are listed over the card; more than fit scroll.
        let menu = self.menu.clone().filter(|_| self.popup.is_none()).map(|servers| {
            div()
                .id("servers")
                .role(gpui::Role::Menu)
                .aria_label("Upload to")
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
            .when(corner_close, |d| d.child(div().absolute().top(px(3.)).right(px(3.)).child(close(24., 12., cx))))
            .children(drain.map(|drain| {
                div()
                    .absolute()
                    .bottom(px(2.))
                    .left(px(7.))
                    .h(px(2.))
                    .w(px((w - 16.) * drain))
                    .rounded(px(1.))
                    .bg(alpha(ACCENT, if paused { 0.9 } else { 0.5 }))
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
            .aria_label("Upload to")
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
/// GRACE, the thumbnail held or dragged out, or the server menu up.
fn waits(hovered: bool, exited: Option<Instant>, dragging: bool, menu: bool, now: Instant) -> bool {
    hovered || dragging || menu || exited.is_some_and(|t| now.duration_since(t) < GRACE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn the_servers_menu_is_a_popup_of_the_card_that_holds_the_countdown_until_it_closes(cx: &mut gpui::TestAppContext) {
        let history = cx.new(|_| Vec::new());
        let thumb = Arc::new(RenderImage::new([Frame::new((*dev_image()).clone())]));
        let capture = Capture { image: dev_image(), file: None, entry: None, name: String::new() };
        let (card, cx) = cx.add_window_view(|_, _| Card {
            capture,
            history,
            thumb,
            style: "casual".into(),
            hidden: String::new(),
            order: String::new(),
            hide: Some((Duration::from_secs(6), Duration::from_secs(6))),
            hovered: false,
            exited: None,
            dragging: false,
            copied: 0,
            linked: 0,
            sent: None,
            menu: None,
            popup: None,
            can_pick: true,
        });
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
