// Screen recording after unisic/src/record/GifRecorder.cpp: a frame source, a sampler at
// the chosen frame rate, and ffmpeg as a child process. The frames go into ffmpeg's stdin
// as a lossless intermediate; stopping converts that into the GIF (two palette passes),
// MP4 or WebM. No gpui here: a recording runs on its own thread and is watched by polling.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod app_tracks;
pub mod art;
pub mod audio;
pub mod events;
pub mod ffmpeg;
pub mod game;
#[cfg(target_os = "linux")]
pub mod input;
#[cfg(target_os = "linux")]
mod gpu_read;
#[cfg(target_os = "linux")]
pub mod kwin_cast;
#[cfg(target_os = "linux")]
pub mod kwin_window;
#[cfg(target_os = "macos")]
mod mac;
pub mod marks;
mod mkv;
pub mod overlay;
#[cfg(target_os = "linux")]
pub mod portal;
pub mod preview;
#[cfg(target_os = "linux")]
pub mod pw;
pub mod replay;
pub mod shrink;
pub mod source;
pub mod trim;
#[cfg(any(windows, test))]
pub mod win;
#[cfg(target_os = "linux")]
pub mod x11;

use source::{Frame, FrameSource};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};
use unisic_i18n::{arg, tr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Gif,
    /// Animated, as a GIF is: no sound, and the GIF's frame rate, quality and limit.
    WebP,
    Mp4,
    WebM,
    /// Instant replay: nothing is written at `path`, which is the clips folder, until
    /// `Recorder::save_replay`; stopping saves nothing.
    Replay,
}

impl Output {
    pub fn extension(self) -> &'static str {
        match self {
            Output::Gif => "gif",
            Output::WebP => "webp",
            Output::Mp4 | Output::Replay => "mp4",
            Output::WebM => "webm",
        }
    }

    /// From a file name's extension, for the CLI.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        [Output::Gif, Output::WebP, Output::Mp4, Output::WebM].into_iter().find(|o| o.extension() == ext)
    }

    /// A moving picture without sound rather than a video.
    pub fn animation(self) -> bool {
        matches!(self, Output::Gif | Output::WebP)
    }
}

/// The watermark, drawn by the caller: this crate only blends it into every frame.
#[derive(Clone)]
pub struct Stamp {
    /// The mark for a frame of this size, cropped to what it covers, with where it goes.
    pub build: Arc<dyn Fn(u32, u32) -> Option<(overlay::Sprite, [i32; 2])> + Send + Sync>,
    /// Raised when the mark changed (a setting, the game in its text): it is built again.
    pub version: Arc<AtomicU64>,
}

impl PartialEq for Stamp {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.build, &other.build)
    }
}

impl std::fmt::Debug for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Stamp")
    }
}

/// The recording settings, with the defaults of unisic/src/Settings.h. This is the one
/// place to fill from the settings crate once it exists.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// `Output::Gif` or `Output::WebP`: what a GIF recording is saved as.
    pub gif_format: Output,
    pub gif_fps: u32,
    /// 0 fast/small, 1 balanced, 2 best: palette statistics and dither, or WebP quality.
    pub gif_quality: u32,
    /// Seconds; 0 is no limit.
    pub gif_max_secs: u32,
    pub video_fps: u32,
    /// "mp4" or "webm" in the original; here the type.
    pub video_format: Output,
    /// 0..100, mapped onto CRF 40..0.
    pub video_quality_percent: u32,
    /// The automatic compression level, from 0 for none: a GIF's colors, a WebP's quality,
    /// the sound and a VP9 picture. `video_quality_percent` has it already.
    pub level: usize,
    pub video_max_secs: u32,
    pub include_cursor: bool,
    /// Draw the pointer ourselves, with the halo and ripples below. Needs `include_cursor`.
    pub cursor_highlight: bool,
    pub cursor_halo: bool,
    pub cursor_halo_color: [u8; 3],
    /// A ring at every click. Needs read access to the input devices.
    pub cursor_click_ripple: bool,
    /// The badge that shows the keys pressed. Same access as the ripples.
    pub keystrokes: bool,
    /// The badge's background and text, straight RGBA.
    pub keystroke_colors: ([u8; 4], [u8; 4]),
    /// Seconds counted down before the first frame; 0 starts at once.
    pub countdown_secs: u32,
    /// Wait in `Phase::Armed` for `commit` with no countdown too: a start cue plays first.
    pub hold: bool,
    /// Video only; a GIF has no sound.
    pub audio: audio::Audio,
    /// How much an instant replay keeps, 10 to 3600 s.
    pub replay_secs: u32,
    /// Settings::videoEncoder: "auto", "software", "nvenc", "vaapi", "amf" or "qsv".
    pub video_encoder: String,
    /// An MP4 is encoded once, as the ring encodes: straight to H.264 while it records, and
    /// at the stop only the sound is encoded. Less than half the processor time and a ninth
    /// of the disk writes of the lossless intermediate, for a file that may be larger.
    /// A WebM is always encoded once where AV1 NVENC works, whatever this says.
    pub encode_once: bool,
    pub stamp: Option<Stamp>,
    /// Settings::clipKeepSession, for an instant replay: the sessions folder. The ring
    /// then holds the whole session and writes it there as one file when it stops.
    pub keep_session: Option<PathBuf>,
    /// Settings::clipAutoMarks: the games' kills, deaths, goals and rounds become marks in it.
    pub auto_marks: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            gif_format: Output::Gif,
            gif_fps: 15,
            gif_quality: 2,
            gif_max_secs: 30,
            video_fps: 30,
            video_format: Output::Mp4,
            video_quality_percent: 50,
            level: 0,
            video_max_secs: 0,
            include_cursor: false,
            cursor_highlight: false,
            cursor_halo: true,
            cursor_halo_color: [0xFF, 0xD6, 0x00],
            cursor_click_ripple: true,
            keystrokes: false,
            keystroke_colors: ([0, 0, 0, 175], [255; 4]),
            countdown_secs: 0,
            hold: false,
            audio: audio::Audio::default(),
            replay_secs: 30,
            video_encoder: "auto".into(),
            encode_once: false,
            stamp: None,
            keep_session: None,
            auto_marks: false,
        }
    }
}

impl Options {
    pub fn fps(&self, output: Output) -> u32 {
        (if output.animation() { self.gif_fps } else { self.video_fps }).clamp(1, 240)
    }

    /// GifRecorder::resolveCursorMode: a highlighted pointer is asked for as metadata.
    pub fn pointer(&self) -> source::Pointer {
        match (self.include_cursor, self.cursor_highlight) {
            (false, _) => source::Pointer::Hidden,
            (true, false) => source::Pointer::Embedded,
            (true, true) => source::Pointer::Metadata,
        }
    }

    /// The pointer the recorder draws, if any. A source whose frames never hold it (a direct
    /// grab) gets it drawn even without the highlight, then bare: no halo, no ripples.
    pub fn drawn_pointer(&self, apart: bool) -> Option<overlay::PointerStyle> {
        let lit = self.pointer() == source::Pointer::Metadata;
        (lit || self.include_cursor && apart).then_some(overlay::PointerStyle {
            halo: lit && self.cursor_halo,
            halo_color: self.cursor_halo_color,
            ripple: lit && self.cursor_click_ripple,
            draw_pointer: true,
        })
    }

    pub fn max_duration(&self, output: Output) -> Option<Duration> {
        let secs = match output {
            Output::Gif | Output::WebP => self.gif_max_secs,
            // The ring records until it is stopped.
            Output::Replay => 0,
            _ => self.video_max_secs,
        };
        (secs > 0).then(|| Duration::from_secs(secs.into()))
    }
}

/// A finished recording, as the history and the after-capture pipeline need it.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub path: PathBuf,
    pub output: Output,
    pub width: u32,
    pub height: u32,
    /// Size of the file in bytes.
    pub bytes: u64,
    /// Recorded time, pauses left out.
    pub duration: Duration,
    /// Frames sampled from the source.
    pub frames: u64,
    /// How many of them the source had a new picture for; the rest repeat the one before.
    pub fresh: u64,
    /// Ticks of the frame rate the source or the encoder was too slow for.
    pub dropped: u64,
    /// Pointer states the source reported, for a pointer the recorder draws itself.
    pub pointer_samples: u64,
    /// Why it ended by itself, when it did (the source went away, its size changed).
    pub note: Option<String>,
}

