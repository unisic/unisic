//! The title bar the app draws itself: whether a window has one and how it is dragged.

use gpui::{App, Decorations, Window, WindowBackgroundAppearance, WindowDecorations};

/// Whether the app draws the title bar and the window buttons: the system's are off
/// (`useSystemDecoration`, or a Linux compositor that refused server decorations).
pub fn frameless(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// `WindowOptions::window_decorations` for the `useSystemDecoration` setting.
pub fn decorations(system: bool) -> WindowDecorations {
    if system { WindowDecorations::Server } else { WindowDecorations::Client }
}

/// Whether the windows can be of glass (`windowGlass`): something must blur what is behind
/// a see-through window, or its text is unreadable over a busy desktop. macOS (Liquid Glass
/// from 26 on) and Windows 11 blur; on Linux a Wayland compositor that offers one of the two
/// blur protocols gpui asks: `ext-background-effect-v1` (COSMIC's frosted glass, GNOME,
/// Plasma 6.7) or KWin's own. Asked once. Windows 10 blurs the invisible resize frame
/// around the window too, a band of glass on every side.
pub fn glass_supported() -> bool {
    static BLURS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(target_os = "macos")
        || (cfg!(windows) && windows_build().is_some_and(|b| b >= 22000))
        || *BLURS.get_or_init(|| {
            wayland_globals().is_some_and(|g| {
                g.iter().any(|i| i == "ext_background_effect_manager_v1" || i == "org_kde_kwin_blur_manager")
            })
        })
}

/// The Windows build (22000 and up is Windows 11), read once; None elsewhere or unreadable.
pub fn windows_build() -> Option<u32> {
    #[cfg(windows)]
    {
        static BUILD: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
        *BUILD.get_or_init(|| {
            windows_registry::LOCAL_MACHINE
                .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
                .and_then(|key| key.get_string("CurrentBuildNumber"))
                .ok()?
                .parse()
                .ok()
        })
    }
    #[cfg(not(windows))]
    None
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

/// Whether this Windows has its own acrylic (11 22H2 on) for the blur; `Blurred` is the
/// older accent there, which leaves bands of the wallpaper and lags behind a moved window.
fn acrylic() -> bool {
    windows_build().is_some_and(|b| b >= 22621)
}

/// `WindowOptions::window_background` of the app's own windows: see-through with the
/// glass on ([`crate::theme::glass`], or Liquid Glass's rail), blurred behind unless its blur is off.
pub fn background() -> WindowBackgroundAppearance {
    match (crate::theme::glass() || crate::theme::glass_rail(), crate::theme::blur()) {
        (false, _) => WindowBackgroundAppearance::Opaque,
        // The system backdrop, which `follow_glass` turns into the acrylic one.
        (true, true) if acrylic() => WindowBackgroundAppearance::MicaBackdrop,
        (true, true) => WindowBackgroundAppearance::Blurred,
        (true, false) => WindowBackgroundAppearance::Transparent,
    }
}

/// What a window was last told about its background.
pub struct Backdrop {
    shown: WindowBackgroundAppearance,
    /// Whether the acrylic is the dark one; None before the first render.
    dark: Option<bool>,
}

impl Default for Backdrop {
    /// For a window opened with [`background`].
    fn default() -> Self {
        Backdrop { shown: background(), dark: None }
    }
}

/// Keeps `window`'s background in step with the glass setting and the theme, for a render
/// to call; the platform is asked only on a change.
pub fn follow_glass(window: &Window, last: &mut Backdrop) {
    let (now, dark) = (background(), Some(crate::theme::is_dark()));
    if now == last.shown && dark == last.dark {
        return;
    }
    if now != last.shown {
        // The system backdrop does not clear the accent a see-through window has.
        if now == WindowBackgroundAppearance::MicaBackdrop {
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        }
        window.set_background_appearance(now);
    }
    #[cfg(windows)]
    if now == WindowBackgroundAppearance::MicaBackdrop {
        win::acrylic(window, dark == Some(true));
    }
    *last = Backdrop { shown: now, dark };
}

/// `TitlebarOptions::appears_transparent`: on Windows the system title bar starts hidden
/// and `window_decorations` brings it back; on macOS only its window buttons stay, over
/// the app's header.
pub const fn hide_system_title() -> bool {
    cfg!(windows) || cfg!(target_os = "macos")
}

/// A double click on the app's title bar: on macOS what the system setting says, elsewhere
/// maximize.
pub fn title_double_click(window: &Window) {
    if cfg!(target_os = "macos") { window.titlebar_double_click() } else { window.zoom_window() }
}

/// The main window's size at first.
pub const WINDOW: gpui::Size<gpui::Pixels> = gpui::Size { width: gpui::px(1060.), height: gpui::px(700.) };

/// macOS's full screen over the desktop the window is on, which no other system has.
pub fn simple_full_screen(_window: &Window) -> bool {
    #[cfg(target_os = "macos")]
    return _window.is_simple_fullscreen();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Whether the window covers its whole screen, either way macOS has for it.
pub fn full_screen(window: &Window) -> bool {
    window.is_fullscreen() || simple_full_screen(window)
}

/// Whether the app draws the window buttons: where [`frameless`], and on the whole screen,
/// where the system's go with its title bar. Only macOS's own full screen has them still.
pub fn own_buttons(window: &Window) -> bool {
    frameless(window) || simple_full_screen(window) || (!cfg!(target_os = "macos") && window.is_fullscreen())
}

/// Onto the whole screen. On macOS over the desktop it is on: the system's own full screen
/// slides the window to a Space of its own, and that would play over the opening.
pub fn enter_full_screen(window: &Window) {
    #[cfg(target_os = "macos")]
    window.toggle_simple_fullscreen();
    #[cfg(not(target_os = "macos"))]
    window.toggle_fullscreen();
}

/// Back to a window, whichever way it came to cover the screen. Nothing when it does not.
pub fn leave_full_screen(window: &Window) {
    if simple_full_screen(window) {
        enter_full_screen(window);
    } else if window.is_fullscreen() {
        window.toggle_fullscreen();
    }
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

/// Whether [`set_left_out`] can work here. Windows has the flag from build 19041 (10 2004)
/// on; an older one takes it for WDA_MONITOR and leaves a black box in the picture. macOS
/// has one that ScreenCaptureKit ignores from 15 on, so there it may change nothing.
/// Linux: KWin 6.7 leaves the caller's windows out by itself, nothing else can.
pub fn can_leave_out() -> bool {
    cfg!(target_os = "macos") || windows_build().is_some_and(|b| b >= 19041)
}

/// Keeps the window out of screen captures where it stands on the user's screen, or lets
/// it back in: for a window behind another, which hiding and showing would raise.
#[allow(unused_variables)]
pub fn set_left_out(window: &Window, on: bool) {
    #[cfg(windows)]
    win::set_left_out(window, on);
    #[cfg(target_os = "macos")]
    {
        use objc2::{msg_send, runtime::AnyObject};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
        let view = handle.ns_view.as_ptr().cast::<AnyObject>();
        // SAFETY: gpui's view lives as long as `window`, and gpui runs on the main thread.
        // sharingType: NSWindowSharingNone is 0, the default NSWindowSharingReadOnly 1.
        unsafe {
            let window: *mut AnyObject = msg_send![view, window];
            if !window.is_null() {
                let _: () = msg_send![window, setSharingType: usize::from(!on)];
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::Dwm::{DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        UI::{
            Input::KeyboardAndMouse::ReleaseCapture,
            WindowsAndMessaging::{PostMessageW, SC_MOVE, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_SYSCOMMAND},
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

    pub fn set_left_out(window: &gpui::Window, on: bool) {
        let Some(hwnd) = hwnd(window) else { return };
        // SAFETY: a stale handle makes the call fail and nothing else.
        if let Err(e) = unsafe { SetWindowDisplayAffinity(hwnd, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) } {
            eprintln!("unisic-kit: leaving the window out of captures ({on}): {e}");
        }
    }

    /// The system's acrylic behind the window, in the theme's shade: gpui follows the
    /// system's, and a dark theme on a light Windows would get white glass.
    pub fn acrylic(window: &gpui::Window, dark: bool) {
        let Some(hwnd) = hwnd(window) else { return };
        for (attribute, value) in [(DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark)), (DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0)] {
            // SAFETY: a stale handle makes the call fail and nothing else; both attributes
            // take 4 bytes, which live across the call.
            if let Err(e) = unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4) } {
                eprintln!("unisic-kit: acrylic behind the window: {e}");
            }
        }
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
