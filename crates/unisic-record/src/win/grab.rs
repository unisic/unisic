// X11ShmGrabber_win: frames from DXGI Desktop Duplication, GDI BitBlt for what duplication
// cannot serve: a rotated or non-BGRA output, an area spanning two monitors, a driver that
// refuses DuplicateOutput, and the time between losing a duplication and reopening it.
//
// The frames never contain the pointer. BitBlt leaves every pointer out. Duplication leaves
// out only a hardware pointer: one Windows draws in software (a custom pointer colour or
// size, pointer trails) is composited into the image, and is then never reported as the
// output's own. So until duplication reports the pointer on this output, the area the
// pointer can cover in a frame is taken again from GDI and written over it.

use std::ffi::c_void;
use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_ACCESSDENIED, HMODULE, POINT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE, DXGI_ERROR_SESSION_DISCONNECTED, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BLACKNESS, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GdiFlush, GetDC, GetObjectW, HBITMAP, HDC, HGDIOBJ, PatBlt, ReleaseDC, SRCCOPY, SelectObject, WHITENESS,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, GetSystemMetrics, HCURSOR, HICON, ICONINFO, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};
use windows::core::Interface;

use super::gpu::{GpuShrink, read_back, texture};
use super::{Rect, contains, cursor_id, cursor_pixels, holds, patch_area, pointer_extent, recorded};
use crate::overlay::{PointerSample, Sprite, now_ns};
use crate::shrink::{Limits, Shrink, fit, shrink_pointer};
use crate::source::{Frame, FrameSource, PixelFormat};

fn virtual_desktop() -> Rect {
    // SAFETY: plain metric reads.
    unsafe { [GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)] }
}

fn dib_info(w: i32, h: i32) -> BITMAPINFO {
    // Top-down, the row order of a frame.
    let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    BITMAPINFO { bmiHeader: header, ..Default::default() }
}

/// One BitBlt per grab into a DIB section that lives while GDI is in use. CAPTUREBLT pulls
/// in layered windows (menus, tooltips), as the screenshot path does.
struct Gdi {
    rect: Rect,
    screen: HDC,
    mem: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
}

impl Gdi {
    fn open(rect: Rect) -> Option<Self> {
        // SAFETY: every handle is checked before use, and Drop frees what was made.
        unsafe {
            let screen = GetDC(None);
            let mem = if screen.is_invalid() { HDC::default() } else { CreateCompatibleDC(Some(screen)) };
            let mut gdi = Gdi { rect, screen, mem, dib: HBITMAP::default(), old: HGDIOBJ::default(), bits: std::ptr::null_mut() };
            if mem.is_invalid() {
                return None;
            }
            let mut bits = std::ptr::null_mut::<c_void>();
            gdi.dib = CreateDIBSection(Some(mem), &dib_info(rect[2], rect[3]), DIB_RGB_COLORS, &mut bits, None, 0).ok().filter(|_| !bits.is_null())?;
            gdi.bits = bits.cast();
            gdi.old = SelectObject(mem, gdi.dib.into());
            Some(gdi)
        }
    }

    fn len(&self) -> usize {
        self.rect[2] as usize * self.rect[3] as usize * 4
    }

    /// 32 bpp DIB rows are exactly width*4 bytes, so the whole frame is one copy. Fails
    /// while the secure desktop (UAC, Ctrl+Alt+Del) is up.
    fn grab(&self, dst: &mut [u8]) -> bool {
        let [x, y, w, h] = self.rect;
        // SAFETY: the DIB is `len` bytes and stays selected into `mem` while `self` lives.
        unsafe {
            if BitBlt(self.mem, 0, 0, w, h, Some(self.screen), x, y, SRCCOPY | CAPTUREBLT).is_err() {
                return false;
            }
            let _ = GdiFlush();
            dst.copy_from_slice(std::slice::from_raw_parts(self.bits, self.len()));
        }
        true
    }

    /// The same grab for one part of the frame (frame pixels, inside it), written over that
    /// part of `dst` only: what papers over a software pointer.
    fn grab_area(&self, dst: &mut [u8], area: Rect) -> bool {
        let [ax, ay, aw, ah] = area;
        // SAFETY: as in `grab`; `area` lies inside the frame, so every row range is inside the DIB.
        unsafe {
            if BitBlt(self.mem, ax, ay, aw, ah, Some(self.screen), self.rect[0] + ax, self.rect[1] + ay, SRCCOPY | CAPTUREBLT).is_err() {
                return false;
            }
            let _ = GdiFlush();
            let bits = std::slice::from_raw_parts(self.bits, self.len());
            let stride = self.rect[2] as usize * 4;
            for row in ay as usize..(ay + ah) as usize {
                let at = stride * row + ax as usize * 4;
                dst[at..at + aw as usize * 4].copy_from_slice(&bits[at..at + aw as usize * 4]);
            }
        }
        true
    }
}

