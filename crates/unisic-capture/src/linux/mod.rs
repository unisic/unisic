// Linux: the original's capture chain per desktop (CaptureManager.cpp), each backend
// tried in turn until one returns an image.

mod atspi;
mod gnome;
mod kwin;
mod niri;
mod portal;
mod screencopy;
mod x11;

pub use kwin::{ensure_desktop_file, keep_above, keep_place, run_script};

use crate::{CaptureError, Image, Monitor, Show, Target};
use std::time::Duration;
use zbus::blocking::Connection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    KWin,
    Portal,
    Gnome,
    Cinnamon,
    Niri,
    Screencopy,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Backend::KWin => "KWin ScreenShot2",
            Backend::Portal => "xdg-desktop-portal Screenshot",
            Backend::Gnome => "org.gnome.Shell.Screenshot",
            Backend::Cinnamon => "org.cinnamon.Screenshot",
            Backend::Niri => "niri IPC",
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
    /// NIRI_SOCKET is set there: the only way to its active window without a dialog.
    niri_socket: bool,
    /// org.gnome.Shell.Screenshot is on the bus (GNOME, niri).
    gnome_shell: bool,
    /// org.cinnamon.Screenshot is on the bus: silent, and the only active window shot there.
    cinnamon: bool,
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
            niri_socket: niri::socket().is_some(),
            gnome_shell: on_bus("org.gnome.Shell.Screenshot"),
            cinnamon: on_bus("org.cinnamon.Screenshot"),
        }
    }
}

/// Whether KWin takes our shots. Asked once: a session does not change its compositor.
pub fn on_kwin() -> bool {
    static KWIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *KWIN.get_or_init(|| Session::detect(Connection::session().ok().as_ref()).kwin)
}

fn name_has_owner(bus: &Connection, name: &str) -> bool {
    bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(name,))
        .and_then(|reply| reply.body().deserialize::<bool>())
        .unwrap_or(false)
}

/// The original's order: KWin first where it runs; wlr-screencopy first on the other
/// Wayland desktops (wlroots family, niri), silent and per output; on niri its socket for
/// the active window, else its D-Bus API before the portal (niri's portal is the broken
/// path, and its D-Bus API fails with several monitors and knows no windows); elsewhere the portal first, with the GNOME API and then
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
    // The portal's xapp backend has no active window: it opens a dialog for that.
    add(Backend::Cinnamon, s.cinnamon);
    add(Backend::Screencopy, screencopy && !s.kde_or_gnome);
    let window = *target == Target::ActiveWindow;
    add(Backend::Niri, s.niri && s.niri_socket && window);
    add(Backend::Gnome, s.niri && s.gnome_shell && !window);
    add(Backend::Portal, true);
    add(Backend::Gnome, s.gnome_shell && !(s.niri && window));
    add(Backend::Screencopy, screencopy);
    chain
}

pub fn next_backend() -> (String, bool) {
    first_backend(Session::detect(Connection::session().ok().as_ref()))
}

// CaptureManager::backendName's words, with wlr-screencopy where the original names grim.
fn first_backend(s: Session) -> (String, bool) {
    let word = |backend| match backend {
        Backend::KWin => "KWin ScreenShot2",
        Backend::Gnome => "GNOME Shell",
        Backend::Cinnamon => "Cinnamon",
        Backend::Niri => "niri",
        Backend::Portal => "xdg-desktop-portal",
        Backend::Screencopy => "wlr-screencopy",
    };
    let first = chain(s, &Target::FullScreen)[0];
    let name = match first {
        Backend::Screencopy => format!("wlr-screencopy + {} (window)", word(chain(s, &Target::ActiveWindow)[0])),
        backend => word(backend).to_string(),
    };
    (name, first != Backend::Portal)
}

