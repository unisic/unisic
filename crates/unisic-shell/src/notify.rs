// org.freedesktop.Notifications as the original's src/notify/DesktopNotifier.cpp and
// NotificationInhibitor.cpp use it: a capture as a native notification with its
// buttons, a problem as the tray's message, the server's Inhibited flag, and KDE's
// Inhibit while a capture runs.

use crate::Shell;
#[cfg(target_os = "linux")]
use crate::{Action, dispatch};
#[cfg(target_os = "linux")]
use gpui::AppContext as _;
use gpui::{App, Global};
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

/// A capture's notification as DesktopNotifier::sendNotify words it. The paths are
/// file:// URLs already.
pub struct Capture {
    pub thumb: Option<String>,
    pub file: Option<String>,
    pub name: String,
    /// capturePopupDurationSec; 0 keeps it up.
    pub secs: u32,
}

/// One of ours that is up: what its buttons do, and what goes when it closes.
struct Up {
    act: Box<dyn FnMut(&str, &mut App)>,
    closed: Box<dyn FnOnce()>,
}

#[derive(Default)]
struct Notes {
    up: HashMap<u32, Up>,
    // AppContext::m_heldProblem: the newest problem no window showed.
    held: Option<String>,
    busy: bool,
}

impl Global for Notes {}

enum Signal {
    Action(u32, String),
    Closed(u32),
    /// The server went away; it never closes what it had up.
    Gone,
}

/// Listens to the server from the start, as the original's DesktopNotifier does.
pub(crate) fn start(cx: &mut App) {
    // A problem from before the tray goes out now.
    flush(cx);
    let (tx, rx) = async_channel::unbounded();
    #[cfg(target_os = "linux")]
    std::thread::spawn(move || linux::listen(tx));
    #[cfg(not(target_os = "linux"))]
    drop(tx);
    cx.spawn(async move |cx| {
        while let Ok(signal) = rx.recv().await {
            cx.update(|cx| match signal {
                Signal::Action(id, key) => {
                    // Taken out while it runs: the action may show another one.
                    if let Some(mut up) = cx.global_mut::<Notes>().up.remove(&id) {
                        (up.act)(&key, cx);
                        cx.global_mut::<Notes>().up.entry(id).or_insert(up);
                    }
                }
                Signal::Closed(id) => {
                    if let Some(up) = cx.global_mut::<Notes>().up.remove(&id) {
                        (up.closed)();
                    }
                }
                Signal::Gone => cx.global_mut::<Notes>().up.drain().for_each(|(_, up)| (up.closed)()),
            });
        }
    })
    .detach();
}

/// DesktopNotifier::show. `closed` runs once it is gone, or at once when the server
/// refused it.
pub fn show_capture(capture: Capture, act: impl FnMut(&str, &mut App) + 'static, closed: impl FnOnce() + 'static, cx: &mut App) {
    #[cfg(target_os = "linux")]
    {
        let sent = cx.background_spawn(async move { linux::notify(linux::capture_args(&capture)) });
        // shortcut: the id is kept once the reply is here; a close the server sends
        // before that (a 0 s timeout) leaves the entry until the server restarts.
        cx.spawn(async move |cx| {
            let id = sent.await;
            cx.update(|cx| match id {
                Some(id) => {
                    if let Some(old) = cx.default_global::<Notes>().up.insert(id, Up { act: Box::new(act), closed: Box::new(closed) }) {
                        (old.closed)();
                    }
                }
                None => closed(),
            })
        })
        .detach();
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (capture, act, cx);
        closed();
    }
}

/// AppContext::showToast for an important one while the main window is closed: it goes
/// out as the tray's message once nothing records (or the replay ring would film it).
pub fn problem(text: String, cx: &mut App) {
    cx.default_global::<Notes>().held = Some(text);
    flush(cx);
}

/// The recorder or the replay ring started or stopped.
pub(crate) fn set_busy(busy: bool, cx: &mut App) {
    cx.default_global::<Notes>().busy = busy;
    flush(cx);
}

fn flush(cx: &mut App) {
    let has_tray = cx.try_global::<Shell>().is_some_and(|s| s.tray.is_some());
    let notes = cx.default_global::<Notes>();
    if !has_tray || notes.busy {
        return;
    }
    let Some(text) = notes.held.take() else {
        return;
    };
    send("Unisic".into(), text, "dialog-warning", cx);
}

