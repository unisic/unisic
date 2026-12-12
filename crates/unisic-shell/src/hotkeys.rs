// Global hotkeys, after unisic/src/hotkeys and AppContext::defineHotkeys: KGlobalAccel
// over D-Bus under KWin, the GlobalShortcuts portal elsewhere. The desktop's answer is
// the truth: what it reports bound is what the settings show and what gets stored.
//
// Every binding starts unassigned: the original's default chords belong to the real
// Unisic, which may run on the same desktop.
//
// shortcut: no XGrabKey backend (gpui is built without X11 here, x11rb would be a new
// dependency) and no RegisterHotKey on Windows; both report Backend::None and the
// Hotkeys pane says so. Add them with the X11 and Windows ports.

use crate::{Action, keys};
use gpui::{App, FocusHandle};
use std::{collections::HashMap, path::PathBuf, sync::mpsc};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backend {
    /// Still probing, or this desktop has no way to bind a global key.
    None,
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

pub struct Hotkeys {
    pub backend: Backend,
    /// Portable chord lists ("Meta+Shift+1, Print") by action; absent is unassigned.
    pub bindings: HashMap<Action, String>,
    /// Why an action's key does not work, shown on its row.
    pub conflicts: HashMap<Action, String>,
    pub recording: Option<Recording>,
    tx: Option<mpsc::Sender<Cmd>>,
}

enum Cmd {
    /// Bind exactly these chords (the user's edit), "" unbinds.
    Set(Action, String),
}

/// Bindings are the one thing the shell stores itself: hotkeys.json next to the
/// history, `{"capture-region": "Meta+Shift+F9"}`.
fn store_path() -> Option<PathBuf> {
    let dir = std::env::var_os("UNISIC_GPUI_DATA")
        .map(PathBuf::from)
        .or_else(|| dirs::data_dir().map(|d| d.join(crate::APP_ID)))?;
    Some(dir.join("hotkeys.json"))
}

fn load() -> HashMap<Action, String> {
    let stored: HashMap<String, String> = store_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    stored.into_iter().filter_map(|(id, keys)| Some((Action::from_id(&id)?, keys))).filter(|(_, k)| !k.is_empty()).collect()
}

fn save(bindings: &HashMap<Action, String>) {
    let Some(path) = store_path() else { return };
    let stored: HashMap<&str, &str> = bindings.iter().map(|(a, k)| (a.id(), k.as_str())).collect();
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
        // Whole file or none: a torn write would read back as no bindings at all.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&stored).unwrap_or_default())?;
        std::fs::rename(tmp, &path)
    });
    if let Err(e) = written {
        eprintln!("unisic-gpui: {}: {e}", path.display());
    }
}

impl Hotkeys {
    /// `desktop` false binds nothing: the rows show the stored keys, disabled.
    pub(crate) fn start(desktop: bool) -> Self {
        let bindings = load();
        #[cfg(target_os = "linux")]
        let tx = desktop.then(|| {
            let (tx, rx) = mpsc::channel();
            let stored = bindings.clone();
            std::thread::spawn(move || linux::run(stored, rx));
            tx
        });
        #[cfg(not(target_os = "linux"))]
        let tx = {
            let _ = desktop;
            None
        };
        Self { backend: Backend::None, bindings, conflicts: HashMap::new(), recording: None, tx }
    }

