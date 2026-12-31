// Windows: GDI BitBlt, after unisic/src/capture/KWinScreenShot2_win.cpp and its
// "active window" rule in CaptureTarget_win.h. Every rect is in physical pixels, the
// space BitBlt reads from, because the capturing thread is per-monitor DPI aware.

use crate::{CaptureError, Image, Monitor, Show, Target};
use std::{
    ffi::c_void,
    io,
    mem::size_of,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, GetLastError, HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
                DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, HDC,
                HMONITOR, IntersectRect, IsRectEmpty, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint, MONITORINFOEXW,
                MonitorFromRect, ReleaseDC, SRCCOPY, SelectObject,
            },
        },
        System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext},
            WindowsAndMessaging::{
                CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, EnumChildWindows, EnumWindows, GW_OWNER, GetCursorInfo, GetCursorPos, GetIconInfo, ICONINFO, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetShellWindow,
                GetSystemMetrics, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
                IsWindowVisible, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
                WS_EX_TOOLWINDOW,
            },
        },
    },
    core::BOOL,
};

/// Only KWin needs a desktop file.
pub fn ensure_desktop_file(_launcher: &std::path::Path, _replace: bool) -> io::Result<Option<PathBuf>> {
    Ok(None)
}

pub struct Area;

impl Area {
    pub fn open() -> Result<Self, String> {
        Err("scrolling capture is not supported on Windows yet".into())
    }

    pub fn grab(&self, _: [i32; 4]) -> Result<Image, String> {
        Err("scrolling capture is not supported on Windows yet".into())
    }

    pub fn grab_with_cursor(&self, rect: [i32; 4]) -> Result<Image, String> {
        self.grab(rect)
    }
}

pub fn next_backend() -> (String, bool) {
    ("GDI".into(), true)
}

pub fn capture(target: &Target, Show { cursor, own }: Show) -> Result<Image, CaptureError> {
    let _dpi = DpiAware::enter();
    let area = match target {
        Target::FullScreen => Ok(virtual_screen()),
        Target::Screen(name) => monitor_rect(name),
        Target::ActiveScreen => Ok(pointer_monitor()),
        Target::ActiveWindow => active_window_rect(own),
    };
    area.and_then(|area| grab(area, cursor)).map_err(|why| CaptureError { tried: vec![("GDI", why)] })
}

/// The foreground window's visible frame in the pixels `capture_monitors` gives its
/// geometry in, so the region overlay can lay one over the other.
pub fn active_window(own: bool) -> Option<[i32; 4]> {
    let _dpi = DpiAware::enter();
    let r = active_window_rect(own).ok()?;
    Some([r.left, r.top, r.right - r.left, r.bottom - r.top])
}

/// Visible top-level windows' extended frame bounds — and with `controls`, visible child
/// controls (`EnumChildWindows`) merged in front of their owning window.
pub fn visible_regions(controls: bool) -> Vec<[i32; 4]> {
    struct State {
        controls: bool,
        windows: Vec<[i32; 4]>,
        inner: Vec<[i32; 4]>,
    }
    unsafe extern "system" fn collect_child(child: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let inner = &mut *(out as *mut Vec<[i32; 4]>);
            if inner.len() >= 256 {
                return 0;
            }
            if IsWindowVisible(child) != 0 {
                let mut r = RECT::default();
                if GetWindowRect(child, &mut r) != 0 {
                    let (w, h) = (r.right - r.left, r.bottom - r.top);
                    if w >= 16 && h >= 16 {
                        inner.push([r.left, r.top, w, h]);
                    }
                }
            }
            1
        }
    }
    unsafe extern "system" fn collect(window: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let state = &mut *(out as *mut State);
            if is_user_window(window, false)
                && let Some(r) = frame_rect(window)
            {
                state.windows.push([r.left, r.top, r.right - r.left, r.bottom - r.top]);
                if state.controls && state.inner.len() < 256 {
                    EnumChildWindows(window, Some(collect_child), &raw mut state.inner as LPARAM);
                }
            }
            1
        }
    }
    let _dpi = DpiAware::enter();
    let mut state = State { controls, windows: Vec::new(), inner: Vec::new() };
    unsafe { EnumWindows(Some(collect), &raw mut state as LPARAM) };
    if controls { crate::merge_controls(&state.windows, state.inner) } else { state.windows }
}

