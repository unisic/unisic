// org.freedesktop.Notifications as the original's src/notify/DesktopNotifier.cpp and
// NotificationInhibitor.cpp use it: a capture as a native notification with its
// buttons, a problem as the tray's message, the server's Inhibited flag, and KDE's
// Inhibit while a capture runs. On Windows: the shell's notification state and Focus
// Assist set to alarms only while a capture runs (win below).

use crate::Shell;
use crate::{Action, dispatch};
#[cfg(target_os = "linux")]
use gpui::AppContext as _;
use gpui::{App, Global};
use std::{
    collections::BTreeMap,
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

/// What a click on a message does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// QSystemTrayIcon::messageClicked brings the window up.
    Show,
    /// Restarts into the installed update.
    Restart,
    /// Brings the window up with the activity log open.
    Log,
}

pub(crate) fn clicked(click: Click, cx: &mut App) {
    if click == Click::Restart {
        return crate::update::clicked(cx);
    }
    dispatch(Action::Show, cx);
    if click == Click::Log {
        crate::dialogs::show(crate::dialogs::Dialog::Log, cx);
    }
}

/// One of ours that is up: what its buttons do, and what goes when it closes.
struct Up {
    act: Box<dyn FnMut(&str, &mut App)>,
    closed: Box<dyn FnOnce()>,
    /// A capture's: `act` holds the whole picture for its buttons.
    #[cfg(target_os = "linux")]
    capture: bool,
}

/// Captures whose buttons still work. A server that keeps them all up (0 s, or one that
/// tells of no close) would hold every picture taken: 33 MB each on a 4K screen.
#[cfg(target_os = "linux")]
const CAPTURES_UP: usize = 8;

#[derive(Default)]
struct Notes {
    // By id, which a server counts up: the first one is the oldest.
    up: BTreeMap<u32, Up>,
    // AppContext::m_heldProblem: the newest problem no window showed.
    held: Option<String>,
    busy: bool,
    /// The question of an installed update, until a recording to a file is over.
    question: Option<String>,
    /// That the log has an error, until a recording to a file is over.
    error: Option<String>,
    recording: bool,
}

impl Global for Notes {}

#[cfg(target_os = "linux")]
impl Notes {
    /// Takes in one that went up, and gives back the capture that has to go for it.
    fn went_up(&mut self, id: u32, up: Up) -> Option<u32> {
        if let Some(old) = self.up.insert(id, up) {
            (old.closed)();
        }
        let mut captures = self.up.iter().filter(|(_, up)| up.capture).map(|(id, _)| *id);
        let oldest = captures.next()?;
        if captures.count() < CAPTURES_UP {
            return None;
        }
        (self.up.remove(&oldest)?.closed)();
        Some(oldest)
    }
}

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
    #[cfg(windows)]
    {
        // The first value is no transition, as on Linux.
        INHIBITED.lock().unwrap_or_else(PoisonError::into_inner).now = win::quiet();
        // A run that ended while it held Focus Assist gives the user's own setting back.
        std::thread::spawn(win::restore);
    }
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
                Signal::Gone => std::mem::take(&mut cx.global_mut::<Notes>().up).into_values().for_each(|up| (up.closed)()),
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
                    let up = Up { act: Box::new(act), closed: Box::new(closed), capture: true };
                    if let Some(oldest) = cx.default_global::<Notes>().went_up(id, up) {
                        cx.background_spawn(async move { linux::close(oldest) }).detach();
                    }
                }
                None => closed(),
            })
        })
        .detach();
    }
    #[cfg(not(target_os = "linux"))]
    {
        use unisic_i18n::{tr, trc};
        // A tray balloon and osascript take no buttons and tell of no close; a click on the
        // balloon brings the window up. An empty text would take the balloon down.
        let _ = act;
        let text = if capture.name.is_empty() { tr("Screenshot").into() } else { capture.name };
        send(trc("DesktopNotifier", "Capture ready").into(), text, "dialog-information", Click::Show, cx);
        closed();
    }
}

/// AppContext::showToast for an important one while the main window is closed: it goes
/// out as the tray's message once nothing records (or the replay ring would film it).
pub fn problem(text: String, cx: &mut App) {
    cx.default_global::<Notes>().held = Some(text);
    flush_soon(cx);
}

/// Tells that the log has an error; a click opens it. Waits for a recording to a file as
/// `ask_restart` does. Not a toast even with the main window open. False with notifications off.
pub(crate) fn error(text: String, cx: &mut App) -> bool {
    let on = unisic_kit::settings::get(cx).show_notifications();
    if on {
        cx.default_global::<Notes>().error = Some(text);
        flush_soon(cx);
    }
    on
}