/// The Wayland output layout, else the X11 monitors in root pixels with the one under
/// the pointer first. Empty where neither answers.
fn outputs() -> Vec<(String, [i32; 4])> {
    match screencopy::outputs() {
        Ok(outputs) if !outputs.is_empty() => outputs,
        _ => x11::monitors(None, true).map(|(monitors, _)| monitors).unwrap_or_default(),
    }
}

pub fn capture(target: &Target, show: Show) -> Result<Image, CaptureError> {
    let outputs = outputs();
    // KWin asks where the pointer is and X11 lists its monitor first; the rest get the first.
    let first = match target {
        Target::ActiveScreen => outputs.first().map_or(Target::FullScreen, |(name, _)| Target::Screen(name.clone())),
        _ => target.clone(),
    };
    let (asked, target) = (target, &first);
    // A wrong name is settled here, before a backend (or the portal's dialog) is bothered.
    if let Target::Screen(name) = target
        && !outputs.is_empty()
        && !outputs.iter().any(|(n, _)| n == name)
    {
        let names = outputs.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
        return Err(CaptureError { tried: vec![("monitors", unisic_i18n::arg(unisic_i18n::tr("No monitor named %1. Connected: %2"), &[name, &names]))] });
    }
    // The portal and GNOME Shell only know the whole desktop: one screen is cut from it.
    let (whole, screen) = match target {
        Target::Screen(name) => (&Target::FullScreen, Some(name.as_str())),
        _ => (target, None),
    };
    let cut = |image: Image| match screen {
        Some(name) => one_screen(split(image, &outputs), name),
        None => Ok(image),
    };
    let cursor = show.cursor;
    run(target, |bus, backend| match (bus, backend) {
        (_, Backend::Screencopy) => screencopy::capture(target, cursor),
        (_, Backend::Niri) => niri::capture_window(cursor),
        (Err(no_bus), _) => Err(no_bus.clone()),
        (Ok(bus), Backend::KWin) => kwin::capture(bus, asked, show),
        (_, Backend::Portal) => portal::capture(whole, true).and_then(|(image, dialog)| if dialog { Ok(image) } else { cut(image) }),
        (Ok(bus), Backend::Gnome) => gnome::capture(bus, whole, cursor).and_then(cut),
        (Ok(bus), Backend::Cinnamon) => gnome::capture_cinnamon(bus, whole, cursor).and_then(cut),
    })
}

fn one_screen(monitors: Vec<Monitor>, name: &str) -> Result<Image, String> {
    let names = monitors.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ");
    let found = monitors.iter().position(|m| m.name == name);
    let found = found.ok_or_else(|| format!("no screen named {name}; there are {names}"))?;
    Ok(monitors.into_iter().nth(found).map(|m| m.image).unwrap_or_default())
}

/// Each monitor on its own where the backend can (KWin, wlr-screencopy); otherwise one
/// workspace shot cut along the Wayland layout. X11 has none, so there it is one monitor.
pub fn capture_monitors(show: Show) -> Result<Vec<Monitor>, CaptureError> {
    let cursor = show.cursor;
    let outputs = outputs();
    let whole = Target::FullScreen;
    run(&whole, |bus, backend| match (bus, backend) {
        (_, Backend::Screencopy) => screencopy::capture_outputs(None, cursor).map(|parts| {
            parts.into_iter().map(|(name, image, geometry)| Monitor { name, geometry, image }).collect()
        }),
        (_, Backend::Niri) => Err("niri IPC takes one window".into()),
        (Err(no_bus), _) => Err(no_bus.clone()),
        (Ok(bus), Backend::KWin) if !outputs.is_empty() => outputs
            .iter()
            .map(|(name, geometry)| {
                let image = kwin::capture(bus, &Target::Screen(name.clone()), show).map_err(|e| format!("{name}: {e}"))?;
                Ok(Monitor { name: name.clone(), geometry: *geometry, image })
            })
            .collect(),
        (Ok(bus), Backend::KWin) => kwin::capture(bus, &whole, show).map(|image| split(image, &outputs)),
        (_, Backend::Portal) => portal::capture(&whole, false).map(|(image, _)| split(image, &outputs)),
        (Ok(bus), Backend::Gnome) => gnome::capture(bus, &whole, cursor).map(|image| split(image, &outputs)),
        (Ok(bus), Backend::Cinnamon) => gnome::capture_cinnamon(bus, &whole, cursor).map(|image| split(image, &outputs)),
    })
}

