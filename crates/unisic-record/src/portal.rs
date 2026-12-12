// org.freedesktop.portal.ScreenCast: the path for every desktop without a native one.
// The portal shows its share dialog, where the user picks the screen or window; what
// comes back is a PipeWire connection and a node on it.

use crate::pw;
use std::{
    collections::HashMap,
    os::fd::OwnedFd,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator},
    message::Type,
    zvariant::{self, OwnedObjectPath, OwnedValue, Value},
};

const DEST: Option<&str> = Some("org.freedesktop.portal.Desktop");
const PATH: &str = "/org/freedesktop/portal/desktop";
const CAST: Option<&str> = Some("org.freedesktop.portal.ScreenCast");

/// The bus connection is the session: the portal ends the cast when it goes.
struct Session(#[allow(dead_code)] Connection);

fn token() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("unisic_rec_{}_{}", std::process::id(), NEXT.fetch_add(1, Relaxed))
}

/// One portal call and its Response: the call returns a Request handle, the answer comes as a signal on it.
fn request(bus: &Connection, method: &str, call: impl FnOnce(&str) -> zbus::Result<zbus::Message>) -> Result<HashMap<String, OwnedValue>, String> {
    let token = token();
    let sender = bus.unique_name().ok_or("no unique bus name")?.trim_start_matches(':').replace('.', "_");
    let handle = format!("{PATH}/request/{sender}/{token}");
    // Listen before calling, or a quick portal answers before anyone hears it.
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|b| b.member("Response"))
        .and_then(|b| b.path(handle.as_str()))
        .map_err(|e| e.to_string())?
        .build();
    let mut responses = MessageIterator::for_match_rule(rule, bus, Some(1)).map_err(|e| e.to_string())?;
    call(&token).map_err(|e| format!("portal {method}: {e}"))?;
    let response = responses.next().ok_or("bus closed before the portal answered")?.map_err(|e| e.to_string())?;
    let (code, results): (u32, HashMap<String, OwnedValue>) = response.body().deserialize().map_err(|e| e.to_string())?;
    match code {
        0 => Ok(results),
        1 => Err("cancelled".into()),
        _ => Err(format!("portal {method} failed (code {code})")),
    }
}

/// Asks the user what to share (`window` offers windows, else screens) and opens the stream.
pub fn open(window: bool, cursor: bool, fps: u32) -> Result<pw::Stream, String> {
    let bus = Connection::session().map_err(|e| format!("no session bus: {e}"))?;
    let session_token = token();
    let created = request(&bus, "CreateSession", |t| {
        let options = HashMap::from([("handle_token", Value::from(t)), ("session_handle_token", Value::from(session_token.as_str()))]);
        bus.call_method(DEST, PATH, CAST, "CreateSession", &(options,))
    })?;
    let session = created.get("session_handle").and_then(|v| v.downcast_ref::<&str>().ok()).ok_or("portal gave no session")?;
    let session = OwnedObjectPath::try_from(session).map_err(|e| e.to_string())?;
    request(&bus, "SelectSources", |t| {
        let options = HashMap::from([
            ("handle_token", Value::from(t)),
            // 1 monitor, 2 window.
            ("types", Value::from(if window { 2u32 } else { 1 })),
            ("multiple", Value::from(false)),
            // 1 hidden, 2 embedded in the frames.
            ("cursor_mode", Value::from(if cursor { 2u32 } else { 1 })),
        ]);
        bus.call_method(DEST, PATH, CAST, "SelectSources", &(&session, options))
    })?;
    let started = request(&bus, "Start", |t| {
        let options = HashMap::from([("handle_token", Value::from(t))]);
        bus.call_method(DEST, PATH, CAST, "Start", &(&session, "", options))
    })?;
    let streams = started.get("streams").ok_or("portal gave no stream")?;
    let streams: Vec<(u32, HashMap<String, OwnedValue>)> = streams.try_clone().map_err(|e| e.to_string())?.try_into().map_err(|e: zvariant::Error| e.to_string())?;
    let node = streams.first().ok_or("portal gave no stream")?.0;
    let reply = bus
        .call_method(DEST, PATH, CAST, "OpenPipeWireRemote", &(&session, HashMap::<&str, Value>::new()))
        .map_err(|e| format!("portal OpenPipeWireRemote: {e}"))?;
    let fd: zvariant::OwnedFd = reply.body().deserialize().map_err(|e| e.to_string())?;
    Ok(pw::Stream::open(node, Some(OwnedFd::from(fd)), fps, Box::new(Session(bus))))
}
