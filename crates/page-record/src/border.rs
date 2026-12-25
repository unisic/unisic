// The frame around a region being recorded, after unisic/qml/RecordBorder.qml: a layer
// surface over the region's monitor that draws only outside the region, so no source
// records it, and takes input only on its badge. With no layer shell (GNOME) or on X11
// the helper process draws it, as the original's --record-border-helper: the same view in
// an override-redirect window, cut down by XShape to what it draws.
// ponytail: one shaped window over the monitor, where the original has four bar windows
// because mutter picks a drag's target by a window's allocation; split it if a drop into
// the recorded region must work on GNOME.

use crate::session::{self, Session};
use gpui::{
    Animation, AnimationExt, App, AsyncApp, Bounds, ClickEvent, Context, Entity, FontWeight, Pixels, Render, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions, canvas, div, point, prelude::*, px, size,
};
#[cfg(target_os = "linux")]
use page_capture::helper::{self, Helper, Shape};
use page_capture::region::{self, Place};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use unisic_i18n::{tr, trc};
use unisic_kit::{
    anim::{AnimateExt, pulse},
    kit,
    theme::*,
};
use unisic_record::Phase;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The frame around a region, its badge beside it.
    Frame,
    /// The same frame's part on another screen the region reaches onto, with no badge.
    Part,
    /// Only the countdown number, in the middle of the screen: for a screen or window
    /// recording, which has no frame. Closed before the first frame, since it covers what is recorded.
    Countdown,
    /// Only the badge, at the top center: a whole screen has no outside for a frame, and
    /// the badge is shown only where the frames leave the app's windows out (RecordBorder.qml's badgeOnly).
    Badge,
}

impl Mode {
    fn framed(self) -> bool {
        matches!(self, Mode::Frame | Mode::Part)
    }

    #[cfg(target_os = "linux")]
    fn arg(self) -> &'static str {
        match self {
            Mode::Frame => "frame",
            Mode::Part => "part",
            Mode::Countdown => "only",
            Mode::Badge => "badge",
        }
    }
}

pub struct Border {
    place: Place,
    mode: Mode,
    /// The recorded window's logical size, for the countdown disc: RecordBorder.qml's countdownRef.
    reference: Option<[f32; 2]>,
    /// The badge's bounds, as last given to the compositor as the input region.
    input: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// In a helper process: what the parent last said, in place of the session.
    remote: Option<Remote>,
    /// In a helper process: the X11 window's shape, and the parts it last showed.
    #[cfg(target_os = "linux")]
    shape: Option<Rc<Shape>>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    shown: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

/// The countdown, the pause and the clock, as the parent's lines give them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Remote {
    counting: u32,
    paused: bool,
    secs: u64,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl Remote {
    /// `c<N>` the countdown (0: the recording runs), `p0` and `p1` the pause, `t<secs>` the clock.
    fn line(&mut self, line: &str) {
        let Some((kind, value)) = line.split_at_checked(1) else { return };
        match kind {
            "c" => self.counting = value.parse().unwrap_or(self.counting),
            "p" => self.paused = value == "1",
            "t" => self.secs = value.parse().unwrap_or(self.secs),
            _ => {}
        }
    }

    /// The lines that turn `old` into `self`; all of them for no `old`.
    fn lines(self, old: Option<Remote>) -> Vec<String> {
        let mut lines = Vec::new();
        if old.is_none_or(|o| o.counting != self.counting) {
            lines.push(format!("c{}", self.counting));
        }
        if old.is_none_or(|o| o.paused != self.paused) {
            lines.push(format!("p{}", self.paused as u8));
        }
        if old.is_none_or(|o| o.secs != self.secs) {
            lines.push(format!("t{}", self.secs));
        }
        lines
    }
}

/// The frame on screen: a window of this process, or the helper's, which lives as long
/// as the task that feeds it.
pub enum Frame {
    Window(WindowHandle<Border>),
    Helper(Task<()>),
}

impl Frame {
    pub fn remove(self, cx: &mut AsyncApp) {
        if let Frame::Window(window) = self {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }

    /// Whether this process draws it: then the replay's rings paint it over KWin's frames.
    pub fn own(&self) -> bool {
        matches!(self, Frame::Window(_))
    }
}

/// The helper's flag, as the original's.
pub const HELPER: &str = "--record-border-helper";

/// The region as fractions of its monitor: the helper's monitor has its own pixels.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn fractions(place: &Place) -> [f64; 4] {
    let [gx, gy, gw, gh] = place.geometry.map(f64::from);
    let [x, y, w, h] = place.rect.map(f64::from);
    [(x - gx) / gw.max(1.), (y - gy) / gh.max(1.), w / gw.max(1.), h / gh.max(1.)]
}

/// The region `fractions` gives on a monitor `w` by `h`.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn region_on(fractions: [f64; 4], w: f64, h: f64) -> [i32; 4] {
    let [fx, fy, fw, fh] = fractions;
    [fx * w, fy * h, fw * w, fh * h].map(|v| v.round() as i32)
}

