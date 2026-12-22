// The floating preview, after unisic/qml/PreviewWindow.qml and src/PreviewController.cpp:
// one capture on a card with a bar to move it by, the actions that make sense for a file,
// and an opacity slider.
//
// Where the compositor has layer shell the window is a surface over the whole screen
// under the pointer, on the overlay layer while pinned (above fullscreen windows) and the
// top layer when not, and the card moves and resizes inside it with only the card taking
// the pointer. Elsewhere the card is an ordinary window that KWin is asked to keep above.

use crate::{after, files};
use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, DispatchPhase, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, Pixels, Point, ResizeEdge, Size, Task, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowHandle, WindowKind, WindowOptions, canvas, div, img, point, prelude::*, px, size,
};
use std::path::{Path, PathBuf};
use unisic_i18n::{arg, tr};
use unisic_kit::{
    feedback::{show_toast, tip},
    kit::*,
    theme::*,
};

const TITLE: &str = "Unisic Preview";
const BAR: f32 = 40.;
/// With a file behind it the bar carries five more buttons.
const MIN_W: f32 = 380.;
const MIN_W_BARE: f32 = 280.;
const MIN_H: f32 = 160.;
const OPACITY: (f32, f32) = (0.2, 1.0);

/// What a preview window shows, carried over when the card moves to a new surface.
#[derive(Clone)]
struct State {
    file: PathBuf,
    /// False for a picture with no file of its own behind it (the capture card's).
    actions: bool,
    opacity: f32,
    pinned: bool,
    /// The file is a scratch copy made for this window (openPreview's), gone with it.
    temp: bool,
    /// None when the card is the window.
    layer: Option<Layered>,
}

/// The card inside a layer surface that covers one screen.
#[derive(Clone)]
struct Layered {
    /// Every screen by connector name and logical [x, y, width, height].
    screens: Vec<(String, [i32; 4])>,
    /// The one this surface covers.
    screen: usize,
    card: Bounds<Pixels>,
    min_w: f32,
    /// The picture's width over its height, which the grip keeps.
    aspect: f32,
    /// Where in the card the bar was taken while it is carried.
    grab: Option<Point<Pixels>>,
    /// The grip's press: the pointer's x and the card's width then.
    resize: Option<(Pixels, Pixels)>,
    /// The surface on the next screen is on its way.
    hopping: bool,
    /// The input region last given to the compositor.
    region: Option<Bounds<Pixels>>,
}

struct Preview {
    s: State,
    /// Where the bar was pressed; a move starts 6 px from there.
    press: Option<Point<Pixels>>,
    /// The opacity slider's, the one stop Tab reaches.
    focus: FocusHandle,
    keys: FocusHandle,
}

impl Drop for Preview {
    fn drop(&mut self) {
        if self.s.temp {
            let _ = std::fs::remove_file(&self.s.file);
        }
    }
}

/// cardW and cardH: the picture at its own size, or shrunk to 70% of the screen, under the bar.
fn card_size(image: (u32, u32), screen: (f32, f32), min_w: f32) -> (f32, f32) {
    let (w, h) = (image.0.max(1) as f32, image.1.max(1) as f32);
    let fit = 1f32.min(screen.0 * 0.7 / w).min((screen.1 * 0.7 - BAR) / h);
    (min_w.max((w * fit).round()), (h * fit).round() + BAR)
}

/// The card's first place on a layer surface: 64 px in from the top right, as far as it fits.
fn first_place(card: (f32, f32), screen: (f32, f32)) -> Bounds<Pixels> {
    let (w, h) = (card.0.min(screen.0), card.1.min(screen.1));
    Bounds::new(point(px((screen.0 - w - 64.).max(0.)), px(64f32.min((screen.1 - h).max(0.)))), size(px(w), px(h)))
}

/// `card` moved to `origin`, kept on a surface of size `screen`.
fn clamp_card(card: Bounds<Pixels>, origin: Point<Pixels>, screen: Size<Pixels>) -> Bounds<Pixels> {
    let max = point((screen.width - card.size.width).max(px(0.)), (screen.height - card.size.height).max(px(0.)));
    Bounds::new(point(origin.x.clamp(px(0.), max.x), origin.y.clamp(px(0.), max.y)), card.size)
}

