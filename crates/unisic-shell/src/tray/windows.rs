// The notification area icon: Shell_NotifyIconW from a thread of its own with a hidden
// window, and a native pop-up menu built from `layout` each time it opens.

use super::{Dynamic, Item, chosen, draw, layout, picked, with_update};
use crate::{Action, Event, send};
use std::{cell::RefCell, collections::HashMap, ptr::null, ptr::null_mut, sync::mpsc};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLOR_MENUTEXT, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetSysColor, HBITMAP},
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW},
    UI::{
        Shell::{NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW},
        WindowsAndMessaging::{
            AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos,
            GetMenuItemCount, GetMessageW, GetSystemMetrics, HICON, HMENU, MENUITEMINFOW, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MIIM_BITMAP,
            PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SendMessageW, SetForegroundWindow, SetMenuItemInfoW,
            TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, UnregisterClassW, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP,
            WM_NULL, WM_RBUTTONUP, WM_SETTINGCHANGE, WNDCLASSW, WS_POPUP,
        },
    },
};

/// The icon's mouse and keyboard messages, the kind in lparam.
const CALLBACK: u32 = WM_APP;
/// A `Change` from the app thread, sent, so its pointer in lparam lives through the call.
const CHANGE: u32 = WM_APP + 1;

enum Change {
    Hidden(Vec<Action>),
    Now(Dynamic),
    Update(Option<String>),
    Icon(String, bool),
    /// QSystemTrayIcon::showMessage: title, text, the warning icon in place of the information
    /// one, and whether a click restarts into the installed update.
    Message(String, String, bool, bool),
}

struct State {
    hidden: Vec<Action>,
    supported: &'static [Action],
    now: Dynamic,
    /// The update entry's label, while there is one.
    update: Option<String>,
    path: String,
    dark: bool,
    icon: HICON,
    /// False until Explorer took the icon, and again after Explorer restarted.
    added: bool,
    /// Explorer's broadcast that a new taskbar is there to add the icon to.
    taskbar_created: u32,
    /// The menu glyphs for one ink and size, at most one per icon name in MENU.
    glyphs: Option<(u32, i32, HashMap<&'static str, usize>)>,
    /// The last balloon asked to restart into the installed update.
    asks: bool,
}

thread_local!(static STATE: RefCell<Option<State>> = const { RefCell::new(None) });

pub struct Tray {
    window: usize,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Runs `with` on the tray's state. None when there is none, or when a message came in
/// while another one holds it (Explorer answering Shell_NotifyIconW): a panic may not
/// cross the window procedure.
// ponytail: such a message is dropped; queue it if a missed TaskbarCreated ever shows.
fn state<R>(with: impl FnOnce(&mut Option<State>) -> Option<R>) -> Option<R> {
    STATE.with(|state| state.try_borrow_mut().ok().and_then(|mut state| with(&mut state)))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn small_icon() -> i32 {
    unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 256)
}

/// trayIcon or trayIconBadged at the notification area's size; null when it cannot be drawn.
fn icon(state: &State) -> HICON {
    let side = small_icon();
    let Some((_, _, argb)) = draw::icons(&state.path, state.dark, state.now.badged(), cfg!(debug_assertions), &[side as u32]).pop() else { return null_mut() };
    let colour = draw::bgra(&argb);
    // The alpha channel is the shape: the 1 bit mask, its rows padded to 16 bits, stays clear.
    let mask = vec![0u8; (side as usize).div_ceil(16) * 2 * side as usize];
    unsafe { CreateIcon(GetModuleHandleW(null()), side, side, 1, 32, mask.as_ptr(), colour.as_ptr()) }
}

fn data(window: HWND, state: &State) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CALLBACK,
        hIcon: state.icon,
        ..Default::default()
    };
    // setToolTip(applicationDisplayName()), the name the Linux item carries.
    for (to, from) in data.szTip.iter_mut().zip("Unisic (gpui)".encode_utf16()) {
        *to = from;
    }
    data
}