    pub(crate) fn apply(&mut self, update: Update) {
        match update {
            Update::Backend(backend) => self.backend = backend,
            Update::Bound { action, keys, conflict } => {
                let before = self.bindings.get(&action).cloned().unwrap_or_default();
                if keys.is_empty() {
                    self.bindings.remove(&action);
                } else {
                    self.bindings.insert(action, keys.clone());
                }
                match conflict {
                    Some(text) => self.conflicts.insert(action, text),
                    None => self.conflicts.remove(&action),
                };
                if before != keys {
                    save(&self.bindings);
                }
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

    /// "Apply hotkeys": asserts every stored binding again.
    pub fn apply_all(&self) {
        for (&action, keys) in &self.bindings {
            self.set(action, keys.clone());
        }
    }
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
        hotkeys.recording = None;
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
            cx.global_mut::<crate::Shell>().hotkeys.recording = None;
            window.refresh();
        });
        Recording { action, focus, held: String::new(), _blur }
    });
    cx.global_mut::<crate::Shell>().hotkeys.recording = recording;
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
mod linux {
    use super::{Backend, Cmd, Update};
    use crate::{Action, Event, keys, send};
    use std::{collections::HashMap, sync::mpsc::Receiver, time::Duration};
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

    pub fn run(stored: HashMap<Action, String>, commands: Receiver<Cmd>) {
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
        // UNISIC_GPUI_HOTKEYS=portal takes the portal on a KDE desktop.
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
        if kde && forced != "portal" {
            let started = has_name("org.kde.kglobalaccel")
                || bus
                    .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "StartServiceByName", &("org.kde.kglobalaccel", 0u32))
                    .is_ok();
            if started {
                return kglobalaccel(&bus, stored, commands);
            }
            eprintln!("unisic-gpui: hotkeys: KGlobalAccel is not on the bus");
        }
        portal(&bus, stored, commands);
    }

    /// KGlobalAccel's canonical id: component, action, and their display names.
    // A Vec: an array would go out as a struct (ssss), the daemon wants a list (as).
    fn id(action: Action) -> Vec<&'static str> {
        vec![COMPONENT, action.id(), COMPONENT_FRIENDLY, action.label()]
    }

    fn kga_keys(bus: &Connection, method: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<Vec<i32>, String> {
        let reply = bus.call_method(KGA, KGA_PATH, KGA_IFACE, method, body).map_err(|e| e.to_string())?;
        reply.body().deserialize().map_err(|e| e.to_string())
    }

    /// Who a press of `key` goes to, when that is not us: "Unisic (Capture region)".
    fn foreign_owner(bus: &Connection, key: i32) -> Option<String> {
        let reply = bus.call_method(KGA, KGA_PATH, KGA_IFACE, "action", &key).ok()?;
        let owner: Vec<String> = reply.body().deserialize().ok()?;
        let component = owner.first().filter(|c| !c.is_empty() && *c != COMPONENT)?;
        let name = owner.get(2).filter(|n| !n.is_empty()).unwrap_or(component);
        Some(match owner.get(3).filter(|a| !a.is_empty()) {
            Some(action) => format!("{name} ({action})"),
            None => name.clone(),
        })
    }

    /// The conflict line for the wished keys the daemon refused, or accepted while
    /// their presses still resolve to another component.
    fn conflict(bus: &Connection, wished: &[i32], active: &[i32]) -> Option<String> {
        let dead: Vec<(i32, Option<String>)> = wished
            .iter()
            .map(|&k| (k, foreign_owner(bus, k)))
            .filter(|(k, owner)| owner.is_some() || !active.contains(k))
            .collect();
        let (_, owner) = dead.first()?;
        let chords = keys::format(&dead.iter().map(|(k, _)| *k).collect::<Vec<_>>());
        Some(match owner {
            Some(owner) => format!(
                "{chords} is taken by {owner}. Pick another key, or free it on the Shortcuts page of System Settings."
            ),
            None => format!("{chords} is taken by another application. Pick another key."),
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
        let conflict = conflict(bus, &wished, &active);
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
            // IsDefault alone, with autoloading: only the default column is written
            // (empty, we ship no defaults), and a key the user set here or in System
            // Settings is loaded back, never clobbered. The reply echoes the request
            // even when nothing is active, so the real state is queried.
            let _ = kga_keys(bus, "setShortcut", &(id(action), Vec::<i32>::new(), IS_DEFAULT));
            let active = kga_keys(bus, "shortcut", &(id(action),)).unwrap_or_default();
            match stored.get(&action) {
                // The daemon lost a binding we hold (a wiped kglobalshortcutsrc): assert it.
                Some(list) if active.iter().all(|&k| k == 0) => kga_set(bus, action, list),
                _ => {
                    let conflict = conflict(bus, &active, &active);
                    send(Event::Hotkeys(Update::Bound { action, keys: keys::format(&active), conflict }));
                }
            }
        }
        send(Event::Hotkeys(Update::Backend(Backend::KGlobalAccel)));
        for Cmd::Set(action, list) in commands {
            kga_set(bus, action, &list);
        }
    }

    fn kga_signals(signals: MessageIterator) {
        for message in signals.flatten() {
            let header = message.header();
            let body = message.body();
            match header.member().map(|m| m.as_str()) {
                Some("globalShortcutPressed") => {
                    let Ok((component, action, _)) = body.deserialize::<(String, String, i64)>() else { continue };
                    if component == COMPONENT
                        && let Some(action) = Action::from_id(&action)
                    {
                        send(Event::Action(action));
                    }
                }
                // An edit on the Shortcuts page of System Settings: show it here too.
                Some("yourShortcutGotChanged") => {
                    let Ok((id, active)) = body.deserialize::<(Vec<String>, Vec<i32>)>() else { continue };
                    if id.first().is_some_and(|c| c == COMPONENT)
                        && let Some(action) = id.get(1).and_then(|a| Action::from_id(a))
                    {
                        send(Event::Hotkeys(Update::Bound { action, keys: keys::format(&active), conflict: None }));
                    }
                }
                _ => {}
            }
        }
    }

    const PORTAL: Option<&str> = Some("org.freedesktop.portal.Desktop");
    const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
    const SHORTCUTS: Option<&str> = Some("org.freedesktop.portal.GlobalShortcuts");

    /// One portal request: listens for the Response before `call` sends it.
    fn request(
        bus: &Connection,
        token: &str,
        call: impl FnOnce() -> zbus::Result<zbus::Message>,
    ) -> Result<HashMap<String, OwnedValue>, String> {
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
        let (code, results): (u32, HashMap<String, OwnedValue>) = response.body().deserialize().map_err(|e| e.to_string())?;
        if code == 0 { Ok(results) } else { Err(format!("portal request refused (code {code})")) }
    }

    /// A session with every assigned action bound; the ids the portal took.
    fn portal_bind(bus: &Connection, bindings: &HashMap<Action, String>, serial: u32) -> Result<(OwnedObjectPath, Vec<String>), String> {
        let token = |kind: &str| format!("unisic_gpui_{kind}_{}_{serial}", std::process::id());
        let (create, session, bind) = (token("create"), token("session"), token("bind"));
        let options = HashMap::from([("handle_token", Value::from(create.as_str())), ("session_handle_token", Value::from(session.as_str()))]);
        let created = request(bus, &create, || bus.call_method(PORTAL, PORTAL_PATH, SHORTCUTS, "CreateSession", &(options,)))?;
        let session = created.get("session_handle").and_then(|v| v.downcast_ref::<&str>().ok()).ok_or("no session handle")?;
        let session = OwnedObjectPath::try_from(session).map_err(|e| e.to_string())?;
        let shortcuts: Vec<(&str, HashMap<&str, Value>)> = bindings
            .iter()
            .map(|(action, list)| {
                let mut about = HashMap::from([("description", Value::from(action.label()))]);
                let trigger = keys::portal_trigger(list);
                if !trigger.is_empty() {
                    about.insert("preferred_trigger", Value::from(trigger));
                }
                (action.id(), about)
            })
            .collect();
        let options = HashMap::from([("handle_token", Value::from(bind.as_str()))]);
        let bound = request(bus, &bind, || bus.call_method(PORTAL, PORTAL_PATH, SHORTCUTS, "BindShortcuts", &(&session, shortcuts, "", options)))?;
        let taken: Vec<(String, HashMap<String, OwnedValue>)> =
            bound.get("shortcuts").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
        Ok((session, taken.into_iter().map(|(id, _)| id).collect()))
    }

    // The interface can be there and backed by a broken implementation, so the bind
    // response is the test, not the interface's presence.
    // shortcut: the portal picks the real trigger and may ask the user; the chord shown
    // is our wish, not the portal's `trigger_description`. Show that once it matters.
    fn portal(bus: &Connection, mut bindings: HashMap<Action, String>, commands: Receiver<Cmd>) {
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
                            send(Event::Action(action));
                        }
                    }
                });
            }
            Err(e) => return eprintln!("unisic-gpui: hotkeys: cannot listen to the portal: {e}"),
        }
        let mut session: Option<OwnedObjectPath> = None;
        let mut serial = 0;
        let mut rebind = |bindings: &HashMap<Action, String>, changed: Option<Action>| {
            // A session's shortcuts cannot be changed: close it and bind a new one.
            if let Some(old) = session.take() {
                let _ = bus.call_method(PORTAL, old.as_str(), Some("org.freedesktop.portal.Session"), "Close", &());
            }
            // No binding, no session: an empty one would only raise the consent dialog.
            let taken = if bindings.is_empty() {
                Ok(Vec::new())
            } else {
                serial += 1;
                portal_bind(bus, bindings, serial).map(|(path, taken)| {
                    session = Some(path);
                    taken
                })
            };
            let failed = taken.as_ref().err().cloned();
            if let Some(e) = &failed {
                eprintln!("unisic-gpui: hotkeys: portal: {e}");
            }
            let taken = taken.unwrap_or_default();
            for action in bindings.keys().copied().chain(changed) {
                let keys = bindings.get(&action).cloned().unwrap_or_default();
                let conflict = (!keys.is_empty() && !taken.iter().any(|id| id == action.id()))
                    .then(|| format!("{keys} was not bound by the desktop's shortcut portal."));
                send(Event::Hotkeys(Update::Bound { action, keys, conflict }));
            }
            failed.is_none()
        };
        let present = bus
            .call_method(PORTAL, PORTAL_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.portal.GlobalShortcuts", "version"))
            .is_ok();
        if !present || !rebind(&bindings, None) {
            return;
        }
        send(Event::Hotkeys(Update::Backend(Backend::Portal)));
        for Cmd::Set(action, list) in commands {
            if list.is_empty() {
                bindings.remove(&action);
            } else {
                bindings.insert(action, list);
            }
            rebind(&bindings, Some(action));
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
    fn the_desktops_answer_replaces_the_binding_and_the_conflict() {
        let mut h = Hotkeys { backend: Backend::None, bindings: HashMap::new(), conflicts: HashMap::new(), recording: None, tx: None };
        // SAFETY: tests of this crate that read the variable set the same value.
        unsafe { std::env::set_var("UNISIC_GPUI_DATA", std::env::temp_dir().join(format!("unisic-shell-test-{}", std::process::id()))) };
        let a = Action::CaptureRegion;
        h.apply(Update::Bound { action: a, keys: "F9".into(), conflict: Some("taken".into()) });
        assert_eq!((h.binding(a), h.conflicts.get(&a).map(String::as_str)), ("F9", Some("taken")));
        assert_eq!(load().get(&a).map(String::as_str), Some("F9"));
        h.apply(Update::Bound { action: a, keys: String::new(), conflict: None });
        assert_eq!((h.binding(a), h.conflicts.get(&a)), ("", None));
        assert!(load().is_empty());
        h.apply(Update::Backend(Backend::Portal));
        assert_eq!(h.backend, Backend::Portal);
        let _ = std::fs::remove_dir_all(store_path().unwrap().parent().unwrap());
    }
}
