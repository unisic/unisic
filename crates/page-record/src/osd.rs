// The clip indicator and the status dot (unisic/src/notify/ClipOsd.cpp, ClipOsd.qml,
// ClipStatusDot.qml): a pill near the top of the screen for "Instant replay on",
// "Saving clip…", "Clip saved", and a steady dot in a corner while the ring runs. Both sit
// over everything, fullscreen games included, and never take a click or the keyboard.
//
// A layer-shell surface on Linux and a popup window elsewhere. With no layer shell (GNOME)
// or on X11 the helper process draws both, as the original's --osd-helper: one for the
// pill, which gets a line a flash, and one for the dot.

use gpui::{
    Animation, AnimationExt, App, AppContext, Bounds, Context, ElementId, Entity, Global, SharedString, Task, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowOptions, div, point, prelude::*, px, size,
};
#[cfg(target_os = "linux")]
use page_capture::helper::{self, Helper};
use page_settings::previews::{self, Tone};
use std::time::Duration;
use unisic_kit::{settings, theme::{FONT_FAMILY, OUT_CUBIC}};

/// The widest pill, and the window around it with room for its shadow and its slide.
const WIDEST: f32 = 420.;
const SIZE: (f32, f32) = (WIDEST + 2. * previews::PILL_ROOM, TOP + previews::PILL_TALLEST + previews::PILL_ROOM);
// Below the top edge, clear of a panel's shadow. The window starts at the edge itself, where
// the "edge" look hangs.
const TOP: f32 = 46.;
/// How far above its place the pill starts, and leaves to.
const SLIDE: f32 = 8.;
#[cfg(not(windows))]
const DOT_SIZE: f32 = 22.;
#[cfg(not(windows))]
const DOT_EDGE: f32 = 12.;
// The same spot, 23 px from the corner, in a window with room around the dot: one this
// small came out cut on Windows, the dot drawn past its edge.
#[cfg(windows)]
const DOT_SIZE: f32 = 44.;
#[cfg(windows)]
const DOT_EDGE: f32 = 1.;
/// A dot that did not open, as at login with the desktop still loading, is tried again this
/// often and at most so many times.
const DOT_RETRY: Duration = Duration::from_secs(2);
const DOT_TRIES: u8 = 10;
const FADE: Duration = Duration::from_millis(200);
/// How long the pill's helper stays after its last flash faded.
#[cfg(target_os = "linux")]
const LINGER: Duration = Duration::from_millis(300);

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
    /// `clipStatusColor`, 0xRRGGBB.
    color: u32,
    fade: Fade,
    /// Counts the flashes: a timer of an older one must not hide a newer text.
    seq: u64,
}

impl Render for Pill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pill = previews::osd_pill(self.tone, self.title.clone(), &self.detail, &self.look, self.color, WIDEST, window);
        let fade = self.fade;
        let edge = self.look == "edge";
        let id = ElementId::NamedInteger(if fade == Fade::Out { "out" } else { "in" }.into(), self.seq);
        let pill = match fade {
            Fade::Shown => pill.into_any_element(),
            _ => {
                let slide = if cx.reduce_motion() { 0. } else if edge { previews::PILL_TALLEST } else { SLIDE };
                let walk = move |p: gpui::Div, t: f32| {
                    let shown = if fade == Fade::Out { 1. - t } else { t };
                    p.opacity(shown).relative().top(px(slide * (shown - 1.)))
                };
                pill.with_animation(id, Animation::new(FADE).with_easing(OUT_CUBIC), walk).into_any_element()
            }
        };
        div().size_full().when(!edge, |d| d.pt(px(TOP))).font_family(FONT_FAMILY).flex().items_start().justify_center().child(pill)
    }
}

struct Dot(u32);

impl Render for Dot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child(previews::status_dot(self.0))
    }
}

#[derive(Default)]
struct Shown {
    pill: Option<WindowHandle<Pill>>,
    dot: Option<WindowHandle<Dot>>,
    /// The corner and color of the dot shown or being opened; None while off.
    dot_look: Option<(String, u32)>,
    dot_tries: u8,
    /// Waits to open the dot again; a newer wait takes its place.
    dot_retry: Option<Task<()>>,
    /// The helper processes that draw them instead, and the count of flashes sent to the
    /// pill's: it goes when the last one is over.
    #[cfg(target_os = "linux")]
    pill_helper: Option<Helper>,
    #[cfg(target_os = "linux")]
    dot_helper: Option<Helper>,
    #[cfg(target_os = "linux")]
    flashes: u64,
}

