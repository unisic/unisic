// macOS frames and system sound through ScreenCaptureKit, a stream per recording: every
// stream gets its own frames (a second AVFoundation grab of a screen got none at all),
// Unisic's own windows are left out of them, a window is followed on its own whatever
// covers it, and the system sound comes without a loopback device. A frame is copied out
// of ScreenCaptureKit's buffer as it comes: a buffer held stalls the capture.

use crate::{
    app_tracks,
    source::{Frame, FrameSource, PixelFormat, Target},
};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{AnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_32BGRA, kCVReturnSuccess,
};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCRunningApplication, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamOutput, SCStreamOutputType, SCWindow,
};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

/// How long ScreenCaptureKit may take to list what it can capture, or to start or stop a
/// stream; past it the permission prompt or a hung daemon is taken as a refusal.
const WAIT: Duration = Duration::from_secs(4);

/// The newest frame, tightly packed BGRA, and its number.
#[derive(Default)]
struct Latest {
    seq: u64,
    width: u32,
    height: u32,
    data: Vec<u8>,
}

struct Ivars {
    video: Option<Arc<Mutex<Latest>>>,
    audio: Option<Arc<Mutex<app_tracks::Buf>>>,
    stopped: Arc<Mutex<Option<String>>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and Output implements no Drop.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(&self, _: &SCStream, buffer: &CMSampleBuffer, kind: SCStreamOutputType) {
            match (kind, &self.ivars().video, &self.ivars().audio) {
                (SCStreamOutputType::Screen, Some(video), _) => copy_frame(buffer, video),
                (SCStreamOutputType::Audio, _, Some(audio)) => copy_sound(buffer, audio),
                _ => {}
            }
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn did_stop(&self, _: &SCStream, error: &NSError) {
            let text = error.localizedDescription().to_string();
            eprintln!("unisic-record: ScreenCaptureKit stopped: {text}");
            *self.ivars().stopped.lock().unwrap() = Some(text);
        }
    }
);

/// Copies the frame's rows out; an idle frame (nothing changed) carries no picture.
fn copy_frame(buffer: &CMSampleBuffer, into: &Mutex<Latest>) {
    // SAFETY: a sample buffer ScreenCaptureKit handed over, valid for the call.
    let Some(image) = (unsafe { buffer.image_buffer() }) else { return };
    // SAFETY: locked read-only around the reads of its memory below, unlocked after.
    if unsafe { CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly) } != kCVReturnSuccess {
        return;
    }
    let (width, height, stride) = (CVPixelBufferGetWidth(&image), CVPixelBufferGetHeight(&image), CVPixelBufferGetBytesPerRow(&image));
    let base = CVPixelBufferGetBaseAddress(&image) as *const u8;
    if !base.is_null() && stride >= width * 4 {
        let mut latest = into.lock().unwrap();
        latest.data.clear();
        latest.data.reserve(width * height * 4);
        for row in 0..height {
            // SAFETY: the locked buffer holds `height` rows of `stride` bytes, BGRA as configured.
            latest.data.extend_from_slice(unsafe { std::slice::from_raw_parts(base.add(row * stride), width * 4) });
        }
        (latest.width, latest.height) = (width as u32, height as u32);
        latest.seq += 1;
    }
    // SAFETY: locked above with the same flags.
    unsafe { CVPixelBufferUnlockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly) };
}

/// The sound comes as 32-bit float, one plane per channel, two channels as configured; it
/// goes on interleaved as 16-bit, as the application slots take it.
fn copy_sound(buffer: &CMSampleBuffer, into: &Mutex<app_tracks::Buf>) {
    // SAFETY: a sample buffer ScreenCaptureKit handed over, valid for the call.
    let (frames, Some(block)) = (unsafe { buffer.num_samples() }.max(0) as usize, unsafe { buffer.data_buffer() }) else { return };
    // SAFETY: the block buffer of that sample buffer.
    let bytes = unsafe { block.data_length() };
    if frames == 0 || bytes != frames * 2 * 4 {
        return;
    }
    let mut planes = vec![0f32; frames * 2];
    // SAFETY: `planes` has room for exactly `bytes`.
    if unsafe { block.copy_data_bytes(0, bytes, std::ptr::NonNull::from(&mut planes[..]).cast()) } != 0 {
        return;
    }
    let (left, right) = planes.split_at(frames);
    let s16 = |v: f32| (v.clamp(-1., 1.) * f32::from(i16::MAX)) as i16;
    app_tracks::push(into, left.iter().zip(right).flat_map(|(l, r)| [s16(*l), s16(*r)]));
}

