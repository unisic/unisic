//! Figma / Paper-style numeric scrub field: click to type an exact number, click and
//! drag horizontally to scrub, scroll the wheel on hover, or press Up/Down arrows (Shift
//! for 10x steps). Works identically on Linux, Windows and macOS.

use crate::{
    anim::*,
    input::Typing,
    kit::txt,
    theme::*,
};
use gpui::{
    AccessibleAction, App, CursorStyle, DispatchPhase, ElementId, FocusHandle,
    HitboxBehavior, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    RenderOnce, Role, ScrollDelta, ScrollEvent, SharedString, Stateful, Styled, Window,
    accesskit::ActionData, canvas, div, prelude::*, px,
};
use std::rc::Rc;

/// Drag distance in screen pixels before a press becomes a horizontal scrub instead of a
/// click that opens text editing.
const DRAG_THRESHOLD: f32 = 3.;

/// Formats a numeric value cleanly (whole numbers without decimals, otherwise 1 decimal).
fn format_num(v: f32) -> String {
    let r = (v * 10.).round() / 10.;
    if r.fract() == 0. {
        format!("{}", r as i64)
    } else {
        format!("{r:.1}")
    }
}

/// Parses typed text into a clamped number, returning `None` if empty or invalid.
pub(crate) fn parse_num(text: &str, (lo, hi): (f32, f32)) -> Option<f32> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let v: f32 = trimmed.parse().ok()?;
    v.is_finite().then(|| v.clamp(lo, hi.max(lo)))
}

/// Computes the next scrubbed value from a horizontal drag delta.
pub(crate) fn scrub_value(start_val: f32, dx: f32, (lo, hi): (f32, f32), step: f32, px_per_step: f32, shift: bool, alt: bool) -> f32 {
    let sens = if shift {
        (px_per_step / 4.).max(0.5)
    } else if alt {
        px_per_step * 2.
    } else {
        px_per_step.max(0.5)
    };
    let steps = (dx / sens).round();
    (start_val + steps * step).clamp(lo, hi.max(lo))
}

/// Extracts a signed vertical scroll direction (-1, 0, +1) from a platform scroll delta.
fn scroll_dir(delta: ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Lines(d) => {
            if d.y != 0. { d.y.signum() } else if d.x != 0. { d.x.signum() } else { 0. }
        }
        ScrollDelta::Pixels(d) => {
            let (x, y) = (f32::from(d.x), f32::from(d.y));
            if y.abs() >= 1. { y.signum() } else if x.abs() >= 1. { x.signum() } else { 0. }
        }
        ScrollDelta::Pages(d) => {
            if d.y != 0. { d.y.signum() } else { 0. }
        }
    }
}

struct NumberState {
    focus: FocusHandle,
    editing: bool,
    typed: String,
    selected_all: bool,
    /// `(start_x, start_value, moved)` while left mouse button is held on the field.
    drag: Option<(f32, f32, bool)>,
    was_focused: bool,
}

impl NumberState {
    fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            editing: false,
            typed: String::new(),
            selected_all: false,
            drag: None,
            was_focused: false,
        }
    }
}

/// A compact numeric input with click-to-type, horizontal click-and-drag scrubbing,
/// scroll-wheel stepping, and Up/Down arrow key stepping.
pub fn number_field(id: impl Into<ElementId>, value: f32, range: (f32, f32)) -> NumberField {
    let id = id.into();
    NumberField {
        id: id.clone(),
        base: div()
            .id(id)
            .role(Role::SpinButton)
            .w(px(86.))
            .h(px(30.))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .px(px(10.))
            .gap(px(4.))
            .rounded(px(RADIUS_S))
            .bg(rgb(PRIMARY))
            .border_1(),
        value,
        range,
        step: 1.,
        sensitivity: 2.5,
        unit: SharedString::default(),
        on_change: None,
    }
}

#[derive(IntoElement)]
pub struct NumberField {
    id: ElementId,
    base: Stateful<gpui::Div>,
    value: f32,
    range: (f32, f32),
    step: f32,
    sensitivity: f32,
    unit: SharedString,
    on_change: Option<Rc<dyn Fn(f32, &mut Window, &mut App)>>,
}

