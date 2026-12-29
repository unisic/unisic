// Game controllers: a button on a pad, or several held together, runs any action a hotkey
// can, so a clip can be saved without leaving the game. The port's own; the original reads
// no controller.
//
// Linux reads the evdev devices of the pads, opened plainly and never grabbed, like the
// recording's input capture: the game keeps every press. One thread blocks in poll on the
// pads, an inotify watch on /dev/input (a pad plugged in, or its access granted) and an
// eventfd that stops it. The kernel is asked to keep stick motion and scan codes from us,
// so the thread wakes for buttons and the d-pad only. Windows has no event to wait on:
// one thread asks XInput for the pads' buttons 30 times a second while a pad is there,
// and every 2 seconds for one plugged in. XInput leaves the PlayStation pads out, so the
// same thread takes theirs from their HID reports. macOS reads no controller here.
//
// The same reader fires the mouse shortcuts (mouse.rs), and touches a mouse only while one
// is bound. Linux then opens the mice and the keyboards, with every key masked in the
// kernel: the thread wakes for the three buttons alone and asks which modifiers are down
// when one is pressed. Windows is asked for the buttons 60 times a second, which delays no
// click as a mouse hook would. macOS reports the presses itself (NSEvent monitors).
//
// The buttons are recorded by the hotkey recorder (hotkeys::record), which takes what
// comes first: a key chord or a pad's buttons.
#![cfg_attr(target_os = "macos", allow(dead_code))]

use crate::Action;
use gpui::{App, Modifiers};
use std::{
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use unisic_i18n::{arg, tr};
use unisic_kit::settings;

/// Controllers are read here; mouse buttons are on every system.
pub const SUPPORTED: bool = cfg!(any(target_os = "linux", windows));

// InputPermission::fixHint.
pub const INPUT_FIX: &str = "sudo usermod -aG input $USER";

/// The hotkey recorder listens: the buttons pressed are its chord and run nothing.
pub(crate) static LISTENING: AtomicBool = AtomicBool::new(false);

/// The setting that holds `action`'s pad chords, "gamepadRegion" beside its "hotkeyRegion";
/// None for an action without a hotkey row.
pub fn setting(action: Action) -> Option<&'static str> {
    let name = action.setting()?.strip_prefix("hotkey");
    unisic_settings::DEFS.iter().map(|d| d.name).find(|n| name.is_some() && n.strip_prefix("gamepad") == name)
}

const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const EV_MSC: u16 = 4;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;
const BTN_SOUTH: u16 = 0x130;
const BTN_DPAD_UP: u16 = 0x220;
const BTN_DPAD_DOWN: u16 = 0x221;
const BTN_DPAD_LEFT: u16 = 0x222;
const BTN_DPAD_RIGHT: u16 = 0x223;
const BTN_TL2: u16 = 0x138;
const BTN_TR2: u16 = 0x139;
const ABS_Z: u16 = 2;
const ABS_RX: u16 = 3;
const ABS_RY: u16 = 4;
const ABS_RZ: u16 = 5;
const ABS_GAS: u16 = 9;
const ABS_BRAKE: u16 = 10;
const KEY_LEFTCTRL: u16 = 29;
const BTN_MIDDLE: u16 = 0x112;
const BTN_SIDE: u16 = 0x113;
const BTN_BACK: u16 = 0x116;
/// The bytes that hold a bit for every key code, up to KEY_MAX (0x2ff).
const KEYS: usize = 96;
/// struct input_event on a 64-bit kernel: a timeval, type, code, value.
const RECORD: usize = 24;

/// The buttons a chord can hold, in the order it is written, by their evdev code. The
/// names are the Xbox layout's: Home is the Xbox, PS or Home button, Select and Start the
/// two small ones (View and Menu, Create and Options), Share the Xbox Series one. Windows
/// names a PlayStation pad's face buttons by their place (Square is X, Triangle Y); Linux
/// has the two the other way around, since hid-playstation gives Triangle xpad's code for X.
const BUTTONS: [(&str, u16); 18] = [
    ("Home", 0x13c),
    ("Select", 0x13a),
    ("Start", 0x13b),
    ("Share", 167),
    ("LB", 0x136),
    ("RB", 0x137),
    ("LT", BTN_TL2),
    ("RT", BTN_TR2),
    ("A", BTN_SOUTH),
    ("B", 0x131),
    ("X", 0x133),
    ("Y", 0x134),
    ("L3", 0x13d),
    ("R3", 0x13e),
    ("Up", BTN_DPAD_UP),
    ("Down", BTN_DPAD_DOWN),
    ("Left", BTN_DPAD_LEFT),
    ("Right", BTN_DPAD_RIGHT),
];

fn bit(code: u16) -> Option<u32> {
    BUTTONS.iter().position(|b| b.1 == code).map(|i| 1 << i)
}

/// "Home+RB" as a set of buttons; None for an unknown name.
fn parse_chord(text: &str) -> Option<u32> {
    text.split('+').try_fold(0, |chord, name| Some(chord | 1 << BUTTONS.iter().position(|b| b.0 == name.trim())?))
}

fn chord_text(chord: u32) -> String {
    BUTTONS.iter().enumerate().filter(|(i, _)| chord >> i & 1 == 1).map(|(_, b)| b.0).collect::<Vec<_>>().join("+")
}

/// Every action's chords in the settings, the ones that do not parse left out.
fn chords(cx: &App) -> Vec<(Action, u32)> {
    let list = |action| setting(action).map(|name| settings::text(cx, name)).unwrap_or_default();
    Action::HOTKEYS.iter().flat_map(|&action| list(action).split(", ").filter_map(parse_chord).map(move |c| (action, c)).collect::<Vec<_>>()).collect()
}

/// Another action's chord that `chord` would run too, or that would run `chord`'s: the
/// same buttons, or one inside the other.
fn overlap(chords: &[(Action, u32)], action: Action, chord: u32) -> Option<(Action, u32)> {
    chords.iter().copied().find(|&(a, c)| a != action && (c & chord == c || c & chord == chord))
}

/// One input_event as the buttons it touches and which of those are now down; None for
/// what no chord holds and for key repeats. A hat d-pad moves two buttons at once.
/// `triggers` are the pad's analog ones, which press and let go at a level.
fn decode(record: &[u8], triggers: &mut [Trigger]) -> Option<(u32, u32)> {
    let kind = u16::from_ne_bytes([record[16], record[17]]);
    let code = u16::from_ne_bytes([record[18], record[19]]);
    let value = i32::from_ne_bytes(record[20..24].try_into().ok()?);
    let hat = |less, more| {
        let (less, more) = (bit(less)?, bit(more)?);
        Some((less | more, if value < 0 { less } else if value > 0 { more } else { 0 }))
    };
    match (kind, code) {
        (EV_KEY, _) if value != 2 => bit(code).map(|b| (b, if value == 1 { b } else { 0 })),
        (EV_ABS, ABS_HAT0X) => hat(BTN_DPAD_LEFT, BTN_DPAD_RIGHT),
        (EV_ABS, ABS_HAT0Y) => hat(BTN_DPAD_UP, BTN_DPAD_DOWN),
        (EV_ABS, _) => triggers.iter_mut().find(|t| t.axis == code)?.moved(value),
        _ => None,
    }
}

/// A trigger the kernel reports as an axis only, as xpad does for the Xbox pads.
#[derive(Debug, PartialEq)]
struct Trigger {
    axis: u16,
    button: u32,
    /// Pressed from the first level on, let go of below the second: a finger resting at one
    /// level would press it over and over.
    press: i32,
    release: i32,
    down: bool,
}

impl Trigger {
    /// None for a range that cannot be a trigger's: one at rest is at its minimum, 0.
    fn new(axis: u16, button: u16, min: i32, max: i32) -> Option<Self> {
        // XINPUT_GAMEPAD_TRIGGER_THRESHOLD, 30 of 255, as on Windows.
        let level = |of: i64| (i64::from(max) * of / 255) as i32;
        (min == 0 && max >= 255).then_some(Self { axis, button: bit(button)?, press: level(30), release: level(20), down: false })
    }

