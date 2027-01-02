use crate::overlay::PointerSample;
#[cfg(target_os = "linux")]
use crate::shrink::fit;
#[cfg(any(target_os = "linux", windows))]
use crate::shrink::Scaled;
use unisic_i18n::tr;

// Where frames come from. A source hands over its newest frame when asked; the recorder
// decides when to ask (the sampler), so a source never paces anything.

/// Four bytes a pixel, in memory order; the names are ffmpeg's pix_fmts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PixelFormat {
    #[default]
    Rgba,
    Bgra,
    /// "rgb0": the fourth byte is filler.
    Rgbx,
    /// "bgr0".
    Bgrx,
}

impl PixelFormat {
    /// The Matroska ColourSpace FourCC ffmpeg's raw decoder maps back to the pix_fmt. BGRA goes
    /// as bgr0: a recording has no alpha, and libx264rgb takes bgr0 as it is but has every
    /// bgra frame converted first, 5.6 ms of CPU each at 1920x1080.
    pub fn fourcc(self) -> [u8; 4] {
        match self {
            PixelFormat::Rgba => *b"RGBA",
            PixelFormat::Rgbx => *b"RGB\0",
            PixelFormat::Bgra | PixelFormat::Bgrx => *b"BGR\0",
        }
    }
}

/// One picture, rows tightly packed. Reused between calls so a source can fill it in place.
#[derive(Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub data: Vec<u8>,
}

pub trait FrameSource {
    /// Puts the newest frame into `frame` and returns true; false when there is none
    /// newer than the one handed over last (the caller holds the old one). An error
    /// means the source is gone for good.
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String>;

    /// For logs and the frame-rate report.
    fn name(&self) -> &'static str;

    /// The pointer's states since the last call, oldest first, in frame pixels. Only a
    /// source opened with `Pointer::Metadata` that can tell has any.
    fn pointer(&mut self) -> Vec<PointerSample> {
        Vec::new()
    }

    /// The frames never hold the pointer, asked for or not: it comes only from `pointer`,
    /// so the recorder draws it whenever it is wanted (a direct grab).
    fn pointer_apart(&self) -> bool {
        false
    }

    /// The app's own windows are left out of the frames (KWin's screencast), so a frame
    /// the app shows around a region has to be painted in: GifRecorder::m_nativeStream.
    fn hides_own_windows(&self) -> bool {
        false
    }
}

/// How the pointer gets into a recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pointer {
    #[default]
    Hidden,
    /// The compositor draws it into the frames.
    Embedded,
    /// The frames come without it and its place and picture beside them, for the
    /// recorder to draw with a halo and ripples. A source that cannot do that embeds it.
    Metadata,
}

impl Pointer {
    /// The wire value, the same for KWin's screencast and the ScreenCast portal.
    #[cfg(target_os = "linux")]
    pub(crate) fn mode(self) -> u32 {
        match self {
            Pointer::Hidden => 1,
            Pointer::Embedded => 2,
            Pointer::Metadata => 4,
        }
    }
}

/// What to record.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// `rect` (x, y, width, height, logical desktop layout) on the monitor whose
    /// logical geometry is `screen` and which shows `scale` pixels per logical one. Over
    /// several monitors (see [`spans`]), `screen` holds them all and `scale` is the largest.
    /// A whole screen is the area that equals its monitor. `name` is that monitor's,
    /// `monitors` the geometry of every one: the portal's answer is checked against them.
    Area { rect: [i32; 4], screen: [i32; 4], scale: f64, name: String, monitors: Vec<[i32; 4]> },
    /// The active window, or the topmost other one when the active one is of process
    /// `skip`; with `of`, the biggest window of those processes (a dev hook); with `at`,
    /// the window with that desktop frame (macOS: the one a click on the overlay picked).
    Window { of: Vec<u32>, skip: Option<u32>, at: Option<[i32; 4]> },
    /// The window the user clicks: KWin's own pick, else the portal's dialog.
    Picked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    /// KWin's screencast, then KWin's stills, then the portal and its dialog.
    #[default]
    Auto,
    KwinCast,
    KwinShot,
    Portal,
}

impl Backend {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "auto" => Backend::Auto,
            "kwin-cast" => Backend::KwinCast,
            "kwin-shot" => Backend::KwinShot,
            "portal" => Backend::Portal,
            _ => return None,
        })
    }
}

