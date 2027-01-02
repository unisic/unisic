// Windows: the frame source, the sound and the input hooks. What needs no Win32 call sits
// here as plain functions, so the tests run on any system; the modules below call Windows.
// Every rect is x, y, width, height in physical pixels, the space DXGI, BitBlt and
// GetCursorInfo speak on a per-monitor DPI aware thread.

#[cfg(windows)]
pub mod audio;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
pub mod grab;
#[cfg(windows)]
pub mod hooks;
#[cfg(windows)]
pub mod installs;
#[cfg(windows)]
pub mod steam;
#[cfg(windows)]
pub mod through;
#[cfg(windows)]
pub mod wgc;

use unisic_i18n::{arg, tr};

pub(crate) type Rect = [i32; 4];

/// QRect::intersected; None when nothing is shared.
pub(crate) fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a[0].max(b[0]), a[1].max(b[1]));
    let (x1, y1) = ((a[0] + a[2]).min(b[0] + b[2]), (a[1] + a[3]).min(b[1] + b[3]));
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// QRect::operator|, an empty side counting for nothing.
pub(crate) fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    let (Some(a), Some(b)) = (a, b) else { return a.or(b) };
    let (x0, y0) = (a[0].min(b[0]), a[1].min(b[1]));
    let (x1, y1) = ((a[0] + a[2]).max(b[0] + b[2]), (a[1] + a[3]).max(b[1] + b[3]));
    Some([x0, y0, x1 - x0, y1 - y0])
}

pub(crate) fn contains(outer: Rect, inner: Rect) -> bool {
    intersect(outer, inner) == Some(inner)
}

pub(crate) fn holds(r: Rect, x: i32, y: i32) -> bool {
    (r[0]..r[0] + r[2]).contains(&x) && (r[1]..r[1] + r[3]).contains(&y)
}

/// A `Target::Area` in physical pixels: the monitor's origin is native already, only the
/// offsets from it and the size are scaled (Qt's rule, and X11ShmGrabber::screenRect's).
pub(crate) fn physical(rect: Rect, screen: Rect, scale: f64) -> Rect {
    let px = |v: i32| (f64::from(v) * scale).round() as i32;
    [screen[0] + px(rect[0] - screen[0]), screen[1] + px(rect[1] - screen[1]), px(rect[2]), px(rect[3])]
}

/// The area to record: `rect` inside the virtual desktop, at least 2 px each way.
pub(crate) fn recorded(rect: Rect, desktop: Rect) -> Result<Rect, String> {
    intersect(rect, desktop).filter(|r| r[2] >= 2 && r[3] >= 2).ok_or_else(|| tr("Recording area is outside the screen").into())
}

/// PointerExtent::around: the screen area a pointer image covers with its hotspot at `pos`.
/// The margin absorbs a pointer drawn larger than its bitmap; a shape that cannot be read
/// gets the largest pointer Windows draws, 256 px, on every side.
pub(crate) fn pointer_extent(shape: Option<([i32; 2], [i32; 2])>, pos: [i32; 2]) -> Rect {
    let Some(([w, h], hot)) = shape else { return [pos[0] - 256, pos[1] - 256, 512, 512] };
    let margin = 16.max(w.max(h) / 2);
    [pos[0] - hot[0] - margin, pos[1] - hot[1] - margin, w + 2 * margin, h + 2 * margin]
}

/// Where a software pointer can sit in this tick's duplication frame: anywhere between the
/// previous sample and this one, in frame pixels. None: nowhere in the frame.
pub(crate) fn patch_area(now: Option<Rect>, before: Option<Rect>, frame: Rect) -> Option<Rect> {
    let both = union(now, before)?;
    intersect([both[0] - frame[0], both[1] - frame[1], both[2], both[3]], [0, 0, frame[2], frame[3]])
}

/// cursorId: USER handles carry 32 significant bits; masked to stay positive, never 0 (unknown).
pub(crate) fn cursor_id(handle: usize) -> u32 {
    match (handle & 0x7fff_ffff) as u32 {
        0 => 1,
        id => id,
    }
}

