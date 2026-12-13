// NotificationInhibitor: KDE's notification server holds its popups between Inhibit and
// UnInhibit. Other desktops do not implement the pair, or have private calls instead.

use std::collections::HashMap;
use zbus::{blocking::Connection, zvariant::Value};

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// Popups held until this is dropped. Its connection stays open with it: Plasma drops
/// an inhibition whose caller left the bus.
pub struct Quiet {
    bus: Connection,
    cookie: u32,
}

pub fn supported() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"))
}

/// Blocks on the bus: call it off the UI thread, and drop the guard there too.
pub fn quiet_notifications() -> Option<Quiet> {
    if !supported() {
        return None;
    }
    let bus = Connection::session().ok()?;
    let hints: HashMap<&str, Value> = HashMap::new();
    let why = "Screen capture or recording in progress";
    let reply = bus.call_method(Some(NOTIFICATIONS), PATH, Some(NOTIFICATIONS), "Inhibit", &(super::kwin::APP_ID, why, hints)).ok()?;
    let cookie = reply.body().deserialize().ok()?;
    Some(Quiet { bus, cookie })
}

impl Drop for Quiet {
    fn drop(&mut self) {
        let _ = self.bus.call_method(Some(NOTIFICATIONS), PATH, Some(NOTIFICATIONS), "UnInhibit", &(self.cookie,));
    }
}
