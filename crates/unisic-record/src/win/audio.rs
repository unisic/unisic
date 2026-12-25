//! One audio source of a recording, after AudioCapture_win.cpp. The ffmpeg on Windows has
//! no input that reads a playback device, so the endpoint is recorded here through WASAPI:
//! every hardware output in loopback mode for system audio, a capture endpoint for the
//! microphone, and process loopback (Windows 10 2004 and later) for one application's
//! process tree. One thread per source owns every COM object and writes raw PCM into a
//! named pipe, which ffmpeg opens like a file.
//!
//! ffmpeg timestamps raw PCM by counting samples, so a gap in the samples is a gap in the
//! timeline. Loopback delivers nothing while no application plays, so every packet is
//! laid at the position its QPC timestamp names and the holes are filled with silence.

use super::{Pending, Sound, TICKS};
use crate::audio::AppEntry;
use std::{
    collections::VecDeque,
    ffi::c_void,
    ptr::null_mut,
    sync::{
        Arc, Mutex, OnceLock, PoisonError, Weak,
        atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::{PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName},
        Foundation::{
            CloseHandle, E_ACCESSDENIED, E_FAIL, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, ERROR_TIMEOUT, HANDLE, HLOCAL, LocalFree, PROPERTYKEY, S_OK, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, ActivateAudioInterfaceAsync,
            AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, EDataFlow, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
            IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient, IAudioRenderClient, IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
            MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eConsole, eRender,
        },
        Security::{
            Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, GetFileVersionInfoSizeW, GetFileVersionInfoW, PIPE_ACCESS_OUTBOUND, VerQueryValueW, WriteFile},
        System::{
            Com::{
                BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ,
                StructuredStorage::{PROPVARIANT, PropVariantClear},
            },
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT},
            SystemInformation::OSVERSIONINFOW,
            Threading::{
                CreateEventW, GetCurrentProcess, INFINITE, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, SetEvent, WaitForMultipleObjects,
                WaitForSingleObject,
            },
            Variant::{VT_BLOB, VT_LPWSTR},
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
    core::{GUID, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, Ref, implement, s, w},
};

/// The engine-side buffer. The thread drains it every 10 ms, so 500 ms rides out a long
/// scheduling stall without losing audio.
const ENGINE_BUFFER: i64 = TICKS / 2;
const PIPE_BUFFER: u32 = 64 * 1024;
const E_NOTFOUND: HRESULT = HRESULT(super::NOT_FOUND as i32);
/// ERROR_ALREADY_ASSIGNED: this output is the default now, which has a stream of its own.
const IS_DEFAULT: HRESULT = HRESULT(0x8007_0055_u32 as i32);

const _: () = assert!(E_ACCESSDENIED.0 as u32 == super::ACCESS_DENIED && AUDCLNT_E_DEVICE_INVALIDATED.0 as u32 == super::DEVICE_INVALIDATED);

fn handle(raw: isize) -> HANDLE {
    HANDLE(raw as *mut c_void)
}

fn close(raw: isize) {
    if raw != 0 && raw != -1 {
        // SAFETY: `raw` is a handle this module opened and closes once.
        let _ = unsafe { CloseHandle(handle(raw)) };
    }
}

/// The PCM layout ffmpeg is told to read, and the WASAPI format producing it.
#[derive(Clone, Copy)]
struct Format {
    wave: WAVEFORMATEXTENSIBLE,
    /// ffmpeg's raw demuxer for it.
    ffmpeg: &'static str,
}

impl Format {
    /// 48 kHz stereo s16, the layout the Linux pulse input records.
    fn standard() -> Self {
        let mut wave = WAVEFORMATEXTENSIBLE::default();
        wave.Format = WAVEFORMATEX { wFormatTag: 1, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 48000 * 4, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
        Self { wave, ffmpeg: "s16le" }
    }

    /// A device mix format; None when ffmpeg has no raw demuxer for it.
    ///
    /// SAFETY: `mix` points at a WAVEFORMATEX followed by its `cbSize` bytes.
    unsafe fn of(mix: *const WAVEFORMATEX) -> Option<Self> {
        unsafe {
            let f = mix.read_unaligned();
            let size = size_of::<WAVEFORMATEX>() + f.cbSize as usize;
            if size > size_of::<WAVEFORMATEXTENSIBLE>() {
                return None;
            }
            let mut wave = WAVEFORMATEXTENSIBLE::default();
            std::ptr::copy_nonoverlapping(mix.cast::<u8>(), (&raw mut wave).cast::<u8>(), size);
            // The KSDATAFORMAT_SUBTYPE_* GUIDs of an extensible format carry the plain format tag in data1.
            let extensible = f.wFormatTag == 0xFFFE && f.cbSize as usize >= size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>();
            let sub = wave.SubFormat;
            let tag = if extensible { sub.data1 } else { u32::from(f.wFormatTag) };
            Some(Self { wave, ffmpeg: super::raw_format(tag, f.wBitsPerSample)? })
        }
    }

    fn rate(&self) -> u32 {
        self.wave.Format.nSamplesPerSec
    }

    fn channels(&self) -> u16 {
        self.wave.Format.nChannels
    }

    fn frame_bytes(&self) -> usize {
        usize::from(self.wave.Format.nBlockAlign)
    }

    fn wave(&self) -> *const WAVEFORMATEX {
        (&raw const self.wave).cast()
    }
}

/// What the recorder and the capture thread share. The thread holds its own reference,
/// so a thread left behind by a timed-out open never outlives it. Handles are kept as
/// numbers so the struct crosses threads.
struct Shared {
    source: Sound,
    /// Endpoint id; empty is the default input, or the default output.
    device: String,
    /// Application: the root of the captured tree; 0 while a slot waits for one.
    pid: AtomicU32,
    /// Application: held open so the id cannot pass to another process while a lost
    /// stream is being reopened. Set once, after `pid`; 0 until then.
    process: AtomicIsize,
    /// A packet that was not silence arrived.
    heard: AtomicBool,
    /// Application: the HRESULT its stream does not open with, 0 while it does.
    failed: AtomicU32,
    pipe: isize,
    /// Manual-reset: set once, the thread winds down.
    stop: isize,
}

impl Drop for Shared {
    fn drop(&mut self) {
        close(self.pipe);
        close(self.stop);
        close(*self.process.get_mut());
    }
}

impl Shared {
    fn new(source: Sound, device: &str, stop: isize) -> Self {
        Self { source, device: device.to_string(), pid: AtomicU32::new(0), process: AtomicIsize::new(0), heard: AtomicBool::new(false), failed: AtomicU32::new(0), pipe: -1, stop }
    }

    /// The system sound of one output, beside the stream that follows the default one. It
    /// rests while its output is the default, or the sound there would be recorded twice.
    fn one_output(&self) -> bool {
        self.source == Sound::System && !self.device.is_empty()
    }

    /// Whether a lost stream is worth opening: not for an application that has exited,
    /// nor for a slot no application has taken.
    fn source_alive(&self) -> bool {
        if self.source != Sound::Application {
            return true;
        }
        let process = self.process.load(Ordering::Acquire);
        // SAFETY: a set `process` is a live handle owned by `self`, never replaced.
        process != 0 && unsafe { WaitForSingleObject(handle(process), 0) } == WAIT_TIMEOUT
    }

    /// Points an empty application slot at `pid`'s process tree; the capture thread opens
    /// it on its next poll. False when the process cannot be opened or the slot is taken.
    fn target(&self, pid: u32) -> bool {
        if pid == 0 || self.pid.load(Ordering::Relaxed) != 0 {
            return false;
        }
        // SAFETY: the handle is owned, and closed, by `self`.
        let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return false };
        self.pid.store(pid, Ordering::Relaxed);
        self.process.store(process.0 as isize, Ordering::Release);
        true
    }

    /// Whether the stream follows the default device rather than a picked one.
    fn follows_default(&self) -> bool {
        self.source == Sound::System || (self.source == Sound::Microphone && self.device.is_empty())
    }
}

#[derive(Default)]
struct Stream {
    capture: Option<IAudioCaptureClient>,
    client: Option<IAudioClient>,
    /// The buffer event a process-loopback client insists on, though the pump polls.
    /// Closed after the client lets go of it.
    ready: isize,
    /// Id of the device opened; empty for an application.
    endpoint: String,
    /// Application: this stream opened the process and hands its packets on.
    tap: Option<Arc<Tap>>,
    /// Application: another stream holds the process; its packets arrive here.
    feed: Option<Arc<Feed>>,
}

/// One packet as GetBuffer gave it, for a stream that could not open the process itself.
struct Packet {
    qpc: i64,
    flags: u32,
    data: Vec<u8>,
}

/// The packets of a process another stream captures. Windows refuses a second process
/// loopback of one target (E_UNEXPECTED), so a recording made while instant replay runs
/// takes the replay's packets for the applications both follow.
#[derive(Default)]
struct Feed {
    packets: Mutex<VecDeque<Packet>>,
    /// The stream that captured went away; open the process again.
    closed: AtomicBool,
}

/// Two seconds of standard-format audio waiting, then the oldest go: a stream that stopped
/// reading must not hold memory.
const FEED_LIMIT: usize = 2 * 48_000 * 8;

/// The streams fed from one opened process.
struct Tap {
    pid: u32,
    feeds: Mutex<Vec<Weak<Feed>>>,
}

impl Tap {
    /// Copies the packet to every live feed; nothing is copied while none listens.
    fn send(&self, qpc: i64, flags: u32, data: &[u8]) {
        let mut feeds = self.feeds.lock().unwrap_or_else(PoisonError::into_inner);
        feeds.retain(|f| f.strong_count() > 0);
        for feed in feeds.iter().filter_map(Weak::upgrade) {
            let mut packets = feed.packets.lock().unwrap_or_else(PoisonError::into_inner);
            packets.push_back(Packet { qpc, flags, data: data.to_vec() });
            let mut queued: usize = packets.iter().map(|p| p.data.len()).sum();
            while queued > FEED_LIMIT && let Some(old) = packets.pop_front() {
                queued -= old.data.len();
            }
        }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        for feed in self.feeds.get_mut().unwrap_or_else(PoisonError::into_inner).iter().filter_map(Weak::upgrade) {
            feed.closed.store(true, Ordering::Release);
        }
    }
}

/// The processes open in this app, at most one entry per application slot alive.
static TAPS: Mutex<Vec<Weak<Tap>>> = Mutex::new(Vec::new());

/// A feed from the stream that already has `pid` open, if one does.
fn join_tap(pid: u32) -> Option<Arc<Feed>> {
    let mut taps = TAPS.lock().unwrap_or_else(PoisonError::into_inner);
    taps.retain(|t| t.strong_count() > 0);
    let tap = taps.iter().filter_map(Weak::upgrade).find(|t| t.pid == pid)?;
    let feed = Arc::new(Feed::default());
    tap.feeds.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&feed));
    Some(feed)
}