/// renderCursor's second half: the cursor drawn over black and over white (0x00RRGGBB
/// words, `w` a row). The difference is its coverage, the black render its premultiplied
/// colour. A pixel lighter over black than over white inverts the screen (the text
/// I-beam); a recording cannot invert, so those are black with a white outline.
/// Premultiplied RGBA out.
pub(crate) fn cursor_pixels(black: &[u32], white: &[u32], w: usize, h: usize) -> Vec<u8> {
    let rgb = |p: u32| [(p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff].map(|c| c as i32);
    let mut inverted = vec![false; w * h];
    let mut out = vec![0u8; w * h * 4];
    for i in 0..w * h {
        let (b, wh) = (rgb(black[i]), rgb(white[i]));
        let diff = (wh[0] - b[0] + wh[1] - b[1] + wh[2] - b[2]) / 3;
        let px = &mut out[i * 4..i * 4 + 4];
        if diff < -64 {
            inverted[i] = true;
            px.copy_from_slice(&[0, 0, 0, 255]);
            continue;
        }
        let a = (255 - diff).clamp(0, 255);
        px.copy_from_slice(&[b[0].min(a) as u8, b[1].min(a) as u8, b[2].min(a) as u8, a as u8]);
    }
    for y in 0..h {
        for x in 0..w {
            let near = |d: usize, at: usize, max: usize| (at + d).checked_sub(1).filter(|v| *v < max);
            let edge = || (0..3).any(|dy| (0..3).any(|dx| near(dx, x, w).zip(near(dy, y, h)).is_some_and(|(nx, ny)| inverted[ny * w + nx])));
            if out[(y * w + x) * 4 + 3] == 0 && edge() {
                out[(y * w + x) * 4..][..4].copy_from_slice(&[255; 4]);
            }
        }
    }
    out
}

/// A mapped texture's rows (`pitch` bytes apart) packed into `dst`, `row` bytes each.
pub(crate) fn pack_rows(dst: &mut [u8], src: &[u8], pitch: usize, row: usize) {
    for (to, from) in dst.chunks_exact_mut(row).zip(src.chunks(pitch)) {
        to.copy_from_slice(&from[..row]);
    }
}

/// The evdev code of one hooked key event, 0 for a key the badges never name
/// (KeyCapture_win.cpp evdevCode). Set 1 scan codes are the evdev codes up to F12; the
/// E0-prefixed keys are a table. `layout` is MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX).
pub(crate) fn evdev_key(vk: u32, scan: u32, extended: bool, layout: impl FnOnce(u32) -> u32) -> u32 {
    // Above 0xFF are the codes Windows makes up itself: the left Ctrl ahead of AltGr, the
    // Shift of NumLock navigation. A keyboard never sends them.
    if scan > 0xFF {
        return 0;
    }
    // Pause and NumLock share a scan code, PrtSc changes its own under Alt, and the side
    // of a modifier is in the virtual key.
    match vk {
        0x13 | 0x03 => return 119,
        0x90 => return 69,
        0x2C => return 99,
        0xA0 => return 42,
        0xA1 => return 54,
        0xA2 => return 29,
        0xA3 => return 97,
        0xA4 => return 56,
        0xA5 => return 100,
        0x5B => return 125,
        0x5C => return 126,
        _ => {}
    }
    let (scan, extended) = match scan {
        // Injected without a scan code: the key the layout has that virtual key on.
        0 => {
            let code = layout(vk);
            (code & 0xFF, code & 0xFF00 == 0xE000)
        }
        _ => (scan, extended),
    };
    if !extended {
        return if (1..=88).contains(&scan) { scan } else { 0 };
    }
    match scan {
        0x1C => 96,
        0x1D => 97,
        0x35 => 98,
        0x37 => 99,
        0x38 => 100,
        0x47 => 102,
        0x48 => 103,
        0x49 => 104,
        0x4B => 105,
        0x4D => 106,
        0x4F => 107,
        0x50 => 108,
        0x51 => 109,
        0x52 => 110,
        0x53 => 111,
        0x5B => 125,
        0x5C => 126,
        0x5D => 127,
        // Media and browser keys.
        _ => 0,
    }
}

/// The keys that are down, by evdev code: Windows repeats the press of a held key, the
/// badge counts every press.
pub(crate) struct Held([bool; 256]);

impl Default for Held {
    fn default() -> Self {
        Self([false; 256])
    }
}

impl Held {
    /// Whether this press or release is news; never for code 0.
    pub(crate) fn changed(&mut self, code: u32, pressed: bool) -> bool {
        match self.0.get_mut(code as usize) {
            Some(held) if code != 0 && *held != pressed => {
                *held = pressed;
                true
            }
            _ => false,
        }
    }
}

/// What one audio capture records.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// The default output, in loopback.
    System,
    Microphone,
    /// What one process tree plays (process loopback).
    Application,
}

