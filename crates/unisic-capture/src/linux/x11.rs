// An X11 session, where no Wayland compositor lists its outputs: the RandR monitors and
// the pointer straight from the X server.

use x11rb::connection::Connection as _;
use x11rb::protocol::randr::{ConnectionExt as _, MonitorInfo};
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// The monitors as name and x, y, width, height in root pixels, with `pointer` the one under
/// it first (QGuiApplication::screenAt(QCursor::pos())), else the primary one, and the scale
/// gpui gives its X11 windows.
pub fn monitors(display: Option<&str>, pointer: bool) -> Result<(Vec<(String, [i32; 4])>, f32), String> {
    let (conn, n) = RustConnection::connect(display).map_err(|e| format!("no X server: {e}"))?;
    let screen = &conn.setup().roots[n];
    let listed = conn.randr_get_monitors(screen.root, true).ok().and_then(|c| c.reply().ok()).map(|r| r.monitors).unwrap_or_default();
    let mut named: Vec<_> = listed
        .iter()
        .map(|m| {
            let name = conn.get_atom_name(m.name).ok().and_then(|c| c.reply().ok()).map(|r| String::from_utf8_lossy(&r.name).into_owned());
            (m.primary, name.unwrap_or_default(), [m.x.into(), m.y.into(), m.width.into(), m.height.into()])
        })
        .collect();
    if named.is_empty() {
        named.push((true, String::new(), [0, 0, screen.width_in_pixels.into(), screen.height_in_pixels.into()]));
    }
    let pointer = pointer.then(|| conn.query_pointer(screen.root).ok()).flatten().and_then(|c| c.reply().ok()).map(|p| (p.root_x.into(), p.root_y.into()));
    let dpi = x11rb::resource_manager::new_from_default(&conn).ok().and_then(|db| db.get_value::<f32>("Xft.dpi", "Xft.dpi").ok().flatten());
    let scale = scale(std::env::var("GPUI_X11_SCALE_FACTOR").ok().as_deref(), dpi, &listed);
    Ok((pointer_first(named, pointer), scale))
}

/// `pointer_screen` and `primary_screen` on X11: the monitor in gpui's logical pixels, root
/// pixels over its scale.
pub fn screen(pointer: bool) -> Option<(String, [i32; 4], f32)> {
    let (monitors, scale) = monitors(None, pointer).inspect_err(|e| eprintln!("unisic: {e}")).ok()?;
    let (name, rect) = monitors.into_iter().next()?;
    Some((name, rect.map(|v| (v as f32 / scale).round() as i32), scale))
}

/// The desktop less its panels, x, y, width, height in root pixels: _NET_WORKAREA of the
/// first workspace. None without a window manager that sets it.
pub fn work_area() -> Option<[i32; 4]> {
    use x11rb::protocol::xproto::AtomEnum;
    let (conn, n) = RustConnection::connect(None).ok()?;
    let atom = conn.intern_atom(false, b"_NET_WORKAREA").ok()?.reply().ok()?.atom;
    let area = conn.get_property(false, conn.setup().roots[n].root, atom, AtomEnum::CARDINAL, 0, 4).ok()?.reply().ok()?;
    area.value32()?.map(|v| v as i32).collect::<Vec<_>>().try_into().ok()
}

/// The active window's title, its program's pid and its window class, from EWMH
/// (_NET_ACTIVE_WINDOW, _NET_WM_NAME, _NET_WM_PID, WM_CLASS); None when there is none.
pub fn focused_window() -> Option<(String, Option<u32>, String)> {
    use x11rb::protocol::xproto::AtomEnum;
    let (conn, n) = RustConnection::connect(None).ok()?;
    let atom = |name: &str| conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok().map(|r| r.atom);
    let prop = |window: u32, name: Option<u32>| conn.get_property(false, window, name?, AtomEnum::ANY, 0, 1024).ok()?.reply().ok();
    let window = prop(conn.setup().roots[n].root, atom("_NET_ACTIVE_WINDOW"))?.value32()?.next().filter(|w| *w != 0)?;
    let text = |name: &str| prop(window, atom(name)).map(|p| String::from_utf8_lossy(&p.value).into_owned()).filter(|t| !t.is_empty());
    let title = text("_NET_WM_NAME").or_else(|| text("WM_NAME")).unwrap_or_default();
    let pid = prop(window, atom("_NET_WM_PID")).and_then(|p| p.value32()?.next());
    // WM_CLASS is "instance\0class\0".
    let class = text("WM_CLASS").and_then(|c| c.split('\0').nth(1).map(str::to_owned)).unwrap_or_default();
    Some((title, pid, class))
}

