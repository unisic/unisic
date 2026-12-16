// X11ShmGrabber: an X11 session's screen straight from the root window with MIT-SHM
// (plain GetImage when the server refuses the segment), the pointer from XFixes. Only on
// an X11 session, where the ScreenCast portal has no working path.

use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder};
use x11rb::rust_connection::RustConnection;

use crate::overlay::{PointerSample, Sprite, now_ns};
use crate::source::{Frame, FrameSource, PixelFormat};
use unisic_i18n::tr;

/// X11ShmGrabber::isAvailable: an X11 session.
pub fn session() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("x11")) && std::env::var_os("DISPLAY").is_some()
}

fn connect(display: Option<&str>) -> Result<(RustConnection, usize), String> {
    RustConnection::connect(display).map_err(|e| {
        eprintln!("unisic-record: no X11 display: {e}");
        tr("Could not open the X11 display for recording").into()
    })
}

/// The monitors as name and x, y, width, height in root pixels; the one under the pointer
/// first, else the primary one, as GifRecorder::openX11Session picks.
pub fn monitors(display: Option<&str>) -> Result<Vec<(String, [i32; 4])>, String> {
    let (conn, n) = connect(display)?;
    let screen = &conn.setup().roots[n];
    let whole = [0, 0, screen.width_in_pixels.into(), screen.height_in_pixels.into()];
    let listed = conn.randr_get_monitors(screen.root, true).ok().and_then(|c| c.reply().ok()).map(|r| r.monitors).unwrap_or_default();
    let mut monitors: Vec<_> = listed
        .iter()
        .map(|m| {
            let name = conn.get_atom_name(m.name).ok().and_then(|c| c.reply().ok()).map(|r| String::from_utf8_lossy(&r.name).into_owned());
            (m.primary, name.unwrap_or_default(), [m.x.into(), m.y.into(), m.width.into(), m.height.into()])
        })
        .collect();
    if monitors.is_empty() {
        monitors.push((true, "X11".into(), whole));
    }
    let pointer = conn.query_pointer(screen.root).ok().and_then(|c| c.reply().ok()).map(|p| (p.root_x.into(), p.root_y.into()));
    let under = |r: &[i32; 4]| pointer.is_some_and(|(x, y)| holds(*r, x, y));
    monitors.sort_by_key(|(primary, _, rect)| (!under(rect), !primary));
    Ok(monitors.into_iter().map(|(_, name, rect)| (name, rect)).collect())
}

fn holds([x, y, w, h]: [i32; 4], px: i32, py: i32) -> bool {
    (x..x + w).contains(&px) && (y..y + h).contains(&py)
}

/// A System V shared memory segment the X server writes the frames into.
struct Shm {
    seg: u32,
    addr: *mut u8,
    len: usize,
}

impl Shm {
    fn attach(conn: &RustConnection, len: usize) -> Option<Self> {
        conn.shm_query_version().ok()?.reply().ok()?;
        let seg = conn.generate_id().ok()?;
        // SAFETY: plain System V calls; the address is checked before use and detached on every path.
        unsafe {
            let id = libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600);
            if id < 0 {
                return None;
            }
            let addr = libc::shmat(id, std::ptr::null(), 0);
            // A server in another IPC namespace (a container, a remote display) refuses the segment.
            let attached = addr as isize != -1 && conn.shm_attach(seg, id as u32, false).ok().is_some_and(|c| c.check().is_ok());
            // Marked now: the segment lives until the last detach, so even a crash leaks nothing.
            libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
            if !attached {
                if addr as isize != -1 {
                    libc::shmdt(addr);
                }
                return None;
            }
            Some(Self { seg, addr: addr.cast(), len })
        }
    }
}

/// XFixes cursor colours are premultiplied ARGB words; the overlay takes premultiplied RGBA.
fn sprite(width: u16, height: u16, argb: &[u32]) -> Option<Sprite> {
    let (w, h) = (u32::from(width), u32::from(height));
    if w == 0 || h == 0 || argb.len() != (w * h) as usize {
        return None;
    }
    let data = argb
        .iter()
        .flat_map(|p| {
            let [b, g, r, a] = p.to_le_bytes();
            [r, g, b, a]
        })
        .collect();
    Some(Sprite { width: w, height: h, data })
}

