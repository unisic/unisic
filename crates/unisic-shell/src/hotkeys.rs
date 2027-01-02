// Global hotkeys, after unisic/src/hotkeys and AppContext::defineHotkeys: XGrabKey on an
// X11 session without KGlobalAccel, KGlobalAccel over D-Bus under KWin, the
// GlobalShortcuts portal elsewhere, RegisterHotKey on Windows. The desktop's answer is the truth: what it reports
// bound is what the settings show and what gets stored, in the settings file under the
// original's hotkey names (`Action::setting`). The defaults are the original's
// (HotkeyDefaults.h); "" in the file is an action left unbound.

use unisic_i18n::{arg, tr};
use crate::{Action, keys};
use gpui::{App, FocusHandle};
use std::{collections::HashMap, sync::mpsc};
use unisic_kit::settings;

/// The emergency stop's setting, which has no row.
const STOP: &str = "hotkeyEmergencyStop";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backend {
    /// Still probing, or this desktop has no way to bind a global key.
    None,
    /// XGrabKey on the X server, AppContext's UNISIC_HOTKEY_NATIVE_BACKEND.
    X11,
    KGlobalAccel,
    Portal,
    /// RegisterHotKey, the same define's "win32".
    Win32,
    /// RegisterEventHotKey on macOS: no Accessibility permission needed.
    Carbon,
}

#[derive(Debug)]
pub enum Update {
    Backend(Backend),
    /// The desktop's word on one action: the keys it holds now, and why a wished key
    /// is missing or dead.
    Bound { action: Action, keys: String, conflict: Option<String> },
    /// A chord the listening recorder gets from outside the window's key events:
    /// Print Screen on Windows, which has no key press there.
    Recorded(String),
}

/// The add button of one row is listening for a chord.
pub struct Recording {
    pub action: Action,
    /// Keyboard focus sits here while it listens; losing it ends the recording.
    pub focus: FocusHandle,
    /// The modifiers or controller buttons held so far, "Meta+Shift".
    pub held: String,
    /// `held` are a controller's.
    pad: bool,
    _blur: gpui::Subscription,
}

/// AppContext::hotkeyBackend, "(none)" while probing or with no way to bind.
pub fn backend_name(cx: &App) -> &'static str {
    match cx.try_global::<crate::Shell>().map(|shell| shell.hotkeys.backend) {
        Some(Backend::X11) => "x11",
        Some(Backend::KGlobalAccel) => "kglobalaccel",
        Some(Backend::Portal) => "portal",
        Some(Backend::Win32) => "win32",
        Some(Backend::Carbon) => "carbon",
        _ => "(none)",
    }
}

pub struct Hotkeys {
    pub backend: Backend,
    /// Portable chord lists ("Meta+Shift+1, Print") by action; absent is unassigned.
    pub bindings: HashMap<Action, String>,
    /// Why an action's key does not work, shown on its row.
    pub conflicts: HashMap<Action, String>,
    pub recording: Option<Recording>,
    /// The emergency stop's chord as last asked for (`hotkeyEmergencyStop`).
    stop: String,
    /// The stored chords the desktop refused whole. They stay stored, for the next start,
    /// and are not asked for again before they change.
    refused: HashMap<Action, String>,
    tx: Option<mpsc::Sender<Cmd>>,
}

enum Cmd {
    /// Bind exactly these chords (the user's edit), "" unbinds.
    Set(Action, String),
    /// Several sets follow: KGlobalAccel, which takes them one by one, first lets go of
    /// the chords these actions lose, so one can move between two of ours.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Free(Vec<(Action, String)>),
    /// The portal lost our session: Some is that session's Closed signal, None a new
    /// portal process on the bus.
    Rebind(Option<String>),
    /// A recorder started or stopped listening (AppContext::setShortcutRecording).
    Listening(bool),
    /// A grabbed X11 key went down: its keycode and modifiers.
    Pressed(u8, u16),
}

impl Hotkeys {
    /// `desktop` false binds nothing: the rows show the stored keys, disabled.
    pub(crate) fn start(desktop: bool, cx: &App) -> Self {
        let stored = Action::HOTKEYS.into_iter().filter_map(|a| Some((a, settings::text(cx, a.setting()?))));
        let bindings: HashMap<Action, String> = stored.filter(|(_, keys)| !keys.is_empty()).collect();
        let stop = settings::text(cx, STOP);
        #[cfg(any(target_os = "linux", windows))]
        let tx = desktop.then(|| {
            let (tx, rx) = mpsc::channel();
            let mut stored = bindings.clone();
            if !stop.is_empty() {
                stored.insert(Action::StopRecording, stop.clone());
            }
            #[cfg(windows)]
            std::thread::spawn(move || win32::run(stored, rx));
            #[cfg(target_os = "linux")]
            let again = tx.clone();
            // The original's X11Hotkeys::isAvailable: the app itself runs on X11.
            #[cfg(target_os = "linux")]
            let x11 = cx.compositor_name() == "X11";
            #[cfg(target_os = "linux")]
            std::thread::spawn(move || linux::run(stored, x11, rx, again));
            tx
        });
        // Carbon wants the main thread, which this is: no thread and no channel.
        #[cfg(target_os = "macos")]
        if desktop {
            let mut stored = bindings.clone();
            if !stop.is_empty() {
                stored.insert(Action::StopRecording, stop.clone());
            }
            carbon::start(stored);
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        let tx = {
            let _ = desktop;
            None
        };
        Self { backend: Backend::None, bindings, conflicts: HashMap::new(), recording: None, stop, refused: HashMap::new(), tx }
    }

    pub(crate) fn apply(&mut self, update: Update) {
        match update {
            Update::Backend(backend) => self.backend = backend,
            Update::Bound { action, keys, conflict } => {
                // The daemon reorders alternates in its replies: a reorder is not an edit,
                // the user's chip order stays.
                if keys.is_empty() {
                    self.bindings.remove(&action);
                } else if !keys::same(&keys::parse(self.binding(action)), &keys::parse(&keys)) {
                    self.bindings.insert(action, keys);
                }
                match conflict {
                    Some(text) => self.conflicts.insert(action, text),
                    None => self.conflicts.remove(&action),
                };
            }
            Update::Recorded(chord) => {
                if self.recording.is_some() {
                    self.recorded(&chord);
                }
            }
        }
    }

    /// The listening recorder's row takes `chord` and the recorder ends.
    fn recorded(&mut self, chord: &str) {
        if let Some(recording) = &self.recording
            && let Some(list) = with_added(self.binding(recording.action), chord)
        {
            self.set(recording.action, list);
        }
        self.listen(None);
    }

    pub fn binding(&self, action: Action) -> &str {
        self.bindings.get(&action).map_or("", String::as_str)
    }

    /// The user's edit of one row. The row changes when the desktop answers.
    pub fn set(&self, action: Action, list: String) {
        #[cfg(target_os = "macos")]
        if carbon::set(action, &list) {
            return;
        }
        // No backend to ask (none on this desktop, or its thread gave up): the chord is
        // stored as recorded, for the desktop shortcut stores to bind.
        let sent = self.tx.as_ref().is_some_and(|tx| tx.send(Cmd::Set(action, list.clone())).is_ok());
        if !sent {
            crate::send(crate::Event::Hotkeys(Update::Bound { action, keys: list, conflict: None }));
        }
    }

    /// "Apply hotkeys": asserts every stored binding again, a cleared one as unbound.
    pub fn apply_all(&self) {
        for action in Action::HOTKEYS {
            self.set(action, self.binding(action).to_owned());
        }
    }

    /// Starts or ends a recorder. The X11 grabs take a bound chord before any window
    /// sees it, so they let go while one listens.
    fn listen(&mut self, recording: Option<Recording>) {
        if self.recording.is_some() != recording.is_some()
            && let Some(tx) = &self.tx
        {
            let _ = tx.send(Cmd::Listening(recording.is_some()));
        }
        #[cfg(windows)]
        win32::relay_print(recording.is_some());
        #[cfg(target_os = "macos")]
        carbon::listening(recording.is_some());
        crate::gamepad::LISTENING.store(recording.is_some(), std::sync::atomic::Ordering::Relaxed);
        self.recording = recording;
    }
}

/// The desktop answered: the settings take what is bound now, which may be less than
/// was asked for.
pub(crate) fn applied(update: Update, cx: &mut App) {
    let action = match &update {
        Update::Bound { action, .. } => Some(*action),
        Update::Backend(_) | Update::Recorded(_) => None,
    };
    let refused = matches!(&update, Update::Bound { keys, conflict: Some(_), .. } if keys.is_empty());
    cx.global_mut::<crate::Shell>().hotkeys.apply(update);
    if let Some((action, name)) = action.and_then(|a| Some((a, a.setting()?))) {
        if refused {
            let wished = settings::text(cx, name);
            cx.global_mut::<crate::Shell>().hotkeys.refused.insert(action, wished);
            return;
        }
        let hotkeys = &mut cx.global_mut::<crate::Shell>().hotkeys;
        hotkeys.refused.remove(&action);
        let keys = hotkeys.binding(action).to_owned();
        settings::set(cx, name, keys);
    }
}

/// The settings changed under the shell (an import, another row): binds what they name.
pub(crate) fn sync(cx: &mut App) {
    let stop = settings::text(cx, STOP);
    let hotkeys = &mut cx.global_mut::<crate::Shell>().hotkeys;
    // Against what was asked, not the desktop's answer: a refused stop is not pushed again
    // on every settings change.
    let mut changed = Vec::new();
    if hotkeys.stop != stop {
        changed.push((Action::StopRecording, stop.clone()));
        hotkeys.stop = stop;
    }
    let hotkeys = &cx.global::<crate::Shell>().hotkeys;
    for action in Action::HOTKEYS {
        let wished = action.setting().map(|name| settings::text(cx, name)).unwrap_or_default();
        if hotkeys.binding(action) != wished && hotkeys.refused.get(&action) != Some(&wished) {
            changed.push((action, wished));
        }
    }
    if changed.len() > 1
        && let Some(tx) = &hotkeys.tx
    {
        let _ = tx.send(Cmd::Free(changed.clone()));
    }
    for (action, wished) in changed {
        hotkeys.set(action, wished);
    }
}

/// What a bind check found: a line per action, how many were unbound, how many conflict.
pub struct BindStatus {
    pub lines: Vec<String>,
    pub unbound: usize,
    pub conflicts: usize,
}

/// AppContext::hotkeyBindStatus over the desktop's last answers: `wished` is what was
/// bound before every key was asserted again.
pub fn bind_status(wished: &HashMap<Action, String>, now: &Hotkeys) -> BindStatus {
    let mut status = BindStatus { lines: Vec::new(), unbound: 0, conflicts: 0 };
    for action in Action::HOTKEYS {
        let (id, keys) = (action.id(), now.binding(action));
        let stored = wished.get(&action).map_or("", String::as_str);
        status.lines.push(if let Some(why) = now.conflicts.get(&action) {
            status.conflicts += 1;
            format!("{id}: CONFLICT {why}")
        } else if keys.is_empty() && !stored.is_empty() {
            status.unbound += 1;
            format!("{id}: UNBOUND (stored {stored})")
        } else {
            format!("{id}: {}", if keys.is_empty() { "(none)" } else { keys })
        });
    }
    status
}

/// The bind check with its heal: every stored key is asserted again in KGlobalAccel,
/// as "Apply hotkeys" does, and the daemon's answers are read. None on another backend.
pub fn verify(cx: &mut App) -> gpui::Task<Option<BindStatus>> {
    let hotkeys = &cx.global::<crate::Shell>().hotkeys;
    if hotkeys.backend != Backend::KGlobalAccel {
        return gpui::Task::ready(None);
    }
    let wished = hotkeys.bindings.clone();
    hotkeys.apply_all();
    cx.spawn(async move |cx| {
        // ponytail: the daemon's answers carry no end mark; twenty local calls fit in this.
        cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
        cx.update(|cx| Some(bind_status(&wished, &cx.global::<crate::Shell>().hotkeys)))
    })
}

/// The chord list with `chord` added, None when it is there already or the row is full.
pub fn with_added(list: &str, chord: &str) -> Option<String> {
    let mut chords: Vec<&str> = list.split(", ").filter(|c| !c.is_empty()).collect();
    if chords.contains(&chord) || chords.len() >= 4 {
        return None;
    }
    chords.push(chord);
    Some(chords.join(", "))
}

pub fn without(list: &str, index: usize) -> String {
    let chords: Vec<&str> = list.split(", ").filter(|c| !c.is_empty()).enumerate().filter(|(i, _)| *i != index).map(|(_, c)| c).collect();
    chords.join(", ")
}

/// While a recorder listens, the next key press is its chord and nothing else sees it
/// (UShortcutRecorder's Keys.onPressed). Escape, Backspace and Delete leave the row as
/// it was.
pub(crate) fn observe_recording(cx: &mut App) {
    cx.intercept_keystrokes(|event, window, cx| {
        let keys_shown = crate::binder::keys_shown(cx);
        let hotkeys = &mut cx.global_mut::<crate::Shell>().hotkeys;
        if hotkeys.recording.is_none() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let plain = !event.keystroke.modifiers.modified();
        if !(plain && matches!(key, "escape" | "backspace" | "delete")) {
            #[cfg(target_os = "macos")]
            let chord = keys::from_keystroke(&carbon::with_shift(&event.keystroke), carbon::NO_US_PLACE);
            #[cfg(windows)]
            let chord = keys::from_keystroke(&win32::with_shift(&event.keystroke, event.scan_code), event.scan_code);
            #[cfg(not(any(windows, target_os = "macos")))]
            let chord = keys::from_keystroke(&event.keystroke, event.scan_code);
            let Some(chord) = chord.filter(|_| keys_shown) else {
                // A key that cannot be bound: keep listening, like the original.
                return cx.stop_propagation();
            };
            hotkeys.recorded(&chord);
        } else {
            hotkeys.listen(None);
        }
        cx.stop_propagation();
        window.refresh();
    })
    .detach();
}

/// Starts or stops listening on `action`'s add button.
pub fn record(action: Action, window: &mut gpui::Window, cx: &mut App) {
    let again = cx.global::<crate::Shell>().hotkeys.recording.as_ref().is_some_and(|r| r.action == action);
    let recording = (!again).then(|| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // UShortcutRecorder's onActiveFocusChanged: a click elsewhere ends it.
        let _blur = window.on_focus_out(&focus, cx, |_, window, cx| {
            // A controller's Home button often raises another window (Steam, the desktop's
            // overlay) in the middle of its chord.
            if !window.is_window_active() && cx.global::<crate::Shell>().hotkeys.recording.as_ref().is_some_and(|r| r.pad) {
                return;
            }
            cx.global_mut::<crate::Shell>().hotkeys.listen(None);
            window.refresh();
        });
        Recording { action, focus, held: String::new(), pad: false, _blur }
    });
    cx.global_mut::<crate::Shell>().hotkeys.listen(recording);
    window.refresh();
}

