// Screenshots after unisic/src/capture. Each platform module tries its backends in
// the original's order. Everything here blocks; call it off the UI thread.

#[cfg(any(target_os = "linux", windows))]
mod pixels;
pub mod stitch;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "linux")]
pub use linux::{run_script as run_kwin_script, x11_work_area};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "macos")]
pub use macos::{screen_access, windows};

use std::{
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub use image;

/// The name the desktop shows our windows under: window app id, .desktop file and icon.
/// A debug build has its own, gray icon, so it is told apart from a release beside it.
pub const DESKTOP_ID: &str = if cfg!(debug_assertions) { "app.unisic.UnisicDev" } else { "app.unisic.Unisic" };
/// What menus and login settings call the app.
pub const DISPLAY_NAME: &str = if cfg!(debug_assertions) { "Unisic (dev)" } else { "Unisic" };
/// `DESKTOP_ID` of the builds up to 0.9.0-beta, whose entries and shortcuts this app takes over.
pub const BETA_ID: &str = if cfg!(debug_assertions) { "app.unisic.UnisicGpuiDev" } else { "app.unisic.UnisicGpui" };
pub use platform::ensure_desktop_file;

/// Straight-alpha RGBA, rows tightly packed.
pub type Image = image::RgbaImage;

/// One monitor's picture with where it sits on the desktop.
pub struct Monitor {
    /// Connector name, e.g. "DP-1" (the GDI device name on Windows); empty when unknown.
    pub name: String,
    /// x, y, width, height in the desktop's logical layout; physical pixels on Windows,
    /// which has no single logical space.
    pub geometry: [i32; 4],
    pub image: Image,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Every monitor at once.
    FullScreen,
    /// The focused window, frame included; when that is ours and `Show::own` is off, the
    /// topmost other one.
    ActiveWindow,
    /// One monitor by its connector name, e.g. "DP-1"; on Windows its GDI device
    /// name, e.g. "\\.\DISPLAY1".
    Screen(String),
    /// The monitor under the pointer. Only KWin and Windows know where the pointer is;
    /// the other backends take the first monitor, as the original takes the primary one.
    ActiveScreen,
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

impl CaptureError {
    /// The user closed the portal's dialog, which ends the chain.
    pub fn cancelled(&self) -> bool {
        self.tried.last().is_some_and(|(_, why)| why == "cancelled")
    }
}

pub fn capture(target: Target) -> Result<Image, CaptureError> {
    capture_with(target, Show::default())
}

/// What a shot shows besides the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Show {
    /// The pointer, where the backend can draw it: KWin, GNOME Shell and wlr-screencopy.
    /// The portal and Windows' GDI leave it out either way.
    pub cursor: bool,
    /// Our own windows. Only KWin leaves them out by itself, and does so without this;
    /// every other backend takes what is on the screen. For `Target::ActiveWindow` it says
    /// whether ours may be the one taken.
    pub own: bool,
}

pub fn capture_with(target: Target, show: Show) -> Result<Image, CaptureError> {
    platform::capture(&target, show)
}

/// Has KWin put our window titled `caption` back where it was each time it is hidden and
/// shown again or closed and reopened, for as long as we run: a Wayland window cannot
/// place itself, and KWin places one that comes back as a new one. Does nothing without
/// KWin. Blocks for a few D-Bus calls.
pub fn keep_window_place(caption: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return linux::keep_place(caption);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = caption;
        Ok(())
    }
}

/// The backend a full-screen capture tries first, by name, and whether it draws the
/// pointer in when asked (App.screenshotBackend, App.capScreenshotCursor). Blocks for
/// a few D-Bus calls.
pub fn next_backend() -> (String, bool) {
    platform::next_backend()
}

/// Keeps our windows titled `caption` over the others, or lets them go again. Blocks
/// for a moment. Err where nothing can be asked (anything but KWin so far).
pub fn keep_window_above(caption: &str, on: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return linux::keep_above(caption, on);
    #[cfg(not(target_os = "linux"))]
    Err(format!("{caption}: no way to keep a window above here (asked for {on})"))
}