/// A running stream; dropping it stops the capture.
struct Stream {
    stream: Retained<SCStream>,
    output: Retained<Output>,
    _queue: DispatchRetained<DispatchQueue>,
    stopped: Arc<Mutex<Option<String>>>,
}

// SAFETY: ScreenCaptureKit's stream may be started and stopped from any thread; its
// samples come on the stream's own queue and only touch the Mutexes in Ivars.
unsafe impl Send for Stream {}

impl Stream {
    fn start(filter: &SCContentFilter, config: &SCStreamConfiguration, video: Option<Arc<Mutex<Latest>>>, audio: Option<Arc<Mutex<app_tracks::Buf>>>) -> Result<Self, String> {
        let stopped = Arc::new(Mutex::new(None));
        let kinds: Vec<SCStreamOutputType> = [(video.is_some(), SCStreamOutputType::Screen), (audio.is_some(), SCStreamOutputType::Audio)].into_iter().filter_map(|(on, k)| on.then_some(k)).collect();
        let output: Retained<Output> = {
            let this = Output::alloc().set_ivars(Ivars { video, audio, stopped: stopped.clone() });
            // SAFETY: NSObject's init on the freshly allocated object.
            unsafe { msg_send![super(this), init] }
        };
        // One serial queue per stream: its samples come in order and apart from the others'.
        let queue = DispatchQueue::new("app.unisic.capture", None);
        // SAFETY: the filter, configuration and delegate outlive the call; the delegate is
        // kept in `output` for the stream's life.
        let stream = unsafe { SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), filter, config, Some(ProtocolObject::from_ref(&*output))) };
        for kind in kinds {
            // SAFETY: `output` lives as long as the stream (removed in Drop); the queue is serial.
            unsafe { stream.addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*output), kind, Some(&*queue)) }.map_err(|e| e.localizedDescription().to_string())?;
        }
        let started = Stream { stream, output, _queue: queue, stopped };
        // SAFETY: the stream is configured; the handler only sends its answer.
        wait(|done| unsafe { started.stream.startCaptureWithCompletionHandler(Some(&*done)) })?;
        Ok(started)
    }

    fn stopped(&self) -> Option<String> {
        self.stopped.lock().unwrap().clone()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: as in start; waiting keeps `output` alive until no sample is on its way.
        if let Err(e) = wait(|done| unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&*done)) }) {
            eprintln!("unisic-record: stopping ScreenCaptureKit: {e}");
        }
        for kind in [SCStreamOutputType::Screen, SCStreamOutputType::Audio] {
            // SAFETY: removing an output that was not added only returns an error.
            let _ = unsafe { self.stream.removeStreamOutput_type_error(ProtocolObject::from_ref(&*self.output), kind) };
        }
    }
}

/// Runs `call` with a completion handler and waits up to WAIT for it: its error, if any.
fn wait(call: impl FnOnce(RcBlock<dyn Fn(*mut NSError)>)) -> Result<(), String> {
    let (tx, rx) = mpsc::sync_channel::<Option<String>>(1);
    // SAFETY: ScreenCaptureKit passes a valid NSError or null.
    let done = RcBlock::new(move |error: *mut NSError| drop(tx.try_send(unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string()))));
    call(done);
    match rx.recv_timeout(WAIT) {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(error),
        Err(_) => Err("ScreenCaptureKit did not answer".into()),
    }
}

/// What can be captured now. Asked once per stream: every call costs memory macOS keeps.
fn content() -> Result<Retained<SCShareableContent>, String> {
    struct Answer(Result<Retained<SCShareableContent>, String>);
    // SAFETY: the content is only read, and only by the thread it is sent to.
    unsafe impl Send for Answer {}
    let (tx, rx) = mpsc::sync_channel::<Answer>(1);
    let block: RcBlock<dyn Fn(*mut SCShareableContent, *mut NSError)> = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        // SAFETY: ScreenCaptureKit passes valid objects or null; retain keeps the content.
        let answer = match unsafe { Retained::retain(content) } {
            Some(content) => Ok(content),
            None => Err(unsafe { error.as_ref() }.map_or_else(|| "no shareable content".into(), |e| e.localizedDescription().to_string())),
        };
        let _ = tx.try_send(Answer(answer));
    });
    // SAFETY: the handler only sends its answer.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
    let answer = rx.recv_timeout(WAIT).map_err(|_| "ScreenCaptureKit did not list the screens".to_string())?;
    answer.0.map_err(|e| format!("{e}; is Unisic allowed under System Settings > Privacy & Security > Screen Recording?"))
}