/// A bus kept open for stills of one rectangle in a row. KWin only: the portal asks
/// every time, and the other backends were not measured for a pace a scroll needs.
pub struct Area(Connection);

impl Area {
    pub fn open() -> Result<Self, String> {
        let bus = Connection::session().map_err(|e| format!("no D-Bus session bus: {e}"))?;
        if !Session::detect(Some(&bus)).kwin {
            return Err("scrolling capture needs KWin, it is not supported on this desktop yet".into());
        }
        Ok(Self(bus))
    }

    pub fn grab(&self, rect: [i32; 4]) -> Result<Image, String> {
        kwin::capture_area(&self.0, rect, false)
    }

    pub fn grab_with_cursor(&self, rect: [i32; 4]) -> Result<Image, String> {
        kwin::capture_area(&self.0, rect, true)
    }
}

/// Cuts a workspace shot into monitors, each axis of the layout scaled to the image
/// (the workspace is rendered at one scale). Without a layout it is all one monitor.
fn split(image: Image, outputs: &[(String, [i32; 4])]) -> Vec<Monitor> {
    let (w, h) = image.dimensions();
    if outputs.is_empty() {
        return vec![Monitor { name: String::new(), geometry: [0, 0, w as i32, h as i32], image }];
    }
    let x0 = outputs.iter().map(|(_, r)| r[0]).min().unwrap_or(0);
    let y0 = outputs.iter().map(|(_, r)| r[1]).min().unwrap_or(0);
    let x1 = outputs.iter().map(|(_, r)| r[0] + r[2]).max().unwrap_or(0);
    let y1 = outputs.iter().map(|(_, r)| r[1] + r[3]).max().unwrap_or(0);
    let px = |v: i32, v0: i32, v1: i32, size: u32| {
        ((v - v0) as f64 * size as f64 / (v1 - v0).max(1) as f64).round().clamp(0., size as f64) as u32
    };
    outputs
        .iter()
        .filter_map(|(name, geometry @ [x, y, gw, gh])| {
            let (left, right) = (px(*x, x0, x1, w), px(x + gw, x0, x1, w));
            let (top, bottom) = (px(*y, y0, y1, h), px(y + gh, y0, y1, h));
            (right > left && bottom > top).then(|| Monitor {
                name: name.clone(),
                geometry: *geometry,
                image: image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image(),
            })
        })
        .collect()
}

