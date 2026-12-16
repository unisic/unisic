// A PipeWire video stream as a frame source, after unisic-kit/src/record/PipeWireGrabber.cpp.
// PipeWire's loop runs on a thread of its own and keeps only the newest frame; the
// sampler copies it out when its tick comes.

use crate::{
    overlay::{PointerSample, Sprite, now_ns},
    source::{Frame, FrameSource, PixelFormat},
};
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
    pointer: Vec<PointerSample>,
    /// Where the pointer was last seen, for the samples that only say it is gone.
    pointer_at: [f64; 2],
}

/// Undrained pointer samples kept at most: about an hour of one a frame at 60 fps.
const MAX_POINTER: usize = 200_000;

pub struct Stream {
    latest: Arc<Mutex<Latest>>,
    quit: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    taken: u64,
    /// What keeps the node alive (the compositor connection, the portal session).
    _session: Box<dyn Send>,
    /// Set by the opener of a KWin screencast: see FrameSource::hides_own_windows.
    pub(crate) hides_own_windows: bool,
}

impl Stream {
    /// Connects to `node`; over `remote` when the portal handed out its own PipeWire
    /// connection, else over the session's. `fps` is the most the source needs to send.
    /// With `pointer` the stream is asked for the pointer's place and picture beside the frames.
    pub fn open(node: u32, remote: Option<OwnedFd>, fps: u32, pointer: bool, session: Box<dyn Send>) -> Self {
        let latest = Arc::new(Mutex::new(Latest::default()));
        let quit = Arc::new(AtomicBool::new(false));
        let (theirs, their_quit) = (latest.clone(), quit.clone());
        let thread = thread::spawn(move || {
            if let Err(e) = run(node, remote, fps, pointer, &theirs, &their_quit) {
                theirs.lock().unwrap().error = Some(e);
            }
        });
        Self { latest, quit, thread: Some(thread), taken: 0, _session: session, hides_own_windows: false }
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

    fn hides_own_windows(&self) -> bool {
        self.hides_own_windows
    }

    fn pointer(&mut self) -> Vec<PointerSample> {
        std::mem::take(&mut self.latest.lock().unwrap().pointer)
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

/// A pointer bitmap as premultiplied RGBA. Wayland buffers and the cursor themes store
/// premultiplied alpha and the compositor passes it on, so only the byte order changes.
fn sprite_of(bitmap: &spa::buffer::meta::MetaBitmap) -> Option<Sprite> {
    let (w, h, stride) = (bitmap.size().width as usize, bitmap.size().height as usize, bitmap.stride() as usize);
    let format = format_of(bitmap.format())?;
    if !(1..=512).contains(&w) || !(1..=512).contains(&h) || bitmap.stride() < 0 || stride < w * 4 {
        return None;
    }
    let bytes = bitmap.bitmap_data()?;
    let mut data = Vec::with_capacity(w * h * 4);
    for row in bytes.chunks(stride).take(h) {
        for px in row.get(..w * 4)?.chunks_exact(4) {
            data.extend_from_slice(&match format {
                PixelFormat::Rgba => [px[0], px[1], px[2], px[3]],
                PixelFormat::Rgbx => [px[0], px[1], px[2], 255],
                PixelFormat::Bgra => [px[2], px[1], px[0], px[3]],
                PixelFormat::Bgrx => [px[2], px[1], px[0], 255],
            });
        }
    }
    (data.len() == w * h * 4).then_some(Sprite { width: w as u32, height: h as u32, data })
}

/// One ParamMeta object: "attach metadata `kind` of this size to every buffer".
fn meta_param(kind: u32, size: pod::Value) -> Result<Vec<u8>, String> {
    let property = |key, value| pod::Property { key, flags: pod::PropertyFlags::empty(), value };
    let object = pod::Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: spa::param::ParamType::Meta.as_raw(),
        properties: vec![property(spa::sys::SPA_PARAM_META_type, pod::Value::Id(spa::utils::Id(kind))), property(spa::sys::SPA_PARAM_META_size, size)],
    };
    Ok(pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &pod::Value::Object(object)).map_err(|e| format!("PipeWire: meta pod: {e:?}"))?.0.into_inner())
}

fn run(node: u32, remote: Option<OwnedFd>, fps: u32, pointer: bool, latest: &Arc<Mutex<Latest>>, quit: &AtomicBool) -> Result<(), String> {
    pw::init();
    let failed = |what: &'static str| move |e: pw::Error| {
        eprintln!("unisic-record: PipeWire: {what}: {e}");
        unisic_i18n::tr("Failed to connect to the PipeWire stream").to_string()
    };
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
        .param_changed(move |stream, info, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            let _ = info.parse(param);
            if !pointer {
                return;
            }
            // With the format is where the metadata wanted on every buffer is named. Room
            // for a 64x64 pointer by default, up to 512x512 for big cursor themes.
            let (cursor, bitmap) = (size_of::<spa::sys::spa_meta_cursor>() as i32, size_of::<spa::sys::spa_meta_bitmap>() as i32);
            let room = |side: i32| cursor + bitmap + side * side * 4;
            let range = pod::ChoiceValue::Int(spa::utils::Choice(spa::utils::ChoiceFlags::empty(), spa::utils::ChoiceEnum::Range { default: room(64), min: cursor, max: room(512) }));
            let header = meta_param(spa::sys::SPA_META_Header, pod::Value::Int(size_of::<spa::sys::spa_meta_header>() as i32));
            let cursor = meta_param(spa::sys::SPA_META_Cursor, pod::Value::Choice(range));
            if let (Ok(header), Ok(cursor)) = (header, cursor)
                && let (Some(header), Some(cursor)) = (Pod::from_bytes(&header), Pod::from_bytes(&cursor))
            {
                let _ = stream.update_params(&mut [header, cursor]);
            }
        })
        .process(move |stream, info| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            // Before the frame is looked at: a bad frame can still carry a good pointer.
            if pointer && let Some(cursor) = buffer.find_meta::<spa::buffer::meta::MetaCursor>() {
                let t_ns = buffer.find_meta::<spa::buffer::meta::MetaHeader>().map(|h| h.as_raw().pts).filter(|pts| *pts != 0).unwrap_or_else(now_ns);
                let at = cursor.position();
                // Id 0 is "no pointer data"; some compositors park a hidden pointer far off instead.
                let visible = cursor.id() != 0 && (-16384..=16384).contains(&at.x) && (-16384..=16384).contains(&at.y);
                // A bitmap comes whenever the look changes, also under an id seen before: KWin keeps one id.
                let bitmap = if cursor.id() != 0 && cursor.bitmap_offset() != 0 { cursor.bitmap().and_then(sprite_of) } else { None };
                let hot = cursor.hotspot();
                let mut latest = on_frame.lock().unwrap();
                if visible {
                    latest.pointer_at = [at.x as f64, at.y as f64];
                }
                if latest.pointer.len() >= MAX_POINTER {
                    latest.pointer.drain(..MAX_POINTER / 4);
                }
                let [x, y] = latest.pointer_at;
                latest.pointer.push(PointerSample { t_ns, x, y, visible, shape: cursor.id(), bitmap: bitmap.map(|b| (b, [hot.x, hot.y])) });
            }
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
