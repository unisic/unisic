// QML's Behavior in gpui: a value that walks to each new target over a duration, so
// the kit can ease a knob or fade a colour without each control keeping its own state.
// Nothing requests a frame once the value has arrived.
use crate::theme::*;
use gpui::{
    AnyElement, App, Bounds, Div, DispatchPhase, Element, ElementId, FocusHandle, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, InteractiveElement, Interactivity, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Rgba, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Window, div, prelude::FluentBuilder, px,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

/// A value on its way from `from` to `to`, started at `start`.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
}

impl Tween {
    /// Already at `value`: the first frame of a control shows its state as is.
    pub fn new(value: f32, now: Instant) -> Self {
        Self { from: value, to: value, start: now }
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    fn progress(&self, now: Instant, dur: Duration) -> f32 {
        if dur.is_zero() {
            return 1.;
        }
        (now.saturating_duration_since(self.start).as_secs_f32() / dur.as_secs_f32()).min(1.)
    }

    pub fn value(&self, now: Instant, dur: Duration, ease: Ease) -> f32 {
        let t = self.progress(now, dur);
        if t >= 1. { self.to } else { self.from + (self.to - self.from) * ease(t) }
    }

    pub fn running(&self, now: Instant, dur: Duration) -> bool {
        self.from != self.to && self.progress(now, dur) < 1.
    }

    /// Heads for `to`, starting from wherever the value is now, as a Behavior does
    /// when its property changes in the middle of an animation.
    pub fn set(&mut self, to: f32, now: Instant, dur: Duration, ease: Ease) {
        if to != self.to {
            self.from = self.value(now, dur, ease);
            self.to = to;
            self.start = now;
        }
    }
}

/// ColorAnimation's blend: each channel, alpha included, `t` of the way from `a` to `b`.
pub fn mix(a: impl Into<Rgba>, b: impl Into<Rgba>, t: f32) -> Rgba {
    let (a, b) = (a.into(), b.into());
    let m = |x: f32, y: f32| x + (y - x) * t;
    Rgba { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) }
}

/// `c` fully transparent: the start of a fade-in that keeps its hue instead of
/// passing through black, which a fade from "transparent" would.
pub fn clear(c: Rgba) -> Rgba {
    Rgba { a: 0., ..c }
}

/// `x` eased by `ease` toward `on`, read off a linear 0..1 walk: one tween drives a
/// colour linearly and a position with its own curve, both from the same clock.
pub fn eased_toward(on: bool, x: f32, ease: Ease) -> f32 {
    if on { ease(x) } else { 1. - ease(1. - x) }
}

/// A background that is clear at rest, `hover` under the pointer and `on` when
/// selected, at `hovered` and `selected` of the way there.
pub fn state_bg(selected: f32, hovered: f32, on: Rgba, hover: Rgba) -> Rgba {
    mix(mix(clear(hover), hover, hovered), on, selected)
}

/// `el` fading in over `dur` the first frame it is drawn under `id`: a page, dialog or
/// flyout that opens instead of popping up. It plays again after a frame without `id`, so
/// a fresh id per page replays it; under reduced motion `el` shows at once.
pub fn appear<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>, dur: Duration, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return el.into_any_element();
    }
    gpui::AnimationExt::with_animation(el, id, gpui::Animation::new(dur).with_easing(OUT_CUBIC), |d, t| d.opacity(t)).into_any_element()
}

/// One `ms` round of a dot that pulses for as long as something runs. A window with it is
/// drawn 20 times a second, not at the screen's rate: enough for a fade this slow.
pub fn pulse(ms: u64) -> gpui::Animation {
    gpui::Animation::new(Duration::from_millis(ms)).repeat().with_max_fps(20.)
}