fn open_tap(pid: u32) -> Arc<Tap> {
    let tap = Arc::new(Tap { pid, feeds: Mutex::new(Vec::new()) });
    TAPS.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::downgrade(&tap));
    tap
}

impl Stream {
    /// Started: an opened client runs, a feed is fed by its owner.
    fn start(&self) -> windows::core::Result<()> {
        if self.feed.is_some() {
            return Ok(());
        }
        self.client.as_ref().map_or(Err(E_FAIL.into()), |client| unsafe { client.Start() })
    }

    fn reset(&mut self) {
        // The client first: a feed told to open the process itself finds it let go.
        self.capture = None;
        self.client = None;
        self.tap = None;
        self.feed = None;
        close(std::mem::take(&mut self.ready));
        self.endpoint.clear();
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.reset();
    }
}

/// Receives the completion of ActivateAudioInterfaceAsync, which Windows calls on a
/// worker thread of its own (the macro makes it agile). Windows holds a reference until
/// it has called, so a wait that timed out leaves nothing dangling; the event is closed
/// with the last reference.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(isize);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        // SAFETY: the event lives as long as `self`.
        unsafe { SetEvent(handle(self.0)) }
    }
}

impl Drop for Activated {
    fn drop(&mut self) {
        close(self.0);
    }
}

