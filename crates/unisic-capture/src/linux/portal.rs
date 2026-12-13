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

/// The ids the portal may file this app's screenshot permission under: the flatpak id
/// alone in a sandbox, else the desktop file name, the "" bucket of unidentified host
/// apps and the systemd scope's app id (PortalScreenshot::candidateAppIds).
fn app_ids(flatpak: Option<String>, cgroup: &str) -> Vec<String> {
    if let Some(id) = flatpak.filter(|id| !id.is_empty()) {
        return vec![id];
    }
    let mut ids = vec![super::kwin::APP_ID.to_string(), String::new()];
    if let Some(scoped) = scope_app_id(cgroup).filter(|id| !ids.contains(id)) {
        ids.push(scoped);
    }
    ids
}

/// scopeAppId: the app of a unit such as `app-gnome-org.gnome.Terminal-1234.scope`, by
/// the original's `^app-(?:[[:alnum:]]+-)?(.+?)(?:-[[:alnum:]]*)(?:\.scope|\.slice)$`.
fn scope_app_id(cgroup: &str) -> Option<String> {
    let unit = cgroup.rsplit('/').next()?.trim();
    let body = unit.strip_prefix("app-")?;
    let body = body.strip_suffix(".scope").or_else(|| body.strip_suffix(".slice"))?;
    let alnum = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric());
    // The tail after the id has no dash, so the id ends at the last one.
    let id = |s: &str| s.rsplit_once('-').filter(|(id, tail)| !id.is_empty() && alnum(tail)).map(|(id, _)| id.to_string());
    // The launcher's prefix is tried first, as the regex's optional group.
    let prefixed = body.split_once('-').filter(|(prefix, _)| !prefix.is_empty() && alnum(prefix)).and_then(|(_, rest)| id(rest));
    prefixed.or_else(|| id(body))
}

/// ensureSilentPermission: a "yes" in the permission store's screenshot table, or GNOME
/// 43+ and Plasma 6.4+ ask before a silent shot. The "" grant covers every unidentified
/// host app, the trade-off the original takes. A store that is not there changes nothing.
pub fn grant_silent(bus: &Connection) {
    let cgroup = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    for id in app_ids(std::env::var("FLATPAK_ID").ok(), &cgroup) {
        let store = "org.freedesktop.impl.portal.PermissionStore";
        let args = ("screenshot", true, "screenshot", id.as_str(), vec!["yes"]);
        let _ = bus.call_method(Some(store), "/org/freedesktop/impl/portal/PermissionStore", Some(store), "SetPermission", &args);
    }
}

fn request(bus: &Connection, interactive: bool) -> Result<Image, String> {
    // Before each silent one: a refused dialog leaves a "no" that fails every later one.
    if !interactive {
        grant_silent(bus);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_permission_goes_to_the_ids_the_portal_may_ask_about() {
        let scope = |unit: &str| scope_app_id(&format!("0::/user.slice/user-1000.slice/user@1000.service/app.slice/{unit}\n"));
        assert_eq!(scope("app-gnome-org.gnome.Terminal-1234.scope").as_deref(), Some("org.gnome.Terminal"));
        assert_eq!(scope("app-org.kde.konsole-a1b2.scope").as_deref(), Some("org.kde.konsole"));
        assert_eq!(scope("app-gnome-unisic-gpui-1234.scope").as_deref(), Some("unisic-gpui"));
        // No room for an id after the prefix: the regex drops its optional group.
        assert_eq!(scope("app-foo-1234.scope").as_deref(), Some("foo"));
        assert_eq!(scope("app-org.kde.konsole@x.service"), None);
        assert_eq!(scope("session-2.scope"), None);
        let ids = app_ids(None, "0::/user.slice/app-gnome-org.gnome.Terminal-9.scope");
        assert_eq!(ids, ["app.unisic.UnisicGpui", "", "org.gnome.Terminal"]);
        assert_eq!(app_ids(None, "0::/user.slice/app-gnome-app.unisic.UnisicGpui-9.scope").len(), 2);
        assert_eq!(app_ids(Some("app.unisic.Unisic".into()), "anything"), ["app.unisic.Unisic"]);
    }
}
