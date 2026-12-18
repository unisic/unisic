//! The trim window's picture and sound: frames of a recording decoded by an ffmpeg child,
//! one at a seek or a paced run of them while playing, and while playing its tracks at
//! their gains, mixed here and played by pw-play (or paplay), by WASAPI on Windows.

use crate::trim::{self, Region};
use crate::ffmpeg;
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

/// Each audio track's gain, -1 for a muted one, which track is the recording's mix and
/// each track's louder or quieter stretches.
type Gains = (Vec<f64>, Option<usize>, Vec<Vec<Region>>);

#[derive(Default)]
struct Shared {
    /// Raised by every seek and play: a worker of an older one stops and its frames are dropped.
    generation: AtomicU64,
    playing: AtomicBool,
    frame: Mutex<Option<Frame>>,
    gains: Mutex<Gains>,
}

const RATE: usize = 48_000;
/// Output frames mixed at a time; a gain change ramps over one of them.
const CHUNK: usize = 1024;
/// How far behind the written sound the speaker is (pw-play's default latency, the
/// WASAPI buffer on Windows).
const SINK_LATENCY: f64 = 0.1;

/// VideoPreview's _voicedTracks: with a known mix, or once a track is edited, every track
/// but the mix is voiced at its gain; otherwise (None) the file's first track as it is.
fn voiced(gains: &[f64], mix: Option<usize>, regions: &[Vec<Region>]) -> Option<Vec<usize>> {
    let shaped = |i: usize| regions.get(i).is_some_and(|r| !r.is_empty());
    let edited = gains.iter().enumerate().any(|(i, g)| Some(i) != mix && (*g < 0. || (g - 1.).abs() > 0.001 || shaped(i)));
    let tracks: Vec<usize> = (0..gains.len()).filter(|&i| Some(i) != mix).collect();
    (!tracks.is_empty() && (mix.is_some() || edited)).then_some(tracks)
}

/// The voiced tracks' gains at source second `at`; AudioOutput tops at 1, so a boost
/// previews at full volume.
fn gains_of(shared: &Shared, voiced: &Option<Vec<usize>>, at: f64) -> Vec<f32> {
    let (gains, _, regions) = &*shared.gains.lock().unwrap();
    match voiced {
        Some(tracks) => tracks
            .iter()
            .map(|&i| {
                let level = regions.get(i).map_or(1., |r| trim::level_at(r, at));
                (gains.get(i).copied().unwrap_or(1.) * level).clamp(0., 1.) as f32
            })
            .collect(),
        None => vec![1.],
    }
}

/// ffmpeg decoding `tracks` (the first track for none) from `t` at `speed`, each as a
/// stereo pair side by side in one stream of 48 kHz f32 samples.
fn audio_args(path: &Path, t: f64, speed: f64, tracks: &[usize]) -> Vec<String> {
    let tracks = if tracks.is_empty() { &[0][..] } else { tracks };
    let mut graph: Vec<String> = tracks.iter().enumerate().map(|(n, i)| format!("[0:a:{i}]aresample={RATE},aformat=sample_fmts=flt:channel_layouts=stereo[a{n}]")).collect();
    let inputs: String = (0..tracks.len()).map(|n| format!("[a{n}]")).collect();
    let mut chain = if tracks.len() > 1 { format!("{inputs}amerge=inputs={}", tracks.len()) } else { "[a0]anull".into() };
    // atempo takes 0.5 at least: 0.25 is two halvings.
    let mut left = speed;
    while (left - 1.).abs() > 0.001 {
        let step = left.max(0.5);
        chain += &format!(",atempo={step}");
        left /= step;
    }
    graph.push(chain + "[out]");
    let (seek, input) = (format!("{:.3}", t.max(0.)), path.to_string_lossy().into_owned());
    ["-ss", &seek, "-i", &input, "-filter_complex", &graph.join(";"), "-map", "[out]", "-f", "f32le", "-"].map(String::from).to_vec()
}

/// One chunk of `from.len()` stereo pairs mixed down to stereo, each pair's gain moving
/// from `from` to `to` across the chunk so a change fades instead of clicking.
fn mix(input: &[f32], from: &[f32], to: &[f32]) -> Vec<f32> {
    let n = from.len();
    let frames = input.len() / (2 * n);
    let mut out = Vec::with_capacity(frames * 2);
    for (f, frame) in input.chunks_exact(2 * n).enumerate() {
        let k = f as f32 / frames as f32;
        for c in 0..2 {
            let s: f32 = (0..n).map(|i| frame[2 * i + c] * (from[i] + (to[i] - from[i]) * k)).sum();
            out.push(s.clamp(-1., 1.));
        }
    }
    out
}