impl Finished {
    /// The history's kind of entry: "gif" or "video".
    pub fn kind(&self) -> &'static str {
        if self.output.animation() { "gif" } else { "video" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Opening the source, waiting for its first frame.
    Starting,
    Recording,
    Paused,
    /// Stopped; ffmpeg is writing the final file.
    Encoding,
    Done,
    /// The source is open and its first frame is here; nothing is recorded until `commit`.
    /// Only with a countdown, which runs now: after a share dialog, not before it.
    Armed,
}

struct Shared {
    phase: AtomicU8,
    stop: AtomicBool,
    abort: AtomicBool,
    /// Since when, while paused.
    paused: Mutex<Option<Instant>>,
    commit: AtomicBool,
    elapsed_ms: AtomicU64,
    /// The replay ring while it runs.
    ring: Mutex<Option<replay::Ring>>,
    /// Held by the one save in flight.
    saving: Mutex<()>,
    /// The game being played, for the session's file name.
    game: Mutex<String>,
    /// What was marked in the kept session; at most `marks::MOST`.
    marks: Mutex<Vec<marks::Mark>>,
    /// Where a session's segments went when its ring ended by an error.
    kept: Mutex<Option<PathBuf>>,
    /// The first frame's width and height, packed; 0 before it.
    size: AtomicU64,
    /// GifRecorder::setOwnFrame.
    own_frame: Mutex<Option<overlay::OwnFrame>>,
    /// What a running recording has to say: an application whose sound it goes without.
    problems: Arc<Mutex<Vec<String>>>,
    /// The recording encoder's process id while frames are written to it; 0 otherwise.
    encoder: AtomicU32,
    /// Whether the open source leaves the app's own windows out of its frames: 0 before
    /// it is open, then 1 for no and 2 for yes.
    hides_own_windows: AtomicU8,
}

impl Shared {
    fn new() -> Self {
        Self {
            phase: AtomicU8::new(Phase::Starting as u8),
            stop: AtomicBool::new(false),
            abort: AtomicBool::new(false),
            paused: Mutex::default(),
            commit: AtomicBool::new(false),
            elapsed_ms: AtomicU64::new(0),
            ring: Mutex::new(None),
            saving: Mutex::new(()),
            game: Mutex::default(),
            marks: Mutex::default(),
            kept: Mutex::default(),
            size: AtomicU64::new(0),
            own_frame: Mutex::new(None),
            problems: Arc::default(),
            encoder: AtomicU32::new(0),
            hides_own_windows: AtomicU8::new(0),
        }
    }

    fn set(&self, phase: Phase) {
        self.phase.store(phase as u8, Relaxed);
    }

    fn mark(&self, kind: marks::MarkKind) -> bool {
        let keeps = self.ring.lock().unwrap().as_ref().is_some_and(|ring| ring.session_dir.is_some());
        let mut marks = self.marks.lock().unwrap();
        let taken = keeps && marks.len() < marks::MOST;
        if taken {
            marks.push(marks::Mark { at: self.elapsed_ms.load(Relaxed) as f64 / 1000., kind });
        }
        taken
    }

    fn aborted(&self) -> bool {
        self.abort.load(Relaxed)
    }

    fn stopping(&self) -> bool {
        self.stop.load(Relaxed) || signalled()
    }
}

thread_local! {
    /// The recording this thread opens a source for.
    static OPENING: std::cell::RefCell<Option<Arc<Shared>>> = const { std::cell::RefCell::new(None) };
}

/// Whether the recording this thread opens a source for was stopped or thrown away
/// meanwhile, to be asked from any thread. None where no recording asks for the source.
#[cfg(target_os = "linux")]
fn given_up() -> Option<impl Fn() -> bool + Send + 'static> {
    OPENING.with_borrow(Clone::clone).map(|shared| move || shared.aborted() || shared.stopping())
}

/// A recording in progress. Dropping it discards the recording.
pub struct Recorder {
    shared: Arc<Shared>,
    thread: Option<thread::JoinHandle<Result<Option<Finished>, String>>>,
}

impl Recorder {
    /// Starts recording to `path`. `open` runs on the recording's thread, so it may
    /// block (a portal dialog). A missing ffmpeg is reported before `open` is called.
    pub fn start(
        open: impl FnOnce() -> Result<Box<dyn FrameSource>, String> + Send + 'static,
        output: Output,
        path: PathBuf,
        options: Options,
    ) -> Self {
        let shared = Arc::new(Shared::new());
        if options.auto_marks && options.keep_session.is_some() {
            events::watch(&shared);
        }
        let theirs = shared.clone();
        let thread = thread::spawn(move || {
            OPENING.set(Some(theirs.clone()));
            let mut result = run(&theirs, open, output, &path, &options);
            if let (Err(e), Some(kept)) = (&result, theirs.kept.lock().unwrap().take()) {
                result = Err(format!("{e}. {}", arg(tr("The session recording is kept in %1"), &[&kept.display()])));
            }
            theirs.set(Phase::Done);
            result
        });
        Self { shared, thread: Some(thread) }
    }

    pub fn phase(&self) -> Phase {
        [Phase::Starting, Phase::Recording, Phase::Paused, Phase::Encoding, Phase::Done, Phase::Armed][self.shared.phase.load(Relaxed) as usize]
    }

    /// The first frame's size in pixels once the source sent it: GifRecorder::armedStreamSize.
    pub fn size(&self) -> Option<(u32, u32)> {
        let size = self.shared.size.load(Relaxed);
        (size != 0).then_some(((size >> 32) as u32, size as u32))
    }

    /// GifRecorder::problem: what to tell the user while the recording goes on, each once.
    pub fn take_problems(&self) -> Vec<String> {
        std::mem::take(&mut *self.shared.problems.lock().unwrap())
    }

    /// GifRecorder::setOwnFrame: the region frame the app shows on the recorded screen,
    /// painted in when the source leaves the app's windows out; None when it closes.
    pub fn set_own_frame(&self, frame: Option<overlay::OwnFrame>) {
        *self.shared.own_frame.lock().unwrap() = frame;
    }

    /// Whether the frames leave the app's own windows out (KWin's screencast), so a badge
    /// the app shows over the recorded screen is not filmed: GifRecorder::screenWithoutOwnWindows.
    /// None until the source is open.
    pub fn hides_own_windows(&self) -> Option<bool> {
        match self.shared.hides_own_windows.load(Relaxed) {
            0 => None,
            v => Some(v == 2),
        }
    }

    /// Recorded time so far, pauses left out.
    pub fn elapsed(&self) -> Duration {
        Duration::from_millis(self.shared.elapsed_ms.load(Relaxed))
    }

    /// GifRecorder::devFreezeEncoderForTest: SIGSTOP to the live encoder, so that a stop
    /// meets one that takes nothing more. False without a recording under way.
    pub fn freeze_encoder(&self) -> bool {
        let pid = self.shared.encoder.load(Relaxed);
        if pid == 0 || !matches!(self.phase(), Phase::Recording | Phase::Paused) {
            return false;
        }
        #[cfg(unix)]
        // SAFETY: a signal to our own child, which is not reaped before the phase moves on.
        return unsafe { libc::kill(pid as libc::pid_t, libc::SIGSTOP) } == 0;
        #[cfg(not(unix))]
        false
    }

    /// Ends the recording and lets it encode; `finish` then returns the file.
    pub fn stop(&self) {
        self.shared.stop.store(true, Relaxed);
    }

    /// Ends the recording and throws it away.
    pub fn abort(&self) {
        self.shared.abort.store(true, Relaxed);
    }

