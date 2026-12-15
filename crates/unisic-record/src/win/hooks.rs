//! Pointer buttons and keys of the whole desktop, for the click ripples and the keystroke
//! badge, after ClickCapture_win.cpp and KeyCapture_win.cpp: low-level hooks on a thread
//! of their own. The procedures always pass the event on, so this watches input and takes
//! none of it. The original has a thread for each hook; one thread pumps both here.

use crate::{InputEvent as Event, overlay::now_ns, win::Held};
use std::{
    cell::RefCell,
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread,
};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HINSTANCE, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM},
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{CreateEventW, GetCurrentThread, INFINITE, SetEvent, SetThreadPriority, THREAD_PRIORITY_HIGHEST},
    },
    UI::{
        Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC_EX, MapVirtualKeyW},
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
            PM_REMOVE, PeekMessageW, QS_ALLINPUT, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
            WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
        },
    },
};

/// Events waiting for the recorder, which takes them every frame. A full queue drops the
/// newest: the hook must return at once, every click and key on the desktop waits for it.
const QUEUE: usize = 1024;

thread_local! {
    /// The hook thread's way out, and the keys it saw go down.
    static SINK: RefCell<Option<(SyncSender<Event>, Held)>> = const { RefCell::new(None) };
}

pub struct Capture {
    events: Receiver<Event>,
    /// The manual-reset event that ends the thread's message wait.
    stop: isize,
    thread: Option<thread::JoinHandle<()>>,
}

impl Capture {
    /// None when the stop event or the thread cannot be made.
    pub(crate) fn start() -> Option<Self> {
        // SAFETY: no pointers are passed; the handle is closed in drop or right below.
        let stop = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        let (tx, events) = sync_channel(QUEUE);
        let raw = stop.0 as isize;
        match thread::Builder::new().name("unisic-input".into()).spawn(move || watch(raw, tx)) {
            Ok(thread) => Some(Self { events, stop: raw, thread: Some(thread) }),
            Err(_) => {
                // SAFETY: the handle is ours and nothing else holds it.
                let _ = unsafe { CloseHandle(stop) };
                None
            }
        }
    }

    /// What happened since the last call.
    pub(crate) fn take(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let stop = HANDLE(self.stop as *mut _);
        // SAFETY: the event lives until CloseHandle below, after the thread that waits on it ended.
        unsafe {
            let _ = SetEvent(stop);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            let _ = CloseHandle(stop);
        }
    }
}

fn send(event: Event) {
    SINK.with_borrow(|sink| {
        if let Some((tx, _)) = sink {
            let _ = tx.try_send(event);
        }
    });
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let pressed = match wparam.0 as u32 {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => Some(true),
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => Some(false),
            _ => None,
        };
        if let Some(pressed) = pressed {
            send(Event::Button { pressed, t_ns: now_ns() });
        }
    }
    // SAFETY: the arguments are the hook's own.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: with HC_ACTION a keyboard hook's lparam points at a KBDLLHOOKSTRUCT.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let pressed = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // SAFETY: MapVirtualKeyW takes plain numbers.
        let layout = |vk| unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) };
        let code = crate::win::evdev_key(key.vkCode, key.scanCode, key.flags.contains(LLKHF_EXTENDED), layout);
        let fresh = SINK.with_borrow_mut(|sink| sink.as_mut().is_some_and(|(_, held)| held.changed(code, pressed)));
        if fresh {
            send(Event::Key { code, pressed, t_ns: now_ns() });
        }
    }
    // SAFETY: the arguments are the hook's own.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Installs both hooks, pumps their messages until `stop` is set, and removes them.
fn watch(stop: isize, tx: SyncSender<Event>) {
    let stop = HANDLE(stop as *mut _);
    SINK.set(Some((tx, Held::default())));
    // SAFETY: the procedures are plain functions that live as long as the program; every
    // hook made here is removed before the thread ends.
    unsafe {
        // Every click and key on the desktop waits for these hooks to return.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let module = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
        let hooks = [SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0).ok(), SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module, 0).ok()];
        while hooks.iter().any(Option::is_some) {
            // Anything but "a message waits" is the stop event or a failed wait: leave, never spin.
            if MsgWaitForMultipleObjectsEx(Some(&[stop]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE).0 != WAIT_OBJECT_0.0 + 1 {
                break;
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        for hook in hooks.into_iter().flatten() {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
    SINK.set(None);
}
