// Screenshots after unisic/src/capture: KWin ScreenShot2 first, the portal after it.
// Everything here blocks; call it off the UI thread.

mod kwin;
mod portal;

use std::{
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

pub use kwin::ensure_desktop_file;

/// Straight-alpha RGBA, rows tightly packed.
pub type Image = image::RgbaImage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Every monitor at once.
    FullScreen,
    /// The focused window, frame included.
    ActiveWindow,
    /// One monitor by its connector name, e.g. "DP-1".
    Screen(String),
}

/// Each backend that was tried, in order, with why it failed.
#[derive(Debug)]
pub struct CaptureError {
    pub tried: Vec<(&'static str, String)>,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("screenshot failed")?;
        for (backend, why) in &self.tried {
            write!(f, "; {backend}: {why}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CaptureError {}

type Backend = fn(&zbus::blocking::Connection, &Target) -> Result<Image, String>;

const BACKENDS: [(&str, Backend); 2] =
    [("KWin ScreenShot2", kwin::capture), ("xdg-desktop-portal Screenshot", portal::capture)];

pub fn capture(target: Target) -> Result<Image, CaptureError> {
    let bus = zbus::blocking::connection::Builder::session()
        .map(|b| b.method_timeout(Duration::from_secs(30)))
        .and_then(|b| b.build())
        .map_err(|e| CaptureError { tried: vec![("D-Bus session bus", e.to_string())] })?;
    let mut tried = Vec::new();
    for (name, backend) in BACKENDS {
        match backend(&bus, &target) {
            Ok(image) => return Ok(image),
            Err(why) => tried.push((name, why)),
        }
    }
    Err(CaptureError { tried })
}

/// ~/Pictures/Unisic-gpui, apart from the C++ app's ~/Pictures/Unisic.
pub fn default_folder() -> Option<PathBuf> {
    dirs::picture_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Pictures")))
        .map(|pictures| pictures.join("Unisic-gpui"))
}

/// Writes `image` as PNG to `path`, replacing what is there.
pub fn save_png(image: &Image, path: &Path) -> io::Result<()> {
    let png = encode_png(image)?;
    write_or_remove(fs::File::create(path)?, path, &png)
}

/// Saves `image` as PNG in `dir` under the default name, with -1, -2... on a clash.
pub fn save_new(image: &Image, dir: &Path) -> io::Result<PathBuf> {
    let png = encode_png(image)?;
    fs::create_dir_all(dir)?;
    let stem = file_stem(jiff::Zoned::now().datetime());
    let mut n = 0;
    loop {
        let path = dir.join(if n == 0 { format!("{stem}.png") } else { format!("{stem}-{n}.png") });
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return write_or_remove(file, &path, &png).map(|()| path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

fn encode_png(image: &Image) -> io::Result<Vec<u8>> {
    let mut png = Vec::new();
    image.write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(io::Error::other)?;
    Ok(png)
}

// A short write on a full disk must not leave a cut-off PNG that looks saved.
fn write_or_remove(mut file: fs::File, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let written = file.write_all(bytes);
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}

/// The C++ default template, Unisic_%date%_%time%.
fn file_stem(now: jiff::civil::DateTime) -> String {
    now.strftime("Unisic_%Y-%m-%d_%H-%M-%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_stem_follows_the_default_template() {
        let now = jiff::civil::date(2025, 6, 2).at(8, 5, 9, 0);
        assert_eq!(file_stem(now), "Unisic_2025-06-02_08-05-09");
    }

    #[test]
    fn save_new_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("unisic-capture-test-{}", std::process::id()));
        let image = Image::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        let a = save_new(&image, &dir).unwrap();
        let b = save_new(&image, &dir).unwrap();
        let back = image::open(&b).unwrap().to_rgba8();
        fs::remove_dir_all(&dir).unwrap();
        assert_ne!(a, b);
        assert_eq!(back, image);
    }
}
