//! Inner window control / panel detection on Linux via AT-SPI2 over D-Bus.
//! Strictly bounded by a wall-clock deadline and node budget so opening the region
//! overlay is never delayed.

use std::time::{Duration, Instant};
use zbus::{blocking::Connection, zvariant::{OwnedObjectPath, OwnedValue}};

const BUDGET: Duration = Duration::from_millis(150);
const MAX_NODES: usize = 400;
const MAX_DEPTH: usize = 6;
const MIN_SIDE: i32 = 16;
const MAX_SIDE: i32 = 10_000;

/// Whether AT-SPI2 accessibility is enabled on the desktop session (`org.a11y.Status.IsEnabled`).
pub fn is_enabled() -> bool {
    let Ok(session) = Connection::session() else { return false };
    let Ok(reply) = session.call_method(
        Some("org.a11y.Bus"),
        "/org/a11y/bus",
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &("org.a11y.Status", "IsEnabled"),
    ) else {
        return false;
    };
    reply.body().deserialize::<OwnedValue>().ok().and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

/// Queries the AT-SPI2 accessibility bus for visible UI control rectangles in desktop
/// pixels, matching them against `windows` (to correct Wayland window-relative extents).
/// Returns an empty list if AT-SPI2 is unavailable or disabled.
pub fn visible_controls(windows: &[[i32; 4]]) -> Vec<[i32; 4]> {
    if !is_enabled() {
        return Vec::new();
    }
    let deadline = Instant::now() + BUDGET;
    let Some(a11y) = connect_a11y() else { return Vec::new() };
    let apps = children_of(&a11y, "org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root");
    let mut visited = 0usize;
    let mut out = Vec::new();

    for (bus, path) in apps {
        if Instant::now() >= deadline || visited >= MAX_NODES {
            break;
        }
        // Each top-level child of an application is a window/frame.
        for (w_bus, w_path) in children_of(&a11y, &bus, &path) {
            if Instant::now() >= deadline || visited >= MAX_NODES {
                break;
            }
            visited += 1;
            let Some(frame) = extents_of(&a11y, &w_bus, &w_path) else { continue };
            // On Wayland, many toolkits report frame extents at (0, 0) instead of desktop
            // coordinates. When a single matching window size is known, shift by its origin.
            let offset = wayland_offset(frame, windows);
            walk(&a11y, &w_bus, &w_path, offset, 1, deadline, &mut visited, &mut out);
        }
    }
    out
}

fn connect_a11y() -> Option<Connection> {
    let session = Connection::session().ok()?;
    let reply = session
        .call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &())
        .ok()?;
    let addr: String = reply.body().deserialize().ok()?;
    if addr.is_empty() {
        return None;
    }
    zbus::blocking::connection::Builder::address(addr.as_str()).ok()?.build().ok()
}

fn children_of(conn: &Connection, bus: &str, path: &str) -> Vec<(String, String)> {
    let Ok(reply) = conn.call_method(Some(bus), path, Some("org.a11y.atspi.Accessible"), "GetChildren", &()) else {
        return Vec::new();
    };
    let Ok(children) = reply.body().deserialize::<Vec<(String, OwnedObjectPath)>>() else {
        return Vec::new();
    };
    children
        .into_iter()
        .filter(|(b, _)| !b.is_empty())
        .take(48)
        .map(|(b, p)| (b, p.to_string()))
        .collect()
}

fn extents_of(conn: &Connection, bus: &str, path: &str) -> Option<[i32; 4]> {
    // 0 = ATSPI_COORD_TYPE_SCREEN
    let reply = conn.call_method(Some(bus), path, Some("org.a11y.atspi.Component"), "GetExtents", &(0u32,)).ok()?;
    let (x, y, w, h): (i32, i32, i32, i32) = reply.body().deserialize().ok()?;
    (w >= MIN_SIDE && h >= MIN_SIDE && w <= MAX_SIDE && h <= MAX_SIDE).then_some([x, y, w, h])
}

/// If an AT-SPI frame reports `(0, 0)` on Wayland while a visible window of nearly the same
/// size sits at `(wx, wy)`, returns `(wx, wy)` so child coordinates align with the screen.
pub(crate) fn wayland_offset(frame: [i32; 4], windows: &[[i32; 4]]) -> [i32; 2] {
    if frame[0] != 0 || frame[1] != 0 {
        return [0, 0];
    }
    let matching: Vec<[i32; 4]> = windows
        .iter()
        .copied()
        .filter(|w| (w[2] - frame[2]).abs() <= 40 && (w[3] - frame[3]).abs() <= 40)
        .collect();
    match matching.as_slice() {
        [only] => [only[0], only[1]],
        _ => [0, 0],
    }
}

fn walk(
    conn: &Connection,
    bus: &str,
    path: &str,
    offset: [i32; 2],
    depth: usize,
    deadline: Instant,
    visited: &mut usize,
    out: &mut Vec<[i32; 4]>,
) {
    if depth > MAX_DEPTH || *visited >= MAX_NODES || Instant::now() >= deadline {
        return;
    }
    for (c_bus, c_path) in children_of(conn, bus, path) {
        if *visited >= MAX_NODES || Instant::now() >= deadline {
            break;
        }
        *visited += 1;
        if let Some([x, y, w, h]) = extents_of(conn, &c_bus, &c_path) {
            out.push([x + offset[0], y + offset[1], w, h]);
            walk(conn, &c_bus, &c_path, offset, depth + 1, deadline, visited, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_offset_shifts_zero_origin_frame_to_unique_matching_window() {
        let windows = [[200, 100, 1000, 700], [50, 50, 600, 400]];
        assert_eq!(wayland_offset([0, 0, 990, 690], &windows), [200, 100]);
        assert_eq!(wayland_offset([200, 100, 990, 690], &windows), [0, 0], "already positioned");
        // Ambiguous when two windows have the same size: do not guess.
        let dup = [[100, 100, 800, 600], [500, 200, 800, 600]];
        assert_eq!(wayland_offset([0, 0, 800, 600], &dup), [0, 0]);
    }
}
