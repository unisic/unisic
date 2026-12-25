//! Click-through for the overlay windows, which gpui gives no input region on Windows:
//! what Qt::WindowTransparentForInput sets in the original.

use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::ScreenToClient,
    UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, SetWindowDisplayAffinity, SetWindowLongPtrW, WDA_EXCLUDEFROMCAPTURE, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    },
};

/// Whether clicks on the window `hwnd` fall to what is under it.
pub fn set(hwnd: isize, through: bool) {
    let hwnd = HWND(hwnd as *mut _);
    let bits = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize;
    // SAFETY: a stale handle makes both calls fail and nothing else.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let wanted = if through { style | bits } else { style & !(WS_EX_TRANSPARENT.0 as isize) };
        if wanted != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted);
        }
    }
}

/// Leaves the window `hwnd` out of every screen capture, this app's recordings included,
/// so a badge can sit over the screen being recorded (Windows 10 2004 and later).
pub fn hide_from_capture(hwnd: isize) {
    // SAFETY: a stale handle makes the call fail and nothing else.
    if let Err(e) = unsafe { SetWindowDisplayAffinity(HWND(hwnd as *mut _), WDA_EXCLUDEFROMCAPTURE) } {
        eprintln!("unisic-gpui: SetWindowDisplayAffinity: {e}");
    }
}

/// No frame line, shadow or rounded corners on the window `hwnd`: Windows 11 draws them
/// around every window with a caption style, which gpui gives its pop-ups too, so a
/// pop-up drawn in its own shape sat in a gray outline as big as its window.
pub fn no_frame(hwnd: isize) {
    use windows::Win32::Graphics::Dwm::{
        DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmSetWindowAttribute,
    };
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: each value outlives its call. Windows 10 knows neither the color nor the
    // corners and draws neither, so its refusal is ignored.
    let (policy, color, corners) = (DWMNCRP_DISABLED, DWMWA_COLOR_NONE, DWMWCP_DONOTROUND);
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, (&raw const policy).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, (&raw const color).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corners).cast(), 4);
    }
}

/// A click on the window `hwnd` leaves the keyboard with the app in front.
pub fn no_activate(hwnd: isize) {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: a stale handle makes both calls fail and nothing else.
    unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | WS_EX_NOACTIVATE.0 as isize) };
}

/// Lets this process put a window in front. Windows gives that right to the process that
/// received the last input, and after a hotkey the keys' release goes to the app in front.
/// An empty mouse event of our own counts as that input and moves nothing.
pub fn claim_foreground() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
    let input = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
    // SAFETY: a zeroed MOUSEINPUT is valid.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

/// The pointer in the client pixels of `hwnd`.
pub fn pointer_in(hwnd: isize) -> Option<[i32; 2]> {
    let mut at = POINT::default();
    // SAFETY: `at` outlives both calls.
    unsafe {
        GetCursorPos(&mut at).ok()?;
        ScreenToClient(HWND(hwnd as *mut _), &mut at).as_bool().then_some([at.x, at.y])
    }
}