/// WASAPI's time unit: 100 ns.
pub(crate) const TICKS: i64 = 10_000_000;

pub(crate) const ACCESS_DENIED: u32 = 0x8007_0005;
pub(crate) const NOT_FOUND: u32 = 0x8007_0490;
pub(crate) const DEVICE_INVALIDATED: u32 = 0x8889_0004;

/// ffmpeg's raw demuxer for a device mix format (the plain format tag and the sample
/// size); None when it has none.
pub(crate) fn raw_format(tag: u32, bits: u16) -> Option<&'static str> {
    match (tag, bits) {
        (3, 32) => Some("f32le"),
        (1, 16) => Some("s16le"),
        (1, 24) => Some("s24le"),
        (1, 32) => Some("s32le"),
        _ => None,
    }
}

/// A QueryPerformanceCounter reading in 100 ns ticks, split so the multiply cannot
/// overflow after days of uptime.
pub(crate) fn qpc_ticks(counter: i64, freq: i64) -> i64 {
    counter / freq * TICKS + counter % freq * TICKS / freq
}

/// The frame the clock reading `ticks` names in a stream that began at `t0`.
pub(crate) fn frame_at(ticks: i64, t0: i64, rate: i64) -> i64 {
    (ticks - t0) * rate / TICKS
}

/// Where a packet stamped for frame `at` goes when `written` frames are out: the frame
/// to fill with silence up to first (None inside the tolerance) and how many of its
/// `frames` to skip because their place is taken.
pub(crate) fn place(at: i64, written: i64, tolerance: i64, frames: i64) -> (Option<i64>, i64) {
    if at > written + tolerance {
        (Some(at), 0)
    } else if at < written - tolerance {
        (None, (written - at).min(frames))
    } else {
        (None, 0)
    }
}

/// Raw PCM waiting for the pipe. With the write in flight it is bounded at `cap` bytes
/// (`audio::STALL_SECONDS` of audio); past that new audio is dropped instead of queued.
pub(crate) struct Pending {
    pub bytes: Vec<u8>,
    pub cap: usize,
    warned: bool,
}

impl Pending {
    pub fn new(cap: usize) -> Self {
        Self { bytes: Vec::new(), cap, warned: false }
    }

    /// Queues up to `frames` frames of `data` (silence when None) beside `inflight` bytes
    /// being written, and returns how many fit.
    pub fn append(&mut self, data: Option<&[u8]>, frames: i64, frame_bytes: usize, inflight: usize) -> i64 {
        // Once per stall: the queue ran empty since the last one.
        self.warned &= !self.bytes.is_empty() || inflight > 0;
        let room = (self.cap.saturating_sub(self.bytes.len() + inflight) / frame_bytes) as i64;
        let n = frames.clamp(0, room);
        if n < frames && !self.warned {
            self.warned = true;
            unisic_log::error("ffmpeg is not reading the audio pipe, dropping audio");
        }
        let bytes = n as usize * frame_bytes;
        match data {
            Some(data) => self.bytes.extend_from_slice(&data[..bytes.min(data.len())]),
            None => self.bytes.resize(self.bytes.len() + bytes, 0),
        }
        n
    }
}

/// The ffmpeg input that reads raw PCM from the pipe `url`.
pub(crate) fn pcm_input(format: &str, rate: u32, channels: u16, url: &str) -> Vec<String> {
    ["-thread_queue_size", "1024", "-f", format, "-ar", &rate.to_string(), "-ac", &channels.to_string(), "-i", url].map(String::from).to_vec()
}

/// Why a source did not open, in AudioCapture_win.cpp's words.
pub(crate) fn open_error(source: Sound, default_input: bool, hr: u32) -> String {
    match (hr, source) {
        (ACCESS_DENIED, Sound::Microphone) => tr("Windows does not let desktop apps use the microphone. Allow it in Settings > Privacy & security > Microphone.").into(),
        (NOT_FOUND | DEVICE_INVALIDATED, Sound::System) => tr("There is no playback device to record system audio from").into(),
        (NOT_FOUND | DEVICE_INVALIDATED, Sound::Microphone) if default_input => tr("No microphone is connected").into(),
        (NOT_FOUND | DEVICE_INVALIDATED, Sound::Microphone) => tr("The selected microphone is not connected").into(),
        _ => arg(tr("Could not open the audio device (error 0x%1)"), &[&format!("{hr:08x}")]),
    }
}

