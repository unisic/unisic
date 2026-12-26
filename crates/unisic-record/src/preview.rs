//! The trim window's picture and sound: frames of a recording decoded by an ffmpeg child,
//! one at a seek or a paced run of the timeline's clips while playing, and while playing its
//! tracks at their gains, mixed here and played by pw-play (or paplay), by WASAPI on Windows, by an audio queue on macOS.

use crate::trim::{self, Clip, Fades, Look, Region};
use crate::ffmpeg;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::task::{Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

/// A decoded frame: BGRA, its size in px and the second of the timeline it shows.
pub struct Frame {
    pub at: f64,
    pub size: (u32, u32),
    pub data: Vec<u8>,
}

/// Small frames spread evenly over the recording, decoded once: shown under a moving pointer
/// until the exact frame is there.
struct Stills {
    look: Look,
    size: (u32, u32),
    /// Seconds of the file from one frame to the next.
    every: f64,
    /// Filled from the file's start on.
    frames: Mutex<Vec<Vec<u8>>>,
}

/// The most `Stills` hold, in frames and in bytes.
const STILLS: (usize, usize) = (240, 64 << 20);

/// Each audio track's gain, -1 for a muted one, which track is the recording's mix and
/// each track's louder or quieter stretches.
type Gains = (Vec<f64>, Option<usize>, Vec<Vec<Region>>);

#[derive(Default)]
struct Shared {
    /// Raised by every seek and play: a worker of an older one stops and its frames are dropped.
    generation: AtomicU64,
    playing: AtomicBool,
    muted: AtomicBool,
    frame: Mutex<Option<Frame>>,
    gains: Mutex<Gains>,
    fades: Mutex<Fades>,
    /// Who waits for the next frame.
    waiting: Mutex<Option<Waker>>,
    /// The decoder `warm` started, with its arguments.
    warm: Mutex<Option<(Vec<String>, Reader)>>,
}

impl Shared {
    fn show(&self, frame: Frame) {
        *self.frame.lock().unwrap() = Some(frame);
        if let Some(waker) = self.waiting.lock().unwrap().take() {
            waker.wake();
        }
    }
}

const RATE: usize = 48_000;
/// Output frames mixed at a time; a gain change ramps over one of them.
const CHUNK: usize = 1024;
/// How far behind the written sound the speaker is (pw-play's default latency, the
/// WASAPI buffer on Windows, the queued buffers on macOS).
const SINK_LATENCY: f64 = 0.1;

/// VideoPreview's _voicedTracks: with a known mix, or once a track is edited, every track
/// but the mix is voiced at its gain; otherwise (None) the file's first track as it is.
fn voiced(gains: &[f64], mix: Option<usize>, regions: &[Vec<Region>]) -> Option<Vec<usize>> {
    let shaped = |i: usize| regions.get(i).is_some_and(|r| !r.is_empty());
    let edited = gains.iter().enumerate().any(|(i, g)| Some(i) != mix && (*g < 0. || (g - 1.).abs() > 0.001 || shaped(i)));
    let tracks: Vec<usize> = (0..gains.len()).filter(|&i| Some(i) != mix).collect();
    (!tracks.is_empty() && (mix.is_some() || edited)).then_some(tracks)
}

/// The voiced tracks' gains at second `source` of the file, faded as at second `at` of the
/// timeline; AudioOutput tops at 1, so a boost previews at full volume.
fn gains_of(shared: &Shared, voiced: &Option<Vec<usize>>, source: f64, at: f64) -> Vec<f32> {
    let fade = if shared.muted.load(Relaxed) { 0. } else { shared.fades.lock().unwrap().level(at) };
    let (gains, _, regions) = &*shared.gains.lock().unwrap();
    match voiced {
        Some(tracks) => tracks
            .iter()
            .map(|&i| {
                let level = regions.get(i).map_or(1., |r| trim::level_at(r, source));
                (gains.get(i).copied().unwrap_or(1.) * level * fade).clamp(0., 1.) as f32
            })
            .collect(),
        None => vec![fade as f32],
    }
}

/// What plays from second `at` of the timeline on: each clip, or what is left of it, and the
/// second it starts at. `looping` goes on from the start for ever.
fn queue(clips: &[Clip], at: f64, looping: bool) -> impl Iterator<Item = (Clip, f64)> + Send + use<> {
    let mut starts = 0.;
    let all: Vec<(Clip, f64)> = trim::joined(clips)
        .into_iter()
        .map(|clip| {
            let start = starts;
            starts += clip.length();
            (clip, start)
        })
        .collect();
    let first = all.iter().position(|(clip, start)| start + clip.length() > at + 0.001).unwrap_or(all.len());
    let mut rest = all[first..].to_vec();
    if let Some((clip, start)) = rest.first_mut().filter(|(_, start)| *start < at) {
        clip.from += (at - *start) * clip.speed;
        *start = at;
    }
    let again = if looping { all } else { Vec::new() };
    rest.into_iter().chain(again.into_iter().cycle())
}

/// Reads until `bytes` is full or the pipe ends; how much came.
fn fill(out: &mut impl Read, bytes: &mut [u8]) -> usize {
    let mut got = 0;
    while got < bytes.len() {
        match out.read(&mut bytes[got..]) {
            Ok(n) if n > 0 => got += n,
            _ => break,
        }
    }
    got
}

/// An ffmpeg writing one clip to a pipe, its log removed with it.
struct Reader {
    out: std::process::ChildStdout,
    log: PathBuf,
    child: Option<ffmpeg::Child>,
    /// Holds the thread that opened it, when another one reads: Linux ends a child with the
    /// thread that started it.
    opener: Option<mpsc::Sender<()>>,
}

impl Reader {
    fn open(args: &[String]) -> Option<Self> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let log = std::env::temp_dir().join(format!("unisic-preview-{}-{}.log", std::process::id(), SERIAL.fetch_add(1, Relaxed)));
        let (child, out) = ffmpeg::Child::reader(args, &log).ok()?;
        Some(Self { out, log, child: Some(child), opener: None })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // Killed and reaped before its log goes: Windows removes no open file.
        self.child = None;
        let _ = std::fs::remove_file(&self.log);
    }
}