/// `place` on `display`'s logical layout. Windows gives monitors and regions in device
/// pixels, where a window is placed in logical ones: at 125 % the frame would overhang the
/// screen and the badge would miss its center.
#[cfg_attr(not(windows), allow(dead_code))]
fn on_display(place: Place, display: Bounds<Pixels>) -> Place {
    let [x, y, w, h] = [display.origin.x, display.origin.y, display.size.width, display.size.height].map(|v| f32::from(v).round() as i32);
    let [rx, ry, rw, rh] = region_on(fractions(&place), w.into(), h.into());
    Place { geometry: [x, y, w, h], rect: [x + rx, y + ry, rw, rh], ..place }
}

/// The frame in a helper process: `<screen> <x> <y> <w> <h> <fx> <fy> <fw> <fh> frame|part|only|badge
/// <reference w> <reference h>`, then the session's countdown, pause and clock as lines;
/// its badge answers `pause` and `stop`.
#[cfg(target_os = "linux")]
fn in_helper(place: &Place, mode: Mode, reference: Option<[f32; 2]>, cx: &mut AsyncApp) -> Result<Frame, String> {
    let [rw, rh] = reference.unwrap_or_default();
    let args = std::iter::once(HELPER.to_string())
        .chain(helper::screen_args(Some((&place.screen, place.geometry))))
        .chain(fractions(place).map(|f| f.to_string()))
        .chain([mode.arg().to_string(), rw.to_string(), rh.to_string()]);
    let mut helper = Helper::spawn(args)?;
    let feed = cx.spawn(async move |cx| {
        let mut sent = None;
        loop {
            let now = cx.update(|cx| {
                let status = session::status(cx);
                Remote { counting: session::countdown(cx), paused: status.is_some_and(|s| s.phase == Phase::Paused), secs: status.map_or(0, |s| s.elapsed.as_secs()) }
            });
            if !now.lines(sent).iter().all(|line| helper.send(line)) {
                break;
            }
            sent = Some(now);
            let (tokens, alive) = helper.poll();
            for token in tokens {
                cx.update(|cx| match token.as_str() {
                    "pause" => session::toggle_pause(cx),
                    "stop" => session::stop(cx),
                    _ => {}
                });
            }
            if !alive {
                break;
            }
            cx.background_executor().timer(helper::POLL).await;
        }
    });
    Ok(Frame::Helper(feed))
}