pub fn capture_monitors(Show { cursor, .. }: Show) -> Result<Vec<Monitor>, CaptureError> {
    let _dpi = DpiAware::enter();
    monitors()
        .into_iter()
        .map(|(name, r)| {
            let geometry = [r.left, r.top, r.right - r.left, r.bottom - r.top];
            grab(r, cursor).map(|image| Monitor { name, geometry, image })
        })
        .collect::<Result<_, _>>()
        .map_err(|why| CaptureError { tried: vec![("GDI", why)] })
}

/// Per-monitor DPI awareness (v2) for this thread, put back on drop. An unaware thread
/// sees scaled-down metrics, so a grab would miss part of a scaled monitor.
struct DpiAware(DPI_AWARENESS_CONTEXT);

impl DpiAware {
    fn enter() -> Self {
        DpiAware(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for DpiAware {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

fn virtual_screen() -> RECT {
    unsafe {
        let (left, top) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        RECT {
            left,
            top,
            right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

/// The monitor whose GDI device name is `name`.
fn monitor_rect(name: &str) -> Result<RECT, String> {
    let monitors = monitors();
    if let Some((_, rect)) = monitors.iter().find(|(device, _)| device == name) {
        return Ok(*rect);
    }
    let names: Vec<_> = monitors.iter().map(|(device, _)| device.as_str()).collect();
    Err(format!("no monitor named {name}; there are {}", names.join(", ")))
}

/// The monitor under the pointer; the whole desktop if Windows will not say.
fn pointer_monitor() -> RECT {
    let mut at = POINT::default();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        if GetCursorPos(&raw mut at) != 0 && GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &raw mut info) != 0 {
            return info.rcMonitor;
        }
    }
    virtual_screen()
}

/// Every monitor as gpui's Windows display gives it: the GDI device name, the rect over
/// the monitor's own scale (gpui divides origin and size alike), and that scale.
pub fn screen_layout() -> Vec<(String, [i32; 4], f32)> {
    let _dpi = DpiAware::enter();
    monitors().into_iter().map(|(name, r)| logical(name, r)).collect()
}

/// The monitor under the pointer, as `screen_layout` gives it.
pub fn pointer_screen() -> Option<(String, [i32; 4], f32)> {
    let _dpi = DpiAware::enter();
    let mut at = POINT::default();
    if unsafe { GetCursorPos(&raw mut at) } == 0 {
        return None;
    }
    let inside = |r: &RECT| (r.left..r.right).contains(&at.x) && (r.top..r.bottom).contains(&at.y);
    monitors().into_iter().find(|(_, r)| inside(r)).map(|(name, r)| logical(name, r))
}

fn logical(name: String, r: RECT) -> (String, [i32; 4], f32) {
    let center = POINT { x: r.left + (r.right - r.left) / 2, y: r.top + (r.bottom - r.top) / 2 };
    let (mut dpi_x, mut dpi_y) = (0, 0);
    // SAFETY: out-pointers are locals; a monitor is found for any point with NEAREST.
    let read = unsafe { GetDpiForMonitor(MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let scale = if read == 0 && dpi_x > 0 { dpi_x as f32 / 96. } else { 1. };
    let rect = [r.left, r.top, r.right - r.left, r.bottom - r.top].map(|v| (v as f32 / scale).round() as i32);
    (name, rect, scale)
}

/// Every monitor's GDI device name and rect.
fn monitors() -> Vec<(String, RECT)> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found as *mut Vec<(String, RECT)>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) } != 0 {
            let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            found.push((String::from_utf16_lossy(&info.szDevice[..len]), info.monitorInfo.rcMonitor));
        }
        1
    }
    let mut monitors: Vec<(String, RECT)> = Vec::new();
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(each), &raw mut monitors as LPARAM) };
    monitors
}

fn frame_rect(window: HWND) -> Option<RECT> {
    let mut frame = RECT::default();
    unsafe {
        // The extended frame bounds leave out the invisible resize border that
        // GetWindowRect counts on Windows 10 and 11.
        let size = size_of::<RECT>() as u32;
        if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut frame).cast(), size) < 0
            && GetWindowRect(window, &mut frame) == 0
        {
            return None;
        }
        // A maximised window reaches past its monitor; keep the part on screen.
        let mut visible = RECT::default();
        (IntersectRect(&mut visible, &frame, &virtual_screen()) != 0).then_some(visible)
    }
}