/// SAFETY: call on a thread that initialised COM.
unsafe fn activate_process_loopback(pid: u32) -> windows::core::Result<IAudioClient> {
    // AUDIOCLIENT_ACTIVATION_PARAMS: process loopback, the target, its whole tree.
    #[repr(C)]
    struct Params {
        activation_type: u32,
        target: u32,
        mode: u32,
    }
    let mut params = Params { activation_type: 1, target: pid, mode: 0 };
    unsafe {
        // Never dropped: PROPVARIANT's Drop is PropVariantClear, which hands a VT_BLOB's
        // data to CoTaskMemFree, and this blob is `params` on the stack. Windows ends a
        // process that frees such a pointer without running any crash handler.
        let mut activation = std::mem::ManuallyDrop::new(PROPVARIANT::default());
        let inner = &mut *activation.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB { cbSize: size_of::<Params>() as u32, pBlobData: (&raw mut params).cast() };
        let done = CreateEventW(None, true, false, None)?;
        let handler: IActivateAudioInterfaceCompletionHandler = Activated(done.0 as isize).into();
        let operation = ActivateAudioInterfaceAsync(w!("VAD\\Process_Loopback"), &IAudioClient::IID, Some(&raw const *activation), &handler)?;
        if WaitForSingleObject(done, 2000) != WAIT_OBJECT_0 {
            return Err(HRESULT::from_win32(ERROR_TIMEOUT.0).into());
        }
        let (mut activated, mut unknown) = (E_FAIL, None);
        operation.GetActivateResult(&mut activated, &mut unknown)?;
        activated.ok()?;
        unknown.ok_or(windows::core::Error::from(E_FAIL))?.cast()
    }
}

/// QueryPerformanceCounter in 100 ns ticks, the clock WASAPI stamps packets with.
fn qpc_now() -> i64 {
    let (mut freq, mut counter) = (0i64, 0i64);
    // SAFETY: both out-pointers are valid; neither call fails on Windows XP or later.
    unsafe {
        let _ = QueryPerformanceFrequency(&mut freq);
        let _ = QueryPerformanceCounter(&mut counter);
    }
    super::qpc_ticks(counter, freq.max(1))
}

/// Only this account may open the pipe: the default DACL of a named pipe lets Everyone
/// read it, which would hand the microphone to every other user. -1 when it cannot be made.
fn create_pipe(name: &str) -> isize {
    // SAFETY: every buffer outlives its call; the token, the SID text and the descriptor are freed here.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return -1;
        }
        let mut size = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
        // u64s for TOKEN_USER's alignment.
        let mut user = vec![0u64; (size as usize).div_ceil(8)];
        let mut sid = PWSTR::null();
        let have_sid = size > 0
            && GetTokenInformation(token, TokenUser, Some(user.as_mut_ptr().cast()), size, &mut size).is_ok()
            && ConvertSidToStringSidW((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut sid).is_ok();
        let _ = CloseHandle(token);
        if !have_sid {
            return -1;
        }
        let sddl = format!("D:P(A;;GA;;;{})", sid.to_string().unwrap_or_default());
        LocalFree(Some(HLOCAL(sid.0.cast())));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(sddl), SDDL_REVISION_1, &mut descriptor, None).is_err() {
            return -1;
        }
        let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor.0, bInheritHandle: false.into() };
        let pipe = CreateNamedPipeW(
            &HSTRING::from(name),
            PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            PIPE_BUFFER,
            0,
            0,
            Some(&attributes),
        );
        LocalFree(Some(HLOCAL(descriptor.0)));
        pipe.0 as isize
    }
}

/// SAFETY: call on a thread that initialised COM.
unsafe fn open_device(s: &Shared) -> windows::core::Result<IMMDevice> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        if s.device.is_empty() {
            return enumerator.GetDefaultAudioEndpoint(if s.source == Sound::System { eRender } else { eCapture }, eConsole);
        }
        if s.one_output() && enumerator.GetDefaultAudioEndpoint(eRender, eConsole).is_ok_and(|default| endpoint_id(&default) == s.device) {
            return Err(IS_DEFAULT.into());
        }
        let device = enumerator.GetDevice(&HSTRING::from(s.device.as_str()))?;
        // GetDevice also hands out an endpoint that is unplugged or disabled.
        if device.GetState().ok() != Some(DEVICE_STATE_ACTIVE) {
            return Err(E_NOTFOUND.into());
        }
        Ok(device)
    }
}

fn endpoint_id(device: &IMMDevice) -> String {
    // SAFETY: GetId's string is read and then freed with the allocator that made it.
    unsafe {
        let Ok(id) = device.GetId() else { return String::new() };
        let text = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0.cast()));
        text
    }
}

/// Process loopback: what one process tree plays, which the audio engine mixes into
/// `format`. The client has no mix format to negotiate with.
unsafe fn open_application(s: &Shared, format: &Format, st: &mut Stream) -> windows::core::Result<()> {
    unsafe {
        let pid = s.pid.load(Ordering::Relaxed);
        if let Some(feed) = join_tap(pid) {
            st.feed = Some(feed);
            return Ok(());
        }
        let client = activate_process_loopback(pid)?;
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, ENGINE_BUFFER, 0, format.wave(), None)?;
        let ready = CreateEventW(None, false, false, None)?;
        st.ready = ready.0 as isize;
        st.client = Some(client.clone());
        client.SetEventHandle(ready)?;
        st.capture = Some(client.GetService()?);
        st.tap = Some(open_tap(pid));
        Ok(())
    }
}

unsafe fn open_endpoint(s: &Shared, format: &mut Format, negotiate: bool, st: &mut Stream) -> windows::core::Result<()> {
    unsafe {
        let device = open_device(s)?;
        st.endpoint = endpoint_id(&device);
        let loopback = if s.source == Sound::System { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
        let activate = || device.Activate::<IAudioClient>(CLSCTX_ALL, None);
        let mut client = activate()?;
        let mut opened = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            loopback | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            ENGINE_BUFFER,
            0,
            format.wave(),
            None,
        );
        let refused = opened.as_ref().err().is_some_and(|e| e.code() != E_ACCESSDENIED);
        if refused && negotiate {
            if let Ok(again) = activate() {
                client = again;
                opened = client.GetMixFormat().and_then(|mix| {
                    let native = match Format::of(mix) {
                        Some(native) => client.Initialize(AUDCLNT_SHAREMODE_SHARED, loopback, ENGINE_BUFFER, 0, mix, None).map(|()| *format = native),
                        None => Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into()),
                    };
                    CoTaskMemFree(Some(mix.cast()));
                    native
                });
            }
        }
        opened?;
        st.capture = Some(client.GetService()?);
        st.client = Some(client);
        Ok(())
    }
}