/// The active window's frame, x, y, width and height in the desktop pixels
/// `capture_monitors` reports a monitor's geometry in. KWin (a KWin script, blocks for
/// up to two seconds), Windows and macOS can say; None anywhere else. Without `own`,
/// Windows and macOS give the topmost other window when that is ours.
pub fn active_window(own: bool) -> Option<[i32; 4]> {
    #[cfg(windows)]
    return windows::active_window(own);
    #[cfg(target_os = "macos")]
    return macos::active_window(own);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = own;
        #[cfg(target_os = "linux")]
        return linux::active_window();
        #[cfg(not(target_os = "linux"))]
        None
    }
}

/// Visible top-level windows' frames (`[x, y, width, height]` in the desktop pixels
/// `capture_monitors` reports monitor geometry in), front-most first, excluding our own
/// windows. Empty where the desktop does not expose window geometry (e.g. GNOME Wayland).
pub fn visible_windows() -> Vec<[i32; 4]> {
    visible_regions(false)
}

/// Whether inner window controls can be queried on this system: always on Windows
/// (`EnumChildWindows`), on Linux when AT-SPI2 accessibility is enabled, and not yet on macOS.
pub fn controls_available() -> bool {
    #[cfg(windows)]
    return true;
    #[cfg(target_os = "linux")]
    return linux::controls_available();
    #[cfg(not(any(windows, target_os = "linux")))]
    false
}

/// Visible top-level windows — and with `controls`, inner UI panels/controls inside them —
/// ordered front-to-back with each window's innermost controls right before that window.
/// macOS currently returns top-level windows only (no Accessibility prompt).
pub fn visible_regions(controls: bool) -> Vec<[i32; 4]> {
    #[cfg(windows)]
    return windows::visible_regions(controls);
    #[cfg(target_os = "macos")]
    {
        let _ = controls;
        return macos::windows();
    }
    #[cfg(target_os = "linux")]
    return linux::visible_regions(controls);
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = controls;
        Vec::new()
    }
}

/// Merges inner `controls` into Z-ordered `windows` (front-most first): each control is
/// assigned to the topmost window containing its center, clipped to that window, sorted
/// smallest-area first, and placed right before its owning window so hit-testing picks
/// the deepest control without ever leaking through to windows behind it.
pub(crate) fn merge_controls(windows: &[[i32; 4]], controls: Vec<[i32; 4]>) -> Vec<[i32; 4]> {
    let area = |r: &[i32; 4]| i64::from(r[2].max(0)) * i64::from(r[3].max(0));
    let clip = |c: [i32; 4], w: [i32; 4]| -> Option<[i32; 4]> {
        let (x0, y0) = (c[0].max(w[0]), c[1].max(w[1]));
        let (x1, y1) = ((c[0] + c[2]).min(w[0] + w[2]), (c[1] + c[3]).min(w[1] + w[3]));
        let (rw, rh) = (x1 - x0, y1 - y0);
        // Skip tiny fragments and rects nearly identical to the whole window.
        let same = (rw - w[2]).abs() <= 6 && (rh - w[3]).abs() <= 6;
        (rw >= 16 && rh >= 16 && !same).then_some([x0, y0, rw, rh])
    };
    if windows.is_empty() {
        let mut out: Vec<[i32; 4]> = controls.into_iter().filter(|r| r[2] >= 16 && r[3] >= 16).collect();
        out.sort_by_key(|r| area(r));
        out.dedup();
        return out;
    }
    let mut buckets: Vec<Vec<[i32; 4]>> = vec![Vec::new(); windows.len()];
    for c in controls {
        if c[2] < 16 || c[3] < 16 {
            continue;
        }
        let (cx, cy) = (c[0] + c[2] / 2, c[1] + c[3] / 2);
        if let Some((i, &w)) = windows.iter().enumerate().find(|(_, w)| cx >= w[0] && cx < w[0] + w[2] && cy >= w[1] && cy < w[1] + w[3])
            && let Some(clipped) = clip(c, w)
            && !buckets[i].contains(&clipped)
        {
            buckets[i].push(clipped);
        }
    }
    let mut out = Vec::with_capacity(windows.len() + buckets.iter().map(Vec::len).sum::<usize>());
    for (w, mut own) in windows.iter().copied().zip(buckets) {
        own.sort_by_key(|r| area(r));
        out.extend(own);
        out.push(w);
    }
    out
}

