//! Instant replay: the encoder writes 2 s Matroska segments round a ring on disk, and a
//! save copies the newest ones aside and joins them into an MP4 without re-encoding the
//! picture. Mirrors GifRecorder's Replay output (saveInstantReplay, exportReplaySnapshot).

use crate::{Scratch, audio, ffmpeg, marks, marks::Mark, strings, trim};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use std::{fs, thread};
use unisic_i18n::{arg, tr};

/// Segments in a ring that keeps `seconds`: two more than the clip needs, one being
/// written and one about to be overwritten. An odd length rounds up, not a second short.
pub fn segment_count(seconds: u32) -> usize {
    seconds.clamp(10, 3600).div_ceil(2) as usize + 2
}

/// replayHardwareEncoder: the ring's hardware H.264 encoder, or "" for software. The ring
/// encodes for as long as it runs, so "auto" takes the first that really encodes here, and
/// an explicit choice is used only when it encodes too: a broken one would stop the ring.
/// Asked with the ring's own options and frame: a GPU can take a small default encode and
/// refuse these ("No capable devices found"). The quality changes nothing about that.
pub fn hardware_encoder(choice: &str, size: (u32, u32)) -> &'static str {
    ffmpeg::HARDWARE.into_iter().find(|id| (choice == "auto" || choice == *id) && ffmpeg::hw_fits(id, size) && ffmpeg::hw_available(id) && ffmpeg::encodes(&video_args(50, id), size)).unwrap_or("")
}

/// The longest side the ring may have so that a hardware encoder takes it; 0 for any, when
/// none works here, the processor was chosen or the picture has at most `widest` pixels.
pub fn longest_side(choice: &str, widest: u32) -> u32 {
    if widest <= ffmpeg::H264_LONGEST || hardware_encoder(choice, (1920, 1080)).is_empty() { 0 } else { ffmpeg::H264_LONGEST }
}

/// The video encoder of the ring: fast H.264, since it runs for hours beside a game.
/// `hw` as `hardware_encoder` names it. None reorders frames or queues deep (that
/// deadlocks against -shortest at the start), and each turns a forced keyframe into an
/// IDR frame, since every segment must decode alone.
pub(crate) fn video_args(quality_percent: u32, hw: &str) -> Vec<String> {
    let crf = ffmpeg::crf_from_percent(quality_percent).to_string();
    let qp = ffmpeg::crf_from_percent(quality_percent).clamp(1, 40).to_string();
    // 4:2:0 needs even sides. The tags say what the pixels are: BT.601 limited range.
    let even = "crop=trunc(iw/2)*2:trunc(ih/2)*2";
    let tags = "setparams=range=tv:colorspace=smpte170m";
    let hardware = match hw {
        "nvenc" => Some((format!("{even},{tags}"), strings(&["-c:v", "h264_nvenc", "-preset", "p1", "-tune", "ll", "-zerolatency", "1", "-rc", "vbr", "-cq", &crf, "-b:v", "0", "-forced-idr", "1"]))),
        // A recording's alone (WebM), so a better preset than the ring's.
        "av1-nvenc" => Some((format!("{even},{tags}"), strings(&["-c:v", "av1_nvenc", "-preset", "p4", "-tune", "ll", "-zerolatency", "1", "-rc", "vbr", "-cq", &crf, "-b:v", "0", "-forced-idr", "1"]))),
        "amf" => Some((format!("{even},{tags}"), strings(&["-c:v", "h264_amf", "-usage", "lowlatency", "-quality", "speed", "-rc", "cqp", "-qp_i", &crf, "-qp_p", &crf, "-bf", "0", "-async_depth", "1", "-forced_idr", "1"]))),
        "vaapi" => Some((format!("{even},format=nv12,{tags},hwupload"), strings(&["-vaapi_device", "/dev/dri/renderD128", "-c:v", "h264_vaapi", "-qp", &qp, "-bf", "0", "-async_depth", "1"]))),
        "qsv" => Some((format!("{even},format=nv12,{tags}"), strings(&["-c:v", "h264_qsv", "-preset", "veryfast", "-q:v", &qp, "-bf", "0", "-async_depth", "1", "-forced_idr", "1"]))),
        _ => None,
    };
    if let Some((filter, codec)) = hardware {
        let mut args = strings(&["-vf", &filter]);
        args.extend(codec);
        return args;
    }
    let mut args = strings(&["-vf", even]);
    args.extend(if ffmpeg::has_encoder("libx264") || ffmpeg::encoders().is_empty() {
        // zerolatency: no frame reordering or lookahead, which deadlock against -shortest at the start.
        strings(&["-c:v", "libx264", "-preset", "ultrafast", "-tune", "zerolatency", "-crf", &crf])
    } else if ffmpeg::has_encoder("libopenh264") {
        strings(&["-c:v", "libopenh264", "-b:v", "6000k"])
    } else {
        strings(&["-c:v", "mpeg4", "-q:v", "3"])
    });
    args.extend(strings(&["-pix_fmt", "yuv420p"]));
    args
}