/// Opens the stream in `format`, the audio engine converting when the device mixes in
/// something else. negotiate: if the engine will not convert, take the device's own mix
/// format and report it back in `format`. A reopen after the device went away does not
/// negotiate: ffmpeg was already told a format.
unsafe fn open_stream(s: &Shared, format: &mut Format, negotiate: bool, st: &mut Stream) -> windows::core::Result<()> {
    st.reset();
    let opened = unsafe { if s.source == Sound::Application { open_application(s, format, st) } else { open_endpoint(s, format, negotiate, st) } };
    if opened.is_err() {
        st.reset();
    }
    opened
}

/// The queue into the pipe: `pending` collects what was captured since the last write,
/// `inflight` is the one overlapped write in progress.
struct Writer {
    pipe: HANDLE,
    /// Boxed: Windows keeps its address while a write is in flight.
    ov: Box<OVERLAPPED>,
    pending: Pending,
    inflight: Vec<u8>,
    writing: bool,
    /// ffmpeg closed its end.
    broken: bool,
}

impl Writer {
    fn append(&mut self, data: Option<&[u8]>, frames: i64, frame_bytes: usize) -> i64 {
        self.pending.append(data, frames, frame_bytes, self.inflight.len())
    }

    fn flush(&mut self) {
        // SAFETY: `ov` and `inflight` stay put and untouched while a write is in flight.
        unsafe {
            if self.writing {
                let mut done = 0;
                if let Err(e) = GetOverlappedResult(self.pipe, &*self.ov, &mut done, false) {
                    self.broken |= e.code() != ERROR_IO_INCOMPLETE.to_hresult();
                    return;
                }
                self.writing = false;
                self.inflight.clear();
                // The room a stall took goes back.
                self.inflight.shrink_to(self.pending.cap / crate::audio::STALL_SECONDS);
            }
            if self.pending.bytes.is_empty() {
                return;
            }
            std::mem::swap(&mut self.inflight, &mut self.pending.bytes);
            match WriteFile(self.pipe, Some(&self.inflight), None, Some(&mut *self.ov)) {
                Ok(()) => self.inflight.clear(),
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => self.writing = true,
                Err(_) => self.broken = true,
            }
        }
    }

    fn cancel(&mut self) {
        if !self.writing {
            return;
        }
        // SAFETY: the wait below returns once the cancelled write has let go of the buffers.
        unsafe {
            let _ = CancelIoEx(self.pipe, Some(&*self.ov));
            let mut done = 0;
            let _ = GetOverlappedResult(self.pipe, &*self.ov, &mut done, true);
        }
        self.writing = false;
    }
}

/// Waits for ffmpeg to open the pipe, or for stop.
unsafe fn connect_pipe(s: &Shared, ov: &mut OVERLAPPED) -> bool {
    unsafe {
        let pipe = handle(s.pipe);
        let Err(e) = ConnectNamedPipe(pipe, Some(ov)) else { return true };
        if e.code() == ERROR_PIPE_CONNECTED.to_hresult() {
            return true;
        }
        if e.code() != ERROR_IO_PENDING.to_hresult() {
            return false;
        }
        let mut done = 0;
        if WaitForMultipleObjects(&[handle(s.stop), ov.hEvent], false, INFINITE).0 == WAIT_OBJECT_0.0 + 1 {
            return GetOverlappedResult(pipe, ov, &mut done, false).is_ok();
        }
        let _ = CancelIoEx(pipe, Some(ov));
        let _ = GetOverlappedResult(pipe, ov, &mut done, true);
        false
    }
}

/// SAFETY: call on the thread that opened `st`.
unsafe fn pump(s: &Shared, st: &mut Stream, mut format: Format) {
    let (rate, frame_bytes) = (i64::from(format.rate()), format.frame_bytes());
    // SAFETY: the event is closed below, after the last use of `out`.
    let Ok(event) = (unsafe { CreateEventW(None, true, false, None) }) else { return };
    let mut out = Writer {
        pipe: handle(s.pipe),
        ov: Box::new(OVERLAPPED { hEvent: event, ..Default::default() }),
        pending: Pending::new(rate as usize * frame_bytes * crate::audio::STALL_SECONDS),
        inflight: Vec::new(),
        writing: false,
        broken: false,
    };
    unsafe {
        if !connect_pipe(s, &mut out.ov) {
            let _ = CloseHandle(event);
            return;
        }
        // A packet within 20 ms of where the count says is jitter, not a hole. Past it the
        // count is corrected, which also absorbs the drift between the device clock and QPC.
        let tolerance = rate / 50;
        // Silence is laid this far behind the clock, so a packet still on its way finds
        // its place free instead of overlapping the filler.
        let lag = rate / 20;
        if st.start().is_err() {
            st.reset();
        }
        let t0 = qpc_now();
        // Frames handed to the pipe since t0.
        let mut written = 0i64;
        let (mut retry_at, mut default_check_at) = (0i64, 0i64);
        let mut failing = false;
        let frame_at = |ticks: i64| super::frame_at(ticks, t0, rate);
        // One packet onto the pipe at the place its timestamp says.
        macro_rules! lay {
            ($qpc:expr, $flags:expr, $packet:expr) => {{
            let (qpc, flags, packet): (i64, u32, &[u8]) = ($qpc, $flags, $packet);
            let (count, mut skip) = ((packet.len() / frame_bytes) as i64, 0);
            // A zero position is no timestamp at all; laid at it, the packet would
            // land days before t0 and be skipped whole.
            if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0 && qpc != 0 {
                let (fill_to, taken) = super::place(frame_at(qpc), written, tolerance, count);
                if let Some(frame) = fill_to {
                    written += out.append(None, frame - written, frame_bytes);
                }
                skip = taken;
            }
            if count > skip {
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let from = &packet[skip as usize * frame_bytes..];
                if !silent && !s.heard.load(Ordering::Relaxed) && crate::audible(from, format.ffmpeg) {
                    s.heard.store(true, Ordering::Relaxed);
                }
                written += out.append((!silent).then_some(from), count - skip, frame_bytes);
            }
            }};
        }

        while WaitForSingleObject(handle(s.stop), 10) == WAIT_TIMEOUT && !out.broken {
            let mut got_packet = false;
            if let Some(capture) = st.capture.clone() {
                let lost = loop {
                    match capture.GetNextPacketSize() {
                        Ok(0) => break None,
                        Err(e) => break Some(e),
                        Ok(_) => {}
                    }
                    let (mut data, mut frames, mut flags, mut qpc) = (null_mut::<u8>(), 0u32, 0u32, 0u64);
                    if let Err(e) = capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc)) {
                        break Some(e);
                    }
                    // AUDCLNT_S_BUFFER_EMPTY.
                    if frames == 0 || data.is_null() {
                        break None;
                    }
                    got_packet = true;
                    let packet = std::slice::from_raw_parts(data, frames as usize * frame_bytes);
                    if let Some(tap) = &st.tap {
                        tap.send(qpc as i64, flags, packet);
                    }
                    lay!(qpc as i64, flags, packet);
                    let _ = capture.ReleaseBuffer(frames);
                };
                if let Some(e) = lost {
                    // AUDCLNT_E_DEVICE_INVALIDATED: unplugged or disabled. The recording
                    // goes on in silence and the device is retried.
                    eprintln!("unisic-record: audio device lost, recording silence until it returns, hr {:#010x}", e.code().0);
                    st.reset();
                    retry_at = qpc_now() + TICKS;
                } else if s.follows_default() && qpc_now() >= default_check_at {
                    // A stream opened on a device stays on it when the user picks another
                    // default output or microphone: no error, silence from then on.
                    // Reopen on the new default.
                    default_check_at = qpc_now() + TICKS;
                    let device = open_device(s);
                    let resting = device.as_ref().is_err_and(|e| e.code() == IS_DEFAULT);
                    let id = device.map(|device| endpoint_id(&device)).unwrap_or_default();
                    if resting || (!id.is_empty() && id != st.endpoint) {
                        st.reset();
                        retry_at = 0;
                    }
                }
            } else if let Some(feed) = st.feed.clone() {
                let closed = feed.closed.load(Ordering::Acquire);
                let packets = std::mem::take(&mut *feed.packets.lock().unwrap_or_else(PoisonError::into_inner));
                for p in &packets {
                    got_packet = true;
                    lay!(p.qpc, p.flags, &p.data);
                }
                if closed {
                    // The stream that had the process ended (instant replay stopped): open it here.
                    st.reset();
                    retry_at = 0;
                }
            } else if qpc_now() >= retry_at && s.source_alive() {
                let started = open_stream(s, &mut format, false, st).and_then(|()| st.start());
                if let Err(e) = started {
                    // Once per failure, not on every retry; resting is none.
                    let resting = e.code() == IS_DEFAULT;
                    if !failing && !resting {
                        eprintln!("unisic-record: opening the {:?} stream failed, retrying every second, hr {:#010x}", s.source, e.code().0);
                    }
                    failing = !resting;
                    s.failed.store(if resting { 0 } else { e.code().0 as u32 }, Ordering::Relaxed);
                    st.reset();
                    retry_at = qpc_now() + TICKS;
                } else {
                    failing = false;
                    s.failed.store(0, Ordering::Relaxed);
                }
            }
            if !got_packet {
                let frame = frame_at(qpc_now()) - lag;
                if frame > written {
                    written += out.append(None, frame - written, frame_bytes);
                }
            }
            out.flush();
        }
        if let Some(client) = &st.client {
            let _ = client.Stop();
        }
        out.cancel();
        let _ = CloseHandle(event);
    }
}

