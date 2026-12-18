//! The title bar the app draws itself: whether a window has one and how it is dragged.

use gpui::{Decorations, Window, WindowDecorations};

/// Whether the app draws the title bar and the window buttons. Always on Windows: gpui
/// renders there through DirectComposition (`WS_EX_NOREDIRECTIONBITMAP`), which leaves the
/// system title bar nothing to paint into, so the windows hide it ([`hide_system_title`])
/// and draw their own whatever `useSystemDecoration` says.
pub fn frameless(window: &Window) -> bool {
    cfg!(windows) || matches!(window.window_decorations(), Decorations::Client { .. })
}

/// `WindowOptions::window_decorations` for the `useSystemDecoration` setting.
pub fn decorations(system: bool) -> WindowDecorations {
    if system && !cfg!(windows) { WindowDecorations::Server } else { WindowDecorations::Client }
}

/// `TitlebarOptions::appears_transparent`: the system title bar hidden where [`frameless`]
/// is always on.
pub const fn hide_system_title() -> bool {
    cfg!(windows)
}

/// Moves the window with the pointer from a press on the app's title bar.
pub fn start_move(window: &mut Window) {
    #[cfg(windows)]
    win::start_move(window);
    #[cfg(not(windows))]
    window.start_window_move();
}

#[cfg(windows)]
mod win {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::{
            Input::KeyboardAndMouse::ReleaseCapture,
            WindowsAndMessaging::{PostMessageW, SC_MOVE, WM_SYSCOMMAND},
        },
    };

    /// gpui has no window move on Windows. The system's drag loop is started the way a
    /// press on a caption starts it: SC_MOVE with HTCAPTION in the low bits. Posted, not
    /// sent, so the loop runs after this event handler, not inside gpui's dispatch.
    pub fn start_move(window: &gpui::Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        const HTCAPTION: usize = 2;
        // SAFETY: a stale handle makes both calls fail and nothing else. gpui holds the
        // capture from the press; the drag loop needs it free.
        unsafe {
            let _ = ReleaseCapture();
            let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MOVE as usize | HTCAPTION), LPARAM(0));
        }
    }
}