/// Where the mixed sound goes: pw-play, else PulseAudio's paplay; WASAPI on Windows.
#[cfg(not(windows))]
struct Speaker {
    /// Killed when dropped, so what it still buffers is not heard.
    _child: ffmpeg::Child,
    stdin: std::process::ChildStdin,
}

#[cfg(not(windows))]
impl Speaker {
    fn open(log: &Path) -> Option<Self> {
        let rate = RATE.to_string();
        let pw = ["--raw", "--rate", &rate, "--channels", "2", "--format", "f32", "-"].map(String::from);
        let pa = ["--raw", "--format=float32le", &format!("--rate={rate}"), "--channels=2"].map(String::from);
        let mut child = [("pw-play", &pw[..]), ("paplay", &pa[..])].into_iter().find_map(|(program, args)| ffmpeg::Child::feeder(program, args, log).ok())?;
        let stdin = child.stdin()?;
        Some(Self { _child: child, stdin })
    }

    fn write(&mut self, pcm: &[u8]) -> bool {
        std::io::Write::write_all(&mut self.stdin, pcm).is_ok()
    }
}

#[cfg(windows)]
struct Speaker(crate::win::audio::Speaker);

#[cfg(windows)]
impl Speaker {
    fn open(_: &Path) -> Option<Self> {
        crate::win::audio::Speaker::open(SINK_LATENCY).map(Self)
    }