/// ffmpeg decoding `tracks` (the first track for none) of `clip` at its speed, each as a
/// stereo pair side by side in one stream of 48 kHz f32 samples.
fn audio_args(path: &Path, clip: &Clip, tracks: &[usize]) -> Vec<String> {
    let tracks = if tracks.is_empty() { &[0][..] } else { tracks };
    let mut graph: Vec<String> = tracks.iter().enumerate().map(|(n, i)| format!("[0:a:{i}]aresample={RATE}:async=1:first_pts=0,aformat=sample_fmts=flt:channel_layouts=stereo[a{n}]")).collect();
    let inputs: String = (0..tracks.len()).map(|n| format!("[a{n}]")).collect();
    let mut chain = if tracks.len() > 1 { format!("{inputs}amerge=inputs={}", tracks.len()) } else { "[a0]anull".into() };
    if let Some(tempo) = trim::tempo(clip.speed) {
        chain += &format!(",{tempo}");
    }
    graph.push(chain + "[out]");
    let (seek, length, input) = (format!("{:.3}", clip.from.max(0.)), format!("{:.3}", clip.to - clip.from), path.to_string_lossy().into_owned());
    ["-ss", &seek, "-t", &length, "-i", &input, "-filter_complex", &graph.join(";"), "-map", "[out]", "-f", "f32le", "-"].map(String::from).to_vec()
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

/// Where the mixed sound goes: pw-play, else PulseAudio's paplay; WASAPI on Windows, an audio queue on macOS.
#[cfg(not(any(windows, target_os = "macos")))]
struct Speaker {
    /// Killed when dropped, so what it still buffers is not heard.
    _child: ffmpeg::Child,
    stdin: std::process::ChildStdin,
}

#[cfg(not(any(windows, target_os = "macos")))]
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

#[cfg(target_os = "macos")]
struct Speaker(crate::mac::Speaker);

#[cfg(target_os = "macos")]
impl Speaker {
    fn open(_: &Path) -> Option<Self> {
        crate::mac::Speaker::open(RATE, SINK_LATENCY).map(Self)
    }

    fn write(&mut self, pcm: &[u8]) -> bool {
        self.0.write(pcm)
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

/// Seconds before a cut that the next clip's picture decoder starts. A waiting one holds
/// about 340 MB for a 1440p H.264 file.
const AHEAD: f64 = 3.;

pub struct Player {
    path: PathBuf,
    /// The frames' size before any turn.
    size: (u32, u32),
    /// Turns and colors the frames from the next seek or play on.
    pub look: Look,
    rate: f64,
    shared: Arc<Shared>,
    /// The last seek's worker.
    seek: Option<thread::JoinHandle<()>>,
    stills: Option<Arc<Stills>>,
    /// The generation `warm` last started a decoder for.
    warmed: Option<u64>,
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
        Self { path: path.into(), size: fit(src, max), look: Look::default(), rate, shared: Arc::default(), seek: None, stills: None, warmed: None }
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Relaxed)
    }

    /// The newest frame since the last call.
    pub fn take(&self) -> Option<Frame> {
        self.shared.frame.lock().unwrap().take()
    }

    /// Resolves once `take` has a frame. One caller waits at a time.
    pub fn frame_ready(&self) -> impl Future<Output = ()> + use<> {
        let shared = self.shared.clone();
        std::future::poll_fn(move |cx| {
            // Before the look at the frame, so one that comes in between still wakes.
            *shared.waiting.lock().unwrap() = Some(cx.waker().clone());
            if shared.frame.lock().unwrap().is_some() { Poll::Ready(()) } else { Poll::Pending }
        })
    }

    /// Stops playback where it is; the picture stays.
    pub fn pause(&self) {
        self.shared.generation.fetch_add(1, Relaxed);
        self.shared.playing.store(false, Relaxed);
        drop(self.shared.warm.lock().unwrap().take());
    }

    /// Starts the decoder `play` would from second `at` of `clips`, once per seek or pause. It
    /// waits with the first frame in its pipe, so `play` begins without the way from the
    /// keyframe before. One at most, gone with the next seek, `pause` or `cool`.
    pub fn warm(&mut self, clips: &[Clip], at: f64) {
        let generation = self.shared.generation.load(Relaxed);
        if self.warmed.replace(generation) == Some(generation) {
            return;
        }
        let Some((clip, _)) = queue(clips, at, false).next() else { return };
        let (args, shared) = (self.video_args(clip.from, Some(&clip)), self.shared.clone());
        thread::spawn(move || {
            let Some(mut reader) = Reader::open(&args) else { return };
            let (opener, dropped) = mpsc::channel();
            reader.opener = Some(opener);
            {
                let mut warm = shared.warm.lock().unwrap();
                if shared.generation.load(Relaxed) != generation {
                    return;
                }
                *warm = Some((args, reader));
            }
            drop(shared);
            let _ = dropped.recv();
        });
    }

    /// Ends the decoder `warm` left waiting.
    pub fn cool(&mut self) {
        self.warmed = None;
        drop(self.shared.warm.lock().unwrap().take());
    }

    /// Shows the first frame at or after second `source` of the file, as second `at` of the
    /// timeline. Past the last frame the picture stays.
    pub fn seek(&mut self, source: f64, at: f64) {
        self.pause();
        let args = self.video_args(source, None);
        let (shared, size) = (self.shared.clone(), self.look.size(self.size));
        let generation = shared.generation.load(Relaxed);
        self.seek = Some(thread::spawn(move || {
            let mut data = vec![0; size.0 as usize * size.1 as usize * 4];
            let whole = Reader::open(&args).is_some_and(|mut reader| reader.out.read_exact(&mut data).is_ok());
            if whole && shared.generation.load(Relaxed) == generation {
                shared.show(Frame { at, size, data });
            }
        }));
    }

    /// Decodes the stills in the background, unless they are there in this look already. The
    /// last ones and their ffmpeg go; so do these with the player.
    pub fn prepare_stills(&mut self, duration: f64) {
        if self.stills.as_ref().is_some_and(|s| s.look == self.look) || duration <= 0. {
            return;
        }
        let (w, h) = fit(self.size, (480, 480));
        let bytes = w as usize * h as usize * 4;
        let count = STILLS.0.min(STILLS.1 / bytes).min((duration * self.rate) as usize).max(1);
        let stills = Arc::new(Stills { look: self.look, size: self.look.size((w, h)), every: duration / count as f64, frames: Mutex::default() });
        let (held, path, turned) = (Arc::downgrade(&stills), self.path.clone(), self.look);
        self.stills = Some(stills);
        thread::spawn(move || {
            // A long recording has keyframes enough, at a tenth of the work.
            let keys = trim::keyframes(&path).is_ok_and(|keys| keys.len() * 2 >= count);
            let around = if turned == Look::default() { String::new() } else { format!(",{}", turned.around("")) };
            let filter = format!("fps={:.6}:start_time=0,scale={w}:{h}{around}", count as f64 / duration);
            let (path, count) = (path.to_string_lossy(), count.to_string());
            // Not every core: the exact frame is decoded beside this.
            let mut args = if keys { vec!["-skip_frame:v", "nokey"] } else { vec!["-threads", "4"] };
            args.extend(["-i", &path, "-an", "-vf", &filter, "-frames:v", &count, "-f", "rawvideo", "-pix_fmt", "bgra", "-"]);
            let Some(mut reader) = Reader::open(&args.into_iter().map(String::from).collect::<Vec<_>>()) else { return };
            let mut data = vec![0; bytes];
            while fill(&mut reader.out, &mut data) == bytes {
                let Some(stills) = held.upgrade() else { return };
                stills.frames.lock().unwrap().push(data.clone());
            }
        });
    }

    /// The still nearest to second `source` of the file and the second it shows.
    pub fn still(&self, source: f64) -> Option<(f64, Frame)> {
        let stills = self.stills.as_ref().filter(|s| s.look == self.look)?;
        let frames = stills.frames.lock().unwrap();
        let n = ((source / stills.every).round().max(0.) as usize).min(frames.len().checked_sub(1)?);
        Some((n as f64 * stills.every, Frame { at: 0., size: stills.size, data: frames[n].clone() }))
    }

    /// The last seek still decodes. Another one now would drop its frame, and its ffmpeg
    /// would keep running beside the new one until that frame is done.
    pub fn seeking(&self) -> bool {
        self.seek.as_ref().is_some_and(|worker| !worker.is_finished())
    }

    /// Plays `clips` one after another from second `at` of them, until their end, `pause` or,
    /// when `looping`, only `pause`. The next clip's decoders start `AHEAD` of the cut (the
    /// sound's with the clip before it), so a cut costs no wait: two for the picture and two for
    /// the sound at the most.
    pub fn play(&self, clips: &[Clip], at: f64, looping: bool) {
        let warm = self.shared.warm.lock().unwrap().take();
        self.pause();
        self.shared.playing.store(true, Relaxed);
        // When the first frame is due: the sound waits for it, however long the decoder took.
        let clock = Arc::new(OnceLock::new());
        self.picture(queue(clips, at, looping), clock.clone(), warm);
        if !trim::is_gif(&self.path) {
            self.voice(queue(clips, at, looping), clock);
        }
    }

    /// Silences the preview; what is saved keeps its sound.
    pub fn set_muted(&self, muted: bool) {
        self.shared.muted.store(muted, Relaxed);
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

    fn voice(&self, mut queue: impl Iterator<Item = (Clip, f64)> + Send + 'static, clock: Arc<OnceLock<Instant>>) {
        let (shared, path) = (self.shared.clone(), self.path.clone());
        let generation = shared.generation.load(Relaxed);
        let tracks = {
            let g = shared.gains.lock().unwrap();
            voiced(&g.0, g.1, &g.2)
        };
        thread::spawn(move || {
            let current = || shared.generation.load(Relaxed) == generation;
            let pairs = tracks.as_ref().map_or(1, Vec::len);
            let mut open = || {
                let (clip, at) = queue.next()?;
                Some((Reader::open(&audio_args(&path, &clip, tracks.as_deref().unwrap_or_default()))?, clip, at))
            };
            let mut next = open();
            let sink_log = std::env::temp_dir().join(format!("unisic-preview-sink-{}-{generation}.log", std::process::id()));
            let mut speaker: Option<Speaker> = None;
            let (mut skip, mut gains) = (0, Vec::new());
            // Seconds of play and samples of them, counted apart so no clip's rounding adds up.
            let (mut played, mut written) = (0., 0usize);
            let mut pcm = Vec::with_capacity(CHUNK * 2 * 4);
            'clips: while let Some((mut reader, clip, at)) = next.take() {
                next = open();
                played += clip.length();
                let samples = ((played * RATE as f64).round() as usize).saturating_sub(written);
                let mut done = 0;
                while done < samples {
                    let chunk = CHUNK.min(samples - done);
                    let mut bytes = vec![0; chunk * 2 * pairs * 4];
                    // A track shorter than the picture goes on silent, so the next clip is on time.
                    let got = fill(&mut reader.out, &mut bytes);
                    if !current() || (got == 0 && written == 0) {
                        break 'clips; // stopped, or a file without sound
                    }
                    let along = (done + chunk) as f64 / RATE as f64;
                    let now = gains_of(&shared, &tracks, clip.from + along * clip.speed, at + along);
                    if gains.is_empty() {
                        gains = now.clone();
                    }
                    let samples: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                    let mixed = mix(&samples, &gains, &now);
                    gains = now;
                    if speaker.is_none() {
                        let due = loop {
                            if let Some(due) = clock.get() {
                                break *due;
                            }
                            if !current() || !shared.playing.load(Relaxed) {
                                break 'clips;
                            }
                            thread::sleep(Duration::from_millis(2));
                        };
                        let Some(opened) = Speaker::open(&sink_log) else { break 'clips };
                        speaker = Some(opened);
                        // Sound that is already due is dropped, as late frames are.
                        let late = (Instant::now() + Duration::from_secs_f64(SINK_LATENCY)).saturating_duration_since(due);
                        skip = (late.as_secs_f64() * RATE as f64) as usize * 2;
                    }
                    let dropped = skip.min(mixed.len());
                    skip -= dropped;
                    pcm.clear();
                    pcm.extend(mixed[dropped..].iter().flat_map(|s| s.to_le_bytes()));
                    if speaker.as_mut().is_some_and(|speaker| !speaker.write(&pcm)) {
                        break 'clips;
                    }
                    done += chunk;
                    written += chunk;
                }
            }
            drop(speaker); // the sound stops here, not after what is still buffered
            let _ = std::fs::remove_file(&sink_log);
        });
    }

    /// ffmpeg decoding `clip` at the preview's rate, or for none the frame at `from`.
    fn video_args(&self, from: f64, clip: Option<&Clip>) -> Vec<String> {
        let ((w, h), rate) = (self.size, self.rate);
        // The speed before the rate, so a fast clip has no more frames to go through. A
        // constant rate, so frame n of the pipe is n / rate past the clip's start. Scaled
        // before the turn and the colors, which then have fewer pixels to go through.
        let mut filter = clip.map_or(String::new(), |c| format!("setpts=PTS/{:.4},", c.speed));
        filter += &format!("fps={rate:.6}{},scale={w}:{h}", if clip.is_some() { ":start_time=0" } else { "" });
        if self.look != Look::default() {
            filter += &format!(",{}", self.look.around(""));
        }
        let mut cut = vec!["-ss".to_string(), format!("{:.3}", from.max(0.))];
        if let Some(clip) = clip {
            cut.extend(["-t".to_string(), format!("{:.3}", clip.to - clip.from)]);
        }
        let mut args = vec!["-i".to_string(), self.path.to_string_lossy().into_owned()];
        if trim::is_gif(&self.path) {
            // A GIF cannot be seeked on the input side: -ss there yields the whole file.
            filter = match clip {
                Some(c) => format!("trim=start={:.3}:end={:.3},setpts=PTS-STARTPTS,{filter}", c.from, c.to),
                None => filter,
            };
            if clip.is_none() {
                args.extend(cut);
            }
        } else {
            args.splice(0..0, cut);
        }
        args.extend(["-vf".into(), filter]);
        if clip.is_none() {
            args.extend(["-frames:v".into(), "1".into()]);
        }
        args.extend(["-f", "rawvideo", "-pix_fmt", "bgra", "-"].map(String::from));
        args
    }

    fn picture(&self, queue: impl Iterator<Item = (Clip, f64)> + Send + 'static, clock: Arc<OnceLock<Instant>>, mut warm: Option<(Vec<String>, Reader)>) {
        let (shared, size, rate) = (self.shared.clone(), self.look.size(self.size), self.rate);
        let generation = shared.generation.load(Relaxed);
        let still = Self { path: self.path.clone(), size: self.size, look: self.look, rate, shared: Arc::default(), seek: None, stills: None, warmed: None };
        let mut queue = queue.map(move |(clip, at)| (still.video_args(clip.from, Some(&clip)), clip, at));
        thread::spawn(move || {
            let current = || shared.generation.load(Relaxed) == generation;
            let mut open = || {
                let (args, clip, at) = queue.next()?;
                let reader = warm.take().filter(|(ready, _)| *ready == args).map(|(_, reader)| reader);
                Some((reader.or_else(|| Reader::open(&args))?, clip, at))
            };
            let (mut next, mut played) = (open(), 0.);
            'clips: while let Some((mut reader, clip, at)) = next.take() {
                let mut ahead = false;
                for n in 0u64.. {
                    let offset = n as f64 / rate;
                    if !ahead && offset >= clip.length() - AHEAD {
                        ahead = true;
                        next = open();
                    }
                    if offset >= clip.length() - 0.001 {
                        break;
                    }
                    let mut data = vec![0; size.0 as usize * size.1 as usize * 4];
                    let whole = reader.out.read_exact(&mut data).is_ok();
                    if !current() {
                        break 'clips;
                    }
                    if !whole {
                        break;
                    }
                    // The sound takes as long to come out of the speaker as the picture is held.
                    let due = *clock.get_or_init(|| Instant::now() + Duration::from_secs_f64(SINK_LATENCY)) + Duration::from_secs_f64(played + offset);
                    // In short naps, so a pause or a seek is not held up by a slow clip.
                    while current() && Instant::now() < due {
                        thread::sleep((due - Instant::now()).min(Duration::from_millis(10)));
                    }
                    if !current() {
                        break 'clips;
                    }
                    shared.show(Frame { at: at + offset, size, data });
                }
                // The file ended before the clip did.
                if !ahead {
                    next = open();
                }
                played += clip.length();
            }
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
    fn the_queue_starts_inside_a_clip_and_loops() {
        let clip = |from, to, speed| Clip { from, to, speed };
        let clips = [clip(5., 7., 2.), clip(0., 1., 1.), clip(1., 2., 1.)];
        assert_eq!(queue(&clips, 0., false).collect::<Vec<_>>(), [(clips[0], 0.), (clip(0., 2., 1.), 1.)]);
        assert_eq!(queue(&clips, 0.5, true).take(3).collect::<Vec<_>>(), [(clip(6., 7., 2.), 0.5), (clip(0., 2., 1.), 1.), (clips[0], 0.)]);
        assert_eq!(queue(&clips, 3., false).count(), 0);
        assert_eq!(queue(&[], 0., true).count(), 0);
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
        assert_eq!(gains_of(&player.shared, &Some(vec![0, 1]), 0., 0.), [1., 0.7]);
        player.set_gains(&[1., -1., 2.], Some(0), &[]);
        assert_eq!(gains_of(&player.shared, &voiced(&[1., -1., 2.], Some(0), &[]), 0., 0.), [0., 1.]);
        // A quieter stretch voices the stems on its own and counts only where it lies.
        let quiet = [vec![], vec![Region { from: 1., to: 2., level: 0.25 }]];
        assert!(player.set_gains(&[1., 1.], None, &quiet));
        assert_eq!(gains_of(&player.shared, &Some(vec![0, 1]), 0.5, 0.5), [1., 1.]);
        assert_eq!(gains_of(&player.shared, &Some(vec![0, 1]), 1.5, 1.5), [1., 0.25]);
        player.set_fades(Fades::new(4., (3., 0.)));
        assert_eq!(gains_of(&player.shared, &Some(vec![0, 1]), 1.5, 1.5), [0.5, 0.125]);
        assert_eq!(gains_of(&player.shared, &None, 9., 1.5), [0.5]);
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
            let (child, mut out) = ffmpeg::Child::reader(&audio_args(&file, &Clip { from: t, to: 1., speed }, tracks), &log).unwrap();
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
        let mut player = Player::new(&file, (320, 240), 1. / 30., (160, 160));
        let wait = |until: &mut dyn FnMut() -> bool| {
            let began = Instant::now();
            while !until() && began.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(5));
            }
        };
        player.seek(0.5, 7.);
        wait(&mut || player.shared.frame.lock().unwrap().is_some());
        let frame = player.take().expect("a frame at the seek");
        assert_eq!((frame.at, frame.size, frame.data.len()), (7., (160, 120), 160 * 120 * 4));
        assert!(!player.playing());

        // 30 frames of one second: a still for each, and the nearest is given.
        player.prepare_stills(1.);
        wait(&mut || player.stills.as_ref().unwrap().frames.lock().unwrap().len() == 30);
        let (second, still) = player.still(0.51).expect("a still");
        assert!((second - 0.5).abs() < 1e-9, "{second}");
        assert_eq!((still.size, still.data.len()), ((160, 120), 160 * 120 * 4));
        let off = still.data.iter().zip(&frame.data).map(|(a, b)| a.abs_diff(*b) as usize).sum::<usize>() / still.data.len();
        assert!(off < 3, "not the frame at that second: {off}");
        player.look = Look { turns: 1, ..Look::default() };
        assert!(player.still(0.5).is_none(), "a still of the picture before it was turned");
        player.look = Look::default();

        // 0.4 s of file at double speed: about 0.2 s, and the last frame is the file's last.
        let began = Instant::now();
        player.play(&[Clip { from: 0.2, to: 1., speed: 2. }], 0.2, false);
        assert!(player.playing());
        let mut last = 0.;
        wait(&mut || {
            last = player.take().map_or(last, |f| f.at);
            !player.playing()
        });
        let took = began.elapsed().as_secs_f64();
        last = player.take().map_or(last, |f| f.at);
        assert!((last - (0.4 - 1. / 30.)).abs() < 0.05, "last frame at {last}");
        // No tight upper bound: ffmpeg's start is in this time and a loaded machine stretches it.
        assert!(!player.playing() && took >= 0.15, "played for {took} s");

        // Clips out of order, and a loop past their end: the timeline's seconds, in its order.
        let clips = [Clip { from: 0.8, to: 1., speed: 1. }, Clip { from: 0., to: 0.2, speed: 1. }];
        player.play(&clips, 0.1, true);
        let mut seen: Vec<f64> = Vec::new();
        wait(&mut || {
            seen.extend(player.take().map(|f| f.at));
            seen.len() > 20
        });
        let around = seen.windows(2).filter(|w| w[1] < w[0]).count();
        assert!((0.09..0.15).contains(&seen[0]) && around >= 1 && seen.iter().all(|at| *at < 0.4), "{seen:?}");
        player.pause();
        assert!(!player.playing());

        // The decoder made ready is the one played, and its frame wakes who waits for it.
        struct Woken(thread::Thread);
        impl std::task::Wake for Woken {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        player.take();
        player.warm(&clips, 0.1);
        wait(&mut || player.shared.warm.lock().unwrap().is_some());
        let ready = player.shared.warm.lock().unwrap().as_ref().map(|(args, _)| args.clone());
        assert_eq!(ready, Some(player.video_args(0.9, Some(&Clip { from: 0.9, to: 1., speed: 1. }))));
        player.play(&clips, 0.1, false);
        assert!(player.shared.warm.lock().unwrap().is_none());
        let waker = Waker::from(Arc::new(Woken(thread::current())));
        let mut frame = std::pin::pin!(player.frame_ready());
        let began = Instant::now();
        while frame.as_mut().poll(&mut std::task::Context::from_waker(&waker)).is_pending() {
            assert!(began.elapsed() < Duration::from_secs(10), "nobody woke");
            thread::park_timeout(Duration::from_secs(10));
        }
        let at = player.take().unwrap().at;
        assert!((at - 0.1).abs() < 0.05, "first frame at {at}");
        // A decoder still waiting ends with the pause.
        player.pause();
        player.warm(&clips, 0.1);
        wait(&mut || player.shared.warm.lock().unwrap().is_some());
        player.pause();
        assert!(player.shared.warm.lock().unwrap().is_none());
        let _ = std::fs::remove_file(&file);
    }

    /// The preview's picture at `t`: its size and its pixels as BGRA.
    fn still(file: &Path, src: (u32, u32), look: Look, t: f64) -> ((u32, u32), Vec<[u8; 4]>) {
        let mut player = Player::new(file, src, 1. / 30., (1280, 720));
        player.look = look;
        player.seek(t, t);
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
        let video = ["-f", "lavfi", "-i", white, "-f", "lavfi", "-i", tone, "-pix_fmt", "yuv420p", "-c:a", "flac"];
        let ends = (0.6, 0.8);
        for (ext, input, clips) in [
            ("mp4", &video[..], vec![Clip { from: 0.5, to: 3.5, speed: 1. }]),
            ("mp4", &video, vec![Clip { from: 2., to: 4., speed: 1. }, Clip { from: 0.2, to: 1.2, speed: 0.5 }]),
            ("mp4", &video, vec![Clip { from: 0., to: 4., speed: 2. }]),
            ("gif", &video[..4], vec![Clip { from: 0., to: 2., speed: 1. }]),
        ] {
            let file = std::env::temp_dir().join(format!("unisic-fade-test-{}.{ext}", std::process::id()));
            let made = std::process::Command::new("ffmpeg").args(["-y", "-v", "error"]).args(input).arg(&file).status();
            assert!(made.is_ok_and(|s| s.success()));
            let sound = ext == "mp4";
            let gains = if sound { vec![1.] } else { vec![] };
            let export = trim::Export { path: file.clone(), clips: clips.clone(), lossless: true, fades: ends, gains, frame_duration: 1. / 30., size: (160, 120), quality_percent: 100, ..Default::default() };
            let out = export.output(&[]).unwrap();
            export.run(&out, &|_| (), &Default::default()).unwrap();
            let length = trim::length_of(&clips);
            let fades = Fades::new(length, ends);
            let peaks = if sound { trim::peaks(&out, 1, length, 100).unwrap().remove(0) } else { vec![] };
            for at in [0.02, 0.3, length / 2., length - 0.4, length - 0.1] {
                let level = (at / ends.0).min((length - at) / ends.1).min(1.);
                assert!((fades.level(at) - level).abs() < 1e-6, "{clips:?} at {at}");
                let (_, seen) = still(&out, (160, 120), Look::default(), at);
                let seen = seen.iter().map(|p| f64::from(p[1])).sum::<f64>() / seen.len() as f64 / 255.;
                // ffmpeg drops a sped-up clip's extra frames up to 0.05 s late.
                assert!((seen - level).abs() < 0.1, "{ext} {clips:?} at {at}: picture {seen:.3}, not {level:.3}");
                if sound {
                    let heard = f64::from(peaks[(at / length * 100.) as usize]) / 0.8;
                    assert!((heard - level).abs() < 0.08, "{clips:?} at {at}: sound {heard:.3}, not {level:.3}");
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
            let export = trim::Export { path: file.clone(), clips: vec![Clip { from: 0.5, to: 0.7, speed: 1. }], look, crop, size: (w as u32, h as u32), quality_percent: 100, ..Default::default() };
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
