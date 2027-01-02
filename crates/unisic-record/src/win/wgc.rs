// A window's own picture through Windows.Graphics.Capture (1903 and later), the Windows
// counterpart of a KWin or portal window stream: what covers the window does not show, and
// the recording follows it across the desktop. The pool is free-threaded and polled from
// the recorder's thread, so no thread or event handler of its own is needed.

use std::time::{Duration, Instant};

use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows::core::{Interface, factory};

use super::gpu::{self, GpuShrink};
use crate::shrink::{Limits, fit};
use crate::source::{Frame, FrameSource, PixelFormat};

/// Two buffers: one being read back while the compositor fills the other.
const BUFFERS: i32 = 2;
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// The COM objects are released when this is dropped; the session and pool are closed first.
pub struct Wgc {
    window: HWND,
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    winrt_device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// The size the pool's buffers have; a frame of another content size recreates them.
    pool_size: SizeInt32,
    /// Reused while the window keeps its size; remade only when it changes.
    staging: Option<(ID3D11Texture2D, [u32; 2])>,
    /// What the frames must keep within; `small` while the card does it.
    limits: Limits,
    card_shrinks: bool,
    small: Option<GpuShrink>,
    min_gap: Duration,
    last: Option<Instant>,
}

impl Wgc {
    /// `window` is an HWND. Fails where the API is missing (before Windows 10 1903) or the
    /// window cannot be captured; the caller then records the window's place on the desktop.
    /// Frames the card cannot bring within `limits` come whole.
    pub fn open(window: usize, cursor: bool, fps: u32, limits: Limits) -> Result<Self, String> {
        let window = HWND(window as *mut _);
        let fail = |what: &str, e: windows::core::Error| format!("{what}: {e}");
        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return Err("Windows.Graphics.Capture is not supported here".into());
        }
        // SAFETY: COM calls on objects this function owns; out-pointers are locals.
        unsafe {
            let (mut dev, mut ctx) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
            D3D11CreateDevice(None::<&IDXGIAdapter>, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))
                .map_err(|e| fail("D3D11CreateDevice", e))?;
            let (Some(device), Some(ctx)) = (dev, ctx) else { return Err("D3D11CreateDevice made no device".into()) };
            let winrt_device: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>().map_err(|e| fail("IDXGIDevice", e))?)
                .and_then(|d| d.cast())
                .map_err(|e| fail("CreateDirect3D11DeviceFromDXGIDevice", e))?;
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .and_then(|interop| interop.CreateForWindow(window))
                .map_err(|e| fail("CreateForWindow", e))?;
            let pool_size = item.Size().map_err(|e| fail("GraphicsCaptureItem::Size", e))?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt_device, FORMAT, BUFFERS, pool_size).map_err(|e| fail("CreateFreeThreaded", e))?;
            let session = match pool.CreateCaptureSession(&item) {
                Ok(s) => s,
                Err(e) => {
                    let _ = pool.Close();
                    return Err(fail("CreateCaptureSession", e));
                }
            };
            // Windows 10 2004 and Windows 11 respectively; older ones keep their default
            // (pointer in, yellow border on), which is no reason to give up the window.
            let _ = session.SetIsCursorCaptureEnabled(cursor);
            let _ = session.SetIsBorderRequired(false);
            let this = Self { window, device, ctx, winrt_device, pool, session, pool_size, staging: None, limits, card_shrinks: limits != Limits::default(), small: None, min_gap: Duration::from_secs(1) / fps.clamp(1, 60) / 2, last: None };
            this.session.StartCapture().map_err(|e| fail("StartCapture", e))?;
            Ok(this)
        }
    }

    /// Copies the frame's content (top left of its buffer) into `frame`; false when it has
    /// none. The buffer can be bigger than the content right after the window shrank.
    fn read(&mut self, texture: &ID3D11Texture2D, content: SizeInt32, frame: &mut Frame) -> Result<bool, String> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `desc` is a D3D11_TEXTURE2D_DESC to fill.
        unsafe { texture.GetDesc(&mut desc) };
        let (w, h) = ((content.Width.max(0) as u32).min(desc.Width), (content.Height.max(0) as u32).min(desc.Height));
        if w == 0 || h == 0 {
            return Ok(false);
        }
        let to = fit(w, h, self.limits).filter(|_| self.card_shrinks);
        if let Some(to) = to {
            let to = <[u32; 2]>::from(to);
            if self.small.as_ref().is_none_or(|s| (s.from, s.to) != ([w, h], to)) {
                // The old one goes first: only one set of textures is ever held.
                self.small = None;
                self.small = GpuShrink::new(&self.device, [w, h], to).inspect_err(|e| unisic_log::warn(&format!("recording: the graphics card does not shrink the frames: {e}"))).ok();
            }
            match self.small.as_ref().map(|s| s.run(&self.ctx, texture, 0, 0, &mut frame.data)) {
                Some(Ok(())) => {
                    (frame.width, frame.height, frame.format) = (to[0], to[1], PixelFormat::Bgrx);
                    return Ok(true);
                }
                // From here on the frames go out whole, for `Scaled` around this source.
                _ => (self.small, self.card_shrinks) = (None, false),
            }
        }
        let staging = match &self.staging {
            Some((staging, size)) if *size == [w, h] => staging.clone(),
            _ => {
                // The old one goes first: only one staging texture is ever held.
                self.staging = None;
                let made = gpu::texture(&self.device, [w, h], 0).map_err(|e| format!("CreateTexture2D: {e}"))?;
                self.staging = Some((made.clone(), [w, h]));
                made
            }
        };
        let area = D3D11_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
        // SAFETY: both textures are of this device; the area lies in the frame's.
        unsafe { self.ctx.CopySubresourceRegion(&staging, 0, 0, 0, 0, texture, 0, Some(&area)) };
        gpu::read_back(&self.ctx, &staging, [w, h], &mut frame.data).map_err(|e| format!("Map: {e}"))?;
        // The alpha of a window's picture is not always opaque (rounded corners); the recording is.
        (frame.width, frame.height, frame.format) = (w, h, PixelFormat::Bgrx);
        Ok(true)
    }
}

