// org.freedesktop.portal.Screenshot, after unisic/src/capture/PortalScreenshot.cpp and
// PortalRequest.cpp: the call returns a Request handle, the image comes in its Response.

use crate::{Image, Target};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    time::Duration,
};
use zbus::{
    MatchRule, Message,
    blocking::{Connection, MessageIterator, connection},
    message::Type,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const DEST: Option<&str> = Some("org.freedesktop.portal.Desktop");
const PATH: &str = "/org/freedesktop/portal/desktop";
/// PortalScreenshot's watchdog on the silent request: a hung backend keeps its bus name
/// and never answers, which would hold the capture, and every one after it, for good.
/// The dialog stays untimed: a user may take their time in it.
const SILENT_LIMIT: Duration = Duration::from_secs(30);
const TIMED_OUT: &str = "portal request timed out";

/// With `dialog` false a failed silent shot stays failed: a region freeze must be the
/// plain screen, not the dialog's pick (allowInteractive false in the original).
/// Returns the image and whether it came from the interactive dialog.
/// Each request has a connection of its own, which the watchdog may close.
pub fn capture(target: &Target, dialog: bool) -> Result<(Image, bool), String> {
    let interactive = match target {
        Target::FullScreen | Target::ActiveScreen => false,
        // The portal has no "active window"; its dialog lets the user pick one.
        Target::ActiveWindow => true,
        Target::Screen(name) => return Err(format!("cannot capture one screen ({name}), only all of them")),
    };
    match request(interactive) {
        Ok(image) => Ok((image, interactive)),
        Err(silent) if dialog && !interactive && retries_with_dialog(&silent) => {
            request(true).map(|image| (image, true)).map_err(|e| format!("{silent}; with a dialog: {e}"))
        }
        Err(e) => Err(e),
    }
}

/// A closed dialog is the user's answer, and a hung backend would hang the untimed
/// dialog too; any other failure of the silent shot is worth the dialog.
fn retries_with_dialog(silent: &str) -> bool {
    silent != "cancelled" && silent != TIMED_OUT
}

/// The next message of `responses`, or TIMED_OUT once `limit` passed. The watchdog
/// closes `bus` to end the wait; it is one thread, gone with the answer or the limit.
fn within(bus: &Connection, responses: &mut MessageIterator, limit: Duration) -> Result<Message, String> {
    let (answered, heard) = mpsc::channel::<()>();
    let fired = Arc::new(AtomicBool::new(false));
    let watchdog = {
        let (bus, fired) = (bus.clone(), fired.clone());
        std::thread::Builder::new()
            .name("portal-watchdog".into())
            .spawn(move || {
                if heard.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                    fired.store(true, Ordering::Release);
                    let _ = bus.close();
                }
            })
            .map_err(|e| e.to_string())?
    };
    let next = responses.next();
    drop(answered);
    let _ = watchdog.join();
    match next {
        Some(Ok(message)) => Ok(message),
        _ if fired.load(Ordering::Acquire) => Err(TIMED_OUT.into()),
        None => Err("bus closed before the portal answered".into()),
        Some(Err(e)) => Err(e.to_string()),
    }
}