/// QSystemTrayIcon::showMessage with the Information icon: news for a user whose
/// window is in the tray. Dropped, not held, while something records (the grab would
/// film it), with notifications off, or with no tray.
pub(crate) fn news(title: String, text: String, cx: &mut App) {
    let has_tray = cx.try_global::<Shell>().is_some_and(|s| s.tray.is_some());
    if has_tray && !cx.default_global::<Notes>().busy && unisic_kit::settings::get(cx).show_notifications() {
        send(title, text, "dialog-information", cx);
    }
}

fn send(title: String, text: String, icon: &'static str, cx: &mut App) {
    #[cfg(target_os = "linux")]
    {
        let sent = cx.background_spawn(async move { linux::notify(linux::message_args(&title, &text, icon)) });
        cx.spawn(async move |cx| {
            if let Some(id) = sent.await {
                cx.update(|cx| {
                    // QSystemTrayIcon::messageClicked brings the window up.
                    let up = Up { act: Box::new(|_, cx| dispatch(Action::Show, cx)), closed: Box::new(|| {}) };
                    cx.default_global::<Notes>().up.insert(id, up);
                });
            }
        })
        .detach();
    }
    #[cfg(windows)]
    if let Some(tray) = cx.try_global::<Shell>().and_then(|s| s.tray.as_ref()) {
        tray.message(&title, &text, icon == "dialog-warning");
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (title, text, icon, cx);
}

/// The server's Inhibited flag (fullscreen app, Do Not Disturb, screen sharing), honoured
/// only once it went from off to on during this run: an inhibitor some app left on
/// before we started would mute every card for the whole session.
#[derive(Default, Clone, Copy)]
struct Inhibited {
    now: bool,
    rose: bool,
}

impl Inhibited {
    fn set(&mut self, now: bool) {
        self.rose |= now && !self.now;
        self.now = now;
    }

    fn honoured(self) -> bool {
        self.now && self.rose
    }
}

static INHIBITED: Mutex<Inhibited> = Mutex::new(Inhibited { now: false, rose: false });

/// DesktopNotifier::inhibited.
pub fn inhibited() -> bool {
    INHIBITED.lock().unwrap_or_else(PoisonError::into_inner).honoured()
}

/// NotificationInhibitor: holds the desktop's notifications back while a capture runs.
struct Hold {
    depth: u32,
    cookie: u32,
    pending: bool,
}

static HOLD: Mutex<Hold> = Mutex::new(Hold { depth: 0, cookie: 0, pending: false });

/// capDoNotDisturb: only KDE's server takes Inhibit.
pub fn can_hold() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_lowercase().contains("kde"))
}

/// devTestDoNotDisturb: takes the server's inhibition for 800 ms and says whether it
/// was granted. Blocks; false off KDE.
pub fn hold_briefly() -> bool {
    #[cfg(target_os = "linux")]
    if can_hold()
        && let Some(cookie) = linux::inhibit()
    {
        std::thread::sleep(std::time::Duration::from_millis(800));
        linux::uninhibit(cookie);
        return true;
    }
    false
}

/// AppContext::beginCaptureIsolation's part: returns whether the server inhibits
/// notifications now, before our own overlay goes up, and holds them back for the
/// capture with doNotDisturbWhileCapturing on.
pub fn capture_begins(cx: &App) -> bool {
    let inhibited = inhibited();
    if unisic_kit::settings::flag(cx, "doNotDisturbWhileCapturing") {
        let mut hold = HOLD.lock().unwrap_or_else(PoisonError::into_inner);
        hold.depth += 1;
        if can_hold() && hold.cookie == 0 && !hold.pending {
            hold.pending = true;
            #[cfg(target_os = "linux")]
            std::thread::spawn(|| {
                let cookie = linux::inhibit();
                let mut hold = HOLD.lock().unwrap_or_else(PoisonError::into_inner);
                hold.pending = false;
                hold.cookie = cookie.unwrap_or(0);
                if hold.depth == 0 {
                    release(&mut hold);
                }
            });
        }
    }
    inhibited
}