impl Drop for Gdi {
    fn drop(&mut self) {
        // SAFETY: each handle was made by `open` on this thread and is freed once.
        unsafe {
            if !self.old.is_invalid() {
                SelectObject(self.mem, self.old);
            }
            if !self.dib.is_invalid() {
                let _ = DeleteObject(self.dib.into());
            }
            if !self.mem.is_invalid() {
                let _ = DeleteDC(self.mem);
            }
            if !self.screen.is_invalid() {
                ReleaseDC(None, self.screen);
            }
        }
    }
}

const DXGI_WAIT: Duration = Duration::from_secs(1);

enum Opened {
    Yes(Dxgi),
    /// The output is there but refused duplication (secure desktop, a mode change in flight).
    NotNow,
    /// No single output holds the area in a form duplication serves. At the start GDI takes the
    /// whole recording; later it can be a game's display mode, and is tried again.
    Never,
}

enum Grabbed {
    NewFrame,
    /// Already as small as the recording is to be.
    Small,
    Unchanged,
    Lost,
}

/// The COM objects are released when this is dropped.
struct Dxgi {
    rect: Rect,
    origin: [i32; 2],
    /// True once duplication reported the pointer as a hardware pointer on this output,
    /// drawn over the image rather than into it.
    pointer_visible: bool,
    ctx: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    staging: ID3D11Texture2D,
    shrink: Option<GpuShrink>,
}

impl Dxgi {
    /// With `small` the card makes the frames that size, where it can.
    fn open(rect: Rect, small: Option<(u32, u32)>) -> Opened {
        // SAFETY: COM calls on objects this function owns; every result is checked.
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return Opened::Never };
            let adapters = (0..).map_while(|a| factory.EnumAdapters1(a).ok());
            for adapter in adapters {
                for output in (0..).map_while(|o| adapter.EnumOutputs(o).ok()) {
                    let Ok(desc) = output.GetDesc() else { continue };
                    let d = desc.DesktopCoordinates;
                    if !desc.AttachedToDesktop.as_bool() || !contains([d.left, d.top, d.right - d.left, d.bottom - d.top], rect) {
                        continue;
                    }
                    // The duplicated image is unrotated; BitBlt is not.
                    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED {
                        return Opened::Never;
                    }
                    return Self::open_output(&adapter, &output, rect, [d.left, d.top], small);
                }
            }
        }
        Opened::Never
    }

    unsafe fn open_output(adapter: &IDXGIAdapter1, output: &IDXGIOutput, rect: Rect, origin: [i32; 2], small: Option<(u32, u32)>) -> Opened {
        // SAFETY: the caller's objects are live; out-pointers are locals.
        unsafe {
            // The device must live on the output's own adapter, or DuplicateOutput fails on hybrid-GPU laptops.
            let (mut dev, mut ctx) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
            let made = D3D11CreateDevice(adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx));
            let (Ok(()), Some(dev), Some(ctx)) = (made, dev, ctx) else { return Opened::Never };
            let Ok(output) = output.cast::<IDXGIOutput1>() else { return Opened::Never };
            let dup = match output.DuplicateOutput(&dev) {
                Ok(dup) => dup,
                Err(e) if [E_ACCESSDENIED, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE, DXGI_ERROR_SESSION_DISCONNECTED].contains(&e.code()) => return Opened::NotNow,
                Err(_) => return Opened::Never,
            };
            if dup.GetDesc().ModeDesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                return Opened::Never;
            }
            let size = [rect[2] as u32, rect[3] as u32];
            let shrink = small.and_then(|to| GpuShrink::new(&dev, size, to.into()).inspect_err(|e| unisic_log::warn(&format!("recording: the graphics card does not shrink the frames: {e}"))).ok());
            match texture(&dev, size, 0) {
                Ok(staging) => Opened::Yes(Dxgi { rect, origin, pointer_visible: false, ctx, dup, staging, shrink }),
                Err(_) => Opened::Never,
            }
        }
    }

    /// Duplication hands out a frame only when the desktop presented; the very first acquire
    /// is a pointer-only update with an all-black image, so frames without a present are
    /// skipped and the caller seeds from GDI. `whole` asks for the full size in any case.
    fn grab(&mut self, dst: &mut Vec<u8>, whole: bool) -> Grabbed {
        let [x, y, w, h] = self.rect;
        // SAFETY: the frame is released on every path after a successful acquire.
        unsafe {
            let (mut info, mut resource) = (DXGI_OUTDUPL_FRAME_INFO::default(), None::<IDXGIResource>);
            match self.dup.AcquireNextFrame(0, &mut info, &mut resource) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Grabbed::Unchanged,
                Err(_) => return Grabbed::Lost,
            }
            // The pointer fields are valid only on a frame that carries a mouse update; a
            // software pointer never sends one.
            if info.LastMouseUpdateTime != 0 {
                self.pointer_visible = info.PointerPosition.Visible.as_bool();
            }
            let mut out = Grabbed::Unchanged;
            let texture = resource.and_then(|r| r.cast::<ID3D11Texture2D>().ok()).filter(|_| info.LastPresentTime != 0);
            if let Some(texture) = texture {
                let (left, top) = ((x - self.origin[0]) as u32, (y - self.origin[1]) as u32);
                let (read, grabbed) = match self.shrink.as_ref().filter(|_| !whole) {
                    Some(shrink) => (shrink.run(&self.ctx, &texture, left, top, dst), Grabbed::Small),
                    None => {
                        let area = D3D11_BOX { left, top, front: 0, right: left + w as u32, bottom: top + h as u32, back: 1 };
                        self.ctx.CopySubresourceRegion(&self.staging, 0, 0, 0, 0, &texture, 0, Some(&area));
                        (read_back(&self.ctx, &self.staging, [w as u32, h as u32], dst), Grabbed::NewFrame)
                    }
                };
                out = if read.is_ok() { grabbed } else { Grabbed::Lost };
            }
            let _ = self.dup.ReleaseFrame();
            out
        }
    }
}