/// A keyframe every 2 s; x264 alone would give one every 250 frames.
pub(crate) const KEYFRAMES: [&str; 2] = ["-force_key_frames", "expr:gte(t,n_forced*2)"];

/// Joins into `out`, an MP4 or a WebM: the picture as `video_args` encoded it, and the sound
/// encoded, for the ring and a recording keep it as FLAC, which neither carries portably.
pub(crate) fn copy_args(webm: bool, titles: &[Option<String>], level: usize, out: &Path) -> Vec<String> {
    let mut args = strings(&["-c:v", "copy", "-map", "0:v:0"]);
    args.extend(audio::final_args(webm, titles));
    trim::at_level(&mut args, level);
    if !webm {
        args.extend(strings(&["-movflags", "+faststart"]));
    }
    args.push(out.to_string_lossy().into_owned());
    args
}

/// The muxer options that make `dir` a ring of `segments` files.
pub(crate) fn muxer_args(dir: &Path, segments: usize, seconds: u32) -> Vec<String> {
    let list = dir.join("ring.txt");
    let pattern = dir.join("segment-%03d.mkv");
    // The muxer cuts only on a keyframe: without these a "2 s" segment is 8 s long and
    // the ring holds far too much.
    let [option, every] = KEYFRAMES;
    strings(&[
        option,
        every,
        "-f",
        "segment",
        "-segment_time",
        "2",
        "-segment_wrap",
        &segments.to_string(),
        "-reset_timestamps",
        "1",
        // The completed segments in order, newest last. One fewer than the ring has, or
        // the oldest entry could name the file being rewritten.
        "-segment_list",
        &list.to_string_lossy(),
        "-segment_list_type",
        "flat",
        "-segment_list_size",
        &(segments - 1).min(segment_count(seconds)).to_string(),
        &pattern.to_string_lossy(),
    ])
}

/// The ring's completed segments, oldest first, from the list ffmpeg rewrites after
/// each one. Modification times are only the fallback for a list caught mid-rewrite:
/// on Windows a file being written keeps its old time and sorts as the oldest.
pub fn ring_order(dir: &Path) -> Vec<String> {
    let listed: Vec<String> = fs::read_to_string(dir.join("ring.txt"))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|n| n.starts_with("segment-") && n.ends_with(".mkv"))
        .map(str::to_string)
        .collect();
    if !listed.is_empty() {
        return listed;
    }
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            (name.starts_with("segment-") && name.ends_with(".mkv")).then(|| (e.metadata().and_then(|m| m.modified()).ok(), name))
        })
        .collect();
    files.sort();
    files.pop(); // the newest is still being written
    files.into_iter().map(|(_, name)| name).collect()
}

/// A running ring, as a save needs it.
#[derive(Clone, Debug)]
pub(crate) struct Ring {
    pub dir: PathBuf,
    pub segments: usize,
    pub seconds: u32,
    /// `Options::level`.
    pub level: usize,
    pub tracks: audio::Tracks,
    /// Settings::clipKeepSession: where the whole session goes when the ring stops.
    pub session_dir: Option<PathBuf>,
}

/// GifRecorder::kSessionSeconds: how much of a session a ring that keeps it holds.
pub const SESSION_SECS: u32 = 4 * 3600;
/// In a ring folder that must outlive its recording: the scratch cleanup leaves it.
pub(crate) const KEPT_MARKER: &str = "unisic-kept-session";

fn has_segments(dir: &Path) -> bool {
    !written_segments(dir).is_empty()
}

/// Every segment with something in it, oldest first by its time: for a ring that has ended.
fn written_segments(dir: &Path) -> Vec<String> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let meta = e.metadata().ok()?;
            (name.starts_with("segment-") && name.ends_with(".mkv") && meta.len() > 0).then(|| (meta.modified().ok(), name))
        })
        .collect();
    files.sort();
    files.into_iter().map(|(_, name)| name).collect()
}