/// The size the grip gives a card of `width`: the picture's shape kept, the card on the screen.
fn grip_size(width: f32, card: Point<Pixels>, screen: Size<Pixels>, min_w: f32, aspect: f32) -> Size<Pixels> {
    let max_w = f32::from(screen.width - card.x);
    let max_from_h = ((f32::from(screen.height - card.y) - BAR) * aspect).round();
    let w = min_w.max(width.round().min(max_w).min(max_from_h));
    size(px(w), px(BAR + (w / aspect).round()))
}

/// The screen holding a point of the desktop's logical layout.
fn screen_at(at: Point<Pixels>, screens: &[(String, [i32; 4])]) -> Option<usize> {
    let (x, y) = (f32::from(at.x), f32::from(at.y));
    screens.iter().position(|(_, [sx, sy, w, h])| x >= *sx as f32 && y >= *sy as f32 && x < (sx + w) as f32 && y < (sy + h) as f32)
}

/// USlider's keys at a step of 0.01: ten steps for Page Up and Down, the ends for Home and End.
fn opacity_key(opacity: f32, key: &str) -> Option<f32> {
    let to = match key {
        "left" | "down" => opacity - 0.01,
        "right" | "up" => opacity + 0.01,
        "pageup" => opacity + 0.1,
        "pagedown" => opacity - 0.1,
        "home" => OPACITY.0,
        "end" => OPACITY.1,
        _ => return None,
    };
    Some((to.clamp(OPACITY.0, OPACITY.1) * 100.).round() / 100.)
}

/// App.previewFromHistory: `file` in a floating preview of its own.
pub fn open(file: &Path, cx: &mut App) {
    open_with(file, true, cx)
}

/// `actions` false leaves the bar with the pin, the slider and Close: for a picture
/// shown from a scratch file, which Edit or Show in folder must not be offered for.
pub fn open_with(file: &Path, actions: bool, cx: &mut App) {
    open_preview(file, actions, false, cx)
}

/// App.showQr: the code of `text` in a preview of its own, or an error toast that says why not.
pub fn show_qr(text: &str, cx: &mut App) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let file = std::env::temp_dir().join(format!("unisic-gpui-preview-{}-{}.png", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    match page_servers::sources::qr_image(text) {
        Err(why) => show_toast(cx, why, true),
        Ok(qr) if qr.save(&file).is_err() => show_toast(cx, tr("Could not create QR code"), true),
        Ok(_) => {
            open_preview(&file, false, true, cx);
            show_toast(cx, tr("QR code preview"), false);
        }
    }
}

/// Whether a preview of `file` is open.
pub(crate) fn shows(file: &Path, cx: &App) -> bool {
    cx.windows().into_iter().filter_map(|w| w.downcast::<Preview>()).any(|w| w.read(cx).is_ok_and(|p| p.s.file == file))
}

fn open_preview(file: &Path, actions: bool, temp: bool, cx: &mut App) {
    let min_w = if actions { MIN_W } else { MIN_W_BARE };
    let file = file.to_path_buf();
    let probe = file.clone();
    let dimensions = cx.background_spawn(async move { unisic_capture::image::image_dimensions(&probe) });
    // Wayland round trips: the screen under the pointer is the one it opens on.
    let screens = cx.background_spawn(async { (unisic_capture::screen_layout(), unisic_capture::pointer_screen()) });
    cx.spawn(async move |cx| {
        let Ok(dimensions) = dimensions.await else {
            cx.update(|cx| show_toast(cx, arg(tr("Can't open %1 for preview"), &[&files::file_name(&file)]), true));
            if temp {
                let _ = std::fs::remove_file(&file);
            }
            return;
        };
        let (screens, pointer) = screens.await;
        let state = State { file, actions, opacity: 1., pinned: true, temp, layer: None };
        let under = pointer.as_ref().and_then(|(name, ..)| screens.iter().position(|(n, ..)| n == name));
        if let Some(i) = under.filter(|_| cx.update(|cx| cx.compositor_name()) == "Wayland") {
            let [.., w, h] = screens[i].1;
            let screen = (w as f32, h as f32);
            let layered = Layered {
                screens: screens.iter().map(|(name, rect, _)| (name.clone(), *rect)).collect(),
                screen: i,
                card: first_place(card_size(dimensions, screen, min_w), screen),
                min_w,
                aspect: dimensions.0.max(1) as f32 / dimensions.1.max(1) as f32,
                grab: None,
                resize: None,
                hopping: false,
                region: None,
            };
            let state = State { layer: Some(layered), ..state.clone() };
            let opened = cx.update(|cx| layer_options(state.layer.as_ref()?, true, cx).map(|options| open_card(state, options, cx)));
            match opened {
                Some(opened) => match opened.await {
                    Ok(_) => return,
                    Err(e) => eprintln!("unisic-gpui: no layer shell for the preview ({e}), it opens as a window"),
                },
                None => {}
            }
        }
        let opened = cx.update(|cx| {
            let display = pointer.as_ref().and_then(|(name, rect, _)| crate::region::display_for(name, *rect, &cx.displays())).or_else(|| cx.primary_display());
            let screen = match &pointer {
                Some((_, [.., w, h], _)) => (*w as f32, *h as f32),
                None => display.as_ref().map_or((1920., 1080.), |d| (d.bounds().size.width.into(), d.bounds().size.height.into())),
            };
            let (w, h) = card_size(dimensions, screen, min_w);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(display.map(|d| d.id()), size(px(w), px(h)), cx))),
                window_min_size: Some(size(px(min_w), px(MIN_H))),
                kind: WindowKind::Normal,
                window_decorations: Some(WindowDecorations::Client),
                window_background: WindowBackgroundAppearance::Transparent,
                app_id: Some(unisic_shell::DESKTOP_ID.into()),
                titlebar: None,
                ..Default::default()
            };
            open_card(state, options, cx)
        });
        match opened.await {
            Ok(card) => {
                card.update(cx, |_, window, cx| keep_above(true, window, cx)).ok();
            }
            Err(e) => eprintln!("unisic-gpui: preview: {e}"),
        }
    })
    .detach();
}

