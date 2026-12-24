//! The sound cues: AppContext::playSoundId and the lists of the settings' sound combos.
//! The bundled cues and the user's own files are handed to the first of pw-play, paplay
//! and aplay found, as the original does; on Windows to PlaySound (WAV only).

use unisic_i18n::tr;
use gpui::App;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use unisic_kit::settings;

macro_rules! cue {
    ($id:literal) => {
        ($id, include_bytes!(concat!("../../../assets/sounds/", $id, ".wav")).as_slice())
    };
}

/// bundledSoundIds, in the combos' order, then "trash": fixed, never offered in a combo.
const BUNDLED: [(&str, &[u8]); 10] = [
    cue!("shutter"),
    cue!("click"),
    cue!("beep"),
    cue!("ding"),
    cue!("pop"),
    cue!("chime"),
    cue!("blip"),
    cue!("snap"),
    cue!("knock"),
    cue!("trash"),
];

/// UnisicConfig::soundsDir: the user's cues.
pub fn dir() -> PathBuf {
    unisic_settings::config_dir().join("sounds")
}

/// captureSoundIds: "off", the bundled cues, then the user's files by name.
pub fn ids() -> Vec<String> {
    let mut ids: Vec<String> = BUNDLED[..9].iter().map(|(id, _)| id.to_string()).collect();
    ids.insert(0, "off".into());
    ids.extend(user_ids(&dir(), takes_ogg()));
    ids
}

fn user_ids(dir: &Path, ogg: bool) -> Vec<String> {
    let exts: &[&str] = if ogg { &["wav", "ogg", "oga"] } else { &["wav"] };
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.rsplit_once('.').is_some_and(|(_, ext)| exts.contains(&ext.to_lowercase().as_str())))
        .collect();
    names.sort();
    names
}

/// soundPlayer: PipeWire, then Pulse, then ALSA; looked up once.
fn player() -> Option<&'static Path> {
    static PLAYER: OnceLock<Option<PathBuf>> = OnceLock::new();
    PLAYER
        .get_or_init(|| {
            let path = std::env::var_os("PATH")?;
            ["pw-play", "paplay", "aplay", "afplay"].iter().find_map(|p| std::env::split_paths(&path).map(|d| d.join(p)).find(|f| f.is_file()))
        })
        .as_deref()
}

/// The smoke test's line for a cue: plays it and says whether it is bundled or the user's.
pub fn check(id: &str, cx: &App) -> String {
    if !cfg!(windows) && player().is_none() {
        return "SKIP (no pw-play/paplay/aplay)".into();
    }
    play(id, cx);
    let source = if id == "off" || BUNDLED.iter().any(|b| b.0 == id) { "bundled" } else { "custom" };
    format!("PASS (played '{id}', {source})")
}

/// soundPlayerTakesOgg: aplay and PlaySound decode WAV only.
pub fn takes_ogg() -> bool {
    !cfg!(windows) && player().is_none_or(|p| p.file_name().is_some_and(|n| n != "aplay"))
}

/// Settings > Notifications > Capture sound: when a screenshot lands.
pub fn capture(cx: &App) {
    play(&settings::text(cx, "captureSound"), cx)
}

/// The Welcome tour's opening shuts: a shutter, unless the capture sound is off.
pub(crate) fn shutter(cx: &App) {
    if settings::text(cx, "captureSound") != "off" {
        play("shutter", cx)
    }
}

/// Recording sound: when a recording or a clip is written and in the history.
pub fn recording(cx: &App) {
    play(&settings::text(cx, "recordingSound"), cx)
}

/// The fixed cue of an explicit delete.
pub fn trash(cx: &App) {
    play("trash", cx)
}

/// AppContext's hasStartCue: whether a recording holds its first frame for the start cue.
pub fn has_start_cue(cx: &App) -> bool {
    settings::text(cx, "recordStartSound") != "off" && settings::int(cx, "soundVolume") > 0
}

/// commitRecordingAfterCue: plays the start cue and says how long the first frame
/// waits, long enough for the cue to end so a recording of the system's sound does
/// not have it. Sized to the cue when its length is known.
pub fn record_start(cx: &App) -> Duration {
    let id = settings::text(cx, "recordStartSound");
    play(&id, cx);
    Duration::from_millis(file(&id).and_then(|f| duration_ms(&f)).map_or(550, |ms| (ms + 70).clamp(150, 900)))
}

