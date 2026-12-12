//! The post-capture editor: a window of its own on a picture from a file or a fresh capture.

pub mod dev;
mod keys;
pub mod layout;
mod menus;
pub mod ops;
mod parts;
mod stage;
pub mod review;
pub mod session;
pub mod stickers;
pub mod view;
pub mod window;

pub use layout::Layout;
pub use window::{Defaults, Editor};

use gpui::{App, AppContext as _, Bounds, Task, TaskExt as _, TitlebarOptions, WindowBounds, WindowDecorations, WindowHandle, WindowOptions, px, size};
use image::RgbaImage;
use std::path::PathBuf;

/// Opens `image` in an editor window. With `path` it is that file being edited, and Save
/// overwrites it (after asking); without, it is a fresh capture and Save writes a new file
/// where captures go. This is the one call the after-capture pipeline needs.
pub fn open_in_editor(image: RgbaImage, path: Option<PathBuf>, cx: &mut App) {
    open(image, path, cx).detach_and_log_err(cx);
}

/// `open_in_editor`, with the window for a caller that goes on to drive it.
pub(crate) fn open(image: RgbaImage, path: Option<PathBuf>, cx: &mut App) -> Task<gpui::Result<WindowHandle<Editor>>> {
    let layout = Defaults::get(cx).layout;
    let display = cx.primary_display();
    let screen = display.as_ref().map_or((1920., 1080.), |d| (f32::from(d.bounds().size.width), f32::from(d.bounds().size.height)));
    // The display's scale is not known before the window exists; 1 opens it no smaller
    // than the picture needs.
    let seps: Vec<bool> = unisic_tools::editor_sequence(layout.floating(), "").iter().map(|e| *e == unisic_tools::Entry::Sep).collect();
    let (w, h) = layout::window_size(image.dimensions(), 1., screen, layout, &seps);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(w), px(h)), cx))),
        window_min_size: Some(size(px(layout::MIN_W), px(layout::min_height(layout, &seps, screen.1)))),
        // Frameless like the main window; a compositor that refuses gets its own title bar.
        window_decorations: Some(WindowDecorations::Client),
        titlebar: Some(TitlebarOptions { title: Some("Unisic Editor".into()), ..Default::default() }),
        app_id: Some("app.unisic.UnisicGpui".into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let editor = cx.new(|cx| Editor::new(image, path, window, cx));
        let asked = editor.clone();
        window.on_window_should_close(cx, move |_, cx| asked.update(cx, |e, cx| {
            cx.notify();
            e.may_close()
        }));
        editor
    })
}