impl Global for Shown {}

/// The helper's flag, as the original's.
pub const HELPER: &str = "--osd-helper";

/// The monitor a helper process draws on, in root pixels.
#[cfg(target_os = "linux")]
struct Monitor([i32; 4]);

#[cfg(target_os = "linux")]
impl Global for Monitor {}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const TONES: [(Tone, &str); 4] = [(Tone::Rec, "rec"), (Tone::Busy, "busy"), (Tone::Ok, "ok"), (Tone::Error, "error")];

/// A flash as the helper's line: title, detail, tone, milliseconds, look and color, tab separated.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn line(title: &str, detail: &str, tone: Tone, ms: u64, look: &str, color: u32) -> String {
    let plain = |s: &str| s.replace(['\t', '\n'], " ");
    let tone = TONES.iter().find(|(t, _)| *t == tone).map_or("ok", |(_, name)| name);
    format!("{}\t{}\t{tone}\t{ms}\t{}\t{color}", plain(title), plain(detail), plain(look))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse(line: &str) -> Option<(&str, &str, Tone, u64, &str, u32)> {
    let mut fields = line.split('\t');
    let (title, detail, tone, ms, look, color) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?, fields.next()?, fields.next()?);
    Some((title, detail, TONES.iter().find(|(_, name)| *name == tone)?.0, ms.parse().ok()?, look, color.parse().ok()?))
}

/// Where a surface of `extent` goes on `screen` (x, y, width, height): `corner` is "top"
/// for the top centre or a corner's name, `edge` its distance from the screen's edges.
fn at(corner: &str, edge: f32, (w, h): (f32, f32), [sx, sy, sw, sh]: [f32; 4]) -> (f32, f32) {
    let (top, left) = (corner.starts_with("top"), corner.ends_with("left"));
    let x = if corner == "top" { (sw - w) / 2. } else if left { edge } else { sw - edge - w };
    (sx + x, sy + if top { edge } else { sh - edge - h })
}

/// A click-through surface for `build`'s view: a window of this process, or in a helper
/// process an override-redirect one on its monitor.
fn surface<V: Render + 'static>(corner: &str, edge: f32, extent: (f32, f32), cx: &mut App, build: impl FnOnce(&mut App) -> Entity<V> + 'static) -> Task<Option<WindowHandle<V>>> {
    #[cfg(target_os = "linux")]
    if helper::inside() {
        let (monitor, corner) = (cx.default_global::<Monitor>().0, corner.to_string());
        let place = move |k: f32| {
            let size = (extent.0 * k, extent.1 * k);
            let (x, y) = at(&corner, edge * k, size, monitor.map(|v| v as f32));
            [x.round() as i32, y.round() as i32, size.0.round() as i32, size.1.round() as i32]
        };
        return helper::open(cx, place, |shape, geometry, _, cx| {
            shape.set(&[helper::whole(geometry)], &[], 1.);
            build(cx)
        });
    }
    let opened = cx.open_window(options(corner, edge, extent, cx), |window, cx| {
        window.set_input_region(Some(&[]));
        #[cfg(windows)]
        {
            page_capture::through::pass(window);
            page_capture::through::no_frame(window);
        }
        build(cx)
    });
    cx.spawn(async move |_| opened.await.ok())
}

#[cfg(target_os = "linux")]
impl Default for Monitor {
    fn default() -> Self {
        Monitor([0, 0, 1920, 1080])
    }
}

/// `--osd-helper <screen> <x> <y> <w> <h> [dot <corner> <color>]`: the pill for every line of
/// stdin, or the dot until stdin ends.
#[cfg(target_os = "linux")]
pub fn run_helper(args: &[String], cx: &mut App) {
    // ClipOsd.cpp: the dot stays clear of the panels, the pill goes by the whole screen.
    let dot = args.get(5).is_some_and(|a| a == "dot");
    match if dot { helper::work_area(args) } else { helper::monitor(args) } {
        Ok(monitor) => cx.set_global(Monitor(monitor)),
        Err(e) => {
            eprintln!("unisic: helper: {e}");
            return cx.quit();
        }
    }
    if let [dot, corner, color] = args.get(5..).unwrap_or_default()
        && dot == "dot"
        && let Ok(color) = color.parse()
    {
        set_status_dot(Some((corner.clone(), color)), cx);
    }
    helper::lifeline(cx, |line, cx| {
        if let Some((title, detail, tone, ms, look, color)) = parse(line) {
            flash(title, detail, tone, ms, look, color, cx);
        }
    });
}

