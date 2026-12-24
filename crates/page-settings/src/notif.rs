//! UNotifPreview: the capture card on a mock screen, in the style and the corner the
//! settings give. Its action buttons are the editor of two settings: a click hides or
//! shows one (hiddenNotifActions), a drag moves it (notificationActionOrder).

use unisic_i18n::{tr, trc};
use crate::toggled;
use gpui::{
    AccessibleAction, AnyElement, App, Bounds, Context, DispatchPhase, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba,
    Role, Toggled, Window, canvas, div, linear_color_stop, linear_gradient, prelude::*, px,
};
use std::time::Instant;
use unisic_kit::{anim::Tween, feedback::{TIP_DELAY, tip}, kit::*, settings, theme::*};

/// allActions: the id and the icon. The order here is the one for ids the setting leaves out.
const ACTIONS: [(&str, &str); 9] = [
    ("edit", "edit"),
    ("copy", "edit-copy"),
    ("link", "globe"),
    ("qr", "view-preview"),
    ("folder", "folder-open"),
    ("upload", "upload-cloud"),
    ("ocr", "ocr"),
    ("trim", "cut"),
    ("delete", "edit-delete"),
];

/// allActions' label: the tip on hover and the name a screen reader says.
fn label(id: &str) -> &'static str {
    match id {
        "edit" => tr("Edit"),
        "copy" => tr("Copy image"),
        "link" => tr("Copy link"),
        "qr" => tr("Show QR code"),
        "folder" => tr("Show in folder"),
        "upload" => tr("Upload"),
        "ocr" => tr("Copy text (OCR)"),
        "trim" => trc("UNotifPreview", "Trim recording"),
        _ => tr("Delete"),
    }
}

fn toggle(id: &str, cx: &mut App) {
    settings::update(cx, |s| s.set_hidden_notif_actions(&toggled(&s.hidden_notif_actions(), id)));
}

const HEIGHT: f32 = 196.;
const INSET: f32 = 14.;
// QStyleHints::startDragDistance: a press that moves less is a click.
const DRAG_FROM: f32 = 10.;

/// A button being dragged: where the press was, the slot it started in and is in now,
/// the size of a slot, the columns of a grid (0 for a row), and the order as dragged.
pub struct Drag {
    start: Point<Pixels>,
    from: usize,
    slot: usize,
    stride: (f32, f32),
    columns: usize,
    active: bool,
    order: Vec<&'static str>,
}

/// A button's place in the strip, a row or a grid of `columns`, from its first slot.
fn spot(slot: usize, stride: (f32, f32), columns: usize) -> (f32, f32) {
    match columns {
        0 => (slot as f32 * stride.0, 0.),
        c => ((slot % c) as f32 * stride.0, (slot / c) as f32 * stride.1),
    }
}

/// NotifCard::sizeForStyle.
fn card_size(style: &str) -> (f32, f32) {
    match style {
        "compact" => (380., 96.),
        "small" => (380., 52.),
        "minimal" => (300., 36.),
        "thumbnail" => (240., 150.),
        _ => (400., 150.),
    }
}

/// orderedIds: the ids the setting names, each once, then the ones it leaves out.
fn ordered(setting: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = vec![];
    for id in setting.split(',').map(str::trim) {
        if let Some((known, _)) = ACTIONS.iter().find(|(known, _)| *known == id)
            && !out.contains(known)
        {
            out.push(known);
        }
    }
    out.extend(ACTIONS.iter().map(|a| a.0).filter(|id| !out.contains(id)).collect::<Vec<_>>());
    out
}

/// The slot a drag by `by` from slot `from` lands in (onActiveTranslationChanged).
fn target(from: usize, by: (f32, f32), stride: (f32, f32), columns: usize, count: usize) -> usize {
    let mut slots = (by.0 / stride.0.max(1.)).round() as i32;
    if columns > 0 {
        slots += columns as i32 * (by.1 / stride.1.max(1.)).round() as i32;
    }
    (from as i32 + slots).clamp(0, count as i32 - 1) as usize
}

/// ActionRow.btnSize: the buttons share `avail`, between 14 px and `max`.
fn button_size(avail: f32, max: f32, spacing: f32) -> f32 {
    let count = ACTIONS.len() as f32;
    ((avail - (count - 1.) * spacing) / count).floor().clamp(14., max)
}