/// The listening recorder's label follows the modifiers as they go down and up.
pub fn modifiers_changed(modifiers: &gpui::Modifiers, window: &mut gpui::Window, cx: &mut App) {
    if let Some(recording) = &mut cx.global_mut::<crate::Shell>().hotkeys.recording {
        (recording.held, recording.pad) = (keys::held(modifiers), false);
        window.refresh();
    }
}

/// The buttons held on a controller while a recorder listens. All let go in another
/// window, without a chord, end it like a click elsewhere.
pub(crate) fn pad_held(held: String, cx: &mut App) {
    let away = held.is_empty() && cx.active_window().is_none();
    let hotkeys = &mut cx.global_mut::<crate::Shell>().hotkeys;
    let Some(recording) = &mut hotkeys.recording else { return };
    (recording.pad, recording.held) = (!held.is_empty(), held);
    if away {
        hotkeys.listen(None);
    }
}

/// A controller or mouse chord was heard: the recorder ends, and its row is the one to
/// take it.
pub(crate) fn recorded_elsewhere(cx: &mut App) -> Option<Action> {
    let hotkeys = &mut cx.global_mut::<crate::Shell>().hotkeys;
    let action = hotkeys.recording.as_ref()?.action;
    hotkeys.listen(None);
    Some(action)
}

/// `action`'s shortcuts and their recorder: the keys, then the controller and mouse buttons.
/// `name` describes the chips and the recorder to a screen reader.
pub fn shortcuts(id: impl Into<gpui::ElementId>, action: Action, name: String, cx: &App) -> gpui::Stateful<gpui::Div> {
    use gpui::{InteractiveElement, ParentElement, Styled, prelude::FluentBuilder};
    let hotkeys = cx.try_global::<crate::Shell>().map(|s| &s.hotkeys);
    let keys = hotkeys.filter(|_| crate::binder::keys_shown(cx)).map_or("", |h| h.binding(action));
    let recording = hotkeys.and_then(|h| h.recording.as_ref()).filter(|r| r.action == action);
    let split = |list: &str| list.split(", ").filter(|k| !k.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let (keys, buttons) = (split(keys), split(&crate::gamepad::binding(action, cx)));
    let chips = keys.iter().map(|k| (false, k.clone().into())).chain(buttons.iter().map(|b| (!crate::mouse::is_chord(b), crate::mouse::label(b).into()))).collect();
    let count = keys.len();
    unisic_kit::kit::shortcut_list(
        id,
        chips,
        name,
        recording.map(|r| (&r.focus, r.held.as_str())),
        move |window, cx| record(action, window, cx),
        move |&i, _, cx| {
            if i >= count {
                return crate::gamepad::remove(action, &buttons[i - count], cx);
            }
            let hotkeys = &cx.global::<crate::Shell>().hotkeys;
            hotkeys.set(action, without(hotkeys.binding(action), i));
        },
    )
    .on_modifiers_changed(|e, window, cx| modifiers_changed(&e.modifiers, window, cx))
    // Wherever the pointer is, and before a scroll view takes the wheel click.
    .when(recording.is_some(), |d| {
        d.child(
            gpui::canvas(
                |_, _, _| {},
                |_, _, window, _| {
                    window.on_mouse_event(|e: &gpui::MouseDownEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Capture {
                            crate::mouse::record(e, window, cx);
                        }
                    })
                },
            )
            .absolute()
            .size_0(),
        )
    })
}

/// UNISIC_HOTKEY_RECORD="capture-region=super-shift-f9": starts that row's recorder and
/// presses the chord inside the app, since a test cannot press keys on the desktop.
/// "capture-region=" only starts the recorder.
pub fn dev_record(window: &mut gpui::Window, cx: &mut App) {
    // Leaked once per run: gpui parses keystrokes only from 'static text.
    let Ok(spec) = std::env::var("UNISIC_HOTKEY_RECORD").map(|s| &*s.leak()) else { return };
    let parsed = spec.split_once('=').and_then(|(id, key)| Some((Action::from_id(id)?, key)));
    let Some((action, key)) = parsed else { return eprintln!("UNISIC_HOTKEY_RECORD: expected <action id>=<gpui keystroke>, got {spec:?}") };
    record(action, window, cx);
    // No keystroke leaves the recorder listening, to look at.
    match gpui::Keystroke::parse(key) {
        Ok(keystroke) => drop(window.dispatch_keystroke(keystroke, cx)),
        Err(_) if key.is_empty() => {}
        Err(e) => eprintln!("UNISIC_HOTKEY_RECORD: {e}"),
    }
}

/// A key some other program holds, when the desktop cannot say which one.
pub(crate) fn taken_elsewhere(action: Action, k: &str) -> String {
    if action == Action::StopRecording {
        arg(tr("The emergency stop %1 is taken by another application and cannot be changed here. Free it in that application."), &[&k])
    } else {
        arg(tr("%1 is taken by another application. Pick another key."), &[&k])
    }
}

/// Why none of `action`'s chords work: another application has them, or `reached` is false
/// and no key here types them.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn refusal(action: Action, k: &str, reached: bool) -> String {
    if reached { taken_elsewhere(action, k) } else { arg(tr("No key on this keyboard layout types %1. Pick another key."), &[&k]) }
}

/// The chord of a macOS key code and its Carbon modifiers, for an import.
pub fn mac_chord(code: u32, mods: u32) -> Option<String> {
    #[cfg(target_os = "macos")]
    return carbon::named(code, mods);
    #[cfg(not(target_os = "macos"))]
    keys::from_mac(code, mods, |_| None)
}

/// What is grabbed: everything, or the emergency stop alone while a recorder
/// listens, so the chord it waits for reaches the window.
fn wanted(bindings: &HashMap<Action, String>, listening: bool) -> HashMap<Action, String> {
    bindings.iter().filter(|(a, _)| !listening || **a == Action::StopRecording).map(|(a, k)| (*a, k.clone())).collect()
}

/// X11Hotkeys::bind on Windows: hands every chord of `bindings` to `register` under an
/// id of its own, from 1 up. The ids by action, and the actions none of whose chords
/// work: no virtual key, refused, or a bare Print Screen while the Snipping Tool owns
/// that key (it registers and never fires, and starts to the moment the user turns the
/// switch off).
#[cfg(any(windows, test))]
fn win32_bind(bindings: &HashMap<Action, String>, snipping: bool, layout: impl Fn(char) -> Option<(u32, bool)>, mut register: impl FnMut(i32, u32, u32) -> bool) -> (HashMap<i32, Action>, Vec<Action>) {
    let (mut ids, mut refused) = (HashMap::new(), Vec::new());
    for (&action, list) in bindings {
        let mut ok = false;
        for (vk, mods) in keys::win32(list, &layout) {
            let id = ids.len() as i32 + 1;
            if register(id, mods, vk) {
                ids.insert(id, action);
                ok |= !(mods == 0 && vk == keys::VK_SNAPSHOT && snipping);
            }
        }
        if !ok {
            refused.push(action);
        }
    }
    (ids, refused)
}

/// RegisterEventHotKey, as the global-hotkey crate and most Mac utilities bind keys.
/// Everything here runs on the main thread: Carbon is not thread-safe, and the pressed
/// events arrive through the application's event loop, which gpui runs there.
#[cfg(target_os = "macos")]
mod carbon {
    use super::{Backend, Update, refusal, wanted};
    use crate::{Action, Event, keys, send};
    use std::{cell::RefCell, collections::HashMap, ffi::c_void, ptr::null_mut};

    type OSStatus = i32;
    type Ref = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventHotKeyID {
        signature: u32,
        id: u32,
    }

    #[repr(C)]
    struct EventTypeSpec {
        class: u32,
        kind: u32,
    }