fn run(s: Arc<Shared>, opened: mpsc::SyncSender<Result<Format, HRESULT>>) {
    // SAFETY: COM is initialised for this thread and every object made on it is dropped
    // before it is uninitialised.
    unsafe {
        let co = CoInitializeEx(None, COINIT_MULTITHREADED);
        {
            let mut st = Stream::default();
            let mut format = Format::standard();
            // An empty slot opens once an application takes it, in the standard format; one more
            // output opens there too, so that it resting or refusing stops no recording.
            let hr = match () {
                _ if co.is_err() => Err(co),
                _ if !s.source_alive() || s.one_output() => Ok(()),
                _ => open_stream(&s, &mut format, true, &mut st).map_err(|e| e.code()),
            };
            let ok = hr.is_ok();
            let _ = opened.send(hr.map(|()| format));
            if ok {
                pump(&s, &mut st, format);
            }
        }
        if co.is_ok() {
            CoUninitialize();
        }
    }
}

/// One audio source, as the ffmpeg input that reads it. Keep it alive until the ffmpeg
/// reading it has exited: the audio ends when the object does, and ffmpeg would cut the
/// file at that point (-shortest).
pub struct Capture {
    shared: Arc<Shared>,
    thread: Option<thread::JoinHandle<()>>,
    input: Vec<String>,
}