fn display(content: &SCShareableContent, id: &str) -> Result<Retained<SCDisplay>, String> {
    // SAFETY: reads of the content's lists.
    let displays = unsafe { content.displays() };
    displays.iter().find(|d| unsafe { d.displayID() }.to_string() == id).or_else(|| displays.iter().next()).ok_or_else(|| "ScreenCaptureKit lists no screen".into())
}

/// The display with every window of Unisic's left out.
fn display_filter(content: &SCShareableContent, display: &SCDisplay) -> Retained<SCContentFilter> {
    let own = std::process::id() as i32;
    // SAFETY: reads of the content's lists; the filter copies the arrays it is given.
    unsafe {
        let ours: Vec<Retained<SCRunningApplication>> = content.applications().iter().filter(|a| a.processID() == own).collect();
        SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(SCContentFilter::alloc(), display, &NSArray::from_retained_slice(&ours), &NSArray::new())
    }
}

fn config(width: usize, height: usize, cursor: bool, fps: u32) -> Retained<SCStreamConfiguration> {
    // SAFETY: setters of a new configuration.
    unsafe {
        let config = SCStreamConfiguration::new();
        config.setWidth(width.max(2));
        config.setHeight(height.max(2));
        config.setShowsCursor(cursor);
        config.setPixelFormat(kCVPixelFormatType_32BGRA);
        config.setMinimumFrameInterval(CMTime::new(1, fps.max(1) as i32));
        // Frames ScreenCaptureKit may have out at once; each is copied as it comes.
        config.setQueueDepth(5);
        config
    }
}

pub struct Sck {
    stream: Stream,
    latest: Arc<Mutex<Latest>>,
    seen: u64,
}

impl Sck {
    pub fn open(target: &Target, cursor: bool, fps: u32, limits: crate::shrink::Limits) -> Result<Self, String> {
        unisic_capture::screen_access()?;
        let content = content()?;
        // A window by itself, whatever covers it or wherever it goes; its frame sizes it.
        let window = |of: &[u32], at: Option<[i32; 4]>| -> Result<_, String> {
            let (filter, frame) = window_filter(&content, of, at)?;
            Ok((filter, area(frame, false)?))
        };
        let (filter, (_, monitor, rect, scale)) = match target {
            Target::Area { rect, .. } => {
                let area = area(*rect, true)?;
                let screen = display(&content, &area.0)?;
                (display_filter(&content, &screen), area)
            }
            Target::Window { of, at, .. } => window(of, *at)?,
            Target::Picked => window(&[], Some(unisic_capture::active_window(false).ok_or("no active window")?))?,
        };
        let px = |v: i32| ((v as f64) * scale).round().max(2.) as u32;
        let (width, height) = (px(rect[2]), px(rect[3]));
        let small = crate::shrink::fit(width, height, limits);
        let (width, height) = small.unwrap_or((width, height));
        let config = config(width as usize, height as usize, cursor, fps);
        if let Target::Area { .. } = target {
            let points = CGRect::new(CGPoint::new(f64::from(rect[0] - monitor[0]), f64::from(rect[1] - monitor[1])), CGSize::new(f64::from(rect[2]), f64::from(rect[3])));
            // SAFETY: a setter of the new configuration.
            unsafe { config.setSourceRect(points) };
            if small.is_some() {
                // SAFETY: as above.
                unsafe { config.setScalesToFit(true) };
            }
        } else {
            // A window resized keeps the recording's size: its picture is fitted in.
            // SAFETY: a setter of the new configuration.
            unsafe { config.setScalesToFit(true) };
        }
        let latest = Arc::new(Mutex::new(Latest::default()));
        let stream = Stream::start(&filter, &config, Some(latest.clone()), None)?;
        Ok(Sck { stream, latest, seen: 0 })
    }
}

/// The window to follow and its frame: the biggest of the processes `of`, else the one
/// at `at`.
fn window_filter(content: &SCShareableContent, of: &[u32], at: Option<[i32; 4]>) -> Result<(Retained<SCContentFilter>, [i32; 4]), String> {
    let own = std::process::id() as i32;
    // SAFETY: reads of the content's lists.
    let windows: Vec<Retained<SCWindow>> = unsafe { content.windows() }.iter().filter(|w| unsafe { w.windowLayer() == 0 && w.isOnScreen() }).collect();
    let pid = |w: &SCWindow| unsafe { w.owningApplication() }.map(|a| unsafe { a.processID() });
    let frame = |w: &SCWindow| {
        let f = unsafe { w.frame() };
        [f.origin.x, f.origin.y, f.size.width, f.size.height].map(|v| v.round() as i32)
    };
    let window = if of.is_empty() {
        windows.into_iter().find(|w| pid(w) != Some(own) && Some(frame(w)) == at)
    } else {
        windows.into_iter().filter(|w| pid(w).is_some_and(|p| of.contains(&(p as u32)))).max_by_key(|w| i64::from(frame(w)[2]) * i64::from(frame(w)[3]))
    };
    let window = window.ok_or("ScreenCaptureKit lists no such window")?;
    // SAFETY: a window of the content just listed.
    Ok((unsafe { SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window) }, frame(&window)))
}