/// `--record-border-helper`'s process: the frame on its monitor, fed by stdin.
#[cfg(target_os = "linux")]
pub fn run_helper(args: &[String], cx: &mut App) {
    let number = |i: usize| args.get(i).and_then(|a| a.parse::<f64>().ok());
    let parsed = helper::monitor(args).and_then(|monitor| {
        let fractions = [number(5), number(6), number(7), number(8)].map(|f| f.filter(|f| f.is_finite()));
        let [Some(fx), Some(fy), Some(fw), Some(fh)] = fractions else { return Err("the frame's region is missing".to_string()) };
        Ok((monitor, [fx, fy, fw, fh]))
    });
    let (monitor, fractions) = match parsed {
        Ok(parsed) => parsed,
        Err(e) => {
            eprintln!("unisic-gpui: helper: {e}");
            return cx.quit();
        }
    };
    let mode = [Mode::Part, Mode::Countdown, Mode::Badge].into_iter().find(|m| args.get(9).is_some_and(|a| a == m.arg())).unwrap_or(Mode::Frame);
    let reference = number(10).zip(number(11)).map(|(w, h)| [w as f32, h as f32]).filter(|[w, h]| *w > 0. && *h > 0.);
    let opened = helper::open(
        cx,
        move |_| monitor,
        move |shape, [_, _, w, h], window, cx| {
            // The view's own pixels: gpui's logical ones, with the monitor at their origin.
            let k = f64::from(window.scale_factor());
            let (w, h) = (f64::from(w) / k, f64::from(h) / k);
            let place = Place { screen: String::new(), geometry: [0, 0, w.round() as i32, h.round() as i32], rect: region_on(fractions, w, h), scale: k };
            cx.new(|_| Border { place, mode, reference, input: Default::default(), remote: Some(Remote::default()), shape: Some(shape), shown: Default::default() })
        },
    );
    cx.spawn(async move |cx| {
        let Some(window) = opened.await else { return };
        cx.update(|cx| {
            helper::lifeline(cx, move |line, cx| {
                let _ = window.update(cx, |border, _, cx| {
                    if let Some(remote) = &mut border.remote {
                        remote.line(line);
                        cx.notify();
                    }
                });
            })
        });
    })
    .detach();
}

pub async fn open(place: Place, mode: Mode, reference: Option<[f32; 2]>, session: Entity<Session>, cx: &mut AsyncApp) -> Result<Frame, String> {
    unisic_shell::forceblur::note();
    #[cfg(target_os = "linux")]
    // A test binary is no helper.
    if !cfg!(test) && helper::wanted(cx.update(|cx| cx.compositor_name())) {
        return in_helper(&place, mode, reference, cx);
    }
    let display = cx.update(|cx| region::display_for(&place.screen, place.geometry, &cx.displays()));
    #[cfg(windows)]
    let place = match &display {
        Some(display) => on_display(place, display.bounds()),
        None => place,
    };
    let [x, y, w, h] = place.geometry.map(|v| v as f32);
    #[cfg(target_os = "linux")]
    let kind = {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        gpui::WindowKind::LayerShell(LayerShellOptions {
            // As the scrolling capture's overlay: KWin's blur forks skip a "dock".
            namespace: "dock".into(),
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: Some(px(-1.)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        })
    };
    #[cfg(not(target_os = "linux"))]
    let kind = gpui::WindowKind::PopUp;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))),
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
            // Nothing until the badge is laid out: the frame must never eat a click.
            window.set_input_region(Some(&[]));
            #[cfg(windows)]
            {
                page_capture::through::pass(window);
                page_capture::through::hide_from_capture(window);
                page_capture::through::no_frame(window);
                page_capture::through::no_activate(window);
            }
            cx.new(|cx| {
                cx.observe(&session, |_, _, cx| cx.notify()).detach();
                Border {
                    place,
                    mode,
                    reference,
                    input: Default::default(),
                    remote: None,
                    #[cfg(target_os = "linux")]
                    shape: None,
                    shown: Default::default(),
                }
            })
        })
    });
    opened.await.map(Frame::Window).map_err(|e| e.to_string())
}

/// RecordBorder.qml's disc: 0.42 of the target's short side. A region's, or a window's
/// (`reference`, its stream size), is floored so a small one still reads; a whole screen's is capped.
fn disc(w: f32, h: f32, only: bool, reference: Option<[f32; 2]>) -> f32 {
    match (only, reference) {
        (true, Some([rw, rh])) if rw > 0. && rh > 0. => (0.42 * rw.min(rh)).max(40.),
        (true, _) => (0.42 * w.min(h)).min(220.),
        (false, _) => (0.42 * w.min(h)).max(40.),
    }
}