/// The two bitmaps GetIconInfo hands over, deleted on drop.
struct Icon(ICONINFO);

impl Icon {
    fn of(cursor: HCURSOR) -> Option<Self> {
        let mut info = ICONINFO::default();
        // SAFETY: `info` is a valid ICONINFO to fill.
        unsafe { GetIconInfo(HICON(cursor.0), &mut info) }.ok().map(|()| Icon(info))
    }

    /// Width and height, and the hotspot.
    fn shape(&self) -> Option<([i32; 2], [i32; 2])> {
        let size = |bitmap: HBITMAP| {
            let mut bm = BITMAP::default();
            // SAFETY: `bm` is a BITMAP of the size passed.
            let read = !bitmap.is_invalid() && unsafe { GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut bm).cast())) } != 0;
            read.then_some([bm.bmWidth, bm.bmHeight])
        };
        // Monochrome: the AND mask stacked over the XOR mask.
        let size = size(self.0.hbmColor).or_else(|| size(self.0.hbmMask).map(|[w, h]| [w, h / 2]))?;
        Some((size, [self.0.xHotspot as i32, self.0.yHotspot as i32]))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        for bitmap in [self.0.hbmMask, self.0.hbmColor] {
            if !bitmap.is_invalid() {
                // SAFETY: GetIconInfo made this bitmap for the caller to delete.
                let _ = unsafe { DeleteObject(bitmap.into()) };
            }
        }
    }
}

/// renderCursor: the cursor drawn over black and over white, see `cursor_pixels`. At most
/// 256x256, the top accessibility size.
fn render_cursor(cursor: HCURSOR) -> Option<(Sprite, [i32; 2])> {
    let ([w, h], hot) = Icon::of(cursor)?.shape()?;
    if w <= 0 || h <= 0 || w > 256 || h > 256 {
        return None;
    }
    let len = w as usize * h as usize;
    // SAFETY: the DC and both DIBs are freed below on every path; each DIB is `len` words.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let mut renders = Vec::new();
        let mut dibs = Vec::new();
        for rop in [BLACKNESS, WHITENESS] {
            let mut bits = std::ptr::null_mut::<c_void>();
            let Some(dib) = CreateDIBSection(Some(dc), &dib_info(w, h), DIB_RGB_COLORS, &mut bits, None, 0).ok().filter(|_| !bits.is_null()) else { break };
            dibs.push(dib);
            let old = SelectObject(dc, dib.into());
            let _ = PatBlt(dc, 0, 0, w, h, rop);
            let drawn = DrawIconEx(dc, 0, 0, HICON(cursor.0), w, h, 0, None, DI_NORMAL).is_ok();
            SelectObject(dc, old);
            let _ = GdiFlush();
            if !drawn {
                break;
            }
            renders.push(std::slice::from_raw_parts(bits.cast::<u32>(), len).to_vec());
        }
        for dib in dibs {
            let _ = DeleteObject(dib.into());
        }
        let _ = DeleteDC(dc);
        let [black, white] = renders.try_into().ok()?;
        Some((Sprite { width: w as u32, height: h as u32, data: cursor_pixels(&black, &white, w as usize, h as usize) }, hot))
    }
}

