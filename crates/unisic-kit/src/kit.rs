// Shared primitives, each shaped after its QML original in unisic-kit/qml/components
// or unisic/qml/components. Hover changes colour only: the QML press scale and the
// hover tips are left out on purpose.
#![allow(dead_code)]

pub use crate::{
    anim::*,
    combo::*,
    input::{TextField, TextInput, bind_text_keys, header_search, text_field, token_field},
};
pub use crate::anim::AnimateExt;
use crate::theme::*;
use gpui::{
    AccessibleAction, App, BoxShadow, Context, DispatchPhase, Div, ElementId, FocusHandle, FontWeight, HitboxBehavior, Img, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, RenderImage, Rgba, Role, SharedString, Stateful, Svg, TextRun,
    Toggled, Window, canvas, div, img, linear_color_stop, linear_gradient, prelude::*, px, relative, svg,
};
use gpui::{accesskit::ActionData, AnyImageCache, Entity, ImageCache, ImageCacheError, ImageCacheItem, ImageCacheProvider, Resource};
use std::collections::HashMap;
use std::{path::Path, rc::Rc, sync::Arc};
use unisic_i18n::tr;

#[derive(Clone, Copy, PartialEq)]
pub enum Variant {
    Filled,
    Tonal,
    Outline,
    Ghost,
    Danger,
}

/// UIcon: the named SVG from assets/icons, tinted with the text colour (default
/// textPrimary, override with `.text_color`).
pub fn icon(name: &str, size: f32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(rgb(TEXT_PRIMARY))
}

pub fn drop_shadow(color: impl Into<Rgba>, y: f32, blur: f32) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(y), color.into().into()).blur_radius(px(blur))]
}

/// A floating list's face (a dropdown, a context menu, a popup). Under Liquid Glass a pane
/// of the controls' glass with a light rim, kept solid whatever the window's glass lets
/// through: nothing blurs what lies under it inside the window, so even 5% of it showed
/// the text below as a ghost between the rows.
pub fn menu_surface<E: Styled>(d: E, fill: Rgba) -> E {
    let d = d.border_1();
    if liquid() {
        glass_fill(d.border_color(rim(DIVIDER)).shadow(drop_shadow(SHADOW, 5., 28.)), Rgba { a: 1., ..fill })
    } else {
        d.bg(fill).border_color(DIVIDER)
    }
}

/// A control's fill: under the Liquid Glass style lighter at the top, as light falls on
/// glass; the fill as it is under the others.
pub fn glass_fill<E: Styled>(d: E, fill: Rgba) -> E {
    if liquid() {
        d.bg(linear_gradient(180., linear_color_stop(mix(fill, alpha(0xFFFFFF, fill.a), 0.18), 0.), linear_color_stop(fill, 1.)))
    } else {
        d.bg(fill)
    }
}

/// The sheen along a Liquid Glass control's top edge, `inset` in from its corners. A child
/// of a `relative` control; it takes no room.
pub fn sheen(inset: f32) -> Div {
    div().absolute().top_0().left(px(inset)).right(px(inset)).h(px(1.)).bg(EDGE_LIGHT)
}

/// The Liquid Glass rim, faded in with `t`.
fn rim_at(t: f32) -> Rgba {
    let c = rim(DIVIDER);
    Rgba { a: c.a * t, ..c }
}

fn thumb() -> Div {
    div()
        .rounded_full()
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(THUMB_TOP), 0.),
            linear_color_stop(rgb(THUMB_BOTTOM), 1.),
        ))
        .shadow(drop_shadow(alpha(0, 0.45 * 0.6), 2., 8.))
        .when(liquid(), |d| d.border_1().border_color(rim(DIVIDER)))
}

/// The page slot's size: the window less the shell's header and rail.
pub fn page_size(window: &Window) -> (f32, f32) {
    let v = window.viewport_size();
    (f32::from(v.width) - RAIL_WIDTH, f32::from(v.height) - CHROME_TOP)
}

/// Text at `size` whose line box is Qt's for Noto Sans: ceil(ascent + descent).
pub fn txt(size: f32) -> Div {
    div().text_size(px(size)).line_height(px((size * LINE_HEIGHT).ceil()))
}

/// Qt Text's line height (the font's ascent + descent) as a share of the size,
/// measured on the current text style's font. gpui keeps descent negative.
pub fn qt_line(window: &Window) -> f32 {
    let ts = window.text_system();
    let id = ts.resolve_font(&window.text_style().font());
    f32::from(ts.ascent(id, px(100.)) - ts.descent(id, px(100.))) / 100.
}

/// One line's advance width, FontMetrics.advanceWidth; `family` None keeps the current one.
pub fn text_width(
    window: &Window,
    text: &str,
    size: f32,
    weight: FontWeight,
    family: Option<&'static str>,
) -> f32 {
    f32::from(shape_line(window, text, size, weight, family).width)
}

/// Qt's Text.ElideMiddle on one line `width` wide. gpui's own middle truncation gives
/// the head two thirds of the room; Qt keeps as many characters at each end.
pub fn elide_middle(
    window: &Window,
    text: &str,
    width: f32,
    size: f32,
    weight: FontWeight,
    family: Option<&'static str>,
) -> SharedString {
    let line = shape_line(window, text, size, weight, family);
    if f32::from(line.width) <= width {
        return SharedString::from(text.to_string());
    }
    let mut bounds: Vec<usize> = unicode_segmentation::UnicodeSegmentation::grapheme_indices(text, true).map(|(i, _)| i).collect();
    bounds.push(text.len());
    let edges: Vec<f32> = bounds.iter().map(|&i| f32::from(line.x_for_index(i))).collect();
    let room = width - text_width(window, "…", size, weight, family);
    let (head, tail) = middle_split(&edges, room);
    format!("{}…{}", &text[..bounds[head]], &text[bounds[tail]..]).into()
}

/// The ends ElideMiddle keeps, as indices into `edges` (the x of every character
/// boundary): one more character at each end for as long as both fit in `room`.
fn middle_split(edges: &[f32], room: f32) -> (usize, usize) {
    let n = edges.len() - 1;
    let (mut head, mut tail) = (0, n);
    while head + 1 < n && tail > 1 && edges[head + 1] + edges[n] - edges[tail - 1] < room {
        head += 1;
        tail -= 1;
    }
    (head, tail)
}

fn shape_line(
    window: &Window,
    text: &str,
    size: f32,
    weight: FontWeight,
    family: Option<&'static str>,
) -> std::sync::Arc<gpui::LineLayout> {
    let mut font = window.text_style().font();
    font.weight = weight;
    if let Some(f) = family {
        font.family = f.into();
    }
    let run = TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = SharedString::from(text.to_string());
    window.text_system().layout_line(text, px(size), &[run], None)
}

/// Stores the y of the given children of `col` (relative to the first) in a page
/// field and re-renders the page when they moved. gpui knows the layout only after
/// the frame, so the first frame draws with the previous values.
pub fn watch_tops<T: 'static, const N: usize>(
    col: Div,
    cx: &Context<T>,
    children: [usize; N],
    field: fn(&mut T) -> &mut [f32; N],
) -> Div {
    let page = cx.entity().downgrade();
    col.on_children_prepainted(move |bounds, _, cx| {
        let tops = children.map(|i| f32::from(bounds[i].origin.y - bounds[0].origin.y));
        let page = page.clone();
        // notify during paint does not schedule a frame, hence the defer
        cx.defer(move |cx| {
            page.update(cx, |p, cx| {
                let old = field(p);
                if old.iter().zip(&tops).any(|(a, b)| (a - b).abs() > 0.5) {
                    *old = tops;
                    cx.notify();
                }
            })
            .ok();
        });
    })
}

/// A control that does not apply: it stays, dimmed, and the pointer passes it by.
/// Its layer eats the click; where QML lets it reach what lies under the control,
/// build the control inert instead (`icon_button_inert`, `mini_switch_inert`).
pub fn disabled<E: ParentElement + Styled + Inert>(e: E, opacity: f32) -> E {
    e.inert()
        .relative()
        .opacity(opacity)
        .child(div().absolute().inset_0().occlude())
}

/// Tab inside `scope` (a modal sheet): the window's next stop that `scope` holds,
/// wrapping at its ends.
pub fn tab_within(scope: &FocusHandle, back: bool, window: &mut Window, cx: &mut App) {
    // `scope` itself is no stop, and the window's walk only starts from one or from nothing.
    if scope.is_focused(window) {
        window.blur(cx);
    }
    // Bounded: more steps than the window has stops means `scope` holds none.
    for _ in 0..256 {
        if back { window.focus_prev(cx) } else { window.focus_next(cx) }
        if scope.contains_focused(window, cx) {
            return;
        }
    }
    window.focus(scope, cx);
}

/// UCard: raised gradient surface with the light top edge; padding spacingL.
pub fn surface_card() -> Div {
    div()
        .relative()
        .p(px(SPACING_L - 1.))
        .rounded(px(RADIUS_L))
        .bg(linear_gradient(
            180.,
            linear_color_stop(card_fill(rgb(SURFACE_TOP)), 0.),
            linear_color_stop(card_fill(rgb(SURFACE_BOTTOM)), 1.),
        ))
        .border_1()
        .border_color(rim(DIVIDER))
        .shadow(drop_shadow(alpha(0, 0.45 * 0.55), 5., 24.))
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(RADIUS_L / 2. - 1.))
                .right(px(RADIUS_L / 2. - 1.))
                .h(px(1.))
                .bg(EDGE_LIGHT),
        )
}

/// Placeholder tile the page skeletons use until a page is ported.
pub fn card(title: impl Into<SharedString>, sub: impl Into<SharedString>) -> Stateful<Div> {
    let title = title.into();
    surface_card()
        .id(title.clone())
        .flex_1()
        .h(px(120.))
        .flex()
        .flex_col()
        .justify_end()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(FONT_M))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_size(px(FONT_S))
                .text_color(TEXT_SECONDARY)
                .child(sub.into()),
        )
}

/// UButton. `icon_name` "" draws text only. Disable with `disabled(b, 0.4)`.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon_name: &'static str,
    variant: Variant,
    compact: bool,
) -> Animated<Stateful<Div>> {
    let id = id.into();
    let label = label.into();
    let fg = rgb(match variant {
        Variant::Filled => TEXT_ON_ACCENT,
        Variant::Danger => DANGER_TEXT,
        _ => TEXT_PRIMARY,
    });
    let base = match variant {
        Variant::Danger => DANGER,
        Variant::Tonal => TERTIARY,
        Variant::Outline => SURFACE,
        _ => ACCENT,
    };
    let hover = match variant {
        Variant::Ghost => alpha(ACCENT, 0.14),
        _ => control_fill(lighter(base, 1.12)),
    };
    // Liquid Glass: a pane with a light rim and a sheen along its top, over a soft shadow.
    let liquid = liquid() && variant != Variant::Ghost;
    // QML draws the border inside the width; gpui adds it, so the padding gives it back.
    let bordered = liquid || matches!(variant, Variant::Ghost | Variant::Tonal | Variant::Outline);
    let pad_x = (if compact { 14. } else { 20. }) - (if bordered { 1. } else { 0. });
    let icon_size = match (variant, compact) {
        (Variant::Outline, _) => 15.,
        (_, true) => 16.,
        _ => 18.,
    };
    let rest = match variant {
        Variant::Ghost => clear(hover),
        // The card shows through the pane; the accent stays strong enough to carry its label.
        _ if liquid => alpha(base, if matches!(variant, Variant::Tonal | Variant::Outline) { 0.55 } else { 0.9 }),
        _ => control_fill(rgb(base)),
    };
    let radius = if compact { 17. } else { 21. };
    div()
        .id(id.clone())
        .role(Role::Button)
        .when(!label.is_empty(), |d| d.aria_label(label.clone()))
        .h(px(if compact { 34. } else { 42. }))
        // An even line box: an odd one (13 px at phi is 21) puts the label's top on a half
        // pixel, which layout rounds down, a pixel below center. It fits inside the border of
        // the lowest button there is (28 px).
        .line_height(px(24.))
        .px(px(pad_x))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .rounded_full()
        .when(liquid, |d| d.relative().border_1().border_color(rim(DIVIDER)).child(sheen(radius / 2.)))
        .when(liquid && matches!(variant, Variant::Tonal | Variant::Outline), |d| d.shadow(drop_shadow(alpha(0, 0.45 * 0.35), 2., 10.)))
        .when(bordered && !liquid, |d| {
            d.border_1().border_color(if variant == Variant::Outline {
                alpha(ACCENT, 0.14)
            } else {
                DIVIDER.rgba()
            })
        })
        .when(variant == Variant::Filled, |d| {
            d.shadow(drop_shadow(alpha(ACCENT, 0.45 * 0.5), 3., 16.))
        })
        .when(variant == Variant::Danger, |d| {
            d.shadow(drop_shadow(alpha(0, 0.45 * 0.5), 3., 16.))
        })
        .cursor_pointer()
        .whitespace_nowrap()
        .text_color(fg)
        .text_size(px(if compact { FONT_S + 1. } else { FONT_M }))
        .font_weight(if variant == Variant::Outline {
            FontWeight::MEDIUM
        } else {
            FontWeight::SEMIBOLD
        })
        .when(!icon_name.is_empty(), |d| {
            d.child(icon(icon_name, icon_size).text_color(fg))
        })
        .when(!label.is_empty(), |d| d.child(label))
        .fade(id, 0., ANIM_FAST, move |d, _, h| {
            if liquid { glass_fill(d, mix(rest, Rgba { a: rest.a, ..lighter(base, 1.12) }, h)) } else { d.bg(mix(rest, hover, h)) }
        })
        .pressed(0.04)
        .tab_stop(if bordered { 1. } else { 2. }, if compact { 15. } else { 19. })
}