/// Output devices recorded beside the default one, as on Linux.
const MAX_OUTPUTS: usize = 4;

/// `outputs` (id, label, bus) to record beside the output `default`: the hardware ones, the
/// default among them, and none when that is all there is or the default is virtual.
/// Drivers of virtual devices hang off the ROOT or SWD enumerator, hardware off its bus.
pub(crate) fn outputs_beside(default: &str, outputs: Vec<(String, String, String)>) -> Vec<(String, String)> {
    let hardware: Vec<_> = outputs.into_iter().filter(|(_, _, bus)| !["root", "swd"].contains(&bus.to_lowercase().as_str())).map(|(id, label, _)| (id, label)).collect();
    if hardware.len() < 2 || !hardware.iter().any(|(id, _)| id == default) {
        return Vec::new();
    }
    // The default first, so that the limit never leaves it out.
    let (first, rest): (Vec<_>, Vec<_>) = hardware.into_iter().partition(|(id, _)| id == default);
    first.into_iter().chain(rest).take(MAX_OUTPUTS).collect()
}

/// Process loopback arrived in Windows 10 version 2004, build 19041.
pub(crate) fn loopback_supported(major: u32, build: u32) -> bool {
    major > 10 || (major == 10 && build >= 19041)
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The id an application is stored under: its executable's file name without ".exe",
/// lowercased, so a session and a process list agree on it.
pub(crate) fn app_id(exe: &str) -> String {
    let id = file_name(exe).to_lowercase();
    id.strip_suffix(".exe").map(str::to_string).unwrap_or(id)
}

/// Whether a stream that is retried every second has now failed for 2 s, so the user is told:
/// true once. `polls` counts the looks in a row, one each 500 ms, that found it failing.
pub(crate) fn failed_for_good(polls: &mut u8, failing: bool) -> bool {
    const TOLD: u8 = 4;
    if *polls == TOLD {
        return false;
    }
    *polls = if failing { *polls + 1 } else { 0 };
    *polls == TOLD
}

/// QFileInfo::completeBaseName: the file name up to its last dot.
pub(crate) fn base_name(path: &str) -> &str {
    let name = file_name(path);
    name.rsplit_once('.').map_or(name, |(base, _)| base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failing_application_is_told_once_and_a_short_failure_never() {
        let mut polls = 0;
        let mut told = |looks: &[bool]| looks.iter().filter(|failing| failed_for_good(&mut polls, **failing)).count();
        assert_eq!(told(&[true, true, true, false]), 0);
        assert_eq!(told(&[true; 20]), 1);
        assert_eq!(told(&[false, true, true, true, true, true]), 0);
    }

    #[test]
    fn every_hardware_output_is_recorded_beside_the_default() {
        let out = |ids: &[(&str, &str)]| ids.iter().map(|(id, bus)| (id.to_string(), id.to_uppercase(), bus.to_string())).collect::<Vec<_>>();
        let ids = |default: &str, all: &[(&str, &str)]| outputs_beside(default, out(all)).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        let pc = [("hdmi", "HDAUDIO"), ("cable", "ROOT"), ("speakers", "HDAUDIO"), ("headset", "USB")];
        assert_eq!(ids("speakers", &pc), ["speakers", "hdmi", "headset"]);
        // A virtual default plays on into hardware: both would be the same sound twice.
        assert!(ids("cable", &pc).is_empty());
        assert!(ids("speakers", &pc[1..3]).is_empty());
        assert!(ids("", &pc).is_empty());
    }

    #[test]
    fn a_packet_is_laid_where_its_timestamp_names() {
        // 48 kHz: 20 ms of tolerance is 960 frames.
        assert_eq!(frame_at(TICKS + TICKS / 2, TICKS, 48000), 24000);
        assert_eq!(place(1000, 500, 960, 480), (None, 0));
        assert_eq!(place(48000, 500, 960, 480), (Some(48000), 0));
        assert_eq!(place(0, 1200, 960, 480), (None, 480));
        assert_eq!(place(1000, 2200, 960, 4800), (None, 1200));
        // 30 days of uptime at 10 MHz stay exact.
        let (freq, counter) = (10_000_000i64, 30 * 86400 * 10_000_000i64 + 7);
        assert_eq!(qpc_ticks(counter, freq), counter);
        assert_eq!(qpc_ticks(3_000_000, 3_000_000), TICKS);
    }

    #[test]
    fn the_pipe_queue_holds_its_cap_and_drops_the_rest() {
        let mut pending = Pending::new(48000 * 4 * 2);
        assert_eq!(pending.append(None, 48000, 4, 0), 48000);
        assert_eq!(pending.append(Some(&[7; 400]), 100, 4, 0), 100);
        assert_eq!((pending.bytes.len(), pending.bytes[48000 * 4]), (48100 * 4, 7));
        // A write in flight counts: 96000 frames of room, 48100 queued, 40000 in flight.
        assert_eq!(pending.append(None, 48000, 4, 40000 * 4), 7900);
        assert_eq!(pending.append(None, 10, 4, 40000 * 4), 0);
        assert_eq!(pending.append(None, -5, 4, 0), 0);
        // One message per stall.
        assert!(pending.warned);
        pending.bytes.clear();
        assert_eq!(pending.append(None, 10, 4, 0), 10);
        assert!(!pending.warned);
    }

    #[test]
    fn audio_sources_are_named_as_the_original_names_them() {
        assert_eq!((raw_format(3, 32), raw_format(1, 24), raw_format(1, 8), raw_format(3, 64)), (Some("f32le"), Some("s24le"), None, None));
        assert_eq!(pcm_input("s16le", 48000, 2, r"\\.\pipe\a").join(" "), r"-thread_queue_size 1024 -f s16le -ar 48000 -ac 2 -i \\.\pipe\a");
        assert!(open_error(Sound::Microphone, true, ACCESS_DENIED).starts_with("Windows does not let desktop apps use the microphone."));
        assert_eq!(open_error(Sound::System, true, NOT_FOUND), "There is no playback device to record system audio from");
        assert_eq!(open_error(Sound::Microphone, true, DEVICE_INVALIDATED), "No microphone is connected");
        assert_eq!(open_error(Sound::Microphone, false, NOT_FOUND), "The selected microphone is not connected");
        assert_eq!(open_error(Sound::Application, false, NOT_FOUND), "Could not open the audio device (error 0x80070490)");
        assert_eq!(open_error(Sound::System, false, 0x5), "Could not open the audio device (error 0x00000005)");
        assert!(loopback_supported(10, 19041) && loopback_supported(11, 0) && !loopback_supported(10, 18363) && !loopback_supported(6, 99999));
    }

    #[test]
    fn an_application_id_is_its_lowercase_file_name() {
        assert_eq!((app_id(r"C:\Program Files\Google\Chrome.EXE"), app_id("mpv"), base_name(r"C:\a\b.c.exe")), ("chrome".into(), "mpv".into(), "b.c"));
    }

    #[test]
    fn the_recorded_area_is_clipped_to_the_desktop_and_scaled_from_the_monitor() {
        let desktop = [-1920, 0, 4480, 1440];
        assert_eq!(recorded([-100, -50, 300, 200], [0, 0, 1920, 1080]), Ok([0, 0, 200, 150]));
        assert_eq!(recorded([-2000, 10, 100, 100], desktop), Ok([-1920, 10, 20, 100]));
        assert_eq!(recorded([4000, 0, 100, 100], desktop), Err("Recording area is outside the screen".into()));
        assert_eq!(recorded([2559, 0, 100, 100], desktop), Err("Recording area is outside the screen".into()));
        // 150 %: a monitor at native 2560,0 that is 1707 logical pixels wide.
        assert_eq!(physical([2660, 40, 200, 100], [2560, 0, 1707, 960], 1.5), [2710, 60, 300, 150]);
        assert_eq!(physical([10, 20, 30, 40], [0, 0, 1920, 1080], 1.), [10, 20, 30, 40]);
        assert!(contains([0, 0, 1920, 1080], [0, 0, 1920, 1080]));
        assert!(!contains([0, 0, 1920, 1080], [1900, 0, 40, 40]));
        assert!(holds([10, 10, 5, 5], 14, 14) && !holds([10, 10, 5, 5], 15, 10));
    }

    #[test]
    fn the_pointer_patch_covers_both_samples_inside_the_frame() {
        // A 32x32 arrow with its hotspot at 0,0: margin 16 on every side.
        assert_eq!(pointer_extent(Some(([32, 32], [0, 0])), [100, 100]), [84, 84, 64, 64]);
        // A 96 px pointer: half its size.
        assert_eq!(pointer_extent(Some(([96, 96], [10, 10])), [100, 100]), [42, 42, 192, 192]);
        assert_eq!(pointer_extent(None, [100, 100]), [-156, -156, 512, 512]);
        let frame = [50, 50, 200, 100];
        let (now, before) = (Some([84, 84, 64, 64]), Some([184, 84, 64, 64]));
        assert_eq!(patch_area(now, before, frame), Some([34, 34, 164, 64]));
        assert_eq!(patch_area(now, None, frame), Some([34, 34, 64, 64]));
        // Hidden now: the place it left is still patched once.
        assert_eq!(patch_area(None, before, frame), Some([134, 34, 64, 64]));
        assert_eq!(patch_area(None, None, frame), None);
        assert_eq!(patch_area(Some([900, 900, 64, 64]), None, frame), None);
        assert_eq!((cursor_id(0x1_0001_0003), cursor_id(0x8000_0000), cursor_id(7)), (0x10003, 1, 7));
    }

    #[test]
    fn a_cursor_is_read_from_its_black_and_white_renders() {
        // Opaque red, transparent, half white, inverting (white over black, black over white).
        let black = [0xff0000, 0x000000, 0x808080, 0xffffff];
        let white = [0xff0000, 0xffffff, 0xffffff, 0x000000];
        let px = cursor_pixels(&black, &white, 4, 1);
        assert_eq!(&px[0..4], [255, 0, 0, 255]);
        // Beside nothing inverted it stays clear.
        assert_eq!(&px[4..8], [0, 0, 0, 0]);
        // (255 - 128) coverage is left: alpha 128, the colour clamped to it.
        assert_eq!(&px[8..12], [128, 128, 128, 128]);
        assert_eq!(&px[12..16], [0, 0, 0, 255]);
        // An I-beam column: clear pixels touching it turn white, the far ones stay clear.
        let px = cursor_pixels(&[0, 0xffffff, 0, 0], &[0xffffff, 0, 0xffffff, 0xffffff], 4, 1);
        assert_eq!(px, [255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn hooked_keys_get_their_evdev_codes() {
        let none = |_| panic!("the layout is asked only without a scan code");
        // A, F12, and past F12 nothing.
        assert_eq!((evdev_key(0x41, 0x1E, false, none), evdev_key(0x7B, 88, false, none), evdev_key(0, 89, false, none)), (30, 88, 0));
        // The arrows and the numpad share scan codes; the E0 prefix tells them apart.
        assert_eq!((evdev_key(0x26, 0x48, true, none), evdev_key(0x68, 0x48, false, none)), (103, 72));
        assert_eq!((evdev_key(0x0D, 0x1C, true, none), evdev_key(0x0D, 0x1C, false, none)), (96, 28));
        // Pause and NumLock both arrive as 0x45, right Ctrl as an extended 0x1D.
        assert_eq!((evdev_key(0x13, 0x45, false, none), evdev_key(0x90, 0x45, true, none), evdev_key(0xA3, 0x1D, true, none)), (119, 69, 97));
        // AltGr's made-up left Ctrl, and a media key.
        assert_eq!((evdev_key(0xA2, 0x21D, false, none), evdev_key(0xB3, 0x22, true, none)), (0, 0));
        // Injected by virtual key: Delete sits on E0 53, A on 1E.
        assert_eq!((evdev_key(0x2E, 0, false, |_| 0xE053), evdev_key(0x41, 0, false, |_| 0x1E)), (111, 30));
    }

    #[test]
    fn a_held_key_is_one_press() {
        let mut held = Held::default();
        assert!(held.changed(30, true) && !held.changed(30, true) && held.changed(30, false) && !held.changed(30, false));
        assert!(!held.changed(0, true) && !held.changed(300, true));
    }

    #[test]
    fn mapped_rows_lose_their_padding() {
        let src = [1, 2, 3, 4, 9, 9, 5, 6, 7, 8];
        let mut dst = [0; 8];
        pack_rows(&mut dst, &src, 6, 4);
        assert_eq!(dst, [1, 2, 3, 4, 5, 6, 7, 8]);
    }
}
