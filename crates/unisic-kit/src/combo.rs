// UComboBox and UValueCombo: the closed field and its list. The list floats above the
// whole window (deferred), stays inside it by UFlyout's rule, and only one is open at
// a time. The page owns the options and the selected index; the kit owns open/closed.
use crate::{
    anim::{Tween, mix},
    kit::{icon, icon_button_tip, text_field},
    theme::*,
};
use gpui::{
    AnyElement, App, Bounds, Context, Div, ElementId, Entity, FocusHandle, Global, InteractiveElement, Interactivity, IntoElement,
    KeyDownEvent, MouseButton, Pixels, RenderOnce, Role, ScrollHandle, SharedString, Size, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Transformation, WeakEntity, Window, anchored, canvas, deferred, div, point,
    prelude::*, px, radians, size, Rgba,
};
use std::{f32::consts::PI, rc::Rc, time::Instant};
use unisic_i18n::tr;

// UComboBox's popup: rows of rowH, 6 px padding, at most 340 tall.
const ROW_H: f32 = 34.;
const LIST_PAD: f32 = 6.;
const LIST_MAX_H: f32 = 340.;
// UFlyout.margin (kept clear at every window edge) and UFlyout.gap (list to field).
const FLY_MARGIN: f32 = 8.;
const FLY_GAP: f32 = 6.;

/// UFlyout's rule for a list of `want_w` x `want_h` under or over `field`, in window
/// coordinates: below when it fits, else above when that fits, else the roomier side;
/// capped to that side's room (the list scrolls) and shifted to stay `FLY_MARGIN` in.
/// `held` is the side chosen when the list opened: it stays unless it no longer fits
/// and the other side does, so the list does not jump across its field.
pub fn place_list(
    field: Bounds<Pixels>,
    window: Size<Pixels>,
    want_w: f32,
    want_h: f32,
    held: Option<bool>,
) -> (Bounds<Pixels>, bool) {
    let (fx, fy, fh) = (f32::from(field.origin.x), f32::from(field.origin.y), f32::from(field.size.height));
    let (ww, wh) = (f32::from(window.width), f32::from(window.height));
    let room_above = fy - FLY_GAP - FLY_MARGIN;
    let room_below = wh - FLY_MARGIN - (fy + fh + FLY_GAP);
    let (fits_above, fits_below) = (want_h <= room_above, want_h <= room_below);
    let above = match held {
        Some(above) if (if above { fits_above } else { fits_below }) => above,
        Some(above) if (if above { fits_below } else { fits_above }) => !above,
        Some(above) => above,
        None if fits_below => false,
        None if fits_above => true,
        None => room_above > room_below,
    };
    let room = if above { room_above } else { room_below };
    let h = want_h.min(room).min(wh - 2. * FLY_MARGIN).max(0.);
    let w = want_w.min(ww - 2. * FLY_MARGIN).max(0.);
    let x = fx.min(ww - w - FLY_MARGIN).max(FLY_MARGIN);
    let y = if above { fy - FLY_GAP - h } else { fy + fh + FLY_GAP };
    (Bounds::new(point(px(x), px(y)), size(px(w), px(h))), above)
}

/// The keyboard walk of an open list: `from` None starts at the selection, and a step
/// stops at either end. Home and End pass `isize::MIN` and `isize::MAX`.
pub fn walk(from: Option<usize>, selected: usize, delta: isize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let at = from.unwrap_or(selected.min(len - 1)) as isize;
    Some(at.saturating_add(delta).clamp(0, len as isize - 1) as usize)
}

// The one open list in the window.
struct OpenCombo(WeakEntity<ComboState>);

impl Global for OpenCombo {}

pub struct ComboState {
    focus: FocusHandle,
    open: bool,
    // Open (1) or closed (0): the popup's opacity and the chevron's half turn.
    shown: Tween,
    hovered: bool,
    hover: Tween,
    ring: Tween,
    // UFocusRing shows once the keys drive the field, not while the pointer does.
    keyboard: bool,
    was_focused: bool,
    above: Option<bool>,
    field: Bounds<Pixels>,
    highlight: Option<usize>,
    scroll: ScrollHandle,
    dev_open: bool,
    // The number being typed into a value combo's Custom field, and how many times
    // the list has opened: each opening starts with an empty field.
    typed: String,
    opens: usize,
    // A searchable list's filter, lower case; each opening starts with none.
    filter: String,
}