/// UIconButton, 38x38; resize it with `.size`, `.w`, `.h`. Disable with `disabled(b, 0.35)`,
/// or use `icon_button_inert`.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    icon_size: f32,
    active: bool,
) -> Animated<Stateful<Div>> {
    icon_button_tip(id, icon_name, icon_size, active, "", (38., 38.))
}

/// UIconButton `w` by `h` with its `tooltip`, shown on hover and spoken as its name.
pub fn icon_button_tip(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    icon_size: f32,
    active: bool,
    tooltip: impl Into<SharedString>,
    size: (f32, f32),
) -> Animated<Stateful<Div>> {
    icon_button_ink(id, icon_name, icon_size, active, if active { TEXT_ON_ACCENT } else { TEXT_PRIMARY }, tooltip, size)
}

/// [`icon_button_tip`] with its icon in the color `ink`.
pub fn icon_button_ink(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    icon_size: f32,
    active: bool,
    ink: u32,
    tooltip: impl Into<SharedString>,
    (w, h): (f32, f32),
) -> Animated<Stateful<Div>> {
    let (id, tip) = (id.into(), tooltip.into());
    let hover = alpha(ACCENT, 0.16);
    icon_button_face(id.clone(), icon_name, icon_size, active, ink)
        .w(px(w))
        .h(px(h))
        .when(!tip.is_empty(), |d| d.aria_label(tip.clone()))
        .cursor_pointer()
        .fade(id, 0., ANIM_FAST, move |d, _, t| {
            let d = if active { d } else { glass_fill(d, mix(clear(hover), hover, t)).when(liquid(), |d| d.border_color(rim_at(t))) };
            d.when(t > 0. && !tip.is_empty(), |d| d.child(hover_tip_over(tip, t, h)))
        })
        .pressed(0.08)
        .tab_stop(2., RADIUS_M - 2.)
}

/// A disabled UIconButton as QML has it: dimmed, no hover or pointer, and a click
/// goes on to whatever lies under it. Give it no listener.
pub fn icon_button_inert(id: impl Into<ElementId>, icon_name: &'static str, icon_size: f32) -> Stateful<Div> {
    icon_button_face(id, icon_name, icon_size, false, TEXT_PRIMARY).opacity(0.35)
}

fn icon_button_face(id: impl Into<ElementId>, icon_name: &'static str, icon_size: f32, active: bool, ink: u32) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .size(px(38.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_M))
        .when(liquid(), |d| d.relative().border_1().border_color(rim_at(f32::from(u8::from(active)))).when(active, |d| d.child(sheen(RADIUS_M / 2.))))
        .when(active, |d| glass_fill(d, control_fill(rgb(ACCENT))))
        .child(icon(icon_name, icon_size).text_color(rgb(ink)))
}

/// UHoverTip over a 40 px anchor: centred 8 px above it, or below it when the window's
/// top edge leaves no room, fading in with `h` over a few pixels of travel. Add it as the
/// anchor's child; it takes no input.
// shortcut: no 320 ms arming delay; add it if tips start flashing while the pointer crosses a toolbar.
pub fn hover_tip(text: SharedString, h: f32) -> impl IntoElement {
    tip_at(text, h, px(20.).into(), 40.)
}

/// `hover_tip` centred on its parent, an anchor `anchor_h` tall, 8 px above or below it.
pub fn hover_tip_over(text: SharedString, h: f32, anchor_h: f32) -> impl IntoElement {
    tip_at(text, h, gpui::relative(0.5).into(), anchor_h)
}

fn tip_at(text: SharedString, h: f32, left: gpui::Length, ht: f32) -> impl IntoElement {
    // Anchored at the anchor's centre and padded by half its height plus the gap on both
    // sides, so switching the anchor at the window edge lands the tip the same distance below.
    let tip = div().py(px(ht / 2. + 4. + 4. * h)).opacity(h).child(
        div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(RADIUS_S))
            .bg(TOOLTIP_BG)
            .border_1()
            .border_color(alpha(0xFFFFFF, 0.18))
            .shadow(drop_shadow(SHADOW, 2., 8.))
            .child(txt(FONT_S).whitespace_nowrap().text_color(rgb(TOOLTIP_TEXT)).child(text)),
    );
    gpui::deferred(div().absolute().top(px(ht / 2.)).left(left).size_0().child(gpui::anchored().anchor(gpui::Anchor::BottomCenter).child(tip)))
}

/// ToolChip, 40x40: the editor and capture tool buttons. `label` is the spoken name and
/// the hover tip. A chip that is not `enabled` is dimmed, takes no input and shows no tip.
pub fn tool_chip(
    icon_name: impl Into<SharedString>,
    icon_size: f32,
    label: impl Into<SharedString>,
    active: bool,
    enabled: bool,
) -> Animated<Stateful<Div>> {
    let icon_name = icon_name.into();
    chip_of(icon_name.clone().into(), icon(&icon_name, icon_size).text_color(rgb(if active { TEXT_ON_ACCENT } else { TEXT_PRIMARY })), label.into(), active, enabled)
}

/// ToolChip in the "system" icon style: the desktop theme's glyph in the chip's colour
/// when the theme has the name, the bundled glyph otherwise. `bundled` says whether the
/// app has a glyph of that name; it is asked once per name, size and colour.
pub fn system_tool_chip(
    icon_name: impl Into<SharedString>,
    icon_size: f32,
    label: impl Into<SharedString>,
    active: bool,
    enabled: bool,
    bundled: impl FnOnce() -> bool,
) -> Animated<Stateful<Div>> {
    let icon_name = icon_name.into();
    let colour = rgb24(if active { TEXT_ON_ACCENT } else { TEXT_PRIMARY });
    // ponytail: drawn at twice the size, sharp up to a 2x screen; take the window's scale when 3x screens matter.
    match crate::sysicon::glyph(&icon_name, (icon_size * 2.).round() as u32, colour, bundled) {
        Some(glyph) => chip_of(icon_name.into(), img(glyph).size(px(icon_size)).flex_none(), label.into(), active, enabled),
        None => tool_chip(icon_name, icon_size, label, active, enabled),
    }
}

/// ToolChip with a glyph for its face instead of an icon: a letter ("B") or an emoji,
/// at 17 px. An empty `label` shows no tip.
pub fn glyph_chip(id: impl Into<ElementId>, glyph: impl Into<SharedString>, label: impl Into<SharedString>, active: bool) -> Animated<Stateful<Div>> {
    let face = txt(FONT_L).text_color(rgb(if active { TEXT_ON_ACCENT } else { TEXT_PRIMARY })).child(glyph.into());
    chip_of(id.into(), face, label.into(), active, true)
}

/// ToolChip with a picture for its face, 24 px: a sticker. An empty `label` shows no tip.
pub fn picture_chip(id: impl Into<ElementId>, picture: Arc<RenderImage>, label: impl Into<SharedString>, active: bool) -> Animated<Stateful<Div>> {
    chip_of(id.into(), img(picture).size(px(24.)), label.into(), active, true)
}

fn chip_of(id: ElementId, face: impl IntoElement, label: SharedString, active: bool, enabled: bool) -> Animated<Stateful<Div>> {
    let tip = label.clone();
    let chip = div()
        .id(id.clone())
        .role(Role::Button)
        .aria_label(label)
        .aria_toggled(toggled(active))
        .size(px(40.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_M))
        .when(liquid(), |d| d.relative().border_1().when(active, |d| d.child(sheen(RADIUS_M / 2.))))
        .when(enabled, |d| d.cursor_pointer())
        .child(face);
    let chip = if enabled { chip } else { disabled(chip, 0.35) };
    let chip = chip
        .fade(id, f32::from(u8::from(active)), ANIM_FAST, move |d, t, h| {
            let h = if enabled { h } else { 0. };
            glass_fill(d, state_bg(t, h, rgb(ACCENT), alpha(ACCENT, 0.18)))
                .when(liquid(), |d| d.border_color(rim_at(t.max(h))))
                .when(h > 0. && !tip.is_empty(), |d| d.child(hover_tip(tip, h)))
        })
        .pressed(if enabled { 0.1 } else { 0. });
    if enabled { chip.tab_stop(3., RADIUS_M - 3.) } else { chip }
}

/// ColorDot, 26 px. The active dot is drawn at QML's 1.12 scale around its centre, border
/// included, without moving its neighbours. That is selection state, not hover.
pub fn color_dot(id: impl Into<ElementId>, color: u32, active: bool) -> Animated<Stateful<Div>> {
    color_dot_sized(id, color, active, 26.)
}

/// ColorDot at another size (ToolPropsBar's pill has 24 px stroke dots).
pub fn color_dot_sized(id: impl Into<ElementId>, color: u32, active: bool, dot: f32) -> Animated<Stateful<Div>> {
    let id = id.into();
    div()
        .id(id.clone())
        .relative()
        .flex_none()
        .size(px(dot))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(format!("#{color:06x}"))
        .aria_toggled(toggled(active))
        .fade(id, f32::from(u8::from(active)), ANIM_FAST, move |d, t, h| {
            // Border colour fades; the scale eases OutBack; the border width snaps.
            let scale = 1. + 0.12 * eased_toward(active, t, OUT_BACK);
            let size = dot * scale;
            d.child(
                div()
                    .absolute()
                    .left(px((dot - size) / 2.))
                    .top(px((dot - size) / 2.))
                    .size(px(size))
                    .rounded_full()
                    .bg(rgb(color))
                    .border(px(if active { 3. } else { 1. } * scale))
                    .border_color(mix(mix(TEXT_25, TEXT_65, h), rgb(ACCENT), t)),
            )
        })
        .tab_stop(0., dot / 2.)
}

fn toggled(checked: bool) -> Toggled {
    if checked { Toggled::True } else { Toggled::False }
}

/// Arc's switch, 42x24. The thumb glides on a smooth spring and swells for a moment on
/// the way; held down, it stretches toward where it will go. Name it with `.aria_label`,
/// act with `.on_click`.
pub fn switch(id: impl Into<ElementId>, checked: bool) -> Animated<Stateful<Div>> {
    let id = id.into();
    div()
        .id(id.clone())
        .group("switch")
        .role(Role::Switch)
        .aria_toggled(toggled(checked))
        .w(px(42.))
        .h(px(24.))
        .flex_none()
        .rounded_full()
        .cursor_pointer()
        .fade(id, f32::from(u8::from(checked)), ANIM_SPRING, move |d, t, h| {
            let x = eased_toward(checked, t, SPRING_SMOOTH);
            // The track crossfades in the first third of the glide, as Arc's in 150 ms.
            let lit = if checked { (t * 3.).min(1.) } else { 1. - ((1. - t) * 3.).min(1.) };
            let off = alpha(ACCENT, 0.18 + 0.08 * h);
            let on = control_fill(mix(rgb(ACCENT), rgb(ACCENT_LIGHTER), h));
            // scaleX 1, 1.16, 1 around its centre while it travels.
            let w = 18. * (1. + 0.16 * (std::f32::consts::PI * t).sin());
            let left = 3. + 18. * x - (w - 18.) / 2.;
            glass_fill(d, mix(off, on, lit)).when(liquid(), |d| d.child(sheen(12.))).child(
                thumb()
                    .id("thumb")
                    .absolute()
                    .top(px(3.))
                    .left(px(left))
                    .w(px(w))
                    .h(px(18.))
                    // The far edge stays put: off it grows right, on it grows left.
                    .group_active("switch", move |s| s.w(px(23.)).left(px(if checked { 16. } else { 3. }))),
            )
        })
        .tab_stop(-3., 15.)
}

