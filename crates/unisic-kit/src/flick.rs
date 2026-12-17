// MiddleScroll for a gpui scroll view: a held middle button scrolls at a speed set by
// how far the pointer is from the press. Only the vertical axis: the views that use it
// scroll down and never across. The wheel is gpui's own (the fork's eased glide).
use gpui::{
    DispatchPhase, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, Styled,
    canvas, point, px,
};
use std::{cell::RefCell, rc::Rc, time::Instant};

/// Middle-button speed, in px/s per px of the pointer from the press.
const GAIN: f32 = 10.;
/// A stalled frame moves the view as far as this much time would, no further.
const MAX_FRAME: f32 = 0.1;

/// Where a view is: scrolled `y` down from the top, at most `max`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    y: f32,
    max: f32,
}

impl Span {
    fn of(handle: &ScrollHandle) -> Self {
        Self { y: -f32::from(handle.offset().y), max: f32::from(handle.max_offset().y) }
    }
}

#[derive(Debug, Default)]
struct Middle {
    /// The press and the pointer now, in window coordinates.
    held: Option<(f32, f32)>,
    last_tick: Option<Instant>,
}

impl Middle {
    /// One frame, `dt` seconds after the last: where the view goes, if it moves.
    fn tick(&self, dt: f32, s: Span) -> Option<f32> {
        let (origin, at) = self.held?;
        (s.max > 0.).then(|| (s.y + (at - origin) * GAIN * dt.clamp(0., MAX_FRAME)).clamp(0., s.max))
    }
}

/// The middle-button scrolling of one scroll view, kept by the view's owner.
#[derive(Clone)]
pub struct Flick {
    handle: ScrollHandle,
    middle: Rc<RefCell<Middle>>,
}

impl Flick {
    pub fn new(handle: &ScrollHandle) -> Self {
        Self { handle: handle.clone(), middle: Rc::default() }
    }

    /// An empty layer, placed after the scroll view, that takes the view's middle button
    /// and moves it a frame at a time while the button is held.
    pub fn layer(&self) -> impl IntoElement {
        let (handle, middle) = (self.handle.clone(), self.middle.clone());
        canvas(
            {
                let handle = handle.clone();
                move |_, window, _| window.insert_hitbox(handle.bounds(), HitboxBehavior::Normal)
            },
            move |_, over, window, _| {
                let view = window.current_view();
                {
                    let mut m = middle.borrow_mut();
                    if m.held.is_some() {
                        let now = Instant::now();
                        let dt = m.last_tick.map_or(0., |t| now.saturating_duration_since(t).as_secs_f32());
                        m.last_tick = Some(now);
                        if let Some(y) = m.tick(dt, Span::of(&handle)) {
                            handle.set_offset(point(handle.offset().x, px(-y)));
                        }
                        window.request_animation_frame();
                    }
                }
                let m = middle.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && over.is_hovered(window) && e.button == MouseButton::Middle {
                        let y = y_of(e.position);
                        *m.borrow_mut() = Middle { held: Some((y, y)), last_tick: Some(Instant::now()) };
                        cx.notify(view);
                    }
                });
                let m = middle.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, _| {
                    let mut m = m.borrow_mut();
                    if phase == DispatchPhase::Capture
                        && let Some((origin, _)) = m.held
                    {
                        // A release outside the window never arrives; the next move tells.
                        m.held = (e.pressed_button == Some(MouseButton::Middle)).then_some((origin, y_of(e.position)));
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Middle {
                        middle.borrow_mut().held = None;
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

    const VIEW: Span = Span { y: 0., max: 5000. };
    const FRAME: f32 = 0.016;

    #[test]
    fn the_middle_button_scrolls_by_how_far_the_pointer_is_from_the_press() {
        let mut m = Middle { held: Some((300., 300.)), last_tick: None };
        assert_eq!(m.tick(FRAME, VIEW), Some(0.));
        m.held = Some((300., 350.));
        let y = m.tick(FRAME, Span { y: 1000., ..VIEW }).expect("moves");
        assert!((y - (1000. + 50. * GAIN * FRAME)).abs() < 1e-3, "{y}");
        m.held = Some((300., 0.));
        assert_eq!(m.tick(FRAME, Span { y: 10., ..VIEW }), Some(0.));
        // A stalled frame moves no further than MAX_FRAME would; a view that fits never moves.
        assert_eq!(m.tick(5., Span { y: 5000., ..VIEW }), Some(5000. - 300. * GAIN * MAX_FRAME));
        assert_eq!(m.tick(FRAME, Span { y: 0., max: 0. }), None);
    }
}