/// One failure is often both a problem and an error in the log: the wait makes them one message.
fn flush_soon(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
        cx.update(flush);
    })
    .detach();
}

/// The one time an installed update asks to be restarted into; a click does it. Waits for
/// a recording to a file, not for the replay ring, which may run all day.
pub(crate) fn ask_restart(text: String, cx: &mut App) {
    if unisic_kit::settings::get(cx).show_notifications() {
        cx.default_global::<Notes>().question = Some(text);
        flush(cx);
    }
}

/// The recorder or the replay ring started or stopped.
pub(crate) fn set_busy(now: &crate::tray::Dynamic, cx: &mut App) {
    let notes = cx.default_global::<Notes>();
    (notes.busy, notes.recording) = (now.badged(), now.recording);
    flush(cx);
}

fn flush(cx: &mut App) {
    let has_tray = cx.try_global::<Shell>().is_some_and(|s| s.tray.is_some());
    let (warning, question) = cx.default_global::<Notes>().due(has_tray);
    if let Some((text, click)) = warning {
        send("Unisic".into(), text, "dialog-warning", click, cx);
    }
    if let Some(text) = question {
        send("Unisic".into(), text, "dialog-information", Click::Restart, cx);
    }
}

impl Notes {
    /// Takes out what may go up now: the problem and the error as one, and the question.
    fn due(&mut self, has_tray: bool) -> (Option<(String, Click)>, Option<String>) {
        let problem = if self.busy || !has_tray { None } else { self.held.take() };
        let question = if self.recording || !has_tray { None } else { self.question.take() };
        // Only on Windows is a message the tray icon's own.
        let error = if self.recording || (cfg!(windows) && !has_tray) { None } else { self.error.take() };
        let warning = match (problem, error) {
            (Some(problem), Some(error)) => Some((format!("{problem}\n{error}"), Click::Log)),
            (Some(problem), None) => Some((problem, Click::Show)),
            (None, error) => error.map(|error| (error, Click::Log)),
        };
        (warning, question)
    }
}

/// QSystemTrayIcon::showMessage with the Information icon: news for a user whose
/// window is in the tray. Dropped, not held, while something records (the grab would
/// film it), with notifications off, or with no tray.
pub(crate) fn news(title: String, text: String, cx: &mut App) {
    let has_tray = cx.try_global::<Shell>().is_some_and(|s| s.tray.is_some());
    if has_tray && !cx.default_global::<Notes>().busy && unisic_kit::settings::get(cx).show_notifications() {
        send(title, text, "dialog-information", Click::Show, cx);
    }
}

