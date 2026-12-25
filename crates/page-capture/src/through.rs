//! The overlays' click-through on Windows. gpui has no input region there, so a window is
//! click-through as a whole, and a cursor poll lifts that only while the pointer is over
//! its controls: RecordBorderController_win.cpp. A click-through window gets no mouse
//! events of its own to track that with.

use gpui::{Bounds, Pixels};

/// Whether `at`, in the window's device pixels, is on one of `rects`.
pub fn over(rects: &[Bounds<Pixels>], scale: f32, at: [i32; 2]) -> bool {
    let (x, y) = (at[0] as f32 / scale, at[1] as f32 / scale);
    rects.iter().any(|r| {
        let (left, top) = (f32::from(r.origin.x), f32::from(r.origin.y));
        x >= left && y >= top && x < left + f32::from(r.size.width) && y < top + f32::from(r.size.height)
    })
}

#[cfg(windows)]
fn hwnd(window: &gpui::Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// Every click on `window` falls to what is under it, for as long as it lives.
#[cfg(windows)]
pub fn pass(window: &gpui::Window) {
    if let Some(hwnd) = hwnd(window) {
        unisic_record::win::through::set(hwnd, true);
    }
}

/// No system frame line or rounded corners around `window`, a pop-up drawn in its own shape.
#[cfg(windows)]
pub fn no_frame(window: &gpui::Window) {
    if let Some(hwnd) = hwnd(window) {
        unisic_record::win::through::no_frame(hwnd);
    }
}

/// A click on `window` leaves the keyboard with the app in front.
#[cfg(windows)]
pub fn no_activate(window: &gpui::Window) {
    if let Some(hwnd) = hwnd(window) {
        unisic_record::win::through::no_activate(hwnd);
    }
}

/// `window` stays out of screen captures, recordings included.
#[cfg(windows)]
pub fn hide_from_capture(window: &gpui::Window) {
    if let Some(hwnd) = hwnd(window) {
        unisic_record::win::through::hide_from_capture(hwnd);
    }
}

/// Puts `window` in front with the keyboard, also when another app holds both.
#[cfg(windows)]
pub fn take_keyboard(window: &gpui::Window) {
    unisic_record::win::through::claim_foreground();
    window.activate_window();
}

/// Whether the pointer is over `window`.
#[cfg(windows)]
pub fn under_pointer(window: &gpui::Window) -> bool {
    let size = window.viewport_size();
    let bounds = Bounds { origin: Default::default(), size };
    hwnd(window).and_then(unisic_record::win::through::pointer_in).is_some_and(|at| over(&[bounds], window.scale_factor(), at))
}

/// As [`pass`], except over `rects()`: read every 30 ms until the window closes. One
/// cursor read and a rectangle test a tick.
#[cfg(windows)]
pub fn watch(window: &mut gpui::Window, cx: &mut gpui::App, rects: impl Fn() -> Vec<Bounds<Pixels>> + 'static) {
    use unisic_record::win::through;
    let Some(hwnd) = hwnd(window) else { return };
    through::set(hwnd, true);
    let handle = window.window_handle();
    window
        .spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
                let Ok(scale) = handle.update(cx, |_, window, _| window.scale_factor()) else { break };
                through::set(hwnd, !through::pointer_in(hwnd).is_some_and(|at| over(&rects(), scale, at)));
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[test]
    fn the_pointer_is_over_a_control_in_device_pixels() {
        let badge = [Bounds::new(point(px(100.), px(20.)), size(px(80.), px(28.)))];
        assert!(over(&badge, 1., [100, 20]) && over(&badge, 1., [179, 47]));
        assert!(!over(&badge, 1., [180, 20]) && !over(&badge, 1., [100, 48]) && !over(&badge, 1., [99, 30]));
        // At 150 % the badge is 150..270 by 30..72 device pixels.
        assert!(over(&badge, 1.5, [269, 71]) && !over(&badge, 1.5, [270, 71]) && !over(&badge, 1.5, [149, 40]));
        assert!(!over(&[], 1., [0, 0]));
    }
}
