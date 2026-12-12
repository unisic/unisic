// The card that reports a finished capture, after unisic/qml/NotificationPopup.qml and
// src/notify: a layer-shell surface in a screen corner that never takes the keyboard,
// with the capture's thumbnail and what can be done with it next.
//
// Kept from the original: the five layouts, the corner and margin, the order and the
// hiding of actions, the auto-hide that waits while the pointer is on the card. Not
// here yet: the floating preview on a thumbnail click, dragging the file out, and what
// a recording or an upload adds (badge, progress, link, QR, trim).

use crate::after::{self, Capture};
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, ClickEvent, Context, Entity, FontWeight, Global, ObjectFit, RenderImage, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, img, linear_color_stop, linear_gradient, point,
    prelude::*, px, rgb, size,
};
use std::{sync::Arc, time::Duration};
use unisic_after::Options;
use unisic_capture::image::{Frame, imageops};
use unisic_history::Entry;
use unisic_kit::{kit::*, theme::*};

/// NotifCard::kPad: a clear gutter around the card so its shadow is not cut off.
const PAD: f32 = 16.;
const TICK: Duration = Duration::from_millis(100);

/// UNISIC_GPUI_CARD=window puts the card in an ordinary window, which a window shot
/// can take; UNISIC_GPUI_CARD=<action> (edit, copy, folder, upload or delete) clicks
/// that button half a second after the card is up.
const DEV_CARD: &str = "UNISIC_GPUI_CARD";

/// The card on screen: one at a time, a new capture replaces it.
#[derive(Default)]
struct Shown(Option<AnyWindowHandle>);

impl Global for Shown {}

struct Card {
    capture: Capture,
    history: Entity<Vec<Entry>>,
    thumb: Arc<RenderImage>,
    style: String,
    /// Options::popup_hidden_actions and popup_action_order.
    hidden: String,
    order: String,
    /// Auto-hide: the whole time and what is left of it; None stays until closed.
    hide: Option<(Duration, Duration)>,
    hovered: bool,
    /// Ticks left of the checkmark on Copy.
    copied: u8,
}

/// Style -> card size, NotifCard::sizeForStyle.
fn card_size(style: &str) -> (f32, f32) {
    match style {
        "compact" => (380., 96.),
        "small" => (380., 52.),
        "minimal" => (300., 36.),
        "thumbnail" => (240., 150.),
        _ => (400., 150.),
    }
}

