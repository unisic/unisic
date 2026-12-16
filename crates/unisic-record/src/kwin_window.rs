// Which window to record, after unisic/src/capture/KWinWindowGeometry.cpp: KWin has no
// call that names the active window, so a one-shot KWin script reports it back over
// D-Bus to an object exported here for the length of the query.

use std::{fs, sync::mpsc, time::Duration};
use zbus::blocking::Connection;

/// A window's frame in the desktop's logical layout and KWin's id for it.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowInfo {
    pub rect: [i32; 4],
    pub uuid: String,
}

struct Reply {
    kwin: String,
    answer: mpsc::Sender<Option<WindowInfo>>,
}

#[zbus::interface(name = "app.unisic.KWinWindowGeometry")]
impl Reply {
    // The original's method name, lower case; zbus would export "Report".
    #[zbus(name = "report")]
    fn report(&self, x: i32, y: i32, w: i32, h: i32, uuid: String, #[zbus(header)] header: zbus::message::Header<'_>) {
        // Any client on the session bus can call this: take only KWin's answer.
        if header.sender().map(|s| s.as_str()) != Some(self.kwin.as_str()) {
            return;
        }
        let _ = self.answer.send((w > 0 && h > 0).then(|| WindowInfo { rect: [x, y, w, h], uuid }));
    }
}

/// Whether windows can be looked up here at all: KWin is on the session bus.
pub fn available() -> bool {
    let dbus = Some("org.freedesktop.DBus");
    Connection::session()
        .and_then(|bus| bus.call_method(dbus, "/org/freedesktop/DBus", dbus, "NameHasOwner", &("org.kde.KWin",)))
        .is_ok_and(|reply| reply.body().deserialize().unwrap_or(false))
}

/// The active window; with `pids`, the biggest normal window of those processes instead.
/// When the active window belongs to `skip` (ourselves), the topmost other one.
pub fn query(pids: &[u32], skip: Option<u32>) -> Result<WindowInfo, String> {
    const KWIN: Option<&str> = Some("org.kde.KWin");
    let bus = Connection::session().map_err(|e| format!("no session bus: {e}"))?;
    let owner = bus
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &("org.kde.KWin",))
        .map_err(|_| "KWin is not on the session bus".to_string())?;
    let kwin: String = owner.body().deserialize().map_err(|e| e.to_string())?;
    let (answer, answered) = mpsc::channel();
    let path = format!("/kwingeom{}", std::process::id());
    bus.object_server().at(path.as_str(), Reply { kwin, answer }).map_err(|e| e.to_string())?;
    let me = bus.unique_name().ok_or("no unique bus name")?.to_string();

    // windowList() is Plasma 6, clientList() Plasma 5.
    let pids: Vec<String> = pids.iter().map(u32::to_string).collect();
    let js = format!(
        r#"const pids = [{}];
let w = null;
if (pids.length) {{
    const all = workspace.windowList ? workspace.windowList() : workspace.clientList();
    for (const c of all) {{
        if (!c.normalWindow || c.minimized || pids.indexOf(c.pid) < 0) continue;
        const a = c.frameGeometry.width * c.frameGeometry.height;
        if (!w || a > w.frameGeometry.width * w.frameGeometry.height) w = c;
    }}
}} else {{
    w = workspace.activeWindow || workspace.activeClient;
    if (w && w.pid === {skip}) {{
        // shortcut: the stacking order spans every virtual desktop; filter by the current one if a hidden window ever wins.
        w = null;
        for (const c of workspace.stackingOrder || []) {{
            if (c.normalWindow && !c.minimized && c.pid !== {skip}) w = c;
        }}
    }}
}}
const g = w ? w.frameGeometry : null;
callDBus("{me}", "{path}", "app.unisic.KWinWindowGeometry", "report",
         g ? Math.round(g.x) : 0, g ? Math.round(g.y) : 0,
         g ? Math.round(g.width) : 0, g ? Math.round(g.height) : 0,
         w ? String(w.internalId) : "");
"#,
        pids.join(","),
        skip = skip.map_or(-1, i64::from)
    );
    // KWin reads the script from a file; it goes again with the answer.
    let dir = crate::cache_root()?;
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join(format!("window-{}.js", std::process::id()));
    fs::write(&file, js).map_err(|e| format!("{}: {e}", file.display()))?;
    let plugin = format!("unisic-gpui-window-{}", std::process::id());
    let result = (|| {
        let loaded = bus
            .call_method(KWIN, "/Scripting", Some("org.kde.kwin.Scripting"), "loadScript", &(file.to_string_lossy().as_ref(), plugin.as_str()))
            .map_err(|e| format!("KWin refused the helper script: {e}"))?;
        let id: i32 = loaded.body().deserialize().map_err(|e| e.to_string())?;
        bus.call_method(KWIN, format!("/Scripting/Script{id}").as_str(), Some("org.kde.kwin.Script"), "run", &())
            .map_err(|e| format!("KWin did not run the helper script: {e}"))?;
        match answered.recv_timeout(Duration::from_secs(3)) {
            Ok(Some(info)) => Ok(info),
            Ok(None) => Err("no matching window".to_string()),
            Err(_) => Err("KWin did not report a window in time".to_string()),
        }
    })();
    let _ = bus.call_method(KWIN, "/Scripting", Some("org.kde.kwin.Scripting"), "unloadScript", &(plugin.as_str(),));
    let _ = fs::remove_file(&file);
    result
}

/// GifRecorder::openKWinWindowStream's error: Escape, or a click on no window.
pub const NOT_PICKED: &str = "No window was picked";

/// KWin's own window pick (org.kde.KWin.queryWindowInfo): the pointer becomes a picker
/// and the clicked window's id comes back. Blocks until the click, at most 60 s.
pub fn pick() -> Result<String, String> {
    let bus = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.method_timeout(Duration::from_secs(60)).build())
        .map_err(|e| format!("no session bus: {e}"))?;
    let reply = bus.call_method(Some("org.kde.KWin"), "/KWin", Some("org.kde.KWin"), "queryWindowInfo", &());
    uuid_of(reply.ok().and_then(|r| r.body().deserialize().ok()))
}

fn uuid_of(reply: Option<std::collections::HashMap<String, zbus::zvariant::OwnedValue>>) -> Result<String, String> {
    let uuid = reply.and_then(|mut info| String::try_from(info.remove("uuid")?).ok()).unwrap_or_default();
    if uuid.is_empty() { Err(NOT_PICKED.into()) } else { Ok(uuid) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{OwnedValue, Value};

    #[test]
    fn a_pick_without_a_window_id_is_no_pick() {
        let info = |uuid: &str| Some([("uuid".to_string(), OwnedValue::try_from(Value::from(uuid)).unwrap())].into());
        assert_eq!(uuid_of(info("{5b1a}")), Ok("{5b1a}".into()));
        assert_eq!(uuid_of(info("")), Err(NOT_PICKED.into()));
        assert_eq!(uuid_of(Some(Default::default())), Err(NOT_PICKED.into()));
        assert_eq!(uuid_of(None), Err(NOT_PICKED.into()));
        assert!(unisic_i18n::known("", "", NOT_PICKED));
    }
}