    /// Ends the wait of `Phase::Armed`: recording begins with the next frame.
    pub fn commit(&self) {
        self.shared.commit.store(true, Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        let mut since = self.shared.paused.lock().unwrap();
        *since = if paused { since.or(Some(Instant::now())) } else { None };
    }

    pub fn paused(&self) -> bool {
        self.shared.paused.lock().unwrap().is_some()
    }

    /// Saves the last seconds of a running instant replay as a clip and returns its file.
    /// Blocks while the segments are copied and joined; call it off the UI thread. `game`
    /// goes into the name when it is not empty. The ring keeps running.
    pub fn save_replay(&self, game: &str, seconds: u32, folder: &Path) -> Result<PathBuf, String> {
        let Ok(_one) = self.shared.saving.try_lock() else { return Err(tr("A clip is already being saved").into()) };
        let ring = self.shared.ring.lock().unwrap().clone().ok_or(tr("Start instant replay first"))?;
        ring.save(game, seconds, folder, &self.shared.abort)
    }

    /// The game being played: it names the session a ring keeps.
    pub fn set_game(&self, name: &str) {
        if !name.is_empty() {
            *self.shared.game.lock().unwrap() = name.into();
        }
    }

    /// Marks this moment in the session being kept; false when none is.
    pub fn mark(&self, kind: marks::MarkKind) -> bool {
        self.shared.mark(kind)
    }

    /// Waits for the recording to end by itself, by `stop` or by `abort`. None when it was
    /// aborted, and for an instant replay, which leaves no file of its own.
    pub fn finish(mut self) -> Result<Option<Finished>, String> {
        let thread = self.thread.take().expect("finish is the only taker");
        thread.join().unwrap_or_else(|_| Err(tr("the recorder crashed").into()))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.abort();
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "linux")]
use input::{Capture as InputCapture, Event as InputEvent};

#[cfg(target_os = "linux")]
fn input_capture() -> Option<InputCapture> {
    InputCapture::start()
}

#[cfg(not(target_os = "linux"))]
#[cfg_attr(not(windows), allow(dead_code))] // nothing makes an event there, the recorder's handling of them is shared
pub(crate) enum InputEvent {
    Button { pressed: bool, t_ns: i64 },
    Key { code: u32, pressed: bool, t_ns: i64 },
}

#[cfg(windows)]
use win::hooks::Capture as InputCapture;

#[cfg(windows)]
fn input_capture() -> Option<InputCapture> {
    InputCapture::start()
}

#[cfg(not(any(target_os = "linux", windows)))]
struct InputCapture;

#[cfg(not(any(target_os = "linux", windows)))]
impl InputCapture {
    fn take(&self) -> Vec<InputEvent> {
        Vec::new()
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn input_capture() -> Option<InputCapture> {
    None
}

static SIGNALLED: AtomicBool = AtomicBool::new(false);

/// Whether a signal asked the recordings to stop, see `stop_on_signals`.
pub fn signalled() -> bool {
    SIGNALLED.load(Relaxed)
}

/// Makes SIGINT and SIGTERM stop every recording of this process as `Recorder::stop`
/// does, so the file is finished and nothing is left behind. For the CLI; a window
/// that wants to keep its own signal handling does not call this.
pub fn stop_on_signals() {
    #[cfg(unix)]
    {
        extern "C" fn on_signal(_: libc::c_int) {
            SIGNALLED.store(true, Relaxed);
        }
        let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        // SAFETY: the handler only stores into an atomic, which is async-signal-safe.
        unsafe {
            libc::signal(libc::SIGINT, handler);
            libc::signal(libc::SIGTERM, handler);
        }
    }
}

/// Unisic_<date>_<time>.<ext>, the original's default name, in `folder` or else the
/// captures folder.
pub fn default_path(output: Output, folder: Option<PathBuf>) -> Result<PathBuf, String> {
    let dir = folder.or_else(unisic_capture::default_folder).ok_or("no pictures folder")?;
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stem = jiff::Zoned::now().strftime("Unisic_%Y-%m-%d_%H-%M-%S").to_string();
    let mut n = 0;
    loop {
        let name = if n == 0 { format!("{stem}.{}", output.extension()) } else { format!("{stem}-{n}.{}", output.extension()) };
        let path = dir.join(name);
        if !path.exists() {
            return Ok(path);
        }
        n += 1;
    }
}

/// The frame `at` seconds into the recording at `file` for its thumbnail, at most 960 wide:
/// no image decoder reads MP4 or WebM, so ffmpeg extracts it. None when it cannot (30 s at most).
pub fn poster(file: &Path, at: f64) -> Option<unisic_capture::Image> {
    // An ffmpeg before 9 reads no animated WebP: its first frame comes from the image crate.
    if Output::from_path(file) == Some(Output::WebP) {
        let image = unisic_capture::image::open(file).ok()?;
        return Some(if image.width() > 960 { image.thumbnail(960, u32::MAX) } else { image }.into_rgba8());
    }
    let scratch = Scratch::new().ok()?;
    let png = scratch.0.join("poster.png");
    let args = strings(&["-i", &file.to_string_lossy(), "-ss", &format!("{at:.3}"), "-frames:v", "1", "-vf", "scale='min(960,iw)':-2", &png.to_string_lossy()]);
    let mut child = ffmpeg::Child::spawn(&args, Stdio::null(), &scratch.0.join("poster.log")).ok()?;
    let began = Instant::now();
    loop {
        match child.poll() {
            Some(ended) => break ended.ok()?,
            None if began.elapsed() > Duration::from_secs(30) => return None,
            None => thread::sleep(Duration::from_millis(10)),
        }
    }
    Some(unisic_capture::image::open(&png).ok()?.into_rgba8())
}

/// Where the intermediates go: gigabytes, so the cache folder on disk, never /tmp (often RAM).
/// Whether raw samples in ffmpeg's `format` hold a sample above -60 dBFS. An application
/// stream sends zeros, not the silent flag, while its session counts as playing.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn audible(packet: &[u8], format: &str) -> bool {
    const FLOOR: f64 = 0.001;
    match format {
        "f32le" => packet.chunks_exact(4).any(|b| f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]]).abs()) > FLOOR),
        "s16le" => packet.chunks_exact(2).any(|b| f64::from(i16::from_le_bytes([b[0], b[1]]).unsigned_abs()) > FLOOR * 32768.),
        "s24le" => packet.chunks_exact(3).any(|b| f64::from((i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8).unsigned_abs()) > FLOOR * 8_388_608.),
        "s32le" => packet.chunks_exact(4).any(|b| f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]]).unsigned_abs()) > FLOOR * 2_147_483_648.),
        _ => packet.iter().any(|&b| b != 0),
    }
}

#[test]
fn audible_reads_the_level() {
    let f32s = |v: f32| [v, -v].iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    assert!(!audible(&f32s(0.0005), "f32le") && audible(&f32s(0.01), "f32le"));
    assert!(!audible(&[16, 0, 240, 255], "s16le") && audible(&[0, 1, 0, 0], "s16le"));
    assert!(!audible(&[0; 6], "s24le") && audible(&[0, 0, 0x80, 0, 0, 0], "s24le"));
    assert!(!audible(&[0; 8], "s32le") && audible(&[0, 0, 0, 1], "s32le"));
}

pub(crate) fn cache_root() -> Result<PathBuf, String> {
    unisic_log::paths::cache_dir().ok_or_else(|| "no cache folder".to_string())
}

/// One recording's scratch folder, removed with everything in it on drop.
struct Scratch(PathBuf);

/// A ring that keeps the session must not take the session with it when it ends by an
/// error: unless told the session is settled, this moves the segments aside.
struct SessionGuard<'a> {
    dir: &'a Path,
    shared: &'a Shared,
    settled: bool,
}

impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        // A cancelled ring is discarded, as the user asked.
        if !self.settled && !self.shared.aborted() {
            *self.shared.kept.lock().unwrap() = replay::keep_failed(self.dir);
        }
    }
}

impl Scratch {
    fn new() -> Result<Self, String> {
        Self::at(&cache_root()?)
    }

    fn at(root: &Path) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        sweep(root);
        let dir = root.join(format!("rec-{}-{}", std::process::id(), NEXT.fetch_add(1, Relaxed)));
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.0.join(replay::KEPT_MARKER).exists() {
            return;
        }
        let _ = fs::remove_dir_all(&self.0);
        // The hidden folder a session ring made in the user's sessions folder, once empty.
        if let Some(base) = self.0.parent().filter(|b| b.file_name().is_some_and(|n| n == ".unisic-ring")) {
            let _ = fs::remove_dir(base);
        }
    }
}

/// Removes the scratch folders of processes that died without cleaning up (SIGKILL, a
/// crash). A folder is stale when no process has its pid; a live recording of another
/// instance keeps its own.
fn sweep(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix("rec-")).and_then(|n| n.split('-').next()?.parse::<u32>().ok()) else {
            continue;
        };
        if pid != std::process::id() && !unisic_settings::alive(pid) && !entry.path().join(replay::KEPT_MARKER).exists() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The output file, removed again unless the recording got as far as `keep`.
struct Partial<'a>(&'a Path, bool);

