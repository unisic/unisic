// ffmpeg as a helper program found on PATH, never linked. Every child lives in a guard
// that kills and reaps it on drop, so no exit path of a recording leaves one behind.

use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::OsStr,
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::{LazyLock, Mutex, OnceLock, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};
use unisic_i18n::tr;
use unisic_settings::{IMAGE_NOTE, NOTE};

pub const MISSING: &str = "ffmpeg could not be started. Is it installed?";

pub fn find() -> Result<PathBuf, String> {
    find_in(env::var_os("PATH").as_deref())
}

fn find_in(path: Option<&OsStr>) -> Result<PathBuf, String> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    path.into_iter()
        .flat_map(env::split_paths)
        .map(|dir| dir.join(exe))
        .find(|file| file.is_file())
        .ok_or_else(|| tr(MISSING).to_string())
}

/// The video encoders this ffmpeg lists; empty when the probe failed, which callers
/// read as "assume the preferred one works" so the real failure is reported by the encode.
pub fn encoders() -> &'static HashSet<String> {
    static CACHE: OnceLock<HashSet<String>> = OnceLock::new();
    static NONE: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);
    if let Some(known) = CACHE.get() {
        return known;
    }
    // Not remembered while it is missing: it may be installed while the app runs.
    let Ok(ffmpeg) = find() else { return &NONE };
    CACHE.get_or_init(|| {
        let mut command = Command::new(ffmpeg);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let out = command.args(["-hide_banner", "-encoders"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        text.lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                words.next().filter(|flags| flags.starts_with('V'))?;
                words.next().map(str::to_string)
            })
            .collect()
    })
}

pub fn has_encoder(name: &str) -> bool {
    encoders().is_empty() || encoders().contains(name)
}

/// A running ffmpeg. Dropping it kills and reaps the process.
pub struct Child {
    child: process::Child,
    log: PathBuf,
    name: &'static str,
    /// The GIF or WebP it writes, until our note is in it: ffmpeg puts no comment in either.
    picture: Option<PathBuf>,
}

impl Child {
    /// Runs ffmpeg with `args`; its stderr goes to `log`, read back when it fails.
    pub fn spawn(args: &[String], stdin: Stdio, log: &Path) -> Result<Self, String> {
        let mut command = Command::new(find()?);
        command.args(["-y", "-nostats", "-loglevel", "error"]).args(noted(supported(args))).stdout(Stdio::null());
        // glibc moves its mmap threshold past the first raw frame freed, and the heap then
        // keeps every frame ever queued: 340 MB in place of 250 at 1440p. Set, it stays put.
        #[cfg(target_os = "linux")]
        command.env("MALLOC_MMAP_THRESHOLD_", "1048576").env("MALLOC_TRIM_THRESHOLD_", "8388608");
        let mut child = Self::guard(command, "ffmpeg", stdin, log)?;
        child.picture = args.last().filter(|out| IMAGE_NOTE.load(Relaxed) && (is_a(out, "gif") || is_a(out, "webp"))).map(PathBuf::from);
        Ok(child)
    }

    /// ffmpeg writing to a pipe: the decoded frames of a preview.
    pub fn reader(args: &[String], log: &Path) -> Result<(Self, process::ChildStdout), String> {
        let mut command = Command::new(find()?);
        command.args(["-nostats", "-loglevel", "error"]).args(supported(args)).stdout(Stdio::piped());
        let mut child = Self::guard(command, "ffmpeg", Stdio::null(), log)?;
        let out = child.child.stdout.take().ok_or("ffmpeg has no output pipe")?;
        Ok((child, out))
    }

    /// Another helper from PATH (pw-record), under the same guard.
    pub fn helper(program: &'static str, args: &[String], log: &Path) -> Result<Self, String> {
        let mut command = Command::new(program);
        command.args(args).stdout(Stdio::null());
        Self::guard(command, program, Stdio::null(), log)
    }

    /// A helper from PATH writing to a pipe: pw-dump's watch on the graph, pw-record's sound.
    pub fn helper_out(program: &'static str, args: &[String], log: &Path) -> Result<(Self, process::ChildStdout), String> {
        let mut command = Command::new(program);
        command.args(args).stdout(Stdio::piped());
        let mut child = Self::guard(command, program, Stdio::null(), log)?;
        let out = child.child.stdout.take().ok_or_else(|| format!("{program} has no output pipe"))?;
        Ok((child, out))
    }

    /// A helper from PATH reading from a pipe: the trim preview's sound output.
    pub fn feeder(program: &'static str, args: &[String], log: &Path) -> Result<Self, String> {
        let mut command = Command::new(program);
        command.args(args).stdout(Stdio::null());
        Self::guard(command, program, Stdio::piped(), log)
    }

