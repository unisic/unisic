// Game controllers: buttons held together on a pad run an action, so a clip can be saved
// without leaving the game. The port's own; the original reads no controller.
//
// Linux reads the evdev devices of the pads, opened plainly and never grabbed, like the
// recording's input capture: the game keeps every press. One thread blocks in poll on the
// pads, an inotify watch on /dev/input (a pad plugged in, or its access granted) and an
// eventfd that stops it. The kernel is asked to keep stick motion and scan codes from us,
// so the thread wakes for buttons and the d-pad only. Windows has no event to wait on:
// one thread asks XInput for the pads' buttons 30 times a second while a pad is there,
// and every 2 seconds for one plugged in. Elsewhere nothing is read and the settings
// show the rows disabled.
#![cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]

use crate::Action;
use gpui::{App, FocusHandle};
use unisic_kit::settings;

pub const ENABLED: &str = "gamepadEnabled";

/// The actions a pad can run and the settings that hold their chords.
const ACTIONS: [(Action, &str); 2] = [(Action::InstantReplay, "gamepadInstantReplay"), (Action::ReplayToggle, "gamepadReplayToggle")];

/// The setting that holds `action`'s pad chords, None for an action a pad cannot run.
pub fn setting(action: Action) -> Option<&'static str> {
    ACTIONS.iter().find(|(a, _)| *a == action).map(|(_, name)| *name)
}

const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const EV_MSC: u16 = 4;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;
const BTN_SOUTH: u16 = 0x130;
const BTN_DPAD_UP: u16 = 0x220;
const BTN_DPAD_DOWN: u16 = 0x221;
const BTN_DPAD_LEFT: u16 = 0x222;
const BTN_DPAD_RIGHT: u16 = 0x223;
/// struct input_event on a 64-bit kernel: a timeval, type, code, value.
const RECORD: usize = 24;

/// The buttons a chord can hold, in the order it is written, by their evdev code. The
/// names are the Xbox layout's: Home is the Xbox, PS or Home button, Select and Start the
/// two small ones (View and Menu, Create and Options), Share the Xbox Series one.
const BUTTONS: [(&str, u16); 18] = [
    ("Home", 0x13c),
    ("Select", 0x13a),
    ("Start", 0x13b),
    ("Share", 167),
    ("LB", 0x136),
    ("RB", 0x137),
    ("LT", 0x138),
    ("RT", 0x139),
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

/// "Home+RB" as a set of buttons; None for an unknown name or fewer than two buttons,
/// since one button alone would fire in the middle of a game.
fn parse_chord(text: &str) -> Option<u32> {
    let chord: u32 = text.split('+').try_fold(0, |chord, name| Some(chord | 1 << BUTTONS.iter().position(|b| b.0 == name.trim())?))?;
    (chord.count_ones() >= 2).then_some(chord)
}

fn chord_text(chord: u32) -> String {
    BUTTONS.iter().enumerate().filter(|(i, _)| chord >> i & 1 == 1).map(|(_, b)| b.0).collect::<Vec<_>>().join("+")
}

/// Every action's chords in the settings, the ones that do not parse left out.
fn chords(cx: &App) -> Vec<(Action, u32)> {
    let list = |name| settings::text(cx, name);
    ACTIONS.iter().flat_map(|&(action, name)| list(name).split(", ").filter_map(parse_chord).map(move |c| (action, c)).collect::<Vec<_>>()).collect()
}

/// One input_event as the buttons it touches and which of those are now down; None for
/// what no chord holds and for key repeats. A hat d-pad moves two buttons at once.
fn decode(record: &[u8]) -> Option<(u32, u32)> {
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
        _ => None,
    }
}

/// The first chord that the button just pressed completes; more buttons may be held.
fn fire(chords: &[(Action, u32)], held: u32, pressed: u32) -> Option<Action> {
    chords.iter().find(|(_, c)| c & pressed != 0 && c & held == *c).map(|(action, _)| *action)
}

/// While listening: the most buttons held together, taken when the first of them is let
/// go; a single button pressed and released starts over.
fn take(peak: &mut u32, before: u32, held: u32) -> Option<u32> {
    *peak |= held;
    if before & !held == 0 {
        return None;
    }
    let chord = std::mem::take(peak);
    (chord.count_ones() >= 2).then_some(chord)
}

