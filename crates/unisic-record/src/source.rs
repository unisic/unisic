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
    /// The Matroska ColourSpace FourCC ffmpeg's raw decoder maps back to the pix_fmt.
    pub fn fourcc(self) -> [u8; 4] {
        match self {
            PixelFormat::Rgba => *b"RGBA",
            PixelFormat::Bgra => *b"BGRA",
            PixelFormat::Rgbx => *b"RGB\0",
            PixelFormat::Bgrx => *b"BGR\0",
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
}