    fn guard(mut command: Command, name: &'static str, stdin: Stdio, log: &Path) -> Result<Self, String> {
        command.stdin(stdin);
        // A GUI app's console child opens a console window of its own without it.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        command.stderr(fs::File::create(log).map_err(|e| format!("{}: {e}", log.display()))?);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own group: Ctrl+C in a terminal must reach us, not end the encoder mid-file.
            command.process_group(0);
        }
        #[cfg(target_os = "linux")]
        // SAFETY: prctl is async-signal-safe and touches nothing of the parent's memory.
        unsafe {
            use std::os::unix::process::CommandExt;
            // Dies with us even when we are killed outright and no destructor runs.
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        #[cfg(target_os = "macos")]
        // SAFETY: between fork and exec only async-signal-safe calls (fork, waitpid, close,
        // kqueue, kevent, kill, _exit), on nothing of the parent's memory.
        unsafe {
            use std::os::unix::process::CommandExt;
            // macOS has no PR_SET_PDEATHSIG, and ffmpeg 9.1 spins on a broken pipe instead of
            // quitting: a watcher process kills it once we are gone, however we went.
            command.pre_exec(|| {
                let (app, ffmpeg) = (libc::getppid(), libc::getpid());
                let middle = libc::fork();
                if middle == 0 {
                    // The middle one leaves at once: launchd reaps the watcher, not ffmpeg.
                    if libc::fork() != 0 {
                        libc::_exit(0);
                    }
                    // It never execs, so it holds every descriptor of ours: a pipe it kept open
                    // would never let an encoder see the end of its input.
                    for fd in 0..libc::getdtablesize().min(1 << 16) {
                        libc::close(fd);
                    }
                    let kq = libc::kqueue();
                    let watch = |pid: libc::pid_t| libc::kevent {
                        ident: pid as usize,
                        filter: libc::EVFILT_PROC,
                        flags: libc::EV_ADD,
                        fflags: libc::NOTE_EXIT,
                        data: 0,
                        udata: std::ptr::null_mut(),
                    };
                    let (on_app, on_ffmpeg) = (watch(app), watch(ffmpeg));
                    let mut fired: libc::kevent = std::mem::zeroed();
                    // Registering a process that is gone already fails.
                    let gone = libc::kevent(kq, &on_app, 1, std::ptr::null_mut(), 0, std::ptr::null()) < 0
                        || (libc::kevent(kq, &on_ffmpeg, 1, std::ptr::null_mut(), 0, std::ptr::null()) == 0
                            && libc::kevent(kq, std::ptr::null(), 0, &mut fired, 1, std::ptr::null()) == 1
                            && fired.ident == app as usize);
                    if gone {
                        libc::kill(ffmpeg, libc::SIGKILL);
                    }
                    libc::_exit(0);
                }
                if middle > 0 {
                    libc::waitpid(middle, std::ptr::null_mut(), 0);
                }
                Ok(())
            });
        }
        let child = command.spawn().map_err(|e| {
            let said = format!("{name} could not be started: {e}");
            if name != "ffmpeg" {
                return said;
            }
            eprintln!("unisic-record: {said}");
            tr(MISSING).into()
        })?;
        #[cfg(windows)]
        dies_with_us(&child);
        Ok(Self { child, log: log.into(), name, picture: None })
    }

    pub fn stdin(&mut self) -> Option<process::ChildStdin> {
        self.child.stdin.take()
    }