    fn moved(&mut self, value: i32) -> Option<(u32, u32)> {
        let down = value >= if self.down { self.release } else { self.press };
        (down != std::mem::replace(&mut self.down, down)).then_some((self.button, if down { self.button } else { 0 }))
    }
}

/// The axes that are a pad's LT and RT, by what else it has; None when the triggers are
/// buttons too. Z and RZ are the right stick on a pad without RX and RY.
fn trigger_axes(has_key: impl Fn(u16) -> bool, has_axis: impl Fn(u16) -> bool) -> Option<[u16; 2]> {
    if has_axis(ABS_GAS) && has_axis(ABS_BRAKE) {
        return Some([ABS_BRAKE, ABS_GAS]);
    }
    let buttons = has_key(BTN_TL2) || has_key(BTN_TR2);
    (!buttons && [ABS_Z, ABS_RZ, ABS_RX, ABS_RY].into_iter().all(has_axis)).then_some([ABS_Z, ABS_RZ])
}

/// The mouse button an input_event presses, in gpui's reading of the side buttons.
fn mouse_button(record: &[u8]) -> Option<&'static str> {
    let word = |at: usize| u16::from_ne_bytes([record[at], record[at + 1]]);
    if (word(16), i32::from_ne_bytes(record[20..24].try_into().ok()?)) != (EV_KEY, 1) {
        return None;
    }
    match word(18) {
        BTN_MIDDLE => Some(crate::mouse::MIDDLE),
        BTN_SIDE | BTN_BACK => Some(crate::mouse::BACK),
        // BTN_EXTRA and BTN_FORWARD.
        0x114 | 0x115 => Some(crate::mouse::FORWARD),
        _ => None,
    }
}

/// The modifiers in a bitmap of the keys that are down.
fn modifiers(down: &[u8; KEYS]) -> Modifiers {
    let held = |left: usize, right: usize| [left, right].iter().any(|key| down[key / 8] >> (key % 8) & 1 == 1);
    Modifiers { control: held(29, 97), shift: held(42, 54), alt: held(56, 100), platform: held(125, 126), function: false }
}

/// The first chord that the button just pressed completes; more buttons may be held.
fn fire(chords: &[(Action, u32)], held: u32, pressed: u32) -> Option<Action> {
    chords.iter().find(|(_, c)| c & pressed != 0 && c & held == *c).map(|(action, _)| *action)
}

/// While listening: the most buttons held together, taken when the first of them is let
/// go. None for one that was down before the listening began.
fn take(peak: &mut u32, before: u32, held: u32) -> Option<u32> {
    *peak |= held;
    if before & !held == 0 {
        return None;
    }
    Some(std::mem::take(peak)).filter(|&chord| chord != 0)
}

/// Two devices that report one pad (Steam's virtual pad over the real one) press
/// the same chord at once: the second press is not a second clip.
const ECHO: Duration = Duration::from_millis(300);

/// What the buttons of a pad going from `before` to `held` do: a chord heard by a
/// listening row, or an action fired. Shared by the readers of both systems.
#[derive(Default)]
struct Chorder {
    peak: u32,
}

impl Chorder {
    fn changed(&mut self, before: u32, held: u32, wish: &Mutex<Wish>) {
        if LISTENING.load(Ordering::Relaxed) {
            let heard = take(&mut self.peak, before, held);
            if heard.is_some() {
                LISTENING.store(false, Ordering::Relaxed);
            }
            // Never both: "nothing held" ends a recorder whose window the Home button took away.
            crate::send(crate::Event::Pad(heard.map_or_else(|| Update::Held(chord_text(held)), |chord| Update::Recorded(chord_text(chord)))));
            return;
        }
        self.peak = 0;
        let mut wish = lock(wish);
        if let Some(action) = fire(&wish.chords, held, held & !before) {
            wish.run(action);
        }
    }
}

/// A mouse button went down with these modifiers. Unlike a controller's, the chord has to
/// be exactly this: Ctrl+Back is not Back. A recorder takes the press from its window.
fn clicked(button: &str, modifiers: &Modifiers, wish: &Mutex<Wish>) {
    if LISTENING.load(Ordering::Relaxed) {
        return;
    }
    let chord = crate::mouse::chord(modifiers, button);
    let mut wish = lock(wish);
    if let Some(action) = wish.mouse.iter().find(|(_, c)| *c == chord).map(|(action, _)| *action) {
        wish.run(action);
    }
}

/// Whether a device's key bitmap from sysfs (`capabilities/key`: hex words, the highest
/// first, as wide as the kernel's long) has `code`. A pad has the south face button.
fn has_key(caps: &str, code: u16) -> bool {
    let width = usize::BITS as usize;
    let word = caps.split_whitespace().rev().nth(code as usize / width);
    word.and_then(|w| usize::from_str_radix(w, 16).ok()).is_some_and(|w| w >> (code as usize % width) & 1 == 1)
}

#[derive(Debug)]
pub enum Update {
    /// The pads read now and the ones this account cannot open, by name; the mice only
    /// when a shortcut needs one and none can be opened.
    Status { connected: Vec<String>, blocked: Vec<String>, blocked_mice: Vec<String> },
    /// The listening recorder's buttons held so far, "Home+RB".
    Held(String),
    Recorded(String),
}

/// What the reader acts on, changed from the app thread.
#[derive(Default)]
struct Wish {
    chords: Vec<(Action, u32)>,
    mouse: Vec<(Action, String)>,
    last: Option<(Action, Instant)>,
}

impl Wish {
    fn run(&mut self, action: Action) {
        let now = Instant::now();
        if self.last.is_some_and(|(a, at)| a == action && now.duration_since(at) < ECHO) {
            return;
        }
        self.last = Some((action, now));
        crate::send(crate::Event::Run(crate::instance::Run::hotkey(action)));
    }
}

fn lock(wish: &Mutex<Wish>) -> MutexGuard<'_, Wish> {
    wish.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub struct Gamepad {
    reader: Option<reader::Reader>,
    connected: Vec<String>,
    blocked: Vec<String>,
    blocked_mice: Vec<String>,
}

impl Gamepad {
    /// The devices this account cannot open, by name: the pads while there is none it can,
    /// and the mice while a shortcut needs one.
    pub fn blocked(&self) -> Option<String> {
        let pads = if self.connected.is_empty() { &self.blocked[..] } else { &[] };
        let names: Vec<_> = pads.iter().chain(&self.blocked_mice).map(String::as_str).collect();
        (!names.is_empty()).then(|| names.join(", "))
    }
}

/// `action`'s controller and mouse chords, "Home+RB, Ctrl+MouseBack"; the ones this system
/// has a reader for.
pub fn binding(action: Action, cx: &App) -> String {
    let list = setting(action).map(|name| settings::text(cx, name)).unwrap_or_default();
    readable(&list, SUPPORTED)
}

fn readable(list: &str, pads: bool) -> String {
    list.split(", ").filter(|c| pads || crate::mouse::is_chord(c)).collect::<Vec<_>>().join(", ")
}

/// The settings changed: the reader starts or takes the new chords.
pub(crate) fn sync(cx: &mut App) {
    let (chords, mouse) = (chords(cx), crate::mouse::chords(cx));
    let pad = &mut cx.global_mut::<crate::Shell>().gamepad;
    if pad.reader.is_none() {
        pad.reader = reader::Reader::start();
    }
    let Some(reader) = &mut pad.reader else { return };
    {
        let mut wish = reader.wish();
        (wish.chords, wish.mouse) = (chords, mouse);
    }
    reader.wake();
}

