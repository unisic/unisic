// org.freedesktop.portal.Screenshot, after unisic/src/capture/PortalScreenshot.cpp and
// PortalRequest.cpp: the call returns a Request handle, the image comes in its Response.

use crate::{Image, Target};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator},
    message::Type,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const DEST: Option<&str> = Some("org.freedesktop.portal.Desktop");
const PATH: &str = "/org/freedesktop/portal/desktop";

/// With `dialog` false a failed silent shot stays failed: a region freeze must be the
/// plain screen, not the dialog's pick (allowInteractive false in the original).
pub fn capture(bus: &Connection, target: &Target, dialog: bool) -> Result<Image, String> {
    let interactive = match target {
        Target::FullScreen | Target::ActiveScreen => false,
        // The portal has no "active window"; its dialog lets the user pick one.
        Target::ActiveWindow => true,
        Target::Screen(name) => return Err(format!("cannot capture one screen ({name}), only all of them")),
    };
    // Without an id a terminal-launched app lands in the portal's "" bucket, whose
    // permission every other unidentified host app shares. Older portals lack it.
    let no_options = HashMap::<&str, Value>::new();
    let _ = bus.call_method(DEST, PATH, Some("org.freedesktop.host.portal.Registry"), "Register", &(super::kwin::APP_ID, no_options));
    match request(bus, interactive) {
        Err(silent) if dialog && !interactive && silent != "cancelled" => {
            request(bus, true).map_err(|e| format!("{silent}; with a dialog: {e}"))
        }
        result => result,
    }
}

fn request(bus: &Connection, interactive: bool) -> Result<Image, String> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let token = format!("unisic_{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let sender = bus.unique_name().ok_or("no unique bus name")?.trim_start_matches(':').replace('.', "_");
    let handle = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    // Listen before calling, or a quick portal answers before anyone hears it.
    // Dropping the iterator removes the match rule again.
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|b| b.member("Response"))
        .and_then(|b| b.path(handle.as_str()))
        .map_err(|e| e.to_string())?
        .build();
    let mut responses = MessageIterator::for_match_rule(rule, bus, Some(1)).map_err(|e| e.to_string())?;
    let options = HashMap::from([("handle_token", Value::from(token.as_str())), ("interactive", Value::from(interactive))]);
    let reply = bus
        .call_method(DEST, PATH, Some("org.freedesktop.portal.Screenshot"), "Screenshot", &("", options))
        .map_err(|e| e.to_string())?;
    let returned: OwnedObjectPath = reply.body().deserialize().map_err(|e| e.to_string())?;
    if returned.as_str() != handle {
        return Err(format!("portal answered on {}, not {handle}", returned.as_str()));
    }
    let response = responses.next().ok_or("bus closed before the portal answered")?.map_err(|e| e.to_string())?;
    let (code, results): (u32, HashMap<String, OwnedValue>) =
        response.body().deserialize().map_err(|e| e.to_string())?;
    match code {
        0 => {}
        1 => return Err("cancelled".into()),
        _ => return Err(format!("request failed (code {code})")),
    }
    let uri = results.get("uri").and_then(|v| v.downcast_ref::<&str>().ok()).ok_or("response has no uri")?;
    let path = uri.strip_prefix("file://").ok_or_else(|| format!("not a local file: {uri}"))?;
    let path = PathBuf::from(OsString::from_vec(percent_encoding::percent_decode_str(path).collect()));
    let image = image::open(&path);
    // The portal drops its file in ~/Pictures; ours is the copy that counts.
    let _ = fs::remove_file(&path);
    image.map(|i| i.to_rgba8()).map_err(|e| format!("{uri}: {e}"))
}