/// Builds an `Animated` around any element.
pub trait AnimateExt: IntoElement + Sized + 'static {
    /// Eases a value toward `target` in `dur`, handing it to `apply` every frame.
    fn ease_to(
        self,
        id: impl Into<ElementId>,
        target: f32,
        dur: Duration,
        ease: Ease,
        apply: impl FnOnce(Self, f32) -> Self + 'static,
    ) -> Animated<Self> {
        Animated {
            id: id.into(),
            child: Some(self),
            target,
            dur,
            ease,
            hover: false,
            depth: 0.,
            apply: Some(Box::new(move |e, v, _| apply(e, v))),
            keys: None,
            ring: None,
        }
    }

    /// `ease_to` with linear easing plus a second value that goes 0 to 1 in animFast
    /// while the pointer is over the element: a hover colour that fades, not snaps.
    fn fade(
        self,
        id: impl Into<ElementId>,
        target: f32,
        dur: Duration,
        apply: impl FnOnce(Self, f32, f32) -> Self + 'static,
    ) -> Animated<Self> {
        Animated { id: id.into(), child: Some(self), target, dur, ease: LINEAR, hover: true, depth: 0., apply: Some(Box::new(apply)), keys: None, ring: None }
    }

    /// gpui's `hover`, faded: the background, border and text colours `hover` sets are
    /// reached in animFast from the ones the element has at rest, and left the same way.
    /// The element's own id names the animation, so it needs one before this call.
    fn hover_fade(mut self, hover: impl FnOnce(StyleRefinement) -> StyleRefinement + 'static) -> Animated<Self>
    where
        Self: Styled + InteractiveElement,
    {
        let id = self.interactivity().element_id.clone();
        debug_assert!(id.is_some(), "hover_fade on an element without an id");
        self.fade(id.unwrap_or(ElementId::Name("hover".into())), 0., Duration::ZERO, move |mut e, _, h| {
            let to = hover(StyleRefinement::default());
            let solid = |f: &Option<gpui::Fill>| f.as_ref().and_then(|f| f.color()).and_then(|b| b.as_solid()).map(Rgba::from);
            let s = e.style();
            if let Some(to) = solid(&to.background) {
                s.background = Some(mix(solid(&s.background).unwrap_or(clear(to)), to, h).into());
            }
            if let Some(to) = to.border_color.map(Rgba::from) {
                s.border_color = Some(mix(s.border_color.map_or(clear(to), Rgba::from), to, h).into());
            }
            if let Some(to) = to.text.color.map(Rgba::from) {
                // Text with no colour of its own inherits one this element cannot see.
                match s.text.color.map(Rgba::from) {
                    Some(from) => s.text.color = Some(mix(from, to, h).into()),
                    None if h > 0. => s.text.color = Some(to.into()),
                    None => {}
                }
            }
            e
        })
    }
}

impl<E: IntoElement + 'static> AnimateExt for E {}

type Apply<E> = Box<dyn FnOnce(E, f32, f32) -> E>;
/// Puts the focus handle and the ring, at the opacity given, on the built element.
type Keys<E> = Box<dyn FnOnce(E, &FocusHandle, f32) -> E>;

/// The element `ease_to` and `fade` return. Styling and listeners pass through to the
/// wrapped element, so a call site chains on it as before.
pub struct Animated<E> {
    id: ElementId,
    child: Option<E>,
    target: f32,
    dur: Duration,
    ease: Ease,
    hover: bool,
    depth: f32,
    apply: Option<Apply<E>>,
    keys: Option<Keys<E>>,
    ring: Option<(Rc<Ring>, usize, bool)>,
}

/// The Tab stops of one group that is a single stop (QML's FocusScope around a row of
/// dots): Tab lands on the entry item, the arrows move the keyboard inside. Kept by the
/// view over frames; holds one handle per item of the group.
#[derive(Default)]
pub struct Ring(RefCell<Vec<FocusHandle>>);