pub(crate) fn applied(update: Update, cx: &mut App) {
    match update {
        Update::Status { connected, blocked, blocked_mice } => {
            let pad = &mut cx.global_mut::<crate::Shell>().gamepad;
            (pad.connected, pad.blocked, pad.blocked_mice) = (connected, blocked, blocked_mice);
        }
        Update::Held(held) => crate::hotkeys::pad_held(held, cx),
        Update::Recorded(chord) => {
            let Some(action) = crate::hotkeys::recorded_elsewhere(cx) else { return };
            let Some(buttons) = parse_chord(&chord) else { return };
            if let Some((other, taken)) = overlap(&chords(cx), action, buttons) {
                let text = tr("%1 overlaps with %2, the buttons of “%3”. Pick other ones.");
                crate::toast(arg(text, &[&chord, &chord_text(taken), &other.label()]), cx);
                return;
            }
            add(action, &chord, cx);
        }
    }
}

/// `chord` joins `action`'s row, unless it is there already or the row is full. The press
/// it was recorded from is not its first use: the reader may see it only after this.
pub(crate) fn add(action: Action, chord: &str, cx: &mut App) {
    if let Some(reader) = &cx.global::<crate::Shell>().gamepad.reader {
        reader.wish().last = Some((action, Instant::now()));
    }
    if let Some(name) = setting(action)
        && let Some(list) = crate::hotkeys::with_added(&settings::text(cx, name), chord)
    {
        settings::set(cx, name, list);
    }
}

/// Takes `chord` out of `action`'s row.
pub(crate) fn remove(action: Action, chord: &str, cx: &mut App) {
    if let Some(name) = setting(action) {
        let list = settings::text(cx, name);
        settings::set(cx, name, list.split(", ").filter(|c| *c != chord).collect::<Vec<_>>().join(", "));
    }
}

#[cfg(target_os = "macos")]
mod reader {
    use super::*;
    use crate::mouse::{BACK, FORWARD, MIDDLE};
    use block2::RcBlock;
    use objc2::{rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
    use std::{ptr::NonNull, sync::Arc};

    #[derive(Default)]
    pub struct Reader {
        wish: Arc<Mutex<Wish>>,
        /// One for the presses in other apps, one for those in our own windows: neither
        /// sees the other's.
        monitors: Vec<Retained<AnyObject>>,
    }

    impl Reader {
        pub fn start() -> Option<Self> {
            Some(Self::default())
        }

        pub fn wish(&self) -> MutexGuard<'_, Wish> {
            lock(&self.wish)
        }

        /// Watches while a mouse button is bound. Called on the main thread, where the
        /// monitors report too.
        pub fn wake(&mut self) {
            let wanted = !self.wish().mouse.is_empty();
            if wanted != self.monitors.is_empty() {
                return;
            }
            if !wanted {
                return self.stop();
            }
            let mask = NSEventMask::OtherMouseDown;
            let shared = self.wish.clone();
            let elsewhere = RcBlock::new(move |event: NonNull<NSEvent>| pressed(event, &shared));
            let shared = self.wish.clone();
            let here = RcBlock::new(move |event: NonNull<NSEvent>| {
                pressed(event, &shared);
                event.as_ptr()
            });
            self.monitors.extend(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &elsewhere));
            // SAFETY: the block hands back the event it was given.
            self.monitors.extend(unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &here) });
        }

        fn stop(&mut self) {
            for monitor in self.monitors.drain(..) {
                // SAFETY: AppKit returned it from one of the two calls above, and it goes once.
                unsafe { NSEvent::removeMonitor(&monitor) };
            }
        }
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn pressed(event: NonNull<NSEvent>, wish: &Mutex<Wish>) {
        // SAFETY: AppKit keeps the event alive for the call.
        let event = unsafe { event.as_ref() };
        let button = match event.buttonNumber() {
            2 => MIDDLE,
            3 => BACK,
            4 => FORWARD,
            _ => return,
        };
        let flags = event.modifierFlags();
        let modifiers = Modifiers {
            control: flags.contains(NSEventModifierFlags::Control),
            alt: flags.contains(NSEventModifierFlags::Option),
            shift: flags.contains(NSEventModifierFlags::Shift),
            platform: flags.contains(NSEventModifierFlags::Command),
            function: false,
        };
        clicked(button, &modifiers, wish);
    }
}

