// Wspolne prymitywy UI, odpowiednik unisic-kit (qml/components).
use crate::theme::*;
use gpui::{Div, SharedString, Stateful, div, prelude::*, px, rgb};

pub fn card(title: impl Into<SharedString>, sub: impl Into<SharedString>) -> Stateful<Div> {
    let title = title.into();
    div()
        .id(title.clone())
        .flex_1()
        .h(px(120.))
        .p_4()
        .flex()
        .flex_col()
        .justify_end()
        .gap_1()
        .rounded_lg()
        .border_1()
        .border_color(rgb(TERTIARY))
        .bg(rgb(SECONDARY))
        // Hover to tylko kolor: nic sie nie rusza pod wskaznikiem.
        .hover(|d| d.bg(rgb(TERTIARY)))
        .child(div().text_color(rgb(TEXT)).child(title))
        .child(div().text_xs().child(sub.into()))
}

// shortcut: pusty kwadrat zamiast ikony, do czasu podpiecia SVG z unisic/resources/icons/sym.
pub fn icon(_name: &'static str, size: f32) -> Div {
    div().size(px(size)).flex_none()
}