fn open_card(s: State, options: WindowOptions, cx: &mut App) -> Task<gpui::Result<WindowHandle<Preview>>> {
    cx.open_window(options, move |window, cx| {
        window.set_window_title(tr(TITLE));
        cx.new(|cx| {
            let keys = cx.focus_handle();
            window.focus(&keys, cx);
            Preview { s, press: None, focus: cx.focus_handle().tab_stop(true), keys }
        })
    })
}

/// A surface over the whole of the card's screen, which layer shell sizes from its anchors.
#[cfg(target_os = "linux")]
fn layer_options(l: &Layered, pinned: bool, cx: &App) -> Option<WindowOptions> {
    use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
    let (name, [x, y, w, h]) = &l.screens[l.screen];
    let display = crate::region::display_for(name, [*x, *y, *w, *h], &cx.displays());
    Some(WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(*x as f32), px(*y as f32)), size(px(*w as f32), px(*h as f32))))),
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "unisic-preview".into(),
            // Unpinned it still stays above windows, but a fullscreen one covers it.
            layer: if pinned { Layer::Overlay } else { Layer::Top },
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            // May float over panels.
            exclusive_zone: Some(px(-1.)),
            // Takes the keyboard when clicked, never steals it from the window in use.
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            ..Default::default()
        }),
        display_id: display.map(|d| d.id()),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(unisic_shell::DESKTOP_ID.into()),
        titlebar: None,
        ..Default::default()
    })
}

#[cfg(not(target_os = "linux"))]
fn layer_options(_: &Layered, _: bool, _: &App) -> Option<WindowOptions> {
    None
}

// shortcut: every preview of ours follows the last pin pressed, as KWin is told by
// title; give each window its own caption if two previews with different pins matter.
fn keep_above(on: bool, window: &Window, cx: &mut App) {
    // A Wayland client has no say in its stacking, so there only KWin can be asked.
    if cx.compositor_name() != "Wayland" {
        return window.set_keep_above(on);
    }
    let wait = cx.background_executor().timer(std::time::Duration::from_millis(300));
    cx.background_spawn(async move {
        // The window has to be mapped before KWin lists it.
        wait.await;
        if let Err(e) = unisic_capture::keep_window_above(TITLE, on) {
            eprintln!("unisic-gpui: preview: not kept above: {e}");
        }
    })
    .detach();
}