/// Tries each backend of the chain for `target` until one answers.
fn run<T>(target: &Target, mut attempt: impl FnMut(Result<&Connection, &String>, Backend) -> Result<T, String>) -> Result<T, CaptureError> {
    let bus = zbus::blocking::connection::Builder::session()
        .map(|b| b.method_timeout(Duration::from_secs(30)))
        .and_then(|b| b.build())
        .map_err(|e| format!("no D-Bus session bus: {e}"));
    let mut tried = Vec::new();
    for backend in chain(Session::detect(bus.as_ref().ok()), target) {
        match attempt(bus.as_ref(), backend) {
            Ok(found) => return Ok(found),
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
        let niri = Session { niri: true, niri_socket: true, gnome_shell: true, ..Default::default() };
        assert_eq!(both(niri), [vec![Screencopy, Gnome, Portal], vec![Niri, Portal]]);
        // Its GNOME API has no window shot to fall back on.
        assert_eq!(both(Session { niri_socket: false, ..niri }), [vec![Screencopy, Gnome, Portal], vec![Portal]]);
        let cinnamon = Session { cinnamon: true, ..Default::default() };
        assert_eq!(both(cinnamon), [vec![Cinnamon, Screencopy, Portal], vec![Cinnamon, Portal]]);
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
        let cinnamon_x11 = Session { x11: true, cinnamon: true, ..Default::default() };
        assert_eq!(both(cinnamon_x11), [vec![Cinnamon, Portal], vec![Cinnamon, Portal]]);
    }

    #[test]
    fn the_status_line_names_the_first_backend_and_whether_it_draws_the_pointer() {
        assert_eq!(first_backend(Session { kwin: true, kde_or_gnome: true, ..Default::default() }), ("KWin ScreenShot2".into(), true));
        assert_eq!(first_backend(Session { kde_or_gnome: true, gnome_shell: true, ..Default::default() }), ("xdg-desktop-portal".into(), false));
        let niri = Session { niri: true, niri_socket: true, gnome_shell: true, ..Default::default() };
        assert_eq!(first_backend(niri), ("wlr-screencopy + niri (window)".into(), true));
        assert_eq!(first_backend(Session::default()), ("wlr-screencopy + xdg-desktop-portal (window)".into(), true));
        assert_eq!(first_backend(Session { x11: true, ..Default::default() }), ("xdg-desktop-portal".into(), false));
    }

    /// A workspace image of `layout` at `scale`, each monitor filled with its index.
    fn workspace(layout: &[[i32; 4]], scale: f64) -> Image {
        let x0 = layout.iter().map(|r| r[0]).min().unwrap();
        let y0 = layout.iter().map(|r| r[1]).min().unwrap();
        let px = |v: i32| (v as f64 * scale).round() as u32;
        let w = layout.iter().map(|r| px(r[0] + r[2] - x0)).max().unwrap();
        let h = layout.iter().map(|r| px(r[1] + r[3] - y0)).max().unwrap();
        Image::from_fn(w, h, |x, y| {
            let at = layout.iter().position(|r| {
                (px(r[0] - x0)..px(r[0] + r[2] - x0)).contains(&x) && (px(r[1] - y0)..px(r[1] + r[3] - y0)).contains(&y)
            });
            image::Rgba([at.map_or(255, |i| i as u8), 0, 0, 255])
        })
    }

    #[test]
    fn workspace_splits_along_the_layout_at_any_scale() {
        // Side by side, one above with a gap, one at a negative origin.
        let layouts: [&[[i32; 4]]; 3] = [
            &[[0, 0, 1280, 720], [1280, 0, 1024, 768]],
            &[[0, 0, 800, 600], [1000, 600, 640, 480]],
            &[[-1920, 0, 1920, 1080], [0, 200, 1600, 900]],
        ];
        for layout in layouts {
            for scale in [1., 1.25, 2.] {
                let outputs: Vec<_> = layout.iter().enumerate().map(|(i, r)| (format!("OUT-{i}"), *r)).collect();
                let monitors = split(workspace(layout, scale), &outputs);
                assert_eq!(monitors.len(), layout.len());
                for (i, (m, r)) in monitors.iter().zip(layout).enumerate() {
                    assert_eq!((m.name.as_str(), m.geometry), (format!("OUT-{i}").as_str(), *r));
                    let size = ((r[2] as f64 * scale).round() as u32, (r[3] as f64 * scale).round() as u32);
                    assert_eq!(m.image.dimensions(), size, "{layout:?} at {scale}");
                    assert!(m.image.pixels().all(|p| p.0[0] == i as u8), "{layout:?} at {scale}: other pixels in {i}");
                }
            }
        }
    }

    #[test]
    fn one_screen_is_cut_from_the_workspace() {
        let layout = [[0, 0, 1280, 720], [1280, 0, 1024, 768]];
        let outputs: Vec<_> = layout.iter().enumerate().map(|(i, r)| (format!("OUT-{i}"), *r)).collect();
        let second = one_screen(split(workspace(&layout, 1.25), &outputs), "OUT-1").unwrap();
        assert_eq!(second.dimensions(), (1280, 960));
        assert!(second.pixels().all(|p| p.0[0] == 1));
        let missing = one_screen(split(workspace(&layout, 1.), &outputs), "DP-9").unwrap_err();
        assert_eq!(missing, "no screen named DP-9; there are OUT-0, OUT-1");
    }

    #[test]
    fn no_layout_is_one_monitor() {
        let monitors = split(Image::new(30, 20), &[]);
        assert_eq!(monitors.len(), 1);
        assert_eq!((monitors[0].geometry, monitors[0].image.dimensions()), ([0, 0, 30, 20], (30, 20)));
    }
}

/// Where the active window is, where KWin runs; None anywhere else or when it says nothing.
pub fn active_window() -> Option<[i32; 4]> {
    let bus = Connection::session().ok()?;
    Session::detect(Some(&bus)).kwin.then(|| kwin::active_window().inspect_err(|e| eprintln!("unisic: KWin script: {e}")).ok().flatten())?
}

/// Visible top-level windows in desktop pixels, front-most first: KWin script on KDE,
/// EWMH on X11, or `hyprctl clients` on Hyprland. Empty on GNOME Wayland.
pub fn visible_windows() -> Vec<[i32; 4]> {
    let bus = Connection::session().ok();
    let session = Session::detect(bus.as_ref());
    if session.kwin {
        return kwin::visible_windows().inspect_err(|e| eprintln!("unisic: KWin script: {e}")).unwrap_or_default();
    }
    if session.x11 {
        return x11::visible_windows();
    }
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return hyprland_windows();
    }
    Vec::new()
}