impl ComboState {
    fn new(id: &ElementId, cx: &mut App) -> Self {
        let now = Instant::now();
        Self {
            focus: cx.focus_handle().tab_stop(true),
            open: false,
            shown: Tween::new(0., now),
            hovered: false,
            hover: Tween::new(0., now),
            ring: Tween::new(0., now),
            keyboard: false,
            was_focused: false,
            above: None,
            field: Bounds::default(),
            highlight: None,
            scroll: ScrollHandle::new(),
            typed: String::new(),
            opens: 0,
            filter: String::new(),
            // UNISIC_OPEN=<element id, e.g. video-quality or combo-1002003> opens that list once it is laid out.
            dev_open: std::env::var("UNISIC_OPEN").is_ok_and(|v| v == id.to_string()),
        }
    }
}

/// The hover and highlight fill over SURFACE_HI: TERTIARY as in QML, unless a theme gives
/// both the same colour (Dracula, Nord, Gruvbox, Catppuccin Mocha), where it would not show.
fn lit() -> gpui::Rgba {
    if rgb(TERTIARY) == rgb(SURFACE_HI) { rgb(SURFACE_HI_TOP) } else { rgb(TERTIARY) }
}

fn set_open(state: &Entity<ComboState>, open: bool, selected: usize, cx: &mut App) {
    if open {
        let other = cx.try_global::<OpenCombo>().and_then(|o| o.0.upgrade()).filter(|o| o != state);
        if let Some(other) = other {
            set_open(&other, false, 0, cx);
        }
        cx.set_global(OpenCombo(state.downgrade()));
    }
    state.update(cx, |s, cx| {
        if s.open == open {
            return;
        }
        s.open = open;
        s.shown.set(if open { 1. } else { 0. }, Instant::now(), ANIM_FAST, LINEAR);
        s.highlight = None;
        s.above = None;
        if open {
            s.scroll.scroll_to_item(selected);
            s.typed.clear();
            s.filter.clear();
            s.opens += 1;
        }
        cx.notify();
    });
}

type OnSelect = Rc<dyn Fn(&usize, &mut Window, &mut App)>;
type OnCustom = Rc<dyn Fn(i32, &mut Window, &mut App)>;

// The Custom field's row under the presets: a divider, the field and the gaps around them.
const CUSTOM_H: f32 = 46.;
// A removable option's trash can and the gap before it.
const REMOVE_W: f32 = 34.;
// A searchable list's filter field and the gap under it, and the list's least width.
const SEARCH_H: f32 = 40.;
const SEARCH_W: f32 = 240.;

/// The closed field plus its list; build it with `combo_box`.
#[derive(IntoElement)]
pub struct ComboBox {
    id: ElementId,
    base: Stateful<Div>,
    options: &'static [&'static str],
    selected: usize,
    on_select: Option<OnSelect>,
    face: Option<Face>,
    custom: Option<(SharedString, OnCustom)>,
    inert: bool,
    tip: Option<SharedString>,
    search: bool,
    font_preview: bool,
    label: Option<Label>,
    picture: Option<Picture>,
    remove: Option<(usize, OnSelect)>,
}

type Picture = fn(&str, f32) -> AnyElement;
type Label = Rc<dyn Fn(usize, &'static str) -> &'static str>;

// A page's own face for the closed field, given the hover fade; and the border at rest and open.
struct Face(Box<dyn FnOnce(f32) -> AnyElement>, Rgba, Rgba);

/// UComboBox (and UValueCombo, 130 wide), 220 wide by default: `options` with the one
/// at `selected` shown. The list opens on a click, or on Space or Enter when the field
/// has focus; `on_select` gets the picked index, and the page stores it.
/// Disable with `disabled(c.inert(true), 1.)`: the QML one only stops reacting.
pub fn combo_box(id: impl Into<ElementId>, options: &'static [&'static str], selected: usize) -> ComboBox {
    let id = id.into();
    ComboBox {
        base: div()
            .id(id.clone())
            .role(Role::ComboBox)
            .w(px(220.))
            .h(px(40.))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .pl(px(13.))
            .pr(px(9.))
            .rounded(px(RADIUS_M))
            .border_1()
            .cursor_pointer(),
        id,
        options,
        selected,
        on_select: None,
        face: None,
        custom: None,
        inert: false,
        tip: None,
        search: false,
        font_preview: false,
        label: None,
        picture: None,
        remove: None,
    }
}