    /// None while it still runs; then whether it succeeded, with its own words when not.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) if status.success() => {
                // The picture is whole without the note, so a failure here is no failed recording.
                if let Some(picture) = self.picture.take() && let Err(e) = note_picture(&picture) {
                    eprintln!("unisic-record: {}: {e}", picture.display());
                }
                Some(Ok(()))
            }
            Ok(Some(status)) => {
                let said = fs::read_to_string(&self.log).unwrap_or_default();
                // The tail is where ffmpeg names what went wrong.
                let lines: Vec<&str> = said.lines().rev().take(6).collect();
                let tail = lines.into_iter().rev().collect::<Vec<_>>().join("; ");
                Some(Err(format!("{} failed ({status}): {tail}", self.name)))
            }
            Err(e) => Some(Err(format!("waiting for {}: {e}", self.name))),
        }
    }

    /// The exit code once `poll` said it ended; None when a signal ended it.
    pub fn code(&mut self) -> Option<i32> {
        self.child.try_wait().ok()??.code()
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// SIGKILL now; `poll` then reports it.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// This ffmpeg's "-h long" text, asked once; empty when it cannot be run.
fn long_help() -> &'static str {
    static CACHE: OnceLock<String> = OnceLock::new();
    if let Some(known) = CACHE.get() {
        return known;
    }
    let Ok(ffmpeg) = find() else { return "" };
    CACHE.get_or_init(|| {
        let mut command = Command::new(ffmpeg);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let out = command.args(["-hide_banner", "-h", "long"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    })
}

/// Whether this ffmpeg knows -shortest_buf_duration (6.0 and later list it under "-h long").
pub fn shortest_buf() -> bool {
    long_help().contains("-shortest_buf_duration")
}

fn is_a(out: &str, ext: &str) -> bool {
    Path::new(out).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// `args` with the comment of the MP4 or WebM they write set to our note. Emptied when
/// imageNote is off: a cut would take the note over from its source.
fn noted(mut args: Vec<String>) -> Vec<String> {
    if args.last().is_some_and(|out| is_a(out, "mp4") || is_a(out, "webm")) {
        let note = if IMAGE_NOTE.load(Relaxed) { NOTE } else { "" };
        args.splice(args.len() - 1..args.len() - 1, ["-metadata".to_string(), format!("comment={note}")]);
    }
    args
}

/// Puts our note at the end of a finished GIF or animated WebP, reading and writing
/// nothing but that end and, for a WebP, the start of its header.
fn note_picture(path: &Path) -> io::Result<()> {
    let mut file = fs::OpenOptions::new().read(true).write(true).open(path)?;
    if is_a(&path.to_string_lossy(), "webp") {
        let mut head = [0; 21];
        file.read_exact(&mut head)?;
        // A recording where nothing moved is a plain still, whose layout has no room for EXIF.
        if &head[..4] != b"RIFF" || &head[8..16] != b"WEBPVP8X" {
            return Ok(());
        }
        let note = unisic_settings::webp_note();
        let end = file.seek(io::SeekFrom::End(0))?;
        file.write_all(&note)?;
        file.seek(io::SeekFrom::Start(4))?;
        file.write_all(&((end + note.len() as u64 - 8) as u32).to_le_bytes())?;
        file.seek(io::SeekFrom::Start(20))?;
        return file.write_all(&[head[20] | unisic_settings::WEBP_EXIF]);
    }
    file.seek(io::SeekFrom::End(-1))?;
    let mut end = [0];
    file.read_exact(&mut end)?;
    if end != [0x3B] {
        return Ok(());
    }
    file.seek(io::SeekFrom::End(-1))?;
    file.write_all(&unisic_settings::gif_note())
}

/// `args` for this ffmpeg: 9.1 dropped the input side of -thread_queue_size, and an input
/// carrying it then fails to open, so there every one is left out. An ffmpeg that did not
/// answer keeps them: the run itself reports what is wrong.
pub fn supported(args: &[String]) -> Vec<String> {
    let help = long_help();
    without_input_queue(args, help.is_empty() || help.contains("queued packets from the demuxer"))
}

fn without_input_queue(args: &[String], keep: bool) -> Vec<String> {
    if keep {
        return args.to_vec();
    }
    let mut out = Vec::with_capacity(args.len());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "-thread_queue_size" {
            it.next();
        } else {
            out.push(arg.clone());
        }
    }
    out
}

/// The lossless intermediate's codec, in the original's order of preference. `live`: fed
/// in real time, where x264's frame threads would hold the first packet back and, with
/// audio under -shortest, deadlock ffmpeg at the start.
pub fn lossless_args(live: bool) -> Vec<String> {
    let args: &[&str] = if has_encoder("libx264rgb") && live {
        &["-c:v", "libx264rgb", "-preset", "ultrafast", "-tune", "zerolatency", "-qp", "0"]
    } else if has_encoder("libx264rgb") {
        &["-c:v", "libx264rgb", "-preset", "ultrafast", "-qp", "0"]
    } else if has_encoder("utvideo") {
        &["-c:v", "utvideo"]
    } else {
        &["-c:v", "ffv1"]
    };
    args.iter().map(|a| a.to_string()).collect()
}

/// x264/VP9 CRF from the quality percent: linear over 40..0, so 50% is CRF 20.
pub fn crf_from_percent(percent: u32) -> u32 {
    40 - (percent.min(100) * 40 + 50) / 100
}

/// OpenH264 has no constant quality: 8 Mbit/s at the default one, double for every 6 CRF
/// steps, as an encoder would spend it.
fn openh264_kbps(quality_percent: u32) -> u32 {
    (8000. * 2f64.powf((20. - f64::from(crf_from_percent(quality_percent))) / 6.)).clamp(500., 50_000.) as u32
}

/// The most a clip may take, in kbit/s. Constant quality alone gives a game whatever it
/// asks for: 150 to 190 MB for 30 s at 1440p. 16 Mbit/s for 1080p60 at the default quality,
/// less than proportional to the pixels a second, and double for every 6 CRF steps, as an
/// encoder spends it. None at the top quality, which is asked for whatever it costs.
pub fn ceiling_kbps((w, h): (u32, u32), fps: f64, quality_percent: u32) -> Option<u32> {
    let crf = crf_from_percent(quality_percent);
    let rate = f64::from(w) * f64::from(h) * fps / (1920. * 1080. * 60.);
    (crf > 0 && rate > 0.).then(|| (16_000. * rate.powf(0.75) * 2f64.powf((20. - f64::from(crf)) / 6.)).max(500.) as u32)
}

/// `args` (flags and values in pairs) held under `kbps`. NVENC and x264 cap their constant
/// quality; the others ignore a maximum beside a fixed quantizer, so they get a variable
/// bitrate that never goes finer than that quantizer: a still screen stays as small as it was.
fn capped(args: &[String], kbps: u32) -> Vec<String> {
    // It has a bitrate alone, so that is what comes down.
    if args.iter().any(|a| a == "libopenh264") {
        let lower = |rate: &String| rate.strip_suffix('k').and_then(|k| k.parse().ok()).map_or(kbps, |k: u32| k.min(kbps));
        return args.iter().enumerate().map(|(i, a)| if i > 0 && args[i - 1] == "-b:v" { format!("{}k", lower(a)) } else { a.clone() }).collect();
    }
    let (mut out, mut floor) = (Vec::new(), None);
    for pair in args.chunks(2) {
        match pair[0].as_str() {
            "-qp" | "-q:v" | "-qp_i" | "-qp_p" | "-qp_b" => floor = pair.get(1),
            "-rc" if pair[1] == "cqp" => out.extend(strings(&["-rc", "vbr_peak"])),
            _ => out.extend_from_slice(pair),
        }
    }
    if let Some(floor) = floor {
        // Under the maximum, or Quick Sync takes the pair for a constant bitrate.
        out.extend(strings(&["-b:v", &format!("{}k", kbps * 9 / 10), "-qmin", floor]));
        if args.iter().any(|a| a == "h264_vaapi") {
            out.extend(strings(&["-rc_mode", "VBR"]));
        }
    }
    out.extend(strings(&["-maxrate", &format!("{kbps}k"), "-bufsize", &format!("{}k", kbps * 2)]));
    out
}

/// `args` held under `kbps`, or as they are when this computer's encoder refuses that mode:
/// a large clip is better than none.
pub fn with_ceiling(args: Vec<String>, kbps: Option<u32>) -> Vec<String> {
    let Some(kbps) = kbps else { return args };
    // Asked with one fixed ceiling: whether the mode exists does not depend on the number.
    if args.iter().any(|a| HARDWARE.iter().any(|id| a == hw_codec(id))) && !encodes(&capped(&args, 8000), SMALL) {
        eprintln!("unisic-record: the encoder takes no bitrate ceiling, encoding without one");
        return args;
    }
    capped(&args, kbps)
}

/// GIF pass 1, the palette. `quality`: 0 fast/small, 1 balanced, 2 best.
pub fn gif_palette_gen(fps: u32, quality: u32, level: usize) -> String {
    let colors = crate::trim::gif_palette(quality, level).0;
    format!("fps={fps},palettegen=max_colors={colors}:stats_mode={}", if quality >= 2 { "diff" } else { "full" })
}

/// GIF pass 2, the frames through the palette of input 1.
pub fn gif_palette_use(fps: u32, quality: u32, level: usize) -> String {
    let dither = crate::trim::gif_palette(quality, level).1;
    format!("fps={fps}[x];[x][1:v]paletteuse=dither={dither}:diff_mode=rectangle")
}

/// An animated WebP that plays in a loop, at the GIF's three qualities.
pub fn webp_args(fps: u32, quality: u32, most: Option<u32>) -> Vec<String> {
    let quality = [50, 75, 90][quality.min(2) as usize].min(most.unwrap_or(100));
    ["-vf", &format!("fps={fps}"), "-an", "-c:v", "libwebp_anim", "-loop", "0", "-quality", &quality.to_string()].map(String::from).to_vec()
}

/// The shareable encode of the intermediate: H.264 in MP4 or VP9 in WebM.
/// Cuts the paused spans (seconds of file time) out of `input`, the same ranges from the
/// picture and the sound so they stay in step, and restamps what is left without gaps.
pub fn pause_excise_args(input: &str, output: &str, spans: &[(f64, f64)], has_audio: bool) -> Vec<String> {
    let spans: Vec<&(f64, f64)> = spans.iter().filter(|(from, to)| to > from).collect();
    let inside: Vec<String> = spans.iter().map(|(from, to)| format!("between(t,{from:.3},{to:.3})")).collect();
    let shifts: Vec<String> = spans.iter().map(|(from, to)| format!("{:.3}/TB*gte(T,{to:.3})", to - from)).collect();
    let keep = if inside.is_empty() { "1".to_string() } else { format!("not({})", inside.join("+")) };
    let pts = if shifts.is_empty() { "PTS-STARTPTS".to_string() } else { format!("'PTS-STARTPTS-({})'", shifts.join("+")) };
    let mut args: Vec<String> = ["-i", input, "-map", "0:v:0", "-vf", &format!("select='{keep}',setpts={pts}")].iter().map(|a| a.to_string()).collect();
    // The intermediate's own codec again, so the cut changes no pixel.
    args.extend(lossless_args(false));
    if has_audio {
        // Every track: a 0:a:0 here would drop the microphone from a paused recording with separate tracks.
        args.extend(["-map", "0:a?", "-af", &format!("aselect='{keep}',asetpts={pts}"), "-c:a", "flac"].iter().map(|a| a.to_string()));
    }
    args.push(output.to_string());
    args
}

const VAAPI_DEVICE: &str = "/dev/dri/renderD128";

/// The ffmpeg encoder behind a hardware id: "nvenc", "vaapi", "av1-nvenc", "amf", "qsv".
fn hw_codec(id: &str) -> &'static str {
    match id {
        "nvenc" => "h264_nvenc",
        "vaapi" => "h264_vaapi",
        "av1-nvenc" => "av1_nvenc",
        "amf" => "h264_amf",
        "qsv" => "h264_qsv",
        _ => "",
    }
}

/// FfmpegUtil::hardwareEncoderAvailable: this ffmpeg lists it (and VAAPI has its device).
pub fn hw_available(id: &str) -> bool {
    let codec = hw_codec(id);
    !codec.is_empty() && encoders().contains(codec) && (id != "vaapi" || Path::new(VAAPI_DEVICE).exists())
}

/// The longest side of an H.264 picture the hardware encoders take.
pub(crate) const H264_LONGEST: u32 = 4096;

/// NVENC refuses a frame under its minimum ("Frame Dimension less than the minimum
/// supported value") and the whole recording is lost. Measured on an RTX 4060 Ti: H.264
/// 145x49, AV1 129x65. It refuses one over its maximum the same way: H.264 took 4096x2304
/// there and not 5120x1440. `size` is the frame before the even crop the encoders get.
// ponytail: fixed limits; read NV_ENC_CAPS_WIDTH_MIN and _MAX if another GPU reports others.
pub fn hw_fits(id: &str, (w, h): (u32, u32)) -> bool {
    // The maximums of the others are H.264's usual one in hardware, not measured.
    let ((min_w, min_h), max) = match id {
        "nvenc" => ((145, 49), H264_LONGEST),
        "av1-nvenc" => ((129, 65), 8192),
        // Their own minimums were not measured: what `probe_hw` encodes is known to pass.
        "amf" | "qsv" | "vaapi" => ((320, 240), H264_LONGEST),
        _ => return true,
    };
    w & !1 >= min_w && h & !1 >= min_h && w.max(h) & !1 <= max
}

/// FfmpegUtil::hardwareEncoderWorks: a listed encoder really encodes three frames here.
/// A listing proves nothing (no such GPU, a driver mismatch, the session limit).
pub fn hw_works(id: &str) -> bool {
    let input = match id {
        "vaapi" => vec!["-vaapi_device", VAAPI_DEVICE, "-vf", "format=nv12,hwupload"],
        "qsv" => vec!["-vf", "format=nv12"],
        _ => vec!["-pix_fmt", "yuv420p"],
    };
    hw_available(id) && encodes(&strings(&[&input[..], &["-c:v", hw_codec(id)]].concat()), SMALL)
}

/// The frame for a question that does not depend on the size.
const SMALL: (u32, u32) = (320, 240);

/// Whether ffmpeg encodes three frames of `size` with `args`. Asked once per run; up to 8 s
/// the first time, so never from the UI thread.
pub(crate) fn encodes(args: &[String], (w, h): (u32, u32)) -> bool {
    static CACHE: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
    let key = format!("{w}x{h} {}", args.join(" "));
    if let Some(known) = CACHE.lock().unwrap().get_or_insert_default().get(&key) {
        return *known;
    }
    // Probed outside the lock: two at once only find the same answer twice.
    let works = probe_encode(args, (w, h));
    if !works {
        eprintln!("unisic-record: ffmpeg does not encode here with {key}");
    }
    CACHE.lock().unwrap().get_or_insert_default().insert(key, works);
    works
}

fn probe_encode(args: &[String], (w, h): (u32, u32)) -> bool {
    let Ok(ffmpeg) = find() else { return false };
    let mut command = Command::new(ffmpeg);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=size={w}x{h}:rate=30:duration=0.1")]);
    command.args(args).args(["-f", "null", "-"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else { return false };
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if began.elapsed() < Duration::from_secs(8) => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// The hardware H.264 encoders, in the order "auto" tries them.
pub const HARDWARE: [&str; 4] = ["nvenc", "vaapi", "amf", "qsv"];

/// GifRecorder::convertVideo's choice for the saved file: `choice` is Settings::videoEncoder
/// ("auto", "software" or one of `HARDWARE`). "auto" takes hardware that really works; an
/// explicit choice is taken only when it really encodes and the frame fits. A
/// WebM has only AV1 NVENC beside VP9.
pub fn resolve_encoder(choice: &str, webm: bool, size: (u32, u32)) -> &'static str {
    if webm {
        return if matches!(choice, "auto" | "nvenc") && hw_fits("av1-nvenc", size) && hw_works("av1-nvenc") { "av1-nvenc" } else { "software" };
    }
    HARDWARE.into_iter().find(|id| (choice == *id || choice == "auto") && hw_fits(id, size) && hw_works(id)).unwrap_or("software")
}

/// The saved file's video encoder; `encoder` as `resolve_encoder` names it. A hardware
/// one that is not listed falls back to software, and so does an AMD or Intel one that
/// does not encode here: a Windows ffmpeg lists both on every computer.
pub fn video_args(webm: bool, quality_percent: u32, encoder: &str) -> Vec<String> {
    let crf = crf_from_percent(quality_percent).to_string();
    let qp = crf_from_percent(quality_percent).clamp(1, 40).to_string();
    // 4:2:0 needs even sides; a region is whatever the user dragged.
    let openh264 = format!("{}k", openh264_kbps(quality_percent));
    let even = "crop=trunc(iw/2)*2:trunc(ih/2)*2";
    let vaapi = !webm && encoder == "vaapi" && hw_available("vaapi");
    let mut args = if vaapi {
        strings(&["-vaapi_device", VAAPI_DEVICE, "-vf", &format!("{even},format=nv12,hwupload")])
    } else {
        strings(&["-vf", even])
    };
    let codec: Vec<&str> = if webm && encoder == "av1-nvenc" && hw_available("av1-nvenc") {
        vec!["-c:v", "av1_nvenc", "-preset", "p4", "-cq", &crf, "-b:v", "0", "-forced-idr", "1", "-pix_fmt", "yuv420p"]
    } else if vaapi {
        vec!["-c:v", "h264_vaapi", "-qp", &qp, "-movflags", "+faststart"]
    } else if !webm && encoder == "nvenc" && hw_available("nvenc") {
        vec!["-c:v", "h264_nvenc", "-preset", "p4", "-cq", &crf, "-b:v", "0", "-forced-idr", "1", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    } else if !webm && encoder == "amf" && hw_works("amf") {
        vec!["-c:v", "h264_amf", "-usage", "transcoding", "-quality", "balanced", "-rc", "cqp", "-qp_i", &qp, "-qp_p", &qp, "-qp_b", &qp, "-forced_idr", "1", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    } else if !webm && encoder == "qsv" && hw_works("qsv") {
        vec!["-c:v", "h264_qsv", "-preset", "medium", "-q:v", &qp, "-forced_idr", "1", "-pix_fmt", "nv12", "-movflags", "+faststart"]
    } else if webm {
        // realtime + cpu-used 5: the original measured a third of the time for no visible loss.
        vec!["-c:v", "libvpx-vp9", "-crf", &crf, "-b:v", "0", "-deadline", "realtime", "-cpu-used", "5", "-pix_fmt", "yuv420p", "-row-mt", "1"]
    } else if has_encoder("libx264") {
        vec!["-c:v", "libx264", "-preset", "veryfast", "-crf", &crf, "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    } else {
        // No GPL x264 in this ffmpeg: OpenH264 has no CRF, so a bitrate stands in.
        vec!["-c:v", "libopenh264", "-b:v", &openh264, "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    };
    // The trim window seeks to a keyframe and copies from one: the encoders' own 250 frames
    // are many seconds of both.
    args.extend(codec.into_iter().chain(crate::replay::KEYFRAMES).map(str::to_string));
    args
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}


/// PR_SET_PDEATHSIG's Windows side: the child joins a job that kills what it holds when
/// its last handle closes, which the system does when this process ends however it ends.
/// One job for the run, created on the first child and never closed.
#[cfg(windows)]
fn dies_with_us(child: &process::Child) {
    use std::{os::windows::io::AsRawHandle, sync::OnceLock};
    use windows::Win32::{
        Foundation::HANDLE,
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
    };
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let job = JOB.get_or_init(|| {
        // SAFETY: a fresh unnamed job; the limit struct lives across the call.
        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            let mut limit = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = std::mem::size_of_val(&limit) as u32;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limit).cast(), size).ok()?;
            Some(job.0 as usize)
        }
    });
    if let Some(job) = *job {
        // SAFETY: the job lives for the run and the child's handle while `child` does.
        if let Err(e) = unsafe { AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(child.as_raw_handle())) } {
            eprintln!("unisic-record: the encoder would outlive a killed app: {e}");
        }
    }
}

/// Held by a test that switches `IMAGE_NOTE` or counts on it: tests share the process.
#[cfg(test)]
pub(crate) static NOTE_SWITCH: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ffmpeg_without_input_queues_gets_none() {
        let args: Vec<String> = ["-f", "matroska", "-thread_queue_size", "2", "-i", "-", "-thread_queue_size", "1024", "-f", "s16le", "-i", "a"].map(String::from).to_vec();
        assert_eq!(without_input_queue(&args, true), args);
        assert_eq!(without_input_queue(&args, false).join(" "), "-f matroska -i - -f s16le -i a");
    }

    #[test]
    fn encoder_choice_and_fallback() {
        // An explicit choice is used only when its real encode probe succeeds.
        let hd = (1920, 1080);
        assert_eq!(resolve_encoder("software", false, hd), "software");
        for id in HARDWARE {
            assert_eq!(resolve_encoder(id, false, hd), if hw_works(id) { id } else { "software" });
        }
        assert_eq!((resolve_encoder("vaapi", true, hd), resolve_encoder("qsv", false, (300, 200)), resolve_encoder("amf", true, hd)), ("software", "software", "software"));
        // Under NVENC's minimum frame: software, whatever was asked. 145 crops to 144.
        assert_eq!((resolve_encoder("nvenc", false, (64, 48)), resolve_encoder("auto", true, (128, 720))), ("software", "software"));
        assert!(hw_fits("nvenc", (146, 50)) && !hw_fits("nvenc", (146, 49)) && !hw_fits("nvenc", (145, 1080)) && !hw_fits("av1-nvenc", (1920, 64)) && hw_fits("vaapi", (320, 240)) && !hw_fits("vaapi", (64, 48)));
        // Over the maximum, as an ultrawide screen or two side by side.
        assert!(HARDWARE.into_iter().all(|id| hw_fits(id, (3840, 2160)) && !hw_fits(id, (5120, 1440))) && hw_fits("av1-nvenc", (5120, 1440)));
        assert!(!hw_available("nope") && !hw_works("nope"));
        let software = video_args(false, 50, "software");
        assert_eq!(video_args(false, 50, "nope"), software);
        for (id, codec) in [("amf", "h264_amf"), ("qsv", "h264_qsv")] {
            let args = video_args(false, 50, id);
            assert!(if hw_works(id) { args.iter().any(|a| a == codec) } else { args == software }, "{args:?}");
        }
        assert!(software.iter().any(|a| a == "libx264" || a == "libopenh264"));
        if hw_available("vaapi") {
            let args = video_args(false, 50, "vaapi").join(" ");
            assert!(args.contains("-vaapi_device") && args.contains("format=nv12,hwupload") && args.contains("h264_vaapi"), "{args}");
        }
        // What "auto" resolves to here must really encode.
        let auto = resolve_encoder("auto", false, hd);
        assert!(auto == "software" || hw_works(auto));
    }

    #[test]
    fn missing_ffmpeg_is_an_error_not_a_panic() {
        assert_eq!(find_in(Some(OsStr::new("/nonexistent-a:/nonexistent-b"))), Err(MISSING.to_string()));
        assert_eq!(find_in(None), Err(MISSING.to_string()));
        assert!(unisic_i18n::known("", "", MISSING));
    }

    #[test]
    fn crf_scale_matches_the_original() {
        assert_eq!([0, 25, 50, 75, 100].map(crf_from_percent), [40, 30, 20, 10, 0]);
    }

    #[test]
    fn every_encoder_is_held_under_the_ceiling() {
        let hd = (1920, 1080);
        assert_eq!((ceiling_kbps(hd, 60., 50), ceiling_kbps(hd, 60., 65)), (Some(16_000), Some(32_000)));
        assert_eq!([(hd, 30.), ((2560, 1440), 60.), ((3840, 2160), 60.)].map(|(size, fps)| ceiling_kbps(size, fps, 50).unwrap() / 100), [95, 246, 452]);
        assert_eq!((ceiling_kbps(hd, 60., 100), ceiling_kbps((0, 0), 60., 50), ceiling_kbps((64, 48), 30., 0)), (None, None, Some(500)));
        for hw in HARDWARE.into_iter().chain([""]) {
            let args = crate::replay::video_args(50, hw);
            let joined = capped(&args, 9000).join(" ");
            if joined.contains("libopenh264") {
                assert!(joined.contains("-b:v 8000k") && capped(&args, 5000).join(" ").contains("-b:v 5000k"), "{joined}");
                continue;
            }
            assert!(joined.ends_with("-maxrate 9000k -bufsize 18000k"), "{joined}");
            // A fixed quantizer would win over the maximum; it stays as the floor.
            assert!(["-qp", "cqp", "-q:v"].iter().all(|fixed| !joined.contains(fixed)), "{joined}");
            assert_eq!(joined.contains("-b:v 8100k -qmin 20"), matches!(hw, "vaapi" | "amf" | "qsv"), "{joined}");
            if find().is_ok() && (hw.is_empty() || hw_works(hw)) {
                assert!(probe_encode(&with_ceiling(args, Some(9000)), SMALL), "{hw}");
            }
        }
        // A driver without the mode keeps the arguments that worked.
        let refused = strings(&["-c:v", "h264_nvenc", "-no-such-option", "1"]);
        assert_eq!((with_ceiling(refused.clone(), Some(9000)), with_ceiling(refused.clone(), None)), (refused.clone(), refused));
    }

    #[test]
    fn pauses_are_cut_from_both_streams() {
        let args = pause_excise_args("in.mkv", "out.mkv", &[(1.0, 2.5), (4.0, 4.0)], true);
        assert!(args.contains(&"select='not(between(t,1.000,2.500))',setpts='PTS-STARTPTS-(1.500/TB*gte(T,2.500))'".to_string()), "{args:?}");
        assert!(args.contains(&"aselect='not(between(t,1.000,2.500))',asetpts='PTS-STARTPTS-(1.500/TB*gte(T,2.500))'".to_string()));
        assert!(!pause_excise_args("in.mkv", "out.mkv", &[(1.0, 2.5)], false).contains(&"-af".to_string()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn dropping_the_guard_reaps_the_child() {
        if find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        let log = env::temp_dir().join(format!("unisic-record-test-{}.log", process::id()));
        // Reads a pipe nobody writes: it would run for ever.
        let child = Child::spawn(&["-f".into(), "matroska".into(), "-i".into(), "-".into(), "-f".into(), "null".into(), "-".into()], Stdio::piped(), &log).unwrap();
        let pid = child.id();
        assert!(Path::new(&format!("/proc/{pid}")).exists());
        drop(child);
        let _ = fs::remove_file(&log);
        assert!(!Path::new(&format!("/proc/{pid}")).exists(), "ffmpeg {pid} outlived its guard");
    }

    /// One test for on and off: the switch is one for the whole process.
    #[test]
    fn a_recording_carries_the_note_unless_it_is_off() {
        if find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        let dir = env::temp_dir().join(format!("unisic-record-note-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.mp4").to_string_lossy().into_owned();
        let run = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let mut child = Child::spawn(&args, Stdio::null(), &dir.join("log")).unwrap();
            while child.poll().map(Result::unwrap).is_none() {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(child.poll(), Some(Ok(())));
        };
        let write = |input: &[&str], out: &str| {
            run(&[input, &[out]].concat());
            fs::read(out).unwrap().windows(NOTE.len()).filter(|w| *w == NOTE.as_bytes()).count()
        };
        let picture = ["-f", "lavfi", "-i", "testsrc=s=64x64:r=10:d=0.5"];
        assert_eq!(write(&picture, &source), 1);
        let _held = NOTE_SWITCH.lock();
        for on in [true, false] {
            IMAGE_NOTE.store(on, Relaxed);
            for name in ["cut.mp4", "cut.webm", "cut.GIF", "cut.webp"] {
                let out = dir.join(name).to_string_lossy().into_owned();
                let input: &[&str] = if name == "cut.mp4" { &["-i", &source, "-c", "copy"] } else { &["-i", &source] };
                assert_eq!(write(input, &out), on as usize, "{name}, {on}");
                // Still a whole file: every frame decodes.
                if name == "cut.webp" {
                    unisic_capture::image::open(&out).unwrap();
                } else {
                    run(&["-xerror", "-i", &out, "-f", "null", "-"]);
                }
            }
        }
        IMAGE_NOTE.store(true, Relaxed);
        fs::remove_dir_all(&dir).unwrap();
    }
}