/// Arc's filter chip, a 32 px pill: selected reads as a quiet accent tint plus a check
/// that slides in before the label, never colour alone. Act with `.on_click`.
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, selected: bool) -> Animated<Stateful<Div>> {
    let id = id.into();
    let label = label.into();
    div()
        .id(id.clone())
        .role(Role::CheckBox)
        .aria_label(label.clone())
        .aria_toggled(toggled(selected))
        .flex_none()
        .h(px(32.))
        .px(px(12.))
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .when(liquid(), |d| d.relative().child(sheen(16.)))
        .cursor_pointer()
        .text_size(px(FONT_S))
        .font_weight(FontWeight::MEDIUM)
        .fade(id, f32::from(u8::from(selected)), ANIM_FAST, move |d, t, h| {
            let check = eased_toward(selected, t, OUT_CUBIC);
            let border = mix(mix(DIVIDER.rgba(), TEXT_25.rgba(), h), alpha(ACCENT, 0.42 + 0.18 * h), t);
            glass_fill(d, control_fill(mix(rgb(SURFACE), rgb(ACCENT), t * (0.11 + 0.05 * h))))
                .border_color(if liquid() { mix(rim(DIVIDER), border, t) } else { border })
                .text_color(mix(TEXT_SECONDARY.rgba(), rgb(TEXT_PRIMARY), t.max(h)))
                .child(
                    div()
                        .w(px(18. * check))
                        .flex_none()
                        .overflow_hidden()
                        .opacity(check)
                        .child(icon("checkmark", 14.).text_color(rgb(ACCENT))),
                )
                .child(div().truncate().child(label))
        })
        .pressed(0.03)
        .tab_stop(-3., 18.)
}

/// MiniSwitch, 36x20: the inspector and list switch. The padding cancelled by the
/// margin is MouseArea's -6 margin, a larger hit area. Name it with `.aria_label`.
/// Disabled, use `mini_switch_inert`: that margin reaches past its row's `disabled()` layer.
pub fn mini_switch(id: impl Into<ElementId>, checked: bool) -> Animated<Stateful<Div>> {
    // MiniSwitch's ring sits 3 px outside the track, which is 6 px in.
    mini_switch_inert(id, checked).p(px(6.)).m(px(-6.)).cursor_pointer().tab_stop(3., 13.)
}

/// A disabled MiniSwitch: no hit margin and no pointer, so nothing around it reacts.
/// Give it no listener; QML dims the row, not the switch.
pub fn mini_switch_inert(id: impl Into<ElementId>, checked: bool) -> Animated<Stateful<Div>> {
    let id = id.into();
    div().id(id.clone()).role(Role::Switch).aria_toggled(toggled(checked)).flex_none().ease_to(
        id,
        f32::from(u8::from(checked)),
        ANIM_FAST,
        LINEAR,
        move |d, t| {
            // QML eases only the track colour and the knob's x; size, knob colour
            // and the border (drawn here in the track colour when off) snap.
            let x = eased_toward(checked, t, OUT_CUBIC);
            let track = control_fill(mix(rgb(SECONDARY), rgb(ACCENT), t));
            let knob = if checked { 16. } else { 14. };
            d.child(
                div()
                    .relative()
                    .w(px(36.))
                    .h(px(20.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if liquid() { rim(DIVIDER) } else if checked { track } else { alpha(ACCENT, 0.24) })
                    .map(|d| glass_fill(d, track))
                    .when(liquid(), |d| d.child(sheen(8.)))
                    // Offsets count from inside the border: QML's x 3..18 and y (20 - knob) / 2.
                    .child(
                        div()
                            .absolute()
                            .top(px((20. - knob) / 2. - 1.))
                            .left(px(2. + 15. * x))
                            .size(px(knob))
                            .rounded_full()
                            .map(|d| glass_fill(d, if checked { rgb(PRIMARY) } else { TEXT_SECONDARY.rgba() })),
                    ),
            )
        },
    )
}

/// USlider, 220x30 by default; `ratio` is the filled share, 0 to 1. A press and a
/// drag move it; `.on_change` hears the new share, and without it the slider keeps
/// the share itself.
pub fn slider(id: impl Into<ElementId>, ratio: f32) -> Slider {
    let id = id.into();
    Slider {
        id: id.clone(),
        base: div().id(id).relative().w(px(220.)).h(px(30.)).flex_none().cursor_pointer(),
        ratio: ratio.clamp(0., 1.),
        on_change: None,
        range: (0., 100.),
        step: 1.,
        inert: false,
        focus: None,
    }
}

/// USlider's keys, in the slider's own unit: a step, ten for Page Up and Down, the ends
/// for Home and End.
fn slider_key(value: f32, key: &str, (lo, hi): (f32, f32), step: f32) -> Option<f32> {
    let to = match key {
        "left" | "down" => value - step,
        "right" | "up" => value + step,
        "pageup" => value + 10. * step,
        "pagedown" => value - 10. * step,
        "home" => lo,
        "end" => hi,
        _ => return None,
    };
    Some(to.clamp(lo, hi.max(lo)))
}

#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    base: Stateful<Div>,
    ratio: f32,
    on_change: Option<Rc<dyn Fn(f32, &mut Window, &mut App)>>,
    range: (f32, f32),
    step: f32,
    inert: bool,
    focus: Option<FocusHandle>,
}

impl Slider {
    /// What a screen reader calls it, the values at its ends and what one arrow key adds;
    /// 0 to 100 by 1 without it. The share stays 0 to 1 for the owner.
    pub fn named(mut self, name: impl Into<SharedString>, range: (f32, f32), step: f32) -> Self {
        self.base = self.base.aria_label(name);
        (self.range, self.step) = (range, step);
        self
    }

    /// Off the Tab chain, for a slider under `disabled()`: its layer stops the pointer only.
    pub fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }

    /// Takes the keyboard through `focus`, which the owner keeps, so it can move it here.
    pub fn focus_handle(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// Called with the share, 0 to 1, on a press and on every step of a drag. The
    /// owner passes the share back as `ratio` on its next render.
    pub fn on_change(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl Styled for Slider {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        self.base.style()
    }
}

struct SliderState {
    focus: FocusHandle,
    held: bool,
    // Where the pointer last put it: shown while held, so the handle does not wait
    // for the owner's round trip, and afterwards when nobody listens.
    ratio: Option<f32>,
}

/// The share of the track, half a thumb in from each end of the slider, that `x` points at.
fn slider_ratio(x: f32, left: f32, width: f32) -> f32 {
    if width <= 22. { 0. } else { ((x - left - 11.) / (width - 22.)).clamp(0., 1.) }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Slider { id, base, ratio, on_change, range, step, inert, focus } = self;
        // Keyed by the slider's own id: two sliders under one parent each keep their own drag.
        let state = window.use_keyed_state(id, cx, |_, cx| SliderState { focus: cx.focus_handle(), held: false, ratio: None });
        let (held, own) = (state.read(cx).held, state.read(cx).ratio);
        let focus = focus.unwrap_or_else(|| state.read(cx).focus.clone()).tab_stop(!inert);
        let ratio = if held || on_change.is_none() { own.unwrap_or(ratio) } else { ratio };
        let put: Rc<dyn Fn(f32, bool, &mut Window, &mut App)> = {
            let state = state.clone();
            Rc::new(move |r, held, window, cx| {
                state.update(cx, |s, cx| {
                    (s.held, s.ratio) = (held, Some(r));
                    cx.notify();
                });
                if let Some(f) = &on_change {
                    f(r, window, cx);
                }
            })
        };
        let (lo, hi) = range;
        let value = lo + ratio * (hi - lo);
        let set = {
            let put = put.clone();
            move |to: f32, window: &mut Window, cx: &mut App| put(if hi > lo { ((to - lo) / (hi - lo)).clamp(0., 1.) } else { 0. }, false, window, cx)
        };
        let nudge = |by: f32| {
            let set = set.clone();
            move |_: Option<&ActionData>, window: &mut Window, cx: &mut App| set(value + by, window, cx)
        };
        let (typed, told) = (set.clone(), set.clone());
        let base = base
            .role(Role::Slider)
            .aria_numeric_value(f64::from(value))
            .aria_min_numeric_value(f64::from(lo))
            .aria_max_numeric_value(f64::from(hi))
            .aria_numeric_value_step(f64::from(step))
            .aria_disabled(inert)
            .track_focus(&focus)
            // As `tab_stop`: a press leaves the keyboard where it is, but for a text field.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                crate::input::leave_text_field(window, cx);
            })
            .when(!inert, |d| {
                d.on_key_down(move |e: &KeyDownEvent, window, cx| {
                    if !e.keystroke.modifiers.modified()
                        && let Some(to) = slider_key(value, &e.keystroke.key, range, step)
                    {
                        cx.stop_propagation();
                        typed(to, window, cx);
                    }
                })
                .on_a11y_action(AccessibleAction::Increment, nudge(step))
                .on_a11y_action(AccessibleAction::Decrement, nudge(-step))
                .on_a11y_action(AccessibleAction::SetValue, move |data, window, cx| {
                    if let Some(ActionData::NumericValue(to)) = data {
                        told(*to as f32, window, cx);
                    }
                })
            });
        // The pointer is followed from the window, not from the slider's own
        // listeners, so a drag keeps going when it leaves the 30 px strip.
        let pointer = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let put = move |x: Pixels, held: bool, window: &mut Window, cx: &mut App| {
                    put(slider_ratio(f32::from(x), f32::from(bounds.left()), f32::from(bounds.size.width)), held, window, cx)
                };
                let down = put.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && hitbox.is_hovered(window) {
                        down(e.position.x, true, window, cx);
                    }
                });
                if !held {
                    return;
                }
                let release = state.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, _, _, cx| {
                    if e.button == MouseButton::Left {
                        release.update(cx, |s, cx| {
                            s.held = false;
                            cx.notify();
                        });
                    }
                });
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        // A release outside the window never arrives; the next move tells.
                        put(e.position.x, e.pressed_button == Some(MouseButton::Left), window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full();
        base.child(
            // Arc's slider: a 6 px pill track inset by half the 22 px thumb.
            div()
                .absolute()
                .left(px(11.))
                .right(px(11.))
                .top_0()
                .bottom_0()
                .child(
                    div()
                        .absolute()
                        .top(px(12.))
                        .w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(alpha(ACCENT, 0.18))
                        .child(div().h_full().w(relative(ratio)).rounded_full().bg(control_fill(rgb(ACCENT)))),
                )
                .child(thumb().absolute().left(relative(ratio)).ease_to(
                    "scale",
                    if held { 1.15 } else { 1. },
                    ANIM_FAST,
                    LINEAR,
                    // Grows about its centre, as Item.scale does.
                    |t, s| t.size(px(22. * s)).top(px(15. - 11. * s)).ml(px(-11. * s)),
                )),
        )
        .child(pointer)
        .when(focus.is_focused(window), |d| d.child(crate::anim::focus_ring(-3., RADIUS_S)))
    }
}

/// UShortcutList: a chip per binding, with a controller icon where the flag beside it is
/// set, then the add button while there are fewer than four. The add button is
/// UShortcutRecorder in its addStyle:
/// `recording` is Some while it listens, with its focus and the modifiers held so far
/// ("Meta+Shift"). The host records the chord; `on_add` starts or stops the listening,
/// `on_remove` gets the index of the chip whose × was clicked.
pub fn shortcut_list(
    id: impl Into<ElementId>,
    chips: Vec<(bool, SharedString)>,
    name: impl Into<SharedString>,
    recording: Option<(&FocusHandle, &str)>,
    on_add: impl Fn(&mut Window, &mut App) + 'static,
    on_remove: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let n = chips.len();
    let on_remove = Rc::new(on_remove);
    let name = name.into();
    div()
        .id(id)
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .children(chips.into_iter().enumerate().map(|(i, (pad, k))| {
            let on_remove = on_remove.clone();
            // QML: text at 10, close button 20 wide at 2 from the right, all inside the border.
            div()
                .id(("chip", i))
                .h(px(32.))
                .flex()
                .items_center()
                .gap(px(4.))
                .pl(px(9.))
                .pr(px(1.))
                .rounded(px(RADIUS_M))
                .bg(control_fill(rgb(SURFACE_HI)))
                .border_1()
                .border_color(DIVIDER)
                .role(Role::ListItem)
                .aria_label(if pad { format!("{}: {k}", tr("Game controller")).into() } else { k.clone() })
                .aria_description(name.clone())
                .when(pad, |d| d.child(icon("line-gamepad", 16.).text_color(TEXT_SECONDARY)))
                .child(txt(FONT_S + 1.).text_color(rgb(TEXT_PRIMARY)).child(k))
                .child(
                    icon_button("remove", "close", 10., false)
                        .size(px(20.))
                        .aria_label(tr("Remove this binding"))
                        .aria_description(name.clone())
                        .on_click(move |_, window, cx| on_remove(&i, window, cx)),
                )
        }))
        .when(n < 4, |d| {
            let label: SharedString = match recording {
                Some((_, "")) => tr("Press shortcut...").into(),
                Some((_, held)) => format!("{held}+...").into(),
                None if n == 0 => tr("+ Add shortcut").into(),
                None => tr("+ Add alternative").into(),
            };
            let add = div()
                .id("add")
                .h(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_M))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label.clone())
                .aria_description(name)
                .text_size(px(FONT_S + 1.))
                .text_color(rgb(ACCENT))
                .on_click(move |_, window, cx| on_add(window, cx));
            let idle = recording.is_none();
            d.child(match recording {
                // 2 px border inside the box: the text stays where the idle one was.
                Some((focus, _)) => add.track_focus(focus).min_w(px(150.)).px(px(12.)).bg(alpha(ACCENT, 0.16)).border_2().border_color(rgb(ACCENT)),
                None => add.px(px(13.)).border_1().border_color(ACCENT_55),
            }
            .hover_fade(move |s| if idle { s.bg(ACCENT_10) } else { s })
            // activeFocusOnTab: idle, Space or Return starts recording; focused, its border is 2 px accent.
            .when(idle, |a| a.tab_stop(-1., RADIUS_M))
            .child(label))
        })
}