/// Whether AT-SPI2 accessibility is enabled so inner window controls can be queried.
pub fn controls_available() -> bool {
    atspi::is_enabled()
}

/// Top-level windows and, with `controls`, inner UI elements from AT-SPI2 merged in front
/// of their owning windows.
pub fn visible_regions(controls: bool) -> Vec<[i32; 4]> {
    let windows = visible_windows();
    if !controls {
        return windows;
    }
    let inner = atspi::visible_controls(&windows);
    crate::merge_controls(&windows, inner)
}

/// Queries `hyprctl clients` (plain text, zero extra dependencies) for mapped visible
/// windows on Hyprland, sorted by `focusHistoryID` (front-most first).
fn hyprland_windows() -> Vec<[i32; 4]> {
    let Ok(out) = std::process::Command::new("hyprctl").arg("clients").output() else { return Vec::new() };
    if !out.status.success() {
        return Vec::new();
    }
    parse_hyprctl_clients(&String::from_utf8_lossy(&out.stdout), std::process::id())
}

fn parse_hyprctl_clients(text: &str, own_pid: u32) -> Vec<[i32; 4]> {
    let mut found: Vec<(i32, [i32; 4])> = Vec::new();
    let pair = |s: &str| -> Option<(i32, i32)> {
        let (a, b) = s.split_once(',')?;
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    };
    for block in text.split("\nWindow ") {
        let (mut mapped, mut hidden, mut pid, mut focus, mut at, mut size) = (false, false, 0u32, i32::MAX, None, None);
        for line in block.lines().map(str::trim) {
            if let Some(v) = line.strip_prefix("mapped:") {
                mapped = v.trim() == "1";
            } else if let Some(v) = line.strip_prefix("hidden:") {
                hidden = v.trim() == "1";
            } else if let Some(v) = line.strip_prefix("pid:") {
                pid = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("focusHistoryID:") {
                focus = v.trim().parse().unwrap_or(i32::MAX);
            } else if let Some(v) = line.strip_prefix("at:") {
                at = pair(v);
            } else if let Some(v) = line.strip_prefix("size:") {
                size = pair(v);
            }
        }
        if mapped && !hidden && pid != own_pid
            && let (Some((x, y)), Some((w, h))) = (at, size)
            && w > 0 && h > 0
        {
            found.push((focus, [x, y, w, h]));
        }
    }
    found.sort_by_key(|(focus, _)| *focus);
    found.into_iter().map(|(_, rect)| rect).collect()
}

/// `crate::focused_app` here: KWin's script where KWin runs, else EWMH on an X11 session.
pub fn focused_app(own: bool) -> Option<crate::Focused> {
    let bus = Connection::session().ok();
    let session = Session::detect(bus.as_ref());
    let (title, pid, class) = match session.kwin {
        true => kwin::focused_window(own).inspect_err(|e| eprintln!("unisic: KWin script: {e}")).ok().flatten()?,
        false if session.x11 => x11::focused_window()?,
        false => return None,
    };
    if !own && pid == Some(std::process::id()) {
        return None;
    }
    let process = pid.and_then(program).unwrap_or(class);
    Some(crate::Focused { title, process })
}

/// The executable's name of process `pid`, or its command name where its executable
/// cannot be read (another user's process).
fn program(pid: u32) -> Option<String> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let name = exe.as_deref().and_then(std::path::Path::file_name).map(|n| n.to_string_lossy().into_owned());
    name.or_else(|| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|c| c.trim_end().to_owned())).filter(|n| !n.is_empty())
}