/// Closes the card, if one is up. Not from inside the card: it closes itself.
pub fn dismiss(cx: &mut App) {
    if let Some(window) = cx.default_global::<Shown>().0.take() {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}

/// Shows the card for `capture`, in place of the one before it.
pub fn show(capture: Capture, history: Entity<Vec<Entry>>, options: &Options, cx: &mut App) {
    dismiss(cx);
    let (style, hidden, order) = (options.popup_style.clone(), options.popup_hidden_actions.clone(), options.popup_action_order.clone());
    let (w, h) = card_size(&style);
    let window_size = size(px(w + 2. * PAD), px(h + 2. * PAD));
    // Twice the thumbnail box, so it stays sharp on a 2x screen.
    let mut small = imageops::thumbnail(&*capture.image, 244.min(capture.image.width()), 264.min(capture.image.height()));
    small.pixels_mut().for_each(|p| p.0.swap(0, 2));
    let thumb = Arc::new(RenderImage::new([Frame::new(small)]));
    let hide = (options.popup_secs > 0).then(|| Duration::from_secs(options.popup_secs.into())).map(|d| (d, d));
    let dev = std::env::var(DEV_CARD).ok();
    let build = move |window: &mut Window, cx: &mut App| {
        // Only the card takes the pointer; the gutter lets clicks through.
        window.set_input_region(Some(&[Bounds::new(point(px(PAD), px(PAD)), size(px(w), px(h)))]));
        cx.new(|cx: &mut Context<Card>| {
            cx.spawn_in(window, async move |this, cx| {
                let mut ticks = 0;
                loop {
                    cx.background_executor().timer(TICK).await;
                    ticks += 1;
                    let click = dev.clone().filter(|_| ticks == 5);
                    if this.update_in(cx, |this, window, cx| this.tick(click, window, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            Card { capture, history, thumb, style, hidden, order, hide, hovered: false, copied: 0 }
        })
    };
    let options_for = |kind, origin| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, window_size))),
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
    };
    let (top, left) = (options.popup_position.starts_with("top"), options.popup_position.ends_with("left"));
    // The gutter is part of the surface, so it comes off the margin.
    let edge = options.popup_margin as f32 - PAD;
    let plain = std::env::var(DEV_CARD).is_ok_and(|v| v == "window");
    let layer = cfg!(target_os = "linux") && cx.compositor_name() == "Wayland" && !plain;
    // shortcut: without layer shell, a pop-up window in the corner of the first screen,
    // which Windows and X11 place as asked and a Wayland compositor places where it
    // likes; a host of its own for GNOME (the original runs an X11 helper there) when
    // someone needs the card on it.
    let screen = cx.primary_display().map(|d| d.bounds()).unwrap_or_default();
    let x = if left { screen.left() + px(edge) } else { screen.right() - window_size.width - px(edge) };
    let y = if top { screen.top() + px(edge) } else { screen.bottom() - window_size.height - px(edge) };
    let fallback = options_for(if plain { WindowKind::Normal } else { WindowKind::PopUp }, point(x, y));
    #[cfg(target_os = "linux")]
    let layered = {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let kind = WindowKind::LayerShell(LayerShellOptions {
            namespace: "unisic-notification".into(),
            layer: Layer::Overlay,
            anchor: if top { Anchor::TOP } else { Anchor::BOTTOM } | if left { Anchor::LEFT } else { Anchor::RIGHT },
            // Reserves no space and never takes the keyboard.
            exclusive_zone: Some(px(0.)),
            margin: Some((px(edge), px(edge), px(edge), px(edge))),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        });
        options_for(kind, point(px(0.), px(0.)))
    };
    #[cfg(not(target_os = "linux"))]
    let layered = options_for(WindowKind::PopUp, point(x, y));
    cx.spawn(async move |cx| {
        let mut opened = Err(None);
        if layer {
            opened = cx.update(|cx| cx.open_window(layered, build.clone())).await.map_err(Some);
        }
        if let Err(e) = &opened {
            if let Some(e) = e {
                eprintln!("unisic-gpui: no layer shell for the capture card ({e}), it opens as a window");
            }
            opened = cx.update(|cx| cx.open_window(fallback, build)).await.map_err(Some);
        }
        match opened {
            Ok(window) => cx.update(|cx| {
                // A card that came up while this one was opening.
                dismiss(cx);
                cx.default_global::<Shown>().0 = Some(window.into());
            }),
            Err(e) => eprintln!("unisic-gpui: the capture card: {}", e.map(|e| e.to_string()).unwrap_or_default()),
        }
    })
    .detach();
}

impl Card {
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.default_global::<Shown>().0.take_if(|w| w.window_id() == window.window_handle().window_id());
        window.remove_window();
    }

    fn tick(&mut self, dev_click: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.copied = self.copied.saturating_sub(1);
        if let Some(id) = dev_click {
            self.act(&id, window, cx);
        }
        if let Some((_, left)) = &mut self.hide
            && !self.hovered
        {
            *left = left.saturating_sub(TICK);
            if left.is_zero() {
                return self.close(window, cx);
            }
        }
        cx.notify();
    }

    /// actionAvailable, for a still: whether the action can run for this capture now.
    fn available(&self, id: &str) -> bool {
        match id {
            "edit" | "copy" | "upload" => true,
            "folder" | "delete" => self.capture.file.is_some(),
            // link and qr come with an upload's address and trim with a recording, which
            // their sessions bring; ocr waits for the OCR port.
            _ => false,
        }
    }

    fn act(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.available(id) {
            return;
        }
        match id {
            "edit" => {
                after::open_in_editor_hook(&self.capture, cx);
                self.close(window, cx);
            }
            "copy" => {
                let image = self.capture.image.clone();
                let copy = cx.background_spawn(async move { after::copy_step(&image) });
                cx.spawn(async move |this, cx| {
                    let copied = copy.await;
                    let _ = this.update(cx, |this, cx| match copied {
                        Ok(png) => {
                            after::copy_fallback(png, cx);
                            // 900 ms of checkmark, as actionConfirmTimer.
                            this.copied = 9;
                            cx.notify();
                        }
                        Err(e) => eprintln!("unisic-gpui: {e}"),
                    });
                })
                .detach();
            }
            "folder" => cx.reveal_path(self.capture.file.as_deref().unwrap_or("".as_ref())),
            "upload" => after::upload_hook(&self.capture, cx),
            "delete" => {
                if let Some(entry) = &self.capture.entry {
                    crate::delete(vec![entry.clone()], self.history.clone(), cx);
                }
                self.close(window, cx);
            }
            _ => {}
        }
    }

    /// The buttons in the user's order, only those that can run now (ActionRow).
    fn action_ids(&self) -> Vec<&'static str> {
        ordered(&self.order).into_iter().filter(|id| !self.hidden.split(',').any(|h| h == *id) && self.available(id)).collect()
    }

    fn actions(&self, button: f32, icon_size: f32, gap: f32, cx: &mut Context<Self>) -> gpui::Div {
        div().flex().flex_none().gap(px(gap)).children(self.action_ids().into_iter().map(|id| {
            let (glyph, name) = match id {
                "edit" => ("edit", "Edit"),
                "copy" => (if self.copied > 0 { "checkmark" } else { "edit-copy" }, "Copy image"),
                "link" => ("globe", "Copy link"),
                "qr" => ("view-preview", "Show QR code"),
                "folder" => ("folder-open", "Show in folder"),
                "upload" => ("upload-cloud", "Upload"),
                "ocr" => ("ocr", "Copy text (OCR)"),
                "trim" => ("cut", "Trim recording"),
                _ => ("edit-delete", "Delete"),
            };
            icon_button(id, glyph, icon_size, false)
                .size(px(button))
                .aria_label(name)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.act(id, window, cx)))
        }))
    }
}