impl Capture {
    /// `device`: an id from `input_devices`, or for the system from `other_outputs`; empty
    /// for the default one. An application opens as an empty slot, silence
    /// until `AppSlots` points it at a process.
    pub fn open(source: Sound, device: &str) -> Result<Self, String> {
        let device = device.trim();
        let mut shared = Shared::new(source, device, 0);
        let unique = GUID::new().map_or(qpc_now() as u128, |guid| guid.to_u128());
        let url = format!(r"\\.\pipe\unisic-audio-{}-{unique:032x}", std::process::id());
        let setup = unisic_i18n::tr("Could not set up audio recording");
        // SAFETY: the event is owned, and closed, by `shared`.
        shared.stop = unsafe { CreateEventW(None, true, false, None) }.map_or(0, |event| event.0 as isize);
        if shared.stop != 0 {
            shared.pipe = create_pipe(&url);
        }
        if shared.pipe == -1 {
            unisic_log::error(format_args!("could not create the audio pipe: {}", std::io::Error::last_os_error()));
            return Err(setup.into());
        }
        let shared = Arc::new(shared);
        let (tx, rx) = mpsc::sync_channel(1);
        let theirs = shared.clone();
        let thread = thread::Builder::new().name("unisic-audio".into()).spawn(move || run(theirs, tx)).map_err(|_| setup.to_string())?;
        // Opening an endpoint is a local call into the audio service that takes a few
        // milliseconds; a service that does not answer must not hold the recording up.
        let format = match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(format)) => format,
            Ok(Err(hr)) => {
                // It returns right after reporting a failed open.
                let _ = thread.join();
                eprintln!("unisic-record: opening the audio device failed, hr {:#010x}", hr.0);
                return Err(super::open_error(source, shared.device.is_empty(), hr.0 as u32));
            }
            Err(_) => {
                // The thread holds its own share of `shared` and exits once the call returns.
                // SAFETY: the event is alive while `shared` is.
                let _ = unsafe { SetEvent(handle(shared.stop)) };
                unisic_log::error("the Windows audio service did not answer");
                return Err(unisic_i18n::tr("The Windows audio service is not responding").into());
            }
        };
        Ok(Self { shared, thread: Some(thread), input: super::pcm_input(format.ffmpeg, format.rate(), format.channels(), &url) })
    }

    /// ffmpeg input options, ending with "-i <pipe>".
    pub fn ffmpeg_input(&self) -> &[String] {
        &self.input
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // The thread notices within one 10 ms poll; a write still pending is cancelled, so the join is bounded.
        // SAFETY: the event is alive while `shared` is.
        let _ = unsafe { SetEvent(handle(self.shared.stop)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What each side of "Listen to yourself" buffers: any more and the echo is heard.
const MONITOR_BUFFER: i64 = TICKS / 20;

/// The microphone played back on the default output, as MicMonitor's ffmpeg does on Linux.
/// Both clients convert to and from 48 kHz stereo f32, so the gain is one multiply.
///
/// SAFETY: call on a thread that initialised COM.
unsafe fn play_back(s: &Shared, gain: f32) -> Result<(), String> {
    let mut wave = WAVEFORMATEXTENSIBLE::default();
    wave.Format = WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 48000 * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
    let format = Format { wave, ffmpeg: "f32le" };
    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    let mic = |e: windows::core::Error| super::open_error(Sound::Microphone, s.device.is_empty(), e.code().0 as u32);
    let out = |e: windows::core::Error| match e.code().0 as u32 {
        super::NOT_FOUND | super::DEVICE_INVALIDATED => unisic_i18n::tr("No speakers or headphones are connected").to_string(),
        hr => super::open_error(Sound::System, false, hr),
    };
    unsafe {
        let input: IAudioClient = open_device(s).and_then(|device| device.Activate(CLSCTX_ALL, None)).map_err(mic)?;
        input.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, MONITOR_BUFFER, 0, format.wave(), None).map_err(mic)?;
        let capture: IAudioCaptureClient = input.GetService().map_err(mic)?;
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(out)?;
        let output: IAudioClient = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).and_then(|device| device.Activate(CLSCTX_ALL, None)).map_err(out)?;
        output.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, MONITOR_BUFFER, 0, format.wave(), None).map_err(out)?;
        let render: IAudioRenderClient = output.GetService().map_err(out)?;
        let room = output.GetBufferSize().map_err(out)?;
        // 20 ms of silence ahead, so a packet arriving late is not a click.
        let lead = (format.rate() / 50).min(room);
        render.GetBuffer(lead).and_then(|_| render.ReleaseBuffer(lead, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)).map_err(out)?;
        output.Start().map_err(out)?;
        input.Start().map_err(mic)?;
        let frame_bytes = format.frame_bytes();
        let ended = (|| {
            while WaitForSingleObject(handle(s.stop), 5) == WAIT_TIMEOUT {
                while capture.GetNextPacketSize().map_err(mic)? > 0 {
                    let (mut data, mut frames, mut flags) = (null_mut::<u8>(), 0u32, 0u32);
                    capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None).map_err(mic)?;
                    // ponytail: the two device clocks drift apart; a full output drops the
                    // newest frames, which keeps the delay at the buffer size. A resampler if heard.
                    let n = frames.min(room.saturating_sub(output.GetCurrentPadding().map_err(out)?));
                    if n > 0 {
                        let to = render.GetBuffer(n).map_err(out)?;
                        let bytes = n as usize * frame_bytes;
                        if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                            render.ReleaseBuffer(n, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32).map_err(out)?;
                        } else {
                            let from = std::slice::from_raw_parts(data, bytes);
                            let to = std::slice::from_raw_parts_mut(to, bytes);
                            // Byte-wise, as nothing promises either buffer is f32-aligned.
                            for (to, from) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
                                let sample = f32::from_le_bytes([from[0], from[1], from[2], from[3]]) * gain;
                                to.copy_from_slice(&sample.clamp(-1., 1.).to_le_bytes());
                            }
                            render.ReleaseBuffer(n, 0).map_err(out)?;
                        }
                    }
                    capture.ReleaseBuffer(frames).map_err(mic)?;
                }
            }
            Ok(())
        })();
        let _ = input.Stop();
        let _ = output.Stop();
        ended
    }
}

/// The trim preview's sound: 48 kHz stereo f32 on the default output, the part pw-play
/// plays on Linux. It lives on the thread that opened it, which keeps COM up until dropped.
pub struct Speaker {
    client: IAudioClient,
    render: IAudioRenderClient,
    room: u32,
    _com: Com,
}

/// A COM initialisation of this thread, undone when dropped; declared after the COM objects
/// it outlives.
struct Com(bool);

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the CoInitializeEx that succeeded on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

impl Speaker {
    /// Buffers `latency` seconds ahead. None, logged, without an output.
    pub fn open(latency: f64) -> Option<Self> {
        // SAFETY: undone by Com on this thread.
        let com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
        let mut wave = WAVEFORMATEXTENSIBLE::default();
        wave.Format = WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 48000 * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // SAFETY: COM is up on this thread and every object stays on it.
        let opened = unsafe {
            (|| -> windows::core::Result<_> {
                let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let client: IAudioClient = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, (latency * TICKS as f64) as i64, 0, (&raw const wave).cast(), None)?;
                let render: IAudioRenderClient = client.GetService()?;
                let room = client.GetBufferSize()?;
                client.Start()?;
                Ok((client, render, room))
            })()
        };
        match opened {
            Ok((client, render, room)) => Some(Self { client, render, room, _com: com }),
            Err(e) => {
                eprintln!("preview sound: no output: {e}");
                None
            }
        }
    }

    /// Queues interleaved f32 stereo bytes, waiting for room as a pipe would. False once
    /// the output is gone.
    pub fn write(&mut self, pcm: &[u8]) -> bool {
        const FRAME: usize = 8;
        let mut rest = pcm;
        while rest.len() >= FRAME {
            // SAFETY: the objects live on this thread; GetBuffer hands `n` frames of room.
            let written = unsafe {
                (|| -> windows::core::Result<usize> {
                    let free = self.room.saturating_sub(self.client.GetCurrentPadding()?);
                    let n = (free as usize).min(rest.len() / FRAME);
                    if n > 0 {
                        let to = self.render.GetBuffer(n as u32)?;
                        std::ptr::copy_nonoverlapping(rest.as_ptr(), to, n * FRAME);
                        self.render.ReleaseBuffer(n as u32, 0)?;
                    }
                    Ok(n)
                })()
            };
            match written {
                Ok(0) => thread::sleep(Duration::from_millis(5)),
                Ok(n) => rest = &rest[n * FRAME..],
                Err(_) => return false,
            }
        }
        true
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        // SAFETY: as in write; what is still buffered is dropped with the client.
        let _ = unsafe { self.client.Stop() };
    }
}

