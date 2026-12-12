// Linux: the original's capture chain per desktop (CaptureManager.cpp), each backend
// tried in turn until one returns an image.

mod kwin;
mod portal;

pub use kwin::ensure_desktop_file;

use crate::{CaptureError, Image, Target};
use std::time::Duration;
use zbus::blocking::Connection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    KWin,
    Portal,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Backend::KWin => "KWin ScreenShot2",
            Backend::Portal => "xdg-desktop-portal Screenshot",
        }
    }
}

/// What the chain depends on, read once per capture.
#[derive(Clone, Copy, Debug, Default)]
struct Session {
    /// org.kde.KWin is on the bus and we are not in a Flatpak, whose exe KWin never authorizes.
    kwin: bool,
}

impl Session {
    fn detect(bus: Option<&Connection>) -> Self {
        let on_bus = |name: &str| bus.is_some_and(|bus| name_has_owner(bus, name));
        Session { kwin: std::env::var_os("FLATPAK_ID").is_none() && on_bus("org.kde.KWin") }
    }
}

fn name_has_owner(bus: &Connection, name: &str) -> bool {
    bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(name,))
        .and_then(|reply| reply.body().deserialize::<bool>())
        .unwrap_or(false)
}

fn chain(session: Session, _target: &Target) -> Vec<Backend> {
    let mut chain = Vec::new();
    if session.kwin {
        chain.push(Backend::KWin);
    }
    chain.push(Backend::Portal);
    chain
}

pub fn capture(target: &Target) -> Result<Image, CaptureError> {
    let bus = zbus::blocking::connection::Builder::session()
        .map(|b| b.method_timeout(Duration::from_secs(30)))
        .and_then(|b| b.build())
        .map_err(|e| format!("no D-Bus session bus: {e}"));
    let mut tried = Vec::new();
    for backend in chain(Session::detect(bus.as_ref().ok()), target) {
        let result = match (&bus, backend) {
            (Err(no_bus), _) => Err(no_bus.clone()),
            (Ok(bus), Backend::KWin) => kwin::capture(bus, target),
            (Ok(bus), Backend::Portal) => portal::capture(bus, target),
        };
        match result {
            Ok(image) => return Ok(image),
            Err(why) => {
                // The user closed the portal's dialog: take no other backend's picture behind their back.
                let cancelled = why == "cancelled";
                tried.push((backend.name(), why));
                if cancelled {
                    break;
                }
            }
        }
    }
    Err(CaptureError { tried })
}