impl FrameSource for Sck {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        let mut latest = self.latest.lock().unwrap();
        if latest.seq == self.seen {
            drop(latest);
            return self.stream.stopped().map_or(Ok(false), Err);
        }
        self.seen = latest.seq;
        (frame.width, frame.height, frame.format) = (latest.width, latest.height, PixelFormat::Bgra);
        // The frame's old buffer goes back to be filled next: no allocation per frame.
        std::mem::swap(&mut frame.data, &mut latest.data);
        Ok(true)
    }

    fn name(&self) -> &'static str {
        "ScreenCaptureKit"
    }

    fn hides_own_windows(&self) -> bool {
        true
    }
}

/// The system sound while it lives, into an application slot's buffer.
pub(crate) struct SystemSound(#[allow(dead_code)] Stream);

impl SystemSound {
    pub fn start(into: Arc<Mutex<app_tracks::Buf>>) -> Result<Self, String> {
        let content = content()?;
        let screen = display(&content, "")?;
        let filter = display_filter(&content, &screen);
        // The picture is required; the smallest and slowest there is.
        let config = config(2, 2, false, 1);
        // SAFETY: setters of the new configuration.
        unsafe {
            config.setCapturesAudio(true);
            config.setSampleRate(48_000);
            config.setChannelCount(2);
            config.setExcludesCurrentProcessAudio(true);
        }
        Stream::start(&filter, &config, Some(Arc::default()), Some(into)).map(SystemSound)
    }
}

/// The id, rect and scale of the display holding most of `rect`, and the rect recorded:
/// the part on that display when `crop`, else all of it (a window is captured by itself).
fn area(rect: [i32; 4], crop: bool) -> Result<(String, [i32; 4], [i32; 4], f64), String> {
    let layout = unisic_capture::screen_layout();
    let rects: Vec<[i32; 4]> = layout.iter().map(|(_, r, _)| *r).collect();
    let (at, part) = unisic_capture::window_crop(rect, &rects).ok_or("the area is on no screen")?;
    Ok((layout[at].0.clone(), rects[at], if crop { part } else { rect }, f64::from(layout[at].2)))
}

/// The trim preview's sound: interleaved f32 stereo written into an audio queue.
pub struct Speaker {
    queue: AudioQueueRef,
    /// Buffers the queue has played, handed back by its callback.
    free: mpsc::Receiver<AudioQueueBufferRef>,
    /// The one being filled: only full ones are queued, as few are all the latency there is.
    filling: Option<AudioQueueBufferRef>,
    /// What the callback writes to: it outlives the queue, disposed of in `drop`.
    _played: Box<mpsc::SyncSender<AudioQueueBufferRef>>,
}

type AudioQueueRef = *mut c_void;
type AudioQueueBufferRef = *mut AudioQueueBuffer;

/// The head of AudioToolbox's struct; what follows is only for packets of varying size.
#[repr(C)]
struct AudioQueueBuffer {
    capacity: u32,
    data: *mut c_void,
    size: u32,
}

#[repr(C)]
struct AudioStreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewOutput(
        format: *const AudioStreamBasicDescription,
        callback: unsafe extern "C" fn(*mut c_void, AudioQueueRef, AudioQueueBufferRef),
        user: *mut c_void,
        run_loop: *const c_void,
        mode: *const c_void,
        flags: u32,
        queue: *mut AudioQueueRef,
    ) -> i32;
    fn AudioQueueAllocateBuffer(queue: AudioQueueRef, bytes: u32, buffer: *mut AudioQueueBufferRef) -> i32;
    fn AudioQueueEnqueueBuffer(queue: AudioQueueRef, buffer: AudioQueueBufferRef, packets: u32, descriptions: *const c_void) -> i32;
    fn AudioQueueStart(queue: AudioQueueRef, at: *const c_void) -> i32;
    fn AudioQueueDispose(queue: AudioQueueRef, now: u8) -> i32;
}