    fn write(&mut self, pcm: &[u8]) -> bool {
        self.0.write(pcm)
    }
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
        if !trim::is_gif(&self.path) {
            self.voice(t, speed.max(0.05));
        }
    }

    /// The tracks' gains (-1 muted), the mix's index and the tracks' regions. True when the
    /// set of voiced tracks changed, which takes a new `play` to be heard.
    pub fn set_gains(&self, gains: &[f64], mix: Option<usize>, regions: &[Vec<Region>]) -> bool {
        let mut now = self.shared.gains.lock().unwrap();
        let before = voiced(&now.0, now.1, &now.2);
        *now = (gains.to_vec(), mix, regions.to_vec());
        before != voiced(gains, mix, regions)
    }

    fn voice(&self, t: f64, speed: f64) {
        let generation = self.shared.generation.load(Relaxed);
        let (shared, path) = (self.shared.clone(), self.path.clone());
        let tracks = {
            let g = shared.gains.lock().unwrap();
            voiced(&g.0, g.1, &g.2)
        };
        thread::spawn(move || {
            let began = Instant::now();
            let current = || shared.generation.load(Relaxed) == generation;
            let pairs = tracks.as_ref().map_or(1, Vec::len);
            let args = audio_args(&path, t, speed, tracks.as_deref().unwrap_or_default());
            let log = std::env::temp_dir().join(format!("unisic-preview-audio-{}-{generation}.log", std::process::id()));
            let sink_log = log.with_extension("sink.log");
            let Ok((child, mut out)) = ffmpeg::Child::reader(&args, &log) else { return };
            let mut speaker: Option<Speaker> = None;
            let mut skip = 0;
            // A chunk is CHUNK / RATE seconds heard, `speed` times that of the file.
            let (step, mut at) = (CHUNK as f64 / RATE as f64 * speed, t);
            let mut gains = gains_of(&shared, &tracks, at);
            let mut bytes = vec![0; CHUNK * 2 * pairs * 4];
            let mut pcm = Vec::with_capacity(CHUNK * 2 * 4);
            while out.read_exact(&mut bytes).is_ok() && current() {
                let samples: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                at += step;
                let now = gains_of(&shared, &tracks, at);
                let mixed = mix(&samples, &gains, &now);
                gains = now;
                if speaker.is_none() {
                    // As late frames are shown at once, sound that is already due is dropped.
                    skip = ((began.elapsed().as_secs_f64() + SINK_LATENCY) * RATE as f64) as usize * 2;
                    let Some(opened) = Speaker::open(&sink_log) else { break };
                    speaker = Some(opened);
                }
                let dropped = skip.min(mixed.len());
                skip -= dropped;
                pcm.clear();
                pcm.extend(mixed[dropped..].iter().flat_map(|s| s.to_le_bytes()));
                if speaker.as_mut().is_some_and(|speaker| !speaker.write(&pcm)) {
                    break;
                }
            }
            drop(speaker); // the sound stops here, not after what is still buffered
            drop(child);
            let _ = std::fs::remove_file(&log);
            let _ = std::fs::remove_file(&sink_log);
        });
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
    fn the_stems_are_voiced_once_the_mix_is_known_or_a_track_edited() {
        assert_eq!(voiced(&[], None, &[]), None);
        // A foreign file: its first track alone, until an edit.
        assert_eq!(voiced(&[1., 1.], None, &[]), None);
        assert_eq!(voiced(&[1., 0.5], None, &[]), Some(vec![0, 1]));
        assert_eq!(voiced(&[1., -1.], None, &[]), Some(vec![0, 1]));
        // A recording of ours: the stems from the start, the mix muted.
        assert_eq!(voiced(&[1., 1., 1.], Some(0), &[]), Some(vec![1, 2]));
        // Only a mix: nothing to rebuild it from, so it plays itself.
        assert_eq!(voiced(&[1.], Some(0), &[]), None);
        let player = Player::new(Path::new("none.mp4"), (2, 2), 0., (2, 2));
        assert!(!player.set_gains(&[1., 1.], None, &[]));
        assert!(player.set_gains(&[1., 0.2], None, &[]));
        assert!(!player.set_gains(&[1., 0.7], None, &[]));
        assert_eq!(gains_of(&player.shared, &Some(vec![0, 1]), 0.), [1., 0.7]);
        player.set_gains(&[1., -1., 2.], Some(0), &[]);
        assert_eq!(gains_of(&player.shared, &voiced(&[1., -1., 2.], Some(0), &[]), 0.), [0., 1.]);
        // A quieter stretch voices the stems on its own and counts only where it lies.
        let quiet = [vec![], vec![Region { from: 1., to: 2., level: 0.25 }]];
        assert!(player.set_gains(&[1., 1.], None, &quiet));
        assert_eq!(gains_of(&player.shared, &Some(vec![0, 1]), 0.5), [1., 1.]);
        assert_eq!(gains_of(&player.shared, &Some(vec![0, 1]), 1.5), [1., 0.25]);
    }

    #[test]
    fn pairs_mix_to_stereo_and_a_gain_change_ramps() {
        // Two frames of two pairs: (L, R) of the first, then of the second.
        let input = [0.5, 0.25, 0.5, 0.25, 0.5, 0.25, 0.5, 0.25];
        assert_eq!(mix(&input, &[1., 0.], &[1., 0.]), [0.5, 0.25, 0.5, 0.25]);
        assert_eq!(mix(&input, &[1., 1.], &[1., 1.]), [1., 0.5, 1., 0.5]);
        // Halfway through the chunk the second pair is at half its way from 0 to 1.
        assert_eq!(mix(&input, &[0., 0.], &[0., 1.]), [0., 0., 0.25, 0.125]);
        assert_eq!(mix(&[0.9, -0.9, 0.9, -0.9], &[1., 1.], &[1., 1.]), [1., -1.]);
    }

    #[test]
    fn the_tracks_decode_side_by_side_at_the_speed() {
        if ffmpeg::find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        let file = std::env::temp_dir().join(format!("unisic-preview-audio-test-{}.mkv", std::process::id()));
        let made = std::process::Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-f", "lavfi", "-i", "sine=frequency=880:duration=1"])
            .args(["-map", "0", "-map", "1", "-c:a", "pcm_s16le"])
            .arg(&file)
            .status();
        assert!(made.is_ok_and(|s| s.success()));
        let decoded = |t: f64, speed: f64, tracks: &[usize]| {
            let log = file.with_extension("log");
            let (child, mut out) = ffmpeg::Child::reader(&audio_args(&file, t, speed, tracks), &log).unwrap();
            let mut bytes = Vec::new();
            out.read_to_end(&mut bytes).unwrap();
            drop(child);
            let _ = std::fs::remove_file(&log);
            bytes.len() as f64 / 4.
        };
        // Samples per second of file: 48 kHz, two channels per track.
        let per_s = RATE as f64 * 2.;
        for (t, speed, tracks, want) in [(0., 1., &[0, 1][..], 2. * per_s), (0.5, 1., &[1][..], 0.5 * per_s), (0., 1., &[][..], per_s), (0., 2., &[0, 1][..], per_s), (0., 0.25, &[0][..], 4. * per_s)] {
            let got = decoded(t, speed, tracks);
            assert!((got / want - 1.).abs() < 0.05, "{t} s at {speed} of {tracks:?}: {got} samples, {want} expected");
        }
        let _ = std::fs::remove_file(&file);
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
