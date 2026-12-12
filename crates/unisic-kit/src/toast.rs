//! The toast at the bottom of the main window: one sentence, gone after a moment.
//! Any page shows one with `show_toast`; the window draws `toast` as its last child.

use crate::{kit::*, theme::*};
use gpui::{App, FontWeight, Global, div, prelude::*, px, rgb};
use std::time::Duration;

/// The sentence at the bottom of the main window, and which showing of it this is.
#[derive(Default)]
pub struct Toast {
    text: String,
    serial: u64,
}

impl Global for Toast {}

const TOAST_TIME: Duration = Duration::from_millis(3200);

pub fn show_toast(text: impl Into<String>, cx: &mut App) {
    let toast = cx.default_global::<Toast>();
    (toast.text, toast.serial) = (text.into(), toast.serial + 1);
    let serial = toast.serial;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(TOAST_TIME).await;
        cx.update(|cx| {
            // A later toast has its own timer.
            if cx.global::<Toast>().serial == serial {
                cx.global_mut::<Toast>().text.clear();
            }
        });
    })
    .detach();
}

/// The toast as the main window's last child; it redraws by observing the `Toast` global.
pub fn toast(cx: &App) -> Option<impl IntoElement + use<>> {
    let text = cx.try_global::<Toast>().map(|t| t.text.clone()).filter(|t| !t.is_empty())?;
    Some(
        div().absolute().left_0().right_0().bottom(px(SPACING_L)).flex().justify_center().child(
            div()
                .min_h(px(46.))
                .max_w(relative_width())
                .px(px(22.))
                .py(px(12.))
                .flex()
                .items_center()
                .rounded(px(23.))
                .bg(rgb(SURFACE_HI))
                .border_1()
                .border_color(DIVIDER)
                .shadow(drop_shadow(SHADOW, 4., 24.))
                .child(txt(FONT_M).font_weight(FontWeight::MEDIUM).child(text)),
        ),
    )
}

fn relative_width() -> gpui::DefiniteLength {
    gpui::relative(0.9)
}