const ACTIONS: [&str; 9] = ["edit", "copy", "link", "qr", "folder", "upload", "ocr", "trim", "delete"];

/// normalizedActionOrder: the ids `csv` names, once each, then the rest in their own order.
fn ordered(csv: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for id in csv.split(',').filter_map(|id| ACTIONS.iter().find(|a| **a == id)).chain(&ACTIONS) {
        if !out.contains(id) {
            out.push(id);
        }
    }
    out
}

impl Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (w, h) = card_size(&self.style);
        let name = self.capture.file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned());
        // StatusText, elided in the middle to `width`.
        let status = |width: f32, color: gpui::Hsla, window: &mut Window| {
            div()
                .w(px(width))
                .flex_none()
                .text_size(px(FONT_S))
                .text_color(color)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(elide_middle(window, name.as_deref().unwrap_or("Not saved"), width, FONT_S, FontWeight::NORMAL, None))
        };
        let secondary: gpui::Hsla = TEXT_SECONDARY.into();
        let picture = |radius: f32| img(self.thumb.clone()).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover);
        let thumb = |width: f32, radius: f32| {
            div().w(px(width)).flex_none().rounded(px(radius)).bg(rgb(BACKGROUND)).overflow_hidden().child(picture(radius))
        };
        let close = |size: f32, icon_size: f32, cx: &mut Context<Self>| {
            icon_button("dismiss", "close", icon_size, false)
                .size(px(size))
                .flex_none()
                .aria_label("Dismiss")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.close(window, cx)))
        };
        // The 1 px border takes layout space here and not in QML, so insets are one less.
        let body = match self.style.as_str() {
            "compact" => {
                let text_w = w - 16. - 76. - 8. - 20.;
                div().absolute().inset(px(7.)).flex().gap(px(8.)).child(thumb(76., RADIUS_M).h_full()).child(
                    div().w(px(text_w)).flex().flex_col().justify_center().gap(px(3.)).child(status(text_w, secondary, window)).child(self.actions(28., 15., 1., cx)),
                )
            }
            "small" => {
                let actions = self.actions(24., 14., 0., cx);
                let text_w = (w - 16. - 36. - 8. - 6. - 24. * self.action_ids().len() as f32 - 2. - 22.).max(0.);
                div()
                    .absolute()
                    .inset(px(7.))
                    .flex()
                    .items_center()
                    .child(thumb(36., 6.).h(px(36.)))
                    .child(div().w(px(8.)).flex_none())
                    .child(status(text_w, secondary, window))
                    .child(div().w(px(6.)).flex_none())
                    .child(actions)
                    .child(div().w(px(2.)).flex_none())
                    .child(close(22., 11., cx))
            }
            "minimal" => div()
                .absolute()
                .inset(px(5.))
                .flex()
                .items_center()
                .child(div().ml(px(4.)).size(px(8.)).flex_none().rounded_full().bg(rgb(ACCENT)))
                .child(div().w(px(8.)).flex_none())
                .child(status(w - 12. - 12. - 8. - 6. - 20., secondary, window))
                .child(div().w(px(6.)).flex_none())
                .child(close(20., 10., cx)),
            "thumbnail" => div()
                .absolute()
                .inset_0()
                .rounded(px(RADIUS_L - 1.))
                .bg(rgb(BACKGROUND))
                .overflow_hidden()
                .child(picture(RADIUS_L - 1.))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(RADIUS_L - 1.))
                        .bg(alpha(MEDIA_BASE, if self.hovered { 0.45 } else { 0.36 }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.actions(30., 16., 1., cx)),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(26.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded_b(px(RADIUS_L - 1.))
                        .bg(alpha(MEDIA_BASE, 0.55))
                        .child(status(w - 2. - 16., rgb(MEDIA_TEXT).into(), window)),
                ),
            _ => {
                let text_w = w - 20. - 132.;
                div().absolute().inset(px(9.)).flex().gap(px(10.)).child(thumb(122., RADIUS_M).h_full()).child(
                    div()
                        .w(px(text_w))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(div().text_size(px(FONT_M)).font_weight(FontWeight::BOLD).text_color(rgb(TEXT_PRIMARY)).child("Capture ready"))
                        .child(status(text_w, secondary, window))
                        .child(self.actions(32., 16., 1., cx)),
                )
            }
        };
        let corner_close = ["casual", "compact", "thumbnail"].contains(&self.style.as_str());
        let drain = self.hide.map(|(all, left)| left.as_secs_f32() / all.as_secs_f32());
        let card = div()
            .id("card")
            .relative()
            .w(px(w))
            .h(px(h))
            .rounded(px(RADIUS_L))
            .bg(linear_gradient(180., linear_color_stop(lighter(PRIMARY, 1.22), 0.), linear_color_stop(rgb(PRIMARY), 1.)))
            .border_1()
            .border_color(DIVIDER)
            .shadow(drop_shadow(SHADOW, 4., 14.))
            .line_height(gpui::relative(1.36))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hovered = *hovered;
                cx.notify();
            }))
            .child(body)
            .when(corner_close, |d| d.child(div().absolute().top(px(3.)).right(px(3.)).child(close(24., 12., cx))))
            .children(drain.map(|drain| {
                div()
                    .absolute()
                    .bottom(px(2.))
                    .left(px(7.))
                    .h(px(2.))
                    .w(px((w - 16.) * drain))
                    .rounded(px(1.))
                    .bg(alpha(ACCENT, if self.hovered { 0.9 } else { 0.5 }))
            }));
        div().size_full().p(px(PAD)).font_family(FONT_FAMILY).child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_order_takes_known_ids_once_and_appends_the_rest() {
        assert_eq!(ordered(""), ACTIONS);
        assert_eq!(ordered("delete,nope,copy,delete"), ["delete", "copy", "edit", "link", "qr", "folder", "upload", "ocr", "trim"]);
    }
}