impl FrameSource for Wgc {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        let now = Instant::now();
        if self.last.is_some_and(|t| now < t + self.min_gap) {
            return Ok(false);
        }
        self.last = Some(now);
        // SAFETY: a plain handle check; a closed window's HWND is simply invalid.
        if !unsafe { IsWindow(Some(self.window)) }.as_bool() {
            return Err(unisic_i18n::tr("The recorded window was closed").into());
        }
        // Only the newest frame counts; the older ones go back to the pool unread. A
        // minimized window sends none, and the recorder holds the last picture.
        let mut newest = None;
        while let Ok(next) = self.pool.TryGetNextFrame() {
            if let Some(older) = newest.replace(next) {
                let _ = older.Close();
            }
        }
        let Some(next) = newest else { return Ok(false) };
        let content = next.ContentSize().map_err(|e| format!("ContentSize: {e}"))?;
        let read = (|| {
            let texture = next.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?;
            // SAFETY: the surface is a live D3D11 texture while `next` is open.
            unsafe { texture.GetInterface::<ID3D11Texture2D>() }
        })()
        .map_err(|e| format!("capture surface: {e}"))
        .and_then(|texture| self.read(&texture, content, frame));
        let _ = next.Close();
        // The window was resized: the buffers take its new size for the frames to come. This
        // frame still goes out at the content's size; the recorder keeps the last picture of
        // the size it started with until the window has that size again, as on Linux.
        if content != self.pool_size && content.Width > 0 && content.Height > 0 {
            self.pool.Recreate(&self.winrt_device, FORMAT, BUFFERS, content).map_err(|e| format!("Recreate: {e}"))?;
            self.pool_size = content;
        }
        read
    }

    fn name(&self) -> &'static str {
        "Windows.Graphics.Capture window"
    }
}

impl Drop for Wgc {
    fn drop(&mut self) {
        // Close ends the capture (and its border) now rather than whenever the last
        // reference goes; the fields release their COM references after this.
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