/// Arc's segmented control: `current` None lights no segment; `on_pick` gets the index.
/// Pass `cx.listener(|this, ix: &usize, _, cx| ..)`. Segments share the width; one
/// highlight glides under the labels on a spring and the label colour follows it.
pub fn segmented(
    id: impl Into<ElementId>,
    labels: &[impl Into<SharedString> + Clone],
    current: Option<usize>,
    on_pick: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Animated<Stateful<Div>> {
    let id = id.into();
    let on_pick = Rc::new(on_pick);
    let n = labels.len().max(1) as f32;
    let row = div().relative().size_full().flex().children(labels.iter().enumerate().map(|(ix, label)| {
        let on = current == Some(ix);
        let on_pick = on_pick.clone();
        div()
            .id(ix)
            .role(Role::RadioButton)
            .aria_label(label.clone().into())
            .aria_toggled(toggled(on))
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_size(px(FONT_S))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if on { rgb(TEXT_PRIMARY) } else { TEXT_SECONDARY.rgba() })
            .child(div().truncate().child(label.clone().into()))
            .on_click(move |_, window, cx| on_pick(&ix, window, cx))
            .hover_fade(|d| d.text_color(rgb(TEXT_PRIMARY)))
            .tab_stop(-1., RADIUS_M - 4.)
    }));
    div()
        .id(id.clone())
        .role(Role::RadioGroup)
        .flex_none()
        .h(px(36.))
        .p(px(3.))
        .rounded(px(RADIUS_M))
        .map(|d| glass_fill(d, control_fill(rgb(PRIMARY))))
        .border_1()
        .border_color(if liquid() { rim(DIVIDER) } else { alpha(ACCENT, 0.10) })
        .ease_to(id, current.map_or(0., |ix| ix as f32), ANIM_SPRING, SPRING_SMOOTH, move |d, at| {
            // Under the labels: drawn first, so every label paints over it.
            d.child(
                div()
                    .size_full()
                    .relative()
                    .when(current.is_some(), |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(at / n))
                                .w(relative(1. / n))
                                .rounded(px(RADIUS_M - 4.))
                                // Under glass a dark fill on the track's own fill adds up to
                                // the darkest spot of the pane: the pick takes a light tint.
                                .map(|d| glass_fill(d, if glass() { alpha(TERTIARY, 0.7) } else { rgb(SURFACE_TOP) }))
                                .border_1()
                                .border_color(rim(DIVIDER))
                                .when(liquid(), |d| d.child(sheen(RADIUS_M / 2.)))
                                .shadow(drop_shadow(alpha(0, 0.18), 1., 3.)),
                        )
                    })
                    .child(row),
            )
        })
}

/// SidebarItem, stacked, with the overrides Main.qml's RailItem gives it.
pub fn sidebar_item(window: &Window, icon_name: &'static str, label: &'static str, active: bool) -> Animated<Stateful<Div>> {
    // fontSizeMode: Text.HorizontalFit down to minimumPixelSize 9: German and Italian
    // labels run past the tile at 11 px. What is still too long elides.
    let weight = if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM };
    // 2 px short of the tile: a label measured to the exact room still elides once
    // rendered, as macOS's San Francisco lays out a fraction wider than its shaped line.
    let room = 68. - 2. * 2. - 2.;
    let size = (11. * room / text_width(window, label, 11., weight, None)).clamp(9., 11.);
    div()
        .id(label)
        // ListItem, not a tab: there is no tab list around the rail (SidebarItem.qml).
        .role(Role::ListItem)
        .aria_label(label)
        .aria_selected(active)
        .w(px(68.))
        .h(px(56.))
        .flex()
        .flex_none()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .px(px(2.))
        .rounded(px(10.))
        .cursor_pointer()
        .child(icon(icon_name, 20.).map(|i| {
            if active {
                i.text_color(rgb(ACCENT))
            } else {
                i.text_color(TEXT_SECONDARY)
            }
        }))
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(px(size))
                .font_weight(weight)
                .map(|d| if active { d.text_color(rgb(TEXT_PRIMARY)) } else { d.text_color(TEXT_SECONDARY) })
                .child(label),
        )
        .fade(label, f32::from(u8::from(active)), ANIM_FAST, |d, t, h| d.bg(state_bg(t, h, control_fill(rgb(SECONDARY)), control_fill(rgb(SURFACE_TOP)))))
        .tab_stop(1., 9.)
}

/// SettingsPage's SettingRow card. `icon_name` "" drops the tile. An unavailable row
/// dims and disables its control and shows `hint` (when set) in danger instead of `help`.
pub fn setting_row(
    icon_name: &'static str,
    label: impl Into<SharedString>,
    help: impl Into<SharedString>,
    available: bool,
    hint: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    let hint = hint.into();
    let hinted = !available && !hint.is_empty();
    let detail = if hinted { hint } else { help.into() };
    let slot = div().flex_none().child(control);
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(SPACING_S))
        .p(px(SPACING_M - 1.))
        .rounded(px(RADIUS_M))
        .bg(card_fill(rgb(SURFACE)))
        .border_1()
        .border_color(rim(alpha(ACCENT, 0.10)))
        .child(
            div()
                .min_h(px(44.))
                .flex()
                .items_center()
                .gap(px(SPACING_M))
                .when(!icon_name.is_empty(), |d| {
                    d.child(
                        div()
                            .size(px(32.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_S))
                            .bg(alpha(ACCENT, 0.14))
                            .when(!available, |d| d.opacity(0.5))
                            .child(icon(icon_name, 18.).text_color(rgb(ACCENT))),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .when(!available, |d| d.opacity(0.5))
                                        .child(label.into()),
                                )
                                .when(hinted, |d| d.child(help_badge("help-badge"))),
                        )
                        .when(!detail.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(FONT_S))
                                    .map(|d| {
                                        if hinted {
                                            d.text_color(rgb(DANGER))
                                        } else {
                                            d.text_color(TEXT_SECONDARY)
                                        }
                                    })
                                    .child(detail),
                            )
                        }),
                )
                .child(if available { slot } else { disabled(slot, 0.5) }),
        )
}

/// The "?" badge beside a setting's label.
pub fn help_badge(id: impl Into<ElementId>) -> Animated<Stateful<Div>> {
    div()
        .id(id)
        .role(Role::Button)
        .size(px(16.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(TEXT_TERTIARY)
        .text_color(TEXT_TERTIARY)
        .hover_fade(|s| s.bg(rgb(ACCENT)).border_color(rgb(ACCENT)).text_color(rgb(TEXT_ON_ACCENT)))
        .cursor_pointer()
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .child("?")
        .tab_stop(-1., 8.)
}

/// A page: the main column, then the inspector at the right edge. The shell's slot
/// bounds it, so either side scrolls on its own.
pub fn page(main: impl IntoElement, aside: impl IntoElement) -> Div {
    div().size_full().flex().child(main).child(aside)
}

/// The page's own Flickable: margins 40 and 20, children 18 apart.
pub fn main_column(id: impl Into<ElementId>, children: impl IntoIterator<Item = Div>) -> Stateful<Div> {
    main_column_at(id, children, 20.)
}

/// main_column with `y` above and below the column, which spaces its children itself.
pub fn main_column_at(id: impl Into<ElementId>, children: impl IntoIterator<Item = Div>, y: f32) -> Stateful<Div> {
    div().id(id).flex_1().min_w_0().h_full().overflow_y_scroll().child(
        div().px(px(40.)).py(px(y)).flex().flex_col().gap(px(18.)).children(children),
    )
}

/// Inspector: the 300 px option column at a page's right edge. Fill it with
/// inspector_section()s split by inspector_divider()s; name it with `.aria_label`.
pub fn inspector(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Pane)
        .w(px(INSPECTOR_W))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .bg(bar(SURFACE))
        .border_l_1()
        .border_color(rim(alpha(ACCENT, 0.10)))
}

/// One inspector section: 20 px sides, the pages' compact and roomy paddings; the
/// first section sits lower.
pub fn inspector_section(compact: bool, first: bool) -> Div {
    let top = match (first, compact) {
        (true, true) => 14.,
        (true, false) => 22.,
        (false, true) => 12.,
        (false, false) => 18.,
    };
    div()
        .flex()
        .flex_none()
        .flex_col()
        .px(px(20.))
        .pt(px(top))
        .pb(px(if compact { 12. } else { 18. }))
        .gap(px(if compact { 10. } else { 14. }))
}

pub fn inspector_divider() -> Div {
    div().flex_none().w_full().h(px(1.)).bg(alpha(ACCENT, 0.10))
}

/// The bold title and secondary line that open an inspector section.
pub fn inspector_heading(title: impl Into<SharedString>, sub: impl Into<SharedString>) -> Div {
    let sub = sub.into();
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .when(!sub.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(FONT_S))
                    .text_color(TEXT_SECONDARY)
                    .child(sub),
            )
        })
}

/// InspectorRow: label and optional sub ("" for none) on the left, the control on the
/// right. The sub keeps to two lines, as in QML's compact mode; `inspector_row_full` shows
/// all of it. Disable with `disabled(row, 0.5)`.
pub fn inspector_row(
    label: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    inspector_row_lines(label, sub, control, true)
}

/// InspectorRow without `compact`: the sub wraps to as many lines as it needs.
pub fn inspector_row_full(
    label: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    inspector_row_lines(label, sub, control, false)
}

fn inspector_row_lines(
    label: impl Into<SharedString>,
    sub: impl Into<SharedString>,
    control: impl IntoElement,
    compact: bool,
) -> Div {
    let sub = sub.into();
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label.into()),
                )
                .when(!sub.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(FONT_S))
                            .text_color(TEXT_SECONDARY)
                            .when(compact, |d| d.line_clamp(2).text_ellipsis())
                            .child(sub),
                    )
                }),
        )
        .child(div().flex_none().child(control))
}

/// SectionLabel: small caps heading. Qt's 0.88 px letter spacing has no gpui equivalent.
/// Like a Qt Text it keeps its line when the text is empty.
pub fn section_label(text: &str) -> Div {
    div()
        .min_h(px(15.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(TEXT_SECONDARY)
        .child(text.to_uppercase())
}

/// A section: its SectionLabel, then the body, 12 px apart.
pub fn section(label: &str, body: impl IntoElement) -> Div {
    div().flex().flex_col().gap(px(12.)).child(section_label(label)).child(body)
}

/// The 13 px Medium label InspectorRow puts over or beside a control.
pub fn field_label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(TEXT_PRIMARY))
        .child(text.into())
}

/// A field_label over its control, 8 px apart.
pub fn labeled(label: impl Into<SharedString>, body: impl IntoElement) -> Div {
    div().flex().flex_col().gap(px(8.)).child(field_label(label)).child(body)
}

/// PageTitle, 26 px, the text doubles as the id. Qt's -0.52 px letter spacing has no
/// gpui equivalent.
pub fn page_title(text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(text.clone())
        .role(Role::Heading)
        .aria_label(text.clone())
        .truncate()
        .text_size(px(26.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(TEXT_PRIMARY))
        .child(text)
}

/// Link: accent text; the 4 px padding cancelled by the margin is MouseArea's
/// -4 margin, a larger hit area.
pub fn link(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Animated<Stateful<Div>> {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Link)
        .aria_label(text.clone())
        .flex_none()
        .p(px(4.))
        .m(px(-4.))
        .text_size(px(FONT_S))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(ACCENT))
        .hover_fade(|s| s.text_color(rgb(ACCENT_LIGHTER)))
        .cursor_pointer()
        .child(text)
        // 3 px outside the text, which is 4 px in.
        .tab_stop(1., 3.)
}