impl Drop for Partial<'_> {
    fn drop(&mut self) {
        if !self.1 {
            let _ = fs::remove_file(self.0);
        }
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

/// GifRecorder's failures: the user reads `said`, the log keeps what the program printed.
fn logged(said: &'static str) -> impl Fn(String) -> String {
    move |e| {
        unisic_log::error(e);
        said.into()
    }
}

/// Waits for `child`; None when the recording was aborted meanwhile (the guard kills it).
fn wait(mut child: ffmpeg::Child, shared: &Shared) -> Result<Option<()>, String> {
    loop {
        if shared.aborted() {
            return Ok(None);
        }
        if let Some(ended) = child.poll() {
            return ended.map(Some);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// How long a stopped encoder may make no progress before it is given up on:
/// GifRecorder::stopWatchdogTick's 25 s, UNISIC_STOP_STALL_MS to shorten.
fn stall() -> Duration {
    let ms = std::env::var("UNISIC_STOP_STALL_MS").ok().and_then(|v| v.parse().ok()).filter(|&ms| ms > 0);
    Duration::from_millis(ms.unwrap_or(25_000))
}

/// Writes all of `bytes` to the encoder. False when it took nothing for `stall` after a
/// stop, or at all after an abort: a wedged encoder must not hold the stop for ever.
fn feed(stdin: &mut std::process::ChildStdin, bytes: &[u8], shared: &Shared, stall: Duration) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let (mut rest, mut since) = (bytes, Instant::now());
        while !rest.is_empty() {
            match stdin.write(rest) {
                Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
                Ok(n) => (rest, since) = (&rest[n..], Instant::now()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if shared.aborted() {
                        return Ok(false);
                    }
                    if !shared.stopping() {
                        since = Instant::now();
                    } else if since.elapsed() >= stall {
                        return Ok(false);
                    }
                    let mut fd = libc::pollfd { fd: stdin.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
                    // SAFETY: one valid pollfd for the length of the call.
                    unsafe { libc::poll(&mut fd, 1, 50) };
                }
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }
    #[cfg(not(unix))]
    {
        let _ = (shared, stall);
        stdin.write_all(bytes).map(|()| true)
    }
}

/// The pipe to the encoder answers a full buffer with WouldBlock, which `feed` waits out.
fn unblock(stdin: &std::process::ChildStdin) {
    #[cfg(unix)]
    // SAFETY: fcntl on a descriptor this process owns; the flag is the pipe end's alone.
    unsafe {
        use std::os::fd::AsRawFd;
        let flags = libc::fcntl(stdin.as_raw_fd(), libc::F_GETFL);
        libc::fcntl(stdin.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    let _ = stdin;
}

/// Waits for the recording encoder after its input closed. ffmpeg can wedge and never see
/// the end (a pulse input whose PipeWire link died, a FIFO nobody opened): when `temp`
/// stops growing for `stall` it is killed, and what it wrote is used anyway. ffmpeg reads
/// a Matroska file without its trailer back to the last complete cluster, which beats
/// throwing the recording away; the same goes for an encoder that exits with an error.
fn drain(mut child: ffmpeg::Child, temp: &Path, stall: Duration, shared: &Shared) -> Result<Option<()>, String> {
    let size = || fs::metadata(temp).map_or(0, |m| m.len());
    let (mut seen, mut since) = (size(), Instant::now());
    let ended = loop {
        if shared.aborted() {
            return Ok(None);
        }
        if let Some(ended) = child.poll() {
            break ended.map_err(|e| (e, child.code().map_or_else(|| tr("Recording encoder crashed").into(), |code| arg(tr("Recording encoder failed (code %1)"), &[&code]))));
        }
        if size() != seen {
            (seen, since) = (size(), Instant::now());
        } else if since.elapsed() >= stall {
            let e = format!("the encoder made no progress for {} s after the stop", stall.as_secs());
            break Err((e, tr("Recording encoder hung and nothing could be salvaged").into()));
        }
        thread::sleep(Duration::from_millis(10));
    };
    drop(child);
    match ended {
        Err((e, _)) if size() > 0 => {
            unisic_log::error(format_args!("{e}; converting what it wrote"));
            Ok(Some(()))
        }
        Err((e, said)) => {
            unisic_log::error(e);
            Err(said)
        }
        Ok(()) => Ok(Some(())),
    }
}

fn make_fifo(path: &Path) -> Result<(), String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: `name` is a valid NUL-terminated path for the length of the call.
        if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
            return Err(format!("{}: {}", path.display(), std::io::Error::last_os_error()));
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    Err(format!("{}: application audio is not captured on this system", path.display()))
}

/// GifRecorder::kHoldKeepaliveMs: a held picture is sent again at most this far apart.
const KEEPALIVE_MS: u64 = 250;

/// Whether this tick writes a frame: anything new, else a keepalive once the last write
/// (`last_pts`, ms on the recording's clock) is that old.
fn must_write(changed: bool, wall: Duration, last_pts: Option<u64>) -> bool {
    changed || last_pts.is_none_or(|last| wall.as_millis() as u64 >= last + KEEPALIVE_MS)
}

/// Says who held the picture up: ffmpeg stops reading the sound while no picture comes, so a
/// long hold is heard in the file.
fn log_hold(who: &str, held: Duration) {
    if held >= Duration::from_secs(1) {
        unisic_log::warn(&format!("recording: {who} held the picture up for {} ms", held.as_millis()));
    }
}

/// Sleeps until the next tick. Whole ticks missed under backpressure are dropped, not made
/// up: the timestamps carry the time.
fn pace(next: &mut Instant, period: Duration, dropped: &mut u64) {
    *next += period;
    let now = Instant::now();
    if *next > now {
        thread::sleep(*next - now);
    } else {
        let behind = ((now - *next).as_nanos() / period.as_nanos()) as u32;
        *dropped += u64::from(behind);
        *next += period * behind;
    }
}

fn run(
    shared: &Shared,
    open: impl FnOnce() -> Result<Box<dyn FrameSource>, String>,
    output: Output,
    path: &Path,
    options: &Options,
) -> Result<Option<Finished>, String> {
    // Before the source: a share dialog answered for nothing is worse than an early no.
    ffmpeg::find()?;
    let replay = output == Output::Replay;
    // Also before the source: a folder that is not there would only show after the whole recording.
    if replay {
        fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
    } else if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty() && !d.is_dir()) {
        return Err(arg(tr("%1 is not a folder"), &[&dir.display()]));
    }
    let path_str = |p: &Path| p.to_string_lossy().into_owned();
    // The first question of a run which hardware encoder works can take seconds: asked while
    // the source opens and counts down.
    let webm = output == Output::WebM;
    let asked = (webm || options.encode_once && output == Output::Mp4).then(|| {
        let (choice, (answer, asked)) = (options.video_encoder.clone(), std::sync::mpsc::channel());
        thread::spawn(move || answer.send(if webm { ffmpeg::resolve_encoder(&choice, true, (1920, 1080)) } else { replay::hardware_encoder(&choice, (1920, 1080)) }));
        asked
    });

    let mut source = match open() {
        Err(_) if shared.aborted() || shared.stopping() => return Ok(None),
        opened => opened?,
    };
    let hides_own_windows = source.hides_own_windows();
    shared.hides_own_windows.store(1 + u8::from(hides_own_windows), Relaxed);
    let mut frame = Frame::default();
    let waiting = Instant::now();
    while !source.latest(&mut frame)? {
        if shared.aborted() || shared.stopping() {
            return Ok(None);
        }
        if waiting.elapsed() > Duration::from_secs(15) {
            unisic_log::error(format_args!("{} sent no frame in 15 s", source.name()));
            return Err(arg(tr("%1 sent no frame in 15 s"), &[&source.name()]));
        }
        thread::sleep(Duration::from_millis(5));
    }
    shared.size.store(u64::from(frame.width) << 32 | u64::from(frame.height), Relaxed);
    if options.countdown_secs > 0 || options.hold {
        shared.set(Phase::Armed);
        while !shared.commit.load(Relaxed) {
            if shared.aborted() || shared.stopping() {
                return Ok(None);
            }
            // Keeps the newest picture: the first one recorded must not show the countdown.
            source.latest(&mut frame)?;
            thread::sleep(Duration::from_millis(5));
        }
    }
    let (width, height, format) = (frame.width, frame.height, frame.format);
    let frame_bytes = width as usize * height as usize * 4;
    if frame_bytes == 0 || frame.data.len() != frame_bytes {
        eprintln!("unisic-record: {} sent a bad first frame ({width}x{height}, {} bytes)", source.name(), frame.data.len());
        return Err(tr("PipeWire returned an invalid stream size").into());
    }

    // Only now: a recording given up while its source opens must leave nothing to clean.
    // A session ring grows to tens of GB: it lives on the sessions disk (hidden, so that
    // folder shows recordings only), or in the cache when that folder cannot be made.
    let session = options.keep_session.as_deref().filter(|_| replay);
    let scratch = match session.and_then(|dir| Scratch::at(&std::path::absolute(dir).ok()?.join(".unisic-ring")).ok()) {
        Some(scratch) => scratch,
        None => Scratch::new()?,
    };
    let mut session_guard = session.map(|_| SessionGuard { dir: &scratch.0, shared, settled: false });
    let (intermediate, palette, log) = (scratch.0.join("rec.mkv"), scratch.0.join("palette.png"), scratch.0.join("ffmpeg.log"));
    let fps = options.fps(output);
    let limit = options.max_duration(output);
    // Declared before the encoder, so they outlive it: the audio ends when they do, and
    // ffmpeg would cut the file there (-shortest).
    #[cfg(windows)]
    let (sound, _captures, app_slots) = if output.animation() || !options.audio.any() { (audio::Plan::default(), Vec::new(), None) } else { audio::open_plan(&options.audio, ffmpeg::shortest_buf(), &shared.problems)? };
    #[cfg(not(windows))]
    let sound = if output.animation() || !options.audio.any() {
        audio::Plan::default()
    } else {
        // The output devices as they are now; one plugged in later is not recorded.
        let monitors = if options.audio.system { audio::output_monitors(&audio::nodes()) } else { Vec::new() };
        audio::plan(&options.audio, &monitors, audio::app_list_available(), &scratch.0, ffmpeg::shortest_buf())
    };
    for fifo in &sound.slots {
        make_fifo(fifo)?;
    }
    // The encoder that writes the file's own picture while it records, "" for x264; None
    // records the lossless intermediate. No answer yet, or a frame the encoder does not take:
    // software, not a recording that starts late. A WebM waits longer: the first answer of a
    // run took 1.1 s beside a busy processor, and the lossless route stutters just there.
    let once = asked.and_then(|asked| {
        let hw = asked.recv_timeout(Duration::from_secs(if webm { 3 } else { 1 })).ok().filter(|id| ffmpeg::hw_fits(id, (width, height))).unwrap_or("");
        (!webm || hw == "av1-nvenc").then_some(hw)
    });
    // Two queued packets: each is a whole raw frame, and ffmpeg's default queue would hold a gigabyte at 4K.
    let mut args = strings(&["-f", "matroska", "-thread_queue_size", "2", "-i", "-"]);
    args.extend(sound.inputs.iter().cloned());
    args.extend(if replay {
        let hw = replay::hardware_encoder(&options.video_encoder, (width, height));
        // x264 at its fastest preset needs half as much again for the same picture (a 1440p game: VMAF 92 both).
        let ceiling = ffmpeg::ceiling_kbps((width, height), fps.into(), options.video_quality_percent).map(|c| if hw.is_empty() { c * 3 / 2 } else { c });
        // Which one runs is the first question when a ring misbehaves.
        eprintln!("unisic-record: instant replay encodes with {}, {}", if hw.is_empty() { "software" } else { hw }, ceiling.map_or("no ceiling".into(), |c| format!("at most {c} kbit/s")));
        ffmpeg::with_ceiling(replay::video_args(options.video_quality_percent, hw), ceiling)
    } else if let Some(hw) = once {
        eprintln!("unisic-record: encoding once, with {}", if hw.is_empty() { "software" } else { hw });
        let mut args = replay::video_args(options.video_quality_percent, hw);
        args.extend(strings(&replay::KEYFRAMES));
        args
    } else {
        ffmpeg::lossless_args(true)
    });
    if !sound.filters.is_empty() {
        args.extend(["-filter_complex".to_string(), sound.filters.join(";")]);
    }
    // The timestamps are ours; without this the muxer resamples them to a constant rate.
    args.extend(strings(&["-map", "0:v", "-fps_mode", "passthrough"]));
    args.extend(sound.output.iter().cloned());
    if replay {
        // A session ring lists the longest clip there is: the clip length can grow while it runs.
        let (segments, seconds) = if session.is_some() { (replay::SESSION_SECS as usize / 2 + 2, 3600) } else { (replay::segment_count(options.replay_secs), options.replay_secs) };
        args.extend(replay::muxer_args(&scratch.0, segments, seconds));
        let ring = replay::Ring { dir: scratch.0.clone(), segments, seconds, level: options.level, tracks: sound.tracks.clone(), session_dir: session.map(Path::to_path_buf) };
        *shared.ring.lock().unwrap() = Some(ring);
    } else {
        // A cluster reaches the file once it is over: an encoder that dies costs a second, not five.
        args.extend(strings(&["-cluster_time_limit", "1000", "-flush_packets", "1"]));
        args.push(path_str(&intermediate));
    }
    let mut encoder = ffmpeg::Child::spawn(&args, Stdio::piped(), &log)?;
    // Fills the FIFOs ffmpeg opens for reading, silence until an application plays.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let app_audio = (!sound.slots.is_empty()).then(|| app_tracks::AppTracks::start(&sound.slots, &options.audio.apps, sound.tracks.labels.clone(), &scratch.0));
    // On macOS the system sound is the first slot (audio::plan), filled by ScreenCaptureKit.
    #[cfg(target_os = "macos")]
    let system_sound = match &app_audio {
        Some(tracks) if options.audio.system => Some(mac::SystemSound::start(tracks.feed(0))?),
        _ => None,
    };
    let mut stdin = encoder.stdin().ok_or("ffmpeg has no stdin")?;
    let died = |encoder: &mut ffmpeg::Child, e: std::io::Error| {
        // Its pipe breaks a moment before it can be reaped with its exit code.
        let ended = (0..100).find_map(|_| encoder.poll().or_else(|| { thread::sleep(Duration::from_millis(10)); None }));
        unisic_log::error(format_args!("writing to ffmpeg: {e}; {}", ended.and_then(Result::err).unwrap_or_default()));
        encoder.code().map_or_else(|| tr("Recording encoder crashed").into(), |code| arg(tr("Recording encoder stopped unexpectedly (code %1)"), &[&code]))
    };
    if let Err(e) = stdin.write_all(&mkv::header(width, height, format.fourcc(), fps)) {
        return Err(died(&mut encoder, e));
    }
    unblock(&stdin);
    shared.encoder.store(encoder.id(), Relaxed);
    let stall = stall();

    shared.set(Phase::Recording);
    // The first recording of a run would try the hardware encoders only at its stop, and the
    // file would wait for them. Asked now, the answer is remembered by then.
    if !replay && !output.animation() && once.is_none() {
        let choice = options.video_encoder.clone();
        thread::spawn(move || ffmpeg::resolve_encoder(&choice, webm, (width, height)));
    }
    let period = Duration::from_secs(1) / fps;
    let mut started = Instant::now();
    let mut next = started;
    let (mut dropped, mut fresh) = (0u64, 1u64);
    // Paused spans on the file's clock. The sampler keeps writing the frozen picture and the
    // sound keeps flowing, so both stay in step through the gap; the spans are cut from both afterwards.
    let (mut pauses, mut pause_began, mut paused_total) = (Vec::<(Duration, Duration)>::new(), None::<Duration>, Duration::ZERO);
    let (mut frames, mut last_pts, mut note) = (0u64, None::<u64>, None);
    let mut pointer = options.drawn_pointer(source.pointer_apart()).map(overlay::Pointer::new);
    let mut keys = options.keystrokes.then(|| overlay::Keystrokes::new(options.keystroke_colors));
    // Most users may not read the input devices: then there are no ripples and no badge, and that is no error.
    let input = if keys.is_some() || pointer.as_ref().is_some_and(|p| p.style.ripple) { input_capture() } else { None };
    let (mut painted, mut pointer_samples) = (Vec::new(), 0u64);
    let mut incoming = Frame::default();
    // GifRecorder::buildReplayStamp: built for the frame's size, again when its version moves.
    let mut mark = None::<(u64, (u32, u32), Option<(overlay::Sprite, [i32; 2])>)>;
    let mut recorded = Duration::ZERO;
    // GifRecorder::m_holdDirty: something drawn over the held picture changed since the last write.
    let (mut dirty, mut held_back, mut last_own) = (true, false, None);
    loop {
        if shared.aborted() {
            return Ok(None);
        }
        let wall = started.elapsed();
        // The ring records continuously: a pause would be a hole in every clip.
        let asked = shared.paused.lock().unwrap().filter(|_| !replay);
        let paused = asked.is_some();
        match (asked, pause_began) {
            (Some(at), None) => {
                // From the request, not from this tick: a tick held up by the encoder or the
                // source would record on past the pause.
                let after = pauses.last().map_or(Duration::ZERO, |p| p.1);
                pause_began = Some(at.saturating_duration_since(started).clamp(after.min(wall), wall));
                shared.set(Phase::Paused);
            }
            (None, Some(began)) => {
                pauses.push((began, wall));
                paused_total += wall - began;
                pause_began = None;
                shared.set(Phase::Recording);
            }
            _ => {}
        }
        let active = pause_began.unwrap_or(wall) - paused_total;
        let ending = shared.stopping() || limit.is_some_and(|limit| active >= limit);
        if ending {
            // Stopped while paused: the frozen tail is cut like any other pause.
            pauses.extend(pause_began.map(|began| (began, wall)));
            // GifRecorder::stop samples once more: the file ends at the stop, not at the last keepalive.
            // A stop before the first frame still writes that one: ffmpeg fails on an empty stream.
            if !held_back && frames > 0 {
                break;
            }
            dirty = true;
        }
        let mut fresh_now = frames == 0;
        // The first frame is the one the wait above already took; a paused recording repeats the last.
        if frames > 0 && !paused {
            let asked = Instant::now();
            let got = source.latest(&mut incoming);
            log_hold(source.name(), asked.elapsed());
            match got {
                // GifRecorder::sampleFrame: the intermediate has one size, so a resized
                // window holds the last good picture until it has that size again.
                Ok(true) if (incoming.width, incoming.height, incoming.format) == (width, height, format) && incoming.data.len() == frame_bytes => {
                    std::mem::swap(&mut frame, &mut incoming);
                    fresh += 1;
                    fresh_now = true;
                }
                Ok(_) => {}
                Err(e) => {
                    note = Some(format!("{} ended: {e}", source.name()));
                    break;
                }
            }
        }
        for event in input.iter().flat_map(|i| i.take()) {
            match event {
                // A click in a pause would ripple at the place the pointer froze.
                InputEvent::Button { pressed: true, t_ns } if !paused => pointer.iter_mut().for_each(|p| p.click(t_ns)),
                InputEvent::Button { .. } => {}
                // A badge armed in a pause would pop up half faded after the cut. Releases
                // pass, or a modifier held across the pause would stick.
                InputEvent::Key { code, pressed, t_ns } if !(paused && pressed) => keys.iter_mut().for_each(|k| k.key(code, pressed, t_ns)),
                InputEvent::Key { .. } => {}
            }
        }
        // The pointer freezes with the picture in a pause, or it would jump across the cut.
        if let (Some(pointer), false) = (&mut pointer, paused) {
            for sample in source.pointer() {
                pointer_samples += 1;
                pointer.feed(sample);
            }
        }
        let now_ns = overlay::now_ns();
        if let Some(stamp) = &options.stamp {
            let key = (stamp.version.load(Relaxed), (frame.width, frame.height));
            if mark.as_ref().is_none_or(|m| (m.0, m.1) != key) {
                mark = Some((key.0, key.1, (stamp.build)(frame.width, frame.height)));
                dirty = true;
            }
        }
        let mark_sprite = mark.as_ref().and_then(|m| m.2.as_ref());
        let own_frame = if hides_own_windows { *shared.own_frame.lock().unwrap() } else { None };
        if own_frame != last_own {
            (last_own, dirty) = (own_frame, true);
        }
        let animated = pointer.as_ref().is_some_and(|p| p.has_content(now_ns)) || keys.as_ref().is_some_and(|k| k.has_content(now_ns));
        shared.elapsed_ms.store(active.as_millis() as u64, Relaxed);
        held_back = !must_write(fresh_now || animated || dirty || paused, wall, last_pts);
        if held_back {
            // A still picture the encoder already has: GifRecorder::sampleFrame sends it again
            // only as a keepalive, which keeps segments, keyframes and the sound moving.
            pace(&mut next, period, &mut dropped);
            continue;
        }
        let draw = own_frame.is_some() || mark_sprite.is_some() || animated;
        if draw {
            // On a copy: the frame is held and written again while the source has nothing newer.
            painted.clone_from(&frame.data);
            std::mem::swap(&mut painted, &mut frame.data);
            // Under the mark, the pointer and the badge, as compositeCursorOverlay paints it first.
            if let Some(own_frame) = &own_frame {
                own_frame.paint(&mut frame);
            }
            // Under the pointer and the badge, as the original paints it first.
            if let Some((sprite, at)) = mark_sprite {
                overlay::blit(&mut frame, sprite, at[0], at[1], 1.);
            }
            pointer.iter_mut().for_each(|p| p.paint(&mut frame, now_ns));
            keys.iter_mut().for_each(|k| k.paint(&mut frame, now_ns));
            std::mem::swap(&mut painted, &mut frame.data);
        }
        // Strictly rising: two frames on one millisecond would collapse into one.
        let pts = (wall.as_millis() as u64).max(last_pts.map_or(0, |p| p + 1));
        let picture = if draw { &painted } else { &frame.data };
        let asked = Instant::now();
        let written = feed(&mut stdin, &mkv::frame_header(pts, frame_bytes), shared, stall).and_then(|all| Ok(all && feed(&mut stdin, picture, shared, stall)?));
        // The first write waits for ffmpeg to come up.
        if frames > 0 {
            log_hold("the encoder", asked.elapsed());
        }
        match written {
            Ok(true) => {}
            // The loop's head ends it: an abort drops the recording, a stop keeps what was encoded.
            Ok(false) => {
                if !shared.aborted() {
                    unisic_log::error(format_args!("the encoder took nothing for {} ms after the stop; killing it and converting what it wrote", stall.as_millis()));
                    encoder.kill();
                }
                continue;
            }
            Err(e) => {
                let said = died(&mut encoder, e);
                // What it wrote until then is still a recording: `drain` hands it on. The
                // ring's segments go with its session, as before.
                if replay || frames == 0 || fs::metadata(&intermediate).map_or(true, |m| m.len() == 0) {
                    return Err(said);
                }
                note = Some(said);
                break;
            }
        }
        (frames, last_pts, recorded) = (frames + 1, Some(pts), active);
        // An overlay that just ended still needs one clean frame after it.
        dirty = animated;
        if ending {
            break;
        }
        if frames == 1 {
            // The first write waits for ffmpeg to come up; the clock starts when it has.
            started = Instant::now();
            next = started;
        }
        pace(&mut next, period, &mut dropped);
    }

    shared.set(Phase::Encoding);
    shared.encoder.store(0, Relaxed);
    drop(source);
    drop(input);
    #[cfg(target_os = "macos")]
    drop(system_sound);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    drop(app_audio);
    // The slots' tracks are named for good: what they heard until now.
    #[cfg(windows)]
    drop(app_slots);
    drop(stdin); // EOF: the encoder flushes and exits
    if replay {
        // A save still copying keeps its segments: it holds the lock until it is done.
        let ring = shared.ring.lock().unwrap().take();
        drop(shared.saving.lock());
        let (Some(ring), Some(guard)) = (ring, &mut session_guard) else { return Ok(None) };
        // The whole session: the encoder closes its last segment first.
        if drain(encoder, &scratch.0.join("ring.txt"), stall, shared)?.is_none() {
            return Ok(None);
        }
        let game = shared.game.lock().unwrap().clone();
        let marks = std::mem::take(&mut *shared.marks.lock().unwrap());
        let exported = ring.export_session(&game, &marks, recorded.as_secs_f64(), &shared.abort);
        // Exported, empty, or kept aside by the export itself.
        guard.settled = true;
        let Some(file) = exported? else { return Ok(None) };
        let bytes = fs::metadata(&file).map_err(|e| format!("{}: {e}", file.display()))?.len();
        return Ok(Some(Finished { path: file, output, width, height, bytes, duration: recorded + period, frames, fresh, dropped, pointer_samples, note }));
    }
    if drain(encoder, &intermediate, stall, shared)?.is_none() {
        return Ok(None);
    }
    let mut input = path_str(&intermediate);
    if !pauses.is_empty() {
        let cut = scratch.0.join("rec.cut.mkv");
        let spans: Vec<(f64, f64)> = pauses.iter().map(|(from, to)| (from.as_secs_f64(), to.as_secs_f64())).collect();
        let args = ffmpeg::pause_excise_args(&input, &path_str(&cut), &spans, sound.has_audio());
        if wait(ffmpeg::Child::spawn(&args, Stdio::null(), &log)?, shared).map_err(logged(tr("Removing the paused sections failed")))?.is_none() {
            return Ok(None);
        }
        let _ = fs::remove_file(&intermediate);
        input = path_str(&cut);
    }
    let mut partial = Partial(path, false);
    let mut software = None;
    let passes: Vec<Vec<String>> = if output == Output::Gif {
        // Two commands, not one split graph: palettegen holds every frame until EOF, gigabytes for a long recording.
        vec![
            strings(&["-i", &input, "-vf", &ffmpeg::gif_palette_gen(fps, options.gif_quality, options.level), &path_str(&palette)]),
            strings(&["-i", &input, "-i", &path_str(&palette), "-lavfi", &ffmpeg::gif_palette_use(fps, options.gif_quality, options.level), &path_str(path)]),
        ]
    } else if output == Output::WebP {
        let mut args = strings(&["-i", &input]);
        args.extend(ffmpeg::webp_args(fps, options.gif_quality, trim::webp_most(options.level)));
        args.push(path_str(path));
        vec![args]
    } else if once.is_some() && pauses.is_empty() {
        let mut args = strings(&["-i", &input]);
        args.extend(replay::copy_args(webm, &sound.tracks.finals(), options.level, path));
        vec![args]
    } else {
        let build = |encoder: &str| {
            let mut args = strings(&["-i", &input]);
            args.extend(ffmpeg::video_args(webm, options.video_quality_percent, encoder));
            if sound.has_audio() {
                args.extend(strings(&["-map", "0:v:0"]));
                args.extend(audio::final_args(webm, &sound.tracks.finals()));
            }
            trim::at_level(&mut args, options.level);
            args.push(path_str(path));
            args
        };
        let encoder = ffmpeg::resolve_encoder(&options.video_encoder, webm, (width, height));
        if encoder != "software" {
            software = Some(build("software"));
        }
        vec![build(encoder)]
    };
    let failed = match output {
        Output::Gif => tr("GIF conversion failed"),
        Output::WebP => tr("WebP conversion failed"),
        _ => tr("Video conversion failed"),
    };
    for args in passes {
        let mut ended = wait(ffmpeg::Child::spawn(&args, Stdio::null(), &log)?, shared);
        // A hardware encoder that passed its probe can still fail on this frame or a busy
        // session: software once, while the lossless intermediate is still there.
        if let Err(e) = &ended && let Some(args) = software.take() {
            eprintln!("unisic-record: {e}");
            ended = wait(ffmpeg::Child::spawn(&args, Stdio::null(), &log)?, shared);
        }
        if ended.map_err(logged(failed))?.is_none() {
            return Ok(None);
        }
    }
    let bytes = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    partial.1 = true;
    Ok(Some(Finished {
        path: std::path::absolute(path).unwrap_or_else(|_| path.into()),
        output,
        width,
        height,
        bytes,
        duration: recorded + period,
        frames,
        fresh,
        dropped,
        pointer_samples,
        note,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use source::PixelFormat;

    /// A moving bar, a new frame on every call.
    struct Bars(u32);

    impl FrameSource for Bars {
        fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
            (frame.width, frame.height, frame.format) = (64, 48, PixelFormat::Bgrx);
            frame.data.clear();
            for _y in 0..48 {
                for x in 0..64 {
                    frame.data.extend_from_slice(if x == self.0 % 64 { &[255, 255, 255, 0] } else { &[40, 20, 10, 0] });
                }
            }
            self.0 += 1;
            Ok(true)
        }

        fn name(&self) -> &'static str {
            "bars"
        }
    }

    /// Noise the lossless intermediate cannot shrink: ffmpeg writes to the file within a few frames.
    #[cfg(target_os = "linux")]
    struct Noise(u64);

    #[cfg(target_os = "linux")]
    impl FrameSource for Noise {
        fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
            (frame.width, frame.height, frame.format) = (320, 240, PixelFormat::Bgrx);
            frame.data.clear();
            for _ in 0..320 * 240 / 2 {
                self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                frame.data.extend_from_slice(&self.0.to_le_bytes());
            }
            Ok(true)
        }

        fn name(&self) -> &'static str {
            "noise"
        }
    }

    /// One color, in a frame every hardware encoder takes.
    #[cfg(target_os = "linux")]
    struct Plain;

    #[cfg(target_os = "linux")]
    impl FrameSource for Plain {
        fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
            (frame.width, frame.height, frame.format) = (320, 240, PixelFormat::Bgrx);
            frame.data = [30, 90, 200, 0].repeat(320 * 240);
            Ok(true)
        }

        fn name(&self) -> &'static str {
            "plain"
        }
    }

    /// Bars from a source that leaves the app's own windows out, as KWin's screencast.
    struct Hiding(Bars);

    impl FrameSource for Hiding {
        fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
            self.0.latest(frame)
        }

        fn name(&self) -> &'static str {
            "hiding"
        }

        fn hides_own_windows(&self) -> bool {
            true
        }
    }

    /// A source that says when it was asked for its second frame and takes 1.5 s over each from then on.
    struct Slow(Bars, Arc<AtomicBool>);

    impl FrameSource for Slow {
        fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
            // Not the frame the recorder waits for before its clock starts.
            if self.0.0 > 0 {
                self.1.store(true, Relaxed);
                thread::sleep(Duration::from_millis(1500));
            }
            self.0.latest(frame)
        }

        fn name(&self) -> &'static str {
            "slow"
        }
    }

    /// Bars at half the size from the sixth frame on: a window resized while it is recorded.
    struct Resized(Bars);

    impl FrameSource for Resized {
        fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
            self.0.latest(frame)?;
            if self.0.0 > 5 {
                (frame.width, frame.height) = (32, 24);
                frame.data.truncate(32 * 24 * 4);
            }
            Ok(true)
        }

        fn name(&self) -> &'static str {
            "resized"
        }
    }

    #[test]
    fn a_held_picture_is_written_only_as_a_keepalive() {
        let ms = Duration::from_millis;
        assert!(must_write(false, ms(0), None), "the first frame");
        assert!(!must_write(false, ms(249), Some(0)));
        assert!(must_write(false, ms(250), Some(0)), "the keepalive");
        assert!(must_write(true, ms(1), Some(0)), "anything new");
    }

    fn scratch_dirs() -> Vec<PathBuf> {
        let mine = format!("rec-{}-", std::process::id());
        fs::read_dir(cache_root().unwrap())
            .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(&mine)).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_direct_grab_draws_the_bare_pointer_without_the_highlight() {
        let bare = Options { include_cursor: true, ..Default::default() };
        assert_eq!(bare.drawn_pointer(false), None, "the compositor embeds it");
        let drawn = bare.drawn_pointer(true).unwrap();
        assert!(drawn.draw_pointer && !drawn.halo && !drawn.ripple);
        let lit = Options { cursor_highlight: true, ..bare };
        assert_eq!(lit.drawn_pointer(false), lit.drawn_pointer(true));
        assert!(lit.drawn_pointer(false).is_some_and(|s| s.halo && s.ripple));
        assert_eq!(Options::default().drawn_pointer(true), None);
    }

    /// Waits until that much is recorded. The recorder's clock runs once ffmpeg is up, which
    /// takes a loaded machine longer than any fixed sleep.
    fn recorded(rec: &Recorder, millis: u64) {
        let began = Instant::now();
        while rec.elapsed() < Duration::from_millis(millis) {
            assert!(began.elapsed() < Duration::from_secs(60), "{:?} of {millis} ms recorded", rec.elapsed());
            thread::sleep(Duration::from_millis(5));
        }
    }

    // One test, because they share the process-wide data folder variable.
    #[test]
    fn records_pauses_limits_aborts_and_cleans_up() {
        if ffmpeg::find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        let dir = std::env::temp_dir().join(format!("unisic-record-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // SAFETY: set before any thread of this test reads it.
        unsafe {
            std::env::set_var("UNISIC_DATA", &dir);
            std::env::set_var("UNISIC_STOP_STALL_MS", "800");
        }
        let options = Options { gif_fps: 30, gif_max_secs: 1, video_fps: 30, ..Default::default() };

        // The duration limit ends a GIF by itself.
        let gif = dir.join("a.gif");
        // With a watermark: the caller's sprite, built for the frame's size, is in the picture.
        let build = |w: u32, h: u32| Some((overlay::Sprite { width: 16, height: 16, data: [0, 255, 0, 255].repeat(256) }, [w as i32 - 24, h as i32 - 24]));
        let marked = Options { stamp: Some(Stamp { build: Arc::new(build), version: Default::default() }), ..options.clone() };
        let done = Recorder::start(|| Ok(Box::new(Bars(0))), Output::Gif, gif.clone(), marked).finish().unwrap().unwrap();
        assert_eq!((done.width, done.height, done.kind()), (64, 48, "gif"));
        // Only what holds on a busy machine too: the limit caps the frames and the length;
        // how many frames a loaded sampler drops below that is not this test's business.
        assert!((2..=31).contains(&done.frames), "{} frames in a second at 30 fps", done.frames);
        assert!(done.duration <= Duration::from_millis(1100), "the limit was a second: {:?}", done.duration);
        assert_eq!(fs::read(&gif).unwrap()[..6], *b"GIF89a");
        assert_eq!(done.bytes, fs::metadata(&gif).unwrap().len());
        assert_eq!(poster(&gif, 0.).map(|p| p.dimensions()), Some((64, 48)));
        let picture = poster(&gif, 0.).unwrap();
        let (in_mark, beside) = (picture.get_pixel(48, 32).0, picture.get_pixel(20, 32).0);
        assert!(in_mark[1] > 200 && in_mark[0] < 60 && beside[1] < 120, "{in_mark:?} in the mark, {beside:?} beside it");
        assert_eq!(poster(&dir.join("missing.mp4"), 0.), None);

        // The same recording as an animated WebP, with the note in it.
        let webp = dir.join("a.webp");
        let held = ffmpeg::NOTE_SWITCH.lock();
        let done = Recorder::start(|| Ok(Box::new(Bars(0))), Output::WebP, webp.clone(), options.clone()).finish().unwrap().unwrap();
        assert_eq!((done.width, done.height, done.kind()), (64, 48, "gif"));
        assert!(done.duration <= Duration::from_millis(1100), "the limit was a second: {:?}", done.duration);
        let bytes = fs::read(&webp).unwrap();
        assert_eq!((&bytes[..4], &bytes[8..16], bytes[20] & 0x0A), (&b"RIFF"[..], &b"WEBPVP8X"[..], 0x0A), "animated, with EXIF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize, bytes.len() - 8);
        drop(held);
        assert_eq!(poster(&webp, 0.).map(|p| p.dimensions()), Some((64, 48)));

        // The app's own region frame is painted in only where the source leaves it out.
        let own = overlay::OwnFrame { rect: [16., 12., 32., 24.], screen_width: 64., accent: [0, 255, 0, 255], contrast: [0, 0, 0, 255] };
        let framed = |hiding: bool| {
            let gif = dir.join(format!("own-{hiding}.gif"));
            let rec = Recorder::start(move || Ok(if hiding { Box::new(Hiding(Bars(0))) as Box<dyn FrameSource> } else { Box::new(Bars(0)) }), Output::Gif, gif.clone(), Options { hold: true, ..options.clone() });
            while rec.phase() == Phase::Starting {
                thread::sleep(Duration::from_millis(5));
            }
            // What decides whether a whole screen gets the REC badge alone.
            assert_eq!(rec.hides_own_windows(), Some(hiding));
            // Held until the commit: every frame recorded has it.
            rec.set_own_frame(Some(own));
            rec.commit();
            rec.finish().unwrap().unwrap();
            let picture = poster(&gif, 0.).unwrap();
            (picture.get_pixel(14, 24).0, picture.get_pixel(24, 24).0)
        };
        let ((band, inside), (bare, _)) = (framed(true), framed(false));
        assert!(band[1] > 200 && band[0] < 60, "{band:?} in the accent band");
        assert!(inside[1] < 120 && bare[1] < 120, "{inside:?} inside the region, {bare:?} where the source shows the real frame");

        // Paused time is not recorded.
        let mp4 = dir.join("b.mp4");
        let rec = Recorder::start(|| Ok(Box::new(Bars(0))), Output::Mp4, mp4.clone(), options.clone());
        // Measured against this thread's own clock, so a slow machine moves both sides.
        let began = std::time::Instant::now();
        recorded(&rec, 400);
        assert_eq!(rec.size(), Some((64, 48)));
        rec.set_paused(true);
        let before = began.elapsed();
        thread::sleep(Duration::from_millis(600));
        assert_eq!(rec.phase(), Phase::Paused);
        let at_pause = rec.elapsed();
        let paused = began.elapsed() - before;
        rec.set_paused(false);
        thread::sleep(Duration::from_millis(300));
        rec.stop();
        let ran = began.elapsed() - paused;
        let done = rec.finish().unwrap().unwrap();
        let slack = Duration::from_millis(100);
        assert!(at_pause <= before + slack, "the clock ran in the pause: {at_pause:?} after {before:?}");
        assert!(done.duration <= ran + slack, "pause was recorded: {:?} of {ran:?}", done.duration);
        assert!(fs::metadata(&mp4).unwrap().len() > 0);

        // Stopped before the first frame was written: a file with that frame, not a failed encoder.
        for encode_once in [false, true] {
            let mp4 = dir.join(format!("short-{encode_once}.mp4"));
            let rec = Recorder::start(|| Ok(Box::new(Bars(0))), Output::Mp4, mp4.clone(), Options { encode_once, ..options.clone() });
            rec.stop();
            assert_eq!(rec.finish().unwrap().unwrap().frames, 1);
            assert_eq!(trim::probe(&mp4).unwrap().width, 64);
        }

        // Encoded once, the live encode is what the file holds; a pause is still cut out.
        let once = Options { encode_once: true, ..options.clone() };
        for (name, pause) in [("once.mp4", false), ("once-paused.mp4", true)] {
            let mp4 = dir.join(name);
            let rec = Recorder::start(|| Ok(Box::new(Bars(0))), Output::Mp4, mp4.clone(), once.clone());
            // A pause that is over before the clock runs leaves nothing to cut.
            recorded(&rec, 200);
            if pause {
                rec.set_paused(true);
                thread::sleep(Duration::from_millis(600));
                rec.set_paused(false);
            }
            thread::sleep(Duration::from_millis(300));
            rec.stop();
            let done = rec.finish().unwrap().unwrap();
            let probe = trim::probe(&mp4).unwrap();
            assert_eq!((probe.width, probe.height), (64, 48));
            assert!((probe.duration - done.duration.as_secs_f64()).abs() < 0.2, "{name}: {} s of {:?}", probe.duration, done.duration);
            // x264 writes its settings into the stream: `subme=0` is the live preset alone.
            if ffmpeg::encoders().contains("libx264") {
                let live = fs::read(&mp4).unwrap().windows(8).any(|w| w == b"subme=0 ");
                assert_eq!(live, !pause, "{name}");
            }
        }

        // A WebM is encoded once where AV1 NVENC works and the frame fits it, whatever
        // `encode_once` says; Bars is under its minimum, and is converted at the stop.
        #[cfg(target_os = "linux")]
        for (name, wide) in [("small.webm", false), ("wide.webm", true)] {
            let webm = dir.join(name);
            let open = move || Ok(if wide { Box::new(Plain) as Box<dyn FrameSource> } else { Box::new(Bars(0)) });
            let rec = Recorder::start(open, Output::WebM, webm.clone(), options.clone());
            recorded(&rec, 1500);
            rec.stop();
            let done = rec.finish().unwrap().unwrap();
            let probe = trim::probe(&webm).unwrap();
            assert!((probe.duration - done.duration.as_secs_f64()).abs() < 0.2, "{name}: {} s of {:?}", probe.duration, done.duration);
            let av1 = fs::read(&webm).unwrap().windows(5).any(|w| w == b"V_AV1");
            assert_eq!(av1, wide && ffmpeg::hw_works("av1-nvenc"), "{name}");
            if wide {
                let shown = poster(&webm, 0.).unwrap().get_pixel(160, 120).0;
                assert!(shown.iter().zip([200u8, 90, 30]).all(|(got, sent)| got.abs_diff(sent) <= 6), "{shown:?}");
            }
        }

        // An encoder that dies on the way leaves what it wrote, and says so.
        #[cfg(target_os = "linux")]
        for options in [&options, &once] {
            let mp4 = dir.join("died.mp4");
            let rec = Recorder::start(|| Ok(Box::new(Noise(1))), Output::Mp4, mp4.clone(), options.clone());
            // Two clusters' worth: one reaches the file once the next begins.
            recorded(&rec, 2600);
            // SAFETY: a signal to the recorder's own child, which still runs.
            assert_eq!(unsafe { libc::kill(rec.shared.encoder.load(Relaxed) as libc::pid_t, libc::SIGKILL) }, 0);
            let done = rec.finish().unwrap().unwrap();
            assert!(done.note.is_some() && trim::probe(&mp4).unwrap().duration > 0.3, "{done:?}");
        }

        // A source that changes size holds its last good picture and records on.
        let rec = Recorder::start(|| Ok(Box::new(Resized(Bars(0)))), Output::Mp4, dir.join("r.mp4"), options.clone());
        recorded(&rec, 500);
        rec.stop();
        let done = rec.finish().unwrap().unwrap();
        assert_eq!((done.width, done.height, done.note), (64, 48, None));
        assert!(done.fresh <= 5 && done.duration >= Duration::from_millis(300), "{} new frames in {:?}", done.fresh, done.duration);

        // A pause counts from the request, however long the tick under way takes.
        let entered = Arc::new(AtomicBool::new(false));
        let gate = entered.clone();
        // Before the recorder's own clock starts, so `before` can only be ahead of it.
        let began = std::time::Instant::now();
        let rec = Recorder::start(move || Ok(Box::new(Slow(Bars(0), gate))), Output::Mp4, dir.join("s.mp4"), options.clone());
        while !entered.load(Relaxed) && began.elapsed() < Duration::from_secs(20) {
            thread::sleep(Duration::from_millis(5));
        }
        rec.set_paused(true);
        let before = began.elapsed();
        while rec.phase() != Phase::Paused && began.elapsed() < Duration::from_secs(30) {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(rec.elapsed() <= before, "recorded on after the pause: {:?} of {before:?}", rec.elapsed());
        rec.abort();
        assert_eq!(rec.finish(), Ok(None));

        // An abort leaves neither the file nor the scratch folder.
        let webm = dir.join("c.webm");
        let rec = Recorder::start(|| Ok(Box::new(Bars(0))), Output::WebM, webm.clone(), options.clone());
        thread::sleep(Duration::from_millis(300));
        rec.abort();
        assert_eq!(rec.finish(), Ok(None));
        assert!(!webm.exists());

        // devTestFreezeRecorder: a stop that meets a frozen encoder ends after the stall with what was encoded.
        #[cfg(target_os = "linux")]
        {
            let frozen = dir.join("frozen.mp4");
            let rec = Recorder::start(|| Ok(Box::new(Noise(1))), Output::Mp4, frozen.clone(), Options { video_max_secs: 0, ..options.clone() });
            assert!(!rec.freeze_encoder(), "no encoder yet");
            recorded(&rec, 1500);
            assert!(rec.freeze_encoder());
            thread::sleep(Duration::from_millis(300));
            rec.stop();
            let asked = Instant::now();
            let done = rec.finish().unwrap().expect("the salvaged file");
            assert!(asked.elapsed() >= Duration::from_millis(700), "the stall was waited out: {:?}", asked.elapsed());
            assert!(done.path == frozen && done.bytes > 0 && trim::probe(&frozen).unwrap().duration > 0.2);
            assert_eq!(scratch_dirs(), Vec::<PathBuf>::new());
        }

        // A source that fails to open is an error, and nothing is left either.
        let failed = Recorder::start(|| Err("no source".into()), Output::Mp4, dir.join("d.mp4"), options).finish();
        assert_eq!(failed, Err("no source".into()));
        assert_eq!(scratch_dirs(), Vec::<PathBuf>::new());

        // A wedged encoder is killed and what it wrote is kept; with nothing written it is an error.
        let wedged = || {
            let args = strings(&["-f", "matroska", "-i", "-", "-f", "null", "-"]);
            ffmpeg::Child::spawn(&args, Stdio::piped(), &dir.join("w.log")).unwrap()
        };
        let shared = Shared::new();
        fs::write(dir.join("some.mkv"), b"x").unwrap();
        assert_eq!(drain(wedged(), &dir.join("some.mkv"), Duration::from_millis(200), &shared), Ok(Some(())));
        assert!(drain(wedged(), &dir.join("none.mkv"), Duration::from_millis(200), &shared).is_err());

        // Instant replay: a clip of the ring's last seconds, the ring gone after the stop.
        let clips = dir.join("clips");
        let ring = Options { video_fps: 30, replay_secs: 10, ..Default::default() };
        let rec = Recorder::start(|| Ok(Box::new(Bars(0))), Output::Replay, clips.clone(), ring.clone());
        thread::sleep(Duration::from_millis(300));
        assert!(!rec.mark(marks::MarkKind::Mark), "no session is kept");
        rec.stop();
        assert_eq!(rec.finish(), Ok(None), "a plain ring leaves no file");
        assert_eq!(scratch_dirs(), Vec::<PathBuf>::new());
        // The same, keeping the session: the ring lives in the sessions folder and becomes one file there.
        let sessions = dir.join("sessions");
        let ring = Options { keep_session: Some(sessions.clone()), ..ring };
        let rec = Recorder::start(|| Ok(Box::new(Bars(0))), Output::Replay, clips.clone(), ring);
        rec.set_game("Game");
        assert_eq!(rec.save_replay("", 30, &clips).map_err(|e| e.contains("first") || e.contains("segment")), Err(true), "nothing to save yet");
        recorded(&rec, 3300);
        let marked = rec.elapsed().as_secs_f64();
        assert!(rec.mark(marks::MarkKind::Mark) && rec.mark(marks::MarkKind::Kill));
        recorded(&rec, 6600);
        let clip = rec.save_replay("A: game", 30, &clips).unwrap();
        assert!(clip.file_name().unwrap().to_string_lossy().ends_with("_A- game.mp4"), "{clip:?}");
        let length = trim::probe(&clip).unwrap().duration;
        assert!((3.5..=6.5).contains(&length), "{length} s from a ring 6.6 s old, in whole 2 s segments");
        assert!(sessions.join(".unisic-ring").is_dir());
        rec.stop();
        let session = rec.finish().unwrap().expect("the session");
        assert!(session.path.starts_with(&sessions) && session.path.file_name().unwrap().to_string_lossy().starts_with("Unisic_Session_"), "{:?}", session.path);
        assert!(session.path.to_string_lossy().ends_with("_Game.mp4"));
        let whole = trim::probe(&session.path).unwrap().duration;
        let found = marks::read(&session.path);
        assert_eq!(found.iter().map(|m| m.kind).collect::<Vec<_>>(), [marks::MarkKind::Mark, marks::MarkKind::Kill]);
        assert!(marked > 1. && found.iter().all(|m| (m.at - marked).abs() < 0.1), "{found:?}, marked at {marked}");
        assert!(whole > length && (6.0..=8.5).contains(&whole), "{whole} s, all of it and not the clip's {length}");
        assert_eq!(fs::read_dir(&sessions).unwrap().count(), 1, "the hidden ring folder is gone");
        assert_eq!(fs::read_dir(&clips).unwrap().count(), 1);
        assert_eq!(scratch_dirs(), Vec::<PathBuf>::new());

        // A dead process's scratch folder goes at the next start; pid 4194305 is past pid_max.
        let stale = cache_root().unwrap().join("rec-4194305-0");
        fs::create_dir_all(&stale).unwrap();
        sweep(&cache_root().unwrap());
        assert!(!stale.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Against the live PipeWire graph: run by hand while something plays.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn live_app_tracks() {
        let dir = std::env::temp_dir().join(format!("unisic-live-audio-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // SAFETY: set before any thread of this test reads it.
        unsafe { std::env::set_var("UNISIC_DATA", &dir) };
        let out = dir.join("live.mp4");
        let audio = audio::Audio { system: true, separate_tracks: true, ..Default::default() };
        let rec = Recorder::start(|| Ok(Box::new(Bars(0))), Output::Mp4, out.clone(), Options { video_fps: 30, audio, ..Default::default() });
        thread::sleep(Duration::from_secs(4));
        rec.stop();
        let done = rec.finish().unwrap().unwrap();
        eprintln!("{done:?}\n{}", out.display());
    }
}
