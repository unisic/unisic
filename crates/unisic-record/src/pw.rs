// A PipeWire video stream as a frame source, after unisic-kit/src/record/PipeWireGrabber.cpp.
// PipeWire's loop runs on a thread of its own and keeps only the newest frame; the
// sampler copies it out when its tick comes.

use crate::source::{Frame, FrameSource, PixelFormat};
use pipewire as pw;
use pw::spa::{
    self,
    param::video::{VideoFormat, VideoInfoRaw},
    pod::{self, Pod},
    utils::{Fraction, Rectangle, SpaTypes},
};
use std::{
    os::fd::OwnedFd,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

#[derive(Default)]
struct Latest {
    frame: Frame,
    /// Counts the frames PipeWire delivered; the sampler compares it with the one it took.
    seq: u64,
    error: Option<String>,
}

pub struct Stream {
    latest: Arc<Mutex<Latest>>,
    quit: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    taken: u64,
    /// What keeps the node alive (the compositor connection, the portal session).
    _session: Box<dyn Send>,
}

impl Stream {
    /// Connects to `node`; over `remote` when the portal handed out its own PipeWire
    /// connection, else over the session's. `fps` is the most the source needs to send.
    pub fn open(node: u32, remote: Option<OwnedFd>, fps: u32, session: Box<dyn Send>) -> Self {
        let latest = Arc::new(Mutex::new(Latest::default()));
        let quit = Arc::new(AtomicBool::new(false));
        let (theirs, their_quit) = (latest.clone(), quit.clone());
        let thread = thread::spawn(move || {
            if let Err(e) = run(node, remote, fps, &theirs, &their_quit) {
                theirs.lock().unwrap().error = Some(e);
            }
        });
        Self { latest, quit, thread: Some(thread), taken: 0, _session: session }
    }

    /// Frames PipeWire delivered so far, for the rate measurement.
    pub fn delivered(&self) -> u64 {
        self.latest.lock().unwrap().seq
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.quit.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl FrameSource for Stream {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        let latest = self.latest.lock().unwrap();
        if let Some(e) = &latest.error {
            return Err(e.clone());
        }
        if latest.seq == self.taken {
            return Ok(false);
        }
        self.taken = latest.seq;
        (frame.width, frame.height, frame.format) = (latest.frame.width, latest.frame.height, latest.frame.format);
        frame.data.clear();
        frame.data.extend_from_slice(&latest.frame.data);
        Ok(true)
    }

    fn name(&self) -> &'static str {
        "PipeWire stream"
    }
}

fn format_of(format: VideoFormat) -> Option<PixelFormat> {
    Some(match format {
        VideoFormat::BGRx => PixelFormat::Bgrx,
        VideoFormat::BGRA => PixelFormat::Bgra,
        VideoFormat::RGBx => PixelFormat::Rgbx,
        VideoFormat::RGBA => PixelFormat::Rgba,
        _ => return None,
    })
}

fn run(node: u32, remote: Option<OwnedFd>, fps: u32, latest: &Arc<Mutex<Latest>>, quit: &AtomicBool) -> Result<(), String> {
    pw::init();
    let failed = |what: &'static str| move |e: pw::Error| format!("PipeWire: {what}: {e}");
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(failed("no loop"))?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(failed("no context"))?;
    let core = match remote {
        Some(fd) => context.connect_fd_rc(fd, None),
        None => context.connect_rc(None),
    }
    .map_err(failed("cannot connect"))?;
    let stream = pw::stream::StreamBox::new(
        &core,
        "unisic-record",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )
    .map_err(failed("no stream"))?;

    let (on_state, on_frame) = (latest.clone(), latest.clone());
    let _listener = stream
        .add_local_listener_with_user_data(VideoInfoRaw::default())
        .state_changed(move |_, _, _, new| {
            let mut latest = on_state.lock().unwrap();
            match new {
                pw::stream::StreamState::Error(e) => latest.error = Some(format!("PipeWire stream: {e}")),
                // After frames this is the source going away (a closed window, an ended session).
                pw::stream::StreamState::Unconnected if latest.seq > 0 => latest.error = Some("the stream ended".into()),
                _ => {}
            }
        })
        .param_changed(|_, info, id, param| {
            let Some(param) = param else { return };
            if id == spa::param::ParamType::Format.as_raw() {
                let _ = info.parse(param);
            }
        })
        .process(move |stream, info| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let (width, height) = (info.size().width as usize, info.size().height as usize);
            let (Some(format), Some(data)) = (format_of(info.format()), buffer.datas_mut().first_mut()) else { return };
            let row = width * 4;
            let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
            let stride = if data.chunk().stride() > 0 { data.chunk().stride() as usize } else { row };
            let corrupted = data.chunk().flags().contains(spa::buffer::ChunkFlags::CORRUPTED);
            let Some(bytes) = data.data() else { return };
            // The chunk describes memory another process filled: every bound is checked before a row is read.
            let needed = height.saturating_sub(1) * stride + row;
            if corrupted || row == 0 || height == 0 || stride < row || needed > size || offset + needed > bytes.len() {
                return;
            }
            let mut latest = on_frame.lock().unwrap();
            let frame = &mut latest.frame;
            (frame.width, frame.height, frame.format) = (width as u32, height as u32, format);
            frame.data.clear();
            for y in 0..height {
                let at = offset + y * stride;
                frame.data.extend_from_slice(&bytes[at..at + row]);
            }
            latest.seq += 1;
        })
        .register()
        .map_err(failed("no listener"))?;

    // Only packed 4-byte formats, so the frame goes to ffmpeg as it comes. No modifier
    // property: that asks for memory the loop can map, not a dmabuf.
    let object = pod::object!(
        SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        pod::property!(spa::param::format::FormatProperties::MediaType, Id, spa::param::format::MediaType::Video),
        pod::property!(spa::param::format::FormatProperties::MediaSubtype, Id, spa::param::format::MediaSubtype::Raw),
        pod::property!(
            spa::param::format::FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA,
        ),
        pod::property!(
            spa::param::format::FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle { width: 1920, height: 1080 },
            Rectangle { width: 1, height: 1 },
            Rectangle { width: 16384, height: 16384 }
        ),
        pod::property!(
            spa::param::format::FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            Fraction { num: fps, denom: 1 },
            Fraction { num: 0, denom: 1 },
            Fraction { num: fps, denom: 1 }
        ),
    );
    let bytes = pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &pod::Value::Object(object))
        .map_err(|e| format!("PipeWire: format: {e:?}"))?
        .0
        .into_inner();
    let mut params = [Pod::from_bytes(&bytes).ok_or("PipeWire: format pod")?];
    stream
        .connect(spa::utils::Direction::Input, Some(node), pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS, &mut params)
        .map_err(failed("cannot connect the stream"))?;

    while !quit.load(Relaxed) && latest.lock().unwrap().error.is_none() {
        mainloop.loop_().iterate(pw::loop_::Timeout::Finite(Duration::from_millis(50)));
    }
    Ok(())
}