/// The settings' Preview button: the row's setting, as its cue plays it.
pub fn preview(setting: &str, cx: &App) {
    play(&settings::text(cx, setting), cx)
}

/// playSoundId: "off" and an empty id are silent, so is a volume of 0.
pub fn play(id: &str, cx: &App) {
    if id.is_empty() || id == "off" {
        return;
    }
    let Some(file) = file(id) else {
        eprintln!("unisic-gpui: sound {id}: no such file in {}", dir().display());
        return;
    };
    let volume = settings::int(cx, "soundVolume").clamp(0, 100);
    if volume == 0 {
        return;
    }
    #[cfg(windows)]
    play_windows(&file, volume);
    #[cfg(not(windows))]
    play_with(&file, volume, id, cx);
}

#[cfg(windows)]
fn play_windows(file: &Path, volume: i32) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT, waveOutSetVolume};
    let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let level = (volume as u32 * 0xFFFF / 100) & 0xFFFF;
    // SAFETY: a NUL-terminated path. A null device sets this app's own volume (its audio
    // session), which only the cues play into; PlaySound copies the name before returning,
    // and a cue started while one plays replaces it.
    unsafe {
        waveOutSetVolume(std::ptr::null_mut(), level | level << 16);
        PlaySoundW(name.as_ptr(), std::ptr::null_mut(), SND_ASYNC | SND_FILENAME | SND_NODEFAULT);
    }
}

