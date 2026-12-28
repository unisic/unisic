// The toast of unisic/qml/Main.qml and UHoverTip: transient words over the window.
use crate::theme::*;
use gpui::{
    AnyView, App, AppContext as _, Context, FontWeight, Global, Render, SharedString, Window, div, prelude::*, px,
};
use std::{rc::Rc, time::Duration};

#[derive(Default)]
struct Toast {
    text: SharedString,
    undo: Option<Rc<dyn Fn(&mut App)>>,
    // Which toast is up, so an older one's timer does not take down a newer one.
    seq: u64,
}

impl Global for Toast {}

struct Unseen(Rc<dyn Fn(SharedString, &mut App)>);

impl Global for Unseen {}

/// Where an important toast also goes, for the case no window shows it (the tray's
/// message while the main window is closed).
pub fn on_important(cx: &mut App, f: impl Fn(SharedString, &mut App) + 'static) {
    cx.set_global(Unseen(Rc::new(f)));
}

/// App.showToast: `text` at the bottom of the main window for four seconds. An
/// `important` one is a problem the user was shown, so the log keeps it. With
/// showNotifications off only the important ones show.
pub fn show_toast(cx: &mut App, text: impl Into<SharedString>, important: bool) {
    let text = text.into();
    if important {
        eprintln!("unisic: Toast: {text}");
    } else if !crate::settings::flag(cx, "showNotifications") {
        return;
    }
    if important && let Some(Unseen(unseen)) = cx.try_global::<Unseen>() {
        unseen.clone()(text.clone(), cx);
    }
    put_up(text, None, 4, cx);
}

/// `text` with an Undo button that runs `undo`, for eight seconds. The button is a control,
/// so showNotifications does not hide it.
pub fn show_undo(cx: &mut App, text: impl Into<SharedString>, undo: impl Fn(&mut App) + 'static) {
    put_up(text.into(), Some(Rc::new(undo)), 8, cx);
}

fn put_up(text: SharedString, undo: Option<Rc<dyn Fn(&mut App)>>, seconds: u64, cx: &mut App) {
    let toast = cx.default_global::<Toast>();
    *toast = Toast { text, undo, seq: toast.seq + 1 };
    let seq = toast.seq;
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(seconds)).await;
        cx.update(|cx| {
            let toast = cx.default_global::<Toast>();
            if toast.seq == seq {
                *toast = Toast { seq, ..Default::default() };
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

/// The toast, for the window's root to draw over everything; None while there is none.
pub fn toast_layer(window: &Window, cx: &App) -> Option<gpui::Deferred> {
    let text = toast_text(cx)?;
    let undo = cx.try_global::<Toast>().is_some_and(|t| t.undo.is_some()).then(|| {
        crate::kit::button("toast-undo", unisic_i18n::tr("Undo"), "line-undo", crate::kit::Variant::Tonal, true)
            .debug_selector(|| "toast-undo".into())
            .on_click(|_, _, cx| undo(cx))
            .into_any_element()
    });
    Some(toast(text, undo, SPACING_L, f32::from(window.viewport_size().width)))
}

/// What the Undo button of the toast does, once: the toast goes with it.
pub fn undo(cx: &mut App) {
    let toast = cx.default_global::<Toast>();
    let Some(undo) = toast.undo.take() else { return };
    toast.text = SharedString::default();
    cx.refresh_windows();
    undo(cx);
}

/// A toast `bottom` px over the lower edge of a parent `width` px wide, with what can be done
/// about it (a button) after the text.
pub fn toast(text: SharedString, action: Option<gpui::AnyElement>, bottom: f32, width: f32) -> gpui::Deferred {
    // Deferred with the highest priority there is: over an open dialog and its menus too.
    let layer =
        div().absolute().left_0().right_0().bottom(px(bottom)).flex().justify_center().child(
            div()
                .id("toast")
                // Alert is AT-SPI's Notification, Main.qml's role for the toast.
                .role(gpui::Role::Alert)
                .aria_label(text.clone())
                .max_w(px(width - 80.))
                .min_h(px(46.))
                .px(px(21.))
                .py(px(if action.is_some() { 5. } else { 11. }))
                .when(action.is_some(), |d| d.occlude().pr(px(6.)))
                .flex()
                .items_center()
                .gap(px(SPACING_M))
                .rounded(px(23.))
                .bg(rgb(SURFACE_HI))
                .border_1()
                .border_color(DIVIDER)
                .shadow(crate::kit::drop_shadow(alpha(0, 0.45 * 0.6), 4., 14.))
                .text_size(px(FONT_M))
                .text_color(rgb(TEXT_PRIMARY))
                .text_center()
                .line_clamp(3)
                // Without a box that may shrink, a long text runs past the window's edge.
                .child(div().min_w_0().child(text))
                .children(action),
        );
    gpui::deferred(layer).with_priority(3)
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(340.))
            .px(px(9.))
            .py(px(5.))
            .rounded(px(RADIUS_S))
            .bg(TOOLTIP_BG)
            .border_1()
            .border_color(alpha(0xFFFFFF, 0.07 * 0.18))
            .shadow(crate::kit::drop_shadow(alpha(0, 0.45 * 0.45), 2., 10.))
            .font_family(FONT_FAMILY)
            .font_weight(FontWeight::NORMAL)
            .text_size(px(FONT_S))
            .text_color(rgb(TOOLTIP_TEXT))
            .child(self.0.clone())
            .debug_selector(|| "tip".into())
    }
}

/// UHoverTip: `.tooltip(tip("Copy link"))` on anything with an id, after 320 ms of hover.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// UHoverTip's delay.
pub const TIP_DELAY: Duration = Duration::from_millis(320);

/// The words of the toast that is up, if any.
pub fn toast_text(cx: &App) -> Option<SharedString> {
    cx.try_global::<Toast>().map(|t| t.text.clone()).filter(|t| !t.is_empty())
}