/// Whether an area may reach over several screens: Windows, an X server and KWin hand out
/// any rectangle of the desktop, the portal and ScreenCaptureKit one screen a stream. Asks
/// KWin, so it is for another thread.
pub fn spans() -> bool {
    #[cfg(target_os = "linux")]
    return crate::x11::session() || unisic_capture::AreaGrabber::open().is_ok();
    #[cfg(not(target_os = "linux"))]
    cfg!(windows)
}

/// `source`, brought down to `side` pixels unless that is 0.
#[cfg(any(target_os = "linux", windows))]
fn sized(source: impl FrameSource + 'static, side: u32) -> Box<dyn FrameSource> {
    if side == 0 { Box::new(source) } else { Box::new(Scaled::new(source, side)) }
}

/// Opens the first frame source that works for `target`. May block on the portal's dialog.
/// With `side` the frames are made smaller, so their shorter side has that many pixels
/// (on KWin up to a few more); 0 keeps their size.
#[cfg(target_os = "linux")]
pub fn open(target: &Target, backend: Backend, cursor: Pointer, fps: u32, side: u32) -> Result<Box<dyn FrameSource>, String> {
    use crate::{kwin_cast, kwin_window, portal, x11};
    // GifRecorder::start: an X11 session grabs the screen straight from the X server; a
    // window still goes to the portal.
    if let (Target::Area { rect, screen, scale, .. }, Backend::Auto, true) = (target, backend, x11::session()) {
        let px = |r: &[i32; 4]| r.map(|v| (v as f64 * scale).round() as i32);
        return Ok(sized(x11::Grab::open(None, px(rect), px(screen), cursor != Pointer::Hidden, fps)?, side));
    }
    let boxed = |s: crate::pw::Stream| sized(s, side);
    let cast = || match target {
        Target::Area { rect, scale, .. } => {
            // KWin renders the region at any scale, so it is small from the start. It takes the
            // scale in 1/256 and cuts the rest: rounded up, 720p is not 716 lines.
            let px = |v: i32| (f64::from(v) * scale).round() as u32;
            let scale = fit(px(rect[2]), px(rect[3]), side).map_or(*scale, |_| (f64::from(side) / f64::from(rect[2].min(rect[3])) * 256.).ceil() / 256.);
            kwin_cast::open(kwin_cast::What::Region(*rect, scale), cursor, fps).map(|s| Box::new(s) as Box<dyn FrameSource>)
        }
        Target::Window { of, skip, .. } => kwin_cast::open(kwin_cast::What::Window(kwin_window::query(of, *skip)?.uuid), cursor, fps).map(boxed),
        Target::Picked => kwin_cast::open(kwin_cast::What::Picked, cursor, fps).map(boxed),
    };
    let shot = || match target {
        Target::Area { rect, .. } => KwinArea::open(*rect, cursor != Pointer::Hidden).map(|s| sized(s, side)),
        // shortcut: stills of a window's rectangle would show whatever covers it; the screencast follows the window itself.
        Target::Window { .. } | Target::Picked => Err("KWin stills cannot follow a window".to_string()),
    };
    let portal = || match target {
        Target::Area { rect, screen, scale, name, monitors } => {
            // GifRecorder::openPortalSession. shortcut: an area that is a whole monitor counts
            // as a screen recording, a region drawn over all of one too; tell them apart in
            // Target when that matters.
            let region = rect != screen;
            // An area over several screens, and KWin gave nothing: no dialog could share it.
            if !monitors.is_empty() && !monitors.contains(screen) {
                return Err(tr("Selected recording region is outside the chosen screen stream").into());
            }
            let token = if region && !name.is_empty() { format!("record/portalRestoreTokenMonitor@{name}") } else { "record/portalRestoreTokenMonitor".into() };
            // With several monitors the share dialog is the screen picker: a token would skip it
            // and replay whatever was shared, the whole desktop too.
            let (mut stream, placed) = portal::open(false, cursor, fps, Some(&token), region || monitors.len() <= 1)?;
            // The wrong-monitor guard, with one round that shows the dialog again.
            if region && !portal::stream_matches(placed, *screen, *scale, monitors) {
                drop(stream);
                portal::forget(&token);
                let placed;
                (stream, placed) = portal::open(false, cursor, fps, Some(&token), false)?;
                if !portal::stream_matches(placed, *screen, *scale, monitors) {
                    portal::forget(&token);
                    return Err(unisic_i18n::arg(tr("The shared screen doesn't match the one the region was selected on - pick \"%1\" in the sharing dialog"), &[name]));
                }
            }
            // The portal shares the whole monitor the user picked; the region is cut out of it.
            let px = |v: i32| (v as f64 * scale).round() as u32;
            // Edges scaled, not the size: at 1.5x an x and a width rounded up apart overran
            // a region that ends at the screen's edge by a pixel, and the recording failed.
            let (x, y) = (rect[0] - screen[0], rect[1] - screen[1]);
            let crop = [px(x), px(y), px(x + rect[2]) - px(x), px(y + rect[3]) - px(y)];
            Ok(if rect == screen { boxed(stream) } else { sized(Cropped { inner: stream, crop, whole: Frame::default() }, side) })
        }
        // A window the app named (a game's) is not the user's pick: it keeps no token.
        Target::Window { of, .. } => portal::open(true, cursor, fps, of.is_empty().then_some("record/portalRestoreTokenWindow"), true).map(|(s, _)| boxed(s)),
        Target::Picked => portal::open(true, cursor, fps, Some("record/portalRestoreTokenWindow"), true).map(|(s, _)| boxed(s)),
    };
    match backend {
        Backend::KwinCast => cast(),
        Backend::KwinShot => shot(),
        Backend::Portal => portal(),
        Backend::Auto => auto(cast, shot, portal),
    }
}