/// GifRecorder::keepFailedSession: a session's ring is its only copy, so one that failed
/// moves out of the name the cleanup removes. Returns where it is; None with no segments.
pub(crate) fn keep_failed(dir: &Path) -> Option<PathBuf> {
    if !has_segments(dir) {
        return None;
    }
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let kept = dir.with_file_name(format!("failed-session-{}-{}", jiff::Zoned::now().strftime("%Y-%m-%d_%H-%M-%S"), NEXT.fetch_add(1, Relaxed)));
    if fs::rename(dir, &kept).is_ok() {
        return Some(kept);
    }
    let _ = fs::write(dir.join(KEPT_MARKER), "");
    Some(dir.into())
}

/// The game's part of a replay or session file name.
pub fn game_tag(game: &str) -> String {
    let tag: String = game.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '-' } else { c }).collect();
    tag.trim().chars().take(60).collect()
}

/// "Unisic_Replay_<stamp>" or "Unisic_Session_<stamp>", "_<game>" after it when one is
/// known, with what a file name cannot hold made a dash.
fn stem(kind: &str, game: &str) -> String {
    let mut stem = format!("Unisic_{kind}_{}", jiff::Zoned::now().strftime("%Y-%m-%d_%H-%M-%S"));
    let tag = game_tag(game);
    if !tag.is_empty() && !tag.starts_with('.') {
        stem.push('_');
        stem.push_str(&tag);
    }
    stem
}

/// An export the user stopped is no error; any other failure is, and it lost them the clip.
fn failed(what: &str, e: &str, cancel: &AtomicBool) {
    if !cancel.load(Relaxed) {
        unisic_log::error(format_args!("{what}: {e}"));
    }
}

impl Ring {
    /// The whole session, when the ring that keeps it has ended: every segment joined into
    /// one MP4 in the sessions folder. None when nothing was recorded. A failed export
    /// keeps the segments and says where. `marks` of a session `recorded` seconds long
    /// become its chapters.
    pub(crate) fn export_session(&self, game: &str, marks: &[Mark], recorded: f64, cancel: &AtomicBool) -> Result<Option<PathBuf>, String> {
        let (Some(out_dir), segments) = (&self.session_dir, written_segments(&self.dir)) else { return Ok(None) };
        if segments.is_empty() {
            return Ok(None);
        }
        let chapters = marks::chapters(marks, marks::overwritten(recorded, segments.len(), self.segments));
        self.export(&self.dir, &segments, out_dir, stem("Session", game), chapters.as_deref(), cancel).map(Some).map_err(|e| {
            failed("session export", &e, cancel);
            match keep_failed(&self.dir) {
                Some(kept) => arg(tr("Session not saved. Its recording is kept in %1"), &[&kept.display()]),
                None => e,
            }
        })
    }

    /// Joins `names` (files in `dir`) into a new MP4 in `out_dir`: the picture is copied,
    /// only the sound is encoded. `chapters` is an ffmpeg metadata file's text.
    fn export(&self, dir: &Path, names: &[String], out_dir: &Path, stem: String, chapters: Option<&str>, cancel: &AtomicBool) -> Result<PathBuf, String> {
        // Bare names: ffmpeg resolves them beside the list. The segments' headers say all a copy
        // needs, and without the short probe ffmpeg reads into each one, one after another.
        let concat: String = names.iter().map(|name| format!("file '{name}'\noption probesize 32\n")).collect();
        let list = dir.join("concat.txt");
        fs::write(&list, concat).map_err(|_| tr("Could not prepare the replay export").to_string())?;

        fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
        let out = (0..)
            .map(|n| out_dir.join(if n == 0 { format!("{stem}.mp4") } else { format!("{stem}-{n}.mp4") }))
            .find(|p| !p.exists())
            .expect("an unbounded range");
        let mut args = strings(&["-f", "concat", "-safe", "0", "-i", &list.to_string_lossy()]);
        if let Some(chapters) = chapters {
            let file = dir.join("chapters.txt");
            fs::write(&file, chapters).map_err(|_| tr("Could not prepare the replay export").to_string())?;
            args.extend(strings(&["-f", "ffmetadata", "-i", &file.to_string_lossy(), "-map_chapters", "1"]));
        }
        args.extend(copy_args(false, &self.tracks.finals(), self.level, &out));
        let mut child = ffmpeg::Child::spawn(&args, Stdio::null(), &dir.join("export.log"))?;
        let ended = loop {
            if cancel.load(Relaxed) {
                break Err(tr("Instant replay stopped before the clip was saved").to_string());
            }
            if let Some(ended) = child.poll() {
                break ended;
            }
            thread::sleep(Duration::from_millis(10));
        };
        drop(child);
        if let Err(e) = ended {
            let _ = fs::remove_file(&out);
            return Err(e);
        }
        Ok(out)
    }

