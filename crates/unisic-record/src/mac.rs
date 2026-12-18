// macOS frames: ffmpeg's AVFoundation screen input, cut to the area and scaled to its pixel
// size by ffmpeg, read raw from its stdout. A reader thread keeps only the newest frame,
// so a slow encoder never backs the screen grab up.

use crate::source::{Frame, FrameSource, PixelFormat, Target};
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

pub struct Avf {
    child: crate::ffmpeg::Child,
    newest: Arc<Mutex<Option<Vec<u8>>>>,
    size: (u32, u32),
    log: PathBuf,
}

impl Avf {
    pub fn open(target: &Target, cursor: bool, fps: u32) -> Result<Self, String> {
        let (screen, monitor, rect, scale) = area(target)?;
        let index = screen_device(screen)?;
        let size = (((rect[2] as f64) * scale).round().max(2.) as u32, ((rect[3] as f64) * scale).round().max(2.) as u32);
        // The part of the screen as fractions of its size, so the input's own pixel size
        // (points or Retina pixels) never matters.
        let f = |v: i32, of: i32| v as f64 / of.max(1) as f64;
        let crop = format!(
            "crop=w=iw*{:.6}:h=ih*{:.6}:x=iw*{:.6}:y=ih*{:.6},scale={}:{}:flags=bilinear",
            f(rect[2], monitor[2]),
            f(rect[3], monitor[3]),
            f(rect[0] - monitor[0], monitor[2]),
            f(rect[1] - monitor[1], monitor[3]),
            size.0,
            size.1
        );
        let args: Vec<String> = [
            "-f", "avfoundation", "-capture_cursor", if cursor { "1" } else { "0" }, "-framerate", &fps.max(1).to_string(), "-pixel_format", "bgr0",
            "-i", &format!("{index}:none"), "-vf", &crop, "-pix_fmt", "bgra", "-f", "rawvideo", "-",
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        let log = std::env::temp_dir().join(format!("unisic-avf-{}-{index}.log", std::process::id()));
        let (child, mut out) = crate::ffmpeg::Child::reader(&args, &log)?;
        let newest = Arc::new(Mutex::new(None));
        let into = newest.clone();
        let bytes = size.0 as usize * size.1 as usize * 4;
        thread::Builder::new()
            .name("avf-frames".into())
            .spawn(move || {
                let mut buf = vec![0u8; bytes];
                while out.read_exact(&mut buf).is_ok() {
                    let spare = into.lock().unwrap().replace(std::mem::take(&mut buf));
                    buf = spare.unwrap_or_else(|| vec![0u8; bytes]);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Avf { child, newest, size, log })
    }
}

impl FrameSource for Avf {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        let Some(data) = self.newest.lock().unwrap().take() else {
            if let Some(Err(e)) = self.child.poll() {
                return Err(format!("{e}; is Unisic allowed under System Settings > Privacy & Security > Screen Recording?"));
            }
            return Ok(false);
        };
        (frame.width, frame.height, frame.format) = (self.size.0, self.size.1, PixelFormat::Bgra);
        frame.data = data;
        Ok(true)
    }

    fn name(&self) -> &'static str {
        "AVFoundation"
    }
}

impl Drop for Avf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.log);
    }
}

/// The monitor's index among the displays, its rect, the recorded rect and its scale.
fn area(target: &Target) -> Result<(usize, [i32; 4], [i32; 4], f64), String> {
    let layout = unisic_capture::screen_layout();
    let rects: Vec<[i32; 4]> = layout.iter().map(|(_, r, _)| *r).collect();
    let rect = match target {
        Target::Area { rect, .. } => *rect,
        Target::Window { .. } | Target::Picked => unisic_capture::active_window().ok_or("no active window")?,
    };
    let (at, part) = unisic_capture::window_crop(rect, &rects).ok_or("the area is on no screen")?;
    Ok((at, rects[at], part, f64::from(layout[at].2)))
}

/// AVFoundation's device index of "Capture screen `screen`": cameras come first, and the
/// screens follow in the order Core Graphics lists the displays.
fn screen_device(screen: usize) -> Result<usize, String> {
    devices(&listing()?, &format!("Capture screen {screen}")).ok_or_else(|| format!("ffmpeg lists no \"Capture screen {screen}\""))
}

/// The microphones AVFoundation lists, as (name, name): its input takes the name. A
/// loopback device such as BlackHole is how system sound gets recorded on macOS.
pub fn microphones() -> Vec<(String, String)> {
    listing().map(|l| audio_devices(&l)).unwrap_or_default().into_iter().map(|name| (name.clone(), name)).collect()
}

/// What `ffmpeg -f avfoundation -list_devices true` prints, on stderr.
fn listing() -> Result<String, String> {
    let ffmpeg: PathBuf = crate::ffmpeg::find()?;
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-f", "avfoundation", "-list_devices", "true", "-i", ""])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stderr).into_owned())
}

fn audio_devices(listing: &str) -> Vec<String> {
    listing
        .lines()
        .skip_while(|line| !line.ends_with("AVFoundation audio devices:"))
        .skip(1)
        .filter_map(|line| Some(line.split_once("] [")?.1.split_once("] ")?.1.trim().to_owned()))
        .collect()
}

/// `[AVFoundation indev @ 0x...] [3] Capture screen 0` gives 3 for "Capture screen 0".
fn devices(listing: &str, name: &str) -> Option<usize> {
    listing.lines().find_map(|line| {
        let (_, rest) = line.split_once("] [")?;
        let (index, label) = rest.split_once("] ")?;
        (label.trim() == name).then(|| index.parse().ok())?
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_screen_index_follows_the_cameras() {
        let listing = "[AVFoundation indev @ 0x1] AVFoundation video devices:\n[AVFoundation indev @ 0x1] [0] FaceTime HD Camera\n[AVFoundation indev @ 0x1] [1] Capture screen 0\n[AVFoundation indev @ 0x1] [2] Capture screen 1\n[AVFoundation indev @ 0x1] AVFoundation audio devices:\n[AVFoundation indev @ 0x1] [0] MacBook Pro Microphone";
        assert_eq!(super::devices(listing, "Capture screen 1"), Some(2));
        assert_eq!(super::devices(listing, "Capture screen 2"), None);
        assert_eq!(super::audio_devices(listing), ["MacBook Pro Microphone"]);
    }
}
