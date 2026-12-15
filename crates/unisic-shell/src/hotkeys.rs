// Global hotkeys, after unisic/src/hotkeys and AppContext::defineHotkeys: XGrabKey on an
// X11 session without KGlobalAccel, KGlobalAccel over D-Bus under KWin, the
// GlobalShortcuts portal elsewhere. The desktop's answer is the truth: what it reports
// bound is what the settings show and what gets stored, in the settings file under the
// original's hotkey names (`Action::setting`). The defaults are the original's
// (HotkeyDefaults.h); "" in the file is an action left unbound.
//
// shortcut: no RegisterHotKey on Windows; it reports Backend::None and the Hotkeys pane
// says so. Add it with the Windows port.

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
}

#[derive(Debug)]
pub enum Update {
    Backend(Backend),
    /// The desktop's word on one action: the keys it holds now, and why a wished key
    /// is missing or dead.
    Bound { action: Action, keys: String, conflict: Option<String> },
}

/// The add button of one row is listening for a chord.
pub struct Recording {
    pub action: Action,
    /// Keyboard focus sits here while it listens; losing it ends the recording.
    pub focus: FocusHandle,
    /// The modifiers held so far, "Meta+Shift".
    pub held: String,
    _blur: gpui::Subscription,
}

/// AppContext::hotkeyBackend, "(none)" while probing or with no way to bind.
pub fn backend_name(cx: &App) -> &'static str {
    match cx.try_global::<crate::Shell>().map(|shell| shell.hotkeys.backend) {
        Some(Backend::X11) => "x11",
        Some(Backend::KGlobalAccel) => "kglobalaccel",
        Some(Backend::Portal) => "portal",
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
    tx: Option<mpsc::Sender<Cmd>>,
}

enum Cmd {
    /// Bind exactly these chords (the user's edit), "" unbinds.
    Set(Action, String),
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
        #[cfg(target_os = "linux")]
        let tx = desktop.then(|| {
            let (tx, rx) = mpsc::channel();
            let mut stored = bindings.clone();
            if !stop.is_empty() {
                stored.insert(Action::StopRecording, stop.clone());
            }
            let again = tx.clone();
            // The original's X11Hotkeys::isAvailable: the app itself runs on X11.
            let x11 = cx.compositor_name() == "X11";
            std::thread::spawn(move || linux::run(stored, x11, rx, again));
            tx
        });
        #[cfg(not(target_os = "linux"))]
        let tx = {
            let _ = desktop;
            None
        };
        Self { backend: Backend::None, bindings, conflicts: HashMap::new(), recording: None, stop, tx }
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
        }
    }

    pub fn binding(&self, action: Action) -> &str {
        self.bindings.get(&action).map_or("", String::as_str)
    }

    /// The user's edit of one row. The row changes when the desktop answers.
    pub fn set(&self, action: Action, list: String) {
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
        self.recording = recording;
    }
}

/// The desktop answered: the settings take what is bound now, which may be less than
/// was asked for.
pub(crate) fn applied(update: Update, cx: &mut App) {
    let action = match &update {
        Update::Bound { action, .. } => Some(*action),
        Update::Backend(_) => None,
    };
    cx.global_mut::<crate::Shell>().hotkeys.apply(update);
    if let Some((action, name)) = action.and_then(|a| Some((a, a.setting()?))) {
        let keys = cx.global::<crate::Shell>().hotkeys.binding(action).to_owned();
        settings::set(cx, name, keys);
    }
}