    type Handler = extern "C" fn(call: Ref, event: Ref, data: *mut c_void) -> OSStatus;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> Ref;
        fn InstallEventHandler(target: Ref, handler: Handler, count: usize, list: *const EventTypeSpec, data: *mut c_void, out: *mut Ref) -> OSStatus;
        fn RegisterEventHotKey(code: u32, modifiers: u32, id: EventHotKeyID, target: Ref, options: u32, out: *mut Ref) -> OSStatus;
        fn UnregisterEventHotKey(hotkey: Ref) -> OSStatus;
        fn GetEventParameter(event: Ref, name: u32, wanted: u32, actual: *mut u32, size: usize, actual_size: *mut usize, data: *mut c_void) -> OSStatus;
        fn TISCopyCurrentKeyboardLayoutInputSource() -> Ref;
        fn TISGetInputSourceProperty(source: Ref, key: *const c_void) -> Ref;
        fn UCKeyTranslate(layout: *const c_void, code: u16, action: u16, modifiers: u32, keyboard: u32, options: u32, dead: *mut u32, max: usize, len: *mut usize, out: *mut u16) -> OSStatus;
        fn LMGetKbdType() -> u8;
        static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataGetBytePtr(data: Ref) -> *const c_void;
        fn CFRelease(object: Ref);
    }

    /// A scan code no US key has: gpui gives none here, and `with_shift` has already named
    /// the key itself, so no symbol may be read as a US digit with Shift.
    pub const NO_US_PLACE: u32 = 0xffff;

    /// The character keys of the active layout: what each types, its code, and whether with
    /// Shift. Plain ones first. Main thread only, like everything of this API.
    fn layout_keys() -> Vec<(char, u32, bool)> {
        let (none, command, shift) = (0, 1, 2);
        let mut keys = Vec::new();
        unsafe {
            let source = TISCopyCurrentKeyboardLayoutInputSource();
            if source.is_null() {
                return keys;
            }
            let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
            let layout = if data.is_null() { std::ptr::null() } else { CFDataGetBytePtr(data) };
            if !layout.is_null() {
                let keyboard = u32::from(LMGetKbdType());
                let types = |code: u16, modifiers: u32| -> Option<char> {
                    let (mut dead, mut out) = (0, [0u16; 4]);
                    let mut press = |code| {
                        let mut len = 0;
                        (UCKeyTranslate(layout, code, 0, modifiers, keyboard, 0, &mut dead, out.len(), &mut len, out.as_mut_ptr()) == 0).then_some(len)
                    };
                    let mut len = press(code)?;
                    if len == 0 {
                        // A dead key: the space after it gives its own character.
                        len = press(SPACE)?;
                    }
                    let text = String::from_utf16(out.get(..len)?).ok()?;
                    let mut chars = text.chars();
                    chars.next().filter(|c| chars.next().is_none() && !c.is_control() && !c.is_whitespace()).map(keys::capital)
                };
                for with_shift in [false, true] {
                    // The main block, up to kVK_ANSI_Grave, and not its keys that type nothing.
                    for code in (0..=0x32).filter(|code| !matches!(code, 0x24 | 0x30 | 0x31)) {
                        // A layout of other letters has the Latin ones under Command, which is
                        // how gpui names its keys too.
                        let plain = types(code, none);
                        let latin = types(code, command).filter(|c| c.is_ascii_alphabetic() && plain.is_some_and(|p| !p.is_ascii()));
                        if let Some(c) = if with_shift { types(code, shift) } else { latin.or(plain) } {
                            keys.push((c, u32::from(code), with_shift));
                        }
                    }
                }
            }
            CFRelease(source);
        }
        keys
    }

    const SPACE: u16 = 0x31;

    fn place(keys: &[(char, u32, bool)], c: char) -> Option<(u32, bool)> {
        keys.iter().find(|(typed, ..)| *typed == c).map(|(_, code, shift)| (*code, *shift))
    }

    /// `keys::from_mac` on the layout the keys were bound with last: an import reads its file
    /// off the main thread.
    pub fn named(code: u32, mods: u32) -> Option<String> {
        let keys = LAYOUT.lock().unwrap();
        keys::from_mac(code, mods, |c| place(&keys, c))
    }

    /// gpui names a symbol key pressed with Shift by what Shift makes of it, and drops the
    /// Shift. The chord is the key itself with Shift, which is what gets registered.
    pub fn with_shift(k: &gpui::Keystroke) -> gpui::Keystroke {
        let mut k = k.clone();
        let event = objc2::MainThreadMarker::new().and_then(|main| objc2_app_kit::NSApplication::sharedApplication(main).currentEvent());
        if let Some(event) = event.filter(|event| event.r#type() == objc2_app_kit::NSEventType::KeyDown && event.modifierFlags().contains(objc2_app_kit::NSEventModifierFlags::Shift) && !k.modifiers.shift)
            && let Some((c, ..)) = layout_keys().into_iter().find(|(_, code, shift)| *code == u32::from(event.keyCode()) && !shift)
        {
            k.key = c.to_string();
            k.modifiers.shift = true;
        }
        k
    }

    static LAYOUT: std::sync::Mutex<Vec<(char, u32, bool)>> = std::sync::Mutex::new(Vec::new());

    const SIGNATURE: u32 = u32::from_be_bytes(*b"unsc");
    const CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
    const HOT_KEY_PRESSED: u32 = 5;
    const PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
    const TYPE_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");

    #[derive(Default)]
    struct State {
        bindings: HashMap<Action, String>,
        listening: bool,
        /// What is registered now: the refs, and the action of each id.
        refs: Vec<Ref>,
        ids: HashMap<u32, Action>,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    extern "C" fn pressed(_call: Ref, event: Ref, _data: *mut c_void) -> OSStatus {
        let mut id = EventHotKeyID { signature: 0, id: 0 };
        let size = std::mem::size_of::<EventHotKeyID>();
        let status = unsafe { GetEventParameter(event, PARAM_DIRECT_OBJECT, TYPE_HOT_KEY_ID, null_mut(), size, null_mut(), (&raw mut id).cast()) };
        if status == 0 && id.signature == SIGNATURE {
            let action = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref()?.ids.get(&id.id).copied()));
            if let Some(action) = action {
                send(Event::Run(crate::instance::Run::hotkey(action)));
            }
        }
        0
    }

    pub fn start(bindings: HashMap<Action, String>) {
        let spec = EventTypeSpec { class: CLASS_KEYBOARD, kind: HOT_KEY_PRESSED };
        let mut handler = null_mut();
        // Installed for the life of the app; the target is the application's own.
        let status = unsafe { InstallEventHandler(GetApplicationEventTarget(), pressed, 1, &spec, null_mut(), &mut handler) };
        if status != 0 {
            unisic_log::warn(&format!("Hotkeys: InstallEventHandler failed ({status})"));
            return;
        }
        let actions: Vec<Action> = bindings.keys().copied().collect();
        STATE.with(|s| *s.borrow_mut() = Some(State { bindings, ..State::default() }));
        bind(actions);
        send(Event::Hotkeys(Update::Backend(Backend::Carbon)));
    }

    /// Registers what is wanted now and reports `report`'s rows. False before `start`.
    // ponytail: the keys follow the layout of the moment they are bound, not a later switch;
    // kTISNotifySelectedKeyboardInputSourceChanged would say when to bind again.
    fn bind(report: Vec<Action>) -> bool {
        let layout = layout_keys();
        let refused = STATE.with(|s| {
            let mut s = s.borrow_mut();
            let s = s.as_mut()?;
            for hotkey in s.refs.drain(..) {
                unsafe { UnregisterEventHotKey(hotkey) };
            }
            s.ids.clear();
            let mut refused = Vec::new();
            for (action, list) in wanted(&s.bindings, s.listening) {
                let mut ok = false;
                for (code, mods) in keys::mac(&list, |c| place(&layout, c)) {
                    let id = EventHotKeyID { signature: SIGNATURE, id: s.ids.len() as u32 + 1 };
                    let mut hotkey = null_mut();
                    if unsafe { RegisterEventHotKey(code, mods, id, GetApplicationEventTarget(), 0, &mut hotkey) } == 0 {
                        s.refs.push(hotkey);
                        s.ids.insert(id.id, action);
                        ok = true;
                    }
                }
                if !ok {
                    refused.push(action);
                }
            }
            Some((refused, s.bindings.clone()))
        });
        let Some((refused, bindings)) = refused else { return false };
        for action in report {
            let keys = bindings.get(&action).cloned().unwrap_or_default();
            let conflict = refused.contains(&action).then(|| refusal(action, &keys, !keys::mac(&keys, |c| place(&layout, c)).is_empty()));
            send(Event::Hotkeys(Update::Bound { action, keys, conflict }));
        }
        *LAYOUT.lock().unwrap() = layout;
        true
    }

    /// The user's edit of one row; false when Carbon is not serving.
    pub fn set(action: Action, list: &str) -> bool {
        let started = STATE.with(|s| {
            let mut s = s.borrow_mut();
            let Some(s) = s.as_mut() else { return false };
            if list.is_empty() {
                s.bindings.remove(&action);
            } else {
                s.bindings.insert(action, list.to_owned());
            }
            true
        });
        started && bind(vec![action])
    }

    /// While a recorder listens only the emergency stop stays bound, so the chord it
    /// waits for reaches the window.
    pub fn listening(on: bool) {
        let changed = STATE.with(|s| s.borrow_mut().as_mut().is_some_and(|s| std::mem::replace(&mut s.listening, on) != on));
        if changed {
            bind(vec![Action::StopRecording]);
        }
    }
}