/// The ids the portal may file this app's screenshot permission under: the flatpak id
/// alone in a sandbox and the desktop file name alone once `registered` under it, else
/// also the "" bucket of unidentified host apps and the systemd scope's app id
/// (PortalScreenshot::candidateAppIds, which grants them all every time).
fn app_ids(flatpak: Option<String>, registered: bool, cgroup: &str) -> Vec<String> {
    if let Some(id) = flatpak.filter(|id| !id.is_empty()) {
        return vec![id];
    }
    if registered {
        return vec![crate::DESKTOP_ID.to_string()];
    }
    let mut ids = vec![crate::DESKTOP_ID.to_string(), String::new()];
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
/// host app, so only a portal that cannot tell who we are gets it. A store that is not
/// there changes nothing.
fn grant_silent(bus: &Connection, registered: bool) {
    let cgroup = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    for id in app_ids(std::env::var("FLATPAK_ID").ok(), registered, &cgroup) {
        let store = "org.freedesktop.impl.portal.PermissionStore";
        let args = ("screenshot", true, "screenshot", id.as_str(), vec!["yes"]);
        let _ = bus.call_method(Some(store), "/org/freedesktop/impl/portal/PermissionStore", Some(store), "SetPermission", &args);
    }
}

fn request(interactive: bool) -> Result<Image, String> {
    let bus = connection::Builder::session()
        .map(|b| b.method_timeout(SILENT_LIMIT))
        .and_then(|b| b.build())
        .map_err(|e| format!("no D-Bus session bus: {e}"))?;
    let bus = &bus;
    // Without an id a terminal-launched app lands in the portal's "" bucket, whose
    // permission every other unidentified host app shares. Older portals lack it.
    // Per connection, so on the one the request goes out on.
    let no_options = HashMap::<&str, Value>::new();
    let registered = bus.call_method(DEST, PATH, Some("org.freedesktop.host.portal.Registry"), "Register", &(crate::DESKTOP_ID, no_options)).is_ok();
    // Before each silent one: a refused dialog leaves a "no" that fails every later one.
    if !interactive {
        grant_silent(bus, registered);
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
    let response = match interactive {
        true => responses.next().ok_or("bus closed before the portal answered")?.map_err(|e| e.to_string())?,
        false => within(bus, &mut responses, SILENT_LIMIT)?,
    };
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
        let terminal = "0::/user.slice/app-gnome-org.gnome.Terminal-9.scope";
        assert_eq!(app_ids(None, false, terminal), [crate::DESKTOP_ID, "", "org.gnome.Terminal"]);
        assert_eq!(app_ids(None, true, terminal), [crate::DESKTOP_ID], "a portal that knows us opens nothing to the others");
        assert_eq!(app_ids(None, false, &format!("0::/user.slice/app-gnome-{}-9.scope", crate::DESKTOP_ID)).len(), 2);
        assert_eq!(app_ids(Some("app.unisic.Unisic".into()), false, "anything"), ["app.unisic.Unisic"]);
    }

    #[test]
    #[ignore = "needs a session with a portal and our desktop file: run it in a sealed one"]
    fn a_silent_shot_gets_the_permission_for_us_alone() {
        let image = request(false).unwrap();
        assert!(image.width() > 0 && image.height() > 0);
        let bus = Connection::session().unwrap();
        let store = "org.freedesktop.impl.portal.PermissionStore";
        let reply = bus.call_method(Some(store), "/org/freedesktop/impl/portal/PermissionStore", Some(store), "Lookup", &("screenshot", "screenshot")).unwrap();
        let (granted, _): (HashMap<String, Vec<String>>, OwnedValue) = reply.body().deserialize().unwrap();
        assert_eq!(granted, HashMap::from([(crate::DESKTOP_ID.to_string(), vec!["yes".to_string()])]));
    }

    #[test]
    fn neither_a_cancel_nor_a_hung_portal_gets_the_dialog() {
        assert!(!retries_with_dialog("cancelled"));
        assert!(!retries_with_dialog(TIMED_OUT));
        assert!(retries_with_dialog("request failed (code 2)"));
    }

    /// A bus of the test's own: no portal and nobody else on it.
    struct Bus(std::process::Child, String);

    impl Bus {
        fn start() -> Option<Bus> {
            use std::io::{BufRead, BufReader};
            let mut daemon = std::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()?;
            let mut address = String::new();
            BufReader::new(daemon.stdout.take()?).read_line(&mut address).ok()?;
            Some(Bus(daemon, address.trim().to_string()))
        }

        fn connect(&self) -> Connection {
            connection::Builder::address(self.1.as_str()).and_then(|b| b.build()).expect("the test bus takes a connection")
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn a_response_that_never_comes_times_out_and_one_that_comes_is_taken() {
        let Some(test_bus) = Bus::start() else {
            return eprintln!("skipped: no dbus-daemon");
        };
        let rule = |path: &str| {
            MatchRule::builder().msg_type(Type::Signal).member("Response").and_then(|b| b.path(path.to_string())).unwrap().build()
        };
        let bus = test_bus.connect();
        let mut silence = MessageIterator::for_match_rule(rule("/silent"), &bus, Some(1)).unwrap();
        let began = std::time::Instant::now();
        assert_eq!(within(&bus, &mut silence, Duration::from_millis(200)).err().as_deref(), Some(TIMED_OUT));
        assert!(began.elapsed() < Duration::from_secs(5), "the wait ended at the limit");

        let bus = test_bus.connect();
        let mut answer = MessageIterator::for_match_rule(rule("/answered"), &bus, Some(1)).unwrap();
        let portal = test_bus.connect();
        portal.emit_signal(None::<&str>, "/answered", "org.freedesktop.portal.Request", "Response", &(0u32, HashMap::<&str, Value>::new())).unwrap();
        let began = std::time::Instant::now();
        let message = within(&bus, &mut answer, Duration::from_secs(20)).expect("the answer is taken");
        assert_eq!(message.header().member().map(|m| m.as_str()), Some("Response"));
        assert!(began.elapsed() < Duration::from_secs(5), "the watchdog let go once answered");
    }
}
