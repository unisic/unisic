// The clip indicator and the status dot (unisic/src/notify/ClipOsd.cpp, ClipOsd.qml,
// ClipStatusDot.qml): a pill near the top of the screen for "Instant replay on",
// "Saving clip…", "Clip saved", and a steady dot in a corner while the ring runs. Both sit
// over everything, fullscreen games included, and never take a click or the keyboard.
//
// shortcut: a layer-shell surface on Linux and a popup window elsewhere; the original's
// X11 helper process (GNOME, no layer-shell) is not ported, there the pill does not show.

use gpui::{
    Animation, AnimationExt, App, AppContext, Bounds, Context, ElementId, Global, SharedString, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowOptions, div, point, prelude::*, px, size,
};
use page_settings::previews::{self, Tone};
use std::time::Duration;
use unisic_kit::settings;

const SIZE: (f32, f32) = (420., 76.);
// Below the top edge, clear of a panel's shadow.
const TOP: f32 = 32.;
const DOT_SIZE: f32 = 22.;
const DOT_EDGE: f32 = 12.;
const FADE: Duration = Duration::from_millis(160);

#[derive(Clone, Copy, PartialEq)]
enum Fade {
    In,
    Shown,
    Out,
}

struct Pill {
    title: SharedString,
    detail: String,
    tone: Tone,
    look: String,
    fade: Fade,
    /// Counts the flashes: a timer of an older one must not hide a newer text.
    seq: u64,
}

impl Render for Pill {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let pill = previews::osd_pill(self.tone, self.title.clone(), &self.detail, &self.look, SIZE.0, window);
        let fade = self.fade;
        let id = ElementId::NamedInteger(if fade == Fade::Out { "out" } else { "in" }.into(), self.seq);
        let pill = match fade {
            Fade::Shown => pill.into_any_element(),
            _ => pill.with_animation(id, Animation::new(FADE), move |p, t| p.opacity(if fade == Fade::Out { 1. - t } else { t })).into_any_element(),
        };
        div().size_full().flex().items_center().justify_center().child(pill)
    }
}

struct Dot;

impl Render for Dot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child(previews::status_dot())
    }
}

#[derive(Default)]
struct Shown {
    pill: Option<WindowHandle<Pill>>,
    dot: Option<WindowHandle<Dot>>,
    /// The corner the dot sits in or is being opened in; empty while off.
    dot_corner: String,
}

impl Global for Shown {}

/// A click-through surface of `size` at `corner` ("top" for the top centre), `edge` px in.
fn options(corner: &str, edge: f32, (w, h): (f32, f32), cx: &App) -> WindowOptions {
    let (top, left) = (corner.starts_with("top"), corner.ends_with("left"));
    #[cfg(target_os = "linux")]
    let kind = {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let side = if corner == "top" { Anchor::empty() } else if left { Anchor::LEFT } else { Anchor::RIGHT };
        gpui::WindowKind::LayerShell(LayerShellOptions {
            // As the recording frame: KWin's blur forks skip a "dock".
            namespace: "dock".into(),
            layer: Layer::Overlay,
            anchor: side | if top { Anchor::TOP } else { Anchor::BOTTOM },
            margin: Some((px(edge), px(edge), px(edge), px(edge))),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        })
    };
    #[cfg(not(target_os = "linux"))]
    let kind = gpui::WindowKind::PopUp;
    // Where a window that places itself goes; a layer surface is placed by its anchor.
    let screen = cx.primary_display().map(|d| d.bounds()).unwrap_or_default();
    let x = if corner == "top" { (screen.size.width - px(w)) / 2. } else if left { px(edge) } else { screen.size.width - px(edge + w) };
    let y = if top { px(edge) } else { screen.size.height - px(edge + h) };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(screen.origin + point(x, y), size(px(w), px(h))))),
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
    }
}

/// AppContext::showClipIndicator: the pill with `title` and `detail` for `ms`, when
/// Settings > Clips has the indicator on. A pill already showing takes the new text.
pub fn show(title: &str, detail: &str, tone: Tone, ms: u64, cx: &mut App) {
    if !settings::flag(cx, "clipIndicator") {
        return;
    }
    let (title, detail, look) = (SharedString::from(title.to_string()), detail.to_string(), settings::text(cx, "clipIndicatorStyle"));
    cx.spawn(async move |cx| {
        let showing = cx.update(|cx| cx.default_global::<Shown>().pill);
        let flash = {
            let (title, detail, look) = (title.clone(), detail.clone(), look.clone());
            move |pill: &mut Pill, cx: &mut Context<Pill>| {
                (pill.title, pill.detail, pill.tone, pill.look) = (title, detail, tone, look);
                // A pill fading out comes back; one that is up only changes its text.
                pill.fade = if pill.fade == Fade::Out { Fade::In } else { Fade::Shown };
                pill.seq += 1;
                cx.notify();
                pill.seq
            }
        };
        let flashed = showing.and_then(|handle| Some((handle, handle.update(cx, |pill, _, cx| flash(pill, cx)).ok()?)));
        let (handle, seq) = match flashed {
            Some(flashed) => flashed,
            None => {
                let opened = cx.update(|cx| {
                    let options = options("top", TOP, SIZE, cx);
                    cx.open_window(options, move |window, cx| {
                        window.set_input_region(Some(&[]));
                        #[cfg(windows)]
                        page_capture::through::pass(window);
                        cx.new(|_| Pill { title, detail, tone, look, fade: Fade::In, seq: 0 })
                    })
                });
                let Ok(handle) = opened.await else { return };
                cx.update(|cx| cx.default_global::<Shown>().pill = Some(handle));
                (handle, 0)
            }
        };
        cx.background_executor().timer(Duration::from_millis(ms.max(800))).await;
        let fading = handle.update(cx, |pill, _, cx| {
            if pill.seq == seq {
                pill.fade = Fade::Out;
                cx.notify();
            }
            pill.seq == seq
        });
        if !fading.unwrap_or(false) {
            return;
        }
        cx.background_executor().timer(FADE).await;
        let closed = handle.update(cx, |pill, window, _| {
            if pill.seq == seq {
                window.remove_window();
            }
            pill.seq == seq
        });
        if closed.unwrap_or(false) {
            cx.update(|cx| cx.default_global::<Shown>().pill = None);
        }
    })
    .detach();
}

/// ClipOsd::setStatusDot: the dot in `corner` while `on`; a change of corner moves it.
pub fn set_status_dot(on: bool, corner: &str, cx: &mut App) {
    let want = if on { corner } else { "" };
    let shown = cx.default_global::<Shown>();
    if shown.dot_corner == want {
        return;
    }
    shown.dot_corner = want.to_string();
    // Off, or moving to another corner: the old surface goes first.
    if let Some(dot) = shown.dot.take() {
        let _ = dot.update(cx, |_, window, _| window.remove_window());
    }
    if !on {
        return;
    }
    let corner = corner.to_string();
    let options = options(&corner, DOT_EDGE, (DOT_SIZE, DOT_SIZE), cx);
    let opened = cx.open_window(options, |window, cx| {
        window.set_input_region(Some(&[]));
        #[cfg(windows)]
        page_capture::through::pass(window);
        cx.new(|_| Dot)
    });
    cx.spawn(async move |cx| {
        let Ok(dot) = opened.await else { return };
        cx.update(|cx| {
            // Turned off or moved while it opened.
            if cx.default_global::<Shown>().dot_corner == corner {
                cx.default_global::<Shown>().dot = Some(dot);
            } else {
                let _ = dot.update(cx, |_, window, _| window.remove_window());
            }
        });
    })
    .detach();
}