/// Adds the icon, or shows it again with the picture `state` asks for now. The picture
/// it replaces is destroyed once Explorer has the new one.
fn show(window: HWND, state: &mut State) {
    let new = icon(state);
    let old = std::mem::replace(&mut state.icon, new);
    let data = data(window, state);
    unsafe {
        if Shell_NotifyIconW(if state.added { NIM_MODIFY } else { NIM_ADD }, &data) != 0 && !state.added {
            state.added = true;
            send(Event::Tray(true));
        }
        if !old.is_null() {
            DestroyIcon(old);
        }
    }
}

/// trayMenuIcon: the entry's glyph in the menu text's colour, a 32 bit bitmap with
/// premultiplied alpha, which is what a menu item draws blended.
fn glyph(name: &'static str, ink: u32, side: i32, options: &resvg::usvg::Options) -> Option<usize> {
    let rgba = draw::glyph(name, [ink as u8, (ink >> 8) as u8, (ink >> 16) as u8], side as u32, options)?;
    let pixels = draw::premultiplied(&rgba);
    let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..Default::default() };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let mut bits = null_mut();
    unsafe {
        let bitmap = CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
        Some(bitmap as usize)
    }
}

fn drop_glyphs(state: &mut State) {
    for (_, bitmap) in state.glyphs.take().map(|g| g.2).unwrap_or_default() {
        unsafe { DeleteObject(bitmap as HBITMAP) };
    }
}

/// Pop-up menus dark or light with the scheme, through uxtheme's unnamed exports that
/// Explorer and Notepad use: SetPreferredAppMode (135; ForceDark 2, ForceLight 3) and
/// FlushMenuThemes (136), from Windows 10 1903. Older or missing ones leave the menu light.
/// The taskbar's scheme, which the notification area's icon and menu follow as Windows'
/// own do: Windows 10 ships a dark taskbar with light apps.
fn taskbar_dark() -> bool {
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_u32("SystemUsesLightTheme"))
        .is_ok_and(|light| light == 0)
}

/// Whether the NUL-terminated `text`, which may be null, is `name`.
unsafe fn names(text: *const u16, name: &str) -> bool {
    !text.is_null() && name.encode_utf16().chain([0]).enumerate().all(|(i, c)| unsafe { *text.add(i) } == c)
}

fn menu_scheme(dark: bool) {
    type Mode = unsafe extern "system" fn(i32) -> i32;
    type Flush = unsafe extern "system" fn();
    static UXTHEME: std::sync::OnceLock<Option<(Mode, Flush)>> = std::sync::OnceLock::new();
    let calls = UXTHEME.get_or_init(|| unsafe {
        let lib = LoadLibraryW(wide("uxtheme.dll").as_ptr());
        if lib.is_null() {
            return None;
        }
        // SAFETY: the ordinals have had these signatures since build 18362.
        let mode = GetProcAddress(lib, 135 as *const u8)?;
        let flush = GetProcAddress(lib, 136 as *const u8)?;
        Some((std::mem::transmute::<_, Mode>(mode), std::mem::transmute::<_, Flush>(flush)))
    });
    if let Some((mode, flush)) = calls {
        unsafe {
            mode(if dark { 2 } else { 3 });
            flush();
        }
    }
}

/// Draws the glyphs again when the menu colour or the icon size changed since they
/// were drawn; the system fonts are read then, for the GIF label. A dark menu writes
/// white text whatever COLOR_MENUTEXT says.
fn glyphs(state: &mut State) -> &HashMap<&'static str, usize> {
    let ink = if state.dark { 0x00FF_FFFF } else { unsafe { GetSysColor(COLOR_MENUTEXT) } };
    let side = small_icon();
    if state.glyphs.as_ref().is_none_or(|g| (g.0, g.1) != (ink, side)) {
        drop_glyphs(state);
        let options = draw::fonts();
        let mut drawn = HashMap::new();
        for &(name, ..) in super::MENU {
            if !drawn.contains_key(name)
                && let Some(bitmap) = glyph(name, ink, side, &options)
            {
                drawn.insert(name, bitmap);
            }
        }
        state.glyphs = Some((ink, side, drawn));
    }
    &state.glyphs.get_or_insert_with(|| (ink, side, HashMap::new())).2
}