impl Ring {
    /// `own` as item `i`'s handle: the group's stop while it has the keyboard, and the
    /// entry item the stop while the keyboard is elsewhere.
    fn place(&self, own: FocusHandle, i: usize, entry: bool, window: &Window) -> FocusHandle {
        let mut all = self.0.borrow_mut();
        let inside = all.iter().any(|f| f.is_focused(window));
        let stop = if inside { own.is_focused(window) } else { entry };
        let own = own.tab_stop(stop);
        match all.get_mut(i) {
            Some(slot) => *slot = own.clone(),
            None => all.push(own.clone()),
        }
        own
    }

    /// Drops the handles past the group's `count` items.
    pub fn keep(&self, count: usize) {
        self.0.borrow_mut().truncate(count);
    }

    /// Moves the keyboard from item `i` by `by` items; stays at the ends.
    pub fn step(&self, i: usize, by: isize, window: &mut Window, cx: &mut App) {
        let to = i.checked_add_signed(by).and_then(|to| self.0.borrow().get(to).cloned());
        if let Some(to) = to {
            window.focus(&to, cx);
        }
    }
}

impl<E> Animated<E> {
    /// Makes the control item `i` of `ring`, not a Tab stop of its own; `entry` marks the
    /// item Tab lands on. After `tab_stop`.
    pub fn in_ring(mut self, ring: &Rc<Ring>, i: usize, entry: bool) -> Self {
        self.ring = Some((ring.clone(), i, entry));
        self
    }

    /// QML's pressed `scale`: the element is drawn `depth` smaller around its centre while
    /// the left button is held on it, easing with OutBack in animFast. Only after `fade`.
    pub fn pressed(mut self, depth: f32) -> Self {
        self.depth = depth;
        self
    }
}

/// What `kit::disabled` asks of the control it covers.
pub trait Inert: Sized {
    /// Stops reacting to the pointer.
    fn inert(self) -> Self {
        self
    }
}

impl Inert for gpui::Div {}
impl Inert for gpui::Stateful<gpui::Div> {}

// Its hitbox lies over the child's, and so over the layer `disabled` puts there.
// A control that does not apply leaves the Tab chain too (activeFocusOnTab: enabled).
impl<E> Inert for Animated<E> {
    fn inert(mut self) -> Self {
        (self.hover, self.depth, self.keys) = (false, 0., None);
        self
    }
}

impl Animated<Stateful<Div>> {
    /// activeFocusOnTab with UFocusRing: Tab reaches the control, Enter and Space click
    /// it, and a 2 px accent ring shows while it has the keyboard. A press does not
    /// focus it, as in QML. `inset` and `radius` place the ring in the control's padding
    /// box (inside its border); a negative inset draws it outside.
    pub fn tab_stop(mut self, inset: f32, radius: f32) -> Self {
        self.keys = Some(Box::new(move |mut d, focus, ring| {
            // The ring needs a positioned host; a caller's `absolute` already is one.
            if d.style().position.is_none() {
                d = d.relative();
            }
            d.track_focus(focus)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    // Keeps the keyboard where it is, except in a text field: a press on a
                    // control leaves that, as the window's own focus took it before.
                    window.prevent_default();
                    crate::input::leave_text_field(window, cx);
                })
                .when(ring > 0., |d| d.child(focus_ring(inset, radius).opacity(ring)))
        }));
        self
    }
}

/// UFocusRing, `inset` into its host's padding box.
pub fn focus_ring(inset: f32, radius: f32) -> Div {
    div().absolute().inset(px(inset)).rounded(px(radius)).border_2().border_color(ACCENT_FULL)
}

/// The middle of a box as it is painted: gpui puts each edge on a device pixel, and the
/// paint scale works on those, so a box on a half pixel is scaled around its painted centre.
fn painted_centre(lo: f32, size: f32, sf: f32) -> f32 {
    // gpui's round_half_toward_zero.
    let snap = |v: f32| ((v * sf).abs() - 0.5).ceil().copysign(v) / sf;
    (snap(lo) + snap(lo + size)) / 2.
}

