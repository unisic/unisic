//! The trim window's picture: frames of a recording decoded by an ffmpeg child, one at a
//! seek or a paced run of them while playing. No sound.
// shortcut: the preview is silent, the original voices the tracks at their gains; playing
// them needs an audio output (ffmpeg into pw-play) kept in step with these frames.

use crate::{ffmpeg, trim};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// A decoded frame: BGRA, `Player::size` pixels, and the time in the file it shows.
pub struct Frame {
    pub at: f64,
    pub data: Vec<u8>,
}

#[derive(Default)]
struct Shared {
    /// Raised by every seek and play: a worker of an older one stops and its frames are dropped.
    generation: AtomicU64,
    playing: AtomicBool,
    frame: Mutex<Option<Frame>>,
}

pub struct Player {
    path: PathBuf,
    size: (u32, u32),
    rate: f64,
    shared: Arc<Shared>,
}

/// `src` scaled down to fit `max`, never up, with even sides.
fn fit(src: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let f = (f64::from(max.0) / f64::from(src.0.max(1))).min(f64::from(max.1) / f64::from(src.1.max(1))).min(1.);
    let even = |v: u32| (((f64::from(v) * f / 2.).round() as u32) * 2).max(2);
    (even(src.0), even(src.1))
}

impl Player {
    /// `frame_duration` 0 (unknown) plays at 30 fps. Frames come no larger than `max`.
    pub fn new(path: &Path, src: (u32, u32), frame_duration: f64, max: (u32, u32)) -> Self {
        let rate = if frame_duration > 0.0001 { 1. / frame_duration } else { 30. };
        Self { path: path.into(), size: fit(src, max), rate, shared: Arc::default() }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Relaxed)
    }

    /// The newest frame since the last call.
    pub fn take(&self) -> Option<Frame> {
        self.shared.frame.lock().unwrap().take()
    }

    /// Stops playback where it is; the picture stays.
    pub fn pause(&self) {
        self.shared.generation.fetch_add(1, Relaxed);
        self.shared.playing.store(false, Relaxed);
    }

    /// Shows the first frame at or after `t`. Past the last frame the picture stays.
    pub fn seek(&self, t: f64) {
        self.pause();
        self.start(t, None);
    }

    /// Plays from `t` at `speed` times the real pace until the file ends or `pause`.
    pub fn play(&self, t: f64, speed: f64) {
        self.pause();
        self.shared.playing.store(true, Relaxed);
        self.start(t, Some(speed.max(0.05)));
    }

    fn start(&self, t: f64, speed: Option<f64>) {
        let generation = self.shared.generation.load(Relaxed);
        let (shared, path, (w, h), rate) = (self.shared.clone(), self.path.clone(), self.size, self.rate);
        thread::spawn(move || {
            let current = || shared.generation.load(Relaxed) == generation;
            let seek = format!("{:.3}", t.max(0.));
            let input = path.to_string_lossy().into_owned();
            // A GIF cannot be seeked on the input side: -ss there yields the whole file.
            let mut args: Vec<String> = if trim::is_gif(&path) { vec!["-i".into(), input, "-ss".into(), seek] } else { vec!["-ss".into(), seek, "-i".into(), input] };
            // A constant rate, so frame n of the pipe is n / rate past the seek.
            args.extend(["-vf".into(), format!("fps={rate:.6},scale={w}:{h}")]);
            if speed.is_none() {
                args.extend(["-frames:v".into(), "1".into()]);
            }
            args.extend(["-f", "rawvideo", "-pix_fmt", "bgra", "-"].map(String::from));
            let log = std::env::temp_dir().join(format!("unisic-preview-{}-{generation}.log", std::process::id()));
            let Ok((child, mut out)) = ffmpeg::Child::reader(&args, &log) else { return };
            let began = Instant::now();
            let mut n = 0u64;
            loop {
                let mut data = vec![0; w as usize * h as usize * 4];
                if out.read_exact(&mut data).is_err() || !current() {
                    break;
                }
                let offset = n as f64 / rate;
                if let Some(speed) = speed {
                    let due = began + Duration::from_secs_f64(offset / speed);
                    // In short naps, so a pause or a seek is not held up by a slow preview speed.
                    while current() && Instant::now() < due {
                        thread::sleep((due - Instant::now()).min(Duration::from_millis(10)));
                    }
                    if !current() {
                        break;
                    }
                }
                *shared.frame.lock().unwrap() = Some(Frame { at: t + offset, data });
                n += 1;
            }
            drop(child); // killed and reaped here, whatever it was doing
            let _ = std::fs::remove_file(&log);
            if current() {
                shared.playing.store(false, Relaxed);
            }
        });
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.pause();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_fit_the_box_and_stay_even() {
        assert_eq!(fit((1920, 1080), (1280, 720)), (1280, 720));
        assert_eq!(fit((2560, 1440), (1280, 720)), (1280, 720));
        assert_eq!(fit((401, 301), (1280, 720)), (402, 302));
        assert_eq!(fit((1080, 1920), (1280, 720)), (406, 720));
    }

    #[test]
    fn seek_gives_one_frame_and_play_runs_to_the_end() {
        if ffmpeg::find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        let file = std::env::temp_dir().join(format!("unisic-preview-test-{}.mp4", std::process::id()));
        let made = std::process::Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=30:duration=1"])
            .arg(&file)
            .status();
        assert!(made.is_ok_and(|s| s.success()));
        let player = Player::new(&file, (320, 240), 1. / 30., (160, 160));
        assert_eq!(player.size(), (160, 120));
        let wait = |until: &mut dyn FnMut() -> bool| {
            let began = Instant::now();
            while !until() && began.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(5));
            }
        };
        player.seek(0.5);
        wait(&mut || player.shared.frame.lock().unwrap().is_some());
        let frame = player.take().expect("a frame at the seek");
        assert_eq!((frame.at, frame.data.len()), (0.5, 160 * 120 * 4));
        assert!(!player.playing());

        // 0.4 s of file at double speed: about 0.2 s, and the last frame is the file's last.
        let began = Instant::now();
        player.play(0.6, 2.);
        assert!(player.playing());
        let mut last = 0.;
        wait(&mut || {
            last = player.take().map_or(last, |f| f.at);
            !player.playing()
        });
        let took = began.elapsed().as_secs_f64();
        last = player.take().map_or(last, |f| f.at);
        assert!((last - (1. - 1. / 30.)).abs() < 0.05, "last frame at {last}");
        // No tight upper bound: ffmpeg's start is in this time and a loaded machine stretches it.
        assert!(!player.playing() && took >= 0.15, "played for {took} s");

        player.play(0., 0.25);
        thread::sleep(Duration::from_millis(150));
        player.pause();
        assert!(!player.playing());
        let _ = std::fs::remove_file(&file);
    }
}
