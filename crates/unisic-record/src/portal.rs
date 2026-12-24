// org.freedesktop.portal.ScreenCast: the path for every desktop without a native one.
// The portal shows its share dialog, where the user picks the screen or window; what
// comes back is a PipeWire connection and a node on it.

use crate::{pw, source::Pointer};
use std::{
    collections::HashMap,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::Type,
    zvariant::{self, OwnedObjectPath, OwnedValue, Value},
};

const DEST: Option<&str> = Some("org.freedesktop.portal.Desktop");
const PATH: &str = "/org/freedesktop/portal/desktop";
const CAST: Option<&str> = Some("org.freedesktop.portal.ScreenCast");
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
/// The share ended before it began: the portal closed the session, or left the bus.
const ENDED: &str = "the desktop ended the screen share before it started";

/// The bus connection is the session: the portal ends the cast when it goes.
struct Session(#[allow(dead_code)] Connection);

fn token() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("unisic_rec_{}_{}", std::process::id(), NEXT.fetch_add(1, Relaxed))
}

/// Asks the bus for all that can end a request's wait. niri's portal answers a cast it
/// cannot start with the session's Closed alone, and a crashed one with nothing.
fn listen(bus: &Connection) -> zbus::Result<()> {
    let signal = || MatchRule::builder().msg_type(Type::Signal);
    let dbus = DBusProxy::new(bus)?;
    dbus.add_match_rule(signal().interface(REQUEST)?.member("Response")?.build())?;
    dbus.add_match_rule(signal().interface(SESSION)?.member("Closed")?.build())?;
    dbus.add_match_rule(signal().sender("org.freedesktop.DBus")?.member("NameOwnerChanged")?.arg(0, "org.freedesktop.portal.Desktop")?.build())?;
    Ok(())
}

/// Closes `bus` once `given_up` says so, which ends a request's wait and the portal's
/// dialog with it. One thread, gone when the returned sender is dropped.
fn hang_up_when(bus: &Connection, given_up: impl Fn() -> bool + Send + 'static) -> mpsc::Sender<()> {
    let (open, done) = mpsc::channel();
    let bus = bus.clone();
    std::thread::spawn(move || {
        while done.recv_timeout(Duration::from_millis(100)) == Err(mpsc::RecvTimeoutError::Timeout) {
            if given_up() {
                let _ = bus.close();
                return;
            }
        }
    });
    open
}

/// One portal call and its Response: the call returns a Request handle, the answer comes
/// as a signal on it. `listen` came first.
fn request(bus: &Connection, method: &str, call: impl FnOnce(&str) -> zbus::Result<zbus::Message>) -> Result<HashMap<String, OwnedValue>, String> {
    let token = token();
    let sender = bus.unique_name().ok_or("no unique bus name")?.trim_start_matches(':').replace('.', "_");
    let handle = format!("{PATH}/request/{sender}/{token}");
    // Listen before calling, or a quick portal answers before anyone hears it.
    let messages = MessageIterator::from(bus);
    call(&token).map_err(|e| format!("portal {method}: {e}"))?;
    for message in messages {
        let message = message.map_err(|e| e.to_string())?;
        let header = message.header();
        match (header.interface().map(|i| i.as_str()), header.member().map(|m| m.as_str())) {
            (Some(REQUEST), Some("Response")) if header.path().is_some_and(|p| p.as_str() == handle) => {
                let (code, results): (u32, HashMap<String, OwnedValue>) = message.body().deserialize().map_err(|e| e.to_string())?;
                return match code {
                    0 => Ok(results),
                    1 => Err("cancelled".into()),
                    _ => Err(format!("portal {method} failed (code {code})")),
                };
            }
            // The connection is this share's own, so is any session closed on it.
            (Some(SESSION), Some("Closed")) => return Err(ENDED.into()),
            (Some("org.freedesktop.DBus"), Some("NameOwnerChanged"))
                if message.body().deserialize::<(String, String, String)>().is_ok_and(|(name, _, new)| name == "org.freedesktop.portal.Desktop" && new.is_empty()) =>
            {
                return Err(ENDED.into());
            }
            _ => {}
        }
    }
    Err("bus closed before the portal answered".into())
}

/// AppContext::capCursorMetadata: the pointer comes apart from the picture, as the X11
/// grabber always has it or as the ScreenCast portal offers it.
pub fn cursor_metadata() -> bool {
    crate::x11::session() || cursor_modes() & Pointer::Metadata.mode() != 0
}