fn thumb(w: f32, h: f32, radius: f32, cue: Option<&'static str>) -> Div {
    let size = (w.min(h) * 0.45).round().clamp(12., 26.);
    div()
        .relative()
        .w(px(w))
        .h(px(h))
        .flex_none()
        .rounded(px(radius))
        .overflow_hidden()
        .bg(rgb(BACKGROUND))
        .flex()
        .items_center()
        .justify_center()
        .child(icon("image", size).text_color(TEXT_TERTIARY))
        .when_some(cue, |d, glyph| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(alpha(MEDIA_BASE, 0.32))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(glyph, (h * 0.4).round().min(22.)).text_color(rgb(MEDIA_TEXT))),
            )
        })
}

fn file_line(width: f32, window: &Window) -> Div {
    let name = elide_middle(window, "Unisic_2026-07-20_14-32.png", width, FONT_S, FontWeight::NORMAL, None);
    div().w(px(width)).flex_none().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).whitespace_nowrap().child(name)
}

/// The preview as a view of its own, `width` wide: the Notifications pane and the
/// Welcome tour's card step each hold one.
pub struct NotifPreview {
    drag: Option<Drag>,
    pub(crate) width: f32,
    // The buttons a reorder moved, each drawn this far from its slot and easing to it:
    // at most one per action.
    slides: Vec<(&'static str, Tween, Tween)>,
}

impl NotifPreview {
    pub fn new(width: f32) -> Self {
        Self { drag: None, width, slides: vec![] }
    }
}

impl Render for NotifPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        self.slides.retain(|(_, x, y)| x.running(now, ANIM_MED) || y.running(now, ANIM_MED));
        if !self.slides.is_empty() {
            window.request_animation_frame();
        }
        self.preview(window, cx)
    }
}

impl NotifPreview {
    /// How far the button `id` is drawn from its slot now.
    fn slid(&self, id: &str, now: Instant) -> (f32, f32) {
        self.slides.iter().find(|s| s.0 == id).map_or((0., 0.), |(_, x, y)| (x.value(now, ANIM_MED, OUT_CUBIC), y.value(now, ANIM_MED, OUT_CUBIC)))
    }

    /// The buttons that changed slot glide there from where they were drawn.
    fn slide(&mut self, before: &[&'static str], after: &[&'static str], stride: (f32, f32), columns: usize, now: Instant) {
        for (to, id) in after.iter().enumerate() {
            let Some(from) = before.iter().position(|b| b == id).filter(|from| *from != to) else { continue };
            let (old, new, at) = (spot(from, stride, columns), spot(to, stride, columns), self.slid(id, now));
            let (mut x, mut y) = (Tween::new(old.0 + at.0 - new.0, now), Tween::new(old.1 + at.1 - new.1, now));
            x.set(0., now, ANIM_MED, OUT_CUBIC);
            y.set(0., now, ANIM_MED, OUT_CUBIC);
            self.slides.retain(|s| s.0 != *id);
            self.slides.push((id, x, y));
        }
    }