/// "Listen to yourself": the microphone on the default output until dropped, on a thread
/// of its own that owns every COM object.
pub struct Monitor {
    shared: Arc<Shared>,
    /// Returns why it ended; empty when stopped.
    thread: Option<thread::JoinHandle<String>>,
}

impl Monitor {
    /// `device` as for `Capture::open`; `volume` in percent. Returns at once: a device
    /// that does not open ends the playback, and `ended` says why.
    pub fn start(device: &str, volume: i32) -> Result<Self, String> {
        let setup = || unisic_i18n::tr("Could not set up audio recording").to_string();
        // SAFETY: the event is owned, and closed, by `shared`.
        let stop = unsafe { CreateEventW(None, true, false, None) }.map_err(|_| setup())?;
        let shared = Arc::new(Shared::new(Sound::Microphone, device.trim(), stop.0 as isize));
        let theirs = shared.clone();
        let gain = volume.max(0) as f32 / 100.;
        let thread = thread::Builder::new()
            .name("unisic-mic-monitor".into())
            .spawn(move || {
                // SAFETY: every COM object play_back makes is dropped before it returns.
                unsafe {
                    let co = CoInitializeEx(None, COINIT_MULTITHREADED);
                    if co.is_err() {
                        return super::open_error(Sound::Microphone, theirs.device.is_empty(), co.0 as u32);
                    }
                    let said = play_back(&theirs, gain).err().unwrap_or_default();
                    CoUninitialize();
                    said
                }
            })
            .map_err(|_| setup())?;
        Ok(Self { shared, thread: Some(thread) })
    }

    /// Why the playback ended on its own; None while it plays.
    pub fn ended(&mut self) -> Option<String> {
        if !self.thread.as_ref()?.is_finished() {
            return None;
        }
        Some(self.thread.take()?.join().unwrap_or_default())
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // The thread notices within one 5 ms poll.
        // SAFETY: the event is alive while `shared` is.
        let _ = unsafe { SetEvent(handle(self.shared.stop)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Process loopback needs build 19041. RtlGetVersion, because GetVersionEx reports 8.1
/// to an exe whose manifest does not list Windows 10.
pub fn process_loopback_supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        // SAFETY: ntdll is always loaded; RtlGetVersion takes a sized OSVERSIONINFOW.
        unsafe {
            let Some(get) = GetModuleHandleW(w!("ntdll.dll")).ok().and_then(|ntdll| GetProcAddress(ntdll, s!("RtlGetVersion"))) else { return false };
            let get: unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32 = std::mem::transmute(get);
            let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
            get(&mut info) == 0 && super::loopback_supported(info.dwMajorVersion, info.dwBuildNumber)
        }
    })
}

/// Runs `list` with COM up. A thread that is already a single-threaded apartment reports
/// RPC_E_CHANGED_MODE and COM still works. Every object must be dropped inside `list`.
fn with_com<T>(list: impl FnOnce() -> T) -> T {
    // SAFETY: balanced below when the initialisation counted.
    let co = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let out = list();
    if co.is_ok() {
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    }
    out
}

/// Most endpoints or sessions read in one listing.
const MAX_LISTED: u32 = 256;

/// Capture-capable inputs as (id, label). Blocking: call it off the UI thread.
pub fn input_devices() -> Vec<(String, String)> {
    endpoints(eCapture).into_iter().map(|(id, label, _)| (id, label)).collect()
}

/// The outputs to record beside the default one, as (id, label): an application can play to
/// headphones while the default is the speakers. The default is listed too, for when
/// another becomes the default. Hardware only, as on Linux: what a virtual output plays ends
/// on a hardware one, and recording both would double it. So with a virtual default, or
/// with one output, there are none. Blocking.
pub fn other_outputs() -> Vec<(String, String)> {
    let default = with_com(|| {
        // SAFETY: COM is up; the interfaces are dropped before the closure returns.
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok().map(|device| endpoint_id(&device))
        }
    });
    super::outputs_beside(&default.unwrap_or_default(), endpoints(eRender))
}

/// The active endpoints as (id, label, enumerator of the device behind it, "USB").
fn endpoints(flow: EDataFlow) -> Vec<(String, String, String)> {
    with_com(|| {
        let mut out = Vec::new();
        // SAFETY: COM is up; the property values are cleared after they are read.
        let text = |props: &IPropertyStore, key: &PROPERTYKEY| unsafe {
            let Ok(mut value) = props.GetValue(key) else { return String::new() };
            let text = if value.Anonymous.Anonymous.vt == VT_LPWSTR { value.Anonymous.Anonymous.Anonymous.pwszVal.to_string().unwrap_or_default() } else { String::new() };
            let _ = PropVariantClear(&mut value);
            text
        };
        // SAFETY: COM is up; every interface is dropped before the closure returns.
        let _ = unsafe {
            (|| -> windows::core::Result<()> {
                let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let devices = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
                for i in 0..devices.GetCount()?.min(MAX_LISTED) {
                    let Ok(device) = devices.Item(i) else { continue };
                    let id = endpoint_id(&device);
                    if id.is_empty() {
                        continue;
                    }
                    let props = device.OpenPropertyStore(STGM_READ).ok();
                    let [label, bus] = [&PKEY_Device_FriendlyName, &PKEY_Device_EnumeratorName].map(|key| props.as_ref().map(|props| text(props, key)).unwrap_or_default());
                    out.push((id.clone(), if label.is_empty() { id } else { label }, bus));
                }
                Ok(())
            })()
        };
        out
    })
}

/// Full path of a running process's executable; empty once it has exited.
fn process_image(pid: u32) -> String {
    super::steam::image_path(pid)
}