impl Preview {
    fn moved(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            // A release outside the window never arrives; the next move tells.
            return self.released();
        }
        if let Some(l) = &mut self.s.layer {
            if l.hopping {
                return;
            }
            if let Some((x, w)) = l.resize {
                l.card.size = grip_size(f32::from(w + ev.position.x - x), l.card.origin, window.viewport_size(), l.min_w, l.aspect);
                return cx.notify();
            }
            if let Some(grab) = l.grab {
                return self.carry(ev.position, grab, window, cx);
            }
        }
        if let Some(from) = self.press
            && (f32::from(ev.position.x - from.x).abs() > 6. || f32::from(ev.position.y - from.y).abs() > 6.)
        {
            self.press = None;
            match &mut self.s.layer {
                Some(l) => {
                    let grab = from - l.card.origin;
                    l.grab = Some(grab);
                    self.carry(ev.position, grab, window, cx);
                }
                None => unisic_kit::chrome::start_move(window),
            }
        }
    }

    fn released(&mut self) {
        self.press = None;
        if let Some(l) = &mut self.s.layer {
            (l.grab, l.resize) = (None, None);
        }
    }

    /// The card under a pointer at `at` that holds it at `grab`. Past this screen's edge,
    /// onto another screen, it goes over on a new surface there.
    fn carry(&mut self, at: Point<Pixels>, grab: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = &self.s.layer else { return };
        let surface = window.viewport_size();
        let inside = at.x >= px(0.) && at.y >= px(0.) && at.x < surface.width && at.y < surface.height;
        let [x, y, ..] = l.screens[l.screen].1;
        let to = (!inside).then(|| screen_at(at + point(px(x as f32), px(y as f32)), &l.screens)).flatten().filter(|&to| to != l.screen);
        if let Some(to) = to {
            let [tx, ty, tw, th] = l.screens[to].1;
            let mut next = self.s.clone();
            if let Some(n) = &mut next.layer {
                let origin = at - grab + point(px((x - tx) as f32), px((y - ty) as f32));
                n.card = clamp_card(n.card, origin, size(px(tw as f32), px(th as f32)));
                n.screen = to;
            }
            if let Some(l) = &mut self.s.layer {
                l.hopping = true;
            }
            return self.reopen(next, window, cx);
        }
        // Off every screen it stays on this one, against the edge.
        if let Some(l) = &mut self.s.layer {
            l.card = clamp_card(l.card, at - grab, surface);
        }
        cx.notify();
    }

    /// `next` on a surface of its own: a layer surface keeps the layer and the screen it
    /// was made with.
    fn reopen(&mut self, mut next: State, window: &mut Window, cx: &mut Context<Self>) {
        let Some(options) = next.layer.as_ref().and_then(|l| layer_options(l, next.pinned, cx)) else { return };
        if let Some(l) = &mut next.layer {
            (l.region, l.hopping) = (None, false);
        }
        let old = window.window_handle();
        // Not yet the scratch file's: a window that fails to open would take it along.
        let opened = open_card(State { temp: false, ..next }, options, cx);
        cx.spawn(async move |this, cx| match opened.await {
            Ok(new) => {
                let temp = this.update(cx, |p, _| std::mem::take(&mut p.s.temp)).unwrap_or(false);
                let _ = new.update(cx, |p, _, _| p.s.temp = temp);
                let _ = old.update(cx, |_, window, _| window.remove_window());
            }
            Err(e) => {
                eprintln!("unisic-gpui: preview: {e}");
                let _ = this.update(cx, |p, _| {
                    if let Some(l) = &mut p.s.layer {
                        l.hopping = false;
                    }
                });
            }
        })
        .detach();
    }
}