#[cfg(not(windows))]
fn play_with(file: &Path, volume: i32, id: &str, cx: &App) {
    use std::process::{Command, Stdio};
    let Some(player) = player() else { return };
    let name = player.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let child = Command::new(player).args(args(name, file, volume)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    match child {
        // Waited for off the UI thread, so no zombie is left behind.
        Ok(mut child) => cx.background_executor().spawn(async move { child.wait() }).detach(),
        Err(e) => eprintln!("unisic-gpui: sound {id}: {}: {e}", player.display()),
    }
}

/// The player's arguments: the file, a notification's media role (WirePlumber then does
/// not duck other streams for it, as it does for music), and the volume when not 100.
/// WirePlumber keeps one volume and mute for the whole role: without `restore-props`
/// off, muted notification sounds silence the cues, and a cue's volume becomes every
/// notification's.
fn args(player: &str, file: &Path, volume: i32) -> Vec<String> {
    let mut args = vec![file.to_string_lossy().into_owned()];
    match player {
        "pw-play" => args.extend(["--media-role", "Notification", "-P", "{ state.restore-props = false }"].map(String::from)),
        "paplay" => args.extend(["--property=media.role=event", "--property=state.restore-props=false"].map(String::from)),
        _ => {}
    }
    if volume != 100 {
        match player {
            "pw-play" => args.extend(["--volume".into(), format!("{:.2}", volume as f64 / 100.)]),
            // aplay has no volume flag: it plays at the sample's own level.
            "paplay" => args.extend(["--volume".into(), (volume as f64 / 100. * 65536.).round().to_string()]),
            // macOS: 1 is the file's own level.
            "afplay" => args.extend(["-v".into(), format!("{:.2}", volume as f64 / 100.)]),
            _ => {}
        }
    }
    args
}

/// The file a cue plays: a bundled one written out to the cache (a player takes a path),
/// or one of the user's by its bare name, never a path a hand-edited config gives.
fn file(id: &str) -> Option<PathBuf> {
    if let Some((_, bytes)) = BUNDLED.iter().find(|(b, _)| *b == id) {
        let dir = unisic_log::paths::cache_dir()?.join("sounds");
        let file = dir.join(format!("{id}.wav"));
        // Another size is a cue changed by an update.
        if fs::metadata(&file).map(|m| m.len()).ok() != Some(bytes.len() as u64) {
            fs::create_dir_all(&dir).and_then(|()| fs::write(&file, bytes)).inspect_err(|e| eprintln!("unisic-gpui: {}: {e}", file.display())).ok()?;
        }
        return Some(file);
    }
    if Path::new(id).file_name().is_none_or(|n| n != id) {
        return None;
    }
    Some(dir().join(id)).filter(|f| f.is_file())
}

/// soundDurationMs: a PCM WAV's length from its header; None for anything else.
fn duration_ms(file: &Path) -> Option<u64> {
    let mut head = [0; 44];
    let mut f = fs::File::open(file).ok()?;
    f.read_exact(&mut head).ok()?;
    wav_ms(&head, f.metadata().ok()?.len())
}

fn wav_ms(head: &[u8; 44], total: u64) -> Option<u64> {
    if total <= 44 || !head.starts_with(b"RIFF") || &head[8..12] != b"WAVE" {
        return None;
    }
    let byte_rate = u32::from_le_bytes([head[28], head[29], head[30], head[31]]) as u64;
    (byte_rate > 0).then(|| (total - 44) * 1000 / byte_rate)
}

/// addCustomSound: copies `path` into the sounds folder under a name that overwrites
/// nothing. Ok is the new cue's id, Err what to tell the user.
pub fn add(path: &Path) -> Result<String, String> {
    add_to(path, &dir(), takes_ogg())
}

fn add_to(path: &Path, dir: &Path, ogg: bool) -> Result<String, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    if ext != "wav" && !(ogg && ["ogg", "oga"].contains(&ext.as_str())) {
        return Err(tr("Unsupported sound format (use WAV or OGG)").into());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, ""));
    let mut dest = dir.join(&name);
    for i in 1.. {
        if !dest.exists() {
            break;
        }
        dest = dir.join(format!("{stem}-{i}.{ext}"));
    }
    fs::create_dir_all(dir).and_then(|()| fs::copy(path, &dest)).map_err(|_| tr("Could not copy the sound file").to_string())?;
    Ok(dest.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_gets_the_originals_role_and_volume_flags() {
        let f = Path::new("/c/shutter.wav");
        let own = "{ state.restore-props = false }";
        assert_eq!(args("pw-play", f, 75), ["/c/shutter.wav", "--media-role", "Notification", "-P", own, "--volume", "0.75"]);
        assert_eq!(args("paplay", f, 75), ["/c/shutter.wav", "--property=media.role=event", "--property=state.restore-props=false", "--volume", "49152"]);
        assert_eq!(args("pw-play", f, 100), ["/c/shutter.wav", "--media-role", "Notification", "-P", own]);
        assert_eq!(args("aplay", f, 30), ["/c/shutter.wav"]);
    }

    #[test]
    fn the_bundled_cues_are_wavs_of_a_known_length() {
        for (id, bytes) in BUNDLED {
            let ms = wav_ms(bytes[..44].try_into().unwrap(), bytes.len() as u64).unwrap_or_else(|| panic!("{id} is not a PCM WAV"));
            assert!((20..3000).contains(&ms), "{id}: {ms} ms");
        }
        assert_eq!(wav_ms(&[0; 44], 100), None);
    }

    #[test]
    fn a_custom_sound_is_copied_beside_the_others_and_only_wav_or_ogg_are_listed() {
        let root = std::env::temp_dir().join(format!("unisic-gpui-sound-test-{}", std::process::id()));
        let (from, dir) = (root.join("from"), root.join("sounds"));
        fs::create_dir_all(&from).unwrap();
        for name in ["My cue.WAV", "b.ogg", "notes.txt"] {
            fs::write(from.join(name), b"RIFF").unwrap();
        }
        assert_eq!(add_to(&from.join("My cue.WAV"), &dir, false).unwrap(), "My cue.WAV");
        assert_eq!(add_to(&from.join("My cue.WAV"), &dir, false).unwrap(), "My cue-1.WAV");
        assert!(add_to(&from.join("b.ogg"), &dir, false).unwrap_err().starts_with("Unsupported"));
        assert_eq!(add_to(&from.join("b.ogg"), &dir, true).unwrap(), "b.ogg");
        assert!(add_to(&from.join("notes.txt"), &dir, true).unwrap_err().starts_with("Unsupported"));
        fs::copy(from.join("notes.txt"), dir.join("notes.txt")).unwrap();
        assert_eq!(user_ids(&dir, false), ["My cue-1.WAV", "My cue.WAV"]);
        assert_eq!(user_ids(&dir, true), ["My cue-1.WAV", "My cue.WAV", "b.ogg"]);
        fs::remove_dir_all(&root).unwrap();
    }
}
