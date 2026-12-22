//! The post-capture editor: a window of its own on a picture from a file or a fresh capture.

pub mod checks;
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
pub use parts::resize_zones;
pub use window::{Defaults, Editor};

use gpui::{App, AppContext as _, Bounds, Task, TaskExt as _, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, point, px, size};
use image::RgbaImage;
use std::{path::PathBuf, sync::Arc};
use unisic_i18n::tr;

/// Opens `image` in an editor window. With `path` it is that file being edited, and Save
/// overwrites it (after asking); without, it is a fresh capture and Save writes a new file
/// where captures go. This is the one call the after-capture pipeline needs.
pub fn open_in_editor(image: impl Into<Arc<RgbaImage>>, path: Option<PathBuf>, cx: &mut App) {
    open(image, path, cx).detach_and_log_err(cx);
}

/// The overlay's Read text button (openEditor with pickText): a fresh capture in the
/// editor with the text selection already started.
pub fn open_to_read_text(image: RgbaImage, cx: &mut App) {
    let opened = open(image, None, cx);
    cx.spawn(async move |cx| {
        let window = opened.await?;
        window.update(cx, |editor, window, cx| editor.session(window::SessionCommand::StartOcrPick, window, cx))
    })
    .detach_and_log_err(cx);
}

/// `open_in_editor`, with the window for a caller that goes on to drive it. A picture the
/// caller keeps too comes as its `Arc`: the editor never writes to it, so both share it.
pub fn open(image: impl Into<Arc<RgbaImage>>, path: Option<PathBuf>, cx: &mut App) -> Task<gpui::Result<WindowHandle<Editor>>> {
    // Sized for the screen the compositor will put it on, as openEditor's setScreen does.
    let pointer = cx.background_spawn(async { unisic_capture::pointer_screen() });
    let image = image.into();
    cx.spawn(async move |cx| {
        let pointer = pointer.await;
        cx.update(|cx| open_on(image, path, pointer, cx)).await
    })
}

fn open_on(image: Arc<RgbaImage>, path: Option<PathBuf>, pointer: Option<(String, [i32; 4], f32)>, cx: &mut App) -> Task<gpui::Result<WindowHandle<Editor>>> {
    let (layout, hidden) = (Defaults::get(cx).layout, unisic_kit::settings::text(cx, "hiddenTools"));
    // Without a monitor list, the primary display at scale 1.
    let display = cx.primary_display().or_else(|| cx.displays().into_iter().next());
    let (screen, dpr) = match pointer {
        Some((_, [_, _, w, h], dpr)) => ((w as f32, h as f32), dpr),
        None => (display.as_ref().map_or((1920., 1080.), |d| (f32::from(d.bounds().size.width), f32::from(d.bounds().size.height))), 1.),
    };
    let seps: Vec<bool> = unisic_tools::editor_sequence(layout.floating(), &hidden).iter().map(|e| *e == unisic_tools::Entry::Sep).collect();
    let (w, h) = layout::window_size(image.dimensions(), dpr, screen, layout, &seps);
    // A Wayland compositor places it itself; an X11 window manager is asked for the middle
    // of the pointer's monitor, gpui's one display being the whole X screen.
    let bounds = match &pointer {
        Some((_, [x, y, sw, sh], _)) => Bounds::new(point(px(*x as f32 + (*sw as f32 - w) / 2.), px(*y as f32 + (*sh as f32 - h) / 2.)), size(px(w), px(h))),
        None => Bounds::centered(None, size(px(w), px(h)), cx),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(layout::MIN_W), px(layout::min_height(layout, &seps, screen.1)))),
        // Frameless like the main window unless useSystemDecoration; a compositor that
        // refuses gets its own title bar.
        window_decorations: Some(unisic_kit::chrome::decorations(unisic_kit::settings::get(cx).use_system_decoration())),
        window_background: unisic_kit::chrome::background(),
        titlebar: Some(TitlebarOptions {
            title: Some(tr("Unisic Editor").into()),
            appears_transparent: unisic_kit::chrome::hide_system_title(),
            traffic_light_position: Some(unisic_kit::chrome::TRAFFIC_LIGHTS),
        }),
        app_owns_titlebar_drag: true,
        app_id: Some(unisic_shell::DESKTOP_ID.into()),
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