pub fn screens() -> Vec<(String, u32, u32)> {
    let outputs = screencopy::outputs().unwrap_or_default();
    outputs.into_iter().filter(|(name, _)| !name.is_empty()).map(|(name, [_, _, w, h])| (name, w.max(0) as u32, h.max(0) as u32)).collect()
}

pub fn screen_layout() -> Vec<(String, [i32; 4], f32)> {
    screencopy::layout().unwrap_or_default()
}

pub fn primary_screen() -> Option<(String, [i32; 4], f32)> {
    let Some(mut outputs) = screencopy::layout().ok().filter(|o| !o.is_empty()) else {
        return x11::screen(false);
    };
    let primary = x11::monitors(None, false).ok().and_then(|(monitors, _)| monitors.into_iter().next());
    let i = primary.and_then(|(name, _)| outputs.iter().position(|(n, ..)| *n == name)).unwrap_or(0);
    Some(outputs.swap_remove(i))
}

pub use x11::work_area as x11_work_area;

pub fn pointer_screen() -> Option<(String, [i32; 4], f32)> {
    let Some(mut outputs) = screencopy::layout().ok().filter(|o| !o.is_empty()) else {
        return x11::screen(true);
    };
    let active = kwin::active_output();
    let i = active.and_then(|name| outputs.iter().position(|(n, ..)| *n == name)).unwrap_or(0);
    (i < outputs.len()).then(|| outputs.swap_remove(i))
}

#[cfg(test)]
mod window_tests {
    use super::*;

    #[test]
    fn hyprctl_parser_sorts_by_focus_and_filters_hidden_and_own() {
        let sample = "\
Window 111 -> Firefox:
\tmapped: 1
\thidden: 0
\tat: 100,200
\tsize: 1200,800
\tpid: 42
\tfocusHistoryID: 2

Window 222 -> Unisic:
\tmapped: 1
\thidden: 0
\tat: 0,0
\tsize: 1920,1080
\tpid: 999
\tfocusHistoryID: 0

Window 333 -> Terminal:
\tmapped: 1
\thidden: 0
\tat: 50,60
\tsize: 640,480
\tpid: 77
\tfocusHistoryID: 1

Window 444 -> Hidden:
\tmapped: 1
\thidden: 1
\tat: 10,10
\tsize: 200,200
\tpid: 88
\tfocusHistoryID: 0
";
        assert_eq!(parse_hyprctl_clients(sample, 999), vec![[50, 60, 640, 480], [100, 200, 1200, 800]]);
    }
}
