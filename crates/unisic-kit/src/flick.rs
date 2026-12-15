// WheelBoost and MiddleScroll for a gpui scroll view. A wheel notch moves a fixed step
// that grows on a fast spin and glides in; a touchpad keeps its own 1:1 deltas; a held
// middle button scrolls at a speed set by how far the pointer is from the press. Only
// the vertical axis: the views that use it scroll down and never across.
use gpui::{
    App, DispatchPhase, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, ScrollHandle, Styled, Window, canvas, point, px,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

/// Pixels scrolled per wheel notch.
const STEP: f32 = 220.;
/// Ceiling of the fast-spin multiplier.
const MAX_BOOST: f32 = 3.;
/// A notch this soon after the previous one counts as part of a spin.
const BOOST_WINDOW: Duration = Duration::from_millis(300);
/// How much of the multiplier one full notch adds.
const BOOST_PER_NOTCH: f32 = 0.5;
/// Glide of a wheel step: about 95% of it has landed after this many ms.
const SETTLE_MS: f32 = 110.;
/// The original's timer interval, the shortest glide it allows.
const TICK_MS: f32 = 16.;
/// Middle-button speed, in px/s per px of the pointer from the press.
const GAIN: f32 = 10.;
/// A wheel detent as gpui reports it: 3 lines on Linux (SCROLL_LINES) and Windows' default.
const LINES_PER_NOTCH: f32 = 3.;
/// A stalled frame moves the view as far as this much time would, no further.
const MAX_FRAME: f32 = 0.1;

/// Where a view is: scrolled `y` down from the top, at most `max`, `height` tall.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    y: f32,
    max: f32,
    height: f32,
}

impl Span {
    fn of(handle: &ScrollHandle) -> Self {
        Self { y: -f32::from(handle.offset().y), max: f32::from(handle.max_offset().y), height: f32::from(handle.bounds().size.height) }
    }

    fn scrolls(&self) -> bool {
        self.max > 0.
    }

    fn clamp(&self, y: f32) -> f32 {
        y.clamp(0., self.max.max(0.))
    }
}

#[derive(Debug)]
struct Glide {
    boost: f32,
    last_notch: Option<Instant>,
    target: f32,
    /// The last place this put the view: anything else means someone else scrolled it.
    written: f32,
    gliding: bool,
    /// The middle button's press and the pointer now, in window coordinates.
    middle: Option<(f32, f32)>,
    last_tick: Option<Instant>,
}

impl Default for Glide {
    fn default() -> Self {
        Self { boost: 1., last_notch: None, target: 0., written: 0., gliding: false, middle: None, last_tick: None }
    }
}

impl Glide {
    fn active(&self) -> bool {
        self.gliding || self.middle.is_some()
    }

    fn hijacked(&self, s: Span) -> bool {
        s.scrolls() && (s.y - self.written).abs() > 1.
    }

    /// Wheel notches, `lines` as gpui gives them: positive is up.
    fn notch(&mut self, lines: Point<f32>, now: Instant, s: Span) {
        let notches = lines.x.abs().max(lines.y.abs()) / LINES_PER_NOTCH;
        self.boost = match self.last_notch {
            Some(last) if now.saturating_duration_since(last) <= BOOST_WINDOW => (self.boost + BOOST_PER_NOTCH * notches).min(MAX_BOOST),
            _ => 1.,
        };
        self.last_notch = Some(now);
        let dy = lines.y / LINES_PER_NOTCH * (STEP * self.boost).min(s.height * 0.9);
        // A fresh glide starts from where the view is; a running one adds up, so notches
        // faster than it settles do not each lose what the last had left to cover.
        if !self.gliding || self.hijacked(s) {
            (self.target, self.written) = (s.y, s.y);
            self.last_tick = Some(now);
        }
        self.target = s.clamp(self.target - dy);
        self.gliding = true;
    }

    /// A touchpad's pixels, which the view applies 1:1 itself.
    fn pixels(&mut self) {
        self.boost = 1.;
        self.gliding = false;
    }

    /// Any press freezes the view, so a click cannot have its target slide away under it.
    fn press(&mut self, button: MouseButton, y: f32, now: Instant) {
        self.gliding = false;
        if button == MouseButton::Middle {
            self.middle = Some((y, y));
            self.last_tick = Some(now);
        }
    }