/// Two devices that report one pad (Steam's virtual pad over the real one) press
/// the same chord at once: the second press is not a second clip.
const ECHO: std::time::Duration = std::time::Duration::from_millis(300);

/// What the buttons of a pad going from `before` to `held` do: a chord heard by a
/// listening row, or an action fired. Shared by the readers of both systems.
#[derive(Default)]
struct Chorder {
    peak: u32,
    last: Option<(Action, std::time::Instant)>,
}

impl Chorder {
    fn changed(&mut self, before: u32, held: u32, wish: &std::sync::Mutex<Wish>) {
        let mut wish = wish.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if wish.listening {
            crate::send(crate::Event::Pad(Update::Held(chord_text(held))));
            if let Some(chord) = take(&mut self.peak, before, held) {
                wish.listening = false;
                crate::send(crate::Event::Pad(Update::Recorded(chord_text(chord))));
            }
            return;
        }
        self.peak = 0;
        let Some(action) = fire(&wish.chords, held, held & !before) else { return };
        let now = std::time::Instant::now();
        if self.last.is_some_and(|(a, at)| a == action && now.duration_since(at) < ECHO) {
            return;
        }
        self.last = Some((action, now));
        crate::send(crate::Event::Action(action));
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
    /// The pads read now and the ones this account cannot open, by name.
    Status { connected: Vec<String>, blocked: Vec<String> },
    /// The listening recorder's buttons held so far, "Home+RB".
    Held(String),
    Recorded(String),
}

/// What the reader thread acts on, changed from the app thread.
#[derive(Default)]
struct Wish {
    chords: Vec<(Action, u32)>,
    listening: bool,
}

/// The add button of a pad row is listening for buttons.
pub struct Recording {
    pub action: Action,
    pub focus: FocusHandle,
    pub held: String,
    _blur: gpui::Subscription,
}

#[derive(Default)]
pub struct Gamepad {
    reader: Option<reader::Reader>,
    pub connected: Vec<String>,
    pub blocked: Vec<String>,
    pub recording: Option<Recording>,
}

impl Gamepad {
    /// Reading pads now: the setting is on and this system can.
    pub fn active(&self) -> bool {
        self.reader.is_some()
    }

    fn listen(&mut self, recording: Option<Recording>) {
        self.recording = recording;
        if let Some(reader) = &self.reader {
            reader.wish().listening = self.recording.is_some();
        }
    }
}

/// The settings changed: the reader starts, stops or takes the new chords.
pub(crate) fn sync(cx: &mut App) {
    if !settings::flag(cx, ENABLED) {
        cx.global_mut::<crate::Shell>().gamepad = Gamepad::default();
        return;
    }
    let chords = chords(cx);
    let pad = &mut cx.global_mut::<crate::Shell>().gamepad;
    match &pad.reader {
        Some(reader) => reader.wish().chords = chords,
        None => pad.reader = reader::Reader::start(Wish { chords, listening: pad.recording.is_some() }),
    }
}

pub(crate) fn applied(update: Update, cx: &mut App) {
    let pad = &mut cx.global_mut::<crate::Shell>().gamepad;
    // Sent before the reader stopped.
    if pad.reader.is_none() {
        return;
    }
    match update {
        Update::Status { connected, blocked } => (pad.connected, pad.blocked) = (connected, blocked),
        Update::Held(held) => {
            if let Some(recording) = &mut pad.recording {
                recording.held = held;
            }
        }
        Update::Recorded(chord) => {
            let Some(name) = pad.recording.take().and_then(|r| setting(r.action)) else { return };
            if let Some(list) = crate::hotkeys::with_added(&settings::text(cx, name), &chord) {
                settings::set(cx, name, list);
            }
        }
    }
}

/// Starts or stops listening on `action`'s add button; a click elsewhere ends it.
pub fn record(action: Action, window: &mut gpui::Window, cx: &mut App) {
    let again = cx.global::<crate::Shell>().gamepad.recording.as_ref().is_some_and(|r| r.action == action);
    let recording = (!again).then(|| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The pad is read whatever window is active, and the Home button itself often
        // raises another one (Steam, the desktop's overlay): only a click elsewhere in
        // this window ends it.
        let _blur = window.on_focus_out(&focus, cx, |_, window, cx| {
            if !window.is_window_active() {
                return;
            }
            cx.global_mut::<crate::Shell>().gamepad.listen(None);
            window.refresh();
        });
        Recording { action, focus, held: String::new(), _blur }
    });
    cx.global_mut::<crate::Shell>().gamepad.listen(recording);
    window.refresh();
}