    // The buttons in their order: `size` and `icon_size` each, `spacing` apart, wrapped
    // into `columns` when that is not 0.
    fn notif_buttons(&self, size: f32, icon_size: f32, spacing: f32, columns: usize, cx: &mut Context<Self>) -> Div {
        let s = settings::get(cx);
        let hidden = s.hidden_notif_actions();
        let order = match &self.drag {
            Some(drag) => drag.order.clone(),
            None => ordered(&s.notification_action_order()),
        };
        let dragged = self.drag.as_ref().filter(|d| d.active).map(|d| d.slot);
        let page = cx.entity().downgrade();
        let stride = (size + spacing, size + spacing);
        let now = Instant::now();
        let buttons = order.into_iter().enumerate().map(|(slot, id)| {
            let (dx, dy) = self.slid(id, now);
            let off = hidden.split(',').any(|h| h == id);
            let held = dragged == Some(slot);
            let icon_name = ACTIONS.iter().find(|a| a.0 == id).map_or("", |a| a.1);
            let page = page.clone();
            let order_now = self.drag.is_none().then(|| ordered(&s.notification_action_order()));
            // The press starts what a move turns into a drag and a release into a click.
            let press = canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && bounds.contains(&e.position) {
                            cx.stop_propagation();
                            page.update(cx, |this, _| {
                                if let Some(order) = order_now.clone() {
                                    this.drag = Some(Drag { start: e.position, from: slot, slot, stride, columns, active: false, order });
                                }
                            })
                            .ok();
                        }
                    });
                },
            )
            .absolute()
            .inset_0();
            crate::mark(
                div().relative().left(px(dx)).top(px(dy)).child(
                    div()
                        .id(("notif-action", slot))
                        .role(Role::CheckBox)
                        .aria_label(label(id))
                        .aria_description(if off { tr("Hidden from the card") } else { tr("Shown on the card. Drag to reorder.") })
                        .aria_toggled(if off { Toggled::False } else { Toggled::True })
                        .on_a11y_action(AccessibleAction::Click, move |_, _, cx| toggle(id, cx))
                        // None over the button being dragged.
                        .when(self.drag.is_none(), |d| d.tooltip(tip(label(id))).tooltip_show_delay(TIP_DELAY))
                        .relative()
                        .size(px(size))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_S))
                        .border_1()
                        .map(|d| match (held, off) {
                            (true, _) => d.bg(alpha(ACCENT, 0.3)).border_color(rgb(ACCENT)),
                            (_, true) => d.border_color(alpha(TEXT_PRIMARY, 0.12 * 0.7)).opacity(0.5),
                            _ => d.bg(control_fill(rgb(SURFACE_HI))).border_color(DIVIDER),
                        })
                        .hover_fade(move |d| match (held, off) {
                            (true, _) => d,
                            (_, true) => d.bg(alpha(ACCENT, 0.14)).border_color(rgb(ACCENT)),
                            _ => d.bg(alpha(ACCENT, 0.22)).border_color(rgb(ACCENT)),
                        })
                        .cursor_pointer()
                        .child(icon(icon_name, icon_size).map(|i| if off { i.text_color(TEXT_TERTIARY).opacity(0.65) } else { i }))
                        .child(press),
                ),
                format!("notif.{id}"),
            )
        });
        div()
            .flex()
            .flex_none()
            .gap(px(spacing))
            .when(columns > 0, |d| d.flex_wrap().w(px(columns as f32 * size + (columns as f32 - 1.) * spacing)))
            .children(buttons)
    }

    // What a held button does past its press: follows the pointer slot by slot, and on
    // release keeps the new order, or was a click and hides or shows the action.
    fn notif_gestures(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moved = page.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble || e.pressed_button != Some(MouseButton::Left) {
                        return;
                    }
                    moved
                        .update(cx, |this, cx| {
                            let Some(drag) = &mut this.drag else { return };
                            let by = (f32::from(e.position.x - drag.start.x), f32::from(e.position.y - drag.start.y));
                            drag.active |= by.0.abs().max(by.1.abs()) >= DRAG_FROM;
                            let to = target(drag.from, by, drag.stride, drag.columns, drag.order.len());
                            if drag.active && to != drag.slot {
                                let before = drag.order.clone();
                                let id = drag.order.remove(drag.slot);
                                drag.order.insert(to, id);
                                drag.slot = to;
                                let (after, stride, columns) = (drag.order.clone(), drag.stride, drag.columns);
                                if !cx.reduce_motion() {
                                    this.slide(&before, &after, stride, columns, Instant::now());
                                    // The held one stays under the pointer.
                                    this.slides.retain(|s| s.0 != id);
                                }
                            }
                            cx.notify();
                        })
                        .ok();
                });
                let up = page.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    up.update(cx, |this, cx| {
                        let Some(drag) = this.drag.take() else { return };
                        let order = drag.order.join(",");
                        let id = drag.order[drag.slot];
                        if drag.active { settings::update(cx, |s| s.set_notification_action_order(&order)); } else { toggle(id, cx) }
                        cx.notify();
                    })
                    .ok();
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn preview(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let s = settings::get(cx);
        let (style, position) = (s.capture_popup_style(), s.capture_popup_position());
        let outer = card_size(&style);
        // Inside the card's border.
        let (w, h) = (outer.0 - 2., outer.1 - 2.);
        let glyph = settings::click_glyph(cx);
        let row = |this: &Self, avail: f32, max: f32, spacing: f32, cx: &mut Context<Self>| {
            let size = button_size(avail, max, spacing);
            this.notif_buttons(size, (size * 0.55).round().max(9.), spacing, 0, cx)
        };
        let content = match style.as_str() {
            "compact" => div()
                .absolute()
                .inset(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(thumb(76., h - 16., RADIUS_M, Some(glyph)))
                .child(div().flex().flex_col().gap(px(3.)).child(file_line(260., window)).child(row(self, 260., 26., 2., cx))),
            "small" => {
                let avail = ((w - 16. - 36. - 28.) * 0.55).round();
                let size = button_size(avail, 22., 1.);
                let actions = 9. * size + 8.;
                div()
                    .absolute()
                    .inset(px(8.))
                    .flex()
                    .items_center()
                    .child(thumb(36., 36., 6., Some(glyph)))
                    .child(div().ml(px(8.)).child(file_line(w - 16. - 36. - 8. - 6. - actions - 20., window)))
                    .child(div().ml(px(6.)).mr(px(20.)).child(row(self, avail, 22., 1., cx)))
            }
            "minimal" => div().absolute().inset(px(8.)).flex().items_center().child(file_line(w - 16. - 16., window)),
            "thumbnail" => div().absolute().inset(px(6.)).child(thumb(w - 12., h - 12., RADIUS_M, None)).child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(RADIUS_M))
                    .bg(alpha(MEDIA_BASE, 0.55))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.notif_buttons(26., 14., 3., 5, cx)),
            ),
            _ => div().absolute().inset(px(10.)).flex().gap(px(10.)).child(thumb(122., h - 20., RADIUS_M, Some(glyph))).child(
                div()
                    .w(px(w - 20. - 132.))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(div().text_size(px(FONT_M)).font_weight(FontWeight::BOLD).text_color(rgb(TEXT_PRIMARY)).child(trc("UNotifPreview", "Capture ready")))
                    .child(file_line(w - 20. - 132., window))
                    .child(row(self, w - 20. - 132., 28., 2., cx)),
            ),
        };
        let (w, h) = outer;
        let x = if position.contains("left") {
            INSET
        } else if position.contains("right") {
            self.width - w - INSET
        } else {
            (self.width - w) / 2.
        };
        let y = if position.contains("top") { INSET } else { HEIGHT - h - INSET };
        let card = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .rounded(px(RADIUS_L))
            .bg(linear_gradient(180., linear_color_stop(lighter(PRIMARY, 1.22), 0.), linear_color_stop(rgb(PRIMARY), 1.)))
            .border_1()
            .border_color(DIVIDER)
            .shadow(drop_shadow(Rgba { a: 0.6, ..SHADOW.rgba() }, 4., 16.))
            .child(content);
        div()
            .relative()
            .w(px(self.width))
            .h(px(HEIGHT))
            .rounded(px(RADIUS_M))
            .overflow_hidden()
            .bg(card_fill(rgb(BACKGROUND_DEEP)))
            .border_1()
            .border_color(DIVIDER)
            .child(
                div()
                    .absolute()
                    .inset(px(1.))
                    .rounded(px(RADIUS_M))
                    .bg(linear_gradient(180., linear_color_stop(alpha(TERTIARY, 0.30), 0.), linear_color_stop(alpha(SECONDARY, 0.16), 1.))),
            )
            .when(!position.contains("top"), |d| {
                d.child(div().absolute().top(px(8.)).w_full().flex().justify_center().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(tr("Preview")))
            })
            .child(card)
            .child(self.notif_gestures(cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_slots_and_sizes_follow_the_original() {
        assert_eq!(ordered("delete, copy,nonsense,copy").join(","), "delete,copy,edit,link,qr,folder,upload,ocr,trim");
        assert_eq!(ordered("").len(), 9);
        // Casual: 248 px for nine buttons 2 px apart; compact has room for its 26 px cap.
        assert_eq!((button_size(248., 28., 2.), button_size(260., 26., 2.), button_size(165., 22., 1.)), (25., 26., 17.));
        assert_eq!(target(2, (60., 0.), (27., 27.), 0, 9), 4);
        assert_eq!(target(2, (-500., 0.), (27., 27.), 0, 9), 0);
        assert_eq!(target(1, (29., 30.), (29., 29.), 5, 9), 7, "one right and one row down");
        assert_eq!(target(7, (0., 90.), (29., 29.), 5, 9), 8);
    }

    #[test]
    fn moved_buttons_start_where_they_were_drawn_and_reach_their_slot() {
        let mut p = NotifPreview::new(400.);
        let now = Instant::now();
        // "copy" goes from the end of the first row to the start of the second.
        p.slide(&["a", "b", "copy"], &["a", "copy", "b"], (30., 30.), 0, now);
        assert_eq!(p.slid("copy", now), (30., 0.));
        assert_eq!(p.slid("b", now), (-30., 0.));
        assert_eq!(p.slid("a", now), (0., 0.));
        assert_eq!(p.slid("copy", now + ANIM_MED), (0., 0.));
        p.slide(&["x", "y", "z"], &["z", "x", "y"], (30., 30.), 2, now);
        assert_eq!(p.slid("z", now), (0., 30.), "one row down in a grid of two");
    }
}