struct AnimState {
    value: Tween,
    hover: Tween,
    press: Tween,
    /// The Tab stop's handle and its ring's opacity, for a control with `tab_stop`.
    focus: Option<FocusHandle>,
    ring: Tween,
    /// Pointer over the element, left button held on it.
    pointer: Rc<(Cell<bool>, Cell<bool>)>,
}

impl<E: IntoElement + 'static> Element for Animated<E> {
    type RequestLayoutState = (AnyElement, Rc<(Cell<bool>, Cell<bool>)>, f32);
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let now = Instant::now();
        let (target, dur, ease) = (self.target, self.dur, self.ease);
        let calm = cx.reduce_motion();
        let keys = self.keys.is_some();
        let ring = self.ring.take();
        let ((v, h, p, pointer), focus) = window.with_element_state(global_id.unwrap(), |state: Option<AnimState>, window| {
            let mut s = state.unwrap_or_else(|| AnimState {
                value: Tween::new(target, now),
                hover: Tween::new(0., now),
                press: Tween::new(0., now),
                focus: None,
                ring: Tween::new(0., now),
                pointer: Rc::default(),
            });
            let focus = keys.then(|| {
                let own = s.focus.get_or_insert_with(|| cx.focus_handle().tab_stop(true)).clone();
                match &ring {
                    Some((ring, i, entry)) => ring.place(own, *i, *entry, window),
                    None => own,
                }
            });
            let ring_to = f32::from(u8::from(focus.as_ref().is_some_and(|f| f.is_focused(window))));
            let hover_to = f32::from(u8::from(s.pointer.0.get()));
            let press_to = f32::from(u8::from(s.pointer.1.get()));
            s.value.set(target, now, dur, ease);
            s.hover.set(hover_to, now, ANIM_FAST, LINEAR);
            s.press.set(press_to, now, ANIM_FAST, OUT_BACK);
            s.ring.set(ring_to, now, ANIM_FAST, LINEAR);
            let out = if calm {
                (target, hover_to, press_to, s.pointer.clone())
            } else {
                if [s.hover, s.press, s.ring].iter().any(|t| t.running(now, ANIM_FAST)) || s.value.running(now, dur) {
                    window.request_animation_frame();
                }
                (
                    s.value.value(now, dur, ease),
                    s.hover.value(now, ANIM_FAST, LINEAR),
                    s.press.value(now, ANIM_FAST, OUT_BACK),
                    s.pointer.clone(),
                )
            };
            let ring = if calm { ring_to } else { s.ring.value(now, ANIM_FAST, LINEAR) };
            ((out, focus.map(|f| (f, ring))), s)
        });
        let apply = self.apply.take().expect("laid out once");
        let mut el = apply(self.child.take().expect("laid out once"), v, h);
        if let (Some(keys), Some((focus, ring))) = (self.keys.take(), focus) {
            el = keys(el, &focus, ring);
        }
        let mut el = el.into_any_element();
        (el.request_layout(window, cx), (el, pointer, 1. - self.depth * p))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (el, ..): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Hitbox> {
        el.prepaint(window, cx);
        // Over the child, so an occluding child does not hide it; Normal lets the
        // pointer through to the child's own hitbox.
        self.hover.then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (el, pointer, scale): &mut Self::RequestLayoutState,
        hitbox: &mut Option<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let sf = window.scale_factor();
        let origin = gpui::point(
            gpui::px(painted_centre(bounds.left().into(), bounds.size.width.into(), sf)),
            gpui::px(painted_centre(bounds.top().into(), bounds.size.height.into(), sf)),
        );
        window.with_paint_scale(*scale, origin, |window| el.paint(window, cx));
        if let Some(hitbox) = hitbox.take() {
            // Content scrolled under a still pointer moves no mouse, so check here too.
            if hitbox.is_hovered(window) != pointer.0.get() {
                pointer.0.set(!pointer.0.get());
                window.request_animation_frame();
            }
            let view = window.current_view();
            let (at, over) = (pointer.clone(), hitbox.clone());
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && over.is_hovered(window) != at.0.get() {
                    at.0.set(!at.0.get());
                    cx.notify(view);
                }
            });
            let at = pointer.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && e.button == MouseButton::Left && hitbox.is_hovered(window) {
                    at.1.set(true);
                    cx.notify(view);
                }
            });
            let at = pointer.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && e.button == MouseButton::Left && at.1.get() {
                    at.1.set(false);
                    cx.notify(view);
                }
            });
        }
    }
}