fn active_window_rect(own: bool) -> Result<RECT, String> {
    let window = capture_target(own).ok_or("no active window")?;
    frame_rect(window).ok_or_else(|| "could not read the active window's frame".into())
}

/// What `pick_top` looks for and finds.
struct Top {
    own: bool,
    found: HWND,
}

/// The foreground window, unless that is the desktop, the taskbar (where a tray-menu
/// pick leaves the focus) or, without `own`, ours; then the topmost real window. EnumWindows walks top
/// to bottom and, unlike a GetWindow loop, survives the z-order changing.
fn capture_target(own: bool) -> Option<HWND> {
    unsafe {
        let foreground = GetForegroundWindow();
        if !foreground.is_null() && !is_shell(foreground) && (own || !is_own(foreground)) {
            return Some(foreground);
        }
        let mut search = Top { own, found: null_mut() };
        EnumWindows(Some(pick_top), &raw mut search as LPARAM);
        (!search.found.is_null()).then_some(search.found)
    }
}

/// The window `capture_target` picks, with its title and its executable's name.
pub fn focused_app(own: bool) -> Option<crate::Focused> {
    let window = capture_target(own)?;
    unsafe {
        let mut title = [0u16; 512];
        let len = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32).max(0) as usize;
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let mut exe = [0u16; 1024];
        let mut size = exe.len() as u32;
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        let named = !handle.is_null() && QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, exe.as_mut_ptr(), &mut size) != 0;
        if !handle.is_null() {
            CloseHandle(handle);
        }
        let exe = PathBuf::from(String::from_utf16_lossy(&exe[..if named { size as usize } else { 0 }]));
        let process = exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Some(crate::Focused { title: String::from_utf16_lossy(&title[..len]), process })
    }
}

fn is_own(window: HWND) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        pid == GetCurrentProcessId()
    }
}

fn is_shell(window: HWND) -> bool {
    unsafe {
        if window == GetShellWindow() {
            return true;
        }
        let mut class = [0u16; 32];
        let len = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..len]);
        matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW")
    }
}

/// Whether `window` is a window a user would call one: shown, not minimised, not a tool
/// window or an owned popup, not cloaked (a suspended UWP app or one on another virtual
/// desktop stays "visible" to Win32), and on a screen (not a helper parked at -32000).
fn is_user_window(window: HWND, own: bool) -> bool {
    unsafe {
        if IsWindowVisible(window) == 0
            || IsIconic(window) != 0
            || !GetWindow(window, GW_OWNER).is_null()
            || is_shell(window)
            || (!own && is_own(window))
            || GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
        {
            return false;
        }
        let mut cloaked = 0u32;
        let size = size_of::<u32>() as u32;
        if DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast::<c_void>(), size) >= 0
            && cloaked != 0
        {
            return false;
        }
        let mut rect = RECT::default();
        GetWindowRect(window, &mut rect) != 0 && IsRectEmpty(&rect) == 0 && !MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_null()
    }
}

unsafe extern "system" fn pick_top(window: HWND, out: LPARAM) -> BOOL {
    unsafe {
        let search = &mut *(out as *mut Top);
        if !is_user_window(window, search.own) {
            return 1;
        }
        search.found = window;
        0
    }
}

/// drawCursor: the pointer as it shows now, its hot spot on its screen position. The
/// two bitmaps GetIconInfo copies out are deleted; the cursor itself is the system's.
unsafe fn draw_cursor(dc: HDC, area: &RECT) {
    unsafe {
        let mut cursor = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        if GetCursorInfo(&mut cursor) == 0 || cursor.flags & CURSOR_SHOWING == 0 || cursor.hCursor.is_null() {
            return;
        }
        let mut icon = ICONINFO::default();
        if GetIconInfo(cursor.hCursor, &mut icon) == 0 {
            return;
        }
        let (x, y) = (cursor.ptScreenPos.x - icon.xHotspot as i32 - area.left, cursor.ptScreenPos.y - icon.yHotspot as i32 - area.top);
        DrawIconEx(dc, x, y, cursor.hCursor, 0, 0, 0, null_mut(), DI_NORMAL);
        for bitmap in [icon.hbmMask, icon.hbmColor] {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
        }
    }
}