/// resolvePixFmt: the common TrueColor visual is LSBFirst with blue in the low byte, B,G,R,X in
/// memory; depth 32 has a real alpha. Anything exotic is read as bgr0.
fn pixel_format(lsb_first: bool, depth: u8, red_mask: u32, blue_mask: u32) -> PixelFormat {
    let alpha = depth == 32;
    match (lsb_first, red_mask, blue_mask) {
        (true, _, 0xFF) if alpha => PixelFormat::Bgra,
        (true, 0xFF, _) if alpha => PixelFormat::Rgba,
        (true, 0xFF, _) => PixelFormat::Rgbx,
        _ => PixelFormat::Bgrx,
    }
}

pub struct Grab {
    conn: RustConnection,
    root: u32,
    /// x, y, width, height in root pixels.
    rect: [i32; 4],
    /// The monitor: a pointer on it counts as visible.
    screen: [i32; 4],
    format: PixelFormat,
    shm: Option<Shm>,
    /// The waits before the first frame and the countdown ask every few ms; no screen needs that.
    min_gap: Duration,
    last: Option<Instant>,
    pointer: bool,
    serial: u32,
    at: (f64, f64),
    samples: Vec<PointerSample>,
}

impl Grab {
    /// `rect` and `screen` (the monitor it is on) are x, y, width, height in root pixels.
    /// With `pointer` the pointer is sampled for the recorder to draw: the grab never holds it.
    pub fn open(display: Option<&str>, rect: [i32; 4], screen: [i32; 4], pointer: bool, fps: u32) -> Result<Self, String> {
        let (conn, n) = connect(display)?;
        let setup = conn.setup();
        let root = &setup.roots[n];
        // Strictly inside the root, or the grab fails with BadMatch.
        let (x0, y0) = (rect[0].max(0), rect[1].max(0));
        let (x1, y1) = ((rect[0] + rect[2]).min(root.width_in_pixels.into()), (rect[1] + rect[3]).min(root.height_in_pixels.into()));
        if x1 - x0 < 2 || y1 - y0 < 2 {
            return Err(tr("Recording area is outside the screen").into());
        }
        let depth = root.root_depth;
        if setup.pixmap_formats.iter().find(|f| f.depth == depth).map(|f| f.bits_per_pixel) != Some(32) {
            return Err(tr("Unsupported X11 pixel depth for recording").into());
        }
        let visual = root.allowed_depths.iter().flat_map(|d| &d.visuals).find(|v| v.visual_id == root.root_visual);
        let (red, blue) = visual.map_or((0, 0), |v| (v.red_mask, v.blue_mask));
        let format = pixel_format(setup.image_byte_order == ImageOrder::LSB_FIRST, depth, red, blue);
        let (root, rect) = (root.root, [x0, y0, x1 - x0, y1 - y0]);
        let shm = Shm::attach(&conn, (rect[2] * rect[3] * 4) as usize);
        let pointer = pointer && conn.xfixes_query_version(4, 0).ok().is_some_and(|c| c.reply().is_ok());
        let min_gap = Duration::from_secs(1) / fps.clamp(1, 60) / 2;
        Ok(Self { conn, root, rect, screen, format, shm, min_gap, last: None, pointer, serial: 0, at: (0., 0.), samples: Vec::new() })
    }

    fn sample(&mut self, t_ns: i64) {
        let Some(c) = self.conn.xfixes_get_cursor_image().ok().and_then(|c| c.reply().ok()) else { return };
        let visible = holds(self.screen, c.x.into(), c.y.into());
        // Off the monitor the last place is held, so the smoothing is not fed a jump.
        if visible {
            self.at = (f64::from(c.x) - f64::from(self.rect[0]), f64::from(c.y) - f64::from(self.rect[1]));
        }
        let bitmap = (c.cursor_serial != self.serial).then(|| sprite(c.width, c.height, &c.cursor_image).map(|s| (s, [c.xhot.into(), c.yhot.into()]))).flatten();
        self.serial = c.cursor_serial;
        // Bounded: a paused recording takes no samples.
        if self.samples.len() < 4096 {
            self.samples.push(PointerSample { t_ns, x: self.at.0, y: self.at.1, visible, shape: c.cursor_serial, bitmap });
        }
    }
}