/// Appends `rows` to `menu`. A submenu belongs to its parent once appended, so
/// DestroyMenu on the top one frees them all.
unsafe fn fill(menu: HMENU, rows: &[Item], glyphs: &HashMap<&'static str, usize>) {
    for row in rows {
        unsafe {
            if row.id == 0 {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                continue;
            }
            let label = wide(&super::shown(&row.label).replace('&', "&&"));
            let flags = if row.enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
            let added = if row.children.is_empty() {
                AppendMenuW(menu, flags, row.id as usize, label.as_ptr())
            } else {
                let sub = CreatePopupMenu();
                fill(sub, &row.children, glyphs);
                let added = AppendMenuW(menu, flags | MF_POPUP, sub as usize, label.as_ptr());
                if added == 0 {
                    DestroyMenu(sub);
                }
                added
            };
            if let Some(bitmap) = glyphs.get(row.icon).filter(|_| added != 0) {
                let info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_BITMAP, hbmpItem: *bitmap as HBITMAP, ..Default::default() };
                SetMenuItemInfoW(menu, (GetMenuItemCount(menu) - 1) as u32, 1, &info);
            }
        }
    }
}

/// The context menu at the pointer. The state is not borrowed while the menu is open:
/// its loop delivers the app thread's changes to `proc` meanwhile.
fn menu(window: HWND) {
    let built = state(|state| {
        let state = state.as_mut()?;
        let rows = with_update(layout(&state.hidden, state.supported, &state.now), state.update.as_deref());
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return None;
        }
        let screens = state.now.screens.clone();
        menu_scheme(state.dark);
        unsafe { fill(menu, &rows, glyphs(state)) };
        Some((menu, rows, screens))
    });
    let Some((menu, rows, screens)) = built else { return };
    unsafe {
        let mut at = POINT::default();
        GetCursorPos(&mut at);
        // Without the foreground the menu stays open after a click elsewhere, and the
        // empty message afterwards is the documented other half of that.
        SetForegroundWindow(window);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, 0, window, null());
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        if let Some(item) = picked(&rows, id) {
            chosen(item, &screens);
        }
    }
}

unsafe extern "system" fn proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        // QSystemTrayIcon::Trigger is the left click; the menu is the right one or the menu key.
        CALLBACK => match lparam as u32 {
            WM_LBUTTONUP => send(Event::Action(Action::Show)),
            WM_RBUTTONUP | WM_CONTEXTMENU => menu(window),
            // QSystemTrayIcon::messageClicked brings the window up.
            NIN_BALLOONUSERCLICK => {
                let restart = state(|state| state.as_ref().map(|s| s.asks)).unwrap_or(false);
                send(if restart { Event::Update } else { Event::Action(Action::Show) });
            }
            _ => {}
        },
        CHANGE => {
            state(|state| {
                let state = state.as_mut()?;
                let look = (state.path.clone(), state.dark, state.now.badged());
                // SAFETY: `Tray::change` sends a reference that outlives the call.
                match unsafe { &*(lparam as *const Change) } {
                    Change::Hidden(hidden) => state.hidden = hidden.clone(),
                    Change::Now(now) => state.now = now.clone(),
                    Change::Update(label) => state.update = label.clone(),
                    Change::Icon(path, dark) => (state.path, state.dark) = (path.clone(), *dark),
                    Change::Message(title, text, warning, restart) => {
                        state.asks = *restart;
                        let mut data = data(window, state);
                        data.uFlags |= NIF_INFO;
                        data.dwInfoFlags = if *warning { NIIF_WARNING } else { NIIF_INFO };
                        // Cut to the fields, which keep their closing NUL.
                        for (field, from) in [(&mut data.szInfoTitle[..63], title), (&mut data.szInfo[..255], text)] {
                            field.iter_mut().zip(from.encode_utf16()).for_each(|(to, from)| *to = from);
                        }
                        if state.added {
                            unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
                        }
                    }
                }
                if look != (state.path.clone(), state.dark, state.now.badged()) {
                    show(window, state);
                }
                Some(())
            });
        }
        // Sent to every top-level window when Personalize, Colors changes.
        WM_SETTINGCHANGE if unsafe { names(lparam as *const u16, "ImmersiveColorSet") } => {
            send(Event::Scheme(taskbar_dark()));
        }
        WM_DESTROY => {
            if let Some(mut state) = state(Option::take) {
                unsafe {
                    if state.added {
                        Shell_NotifyIconW(NIM_DELETE, &data(window, &state));
                    }
                    if !state.icon.is_null() {
                        DestroyIcon(state.icon);
                    }
                }
                drop_glyphs(&mut state);
            }
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            let restarted = state(|state| {
                let state = state.as_mut().filter(|s| s.taskbar_created != 0 && s.taskbar_created == message)?;
                state.added = false;
                show(window, state);
                Some(())
            });
            if restarted.is_none() {
                return unsafe { DefWindowProcW(window, message, wparam, lparam) };
            }
        }
    }
    0
}