    /// One frame, `dt` seconds after the last: where the view goes, if it moves.
    fn tick(&mut self, dt: f32, s: Span) -> Option<f32> {
        let dt = dt.clamp(0., MAX_FRAME);
        if let Some((origin, at)) = self.middle {
            return s.scrolls().then(|| s.clamp(s.y + (at - origin) * GAIN * dt));
        }
        if !self.gliding {
            return None;
        }
        if self.hijacked(s) {
            self.gliding = false;
            return None;
        }
        // Re-clamped each frame: a list that shrinks mid-glide moves its end under the target.
        self.target = s.clamp(self.target);
        let rest = if s.scrolls() { self.target - s.y } else { 0. };
        let y = if rest.abs() < 0.5 {
            self.gliding = false;
            self.target
        } else {
            let k = 1. - 0.05f32.powf(dt * 1000. / SETTLE_MS.max(TICK_MS));
            s.y + rest * k
        };
        s.scrolls().then(|| {
            self.written = y;
            y
        })
    }
}

/// The wheel and middle-button scrolling of one scroll view, kept by the view's owner.
#[derive(Clone)]
pub struct Flick {
    handle: ScrollHandle,
    glide: Rc<RefCell<Glide>>,
}

impl Flick {
    pub fn new(handle: &ScrollHandle) -> Self {
        Self { handle: handle.clone(), glide: Rc::default() }
    }