/// UNISIC_GPUI_PAD_RECORD="instant-replay": starts that pad row's recorder, since a test
/// cannot click its add button; the buttons come from a pad, real or uinput.
pub fn dev_record(window: &mut gpui::Window, cx: &mut App) {
    let Ok(id) = std::env::var("UNISIC_GPUI_PAD_RECORD") else { return };
    match Action::from_id(&id).filter(|a| setting(*a).is_some()) {
        Some(action) => record(action, window, cx),
        None => eprintln!("UNISIC_GPUI_PAD_RECORD: no pad row {id:?}"),
    }
}

/// The chord list of `action`'s row without its `index`th chord.
pub fn remove(action: Action, index: usize, cx: &mut App) {
    if let Some(name) = setting(action) {
        let list = crate::hotkeys::without(&settings::text(cx, name), index);
        settings::set(cx, name, list);
    }
}

/// While a pad row listens, the keyboard is not its input: Escape, Backspace and Delete
/// end the listening, other keys do nothing.
pub(crate) fn observe_recording(cx: &mut App) {
    cx.intercept_keystrokes(|event, window, cx| {
        let pad = &mut cx.global_mut::<crate::Shell>().gamepad;
        if pad.recording.is_none() {
            return;
        }
        if matches!(event.keystroke.key.as_str(), "escape" | "backspace" | "delete") {
            pad.listen(None);
            window.refresh();
        }
        cx.stop_propagation();
    })
    .detach();
}

#[cfg(not(any(target_os = "linux", windows)))]
mod reader {
    use super::Wish;
    use std::sync::MutexGuard;

    pub enum Reader {}

    impl Reader {
        pub fn start(_: Wish) -> Option<Self> {
            None
        }

        pub fn wish(&self) -> MutexGuard<'_, Wish> {
            match *self {}
        }
    }
}

