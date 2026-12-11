// Szkielet UI Unisica w GPUI: naglowek 44 px, szyna 76 px, strony w src/pages.
// Uklad i kolejnosc szyny wg unisic/qml/Main.qml.
mod kit;
mod pages;
mod theme;

use gpui::{
    AnyView, App, Bounds, Context, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use gpui_platform::application;
use pages::Page;
use theme::*;

struct Unisic {
    page: Page,
    page_view: AnyView,
}

impl Unisic {
    // Konkretny typ: `impl IntoElement` w edycji 2024 trzymalby pozyczke `cx`.
    fn rail_item(&self, page: Page, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let active = self.page == page;
        div()
            .id(page.label())
            .w_full()
            .h(px(56.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .text_xs()
            .text_color(rgb(if active { PRIMARY } else { ACCENT }))
            .when(active, |d| d.bg(rgb(ACCENT)))
            // Hover to tylko kolor: nic sie nie rusza pod wskaznikiem.
            .when(!active, |d| d.hover(|d| d.bg(rgb(TERTIARY))))
            .cursor_pointer()
            .child(page.label())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.page = page;
                this.page_view = page.view(cx);
                cx.notify();
            }))
    }

    fn header(&self) -> impl IntoElement {
        div()
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .bg(rgb(PRIMARY))
            .border_b_1()
            .border_color(rgb(SECONDARY))
            .child(div().font_weight(gpui::FontWeight::BOLD).child("Unisic"))
            .child(
                div()
                    .px_2()
                    .rounded_md()
                    .bg(rgb(SECONDARY))
                    .text_xs()
                    .child(concat!("gpui ", env!("CARGO_PKG_VERSION"))),
            )
            .child(
                div()
                    .flex_1()
                    .max_w(px(360.))
                    .h(px(28.))
                    .px_3()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .bg(rgb(SECONDARY))
                    .text_sm()
                    .text_color(rgb(TERTIARY))
                    .child("Search  Ctrl K"),
            )
    }
}

impl Render for Unisic {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rail = div()
            .w(px(76.))
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_r_1()
            .border_color(rgb(SECONDARY))
            .children(Page::RAIL.map(|p| self.rail_item(p, cx)))
            .child(div().flex_1())
            .child(self.rail_item(Page::Settings, cx));

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PRIMARY))
            .text_color(rgb(ACCENT))
            .child(self.header())
            .child(
                div()
                    .flex_1()
                    .flex()
                    .child(rail)
                    .child(div().flex_1().child(self.page_view.clone())),
            )
    }
}

fn main() {
    application().run(|cx: &mut App| {
        // Domyslny rozmiar okna Unisica.
        let bounds = Bounds::centered(None, size(px(1060.), px(700.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Unisic".into()),
                    ..Default::default()
                }),
                app_id: Some("app.unisic.UnisicGpui".into()),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| Unisic {
                    page: Page::Capture,
                    page_view: Page::Capture.view(cx),
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