/// The settings changed under the shell (an import, another row): binds what they name.
pub(crate) fn sync(cx: &mut App) {
    let stop = settings::text(cx, STOP);
    let hotkeys = &mut cx.global_mut::<crate::Shell>().hotkeys;
    // Against what was asked, not the desktop's answer: a refused stop is not pushed again
    // on every settings change.
    if hotkeys.stop != stop {
        hotkeys.set(Action::StopRecording, stop.clone());
        hotkeys.stop = stop;
    }
    let hotkeys = &cx.global::<crate::Shell>().hotkeys;
    for action in Action::HOTKEYS {
        let wished = action.setting().map(|name| settings::text(cx, name)).unwrap_or_default();
        if hotkeys.binding(action) != wished {
            hotkeys.set(action, wished);
        }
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
        let hotkeys = &mut cx.global_mut::<crate::Shell>().hotkeys;
        let Some(recording) = &hotkeys.recording else { return };
        let action = recording.action;
        let key = event.keystroke.key.as_str();
        let plain = !event.keystroke.modifiers.modified();
        if !(plain && matches!(key, "escape" | "backspace" | "delete")) {
            let Some(chord) = keys::from_keystroke(&event.keystroke) else {
                // A key that cannot be bound: keep listening, like the original.
                return cx.stop_propagation();
            };
            if let Some(list) = with_added(hotkeys.binding(action), &chord) {
                hotkeys.set(action, list);
            }
        }
        hotkeys.listen(None);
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
            cx.global_mut::<crate::Shell>().hotkeys.listen(None);
            window.refresh();
        });
        Recording { action, focus, held: String::new(), _blur }
    });
    cx.global_mut::<crate::Shell>().hotkeys.listen(recording);
    window.refresh();
}

/// The listening recorder's label follows the modifiers as they go down and up.
pub fn modifiers_changed(modifiers: &gpui::Modifiers, window: &mut gpui::Window, cx: &mut App) {
    if let Some(recording) = &mut cx.global_mut::<crate::Shell>().hotkeys.recording {
        recording.held = keys::held(modifiers);
        window.refresh();
    }
}

/// UNISIC_GPUI_HOTKEY_RECORD="capture-region=super-shift-f9": starts that row's recorder and
/// presses the chord inside the app, since a test cannot press keys on the desktop.
/// "capture-region=" only starts the recorder.
pub fn dev_record(window: &mut gpui::Window, cx: &mut App) {
    // Leaked once per run: gpui parses keystrokes only from 'static text.
    let Ok(spec) = std::env::var("UNISIC_GPUI_HOTKEY_RECORD").map(|s| &*s.leak()) else { return };
    let parsed = spec.split_once('=').and_then(|(id, key)| Some((Action::from_id(id)?, key)));
    let Some((action, key)) = parsed else { return eprintln!("UNISIC_GPUI_HOTKEY_RECORD: expected <action id>=<gpui keystroke>, got {spec:?}") };
    record(action, window, cx);
    // No keystroke leaves the recorder listening, to look at.
    match gpui::Keystroke::parse(key) {
        Ok(keystroke) => drop(window.dispatch_keystroke(keystroke, cx)),
        Err(_) if key.is_empty() => {}
        Err(e) => eprintln!("UNISIC_GPUI_HOTKEY_RECORD: {e}"),
    }
}

#[cfg(target_os = "linux")]
pub(crate) use linux::{PORTAL, PORTAL_PATH, request};
#[cfg(target_os = "linux")]
pub use linux::alternates_check;

#[cfg(target_os = "linux")]
mod linux {
    use super::{Backend, Cmd, Update};
    use crate::{Action, Event, keys, send};
    use std::{
        collections::HashMap,
        sync::mpsc::{Receiver, Sender},
        time::Duration,
    };
    use zbus::{
        MatchRule,
        blocking::{Connection, MessageIterator, connection},
        message::Type,
        zvariant::{OwnedObjectPath, OwnedValue, Value},
    };

    // Our own component: the original is "unisic" and must never be written to.
    pub const COMPONENT: &str = "unisic-gpui";
    const COMPONENT_FRIENDLY: &str = "Unisic (gpui)";
    const KGA: Option<&str> = Some("org.kde.kglobalaccel");
    const KGA_PATH: &str = "/kglobalaccel";
    const KGA_IFACE: Option<&str> = Some("org.kde.KGlobalAccel");
    // KGlobalAccel SetShortcutFlag.
    const SET_PRESENT_NO_AUTOLOADING: u32 = 0x2 | 0x4;
    const IS_DEFAULT: u32 = 0x8;