impl NumberField {
    /// Unit suffix displayed muted on the right (e.g. `"px"`, `"%"`, `"x"`).
    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = unit.into();
        self
    }

    /// Increment per arrow key / wheel notch / scrub step (default `1.`).
    pub fn step(mut self, step: f32) -> Self {
        self.step = step.max(0.01);
        self
    }

    /// Screen pixels of horizontal drag per step (default `2.5`).
    pub fn sensitivity(mut self, px_per_step: f32) -> Self {
        self.sensitivity = px_per_step.max(0.5);
        self
    }

    /// Accessible name for screen readers.
    pub fn named(mut self, name: impl Into<SharedString>) -> Self {
        self.base = self.base.aria_label(name);
        self
    }

    /// Called whenever the value changes via scrub, scroll, arrow keys, or typed commit.
    pub fn on_change(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl Styled for NumberField {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for NumberField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let NumberField { id, base, value, range, step, sensitivity, unit, on_change } = self;
        let (lo, hi) = (range.0, range.1.max(range.0));
        let state = window.use_keyed_state(id.clone(), cx, |_, cx| NumberState::new(cx));

        let focus = state.read(cx).focus.clone();
        let focused = focus.is_focused(window);
        if focused {
            cx.set_global(Typing(focus.clone()));
        }

        // Commit on blur (e.g. Tab away or click elsewhere).
        let lost_focus = state.read(cx).was_focused && !focused;
        if lost_focus {
            let commit_val = state.update(cx, |s, _| {
                s.was_focused = false;
                if s.editing {
                    s.editing = false;
                    s.selected_all = false;
                    parse_num(&s.typed, (lo, hi))
                } else {
                    None
                }
            });
            if let (Some(v), Some(cb)) = (commit_val, &on_change)
                && (v - value).abs() > 1e-4
            {
                cb(v, window, cx);
            }
        } else if focused && !state.read(cx).was_focused {
            state.update(cx, |s, _| s.was_focused = true);
        }

        let (editing, typed, selected_all, dragging) = {
            let s = state.read(cx);
            (s.editing, s.typed.clone(), s.selected_all, s.drag.is_some())
        };
        let scrubbing = state.read(cx).drag.is_some_and(|(_, _, moved)| moved);
        let active = editing || scrubbing;
        let display = if editing { typed } else { format_num(value) };

        let emit: Rc<dyn Fn(f32, &mut Window, &mut App)> = {
            let on_change = on_change.clone();
            Rc::new(move |next, window, cx| {
                if let Some(cb) = &on_change {
                    cb(next.clamp(lo, hi), window, cx);
                }
            })
        };

        // Keyboard handling: Up/Down arrows step, digits type, Enter commits, Escape cancels.
        let key_state = state.clone();
        let key_emit = emit.clone();
        let on_key = move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            let m = &e.keystroke.modifiers;
            let k = e.keystroke.key.as_str();
            let mult = if m.shift { 10. } else { 1. };

            match k {
                "up" | "down" | "left" | "right" | "pageup" | "pagedown" | "home" | "end" if !m.control && !m.alt && !m.platform => {
                    let is_editing = key_state.read(cx).editing;
                    if is_editing && matches!(k, "left" | "right" | "home" | "end") {
                        return;
                    }
                    let cur = {
                        let s = key_state.read(cx);
                        if s.editing { parse_num(&s.typed, (lo, hi)).unwrap_or(value) } else { value }
                    };
                    let next = match k {
                        "up" | "right" => (cur + step * mult).clamp(lo, hi),
                        "down" | "left" => (cur - step * mult).clamp(lo, hi),
                        "pageup" => (cur + 10. * step).clamp(lo, hi),
                        "pagedown" => (cur - 10. * step).clamp(lo, hi),
                        "home" => lo,
                        "end" => hi,
                        _ => unreachable!(),
                    };
                    key_state.update(cx, |s, cx| {
                        if s.editing {
                            s.typed = format_num(next);
                            s.selected_all = true;
                        }
                        cx.notify();
                    });
                    key_emit(next, window, cx);
                    cx.stop_propagation();
                }
                "enter" | "space" => {
                    let commit = key_state.update(cx, |s, cx| {
                        if s.editing {
                            if k == "space" {
                                return None;
                            }
                            s.editing = false;
                            s.selected_all = false;
                            cx.notify();
                            Some(parse_num(&s.typed, (lo, hi)))
                        } else {
                            s.editing = true;
                            s.typed = format_num(value);
                            s.selected_all = true;
                            cx.notify();
                            None
                        }
                    });
                    if let Some(parsed) = commit {
                        if let Some(v) = parsed {
                            key_emit(v, window, cx);
                        }
                        window.blur(cx);
                    }
                    cx.stop_propagation();
                }
                "escape" => {
                    key_state.update(cx, |s, cx| {
                        s.editing = false;
                        s.selected_all = false;
                        cx.notify();
                    });
                    window.blur(cx);
                    cx.stop_propagation();
                }
                "backspace" | "delete" if !m.control && !m.platform => {
                    key_state.update(cx, |s, cx| {
                        if !s.editing {
                            s.editing = true;
                            s.typed = format_num(value);
                            s.selected_all = false;
                        }
                        if s.selected_all {
                            s.typed.clear();
                            s.selected_all = false;
                        } else {
                            s.typed.pop();
                        }
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
                "a" if crate::kit::cmd(m) => {
                    key_state.update(cx, |s, cx| {
                        if s.editing {
                            s.selected_all = true;
                            cx.notify();
                        }
                    });
                    cx.stop_propagation();
                }
                _ if !m.control && !m.alt && !m.platform => {
                    let ch = e.keystroke.key_char.as_deref().and_then(|s| s.chars().next()).or_else(|| {
                        (k.len() == 1).then(|| k.chars().next()).flatten()
                    });
                    let Some(c) = ch else { return };
                    let allowed = c.is_ascii_digit()
                        || (c == '-' && lo < 0.)
                        || (c == '.' && step.fract() != 0.);
                    if !allowed {
                        return;
                    }
                    key_state.update(cx, |s, cx| {
                        if !s.editing || s.selected_all {
                            s.editing = true;
                            s.typed.clear();
                            s.selected_all = false;
                        }
                        if c == '-' && !s.typed.is_empty() {
                            return;
                        }
                        if c == '.' && s.typed.contains('.') {
                            return;
                        }
                        if s.typed.len() < 8 {
                            s.typed.push(c);
                        }
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
                _ => {}
            }
        };

        // Window-level pointer tracking so horizontal scrubbing keeps going smoothly
        // even after the cursor leaves the 86x30 box.
        let pointer = {
            let state = state.clone();
            let focus = focus.clone();
            let emit = emit.clone();
            let cursor = if editing && !scrubbing { CursorStyle::IBeam } else { CursorStyle::ResizeLeftRight };
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    window.set_cursor_style(cursor, &hitbox);

                    // Mouse down: inside starts a scrub/click; outside commits & blurs if editing.
                    {
                        let (state, focus, emit, hitbox) = (state.clone(), focus.clone(), emit.clone(), hitbox.clone());
                        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            if hitbox.is_hovered(window) {
                                if e.button == MouseButton::Left {
                                    cx.stop_propagation();
                                    if state.read(cx).editing {
                                        state.update(cx, |s, cx| {
                                            s.selected_all = false;
                                            cx.notify();
                                        });
                                    } else {
                                        state.update(cx, |s, cx| {
                                            s.drag = Some((f32::from(e.position.x), value, false));
                                            cx.notify();
                                        });
                                    }
                                }
                            } else if state.read(cx).editing {
                                let parsed = state.update(cx, |s, cx| {
                                    s.editing = false;
                                    s.selected_all = false;
                                    cx.notify();
                                    parse_num(&s.typed, (lo, hi))
                                });
                                if let Some(v) = parsed {
                                    emit(v, window, cx);
                                }
                                if focus.is_focused(window) {
                                    window.blur(cx);
                                }
                            }
                        });
                    }

                    // Scroll wheel on hover steps value without scrolling the page.
                    {
                        let (state, emit, hitbox) = (state.clone(), emit.clone(), hitbox.clone());
                        window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                                return;
                            }
                            let dir = scroll_dir(e.delta);
                            if dir == 0. {
                                return;
                            }
                            let mult = if e.modifiers.shift { 10. } else { 1. };
                            let cur = {
                                let s = state.read(cx);
                                if s.editing { parse_num(&s.typed, (lo, hi)).unwrap_or(value) } else { value }
                            };
                            let next = (cur + dir * step * mult).clamp(lo, hi);
                            state.update(cx, |s, cx| {
                                if s.editing {
                                    s.typed = format_num(next);
                                    s.selected_all = true;
                                }
                                cx.notify();
                            });
                            emit(next, window, cx);
                            cx.stop_propagation();
                        });
                    }

                    if !dragging {
                        return;
                    }

                    // Drag move: past DRAG_THRESHOLD becomes a live horizontal scrub.
                    {
                        let (state, emit) = (state.clone(), emit.clone());
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            let Some((start_x, start_val, moved)) = state.read(cx).drag else { return };
                            if e.pressed_button != Some(MouseButton::Left) {
                                state.update(cx, |s, cx| {
                                    s.drag = None;
                                    cx.notify();
                                });
                                return;
                            }
                            let dx = f32::from(e.position.x) - start_x;
                            if !moved && dx.abs() < DRAG_THRESHOLD {
                                return;
                            }
                            if !moved {
                                state.update(cx, |s, cx| {
                                    s.drag = Some((start_x, start_val, true));
                                    cx.notify();
                                });
                            }
                            let next = scrub_value(start_val, dx, (lo, hi), step, sensitivity, e.modifiers.shift, e.modifiers.alt);
                            emit(next, window, cx);
                        });
                    }

                    // Mouse up: if not scrubbed, click enters text-editing mode with all text selected.
                    {
                        let (state, focus) = (state.clone(), focus.clone());
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                                return;
                            }
                            let Some((_, _, moved)) = state.read(cx).drag else { return };
                            state.update(cx, |s, cx| {
                                s.drag = None;
                                if !moved {
                                    s.editing = true;
                                    s.typed = format_num(value);
                                    s.selected_all = true;
                                }
                                cx.notify();
                            });
                            if !moved {
                                window.focus(&focus, cx);
                                cx.set_global(Typing(focus.clone()));
                            }
                        });
                    }
                },
            )
            .absolute()
            .inset_0()
        };

        let value_view = div()
            .flex()
            .items_center()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(if editing && selected_all { 3. } else { 0. }))
                    .rounded(px(3.))
                    .when(editing && selected_all, |d| d.bg(alpha(ACCENT, 0.35)))
                    .child(txt(FONT_S).font_family(FONT_MONO).text_color(rgb(TEXT_PRIMARY)).child(SharedString::from(display)))
                    .when(editing && !selected_all, |d| d.child(div().w(px(1.5)).h(px(13.)).ml(px(1.)).bg(rgb(ACCENT)))),
            );

        let a11y_inc = emit.clone();
        let a11y_dec = emit.clone();
        let a11y_set = emit.clone();
        base
            .aria_numeric_value(f64::from(value))
            .aria_min_numeric_value(f64::from(lo))
            .aria_max_numeric_value(f64::from(hi))
            .aria_numeric_value_step(f64::from(step))
            .track_focus(&focus)
            .on_key_down(on_key)
            .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| a11y_inc(value + step, window, cx))
            .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| a11y_dec(value - step, window, cx))
            .on_a11y_action(AccessibleAction::SetValue, move |data, window, cx| {
                if let Some(ActionData::NumericValue(to)) = data {
                    a11y_set(*to as f32, window, cx);
                }
            })
            .child(value_view)
            .when(!unit.is_empty(), |d| {
                d.child(txt(FONT_S).font_family(FONT_MONO).text_color(TEXT_TERTIARY).child(unit))
            })
            .child(pointer)
            .when(focused && !editing, |d| d.child(focus_ring(0., RADIUS_S)))
            .fade(id, f32::from(u8::from(active)), ANIM_FAST, move |d, t, h| {
                let border = if active { rgb(ACCENT) } else { mix(ACCENT_12.rgba(), ACCENT_32.rgba(), h) };
                let bg = mix(rgb(PRIMARY), rgb(SURFACE_HI), h * 0.45);
                d.bg(bg).border_color(mix(border, rgb(ACCENT), t))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_clamp_to_range() {
        assert_eq!(format_num(12.), "12");
        assert_eq!(format_num(12.5), "12.5");
        assert_eq!(parse_num("42", (0., 100.)), Some(42.));
        assert_eq!(parse_num("999", (0., 100.)), Some(100.));
        assert_eq!(parse_num("-5", (0., 100.)), Some(0.));
        assert_eq!(parse_num("", (0., 100.)), None);
        assert_eq!(parse_num("abc", (0., 100.)), None);
    }

    #[test]
    fn scrub_scales_with_shift_and_alt_and_clamps() {
        assert_eq!(scrub_value(10., 25., (0., 100.), 1., 2.5, false, false), 20.);
        assert_eq!(scrub_value(10., 25., (0., 100.), 1., 2.5, true, false), 50.);
        assert_eq!(scrub_value(10., 25., (0., 100.), 1., 2.5, false, true), 15.);
        assert_eq!(scrub_value(10., -100., (0., 100.), 1., 2.5, false, false), 0.);
        assert_eq!(scrub_value(95., 100., (0., 100.), 1., 2.5, false, false), 100.);
    }
}