/// previewHopCheck: the layered preview that is open is carried to the middle of the
/// next screen, by the path a drag takes, and has to be there alone a moment later.
pub fn hop_check(cx: &mut App) -> Task<String> {
    let layered = |cx: &App| cx.windows().into_iter().filter_map(|w| w.downcast::<Preview>()).find_map(|w| Some((w, w.read(cx).ok()?.s.layer.clone()?)));
    let Some((window, l)) = layered(cx) else { return Task::ready("FAIL (no preview window)".into()) };
    let Some(to) = (0..l.screens.len()).find(|&i| i != l.screen) else { return Task::ready("SKIP (one screen)".into()) };
    let (from, [x, y, ..]) = l.screens[l.screen].clone();
    let (name, [tx, ty, tw, th]) = l.screens[to].clone();
    let at = point(px((tx + tw / 2 - x) as f32), px((ty + th / 2 - y) as f32));
    let hopping = window.update(cx, |p, window, cx| {
        p.carry(at, point(l.card.size.width / 2., px(BAR / 2.)), window, cx);
        p.s.layer.as_ref().is_some_and(|l| l.hopping)
    });
    if !hopping.unwrap_or(false) {
        return Task::ready(format!("FAIL (hopTo refused {from} -> {name})"));
    }
    cx.spawn(async move |cx| {
        // The old surface goes once the new one is up.
        for _ in 0..20 {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            if !cx.update(|cx| cx.windows().contains(&window.into())) {
                break;
            }
        }
        match cx.update(|cx| layered(cx).map(|(_, l)| l.screens[l.screen].0.clone())) {
            None => "FAIL (hop closed the preview)".into(),
            Some(on) if on == name => format!("PASS ({from} -> {name})"),
            Some(on) => format!("FAIL (still on {on})"),
        }
    })
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(l) = &mut self.s.layer
            && l.region != Some(l.card)
        {
            window.set_input_region(Some(&[l.card]));
            l.region = Some(l.card);
        }
        let button = |id: &'static str, glyph: &'static str, name: &'static str, live: bool| {
            let face = if live { icon_button(id, glyph, 16., false).into_any_element() } else { icon_button_inert(id, glyph, 16.).into_any_element() };
            div().id((id, 1usize)).size(px(30.)).flex_none().child(div().size(px(30.)).flex().items_center().justify_center().child(face)).tooltip(tip(name))
        };
        // A press on a control is not a press on the bar.
        let own_press = |d: gpui::Stateful<gpui::Div>| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let file = self.s.file.clone();
        let actions = div()
            .flex()
            .gap(px(4.))
            .child(own_press(button("edit", "edit", tr("Edit"), after::EDIT_FILE.is_some())).on_click(cx.listener(|this, _, window, cx| {
                if let Some(edit) = after::EDIT_FILE {
                    edit(&this.s.file, cx);
                    window.remove_window();
                }
            })))
            .child(own_press(button("copy", "edit-copy", tr("Copy image"), true)).on_click(cx.listener(|this, _, _, cx| files::copy_image(this.s.file.clone(), cx))))
            .child(own_press(button("upload", "upload-cloud", tr("Upload"), after::UPLOAD_FILE.is_some())).on_click(cx.listener(|this, _, _, cx| {
                if let Some(upload) = after::UPLOAD_FILE {
                    upload(&this.s.file, cx);
                }
            })))
            .child(own_press(button("ocr", "ocr", tr("Copy text (OCR)"), after::OCR_FILE.is_some())).on_click(cx.listener(|this, _, _, cx| {
                if let Some(ocr) = after::OCR_FILE {
                    ocr(&this.s.file, cx);
                }
            })))
            .child(own_press(button("folder", "folder-open", tr("Show in folder"), true)).on_click(cx.listener(|this, _, _, cx| cx.reveal_path(&this.s.file))));
        let pin = div()
            .id("pin-box")
            .child(icon_button("pin", "window-pin", 16., self.s.pinned).size(px(30.)))
            .tooltip(tip(if self.s.pinned { tr("Unpin (drop below fullscreen)") } else { tr("Pin on top") }))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.s.layer.is_some() {
                    let next = State { pinned: !this.s.pinned, ..this.s.clone() };
                    return this.reopen(next, window, cx);
                }
                this.s.pinned ^= true;
                keep_above(this.s.pinned, window, cx);
                cx.notify();
            }));
        let ratio = (self.s.opacity - OPACITY.0) / (OPACITY.1 - OPACITY.0);
        let slid = cx.listener(|this, ratio: &f32, _, cx| {
            this.s.opacity = ((OPACITY.0 + ratio * (OPACITY.1 - OPACITY.0)) * 100.).round() / 100.;
            cx.notify();
        });
        let opacity = div()
            .id("opacity-box")
            .relative()
            .aria_label(tr("Preview opacity"))
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus, cx);
                }),
            )
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if !e.keystroke.modifiers.modified()
                    && let Some(to) = opacity_key(this.s.opacity, &e.keystroke.key)
                {
                    cx.stop_propagation();
                    this.s.opacity = to;
                    cx.notify();
                }
            }))
            .child(slider("opacity", ratio).w(px(110.)).on_change(move |r, window, cx| slid(&r, window, cx)))
            .when(self.focus.is_focused(window), |d| d.child(div().absolute().inset(px(-3.)).rounded(px(RADIUS_S)).border_2().border_color(rgb(ACCENT))));
        let bar = div()
            .id("bar")
            .role(gpui::Role::TitleBar)
            .aria_label(tr("Preview window bar"))
            .aria_description(tr("Drag to move the preview"))
            .h(px(BAR))
            .flex_none()
            .px(px(8.))
            .flex()
            .items_center()
            .bg(rgb(SURFACE))
            .when(self.press.is_some() || self.s.layer.as_ref().is_some_and(|l| l.grab.is_some()), |d| d.cursor(CursorStyle::ClosedHand))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, _| this.press = Some(ev.position)),
            )
            .child(own_press(pin))
            .when(self.s.actions, |d| d.child(div().ml(px(4.)).child(actions)))
            .child(div().flex_1())
            .child(opacity)
            .child(div().ml(px(8.)).child(own_press(button("close", "close", tr("Close"), true)).on_click(|_, window, _| window.remove_window())));
        // Three short strokes across the corner, as the original's Canvas draws them.
        let grip = div()
            .id("grip")
            .absolute()
            .right_0()
            .bottom_0()
            .size(px(22.))
            .cursor(CursorStyle::ResizeUpLeftDownRight)
            .aria_label(tr("Resize the preview"))
            .aria_description(tr("Drag to resize; the aspect ratio is kept"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    match &mut this.s.layer {
                        Some(l) => l.resize = Some((ev.position.x, l.card.size.width)),
                        None => window.start_window_resize(ResizeEdge::BottomRight),
                    }
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    |bounds, (), window, _| {
                        let (right, bottom) = (bounds.right() - px(3.), bounds.bottom() - px(3.));
                        for i in 1..=3 {
                            let reach = px(i as f32 * 5.);
                            let mut path = gpui::PathBuilder::stroke(px(1.5));
                            path.move_to(point(right, bottom - reach));
                            path.line_to(point(right - reach, bottom));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, alpha(0xFFFFFF, 0.3));
                            }
                        }
                    },
                )
                .size_full(),
            );
        let card = div()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(RADIUS_M))
            .bg(rgb(BACKGROUND))
            .border_1()
            .border_color(DIVIDER)
            .opacity(self.s.opacity)
            .font_family(FONT_FAMILY)
            .text_color(rgb(TEXT_PRIMARY))
            .child(bar)
            // Not the app-wide asset cache, which would keep every previewed file at full size.
            .image_cache(drawn_only("preview"))
            .child({
                let picture = div().id("picture").flex_1().min_h_0().w_full().child(img(file.clone()).size_full().object_fit(ObjectFit::Contain));
                // A layer surface spans the screen: a drag never leaves it to become a file drag.
                if self.s.layer.is_none() { drag_out(picture, file.as_path().into(), Some(file.as_path().into())) } else { picture }
            })
            .child(grip);
        let card = match &self.s.layer {
            Some(l) => card.absolute().left(l.card.origin.x).top(l.card.origin.y).w(l.card.size.width).h(l.card.size.height),
            None => card.size_full(),
        };
        // The pointer is followed from the window, so a drag goes on past the card and the screen.
        let (moved, up, down) = (cx.listener(Self::moved), cx.listener(|this, _: &MouseUpEvent, _, _| this.released()), cx.listener(|this, _: &MouseDownEvent, _, _| this.released()));
        let pointer = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        moved(e, window, cx);
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                        up(e, window, cx);
                    }
                });
                // A carry whose release went to the compositor stops at the next press.
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        down(e, window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full();
        div()
            .size_full()
            .relative()
            .track_focus(&self.keys)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "tab" {
                    window.focus(&this.focus, cx);
                }
            }))
            .child(card)
            .child(pointer)
    }
}

