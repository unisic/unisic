//! The old entry point of the toast; the one mechanism is `feedback`.

use gpui::App;

pub fn show_toast(text: impl Into<String>, cx: &mut App) {
    crate::feedback::show_toast(cx, text.into(), false)
}