/// KWin's screencast, then its stills, then the portal. A KWin pick the user cancelled
/// ends there: the portal would only ask again with its own picker. The error is the
/// portal's, the others go to the log.
#[cfg(target_os = "linux")]
fn auto<T>(cast: impl FnOnce() -> Result<T, String>, shot: impl FnOnce() -> Result<T, String>, portal: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    cast().or_else(|a| {
        if a == crate::kwin_window::NOT_PICKED {
            return Err(tr(crate::kwin_window::NOT_PICKED).into());
        }
        shot().or_else(|b| portal().inspect_err(|_| eprintln!("unisic-record: no KWin source: {a}; {b}")))
    })
}

/// Windows records a region or a monitor as an area of the desktop, and a window as its own
/// picture through Windows.Graphics.Capture, like a window stream on Linux. Where that API
/// is missing (before 1903) or refuses the window, the window's place on the desktop is
/// recorded as before (AppContext::startVideoWindowArea), with whatever covers it.
#[cfg(windows)]
pub fn open(target: &Target, _: Backend, cursor: Pointer, fps: u32, side: u32) -> Result<Box<dyn FrameSource>, String> {
    let (window, rect) = match target {
        Target::Area { rect, screen, scale, .. } => (None, crate::win::physical(*rect, *screen, *scale)),
        Target::Window { of, .. } => unisic_capture::window_target(of).map(|(w, r)| (Some(w), r))?,
        Target::Picked => unisic_capture::window_target(&[]).map(|(w, r)| (Some(w), r))?,
    };
    // The cursor highlight needs the pointer sampled apart from the picture, which only the
    // desktop source does; with it the window's place is recorded.
    if let Some(window) = window.filter(|_| cursor != Pointer::Metadata) {
        match crate::win::wgc::Wgc::open(window, cursor != Pointer::Hidden, fps, side) {
            // What the card could not shrink, the wrapper does; a small frame passes it untouched.
            Ok(source) => return Ok(sized(source, side)),
            Err(e) => eprintln!("unisic-record: no window capture, recording the window's place instead: {e}"),
        }
    }
    Ok(Box::new(crate::win::grab::Grab::open(rect, cursor != Pointer::Hidden, fps, side)?))
}