#[cfg(windows)]
mod win32 {
    use super::{Backend, Cmd, Update, refusal, wanted, win32_bind};
    use crate::{Action, Event, keys, send};
    use std::{
        collections::HashMap,
        ptr::null_mut,
        sync::{
            atomic::{AtomicPtr, Ordering},
            mpsc::Receiver,
        },
    };
    use windows_sys::Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{
                GetKeyState, GetKeyboardLayout, GetKeyboardLayoutList, HKL, MAPVK_VK_TO_CHAR, MAPVK_VSC_TO_VK, MOD_NOREPEAT, MapVirtualKeyExW, RegisterHotKey, UnregisterHotKey,
                VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VkKeyScanExW,
            },
            WindowsAndMessaging::{
                CallNextHookEx, GetMessageW, MSG, PM_NOREMOVE, PM_REMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_GETMESSAGE, WM_APP, WM_HOTKEY,
                WM_KEYUP, WM_QUIT, WM_SYSKEYUP, WM_USER,
            },
        },
    };

    /// Windows 11 hands a bare Print Screen to the Snipping Tool ("Use the Print screen
    /// key to open screen capture", on by default since 22H2, build 22621). The value is
    /// absent until the user flips the switch once, so absent means the default.
    fn snipping_tool_owns_print() -> bool {
        let set = windows_registry::CURRENT_USER.open(r"Control Panel\Keyboard").and_then(|key| key.get_u32("PrintScreenKeyForSnippingEnabled"));
        match set {
            Ok(on) => on != 0,
            Err(_) => unisic_kit::chrome::windows_build().is_some_and(|b| b >= 22621),
        }
    }

    /// What the key `vk` types on `layout` without a modifier, a dead key's own character too.
    fn types(vk: u32, layout: HKL) -> Option<char> {
        // The high bit marks a dead key.
        let c = char::from_u32(unsafe { MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, layout) } & 0xffff)?;
        (!c.is_control()).then(|| keys::capital(c))
    }

    /// The key that types `c` and whether it takes Shift, None when it takes more than that.
    /// This thread's layout first, then the user's others: a chord is recorded on the layout
    /// of the window, which can be another one.
    fn layout(c: char) -> Option<(u32, bool)> {
        // VK_0 to VK_9 and the VK_OEM ones.
        const KEYS: [std::ops::RangeInclusive<u32>; 4] = [0x30..=0x39, 0xBA..=0xC2, 0xDB..=0xDF, 0xE2..=0xE2];
        let mut all: [HKL; 16] = [null_mut(); 16];
        let count = unsafe { GetKeyboardLayoutList(all.len() as i32, all.as_mut_ptr()) }.clamp(0, 16) as usize;
        let layouts = || std::iter::once(unsafe { GetKeyboardLayout(0) }).chain(all[..count].iter().copied());
        let plain = layouts().find_map(|hkl| KEYS.into_iter().flatten().find(|vk| types(*vk, hkl) == Some(c)));
        plain.map(|vk| (vk, false)).or_else(|| {
            let unit = u16::try_from(c as u32).ok()?;
            // The high byte is the modifiers: 1 is Shift alone.
            layouts().map(|hkl| unsafe { VkKeyScanExW(unit, hkl) }).find(|scan| scan >> 8 == 1).map(|scan| (scan as u32 & 0xff, true))
        })
    }

    /// gpui names a digit or symbol key pressed with Shift by what Shift makes of it, and
    /// drops the Shift. The chord is the key itself with Shift, which is what gets registered.
    pub fn with_shift(k: &gpui::Keystroke, scan_code: u32) -> gpui::Keystroke {
        let mut k = k.clone();
        // Shift is still held for the message being processed.
        if !k.modifiers.shift && unsafe { GetKeyState(VK_SHIFT as i32) } < 0 {
            let hkl = unsafe { GetKeyboardLayout(0) };
            if let Some(c) = types(unsafe { MapVirtualKeyExW(scan_code, MAPVK_VSC_TO_VK, hkl) }, hkl) {
                k.key = c.to_string();
                k.modifiers.shift = true;
            }
        }
        k
    }

    /// Registers on this thread and waits on its message queue, which the system posts
    /// WM_HOTKEY to. No window: this thread runs no modal loop that could drop a thread
    /// message, which is what the original's message-only window is for.
    pub fn run(mut bindings: HashMap<Action, String>, commands: Receiver<Cmd>) {
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            // The queue exists from the first call that looks at it.
            PeekMessageW(&mut message, null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
            let thread = GetCurrentThreadId();
            // Commands come over a channel; each is posted here so one wait covers both.
            std::thread::spawn(move || {
                for command in commands {
                    let boxed = Box::into_raw(Box::new(command));
                    if PostThreadMessageW(thread, WM_APP, 0, boxed as LPARAM) == 0 {
                        drop(Box::from_raw(boxed));
                        break;
                    }
                }
                PostThreadMessageW(thread, WM_QUIT, 0, 0);
            });
            let mut ids: HashMap<i32, Action> = HashMap::new();
            let (mut listening, mut needed, mut first) = (false, true, true);
            let mut changed = Vec::new();
            'serve: loop {
                if needed {
                    for id in ids.keys() {
                        UnregisterHotKey(null_mut(), *id);
                    }
                    // MOD_NOREPEAT: holding the key fires once, like a passive X grab.
                    let register = |id, mods, vk| RegisterHotKey(null_mut(), id, mods | MOD_NOREPEAT, vk) != 0;
                    let refused;
                    (ids, refused) = win32_bind(&wanted(&bindings, listening), snipping_tool_owns_print(), layout, register);
                    // bindX11Hotkeys: a listening recorder leaves the other rows' marks.
                    let report: Vec<Action> = if listening { vec![Action::StopRecording] } else { bindings.keys().copied().chain(changed.drain(..)).collect() };
                    for action in report {
                        let keys = bindings.get(&action).cloned().unwrap_or_default();
                        let conflict = refused.contains(&action).then(|| refusal(action, &keys, !keys::win32(&keys, layout).is_empty()));
                        send(Event::Hotkeys(Update::Bound { action, keys, conflict }));
                    }
                    if first {
                        send(Event::Hotkeys(Update::Backend(Backend::Win32)));
                        first = false;
                    }
                    needed = false;
                }
                if GetMessageW(&mut message, null_mut(), 0, 0) <= 0 {
                    break;
                }
                // Everything queued before the keys are registered again, as the X11 loop.
                loop {
                    match message.message {
                        WM_HOTKEY => {
                            if let Some(action) = ids.get(&(message.wParam as i32)) {
                                send(Event::Run(crate::instance::Run::hotkey(*action)));
                            }
                        }
                        WM_APP => match *Box::from_raw(message.lParam as *mut Cmd) {
                            Cmd::Set(action, list) => {
                                if list.is_empty() {
                                    bindings.remove(&action);
                                } else {
                                    bindings.insert(action, list);
                                }
                                changed.push(action);
                                needed = true;
                            }
                            Cmd::Listening(on) => {
                                needed |= on != listening;
                                listening = on;
                            }
                            Cmd::Pressed(..) | Cmd::Rebind(_) | Cmd::Free(_) => {}
                        },
                        WM_QUIT => break 'serve,
                        _ => {}
                    }
                    if PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) == 0 {
                        break;
                    }
                }
            }
            for id in ids.keys() {
                UnregisterHotKey(null_mut(), *id);
            }
        }
    }

    /// The hook that hands Print Screen to a listening recorder, null when none is set.
    static RELAY: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

    /// PrintKeyRelay: Windows sends no key press for Print Screen, only its release, so
    /// while a recorder listens the release is its chord. Called on the app thread, whose
    /// messages the hook reads; the hook goes when the recorder ends.
    pub fn relay_print(on: bool) {
        unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            unsafe {
                let message = &*(lparam as *const MSG);
                // A peek that leaves the message would report it a second time.
                if code >= 0 && wparam == PM_REMOVE as WPARAM && matches!(message.message, WM_KEYUP | WM_SYSKEYUP) && message.wParam == keys::VK_SNAPSHOT as WPARAM {
                    // GetKeyState answers for the message being processed.
                    let down = |key: u16| GetKeyState(key as i32) < 0;
                    let chord = keys::print_chord(down(VK_SHIFT), down(VK_CONTROL), down(VK_MENU), down(VK_LWIN) || down(VK_RWIN));
                    // Queued: the recorder ends on the app thread's next turn, not inside the hook.
                    send(Event::Hotkeys(Update::Recorded(chord)));
                }
                CallNextHookEx(null_mut(), code, wparam, lparam)
            }
        }
        unsafe {
            if on && RELAY.load(Ordering::Relaxed).is_null() {
                RELAY.store(SetWindowsHookExW(WH_GETMESSAGE, Some(hook), null_mut(), GetCurrentThreadId()), Ordering::Relaxed);
            } else if !on {
                let hook = RELAY.swap(null_mut(), Ordering::Relaxed);
                if !hook.is_null() {
                    UnhookWindowsHookEx(hook);
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) use linux::{PORTAL, PORTAL_PATH, request};
#[cfg(target_os = "linux")]
pub use linux::alternates_check;

#[cfg(target_os = "linux")]
mod linux {
    use super::{Backend, Cmd, Update, refusal, taken_elsewhere};
    use crate::{Action, Event, keys, replace::beta_runs, send};
    use unisic_i18n::{arg, tr};
    use std::{
        collections::HashMap,
        sync::{
            Arc, Mutex,
            mpsc::{Receiver, Sender},
        },
        time::{Duration, Instant},
    };
    use zbus::{
        MatchRule,
        blocking::{Connection, MessageIterator, connection},
        message::Type,
        zvariant::{OwnedObjectPath, OwnedValue, Value},
    };

    // The C++ version's component, so the keys the user gave it stay. A debug build has its
    // own and never takes the release one's.
    pub const COMPONENT: &str = if cfg!(debug_assertions) { "unisic_dev" } else { "unisic" };
    const COMPONENT_FRIENDLY: &str = if cfg!(debug_assertions) { "Unisic (dev)" } else { "Unisic" };
    const KGA: Option<&str> = Some("org.kde.kglobalaccel");
    const KGA_PATH: &str = "/kglobalaccel";
    const KGA_IFACE: Option<&str> = Some("org.kde.KGlobalAccel");
    // KGlobalAccel SetShortcutFlag.
    const SET_PRESENT: u32 = 0x2;
    const SET_PRESENT_NO_AUTOLOADING: u32 = SET_PRESENT | 0x4;
    /// The component of the builds up to 0.9.0-beta, written to only to let its keys go.
    const BETA: &str = if cfg!(debug_assertions) { "unisic-gpui-dev" } else { "unisic-gpui" };
    const IS_DEFAULT: u32 = 0x8;

    pub fn run(stored: HashMap<Action, String>, x11: bool, commands: Receiver<Cmd>, again: Sender<Cmd>) {
        // A hung daemon must not hold the thread for zbus's default 30 s per call.
        let bus = connection::Builder::session().and_then(|b| b.method_timeout(Duration::from_secs(2)).build());
        let bus = match bus {
            Ok(bus) => bus,
            Err(e) => return eprintln!("unisic: hotkeys: no session bus: {e}"),
        };
        let has_name = |name: &str| {
            bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &name)
                .ok()
                .and_then(|r| r.body().deserialize::<bool>().ok())
                .unwrap_or(false)
        };
        // UNISIC_HOTKEYS=portal takes the portal on a KDE desktop, =x11 XGrabKey on a
        // KDE X11 session (the original's UNISIC_HOTKEY_BACKEND).
        let forced = std::env::var("UNISIC_HOTKEYS").unwrap_or_default();
        // "none" is a desktop with no way to bind a key, to try the shortcut stores on.
        if forced == "none" {
            return;
        }
        // KGlobalAccel grabs keys only under KWin; elsewhere D-Bus activation starts a
        // daemon that registers everything and never fires. KWin's bus name counts as
        // well as the variable, which a systemd-started autostart does not have.
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
        let kde = has_name("org.kde.KWin") || desktop.split(':').any(|d| d == "kde" || d == "plasma");
        if kde && forced != "portal" && !(x11 && forced == "x11") {
            let started = has_name("org.kde.kglobalaccel")
                || bus
                    .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "StartServiceByName", &("org.kde.kglobalaccel", 0u32))
                    .is_ok();
            if started {
                return kglobalaccel(&bus, stored, commands);
            }
            eprintln!("unisic: hotkeys: KGlobalAccel is not on the bus");
        }
        // AppContext::defineHotkeys: X11 without KGlobalAccel grabs straight from the server.
        if x11 && forced != "portal" {
            match x11::Grabs::open(None) {
                Ok(grabs) => return x11::serve(grabs, stored, commands, again),
                Err(e) => eprintln!("unisic: hotkeys: no X server: {e}"),
            }
        }
        portal(&bus, stored, commands, again);
    }

    /// KGlobalAccel's canonical id: component, action, and their display names.
    // A Vec: an array would go out as a struct (ssss), the daemon wants a list (as).
    fn id(action: Action) -> Vec<&'static str> {
        vec![COMPONENT, action.id(), COMPONENT_FRIENDLY, action.label()]
    }

    /// AppContext::altHotkeysCheck: "F9, Meta+F9" pushed to a scratch action of the real
    /// daemon and read back, then the action released and dropped from the daemon.
    pub fn alternates_check() -> String {
        let bus = match connection::Builder::session().and_then(|b| b.method_timeout(Duration::from_secs(2)).build()) {
            Ok(bus) => bus,
            Err(_) => return "SKIP (no KGlobalAccel)".into(),
        };
        let scratch = vec![COMPONENT, "alt-hotkey-test", COMPONENT_FRIENDLY, tr("Alternate hotkey test")];
        let wanted = keys::parse("F9, Meta+F9");
        let _ = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "doRegister", &(&scratch,));
        let set = kga_keys(&bus, "setShortcut", &(&scratch, &wanted, SET_PRESENT_NO_AUTOLOADING));
        let result = match (set.is_ok_and(|kept| keys::same(&kept, &wanted)), kga_keys(&bus, "shortcut", &(&scratch,))) {
            (false, _) => "FAIL (daemon refused the multi-binding - keys taken?)".into(),
            (true, Err(_)) => "FAIL (readback query failed)".into(),
            (true, Ok(active)) if !keys::same(&active, &wanted) => format!("FAIL (round-trip returned '{}')", keys::format(&active)),
            (true, Ok(_)) => "PASS (both alternates live)".into(),
        };
        let _ = kga_keys(&bus, "setShortcut", &(&scratch, Vec::<i32>::new(), SET_PRESENT_NO_AUTOLOADING));
        // All four elements: the daemon matches an id by its length first.
        let _ = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "unRegister", &(vec![COMPONENT, "alt-hotkey-test", "", ""],));
        result
    }

    fn kga_keys(bus: &Connection, method: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<Vec<i32>, String> {
        let reply = bus.call_method(KGA, KGA_PATH, KGA_IFACE, method, body).map_err(|e| e.to_string())?;
        reply.body().deserialize().map_err(|e| e.to_string())
    }

    /// Who a press of `key` goes to, when that is not us.
    enum Holder {
        /// "Spectacle (Capture Rectangular Region)".
        App(String),
        /// The other kind of build: the release ("unisic") or the dev ("unisic_dev") component.
        Unisic(&'static str),
    }

    /// The id of the action a press of `key` goes to.
    fn owner(bus: &Connection, key: i32) -> Option<Vec<String>> {
        let reply = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "action", &key).ok()?;
        reply.body().deserialize::<Vec<String>>().ok().filter(|o| o.first().is_some_and(|c| !c.is_empty()))
    }

    /// KGlobalAccel keeps an uninstalled program's shortcuts and refuses their keys to
    /// everyone else. While the beta does not run, its hold on `wished` ends here; it
    /// registers its keys again at its next start, so nothing of it is lost.
    fn take_over(bus: &Connection, wished: &[i32], beta_runs: impl Fn() -> bool) {
        for &key in wished {
            if let Some([component, action, ..]) = owner(bus, key).as_deref()
                && component == BETA
                && !beta_runs()
            {
                forget(bus, action);
            }
        }
    }

    /// Drops one of the beta's actions from the daemon.
    fn forget(bus: &Connection, action: &str) {
        if let Err(e) = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "unregister", &(BETA, action)) {
            eprintln!("unisic: hotkeys: unregister {BETA} {action}: {e}");
        }
    }

    /// The keys a leftover of the beta holds for `action`. An older build stored the
    /// daemon's refusal as "no key", so a row with none here gets them back. Only once: the
    /// leftover goes, also while another program has its key, or it would be next in line
    /// for that key once it is free.
    fn inherited(bus: &Connection, action: Action, beta_runs: impl Fn() -> bool) -> Option<String> {
        let held = kga_keys(bus, "shortcut", &(vec![BETA, action.id(), "", ""],)).ok()?;
        let list = keys::format(&held);
        if list.is_empty() || beta_runs() {
            return None;
        }
        forget(bus, action.id());
        Some(list)
    }

    /// `action`'s own keys do not count; another action of ours does.
    fn foreign_owner(bus: &Connection, action: Action, key: i32) -> Option<Holder> {
        let owner = owner(bus, key).filter(|o| o[0] != COMPONENT || o.get(1).is_none_or(|a| a != action.id()))?;
        let component = &owner[0];
        if component != COMPONENT {
            match component.as_str() {
                "unisic" => return Some(Holder::Unisic("release")),
                "unisic_dev" => return Some(Holder::Unisic("dev")),
                _ => {}
            }
        }
        let name = owner.get(2).filter(|n| !n.is_empty()).unwrap_or(component);
        Some(Holder::App(match owner.get(3).filter(|a| !a.is_empty()) {
            Some(action) => format!("{name} ({action})"),
            None => name.clone(),
        }))
    }

    /// The conflict line for the wished keys the daemon refused, or accepted while
    /// their presses still resolve to another component (SettingsPage.qml conflictText,
    /// and the emergency stop's own line).
    fn conflict(bus: &Connection, action: Action, wished: &[i32], active: &[i32]) -> Option<String> {
        let dead: Vec<(i32, Option<Holder>)> = wished
            .iter()
            .map(|&k| (k, foreign_owner(bus, action, k)))
            .filter(|(k, owner)| owner.is_some() || !active.contains(k))
            .collect();
        let (_, owner) = dead.first()?;
        let k = keys::format(&dead.iter().map(|(k, _)| *k).collect::<Vec<_>>());
        Some(match (action == Action::StopRecording, owner) {
            (false, Some(Holder::Unisic(build))) => {
                let text = match *build {
                    "dev" => tr("%1 is held by the dev build of Unisic. Pick another key here, or clear it in that build's settings."),
                    _ => tr("%1 is held by the release build of Unisic. Pick another key here, or clear it in that build's settings."),
                };
                arg(text, &[&k])
            }
            (false, Some(Holder::App(owner))) => {
                arg(tr("%1 is taken by %2. Pick another key, or free it on the Shortcuts page of System Settings."), &[&k, &owner])
            }
            (true, Some(Holder::Unisic(build))) => {
                let text = match *build {
                    "dev" => tr("The emergency stop %1 is held by the dev build of Unisic and cannot be changed here. Only one Unisic build can hold it at a time."),
                    _ => tr("The emergency stop %1 is held by the release build of Unisic and cannot be changed here. Only one Unisic build can hold it at a time."),
                };
                arg(text, &[&k])
            }
            (true, Some(Holder::App(owner))) => arg(tr("The emergency stop %1 is taken by %2 and cannot be changed here. Free it on the Shortcuts page of System Settings."), &[&k, &owner]),
            (_, None) => taken_elsewhere(action, &k),
        })
    }

    /// The user's edit. MUST be SetPresent|NoAutoloading: with autoloading the daemon
    /// ignores new keys for an action that has a stored binding and echoes the old ones.
    /// The reply is not trusted either: what `shortcut` reports afterwards is.
    fn kga_set(bus: &Connection, action: Action, list: &str) {
        let wished = keys::expand_shift_digits(&keys::parse(list));
        take_over(bus, &wished, beta_runs);
        if let Err(e) = kga_keys(bus, "setShortcut", &(id(action), &wished, SET_PRESENT_NO_AUTOLOADING)) {
            eprintln!("unisic: hotkeys: setShortcut {}: {e}", action.id());
        }
        let active = kga_keys(bus, "shortcut", &(id(action),)).unwrap_or_default();
        let conflict = conflict(bus, action, &wished, &active);
        send(Event::Hotkeys(Update::Bound { action, keys: keys::format(&active), conflict }));
    }

    /// Takes from an action the chords `list` leaves out. Says nothing to the shell: the
    /// set that follows reports what the action ends with.
    fn kga_free(bus: &Connection, action: Action, list: &str) {
        let wished = keys::expand_shift_digits(&keys::parse(list));
        let held: Vec<i32> = kga_keys(bus, "shortcut", &(id(action),)).unwrap_or_default().into_iter().filter(|&k| k != 0).collect();
        let kept: Vec<i32> = held.iter().copied().filter(|k| wished.contains(k)).collect();
        if kept.len() < held.len()
            && let Err(e) = kga_keys(bus, "setShortcut", &(id(action), &kept, SET_PRESENT_NO_AUTOLOADING))
        {
            eprintln!("unisic: hotkeys: free {}: {e}", action.id());
        }
    }

    fn kglobalaccel(bus: &Connection, stored: HashMap<Action, String>, commands: Receiver<Cmd>) {
        // Listen first: a press between registering and listening would be lost.
        let signals = MatchRule::builder().msg_type(Type::Signal).sender("org.kde.kglobalaccel").map(|b| b.build());
        match signals.and_then(|rule| MessageIterator::for_match_rule(rule, bus, Some(64))) {
            Ok(signals) => {
                std::thread::spawn(move || kga_signals(signals));
            }
            Err(e) => eprintln!("unisic: hotkeys: cannot listen to KGlobalAccel: {e}"),
        }
        for action in Action::HOTKEYS {
            if let Err(e) = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "doRegister", &(id(action),)) {
                eprintln!("unisic: hotkeys: doRegister {}: {e}", action.id());
                continue;
            }
            // IsDefault with autoloading (GlobalHotkeys::defineAction): a fresh daemon
            // binds the stored keys, a key edited in System Settings is loaded back and
            // never clobbered. The reply echoes the request even when nothing is active,
            // so the real state is queried.
            let left = inherited(bus, action, beta_runs);
            let list = stored.get(&action).or(left.as_ref()).map_or("", String::as_str);
            let _ = kga_keys(bus, "setShortcut", &(id(action), keys::parse(list), IS_DEFAULT));
            let active = kga_keys(bus, "shortcut", &(id(action),)).unwrap_or_default();
            let unbound = active.iter().all(|&k| k == 0);
            // Verify and repair, every launch (hotkeyBindStatusAsync): a binding the
            // daemon lost is asserted, and one it still holds is pushed again, since its
            // compositor grab can be gone while the daemon reports it.
            if !list.is_empty() && (unbound || keys::same(&keys::parse(&keys::format(&active)), &keys::parse(list))) {
                kga_set(bus, action, list);
            } else {
                // A key edited in System Settings while we were not running wins.
                let conflict = conflict(bus, action, &active, &active);
                send(Event::Hotkeys(Update::Bound { action, keys: keys::format(&active), conflict }));
            }
        }
        // The fixed emergency stop, pushed on every start so a System Settings edit of
        // it does not last.
        match bus.call_method(KGA, KGA_PATH, KGA_IFACE, "doRegister", &(id(Action::StopRecording),)) {
            // "" releases a stop an earlier run bound.
            Ok(_) => {
                inherited(bus, Action::StopRecording, beta_runs);
                kga_set(bus, Action::StopRecording, stored.get(&Action::StopRecording).map_or("", String::as_str));
            }
            Err(e) => eprintln!("unisic: hotkeys: doRegister stop-recording: {e}"),
        }
        // Dev builds: F8 runs the smoke test, a fixed key the Hotkeys page does not list.
        if cfg!(debug_assertions) {
            let smoke = id(Action::SmokeTest);
            let bound = bus
                .call_method(KGA, KGA_PATH, KGA_IFACE, "doRegister", &(&smoke,))
                .map_err(|e| e.to_string())
                .and_then(|_| kga_keys(bus, "setShortcut", &(&smoke, keys::parse("F8"), SET_PRESENT_NO_AUTOLOADING)));
            if let Err(e) = bound {
                eprintln!("unisic: hotkeys: smoke-test F8: {e}");
            }
        }
        send(Event::Hotkeys(Update::Backend(Backend::KGlobalAccel)));
        for command in commands {
            match command {
                Cmd::Set(action, list) => kga_set(bus, action, &list),
                Cmd::Free(changed) => changed.iter().for_each(|(action, list)| kga_free(bus, *action, list)),
                Cmd::Listening(on) => kga_listening(bus, on),
                Cmd::Rebind(_) | Cmd::Pressed(..) => {}
            }
        }
    }

    /// While a recorder listens our keys go inactive, the emergency stop aside, so a chord
    /// that is bound already reaches the window. The daemon keeps the keys: a crash here
    /// loses nothing, and an autoloading set brings back what it holds by then.
    fn kga_listening(bus: &Connection, on: bool) {
        // So does what a beta that no longer runs left behind; for it there is no way back.
        let leftover = on && !beta_runs();
        for action in Action::HOTKEYS {
            if leftover {
                let _ = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "setInactive", &(vec![BETA, action.id(), "", ""],));
            }
            let done = if on {
                bus.call_method(KGA, KGA_PATH, KGA_IFACE, "setInactive", &(id(action),)).map(drop).map_err(|e| e.to_string())
            } else {
                kga_keys(bus, "setShortcut", &(id(action), Vec::<i32>::new(), SET_PRESENT)).map(drop)
            };
            if let Err(e) = done {
                eprintln!("unisic: hotkeys: listening {on} {}: {e}", action.id());
            }
        }
    }

    fn kga_signals(signals: MessageIterator) {
        for message in signals.flatten() {
            let header = message.header();
            let body = message.body();
            // An edit on the Shortcuts page of System Settings shows here too. The daemon
            // has two signals for it with different key encodings; kglobalacceld 6.8
            // sends only the newer yourShortcutsChanged (asa(ai)).
            let changed = match header.member().map(|m| m.as_str()) {
                Some("globalShortcutPressed") => {
                    let Ok((component, action, _)) = body.deserialize::<(String, String, i64)>() else { continue };
                    if component == COMPONENT
                        && let Some(action) = Action::from_id(&action)
                    {
                        send(Event::Run(crate::instance::Run::hotkey(action)));
                    }
                    continue;
                }
                Some("yourShortcutGotChanged") => body.deserialize::<(Vec<String>, Vec<i32>)>().ok(),
                Some("yourShortcutsChanged") => body
                    .deserialize::<(Vec<String>, Vec<(Vec<i32>,)>)>()
                    .ok()
                    .map(|(id, sequences)| (id, sequences.into_iter().flat_map(|(keys,)| keys).filter(|&k| k != 0).collect())),
                _ => None,
            };
            if let Some((id, active)) = changed
                && id.first().is_some_and(|c| c == COMPONENT)
                && let Some(action) = id.get(1).and_then(|a| Action::from_id(a))
            {
                send(Event::Hotkeys(Update::Bound { action, keys: keys::format(&active), conflict: None }));
            }
        }
    }

    const PORTAL_NAME: &str = "org.freedesktop.portal.Desktop";
    pub(crate) const PORTAL: Option<&str> = Some(PORTAL_NAME);
    pub(crate) const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
    const SHORTCUTS_IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
    const SHORTCUTS: Option<&str> = Some(SHORTCUTS_IFACE);

    /// One portal request: listens for the Response before `call` sends it. The code is
    /// the Response's: 0 success, 1 cancelled by the user, 2 anything else.
    pub(crate) fn request(
        bus: &Connection,
        token: &str,
        call: impl FnOnce() -> zbus::Result<zbus::Message>,
    ) -> Result<(u32, HashMap<String, OwnedValue>), String> {
        let sender = bus.unique_name().ok_or("no unique bus name")?.trim_start_matches(':').replace('.', "_");
        let handle = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let response = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface("org.freedesktop.portal.Request")
            .and_then(|b| b.member("Response"))
            .and_then(|b| b.path(handle.as_str()))
            .map_err(|e| e.to_string())?
            .build();
        let gone = owner_changes().map_err(|e| e.to_string())?;
        // One queue for both: the answer, or the portal leaving the bus without one (a crash
        // while its dialog is up), which would otherwise hold this thread for good and with it
        // the re-bind for the portal that comes next (PortalGlobalShortcuts' m_needRebind).
        let dbus = zbus::blocking::fdo::DBusProxy::new(bus).map_err(|e| e.to_string())?;
        let messages = MessageIterator::from(bus);
        for rule in [&response, &gone] {
            dbus.add_match_rule(rule.clone()).map_err(|e| e.to_string())?;
        }
        let answer = (|| {
            call().map_err(|e| e.to_string())?;
            for message in messages {
                let message = message.map_err(|e| e.to_string())?;
                if response.matches(&message).unwrap_or(false) {
                    return message.body().deserialize().map_err(|e| e.to_string());
                }
                if gone.matches(&message).unwrap_or(false) && left(&message) {
                    return Err("the portal left the bus before it answered".into());
                }
            }
            Err("bus closed before the portal answered".into())
        })();
        for rule in [response, gone] {
            let _ = dbus.remove_match_rule(rule);
        }
        answer
    }

    /// NameOwnerChanged for the portal's name.
    fn owner_changes() -> zbus::Result<MatchRule<'static>> {
        Ok(MatchRule::builder().msg_type(Type::Signal).sender("org.freedesktop.DBus")?.member("NameOwnerChanged")?.arg(0, PORTAL_NAME)?.build())
    }

    /// A NameOwnerChanged that leaves the name with no owner.
    fn left(message: &zbus::Message) -> bool {
        message.body().deserialize::<(String, String, String)>().is_ok_and(|(_, _, new)| new.is_empty())
    }

    /// Whether `e` is a call that ran out of time rather than one refused: the portal may
    /// still be starting.
    fn timed_out(e: &zbus::Error) -> bool {
        const NAMES: [&str; 2] = ["org.freedesktop.DBus.Error.TimedOut", "org.freedesktop.DBus.Error.NoReply"];
        match e {
            zbus::Error::InputOutput(io) => io.kind() == std::io::ErrorKind::TimedOut,
            zbus::Error::MethodError(name, ..) => NAMES.contains(&name.as_str()),
            zbus::Error::FDO(e) => matches!(**e, zbus::fdo::Error::TimedOut(_) | zbus::fdo::Error::NoReply(_)),
            _ => false,
        }
    }

    /// probeInterface: GlobalShortcuts is there. The first call can D-Bus-activate the
    /// portal, which at login takes longer than one call's 2 s, and a timeout here would
    /// leave the run with no hotkeys; so a timed-out call is asked again, up to `patience`.
    fn portal_present(bus: &Connection, patience: Duration) -> bool {
        let started = Instant::now();
        loop {
            match bus.call_method(PORTAL, PORTAL_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(SHORTCUTS_IFACE, "version")) {
                Ok(_) => return true,
                Err(e) if timed_out(&e) && started.elapsed() < patience => eprintln!("unisic: hotkeys: the portal is slow to answer, asking again"),
                Err(_) => return false,
            }
        }
    }

    /// PortalGlobalShortcuts::registerAppId: our desktop id for the host portal, the
    /// first portal call on this connection, or GNOME drops the bind (empty app id).
    /// Fails harmlessly on a portal older than 1.20; a sandbox has its own id.
    fn register_app_id(bus: &Connection) {
        if std::env::var_os("FLATPAK_ID").is_some() {
            return;
        }
        let options: HashMap<&str, Value> = HashMap::new();
        if let Err(e) = bus.call_method(PORTAL, PORTAL_PATH, Some("org.freedesktop.host.portal.Registry"), "Register", &(crate::APP_ID, options)) {
            eprintln!("unisic: hotkeys: portal app id registration: {e}");
        }
    }

    /// A session with every assigned action (the emergency stop included) bound; the ids the
    /// portal took (none when the user cancelled its dialog).
    fn portal_bind(bus: &Connection, bindings: &HashMap<Action, String>, serial: u32) -> Result<(OwnedObjectPath, Vec<String>), String> {
        let token = |kind: &str| format!("unisic_{kind}_{}_{serial}", std::process::id());
        let (create, session, bind) = (token("create"), token("session"), token("bind"));
        let options = HashMap::from([("handle_token", Value::from(create.as_str())), ("session_handle_token", Value::from(session.as_str()))]);
        let (code, created) = request(bus, &create, || bus.call_method(PORTAL, PORTAL_PATH, SHORTCUTS, "CreateSession", &(options,)))?;
        if code != 0 {
            return Err(format!("CreateSession refused (code {code})"));
        }
        let session = created.get("session_handle").and_then(|v| v.downcast_ref::<&str>().ok()).ok_or("no session handle")?;
        let session = OwnedObjectPath::try_from(session).map_err(|e| e.to_string())?;
        let shortcuts: Vec<(&str, HashMap<&str, Value>)> = bindings
            .iter()
            .map(|(action, list)| {
                let mut about = HashMap::from([("description", Value::from(action.label()))]);
                let action = *action;
                let trigger = keys::portal_trigger(list);
                if !trigger.is_empty() {
                    about.insert("preferred_trigger", Value::from(trigger));
                }
                (action.id(), about)
            })
            .collect();
        let options = HashMap::from([("handle_token", Value::from(bind.as_str()))]);
        let (code, bound) = request(bus, &bind, || bus.call_method(PORTAL, PORTAL_PATH, SHORTCUTS, "BindShortcuts", &(&session, shortcuts, "", options)))?;
        match code {
            0 => {}
            // The user cancelled the dialog: the backend works, the set was not confirmed.
            1 => return Ok((session, Vec::new())),
            _ => {
                let _ = bus.call_method(PORTAL, session.as_str(), Some("org.freedesktop.portal.Session"), "Close", &());
                return Err(format!("BindShortcuts refused (code {code})"));
            }
        }
        let taken: Vec<(String, HashMap<String, OwnedValue>)> =
            bound.get("shortcuts").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
        Ok((session, taken.into_iter().map(|(id, _)| id).collect()))
    }

    /// A restarted portal forgets our sessions and, on a crash, closes none of them:
    /// its owner change and each session's Closed come back as `Cmd::Rebind`.
    fn watch_portal(bus: &Connection, again: Sender<Cmd>) {
        let owner = owner_changes();
        let closed = MatchRule::builder().msg_type(Type::Signal).interface("org.freedesktop.portal.Session").and_then(|b| b.member("Closed")).map(|b| b.build());
        for rule in [owner, closed] {
            let signals = match rule.and_then(|rule| MessageIterator::for_match_rule(rule, bus, Some(16))) {
                Ok(signals) => signals,
                Err(e) => {
                    eprintln!("unisic: hotkeys: cannot watch the portal: {e}");
                    continue;
                }
            };
            let again = again.clone();
            std::thread::spawn(move || {
                for message in signals.flatten() {
                    let rebind = match message.header().member().map(|m| m.as_str()) {
                        // A restart is (old, "") then ("", new): only the new owner can bind.
                        Some("NameOwnerChanged") => match message.body().deserialize::<(String, String, String)>() {
                            Ok((_, _, new)) if !new.is_empty() => Cmd::Rebind(None),
                            _ => continue,
                        },
                        _ => Cmd::Rebind(message.header().path().map(|p| p.to_string())),
                    };
                    if again.send(rebind).is_err() {
                        break;
                    }
                }
            });
        }
    }

    /// One bind of every assigned action through a fresh session, the rows told what came
    /// of it; true when the portal took the set.
    fn bind_again(bus: &Connection, session: &mut Option<OwnedObjectPath>, serial: &mut u32, bindings: &HashMap<Action, String>, changed: &[Action]) -> bool {
        // A session's shortcuts cannot be changed: close it and bind a new one.
        if let Some(old) = session.take() {
            let _ = bus.call_method(PORTAL, old.as_str(), Some("org.freedesktop.portal.Session"), "Close", &());
        }
        // A failed bind is tried once more through a fresh session: the old one may
        // be stale, and GNOME allows one BindShortcuts per session.
        let mut taken = Err(String::new());
        for _ in 0..2 {
            *serial += 1;
            taken = portal_bind(bus, bindings, *serial).map(|(path, taken)| {
                *session = Some(path);
                taken
            });
            match &taken {
                Ok(_) => break,
                Err(e) => eprintln!("unisic: hotkeys: portal: {e}"),
            }
        }
        let failed = taken.is_err();
        let taken = taken.unwrap_or_default();
        for &action in bindings.keys().chain(changed) {
            let keys = bindings.get(&action).cloned().unwrap_or_default();
            // A portal that refused the whole set says nothing about any one key.
            let conflict = (!failed && !keys.is_empty() && !taken.iter().any(|id| id == action.id()))
                .then(|| format!("{keys} was not bound by the desktop's shortcut portal."));
            send(Event::Hotkeys(Update::Bound { action, keys, conflict }));
        }
        !failed
    }

    // The interface can be there and backed by a broken implementation, so the bind
    // response is the test, not the interface's presence.
    // shortcut: the portal picks the real trigger and may ask the user; the chord shown
    // is our wish, not the portal's `trigger_description`. Show that once it matters.
    fn portal(bus: &Connection, bindings: HashMap<Action, String>, commands: Receiver<Cmd>, again: Sender<Cmd>) {
        portal_with(bus, bindings, commands, again, PROBE_PATIENCE)
    }

    // probeInterface's 15 s, for a portal D-Bus starts at login.
    const PROBE_PATIENCE: Duration = Duration::from_secs(15);

    /// Whether an Activated from `session` is ours: only the session bound last fires, as
    /// PortalGlobalShortcuts::onActivated, not one a restart or a re-bind left behind.
    fn current(session: &str, ours: &Mutex<Option<String>>) -> bool {
        ours.lock().is_ok_and(|ours| ours.as_deref() == Some(session))
    }

    fn portal_with(bus: &Connection, mut bindings: HashMap<Action, String>, commands: Receiver<Cmd>, again: Sender<Cmd>, patience: Duration) {
        register_app_id(bus);
        let ours: Arc<Mutex<Option<String>>> = Arc::default();
        let activated = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface("org.freedesktop.portal.GlobalShortcuts")
            .and_then(|b| b.member("Activated"))
            .map(|b| b.build());
        match activated.and_then(|rule| MessageIterator::for_match_rule(rule, bus, Some(64))) {
            Ok(signals) => {
                let ours = ours.clone();
                std::thread::spawn(move || {
                    for message in signals.flatten() {
                        type Activated = (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>);
                        if let Ok((session, id, _, _)) = message.body().deserialize::<Activated>()
                            && current(session.as_str(), &ours)
                            && let Some(action) = Action::from_id(&id)
                        {
                            send(Event::Run(crate::instance::Run::hotkey(action)));
                        }
                    }
                });
            }
            Err(e) => return eprintln!("unisic: hotkeys: cannot listen to the portal: {e}"),
        }
        let mut session: Option<OwnedObjectPath> = None;
        let mut serial = 0;
        let rebind = |session: &mut Option<OwnedObjectPath>, serial: &mut u32, bindings: &HashMap<Action, String>, changed: &[Action]| {
            let bound = bind_again(bus, session, serial, bindings, changed);
            if let Ok(mut ours) = ours.lock() {
                *ours = session.as_ref().map(|s| s.to_string());
            }
            bound
        };
        if !portal_present(bus, patience) {
            return;
        }
        // Counted as the backend while the first bind runs: no "unavailable" flash.
        send(Event::Hotkeys(Update::Backend(Backend::Portal)));
        // Watched before the first bind: a portal that restarts during it is bound again.
        watch_portal(bus, again);
        let mut bound = rebind(&mut session, &mut serial, &bindings, &[]);
        if !bound {
            send(Event::Hotkeys(Update::Backend(Backend::None)));
        }
        while let Ok(command) = commands.recv() {
            // One bind for a burst of edits ("Apply hotkeys", an import): each bind can
            // raise the desktop's dialog.
            let mut changed = Vec::new();
            let mut needed = false;
            for command in std::iter::once(command).chain(commands.try_iter()) {
                match command {
                    Cmd::Set(action, list) => {
                        if list.is_empty() {
                            bindings.remove(&action);
                        } else {
                            bindings.insert(action, list.clone());
                        }
                        // A portal that refused the set gets no new dialog for each edit: the
                        // chord is stored as recorded, and bound when a new portal comes.
                        if bound {
                            changed.push(action);
                            needed = true;
                        } else {
                            send(Event::Hotkeys(Update::Bound { action, keys: list, conflict: None }));
                        }
                    }
                    Cmd::Listening(_) | Cmd::Pressed(..) | Cmd::Free(_) => {}
                    Cmd::Rebind(closed) => {
                        let ours = session.as_ref().map(|s| s.as_str().to_owned());
                        if closed.is_none() {
                            register_app_id(bus);
                        }
                        // Only our current session's Closed counts, not one we closed.
                        if closed.is_none() || closed == ours {
                            eprintln!("unisic: hotkeys: the portal lost our shortcuts, binding them again");
                            session = None;
                            needed = true;
                        }
                    }
                }
            }
            if needed {
                let now = rebind(&mut session, &mut serial, &bindings, &changed);
                if now != bound {
                    send(Event::Hotkeys(Update::Backend(if now { Backend::Portal } else { Backend::None })));
                }
                bound = now;
            }
        }
    }

    /// XGrabKey on the root window (X11Hotkeys.cpp, AppContext::bindX11Hotkeys).
    pub(super) mod x11 {
        use super::{Action, Cmd, Event, Update, keys, refusal, send};
        use std::{
            collections::HashMap,
            sync::{
                Arc,
                mpsc::{Receiver, Sender},
            },
        };
        use x11rb::{
            connection::Connection,
            errors::ReplyError,
            protocol::{
                ErrorKind,
                xproto::{ConnectionExt, Grab, GrabMode, ModMask, Window},
            },
            rust_connection::RustConnection,
        };

        /// The modifiers a chord is told apart by: Shift, Control, Mod1 and Mod4 (kAllMods).
        const ALL_MODS: u16 = 0x4D;
        const LOCK: u16 = 0x2;
        const NUM_LOCK: u32 = 0xff7f;

        /// The server's keysym table (GetKeyboardMapping).
        pub struct Keymap {
            min: u8,
            per: usize,
            syms: Vec<u32>,
        }

        impl Keymap {
            pub fn get(conn: &RustConnection) -> Result<Self, ReplyError> {
                let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
                let mapping = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
                Ok(Self { min, per: usize::from(mapping.keysyms_per_keycode).max(1), syms: mapping.keysyms })
            }

            /// XKeysymToKeycode: the first column that has it, then the lowest keycode.
            pub fn keycode(&self, sym: u32) -> Option<u8> {
                self.key(sym, self.per).map(|(keycode, _)| keycode)
            }

            fn key(&self, sym: u32, columns: usize) -> Option<(u8, usize)> {
                (0..columns).find_map(|column| self.syms.chunks(self.per).position(|row| row.get(column) == Some(&sym)).map(|i| (self.min + i as u8, column)))
            }

            /// The key and modifiers to grab for one of `keys::x11`'s chords.
            pub fn chord(&self, (sym, mods): (u32, u16)) -> Option<(u8, u16)> {
                if !keys::layout_symbol(sym) {
                    return Some((self.keycode(sym)?, mods));
                }
                // Two groups of a plain and a shifted column; those after them take AltGr.
                let (keycode, column) = self.key(sym, self.per.min(4))?;
                Some((keycode, if column % 2 == 1 { mods | u16::from(ModMask::SHIFT) } else { mods }))
            }
        }

        pub struct Grabs {
            pub conn: Arc<RustConnection>,
            root: Window,
            /// (keycode, modifiers) to the action its press runs.
            map: HashMap<(u8, u16), Action>,
        }

        impl Grabs {
            pub fn open(display: Option<&str>) -> Result<Self, String> {
                let (conn, screen) = x11rb::connect(display).map_err(|e| e.to_string())?;
                let root = conn.setup().roots.get(screen).ok_or("no X screen")?.root;
                Ok(Self { conn: Arc::new(conn), root, map: HashMap::new() })
            }

            /// Lets go of every grab of ours, then grabs each chord of `bindings` with the
            /// CapsLock and NumLock variants. The actions left without one: another client
            /// holds it (BadAccess), or no key here types it.
            pub fn bind(&mut self, bindings: &HashMap<Action, String>) -> Result<Vec<Action>, ReplyError> {
                let conn = &*self.conn;
                conn.ungrab_key(Grab::ANY, self.root, ModMask::ANY)?.check()?;
                self.map.clear();
                let keymap = Keymap::get(conn)?;
                let modifiers = conn.get_modifier_mapping()?.reply()?;
                let num = keymap
                    .keycode(NUM_LOCK)
                    .and_then(|kc| modifiers.keycodes.chunks(usize::from(modifiers.keycodes_per_modifier()).max(1)).rposition(|m| m.contains(&kc)))
                    .map_or(0x10, |i| 1 << i);
                let mut refused = Vec::new();
                for (&action, list) in bindings {
                    let mut ok = false;
                    for (kc, mods) in keys::x11(list).into_iter().filter_map(|chord| keymap.chord(chord)) {
                        self.map.insert((kc, mods), action);
                        let cookies = [0, LOCK, num, LOCK | num]
                            .map(|lock| conn.grab_key(false, self.root, ModMask::from(mods | lock), kc, GrabMode::ASYNC, GrabMode::ASYNC));
                        let mut chord_taken = false;
                        for cookie in cookies {
                            match cookie?.check() {
                                Ok(()) => {}
                                Err(ReplyError::X11Error(e)) if e.error_kind == ErrorKind::Access => chord_taken = true,
                                Err(e) => return Err(e),
                            }
                        }
                        ok |= !chord_taken;
                    }
                    if !ok {
                        refused.push(action);
                    }
                }
                Ok(refused)
            }

            /// Whether any chord of `list` is on a key here.
            fn reaches(&self, list: &str) -> bool {
                Keymap::get(&self.conn).is_ok_and(|keymap| keys::x11(list).into_iter().any(|chord| keymap.chord(chord).is_some()))
            }

            pub fn action(&self, keycode: u8, state: u16) -> Option<Action> {
                self.map.get(&(keycode, state & ALL_MODS)).copied()
            }
        }

        /// super's `wanted`, and in dev builds F8 for the smoke test, a fixed key the Hotkeys
        /// page does not list (bindX11Hotkeys).
        pub fn wanted(bindings: &HashMap<Action, String>, listening: bool) -> HashMap<Action, String> {
            let mut all = super::super::wanted(bindings, listening);
            if cfg!(debug_assertions) {
                all.insert(Action::SmokeTest, "F8".to_owned());
            }
            all
        }

        /// Whether a press is the server repeating a held key: it comes in one millisecond
        /// with a release of the same key, which no finger does.
        pub fn repeats(released: Option<(u8, u32)>, key: u8, time: u32) -> bool {
            released.is_some_and(|(last, at)| last == key && time.wrapping_sub(at) < 2)
        }

        pub fn serve(mut grabs: Grabs, mut bindings: HashMap<Action, String>, commands: Receiver<Cmd>, again: Sender<Cmd>) {
            let conn = grabs.conn.clone();
            std::thread::spawn(move || {
                let mut released = None;
                while let Ok(event) = conn.wait_for_event() {
                    match event {
                        x11rb::protocol::Event::KeyRelease(release) => released = Some((release.detail, release.time)),
                        x11rb::protocol::Event::KeyPress(press)
                            if !repeats(released, press.detail, press.time) && again.send(Cmd::Pressed(press.detail, press.state.into())).is_err() =>
                        {
                            break;
                        }
                        _ => {}
                    }
                }
            });
            let (mut listening, mut needed, mut first) = (false, true, true);
            let mut changed = Vec::new();
            loop {
                if needed {
                    let refused = match grabs.bind(&wanted(&bindings, listening)) {
                        Ok(refused) => refused,
                        Err(e) => {
                            eprintln!("unisic: hotkeys: X server: {e}");
                            return send(Event::Hotkeys(Update::Backend(super::Backend::None)));
                        }
                    };
                    // bindX11Hotkeys: a listening recorder leaves the other rows' marks.
                    let report: Vec<Action> = if listening {
                        vec![Action::StopRecording]
                    } else {
                        bindings.keys().copied().chain(changed.drain(..)).collect()
                    };
                    for action in report {
                        let keys = bindings.get(&action).cloned().unwrap_or_default();
                        let conflict = refused.contains(&action).then(|| refusal(action, &keys, grabs.reaches(&keys)));
                        send(Event::Hotkeys(Update::Bound { action, keys, conflict }));
                    }
                    if first {
                        send(Event::Hotkeys(Update::Backend(super::Backend::X11)));
                        first = false;
                    }
                    needed = false;
                }
                let Ok(command) = commands.recv() else { return };
                for command in std::iter::once(command).chain(commands.try_iter()) {
                    match command {
                        Cmd::Set(action, list) => {
                            if list.is_empty() {
                                bindings.remove(&action);
                            } else {
                                bindings.insert(action, list);
                            }
                            changed.push(action);
                            needed = true;
                        }
                        Cmd::Listening(on) => {
                            needed |= on != listening;
                            listening = on;
                        }
                        Cmd::Pressed(keycode, state) => {
                            if let Some(action) = grabs.action(keycode, state) {
                                send(Event::Run(crate::instance::Run::hotkey(action)));
                            }
                        }
                        Cmd::Rebind(_) | Cmd::Free(_) => {}
                    }
                }
            }
        }
    }

    #[cfg(test)]
    mod portal_tests {
        use super::*;
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc,
        };
        use zbus::zvariant::ObjectPath;

        /// What a fake portal was asked.
        #[derive(Default)]
        struct Counts {
            registers: AtomicUsize,
            attempts: AtomicUsize,
            binds: AtomicUsize,
        }

        #[derive(Clone, Copy, Default)]
        struct Fake {
            /// The first Get is answered after the client gave up on it: a portal starting.
            slow_start: bool,
            /// Binds refused with code 2 before one is taken.
            refuse: usize,
            /// A dialog nobody answers: BindShortcuts gets no Response.
            silent: bool,
        }

        /// A private bus with its own config: nothing on it can be activated, so no real
        /// portal ever starts there.
        struct Bus {
            daemon: std::process::Child,
            address: String,
            dir: std::path::PathBuf,
        }

        impl Bus {
            fn start(name: &str) -> Option<Bus> {
                let dir = std::env::temp_dir().join(format!("unisic-{name}-bus-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).ok()?;
                let socket = dir.join("bus");
                let config = format!(
                    r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
                    socket.display()
                );
                std::fs::write(dir.join("bus.conf"), config).ok()?;
                let daemon = std::process::Command::new("dbus-daemon")
                    .arg(format!("--config-file={}", dir.join("bus.conf").display()))
                    .arg("--nofork")
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .ok()?;
                let bus = Bus { daemon, address: format!("unix:path={}", socket.display()), dir };
                until(|| socket.exists()).then_some(bus)
            }

            fn connect(&self) -> Connection {
                connection::Builder::address(self.address.as_str()).unwrap().method_timeout(Duration::from_secs(2)).build().unwrap()
            }
        }

        impl Drop for Bus {
            fn drop(&mut self) {
                let _ = self.daemon.kill();
                let _ = self.daemon.wait();
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }

        fn until(done: impl Fn() -> bool) -> bool {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                if done() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            done()
        }

        /// A GlobalShortcuts portal owning the portal's name until `quit`.
        fn portal(bus: &Bus, fake: Fake) -> (Arc<Counts>, std::thread::JoinHandle<()>) {
            let counts = Arc::new(Counts::default());
            let conn = connection::Builder::address(bus.address.as_str()).unwrap().name(PORTAL_NAME).unwrap().build().unwrap();
            let seen = counts.clone();
            let serve = std::thread::spawn(move || {
                let (mut refuse, mut sessions, mut slow) = (fake.refuse, 0, fake.slow_start);
                for message in MessageIterator::from(&conn) {
                    let Ok(message) = message else { break };
                    let header = message.header();
                    if header.message_type() != Type::MethodCall {
                        continue;
                    }
                    let caller = header.sender().map(|s| s.to_string()).unwrap_or_default();
                    let handle = |token: &str| format!("/org/freedesktop/portal/desktop/request/{}/{token}", caller.trim_start_matches(':').replace('.', "_"));
                    let token = |options: &HashMap<String, OwnedValue>| options.get("handle_token").and_then(|v| v.downcast_ref::<&str>().ok()).unwrap_or_default().to_owned();
                    let respond = |path: &str, code: u32, results: HashMap<&str, Value>| {
                        conn.emit_signal(Some(caller.as_str()), path, "org.freedesktop.portal.Request", "Response", &(code, results)).unwrap();
                    };
                    match header.member().map(|m| m.as_str()).unwrap_or_default() {
                        "Get" if std::mem::take(&mut slow) => std::thread::sleep(Duration::from_millis(2500)),
                        "Get" => conn.reply(&header, &Value::from(1u32)).unwrap(),
                        "Register" => {
                            seen.registers.fetch_add(1, Ordering::SeqCst);
                            conn.reply(&header, &()).unwrap();
                        }
                        "CreateSession" => {
                            let (options,): (HashMap<String, OwnedValue>,) = message.body().deserialize().unwrap();
                            let path = handle(&token(&options));
                            conn.reply(&header, &ObjectPath::try_from(path.as_str()).unwrap()).unwrap();
                            sessions += 1;
                            let session = format!("/org/freedesktop/portal/desktop/session/test/s{sessions}");
                            respond(&path, 0, HashMap::from([("session_handle", Value::from(session))]));
                        }
                        "BindShortcuts" => {
                            type Bind = (OwnedObjectPath, Vec<(String, HashMap<String, OwnedValue>)>, String, HashMap<String, OwnedValue>);
                            let (_, shortcuts, _, options): Bind = message.body().deserialize().unwrap();
                            let path = handle(&token(&options));
                            conn.reply(&header, &ObjectPath::try_from(path.as_str()).unwrap()).unwrap();
                            seen.attempts.fetch_add(1, Ordering::SeqCst);
                            if fake.silent {
                            } else if refuse > 0 {
                                refuse -= 1;
                                respond(&path, 2, HashMap::new());
                            } else {
                                seen.binds.fetch_add(1, Ordering::SeqCst);
                                let taken: Vec<(String, HashMap<String, Value>)> = shortcuts.into_iter().map(|(id, _)| (id, HashMap::new())).collect();
                                respond(&path, 0, HashMap::from([("shortcuts", Value::from(taken))]));
                            }
                        }
                        "Quit" => break,
                        _ => conn.reply(&header, &()).unwrap(),
                    }
                }
            });
            (counts, serve)
        }

        /// The portal process goes away, its name with it.
        fn quit(bus: &Bus, serve: std::thread::JoinHandle<()>) {
            let _ = bus.connect().call_method(PORTAL, "/test", Some("test.Fake"), "Quit", &());
            serve.join().unwrap();
        }

        #[test]
        fn the_portal_is_waited_for_retried_and_bound_again_after_a_restart() {
            let Some(bus) = Bus::start("portal") else {
                return eprintln!("skipped: no dbus-daemon to run a private bus");
            };
            let (first, serve) = portal(&bus, Fake { slow_start: true, refuse: 2, ..Fake::default() });
            let (tx, rx) = mpsc::channel();
            let (client, again) = (bus.connect(), tx.clone());
            let bindings = HashMap::from([(Action::CaptureRegion, "Meta+Shift+F9".to_owned())]);
            std::thread::spawn(move || portal_with(&client, bindings, rx, again, Duration::from_secs(10)));

            // A Get that timed out is asked again; a refused bind once more, then given up.
            assert!(until(|| first.attempts.load(Ordering::SeqCst) == 2), "the refused bind was not retried");
            assert_eq!(first.binds.load(Ordering::SeqCst), 0);
            assert!(first.registers.load(Ordering::SeqCst) >= 1, "no host Registry call before the first bind");
            quit(&bus, serve);

            // A new portal on the bus: registered with and bound again, though the last bind failed.
            let (second, serve) = portal(&bus, Fake::default());
            assert!(until(|| second.binds.load(Ordering::SeqCst) == 1), "a restarted portal was not bound");
            assert!(second.registers.load(Ordering::SeqCst) >= 1, "the restarted portal does not know our app id");
            // An edit binds the set again through the live portal.
            tx.send(Cmd::Set(Action::CaptureFullscreen, "Meta+Shift+F10".into())).unwrap();
            assert!(until(|| second.binds.load(Ordering::SeqCst) == 2), "an edit was not bound");
            quit(&bus, serve);

            // The portal dies with its dialog up: the request gives up instead of waiting forever,
            // and the next portal gets the set.
            let (third, serve) = portal(&bus, Fake { silent: true, ..Fake::default() });
            assert!(until(|| third.attempts.load(Ordering::SeqCst) == 1), "the restart was not bound");
            quit(&bus, serve);
            let (fourth, serve) = portal(&bus, Fake::default());
            assert!(until(|| fourth.binds.load(Ordering::SeqCst) >= 1), "a bind left waiting on a dead portal held the thread");
            quit(&bus, serve);

        }

        type Held = Arc<Mutex<HashMap<(String, String), Vec<i32>>>>;

        /// A KGlobalAccel that, like the real one, refuses a key another action holds.
        fn global_accel(bus: &Bus, held: Held) {
            let conn = connection::Builder::address(bus.address.as_str()).unwrap().name(KGA.unwrap()).unwrap().build().unwrap();
            std::thread::spawn(move || {
                for message in MessageIterator::from(&conn) {
                    let Ok(message) = message else { break };
                    let (header, body) = (message.header(), message.body());
                    if header.message_type() != Type::MethodCall {
                        continue;
                    }
                    let mut held = held.lock().unwrap();
                    let owner = |held: &HashMap<(String, String), Vec<i32>>, key: i32| held.iter().find(|(_, keys)| keys.contains(&key)).map(|(id, _)| id.clone());
                    match header.member().map(|m| m.as_str()).unwrap_or_default() {
                        "action" => {
                            let (c, a) = owner(&held, body.deserialize().unwrap()).unwrap_or_default();
                            conn.reply(&header, &if c.is_empty() { vec![] } else { vec![c.clone(), a.clone(), c, a] }).unwrap();
                        }
                        "shortcut" => {
                            let (id,): (Vec<String>,) = body.deserialize().unwrap();
                            conn.reply(&header, &held.get(&(id[0].clone(), id[1].clone())).cloned().unwrap_or_default()).unwrap();
                        }
                        "setShortcut" => {
                            let (id, keys, _): (Vec<String>, Vec<i32>, u32) = body.deserialize().unwrap();
                            let id = (id[0].clone(), id[1].clone());
                            let free: Vec<i32> = keys.into_iter().filter(|&k| owner(&held, k).is_none_or(|o| o == id)).collect();
                            held.insert(id, free.clone());
                            conn.reply(&header, &free).unwrap();
                        }
                        "unregister" => {
                            let id = body.deserialize().unwrap();
                            conn.reply(&header, &held.remove(&id).is_some()).unwrap();
                        }
                        _ => conn.reply(&header, &()).unwrap(),
                    }
                }
            });
        }

        #[test]
        fn an_uninstalled_betas_keys_come_over_and_a_running_ones_stay() {
            let Some(bus) = Bus::start("kga") else {
                return eprintln!("skipped: no dbus-daemon to run a private bus");
            };
            let left = |action: Action| (BETA.to_owned(), action.id().to_owned());
            let (copy, ocr) = (keys::parse("Meta+Shift+C"), keys::parse("Meta+Shift+T"));
            let held = Held::default();
            held.lock().unwrap().extend([(left(Action::CopyLast), copy.clone()), (left(Action::OcrRegion), ocr.clone())]);
            global_accel(&bus, held.clone());
            let client = bus.connect();

            take_over(&client, &copy, || true);
            assert_eq!(inherited(&client, Action::OcrRegion, || true), None);
            assert_eq!(held.lock().unwrap().len(), 2, "a running beta lost its keys");

            take_over(&client, &copy, || false);
            assert_eq!(owner(&client, copy[0]), None, "the leftover still holds the key");
            assert_eq!(inherited(&client, Action::OcrRegion, || false).as_deref(), Some("Meta+Shift+T"));
            assert_eq!(inherited(&client, Action::OcrRegion, || false), None, "a key is inherited once");
            assert_eq!(inherited(&client, Action::Measure, || false), None);

            // Someone else's key is not ours to free.
            held.lock().unwrap().insert(("kwin".into(), "Overview".into()), copy.clone());
            take_over(&client, &copy, || false);
            assert_eq!(owner(&client, copy[0]).unwrap()[0], "kwin");
            // The beta waiting behind it goes all the same: it would get that key next.
            let next = left(Action::RecordVideo);
            held.lock().unwrap().insert(next.clone(), keys::parse("Meta+Shift+R"));
            let ours = HashMap::from([(Action::RecordVideo, "F9".to_owned())]);
            let (commands, none) = std::sync::mpsc::channel();
            drop(commands); // or it would wait for the next command
            kglobalaccel(&client, ours, none);
            assert!(!held.lock().unwrap().contains_key(&next), "a leftover stayed in line");
            assert_eq!(owner(&client, keys::parse("F9")[0]).unwrap()[0], COMPONENT);
        }

        #[test]
        fn only_the_session_bound_last_fires() {
            let ours = Mutex::new(Some("/org/freedesktop/portal/desktop/session/1_42/b".to_owned()));
            assert!(current("/org/freedesktop/portal/desktop/session/1_42/b", &ours));
            assert!(!current("/org/freedesktop/portal/desktop/session/1_42/a", &ours));
            assert!(!current("/org/freedesktop/portal/desktop/session/1_42/b", &Mutex::new(None)));
        }

        #[test]
        fn a_slow_call_is_asked_again_and_a_refused_one_is_not() {
            let io = |kind| zbus::Error::InputOutput(Arc::new(std::io::Error::from(kind)));
            assert!(timed_out(&io(std::io::ErrorKind::TimedOut)));
            assert!(!timed_out(&io(std::io::ErrorKind::ConnectionRefused)));
            assert!(timed_out(&zbus::Error::FDO(Box::new(zbus::fdo::Error::NoReply("slow".into())))));
            assert!(!timed_out(&zbus::Error::FDO(Box::new(zbus::fdo::Error::ServiceUnknown("gone".into())))));
            assert!(!timed_out(&zbus::Error::InterfaceNotFound));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chord_lists_edit() {
        assert_eq!(with_added("", "F9").as_deref(), Some("F9"));
        assert_eq!(with_added("F9", "Meta+A").as_deref(), Some("F9, Meta+A"));
        assert_eq!(with_added("F9, Meta+A", "F9"), None);
        assert_eq!(with_added("F1, F2, F3, F4", "F5"), None);
        assert_eq!(without("F9, Meta+A, F3", 1), "F9, F3");
        assert_eq!(without("F9", 0), "");
    }

    #[test]
    fn the_bind_check_names_each_action_once_with_its_keys_conflict_or_loss() {
        let mut h = Hotkeys { backend: Backend::KGlobalAccel, bindings: HashMap::new(), conflicts: HashMap::new(), recording: None, stop: String::new(), refused: HashMap::new(), tx: None };
        let [a, b, c] = [Action::HOTKEYS[0], Action::HOTKEYS[1], Action::HOTKEYS[2]];
        h.apply(Update::Bound { action: a, keys: "Print".into(), conflict: None });
        h.apply(Update::Bound { action: b, keys: "F9".into(), conflict: Some("F9 is taken by kwin".into()) });
        let wished = HashMap::from([(a, "Print".to_owned()), (c, "F10".to_owned())]);
        let status = bind_status(&wished, &h);
        assert_eq!(status.lines.len(), Action::HOTKEYS.len());
        assert_eq!(status.lines[..3], [format!("{}: Print", a.id()), format!("{}: CONFLICT F9 is taken by kwin", b.id()), format!("{}: UNBOUND (stored F10)", c.id())]);
        assert_eq!(status.lines[3], format!("{}: (none)", Action::HOTKEYS[3].id()));
        assert_eq!((status.unbound, status.conflicts), (1, 1));
    }

    #[test]
    fn the_desktops_answer_replaces_the_binding_and_the_conflict() {
        let mut h = Hotkeys { backend: Backend::None, bindings: HashMap::new(), conflicts: HashMap::new(), recording: None, stop: String::new(), refused: HashMap::new(), tx: None };
        let a = Action::CaptureRegion;
        h.apply(Update::Bound { action: a, keys: "F9".into(), conflict: Some("taken".into()) });
        assert_eq!((h.binding(a), h.conflicts.get(&a).map(String::as_str)), ("F9", Some("taken")));
        h.apply(Update::Bound { action: a, keys: String::new(), conflict: None });
        assert_eq!((h.binding(a), h.conflicts.get(&a)), ("", None));
        h.apply(Update::Backend(Backend::Portal));
        assert_eq!(h.backend, Backend::Portal);
    }

    #[test]
    fn apply_hotkeys_sends_every_action_a_cleared_one_as_unbound() {
        let (tx, rx) = mpsc::channel();
        let bindings = HashMap::from([(Action::CaptureRegion, "Meta+Shift+2".to_owned())]);
        let h = Hotkeys { backend: Backend::KGlobalAccel, bindings, conflicts: HashMap::new(), recording: None, stop: String::new(), refused: HashMap::new(), tx: Some(tx) };
        h.apply_all();
        let sent: Vec<(Action, String)> = rx.try_iter().filter_map(|c| if let Cmd::Set(a, k) = c { Some((a, k)) } else { None }).collect();
        assert_eq!(sent.len(), Action::HOTKEYS.len());
        assert!(sent.contains(&(Action::CaptureRegion, "Meta+Shift+2".into())) && sent.contains(&(Action::CaptureFullscreen, String::new())));
    }

    #[test]
    fn a_reordered_answer_keeps_the_users_order() {
        let mut h = Hotkeys { backend: Backend::None, bindings: HashMap::new(), conflicts: HashMap::new(), recording: None, stop: String::new(), refused: HashMap::new(), tx: None };
        let a = Action::CaptureRegion;
        h.apply(Update::Bound { action: a, keys: "Print, Meta+Shift+2".into(), conflict: None });
        h.apply(Update::Bound { action: a, keys: "Meta+Shift+2, Print".into(), conflict: None });
        assert_eq!(h.binding(a), "Print, Meta+Shift+2");
        h.apply(Update::Bound { action: a, keys: "Meta+Shift+2".into(), conflict: None });
        assert_eq!(h.binding(a), "Meta+Shift+2");
    }

    #[test]
    fn windows_registers_each_chord_and_reports_the_actions_left_without_one() {
        let bindings = HashMap::from([
            (Action::CaptureRegion, "Print, Ctrl+Print".to_owned()),
            (Action::CaptureFullscreen, "Print".to_owned()),
            (Action::CaptureWindow, "Alt+Print, Meta+F30".to_owned()),
            (Action::StopRecording, "Ctrl+Alt+Esc".to_owned()),
        ]);
        let mut asked = Vec::new();
        // Another program holds Alt+Print; the Snipping Tool owns the bare key.
        let (ids, mut refused) = win32_bind(&bindings, true, |_| None, |id, mods, vk| {
            asked.push((id, mods, vk));
            (mods, vk) != (0x1, 0x2C)
        });
        refused.sort_by_key(|a| a.id());
        // Bare Print stays registered though it is dead; Ctrl+Print keeps the region row alive.
        assert_eq!(refused, [Action::CaptureFullscreen, Action::CaptureWindow]);
        assert_eq!(ids.values().filter(|a| **a == Action::CaptureRegion).count(), 2);
        assert_eq!((ids.len(), asked.len()), (4, 5));
        assert!(asked.contains(&(ids.iter().find(|(_, a)| **a == Action::StopRecording).map(|(id, _)| *id).unwrap(), 0x3, 0x1B)));
        assert!(ids.keys().all(|id| *id >= 1));
        // With the Windows switch off the bare key works.
        assert_eq!(win32_bind(&bindings, false, |_| None, |_, mods, vk| (mods, vk) != (0x1, 0x2C)).1, [Action::CaptureWindow]);
        // No virtual key at all is no key either.
        let unmapped = HashMap::from([(Action::CaptureRegion, "Ctrl+:".to_owned())]);
        assert_eq!(win32_bind(&unmapped, false, |_| None, |_, _, _| true), (HashMap::new(), vec![Action::CaptureRegion]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_held_key_is_one_press() {
        use linux::x11::repeats;
        assert!(repeats(Some((33, 5000)), 33, 5000) && repeats(Some((33, u32::MAX)), 33, 0));
        assert!(!repeats(None, 33, 5000) && !repeats(Some((34, 5000)), 33, 5000) && !repeats(Some((33, 5000)), 33, 5040));
    }

    #[test]
    fn a_chord_from_outside_is_dropped_when_no_recorder_listens() {
        let mut h = Hotkeys { backend: Backend::Win32, bindings: HashMap::new(), conflicts: HashMap::new(), recording: None, stop: String::new(), refused: HashMap::new(), tx: None };
        // No recorder listens: a late Print Screen is nothing.
        h.apply(Update::Recorded("Ctrl+Print".into()));
        assert!(h.bindings.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_listening_recorder_releases_every_grab_but_the_stop() {
        let bindings = HashMap::from([(Action::CaptureRegion, "F9".to_owned()), (Action::StopRecording, "Ctrl+Esc".to_owned())]);
        assert_eq!(wanted(&bindings, false), bindings);
        assert_eq!(wanted(&bindings, true), HashMap::from([(Action::StopRecording, "Ctrl+Esc".to_owned())]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_grabs_fire_under_the_lock_keys_and_report_a_held_key() {
        use linux::x11::{Grabs, Keymap};
        use x11rb::{
            connection::Connection,
            protocol::{
                Event,
                xproto::{ConnectionExt, GrabMode, ModMask},
                xtest::ConnectionExt as _,
            },
        };
        let Some(nested) = nested_kwin::NestedKwin::start("hk", 1) else {
            return eprintln!("skipped: no kwin_wayland --xwayland under dbus-run-session");
        };
        // Xwayland starts on the first client.
        let mut grabs = None;
        for _ in 0..100 {
            match Grabs::open(Some(&nested.display)) {
                Ok(g) => {
                    grabs = Some(g);
                    break;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
        let mut grabs = grabs.expect("Xwayland never took a client");
        let (other, screen) = x11rb::connect(Some(&nested.display)).expect("second client");
        let root = other.setup().roots[screen].root;
        let keymap = Keymap::get(&other).unwrap();
        let kc = |sym: u32| keymap.keycode(sym).unwrap_or_else(|| panic!("no keycode for {sym:#x}"));
        // Another program holds Ctrl+Alt+F10 (no lock variants: one is enough to refuse ours).
        other.grab_key(false, root, ModMask::CONTROL | ModMask::M1, kc(0xffc7), GrabMode::ASYNC, GrabMode::ASYNC).unwrap().check().unwrap();

        let bindings = HashMap::from([
            (Action::CaptureRegion, "Ctrl+Alt+P".to_owned()),
            (Action::CaptureWindow, "Ctrl+Alt+F10".to_owned()),
            (Action::CaptureFullscreen, "Ctrl+Alt+F10, Meta+Shift+U".to_owned()),
            (Action::StopRecording, "Ctrl+Esc".to_owned()),
        ]);
        assert_eq!(grabs.bind(&bindings).unwrap(), [Action::CaptureWindow]);

        let tap = |syms: &[u32]| {
            for &sym in syms {
                other.xtest_fake_input(2, kc(sym), 0, root, 0, 0, 0).unwrap();
            }
            for &sym in syms.iter().rev() {
                other.xtest_fake_input(3, kc(sym), 0, root, 0, 0, 0).unwrap();
            }
            other.get_input_focus().unwrap().reply().unwrap();
        };
        let pressed = |grabs: &Grabs| {
            let until = std::time::Instant::now() + std::time::Duration::from_millis(1500);
            while std::time::Instant::now() < until {
                match grabs.conn.poll_for_event().unwrap() {
                    Some(Event::KeyPress(press)) => return Some((grabs.action(press.detail, press.state.into()), u16::from(press.state))),
                    Some(_) => {}
                    None => std::thread::sleep(std::time::Duration::from_millis(10)),
                }
            }
            None
        };
        // Not an F key: KWin takes Ctrl+Alt+F1 to F12 for switching terminals.
        let (ctrl, alt, p) = (0xffe3, 0xffe9, 0x70);
        let (shift, lock, mod2) = (0x1, 0x2, 0x10);
        tap(&[ctrl, alt, p]);
        assert_eq!(pressed(&grabs), Some((Some(Action::CaptureRegion), 0x4 | 0x8)));
        // Not Meta+Shift+S: Spectacle claims it by default since 6.8, so KWin eats it.
        tap(&[0xffeb, 0xffe1, 0x75]);
        assert_eq!(pressed(&grabs), Some((Some(Action::CaptureFullscreen), 0x40 | shift)));
        // CapsLock on, then NumLock on as well.
        tap(&[0xffe5]);
        tap(&[ctrl, alt, p]);
        assert_eq!(pressed(&grabs), Some((Some(Action::CaptureRegion), 0x4 | 0x8 | lock)));
        tap(&[0xff7f]);
        tap(&[ctrl, alt, p]);
        assert_eq!(pressed(&grabs), Some((Some(Action::CaptureRegion), 0x4 | 0x8 | lock | mod2)));
        tap(&[0xffe5]);
        tap(&[0xff7f]);

        // A listening recorder: the chord goes to the window, the stop still works.
        grabs.bind(&linux::x11::wanted(&bindings, true)).unwrap();
        tap(&[ctrl, alt, p]);
        assert_eq!(pressed(&grabs), None);
        tap(&[ctrl, 0xff1b]);
        assert_eq!(pressed(&grabs), Some((Some(Action::StopRecording), 0x4)));
        // The dev build's F8 stays grabbed beside it.
        tap(&[0xffc5]);
        assert_eq!(pressed(&grabs), cfg!(debug_assertions).then_some((Some(Action::SmokeTest), 0)));

        // A held key: the server repeats it, and only its first press counts.
        grabs.bind(&bindings).unwrap();
        for sym in [ctrl, alt, p] {
            other.xtest_fake_input(2, kc(sym), 0, root, 0, 0, 0).unwrap();
        }
        other.get_input_focus().unwrap().reply().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        for sym in [p, alt, ctrl] {
            other.xtest_fake_input(3, kc(sym), 0, root, 0, 0, 0).unwrap();
        }
        other.get_input_focus().unwrap().reply().unwrap();
        let (mut released, mut presses, mut runs) = (None, 0, 0);
        while let Some(event) = grabs.conn.poll_for_event().unwrap() {
            match event {
                Event::KeyRelease(release) => released = Some((release.detail, release.time)),
                Event::KeyPress(press) => {
                    presses += 1;
                    runs += u32::from(!linux::x11::repeats(released, press.detail, press.time));
                }
                _ => {}
            }
        }
        assert!(presses > 1, "the server never repeated the key");
        assert_eq!(runs, 1);

        // A symbol is on the key the layout has it on, here with Shift.
        assert!(grabs.bind(&HashMap::from([(Action::CaptureRegion, "Ctrl+:".to_owned())])).unwrap().is_empty());
        tap(&[ctrl, 0xffe1, 0x3b]);
        assert_eq!(pressed(&grabs), Some((Some(Action::CaptureRegion), 0x4 | shift)));
        // One it does not have is no key.
        assert_eq!(grabs.bind(&HashMap::from([(Action::CaptureRegion, "Ctrl+\u{a7}".to_owned())])).unwrap(), [Action::CaptureRegion]);
        drop(nested);
    }
}