impl FrameSource for Grab {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        let now = Instant::now();
        if self.last.is_some_and(|t| now < t + self.min_gap) {
            return Ok(false);
        }
        self.last = Some(now);
        let t_ns = now_ns();
        let [x, y, w, h] = self.rect;
        let (x, y, w, h) = (x as i16, y as i16, w as u16, h as u16);
        let failed = |e: String| format!("the X11 screen grab failed: {e}");
        match &self.shm {
            Some(shm) => {
                let cookie = self.conn.shm_get_image(self.root, x, y, w, h, !0, ImageFormat::Z_PIXMAP.into(), shm.seg, 0);
                cookie.map_err(|e| failed(e.to_string()))?.reply().map_err(|e| failed(e.to_string()))?;
                // SAFETY: the segment is `len` bytes, mapped while `self` lives, and the reply says the server is done with it.
                let pixels = unsafe { std::slice::from_raw_parts(shm.addr, shm.len) };
                frame.data.clear();
                frame.data.extend_from_slice(pixels);
            }
            None => {
                let cookie = self.conn.get_image(ImageFormat::Z_PIXMAP, self.root, x, y, w, h, !0);
                frame.data = cookie.map_err(|e| failed(e.to_string()))?.reply().map_err(|e| failed(e.to_string()))?.data;
            }
        }
        (frame.width, frame.height, frame.format) = (w.into(), h.into(), self.format);
        if self.pointer {
            self.sample(t_ns);
        }
        Ok(true)
    }

    fn name(&self) -> &'static str {
        if self.shm.is_some() { "X11 MIT-SHM" } else { "X11 GetImage" }
    }

    fn pointer(&mut self) -> Vec<PointerSample> {
        std::mem::take(&mut self.samples)
    }

    fn pointer_apart(&self) -> bool {
        true
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        if let Some(shm) = &self.shm {
            let _ = self.conn.shm_detach(shm.seg);
            let _ = self.conn.flush();
            // SAFETY: mapped by `Shm::attach` and not used after this.
            unsafe { libc::shmdt(shm.addr.cast()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_pointer_pictures_read_like_the_original() {
        assert_eq!(pixel_format(true, 24, 0xFF0000, 0xFF), PixelFormat::Bgrx);
        assert_eq!(pixel_format(true, 32, 0xFF0000, 0xFF), PixelFormat::Bgra);
        assert_eq!(pixel_format(true, 24, 0xFF, 0xFF0000), PixelFormat::Rgbx);
        assert_eq!(pixel_format(false, 24, 0xFF0000, 0xFF), PixelFormat::Bgrx);
        let s = sprite(1, 1, &[0x80_40_20_10]).unwrap();
        assert_eq!(s.data, [0x40, 0x20, 0x10, 0x80]);
        assert!(sprite(2, 1, &[0]).is_none());
    }

    // A private Xvfb: a frame of its size, the pointer in frame pixels, the monitor list.
    #[test]
    fn grabs_an_xvfb_screen_with_its_pointer() {
        let display = format!(":{}", 100 + std::process::id() % 800);
        let Ok(mut xvfb) = std::process::Command::new("Xvfb").args([display.as_str(), "-screen", "0", "320x240x24", "-nolisten", "tcp", "-noreset"]).stderr(std::process::Stdio::null()).spawn() else {
            eprintln!("no Xvfb, skipped");
            return;
        };
        let started = Instant::now();
        while connect(Some(&display)).is_err() && started.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let result = std::panic::catch_unwind(|| {
            let monitors = monitors(Some(&display)).unwrap();
            assert_eq!(monitors[0].1, [0, 0, 320, 240]);
            let mut grab = Grab::open(Some(&display), [10, 20, 100, 50], [0, 0, 320, 240], true, 30).unwrap();
            let mut frame = Frame::default();
            assert_eq!(grab.name(), "X11 MIT-SHM");
            assert_eq!(grab.latest(&mut frame), Ok(true));
            assert_eq!((frame.width, frame.height, frame.format, frame.data.len()), (100, 50, PixelFormat::Bgrx, 100 * 50 * 4));
            // Asked again at once: nothing newer yet.
            assert_eq!(grab.latest(&mut frame), Ok(false));
            let samples = grab.pointer();
            assert_eq!(samples.len(), 1);
            let (sx, sy) = monitors_pointer(&display);
            assert_eq!((samples[0].x, samples[0].y, samples[0].visible), ((sx - 10) as f64, (sy - 20) as f64, true));
            assert!(samples[0].bitmap.is_some());
            assert!(Grab::open(Some(&display), [400, 0, 100, 100], [0, 0, 320, 240], false, 30).is_err());
        });
        let _ = xvfb.kill();
        let _ = xvfb.wait();
        result.unwrap();
    }

    fn monitors_pointer(display: &str) -> (i32, i32) {
        let (conn, n) = connect(Some(display)).unwrap();
        let p = conn.query_pointer(conn.setup().roots[n].root).unwrap().reply().unwrap();
        (p.root_x.into(), p.root_y.into())
    }
}
