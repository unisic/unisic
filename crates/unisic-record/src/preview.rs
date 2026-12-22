//! The trim window's picture and sound: frames of a recording decoded by an ffmpeg child,
//! one at a seek or a paced run of them while playing, and while playing its tracks at
//! their gains, mixed here and played by pw-play (or paplay), by WASAPI on Windows.

use crate::trim::{self, Fades, Look, Region};
use crate::ffmpeg;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// A decoded frame: BGRA, its size in px and the time in the file it shows.
pub struct Frame {
    pub at: f64,
    pub size: (u32, u32),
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
    fades: Mutex<Fades>,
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

/// The voiced tracks' gains at source second `at`, faded; AudioOutput tops at 1, so a boost
/// previews at full volume.
fn gains_of(shared: &Shared, voiced: &Option<Vec<usize>>, at: f64) -> Vec<f32> {
    let fade = shared.fades.lock().unwrap().level(at);
    let (gains, _, regions) = &*shared.gains.lock().unwrap();
    match voiced {
        Some(tracks) => tracks
            .iter()
            .map(|&i| {
                let level = regions.get(i).map_or(1., |r| trim::level_at(r, at));
                (gains.get(i).copied().unwrap_or(1.) * level * fade).clamp(0., 1.) as f32
            })
            .collect(),
        None => vec![fade as f32],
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
    /// The frames' size before any turn.
    size: (u32, u32),
    /// Turns and colors the frames from the next seek or play on.
    pub look: Look,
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
        Self { path: path.into(), size: fit(src, max), look: Look::default(), rate, shared: Arc::default() }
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

    /// Heard at once. The picture is whole: whoever shows it fades it.
    pub fn set_fades(&self, fades: Fades) {
        *self.shared.fades.lock().unwrap() = fades;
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
        // Scaled before the turn and the colors, which then have fewer pixels to go through.
        let (size, mut filter) = (self.look.size(self.size), format!("fps={rate:.6},scale={w}:{h}"));
        if self.look != Look::default() {
            filter += &format!(",{}", self.look.around(""));
        }
        thread::spawn(move || {
            let current = || shared.generation.load(Relaxed) == generation;
            let seek = format!("{:.3}", t.max(0.));
            let input = path.to_string_lossy().into_owned();
            // A GIF cannot be seeked on the input side: -ss there yields the whole file.
            let mut args: Vec<String> = if trim::is_gif(&path) { vec!["-i".into(), input, "-ss".into(), seek] } else { vec!["-ss".into(), seek, "-i".into(), input] };
            // A constant rate, so frame n of the pipe is n / rate past the seek.
            args.extend(["-vf".into(), filter]);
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
                *shared.frame.lock().unwrap() = Some(Frame { at: t + offset, size, data });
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
        player.set_fades(Fades::new(&[(0., 4.)], (3., 0.), 1.));
        assert_eq!(gains_of(&player.shared, &Some(vec![0, 1]), 1.5), [0.5, 0.125]);
        assert_eq!(gains_of(&player.shared, &None, 1.5), [0.5]);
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
        let wait = |until: &mut dyn FnMut() -> bool| {
            let began = Instant::now();
            while !until() && began.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(5));
            }
        };
        player.seek(0.5);
        wait(&mut || player.shared.frame.lock().unwrap().is_some());
        let frame = player.take().expect("a frame at the seek");
        assert_eq!((frame.at, frame.size, frame.data.len()), (0.5, (160, 120), 160 * 120 * 4));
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

    /// The preview's picture at `t`: its size and its pixels as BGRA.
    fn still(file: &Path, src: (u32, u32), look: Look, t: f64) -> ((u32, u32), Vec<[u8; 4]>) {
        let mut player = Player::new(file, src, 1. / 30., (1280, 720));
        player.look = look;
        player.seek(t);
        let began = Instant::now();
        loop {
            if let Some(frame) = player.take() {
                return (frame.size, frame.data.as_chunks::<4>().0.to_vec());
            }
            assert!(began.elapsed() < Duration::from_secs(20), "no frame of {file:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// The mean difference of two pictures' channels, 0 to 255.
    fn apart(a: &[[u8; 4]], b: &[[u8; 4]]) -> f64 {
        assert_eq!(a.len(), b.len());
        a.iter().zip(b).flat_map(|(a, b)| (0..3).map(|c| f64::from(a[c].abs_diff(b[c])))).sum::<f64>() / (a.len() * 3) as f64
    }

    #[test]
    fn a_saved_clip_fades_as_the_preview_does() {
        if ffmpeg::find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        let white = "color=white:size=160x120:rate=30:duration=4";
        let tone = "aevalsrc=0.8*sin(2*PI*440*t):s=48000:d=4";
        let video = ["-f", "lavfi", "-i", white, "-f", "lavfi", "-i", tone, "-pix_fmt", "yuv420p"];
        let ends = (0.6, 0.8);
        for (ext, input, segments, speed) in [
            ("mp4", &video[..], vec![(0.5, 3.5)], 1.),
            ("mp4", &video, vec![(0.2, 1.2), (2., 4.)], 1.),
            ("mp4", &video, vec![(0., 4.)], 2.),
            ("gif", &video[..4], vec![(0., 2.)], 1.),
        ] {
            let file = std::env::temp_dir().join(format!("unisic-fade-test-{}.{ext}", std::process::id()));
            let made = std::process::Command::new("ffmpeg").args(["-y", "-v", "error"]).args(input).arg(&file).status();
            assert!(made.is_ok_and(|s| s.success()));
            let sound = ext == "mp4";
            let gains = if sound { vec![1.] } else { vec![] };
            let export = trim::Export { path: file.clone(), segments: segments.clone(), lossless: true, fades: ends, speed, gains, size: (160, 120), quality_percent: 100, ..Default::default() };
            let out = export.output(&[]).unwrap();
            export.run(&out, &|_| (), &Default::default()).unwrap();
            let length = segments.iter().map(|(from, to)| to - from).sum::<f64>() / speed;
            let fades = Fades::new(&segments, ends, speed);
            let peaks = if sound { trim::peaks(&out, 1, length, 100).unwrap().remove(0) } else { vec![] };
            for at in [0.02, 0.3, length / 2., length - 0.4, length - 0.1] {
                let level = (at / ends.0).min((length - at) / ends.1).min(1.);
                let mut left = at * speed;
                let source = segments.iter().find_map(|(from, to)| if left <= to - from { Some(from + left) } else { left -= to - from; None }).unwrap();
                assert!((fades.level(source) - level).abs() < 1e-6, "{segments:?} at {at}");
                let (_, seen) = still(&out, (160, 120), Look::default(), at);
                let seen = seen.iter().map(|p| f64::from(p[1])).sum::<f64>() / seen.len() as f64 / 255.;
                // ffmpeg drops a sped-up clip's extra frames up to 0.05 s late.
                assert!((seen - level).abs() < 0.1, "{ext} {segments:?} at {at}: picture {seen:.3}, not {level:.3}");
                if sound {
                    let heard = f64::from(peaks[(at / length * 100.) as usize]) / 0.8;
                    // atempo's overlaps take up to a tenth off a pure tone.
                    let near = if speed == 1. { 0.08 } else { 0.15 };
                    assert!((heard - level).abs() < near, "{segments:?} at {at}: sound {heard:.3}, not {level:.3}");
                }
            }
            let thumbnail = crate::poster(&out, ends.0).unwrap();
            assert!(thumbnail.get_pixel(80, 60).0[1] > 230, "{ext}: the thumbnail is from after the fade");
            for file in [&file, &out] {
                let _ = std::fs::remove_file(file);
            }
        }
    }

    #[test]
    fn a_turned_colored_and_cropped_picture_is_saved_as_previewed() {
        if ffmpeg::find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        let (w, h) = (160usize, 120usize);
        let file = std::env::temp_dir().join(format!("unisic-look-test-{}.mp4", std::process::id()));
        let made = std::process::Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=30:duration=1", "-pix_fmt", "yuv420p"])
            .arg(&file)
            .status();
        assert!(made.is_ok_and(|s| s.success()));
        let save = |look: Look, crop: Option<[u32; 4]>| {
            let export = trim::Export { path: file.clone(), segments: vec![(0.5, 0.7)], look, crop, size: (w as u32, h as u32), quality_percent: 100, ..Default::default() };
            let out = trim::Temp(export.output(&[]).unwrap());
            export.run(&out.0, &|_| (), &AtomicBool::new(false)).unwrap();
            let probe = trim::probe(&out.0).unwrap();
            still(&out.0, (probe.width, probe.height), Look::default(), 0.)
        };
        // Each pair of a turn and a flip once, done to the pixels by hand as well.
        let recorded = still(&file, (w as u32, h as u32), Look::default(), 0.5);
        for (flip, turns) in (0..8).map(|n| (n / 4, n % 4)) {
            let (mut look, ((mut w, mut h), mut px)) = (Look::default(), recorded.clone());
            for _ in 0..turns {
                look.turn(true);
                px = (0..w).flat_map(|y| (0..h).map(move |x| ((h - 1 - x) * w + y) as usize)).map(|i| px[i]).collect();
                (w, h) = (h, w);
            }
            if flip == 1 {
                // The turned picture is what gets mirrored.
                look.flip(turns % 2 == 1);
                let source = |x, y| if turns % 2 == 1 { (h - 1 - y) * w + x } else { y * w + w - 1 - x };
                px = (0..h).flat_map(|y| (0..w).map(move |x| source(x, y) as usize)).map(|i| px[i]).collect();
            }
            let seen = still(&file, (160, 120), look, 0.5);
            assert_eq!((seen.0, look.size((160, 120))), ((w, h), (w, h)));
            assert!(apart(&seen.1, &px) < 2., "{look:?} is {} off", apart(&seen.1, &px));
            let saved = save(look, None);
            assert_eq!(saved.0, (w, h));
            assert!(apart(&saved.1, &px) < 6., "{look:?} saved {} off", apart(&saved.1, &px));
            // The crop counts from the turned picture's corner.
            let ([x0, y0, cw, ch], (_, cut)) = ([20, 30, 80, 60], save(look, Some([20, 30, 80, 60])));
            let part: Vec<_> = (0..ch).flat_map(|y| (0..cw).map(move |x| ((y0 + y) * w + x0 + x) as usize)).map(|i| px[i]).collect();
            assert!(apart(&cut, &part) < 8., "{look:?} cropped {} off", apart(&cut, &part));
        }
        assert!(apart(&recorded.1, &recorded.1.iter().rev().copied().collect::<Vec<_>>()) > 40., "the picture has no symmetry to hide a wrong turn");

        let look = Look { brightness: 15, contrast: 30, saturation: -40, ..Look::default() };
        let (seen, saved) = (still(&file, (160, 120), look, 0.5).1, save(look, None).1);
        assert!(apart(&seen, &saved) < 6., "colors {} off", apart(&seen, &saved));
        assert!(apart(&seen, &recorded.1) > 15.);
        // Gray, and with no contrast one flat tone the brightness sets.
        let gray = still(&file, (160, 120), Look { saturation: -100, ..Look::default() }, 0.5).1;
        assert!(gray.iter().all(|p| p[0].abs_diff(p[1]) <= 2 && p[1].abs_diff(p[2]) <= 2));
        for (brightness, tone) in [(-100, 0u8), (0, 128), (100, 255)] {
            let flat = still(&file, (160, 120), Look { brightness, contrast: -100, saturation: -100, ..Look::default() }, 0.5).1;
            assert!(flat.iter().all(|p| p[0].abs_diff(tone) <= 2), "{brightness}: {:?}", flat[0]);
        }
        let _ = std::fs::remove_file(&file);
    }
}