fn send(title: String, text: String, icon: &'static str, click: Click, cx: &mut App) {
    #[cfg(target_os = "linux")]
    {
        let sent = cx.background_spawn(async move { linux::notify(linux::message_args(&title, &text, icon)) });
        cx.spawn(async move |cx| {
            if let Some(id) = sent.await {
                cx.update(|cx| {
                    let up = Up { act: Box::new(move |_, cx| clicked(click, cx)), closed: Box::new(|| {}), capture: false };
                    cx.default_global::<Notes>().went_up(id, up);
                });
            }
        })
        .detach();
    }
    #[cfg(windows)]
    if let Some(tray) = cx.try_global::<Shell>().and_then(|s| s.tray.as_ref()) {
        tray.message(&title, &text, icon == "dialog-warning", click);
    }
    // Shows as Script Editor's: an app's own needs UNUserNotificationCenter and a signed bundle.
    #[cfg(target_os = "macos")]
    {
        let _ = (icon, click);
        let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let script = format!("display notification {} with title {}", quote(&text), quote(&title));
        cx.background_executor().spawn(async move {
            use std::process::{Command, Stdio};
            let _ = Command::new("/usr/bin/osascript").args(["-e", &script]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        })
        .detach();
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    let _ = (title, text, icon, click, cx);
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

/// DesktopNotifier::inhibited. Windows has no change to listen to: the state is asked on
/// each call, one shell32 call.
pub fn inhibited() -> bool {
    #[cfg(windows)]
    {
        let now = win::quiet();
        INHIBITED.lock().unwrap_or_else(PoisonError::into_inner).set(now);
    }
    INHIBITED.lock().unwrap_or_else(PoisonError::into_inner).honoured()
}

/// NotificationInhibitor: holds the desktop's notifications back while a capture runs.
struct Hold {
    depth: u32,
    cookie: u32,
    pending: bool,
}

static HOLD: Mutex<Hold> = Mutex::new(Hold { depth: 0, cookie: 0, pending: false });

#[cfg(target_os = "linux")]
use linux as held;
#[cfg(windows)]
use win as held;

/// capDoNotDisturb: only KDE's server takes Inhibit; on Windows, the Focus Assist
/// settings object must be there.
pub fn can_hold() -> bool {
    #[cfg(windows)]
    return win::available();
    #[cfg(not(windows))]
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_lowercase().contains("kde"))
}

/// devTestDoNotDisturb: takes the server's inhibition for 800 ms and says whether it
/// was granted. Blocks; false off KDE and where Windows has no Focus Assist to set.
pub fn hold_briefly() -> bool {
    #[cfg(any(target_os = "linux", windows))]
    if can_hold()
        && let Some(cookie) = held::inhibit()
    {
        std::thread::sleep(std::time::Duration::from_millis(800));
        held::uninhibit(cookie);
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
            #[cfg(any(target_os = "linux", windows))]
            std::thread::spawn(|| {
                let cookie = held::inhibit();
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
    #[cfg(any(target_os = "linux", windows))]
    if cookie != 0 {
        std::thread::spawn(move || held::uninhibit(cookie));
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = cookie;
}

/// Windows has no documented way to turn Focus Assist (Windows 11: Do not disturb) on.
/// UNDOCUMENTED: this follows the QuietHoursSettings COM class as Rafael Rivera's IDL
/// describes it (gist.github.com/riverar/085d98ffb1343e92225a10817109b2e3), and the
/// profile ids WinDndToggle (github.com/HalZheng/WinDndToggle, tested on Windows 11
/// 23H2) and the Windhawk "Mac Island & Dock" mod write. Windows may change or drop it:
/// every call is checked, and a missing object only leaves the Settings row grayed.
/// The profile the user had is kept in a file before ours is set, so a run that ends
/// without giving it back (a crash, a power cut) gives it back at the next start.
#[cfg(windows)]
mod win {
    use std::{
        ffi::c_void,
        path::PathBuf,
        sync::{Mutex, OnceLock, PoisonError},
    };
    use windows_sys::{
        Win32::{
            System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize},
            UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
        },
        core::{GUID, HRESULT, IUnknown_Vtbl, PCWSTR, PWSTR},
    };

    const CLSID_QUIET_HOURS_SETTINGS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
    const IID_IQUIET_HOURS_SETTINGS: GUID = GUID::from_u128(0x6bff4732_81ec_4ffb_ae67_b6c1bc29631f);
    /// Only alarms get through: priority apps would show in the capture too.
    const ALARMS_ONLY: &str = "Microsoft.QuietHoursProfile.AlarmsOnly";
    const PROFILE: &str = "Microsoft.QuietHoursProfile.";

    /// IQuietHoursSettings up to the two slots used: get_ and put_UserSelectedProfile
    /// come right after IUnknown's three.
    #[repr(C)]
    struct Vtbl {
        base: IUnknown_Vtbl,
        get_user_selected_profile: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
        put_user_selected_profile: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    }

    struct Settings(*mut c_void);

    impl Settings {
        fn vtbl(&self) -> &Vtbl {
            // SAFETY: a COM object starts with its vtable pointer; the object lives while self does.
            unsafe { &**self.0.cast::<*const Vtbl>() }
        }

        fn profile(&self) -> Option<String> {
            let mut text: PWSTR = std::ptr::null_mut();
            // SAFETY: the out pointer is valid; the string is CoTaskMemAlloc'd, freed below.
            unsafe {
                if (self.vtbl().get_user_selected_profile)(self.0, &mut text) < 0 || text.is_null() {
                    return None;
                }
                let len = (0..).take_while(|i| *text.add(*i) != 0).count();
                let profile = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
                CoTaskMemFree(text.cast());
                Some(profile)
            }
        }

        fn set(&self, profile: &str) -> bool {
            let wide: Vec<u16> = profile.encode_utf16().chain([0]).collect();
            // SAFETY: a NUL-terminated string that outlives the call.
            unsafe { (self.vtbl().put_user_selected_profile)(self.0, wide.as_ptr()) >= 0 }
        }
    }

    impl Drop for Settings {
        fn drop(&mut self) {
            // SAFETY: the reference CoCreateInstance gave us.
            unsafe { (self.vtbl().base.Release)(self.0) };
        }
    }

    /// Runs `f` with the settings object, None when it cannot be made. An out-of-process
    /// call each: a few ms.
    fn with<T>(f: impl FnOnce(&Settings) -> Option<T>) -> Option<T> {
        // SAFETY: COM is left as found: uninitialized only when this call initialized it.
        unsafe {
            let init = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
            let mut object = std::ptr::null_mut();
            let made = CoCreateInstance(&CLSID_QUIET_HOURS_SETTINGS, std::ptr::null_mut(), CLSCTX_ALL, &IID_IQUIET_HOURS_SETTINGS, &mut object);
            let out = if made >= 0 && !object.is_null() { f(&Settings(object)) } else { None };
            if init >= 0 {
                CoUninitialize();
            }
            out
        }
    }

    /// Asked once, on a thread of its own so the caller's COM apartment does not matter.
    pub(super) fn available() -> bool {
        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        *AVAILABLE.get_or_init(|| std::thread::spawn(|| with(Settings::profile).is_some_and(|p| p.starts_with(PROFILE))).join().unwrap_or(false))
    }

    fn marker() -> PathBuf {
        unisic_settings::config_dir().join("focus-assist-held")
    }

    /// Holding and giving back never interleave: a give back between our read and our
    /// set would leave the hold without its marker.
    static TURN: Mutex<()> = Mutex::new(());

    /// Some(1) when we set alarms only; None when it was so already (nothing to give
    /// back) or could not be set.
    pub(super) fn inhibit() -> Option<u32> {
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        with(|settings| {
            let before = settings.profile().filter(|p| p.starts_with(PROFILE) && p != ALARMS_ONLY)?;
            let marker = marker();
            let _ = std::fs::create_dir_all(marker.parent()?);
            // The marker first: a crash right after the set still gives it back.
            std::fs::write(&marker, &before).ok()?;
            if settings.set(ALARMS_ONLY) {
                Some(1)
            } else {
                let _ = std::fs::remove_file(&marker);
                None
            }
        })
    }

    pub(super) fn uninhibit(_: u32) {
        restore();
    }

    /// Gives back the profile the marker names, unless the user changed it since; the
    /// marker stays while the settings object cannot be reached.
    pub(super) fn restore() {
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let marker = marker();
        let Ok(before) = std::fs::read_to_string(&marker) else { return };
        let before = before.trim();
        let done = with(|settings| {
            let now = settings.profile()?;
            Some(!before.starts_with(PROFILE) || now != ALARMS_ONLY || settings.set(before))
        });
        if done == Some(true) {
            let _ = std::fs::remove_file(&marker);
        }
    }

    /// SHQueryUserNotificationState (documented): a fullscreen app or game, presentation
    /// mode, or the quiet first hour of a new account.
    pub(super) fn quiet() -> bool {
        let mut state = 0;
        // SAFETY: the out value is valid for the call.
        let asked = unsafe { SHQueryUserNotificationState(&mut state) } >= 0;
        asked && matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE | QUNS_QUIET_TIME)
    }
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

    /// The server tells of it with NotificationClosed, for an entry already gone here.
    pub(super) fn close(id: u32) {
        if let Some(Err(e)) = bus().map(|bus| bus.call_method(Some(SERVICE), PATH, Some(SERVICE), "CloseNotification", &id)) {
            eprintln!("unisic-gpui: notification: {e}");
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
pub(crate) fn question(cx: &App) -> Option<String> {
    cx.try_global::<Notes>().and_then(|notes| notes.question.clone())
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

    #[test]
    fn an_error_joins_its_problem_and_waits_for_a_recording_but_not_for_the_replay() {
        let mut notes = Notes { busy: true, recording: true, held: Some("Not saved".into()), error: Some("See the log".into()), ..Default::default() };
        assert_eq!(notes.due(true), (None, None));
        (notes.busy, notes.recording) = (false, false);
        assert_eq!(notes.due(true).0, Some(("Not saved\nSee the log".into(), Click::Log)));
        assert_eq!(notes.due(true), (None, None));
        // The replay ring runs all day.
        notes = Notes { busy: true, held: Some("Not saved".into()), error: Some("See the log".into()), ..Default::default() };
        assert_eq!(notes.due(true).0, Some(("See the log".into(), Click::Log)));
        notes.busy = false;
        assert_eq!(notes.due(false).0, None);
        assert_eq!(notes.due(true).0, Some(("Not saved".into(), Click::Show)));
        notes.error = Some("See the log".into());
        assert_eq!(notes.due(false).0.is_some(), !cfg!(windows));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_ninth_capture_that_stays_up_lets_the_oldest_one_go() {
        use std::{cell::RefCell, rc::Rc};
        let gone = Rc::new(RefCell::new(Vec::new()));
        let mut notes = Notes::default();
        let up = |id: u32, capture| {
            let gone = gone.clone();
            Up { act: Box::new(|_, _| {}), closed: Box::new(move || gone.borrow_mut().push(id)), capture }
        };
        notes.went_up(1, up(1, false));
        for id in 2..10 {
            assert_eq!(notes.went_up(id, up(id, true)), None);
        }
        assert_eq!(notes.went_up(10, up(10, true)), Some(2));
        assert_eq!(*gone.borrow(), [2]);
        // The message from before them holds no picture and stays.
        assert!(notes.up.contains_key(&1) && notes.up.len() == CAPTURES_UP + 1);
    }
}
