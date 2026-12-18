//! One audio source of a recording, after AudioCapture_win.cpp. The ffmpeg on Windows has
//! no input that reads a playback device, so the endpoint is recorded here through WASAPI:
//! the default output in loopback mode for system audio, a capture endpoint for the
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
    ffi::c_void,
    ptr::null_mut,
    sync::{Arc, OnceLock, mpsc},
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{
            CloseHandle, E_ACCESSDENIED, E_FAIL, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, ERROR_TIMEOUT, HANDLE, HLOCAL, LocalFree, S_OK, WAIT_OBJECT_0,
            WAIT_TIMEOUT,
        },
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, ActivateAudioInterfaceAsync,
            AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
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
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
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
    },
    core::{GUID, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, Ref, implement, s, w},
};

/// The engine-side buffer. The thread drains it every 10 ms, so 500 ms rides out a long
/// scheduling stall without losing audio.
const ENGINE_BUFFER: i64 = TICKS / 2;
const PIPE_BUFFER: u32 = 64 * 1024;
/// Application captures per recording: each is a thread, a pipe and an ffmpeg input
/// (Linux caps its pw-record streams at the same number).
const MAX_APPLICATION_CAPTURES: usize = 8;
const E_NOTFOUND: HRESULT = HRESULT(super::NOT_FOUND as i32);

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
    /// Microphone endpoint id; empty is the default input.
    device: String,
    /// Application: the root of the captured tree.
    pid: u32,
    /// Application: held open so the id cannot pass to another process while a lost
    /// stream is being reopened. 0 otherwise.
    process: isize,
    pipe: isize,
    /// Manual-reset: set once, the thread winds down.
    stop: isize,
}

impl Drop for Shared {
    fn drop(&mut self) {
        close(self.pipe);
        close(self.stop);
        close(self.process);
    }
}