/// The badge goes to the top center, over a region with no room above or below it (a whole
/// screen), only where the frames leave it out (`hides`): it must never be recorded.
fn badge_mode(mode: Mode, y: f32, h: f32, screen_h: f32, hides: bool) -> Mode {
    if hides && mode == Mode::Frame && badge_top(mode, y, h, screen_h).is_none() { Mode::Badge } else { mode }
}

/// The badge's top edge: above the region, else below it; with room in neither none. A badge alone sits 32 px down, below a top panel's shadow.
fn badge_top(mode: Mode, y: f32, h: f32, screen_h: f32) -> Option<f32> {
    match mode {
        Mode::Countdown | Mode::Part => None,
        Mode::Badge => Some(32.),
        Mode::Frame if y - 34. >= 0. => Some(y - 34.),
        Mode::Frame if y + h + 34. <= screen_h => Some(y + h + 6.),
        Mode::Frame => None,
    }
}

/// mm:ss, h:mm:ss from an hour on.
pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

fn badge_button(id: &'static str, icon: &'static str, label: &'static str) -> unisic_kit::anim::Animated<gpui::Stateful<gpui::Div>> {
    div()
        .id(id)
        .size(px(22.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover_fade(|d| d.bg(alpha(REC_BADGE_TEXT, 0.18)))
        .active(|d| d.bg(alpha(REC_BADGE_TEXT, 0.32)))
        .aria_label(label)
        .child(kit::icon(icon, 14.).text_color(rgb(REC_BADGE_TEXT)))
}

impl Render for Border {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [gx, gy, _, gh] = self.place.geometry;
        let [x, y, w, h] = self.place.rect;
        let (x, y, w, h) = ((x - gx) as f32, (y - gy) as f32, w as f32, h as f32);
        let remote = self.remote;
        let Remote { counting, paused, secs } = remote.unwrap_or_else(|| {
            let status = session::status(cx);
            Remote { counting: session::countdown(cx), paused: status.is_some_and(|s| s.phase == Phase::Paused), secs: status.map_or(0, |s| s.elapsed.as_secs()) }
        });
        // A helper's clicks go to the parent, which has the recorder.
        let ask = move |token: &'static str, cx: &mut App| match (remote.is_some(), token) {
            #[cfg(target_os = "linux")]
            (true, token) => helper::say(token),
            (_, "pause") => session::toggle_pause(cx),
            _ => session::stop(cx),
        };

        // Contrast, accent, contrast: 4 px in all, the innermost row touching the region.
        let frame = div()
            .absolute()
            .left(px(x - 4.))
            .top(px(y - 4.))
            .w(px(w + 8.))
            .h(px(h + 8.))
            .border_1()
            .border_color(RECORD_FRAME_CONTRAST)
            .child(
                div()
                    .size_full()
                    .border_2()
                    .border_color(rgb(ACCENT))
                    .child(div().size_full().border_1().border_color(RECORD_FRAME_CONTRAST)),
            );

        let dot = div().size(px(8.)).rounded_full().bg(rgb(REC_DOT));
        let dot = if paused {
            dot.into_any_element()
        } else {
            // 1 to 0.25 and back in 1.4 s.
            dot.with_animation("rec-dot", pulse(1400), |d, t| {
                d.opacity(0.625 + 0.375 * (t * std::f32::consts::TAU).cos())
            })
            .into_any_element()
        };
        let input = self.input.clone();
        let badge = div()
            .flex_none()
            .relative()
            .h(px(28.))
            .px(px(7.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .bg(REC_BADGE_BG)
            .child(dot)
            .child(
                kit::txt(12.)
                    .font_weight(FontWeight::BOLD)
                    .whitespace_nowrap()
                    .text_color(rgb(REC_BADGE_TEXT))
                    .child(format!("{}  {}", if paused { tr("PAUSED") } else { tr("REC") }, clock(secs))),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(alpha(REC_BADGE_TEXT, 0.22)))
            .child(
                badge_button("rec-pause", if paused { "play" } else { "pause" }, if paused { tr("Resume recording") } else { tr("Pause recording") })
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| ask("pause", cx))),
            )
            .child(badge_button("rec-stop", "stop", trc("RecordBorder", "Stop recording")).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| ask("stop", cx))))
            // Laid out over the badge, so its bounds are the badge's: the only place that takes clicks.
            .child(
                canvas(
                    move |bounds, window, _cx| {
                        if input.get() != Some(bounds) {
                            window.set_input_region(Some(&[bounds]));
                            // The poll starts with the badge, and reads where it is now.
                            #[cfg(windows)]
                            if input.get().is_none() {
                                let input = input.clone();
                                page_capture::through::watch(window, _cx, move || input.get().into_iter().collect());
                            }
                            input.set(Some(bounds));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        let mode = self.mode;
        let badge_mode = badge_mode(mode, y, h, gh as f32, session::hides_own_windows(cx));
        let badge_row = badge_top(badge_mode, y, h, gh as f32).map(|top| {
            let row = div().absolute().top(px(top)).left_0().right_0().flex();
            match badge_mode {
                Mode::Badge => row.justify_center().child(badge),
                // x = clamp(region x): the spacer gives way at the right edge.
                _ => row.child(div().min_w_0().w(px(x.max(0.)))).child(badge),
            }
        });
        let disc = disc(w, h, mode == Mode::Countdown, self.reference);
        let size = (disc * 0.62).max(24.);
        let number = (counting > 0).then(|| {
            div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).flex().items_center().justify_center().child(
                div().size(px(disc)).rounded_full().bg(COUNTDOWN_BG).border_2().border_color(rgb(ACCENT)).flex().items_center().justify_center().child(
                    kit::txt(size).font_weight(FontWeight::BOLD).text_color(rgb(COUNTDOWN_NUMBER)).child(counting.to_string()).with_animation(
                        // A new id for every number restarts the pulse: 1.4 times the size, settling in 320 ms.
                        ("rec-count", counting as usize),
                        Animation::new(Duration::from_millis(320)),
                        move |d, t| d.text_size(px(size * (1. + 0.4 * (1. - t).powi(3)))),
                    ),
                ),
            )
        });
        let badged = badge_row.is_some() && counting == 0;
        // In a helper the window shows only what is drawn and takes clicks only on the
        // badge. Last, so the badge is laid out by now.
        #[cfg(target_os = "linux")]
        let shaped = self.shape.clone().map(|shape| {
            let rect = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), gpui::size(px(w), px(h)));
            let bars = [rect(x - 4., y - 4., w + 8., 4.), rect(x - 4., y + h, w + 8., 4.), rect(x - 4., y, 4., h), rect(x + w, y, 4., h)];
            let mut drawn: Vec<_> = bars.into_iter().filter(|_| mode.framed()).collect();
            if counting > 0 {
                drawn.push(rect(x + (w - disc) / 2., y + (h - disc) / 2., disc, disc));
            }
            let (badge, shown) = (self.input.clone(), self.shown.clone());
            canvas(
                move |_, window, _| {
                    let input: Vec<_> = badge.get().into_iter().filter(|_| badged).collect();
                    let visible = [&drawn[..], &input[..]].concat();
                    if *shown.borrow() != visible {
                        shape.set(&visible, &input, window.scale_factor());
                        *shown.borrow_mut() = visible;
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
        });
        #[cfg(not(target_os = "linux"))]
        let shaped = None::<gpui::Empty>;
        div()
            .size_full()
            .children(mode.framed().then_some(frame))
            // The badge only once the recording runs: during the countdown nothing here takes a click.
            .children(badge_row.filter(|_| badged))
            .children(number)
            .children(shaped)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock() {
        assert_eq!(super::clock(0), "00:00");
        assert_eq!(super::clock(75), "01:15");
        assert_eq!(super::clock(3723), "1:02:03");
    }

    #[test]
    fn the_helper_follows_the_session_by_lines() {
        use super::Remote;
        let mut there = Remote::default();
        let first = Remote { counting: 3, paused: false, secs: 0 };
        assert_eq!(first.lines(None), ["c3", "p0", "t0"], "everything to a helper that just started");
        first.lines(None).iter().for_each(|l| there.line(l));
        assert_eq!(there, first);
        let running = Remote { counting: 0, paused: true, secs: 75 };
        assert_eq!(running.lines(Some(first)), ["c0", "p1", "t75"]);
        running.lines(Some(first)).iter().for_each(|l| there.line(l));
        assert_eq!(there, running);
        assert!(running.lines(Some(running)).is_empty(), "nothing while nothing changes");
        there.line("");
        there.line("cx");
        there.line("ż");
        assert_eq!(there, running, "a broken line changes nothing");
    }

    #[test]
    fn the_region_keeps_its_place_on_the_helpers_monitor() {
        use super::{Place, fractions, region_on};
        let place = Place { screen: "DP-2".into(), geometry: [1920, 0, 1280, 720], rect: [2240, 180, 640, 360], scale: 1. };
        let f = fractions(&place);
        assert_eq!(f, [0.25, 0.25, 0.5, 0.5]);
        assert_eq!(region_on(f, 1280., 720.), [320, 180, 640, 360]);
        assert_eq!(region_on(f, 2560., 1440.), [640, 360, 1280, 720], "an X server at twice the pixels");
    }

    #[test]
    fn a_place_in_device_pixels_moves_onto_the_logical_display() {
        use super::{Place, on_display};
        use gpui::{Bounds, point, px, size};
        let place = Place { screen: "DISPLAY1".into(), geometry: [0, 0, 2400, 1350], rect: [600, 300, 1200, 675], scale: 1. };
        let display = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
        let logical = on_display(place, display);
        assert_eq!(logical.geometry, [0, 0, 1920, 1080], "125 %: the window covers the screen, not 2400 logical");
        assert_eq!(logical.rect, [480, 240, 960, 540]);
    }

    #[test]
    fn the_badge_sits_beside_the_region_or_alone_at_the_top() {
        use super::{Mode, badge_mode, badge_top};
        assert_eq!(badge_top(Mode::Frame, 100., 200., 1440.), Some(66.));
        assert_eq!(badge_top(Mode::Frame, 10., 200., 1440.), Some(216.), "no room above: below");
        assert_eq!(badge_top(Mode::Frame, 10., 1420., 1440.), None, "room in neither");
        assert_eq!(badge_top(Mode::Badge, 0., 1440., 1440.), Some(32.), "a whole screen: top center");
        assert_eq!(badge_top(Mode::Countdown, 0., 1440., 1440.), None);
        assert_eq!(badge_top(Mode::Part, 100., 200., 1440.), None, "one badge for all screens");
        assert_eq!(badge_mode(Mode::Frame, 0., 1440., 1440., true), Mode::Badge, "a region over the whole screen");
        assert_eq!(badge_mode(Mode::Frame, 0., 1440., 1440., false), Mode::Frame, "never where it would be recorded");
        assert_eq!(badge_mode(Mode::Frame, 100., 200., 1440., true), Mode::Frame, "room beside the region");
        assert_eq!(badge_mode(Mode::Part, 0., 1440., 1440., true), Mode::Part);
    }

    #[test]
    fn the_countdown_disc_follows_the_recorded_target() {
        use super::disc;
        assert_eq!(disc(2560., 1440., true, None), 220., "a whole screen is capped");
        assert!((disc(2560., 1440., true, Some([1000., 600.])) - 252.).abs() < 0.01, "a window is sized like a region of its size");
        assert_eq!(disc(2560., 1440., true, Some([50., 30.])), 40.);
        assert_eq!(disc(2560., 1440., true, Some([0., 0.])), 220.);
        assert_eq!(disc(80., 60., false, None), 40.);
    }
}
