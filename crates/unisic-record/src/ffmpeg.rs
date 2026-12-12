// ffmpeg as a helper program found on PATH, never linked. Every child lives in a guard
// that kills and reaps it on drop, so no exit path of a recording leaves one behind.

use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::OnceLock,
};

pub const MISSING: &str = "ffmpeg was not found on PATH; install it to record";

pub fn find() -> Result<PathBuf, String> {
    find_in(env::var_os("PATH").as_deref())
}

fn find_in(path: Option<&OsStr>) -> Result<PathBuf, String> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    path.into_iter()
        .flat_map(env::split_paths)
        .map(|dir| dir.join(exe))
        .find(|file| file.is_file())
        .ok_or_else(|| MISSING.to_string())
}

/// The video encoders this ffmpeg lists; empty when the probe failed, which callers
/// read as "assume the preferred one works" so the real failure is reported by the encode.
pub fn encoders() -> &'static HashSet<String> {
    static CACHE: OnceLock<HashSet<String>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let Ok(ffmpeg) = find() else { return HashSet::new() };
        let out = Command::new(ffmpeg).args(["-hide_banner", "-encoders"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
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
}

impl Child {
    /// Runs ffmpeg with `args`; its stderr goes to `log`, read back when it fails.
    pub fn spawn(args: &[String], stdin: Stdio, log: &Path) -> Result<Self, String> {
        let mut command = Command::new(find()?);
        command.args(["-y", "-nostats", "-loglevel", "error"]).args(args);
        command.stdin(stdin).stdout(Stdio::null());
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
        let child = command.spawn().map_err(|e| format!("ffmpeg could not be started: {e}"))?;
        Ok(Self { child, log: log.into() })
    }

    pub fn stdin(&mut self) -> Option<process::ChildStdin> {
        self.child.stdin.take()
    }

    /// None while it still runs; then whether it succeeded, with its own words when not.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) if status.success() => Some(Ok(())),
            Ok(Some(status)) => {
                let said = fs::read_to_string(&self.log).unwrap_or_default();
                // The tail is where ffmpeg names what went wrong.
                let lines: Vec<&str> = said.lines().rev().take(6).collect();
                let tail = lines.into_iter().rev().collect::<Vec<_>>().join("; ");
                Some(Err(format!("ffmpeg failed ({status}): {tail}")))
            }
            Err(e) => Some(Err(format!("waiting for ffmpeg: {e}"))),
        }
    }

    #[cfg(test)]
    pub fn id(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The lossless intermediate's codec, in the original's order of preference.
pub fn lossless_args() -> Vec<String> {
    let args: &[&str] = if has_encoder("libx264rgb") {
        &["-c:v", "libx264rgb", "-preset", "ultrafast", "-tune", "zerolatency", "-qp", "0"]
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

/// GIF pass 1, the palette. `quality`: 0 fast/small, 1 balanced, 2 best.
pub fn gif_palette_gen(fps: u32, quality: u32) -> String {
    format!("fps={fps},palettegen=stats_mode={}", if quality >= 2 { "diff" } else { "full" })
}

/// GIF pass 2, the frames through the palette of input 1.
pub fn gif_palette_use(fps: u32, quality: u32) -> String {
    let dither = match quality {
        0 => "bayer:bayer_scale=3",
        1 => "bayer:bayer_scale=5",
        _ => "sierra2_4a",
    };
    format!("fps={fps}[x];[x][1:v]paletteuse=dither={dither}:diff_mode=rectangle")
}

/// The shareable encode of the intermediate: H.264 in MP4 or VP9 in WebM.
pub fn video_args(webm: bool, quality_percent: u32) -> Vec<String> {
    let crf = crf_from_percent(quality_percent).to_string();
    // 4:2:0 needs even sides; a region is whatever the user dragged.
    let mut args = vec!["-vf".to_string(), "crop=trunc(iw/2)*2:trunc(ih/2)*2".to_string()];
    let codec: Vec<&str> = if webm {
        // realtime + cpu-used 5: the original measured a third of the time for no visible loss.
        vec!["-c:v", "libvpx-vp9", "-crf", &crf, "-b:v", "0", "-deadline", "realtime", "-cpu-used", "5", "-pix_fmt", "yuv420p", "-row-mt", "1"]
    } else if has_encoder("libx264") {
        vec!["-c:v", "libx264", "-preset", "veryfast", "-crf", &crf, "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    } else {
        // No GPL x264 in this ffmpeg: OpenH264 has no CRF, so a bitrate stands in.
        vec!["-c:v", "libopenh264", "-b:v", "8M", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]
    };
    args.extend(codec.into_iter().map(str::to_string));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_ffmpeg_is_an_error_not_a_panic() {
        assert_eq!(find_in(Some(OsStr::new("/nonexistent-a:/nonexistent-b"))), Err(MISSING.to_string()));
        assert_eq!(find_in(None), Err(MISSING.to_string()));
    }

    #[test]
    fn crf_scale_matches_the_original() {
        assert_eq!([0, 25, 50, 75, 100].map(crf_from_percent), [40, 30, 20, 10, 0]);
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
}
