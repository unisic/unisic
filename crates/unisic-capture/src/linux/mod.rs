// Linux: the original's capture chain per desktop (CaptureManager.cpp), each backend
// tried in turn until one returns an image.

mod gnome;
mod kwin;
mod portal;
mod screencopy;

pub use kwin::ensure_desktop_file;

use crate::{CaptureError, Image, Target};
use std::time::Duration;
use zbus::blocking::Connection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    KWin,
    Portal,
    Gnome,
    Screencopy,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Backend::KWin => "KWin ScreenShot2",
            Backend::Portal => "xdg-desktop-portal Screenshot",
            Backend::Gnome => "org.gnome.Shell.Screenshot",
            Backend::Screencopy => "wlr-screencopy",
        }
    }
}

/// What the chain depends on, read once per capture.
#[derive(Clone, Copy, Debug, Default)]
struct Session {
    /// XDG_SESSION_TYPE is x11. WAYLAND_DISPLAY can outlive a Wayland login into X11
    /// and would point at another session's compositor.
    x11: bool,
    /// KDE or GNOME by name or by its compositor on the bus: neither speaks wlr-screencopy.
    kde_or_gnome: bool,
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
        let kwin_on_bus = on_bus("org.kde.KWin");
        Session {
            x11: std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("x11")),
            kde_or_gnome: ["kde", "plasma", "gnome"].iter().any(|d| desktops.contains(d))
                || kwin_on_bus
                || on_bus("org.gnome.Shell"),
            kwin: std::env::var_os("FLATPAK_ID").is_none() && kwin_on_bus,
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

/// The original's order: KWin first where it runs; wlr-screencopy first on the other
/// Wayland desktops (wlroots family, niri), silent and per output; on niri the shell's own
/// D-Bus API before the portal (niri's portal is the broken path, and its D-Bus API fails
/// with several monitors); elsewhere the portal first, with the GNOME API and then
/// wlr-screencopy as rescues. X11 gets no wlr-screencopy.
fn chain(s: Session, target: &Target) -> Vec<Backend> {
    let screencopy = !s.x11 && *target != Target::ActiveWindow;
    let mut chain = Vec::new();
    let mut add = |backend, when: bool| {
        if when && !chain.contains(&backend) {
            chain.push(backend);
        }
    };
    add(Backend::KWin, s.kwin);
    add(Backend::Screencopy, screencopy && !s.kde_or_gnome);
    add(Backend::Gnome, s.niri && s.gnome_shell);
    add(Backend::Portal, true);
    add(Backend::Gnome, s.gnome_shell);
    add(Backend::Screencopy, screencopy);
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
            (_, Backend::Screencopy) => screencopy::capture(target),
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
        let kde = Session { kwin: true, kde_or_gnome: true, ..Default::default() };
        assert_eq!(both(kde), [vec![KWin, Portal, Screencopy], vec![KWin, Portal]]);
        let gnome = Session { kde_or_gnome: true, gnome_shell: true, ..Default::default() };
        assert_eq!(both(gnome), [vec![Portal, Gnome, Screencopy], vec![Portal, Gnome]]);
        let niri = Session { niri: true, gnome_shell: true, ..Default::default() };
        assert_eq!(both(niri), [vec![Screencopy, Gnome, Portal], vec![Gnome, Portal]]);
        let wlroots = Session::default();
        assert_eq!(both(wlroots), [vec![Screencopy, Portal], vec![Portal]]);
        let screen = Target::Screen("DP-1".into());
        assert_eq!(chain(wlroots, &screen), [Screencopy, Portal]);
    }

    #[test]
    fn x11_never_gets_screencopy() {
        let kde_x11 = Session { x11: true, kwin: true, kde_or_gnome: true, ..Default::default() };
        assert_eq!(both(kde_x11), [vec![KWin, Portal], vec![KWin, Portal]]);
        let gnome_x11 = Session { x11: true, kde_or_gnome: true, gnome_shell: true, ..Default::default() };
        assert_eq!(both(gnome_x11), [vec![Portal, Gnome], vec![Portal, Gnome]]);
        let bare_x11 = Session { x11: true, ..Default::default() };
        assert_eq!(both(bare_x11), [vec![Portal], vec![Portal]]);
    }
}