/// ScreenCastSession::availableCursorModes.
fn cursor_modes() -> u32 {
    static KNOWN: AtomicU32 = AtomicU32::new(0);
    kept_once_known(&KNOWN, || Connection::session().map_or(0, |bus| property(&bus, "AvailableCursorModes")))
}

// Only an answer is kept: a 0 from a portal that is not up yet must not take the
// metadata away for the whole run.
fn kept_once_known(cache: &AtomicU32, read: impl FnOnce() -> u32) -> u32 {
    match cache.load(Relaxed) {
        0 => {
            let read = read();
            cache.store(read, Relaxed);
            read
        }
        known => known,
    }
}

fn property(bus: &Connection, name: &str) -> u32 {
    let reply = bus.call_method(DEST, PATH, Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.portal.ScreenCast", name));
    reply.ok().and_then(|r| r.body().deserialize::<OwnedValue>().ok()).and_then(|v| u32::try_from(v).ok()).unwrap_or(0)
}

// The restore tokens, by GifRecorder::restoreTokenKey's names, in a file of their own: the
// recording thread writes them, and the settings file belongs to the app.
fn tokens_file() -> PathBuf {
    unisic_settings::config_dir().join("portal-tokens.json")
}

fn read_tokens(file: &Path) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn kept(file: &Path, key: &str) -> Option<String> {
    read_tokens(file).get(key)?.as_str().filter(|t| !t.is_empty()).map(str::to_string)
}

/// An empty token forgets the key.
fn keep(file: &Path, key: &str, token: &str) {
    let mut tokens = read_tokens(file);
    if token.is_empty() {
        tokens.remove(key);
    } else {
        tokens.insert(key.into(), token.into());
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(file, serde_json::Value::Object(tokens).to_string()) {
        eprintln!("unisic-record: {}: {e}", file.display());
    }
}

/// Forgets the restore token under `key`, so the next share asks again.
pub fn forget(key: &str) {
    keep(&tokens_file(), key, "");
}

/// Where the portal says the shared stream sits: logical position and pixel size, when told.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    pub position: Option<[i32; 2]>,
    pub size: Option<[i32; 2]>,
}

/// Asks the user what to share (`window` offers windows, else screens) and opens the stream.
/// `key` names the restore token kept for this kind of share, None keeps none; with
/// `reuse` the kept one is sent, and the portal answers as last time without its dialog.
pub fn open(window: bool, cursor: Pointer, fps: u32, key: Option<&str>, reuse: bool) -> Result<(pw::Stream, Placed), String> {
    let bus = Connection::session().map_err(|e| format!("no session bus: {e}"))?;
    // Metadata is optional in the portal, and asking for a mode it lacks fails the whole
    // request: without it the pointer is embedded and there is no halo.
    let cursor = if cursor == Pointer::Metadata && property(&bus, "AvailableCursorModes") & Pointer::Metadata.mode() == 0 { Pointer::Embedded } else { cursor };
    // Restore tokens came with version 4.
    let persist = property(&bus, "version") >= 4;
    let (file, sent) = (tokens_file(), key.filter(|_| persist && reuse));
    let sent = sent.and_then(|key| kept(&file, key));
    listen(&bus).map_err(|e| e.to_string())?;
    // A share dialog waits for as long as the user likes, but not past the recording's end.
    let _open = crate::given_up().map(|given_up| hang_up_when(&bus, given_up));
    let session_token = token();
    let created = request(&bus, "CreateSession", |t| {
        let options = HashMap::from([("handle_token", Value::from(t)), ("session_handle_token", Value::from(session_token.as_str()))]);
        bus.call_method(DEST, PATH, CAST, "CreateSession", &(options,))
    })?;
    let session = created.get("session_handle").and_then(|v| v.downcast_ref::<&str>().ok()).ok_or("portal gave no session")?;
    let session = OwnedObjectPath::try_from(session).map_err(|e| e.to_string())?;
    request(&bus, "SelectSources", |t| {
        let mut options = HashMap::from([
            ("handle_token", Value::from(t)),
            // 1 monitor, 2 window.
            ("types", Value::from(if window { 2u32 } else { 1 })),
            ("multiple", Value::from(false)),
            ("cursor_mode", Value::from(cursor.mode())),
        ]);
        if persist {
            // 2: kept until revoked.
            options.insert("persist_mode", Value::from(2u32));
        }
        if let Some(sent) = &sent {
            options.insert("restore_token", Value::from(sent.as_str()));
        }
        bus.call_method(DEST, PATH, CAST, "SelectSources", &(&session, options))
    })?;
    let started = request(&bus, "Start", |t| {
        let options = HashMap::from([("handle_token", Value::from(t))]);
        bus.call_method(DEST, PATH, CAST, "Start", &(&session, "", options))
    })?;
    if let (true, Some(key)) = (persist, key) {
        keep(&file, key, started.get("restore_token").and_then(|v| v.downcast_ref::<&str>().ok()).unwrap_or_default());
    }
    let streams = started.get("streams").ok_or("portal gave no stream")?;
    let streams: Vec<(u32, HashMap<String, OwnedValue>)> = streams.try_clone().map_err(|e| e.to_string())?.try_into().map_err(|e: zvariant::Error| e.to_string())?;
    let (node, props) = streams.first().ok_or("portal gave no stream")?;
    let placed = Placed { position: pair(props, "position"), size: pair(props, "size") };
    let node = *node;
    let reply = bus
        .call_method(DEST, PATH, CAST, "OpenPipeWireRemote", &(&session, HashMap::<&str, Value>::new()))
        .map_err(|e| format!("portal OpenPipeWireRemote: {e}"))?;
    let fd: zvariant::OwnedFd = reply.body().deserialize().map_err(|e| e.to_string())?;
    Ok((pw::Stream::open(node, Some(OwnedFd::from(fd)), fps, cursor == Pointer::Metadata, Box::new(Session(bus))), placed))
}

/// A stream property of D-Bus type (ii).
fn pair(props: &HashMap<String, OwnedValue>, name: &str) -> Option<[i32; 2]> {
    <(i32, i32)>::try_from(props.get(name)?.try_clone().ok()?).ok().map(|(a, b)| [a, b])
}

/// StreamGeometry::streamMatchesScreen: can the shared stream be the monitor `screen`
/// (logical geometry, `scale` pixels per logical one) among `monitors`? A kept token
/// replays whatever was shared when it was made, a whole-desktop share too; the one
/// honest mismatch is the right monitor at another scale.
pub fn stream_matches(placed: Placed, screen: [i32; 4], scale: f64, monitors: &[[i32; 4]]) -> bool {
    if placed.position.is_some_and(|p| p != [screen[0], screen[1]]) {
        return false;
    }
    let Some([w, h]) = placed.size.filter(|s| s[0] > 0 && s[1] > 0) else { return true };
    let px = |v: i32, by: f64| (v as f64 * by).round() as i32;
    let expected = [px(screen[2], scale), px(screen[3], scale)];
    if expected[0] <= 0 || expected[1] <= 0 || [w, h] == expected {
        return true;
    }
    // The same monitor rescaled keeps its aspect; two side by side double one side only.
    let (sx, sy) = (w as f64 / expected[0] as f64, h as f64 / expected[1] as f64);
    if (sx - sy).abs() > 0.02 * sx.max(sy) {
        return false;
    }
    // A grid of equal monitors is an exact multiple: the desktop, logical or at this scale.
    let left = monitors.iter().map(|m| m[0]).min().unwrap_or(0);
    let top = monitors.iter().map(|m| m[1]).min().unwrap_or(0);
    let union = [monitors.iter().map(|m| m[0] + m[2]).max().unwrap_or(0) - left, monitors.iter().map(|m| m[1] + m[3]).max().unwrap_or(0) - top];
    !(monitors.len() > 1 && ([w, h] == union || [w, h] == [px(union[0], scale), px(union[1], scale)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/StreamGeometryTest.cpp, case by case.
    #[test]
    fn a_stream_is_the_monitor_or_it_is_not() {
        let at = |p: [i32; 2], s: [i32; 2]| Placed { position: Some(p), size: Some(s) };
        let two = [[0, 0, 1920, 1080], [1920, 0, 1920, 1080]];
        assert!(stream_matches(at([0, 0], [1920, 1080]), [0, 0, 1920, 1080], 1., &two));
        assert!(stream_matches(Placed::default(), [1920, 0, 1920, 1080], 1., &two));
        assert!(!stream_matches(at([0, 0], [1920, 1080]), [1920, 0, 1920, 1080], 1., &two));
        assert!(!stream_matches(at([0, 0], [3840, 1080]), [0, 0, 1920, 1080], 1., &two));
        // GNOME's fractional scaling streams the logical size.
        assert!(stream_matches(at([0, 0], [2048, 1152]), [0, 0, 2048, 1152], 1.25, &[[0, 0, 2048, 1152], [2048, 0, 1920, 1080]]));
        let grid = [[0, 0, 1920, 1080], [1920, 0, 1920, 1080], [0, 1080, 1920, 1080], [1920, 1080, 1920, 1080]];
        assert!(!stream_matches(at([0, 0], [3840, 2160]), [0, 0, 1920, 1080], 1., &grid));
        assert!(stream_matches(at([0, 0], [1280, 720]), [0, 0, 1280, 720], 1.5, &[[0, 0, 1280, 720]]));
        assert!(stream_matches(at([1920, 0], [3840, 2160]), [1920, 0, 1920, 1080], 2., &two));
        assert!(!stream_matches(at([0, 0], [7680, 2160]), [0, 0, 1920, 1080], 2., &two));
    }

    #[test]
    fn stream_places_read_from_the_portal_answer() {
        let props = HashMap::from([("position".to_string(), OwnedValue::try_from(Value::from((1920i32, -5i32))).unwrap())]);
        assert_eq!((pair(&props, "position"), pair(&props, "size")), (Some([1920, -5]), None));
    }

    /// All that ends a request's wait without a Response; it used to wait for good.
    #[test]
    fn a_share_that_ends_early_ends_the_wait() {
        use std::io::BufRead;
        // Nothing here calls a portal, so the bus has no cause to start one.
        let daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(std::process::Stdio::piped()).spawn();
        let Ok(mut daemon) = daemon else { return eprintln!("skipped: no dbus-daemon to run a private bus") };
        let mut address = String::new();
        std::io::BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let connect = || zbus::blocking::connection::Builder::address(address.trim()).unwrap().build().unwrap();
        let (tx, rx) = mpsc::channel();
        let (desktop, clients) = (connect(), [connect(), connect(), connect()]);
        std::thread::spawn(move || {
            for bus in &clients {
                listen(bus).unwrap();
            }
            let ping = |bus: &Connection| bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetId", &());
            let [closed, gone, stopped] = &clients;
            let wait = |bus: &Connection, then: &dyn Fn()| tx.send(request(bus, "Start", |_| ping(bus).inspect(|_| then())).err()).unwrap();
            wait(closed, &|| desktop.emit_signal(None::<&str>, "/session/1", SESSION, "Closed", &()).unwrap());
            wait(gone, &|| {
                desktop.request_name(DEST.unwrap()).unwrap();
                desktop.release_name(DEST.unwrap()).unwrap();
            });
            let _open = hang_up_when(stopped, || true);
            wait(stopped, &|| {});
        });
        let answers: Vec<_> = (0..3).map(|_| rx.recv_timeout(Duration::from_secs(10))).collect();
        let _ = daemon.kill();
        let _ = daemon.wait();
        assert_eq!(answers[..2], [Ok(Some(ENDED.to_string())), Ok(Some(ENDED.to_string()))]);
        // Hung up before the call or after it, whichever came first.
        assert!(matches!(&answers[2], Ok(Some(_))), "{:?}", answers[2]);
    }

    #[test]
    fn cursor_modes_are_kept_once_the_portal_answers() {
        let cache = AtomicU32::new(0);
        assert_eq!(kept_once_known(&cache, || 0), 0);
        assert_eq!(kept_once_known(&cache, || 5), 5);
        assert_eq!(kept_once_known(&cache, || unreachable!()), 5);
    }

    #[test]
    fn tokens_are_kept_by_name_and_forgotten_when_empty() {
        let file = std::env::temp_dir().join(format!("unisic-tokens-{}", std::process::id())).join("portal-tokens.json");
        assert_eq!(kept(&file, "a"), None);
        keep(&file, "a", "one");
        keep(&file, "b", "two");
        assert_eq!((kept(&file, "a"), kept(&file, "b")), (Some("one".into()), Some("two".into())));
        keep(&file, "a", "");
        assert_eq!((kept(&file, "a"), kept(&file, "b")), (None, Some("two".into())));
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
}