/// Main.qml's page switch. Its actions live in the binary, so they go by name: `page`
/// is Capture, Record, Clips, Edit, History, Funic, Servers or Settings.
pub fn show_page(page: &str, window: &mut Window, cx: &mut App) {
    if let Ok(action) = cx.build_action(&format!("unisic::Show{page}"), None) {
        window.dispatch_action(action, cx);
    }
}

/// Main.qml openSettingsAt, waiting for the Settings page to take it: the pane named
/// `tab`, at its row labeled `query` when there is one, or `query` in its search when
/// `tab` is "".
pub struct SettingsAt(pub Option<(&'static str, SharedString)>);

impl gpui::Global for SettingsAt {}

/// A unisic://theme/<id> link of the website's gallery, waiting for the Settings page
/// to ask whether to install that theme.
pub struct ThemeLink(pub Option<String>);

impl gpui::Global for ThemeLink {}

pub fn open_settings(tab: &'static str, query: &str, window: &mut Window, cx: &mut App) {
    cx.set_global(SettingsAt(Some((tab, query.to_owned().into()))));
    show_page("Settings", window, cx);
}

/// Ctrl, and on macOS also Command: the modifier of every in-app shortcut. A Mac takes
/// Ctrl too, which a remote desktop from a PC (RustDesk) sends in Command's place.
pub fn cmd(m: &gpui::Modifiers) -> bool {
    m.control || cfg!(target_os = "macos") && m.platform
}

/// [`cmd`]'s key as a key cap names it.
pub const CMD: &str = if cfg!(target_os = "macos") { "\u{2318}" } else { "Ctrl" };

/// `text` naming "Ctrl+" chords, with [`CMD`] in their place on macOS.
pub fn chords(text: &str) -> String {
    if cfg!(target_os = "macos") { text.replace("Ctrl+", CMD) } else { text.into() }
}

/// Kbd: a key cap. On macOS the modifier names become the symbols a Mac shows, run
/// together ("Ctrl K" is a global hotkey's Control there, [`CMD`] is Command).
pub fn kbd(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let cap = div()
        .min_w(px(22.))
        .h(px(22.))
        .px(px(5.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .border_1()
        // Liquid Glass: a clear capsule of the same glass, not a dark well in it.
        .map(|d| match liquid() {
            true => glass_fill(d.rounded_full().border_color(rim(DIVIDER)), alpha(TEXT_PRIMARY, 0.08)),
            false => d.rounded(px(5.)).bg(control_fill(rgb(PRIMARY))).border_color(alpha(ACCENT, 0.18)),
        })
        // Fills the cap inside its border, for the reason in [`button`].
        .line_height(px(20.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(alpha(TEXT_PRIMARY, 0.85))
        .whitespace_nowrap();
    if !cfg!(target_os = "macos") {
        return cap.font_family(FONT_MONO).text_size(px(11.)).child(text);
    }
    // Menlo has no modifier symbols: the fallback drew them small and low against the
    // letter. The system face has them, and each key is its own box, a hair apart.
    cap.font_family(FONT_FAMILY)
        .text_size(px(12.))
        .gap(px(2.))
        .children(text.split(' ').map(|k| SharedString::from(key_glyph(k).to_owned())))
}

/// The width of [`kbd`] with `text`; macOS draws its symbols narrower.
fn kbd_width(window: &Window, text: &str) -> f32 {
    (text_width(window, text, 11., FontWeight::MEDIUM, Some(FONT_MONO)) + 12.).max(22.)
}

/// A key's name as macOS prints it: the modifiers as their symbols.
fn key_glyph(key: &str) -> &str {
    match key {
        "Meta" => "\u{2318}",
        "Ctrl" => "\u{2303}",
        "Alt" => "\u{2325}",
        "Shift" => "\u{21E7}",
        k => k,
    }
}

/// A chord's keys (`settings::keys`) as running text: "Meta+Shift+I", on macOS "\u{21E7}\u{2318}I",
/// the modifiers in Apple's order.
pub fn chord(keys: &[String]) -> String {
    if !cfg!(target_os = "macos") {
        return keys.join("+");
    }
    let mut keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    keys.sort_by_key(|k| ["Ctrl", "Alt", "Shift", "Meta"].iter().position(|m| m == k).unwrap_or(4));
    keys.into_iter().map(key_glyph).collect()
}

/// The tiles' shared look: SURFACE_TOP and a stronger border on hover, half opacity
/// when disabled. Enabled, a Tab stop with its ring 4 px outside the `radius` corners.
pub fn interactive(mut d: Stateful<Div>, enabled: bool, radius: f32) -> Animated<Stateful<Div>> {
    let id = d.interactivity().element_id.clone().expect("a tile has an id");
    if enabled {
        d.cursor_pointer()
            .fade(id, 0., ANIM_FAST, |d, _, h| {
                d.bg(card_fill(mix(rgb(SURFACE), rgb(SURFACE_TOP), h))).border_color(rim(mix(ACCENT_10, ACCENT_32, h)))
            })
            .tab_stop(-5., radius + 4.)
    } else {
        d.opacity(0.5).ease_to(id, 0., ANIM_FAST, LINEAR, |d, _| d)
    }
}

fn tile_name(title: &str, sub: &str, hotkey: &[String]) -> String {
    if hotkey.is_empty() {
        format!("{title}, {sub}")
    } else {
        unisic_i18n::arg(tr("%1, %2, shortcut %3"), &[&title, &sub, &hotkey.join("+")])
    }
}

/// What an ActionTile shows. `hotkey` holds the keys of one shortcut (settings::keys), none for no shortcut.
pub struct Tile {
    pub icon: &'static str,
    pub icon_color: Rgba,
    pub title: &'static str,
    pub sub: SharedString,
    pub hotkey: Vec<String>,
    pub enabled: bool,
}

/// ActionTile, 56 px high and `width` wide. The key cap gives way before it would
/// clip the title; the shortcut stays in the accessible name. The 1 px border sits
/// inside the box in gpui, hence paddings 1 px under QML's.
pub fn action_tile(
    id: impl Into<ElementId>,
    t: Tile,
    width: f32,
    compact: bool,
    window: &Window,
) -> Animated<Stateful<Div>> {
    let icon_x = if compact { 8. } else { 10. };
    let icon_w = if compact { 28. } else { 34. };
    let gap = if compact { 8. } else { 12. };
    let keys = t.hotkey.join(" ");
    let key_w = kbd_width(window, &keys);
    let show_key = !keys.is_empty()
        && width - icon_x - icon_w - gap - 32. - key_w
            >= text_width(window, t.title, 13., FontWeight::SEMIBOLD, None);
    div()
        .id(id)
        .flex_none()
        .w(px(width))
        .h(px(56.))
        .flex()
        .items_center()
        .pl(px(icon_x - 1.))
        .pr(px(9.))
        .rounded(px(10.))
        .bg(card_fill(rgb(SURFACE)))
        .border_1()
        .border_color(rim(ACCENT_10))
        .role(Role::Button)
        .aria_label(tile_name(t.title, &t.sub, &t.hotkey))
        .map(|d| interactive(d, t.enabled, 10.))
        .child(
            div()
                .flex_none()
                .size(px(icon_w))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(control_fill(rgb(SECONDARY)))
                .child(icon(t.icon, 18.).text_color(t.icon_color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .ml(px(gap))
                .when(show_key, |d| d.mr(px(12.)))
                .flex()
                .flex_col()
                .child(
                    txt(13.)
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(t.title),
                )
                .child(txt(FONT_S).truncate().text_color(TEXT_SECONDARY).child(t.sub)),
        )
        .when(show_key, |d| d.child(kbd(keys)))
}

/// What a SourceTile shows. `sub_lines` is QML's subLines: 2 wraps the sub and keeps
/// room for both lines (QML's compact default), 1 elides it on one line.
pub struct SourceTile {
    pub title: &'static str,
    pub sub: SharedString,
    pub hotkey: Vec<String>,
    pub bindable: bool,
    /// What "set one" searches Settings for (the hotkey row's label), "" for the Hotkeys pane.
    pub hotkey_search: &'static str,
    pub sub_lines: usize,
    pub enabled: bool,
}

/// SourceTile, `width` wide. `art(k)` draws the 220x132 TileArt at scale k <= 1, the
/// Loader scale in QML; the kit centres it in the art box.
pub fn source_tile(
    id: impl Into<ElementId>,
    t: SourceTile,
    art: impl FnOnce(f32) -> Div,
    width: f32,
    compact: bool,
    window: &Window,
) -> Animated<Stateful<Div>> {
    let art_w = width - 20.;
    let art_h = if compact { (art_w * 132. / 220.).round().min(132.) } else { 132. };
    let k = (art_w / 220.).min(art_h / 132.).min(1.);
    let hotkey_row = div().h(px(22.)).px(px(4.)).flex().items_center().gap(px(4.));
    let hotkey_row = if !t.hotkey.is_empty() {
        // Past the paddings and the border. Keys that do not fit there side by side share one cap.
        let room = width - 28.;
        let apart: f32 = t.hotkey.iter().map(|k| kbd_width(window, k) + 4.).sum();
        hotkey_row.map(|row| if apart - 4. <= room {
            row.children(t.hotkey.iter().map(|k| kbd(k.clone())))
        } else {
            let keys = chord(&t.hotkey);
            let size = 11. * (room - 12.) / text_width(window, &keys, 11., FontWeight::MEDIUM, None);
            row.child(kbd(keys).font_family(FONT_FAMILY).text_size(px(size.clamp(9., 11.))).max_w_full().overflow_hidden().debug_selector(|| "chord".into()))
        })
    } else if t.bindable {
        hotkey_row
            .child(txt(FONT_S).min_w_0().truncate().text_color(TEXT_SECONDARY).child(tr("No hotkey yet,")))
            .child(link("setHotkey", tr("set one")).aria_description(tr("Open Settings at Hotkeys")).debug_selector(|| "setHotkey".into()).on_click(move |_, window, cx| {
                // Its own click, never also the tile's, which would start a capture.
                cx.stop_propagation();
                match t.hotkey_search {
                    "" => open_settings("Hotkeys", "", window, cx),
                    query => open_settings("", query, window, cx),
                }
            }))
    } else {
        hotkey_row
    };
    let sub = txt(13.).text_color(TEXT_SECONDARY);
    let sub = if t.sub_lines > 1 {
        sub.h(px((t.sub_lines as f32 * 13. * LINE_HEIGHT).ceil()))
            .line_clamp(t.sub_lines)
            .text_ellipsis()
    } else {
        sub.truncate()
    };
    div()
        .id(id)
        .flex_none()
        .w(px(width))
        .flex()
        .flex_col()
        .gap(px(if compact { 10. } else { 14. }))
        .px(px(9.))
        .pt(px(9.))
        .pb(px(13.))
        .rounded(px(12.))
        .bg(card_fill(rgb(SURFACE)))
        .border_1()
        .border_color(rim(ACCENT_10))
        .role(Role::Button)
        .aria_label(tile_name(t.title, &t.sub, &t.hotkey))
        .map(|d| interactive(d, t.enabled, 12.))
        .child(
            div()
                .h(px(art_h))
                .rounded(px(8.))
                // On a card that is already a pane: a second card fill would add up to dark.
                .bg(bar(BACKGROUND))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .child(art(k)),
        )
        .child(
            div()
                .px(px(4.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    txt(14.)
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(t.title),
                )
                .child(sub.child(t.sub)),
        )
        .child(hotkey_row)
}

/// One RecentStrip entry. `badge` is "" for none and is drawn upper-case.
pub struct Recent {
    /// The file a click opens; None for an entry that kept no file (an upload's link only).
    pub file: Option<Arc<Path>>,
    pub name: SharedString,
    pub meta: SharedString,
    pub badge: SharedString,
    pub video: bool,
    pub thumb: Option<Arc<Path>>,
    /// Starred: Delete does nothing.
    pub starred: bool,
    /// An upload's link, "" for none.
    pub link: SharedString,
    /// What the buttons over the thumbnail do.
    pub act: RecentAct,
}

/// A button over a RecentStrip thumbnail.
#[derive(Clone, Debug, PartialEq)]
pub enum FileAct {
    /// Shows or plays it in a small window on top.
    Float,
    Copy,
    Upload,
    /// Copies this link of an upload.
    Link(SharedString),
    Delete,
}

/// The path is empty for an entry that kept no file.
pub type RecentAct = Rc<dyn Fn(FileAct, &Path, &mut App)>;

/// The buttons at the bottom of a thumbnail, there while the pointer is on its tile. Not
/// drawn otherwise, so a tap or a press never meets one it cannot see.
fn file_buttons(it: &Recent, cell_w: f32) -> impl IntoElement {
    // Four side by side, 4 px in from the 1 px border, on a tile a short window made narrow.
    let size = ((cell_w - 10.) / 4.).floor().min(24.);
    let button = |id: &'static str, icon: &'static str, tip: &'static str, does: FileAct| {
        if does == FileAct::Delete && it.starred {
            return icon_button_inert(id, icon, 14.).size(px(size)).into_any_element();
        }
        let (file, act) = (it.file.clone().unwrap_or_else(|| Path::new("").into()), it.act.clone());
        icon_button_tip(id, icon, 14., false, tip, (size, size))
            .debug_selector(|| id.into())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                act(does.clone(), &file, cx);
            })
            .into_any_element()
    };
    let (float, copy) = if it.video {
        (tr("Play in a small window (picture in picture)"), tr("Copy file"))
    } else {
        (tr("Pin as floating preview"), tr("Copy image"))
    };
    let saved = it.file.is_some();
    // One place for both: a fifth button would not fit the narrowest tile.
    let share = if !it.link.is_empty() {
        Some(button("copy-link", "globe", tr("Copy link"), FileAct::Link(it.link.clone())))
    } else {
        saved.then(|| button("upload-file", "upload-cloud", tr("Upload"), FileAct::Upload))
    };
    div()
        .absolute()
        .right(px(4.))
        .bottom(px(4.))
        .flex()
        .rounded(px(RADIUS_M))
        .bg(card_fill(rgb(SURFACE)))
        .invisible()
        .group_hover("recent", |s| s.visible())
        // A press here, on a dimmed button too, neither opens the tile nor starts its drag.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(saved, |d| d.child(button("float-file", "window-pin", float, FileAct::Float)).child(button("copy-file", "content-copy", copy, FileAct::Copy)))
        .children(share)
        .when(saved, |d| d.child(button("delete-file", "edit-delete", tr("Delete (moves file to trash)"), FileAct::Delete)))
}

/// A capture's thumbnail over its bordered box, as the QML Image there: cropped to fill
/// (PreserveAspectCrop) inside the 1 px border, corners rounded to 7. gpui reads and
/// decodes it off the UI thread; until then, or when the file is gone, the box's glyph
/// under it shows. Give the list an image cache (`drawn_only`), or every thumbnail ever
/// shown stays decoded in the app-wide asset cache.
pub fn thumbnail(path: Arc<Path>) -> Img {
    // Sized, not only inset: img() takes the picture's own size where none is set.
    img(path).absolute().inset_0().size_full().rounded(px(7.)).object_fit(ObjectFit::Cover)
}

/// The thumbnail under the pointer while a capture is dragged out to another app.
struct DragOut(Option<Arc<Path>>);

impl gpui::Render for DragOut {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Its own cache: a full-size file shown here is dropped once the drag ends.
        div().w(px(120.)).h(px(75.)).rounded(px(6.)).overflow_hidden().bg(rgb(BACKGROUND)).opacity(0.85).image_cache(drawn_only("drag-out")).children(
            self.0.clone().map(|thumb| img(thumb).size_full().object_fit(ObjectFit::Cover)),
        )
    }
}

/// A capture shown anywhere but the editor drags out as its file: past the window's edge
/// a real file drag, for a file manager, a chat or a video editor to take. A click still
/// clicks; the drag starts only once the pointer moves.
pub fn drag_out(d: Stateful<Div>, file: Arc<Path>, thumb: Option<Arc<Path>>) -> Stateful<Div> {
    let picture = DragPicture::default();
    let slot = picture.clone();
    d.on_drag(file, move |_: &Arc<Path>, _, _, cx| {
        if let Some(thumb) = thumb.clone() {
            slot.load(cx, move || {
                let rgba = image::open(&*thumb).ok()?.into_rgba8();
                drag_picture(rgba.width(), rgba.height(), rgba.as_raw(), false)
            });
        }
        cx.new(|_| DragOut(thumb.clone()))
    })
    .external_drag_payload(move |file: &Arc<Path>, _, _| Some(picture.files(file.to_path_buf())))
}

/// The picture a file drag shows once it leaves the window, where the in-app ghost cannot
/// follow. Made off the UI thread when the drag starts; a drag out before it is ready shows
/// the platform's file icon.
#[derive(Clone, Default)]
pub struct DragPicture(Arc<std::sync::Mutex<Option<gpui::DragImage>>>);

impl DragPicture {
    /// Runs `make` in the background and keeps what it returns for [`Self::files`].
    pub fn load(&self, cx: &App, make: impl FnOnce() -> Option<gpui::DragImage> + Send + 'static) {
        let slot = self.0.clone();
        cx.background_spawn(async move {
            let picture = make();
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = picture;
        })
        .detach();
    }

    /// The platform drag of `file`, with the picture if it is ready.
    pub fn files(&self, file: std::path::PathBuf) -> gpui::ExternalDragPayload {
        let paths = gpui::FileDragPaths::new([(file, false)]);
        let picture = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        gpui::ExternalDragPayload::Files(match picture {
            Some(picture) => paths.with_image(picture),
            None => paths,
        })
    }
}

/// `w` x `h` 4-byte `pixels` as [`DragOut`] draws them: 120x75 px, cropped to fill, 6 px
/// corners, 85% opaque. `bgra` says the channels are already in the platform's order, else
/// RGBA; the alpha is straight.
pub fn drag_picture(w: u32, h: u32, pixels: &[u8], bgra: bool) -> Option<gpui::DragImage> {
    const W: u32 = 120;
    const H: u32 = 75;
    const RADIUS: f32 = 6.;
    if w == 0 || h == 0 {
        return None;
    }
    let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, pixels)?;
    // The largest centered part with the ghost's proportions.
    let (cw, ch) = if w * H > h * W { ((h * W / H).max(1), h) } else { (w, (w * H / W).max(1)) };
    let part = image::imageops::crop_imm(&pixels, (w - cw) / 2, (h - ch) / 2, cw, ch);
    let mut small = image::imageops::thumbnail(&*part, W, H);
    for (x, y, p) in small.enumerate_pixels_mut() {
        // Distance past the rounded corner's circle: the share of the pixel it leaves inside.
        let dx = (RADIUS - x as f32 - 0.5).max(x as f32 + 0.5 - (W as f32 - RADIUS)).max(0.);
        let dy = (RADIUS - y as f32 - 0.5).max(y as f32 + 0.5 - (H as f32 - RADIUS)).max(0.);
        let inside = (RADIUS + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
        let a = p[3] as f32 / 255. * inside * 0.85;
        let [c0, c1, c2] = [p[0], p[1], p[2]].map(|c| (c as f32 * a).round() as u8);
        p.0 = if bgra { [c0, c1, c2, (a * 255.).round() as u8] } else { [c2, c1, c0, (a * 255.).round() as u8] };
    }
    gpui::DragImage::new(W, H, small.into_raw().into())
}

/// An image cache that keeps only the pictures its children drew in the last frame.
/// gpui's `retain_all` keeps each one until the list leaves the screen: the Recent strip,
/// one new thumbnail a capture, grew 0.6 MB a capture. `provide` runs twice a frame
/// (layout, then paint); an `img` loads in layout, and in paint unless hidden. A picture
/// not loaded over three `provide`s, a whole frame, is no longer drawn. Not for children
/// in a `.cached()` view, whose replayed frames load nothing.
pub fn drawn_only(id: impl Into<ElementId>) -> DrawnOnly {
    DrawnOnly(id.into())
}

pub struct DrawnOnly(ElementId);

/// Each picture with the `provide`s since it was last loaded.
pub struct DrawnImages(HashMap<u64, (ImageCacheItem, u8)>);

impl DrawnImages {
    fn new(cx: &mut App) -> Entity<Self> {
        let cache = cx.new(|_| DrawnImages(HashMap::new()));
        cx.observe_release(&cache, |cache, cx| {
            for (item, _) in std::mem::take(&mut cache.0).into_values() {
                if let Some(Ok(image)) = item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        cache
    }
}

impl ImageCache for DrawnImages {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let (item, idle) = self.0.entry(gpui::hash(resource)).or_insert_with(|| (ImageCacheItem::new(resource, cx), 0));
        *idle = 0;
        item.use_image(window)
    }
}

impl ImageCacheProvider for DrawnOnly {
    fn provide(&mut self, window: &mut Window, cx: &mut App) -> AnyImageCache {
        let cache = window.with_global_id(self.0.clone(), |id, window| {
            window.with_element_state::<Entity<DrawnImages>, _>(id, |cache, _| {
                let cache = cache.unwrap_or_else(|| DrawnImages::new(cx));
                (cache.clone(), cache)
            })
        });
        cache.update(cx, |cache, cx| {
            cache.0.retain(|_, (item, idle)| {
                *idle += 1;
                let drawn = *idle < 3;
                if !drawn && let Some(Ok(image)) = item.get() {
                    cx.drop_image(image, Some(window));
                }
                drawn
            })
        });
        cache.into()
    }
}

/// RecentStrip's GridView sizing: tiles per row, tile width, thumbnail height, rows.
pub fn recent_grid(width: f32, available: f32, lh: f32, count: usize) -> (f32, f32, f32, f32) {
    let spacing = 14.;
    let view_w = width + spacing;
    // The heading is one 12 px line (the Link), then the column's 12 px spacing.
    let room = available - 12. * lh - 12.;
    let fit_cell_w = ((room - 8. - 40.) * 16. / 10.).floor();
    let mut per_row = (view_w / (150. + spacing)).floor().max(1.);
    if fit_cell_w > 80. {
        per_row = per_row.max((view_w / (fit_cell_w + spacing)).ceil().min(6.));
    }
    let cell_w = (view_w / per_row).floor() - spacing;
    let thumb_h = (cell_w * 10. / 16.).round();
    let fit_rows = ((room + spacing) / (thumb_h + 48. + spacing)).floor().max(1.);
    let rows = fit_rows.min((count as f32 / per_row).ceil()).max(1.);
    (per_row, cell_w, thumb_h, rows)
}

/// RecentStrip's minute timer: redraws the view every 60 s, so "2 min ago" moves on
/// while the page shows. The view keeps the task; dropping it with the page stops it.
pub fn minute_redraw<T: 'static>(cx: &mut Context<T>) -> gpui::Task<()> {
    cx.spawn(async |view, cx| {
        loop {
            cx.background_executor().timer(std::time::Duration::from_secs(60)).await;
            if view.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        }
    })
}

/// Asks `poll` at once and then `every` so often, only while `window` is on the screen: a
/// minimized or hidden one waits without waking, and is asked for again when it is back.
/// `poll` answers false to stop. The view keeps the task; dropping it stops the asking.
pub fn poll_while_visible<T: 'static>(
    every: std::time::Duration,
    window: &Window,
    cx: &mut Context<T>,
    poll: impl AsyncFn(&gpui::WeakEntity<T>, &mut gpui::AsyncApp) -> bool + 'static,
) -> gpui::Task<()> {
    let (back, shown) = async_channel::bounded(1);
    let watch = window.observe_window_visibility(move |visibility, _, _| {
        if visibility.is_visible() {
            let _ = back.try_send(());
        }
    });
    cx.spawn_in(window, async move |view, cx| {
        let _watch = watch;
        while let Ok(visible) = cx.update(|window, _| window.is_visible()) {
            if !visible {
                if shown.recv().await.is_err() {
                    return;
                }
            } else if poll(&view, cx).await {
                cx.background_executor().timer(every).await;
            } else {
                return;
            }
        }
    })
}

/// RecentStrip: the heading with "Open History", then a grid of thumbnails sized from
/// `width` and the `available` height the way QML's GridView does, or `empty` when
/// there are no items. `lh` is qt_line(window). An item without a thumbnail shows its
/// stand-in icon. `open(Some(i))` for a click on item `i` (RecentStrip's activate, which
/// each page words: openToEdit or not), `open(None)` for "Open History".
pub fn recent_strip_on(
    id: impl Into<ElementId>,
    title: &str,
    list_name: &'static str,
    empty: &'static str,
    items: &[Recent],
    width: f32,
    available: f32,
    lh: f32,
    open: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let open = Rc::new(open);
    let (open_item, open_history) = (open.clone(), open);
    let spacing = 14.;
    // The GridView is one gap wider: a cell is the tile plus the gap after it.
    let view_w = width + spacing;
    let (per_row, cell_w, thumb_h, rows) = recent_grid(width, available, lh, items.len());
    let base_h = thumb_h + 8. + 40.;
    let shown = (per_row * rows) as usize;
    let tile = |(i, it): (usize, &Recent)| {
        let name: Vec<&str> =
            [&*it.name, &*it.badge, &*it.meta].into_iter().filter(|p| !p.is_empty()).collect();
        div().w(px(view_w / per_row)).h(px(base_h + spacing)).child(
            div()
                .id(i)
                .group("recent")
                .w(px(cell_w))
                .h(px(base_h))
                .flex()
                .flex_col()
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(name.join(", "))
                .on_click({
                    let open = open_item.clone();
                    move |_, window, cx| open(Some(i), window, cx)
                })
                .map(|d| match &it.file {
                    Some(file) => drag_out(d, file.clone(), it.thumb.clone()),
                    None => d,
                })
                .child(
                    div()
                        .relative()
                        .h(px(thumb_h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .bg(card_fill(rgb(BACKGROUND)))
                        .border_1()
                        .border_color(ACCENT_12)
                        .group_hover("recent", |s| s.border_color(ACCENT_45))
                        .child(
                            icon(if it.video { "camera-video" } else { "image" }, 24.)
                                .text_color(TEXT_TERTIARY),
                        )
                        .children(it.thumb.clone().map(thumbnail))
                        .when(!it.badge.is_empty(), |d| {
                            // 6 px from the outer edge, 5 inside the border.
                            d.child(
                                div()
                                    .absolute()
                                    .left(px(5.))
                                    .top(px(5.))
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(alpha(MEDIA_BASE, 0.72))
                                    .child(
                                        txt(10.)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(MEDIA_TEXT))
                                            .child(it.badge.to_uppercase()),
                                    ),
                            )
                        })
                        .when(it.file.is_some() || !it.link.is_empty(), |d| d.child(file_buttons(it, cell_w))),
                )
                .child(
                    div()
                        .pt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            txt(11.)
                                .font_family(FONT_MONO)
                                .text_color(rgb(TEXT_PRIMARY))
                                .truncate()
                                .child(it.name.clone()),
                        )
                        .child(txt(FONT_S).text_color(TEXT_SECONDARY).truncate().child(it.meta.clone())),
                ),
        )
    };
    div()
        .id(id)
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_label(title))
                .child(link("openHistory", tr("Open History")).on_click(move |_, window, cx| open_history(None, window, cx))),
        )
        .child(
            div()
                // Freed with the strip, when the page goes.
                .image_cache(drawn_only("thumbs"))
                .id("list")
                .role(Role::List)
                .aria_label(list_name)
                .w(px(width))
                .h(px(rows * (base_h + spacing) - spacing))
                .map(|d| {
                    if items.is_empty() {
                        d.flex().items_center().justify_center().child(
                            div()
                                .w(px((width - 48.).max(0.)))
                                .text_center()
                                .text_size(px(FONT_M))
                                .text_color(TEXT_TERTIARY)
                                .child(empty),
                        )
                    } else {
                        // A row each, not one wrapping box: cells of view_w / per_row add up to
                        // a hair over view_w, and the last one went down to a second row.
                        let n = per_row as usize;
                        d.children(items[..shown.min(items.len())].chunks(n).enumerate().map(|(r, row)| {
                            div().w(px(view_w)).flex().children(row.iter().enumerate().map(|(c, it)| tile((r * n + c, it))))
                        }))
                    }
                }),
        )
}

/// HeaderButton: the 36 px page-header action, optional key cap (`kbd` "" for none).
/// Disable with `disabled(b, 0.45)`.
pub fn header_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon_name: &'static str,
    kbd_text: impl Into<SharedString>,
) -> Animated<Stateful<Div>> {
    let id = id.into();
    let label = label.into();
    let kbd_text = kbd_text.into();
    let has_kbd = !kbd_text.is_empty();
    div()
        .id(id.clone())
        .role(Role::Button)
        .aria_label(label.clone())
        .text_color(rgb(TEXT_PRIMARY))
        .h(px(36.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(if has_kbd { 10. } else { 8. }))
        .pl(px(if liquid() { 14. } else { 13. }))
        // Liquid Glass: a capsule, the key's capsule 6 px in from its end all round.
        .pr(px(match (has_kbd, liquid()) {
            (true, true) => 6.,
            (true, false) => 7.,
            (false, true) => 14.,
            (false, false) => 13.,
        }))
        .border_1()
        .map(|d| if liquid() { d.rounded_full().relative().child(sheen(12.)) } else { d.rounded(px(8.)) })
        .cursor_pointer()
        .whitespace_nowrap()
        .when(!icon_name.is_empty(), |d| d.child(icon(icon_name, 16.)))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .when(has_kbd, |d| d.child(kbd(kbd_text)))
        .fade(id, 0., ANIM_FAST, |d, _, h| {
            let border = mix(alpha(ACCENT, 0.14), ACCENT_32, h);
            glass_fill(d, control_fill(mix(rgb(SURFACE), rgb(SURFACE_TOP), h))).border_color(if liquid() { mix(rim(DIVIDER), border, h) } else { border })
        })
        .tab_stop(-5., 12.)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Polled(u32);

    impl Render for Polled {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn a_poll_rests_while_its_window_is_hidden(cx: &mut gpui::TestAppContext) {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(3);
        let (view, mut cx) = cx.add_window_view(|_, _| Polled(0));
        let cx = &mut cx;
        let polls = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |v, _| v.0);
        let task = view.update_in(cx, |_, window, cx| {
            poll_while_visible(EVERY, window, cx, async |view, cx| view.update(cx, |v: &mut Polled, _| v.0 += 1).is_ok())
        });
        cx.run_until_parked();
        assert_eq!(polls(cx), 1, "not asked at once");
        cx.advance_clock(EVERY);
        cx.run_until_parked();
        assert_eq!(polls(cx), 2);
        cx.simulate_visibility_change(gpui::WindowVisibility::Hidden);
        for _ in 0..5 {
            cx.advance_clock(EVERY);
            cx.run_until_parked();
        }
        assert_eq!(polls(cx), 2, "a hidden window still polls");
        cx.simulate_visibility_change(gpui::WindowVisibility::Visible);
        cx.run_until_parked();
        assert_eq!(polls(cx), 3, "not asked when the window came back");
        drop(task);
        cx.advance_clock(EVERY);
        cx.run_until_parked();
        assert_eq!(polls(cx), 3, "the poll outlived its task");
    }

    struct Tile {
        started: bool,
        search: &'static str,
    }

    impl Render for Tile {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let t = SourceTile { title: "Region", sub: "".into(), hotkey: vec![], bindable: true, hotkey_search: self.search, sub_lines: 2, enabled: true };
            div().size_full().child(source_tile("region", t, |_| div(), 220., true, window).on_click(cx.listener(|this, _, _, _| this.started = true)))
        }
    }

    struct Strip { said: Rc<std::cell::RefCell<Vec<String>>>, starred: bool, saved: bool, link: &'static str, room: f32 }

    impl Render for Strip {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (opened, acted) = (self.said.clone(), self.said.clone());
            let act: RecentAct = Rc::new(move |act, file, _| acted.borrow_mut().push(format!("{act:?} {}", file.display())));
            let item = Recent { file: self.saved.then(|| Path::new("a.mp4").into()), name: "a".into(), meta: "".into(), badge: "".into(), video: true, thumb: None, starred: self.starred, link: self.link.into(), act };
            recent_strip_on("strip", "Clips", "Clips", "", &[item], 300., self.room, 1.3, move |i, _, _| opened.borrow_mut().push(format!("open {i:?}")))
        }
    }

    #[gpui::test]
    fn a_button_over_a_thumbnail_does_not_open_it(cx: &mut gpui::TestAppContext) {
        use gpui::Modifiers;
        let said = Rc::new(std::cell::RefCell::new(Vec::new()));
        let (view, ref mut cx) = cx.add_window_view(|_, _| Strip { said: said.clone(), starred: false, saved: true, link: "", room: 200. });
        // Bounds come with the paint, which needs the pointer on the tile.
        cx.simulate_mouse_move(gpui::point(px(30.), px(60.)), None, Modifiers::default());
        cx.run_until_parked_with_frame();
        for (id, does) in [("float-file", "Float a.mp4"), ("copy-file", "Copy a.mp4"), ("upload-file", "Upload a.mp4"), ("delete-file", "Delete a.mp4")] {
            let at = cx.debug_bounds(id).expect("drawn under the pointer").center();
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.simulate_click(at, Modifiers::default());
            assert_eq!(said.borrow_mut().drain(..).collect::<Vec<_>>(), [does]);
        }
        // A starred file's delete is dimmed: a press there does nothing at all.
        let at = cx.debug_bounds("delete-file").expect("still drawn").center();
        view.update(cx, |v, cx| {
            v.starred = true;
            cx.notify();
        });
        cx.simulate_click(at, Modifiers::default());
        assert!(said.borrow().is_empty());
        cx.simulate_click(gpui::point(px(30.), px(60.)), Modifiers::default());
        assert_eq!(said.borrow_mut().drain(..).collect::<Vec<_>>(), ["open Some(0)"]);
        // An upload copies its link where Upload was, also one that kept no file.
        for (saved, does) in [(true, "Link(\"l\") a.mp4"), (false, "Link(\"l\") ")] {
            view.update(cx, |v, cx| {
                (v.saved, v.link) = (saved, "l");
                cx.notify();
            });
            cx.run_until_parked_with_frame();
            let at = cx.debug_bounds("copy-link").expect("drawn under the pointer").center();
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.simulate_click(at, Modifiers::default());
            assert_eq!(said.borrow_mut().drain(..).collect::<Vec<_>>(), [does]);
        }
        // A short window narrows the tile, 90 px here: the buttons stay inside it.
        view.update(cx, |v, cx| {
            (v.saved, v.starred, v.room) = (true, false, 136.);
            cx.notify();
        });
        cx.simulate_mouse_move(gpui::point(px(30.), px(40.)), None, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("float-file").expect("drawn under the pointer").left() >= px(1.));
        assert!(cx.debug_bounds("delete-file").expect("drawn under the pointer").right() <= px(89.));
    }

    #[gpui::test]
    fn set_one_opens_settings_and_never_starts_the_tile(cx: &mut gpui::TestAppContext) {
        use gpui::Modifiers;
        let (view, ref mut cx) = cx.add_window_view(|_, _| Tile { started: false, search: "" });
        let link = cx.debug_bounds("setHotkey").expect("the link is drawn");
        let wanted = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| cx.try_global::<SettingsAt>().and_then(|at| at.0.clone()));
        cx.simulate_click(link.center(), Modifiers::default());
        assert!(!view.read_with(cx, |v, _| v.started));
        assert_eq!(wanted(cx), Some(("Hotkeys", "".into())));
        view.update(cx, |v, cx| {
            v.search = "Edit an image";
            cx.notify();
        });
        cx.simulate_click(link.center(), Modifiers::default());
        assert_eq!(wanted(cx), Some(("", "Edit an image".into())));
        // Anywhere else on the tile is the tile's.
        cx.simulate_click(gpui::point(link.center().x, link.origin.y - px(40.)), Modifiers::default());
        assert!(view.read_with(cx, |v, _| v.started));
    }

    struct Tiles(Vec<&'static str>);

    impl Render for Tiles {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let press = |name: &'static str| {
                cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    this.0.push(name);
                    cx.notify();
                })
            };
            let src = SourceTile { title: "Region", sub: "".into(), hotkey: vec![], bindable: false, hotkey_search: "", sub_lines: 2, enabled: true };
            let act = super::Tile { icon: "", icon_color: ACCENT_FULL.into(), title: "Replay", sub: "".into(), hotkey: vec![], enabled: true };
            div()
                .size_full()
                .child(source_tile("src", src, |_| div(), 220., true, window).on_click(press("source")))
                .child(action_tile("act", act, 220., false, window).on_click(press("action")))
        }
    }

    // SourceTile.qml and ActionTile.qml: activeFocusOnTab, Enter and Space press the tile.
    #[gpui::test]
    fn tab_reaches_the_tiles_and_enter_or_space_presses_them(cx: &mut gpui::TestAppContext) {
        let (view, ref mut cx) = cx.add_window_view(|_, _| Tiles(vec![]));
        for key in ["enter", "space"] {
            cx.update(|window, cx| window.focus_next(cx));
            cx.run_until_parked_with_frame();
            cx.simulate_keystrokes(key);
            cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
        }
        assert_eq!(view.read_with(cx, |v, _| v.0.clone()), ["source", "action"]);
    }

    // A slider, a password and a list in one window, as a screen reader meets them.
    struct Spoken(f32);

    impl Render for Spoken {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let set = cx.listener(|this: &mut Self, &ratio: &f32, _, cx| {
                this.0 = ratio;
                cx.notify();
            });
            div()
                .size_full()
                .child(super::slider("volume", self.0).w(px(200.)).named("Volume", (0., 200.), 5.).on_change(move |r, w, cx| set(&r, w, cx)))
                .child(super::slider("off", 0.).w(px(200.)).named("Off", (0., 1.), 1.).inert(true))
                .child(crate::input::text_field("key", "hunter2", "API key", "").masked(true))
                .child(crate::input::text_field("name", "za\u{17c} dom", "Name", ""))
                .child(crate::combo::combo_box("codec", &["H.264", "AV1"], 1).aria_label("Codec"))
        }
    }

    #[gpui::test]
    fn a_screen_reader_gets_names_and_values_but_no_password(cx: &mut gpui::TestAppContext) {
        let (view, ref mut cx) = cx.add_window_view(|_, _| Spoken(0.5));
        cx.simulate_accessibility_activation();
        cx.run_until_parked_with_frame();
        let tree = cx.update(|window, _| window.debug_a11y_tree_json()).expect("a tree");
        for part in ["Volume", "Codec", "AV1", "API key", "PasswordInput", "TextRun", "za\u{17c} dom"] {
            assert!(tree.contains(part), "{part} is missing in {tree}");
        }
        assert!(!tree.contains("hunter2"), "the password is read out: {tree}");
        // Tab lands on the slider that works, and the arrows move it by its own step.
        cx.update(|window, cx| window.focus_next(cx));
        for (key, ratio) in [("right", 0.525), ("home", 0.), ("left", 0.), ("end", 1.)] {
            cx.simulate_keystrokes(key);
            assert!((view.read_with(cx, |v, _| v.0) - ratio).abs() < 1e-4, "{key}");
        }
    }

    struct Narrow;

    impl Render for Narrow {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let hotkey = ["Meta", "Ctrl", "Alt", "Shift", "Print"].map(String::from).to_vec();
            let t = SourceTile { title: "Scrolling", sub: "".into(), hotkey, bindable: true, hotkey_search: "", sub_lines: 2, enabled: true };
            div().size_full().child(source_tile("narrow", t, |_| div(), 142., true, window).debug_selector(|| "narrow".into()))
        }
    }

    #[gpui::test]
    fn a_long_shortcut_stays_inside_its_tile(cx: &mut gpui::TestAppContext) {
        let (_, ref mut cx) = cx.add_window_view(|_, _| Narrow);
        let tile = cx.debug_bounds("narrow").expect("the tile is drawn");
        let cap = cx.debug_bounds("chord").expect("the keys share a cap");
        assert!(cap.left() >= tile.left() && cap.right() <= tile.right() - px(14.) && cap.bottom() <= tile.bottom(), "{cap:?} leaves {tile:?}");
    }

    struct Ages(usize, gpui::Task<()>);

    impl Render for Ages {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0 += 1;
            div()
        }
    }

    // RecentStrip.qml: `now` moves on once a minute, not sooner.
    #[gpui::test]
    fn the_recent_ages_redraw_once_a_minute(cx: &mut gpui::TestAppContext) {
        let (view, ref mut cx) = cx.add_window_view(|_, cx| Ages(0, minute_redraw(cx)));
        cx.run_until_parked_with_frame();
        let draws = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |v, _| v.0);
        let first = draws(cx);
        for (secs, want) in [(59, first), (1, first + 1), (60, first + 2)] {
            cx.advance_clock(std::time::Duration::from_secs(secs));
            cx.run_until_parked_with_frame();
            assert_eq!(draws(cx), want);
        }
    }

    #[test]
    fn slider_share_follows_the_pointer_along_the_track() {
        // A 220 px slider at x = 100: the track runs from 111 to 309.
        assert_eq!(slider_ratio(111., 100., 220.), 0.);
        assert_eq!(slider_ratio(210., 100., 220.), 0.5);
        assert_eq!(slider_ratio(309., 100., 220.), 1.);
        // Past either end, where a drag may go, and on a slider with no track.
        assert_eq!(slider_ratio(0., 100., 220.), 0.);
        assert_eq!(slider_ratio(900., 100., 220.), 1.);
        assert_eq!(slider_ratio(5., 0., 20.), 0.);
    }

    struct Sliders {
        heard: f32,
    }

    impl Render for Sliders {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let hear = cx.listener(|this, r: &f32, _, cx| {
                this.heard = *r;
                cx.notify();
            });
            div()
                .size_full()
                .child(slider("owned", self.heard).on_change(move |r, window, cx| hear(&r, window, cx)))
                .child(disabled(div().child(slider("off", 0.)), 0.5))
        }
    }

    struct Pair(f32, f32);

    impl Render for Pair {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let first = cx.listener(|this, r: &f32, _, cx| {
                this.0 = *r;
                cx.notify();
            });
            let second = cx.listener(|this, r: &f32, _, cx| {
                this.1 = *r;
                cx.notify();
            });
            div()
                .size_full()
                .child(slider("first", self.0).on_change(move |r, window, cx| first(&r, window, cx)))
                .child(slider("second", self.1).on_change(move |r, window, cx| second(&r, window, cx)))
        }
    }

    // Two sliders under one parent: a drag on the first must not reach the second.
    #[gpui::test]
    fn slider_drag_stays_with_its_own_slider(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, point};
        let (view, ref mut cx) = cx.add_window_view(|_, _| Pair(0., 0.));
        let none = Modifiers::default();
        cx.simulate_mouse_down(point(px(60.5), px(15.)), MouseButton::Left, none);
        cx.simulate_mouse_move(point(px(159.5), px(15.)), Some(MouseButton::Left), none);
        assert_eq!(view.read_with(cx, |v, _| (v.0, v.1)), (0.75, 0.));
    }

    // The real pointer path, in gpui's headless window: the first slider sits at
    // the window's origin, 220 by 30, the second under it behind `disabled`.
    #[gpui::test]
    fn slider_follows_a_press_and_a_drag(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, point};
        let (view, ref mut cx) = cx.add_window_view(|_, _| Sliders { heard: 0. });
        let at = |x: f32, y: f32| point(px(x), px(y));
        let none = Modifiers::default();
        cx.simulate_mouse_down(at(60.5, 15.), MouseButton::Left, none);
        assert_eq!(view.read_with(cx, |v, _| v.heard), 0.25);
        // Off the strip and past its end: the drag still leads.
        cx.simulate_mouse_move(at(159.5, 200.), Some(MouseButton::Left), none);
        assert_eq!(view.read_with(cx, |v, _| v.heard), 0.75);
        cx.simulate_mouse_move(at(900., 200.), Some(MouseButton::Left), none);
        assert_eq!(view.read_with(cx, |v, _| v.heard), 1.);
        cx.simulate_mouse_up(at(900., 200.), MouseButton::Left, none);
        // Released: a passing pointer moves nothing, and a disabled slider hears no press.
        cx.simulate_mouse_move(at(60., 15.), None, none);
        cx.simulate_mouse_down(at(60., 45.), MouseButton::Left, none);
        cx.simulate_mouse_up(at(60., 45.), MouseButton::Left, none);
        assert_eq!(view.read_with(cx, |v, _| v.heard), 1.);
    }

    struct Buttons(Rc<std::cell::Cell<u32>>);

    impl gpui::Render for Buttons {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_start()
                .child(button("on", "On", "", Variant::Filled, false))
                .child(disabled(button("off", "Off", "", Variant::Filled, false), 0.4))
        }
    }

    // Each button is 42 high, the disabled one second. A button that reacts to the
    // pointer asks for a new frame; a disabled one must not, for hover or for a press.
    #[gpui::test]
    fn disabled_button_ignores_hover_and_press(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, point};
        let renders = Rc::new(std::cell::Cell::new(0));
        let count = renders.clone();
        let (_, ref mut cx) = cx.add_window_view(|_, _| Buttons(count));
        let at = |y: f32| point(px(20.), px(y));
        let none = Modifiers::default();
        cx.simulate_mouse_move(at(300.), None, none);
        cx.run_until_parked_with_frame();
        let rest = renders.get();
        cx.simulate_mouse_move(at(60.), None, none);
        cx.simulate_mouse_down(at(60.), MouseButton::Left, none);
        cx.simulate_mouse_up(at(60.), MouseButton::Left, none);
        cx.run_until_parked_with_frame();
        assert_eq!(renders.get(), rest, "the disabled button reacted");
        cx.simulate_mouse_down(at(20.), MouseButton::Left, none);
        cx.simulate_mouse_up(at(20.), MouseButton::Left, none);
        cx.run_until_parked_with_frame();
        assert!(renders.get() > rest, "the enabled button did not react");
    }

    #[test]
    fn recent_grid_follows_gridview() {
        // 600 wide, 300 tall: three 190 px tiles fit a row and only one row fits.
        assert_eq!(recent_grid(600., 300., LINE_HEIGHT, 10), (3., 190., 119., 1.));
        // No items still keeps one row for the empty text.
        assert_eq!(recent_grid(600., 900., LINE_HEIGHT, 0).3, 1.);
        // Room for more rows than the items need: only the needed ones.
        assert_eq!(recent_grid(600., 900., LINE_HEIGHT, 4).3, 2.);
    }

    #[test]
    fn middle_split_keeps_both_ends_alike() {
        // 34 monospace characters of 6 px in 200 px: 16 at each end, as Qt.
        let edges: Vec<f32> = (0..=34).map(|i| i as f32 * 6.).collect();
        assert_eq!(middle_split(&edges, 200.), (16, 18));
        // No room for even one character at each end.
        assert_eq!(middle_split(&edges, 10.), (0, 34));
    }

    struct Stops {
        clicks: Vec<&'static str>,
    }

    impl gpui::Render for Stops {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let press = |name: &'static str| {
                cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    this.clicks.push(name);
                    cx.notify();
                })
            };
            let row = div()
                .flex()
                .child(button("a", "A", "", Variant::Filled, true).on_click(press("a")))
                .child(disabled(button("b", "B", "", Variant::Filled, true).on_click(press("b")), 0.45))
                .child(switch("c", false).on_click(press("c")))
                .child({
                    let me = cx.entity().downgrade();
                    let add = move |_: &mut Window, cx: &mut App| me.update(cx, |v, _| v.clicks.push("k")).unwrap();
                    shortcut_list("k", Vec::new(), "K", None, add, |_, _, _| {})
                });
            div().size_full().child(row).child(text_field("f", "", "", "").w(px(200.)))
        }
    }

    // UButton, USwitch and UShortcutRecorder: activeFocusOnTab is `enabled`, Enter and
    // Space press, a press takes no keyboard but leaves a text field.
    #[gpui::test]
    fn tab_reaches_buttons_and_switches_but_not_a_disabled_one(cx: &mut gpui::TestAppContext) {
        let (view, ref mut cx) = cx.add_window_view(|_, _| Stops { clicks: vec![] });
        let focused = |cx: &mut gpui::VisualTestContext| cx.update(|window, cx| window.focused(cx).is_some());
        cx.simulate_click(gpui::point(px(10.), px(60.)), gpui::Modifiers::default());
        assert!(focused(cx));
        cx.simulate_click(gpui::point(px(10.), px(20.)), gpui::Modifiers::default());
        assert!(!focused(cx));
        for key in ["enter", "space", "enter"] {
            cx.update(|window, cx| window.focus_next(cx));
            cx.run_until_parked_with_frame();
            cx.simulate_keystrokes(key);
            cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
        }
        assert_eq!(view.read_with(cx, |v, _| v.clicks.clone()), ["a", "a", "c", "k"]);
    }
}

#[cfg(test)]
mod drag_picture_tests {
    use super::drag_picture;

    #[test]
    fn crops_rounds_and_orders_the_channels() {
        // A wide red picture: cropped to 120x75, red ends up in the third byte (BGRA).
        let raw: Vec<u8> = [255, 0, 0, 255].repeat(400 * 100);
        let picture = drag_picture(400, 100, &raw, false).unwrap();
        assert_eq!((picture.width(), picture.height()), (120, 75));
        let at = |x: usize, y: usize| &picture.bgra()[(y * 120 + x) * 4..][..4];
        assert_eq!(at(60, 37), [0, 0, 217, 217]);
        assert_eq!(at(0, 0), [0, 0, 0, 0]);
        assert_eq!(at(119, 74), [0, 0, 0, 0]);
        // Already BGRA: kept as it is.
        let picture = drag_picture(400, 100, &raw, true).unwrap();
        assert_eq!(&picture.bgra()[(37 * 120 + 60) * 4..][..4], [217, 0, 0, 217]);
    }
}