/// endCaptureIsolation's part: the capture stopped, failed or was cancelled.
pub fn capture_ends() {
    let mut hold = HOLD.lock().unwrap_or_else(PoisonError::into_inner);
    hold.depth = hold.depth.saturating_sub(1);
    if hold.depth == 0 && !hold.pending {
        release(&mut hold);
    }
}

fn release(hold: &mut Hold) {
    let cookie = std::mem::take(&mut hold.cookie);
    #[cfg(target_os = "linux")]
    if cookie != 0 {
        std::thread::spawn(move || linux::uninhibit(cookie));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cookie;
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{Capture, INHIBITED, Signal};
    use unisic_i18n::{tr, trc};
    use std::{collections::HashMap, sync::OnceLock};
    use zbus::{
        MatchRule,
        blocking::{Connection, MessageIterator},
        message::Type,
        zvariant::{OwnedValue, Value},
    };

    const SERVICE: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";
    const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

    /// app_name, replaces_id, app_icon, summary, body, actions, hints, expire_timeout.
    pub(super) type Args = (&'static str, u32, &'static str, String, String, Vec<&'static str>, HashMap<&'static str, Value<'static>>, i32);

    fn bus() -> Option<&'static Connection> {
        static BUS: OnceLock<Option<Connection>> = OnceLock::new();
        BUS.get_or_init(|| Connection::session().inspect_err(|e| eprintln!("unisic-gpui: notifications: {e}")).ok()).as_ref()
    }

    pub(super) fn capture_args(capture: &Capture) -> Args {
        // "default" is a click on the body; servers keep it out of the button row.
        let actions = vec!["default", trc("DesktopNotifier", "Open"), "open", trc("DesktopNotifier", "Open"), "copy", tr("Copy"), "upload", tr("Upload"), "delete", tr("Delete")];
        let mut hints = HashMap::from([("desktop-entry", Value::from(crate::DESKTOP_ID)), ("category", Value::from("transfer.complete"))]);
        if let Some(thumb) = &capture.thumb {
            hints.insert("image-path", Value::from(thumb.clone()));
        }
        // KDE's copy and drag take the capture's own file, once there is one.
        if let Some(file) = &capture.file {
            hints.insert("x-kde-urls", Value::from(vec![file.clone()]));
        }
        let timeout = capture.secs.saturating_mul(1000).min(i32::MAX as u32) as i32;
        ("Unisic", 0, crate::DESKTOP_ID, trc("DesktopNotifier", "Capture ready").into(), capture.name.clone(), actions, hints, timeout)
    }

    /// QSystemTrayIcon::showMessage with its 10 s, as Qt's D-Bus tray icon sends it.
    pub(super) fn message_args(title: &str, text: &str, icon: &'static str) -> Args {
        ("Unisic", 0, icon, title.into(), text.into(), vec!["default", ""], HashMap::new(), 10_000)
    }

    /// The server's id, None when it refused or there is none (a server D-Bus can start
    /// is started by the call).
    pub(super) fn notify(args: Args) -> Option<u32> {
        let reply = bus()?.call_method(Some(SERVICE), PATH, Some(SERVICE), "Notify", &args);
        match reply.and_then(|r| r.body().deserialize::<u32>()) {
            Ok(id) if id != 0 => Some(id),
            Ok(_) => None,
            Err(e) => {
                eprintln!("unisic-gpui: notification: {e}");
                None
            }
        }
    }

    pub(super) fn inhibit() -> Option<u32> {
        let args = (crate::APP_ID, tr("Screen capture or recording in progress"), HashMap::<&str, Value>::new());
        bus()?.call_method(Some(SERVICE), PATH, Some(SERVICE), "Inhibit", &args).and_then(|r| r.body().deserialize::<u32>()).ok()
    }

    pub(super) fn uninhibit(cookie: u32) {
        if let Some(bus) = bus() {
            let _ = bus.call_method(Some(SERVICE), PATH, Some(SERVICE), "UnInhibit", &cookie);
        }
    }

    fn set_inhibited(now: bool) {
        INHIBITED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set(now);
    }

    /// Runs on its own thread: the buttons pressed, the closes, the Inhibited flag, and the
    /// server coming and going.
    pub(super) fn listen(tx: async_channel::Sender<Signal>) {
        let Some(bus) = bus() else { return };
        let rule = |build: zbus::Result<zbus::match_rule::Builder<'static>>| build.map(|b| b.build());
        let ours = rule(MatchRule::builder().msg_type(Type::Signal).interface(SERVICE).and_then(|b| b.path(PATH)));
        let changed = rule(MatchRule::builder().msg_type(Type::Signal).interface(PROPERTIES).and_then(|b| b.path(PATH)).and_then(|b| b.arg(0, SERVICE)));
        let owner = rule(
            MatchRule::builder()
                .msg_type(Type::Signal)
                .sender("org.freedesktop.DBus")
                .and_then(|b| b.member("NameOwnerChanged"))
                .and_then(|b| b.arg(0, SERVICE)),
        );
        let streams: Vec<MessageIterator> =
            [ours, changed, owner].into_iter().filter_map(|r| r.and_then(|r| MessageIterator::for_match_rule(r, bus, Some(16))).ok()).collect();
        // Seeded after the subscription, so a change in between is not lost.
        if crate::dialogs::on_session_bus(SERVICE) {
            let seed = bus.call_method(Some(SERVICE), PATH, Some(PROPERTIES), "Get", &(SERVICE, "Inhibited"));
            if let Some(now) = seed.ok().and_then(|r| r.body().deserialize::<OwnedValue>().ok()).and_then(|v| bool::try_from(v).ok()) {
                // The first value is no transition: a stuck inhibitor stays ignored.
                INHIBITED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now = now;
            }
        }
        for stream in streams {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for message in stream.flatten() {
                    let header = message.header();
                    let signal = match header.member().map(|m| m.as_str()) {
                        Some("ActionInvoked") => message.body().deserialize::<(u32, String)>().ok().map(|(id, key)| Signal::Action(id, key)),
                        Some("NotificationClosed") => message.body().deserialize::<(u32, u32)>().ok().map(|(id, _)| Signal::Closed(id)),
                        Some("PropertiesChanged") => {
                            let body = message.body();
                            let changed = body.deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>().ok();
                            if let Some(now) = changed.and_then(|(_, mut c, _)| c.remove("Inhibited")).and_then(|v| bool::try_from(v).ok()) {
                                set_inhibited(now);
                            }
                            None
                        }
                        // Only a server leaving orphans what it had up.
                        Some("NameOwnerChanged") => {
                            message.body().deserialize::<(String, String, String)>().ok().filter(|(_, old, _)| !old.is_empty()).map(|_| Signal::Gone)
                        }
                        _ => None,
                    };
                    if let Some(signal) = signal
                        && tx.send_blocking(signal).is_err()
                    {
                        break;
                    }
                }
            });
        }
    }

    #[test]
    fn a_capture_goes_out_with_its_buttons_thumbnail_file_and_expiry() {
        let capture = Capture { thumb: Some("file:///c/notif-1.png".into()), file: Some("file:///p/a%20b.png".into()), name: "a b.png".into(), secs: 8 };
        let (app, replaces, icon, summary, body, actions, hints, timeout) = capture_args(&capture);
        assert_eq!((app, replaces, icon, summary.as_str(), body.as_str(), timeout), ("Unisic", 0, crate::DESKTOP_ID, "Capture ready", "a b.png", 8000));
        assert_eq!(actions.chunks(2).map(|a| a[0]).collect::<Vec<_>>(), ["default", "open", "copy", "upload", "delete"]);
        assert_eq!(hints["image-path"], Value::from("file:///c/notif-1.png"));
        assert_eq!(hints["x-kde-urls"], Value::from(vec!["file:///p/a%20b.png".to_string()]));
        assert_eq!(hints["category"], Value::from("transfer.complete"));
        // Unsaved, and kept up: no file to hand over, no expiry.
        let (.., hints, timeout) = capture_args(&Capture { thumb: None, file: None, secs: 0, ..capture });
        assert_eq!((hints.len(), timeout), (2, 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inhibitor_on_before_the_start_is_ignored_until_it_rises_again() {
        let mut stuck = Inhibited { now: true, rose: false };
        assert!(!stuck.honoured());
        stuck.set(true);
        assert!(!stuck.honoured());
        stuck.set(false);
        stuck.set(true);
        assert!(stuck.honoured());
        let mut fresh = Inhibited::default();
        fresh.set(true);
        assert!(fresh.honoured());
        fresh.set(false);
        assert!(!fresh.honoured());
    }
}