fn run(hidden: Vec<Action>, supported: &'static [Action], ready: mpsc::Sender<Option<usize>>) {
    let mut state =
        State { hidden, supported, now: Dynamic::default(), update: None, path: String::new(), dark: true, icon: null_mut(), added: false, taskbar_created: 0, glyphs: None, asks: false };
    unsafe {
        let (instance, class) = (GetModuleHandleW(null()), wide("UnisicGpuiTray"));
        let registered = RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: class.as_ptr(), ..Default::default() });
        // Never shown, and not message-only: that kind does not hear TaskbarCreated.
        let window = CreateWindowExW(0, class.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), instance, null());
        if !window.is_null() {
            state.taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            show(window, &mut state);
            STATE.set(Some(state));
            send(Event::Scheme(taskbar_dark()));
        }
        let _ = ready.send((!window.is_null()).then_some(window as usize));
        let mut message = std::mem::zeroed();
        while !window.is_null() && GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
        if registered != 0 {
            UnregisterClassW(class.as_ptr(), instance);
        }
    }
}

impl Tray {
    /// None when the hidden window cannot be made. An icon Explorer does not take now
    /// (it is not running yet) is added when it announces its taskbar.
    pub(crate) fn start(hidden: &[Action], supported: &'static [Action]) -> Option<Self> {
        let (ready, window) = mpsc::channel();
        let hidden = hidden.to_vec();
        let thread = std::thread::spawn(move || run(hidden, supported, ready));
        let window = window.recv().ok().flatten()?;
        Some(Self { window, thread: Some(thread) })
    }

    fn change(&self, change: Change) {
        unsafe { SendMessageW(self.window as HWND, CHANGE, 0, &change as *const Change as LPARAM) };
    }

    pub(crate) fn set_hidden(&self, hidden: &[Action]) {
        self.change(Change::Hidden(hidden.to_vec()));
    }

    pub(crate) fn set_dynamic(&self, now: Dynamic) {
        self.change(Change::Now(now));
    }

    pub(crate) fn set_update(&self, label: Option<String>) {
        self.change(Change::Update(label));
    }

    pub(crate) fn message(&self, title: &str, text: &str, warning: bool, restart: bool) {
        self.change(Change::Message(title.into(), text.into(), warning, restart));
    }

    // The menu is built each time it opens, in the language of that moment.
    pub(crate) fn relabel(&self) {}

    pub(crate) fn set_icon(&self, path: &str, dark: bool) {
        self.change(Change::Icon(path.into(), dark));
    }
}

/// Closes the hidden window and waits for its thread: the icon leaves the notification
/// area, and the icon, the glyph bitmaps and the window class are freed there.
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe { SendMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