/// One BitBlt of a rect of the desktop. CAPTUREBLT takes in layered windows (tooltips,
/// translucent popups) that a plain SRCCOPY skips.
fn grab(area: RECT, cursor: bool) -> Result<Image, String> {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    if w <= 0 || h <= 0 {
        return Err("empty capture area".into());
    }
    let mut raw = vec![0u8; w as usize * h as usize * 4];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down rows, the order Image uses
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let (rows, error) = unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let mut rows = 0;
        if !screen.is_null() && !memory.is_null() && !bitmap.is_null() {
            let old = SelectObject(memory, bitmap);
            let blitted = BitBlt(memory, 0, 0, w, h, screen, area.left, area.top, SRCCOPY | CAPTUREBLT) != 0;
            if blitted && cursor {
                draw_cursor(memory, &area);
            }
            // GetDIBits wants the bitmap out of any DC.
            SelectObject(memory, old);
            if blitted {
                rows = GetDIBits(memory, bitmap, 0, h as u32, raw.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
            }
        }
        let error = GetLastError(); // before the cleanup calls reset it
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        if !memory.is_null() {
            DeleteDC(memory);
        }
        if !screen.is_null() {
            ReleaseDC(null_mut(), screen);
        }
        (rows, error)
    };
    if rows != h {
        return Err(format!("GDI screen grab failed (error {error})"));
    }
    // GDI leaves the fourth byte undefined; the desktop is opaque.
    crate::pixels::pack(raw, w as u32, h as u32, w as usize * 4, true, false, false)
}

/// KWinWindowGeometry_win: the window a recording of "a window" takes the place of. With
/// `of`, the largest normal window those processes own, in front or not (a game's);
/// else the active-window rule above. The window's handle comes first.
pub fn window_area(of: &[u32]) -> Result<(HWND, String, [i32; 4], [i32; 4]), String> {
    struct Search<'a> {
        of: &'a [u32],
        best: HWND,
        area: i64,
    }
    unsafe extern "system" fn consider(window: HWND, search: LPARAM) -> BOOL {
        unsafe {
            let search = &mut *(search as *mut Search);
            if IsWindowVisible(window) == 0
                || IsIconic(window) != 0
                || !GetWindow(window, GW_OWNER).is_null()
                || GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
                || cloaked(window)
            {
                return 1;
            }
            let (mut pid, mut r) = (0, RECT::default());
            GetWindowThreadProcessId(window, &mut pid);
            if !search.of.contains(&pid) || GetWindowRect(window, &mut r) == 0 {
                return 1;
            }
            let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
            if area > search.area {
                (search.best, search.area) = (window, area);
            }
            1
        }
    }
    let _dpi = DpiAware::enter();
    let window = if of.is_empty() {
        capture_target(false).ok_or("no active window")?
    } else {
        let mut search = Search { of, best: null_mut(), area: 0 };
        unsafe { EnumWindows(Some(consider), &raw mut search as LPARAM) };
        Some(search.best).filter(|w| !w.is_null()).ok_or("no window of the game yet")?
    };
    let mut r = RECT::default();
    unsafe {
        if IsIconic(window) != 0 || cloaked(window) {
            return Err("active window is not on screen".into());
        }
        let size = size_of::<RECT>() as u32;
        if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut r).cast(), size) < 0 && GetWindowRect(window, &mut r) == 0 {
            return Err("could not read the active window's frame".into());
        }
    }
    let monitors = monitors();
    let rects: Vec<_> = monitors.iter().map(|(_, m)| [m.left, m.top, m.right - m.left, m.bottom - m.top]).collect();
    let (at, part) = crate::window_crop([r.left, r.top, r.right - r.left, r.bottom - r.top], &rects).ok_or("active window is off screen")?;
    Ok((window, monitors[at].0.clone(), rects[at], part))
}

/// A suspended UWP app or a window on another virtual desktop, which Win32 still reports as visible.
fn cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast::<c_void>(), size_of::<u32>() as u32) >= 0 && cloaked != 0 }
}