    /// An empty layer, placed after the scroll view, that takes the view's wheel notches
    /// and middle button and moves it a frame at a time. `on_wheel` runs on each notch,
    /// which the view's own `on_scroll` no longer sees.
    pub fn layer(&self, on_wheel: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
        let (handle, glide) = (self.handle.clone(), self.glide.clone());
        canvas(
            {
                let handle = handle.clone();
                move |_, window, _| window.insert_hitbox(handle.bounds(), HitboxBehavior::Normal)
            },
            move |_, over, window, _| {
                let view = window.current_view();
                {
                    let mut g = glide.borrow_mut();
                    if g.active() {
                        let now = Instant::now();
                        let dt = g.last_tick.map_or(0., |t| now.saturating_duration_since(t).as_secs_f32());
                        g.last_tick = Some(now);
                        if let Some(y) = g.tick(dt, Span::of(&handle)) {
                            handle.set_offset(point(handle.offset().x, px(-y)));
                        }
                        if g.active() {
                            window.request_animation_frame();
                        }
                    }
                }
                let (g, hit, at) = (glide.clone(), over.clone(), handle.clone());
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !hit.should_handle_scroll(window) {
                        return;
                    }
                    match e.delta {
                        ScrollDelta::Pixels(_) => g.borrow_mut().pixels(),
                        ScrollDelta::Lines(lines) => {
                            g.borrow_mut().notch(lines, Instant::now(), Span::of(&at));
                            cx.stop_propagation();
                            on_wheel(window, cx);
                            cx.notify(view);
                        }
                    }
                });
                let g = glide.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && over.is_hovered(window) {
                        g.borrow_mut().press(e.button, y_of(e.position), Instant::now());
                        if e.button == MouseButton::Middle {
                            cx.notify(view);
                        }
                    }
                });
                let g = glide.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, _| {
                    let mut g = g.borrow_mut();
                    if phase == DispatchPhase::Capture
                        && let Some((origin, _)) = g.middle
                    {
                        // A release outside the window never arrives; the next move tells.
                        g.middle = (e.pressed_button == Some(MouseButton::Middle)).then_some((origin, y_of(e.position)));
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Middle {
                        glide.borrow_mut().middle = None;
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }
}

fn y_of(p: Point<Pixels>) -> f32 {
    f32::from(p.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Span = Span { y: 0., max: 5000., height: 800. };
    const FRAME: f32 = TICK_MS / 1000.;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn down(notches: f32) -> Point<f32> {
        Point { x: 0., y: -notches * LINES_PER_NOTCH }
    }

    /// Runs the glide to rest from `s`, a frame of the original's timer at a time.
    fn settle(g: &mut Glide, mut s: Span) -> (Span, usize) {
        let mut frames = 0;
        while let Some(y) = g.tick(FRAME, s) {
            s.y = y;
            frames += 1;
            assert!(frames < 1000, "the glide never settles");
        }
        (s, frames)
    }

    #[test]
    fn one_notch_glides_one_step_and_rests_there() {
        let (mut g, t0) = (Glide::default(), Instant::now());
        g.notch(down(1.), t0, VIEW);
        let first = g.tick(FRAME, VIEW).expect("moves");
        // 1 - 0.05^(16/110) of the step lands on the first frame.
        assert!((first - STEP * (1. - 0.05f32.powf(TICK_MS / SETTLE_MS))).abs() < 0.01, "{first}");
        let (s, frames) = settle(&mut g, Span { y: first, ..VIEW });
        assert_eq!(s.y, STEP);
        // About 95% after 110 ms, at rest well within half a second.
        assert!(frames < 30, "{frames}");
        assert!(!g.active());
    }

    #[test]
    fn a_fast_spin_builds_the_boost_and_a_pause_drops_it() {
        let (mut g, t0) = (Glide::default(), Instant::now());
        for i in 0..6 {
            g.notch(down(1.), t0 + ms(100 * i), VIEW);
        }
        assert_eq!(g.boost, MAX_BOOST);
        g.notch(down(1.), t0 + ms(500 + 301), VIEW);
        assert_eq!(g.boost, 1.);
        // A detent sent as eight partial events bumps it once, not eight times.
        for i in 1..=8 {
            g.notch(down(1. / 8.), t0 + ms(801 + i), VIEW);
        }
        assert!((g.boost - 1.5).abs() < 1e-5, "{}", g.boost);
    }

    #[test]
    fn a_boosted_step_never_jumps_past_most_of_the_viewport() {
        let (mut g, t0) = (Glide::default(), Instant::now());
        let small = Span { height: 400., ..VIEW };
        for i in 0..3 {
            g.notch(down(1.), t0 + ms(10 * i), small);
        }
        // 220, then 330 at 1.5x, then 440 at 2x held to 90% of 400.
        assert_eq!(g.target, 220. + 330. + 360.);
    }

    #[test]
    fn notches_add_up_while_gliding_and_stop_at_the_end() {
        let (mut g, t0) = (Glide::default(), Instant::now());
        let s = Span { y: 4900., ..VIEW };
        g.notch(down(1.), t0, s);
        g.notch(down(1.), t0 + ms(400), s);
        assert_eq!(g.target, 5000.);
        let (end, _) = settle(&mut g, s);
        assert_eq!(end.y, 5000.);
        g.notch(Point { x: 0., y: 3. }, t0 + ms(1000), end);
        assert_eq!(g.target, 5000. - STEP);
    }

    #[test]
    fn someone_else_moving_the_view_ends_the_glide() {
        let (mut g, t0) = (Glide::default(), Instant::now());
        g.notch(down(1.), t0, VIEW);
        let y = g.tick(FRAME, VIEW).expect("moves");
        assert_eq!(g.tick(FRAME, Span { y: y + 40., ..VIEW }), None);
        assert!(!g.active());
    }

    #[test]
    fn a_touchpad_or_a_press_stops_the_glide_and_a_view_that_fits_never_moves() {
        let (mut g, t0) = (Glide::default(), Instant::now());
        g.notch(down(1.), t0, VIEW);
        g.notch(down(1.), t0 + ms(10), VIEW);
        g.pixels();
        assert_eq!((g.boost, g.active()), (1., false));
        g.notch(down(1.), t0 + ms(20), VIEW);
        g.press(MouseButton::Left, 0., t0);
        assert!(!g.active());
        let fits = Span { y: 0., max: 0., height: 800. };
        g.notch(down(1.), t0 + ms(30), fits);
        assert_eq!(g.tick(FRAME, fits), None);
    }

    #[test]
    fn the_middle_button_scrolls_by_how_far_the_pointer_is_from_the_press() {
        let mut g = Glide::default();
        g.press(MouseButton::Middle, 300., Instant::now());
        assert_eq!(g.tick(FRAME, VIEW), Some(0.));
        g.middle = Some((300., 350.));
        let y = g.tick(FRAME, Span { y: 1000., ..VIEW }).expect("moves");
        assert!((y - (1000. + 50. * GAIN * FRAME)).abs() < 1e-3, "{y}");
        g.middle = Some((300., 0.));
        assert_eq!(g.tick(FRAME, Span { y: 10., ..VIEW }), Some(0.));
    }
}