impl<E: Styled> Styled for Animated<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.child.as_mut().expect("styled before layout").style()
    }
}

impl<E: InteractiveElement> InteractiveElement for Animated<E> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.child.as_mut().expect("built before layout").interactivity()
    }
}

impl<E: StatefulInteractiveElement> StatefulInteractiveElement for Animated<E> {}

impl<E: ParentElement> ParentElement for Animated<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        if let Some(child) = self.child.as_mut() {
            child.extend(elements);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_box_on_a_half_pixel_scales_around_its_painted_centre() {
        assert_eq!(super::painted_centre(285.5, 34., 1.), 302.);
        assert_eq!(super::painted_centre(285., 34., 1.), 302.);
        assert_eq!(super::painted_centre(285.25, 34., 2.), 302.);
        assert_eq!(super::painted_centre(285.5, 34., 2.), 302.5);
    }

    use super::*;

    #[test]
    fn tween_walks_to_target_and_stops() {
        let t0 = Instant::now();
        let mut t = Tween::new(0., t0);
        assert!(!t.running(t0, ANIM_FAST));
        t.set(10., t0, ANIM_FAST, LINEAR);
        let mid = t0 + ANIM_FAST / 2;
        assert!((t.value(mid, ANIM_FAST, LINEAR) - 5.).abs() < 0.01);
        assert!(t.running(mid, ANIM_FAST));
        let end = t0 + ANIM_FAST;
        assert_eq!(t.value(end, ANIM_FAST, LINEAR), 10.);
        assert!(!t.running(end, ANIM_FAST));
    }

    #[test]
    fn tween_turns_back_from_where_it_is() {
        let t0 = Instant::now();
        let mut t = Tween::new(0., t0);
        t.set(1., t0, ANIM_MED, LINEAR);
        let mid = t0 + ANIM_MED / 2;
        t.set(0., mid, ANIM_MED, LINEAR);
        // No jump: the reversed walk starts at the half-way value.
        assert!((t.value(mid, ANIM_MED, LINEAR) - 0.5).abs() < 0.01);
        assert_eq!(t.value(mid + ANIM_MED, ANIM_MED, LINEAR), 0.);
    }

    #[test]
    fn mix_blends_every_channel() {
        let a = Rgba { r: 0., g: 0.2, b: 1., a: 0. };
        let b = Rgba { r: 1., g: 0.4, b: 0., a: 1. };
        let m = mix(a, b, 0.5);
        assert_eq!((m.r, m.b, m.a), (0.5, 0.5, 0.5));
        assert!((m.g - 0.3).abs() < 1e-6);
    }

    #[test]
    fn eased_toward_keeps_the_curve_in_both_directions() {
        // Off: the walk runs 1 to 0 and the knob still overshoots past its end.
        assert_eq!((eased_toward(false, 1., SWITCH_EASE), eased_toward(false, 0., SWITCH_EASE)), (1., 0.));
        assert!(eased_toward(false, 0.2, SWITCH_EASE) < 0.);
        assert!(eased_toward(true, 0.8, SWITCH_EASE) > 1.);
    }

    #[test]
    fn state_bg_selected_hides_hover() {
        let (on, hover) = (Rgba { r: 1., g: 0., b: 0., a: 1. }, Rgba { r: 0., g: 0., b: 1., a: 0.5 });
        assert_eq!(state_bg(0., 0., on, hover).a, 0.);
        assert_eq!(state_bg(0., 1., on, hover), hover);
        assert_eq!(state_bg(1., 1., on, hover), on);
    }
}