impl ComboBox {
    /// Off the Tab chain, for a field under `disabled()`: its layer stops the pointer only.
    pub fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }

    /// Called with the index the user picked, from the list or with Up and Down.
    pub fn on_select(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    /// Makes this a UValueCombo: the field shows `text` (the value itself, which need
    /// not be a preset), `selected` is the nearest preset, and a "Custom…" field under
    /// the presets takes any whole number. `on_custom` gets it on Enter or on a click
    /// away and clamps it; it is never added to the presets.
    pub fn value(mut self, text: impl Into<SharedString>, on_custom: impl Fn(i32, &mut Window, &mut App) + 'static) -> Self {
        self.custom = Some((text.into(), Rc::new(on_custom)));
        self
    }

    /// UValueCombo's `tooltip`: a hover tip while the list is shut, and the accessible description.
    pub fn tip(mut self, text: impl Into<SharedString>) -> Self {
        self.tip = Some(text.into());
        self
    }

    /// `searchable`: a "Search…" field over the list filters it by name and takes the
    /// keys while it is up, and the list is at least 240 wide. Enter in the field picks
    /// the row the arrows reached, else the first match.
    pub fn searchable(mut self) -> Self {
        self.search = true;
        self
    }

    /// What option `ix` reads as, given its text: the page translates the options that
    /// are the interface's and leaves a user's names. The page still gets indices.
    pub fn label(mut self, f: impl Fn(usize, &'static str) -> &'static str + 'static) -> Self {
        self.label = Some(Rc::new(f));
        self
    }

    /// Puts `f(option, size)` before each name, in the field and in the list.
    pub fn picture(mut self, f: Picture) -> Self {
        self.picture = Some(f);
        self
    }

    /// Gives the options from `from` on a trash can (Delete on the keyboard). `f` gets the
    /// index; the list stays open, so several can go one after another.
    pub fn removable(mut self, from: usize, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.remove = Some((from, Rc::new(f)));
        self
    }

    /// `fontPreview`: each row is drawn in the family it names, but the first, which
    /// names the default font.
    pub fn font_preview(mut self) -> Self {
        self.font_preview = true;
        self
    }

    /// Draws `face(hover)` instead of the text and chevron, the way a QML page lays its
    /// own face over a UComboBox, with the border at rest and while the list is open.
    pub fn face<E: IntoElement>(mut self, border: Rgba, open_border: Rgba, face: impl FnOnce(f32) -> E + 'static) -> Self {
        self.face = Some(Face(Box::new(move |h| face(h).into_any_element()), border, open_border));
        self
    }
}

impl Styled for ComboBox {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for ComboBox {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for ComboBox {}

/// The usual `on_select`: stores the index in the page's field and redraws the page.
pub fn assign<T: 'static>(
    cx: &Context<T>,
    field: fn(&mut T) -> &mut usize,
) -> impl Fn(&usize, &mut Window, &mut App) + 'static {
    cx.listener(move |this, &ix: &usize, _, cx| {
        *field(this) = ix;
        cx.notify();
    })
}

// Applies the number in the Custom field, if the field has the focus and holds one.
fn commit_custom(state: &Entity<ComboState>, on_custom: &Option<OnCustom>, window: &mut Window, cx: &mut App) -> bool {
    let s = state.read(cx);
    // The field's first Escape leaves it, and that drops the number.
    if s.focus.is_focused(window) || !s.focus.contains_focused(window, cx) {
        return false;
    }
    let (Some(f), Ok(v)) = (on_custom, s.typed.trim().parse::<i32>()) else {
        return false;
    };
    set_open(state, false, 0, cx);
    f(v, window, cx);
    true
}

fn pick(state: &Entity<ComboState>, on_select: &Option<OnSelect>, ix: usize, window: &mut Window, cx: &mut App) {
    set_open(state, false, 0, cx);
    if let Some(f) = on_select {
        f(&ix, window, cx);
    }
}

impl RenderOnce for ComboBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ComboBox { id, base, options, selected, on_select, face, custom, inert, tip, search, font_preview, label, picture, remove } = self;
        let count = options.len();
        // What the options read as; the indices stay those of `options`.
        let options: std::borrow::Cow<[&'static str]> = match label {
            Some(label) => options.iter().enumerate().map(|(ix, option)| label(ix, option)).collect(),
            None => options.into(),
        };
        let (value_text, on_custom) = match custom {
            Some((t, f)) => (Some(t), Some(f)),
            None => (None, None),
        };
        let state = window.use_keyed_state(id.clone(), cx, |_, cx| ComboState::new(&id, cx));
        if state.read(cx).dev_open && state.read(cx).field != Bounds::default() {
            state.update(cx, |s, _| s.dev_open = false);
            set_open(&state, true, selected, cx);
        }
        let now = Instant::now();
        let (focus, focused) = {
            let focus = state.read(cx).focus.clone();
            let focused = focus.is_focused(window);
            (focus, focused)
        };
        let keyboard_now = window.last_input_was_keyboard();
        let viewport = window.viewport_size();
        // The rows the filter keeps, as indices into `options`; a walk counts positions in it.
        let entries: Rc<[usize]> = {
            let filter = &state.read(cx).filter;
            (0..options.len()).filter(|&i| filter.is_empty() || options[i].to_lowercase().contains(filter.as_str())).collect()
        };
        let len = entries.len();
        let calm = cx.reduce_motion();
        let custom_h = if on_custom.is_some() { CUSTOM_H } else { 0. };
        let search_h = if search { SEARCH_H } else { 0. };
        let want_h = (len as f32 * ROW_H + 2. * LIST_PAD + custom_h + search_h).min(LIST_MAX_H);
        // A narrow field (a speed next to a timeline) widens its list to the longest option:
        // row padding, text, the gap and the tick. Font previews would shape every family.
        let want_w = if search {
            SEARCH_W
        } else if font_preview {
            0.
        } else {
            let widest = entries.iter().map(|&i| crate::kit::text_width(window, options[i], FONT_M, gpui::FontWeight::NORMAL, None)).fold(0., f32::max);
            (widest + 20. + 5. + 15. + 2. * LIST_PAD + if remove.is_some() { REMOVE_W } else { 0. } + if picture.is_some() { 26. } else { 0. }).ceil()
        };
        let (open, shown, hover, ring, place, above) = state.update(cx, |s, _| {
            if focused && !s.was_focused {
                s.keyboard = keyboard_now;
            }
            s.was_focused = focused;
            s.hover.set(if s.hovered { 1. } else { 0. }, now, ANIM_FAST, LINEAR);
            s.ring.set(if focused && s.keyboard && !s.open { 1. } else { 0. }, now, ANIM_FAST, LINEAR);
            let (place, above) = place_list(s.field, viewport, f32::from(s.field.size.width).max(want_w), want_h, s.above);
            if s.open {
                s.above = Some(above);
            }
            let value = |t: &Tween| if calm { t.target() } else { t.value(now, ANIM_FAST, LINEAR) };
            if !calm && [s.shown, s.hover, s.ring].iter().any(|t| t.running(now, ANIM_FAST)) {
                window.request_animation_frame();
            }
            (s.open, value(&s.shown), value(&s.hover), value(&s.ring), place, above)
        });
        // Arc's menu grows out of the field: it comes 6 px from the field's side as it fades in.
        let slide = (1. - OUT_CUBIC(shown)) * if above { 6. } else { -6. };

        let field_state = state.clone();
        let bounds_state = state.clone();
        let key_state = state.clone();
        let hover_state = state.clone();
        let key_select = on_select.clone();
        let key_remove = remove.clone();
        let text: SharedString = value_text.clone().unwrap_or_else(|| options.get(selected).copied().unwrap_or("").into());
        let key_custom = on_custom.clone();
        let key_entries = entries.clone();
        let spinner = on_custom.is_some();
        let base = base
            .track_focus(&focus.clone().tab_stop(!inert))
            .aria_expanded(open)
            .aria_disabled(inert)
            .aria_value(text.clone())
            // AT-SPI has no place for a text value on a list box: there it is described.
            .when(cfg!(target_os = "linux"), |d| {
                d.aria_description(tip.iter().fold(text.clone(), |value, tip| format!("{value}. {tip}").into()))
            })
            // A face paints its own fill: a second one under it would add up to solid.
            .when(face.is_none(), |d| crate::kit::glass_fill(d, control_fill(mix(rgb(SURFACE_HI), lit(), hover))))
            .border_color(match &face {
                Some(f) => if open { f.2 } else { f.1 },
                None => if open { rgb(ACCENT) } else { rim(DIVIDER) },
            })
            .on_hover(move |&h, _, cx| {
                hover_state.update(cx, |s, cx| {
                    s.hovered = h;
                    cx.notify();
                })
            })
            // A click opens the list without taking focus (QML: activeFocusOnTab);
            // the list takes the keys while it is up.
            .when_some(tip, |d, t| d.when(!cfg!(target_os = "linux"), |d| d.aria_description(t.clone())).when(!open, |d| d.tooltip(crate::feedback::tip(t))))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                let open = !field_state.read(cx).open;
                set_open(&field_state, open, selected, cx);
                if open {
                    let focus = field_state.read(cx).focus.clone();
                    window.focus(&focus, cx);
                }
            })
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                let m = &e.keystroke.modifiers;
                if m.control || m.alt || m.shift || m.platform || m.function {
                    return;
                }
                let s = key_state.read(cx);
                let (open, highlight) = (s.open, s.highlight);
                // The search field's keys bubble here: the arrows walk, Enter picks.
                let in_search = search && open && s.focus.contains_focused(window, cx);
                if !s.focus.is_focused(window) && !in_search {
                    // The keys are the Custom field's; Enter applies what it holds.
                    if e.keystroke.key == "enter" && commit_custom(&key_state, &key_custom, window, cx) {
                        let focus = key_state.read(cx).focus.clone();
                        window.focus(&focus, cx);
                        cx.stop_propagation();
                    }
                    return;
                }
                // Closed, a value combo is a spinner: Up raises the value.
                let turn = if spinner && !open { -1 } else { 1 };
                let step = match e.keystroke.key.as_str() {
                    "up" => -turn,
                    "down" => turn,
                    "pageup" if open => -10,
                    "pagedown" if open => 10,
                    "home" if open => isize::MIN,
                    "end" if open => isize::MAX,
                    "space" if in_search && !s.focus.is_focused(window) => return,
                    "space" | "enter" => {
                        let typing = in_search && !s.focus.is_focused(window);
                        match highlight.filter(|_| open).or(typing.then_some(0)).and_then(|row| key_entries.get(row)) {
                            Some(&ix) => {
                                pick(&key_state, &key_select, ix, window, cx);
                                let focus = key_state.read(cx).focus.clone();
                                window.focus(&focus, cx);
                            }
                            None if typing => {}
                            None => set_open(&key_state, !open, selected, cx),
                        }
                        key_state.update(cx, |s, _| s.keyboard = true);
                        cx.stop_propagation();
                        return;
                    }
                    "delete" if open && key_remove.is_some() => {
                        let ix = highlight.and_then(|row| key_entries.get(row));
                        if let (Some(ix), Some((from, f))) = (ix, &key_remove)
                            && ix >= from
                        {
                            f(ix, window, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    "escape" if open => {
                        set_open(&key_state, false, 0, cx);
                        key_state.update(cx, |s, _| s.keyboard = true);
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                cx.stop_propagation();
                if open {
                    // Walk the list; Enter picks the row the walk reached.
                    let at = key_entries.iter().position(|&ix| ix == selected);
                    key_state.update(cx, |s, cx| {
                        s.highlight = match (highlight, at) {
                            // A filter hid the selection: the first arrow lands on an end.
                            (None, None) if matches!(step, -1 | 1) => walk(None, if step > 0 { 0 } else { len.saturating_sub(1) }, 0, len),
                            (h, at) => walk(h, at.unwrap_or(0), step, len),
                        };
                        if let Some(ix) = s.highlight {
                            s.scroll.scroll_to_item(ix);
                        }
                        cx.notify();
                    });
                } else if let Some(ix) = walk(None, selected, step, count).filter(|&ix| ix != selected)
                    && let Some(f) = &key_select
                {
                    // Closed, the arrows step the value in place.
                    key_state.update(cx, |s, _| s.keyboard = true);
                    f(&ix, window, cx);
                }
            })
            .map(|d| match face {
                Some(Face(face, ..)) => d.child(face(hover)),
                None => d
                    .children(picture.zip(options.get(selected)).map(|(f, name)| div().flex_none().mr(px(8.)).child(f(name, 18.))))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(FONT_M)).text_color(rgb(TEXT_PRIMARY)).child(text))
                    .child(
                        icon("chevron-down", 16.)
                            .text_color(TEXT_SECONDARY)
                            .with_transformation(Transformation::rotate(radians(PI * OUT_CUBIC(shown)))),
                    ),
            })
            // The field's bounds for placing the list, taken where they are painted.
            .child(
                canvas(
                    move |b, _, cx| {
                        // An absolute child sits inside the 1 px border.
                        let b = b.dilate(px(1.));
                        bounds_state.update(cx, |s, cx| {
                            s.field = b;
                            if s.dev_open {
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .when(ring > 0., |d| {
                // UFocusRing: 2 px accent, inset 2 from the field's edge.
                d.child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .rounded(px(RADIUS_M - 2.))
                        .border_2()
                        .border_color(ACCENT_FULL)
                        .opacity(ring),
                )
            });

        if !open && shown <= 0. {
            return base;
        }
        // The search field's Escape only leaves it; the list keeps the keys, and a second
        // Escape closes it.
        if open && search && window.focused(cx).is_none() {
            let focus = focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let list_state = state.clone();
        let scroll = state.read(cx).scroll.clone();
        let highlight = state.read(cx).highlight;
        let rows = entries.iter().enumerate().map(|(row, &ix)| {
            let label = options[ix];
            let row_state = list_state.clone();
            let row_select = on_select.clone();
            // A value combo ticks the preset that is the value, none for a custom one.
            let ticked = ix == selected && value_text.as_ref().is_none_or(|t| t.as_ref() == label);
            div()
                .id(ix)
                .h(px(ROW_H))
                .flex_none()
                .flex()
                .items_center()
                .px(px(10.))
                .rounded(px(RADIUS_S))
                .role(Role::ListItem)
                .aria_label(label)
                .when(highlight == Some(row), |d| d.bg(lit()))
                .when(open, |d| d.cursor_pointer().on_click(move |_, window, cx| pick(&row_state, &row_select, ix, window, cx)))
                // The original's rows have no colour animation: the highlight snaps.
                .when(open, |d| d.hover(|s| s.bg(lit())))
                .children(picture.map(|f| div().flex_none().mr(px(8.)).child(f(label, 18.))))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .mr(px(5.))
                        .truncate()
                        .text_size(px(FONT_M))
                        .text_color(rgb(TEXT_PRIMARY))
                        .when(font_preview && ix > 0, |d| d.font_family(label))
                        .child(label),
                )
                .child(
                    div()
                        .size(px(15.))
                        .flex_none()
                        .when(ticked, |d| d.child(icon("checkmark", 15.).text_color(rgb(ACCENT)))),
                )
                .when_some(remove.clone().filter(|_| open), |d, (from, f)| {
                    // The rows without one keep its room, so the ticks stay in one column.
                    d.child(div().w(px(REMOVE_W)).flex_none().flex().justify_end().when(ix >= from, |d| {
                        let name = unisic_i18n::trc("EditorWindow", "Delete %1").replace("%1", label);
                        d.child(icon_button_tip(("remove", ix), "line-trash", 15., false, "", (28., 28.)).aria_label(name).on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            f(&ix, window, cx);
                        }))
                    }))
                })
        });
        let list = div()
            .id("list")
            .absolute()
            .left(place.origin.x)
            .top(place.origin.y + px(slide))
            .w(place.size.width)
            .h(place.size.height)
            .p(px(LIST_PAD - 1.))
            .rounded(px(RADIUS_M))
            .map(|d| crate::kit::menu_surface(d, rgb(SURFACE_HI)))
            .opacity(shown)
            .when(open, |d| {
                d.occlude()
                    .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation())
            })
            .flex()
            .flex_col()
            .gap(px(6.))
            .when(search, |d| {
                let filter_state = state.clone();
                d.child(
                    text_field(("search", state.read(cx).opens), "", tr("Search…"), "")
                        .autofocus()
                        .w_full()
                        .h(px(34.))
                        .flex_none()
                        // A new filter renumbers the rows, so the walk starts over.
                        .on_change(move |t, _, cx| {
                            filter_state.update(cx, |s, cx| {
                                s.filter = t.to_lowercase();
                                s.highlight = None;
                                cx.notify();
                            })
                        }),
                )
            })
            .child(
                div()
                    .id("rows")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(rows),
            )
            .when(on_custom.is_some(), |d| {
                let typed_state = state.clone();
                d.child(div().w_full().h(px(1.)).flex_none().bg(DIVIDER)).child(
                    text_field(("custom", state.read(cx).opens), "", tr("Custom…"), "")
                        .w_full()
                        .h(px(34.))
                        .flex_none()
                        .on_change(move |t, _, cx| typed_state.update(cx, |s, _| s.typed = t.to_owned())),
                )
            });
        let close_state = state.clone();
        let wheel_state = state.clone();
        // QML's outsideCatcher: a press anywhere else closes the list and goes no
        // further; a wheel closes it and still scrolls what is under the pointer.
        let catcher = div()
            .id("catcher")
            .w(viewport.width)
            .h(viewport.height)
            .when(open, |d| {
                d.on_any_mouse_down(move |_, window, cx| {
                    // A number typed and then left by clicking elsewhere is applied too.
                    if !commit_custom(&close_state, &on_custom, window, cx) {
                        set_open(&close_state, false, 0, cx);
                    }
                    cx.stop_propagation();
                })
                .on_scroll(move |_, _, cx| set_open(&wheel_state, false, 0, cx))
            })
            .child(list);
        base.child(deferred(anchored().position(point(px(0.), px(0.))).child(catcher)).with_priority(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(x: f32, y: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(220.), px(40.)))
    }
    const WINDOW: Size<Pixels> = Size { width: px(1060.), height: px(700.) };

    #[test]
    fn opens_below_when_it_fits() {
        let (b, above) = place_list(field(100., 100.), WINDOW, 220., 200., None);
        assert!(!above);
        assert_eq!((b.origin.x, b.origin.y, b.size.height), (px(100.), px(146.), px(200.)));
    }

    #[test]
    fn flips_above_near_the_bottom() {
        let (b, above) = place_list(field(100., 600.), WINDOW, 220., 200., None);
        assert!(above);
        assert_eq!(b.origin.y, px(394.));
    }

    #[test]
    fn too_tall_takes_the_roomier_side_and_scrolls() {
        let (b, above) = place_list(field(100., 250.), WINDOW, 220., 500., None);
        assert!(!above);
        // 700 - 8 margin - (290 + 6 gap)
        assert_eq!(b.size.height, px(396.));
        assert!(b.origin.y + b.size.height <= WINDOW.height - px(FLY_MARGIN));
    }

    #[test]
    fn stays_inside_on_the_right_edge() {
        let (b, _) = place_list(field(1000., 100.), WINDOW, 220., 100., None);
        assert_eq!(b.origin.x, px(1060. - 220. - 8.));
        let (b, _) = place_list(field(0., 100.), Size { width: px(200.), height: px(700.) }, 220., 100., None);
        assert_eq!((b.origin.x, b.size.width), (px(8.), px(184.)));
    }

    #[test]
    fn holds_its_side_while_it_still_fits() {
        // Opened above; there is now room below too, but above still fits.
        let (_, above) = place_list(field(100., 400.), WINDOW, 220., 200., Some(true));
        assert!(above);
        // Above no longer fits and below does: move, once.
        let (_, above) = place_list(field(100., 100.), WINDOW, 220., 200., Some(true));
        assert!(!above);
    }

    #[test]
    fn walk_starts_at_the_selection_and_stops_at_the_ends() {
        assert_eq!(walk(None, 3, 1, 7), Some(4));
        assert_eq!(walk(Some(0), 3, -1, 7), Some(0));
        assert_eq!(walk(Some(5), 3, 10, 7), Some(6));
        assert_eq!(walk(Some(5), 3, isize::MIN, 7), Some(0));
        assert_eq!(walk(None, 3, isize::MAX, 7), Some(6));
        assert_eq!(walk(None, 0, 1, 0), None);
    }

    struct Lengths {
        value: i32,
    }

    impl Render for Lengths {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let pick = cx.listener(|this, ix: &usize, _, cx| {
                this.value = [10, 30][*ix];
                cx.notify();
            });
            let custom = cx.listener(|this, v: &i32, _, cx| {
                this.value = *v;
                cx.notify();
            });
            div().size_full().child(
                combo_box("length", &["10 s", "30 s"], if self.value < 20 { 0 } else { 1 })
                    .value(format!("{} s", self.value), move |v, window, cx| custom(&v, window, cx))
                    .on_select(pick)
                    .w(px(130.)),
            )
        }
    }

    // The field is 130 by 40 at the window's origin; the list opens 6 px under it:
    // two 34 px presets from y 52, then the divider and the Custom field from y 133.
    #[gpui::test]
    fn value_combo_takes_a_preset_and_a_typed_number(cx: &mut gpui::TestAppContext) {
        use gpui::Modifiers;
        cx.update(crate::kit::bind_text_keys);
        let (view, ref mut cx) = cx.add_window_view(|_, _| Lengths { value: 45 });
        let at = |x: f32, y: f32| point(px(x), px(y));
        let value = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |v, _| v.value);
        cx.simulate_click(at(60., 20.), Modifiers::default());
        cx.simulate_click(at(60., 100.), Modifiers::default());
        assert_eq!(value(cx), 30);

        // Typed and applied with Enter; a space in the field is not the list's Space.
        cx.simulate_click(at(60., 20.), Modifiers::default());
        cx.simulate_click(at(60., 150.), Modifiers::default());
        cx.simulate_input("45");
        cx.simulate_keystrokes("enter");
        assert_eq!(value(cx), 45);

        // Typed and left by a click elsewhere: applied too. Each opening starts empty.
        cx.simulate_click(at(60., 20.), Modifiers::default());
        cx.simulate_click(at(60., 150.), Modifiers::default());
        cx.simulate_input("7");
        cx.simulate_click(at(400., 400.), Modifiers::default());
        assert_eq!(value(cx), 7);

        // Escape leaves the field and drops the number; closed, Up raises the value.
        cx.simulate_click(at(60., 20.), Modifiers::default());
        cx.simulate_click(at(60., 150.), Modifiers::default());
        cx.simulate_input("99");
        cx.simulate_keystrokes("escape");
        cx.simulate_click(at(400., 400.), Modifiers::default());
        assert_eq!(value(cx), 7);
    }

    struct Fonts {
        picked: usize,
    }

    impl Render for Fonts {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let pick = assign(cx, |this: &mut Self| &mut this.picked);
            let fonts = &["Default font", "Alpha", "Beta", "Gamma", "Delta"];
            div().size_full().child(combo_box("font", fonts, self.picked).searchable().font_preview().on_select(pick))
        }
    }

    #[gpui::test]
    fn a_searchable_list_filters_and_its_field_takes_the_keys(cx: &mut gpui::TestAppContext) {
        cx.update(crate::kit::bind_text_keys);
        let (view, ref mut cx) = cx.add_window_view(|_, _| Fonts { picked: 0 });
        let picked = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |v, _| v.picked);
        let search = |text: &str, keys: &str, cx: &mut gpui::VisualTestContext| {
            cx.simulate_click(point(px(60.), px(20.)), gpui::Modifiers::default());
            cx.run_until_parked_with_frame();
            cx.simulate_input(text);
            cx.simulate_keystrokes(keys);
        };
        // Enter picks the first match; a space is typed, not a pick.
        search("ta", "enter", cx);
        assert_eq!(picked(cx), 2);
        // With no match Enter does nothing; the first Escape leaves the field, the second
        // closes the list.
        search("a", "space down enter escape escape", cx);
        assert_eq!(picked(cx), 2, "no row has \"a \"");
        // The arrows walk the matches from the selection.
        search("ta", "down enter", cx);
        assert_eq!(picked(cx), 4);
        // A filter that hides the selection: the first arrow lands on an end.
        search("ph", "down enter", cx);
        assert_eq!(picked(cx), 1);
        search("t", "up enter", cx);
        assert_eq!(picked(cx), 4);
        // Open, Up walks the list; once Escape has closed it, Up steps the selection.
        search("x", "escape up", cx);
        assert_eq!(picked(cx), 4);
        cx.simulate_keystrokes("escape up");
        assert_eq!(picked(cx), 3);
    }

    struct Pair {
        picked: [usize; 2],
        inert: bool,
    }

    impl gpui::Render for Pair {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let pick = |at: usize| {
                cx.listener(move |this: &mut Self, &ix: &usize, _, cx| {
                    this.picked[at] = ix;
                    cx.notify();
                })
            };
            div()
                .size_full()
                .child(combo_box("a", &["0", "1", "2", "3"], self.picked[0]).on_select(pick(0)))
                .child(crate::kit::disabled(div().child(combo_box("b", &["0", "1", "2", "3"], self.picked[1]).inert(self.inert).on_select(pick(1))), 1.))
        }
    }

    // Closed and focused, Down picks the next option: that tells which field Tab reached.
    struct Removable {
        picked: usize,
        gone: Vec<usize>,
    }

    impl Render for Removable {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                combo_box("removable", &["a", "b", "c"], self.picked)
                    .on_select(assign(cx, |v| &mut v.picked))
                    .removable(1, cx.listener(|this, &ix, _, _| this.gone.push(ix))),
            )
        }
    }

    #[gpui::test]
    fn a_trash_can_removes_without_picking_or_closing(cx: &mut gpui::TestAppContext) {
        let (view, ref mut cx) = cx.add_window_view(|_, _| Removable { picked: 0, gone: vec![] });
        let click = |x: f32, y: f32, cx: &mut gpui::VisualTestContext| cx.simulate_click(point(px(x), px(y)), gpui::Modifiers::default());
        click(60., 20., cx);
        click(190., 103., cx);
        click(190., 137., cx);
        assert_eq!(view.read_with(cx, |v, _| (v.picked, v.gone.clone())), (0, vec![1, 2]));
        // Delete takes the row the arrows reached, never one that has no trash can.
        cx.simulate_keystrokes("home delete down delete");
        assert_eq!(view.read_with(cx, |v, _| v.gone.clone()), [1, 2, 1]);
        click(60., 103., cx);
        assert_eq!(view.read_with(cx, |v, _| v.picked), 1);
    }

    #[gpui::test]
    fn tab_skips_an_inert_combo(cx: &mut gpui::TestAppContext) {
        cx.update(crate::kit::bind_text_keys);
        for (inert, want) in [(true, [2, 0]), (false, [1, 1])] {
            let (view, ref mut cx) = cx.add_window_view(|_, _| Pair { picked: [0, 0], inert });
            for _ in 0..2 {
                cx.update(|window, cx| window.focus_next(cx));
                cx.run_until_parked_with_frame();
                cx.simulate_keystrokes("down");
            }
            assert_eq!(view.read_with(cx, |v, _| v.picked), want, "inert {inert}");
        }
    }
}