/// A click-through surface of `size` at `corner` ("top" for the top centre), `edge` px in.
fn options(corner: &str, edge: f32, (w, h): (f32, f32), cx: &App) -> WindowOptions {
    #[cfg(target_os = "linux")]
    let kind = {
        let (top, left) = (corner.starts_with("top"), corner.ends_with("left"));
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
    // Where a window that places itself goes, the dot beside the panels as the card is; a layer
    // surface is placed by its anchor.
    // On macOS below the menu bar too: on a laptop the camera would cover the message.
    let screen = cx.primary_display().map(|d| if corner == "top" && !cfg!(target_os = "macos") { d.bounds() } else { d.visible_bounds() }).unwrap_or_default();
    let (x, y) = at(corner, edge, (w, h), [screen.origin.x, screen.origin.y, screen.size.width, screen.size.height].map(f32::from));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))),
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
    }
}

/// AppContext::showClipIndicator: the pill with `title` and `detail` for `ms`, when
/// Settings > Clips has the indicator on. A pill already showing takes the new text.
pub fn show(title: &str, detail: &str, tone: Tone, ms: u64, cx: &mut App) {
    if !settings::flag(cx, "clipIndicator") {
        return;
    }
    let look = settings::text(cx, "clipIndicatorStyle");
    let color = previews::dot_color(&settings::text(cx, "clipStatusColor"));
    #[cfg(target_os = "linux")]
    if helper::wanted(cx.compositor_name()) {
        return flash_in_helper(&line(title, detail, tone, ms, &look, color), ms, cx);
    }
    flash(title, detail, tone, ms, &look, color, cx);
}

/// The pill in the helper process: a line to the one that runs, else to a new one, which
/// goes when its last flash has faded.
#[cfg(target_os = "linux")]
fn flash_in_helper(line: &str, ms: u64, cx: &mut App) {
    let shown = cx.default_global::<Shown>();
    shown.flashes += 1;
    let seq = shown.flashes;
    if !shown.pill_helper.as_mut().is_some_and(|helper| helper.send(line)) {
        let args = std::iter::once(HELPER.to_string()).chain(helper::screen_args(None));
        shown.pill_helper = match Helper::spawn(args) {
            Ok(mut helper) => helper.send(line).then_some(helper),
            Err(e) => {
                eprintln!("unisic: the clip indicator: {e}");
                None
            }
        };
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(ms.max(800)) + FADE + LINGER).await;
        cx.update(|cx| {
            let shown = cx.default_global::<Shown>();
            if shown.flashes == seq {
                shown.pill_helper = None;
            }
        });
    })
    .detach();
}