pub struct Grab {
    rect: Rect,
    /// The size the frames go out in when it is not the area's own.
    small: Option<(u32, u32)>,
    shrink: Shrink,
    gdi: Option<Gdi>,
    dxgi: Option<Dxgi>,
    /// Duplication served this area, or may once the desktop is back.
    dxgi_possible: bool,
    dxgi_retry_at: Instant,
    /// The wait after a refusal that names no passing cause, doubled each time: a game's own
    /// display mode can end in a minute or last for hours, and every try costs a D3D device.
    dxgi_wait: Duration,
    /// Duplication starts with no image and a static desktop never presents, so each time
    /// it (re)opens, one GDI grab supplies the current picture.
    seeded: bool,
    /// The frame being filled; swapped with the caller's when it is whole.
    back: Vec<u8>,
    /// The size and hotspot of `extent_of`, read once per HCURSOR.
    extent: Option<([i32; 2], [i32; 2])>,
    extent_of: usize,
    /// The pointer's screen area at the previous tick.
    last_pointer_area: Option<Rect>,
    /// The waits before the first frame and the countdown ask every few ms; no screen needs that.
    min_gap: Duration,
    last: Option<Instant>,
    pointer: bool,
    serial: u32,
    at: (f64, f64),
    samples: Vec<PointerSample>,
}

impl Grab {
    /// `rect` in physical desktop pixels; the part of it on the virtual desktop is recorded.
    /// With `pointer` the pointer is sampled for the recorder to draw. Opened and used on
    /// one thread: the DCs belong to it. `limits` as in `source::open`.
    pub fn open(rect: Rect, pointer: bool, fps: u32, limits: Limits) -> Result<Self, String> {
        // SAFETY: sets this thread's DPI awareness, so every coordinate is a physical pixel.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let rect = recorded(rect, virtual_desktop())?;
        let small = fit(rect[2] as u32, rect[3] as u32, limits);
        let (dxgi, dxgi_possible) = match Dxgi::open(rect, small) {
            Opened::Yes(d) => (Some(d), true),
            Opened::NotNow => (None, true),
            Opened::Never => (None, false),
        };
        let gdi = Gdi::open(rect);
        if gdi.is_none() && dxgi.is_none() {
            return Err(unisic_i18n::tr("Could not capture the screen for recording").into());
        }
        let min_gap = Duration::from_secs(1) / fps.clamp(1, 60) / 2;
        Ok(Self {
            rect,
            small,
            shrink: Shrink::default(),
            gdi,
            dxgi,
            dxgi_possible,
            dxgi_retry_at: Instant::now(),
            dxgi_wait: DXGI_WAIT,
            seeded: false,
            back: Vec::new(),
            extent: None,
            extent_of: 0,
            last_pointer_area: None,
            min_gap,
            last: None,
            pointer,
            serial: 0,
            at: (0., 0.),
            samples: Vec::new(),
        })
    }

    fn gdi(&mut self) -> Option<&Gdi> {
        if self.gdi.is_none() {
            self.gdi = Gdi::open(self.rect);
        }
        self.gdi.as_ref()
    }
}

impl FrameSource for Grab {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        let now = Instant::now();
        if self.last.is_some_and(|t| now < t + self.min_gap) {
            return Ok(false);
        }
        self.last = Some(now);
        let t_ns = now_ns();
        let [x, y, w, h] = self.rect;

