// Windows: the frame source, the sound and the input hooks. What needs no Win32 call sits
// here as plain functions, so the tests run on any system; the modules below call Windows.
// Every rect is x, y, width, height in physical pixels, the space DXGI, BitBlt and
// GetCursorInfo speak on a per-monitor DPI aware thread.

#[cfg(windows)]
pub mod grab;
#[cfg(windows)]
pub mod hooks;
#[cfg(windows)]
pub mod steam;
#[cfg(windows)]
pub mod through;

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
    intersect(rect, desktop).filter(|r| r[2] >= 2 && r[3] >= 2).ok_or_else(|| "Recording area is outside the screen".into())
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

#[cfg(test)]
mod tests {
    use super::*;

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
