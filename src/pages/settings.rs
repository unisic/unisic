use crate::kit::card;
use gpui::{Context, Window, div, prelude::*};

pub struct SettingsPage;

impl SettingsPage {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .child(div().text_2xl().child("Settings"))
            .child(div().flex().child(card("Not built yet", "This page is a placeholder in the skeleton")))
    }
}