fn flash(title: &str, detail: &str, tone: Tone, ms: u64, look: &str, color: u32, cx: &mut App) {
    let (title, detail, look) = (SharedString::from(title.to_string()), detail.to_string(), look.to_string());
    cx.spawn(async move |cx| {
        let showing = cx.update(|cx| cx.default_global::<Shown>().pill);
        let flash = {
            let (title, detail, look) = (title.clone(), detail.clone(), look.clone());
            move |pill: &mut Pill, cx: &mut Context<Pill>| {
                (pill.title, pill.detail, pill.tone, pill.look, pill.color) = (title, detail, tone, look, color);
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
                let opened = cx.update(|cx| surface("top", 0., SIZE, cx, move |cx| cx.new(|_| Pill { title, detail, tone, look, color, fade: Fade::In, seq: 0 })));
                let Some(handle) = opened.await else { return };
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

/// ClipOsd::setStatusDot: the dot in a corner and a color (0xRRGGBB), or none; a change of
/// either opens it anew.
pub fn set_status_dot(look: Option<(String, u32)>, cx: &mut App) {
    let shown = cx.default_global::<Shown>();
    if shown.dot_look == look {
        return;
    }
    shown.dot_look = look;
    (shown.dot_tries, shown.dot_retry) = (0, None);
    open_dot(cx);
}

/// The dot goes with its monitor, and one placed once stays where the corner was.
pub fn follow_displays(cx: &mut App) {
    cx.observe_displays(|_, cx| {
        cx.default_global::<Shown>().dot_tries = 0;
        retry_dot(cx);
    })
    .detach();
    // Closed by the desktop: one closed here is out of `Shown` already.
    cx.on_window_closed(|cx, id| {
        let shown = cx.default_global::<Shown>();
        if shown.dot.take_if(|dot| dot.window_id() == id).is_some() {
            retry_dot(cx);
        }
    })
    .detach();
}

fn retry_dot(cx: &mut App) {
    let shown = cx.default_global::<Shown>();
    if shown.dot_look.is_none() || shown.dot_tries >= DOT_TRIES {
        return;
    }
    shown.dot_tries += 1;
    let retry = cx.spawn(async move |cx| {
        cx.background_executor().timer(DOT_RETRY).await;
        cx.update(open_dot);
    });
    cx.default_global::<Shown>().dot_retry = Some(retry);
}

/// Opens the dot `dot_look` asks for in place of the one there.
fn open_dot(cx: &mut App) {
    let shown = cx.default_global::<Shown>();
    let look = shown.dot_look.clone();
    #[cfg(target_os = "linux")]
    {
        shown.dot_helper = None;
    }
    if let Some(dot) = shown.dot.take() {
        let _ = dot.update(cx, |_, window, _| window.remove_window());
    }
    let Some((corner, color)) = look else { return };
    #[cfg(target_os = "linux")]
    if helper::wanted(cx.compositor_name()) {
        let args = std::iter::once(HELPER.to_string()).chain(helper::screen_args(None)).chain(["dot".to_string(), corner, color.to_string()]);
        let helper = Helper::spawn(args).inspect_err(|e| eprintln!("unisic: the replay dot: {e}")).ok();
        cx.default_global::<Shown>().dot_helper = helper;
        // One that cannot show its window ends on its own.
        cx.spawn(async move |cx| {
            cx.background_executor().timer(DOT_RETRY).await;
            cx.update(|cx| {
                if !cx.default_global::<Shown>().dot_helper.as_ref().is_some_and(|helper| helper.poll().1) {
                    retry_dot(cx);
                }
            });
        })
        .detach();
        return;
    }
    let opened = surface(&corner, DOT_EDGE, (DOT_SIZE, DOT_SIZE), cx, move |cx| cx.new(|_| Dot(color)));
    cx.spawn(async move |cx| {
        let Some(dot) = opened.await else {
            eprintln!("unisic: the replay dot did not open");
            return cx.update(retry_dot);
        };
        cx.update(|cx| {
            // Turned off or changed while it opened.
            if cx.default_global::<Shown>().dot_look == Some((corner, color)) {
                if let Some(old) = cx.default_global::<Shown>().dot.replace(dot) {
                    let _ = old.update(cx, |_, window, _| window.remove_window());
                }
            } else {
                let _ = dot.update(cx, |_, window, _| window.remove_window());
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flash_survives_its_line() {
        let sent = line("Clip saved", "a\tb\nc", Tone::Ok, 1800, "pill", 0x4FC3F7);
        assert_eq!(sent, "Clip saved\ta b c\tok\t1800\tpill\t5227511");
        assert!(matches!(parse(&sent), Some(("Clip saved", "a b c", Tone::Ok, 1800, "pill", 0x4FC3F7))));
        assert!(matches!(parse(&line("", "", Tone::Rec, 0, "", 0)), Some(("", "", Tone::Rec, 0, "", 0))));
        assert!(parse("only\ttwo").is_none());
        assert!(parse("t\td\tloud\t5\tpill\t0").is_none(), "an unknown tone");
    }

    #[test]
    fn the_pill_sits_top_centre_and_the_dot_in_its_corner() {
        let screen = [1920., 0., 1280., 720.];
        assert_eq!(at("top", 0., SIZE, screen), (1920. + 412., 0.), "from the edge itself, for the look that hangs there");
        assert_eq!(at("top-left", 12., (22., 22.), screen), (1932., 12.));
        assert_eq!(at("bottom-right", 12., (22., 22.), screen), (1920. + 1280. - 34., 720. - 34.));
    }
}