impl Shared {
    /// Whether a lost stream is worth reopening: not for an application that has exited.
    fn source_alive(&self) -> bool {
        // SAFETY: `process` is a live handle owned by `self`.
        self.process == 0 || unsafe { WaitForSingleObject(handle(self.process), 0) } == WAIT_TIMEOUT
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
}

impl Stream {
    fn reset(&mut self) {
        self.capture = None;
        self.client = None;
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
        let mut activation = PROPVARIANT::default();
        let inner = &mut *activation.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB { cbSize: size_of::<Params>() as u32, pBlobData: (&raw mut params).cast() };
        let done = CreateEventW(None, true, false, None)?;
        let handler: IActivateAudioInterfaceCompletionHandler = Activated(done.0 as isize).into();
        let operation = ActivateAudioInterfaceAsync(w!("VAD\\Process_Loopback"), &IAudioClient::IID, Some(&raw const activation), &handler)?;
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
        if s.source == Sound::System {
            return enumerator.GetDefaultAudioEndpoint(eRender, eConsole);
        }
        if s.device.is_empty() {
            return enumerator.GetDefaultAudioEndpoint(eCapture, eConsole);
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
        let client = activate_process_loopback(s.pid)?;
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, ENGINE_BUFFER, 0, format.wave(), None)?;
        let ready = CreateEventW(None, false, false, None)?;
        st.ready = ready.0 as isize;
        st.client = Some(client.clone());
        client.SetEventHandle(ready)?;
        st.capture = Some(client.GetService()?);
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
        pending: Pending::new(rate as usize * frame_bytes * 2),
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
        if st.client.as_ref().is_none_or(|client| client.Start().is_err()) {
            st.reset();
        }
        let t0 = qpc_now();
        // Frames handed to the pipe since t0.
        let mut written = 0i64;
        let (mut retry_at, mut default_check_at) = (0i64, 0i64);
        let frame_at = |ticks: i64| super::frame_at(ticks, t0, rate);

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
                    let (count, mut skip) = (i64::from(frames), 0);
                    // A zero position is no timestamp at all; laid at it, the packet would
                    // land days before t0 and be skipped whole.
                    if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0 && qpc != 0 {
                        let (fill_to, taken) = super::place(frame_at(qpc as i64), written, tolerance, count);
                        if let Some(frame) = fill_to {
                            written += out.append(None, frame - written, frame_bytes);
                        }
                        skip = taken;
                    }
                    if count > skip {
                        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                        let from = std::slice::from_raw_parts(data.add(skip as usize * frame_bytes), (count - skip) as usize * frame_bytes);
                        written += out.append((!silent).then_some(from), count - skip, frame_bytes);
                    }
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
                    let id = open_device(s).map(|device| endpoint_id(&device)).unwrap_or_default();
                    if !id.is_empty() && id != st.endpoint {
                        st.reset();
                        retry_at = 0;
                    }
                }
            } else if qpc_now() >= retry_at && s.source_alive() {
                let started = open_stream(s, &mut format, false, st).is_ok() && st.client.as_ref().is_some_and(|client| client.Start().is_ok());
                if !started {
                    st.reset();
                    retry_at = qpc_now() + TICKS;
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
            let hr = if co.is_err() { Err(co) } else { open_stream(&s, &mut format, true, &mut st).map_err(|e| e.code()) };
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
    /// `device`: for a microphone an id from `input_devices`, empty for the default
    /// input; for an application a pid from `application_targets`; ignored for the system.
    pub fn open(source: Sound, device: &str) -> Result<Self, String> {
        let device = device.trim();
        let pid = if source == Sound::Application { device.parse().unwrap_or(0) } else { 0 };
        let mut shared = Shared { source, device: if source == Sound::Microphone { device.to_string() } else { String::new() }, pid, process: 0, pipe: -1, stop: 0 };
        if source == Sound::Application {
            // SAFETY: the handle is owned, and closed, by `shared`.
            match unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
                Ok(process) if pid != 0 => shared.process = process.0 as isize,
                Ok(process) => {
                    close(process.0 as isize);
                    return Err(super::open_error(source, false, E_FAIL.0 as u32));
                }
                Err(e) => return Err(super::open_error(source, false, e.code().0 as u32)),
            }
        }
        let unique = GUID::new().map_or(qpc_now() as u128, |guid| guid.to_u128());
        let url = format!(r"\\.\pipe\unisic-audio-{}-{unique:032x}", std::process::id());
        let setup = unisic_i18n::tr("Could not set up audio recording");
        // SAFETY: the event is owned, and closed, by `shared`.
        shared.stop = unsafe { CreateEventW(None, true, false, None) }.map_or(0, |event| event.0 as isize);
        if shared.stop != 0 {
            shared.pipe = create_pipe(&url);
        }
        if shared.pipe == -1 {
            eprintln!("unisic-record: could not create the audio pipe: {}", std::io::Error::last_os_error());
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
                eprintln!("unisic-record: the Windows audio service did not answer");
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
        let shared = Arc::new(Shared { source: Sound::Microphone, device: device.trim().to_string(), pid: 0, process: 0, pipe: -1, stop: stop.0 as isize });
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
    with_com(|| {
        let mut out = Vec::new();
        // SAFETY: COM is up; the property value is cleared after it is read.
        let _ = unsafe {
            (|| -> windows::core::Result<()> {
                let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let devices = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
                for i in 0..devices.GetCount()?.min(MAX_LISTED) {
                    let Ok(device) = devices.Item(i) else { continue };
                    let id = endpoint_id(&device);
                    if id.is_empty() {
                        continue;
                    }
                    let mut label = String::new();
                    if let Ok(mut name) = device.OpenPropertyStore(STGM_READ).and_then(|props| props.GetValue(&PKEY_Device_FriendlyName)) {
                        if name.Anonymous.Anonymous.vt == VT_LPWSTR {
                            label = name.Anonymous.Anonymous.Anonymous.pwszVal.to_string().unwrap_or_default();
                        }
                        let _ = PropVariantClear(&mut name);
                    }
                    out.push((id.clone(), if label.is_empty() { id } else { label }));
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
    if !process_loopback_supported() {
        return Vec::new();
    }
    with_com(|| {
        let mut out: Vec<AppEntry> = Vec::new();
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
                        if image.is_empty() {
                            continue;
                        }
                        let id = super::app_id(&image);
                        let playing = u32::from(state == AudioSessionStateActive);
                        match out.iter_mut().find(|entry| entry.id == id) {
                            Some(entry) => entry.streams += playing,
                            None => out.push(AppEntry { id, label: app_label(&image), icon: String::new(), streams: playing }),
                        }
                    }
                }
                Ok(())
            })()
        };
        out
    })
}

/// Every process as (pid, parent, application id), from one Toolhelp snapshot.
fn named_processes() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    // SAFETY: the snapshot is closed below; the entry carries its own size.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            out.push((entry.th32ProcessID, entry.th32ParentProcessID, super::app_id(&String::from_utf16_lossy(&entry.szExeFile[..len]))));
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// The application captures that record `apps` (application ids), resolved now, as
/// (the device for `Capture::open`, the track title). Ordered as ticked, then by pid.
pub fn application_targets(apps: &[String]) -> Vec<(String, String)> {
    let mut targets = Vec::new();
    if apps.is_empty() || !process_loopback_supported() {
        return targets;
    }
    let processes = named_processes();
    for app in apps {
        for root in super::app_roots(&processes, app, std::process::id()) {
            if targets.len() == MAX_APPLICATION_CAPTURES {
                eprintln!("unisic-record: application audio capped at {MAX_APPLICATION_CAPTURES} process trees");
                return targets;
            }
            let image = process_image(root);
            targets.push((root.to_string(), if image.is_empty() { app.clone() } else { app_label(&image) }));
        }
    }
    targets
}
