//! The scrolling capture's overlay on X11, where gpui has no input region: XShape cuts the
//! window down to what it draws (a desktop without a compositor shows nothing else of it)
//! and takes input only on the badge and the preview card, so the page under it scrolls.

use gpui::{Bounds, Pixels, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        shape::{self, ConnectionExt as _},
        xproto::{ClipOrdering, ConfigureWindowAux, ConnectionExt as _, Rectangle},
    },
    rust_connection::RustConnection,
};

pub struct Shape {
    conn: RustConnection,
    window: u32,
}

impl Shape {
    /// The X window behind `window`, put on `geometry` (root pixels): gpui places it 2 px
    /// right of its bounds and sizes it at its own scale. Shows one clear pixel until `set`.
    pub fn new(window: &Window, geometry: [i32; 4]) -> Result<Self, String> {
        let handle = HasWindowHandle::window_handle(window).map_err(|e| e.to_string())?;
        let RawWindowHandle::Xcb(xcb) = handle.as_raw() else { return Err("the overlay is not an X11 window".into()) };
        let (conn, _) = RustConnection::connect(None).map_err(|e| format!("X11: {e}"))?;
        let shape = Self::on(conn, xcb.window.get())?;
        let [x, y, w, h] = geometry;
        let place = ConfigureWindowAux::new().x(x).y(y).width(w.max(1) as u32).height(h.max(1) as u32);
        shape.conn.configure_window(shape.window, &place).map_err(|e| e.to_string())?.check().map_err(|e| format!("X11 placing the overlay: {e:?}"))?;
        shape.set(&[], &[], 1.);
        Ok(shape)
    }

    fn on(conn: RustConnection, window: u32) -> Result<Self, String> {
        if conn.extension_information(shape::X11_EXTENSION_NAME).ok().flatten().is_none() {
            return Err("the X server has no SHAPE extension".into());
        }
        Ok(Shape { conn, window })
    }

    /// Shows only `visible` and takes input only on `input`, both in logical pixels at `scale`.
    pub fn set(&self, visible: &[Bounds<Pixels>], input: &[Bounds<Pixels>], scale: f32) {
        for (kind, parts) in [(shape::SK::BOUNDING, visible), (shape::SK::INPUT, input)] {
            let mut rects: Vec<_> = parts.iter().map(|b| device(b, scale)).collect();
            // An empty bounding shape makes the window fully obscured, and gpui draws no
            // frame for that: the frame that would set the shape never comes. One clear
            // pixel keeps it drawing.
            if kind == shape::SK::BOUNDING && rects.is_empty() {
                rects.push(Rectangle { x: 0, y: 0, width: 1, height: 1 });
            }
            // Nothing reads this connection's errors: they are dropped, not queued.
            if let Ok(cookie) = self.conn.shape_rectangles(shape::SO::SET, kind, ClipOrdering::UNSORTED, self.window, 0, 0, &rects) {
                cookie.ignore_error();
            }
        }
        let _ = self.conn.flush();
    }
}

/// `b` in device pixels, rounded outwards so no drawn edge is cut off.
fn device(b: &Bounds<Pixels>, scale: f32) -> Rectangle {
    let px = |v: Pixels| f32::from(v) * scale;
    let (x0, y0) = (px(b.origin.x).floor(), px(b.origin.y).floor());
    let (x1, y1) = (px(b.origin.x + b.size.width).ceil(), px(b.origin.y + b.size.height).ceil());
    Rectangle { x: x0 as i16, y: y0 as i16, width: (x1 - x0).max(0.) as u16, height: (y1 - y0).max(0.) as u16 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};
    use x11rb::{COPY_DEPTH_FROM_PARENT, protocol::xproto::{CreateWindowAux, WindowClass}};

    // x11rb's Rectangle compares only with its `extra-traits` feature.
    fn t(r: Rectangle) -> (i16, i16, u16, u16) {
        (r.x, r.y, r.width, r.height)
    }

    #[test]
    fn bounds_round_outwards_at_the_scale() {
        let b = Bounds::new(point(px(10.3), px(5.)), size(px(20.), px(7.5)));
        assert_eq!(t(device(&b, 1.)), (10, 5, 21, 8));
        assert_eq!(t(device(&b, 2.)), (20, 10, 41, 15));
    }

    /// A nested X server keeps the shapes as given: the window shows the visible parts and
    /// takes input on the others only.
    #[test]
    fn a_nested_x_server_keeps_both_shapes() {
        let Some(nested) = nested_kwin::NestedKwin::start("shape", 1) else {
            return eprintln!("skipped: no kwin_wayland --xwayland under dbus-run-session");
        };
        // Xwayland starts on the first client.
        let (conn, n) = (0..50)
            .find_map(|_| RustConnection::connect(Some(&nested.display)).ok().or_else(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                None
            }))
            .expect("Xwayland answers");
        let root = conn.setup().roots[n].root;
        let window = conn.generate_id().unwrap();
        conn.create_window(COPY_DEPTH_FROM_PARENT, window, root, 0, 0, 400, 300, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new().override_redirect(1))
            .unwrap()
            .check()
            .unwrap();
        let shape = Shape::on(conn, window).expect("SHAPE");
        let bar = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(3.)));
        let badge = Bounds::new(point(px(10.), px(20.)), size(px(100.), px(38.)));
        shape.set(&[bar, badge], &[badge], 1.);
        let rects = |kind| {
            let mut r = shape.conn.shape_get_rectangles(window, kind).unwrap().reply().unwrap().rectangles;
            r.sort_by_key(|r| (r.y, r.x));
            r.into_iter().map(t).collect::<Vec<_>>()
        };
        assert_eq!(rects(shape::SK::BOUNDING), [t(device(&bar, 1.)), t(device(&badge, 1.))]);
        assert_eq!(rects(shape::SK::INPUT), [t(device(&badge, 1.))]);
        shape.set(&[], &[], 1.);
        assert!(rects(shape::SK::INPUT).is_empty());
        assert_eq!(rects(shape::SK::BOUNDING), [(0, 0, 1, 1)]);
    }
}
