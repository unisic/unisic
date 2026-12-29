//! The trim editor's backend: what a recording holds (length, keyframes, audio tracks),
//! the pictures the window shows of it (filmstrip, one frame) and the export of a cut.
//! Everything here blocks on an ffmpeg or ffprobe child; callers run it off the UI thread.

use crate::{audio, ffmpeg};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, SystemTime};
use std::{env, fs, process, thread};
use unisic_i18n::{arg, tr};

pub const MISSING_PROBE: &str = "Trimming requires ffprobe from the ffmpeg package";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Probe {
    pub duration: f64,
    /// Seconds per frame; 0 when the file does not say.
    pub frame_duration: f64,
    pub width: u32,
    pub height: u32,
}

/// What an export takes at a compression level.
struct Level {
    percent: u32,
    /// The most of the file's own bitrate.
    share: f64,
    /// VP9 has this alone: held under a bitrate, a level came out larger than the one before.
    vp9_crf: u32,
    /// kbit/s of a sound track, which in a clip with several is half the file.
    sound: u32,
    gif_colors: u32,
}

/// The levels from 1 on. Level 0 is the recording's quality.
const LEVELS: [Level; 4] = [
    Level { percent: 40, share: 0.8, vp9_crf: 34, sound: 128, gif_colors: 128 },
    Level { percent: 25, share: 0.55, vp9_crf: 44, sound: 96, gif_colors: 64 },
    Level { percent: 15, share: 0.35, vp9_crf: 52, sound: 80, gif_colors: 32 },
    Level { percent: 5, share: 0.2, vp9_crf: 60, sound: 64, gif_colors: 16 },
];

/// The quality of an export at `level`, never above the one recordings have.
pub fn level_quality(level: usize, recording: u32) -> u32 {
    level.checked_sub(1).map_or(recording, |l| LEVELS[l].percent.min(recording))
}

/// The colors and the dither of a GIF at `level`. Without dithering the few colors left lie
/// in runs, which is what a GIF packs.
pub(crate) fn gif_palette(quality: u32, level: usize) -> (u32, &'static str) {
    match level.checked_sub(1) {
        None => (256, ["bayer:bayer_scale=3", "bayer:bayer_scale=5", "sierra2_4a"][quality.min(2) as usize]),
        Some(l) => (LEVELS[l].gif_colors, if l == 0 { "bayer:bayer_scale=5" } else { "none" }),
    }
}

/// The most quality an animated WebP gets at `level`.
pub(crate) fn webp_most(level: usize) -> Option<u32> {
    level.checked_sub(1).map(|l| LEVELS[l].percent)
}

/// Turns the sound of an encode, and the picture of a VP9 one, down to `level`.
pub(crate) fn at_level(args: &mut [String], level: usize) {
    let Some(level) = level.checked_sub(1).map(|l| &LEVELS[l]) else { return };
    let vp9 = args.iter().any(|a| a == "libvpx-vp9");
    for i in 1..args.len() {
        match args[i - 1].as_str() {
            "-b:a" => args[i] = format!("{}k", level.sound),
            "-crf" if vp9 => args[i] = args[i].parse().map_or(level.vp9_crf, |crf: u32| crf.max(level.vp9_crf)).to_string(),
            _ => (),
        }
    }
}

impl Probe {
    /// The most an export of `path` may take: a clip's ceiling, or what the file itself
    /// takes when that is more, as a recording can. An export never grows a clip back.
    /// A compression level takes a share of the file's own rate instead.
    pub fn ceiling_kbps(&self, path: &Path, quality_percent: u32, level: usize) -> Option<u32> {
        let ceiling = ffmpeg::ceiling_kbps((self.width, self.height), 1. / self.frame_duration.max(1. / 240.), quality_percent);
        let own = fs::metadata(path).map_or(0., |m| m.len() as f64 * 8. / 1000. / self.duration.max(0.1));
        match level.checked_sub(1) {
            None => ceiling.map(|c| c.max(own as u32)),
            Some(l) if own > 0. => Some(((own * LEVELS[l].share) as u32).min(ceiling.unwrap_or(u32::MAX)).max(100)),
            Some(_) => ceiling,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub label: String,
    /// The recording's own mix of the others: rebuilt from them on export, not edited.
    pub mix: bool,
}

pub(crate) fn ffprobe(args: &[&str], path: &Path) -> Result<String, String> {
    let mut command = Command::new("ffprobe");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let out = command.args(["-v", "error"]).args(args).arg(path).stdin(Stdio::null()).output().map_err(|_| MISSING_PROBE.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn is_gif(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

/// A frame of an animated WebP: where its picture is in the file and on the canvas.
struct WebpFrame {
    at: u64,
    bytes: usize,
    x: usize,
    y: usize,
    size: (u32, u32),
    /// Drawn over what is there, in place of taking its place.
    blends: bool,
    /// Its area is cleared before the next frame.
    clears: bool,
}

/// An animated WebP's size, its frames and the ms each one stays, read from its chunk headers
/// alone. None for any other file.
fn webp_frames(path: &Path) -> Option<((u32, u32), Vec<WebpFrame>, Vec<u32>)> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("webp")) {
        return None;
    }
    let mut file = BufReader::new(fs::File::open(path).ok()?);
    let number = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], 0]);
    let mut head = [0; 30];
    file.read_exact(&mut head).ok()?;
    let (w, h) = (number(&head[24..]) + 1, number(&head[27..]) + 1);
    // The side a WebP picture can have at most; the canvas is held in memory.
    if &head[..4] != b"RIFF" || &head[8..16] != b"WEBPVP8X" || head[20] & 0x02 == 0 || w.max(h) > 16384 {
        return None;
    }
    let (mut frames, mut delays, mut chunk, mut at) = (Vec::new(), Vec::new(), [0; 24], 30);
    while file.read_exact(&mut chunk[..8]).is_ok() {
        let length = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        let mut left = i64::from(length) + i64::from(length % 2);
        if &chunk[..4] == b"ANMF" {
            file.read_exact(&mut chunk[8..]).ok()?;
            let (x, y, size) = (number(&chunk[8..]) * 2, number(&chunk[11..]) * 2, (number(&chunk[14..]) + 1, number(&chunk[17..]) + 1));
            if length < 24 || x + size.0 > w || y + size.1 > h {
                return None;
            }
            left -= 16;
            frames.push(WebpFrame { at: at + 24, bytes: length as usize - 16, x: x as usize, y: y as usize, size, blends: chunk[23] & 2 == 0, clears: chunk[23] & 1 != 0 });
            // As browsers play it: a delay this short means none was set.
            delays.push(Some(number(&chunk[20..])).filter(|ms| *ms > 10).unwrap_or(100));
        }
        file.seek_relative(left).ok()?;
        at += 8 + u64::from(length) + u64::from(length % 2);
    }
    (!delays.is_empty()).then_some(((w, h), frames, delays))
}

impl WebpFrame {
    /// The frame's own file bytes as a WebP by itself, which can be decoded apart from the rest.
    fn read(&self, file: &mut fs::File) -> std::io::Result<Vec<u8>> {
        let mut data = b"RIFF\0\0\0\0WEBP".to_vec();
        let mut picture = Vec::new();
        file.seek(SeekFrom::Start(self.at))?;
        file.take(self.bytes as u64).read_to_end(&mut picture)?;
        if picture.starts_with(b"ALPH") {
            data.extend(b"VP8X\x0a\0\0\0\x10\0\0\0");
            data.extend(&(self.size.0 - 1).to_le_bytes()[..3]);
            data.extend(&(self.size.1 - 1).to_le_bytes()[..3]);
        }
        data.extend(picture);
        let length = data.len() as u32 - 8;
        data[4..8].copy_from_slice(&length.to_le_bytes());
        Ok(data)
    }

    /// Puts `picture`, or nothing at all, in the frame's place on a canvas `width` across.
    fn draw(&self, canvas: &mut [u8], width: usize, picture: Option<&[u8]>) {
        let across = self.size.0 as usize * 4;
        for row in 0..self.size.1 as usize {
            let start = ((self.y + row) * width + self.x) * 4;
            let to = &mut canvas[start..start + across];
            let Some(from) = picture.map(|p| &p[row * across..][..across]) else {
                to.fill(0);
                continue;
            };
            if !self.blends {
                to.copy_from_slice(from);
                continue;
            }
            for (to, from) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
                match from[3] {
                    0 => {}
                    255 => *to = *from,
                    alpha => {
                        let (over, under) = (u32::from(alpha) * 255, u32::from(to[3]) * (255 - u32::from(alpha)));
                        for i in 0..3 {
                            to[i] = ((u32::from(from[i]) * over + u32::from(to[i]) * under) / (over + under)) as u8;
                        }
                        to[3] = ((over + under) / 255) as u8;
                    }
                }
            }
        }
    }
}

/// Seconds a frame for an animated WebP whose frames stay `delays` ms: its shortest ones, which
/// ms round to 66 and 67 at 15 fps. A still stretch is one long frame, so it only divides.
fn webp_step(delays: &[u32]) -> f64 {
    // The last frame is held for whatever was left.
    let timed = &delays[..(delays.len() - 1).max(1)];
    let least = *timed.iter().min().unwrap();
    let (count, sum) = timed.iter().filter(|ms| **ms <= least + 1).fold((0., 0.), |(n, sum), ms| (n + 1., sum + f64::from(*ms)));
    let step = (sum / count / 1000.).max(1. / 60.);
    step / (step / 0.1).ceil().max(1.)
}

/// The longest animated WebP opened: its still stretches are written out frame by frame.
const WEBP_SECONDS: f64 = 3600.;

/// An animated WebP as a lossless video for the preview and the export, since ffmpeg cannot
/// seek in one and before version 9 cannot read one. None for a file ffmpeg reads itself.
/// Transparent parts come out in the color stored under them.
pub fn decoded(path: &Path) -> Result<Option<Temp>, String> {
    use unisic_capture::image::{ImageFormat, load_from_memory_with_format};
    let Some(((w, h), frames, delays)) = webp_frames(path) else { return Ok(None) };
    let rate = 1. / webp_step(&delays);
    let (video, log) = (Temp::new("webp", "mkv")?, Temp::new("log", "txt")?);
    let mut args = strings(&["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-r", &format!("{rate:.6}"), "-i", "-"]);
    args.extend(ffmpeg::lossless_args(false));
    args.extend(strings(&["-g", "15", &video.0.to_string_lossy()]));
    let mut child = ffmpeg::Child::spawn(&args, Stdio::piped(), &log.0)?;
    let mut pipe = child.stdin().ok_or("ffmpeg has no input pipe")?;
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let (mut canvas, mut until, mut written) = (vec![0; w as usize * h as usize * 4], 0., 0u64);
    // One frame takes longer to decode than to show at 1080p, but needs none of the others: a
    // handful at a time, each on a thread of its own, then drawn in order.
    let at_once = thread::available_parallelism().map_or(4, |n| n.get().clamp(1, 8));
    for (frames, delays) in frames.chunks(at_once).zip(delays.chunks(at_once)) {
        let data = frames.iter().map(|f| f.read(&mut file)).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        let decode = |data: Vec<u8>| load_from_memory_with_format(&data, ImageFormat::WebP).map(|p| p.into_rgba8()).map_err(|e| e.to_string());
        let pictures: Vec<_> = thread::scope(|scope| {
            let running: Vec<_> = data.into_iter().map(|data| scope.spawn(move || decode(data))).collect();
            running.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("the WebP decoder failed".into()))).collect()
        });
        for ((frame, picture), ms) in frames.iter().zip(pictures).zip(delays) {
            let picture = picture?;
            if picture.dimensions() != frame.size {
                return Err("a WebP frame is not the size it says".into());
            }
            frame.draw(&mut canvas, w as usize, Some(&picture));
            until += f64::from(*ms) / 1000.;
            while (written as f64) < (until * rate).round() {
                if pipe.write_all(&canvas).is_err() {
                    // ffmpeg went away: its own words say why.
                    drop(pipe);
                    return Err(wait(&mut child).err().unwrap_or_else(|| "ffmpeg stopped reading".into()));
                }
                written += 1;
            }
            if frame.clears {
                frame.draw(&mut canvas, w as usize, None);
            }
        }
    }
    drop(pipe);
    wait(&mut child).map(|()| Some(video))
}

