//! Click-through for the overlay windows, which gpui gives no input region on Windows:
//! what Qt::WindowTransparentForInput sets in the original.

use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::ScreenToClient,
    UI::WindowsAndMessaging::{GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_LAYERED, WS_EX_TRANSPARENT},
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

/// The pointer in the client pixels of `hwnd`.
pub fn pointer_in(hwnd: isize) -> Option<[i32; 2]> {
    let mut at = POINT::default();
    // SAFETY: `at` outlives both calls.
    unsafe {
        GetCursorPos(&mut at).ok()?;
        ScreenToClient(HWND(hwnd as *mut _), &mut at).as_bool().then_some([at.x, at.y])
    }
}