/// What the user calls an application: its version resource's FileDescription ("Google
/// Chrome" for chrome.exe), else the file name.
fn app_label(image: &str) -> String {
    let file = HSTRING::from(image);
    // SAFETY: the pointers VerQueryValueW hands out point into `data`, read while it lives.
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        let mut data = vec![0u8; size as usize];
        let (mut found, mut len) = (null_mut::<c_void>(), 0u32);
        if size > 0
            && GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()).is_ok()
            && VerQueryValueW(data.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut found, &mut len).as_bool()
            && len >= 4
        {
            let [language, code_page] = found.cast::<[u16; 2]>().read_unaligned();
            let key = HSTRING::from(format!("\\StringFileInfo\\{language:04x}{code_page:04x}\\FileDescription"));
            if VerQueryValueW(data.as_ptr().cast(), &key, &mut found, &mut len).as_bool() && len > 1 {
                let label = PCWSTR(found.cast()).to_string().unwrap_or_default();
                if !label.trim().is_empty() {
                    return label.trim().to_string();
                }
            }
        }
    }
    super::base_name(image).to_string()
}

/// Applications with an audio session on any playback device, as the picker's model. A
/// session lives from an application's first sound until it exits, so a quiet one is
/// listed with streams 0: it can be ticked ahead and is recorded once it plays.
/// Blocking, like `input_devices`.
pub fn applications() -> Vec<AppEntry> {
    let mut out: Vec<AppEntry> = Vec::new();
    for (_, playing, image) in sessions() {
        let (id, playing) = (super::app_id(&image), u32::from(playing));
        match out.iter_mut().find(|entry| entry.id == id) {
            Some(entry) => entry.streams += playing,
            None => out.push(AppEntry { id, label: app_label(&image), icon: String::new(), streams: playing }),
        }
    }
    out
}

/// Every application audio session as (pid, playing now, executable path). Blocking.
fn sessions() -> Vec<(u32, bool, String)> {
    if !process_loopback_supported() {
        return Vec::new();
    }
    with_com(|| {
        let mut out = Vec::new();
        let own = std::process::id();
        // SAFETY: COM is up; every interface is dropped before the closure returns.
        let _ = unsafe {
            (|| -> windows::core::Result<()> {
                let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
                for i in 0..devices.GetCount()?.min(MAX_LISTED) {
                    let Ok(sessions) = devices.Item(i).and_then(|device| device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)).and_then(|manager| manager.GetSessionEnumerator())
                    else {
                        continue;
                    };
                    for j in 0..sessions.GetCount().unwrap_or(0).min(MAX_LISTED as i32) {
                        let Ok(session) = sessions.GetSession(j).and_then(|control| control.cast::<IAudioSessionControl2>()) else { continue };
                        if session.IsSystemSoundsSession() == S_OK {
                            continue;
                        }
                        let (Ok(pid), Ok(state)) = (session.GetProcessId(), session.GetState()) else { continue };
                        if pid == 0 || pid == own || state == AudioSessionStateExpired {
                            continue;
                        }
                        let image = process_image(pid);
                        if !image.is_empty() {
                            out.push((pid, state == AudioSessionStateActive, image));
                        }
                    }
                }
                Ok(())
            })()
        };
        out
    })
}

/// Fills the application slots of a recording while it runs: an application that plays
/// at the start or starts playing later takes the next free slot, its whole process tree,
/// for the rest of the recording. A slot's track is named, and so kept, once it heard
/// something that was not silence; `apps` (ids) limits it to the ticked ones.
pub struct AppSlots {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl AppSlots {
    pub fn start(slots: &[Capture], apps: Vec<String>, labels: crate::audio::Labels, problems: Arc<Mutex<Vec<String>>>) -> Self {
        let slots: Vec<Arc<Shared>> = slots.iter().map(|capture| capture.shared.clone()).collect();
        let (stop, stopped) = mpsc::channel();
        let thread = thread::Builder::new().name("unisic-app-slots".into()).spawn(move || fill_slots(&slots, &apps, &labels, &problems, &stopped)).ok();
        Self { stop: Some(stop), thread }
    }
}

impl Drop for AppSlots {
    fn drop(&mut self) {
        // The thread wakes as the sender goes away.
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn fill_slots(slots: &[Arc<Shared>], apps: &[String], labels: &crate::audio::Labels, problems: &Mutex<Vec<String>>, stopped: &mpsc::Receiver<()>) {
    // The application id and the title of each slot taken.
    let mut taken: Vec<Option<(String, String)>> = vec![None; slots.len()];
    let mut failing = vec![0u8; slots.len()];
    let found = sessions();
    let playing: Vec<&str> = found.iter().filter(|(_, playing, _)| *playing).map(|(_, _, image)| super::file_name(image)).collect();
    eprintln!("unisic-record: {} application tracks, {} audio sessions, playing now: {playing:?}", slots.len(), found.len());
    // ponytail: a slot stays with the application that took it, even one that never
    // makes a sound or exits; 8 slots run out only past 8 playing applications.
    loop {
        for (pid, playing, image) in sessions() {
            let id = super::app_id(&image);
            if !playing || (!apps.is_empty() && !apps.contains(&id)) || taken.iter().flatten().any(|(app, _)| *app == id) {
                continue;
            }
            let Some(free) = taken.iter().position(Option::is_none) else { break };
            if slots[free].target(pid) {
                eprintln!("unisic-record: {id} records to application track {}", free + 1);
                taken[free] = Some((id, app_label(&image)));
            }
        }
        let stop = !matches!(stopped.recv_timeout(Duration::from_millis(500)), Err(mpsc::RecvTimeoutError::Timeout));
        let mut names = labels.lock().unwrap();
        for ((slot, taken), name) in slots.iter().zip(&taken).zip(names.iter_mut()) {
            if let Some((_, title)) = taken
                && name.is_empty()
                && slot.heard.load(Ordering::Relaxed)
            {
                name.clone_from(title);
            }
        }
        drop(names);
        for ((slot, taken), polls) in slots.iter().zip(&taken).zip(&mut failing) {
            let hr = slot.failed.load(Ordering::Relaxed);
            // Only a ticked application: any other is in the system sound as well.
            if let Some((_, title)) = taken
                && !apps.is_empty()
                && super::failed_for_good(polls, hr != 0 && slot.source_alive())
            {
                let why = super::open_error(Sound::Application, false, hr);
                problems.lock().unwrap().push(unisic_i18n::arg(unisic_i18n::tr("Recording without the sound of %1: %2"), &[title, &why]));
            }
        }
        if stop {
            for (n, (slot, taken)) in slots.iter().zip(&taken).enumerate() {
                if let Some((id, _)) = taken {
                    eprintln!("unisic-record: application track {} ({id}) {}", n + 1, if slot.heard.load(Ordering::Relaxed) { "heard sound" } else { "stayed silent, dropped" });
                }
            }
            return;
        }
    }
}