/// Every visible top-level client window on the current desktop, front-most first, in root
/// pixels, from EWMH `_NET_CLIENT_LIST_STACKING`. Excludes our own windows.
pub fn visible_windows() -> Vec<[i32; 4]> {
    use x11rb::protocol::xproto::{AtomEnum, MapState};
    let Ok((conn, n)) = RustConnection::connect(None) else { return Vec::new() };
    let root = conn.setup().roots[n].root;
    let atom = |name: &[u8]| conn.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom);
    let prop = |win: u32, a: Option<u32>, len: u32| conn.get_property(false, win, a?, AtomEnum::ANY, 0, len).ok()?.reply().ok();

    let (stacking, current_desk, wm_desk, wm_pid, wm_state, state_hidden) = (
        atom(b"_NET_CLIENT_LIST_STACKING"),
        atom(b"_NET_CURRENT_DESKTOP"),
        atom(b"_NET_WM_DESKTOP"),
        atom(b"_NET_WM_PID"),
        atom(b"_NET_WM_STATE"),
        atom(b"_NET_WM_STATE_HIDDEN"),
    );
    let Some(ids): Option<Vec<u32>> = prop(root, stacking, 4096).and_then(|p| p.value32().map(|v| v.collect())) else {
        return Vec::new();
    };
    let desk = prop(root, current_desk, 1).and_then(|p| p.value32()?.next());
    let own_pid = std::process::id();

    let mut out = Vec::new();
    for win in ids.into_iter().rev() {
        if prop(win, wm_pid, 1).and_then(|p| p.value32()?.next()) == Some(own_pid) {
            continue;
        }
        if let (Some(cur), Some(w_desk)) = (desk, prop(win, wm_desk, 1).and_then(|p| p.value32()?.next()))
            && w_desk != u32::MAX
            && w_desk != cur
        {
            continue;
        }
        if let (Some(hidden), Some(states)) = (state_hidden, prop(win, wm_state, 64))
            && states.value32().is_some_and(|mut v| v.any(|a| a == hidden))
        {
            continue;
        }
        let Ok(attrs) = conn.get_window_attributes(win).and_then(|c| Ok(c.reply())) else { continue };
        if attrs.ok().is_none_or(|a| a.map_state != MapState::VIEWABLE) {
            continue;
        }
        let (Ok(geom), Ok(pos)) = (
            conn.get_geometry(win).and_then(|c| Ok(c.reply())),
            conn.translate_coordinates(win, root, 0, 0).and_then(|c| Ok(c.reply())),
        ) else {
            continue;
        };
        let (Ok(g), Ok(p)) = (geom, pos) else { continue };
        if g.width > 0 && g.height > 0 {
            out.push([i32::from(p.dst_x), i32::from(p.dst_y), i32::from(g.width), i32::from(g.height)]);
        }
    }
    out
}

fn pointer_first(mut monitors: Vec<(bool, String, [i32; 4])>, pointer: Option<(i32, i32)>) -> Vec<(String, [i32; 4])> {
    let under = |[x, y, w, h]: [i32; 4]| pointer.is_some_and(|(px, py)| (x..x + w).contains(&px) && (y..y + h).contains(&py));
    monitors.sort_by_key(|(primary, _, rect)| (!under(*rect), !primary));
    monitors.into_iter().map(|(_, name, rect)| (name, rect)).collect()
}

/// gpui's get_scale_factor: GPUI_X11_SCALE_FACTOR as a number or `randr`, else Xft.dpi
/// over 96, else the primary monitor's density, else 1. A value gpui would panic on
/// counts as unset here.
fn scale(env: Option<&str>, dpi: Option<f32>, monitors: &[MonitorInfo]) -> f32 {
    let valid = |s: &f32| s.is_sign_positive() && s.is_normal();
    let randr = || {
        let sized = || monitors.iter().filter(|m| m.width_in_millimeters > 0 && m.height_in_millimeters > 0);
        let m = sized().find(|m| m.primary).or_else(|| sized().next())?;
        Some(density((m.width, m.height), (m.width_in_millimeters, m.height_in_millimeters)))
    };
    match env.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("randr") => return randr().unwrap_or(1.),
        Some(v) => {
            if let Some(s) = v.parse::<f32>().ok().filter(valid) {
                return s;
            }
        }
        None => {}
    }
    dpi.map(|d| d / 96.).filter(valid).or_else(randr).unwrap_or(1.)
}