fn wait(child: &mut ffmpeg::Child) -> Result<(), String> {
    loop {
        if let Some(result) = child.poll() {
            return result;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn probe(path: &Path) -> Result<Probe, String> {
    if !path.exists() {
        return Err(tr("Recording file not found").into());
    }
    if let Some(((width, height), _, delays)) = webp_frames(path) {
        let duration = delays.iter().map(|ms| f64::from(*ms)).sum::<f64>() / 1000.;
        let probe = Probe { duration, frame_duration: webp_step(&delays), width, height };
        return if duration > WEBP_SECONDS { Err(tr("Could not read the recording duration").into()) } else { Ok(probe) };
    }
    let said = ffprobe(&["-select_streams", "v:0", "-show_entries", "stream=avg_frame_rate,width,height:format=duration", "-of", "default=nw=1"], path);
    let probe = parse_probe(&said.map_err(|e| tr(if e == MISSING_PROBE { MISSING_PROBE } else { "Could not read the recording duration" }).to_string())?);
    if probe.duration <= 0. { Err(tr("Could not read the recording duration").into()) } else { Ok(probe) }
}

// Keyed lines: the order across sections is not a contract worth leaning on.
fn parse_probe(said: &str) -> Probe {
    let mut probe = Probe::default();
    for (key, value) in said.lines().filter_map(|l| l.split_once('=')) {
        let value = value.trim();
        match key.trim() {
            "duration" => probe.duration = value.parse().unwrap_or(0.),
            "width" => probe.width = value.parse().unwrap_or(0),
            "height" => probe.height = value.parse().unwrap_or(0),
            // "30/1", "30000/1001"; "0/0" when unknown.
            "avg_frame_rate" => {
                if let Some((Ok(num), Ok(den))) = value.split_once('/').map(|(n, d)| (n.parse::<f64>(), d.parse::<f64>())) {
                    if num > 0. && den > 0. {
                        probe.frame_duration = den / num;
                    }
                }
            }
            _ => {}
        }
    }
    probe
}

/// The times a stream copy can start at, ascending, from the packet flags (no decoding).
pub fn keyframes(path: &Path) -> Result<Vec<f64>, String> {
    let keys = parse_keyframes(&ffprobe(&["-select_streams", "v:0", "-show_entries", "packet=pts_time,flags:format=start_time", "-of", "csv=p=1"], path)?);
    if keys.is_empty() { Err("no keyframes".into()) } else { Ok(keys) }
}

/// Where a stream copy asked to start at `t` would really start: the keyframe at or before
/// it. Reads one packet, for a file hours long.
pub fn keyframe_before(path: &Path, t: f64) -> Result<f64, String> {
    let said = ffprobe(&["-select_streams", "v:0", "-read_intervals", &format!("{t}%+#1"), "-show_entries", "packet=pts_time,flags:format=start_time", "-of", "csv=p=1"], path)?;
    parse_keyframes(&said).first().copied().ok_or("no keyframe".into())
}

fn parse_keyframes(said: &str) -> Vec<f64> {
    let (mut start, mut raw) = (0., Vec::new());
    for line in said.lines() {
        let cols: Vec<&str> = line.trim().split(',').collect();
        match cols[..] {
            ["format", s, ..] => start = s.parse().unwrap_or(start), // "N/A" keeps 0
            ["packet", t, flags, ..] if flags.trim().starts_with('K') => raw.extend(t.parse::<f64>()),
            _ => {}
        }
    }
    let mut keys: Vec<f64> = raw.into_iter().map(|t| t - start).filter(|t| *t >= -0.001).map(|t| t.max(0.)).collect();
    keys.sort_by(f64::total_cmp);
    keys
}

/// The file's first timestamp, and how long before a time its picture's packets end: the wait
/// for B-frames, and half a frame, as Matroska rounds a time by up to half a millisecond.
fn joint_times(path: &Path) -> Result<(f64, f64), String> {
    let said = ffprobe(&["-select_streams", "v:0", "-show_entries", "stream=has_b_frames,avg_frame_rate:format=start_time", "-of", "default=nw=1"], path)?;
    let value = |key: &str| said.lines().find_map(|l| l.trim().strip_prefix(key)?.parse::<f64>().ok()).unwrap_or(0.);
    Ok((value("start_time="), (value("has_b_frames=") + 0.5) * parse_probe(&said).frame_duration))
}

/// The keyframe at or before `t`: where a stream copy would really start. Backwards only,
/// so it can never drop a frame that was asked for.
pub fn snap_start(keyframes: &[f64], t: f64, duration: f64) -> f64 {
    let Some(first) = keyframes.first() else { return t };
    keyframes.iter().take_while(|k| **k <= t + 0.001).last().unwrap_or(first).clamp(0., duration)
}

pub fn audio_tracks(path: &Path) -> Result<Vec<Track>, String> {
    if is_gif(path) {
        return Ok(Vec::new());
    }
    let said = ffprobe(&["-select_streams", "a", "-show_entries", "stream=index:stream_tags=title,name,handler_name", "-of", "json"], path)?;
    Ok(parse_tracks(&said))
}

fn parse_tracks(json: &str) -> Vec<Track> {
    // The mix's title in every language the original was shipped in.
    const MIX: [&str; 5] = ["Mix", "Miks", "Mezcla", "Микс", "混合"];
    let value: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let streams = value["streams"].as_array().cloned().unwrap_or_default();
    let tracks = streams.iter().enumerate().map(|(n, stream)| {
        let tag = |key: &str| stream["tags"][key].as_str().unwrap_or("").to_string();
        // MP4 names every nameless track "SoundHandler".
        let label = [tag("title"), tag("name"), tag("handler_name")].into_iter().find(|l| !l.is_empty() && l != "SoundHandler").unwrap_or_default();
        let mix = n == 0 && MIX.contains(&label.as_str());
        Track { label: if label.is_empty() { arg(tr("Track %1"), &[&(n + 1)]) } else { label }, mix }
    });
    tracks.collect()
}

fn cache() -> Result<PathBuf, String> {
    let dir = unisic_log::paths::cache_dir().unwrap_or_else(env::temp_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// A file of ours in the cache folder, removed on drop. Ones an hour old, left by a run that
/// was killed, are swept when the next is made; the age keeps the sweep off a running export
/// of another process, and this one's are left alone: a trim window can stay open for hours.
#[derive(Debug)]
pub struct Temp(pub PathBuf);

impl Temp {
    fn new(kind: &str, ext: &str) -> Result<Self, String> {
        static SERIAL: AtomicU32 = AtomicU32::new(0);
        let dir = cache()?;
        let old = |p: &Path| p.metadata().and_then(|m| m.modified()).is_ok_and(|m| SystemTime::now().duration_since(m).is_ok_and(|age| age > Duration::from_secs(3600)));
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("unisic-trim-") && !name.contains(&format!("-{}-", process::id())) && old(&entry.path()) {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(Self(dir.join(format!("unisic-trim-{kind}-{}-{}.{ext}", process::id(), SERIAL.fetch_add(1, Relaxed)))))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Runs ffmpeg to its end. `progress` gets 0..1 of `length` seconds written; a set `cancel`
/// kills it.
fn run(args: &[String], length: f64, progress: &dyn Fn(f64), cancel: &AtomicBool) -> Result<(), String> {
    let (log, report) = (Temp::new("log", "txt")?, Temp::new("progress", "txt")?);
    let mut full = vec!["-progress".to_string(), report.0.to_string_lossy().into_owned()];
    full.extend_from_slice(args);
    let mut child = ffmpeg::Child::spawn(&full, Stdio::null(), &log.0)?;
    loop {
        if let Some(result) = child.poll() {
            return result;
        }
        if cancel.load(Relaxed) {
            return Err("cancelled".into());
        }
        if length > 0. {
            let said = fs::read_to_string(&report.0).unwrap_or_default();
            if let Some(us) = said.lines().rev().find_map(|l| l.strip_prefix("out_time_us=")?.trim().parse::<f64>().ok()) {
                progress((us / (length * 1e6)).clamp(0., 1.));
            }
        }
        thread::sleep(Duration::from_millis(40));
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

/// `tiles` evenly spaced frames of the file in one PNG row, `height` px tall. One pass and
/// one decode instead of one per tile; over-sampled, so a resize never renders it again.
/// `keys`: of the keyframes alone, a tenth of the time at 1440p; a tile then shows the
/// keyframe nearest to its time.
pub fn filmstrip(path: &Path, duration: f64, tiles: u32, height: u32, keys: bool) -> Result<(Temp, u32), String> {
    let (tiles, height) = (tiles.clamp(8, 96), height.clamp(32, 160));
    let strip = Temp::new("strip", "png")?;
    // The last keyframe is held to the end, where the row would be black.
    let vf = format!("fps={:.6},scale=-1:{height},tpad=stop_mode=clone:stop=-1,tile={tiles}x1", f64::from(tiles) / duration.max(0.001));
    // Every frame on every core would starve the preview's own decoder, and that is waited for.
    // `-discard` skips the reading too, but only in MP4 and MOV; `-skip_frame` works everywhere.
    let mut args = strings(if keys { &["-discard:v", "nokey", "-skip_frame:v", "nokey"] } else { &["-threads", "4"] });
    args.extend(strings(&["-i", &path.to_string_lossy(), "-vf", &vf, "-frames:v", "1"]));
    args.push(strip.0.to_string_lossy().into_owned());
    run(&args, 0., &|_| (), &AtomicBool::new(false))?;
    if strip.0.exists() { Ok((strip, tiles)) } else { Err("no filmstrip".into()) }
}

/// The frame at `t` at full size and with its `look`, as PNG.
pub fn frame_png(path: &Path, t: f64, look: Look) -> Result<Vec<u8>, String> {
    let filter = look.around("null");
    let mut command = Command::new(ffmpeg::find()?);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let out = command
        .args(["-nostats", "-loglevel", "error", "-ss", &format!("{:.3}", t.max(0.)), "-i"])
        .arg(path)
        .args(["-vf", &filter, "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() && !out.stdout.is_empty() { Ok(out.stdout) } else { Err(tr("Could not read this frame").into()) }
}

/// The crop of a `w` x `h` source at `aspect` ("16:9", "9:16", "1:1"), slid along its free
/// axis by `pos` (0..1). None when the aspect is the source's own or unknown.
pub fn crop_rect(aspect: &str, w: u32, h: u32, pos: f64) -> Option<[u32; 4]> {
    let r = match aspect {
        "16:9" => 16. / 9.,
        "9:16" => 9. / 16.,
        "1:1" => 1.,
        _ => return None,
    };
    if w == 0 || h == 0 {
        return None;
    }
    let cw = w.min((f64::from(h) * r).round() as u32) & !1;
    let ch = h.min((f64::from(cw) / r).round() as u32) & !1;
    if cw >= w && ch >= h {
        return None;
    }
    Some([(f64::from(w - cw) * pos).round() as u32 & !1, (f64::from(h - ch) * pos).round() as u32 & !1, cw, ch])
}

/// How the picture is turned and colored. The default leaves it as recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// Mirrored left to right, before the turns.
    pub mirror: bool,
    /// Quarter turns clockwise, 0 to 3.
    pub turns: u8,
    /// Each -100 to 100, 0 as recorded.
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
}

impl Look {
    pub fn turn(&mut self, clockwise: bool) {
        self.turns = (self.turns + if clockwise { 1 } else { 3 }) % 4;
    }

    /// Mirrors the picture as it is seen now: top to bottom, or left to right.
    pub fn flip(&mut self, vertical: bool) {
        self.turns = (if vertical { 6 } else { 4 } - self.turns) % 4;
        self.mirror = !self.mirror;
    }

    /// The size a picture of `size` has once turned.
    pub fn size(&self, (w, h): (u32, u32)) -> (u32, u32) {
        if self.turns % 2 == 1 { (h, w) } else { (w, h) }
    }

    /// The filter chain `inner` run on the turned picture, then the colors. `inner` itself
    /// when nothing is changed.
    pub fn around(&self, inner: &str) -> String {
        let turned = match (self.mirror, self.turns) {
            (false, 0) => "",
            (true, 0) => "hflip",
            (false, 1) => "transpose=1",
            (false, 2) => "hflip,vflip",
            (false, _) => "transpose=2",
            (true, 1) => "transpose=3",
            (true, 2) => "vflip",
            (true, _) => "transpose=0",
        };
        // lutyuv knows the range of the picture (limited or full, 8 or 10 bits) and cuts the
        // result off to whole numbers, so half a step is added.
        let mut colors = Vec::new();
        if self.brightness != 0 || self.contrast != 0 {
            let (k, b) = (1. + f64::from(self.contrast) / 100., f64::from(self.brightness) / 200.);
            colors.push(format!("y='clip((val-(minval+maxval)/2)*{k:.2}+(minval+maxval)/2+(maxval-minval)*{b:.3}+0.5,minval,maxval)'"));
        }
        if self.saturation != 0 {
            let k = 1. + f64::from(self.saturation) / 100.;
            colors.extend(["u", "v"].map(|c| format!("{c}='clip((val-ceil((minval+maxval)/2))*{k:.2}+ceil((minval+maxval)/2)+0.5,minval,maxval)'")));
        }
        let colors = if colors.is_empty() { String::new() } else { format!("lutyuv={}", colors.join(":")) };
        [turned, inner, &colors].into_iter().filter(|f| !f.is_empty()).collect::<Vec<_>>().join(",")
    }
}

pub const EVEN_CROP: &str = "crop=trunc(iw/2)*2:trunc(ih/2)*2";

/// Even-sized crop (4:2:0 needs it) and a downscale so the shorter side is `short_side`
/// px (0 = as recorded), with the size it leaves. Never upscales.
pub fn video_tail(src: (u32, u32), crop: Option<[u32; 4]>, short_side: u32) -> (String, (u32, u32)) {
    let (mut w, mut h) = src;
    let mut chain = match crop {
        Some([x, y, cw, ch]) if cw > 0 && ch > 0 && (cw < w || ch < h) => {
            (w, h) = (cw & !1, ch & !1);
            vec![format!("crop={w}:{h}:{x}:{y}")]
        }
        _ => vec![EVEN_CROP.to_string()],
    };
    let shortest = w.min(h);
    if short_side > 0 && shortest > short_side {
        let f = f64::from(short_side) / f64::from(shortest);
        let even = |v: u32| (((f64::from(v) * f / 2.).round() as u32) * 2).max(2);
        (w, h) = (even(w), even(h));
        chain.push(format!("scale={w}:{h}"));
    }
    (chain.join(","), (w, h))
}

fn title_args(stream: usize, name: &str) -> [String; 4] {
    // Both forms: MP4 keeps a track's name in handler_name, Matroska and WebM in title.
    [format!("-metadata:s:a:{stream}"), format!("title={name}"), format!("-metadata:s:a:{stream}"), format!("handler_name={name}")]
}

fn untouched(gain: f64) -> bool {
    (gain - 1.).abs() < 1e-9
}

/// A stretch of one audio track played at `level` (0 silences it, 2 doubles it), in source
/// seconds. Its edges ramp over FADE inside it, so a cut does not click.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub from: f64,
    pub to: f64,
    pub level: f64,
}

pub const FADE: f64 = 0.05;

/// The level `regions` (apart, ascending) give a track at source second `t`: 1 outside them.
pub fn level_at(regions: &[Region], t: f64) -> f64 {
    regions.iter().find(|r| t >= r.from && t <= r.to).map_or(1., |r| 1. + (r.level - 1.) * ((t - r.from).min(r.to - t) / FADE).min(1.))
}

/// The audio filter that plays a track at `gain` shaped by its `regions`, as `level_at`
/// does, on a stream whose time 0 is source second `offset`. None when it changes nothing.
pub fn shape(gain: f64, regions: &[Region], offset: f64) -> Option<String> {
    if regions.is_empty() {
        return (!untouched(gain)).then(|| format!("volume={gain:.3}"));
    }
    let s = format!("(t+{offset:.3})");
    let mut level = "1".to_string();
    for r in regions.iter().rev() {
        let (a, b) = (r.from, r.to);
        level = format!("if(between({s},{a:.3},{b:.3}),1{:+.3}*min(1,min({s}-{a:.3},{b:.3}-{s})/{FADE}),{level})", r.level - 1.);
    }
    // volume evaluates its expression once a frame: 240-sample frames step a fade every 5 ms.
    Some(format!("asetnsamples=n=240:p=0,volume='{gain:.3}*{level}':eval=frame"))
}

fn shape_of(regions: &[Vec<Region>], track: usize, gain: f64, offset: f64) -> Option<String> {
    shape(gain, regions.get(track).map_or(&[], Vec::as_slice), offset)
}

/// The loudest sample of each of `bins` equal slices of each of the first `tracks` audio
/// tracks, 0..1. One decode at 8 kHz mono; `bins` floats a track held.
pub fn peaks(path: &Path, tracks: usize, duration: f64, bins: usize) -> Result<Vec<Vec<f32>>, String> {
    if tracks == 0 || bins == 0 || duration <= 0. {
        return Ok(Vec::new());
    }
    // aformat after aresample, or amerge cannot pick a layout.
    let pad = format!("aresample=8000,aformat=sample_fmts=flt:channel_layouts=mono,apad=whole_dur={duration:.3}");
    let mut graph: Vec<String> = (0..tracks).map(|i| format!("[0:a:{i}]{pad}[p{i}]")).collect();
    let legs: String = (0..tracks).map(|i| format!("[p{i}]")).collect();
    graph.push(if tracks == 1 { "[p0]anull[out]".to_string() } else { format!("{legs}amerge=inputs={tracks}[out]") });
    let mut args = strings(&["-i", &path.to_string_lossy(), "-filter_complex", &graph.join(";"), "-map", "[out]", "-t", &format!("{duration:.3}")]);
    args.extend(strings(&["-f", "f32le", "-c:a", "pcm_f32le", "-"]));
    let log = Temp::new("log", "txt")?;
    let (mut child, mut out) = ffmpeg::Child::reader(&args, &log.0)?;
    let mut peaks = vec![vec![0f32; bins]; tracks];
    let per_bin = 8000. * duration / bins as f64;
    let (mut buf, mut sample, mut used) = (vec![0u8; 64 * 1024], 0usize, 0usize);
    loop {
        let n = std::io::Read::read(&mut out, &mut buf[used..]).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        used += n;
        let whole = used / (4 * tracks) * (4 * tracks);
        for frame in buf[..whole].chunks_exact(4 * tracks) {
            let bin = ((sample as f64 / per_bin) as usize).min(bins - 1);
            for (t, b) in frame.as_chunks::<4>().0.iter().enumerate() {
                let v = f32::from_le_bytes(*b).abs().min(1.);
                peaks[t][bin] = peaks[t][bin].max(v);
            }
            sample += 1;
        }
        buf.copy_within(whole..used, 0);
        used -= whole;
    }
    loop {
        match child.poll() {
            Some(Ok(())) => return Ok(peaks),
            Some(Err(e)) => return Err(e),
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// atempo steps for `speed`, None at 1. Each step stays within 0.5..2, which every ffmpeg
/// takes (older ones refuse more in one).
pub(crate) fn tempo(speed: f64) -> Option<String> {
    if !speed.is_finite() || speed <= 0. || (speed - 1.).abs() < 0.001 {
        return None;
    }
    let (mut left, mut steps) = (speed, Vec::new());
    while !(0.5..=2.).contains(&left) {
        let step = if left > 2. { 2. } else { 0.5 };
        steps.push(format!("atempo={step:.1}"));
        left /= step;
    }
    steps.push(format!("atempo={left:.4}"));
    Some(steps.join(","))
}

/// A stretch of the file on the timeline, played `speed` times as fast. Source seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub from: f64,
    pub to: f64,
    pub speed: f64,
}

/// The most clips an export takes: an input each, and Windows starts no program with
/// more than 32767 characters of arguments.
pub const MAX_CLIPS: usize = 40;

impl Clip {
    /// The seconds it takes in the saved file.
    pub fn length(&self) -> f64 {
        (self.to - self.from) / self.speed
    }
}

/// The seconds `clips` take one after another.
pub fn length_of(clips: &[Clip]) -> f64 {
    clips.iter().map(Clip::length).sum()
}

/// `clips` with neighbors that only a split keeps apart made one, and empty ones left out.
/// The saved file is the same, with fewer decoders.
pub fn joined(clips: &[Clip]) -> Vec<Clip> {
    let mut out: Vec<Clip> = Vec::with_capacity(clips.len());
    for clip in clips.iter().filter(|c| c.to - c.from >= 0.01 && c.speed > 0.) {
        match out.last_mut() {
            Some(last) if (last.to - clip.from).abs() < 1e-6 && last.speed == clip.speed => last.to = clip.to,
            _ => out.push(*clip),
        }
    }
    out
}

/// The saved clip's fades from and to black and silence, in its own seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fades {
    length: f64,
    fade_in: f64,
    fade_out: f64,
}

impl Fades {
    /// `ends`: the seconds each fade takes of a clip of `length`. Two that would meet share it.
    pub fn new(length: f64, ends: (f64, f64)) -> Self {
        let (fade_in, fade_out) = (ends.0.max(0.), ends.1.max(0.));
        let fit = (length / (fade_in + fade_out)).min(1.);
        Self { length, fade_in: fade_in * fit, fade_out: fade_out * fit }
    }

    /// How much of the picture and sound is left at second `t` of the saved clip: 0 to 1.
    pub fn level(&self, t: f64) -> f64 {
        let ramp = |along: f64, fade: f64| if fade > 0. { (along / fade).clamp(0., 1.) } else { 1. };
        ramp(t, self.fade_in).min(ramp(self.length - t, self.fade_out))
    }

    /// The filters that fade the joined clips. `name`: `fade` for the picture, `afade` for
    /// the sound; both ramp as `level` does.
    fn filter(&self, name: &str) -> String {
        let ends = [("in", 0., self.fade_in), ("out", self.length - self.fade_out, self.fade_out)];
        ends.iter().filter(|(_, _, d)| *d > 0.0005).map(|(end, st, d)| format!("{name}=t={end}:st={st:.3}:d={d:.3}")).collect::<Vec<_>>().join(",")
    }
}

/// The filter graph that joins `clips`, clip n read from input n: the picture through `tail`
/// to [v], or left out for None, every kept track to its own output. Returns the -filter_complex value and the
/// audio's -map/-metadata arguments.
/// `rate`: the file's frames a second, held through every change of speed; None for a GIF,
/// whose inputs are whole files, cut here because it cannot be seeked.
/// `gains`: one per source track, below 0 = dropped. `mix_track`: that track is not cut
/// but rebuilt from the kept ones and written first.
/// `regions`: per source track, in source seconds.
/// `fade`: every track's filter once the clips are joined, empty for none.
#[allow(clippy::too_many_arguments)]
pub fn clip_graph(clips: &[Clip], rate: Option<f64>, tail: Option<&str>, gains: &[f64], regions: &[Vec<Region>], mix_track: Option<usize>, titles: &[String], mix_title: &str, fade: &str) -> (String, Vec<String>) {
    let kept: Vec<usize> = (0..gains.len()).filter(|i| gains[*i] >= 0. && Some(*i) != mix_track).collect();
    let remix = mix_track.is_some_and(|m| m < gains.len()) && !kept.is_empty();
    let (mut parts, mut concat_in) = (Vec::new(), String::new());
    for (n, clip) in clips.iter().enumerate() {
        let tempo = tempo(clip.speed);
        let mut video = match rate {
            Some(_) => "setpts=PTS".to_string(),
            None => format!("trim=start={:.3}:end={:.3},setpts=(PTS-STARTPTS)", clip.from, clip.to),
        };
        if tempo.is_some() {
            video += &format!("/{:.4}", clip.speed);
        }
        if let Some(rate) = rate.filter(|r| *r > 0.) {
            video += &format!(",fps={rate:.6}:start_time=0");
        }
        if tail.is_some() {
            parts.push(format!("[{n}:v]{video}[v{n}]"));
            concat_in += &format!("[v{n}]");
        }
        for t in &kept {
            // A clip hears only its own stretches: the expression of all of them, once a clip,
            // would not fit a command line.
            let own: Vec<Region> = regions.get(*t).into_iter().flatten().filter(|r| r.to > clip.from && r.from < clip.to).copied().collect();
            // Sound that starts late or has a hole keeps its place beside the picture.
            let sound = ["aresample=async=1:first_pts=0".to_string()].into_iter().chain(shape(1., &own, clip.from)).chain(tempo.clone()).collect::<Vec<_>>().join(",");
            parts.push(format!("[{n}:a:{t}]{sound}[a{t}_{n}]"));
            concat_in += &format!("[a{t}_{n}]");
        }
    }
    let concat_out: String = kept.iter().map(|t| format!("[c{t}]")).collect();
    let picture = if tail.is_some() { "[vc]" } else { "" };
    parts.push(format!("{concat_in}concat=n={}:v={}:a={}{picture}{concat_out}", clips.len(), u8::from(tail.is_some()), kept.len()));
    if let Some(tail) = tail {
        parts.push(format!("[vc]{}[v]", if tail.is_empty() { "null" } else { tail }));
    }
    let mut mix_in = String::new();
    for t in &kept {
        let fade = (!fade.is_empty()).then(|| fade.to_string());
        let vol = [(!untouched(gains[*t])).then(|| format!("volume={:.3}", gains[*t])), fade].into_iter().flatten().collect::<Vec<_>>().join(",");
        let vol = if vol.is_empty() { "anull".to_string() } else { vol };
        if remix {
            parts.push(format!("[c{t}]{vol},asplit=2[o{t}][m{t}]"));
            mix_in += &format!("[m{t}]");
        } else {
            parts.push(format!("[c{t}]{vol}[o{t}]"));
        }
    }
    let (mut args, mut out) = (Vec::new(), 0);
    if remix {
        parts.push(format!("{mix_in}amix=inputs={}:duration=longest:normalize=0[mix]", kept.len()));
        args.extend(["-map".to_string(), "[mix]".to_string()]);
        args.extend(title_args(out, mix_title));
        out += 1;
    }
    for t in &kept {
        args.extend(["-map".to_string(), format!("[o{t}]")]);
        // Filtered streams inherit no source metadata.
        if let Some(title) = titles.get(*t).filter(|t| !t.is_empty()) {
            args.extend(title_args(out, title));
        }
        out += 1;
    }
    (parts.join(";"), args)
}

/// Per-track maps for edited volumes: a muted track is not mapped, and -filter:a:N counts
/// the kept tracks, not the source's.
pub fn audio_edit_args(webm: bool, gains: &[f64], regions: &[Vec<Region>], offset: f64) -> Vec<String> {
    let (mut args, mut kept) = (Vec::new(), 0);
    for (i, gain) in gains.iter().enumerate().filter(|(_, g)| **g >= 0.) {
        args.extend(["-map".to_string(), format!("0:a:{i}")]);
        if let Some(filter) = shape_of(regions, i, *gain, offset) {
            args.extend([format!("-filter:a:{kept}"), filter]);
        }
        kept += 1;
    }
    if kept > 0 {
        args.extend(strings(audio::encoder_args(webm)));
    }
    args
}

/// As `audio_edit_args`, with the mix track replaced by a new mix of the kept stems at
/// their gains, written first. Every stem is read once and split: a stream two graphs read
/// in small frames stalls ffmpeg 7 beside a video filter.
pub fn audio_remix_args(webm: bool, gains: &[f64], regions: &[Vec<Region>], offset: f64, mix_track: usize, titles: &[String], mix_title: &str) -> Vec<String> {
    let stems: Vec<usize> = (0..gains.len()).filter(|i| *i != mix_track && gains[*i] >= 0.).collect();
    if stems.is_empty() {
        return Vec::new(); // every stem muted: the file goes out without sound
    }
    let mut filters: Vec<String> = stems.iter().enumerate().map(|(n, i)| format!("[0:a:{i}]{},asplit=2[s{n}][o{n}]", shape_of(regions, *i, gains[*i], offset).unwrap_or("anull".into()))).collect();
    let legs: String = (0..stems.len()).map(|n| format!("[s{n}]")).collect();
    filters.push(format!("{legs}amix=inputs={}:duration=longest:normalize=0[remix]", stems.len()));
    let mut args = vec!["-filter_complex".to_string(), filters.join(";"), "-map".to_string(), "[remix]".to_string()];
    args.extend(title_args(0, mix_title));
    for (n, i) in stems.iter().enumerate() {
        args.extend(["-map".to_string(), format!("[o{n}]")]);
        // Filtered streams inherit no source metadata.
        if let Some(title) = titles.get(*i).filter(|t| !t.is_empty()) {
            args.extend(title_args(n + 1, title));
        }
    }
    args.extend(strings(audio::encoder_args(webm)));
    args
}

#[derive(Clone, Debug, Default)]
pub struct Export {
    pub path: PathBuf,
    /// `decoded` of an animated WebP, which is then read in its place.
    pub decoded: Option<Arc<Temp>>,
    /// What the saved file plays, in its order.
    pub clips: Vec<Clip>,
    /// Stream copy; the start of every joined clip must already sit on a keyframe. Only honored
    /// at the file's own speed with no crop, scale, look or fade, since a copy can do none of them.
    pub lossless: bool,
    /// One per audio track, below 0 = dropped. Empty or all 1: the sound is untouched.
    pub gains: Vec<f64>,
    /// Per audio track, the stretches played louder or quieter than its gain.
    pub regions: Vec<Vec<Region>>,
    pub mix_track: Option<usize>,
    pub titles: Vec<String>,
    pub look: Look,
    /// Seconds of the saved clip its start and its end fade over.
    pub fades: (f64, f64),
    /// In px of the turned picture.
    pub crop: Option<[u32; 4]>,
    /// The file's own size, before any turn.
    pub size: (u32, u32),
    /// The file's seconds per frame; 0 when unknown.
    pub frame_duration: f64,
    pub short_side: u32,
    /// The clip's title, which becomes the file name; empty for "<source>-trimmed".
    pub name: String,
    pub quality_percent: u32,
    /// The most the picture may take, from `Probe::ceiling_kbps`.
    pub max_kbps: Option<u32>,
    pub gif_quality: u32,
    /// 0 = the recording's quality, then the levels of `level_quality`, each smaller.
    pub level: usize,
    /// Settings::videoEncoder, resolved as for a recording: "auto" takes hardware that works.
    pub encoder: String,
}

impl Export {
    /// Where the export goes: next to the source, past every existing file and the
    /// `taken` names of exports still running (they exist only once ffmpeg writes).
    pub fn output(&self, taken: &[PathBuf]) -> Result<PathBuf, String> {
        let clips = joined(&self.clips);
        if !self.path.exists() || clips.len() > MAX_CLIPS || length_of(&clips) < 0.05 {
            return Err(tr("Invalid trim range").into());
        }
        ffmpeg::find().map_err(|_| tr("Trimming requires ffmpeg"))?;
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        // Whatever a file system or a shell would trip over turns into a dash.
        let clean: String = self.name.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).collect();
        let mut base: String = clean.trim().chars().take(120).collect();
        if base.is_empty() || base.starts_with('.') {
            base = format!("{stem}-trimmed");
        }
        let ext = self.path.extension().unwrap_or_default().to_string_lossy();
        let dir = self.path.parent().unwrap_or(Path::new("."));
        let mut output = dir.join(format!("{base}.{ext}"));
        let mut n = 0;
        while output.exists() || taken.contains(&output) {
            n += 1;
            output = dir.join(format!("{base}-{n}.{ext}"));
        }
        Ok(output)
    }

    /// Whether the picture is copied: nothing asked of it needs an encoder.
    fn copies(&self) -> bool {
        let reframed = self.look.around(&video_tail(self.look.size(self.size), self.crop, self.short_side).0) != EVEN_CROP;
        let clips = joined(&self.clips);
        self.lossless && self.level == 0 && !reframed && !is_gif(&self.path) && self.decoded.is_none() && clips.iter().all(|c| tempo(c.speed).is_none()) && Fades::new(length_of(&clips), self.fades).filter("fade").is_empty()
    }

    /// The clips as a list for ffmpeg's concat demuxer, which joins them without decoding.
    /// `start`: the file's own first timestamp. `delay`: the seconds its B-frames keep a
    /// packet waiting; packets are cut by the time they are decoded, so without it the frames
    /// waiting at a clip's end would run into the next one.
    fn joint_list(&self, start: f64, delay: f64) -> String {
        let file = self.path.to_string_lossy().replace('\'', "'\\''");
        // Past the keyframe by less than a frame: a time rounded to before it would seek to the
        // keyframe before that.
        let clip = |c: &Clip| {
            let (from, to) = (c.from + start + 0.0005, c.to + start - delay);
            format!("file '{file}'\ninpoint {from:.6}\noutpoint {:.6}\nduration {:.6}\n", to.max(from + 0.001), c.to - c.from)
        };
        "ffconcat version 1.0\n".to_string() + &joined(&self.clips).iter().map(clip).collect::<String>()
    }

    /// The ffmpeg runs of this export, in order, with `scratch` as the GIF's palette or the
    /// list of clips a copy joins.
    fn steps(&self, output: &Path, scratch: &Path) -> Vec<Vec<String>> {
        let clips = joined(&self.clips);
        let first = clips[0];
        let (tail, out) = video_tail(self.look.size(self.size), self.crop, self.short_side);
        let mut tail = self.look.around(&tail);
        let fades = Fades::new(length_of(&clips), self.fades);
        let faded = fades.filter("fade");
        let (input, output) = (self.decoded.as_ref().map_or(&self.path, |d| &d.0).to_string_lossy().into_owned(), output.to_string_lossy().into_owned());
        if is_gif(&self.path) {
            // A GIF cannot be seeked or copied mid-file: the clips are cut in the graph and
            // rendered again through the recorder's two palette passes.
            // `fade` scales the alpha of a GIF's bgra too, and paletteuse drops its dark frames.
            let faded = if faded.is_empty() { faded } else { format!("format=rgb24,{faded}") };
            let tail = [if tail != EVEN_CROP { &tail } else { "" }, &faded].into_iter().filter(|f| !f.is_empty()).collect::<Vec<_>>().join(",");
            let range = clip_graph(&clips, None, Some(&tail), &[], &[], None, &[], "", "").0;
            let inputs: Vec<String> = clips.iter().flat_map(|_| ["-i".to_string(), input.clone()]).collect();
            let palette = scratch.to_string_lossy().into_owned();
            let stats = if self.gif_quality >= 2 { "diff" } else { "full" };
            let (colors, dither) = gif_palette(self.gif_quality, self.level);
            let palette_input = clips.len();
            let step = |args: &[&str]| inputs.iter().cloned().chain(strings(args)).collect();
            return vec![
                step(&["-filter_complex", &format!("{range};[v]palettegen=max_colors={colors}:stats_mode={stats}[p]"), "-map", "[p]", &palette]),
                step(&["-i", &palette, "-filter_complex", &format!("{range};[v][{palette_input}:v]paletteuse=dither={dither}:diff_mode=rectangle[g]"), "-map", "[g]", &output]),
            ];
        }
        let webm = self.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("webm"));
        let shaped = |i: usize| self.regions.get(i).is_some_and(|r| !r.is_empty()) && Some(i) != self.mix_track;
        let edited = self.gains.iter().enumerate().any(|(i, g)| *g < 0. || !untouched(*g) || (*g >= 0. && shaped(i)));
        // -ss before -i: the streams' time 0 is the clip's start.
        let edit = || match self.mix_track.filter(|m| *m < self.gains.len()) {
            Some(mix) => audio_remix_args(webm, &self.gains, &self.regions, first.from, mix, &self.titles, tr("Mix")),
            None => audio_edit_args(webm, &self.gains, &self.regions, first.from),
        };
        // Joined, retimed and faded streams go through the graph, even for one clip.
        let graph = clips.len() > 1 || tempo(first.speed).is_some() || !faded.is_empty();
        if self.copies() && clips.len() > 1 {
            let (mut args, mut list) = (Vec::new(), 0);
            let mut sound = strings(&["-map", "0:a?", "-c:a", "copy"]);
            if edited {
                for clip in &clips {
                    args.extend(strings(&["-vn", "-ss", &format!("{:.3}", clip.from), "-t", &format!("{:.3}", clip.to - clip.from), "-i", &input]));
                }
                list = clips.len();
                let (filter, maps) = clip_graph(&clips, None, None, &self.gains, &self.regions, self.mix_track, &self.titles, tr("Mix"), "");
                sound.clear();
                if !maps.is_empty() {
                    sound = [strings(&["-filter_complex", &filter]), maps, strings(audio::encoder_args(webm))].concat();
                }
            }
            args.extend(strings(&["-f", "concat", "-safe", "0", "-i", &scratch.to_string_lossy(), "-map", &format!("{list}:v:0"), "-c:v", "copy"]));
            args.extend(sound);
            args.push(output);
            return vec![args];
        }
        if self.copies() {
            // Explicit maps: ffmpeg's own choice keeps one audio stream and would drop the
            // stems. make_zero rebases the timestamps instead of an edit list.
            let mut args = strings(&["-ss", &format!("{:.3}", first.from), "-i", &input, "-t", &format!("{:.3}", first.to - first.from)]);
            args.extend(strings(&["-avoid_negative_ts", "make_zero", "-map", "0:v:0", "-c:v", "copy"]));
            // A filter cannot run on a copied stream: edited sound is encoded, the picture still copied.
            args.extend(if edited { edit() } else { strings(&["-map", "0:a?", "-c:a", "copy"]) });
            args.push(output);
            return vec![args];
        }
        // An input per clip, -ss and -t before -i: each seeks to the keyframe before its start,
        // and clips out of the file's order never wait decoded for their turn. The decoders
        // share the threads, as each holds a frame per thread.
        let threads = (thread::available_parallelism().map_or(4, usize::from) / clips.len()).max(2).to_string();
        let mut args: Vec<String> = Vec::new();
        for clip in &clips {
            if clips.len() > 1 {
                args.extend(strings(&["-threads", &threads]));
            }
            args.extend(strings(&["-ss", &format!("{:.3}", clip.from), "-t", &format!("{:.3}", clip.to - clip.from), "-i", &input]));
        }
        let webp = self.decoded.is_some();
        let encoder = if webp { "software" } else { ffmpeg::resolve_encoder(&self.encoder, webm, out) };
        let vaapi = encoder == "vaapi";
        if !faded.is_empty() {
            tail = format!("{tail},{faded}");
        }
        if vaapi {
            args.splice(0..0, strings(&["-vaapi_device", "/dev/dri/renderD128"]));
            tail.push_str(",format=nv12,hwupload");
        }
        // Past its own filter arguments: the tail above is this export's filter. A WebM has no
        // ceiling, as when it is recorded, unless a level is to make it smaller.
        let codec = ffmpeg::video_args(webm, self.quality_percent, encoder);
        let vp9 = codec.iter().any(|a| a == "libvpx-vp9");
        let codec = ffmpeg::with_ceiling(codec, self.max_kbps.filter(|_| !webm || (self.level > 0 && !vp9))).split_off(if vaapi { 4 } else { 2 });
        let codec = if webp { ffmpeg::webp_args(1, self.gif_quality, webp_most(self.level)).split_off(2) } else { codec };
        if !graph {
            args.extend(strings(&["-vf", &tail]));
            args.extend(codec);
            args.extend(strings(&["-map", "0:v:0"]));
            if !webp {
                args.extend(if edited { edit() } else { audio::final_args(webm, &[]) });
            }
        } else {
            let rate = if self.frame_duration > 0. { 1. / self.frame_duration } else { 0. };
            let (filter, audio) = clip_graph(&clips, Some(rate), Some(&tail), &self.gains, &self.regions, self.mix_track, &self.titles, tr("Mix"), &fades.filter("afade"));
            args.extend(strings(&["-filter_complex", &filter, "-map", "[v]"]));
            args.extend(codec);
            if !audio.is_empty() {
                args.extend(audio);
                args.extend(strings(audio::encoder_args(webm)));
            }
        }
        at_level(&mut args, self.level);
        args.push(output);
        vec![args]
    }

    /// Writes the cut to `output` (from `Export::output`). A failure leaves no file.
    pub fn run(&self, output: &Path, progress: &dyn Fn(f64), cancel: &AtomicBool) -> Result<(), String> {
        let scratch = Temp::new("scratch", if is_gif(&self.path) { "png" } else { "txt" })?;
        if self.copies() {
            let (start, delay) = joint_times(&self.path)?;
            fs::write(&scratch.0, self.joint_list(start, delay)).map_err(|e| e.to_string())?;
        }
        let mut done = self.passes(output, &scratch.0, progress, cancel);
        // A hardware encoder that passed its probe can still fail on this frame or a busy
        // session: software once, as when recording.
        if let Err(e) = &done && !cancel.load(Relaxed) && !is_gif(&self.path) && self.decoded.is_none() && !self.copies() && self.encoder != "software" {
            eprintln!("unisic-record: {e}");
            done = Self { encoder: "software".into(), ..self.clone() }.passes(output, &scratch.0, progress, cancel);
        }
        done.map_err(|e| {
            let _ = fs::remove_file(output);
            arg(tr("Trim failed: %1"), &[&e])
        })
    }

    fn passes(&self, output: &Path, scratch: &Path, progress: &dyn Fn(f64), cancel: &AtomicBool) -> Result<(), String> {
        let steps = self.steps(output, scratch);
        let kept = length_of(&joined(&self.clips));
        let count = steps.len() as f64;
        for (i, mut args) in steps.into_iter().enumerate() {
            // The source's marks sit at its own times, wrong in a cut.
            args.splice(args.len() - 1..args.len() - 1, strings(&["-map_chapters", "-1"]));
            run(&args, kept, &|f| progress((i as f64 + f) / count), cancel)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speed_is_atempo_steps_ffmpeg_takes() {
        assert_eq!([1., 0., -1., f64::NAN].map(tempo), [None, None, None, None]);
        assert_eq!(tempo(2.).as_deref(), Some("atempo=2.0000"));
        assert_eq!(tempo(0.25).as_deref(), Some("atempo=0.5,atempo=0.5000"));
        assert_eq!(tempo(1.75).as_deref(), Some("atempo=1.7500"));
    }

    #[test]
    fn fades_follow_the_joined_clip_and_share_a_short_one() {
        let fades = Fades::new(3., (0.5, 0.25));
        for (t, level) in [(-1., 0.), (0., 0.), (0.25, 0.5), (0.5, 1.), (2.75, 1.), (2.875, 0.5), (3., 0.), (9., 0.)] {
            assert!((fades.level(t) - level).abs() < 1e-9, "{t}: {}", fades.level(t));
        }
        assert_eq!(fades.filter("afade"), "afade=t=in:st=0.000:d=0.500,afade=t=out:st=2.750:d=0.250");
        // Two fades longer than the clip meet where their shares do.
        let short = Fades::new(2., (3., 1.));
        assert_eq!((short.level(0.75), short.level(1.5), short.level(1.75)), (0.5, 1., 0.5));
        for none in [Fades::default(), Fades::new(2., (0., -1.)), Fades::new(0., (0., 0.))] {
            assert_eq!((none.level(0.), none.filter("fade")), (1., String::new()));
        }
    }

    #[test]
    fn an_encoder_that_only_is_listed_is_not_used() {
        for id in ["vaapi", "nvenc", "amf", "qsv"] {
            let export = Export { path: "a.mp4".into(), clips: vec![clip(0., 1., 1.)], size: (640, 480), encoder: id.into(), ..Export::default() };
            let args = &export.steps(Path::new("b.mp4"), Path::new("p.png"))[0];
            let hardware = args.iter().any(|a| a.starts_with("h264_"));
            assert_eq!(hardware, ffmpeg::hw_works(id), "{id}: {args:?}");
            assert_eq!(args.iter().filter(|a| *a == "-vf").count(), 1, "{args:?}");
            assert_eq!(args.iter().any(|a| a.contains("hwupload")), id == "vaapi" && hardware, "{args:?}");
        }
    }

    #[test]
    fn a_webm_is_encoded_as_when_recorded() {
        for choice in ["auto", "software"] {
            let export = Export { path: "a.webm".into(), clips: vec![clip(0., 1., 1.)], size: (640, 480), encoder: choice.into(), max_kbps: Some(900), ..Export::default() };
            let args = export.steps(Path::new("b.webm"), Path::new("p"))[0].join(" ");
            let codec = if ffmpeg::resolve_encoder(choice, true, (640, 480)) == "av1-nvenc" { "av1_nvenc" } else { "libvpx-vp9" };
            assert!(args.contains(&format!(" -vf {EVEN_CROP} -c:v {codec} ")) && !args.contains("-maxrate"), "{args}");
        }
    }

    #[test]
    fn probe_lines_are_read_by_key() {
        let p = parse_probe("width=400\nheight=300\navg_frame_rate=30000/1001\nduration=2.500000\n");
        assert_eq!((p.width, p.height, p.duration), (400, 300, 2.5));
        assert!((p.frame_duration - 1001. / 30000.).abs() < 1e-9);
        assert_eq!(parse_probe("avg_frame_rate=0/0\nduration=N/A\n"), Probe::default());
    }

    #[test]
    fn keyframes_are_relative_to_the_start_and_snap_backwards() {
        let keys = parse_keyframes("packet,1.000000,K__\npacket,1.033000,___\npacket,3.000000,K_\nformat,1.000000\n");
        assert_eq!(keys, [0., 2.]);
        assert_eq!([0.5, 1.9995, 2.0, 9.].map(|t| snap_start(&keys, t, 5.)), [0., 2., 2., 2.]);
        assert_eq!(snap_start(&[], 1.5, 5.), 1.5);
    }

    #[test]
    fn tracks_are_named_and_only_a_first_mix_counts() {
        let json = r#"{"streams":[{"index":1,"tags":{"title":"Mix"}},{"index":2,"tags":{"handler_name":"SoundHandler"}},{"index":3,"tags":{"handler_name":"Mix"}}]}"#;
        let tracks = parse_tracks(json);
        assert_eq!(tracks.iter().map(|t| (t.label.as_str(), t.mix)).collect::<Vec<_>>(), [("Mix", true), ("Track 2", false), ("Mix", false)]);
        // The title an export writes is the mix again when the file is opened, in every language.
        for code in unisic_i18n::LANGUAGES {
            let mix = unisic_i18n::translation_in(code, "", "", "Mix").unwrap_or("Mix");
            assert!(parse_tracks(&json.replace("Mix", mix))[0].mix, "{code}: {mix}");
        }
        assert!(unisic_i18n::known("", "", MISSING_PROBE));
    }

    #[test]
    fn crop_and_tail_match_the_original() {
        assert_eq!(crop_rect("9:16", 1920, 1080, 0.5), Some([656, 0, 608, 1080]));
        assert_eq!(crop_rect("1:1", 1920, 1080, 0.), Some([0, 0, 1080, 1080]));
        assert_eq!(crop_rect("16:9", 1920, 1080, 0.5), None);
        assert_eq!(crop_rect("", 1920, 1080, 0.5), None);
        assert_eq!(video_tail((1920, 1080), None, 0), (EVEN_CROP.into(), (1920, 1080)));
        assert_eq!(video_tail((1920, 1080), Some([656, 0, 608, 1080]), 480), ("crop=608:1080:656:0,scale=480:852".into(), (480, 852)));
        assert_eq!(video_tail((640, 360), None, 720), (EVEN_CROP.into(), (640, 360)));
    }

    #[test]
    fn turns_and_flips_undo_each_other() {
        let mut look = Look::default();
        assert_eq!((look.around(""), look.around(EVEN_CROP)), (String::new(), EVEN_CROP.into()), "as recorded adds no filter");
        for steps in [[true; 4], [true, false, true, false]] {
            steps.iter().for_each(|&s| look.turn(s));
            assert_eq!(look, Look::default());
        }
        (0..2).for_each(|_| look.flip(false));
        (0..2).for_each(|_| look.flip(true));
        assert_eq!(look, Look::default());
        look.flip(true);
        look.flip(false);
        assert_eq!(look.around("null"), "hflip,vflip,null", "both flips are half a turn");
    }

    // The expected strings are those of the original's ClipGraphTest.
    fn clip(from: f64, to: f64, speed: f64) -> Clip {
        Clip { from, to, speed }
    }

    #[test]
    fn only_a_split_between_two_clips_is_joined() {
        let clips = [clip(0., 1., 1.), clip(1., 2., 1.), clip(2., 3., 2.), clip(5., 5., 1.), clip(0., 1., 2.)];
        assert_eq!(joined(&clips), [clip(0., 2., 1.), clip(2., 3., 2.), clip(0., 1., 2.)]);
        assert_eq!(length_of(&clips), 3.);
    }

    #[test]
    fn graph_joins_clips_and_rebuilds_the_mix() {
        let regions = [vec![], vec![Region { from: 0.2, to: 0.4, level: 0. }]];
        let (filter, audio) = clip_graph(&[clip(2., 3.5, 2.), clip(0., 1., 1.)], Some(30.), Some(EVEN_CROP), &[1., 0.5, -1.], &regions, Some(0), &["Mix".into(), "System".into(), "Mic".into()], "Mix", "");
        assert_eq!(
            filter,
            "[0:v]setpts=PTS/2.0000,fps=30.000000:start_time=0[v0];[0:a:1]aresample=async=1:first_pts=0,atempo=2.0000[a1_0];\
             [1:v]setpts=PTS,fps=30.000000:start_time=0[v1];[1:a:1]aresample=async=1:first_pts=0,".to_string()
                + &shape(1., &regions[1], 0.).unwrap()
                + "[a1_1];[v0][a1_0][v1][a1_1]concat=n=2:v=1:a=1[vc][c1];[vc]crop=trunc(iw/2)*2:trunc(ih/2)*2[v];\
             [c1]volume=0.500,asplit=2[o1][m1];[m1]amix=inputs=1:duration=longest:normalize=0[mix]"
        );
        assert_eq!(audio.join(" "), "-map [mix] -metadata:s:a:0 title=Mix -metadata:s:a:0 handler_name=Mix -map [o1] -metadata:s:a:1 title=System -metadata:s:a:1 handler_name=System");
        let (filter, audio) = clip_graph(&[clip(0., 1., 1.)], None, Some(""), &[], &[], None, &[], "", "");
        assert_eq!(filter, "[0:v]trim=start=0.000:end=1.000,setpts=(PTS-STARTPTS)[v0];[v0]concat=n=1:v=1:a=0[vc];[vc]null[v]");
        assert!(audio.is_empty());
    }

    #[test]
    fn audio_edits_map_only_kept_tracks() {
        assert_eq!(audio_edit_args(false, &[1., -1., 0.25], &[], 0.).join(" "), "-map 0:a:0 -map 0:a:2 -filter:a:1 volume=0.250 -c:a aac -b:a 192k");
        assert!(audio_edit_args(true, &[-1.], &[], 0.).is_empty());
        assert_eq!(
            audio_remix_args(true, &[1., 1., 2.], &[], 0., 0, &["Mix".into(), "".into(), "Mic".into()], "Mix").join(" "),
            "-filter_complex [0:a:1]anull,asplit=2[s0][o0];[0:a:2]volume=2.000,asplit=2[s1][o1];[s0][s1]amix=inputs=2:duration=longest:normalize=0[remix] -map [remix] \
             -metadata:s:a:0 title=Mix -metadata:s:a:0 handler_name=Mix -map [o0] -map [o1] -metadata:s:a:2 title=Mic -metadata:s:a:2 handler_name=Mic -c:a libopus -b:a 128k"
        );
        assert!(audio_remix_args(false, &[1., -1.], &[], 0., 0, &[], "Mix").is_empty());
    }

    #[test]
    fn regions_shape_a_track_from_its_own_time_with_fades() {
        let cut = [Region { from: 2., to: 3., level: 0. }, Region { from: 5., to: 9., level: 1.5 }];
        assert_eq!(level_at(&cut, 1.), 1.);
        assert_eq!(level_at(&cut, 2.5), 0.);
        assert!((level_at(&cut, 2.025) - 0.5).abs() < 1e-9, "half way through the fade in");
        assert_eq!(level_at(&cut, 7.), 1.5);
        assert_eq!(shape(1., &[], 0.), None);
        assert_eq!(shape(0.5, &[], 4.), Some("volume=0.500".into()));
        assert_eq!(
            shape(2., &cut[..1], 1.5).unwrap(),
            "asetnsamples=n=240:p=0,volume='2.000*if(between((t+1.500),2.000,3.000),1-1.000*min(1,min((t+1.500)-2.000,3.000-(t+1.500))/0.05),1)':eval=frame"
        );
        // Each clip hears its own stretches alone, from its own start.
        let (filter, _) = clip_graph(&[clip(10., 11., 1.), clip(2.5, 3.5, 1.)], Some(0.), Some(""), &[1.], &[cut[..1].to_vec()], None, &[], "", "");
        assert!(filter.contains("[1:a:0]aresample=async=1:first_pts=0,asetnsamples=n=240:p=0,volume='1.000*if(between((t+2.500),"), "{filter}");
        assert!(filter.contains("[0:a:0]aresample=async=1:first_pts=0[a0_0]"), "{filter}");
        assert_eq!(audio_edit_args(false, &[1., 1.], &[vec![], cut.to_vec()], 0.).iter().filter(|a| a.starts_with("-filter:a:1")).count(), 1);
    }

    fn sample(ext: &str, audio: bool) -> Option<Temp> {
        ffmpeg::find().ok()?;
        let file = Temp::new("test", ext).unwrap();
        let mut args = strings(&["-f", "lavfi", "-i", "testsrc=size=320x240:rate=30:duration=3"]);
        if audio {
            args.extend(strings(&["-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-f", "lavfi", "-i", "sine=frequency=880:duration=3"]));
            args.extend(strings(&["-map", "0:v", "-map", "1:a", "-map", "2:a", "-metadata:s:a:0", "title=Mix", "-metadata:s:a:1", "title=System"]));
        }
        if ext == "webp" {
            args.extend(strings(&["-c:v", "libwebp_anim"]));
        }
        args.extend(strings(&["-g", "30", &file.0.to_string_lossy()]));
        run(&args, 0., &|_| (), &AtomicBool::new(false)).unwrap();
        Some(file)
    }

    fn export(source: &Temp, change: impl FnOnce(&mut Export)) -> (Temp, Probe) {
        let p = probe(&source.0).unwrap();
        let mut e = Export { path: source.0.clone(), decoded: decoded(&source.0).unwrap().map(Arc::new), clips: vec![clip(0.5, 2., 1.)], frame_duration: p.frame_duration, size: (p.width, p.height), quality_percent: 50, gif_quality: 2, ..Export::default() };
        change(&mut e);
        let out = Temp(e.output(&[]).unwrap());
        e.run(&out.0, &|_| (), &AtomicBool::new(false)).unwrap();
        let probe = probe(&out.0).unwrap();
        (out, probe)
    }

    #[test]
    fn a_recording_is_probed_cut_cropped_and_joined() {
        let Some(source) = sample("mp4", true) else { return eprintln!("no ffmpeg, skipped") };
        let p = probe(&source.0).unwrap();
        assert_eq!((p.width, p.height), (320, 240));
        assert!((p.duration - 3.).abs() < 0.1 && (p.frame_duration - 1. / 30.).abs() < 1e-6, "{p:?}");
        assert_eq!(keyframes(&source.0).unwrap(), [0., 1., 2.]);
        assert_eq!([0., 0.9, 1., 2.7].map(|t| keyframe_before(&source.0, t).unwrap()), [0., 0., 1., 2.]);
        let tracks = audio_tracks(&source.0).unwrap();
        assert_eq!(tracks.iter().map(|t| (t.label.as_str(), t.mix)).collect::<Vec<_>>(), [("Mix", true), ("System", false)]);
        let (strip, tiles) = filmstrip(&source.0, p.duration, 8, 32, false).unwrap();
        let strip_size = probe_size(&strip.0);
        assert_eq!((tiles, strip_size.1, strip_size.0 / tiles), (8, 32, 43), "{strip_size:?}");
        // Of the keyframes alone the row is as long, and its end is a picture, not black.
        let (keys, _) = filmstrip(&source.0, p.duration, 8, 32, true).unwrap();
        assert_eq!(probe_size(&keys.0), strip_size);
        let row = crate::poster(&keys.0, 0.).unwrap();
        let last = row.enumerate_pixels().filter(|(x, ..)| *x > row.width() * 15 / 16);
        assert!(last.into_iter().any(|(.., p)| p.0[..3].iter().any(|v| *v > 100)), "the last tile is black");
        assert_eq!(&frame_png(&source.0, 1., Look::default()).unwrap()[..4], b"\x89PNG");

        let (out, cut) = export(&source, |_| ());
        assert!(out.0.file_name().unwrap().to_string_lossy().ends_with("-trimmed.mp4"));
        assert!((cut.duration - 1.5).abs() < 0.12, "{cut:?}");
        assert_eq!(audio_tracks(&out.0).unwrap().len(), 2);

        // Twice as fast: 1.5 s of source in 0.75 s, every track kept, even with lossless asked.
        let (out, fast) = export(&source, |e| {
            (e.lossless, e.clips) = (true, vec![clip(0.5, 2., 2.)]);
            (e.gains, e.mix_track, e.titles) = (vec![1., 1.], Some(0), vec!["Mix".into(), "System".into()]);
        });
        assert!((fast.duration - 0.75).abs() < 0.12, "{fast:?}");
        assert_eq!(audio_tracks(&out.0).unwrap().len(), 2);
        let (_, slow) = export(&source, |e| e.clips = vec![clip(1., 2., 0.25)]);
        assert!((slow.duration - 4.).abs() < 0.2, "{slow:?}");

        let (out, copy) = export(&source, |e| (e.lossless, e.clips) = (true, vec![clip(1., 2., 1.)]));
        // A copy keeps whole packets, so the container runs a little past the cut.
        assert!((copy.duration - 1.).abs() < 0.2, "{copy:?}");
        assert_eq!(audio_tracks(&out.0).unwrap().len(), 2, "a copy keeps every track");

        let (out, joined) = export(&source, |e| {
            e.clips = vec![clip(0., 0.5, 1.), clip(2., 3., 1.)];
            (e.gains, e.mix_track, e.titles) = (vec![1., 0.5], Some(0), vec!["Mix".into(), "System".into()]);
            // The pid, because test runs of other checkouts share the cache folder.
            (e.crop, e.short_side, e.name) = (crop_rect("1:1", 320, 240, 0.5), 120, format!("a/b{}", process::id()));
        });
        assert_eq!(out.0.file_name().unwrap().to_string_lossy(), format!("a-b{}.mp4", process::id()));
        assert_eq!((joined.width, joined.height), (120, 120));
        assert!((joined.duration - 1.5).abs() < 0.12, "{joined:?}");
        assert_eq!(audio_tracks(&out.0).unwrap().iter().map(|t| t.label.clone()).collect::<Vec<_>>(), ["Mix", "System"]);

        let (out, _) = export(&source, |e| e.gains = vec![-1., -1.]);
        assert!(audio_tracks(&out.0).unwrap().is_empty(), "every track muted");

        let peaks = peaks(&source.0, 2, 3., 30).unwrap();
        assert!(peaks.iter().all(|t| t.len() == 30 && t.iter().all(|p| (0.1..0.3).contains(p))), "a sine at 1/8, through AAC: {peaks:?}");
        // Source 1.5..2 silenced on the System track, in one span and across a join.
        let silence = vec![vec![], vec![Region { from: 1.5, to: 2., level: 0. }]];
        for (clips, quiet) in [(vec![clip(1., 2.5, 1.)], 0.5..1.), (vec![clip(2., 2.5, 1.), clip(1., 2.5, 1.)], 1.0..1.5)] {
            let (out, cut) = export(&source, |e| {
                e.clips = clips;
                (e.gains, e.regions, e.mix_track) = (vec![1., 1.], silence.clone(), Some(0));
            });
            let bins = (cut.duration * 20.).round() as usize;
            let heard = peaks_of(&out.0, cut.duration, bins);
            for (track, levels) in heard.iter().enumerate() {
                for (i, p) in levels.iter().enumerate() {
                    let at = (i as f64 + 0.5) / 20.;
                    if (quiet.start + 0.1..quiet.end - 0.1).contains(&at) {
                        assert!(*p < 0.01, "track {track} at {at}: {p}");
                    } else if at > 0.1 && at < cut.duration - 0.1 && !(quiet.start - 0.1..quiet.end + 0.1).contains(&at) {
                        assert!(*p > 0.08, "track {track} at {at}: {p}");
                    }
                }
            }
        }
    }

    #[test]
    fn each_compression_level_exports_a_smaller_file_than_the_last() {
        assert_eq!([level_quality(0, 70), level_quality(1, 70), level_quality(1, 20)], [70, 40, 20]);
        for ext in ["mp4", "webm", "gif", "webp"] {
            let Some(source) = sample(ext, false) else { return eprintln!("no ffmpeg, skipped") };
            if ext == "gif" || ext == "webp" {
                // More colors than the test card has, or fewer of them change nothing.
                let codec = if ext == "gif" { "gif" } else { "libwebp_anim" };
                let args = ["-f", "lavfi", "-i", "mandelbrot=size=320x240:rate=15", "-t", "2", "-c:v", codec, &source.0.to_string_lossy()];
                run(&strings(&args), 0., &|_| (), &AtomicBool::new(false)).unwrap();
            }
            let sizes: Vec<_> = (0..=LEVELS.len())
                .map(|level| {
                    let (out, _) = export(&source, |e| {
                        (e.level, e.lossless, e.encoder) = (level, true, "software".into());
                        e.quality_percent = level_quality(level, 60);
                        e.max_kbps = probe(&source.0).unwrap().ceiling_kbps(&source.0, e.quality_percent, level);
                        assert_eq!(e.copies(), level == 0 && ext != "gif" && ext != "webp");
                    });
                    fs::metadata(&out.0).unwrap().len()
                })
                .collect();
            // From level 1: level 0 is a copy here.
            assert!(sizes[1..].windows(2).all(|w| w[1] < w[0]) && sizes[1] < sizes[0], "{ext} {sizes:?}");
        }
    }

    fn peaks_of(path: &Path, duration: f64, bins: usize) -> Vec<Vec<f32>> {
        peaks(path, audio_tracks(path).unwrap().len(), duration, bins).unwrap()
    }

    #[test]
    fn a_level_turns_the_sound_and_a_vp9_picture_down() {
        let made = |line: &str, level| {
            let mut args: Vec<String> = line.split(' ').map(str::to_owned).collect();
            at_level(&mut args, level);
            args.join(" ")
        };
        let (vp9, x264) = ("-c:v libvpx-vp9 -crf 31 -b:v 0 -b:a 160k", "-c:v libx264 -crf 31 -b:a 160k");
        assert_eq!([made(vp9, 0), made(x264, 0)], [vp9, x264]);
        assert_eq!(made(vp9, 2), "-c:v libvpx-vp9 -crf 44 -b:v 0 -b:a 96k");
        assert_eq!(made(x264, 4), "-c:v libx264 -crf 31 -b:a 64k");
        assert_eq!(made("-c:v libvpx-vp9 -crf 60", 1), "-c:v libvpx-vp9 -crf 60");
        assert_eq!((gif_palette(2, 0), gif_palette(2, 1), gif_palette(2, 4)), ((256, "sierra2_4a"), (128, "bayer:bayer_scale=5"), (16, "none")));
    }

    #[test]
    fn a_gif_is_cut_in_the_graph_and_a_bad_export_leaves_nothing() {
        let Some(source) = sample("gif", false) else { return eprintln!("no ffmpeg, skipped") };
        let (_out, cut) = export(&source, |e| e.clips = vec![clip(1., 1.5, 1.), clip(0., 1., 2.)]);
        assert!((cut.duration - 1.).abs() < 0.12, "{cut:?}");

        let bad = Export { path: source.0.clone(), clips: vec![clip(1., 1., 1.)], ..Export::default() };
        assert_eq!(bad.output(&[]), Err("Invalid trim range".into()));
        // A crop outside the picture: ffmpeg refuses, and no file may stay.
        let broken = Export { path: source.0.clone(), clips: vec![clip(0., 1., 1.)], size: (320, 240), crop: Some([0, 0, 9000, 100]), ..Export::default() };
        let out = broken.output(&[source.0.with_file_name(format!("{}-trimmed.gif", source.0.file_stem().unwrap().to_string_lossy()))]).unwrap();
        assert!(out.to_string_lossy().ends_with("-trimmed-1.gif"), "{out:?}");
        assert!(broken.run(&out, &|_| (), &AtomicBool::new(false)).is_err());
        assert!(!out.exists());
    }

    #[test]
    fn an_animated_webp_is_cut_through_its_decoded_copy() {
        // 15 fps in whole ms, a second of standing still, and the end.
        assert!((webp_step(&[67, 66, 67, 1000, 67, 66, 400]) - 0.0666).abs() < 2e-4);
        assert!((webp_step(&[1000, 1000]) - 0.1).abs() < 1e-9);
        assert!((webp_step(&[100]) - 0.1).abs() < 1e-9);

        let Some(source) = sample("webp", false) else { return eprintln!("no ffmpeg, skipped") };
        let p = probe(&source.0).unwrap();
        assert_eq!((p.width, p.height), (320, 240));
        assert!((p.duration - 3.).abs() < 0.1 && (p.frame_duration - 1. / 30.).abs() < 1e-3, "{p:?}");
        let video = decoded(&source.0).unwrap().unwrap();
        let same = probe(&video.0).unwrap();
        assert!((same.duration - p.duration).abs() < 0.1 && (same.width, same.height) == (320, 240), "{same:?}");

        // Drawn frame by frame as the image crate's own player draws it.
        {
            use unisic_capture::image::{AnimationDecoder, codecs::webp::WebPDecoder};
            let theirs = WebPDecoder::new(BufReader::new(fs::File::open(&source.0).unwrap())).unwrap().into_frames();
            let (_child, ours) = ffmpeg::Child::reader(&strings(&["-i", &video.0.to_string_lossy(), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]), &Temp::new("log", "txt").unwrap().0).unwrap();
            let mut ours = BufReader::new(ours);
            let mut seen = vec![0; 320 * 240 * 3];
            let mut frames = 0;
            for (i, frame) in theirs.enumerate() {
                ours.read_exact(&mut seen).unwrap();
                let frame = unisic_capture::image::DynamicImage::from(frame.unwrap().into_buffer()).into_rgb8();
                let most = frame.iter().zip(&seen).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(most <= 2, "frame {i} is off by {most}");
                frames += 1;
            }
            assert!(frames > 80, "{frames}");
        }

        let (out, cut) = export(&source, |e| e.clips = vec![clip(1., 1.5, 1.), clip(0., 1., 2.)]);
        assert!(out.0.to_string_lossy().ends_with("-trimmed.webp"), "{out:?}");
        assert!((cut.duration - 1.).abs() < 0.12 && (cut.width, cut.height) == (320, 240), "{cut:?}");
        // The cut starts with what the source shows at 1 s, not with its beginning.
        let first = |file: &Path, at| unisic_capture::image::load_from_memory(&frame_png(file, at, Look::default()).unwrap()).unwrap().to_rgb8();
        let shown = first(&decoded(&out.0).unwrap().unwrap().0, 0.);
        let off = |other: unisic_capture::image::RgbImage| shown.iter().zip(other.iter()).map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>();
        let (right, wrong) = (off(first(&video.0, 1.)), off(first(&video.0, 0.)));
        assert!(right * 2 < wrong, "{right} {wrong}");

        assert!(decoded(&sample("gif", false).unwrap().0).unwrap().is_none());
        fs::write(&source.0, &fs::read(&source.0).unwrap()[..2000]).unwrap();
        assert!(probe(&source.0).is_err() || decoded(&source.0).is_err(), "a file cut short");
    }

    /// Clips out of order, one of them twice, at three speeds: each stretch of the file shows
    /// its own gray and sounds its own loudness, so both say what plays when.
    #[test]
    fn clips_play_in_their_order_at_their_speeds_with_the_sound_beside_the_picture() {
        if ffmpeg::find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        for ext in ["mp4", "mkv", "webm"] {
            let source = Temp::new("order", ext).unwrap();
            let sound = "aevalsrc='sin(2*PI*440*t)*0.05*pow(2.2,floor(t))':d=4:s=48000";
            let mut args = strings(&["-f", "lavfi", "-i", "color=black:s=64x64:r=30:d=4,geq=lum='30+60*floor(T)':cb=128:cr=128", "-f", "lavfi", "-i", sound, "-map", "0", "-map", "1", "-g", "45"]);
            args.extend(strings(if ext == "webm" { &["-c:v", "libvpx-vp9", "-c:a", "libopus"] } else { &["-c:v", "libx264", "-c:a", "flac"] }));
            args.push(source.0.to_string_lossy().into_owned());
            run(&args, 0., &|_| (), &AtomicBool::new(false)).unwrap();
            let clips = vec![clip(3., 4., 1.), clip(1., 2., 0.5), clip(0., 1., 1.), clip(3., 4., 4.), clip(2., 3., 1.)];
            // The source second each stretch of the result shows.
            let want = [(0., 1., 3.), (1., 3., 1.), (3., 4., 0.), (4., 4.25, 3.), (4.25, 5.25, 2.)];
            let (out, made) = export(&source, |e| (e.clips, e.gains) = (clips, vec![1.]));
            assert!((made.duration - 5.25).abs() < 0.1 && (made.frame_duration - 1. / 30.).abs() < 1e-3, "{ext}: {made:?}");
            let heard = &peaks_of(&out.0, made.duration, 105)[0];
            for (from, to, second) in want {
                for at in [from + 0.07, (from + to) / 2., to - 0.07] {
                    let gray = f64::from(crate::poster(&out.0, at).unwrap().get_pixel(32, 32).0[0]);
                    // Studio range 16..235 widened to 0..255.
                    let expected = (30. + 60. * second - 16.) * 255. / 219.;
                    assert!((gray - expected).abs() < 12., "{ext} at {at}: gray {gray}, {expected} expected");
                    let loud = f64::from(heard[(at / made.duration * 105.) as usize]);
                    // Each second is 2.2 times the one before; ffmpeg's AAC alone overshoots by 1.45.
                    let ratio = loud / (0.05 * 2.2f64.powf(second));
                    assert!((0.67..1.48).contains(&ratio), "{ext} at {at}: loudness {loud} of source second {second}");
                }
            }
        }
    }

    /// A copy of several clips: every joint shows the frame it was cut at, once, with the
    /// sound beside it, also where B-frames wait and where the file does not begin at 0.
    #[test]
    fn a_copy_joins_clips_on_the_frame() {
        if ffmpeg::find().is_err() {
            return eprintln!("no ffmpeg, skipped");
        }
        for (ext, late) in [("mp4", "0"), ("mkv", "1.5"), ("webm", "0")] {
            let source = Temp::new("join's #1", ext).unwrap();
            let sound = "aevalsrc='sin(2*PI*440*t)*0.05*pow(1.6,floor(t))':d=6:s=48000";
            let mut args = strings(&["-f", "lavfi", "-i", "color=black:s=64x64:r=30:d=6,geq=lum='20+N':cb=128:cr=128", "-f", "lavfi", "-i", sound, "-map", "0", "-map", "1", "-map", "1", "-g", "60", "-crf", "10"]);
            args.extend(strings(if ext == "webm" { &["-c:v", "libvpx-vp9", "-b:v", "0", "-c:a", "libopus"] } else { &["-c:v", "libx264", "-bf", "3", "-c:a", "aac"] }));
            args.extend(strings(&["-output_ts_offset", late]));
            args.push(source.0.to_string_lossy().into_owned());
            run(&args, 0., &|_| (), &AtomicBool::new(false)).unwrap();
            // Where x264 put them, a frame off the full second here and there.
            let keys = keyframes(&source.0).unwrap();
            assert_eq!(keys.iter().map(|k| k.round()).take(3).collect::<Vec<_>>(), [0., 2., 4.], "{ext}");
            let clips: Vec<Clip> = [keys[0], keys[2], keys[1]].map(|k| clip(k, k + 1., 1.)).to_vec();
            for gains in [vec![1., 1.], vec![1., 0.5], vec![-1., -1.]] {
                let (out, made) = export(&source, |e| (e.lossless, e.clips, e.gains) = (true, clips.clone(), gains.clone()));
                assert!((made.duration - 3.).abs() < 0.12, "{ext}: {made:?}");
                let codec = |f: &Path| ffprobe(&["-select_streams", "v:0", "-show_entries", "stream=codec_name,profile", "-of", "csv=p=0"], f).unwrap();
                assert_eq!(codec(&out.0), codec(&source.0), "{ext}: the picture was encoded again");
                let frames = ffprobe(&["-select_streams", "v:0", "-count_packets", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0"], &out.0).unwrap();
                assert!((89..=91).contains(&frames.trim().parse::<u32>().unwrap()), "{ext}: {frames} frames of 90");
                for at in [0.5, 0.95, 1.05, 1.8, 1.95, 2.05, 2.8] {
                    let gray = f64::from(crate::poster(&out.0, at).unwrap().get_pixel(32, 32).0[0]);
                    let frame = (clips[at as usize].from + at.fract()) * 30.;
                    let expected = (20. + frame - 16.) * 255. / 219.;
                    assert!((gray - expected).abs() < 5., "{ext} at {at}: gray {gray}, {expected} expected");
                }
                let kept = gains.iter().filter(|g| **g >= 0.).count();
                let heard = peaks(&out.0, kept.max(1), made.duration, 60).unwrap_or_default();
                assert_eq!(audio_tracks(&out.0).unwrap().len(), kept, "{ext}");
                for (track, levels) in heard.iter().enumerate().take(kept) {
                    for (at, second) in [(0.5, 0), (1.2, 4), (1.8, 4), (2.2, 2), (2.8, 2)] {
                        let ratio = f64::from(levels[(at / made.duration * 60.) as usize]) / (0.05 * 1.6f64.powi(second) * gains[track]);
                        assert!((0.8..1.25).contains(&ratio), "{ext} track {track} at {at}: {ratio}");
                    }
                }
            }
        }
    }

    fn probe_size(path: &Path) -> (u32, u32) {
        let said = ffprobe(&["-show_entries", "stream=width,height", "-of", "default=nw=1"], path).unwrap();
        let p = parse_probe(&said);
        (p.width, p.height)
    }
}