/// macOS records the area, or a window by itself, through ScreenCaptureKit, which draws
/// the pointer itself and leaves Unisic's own windows out.
#[cfg(target_os = "macos")]
pub fn open(target: &Target, _: Backend, cursor: Pointer, fps: u32, side: u32) -> Result<Box<dyn FrameSource>, String> {
    Ok(Box::new(crate::mac::Sck::open(target, cursor != Pointer::Hidden, fps, side)?))
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub fn open(_: &Target, _: Backend, _: Pointer, _: u32, _: u32) -> Result<Box<dyn FrameSource>, String> {
    Err(tr("screen recording is not supported on this system yet").into())
}

/// Cuts `crop` (x, y, width, height in pixels) out of every frame of `inner`.
pub struct Cropped<S> {
    inner: S,
    crop: [u32; 4],
    whole: Frame,
}

impl<S: FrameSource> FrameSource for Cropped<S> {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        if !self.inner.latest(&mut self.whole)? {
            return Ok(false);
        }
        let [x, y, w, h] = self.crop;
        let whole = &self.whole;
        if x + w > whole.width || y + h > whole.height || w == 0 || h == 0 {
            eprintln!("unisic-record: the region does not fit the shared screen ({}x{})", whole.width, whole.height);
            return Err(tr("Selected recording region is outside the chosen screen stream").into());
        }
        (frame.width, frame.height, frame.format) = (w, h, whole.format);
        frame.data.clear();
        for row in y..y + h {
            let at = ((row * whole.width + x) * 4) as usize;
            frame.data.extend_from_slice(&whole.data[at..at + w as usize * 4]);
        }
        Ok(true)
    }

    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn pointer(&mut self) -> Vec<PointerSample> {
        let mut samples = self.inner.pointer();
        for s in &mut samples {
            (s.x, s.y) = (s.x - self.crop[0] as f64, s.y - self.crop[1] as f64);
        }
        samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct One(Frame);

    impl FrameSource for One {
        fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
            (frame.width, frame.height, frame.format) = (self.0.width, self.0.height, self.0.format);
            frame.data.clone_from(&self.0.data);
            Ok(true)
        }

        fn name(&self) -> &'static str {
            "one"
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_cancelled_kwin_pick_opens_no_portal() {
        let fail = |e: &'static str| move || Err::<u8, String>(e.into());
        let never = || -> Result<u8, String> { panic!("the portal after a cancelled pick") };
        assert_eq!(auto(fail(crate::kwin_window::NOT_PICKED), fail("no stills"), never), Err(crate::kwin_window::NOT_PICKED.into()));
        assert_eq!(auto(fail("no screencast"), fail("no stills"), || Ok(3)), Ok(3));
        assert_eq!(auto(fail("a"), fail("b"), fail("c")), Err("c".into()));
        assert_eq!(auto(|| Ok(1), never, never), Ok(1));
    }

    #[test]
    fn crop_takes_the_rows_and_refuses_what_does_not_fit() {
        // 3x2, the pixel's first byte is 10 * row + column.
        let whole = || One(Frame { width: 3, height: 2, format: PixelFormat::Bgrx, data: (0..6u8).flat_map(|i| [10 * (i / 3) + i % 3, 0, 0, 0]).collect() });
        let mut out = Frame::default();
        let mut crop = Cropped { inner: whole(), crop: [1, 1, 2, 1], whole: Frame::default() };
        assert_eq!(crop.latest(&mut out), Ok(true));
        assert_eq!((out.width, out.height, out.data.as_slice()), (2, 1, &[11, 0, 0, 0, 12, 0, 0, 0][..]));
        assert!(Cropped { inner: whole(), crop: [2, 0, 2, 1], whole: Frame::default() }.latest(&mut out).is_err());
    }
}

/// Repeated KWin ScreenShot2 area captures on one D-Bus connection, the path the
/// scrolling capture already uses. Every call is a fresh still, so the rate is however
/// fast KWin answers. KWin only; no dialog.
pub struct KwinArea {
    grabber: unisic_capture::AreaGrabber,
    rect: [i32; 4],
    cursor: bool,
}

impl KwinArea {
    /// `rect` is x, y, width, height in the desktop's logical layout.
    pub fn open(rect: [i32; 4], cursor: bool) -> Result<Self, String> {
        let grabber = unisic_capture::AreaGrabber::open().map_err(|e| e.replace("scrolling capture", "this frame source"))?;
        Ok(Self { grabber, rect, cursor })
    }
}

impl FrameSource for KwinArea {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        let image = if self.cursor { self.grabber.grab_with_cursor(self.rect) } else { self.grabber.grab(self.rect) }?;
        (frame.width, frame.height, frame.format) = (image.width(), image.height(), PixelFormat::Rgba);
        frame.data = image.into_raw();
        Ok(true)
    }

    fn name(&self) -> &'static str {
        "KWin ScreenShot2 area"
    }

    /// AreaGrabber asks KWin to hide the caller's windows.
    fn hides_own_windows(&self) -> bool {
        true
    }
}