        if self.dxgi.is_none() && self.dxgi_possible && now >= self.dxgi_retry_at {
            let mut wait = DXGI_WAIT;
            match Dxgi::open(self.rect, self.small) {
                Opened::Yes(d) => {
                    if self.dxgi_wait > DXGI_WAIT {
                        unisic_log::info("recording: desktop duplication is back");
                    }
                    (self.dxgi, self.dxgi_wait) = (Some(d), DXGI_WAIT);
                }
                Opened::NotNow => {}
                Opened::Never => {
                    if self.dxgi_wait == DXGI_WAIT {
                        unisic_log::warn("recording: desktop duplication was lost, GDI takes over until it is back");
                    }
                    self.dxgi_wait = (self.dxgi_wait * 2).min(Duration::from_secs(64));
                    wait = self.dxgi_wait;
                }
            }
            self.dxgi_retry_at = now + wait;
            self.seeded = false;
        }

        // The pointer moves without the desktop presenting, so it is sampled every tick. It
        // also says where a software pointer can sit in this tick's duplication frame: that
        // frame was presented after the previous sample and before this one.
        let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        // SAFETY: `info` is a CURSORINFO with its size set.
        let have_cursor = unsafe { GetCursorInfo(&mut info) }.is_ok();
        let showing = have_cursor && info.flags.0 & CURSOR_SHOWING.0 != 0 && !info.hCursor.is_invalid();
        let POINT { x: px, y: py } = info.ptScreenPos;
        let pointer_area = showing.then(|| {
            let handle = info.hCursor.0 as usize;
            if handle != self.extent_of {
                (self.extent_of, self.extent) = (handle, Icon::of(info.hCursor).and_then(|i| i.shape()));
            }
            pointer_extent(self.extent, [px, py])
        });
        let patch = patch_area(pointer_area, self.last_pointer_area, self.rect);
        self.last_pointer_area = pointer_area;
        // Until duplication reports the pointer as its own on this output, it may be baked
        // into the frame: that area is taken again from GDI.
        let patch = patch.filter(|_| !self.dxgi.as_ref().is_some_and(|d| d.pointer_visible));

        let mut back = std::mem::take(&mut self.back);
        let (mut fresh, mut is_small) = (false, false);
        if let Some(dxgi) = &mut self.dxgi {
            match dxgi.grab(&mut back, patch.is_some()) {
                // A frame that cannot be patched would carry the pointer: the previous one is kept.
                Grabbed::NewFrame => match patch {
                    Some(area) => fresh = self.gdi().is_some_and(|g| g.grab_area(&mut back, area)),
                    None => (fresh, self.gdi) = (true, None),
                },
                Grabbed::Small => (fresh, is_small, self.gdi) = (true, true, None),
                Grabbed::Unchanged => {}
                Grabbed::Lost => {
                    // A mode switch is usually over by the next tick.
                    (self.dxgi, self.dxgi_retry_at) = (None, now);
                }
            }
        }
        if !fresh && (self.dxgi.is_none() || !self.seeded) {
            back.resize(w as usize * h as usize * 4, 0);
            fresh = self.gdi().is_some_and(|g| g.grab(&mut back));
        }
        if fresh {
            self.seeded = true;
            let whole = (w as u32, h as u32);
            match self.small.filter(|_| !is_small) {
                // GDI took part in this one, or the card could not shrink it.
                Some(small) => self.shrink.run(&back, whole, &mut frame.data, small),
                None => std::mem::swap(&mut frame.data, &mut back),
            }
            (frame.width, frame.height) = self.small.unwrap_or(whole);
            frame.format = PixelFormat::Bgrx;
        }
        self.back = back;

        if self.pointer && have_cursor {
            let inside = holds(self.rect, px, py);
            // Off the area the last place is held, so the smoothing is not fed a jump.
            if inside {
                self.at = (f64::from(px - x), f64::from(py - y));
            }
            let shape = if showing { cursor_id(info.hCursor.0 as usize) } else { 0 };
            let bitmap = (shape != 0 && shape != self.serial).then(|| {
                self.serial = shape;
                render_cursor(info.hCursor)
            });
            // Bounded: a recorder that stalls takes no more samples.
            if self.samples.len() < 4096 {
                self.samples.push(PointerSample { t_ns, x: self.at.0, y: self.at.1, visible: showing && inside, shape, bitmap: bitmap.flatten() });
            }
        }
        Ok(fresh)
    }

    fn name(&self) -> &'static str {
        if self.dxgi.is_some() { "DXGI desktop duplication" } else { "GDI BitBlt" }
    }

    fn pointer(&mut self) -> Vec<PointerSample> {
        let mut samples = std::mem::take(&mut self.samples);
        shrink_pointer(&mut samples, self.small.map_or(1., |(w, _)| f64::from(w) / f64::from(self.rect[2])));
        samples
    }

    fn pointer_apart(&self) -> bool {
        true
    }
}