#[cfg(test)]
mod tests {
    use super::{Preview, card_size, clamp_card, first_place, grip_size, opacity_key, screen_at, show_qr};
    use gpui::{Bounds, point, px, size};

    #[gpui::test]
    fn a_qr_code_opens_in_a_preview_and_its_file_goes_with_it(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| show_qr("   ", cx));
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()), "nothing to encode, no window");
        cx.update(|cx| show_qr("https://unisic.app/x", cx));
        cx.run_until_parked();
        let window = cx.update(|cx| cx.windows()[0]).downcast::<Preview>().unwrap();
        let (file, actions) = window.read_with(cx, |p, _| (p.s.file.clone(), p.s.actions)).unwrap();
        assert!(file.exists() && !actions, "a bare preview of a scratch PNG");
        assert_eq!(unisic_capture::image::image_dimensions(&file).unwrap(), (360, 360));
        // Tab reaches the opacity slider, which takes USlider's keys.
        let opacity = |cx: &mut gpui::TestAppContext| window.read_with(cx, |p, _| p.s.opacity).unwrap();
        cx.simulate_keystrokes(window.into(), "left");
        assert_eq!(opacity(cx), 1., "the slider is no stop until Tab");
        cx.simulate_keystrokes(window.into(), "tab left left");
        assert_eq!(opacity(cx), 0.98);
        cx.simulate_keystrokes(window.into(), "pagedown home up");
        assert_eq!(opacity(cx), 0.21);
        cx.simulate_keystrokes(window.into(), "shift-right end right");
        assert_eq!(opacity(cx), 1.);
        window.update(cx, |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
        assert!(!file.exists());
    }

    #[test]
    fn a_layered_card_starts_top_right_and_keeps_the_pictures_shape() {
        let screen = size(px(1280.), px(800.));
        assert_eq!(first_place((640., 440.), (1280., 800.)), Bounds::new(point(px(576.), px(64.)), size(px(640.), px(440.))));
        // Too tall for 64 px from the top: as high as it fits, never off the screen.
        assert_eq!(first_place((1400., 780.), (1280., 800.)).origin, point(px(0.), px(20.)));
        let card = Bounds::new(point(px(100.), px(100.)), size(px(400.), px(240.)));
        assert_eq!(clamp_card(card, point(px(-30.), px(700.)), screen).origin, point(px(0.), px(560.)));
        // A 2:1 picture: the height follows the width, the screen's edges stop both.
        assert_eq!(grip_size(500.4, card.origin, screen, 380., 2.), size(px(500.), px(290.)));
        assert_eq!(grip_size(2000., card.origin, screen, 380., 2.), size(px(1180.), px(630.)));
        assert_eq!(grip_size(2000., point(px(100.), px(500.)), screen, 380., 2.), size(px(520.), px(300.)));
        assert_eq!(grip_size(10., card.origin, screen, 380., 2.).width, px(380.));
        let screens = [("DP-2".to_string(), [0, 0, 1280, 800]), ("DP-3".to_string(), [1280, 0, 2560, 1440])];
        assert_eq!(screen_at(point(px(1300.), px(900.)), &screens), Some(1));
        assert_eq!(screen_at(point(px(100.), px(900.)), &screens), None);
        assert_eq!(opacity_key(0.25, "pagedown"), Some(0.2));
        assert_eq!(opacity_key(0.5, "a"), None);
    }

    #[test]
    fn the_card_fits_the_picture_or_seven_tenths_of_the_screen() {
        // Small pictures keep their size but never go under the bar's buttons.
        assert_eq!(card_size((640, 400), (1920., 1080.), 380.), (640., 440.));
        assert_eq!(card_size((100, 50), (1920., 1080.), 380.), (380., 90.));
        // 3840x2160 on 1920x1080: the width allows 0.35, the height (756 - 40) / 2160.
        let (w, h) = card_size((3840, 2160), (1920., 1080.), 380.);
        assert_eq!((w, h), ((3840f32 * 716. / 2160.).round(), 716. + 40.));
    }
}