/// gpui's get_dpi_factor: pixels per inch over 96, in twelfths, at least 1.
fn density((w, h): (u16, u16), (w_mm, h_mm): (u32, u32)) -> f32 {
    let per_mm = ((f64::from(w) * f64::from(h)) / (f64::from(w_mm) * f64::from(h_mm))).sqrt();
    let factor = ((per_mm * (12. * 25.4 / 96.)).round() / 12.).max(1.);
    if factor <= 20. { factor as f32 } else { 1. }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(primary: bool, (w, h): (u16, u16), (w_mm, h_mm): (u32, u32)) -> MonitorInfo {
        MonitorInfo { name: 0, primary, automatic: false, x: 0, y: 0, width: w, height: h, width_in_millimeters: w_mm, height_in_millimeters: h_mm, outputs: Vec::new() }
    }

    #[test]
    fn the_pointer_monitor_comes_first_then_the_primary() {
        let layout = vec![(false, "A".into(), [0, 0, 1920, 1080]), (true, "B".into(), [1920, 0, 2560, 1440]), (false, "C".into(), [4480, 0, 1280, 1024])];
        let names = |pointer| pointer_first(layout.clone(), pointer).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names(Some((4500, 10))), ["C", "B", "A"]);
        assert_eq!(names(Some((1919, 1079))), ["A", "B", "C"]);
        assert_eq!(names(Some((1920, 1080))), ["B", "A", "C"]);
        assert_eq!(names(None), ["B", "A", "C"]);
    }

    #[test]
    fn the_scale_follows_gpuis_order() {
        // 23" 4K: 192 dpi, 2; 27" 4K: 163 dpi, 20 twelfths; a 24" 1080p rounds up to 1.
        let uhd = [monitor(false, (1920, 1080), (531, 299)), monitor(true, (3840, 2160), (508, 286))];
        assert_eq!(density((3840, 2160), (508, 286)), 2.);
        assert_eq!(density((3840, 2160), (597, 336)), 20. / 12.);
        assert_eq!(density((1920, 1080), (531, 299)), 1.);
        assert_eq!(scale(None, None, &uhd), 2.);
        assert_eq!(scale(None, Some(144.), &uhd), 1.5);
        assert_eq!(scale(Some("1.25"), Some(144.), &uhd), 1.25);
        assert_eq!(scale(Some("randr"), Some(144.), &uhd), 2.);
        assert_eq!(scale(Some("nonsense"), Some(120.), &uhd), 1.25);
        assert_eq!(scale(Some(""), Some(0.), &uhd), 2.);
        assert_eq!(scale(None, None, &uhd[..1]), 1.);
        assert_eq!(scale(None, None, &[monitor(true, (640, 480), (0, 0))]), 1.);
    }

    #[test]
    fn a_nested_x_server_reports_the_monitor_under_its_pointer() {
        use x11rb::protocol::xproto::{CreateWindowAux, WindowClass};
        use x11rb::protocol::xtest::ConnectionExt as _;
        let Some(nested) = nested_kwin::NestedKwin::start("ptr", 2) else {
            return eprintln!("skipped: no kwin_wayland --xwayland under dbus-run-session");
        };
        let (conn, n) = (0..50)
            .find_map(|_| RustConnection::connect(Some(&nested.display)).ok().or_else(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }))
            .expect("Xwayland answers");
        let screen = &conn.setup().roots[n];
        let root = screen.root;
        let (all, _) = monitors(Some(&nested.display), true).expect("monitors");
        assert_eq!(all.len(), 2, "{all:?}");
        // Xwayland follows the pointer only over its own windows: one covers both monitors.
        let cover = conn.generate_id().expect("id");
        let attributes = CreateWindowAux::new().override_redirect(1).background_pixel(screen.black_pixel);
        let (w, h) = (screen.width_in_pixels, screen.height_in_pixels);
        conn.create_window(0, cover, root, 0, 0, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &attributes).expect("window");
        conn.map_window(cover).expect("map");
        for (name, [x, y, w, h]) in &all {
            let under = (0..50).find_map(|_| {
                // XTEST motion goes through KWin's input, which moves its pointer and
                // Xwayland's; sent again each try, as KWin drops it while still starting.
                conn.xtest_fake_input(6, 0, 0, root, (x + w / 2) as i16, (y + h / 2) as i16, 0).ok()?;
                conn.get_input_focus().ok()?.reply().ok()?;
                let first = monitors(Some(&nested.display), true).ok()?.0.into_iter().next()?;
                (first.0 == *name).then_some(first).or_else(|| {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    None
                })
            });
            assert_eq!(under.map(|(n, _)| n).as_ref(), Some(name));
        }
    }
}