#[cfg(windows)]
mod reader {
    use super::*;
    use crate::mouse::{BACK, FORWARD, MIDDLE};
    use std::{
        fs::File,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        ptr::null,
        sync::{Arc, mpsc},
        thread,
    };
    use windows_sys::Win32::{
        Devices::{
            DeviceAndDriverInstallation::{CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CR_SUCCESS},
            HumanInterfaceDevice::{GUID_DEVINTERFACE_HID, HIDP_CAPS, HidD_FreePreparsedData, HidD_GetPreparsedData, HidD_SetNumInputBuffers, HidP_GetCaps},
        },
        Foundation::{ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, FreeLibrary, GetLastError, HMODULE},
        Storage::FileSystem::{FILE_FLAG_OVERLAPPED, ReadFile},
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            LibraryLoader::{GetProcAddress, LoadLibraryW},
        },
        UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MBUTTON, VK_MENU, VK_RWIN, VK_SHIFT, VK_XBUTTON1, VK_XBUTTON2},
    };

    /// XINPUT_STATE, with the reserved word ordinal 100 writes after it (SDL's
    /// XINPUT_STATE_EX): four bytes more than XInputGetState fills.
    #[repr(C)]
    #[derive(Default)]
    struct State {
        packet: u32,
        buttons: u16,
        left_trigger: u8,
        right_trigger: u8,
        thumbs: [i16; 4],
        reserved: u32,
    }

    type GetState = unsafe extern "system" fn(u32, *mut State) -> u32;

    /// XInput's buttons by the evdev codes the chords are written in. The guide button,
    /// 0x0400, only XInputGetStateEx reports; XInput has no Share button.
    const XINPUT: [(u16, u16); 15] = [
        (0x0400, 0x13c),
        (0x0020, 0x13a),
        (0x0010, 0x13b),
        (0x0100, 0x136),
        (0x0200, 0x137),
        (0x1000, BTN_SOUTH),
        (0x2000, 0x131),
        (0x4000, 0x133),
        (0x8000, 0x134),
        (0x0040, 0x13d),
        (0x0080, 0x13e),
        (0x0001, BTN_DPAD_UP),
        (0x0002, BTN_DPAD_DOWN),
        (0x0004, BTN_DPAD_LEFT),
        (0x0008, BTN_DPAD_RIGHT),
    ];
    /// XINPUT_GAMEPAD_TRIGGER_THRESHOLD: a trigger pulled further is held.
    const TRIGGER: u8 = 30;
    /// A chord is held for a tenth of a second at least: 30 reads a second see it.
    const POLL: Duration = Duration::from_millis(33);
    /// A click can be shorter than a chord on a pad.
    const POLL_MOUSE: Duration = Duration::from_millis(16);
    const MOUSE: [(u16, &str); 3] = [(VK_MBUTTON, MIDDLE), (VK_XBUTTON1, BACK), (VK_XBUTTON2, FORWARD)];
    /// An empty slot is slow to ask, so a pad plugged in is looked for this often.
    const LOOK: Duration = Duration::from_secs(2);
    const SLOTS: usize = 4;

    pub(super) fn buttons(buttons: u16, left_trigger: u8, right_trigger: u8) -> u32 {
        let pressed = XINPUT.iter().filter(|(mask, _)| buttons & mask != 0).map(|&(_, code)| code);
        let triggers = [(left_trigger, 0x138), (right_trigger, 0x139)].into_iter().filter(|(pull, _)| *pull > TRIGGER).map(|(_, code)| code);
        pressed.chain(triggers).filter_map(bit).fold(0, |held, b| held | b)
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(super) enum Model {
        DualShock4,
        /// The DualSense Edge too.
        DualSense,
    }

    /// The PlayStation pad at a HID device path, which names the maker and the product:
    /// "vid_054c&pid_0ce6" on a cable, "vid&0002054c_pid&0ce6" on Bluetooth.
    pub(super) fn model(path: &str) -> Option<Model> {
        let path = path.to_ascii_lowercase();
        let (maker, product) = path.split_once("pid")?;
        if !maker.trim_end_matches(['&', '_']).ends_with("054c") {
            return None;
        }
        match product.get(1..5)? {
            "05c4" | "09cc" => Some(Model::DualShock4),
            "0ce6" | "0df2" => Some(Model::DualSense),
            _ => None,
        }
    }

    /// The PlayStation pads' buttons, the three bytes of a report as one number, by the
    /// evdev codes the chords are written in. The lowest four bits are the d-pad.
    const SONY: [(u32, u16); 13] = [
        (0x01_0000, 0x13c),
        (0x1000, 0x13a),
        (0x2000, 0x13b),
        (0x0100, 0x136),
        (0x0200, 0x137),
        (0x0400, 0x138),
        (0x0800, 0x139),
        (0x0020, BTN_SOUTH),
        (0x0040, 0x131),
        (0x0010, 0x133),
        (0x0080, 0x134),
        (0x4000, 0x13d),
        (0x8000, 0x13e),
    ];

    /// The buttons in an input report; None for a report without them.
    pub(super) fn sony_buttons(model: Model, report: &[u8]) -> Option<u32> {
        let at = match (*report.first()?, model) {
            // A DualSense on a cable; on Bluetooth its reports are longer.
            (0x01, Model::DualSense) if report.len() == 64 => 8,
            // The short report of both pads on Bluetooth, and the DualShock 4's on a cable.
            (0x01, _) => 5,
            // Bluetooth again, once a program (Steam, a game) has asked for the full one.
            (0x11, Model::DualShock4) => 7,
            (0x31, Model::DualSense) => 9,
            _ => return None,
        };
        let bytes = report.get(at..at + 3)?;
        let bits = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]);
        let pressed = SONY.iter().filter(|(mask, _)| bits & mask != 0).map(|&(_, code)| code);
        // Clockwise from up, 8 let go.
        let hat: &[u16] = match bits & 0xf {
            0 => &[BTN_DPAD_UP],
            1 => &[BTN_DPAD_UP, BTN_DPAD_RIGHT],
            2 => &[BTN_DPAD_RIGHT],
            3 => &[BTN_DPAD_RIGHT, BTN_DPAD_DOWN],
            4 => &[BTN_DPAD_DOWN],
            5 => &[BTN_DPAD_DOWN, BTN_DPAD_LEFT],
            6 => &[BTN_DPAD_LEFT],
            7 => &[BTN_DPAD_LEFT, BTN_DPAD_UP],
            _ => &[],
        };
        Some(pressed.chain(hat.iter().copied()).filter_map(bit).fold(0, |held, b| held | b))
    }

    /// The paths of the HID devices that are there now.
    fn hid_paths() -> Vec<String> {
        let mut len = 0;
        // SAFETY: fills one number.
        if unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_DEVINTERFACE_HID, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } != CR_SUCCESS {
            return Vec::new();
        }
        let mut list = vec![0u16; len as usize];
        // SAFETY: fills at most the `len` characters of the list.
        let got = unsafe { CM_Get_Device_Interface_ListW(&GUID_DEVINTERFACE_HID, null(), list.as_mut_ptr(), len, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) };
        // A device that came between the two calls does not fit: the next look has it.
        if got != CR_SUCCESS {
            return Vec::new();
        }
        list.split(|&c| c == 0).filter(|path| !path.is_empty()).map(String::from_utf16_lossy).collect()
    }

    /// A PlayStation pad, opened to read beside Steam and the game. It sends 250 reports a
    /// second and more: a read is always under way, and `look` takes what came of it, so
    /// the thread wakes for the pad no more often than for XInput's.
    struct Sony {
        path: String,
        model: Model,
        file: File,
        /// The read under way writes to these two until it is done.
        state: Box<OVERLAPPED>,
        report: Vec<u8>,
        reading: bool,
        held: Option<u32>,
    }

    impl Sony {
        /// None for any other device, and for a pad that cannot be opened.
        fn open(path: String) -> Option<Self> {
            let model = model(&path)?;
            let file = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_OVERLAPPED).open(&path).ok()?;
            let (mut parsed, mut caps) = (0, HIDP_CAPS::default());
            // SAFETY: the handle is open, `parsed` is freed once and only when it was given.
            unsafe {
                if !HidD_GetPreparsedData(file.as_raw_handle(), &mut parsed) {
                    return None;
                }
                HidP_GetCaps(parsed, &mut caps);
                HidD_FreePreparsedData(parsed);
                // Only the newest reports matter: Windows keeps 32 for a reader otherwise.
                HidD_SetNumInputBuffers(file.as_raw_handle(), 2);
            }
            // A read has to ask for exactly one report's length.
            let report = vec![0; caps.InputReportByteLength.into()];
            let mut pad = Self { path, model, file, state: Box::default(), report, reading: false, held: None };
            pad.read().then_some(pad)
        }

        /// Starts the next read. False for a pad that is gone.
        fn read(&mut self) -> bool {
            // SAFETY: no read is under way; the buffer and the state stay where they are
            // until this one is done, which `drop` waits for.
            self.reading = unsafe { ReadFile(self.file.as_raw_handle(), self.report.as_mut_ptr(), self.report.len() as u32, std::ptr::null_mut(), &mut *self.state) != 0 || GetLastError() == ERROR_IO_PENDING };
            self.reading
        }

        /// Brings `held` up to the newest report. False for a pad that is gone.
        fn look(&mut self) -> bool {
            // The read under way and the two reports kept behind it, with room to spare.
            for _ in 0..8 {
                let mut got = 0;
                // SAFETY: the state is that of the read under way; the call does not wait.
                if unsafe { GetOverlappedResult(self.file.as_raw_handle(), &*self.state, &mut got, 0) } == 0 {
                    // SAFETY: no preconditions.
                    self.reading = unsafe { GetLastError() } == ERROR_IO_INCOMPLETE;
                    return self.reading;
                }
                self.held = sony_buttons(self.model, &self.report[..got as usize]).or(self.held);
                if !self.read() {
                    return false;
                }
            }
            true
        }
    }

    impl Drop for Sony {
        fn drop(&mut self) {
            if self.reading {
                // SAFETY: the read is canceled and waited for before its buffer goes.
                unsafe {
                    CancelIoEx(self.file.as_raw_handle(), &*self.state);
                    GetOverlappedResult(self.file.as_raw_handle(), &*self.state, &mut 0, 1);
                }
            }
        }
    }

    pub struct Reader {
        wish: Arc<Mutex<Wish>>,
        /// A message wakes the thread, the closed channel ends it.
        wake: Option<mpsc::SyncSender<()>>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Reader {
        /// None without XInput 1.4 (Windows 8 and later have it).
        pub fn start() -> Option<Self> {
            let name: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
            // SAFETY: a NUL-terminated name.
            let library = unsafe { LoadLibraryW(name.as_ptr()) };
            if library.is_null() {
                return None;
            }
            // SAFETY: ordinal 100 is XInputGetStateEx, XInputGetState with the guide
            // button (what SDL and Steam read); XInputGetState is there by name.
            let found = unsafe { GetProcAddress(library, 100 as *const u8).or_else(|| GetProcAddress(library, c"XInputGetState".as_ptr().cast())) };
            let Some(found) = found else {
                // SAFETY: loaded above and used by nothing.
                unsafe { FreeLibrary(library) };
                return None;
            };
            // SAFETY: both functions take a slot and an XINPUT_STATE and return a status.
            let get = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, GetState>(found) };
            let wish = Arc::<Mutex<Wish>>::default();
            let shared = wish.clone();
            let (wake, woken) = mpsc::sync_channel(1);
            let library = library as usize;
            let thread = thread::Builder::new()
                .name("gamepad".into())
                .spawn(move || {
                    run(get, &woken, &shared);
                    // SAFETY: the thread was the only user of the library's function.
                    unsafe { FreeLibrary(library as HMODULE) };
                })
                .ok()?;
            Some(Self { wish, wake: Some(wake), thread: Some(thread) })
        }

        pub fn wish(&self) -> MutexGuard<'_, Wish> {
            lock(&self.wish)
        }

        /// The wish changed. A full channel wakes the thread already.
        pub fn wake(&mut self) {
            if let Some(wake) = &self.wake {
                let _ = wake.try_send(());
            }
        }
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            // The channel closed wakes the thread at once.
            self.wake.take();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// The mouse buttons down now, and the ones pressed and let go since the last call.
    fn mouse_buttons() -> [(bool, bool); 3] {
        // SAFETY: takes a plain number.
        MOUSE.map(|(key, _)| unsafe { GetAsyncKeyState(key.into()) }).map(|state| (state < 0, state & 1 != 0))
    }

    fn modifiers() -> Modifiers {
        // SAFETY: takes a plain number.
        let down = |key: u16| unsafe { GetAsyncKeyState(key.into()) } < 0;
        Modifiers { control: down(VK_CONTROL), alt: down(VK_MENU), shift: down(VK_SHIFT), platform: down(VK_LWIN) || down(VK_RWIN), function: false }
    }

    fn run(get: GetState, woken: &mpsc::Receiver<()>, wish: &Mutex<Wish>) {
        // None while no mouse button is bound: the first look tells old presses from new.
        let mut mouse: Option<[bool; 3]> = None;
        let mut held: [Option<u32>; SLOTS] = [None; SLOTS];
        let mut sony: Vec<Sony> = Vec::new();
        let mut chorder = Chorder::default();
        let mut told: Option<([bool; SLOTS], usize)> = None;
        let mut looked: Option<Instant> = None;
        loop {
            let bound = !lock(wish).mouse.is_empty();
            let now = bound.then(mouse_buttons);
            if let (Some(before), Some(now)) = (mouse, now) {
                for (i, (down, tapped)) in now.into_iter().enumerate() {
                    if !before[i] && (down || tapped) {
                        clicked(MOUSE[i].1, &modifiers(), wish);
                    }
                }
            }
            mouse = now.map(|now| now.map(|(down, _)| down));
            let look = looked.is_none_or(|at| at.elapsed() >= LOOK);
            if look {
                looked = Some(Instant::now());
                for path in hid_paths() {
                    if !sony.iter().any(|pad| pad.path == path) {
                        sony.extend(Sony::open(path));
                    }
                }
            }
            for (slot, held) in held.iter_mut().enumerate() {
                if held.is_none() && !look {
                    continue;
                }
                let mut state = State::default();
                // SAFETY: state is a valid XINPUT_STATE for the call to fill.
                let now = (unsafe { get(slot as u32, &mut state) } == 0).then(|| buttons(state.buttons, state.left_trigger, state.right_trigger));
                if let (Some(before), Some(now)) = (*held, now)
                    && before != now
                {
                    chorder.changed(before, now, wish);
                }
                *held = now;
            }
            sony.retain_mut(|pad| {
                let before = pad.held;
                let there = pad.look();
                if let (Some(before), Some(now)) = (before, pad.held)
                    && before != now
                {
                    chorder.changed(before, now, wish);
                }
                there
            });
            let connected = (held.map(|h| h.is_some()), sony.len());
            if told != Some(connected) {
                let names = (0..SLOTS).filter(|&i| connected.0[i]).map(|i| unisic_i18n::arg(unisic_i18n::tr("Controller %1"), &[&(i + 1)]));
                let names = names.chain(sony.iter().map(|pad| if pad.model == Model::DualSense { "DualSense" } else { "DualShock 4" }.to_owned())).collect();
                crate::send(crate::Event::Pad(Update::Status { connected: names, blocked: Vec::new(), blocked_mice: Vec::new() }));
                told = Some(connected);
            }
            let wait = if bound { POLL_MOUSE } else if connected.0.contains(&true) || !sony.is_empty() { POLL } else { LOOK };
            if woken.recv_timeout(wait) == Err(mpsc::RecvTimeoutError::Disconnected) {
                return;
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod reader {
    use super::*;
    use std::{
        fs::File,
        io::{ErrorKind, Read},
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd},
            unix::fs::OpenOptionsExt,
        },
        path::Path,
        sync::{Arc, atomic::AtomicBool},
        thread,
    };

    pub struct Reader {
        wish: Arc<Mutex<Wish>>,
        stop: Arc<AtomicBool>,
        /// An eventfd: the wish changed, or it is time to stop.
        wake: File,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Reader {
        pub fn start() -> Option<Self> {
            // SAFETY: eventfd has no preconditions; the result is checked and owned by the File.
            let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
            if fd < 0 {
                return None;
            }
            // SAFETY: fd is a fresh descriptor nobody else owns.
            let wake = unsafe { File::from_raw_fd(fd) };
            let woken = wake.try_clone().ok()?;
            let (wish, stop) = (Arc::<Mutex<Wish>>::default(), Arc::<AtomicBool>::default());
            let (shared, stopped) = (wish.clone(), stop.clone());
            let thread = thread::Builder::new().name("gamepad".into()).spawn(move || Watch::default().run(woken, &stopped, &shared)).ok()?;
            Some(Self { wish, stop, wake, thread: Some(thread) })
        }

        pub fn wish(&self) -> MutexGuard<'_, Wish> {
            lock(&self.wish)
        }

        pub fn wake(&mut self) {
            // SAFETY: writes 8 bytes from a valid u64 to an eventfd.
            unsafe { libc::write(self.wake.as_raw_fd(), (&1u64 as *const u64).cast(), 8) };
        }
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            self.wake();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    struct Pad {
        node: String,
        name: String,
        file: File,
        held: u32,
        triggers: Vec<Trigger>,
    }

    /// The mice and the keyboards, open while a mouse button is bound.
    struct Other {
        node: String,
        mouse: bool,
        file: File,
    }

    /// What a poll says about the device behind it.
    fn gone(revents: libc::c_short, file: &mut File, buf: &mut [u8], mut each: impl FnMut(&[u8; RECORD])) -> bool {
        if revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return true;
        }
        match file.read(buf) {
            Ok(got) => {
                buf[..got].as_chunks::<RECORD>().0.iter().for_each(&mut each);
                false
            }
            Err(e) => !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
        }
    }

    #[derive(Default)]
    struct Watch {
        pads: Vec<Pad>,
        /// A mouse button is bound.
        mouse: bool,
        others: Vec<Other>,
        blocked: Vec<String>,
        blocked_mice: Vec<String>,
        told: Option<[Vec<String>; 3]>,
        chorder: Chorder,
    }

    impl Watch {
        fn run(mut self, mut wake: File, stop: &AtomicBool, wish: &Mutex<Wish>) {
            let notify = watch_dir();
            let mut fds: Vec<libc::pollfd> = Vec::new();
            let mut buf = [0u8; RECORD * 64];
            self.scan();
            loop {
                self.tell();
                let fixed = [wake.as_raw_fd(), notify.as_ref().map_or(-1, AsRawFd::as_raw_fd)];
                fds.clear();
                fds.extend(fixed.into_iter().chain(self.pads.iter().map(|p| p.file.as_raw_fd())).chain(self.others.iter().map(|o| o.file.as_raw_fd())).map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }));
                // SAFETY: fds is a valid array of its own length.
                let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
                if ready < 0 {
                    if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                        continue;
                    }
                    return;
                }
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                // Back to front, so removing a device leaves the indices before it alone.
                let pads = self.pads.len();
                for i in (0..self.others.len()).rev() {
                    let revents = fds[i + 2 + pads].revents;
                    let mut pressed = Vec::new();
                    if revents != 0 && gone(revents, &mut self.others[i].file, &mut buf, |record| pressed.extend(mouse_button(record))) {
                        self.others.remove(i);
                    }
                    for button in pressed {
                        clicked(button, &self.modifiers(), wish);
                    }
                }
                for i in (0..pads).rev() {
                    let revents = fds[i + 2].revents;
                    let mut touched = Vec::new();
                    let gone = revents != 0 && {
                        let Pad { file, triggers, .. } = &mut self.pads[i];
                        gone(revents, file, &mut buf, |record| touched.extend(decode(record, triggers)))
                    };
                    touched.into_iter().for_each(|touched| self.input(i, touched, wish));
                    if gone {
                        self.pads.remove(i);
                    }
                }
                if fds[0].revents != 0 {
                    let _ = wake.read(&mut [0u8; 8]);
                    let mouse = !lock(wish).mouse.is_empty();
                    if mouse != self.mouse {
                        self.mouse = mouse;
                        self.others.clear();
                        self.scan();
                    }
                }
                // After the pads: a node unplugged and plugged back is first let go of.
                if let Some(notify) = &notify
                    && fds[1].revents != 0
                {
                    drain(notify);
                    self.scan();
                }
            }
        }

        /// The modifiers held on any keyboard.
        fn modifiers(&self) -> Modifiers {
            let mut down = [0u8; KEYS];
            for other in &self.others {
                let mut keys = [0u8; KEYS];
                // EVIOCGKEY(KEYS) = _IOC(_IOC_READ, 'E', 0x18, KEYS).
                // SAFETY: the ioctl fills at most the KEYS bytes its number names.
                if unsafe { libc::ioctl(other.file.as_raw_fd(), 0x8000_4518 | (KEYS as libc::c_ulong) << 16, keys.as_mut_ptr()) } >= 0 {
                    down.iter_mut().zip(keys).for_each(|(all, one)| *all |= one);
                }
            }
            modifiers(&down)
        }

        fn input(&mut self, i: usize, (touched, down): (u32, u32), wish: &Mutex<Wish>) {
            let pad = &mut self.pads[i];
            let before = pad.held;
            pad.held = before & !touched | down;
            let held = pad.held;
            if held != before {
                self.chorder.changed(before, held, wish);
            }
        }

        /// Opens the pads in /dev/input not open yet, and the mice and keyboards while a
        /// mouse button is bound; the ones it may not open are blocked.
        fn scan(&mut self) {
            self.blocked.clear();
            self.blocked_mice.clear();
            let Ok(dir) = std::fs::read_dir("/dev/input") else { return };
            for entry in dir.flatten() {
                let Some(node) = entry.file_name().to_str().filter(|n| n.starts_with("event")).map(str::to_owned) else { continue };
                if self.pads.iter().any(|p| p.node == node) || self.others.iter().any(|o| o.node == node) {
                    continue;
                }
                let sys = Path::new("/sys/class/input").join(&node).join("device");
                let Ok(caps) = std::fs::read_to_string(sys.join("capabilities/key")) else { continue };
                let pad = has_key(&caps, BTN_SOUTH);
                let mouse = has_key(&caps, BTN_MIDDLE) || has_key(&caps, BTN_SIDE);
                if !pad && !(self.mouse && (mouse || has_key(&caps, KEY_LEFTCTRL))) {
                    continue;
                }
                let name = std::fs::read_to_string(sys.join("name")).map_or_else(|_| node.clone(), |n| n.trim().to_owned());
                match std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(entry.path()) {
                    Ok(file) if pad => {
                        let axes = std::fs::read_to_string(sys.join("capabilities/abs")).unwrap_or_default();
                        let triggers = trigger_axes(|key| has_key(&caps, key), |axis| has_key(&axes, axis))
                            .map_or_else(Vec::new, |axes| axes.into_iter().zip([BTN_TL2, BTN_TR2]).filter_map(|(axis, button)| trigger(&file, axis, button)).collect());
                        quiet(&file, &triggers);
                        self.pads.push(Pad { node, name, file, held: 0, triggers });
                    }
                    Ok(file) => {
                        if only_mouse_buttons(&file) {
                            self.others.push(Other { node, mouse, file });
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::PermissionDenied && pad => self.blocked.push(name),
                    Err(e) if e.kind() == ErrorKind::PermissionDenied && mouse => self.blocked_mice.push(name),
                    Err(_) => {}
                }
            }
            if self.others.iter().any(|o| o.mouse) {
                self.blocked_mice.clear();
            }
        }

        /// The app hears about the pads when the list changed.
        fn tell(&mut self) {
            let now = [self.pads.iter().map(|p| p.name.clone()).collect(), self.blocked.clone(), self.blocked_mice.clone()].map(|mut names: Vec<String>| {
                names.sort();
                names.dedup();
                names
            });
            if self.told.as_ref() != Some(&now) {
                self.told = Some(now.clone());
                let [connected, blocked, blocked_mice] = now;
                crate::send(crate::Event::Pad(Update::Status { connected, blocked, blocked_mice }));
            }
        }
    }

    /// Lets only `codes` of the events of one kind through to this reader (EVIOCSMASK), so
    /// that nothing else wakes the thread. False on a kernel older than 4.4.
    fn mask(file: &File, kind: u16, codes: &[u8]) -> bool {
        #[repr(C)]
        struct InputMask {
            kind: u32,
            codes_size: u32,
            codes_ptr: u64,
        }
        let mask = InputMask { kind: kind.into(), codes_size: codes.len() as u32, codes_ptr: codes.as_ptr() as u64 };
        // EVIOCSMASK = _IOW('E', 0x93, struct input_mask).
        // SAFETY: the ioctl reads one input_mask and the bytes it points to, both alive here.
        unsafe { libc::ioctl(file.as_raw_fd(), 0x4010_4593, &mask) == 0 }
    }

    /// An axis of the pad as a trigger, with its range (EVIOCGABS).
    fn trigger(file: &File, axis: u16, button: u16) -> Option<Trigger> {
        // struct input_absinfo: value, minimum, maximum, fuzz, flat, resolution.
        let mut info = [0i32; 6];
        // EVIOCGABS(axis) = _IOR('E', 0x40 + axis, struct input_absinfo).
        // SAFETY: the ioctl fills the 24 bytes its number names.
        let read = unsafe { libc::ioctl(file.as_raw_fd(), 0x8018_4540 + libc::c_ulong::from(axis), info.as_mut_ptr()) };
        (read >= 0).then(|| Trigger::new(axis, button, info[1], info[2]))?
    }

    /// Keeps the sticks and the scan codes away: a moved stick does not wake the thread.
    /// Only the hat d-pad and the triggers without a button stay.
    fn quiet(file: &File, triggers: &[Trigger]) {
        let axes = triggers.iter().fold(1u64 << ABS_HAT0X | 1 << ABS_HAT0Y, |axes, t| axes | 1 << t.axis);
        mask(file, EV_ABS, &axes.to_ne_bytes());
        mask(file, EV_MSC, &[]);
    }

    /// Keeps motion, the wheel and every key away, and so is a must: false leaves the
    /// device unread.
    fn only_mouse_buttons(file: &File) -> bool {
        let mut buttons = [0u8; KEYS];
        for code in BTN_MIDDLE..=BTN_BACK {
            buttons[code as usize / 8] |= 1 << (code % 8);
        }
        mask(file, EV_KEY, &buttons) && mask(file, EV_REL, &[]) && mask(file, EV_ABS, &[]) && mask(file, EV_MSC, &[])
    }

    /// An inotify watch on /dev/input: a node added or removed, or its owner and access
    /// changed (udev grants a pad to the seat's user after it appears).
    fn watch_dir() -> Option<OwnedFd> {
        // SAFETY: no preconditions; the result is checked before it is owned.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            return None;
        }
        // SAFETY: fd is a fresh descriptor nobody else owns.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: the path is a valid C string.
        let wd = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), c"/dev/input".as_ptr(), libc::IN_CREATE | libc::IN_DELETE | libc::IN_ATTRIB) };
        (wd >= 0).then_some(fd)
    }

    fn drain(notify: &OwnedFd) {
        let mut events = [0u8; 4096];
        // SAFETY: reads into a buffer of its own length; the descriptor does not block.
        while unsafe { libc::read(notify.as_raw_fd(), events.as_mut_ptr().cast(), events.len()) } > 0 {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: u16, code: u16, value: i32) -> Vec<u8> {
        [&[0u8; 16][..], &kind.to_ne_bytes(), &code.to_ne_bytes(), &value.to_ne_bytes()].concat()
    }

    fn chord(text: &str) -> u32 {
        parse_chord(text).unwrap()
    }

    fn button(code: u16) -> u32 {
        bit(code).unwrap()
    }

    #[test]
    fn events_decode_to_buttons_and_the_rest_is_dropped() {
        let plain = |record: &[u8]| decode(record, &mut []);
        let (home, a) = (button(0x13c), button(BTN_SOUTH));
        assert_eq!(record(EV_KEY, BTN_SOUTH, 1).len(), RECORD);
        assert_eq!(plain(&record(EV_KEY, BTN_SOUTH, 1)), Some((a, a)));
        assert_eq!(plain(&record(EV_KEY, BTN_SOUTH, 0)), Some((a, 0)));
        assert_eq!(plain(&record(EV_KEY, 0x13c, 1)), Some((home, home)));
        assert_eq!(plain(&record(EV_KEY, BTN_SOUTH, 2)), None, "auto-repeat");
        assert_eq!(plain(&record(EV_KEY, 30, 1)), None, "a keyboard key");
        assert_eq!(plain(&record(EV_ABS, 0, 300)), None, "a stick");
        assert_eq!(plain(&record(0, 0, 0)), None, "SYN_REPORT");
        let (left, right) = (button(BTN_DPAD_LEFT), button(BTN_DPAD_RIGHT));
        assert_eq!(plain(&record(EV_ABS, ABS_HAT0X, -1)), Some((left | right, left)));
        assert_eq!(plain(&record(EV_ABS, ABS_HAT0X, 1)), Some((left | right, right)));
        assert_eq!(plain(&record(EV_ABS, ABS_HAT0X, 0)), Some((left | right, 0)));
        let (up, down) = (button(BTN_DPAD_UP), button(BTN_DPAD_DOWN));
        assert_eq!(plain(&record(EV_ABS, ABS_HAT0Y, -1)), Some((up | down, up)));
        assert_eq!(plain(&record(EV_KEY, BTN_DPAD_DOWN, 1)), Some((down, down)), "a d-pad of buttons");
    }

    // hid-sony's and xpad's axes, a Bluetooth Xbox pad's, a cheap pad's right stick on Z and RZ.
    #[test]
    fn an_analog_trigger_is_a_button_with_a_level() {
        let axes = |keys: &'static [u16], axes: &'static [u16]| trigger_axes(|k| keys.contains(&k), |a| axes.contains(&a));
        assert_eq!(axes(&[BTN_TL2, BTN_TR2], &[0, 1, 2, 3, 4, 5]), None);
        assert_eq!(axes(&[], &[0, 1, 2, 3, 4, 5]), Some([ABS_Z, ABS_RZ]));
        assert_eq!(axes(&[BTN_TL2, BTN_TR2], &[0, 1, 2, 5, ABS_GAS, ABS_BRAKE]), Some([ABS_BRAKE, ABS_GAS]));
        assert_eq!(axes(&[], &[0, 1, 2, 5]), None);

        assert_eq!(Trigger::new(ABS_Z, BTN_TL2, -32768, 32767), None, "a stick");
        let (lt, rt) = (button(BTN_TL2), button(BTN_TR2));
        let mut triggers = [Trigger::new(ABS_Z, BTN_TL2, 0, 255).unwrap(), Trigger::new(ABS_RZ, BTN_TR2, 0, 1023).unwrap()];
        let mut moved = |axis, value| decode(&record(EV_ABS, axis, value), &mut triggers);
        assert_eq!([10, 29, 30, 200, 25, 20, 19, 25].map(|v| moved(ABS_Z, v)), [None, None, Some((lt, lt)), None, None, None, Some((lt, 0)), None]);
        assert_eq!([100, 1023, 0].map(|v| moved(ABS_RZ, v)), [None, Some((rt, rt)), Some((rt, 0))]);
        assert_eq!(moved(ABS_RX, 32767), None, "a stick");
    }

    #[test]
    fn a_mouse_press_is_read_with_the_modifiers_that_are_down() {
        use crate::mouse::{BACK, FORWARD, MIDDLE};
        let press = |code| mouse_button(&record(EV_KEY, code, 1));
        assert_eq!([0x112, 0x113, 0x114, 0x115, 0x116].map(press), [MIDDLE, BACK, FORWARD, FORWARD, BACK].map(Some));
        assert_eq!((press(0x110), press(0x111), press(30)), (None, None, None), "left, right, a key");
        assert_eq!(mouse_button(&record(EV_KEY, BTN_MIDDLE, 0)), None, "let go");
        let mut down = [0u8; KEYS];
        assert_eq!(modifiers(&down), Modifiers::default());
        (down[97 / 8], down[42 / 8]) = (1 << (97 % 8), 1 << (42 % 8));
        assert_eq!(modifiers(&down), Modifiers { control: true, shift: true, ..Default::default() });
    }

    #[test]
    fn a_mouse_chord_fires_only_exactly_and_once() {
        let wish = Mutex::new(Wish { mouse: vec![(Action::CaptureRegion, "MouseBack".into()), (Action::CaptureWindow, "Ctrl+MouseBack".into())], ..Default::default() });
        let ran = |modifiers: Modifiers| {
            lock(&wish).last = None;
            clicked("MouseBack", &modifiers, &wish);
            lock(&wish).last.map(|(action, _)| action)
        };
        assert_eq!(ran(Modifiers::default()), Some(Action::CaptureRegion));
        assert_eq!(ran(Modifiers { control: true, ..Default::default() }), Some(Action::CaptureWindow));
        assert_eq!(ran(Modifiers { alt: true, ..Default::default() }), None);
        clicked("MouseBack", &Modifiers::default(), &wish);
        let first = lock(&wish).last;
        clicked("MouseBack", &Modifiers::default(), &wish);
        assert_eq!(lock(&wish).last, first, "a bouncing button runs it once");
    }

    #[test]
    fn a_system_without_controllers_shows_the_mouse_buttons_alone() {
        assert_eq!(readable("Home+RB, Ctrl+MouseBack", false), "Ctrl+MouseBack");
        assert_eq!(readable("Home+RB, Ctrl+MouseBack", true), "Home+RB, Ctrl+MouseBack");
        assert_eq!(readable("Home+RB", false), "");
    }

    #[test]
    fn chords_read_and_write_in_one_order() {
        assert_eq!(chord_text(chord("RB+Home")), "Home+RB");
        assert_eq!(chord_text(chord("Select + Start + Up")), "Select+Start+Up");
        assert_eq!(chord_text(chord("Share")), "Share", "one button");
        assert_eq!(parse_chord("Home+Turbo"), None);
        assert_eq!(parse_chord(""), None);
        assert_eq!(chord_text(chord("Home+Home")), "Home");
    }

    #[test]
    fn a_chord_fires_on_the_press_that_completes_it() {
        let chords = [(Action::InstantReplay, chord("Home+RB")), (Action::ReplayToggle, chord("Home+LB"))];
        let (home, rb, a) = (button(0x13c), button(0x137), button(BTN_SOUTH));
        assert_eq!(fire(&chords, home, home), None, "Home alone");
        assert_eq!(fire(&chords, home | rb, rb), Some(Action::InstantReplay));
        assert_eq!(fire(&chords, home | rb, home), Some(Action::InstantReplay), "either order");
        assert_eq!(fire(&chords, home | rb | a, a), None, "a later button does not fire it again");
        assert_eq!(fire(&chords, home | rb | a, rb), Some(Action::InstantReplay), "more held is fine");
        assert_eq!(fire(&chords, rb, rb), None);
        assert_eq!(fire(&chords, chord("Home+LB"), chord("Home+LB") & !home), Some(Action::ReplayToggle));
    }

    #[test]
    fn every_hotkey_action_takes_buttons_of_its_own() {
        let names: std::collections::HashSet<_> = Action::HOTKEYS.iter().map(|&a| setting(a).unwrap_or_else(|| panic!("{}: no pad setting", a.id()))).collect();
        assert_eq!(names.len(), Action::HOTKEYS.len());
        assert_eq!((setting(Action::CaptureRegion), setting(Action::Quit)), (Some("gamepadRegion"), None));

        let taken = [(Action::InstantReplay, chord("Home+RB"))];
        let other = |text| overlap(&taken, Action::CaptureRegion, chord(text)).map(|(a, _)| a);
        assert_eq!(other("Home+RB"), Some(Action::InstantReplay));
        assert_eq!(other("Home+RB+A"), Some(Action::InstantReplay), "it would save a clip too");
        assert_eq!(other("Home+A"), None);
        assert_eq!(overlap(&[(Action::InstantReplay, chord("Home+RB+A"))], Action::CaptureRegion, chord("Home+RB")).map(|o| o.0), Some(Action::InstantReplay));
        assert_eq!(overlap(&taken, Action::InstantReplay, chord("Home+RB+A")), None, "an alternative of the same action");
    }

    #[cfg(any(target_os = "linux", windows))]
    #[gpui::test]
    fn the_one_recorder_takes_buttons_too(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-pad-recorder-{}", std::process::id()));
        cx.update(|cx| crate::Shell::install_for_test(&dir.join("unisic.conf"), cx));
        let cx = &mut cx.add_empty_window();
        let action = Action::CaptureRegion;
        let listens = |cx: &App| cx.global::<crate::Shell>().hotkeys.recording.as_ref().map(|r| r.held.clone());
        cx.update(|window, cx| {
            // Nobody listens: a chord changes no row.
            applied(Update::Recorded("Home+A".into()), cx);
            assert_eq!(binding(action, cx), "");
            crate::hotkeys::record(action, window, cx);
            applied(Update::Held("Home".into()), cx);
            assert_eq!(listens(cx).as_deref(), Some("Home"));
            applied(Update::Recorded("Home+A".into()), cx);
            assert_eq!((listens(cx), binding(action, cx).as_str()), (None, "Home+A"));
            // Save clip's own buttons are not taken from it.
            let taken = binding(Action::InstantReplay, cx);
            crate::hotkeys::record(action, window, cx);
            applied(Update::Recorded(taken.clone()), cx);
            assert_eq!(binding(action, cx), "Home+A");
            // One button alone is a shortcut too, unless another action's chord holds it.
            for one in ["Share", taken.split('+').next().unwrap()] {
                crate::hotkeys::record(action, window, cx);
                applied(Update::Recorded(one.into()), cx);
                assert_eq!(binding(action, cx), "Home+A, Share");
            }
            remove(action, "Home+A", cx);
            assert_eq!(binding(action, cx), "Share");
            remove(action, "Share", cx);
            assert_eq!(binding(action, cx), "");
        });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn listening_takes_the_most_buttons_held_together() {
        let (home, rb, a) = (button(0x13c), button(0x137), button(BTN_SOUTH));
        let mut peak = 0;
        assert_eq!(take(&mut peak, 0, a), None);
        assert_eq!(take(&mut peak, a, 0), Some(a), "one button pressed and let go");
        assert_eq!(take(&mut peak, a, 0), None, "down since before the listening");
        assert_eq!(peak, 0);
        assert_eq!(take(&mut peak, 0, home), None);
        assert_eq!(take(&mut peak, home, home | rb), None);
        assert_eq!(take(&mut peak, home | rb, home), Some(home | rb), "RB let go first");
        assert_eq!(peak, 0);
        assert_eq!(take(&mut peak, 0, home | rb), None);
        assert_eq!(take(&mut peak, home | rb, rb), Some(home | rb), "Home let go first");
    }

    #[test]
    #[cfg(windows)]
    fn xinput_buttons_are_the_chord_buttons() {
        assert_eq!(reader::buttons(0x0400 | 0x0200, 0, 0), chord("Home+RB"));
        assert_eq!(reader::buttons(0x0001, 31, 30), chord("Up+LT"), "a trigger counts once pulled past the threshold");
    }

    #[test]
    #[cfg(windows)]
    fn playstation_pads_are_told_by_their_path() {
        use reader::{Model, model};
        let cable = r"\\?\HID#VID_054C&PID_0CE6&MI_03#7&2b491f3b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let bluetooth = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#8&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!([cable, bluetooth].map(model), [Some(Model::DualSense); 2]);
        assert_eq!(model("hid#vid_054c&pid_0df2&mi_03#7"), Some(Model::DualSense), "the Edge");
        assert_eq!(["05c4", "09cc"].map(|id| model(&format!("hid#vid_054c&pid_{id}#1"))), [Some(Model::DualShock4); 2]);
        assert_eq!(["hid#vid_045e&pid_0ce6#1", "hid#vid_054c&pid_0268#1", "hid#vid_054c&pid", "hid#acpi0001"].map(model), [None; 4]);
    }

    #[test]
    #[cfg(windows)]
    fn playstation_reports_are_the_chord_buttons() {
        use reader::{Model, sony_buttons};
        // The three button bytes, in a report of that number and length.
        let read = |model, id: u8, len: usize, at: usize, bytes: [u8; 3]| {
            let mut report = vec![0xff; len];
            report[0] = id;
            report[at..at + 3].copy_from_slice(&bytes);
            sony_buttons(model, &report)
        };
        let places = [(Model::DualSense, 0x01, 64, 8), (Model::DualSense, 0x01, 78, 5), (Model::DualSense, 0x31, 78, 9), (Model::DualShock4, 0x01, 64, 5), (Model::DualShock4, 0x11, 547, 7)];
        for (model, id, len, at) in places {
            let read = |bytes| read(model, id, len, at, bytes);
            assert_eq!(read([0x08, 0, 0]), Some(0), "nothing held");
            assert_eq!(read([0x08, 0x12, 0]), Some(chord("Select+RB")));
            assert_eq!(read([0x08, 0xed, 0x01]), Some(chord("Home+Start+LB+LT+RT+L3+R3")));
            assert_eq!(read([0x28, 0, 0]), Some(chord("A")), "Cross");
            assert_eq!(read([0xd8, 0, 0x06]), Some(chord("B+X+Y")), "the touchpad and the microphone button have no name");
        }
        let hat = |way| read(Model::DualSense, 0x01, 64, 8, [way, 0, 0]).map(chord_text).unwrap();
        assert_eq!([0, 1, 2, 3, 4, 5, 6, 7].map(hat), ["Up", "Up+Right", "Right", "Down+Right", "Down", "Down+Left", "Left", "Up+Left"]);
        assert_eq!(sony_buttons(Model::DualSense, &[0x02; 64]), None, "another report");
        assert_eq!(sony_buttons(Model::DualSense, &[0x01, 0]), None, "cut short");
        assert_eq!(sony_buttons(Model::DualSense, &[]), None);
    }

    #[test]
    fn a_pad_is_a_device_with_the_south_button() {
        // An Xbox pad's key bitmap from sysfs and a keyboard's.
        let pad = "7cdb000000000000 0 0 0 0";
        let keyboard = "1000000000007 ff9f207ac14057ff febeffdfffefffff fffffffffffffffe";
        assert!(has_key(pad, BTN_SOUTH));
        assert!(has_key(pad, 0x13c));
        assert!(!has_key(pad, 0x132), "BTN_C");
        assert!(!has_key(keyboard, BTN_SOUTH));
        assert!(has_key(keyboard, 30), "KEY_A");
        assert!(!has_key("", BTN_SOUTH));
    }
}