/// The window in front when a capture begins, for %window% and %process% in its file name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Focused {
    pub title: String,
    /// The program's executable without its path and extension, as `firefox`.
    pub process: String,
}

/// The window in front now and its program; one of ours counts only with `own`. KWin (a KWin
/// script, blocks for up to two seconds), an X11 session and Windows can say; None
/// anywhere else (GNOME and wlroots on Wayland keep it to themselves).
pub fn focused_app(own: bool) -> Option<Focused> {
    #[cfg(target_os = "linux")]
    return linux::focused_app(own);
    #[cfg(windows)]
    return windows::focused_app(own);
    #[cfg(target_os = "macos")]
    return macos::focused_app(own);
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = own;
        None
    }
}

/// AppContext's windowCrop: the part of a window's rect on the monitor showing most of it
/// (its centre may be off screen), with that monitor's index. None when it is on no
/// monitor or under 2 px either way: nothing to record.
pub fn window_crop(window: [i32; 4], monitors: &[[i32; 4]]) -> Option<(usize, [i32; 4])> {
    let shared = |m: &[i32; 4]| {
        let (x0, y0) = (window[0].max(m[0]), window[1].max(m[1]));
        let (x1, y1) = ((window[0] + window[2]).min(m[0] + m[2]), (window[1] + window[3]).min(m[1] + m[3]));
        (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
    };
    let area = |r: &[i32; 4]| i64::from(r[2]) * i64::from(r[3]);
    // The first of equals, as the original's strict "greater than".
    let (at, part) = monitors.iter().enumerate().filter_map(|(i, m)| Some((i, shared(m)?))).min_by_key(|(_, part)| -area(part))?;
    (part[2] >= 2 && part[3] >= 2).then_some((at, part))
}

/// The area a window recording takes on Windows: the biggest window of the processes
/// `of`, or with none the window the active-window screenshot aims at, as the monitor's
/// name and rect and the window's part of it, in physical pixels.
#[cfg(windows)]
pub fn window_area(of: &[u32]) -> Result<(String, [i32; 4], [i32; 4]), String> {
    windows::window_area(of).map(|(_, name, monitor, part)| (name, monitor, part))
}

/// The window `window_area` picks, as its HWND (for Windows.Graphics.Capture) and its part
/// of the monitor (for the desktop grab that stands in where that API is missing).
#[cfg(windows)]
pub fn window_target(of: &[u32]) -> Result<(usize, [i32; 4]), String> {
    windows::window_area(of).map(|(window, _, _, part)| (window as usize, part))
}

/// Name and logical size of each connected screen, for a menu of them. Empty where
/// the session cannot say (X11). Blocks for a Wayland round trip.
pub fn screens() -> Vec<(String, u32, u32)> {
    #[cfg(target_os = "linux")]
    return linux::screens();
    #[cfg(windows)]
    return windows::screen_layout().into_iter().map(|(name, [.., w, h], _)| (name, w as u32, h as u32)).collect();
    #[cfg(target_os = "macos")]
    return macos::screen_layout().into_iter().map(|(name, [.., w, h], _)| (name, w as u32, h as u32)).collect();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    Vec::new()
}

/// Every monitor as `pointer_screen` gives one, in the compositor's order. Empty where no
/// Wayland compositor lists its outputs. Blocks for a Wayland round trip.
pub fn screen_layout() -> Vec<(String, [i32; 4], f32)> {
    #[cfg(target_os = "linux")]
    return linux::screen_layout();
    #[cfg(windows)]
    return windows::screen_layout();
    #[cfg(target_os = "macos")]
    return macos::screen_layout();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    Vec::new()
}

/// The desktop's primary monitor, as `pointer_screen` gives one. Wayland names none: the
/// compositor tells its X server which it is, and without one the first monitor stands in.
pub fn primary_screen() -> Option<(String, [i32; 4], f32)> {
    #[cfg(target_os = "linux")]
    return linux::primary_screen();
    // Windows puts the primary monitor's corner at the desktop's origin.
    #[cfg(windows)]
    return windows::screen_layout().into_iter().find(|(_, [x, y, ..], _)| (*x, *y) == (0, 0));
    // Core Graphics lists the main display first.
    #[cfg(target_os = "macos")]
    return macos::screen_layout().into_iter().next();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    None
}

/// The monitor under the pointer: its connector name, logical [x, y, width, height] and
/// device pixels per logical pixel. KWin and an X11 server say which (on X11 in gpui's
/// logical pixels); another Wayland compositor gives its first, as `Target::ActiveScreen`
/// takes it; Windows in gpui's logical pixels, each monitor over its own scale. None where
/// neither lists its monitors.
pub fn pointer_screen() -> Option<(String, [i32; 4], f32)> {
    #[cfg(target_os = "linux")]
    return linux::pointer_screen();
    #[cfg(windows)]
    return windows::pointer_screen();
    #[cfg(target_os = "macos")]
    return macos::pointer_screen();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    None
}

/// Every monitor at once, each in its own image at its native resolution where the
/// backend allows. Never asks through a dialog.
pub fn capture_monitors(show: Show) -> Result<Vec<Monitor>, CaptureError> {
    platform::capture_monitors(show)
}

/// Stills of one rectangle of the desktop taken one after another, the frames of a
/// scrolling capture. Blocking, like everything here.
pub struct AreaGrabber(platform::Area);

impl AreaGrabber {
    /// Fails where no backend can take stills fast and silently enough.
    pub fn open() -> Result<Self, String> {
        platform::Area::open().map(Self)
    }

    /// `rect` is x, y, width, height in the desktop's logical layout; the image comes at
    /// the native resolution.
    pub fn grab(&self, rect: [i32; 4]) -> Result<Image, String> {
        self.0.grab(rect)
    }

    /// The same with the pointer drawn in, for a recording's frames.
    pub fn grab_with_cursor(&self, rect: [i32; 4]) -> Result<Image, String> {
        self.0.grab_with_cursor(rect)
    }
}

/// ~/Pictures/Unisic, as the original app; UNISIC_PICTURES when set, for dev runs.
pub fn default_folder() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("UNISIC_PICTURES") {
        return Some(dir.into());
    }
    dirs::picture_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Pictures")))
        .map(|pictures| pictures.join("Unisic"))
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
    fn a_window_is_cropped_to_the_monitor_showing_most_of_it() {
        let monitors = [[0, 0, 1920, 1080], [1920, 0, 2560, 1440]];
        assert_eq!(window_crop([100, 100, 800, 600], &monitors), Some((0, [100, 100, 800, 600])));
        // Mostly on the second monitor: only that part is recorded.
        assert_eq!(window_crop([1800, -20, 1000, 500], &monitors), Some((1, [1920, 0, 880, 480])));
        // Half on each: the first one listed.
        assert_eq!(window_crop([1820, 0, 200, 100], &monitors), Some((0, [1820, 0, 100, 100])));
        assert_eq!(window_crop([-32000, -32000, 160, 28], &monitors), None);
        assert_eq!(window_crop([1919, 0, 1, 500], &monitors[..1]), None);
        assert_eq!(window_crop([0, 0, 10, 10], &[]), None);
    }

    #[test]
    fn file_stem_follows_the_default_template() {
        let now = jiff::civil::date(2025, 6, 2).at(8, 5, 9, 0);
        assert_eq!(file_stem(now), "Unisic_2025-06-02_08-05-09");
    }

    #[test]
    fn merge_controls_places_innermost_controls_before_their_owning_window() {
        let front = [100, 100, 400, 300];
        let back = [0, 0, 800, 600];
        let controls = vec![
            [110, 110, 380, 50], // toolbar in front
            [120, 120, 40, 30],  // button in front (smaller -> should come first)
            [100, 100, 398, 298], // nearly identical to front -> skipped
            [10, 10, 200, 100],  // panel in back (outside front)
            [10, 10, 10, 10],    // tiny -> skipped
        ];
        assert_eq!(
            merge_controls(&[front, back], controls),
            vec![[120, 120, 40, 30], [110, 110, 380, 50], front, [10, 10, 200, 100], back]
        );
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
