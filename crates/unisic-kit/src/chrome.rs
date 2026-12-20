//! The title bar the app draws itself: whether a window has one and how it is dragged.

use gpui::{App, Decorations, Window, WindowBackgroundAppearance, WindowDecorations};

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

/// Whether the windows can be of glass (`windowGlass`): something must blur what is behind
/// a see-through window, or its text is unreadable over a busy desktop. macOS (Liquid Glass
/// from 26 on) and Windows blur; on Linux a Wayland compositor that offers one of the two
/// blur protocols gpui asks: `ext-background-effect-v1` (COSMIC's frosted glass, GNOME,
/// Plasma 6.7) or KWin's own. Asked once.
pub fn glass_supported() -> bool {
    static BLURS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(any(windows, target_os = "macos"))
        || *BLURS.get_or_init(|| {
            wayland_globals().is_some_and(|g| {
                g.iter().any(|i| i == "ext_background_effect_manager_v1" || i == "org_kde_kwin_blur_manager")
            })
        })
}

/// The interfaces the compositor offers; None when this is not a Wayland session.
#[cfg(target_os = "linux")]
pub fn wayland_globals() -> Option<Vec<String>> {
    use wayland_client::{
        Connection, Dispatch, QueueHandle,
        globals::{GlobalListContents, registry_queue_init},
        protocol::wl_registry::{Event, WlRegistry},
    };
    struct Nothing;
    impl Dispatch<WlRegistry, GlobalListContents> for Nothing {
        fn event(_: &mut Self, _: &WlRegistry, _: Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }
    // connect_to_env falls back to wayland-0, which an X11 session may still have lying around.
    std::env::var_os("WAYLAND_DISPLAY")?;
    let conn = Connection::connect_to_env().ok()?;
    let (globals, _) = registry_queue_init::<Nothing>(&conn).ok()?;
    Some(globals.contents().with_list(|list| list.iter().map(|g| g.interface.clone()).collect()))
}

#[cfg(not(target_os = "linux"))]
pub fn wayland_globals() -> Option<Vec<String>> {
    None
}

/// `WindowOptions::window_background` of the app's own windows: see-through with the
/// glass on ([`crate::theme::glass`], or Liquid Glass's rail), blurred behind unless its blur is off.
pub fn background() -> WindowBackgroundAppearance {
    match (crate::theme::glass() || crate::theme::liquid(), crate::theme::blur()) {
        (false, _) => WindowBackgroundAppearance::Opaque,
        (true, true) => WindowBackgroundAppearance::Blurred,
        (true, false) => WindowBackgroundAppearance::Transparent,
    }
}

/// Keeps `window`'s background in step with the glass setting, for a render to call;
/// `shown` is the background the window has, so the platform is asked only on a change.
pub fn follow_glass(window: &Window, shown: &mut WindowBackgroundAppearance) {
    let now = background();
    if now != *shown {
        *shown = now;
        window.set_background_appearance(background());
    }
}

/// `TitlebarOptions::appears_transparent`: the system title bar hidden where [`frameless`]
/// is always on, and on macOS, where only its window buttons stay, over the app's header.
pub const fn hide_system_title() -> bool {
    cfg!(windows) || cfg!(target_os = "macos")
}

/// A double click on the app's title bar: on macOS what the system setting says, elsewhere
/// maximize.
pub fn title_double_click(window: &Window) {
    if cfg!(target_os = "macos") { window.titlebar_double_click() } else { window.zoom_window() }
}

/// The left edge of a 44 px header's content: on macOS past the window buttons.
pub const fn title_left(other: f32) -> f32 {
    if cfg!(target_os = "macos") { TRAFFIC_LIGHTS_W } else { other }
}

/// Whether the app draws the title bar of the main window: where [`frameless`], and on
/// macOS, where the system bar is see-through over the app's header and keeps only its
/// window buttons ([`TRAFFIC_LIGHTS`]).
pub fn own_title(window: &Window) -> bool {
    cfg!(target_os = "macos") || frameless(window)
}

/// Where macOS puts its window buttons over the app's 44 px header, and the room the
/// header leaves for them on its left.
pub const TRAFFIC_LIGHTS: gpui::Point<gpui::Pixels> = gpui::point(gpui::px(16.), gpui::px(15.));
// The three buttons end near 76 px; 16 px of air follows, as after a Finder window's.
pub const TRAFFIC_LIGHTS_W: f32 = 92.;

/// Moves the window with the pointer from a press on the app's title bar.
pub fn start_move(window: &mut Window) {
    #[cfg(windows)]
    win::start_move(window);
    #[cfg(not(windows))]
    window.start_window_move();
}

/// Shows or hides the window for a capture. On Windows a hidden window fades out for about
/// 200 ms, longer than the settle time before the shot, which then holds a see-through
/// copy of it: the fade is turned off while it goes down and back on as it comes back.
pub fn set_shown_for_capture(window: &mut Window, shown: bool) {
    #[cfg(windows)]
    if !shown {
        win::transitions(window, false);
    }
    window.set_shown(shown);
    #[cfg(windows)]
    if shown {
        win::transitions(window, true);
    }
}

#[cfg(windows)]
mod win {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute},
        UI::{
            Input::KeyboardAndMouse::ReleaseCapture,
            WindowsAndMessaging::{PostMessageW, SC_MOVE, WM_SYSCOMMAND},
        },
    };

    /// gpui has no window move on Windows. The system's drag loop is started the way a
    /// press on a caption starts it: SC_MOVE with HTCAPTION in the low bits. Posted, not
    /// sent, so the loop runs after this event handler, not inside gpui's dispatch.
    pub fn start_move(window: &gpui::Window) {
        let Some(hwnd) = hwnd(window) else { return };
        const HTCAPTION: usize = 2;
        // SAFETY: a stale handle makes both calls fail and nothing else. gpui holds the
        // capture from the press; the drag loop needs it free.
        unsafe {
            let _ = ReleaseCapture();
            let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MOVE as usize | HTCAPTION), LPARAM(0));
        }
    }

    fn hwnd(window: &gpui::Window) -> Option<HWND> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return None };
        Some(HWND(handle.hwnd.get() as *mut _))
    }

    /// DWM's show, hide and minimize animations for the window.
    pub fn transitions(window: &gpui::Window, on: bool) {
        let Some(hwnd) = hwnd(window) else { return };
        let disabled = i32::from(!on);
        // SAFETY: a stale handle makes the call fail and nothing else; the value is the
        // 4-byte BOOL the attribute takes and lives across the call.
        let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const disabled).cast(), 4) };
    }
}

/// Makes `code` the exit code of a batch run once it quits. macOS ends the process inside
/// NSApp terminate, with 0 and Rust's stdout unflushed, before `run` returns it.
pub fn exit_on_quit(code: std::rc::Rc<std::cell::Cell<i32>>, cx: &App) {
    if cfg!(target_os = "macos") {
        cx.on_app_quit(move |_| {
            let code = code.get();
            async move {
                use std::io::Write;
                let _ = std::io::stdout().flush();
                std::process::exit(code)
            }
        })
        .detach();
    }
}