/// On the queue's own thread: there is room for every buffer, so it never waits.
unsafe extern "C" fn played(user: *mut c_void, _: AudioQueueRef, buffer: AudioQueueBufferRef) {
    // SAFETY: `user` is the boxed sender, freed only once the queue is disposed of.
    let _ = unsafe { &*user.cast::<mpsc::SyncSender<AudioQueueBufferRef>>() }.try_send(buffer);
}

impl Speaker {
    const BUFFERS: usize = 5;

    /// `latency` seconds of silence are queued first, so what is written is heard that
    /// long after, from the first sample on.
    pub fn open(rate: usize, latency: f64) -> Option<Self> {
        const FRAME: u32 = 8;
        let format = AudioStreamBasicDescription {
            sample_rate: rate as f64,
            format_id: u32::from_be_bytes(*b"lpcm"),
            // kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked
            format_flags: 1 | 8,
            bytes_per_packet: FRAME,
            frames_per_packet: 1,
            bytes_per_frame: FRAME,
            channels_per_frame: 2,
            bits_per_channel: 32,
            reserved: 0,
        };
        let (tx, free) = mpsc::sync_channel(Self::BUFFERS);
        let tx = Box::new(tx);
        let mut queue = std::ptr::null_mut();
        // SAFETY: plain pointers to values that live through the call; without a run loop
        // the callback runs on the queue's own thread.
        let made = unsafe { AudioQueueNewOutput(&format, played, (&raw const *tx).cast_mut().cast(), std::ptr::null(), std::ptr::null(), 0, &mut queue) };
        if made != 0 {
            return None;
        }
        let speaker = Self { queue, free, filling: None, _played: tx };
        let bytes = (rate as f64 * latency / Self::BUFFERS as f64) as u32 * FRAME;
        for _ in 0..Self::BUFFERS {
            let mut buffer = std::ptr::null_mut();
            // SAFETY: the queue is alive and owns the buffer, `bytes` long.
            unsafe {
                if AudioQueueAllocateBuffer(queue, bytes, &mut buffer) != 0 {
                    return None;
                }
                (*buffer).data.write_bytes(0, bytes as usize);
                (*buffer).size = bytes;
                if AudioQueueEnqueueBuffer(queue, buffer, 0, std::ptr::null()) != 0 {
                    return None;
                }
            }
        }
        // SAFETY: a null time starts it now.
        (unsafe { AudioQueueStart(queue, std::ptr::null()) } == 0).then_some(speaker)
    }

    /// Waits for room; false once the queue takes no more sound.
    pub fn write(&mut self, mut pcm: &[u8]) -> bool {
        while !pcm.is_empty() {
            let buffer = match self.filling.take() {
                Some(buffer) => buffer,
                None => {
                    let Ok(buffer) = self.free.recv_timeout(Duration::from_secs(1)) else { return false };
                    // SAFETY: a buffer handed back is ours until it is queued again.
                    unsafe { (*buffer).size = 0 };
                    buffer
                }
            };
            // SAFETY: as above, and `part` fits what is left of it.
            unsafe {
                let (filled, room) = ((*buffer).size, (*buffer).capacity - (*buffer).size);
                let (part, rest) = pcm.split_at(pcm.len().min(room as usize));
                (*buffer).data.cast::<u8>().add(filled as usize).copy_from_nonoverlapping(part.as_ptr(), part.len());
                (*buffer).size += part.len() as u32;
                pcm = rest;
                if (*buffer).size < (*buffer).capacity {
                    self.filling = Some(buffer);
                } else if AudioQueueEnqueueBuffer(self.queue, buffer, 0, std::ptr::null()) != 0 {
                    return false;
                }
            }
        }
        true
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        // SAFETY: stops at once and frees the buffers; the callback does not run after it.
        unsafe { AudioQueueDispose(self.queue, 1) };
    }
}

#[cfg(test)]
mod speaker_tests {
    use super::*;

    // Needs a sound device: `cargo test -p unisic-record --lib speaker -- --ignored`.
    #[test]
    #[ignore = "plays on the default output"]
    fn the_speaker_takes_sound_at_the_pace_it_plays() {
        let mut speaker = Speaker::open(48_000, 0.1).expect("a speaker");
        let start = std::time::Instant::now();
        // Half a second of a quiet tone, in the preview's chunks.
        let tone: Vec<u8> = (0..24_000).flat_map(|i| [(i as f32 * 0.0576).sin() * 0.05; 2]).flat_map(f32::to_le_bytes).collect();
        assert!(tone.chunks(1024 * 8).all(|part| speaker.write(part)));
        let took = start.elapsed().as_secs_f64();
        assert!((0.3..0.8).contains(&took), "half a second of sound took {took} s");
    }
}