    pub fn run(stored: HashMap<Action, String>, x11: bool, commands: Receiver<Cmd>, again: Sender<Cmd>) {
        // A hung daemon must not hold the thread for zbus's default 30 s per call.
        let bus = connection::Builder::session().and_then(|b| b.method_timeout(Duration::from_secs(2)).build());
        let bus = match bus {
            Ok(bus) => bus,
            Err(e) => return eprintln!("unisic-gpui: hotkeys: no session bus: {e}"),
        };
        let has_name = |name: &str| {
            bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &name)
                .ok()
                .and_then(|r| r.body().deserialize::<bool>().ok())
                .unwrap_or(false)
        };
        // UNISIC_GPUI_HOTKEYS=portal takes the portal on a KDE desktop, =x11 XGrabKey on a
        // KDE X11 session (the original's UNISIC_HOTKEY_BACKEND).
        let forced = std::env::var("UNISIC_GPUI_HOTKEYS").unwrap_or_default();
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
            eprintln!("unisic-gpui: hotkeys: KGlobalAccel is not on the bus");
        }
        // AppContext::defineHotkeys: X11 without KGlobalAccel grabs straight from the server.
        if x11 && forced != "portal" {
            match x11::Grabs::open(None) {
                Ok(grabs) => return x11::serve(grabs, stored, commands, again),
                Err(e) => eprintln!("unisic-gpui: hotkeys: no X server: {e}"),
            }
        }
        portal(&bus, stored, commands, again);
    }

    /// A key some other program holds, when the desktop cannot say which one.
    fn taken_elsewhere(action: Action, k: &str) -> String {
        if action == Action::StopRecording {
            format!("The emergency stop {k} is taken by another application and cannot be changed here. Free it in that application.")
        } else {
            format!("{k} is taken by another application. Pick another key.")
        }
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
        let scratch = vec![COMPONENT, "alt-hotkey-test", COMPONENT_FRIENDLY, "Alternate hotkey test"];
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
        /// The original Unisic: its release ("unisic") or dev ("unisic_dev") component.
        Unisic(&'static str),
    }

    fn foreign_owner(bus: &Connection, key: i32) -> Option<Holder> {
        let reply = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "action", &key).ok()?;
        let owner: Vec<String> = reply.body().deserialize().ok()?;
        let component = owner.first().filter(|c| !c.is_empty() && *c != COMPONENT)?;
        match component.as_str() {
            "unisic" => return Some(Holder::Unisic("release")),
            "unisic_dev" => return Some(Holder::Unisic("dev")),
            _ => {}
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
            .map(|&k| (k, foreign_owner(bus, k)))
            .filter(|(k, owner)| owner.is_some() || !active.contains(k))
            .collect();
        let (_, owner) = dead.first()?;
        let k = keys::format(&dead.iter().map(|(k, _)| *k).collect::<Vec<_>>());
        Some(match (action == Action::StopRecording, owner) {
            (false, Some(Holder::Unisic(build))) => {
                format!("{k} is held by the {build} build of Unisic. Pick another key here, or clear it in that build's settings.")
            }
            (false, Some(Holder::App(owner))) => {
                format!("{k} is taken by {owner}. Pick another key, or free it on the Shortcuts page of System Settings.")
            }
            (true, Some(Holder::Unisic(build))) => format!(
                "The emergency stop {k} is held by the {build} build of Unisic and cannot be changed here. Only one Unisic build can hold it at a time."
            ),
            (true, Some(Holder::App(owner))) => format!(
                "The emergency stop {k} is taken by {owner} and cannot be changed here. Free it on the Shortcuts page of System Settings."
            ),
            (_, None) => taken_elsewhere(action, &k),
        })
    }

    /// The user's edit. MUST be SetPresent|NoAutoloading: with autoloading the daemon
    /// ignores new keys for an action that has a stored binding and echoes the old ones.
    /// The reply is not trusted either: what `shortcut` reports afterwards is.
    fn kga_set(bus: &Connection, action: Action, list: &str) {
        let wished = keys::expand_shift_digits(&keys::parse(list));
        if let Err(e) = kga_keys(bus, "setShortcut", &(id(action), &wished, SET_PRESENT_NO_AUTOLOADING)) {
            eprintln!("unisic-gpui: hotkeys: setShortcut {}: {e}", action.id());
        }
        let active = kga_keys(bus, "shortcut", &(id(action),)).unwrap_or_default();
        let conflict = conflict(bus, action, &wished, &active);
        send(Event::Hotkeys(Update::Bound { action, keys: keys::format(&active), conflict }));
    }

    fn kglobalaccel(bus: &Connection, stored: HashMap<Action, String>, commands: Receiver<Cmd>) {
        // Listen first: a press between registering and listening would be lost.
        let signals = MatchRule::builder().msg_type(Type::Signal).sender("org.kde.kglobalaccel").map(|b| b.build());
        match signals.and_then(|rule| MessageIterator::for_match_rule(rule, bus, Some(64))) {
            Ok(signals) => {
                std::thread::spawn(move || kga_signals(signals));
            }
            Err(e) => eprintln!("unisic-gpui: hotkeys: cannot listen to KGlobalAccel: {e}"),
        }
        for action in Action::HOTKEYS {
            if let Err(e) = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "doRegister", &(id(action),)) {
                eprintln!("unisic-gpui: hotkeys: doRegister {}: {e}", action.id());
                continue;
            }
            // IsDefault with autoloading (GlobalHotkeys::defineAction): a fresh daemon
            // binds the stored keys, a key edited in System Settings is loaded back and
            // never clobbered. The reply echoes the request even when nothing is active,
            // so the real state is queried.
            let list = stored.get(&action).map_or("", String::as_str);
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
            Ok(_) => kga_set(bus, Action::StopRecording, stored.get(&Action::StopRecording).map_or("", String::as_str)),
            Err(e) => eprintln!("unisic-gpui: hotkeys: doRegister stop-recording: {e}"),
        }
        // Dev builds: F8 runs the smoke test, a fixed key the Hotkeys page does not list.
        if cfg!(debug_assertions) {
            let smoke = id(Action::SmokeTest);
            let bound = bus
                .call_method(KGA, KGA_PATH, KGA_IFACE, "doRegister", &(&smoke,))
                .map_err(|e| e.to_string())
                .and_then(|_| kga_keys(bus, "setShortcut", &(&smoke, keys::parse("F8"), SET_PRESENT_NO_AUTOLOADING)));
            if let Err(e) = bound {
                eprintln!("unisic-gpui: hotkeys: smoke-test F8: {e}");
            }
        }
        send(Event::Hotkeys(Update::Backend(Backend::KGlobalAccel)));
        for command in commands {
            if let Cmd::Set(action, list) = command {
                kga_set(bus, action, &list);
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
    const SHORTCUTS: Option<&str> = Some("org.freedesktop.portal.GlobalShortcuts");

    /// One portal request: listens for the Response before `call` sends it. The code is
    /// the Response's: 0 success, 1 cancelled by the user, 2 anything else.
    pub(crate) fn request(
        bus: &Connection,
        token: &str,
        call: impl FnOnce() -> zbus::Result<zbus::Message>,
    ) -> Result<(u32, HashMap<String, OwnedValue>), String> {
        let sender = bus.unique_name().ok_or("no unique bus name")?.trim_start_matches(':').replace('.', "_");
        let handle = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface("org.freedesktop.portal.Request")
            .and_then(|b| b.member("Response"))
            .and_then(|b| b.path(handle.as_str()))
            .map_err(|e| e.to_string())?
            .build();
        let mut responses = MessageIterator::for_match_rule(rule, bus, Some(1)).map_err(|e| e.to_string())?;
        call().map_err(|e| e.to_string())?;
        let response = responses.next().ok_or("bus closed before the portal answered")?.map_err(|e| e.to_string())?;
        response.body().deserialize().map_err(|e| e.to_string())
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
            eprintln!("unisic-gpui: hotkeys: portal app id registration: {e}");
        }
    }

    /// A session with every assigned action (the emergency stop included) bound; the ids the
    /// portal took (none when the user cancelled its dialog).
    fn portal_bind(bus: &Connection, bindings: &HashMap<Action, String>, serial: u32) -> Result<(OwnedObjectPath, Vec<String>), String> {
        let token = |kind: &str| format!("unisic_gpui_{kind}_{}_{serial}", std::process::id());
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
        let owner = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.freedesktop.DBus")
            .and_then(|b| b.member("NameOwnerChanged"))
            .and_then(|b| b.arg(0, PORTAL_NAME))
            .map(|b| b.build());
        let closed = MatchRule::builder().msg_type(Type::Signal).interface("org.freedesktop.portal.Session").and_then(|b| b.member("Closed")).map(|b| b.build());
        for rule in [owner, closed] {
            let signals = match rule.and_then(|rule| MessageIterator::for_match_rule(rule, bus, Some(16))) {
                Ok(signals) => signals,
                Err(e) => {
                    eprintln!("unisic-gpui: hotkeys: cannot watch the portal: {e}");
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

    // The interface can be there and backed by a broken implementation, so the bind
    // response is the test, not the interface's presence.
    // shortcut: the portal picks the real trigger and may ask the user; the chord shown
    // is our wish, not the portal's `trigger_description`. Show that once it matters.
    fn portal(bus: &Connection, mut bindings: HashMap<Action, String>, commands: Receiver<Cmd>, again: Sender<Cmd>) {
        register_app_id(bus);
        let activated = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface("org.freedesktop.portal.GlobalShortcuts")
            .and_then(|b| b.member("Activated"))
            .map(|b| b.build());
        match activated.and_then(|rule| MessageIterator::for_match_rule(rule, bus, Some(64))) {
            Ok(signals) => {
                std::thread::spawn(move || {
                    for message in signals.flatten() {
                        type Activated = (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>);
                        if let Ok((_, id, _, _)) = message.body().deserialize::<Activated>()
                            && let Some(action) = Action::from_id(&id)
                        {
                            send(Event::Run(crate::instance::Run::hotkey(action)));
                        }
                    }
                });
            }
            Err(e) => return eprintln!("unisic-gpui: hotkeys: cannot listen to the portal: {e}"),
        }
        let mut session: Option<OwnedObjectPath> = None;
        let mut serial = 0;
        let rebind = |session: &mut Option<OwnedObjectPath>, serial: &mut u32, bindings: &HashMap<Action, String>, changed: &[Action]| {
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
                    Err(e) => eprintln!("unisic-gpui: hotkeys: portal: {e}"),
                }
            }
            let failed = taken.is_err();
            let taken = taken.unwrap_or_default();
            for &action in bindings.keys().chain(changed) {
                let keys = bindings.get(&action).cloned().unwrap_or_default();
                let conflict = (!keys.is_empty() && !taken.iter().any(|id| id == action.id()))
                    .then(|| format!("{keys} was not bound by the desktop's shortcut portal."));
                send(Event::Hotkeys(Update::Bound { action, keys, conflict }));
            }
            !failed
        };
        let present = bus
            .call_method(PORTAL, PORTAL_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.portal.GlobalShortcuts", "version"))
            .is_ok();
        if !present {
            return;
        }
        // Counted as the backend while the first bind runs: no "unavailable" flash.
        send(Event::Hotkeys(Update::Backend(Backend::Portal)));
        if !rebind(&mut session, &mut serial, &bindings, &[]) {
            return send(Event::Hotkeys(Update::Backend(Backend::None)));
        }
        watch_portal(bus, again);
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
                            bindings.insert(action, list);
                        }
                        changed.push(action);
                        needed = true;
                    }
                    Cmd::Listening(_) | Cmd::Pressed(..) => {}
                    Cmd::Rebind(closed) => {
                        let ours = session.as_ref().map(|s| s.as_str().to_owned());
                        if closed.is_none() {
                            register_app_id(bus);
                        }
                        // Only our current session's Closed counts, not one we closed.
                        if closed.is_none() || closed == ours {
                            eprintln!("unisic-gpui: hotkeys: the portal lost our shortcuts, binding them again");
                            session = None;
                            needed = true;
                        }
                    }
                }
            }
            if needed {
                rebind(&mut session, &mut serial, &bindings, &changed);
            }
        }
    }

    /// XGrabKey on the root window (X11Hotkeys.cpp, AppContext::bindX11Hotkeys).
    pub(super) mod x11 {
        use super::{Action, Cmd, Event, Update, keys, send, taken_elsewhere};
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
                (0..self.per)
                    .find_map(|column| self.syms.chunks(self.per).position(|row| row.get(column) == Some(&sym)))
                    .map(|i| self.min + i as u8)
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
            /// CapsLock and NumLock variants. The actions none of whose chords the server
            /// gave and some of which another client holds (BadAccess).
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
                    let (mut ok, mut taken) = (false, false);
                    for (sym, mods) in keys::x11(list) {
                        let Some(kc) = keymap.keycode(sym) else { continue };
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
                        taken |= chord_taken;
                        ok |= !chord_taken;
                    }
                    if taken && !ok {
                        refused.push(action);
                    }
                }
                Ok(refused)
            }

            pub fn action(&self, keycode: u8, state: u16) -> Option<Action> {
                self.map.get(&(keycode, state & ALL_MODS)).copied()
            }
        }

        /// What is grabbed: everything, or the emergency stop alone while a recorder
        /// listens, so the chord it waits for reaches the window. Dev builds add F8 for the
        /// smoke test, a fixed key the Hotkeys page does not list (bindX11Hotkeys).
        pub fn wanted(bindings: &HashMap<Action, String>, listening: bool) -> HashMap<Action, String> {
            let dev = cfg!(debug_assertions).then(|| (Action::SmokeTest, "F8".to_owned()));
            bindings.iter().filter(|(a, _)| !listening || **a == Action::StopRecording).map(|(a, k)| (*a, k.clone())).chain(dev).collect()
        }

        pub fn serve(mut grabs: Grabs, mut bindings: HashMap<Action, String>, commands: Receiver<Cmd>, again: Sender<Cmd>) {
            let conn = grabs.conn.clone();
            std::thread::spawn(move || {
                while let Ok(event) = conn.wait_for_event() {
                    if let x11rb::protocol::Event::KeyPress(press) = event
                        && again.send(Cmd::Pressed(press.detail, press.state.into())).is_err()
                    {
                        break;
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
                            eprintln!("unisic-gpui: hotkeys: X server: {e}");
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
                        let conflict = refused.contains(&action).then(|| taken_elsewhere(action, &keys));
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
                        Cmd::Rebind(_) => {}
                    }
                }
            }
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
        let mut h = Hotkeys { backend: Backend::KGlobalAccel, bindings: HashMap::new(), conflicts: HashMap::new(), recording: None, stop: String::new(), tx: None };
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
        let mut h = Hotkeys { backend: Backend::None, bindings: HashMap::new(), conflicts: HashMap::new(), recording: None, stop: String::new(), tx: None };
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
        let h = Hotkeys { backend: Backend::KGlobalAccel, bindings, conflicts: HashMap::new(), recording: None, stop: String::new(), tx: Some(tx) };
        h.apply_all();
        let sent: Vec<(Action, String)> = rx.try_iter().filter_map(|c| if let Cmd::Set(a, k) = c { Some((a, k)) } else { None }).collect();
        assert_eq!(sent.len(), Action::HOTKEYS.len());
        assert!(sent.contains(&(Action::CaptureRegion, "Meta+Shift+2".into())) && sent.contains(&(Action::CaptureFullscreen, String::new())));
    }

    #[test]
    fn a_reordered_answer_keeps_the_users_order() {
        let mut h = Hotkeys { backend: Backend::None, bindings: HashMap::new(), conflicts: HashMap::new(), recording: None, stop: String::new(), tx: None };
        let a = Action::CaptureRegion;
        h.apply(Update::Bound { action: a, keys: "Print, Meta+Shift+2".into(), conflict: None });
        h.apply(Update::Bound { action: a, keys: "Meta+Shift+2, Print".into(), conflict: None });
        assert_eq!(h.binding(a), "Print, Meta+Shift+2");
        h.apply(Update::Bound { action: a, keys: "Meta+Shift+2".into(), conflict: None });
        assert_eq!(h.binding(a), "Meta+Shift+2");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_listening_recorder_releases_every_grab_but_the_stop() {
        let bindings = HashMap::from([(Action::CaptureRegion, "F9".to_owned()), (Action::StopRecording, "Ctrl+Esc".to_owned())]);
        // Dev builds keep F8 for the smoke test in both.
        let dev = cfg!(debug_assertions).then(|| (Action::SmokeTest, "F8".to_owned()));
        assert_eq!(linux::x11::wanted(&bindings, false), bindings.clone().into_iter().chain(dev.clone()).collect());
        assert_eq!(linux::x11::wanted(&bindings, true), HashMap::from([(Action::StopRecording, "Ctrl+Esc".to_owned())]).into_iter().chain(dev).collect());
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
            (Action::CaptureFullscreen, "Ctrl+Alt+F10, Meta+Shift+S".to_owned()),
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
        tap(&[0xffeb, 0xffe1, 0x73]);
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
        drop(nested);
    }
}