    /// Writes the last `seconds` of the ring (at most what it holds) to a new MP4 in
    /// `out_dir`. Blocks for the copy and the join.
    pub fn save(&self, game: &str, seconds: u32, out_dir: &Path, cancel: &AtomicBool) -> Result<PathBuf, String> {
        let mut segments = ring_order(&self.dir);
        if segments.is_empty() {
            return Err(tr("Instant replay needs at least one completed segment").into());
        }
        // A full ring's oldest file is the next one the muxer truncates, maybe while it is read.
        if segments.len() > 1 && segments.len() + 1 >= self.segments {
            segments.remove(0);
        }
        let keep = segment_count(seconds.min(self.seconds)) - 2;
        segments.drain(..segments.len().saturating_sub(keep));

        // A byte copy, not a link: the muxer reopens the ring's names and rewrites the
        // same file, so a link would be read while it changes.
        let snapshot = Scratch::new()?;
        let stamp = |p: &Path| fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()));
        let sources: Vec<PathBuf> = segments.iter().map(|name| self.dir.join(name)).collect();
        // Stamped first: a slow copy can fall behind the writer, and a segment rewritten
        // before its copy finished must fail the save, not shorten or corrupt the clip.
        let stamps: Vec<_> = sources.iter().map(|p| stamp(p)).collect();
        let mut names = Vec::new();
        for (i, (source, before)) in sources.iter().zip(&stamps).enumerate() {
            if cancel.load(Relaxed) {
                return Err(tr("Instant replay stopped before the clip was saved").into());
            }
            let name = format!("{i:04}.mkv");
            let copied = fs::copy(source, snapshot.0.join(&name)).is_ok();
            if !copied || before.is_none() || stamp(source) != *before {
                failed("saving a clip", &format!("{} changed while it was copied, or could not be read", source.display()), cancel);
                return Err(tr("Could not snapshot the replay segments").into());
            }
            names.push(name);
        }
        self.export(&snapshot.0, &names, out_dir, stem("Replay", game), None, cancel).inspect_err(|e| failed("saving a clip", e, cancel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_sizes_and_names() {
        assert_eq!([30, 15, 1, 100_000].map(segment_count), [17, 10, 7, 1802]);
        assert!(stem("Replay", "Half/Life: 2").ends_with("_Half-Life- 2"));
        assert!(stem("Session", "").starts_with("Unisic_Session_2"));
        assert!(!stem("Replay", ".hidden").contains("hidden"));
        let args = muxer_args(Path::new("/r"), 17, 30);
        assert_eq!(args[args.len() - 2..], ["16".to_string(), Path::new("/r").join("segment-%03d.mkv").to_string_lossy().into_owned()]);
    }

    #[test]
    fn the_list_orders_the_ring_and_times_are_the_fallback() {
        let dir = std::env::temp_dir().join(format!("unisic-ring-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for name in ["segment-000.mkv", "segment-001.mkv", "segment-002.mkv"] {
            fs::write(dir.join(name), name).unwrap();
            thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(ring_order(&dir), ["segment-000.mkv", "segment-001.mkv"], "the newest is being written");
        // Wrapped: the list, not the names, says which is oldest.
        fs::write(dir.join("ring.txt"), "segment-002.mkv\nsegment-000.mkv\nnoise\n").unwrap();
        assert_eq!(ring_order(&dir), ["segment-002.mkv", "segment-000.mkv"]);
        // A failed session moves aside with what it wrote; an empty one has nothing to keep.
        fs::write(dir.join("segment-009.mkv"), "").unwrap();
        assert_eq!(written_segments(&dir).len(), 3, "the empty segment is not one");
        let kept = keep_failed(&dir).unwrap();
        assert!(!dir.exists() && kept.file_name().unwrap().to_string_lossy().starts_with("failed-session-") && kept.join("segment-001.mkv").exists());
        fs::remove_dir_all(&kept).unwrap();
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(keep_failed(&dir), None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
