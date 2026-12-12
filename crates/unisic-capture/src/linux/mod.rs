// Linux: the original's capture chain per desktop (CaptureManager.cpp), each backend
// tried in turn until one returns an image.

mod gnome;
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
    Gnome,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Backend::KWin => "KWin ScreenShot2",
            Backend::Portal => "xdg-desktop-portal Screenshot",
            Backend::Gnome => "org.gnome.Shell.Screenshot",
        }
    }
}

/// What the chain depends on, read once per capture.
#[derive(Clone, Copy, Debug, Default)]
struct Session {
    /// org.kde.KWin is on the bus and we are not in a Flatpak, whose exe KWin never authorizes.
    kwin: bool,
    /// XDG_CURRENT_DESKTOP or XDG_SESSION_DESKTOP names niri.
    niri: bool,
    /// org.gnome.Shell.Screenshot is on the bus (GNOME, niri).
    gnome_shell: bool,
}

impl Session {
    fn detect(bus: Option<&Connection>) -> Self {
        let on_bus = |name: &str| bus.is_some_and(|bus| name_has_owner(bus, name));
        let desktops = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP"]
            .map(|var| std::env::var(var).unwrap_or_default().to_ascii_lowercase())
            .join(":");
        Session {
            kwin: std::env::var_os("FLATPAK_ID").is_none() && on_bus("org.kde.KWin"),
            niri: desktops.contains("niri"),
            gnome_shell: on_bus("org.gnome.Shell.Screenshot"),
        }
    }
}

fn name_has_owner(bus: &Connection, name: &str) -> bool {
    bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(name,))
        .and_then(|reply| reply.body().deserialize::<bool>())
        .unwrap_or(false)
}

/// The original's order: KWin first where it runs; on niri the shell's own D-Bus API
/// before the portal (niri's portal is the broken path); elsewhere the portal first,
/// with the GNOME API as its rescue.
fn chain(s: Session, _target: &Target) -> Vec<Backend> {
    let mut chain = Vec::new();
    let mut add = |backend, when: bool| {
        if when && !chain.contains(&backend) {
            chain.push(backend);
        }
    };
    add(Backend::KWin, s.kwin);
    add(Backend::Gnome, s.niri && s.gnome_shell);
    add(Backend::Portal, true);
    add(Backend::Gnome, s.gnome_shell);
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
            (Ok(bus), Backend::Gnome) => gnome::capture(bus, target),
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

#[cfg(test)]
mod tests {
    use super::{Backend::*, *};

    fn both(s: Session) -> [Vec<Backend>; 2] {
        [chain(s, &Target::FullScreen), chain(s, &Target::ActiveWindow)]
    }

    #[test]
    fn chain_per_desktop() {
        let kde = Session { kwin: true, ..Default::default() };
        assert_eq!(both(kde), [vec![KWin, Portal], vec![KWin, Portal]]);
        let gnome = Session { gnome_shell: true, ..Default::default() };
        assert_eq!(both(gnome), [vec![Portal, Gnome], vec![Portal, Gnome]]);
        let niri = Session { niri: true, gnome_shell: true, ..Default::default() };
        assert_eq!(both(niri), [vec![Gnome, Portal], vec![Gnome, Portal]]);
        let other = Session::default();
        assert_eq!(both(other), [vec![Portal], vec![Portal]]);
    }
}