#[cfg(windows)]
mod reader {
    use super::*;
    use std::{
        sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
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
    /// An empty slot is slow to ask, so a pad plugged in is looked for this often.
    const LOOK: Duration = Duration::from_secs(2);
    const SLOTS: usize = 4;

    pub(super) fn buttons(buttons: u16, left_trigger: u8, right_trigger: u8) -> u32 {
        let pressed = XINPUT.iter().filter(|(mask, _)| buttons & mask != 0).map(|&(_, code)| code);
        let triggers = [(left_trigger, 0x138), (right_trigger, 0x139)].into_iter().filter(|(pull, _)| *pull > TRIGGER).map(|(_, code)| code);
        pressed.chain(triggers).filter_map(bit).fold(0, |held, b| held | b)
    }

    pub struct Reader {
        wish: Arc<Mutex<Wish>>,
        stop: Option<mpsc::Sender<()>>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Reader {
        /// None without XInput 1.4 (Windows 8 and later have it).
        pub fn start(wish: Wish) -> Option<Self> {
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
            let wish = Arc::new(Mutex::new(wish));
            let shared = wish.clone();
            let (stop, stopped) = mpsc::channel();
            let library = library as usize;
            let thread = thread::Builder::new()
                .name("gamepad".into())
                .spawn(move || {
                    run(get, &stopped, &shared);
                    // SAFETY: the thread was the only user of the library's function.
                    unsafe { FreeLibrary(library as HMODULE) };
                })
                .ok()?;
            Some(Self { wish, stop: Some(stop), thread: Some(thread) })
        }

        pub fn wish(&self) -> MutexGuard<'_, Wish> {
            self.wish.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            // The channel closed wakes the thread at once.
            self.stop.take();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn run(get: GetState, stopped: &mpsc::Receiver<()>, wish: &Mutex<Wish>) {
        let mut held: [Option<u32>; SLOTS] = [None; SLOTS];
        let mut chorder = Chorder::default();
        let mut told: Option<[bool; SLOTS]> = None;
        let mut looked: Option<Instant> = None;
        loop {
            let look = looked.is_none_or(|at| at.elapsed() >= LOOK);
            if look {
                looked = Some(Instant::now());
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
            let connected = held.map(|h| h.is_some());
            if told != Some(connected) {
                let names = (0..SLOTS).filter(|&i| connected[i]).map(|i| unisic_i18n::arg(unisic_i18n::tr("Controller %1"), &[&(i + 1)])).collect();
                crate::send(crate::Event::Pad(Update::Status { connected: names, blocked: Vec::new() }));
                told = Some(connected);
            }
            let wait = if connected.contains(&true) { POLL } else { LOOK };
            if !matches!(stopped.recv_timeout(wait), Err(mpsc::RecvTimeoutError::Timeout)) {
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
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        thread,
    };

    pub struct Reader {
        wish: Arc<Mutex<Wish>>,
        stop: File,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Reader {
        pub fn start(wish: Wish) -> Option<Self> {
            // SAFETY: eventfd has no preconditions; the result is checked and owned by the File.
            let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
            if fd < 0 {
                return None;
            }
            // SAFETY: fd is a fresh descriptor nobody else owns.
            let stop = unsafe { File::from_raw_fd(fd) };
            let woken = stop.try_clone().ok()?;
            let wish = Arc::new(Mutex::new(wish));
            let shared = wish.clone();
            let thread = thread::Builder::new().name("gamepad".into()).spawn(move || Watch::default().run(&woken, &shared)).ok()?;
            Some(Self { wish, stop, thread: Some(thread) })
        }

        pub fn wish(&self) -> MutexGuard<'_, Wish> {
            self.wish.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            // SAFETY: writes 8 bytes from a valid u64 to an eventfd.
            unsafe { libc::write(self.stop.as_raw_fd(), (&1u64 as *const u64).cast(), 8) };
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
    }

    #[derive(Default)]
    struct Watch {
        pads: Vec<Pad>,
        blocked: Vec<String>,
        told: Option<(Vec<String>, Vec<String>)>,
        chorder: Chorder,
    }

    impl Watch {
        fn run(mut self, stop: &File, wish: &Mutex<Wish>) {
            let notify = watch_dir();
            let mut fds: Vec<libc::pollfd> = Vec::new();
            let mut buf = [0u8; RECORD * 64];
            self.scan();
            loop {
                self.tell();
                let fixed = [stop.as_raw_fd(), notify.as_ref().map_or(-1, AsRawFd::as_raw_fd)];
                fds.clear();
                fds.extend(fixed.into_iter().chain(self.pads.iter().map(|p| p.file.as_raw_fd())).map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }));
                // SAFETY: fds is a valid array of its own length.
                let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
                if ready < 0 {
                    if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                        continue;
                    }
                    return;
                }
                if fds[0].revents != 0 {
                    return;
                }
                // Back to front, so removing a pad leaves the indices before it alone.
                for i in (0..self.pads.len()).rev() {
                    let revents = fds[i + 2].revents;
                    if revents == 0 {
                        continue;
                    }
                    let gone = revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
                        || match self.pads[i].file.read(&mut buf) {
                            Ok(got) => {
                                buf[..got].as_chunks::<RECORD>().0.iter().for_each(|record| self.input(i, record, wish));
                                false
                            }
                            Err(e) => !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
                        };
                    if gone {
                        self.pads.remove(i);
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

        fn input(&mut self, i: usize, record: &[u8], wish: &Mutex<Wish>) {
            let Some((touched, down)) = decode(record) else { return };
            let pad = &mut self.pads[i];
            let before = pad.held;
            pad.held = before & !touched | down;
            let held = pad.held;
            if held != before {
                self.chorder.changed(before, held, wish);
            }
        }

        /// Opens the pads in /dev/input not open yet; the ones it may not open are blocked.
        fn scan(&mut self) {
            self.blocked.clear();
            let Ok(dir) = std::fs::read_dir("/dev/input") else { return };
            for entry in dir.flatten() {
                let Some(node) = entry.file_name().to_str().filter(|n| n.starts_with("event")).map(str::to_owned) else { continue };
                if self.pads.iter().any(|p| p.node == node) {
                    continue;
                }
                let sys = Path::new("/sys/class/input").join(&node).join("device");
                let Ok(caps) = std::fs::read_to_string(sys.join("capabilities/key")) else { continue };
                if !has_key(&caps, BTN_SOUTH) {
                    continue;
                }
                let name = std::fs::read_to_string(sys.join("name")).map_or_else(|_| node.clone(), |n| n.trim().to_owned());
                match std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(entry.path()) {
                    Ok(file) => {
                        quiet(&file);
                        self.pads.push(Pad { node, name, file, held: 0 });
                    }
                    Err(e) if e.kind() == ErrorKind::PermissionDenied => self.blocked.push(name),
                    Err(_) => {}
                }
            }
        }

        /// The app hears about the pads when the list changed.
        fn tell(&mut self) {
            let names = |list: &mut Vec<String>| {
                list.sort();
                list.dedup();
                std::mem::take(list)
            };
            let now = (names(&mut self.pads.iter().map(|p| p.name.clone()).collect()), names(&mut self.blocked.clone()));
            if self.told.as_ref() != Some(&now) {
                crate::send(crate::Event::Pad(Update::Status { connected: now.0.clone(), blocked: now.1.clone() }));
                self.told = Some(now);
            }
        }
    }

    /// Keeps the sticks, the analog triggers and the scan codes from this reader
    /// (EVIOCSMASK): a moved stick does not wake the thread. Only the hat d-pad stays.
    fn quiet(file: &File) {
        #[repr(C)]
        struct InputMask {
            kind: u32,
            codes_size: u32,
            codes_ptr: u64,
        }
        let hats: u64 = 1 << ABS_HAT0X | 1 << ABS_HAT0Y;
        for (kind, codes) in [(EV_ABS, Some(&hats)), (EV_MSC, None)] {
            let mask = InputMask { kind: kind.into(), codes_size: if codes.is_some() { 8 } else { 0 }, codes_ptr: codes.map_or(0, |c| c as *const u64 as u64) };
            // EVIOCSMASK = _IOW('E', 0x93, struct input_mask). An older kernel without it
            // only wakes the thread more often.
            // SAFETY: the ioctl reads one input_mask and the 8 bytes it points to, both alive here.
            unsafe { libc::ioctl(file.as_raw_fd(), 0x4010_4593, &mask) };
        }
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
        let (home, a) = (button(0x13c), button(BTN_SOUTH));
        assert_eq!(record(EV_KEY, BTN_SOUTH, 1).len(), RECORD);
        assert_eq!(decode(&record(EV_KEY, BTN_SOUTH, 1)), Some((a, a)));
        assert_eq!(decode(&record(EV_KEY, BTN_SOUTH, 0)), Some((a, 0)));
        assert_eq!(decode(&record(EV_KEY, 0x13c, 1)), Some((home, home)));
        assert_eq!(decode(&record(EV_KEY, BTN_SOUTH, 2)), None, "auto-repeat");
        assert_eq!(decode(&record(EV_KEY, 30, 1)), None, "a keyboard key");
        assert_eq!(decode(&record(EV_ABS, 0, 300)), None, "a stick");
        assert_eq!(decode(&record(0, 0, 0)), None, "SYN_REPORT");
        let (left, right) = (button(BTN_DPAD_LEFT), button(BTN_DPAD_RIGHT));
        assert_eq!(decode(&record(EV_ABS, ABS_HAT0X, -1)), Some((left | right, left)));
        assert_eq!(decode(&record(EV_ABS, ABS_HAT0X, 1)), Some((left | right, right)));
        assert_eq!(decode(&record(EV_ABS, ABS_HAT0X, 0)), Some((left | right, 0)));
        let (up, down) = (button(BTN_DPAD_UP), button(BTN_DPAD_DOWN));
        assert_eq!(decode(&record(EV_ABS, ABS_HAT0Y, -1)), Some((up | down, up)));
        assert_eq!(decode(&record(EV_KEY, BTN_DPAD_DOWN, 1)), Some((down, down)), "a d-pad of buttons");
    }

    #[test]
    fn chords_read_and_write_in_one_order() {
        assert_eq!(chord_text(chord("RB+Home")), "Home+RB");
        assert_eq!(chord_text(chord("Select + Start + Up")), "Select+Start+Up");
        assert_eq!(parse_chord("A"), None, "one button");
        assert_eq!(parse_chord("Home+Turbo"), None);
        assert_eq!(parse_chord(""), None);
        assert_eq!(parse_chord("Home+Home"), None, "still one button");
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
    fn listening_takes_the_most_buttons_held_together() {
        let (home, rb, a) = (button(0x13c), button(0x137), button(BTN_SOUTH));
        let mut peak = 0;
        assert_eq!(take(&mut peak, 0, a), None);
        assert_eq!(take(&mut peak, a, 0), None, "one button pressed and let go");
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
