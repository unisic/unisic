// A PipeWire video stream as a frame source, after unisic-kit/src/record/PipeWireGrabber.cpp.
// PipeWire's loop runs on a thread of its own and keeps only the newest frame; the
// sampler copies it out when its tick comes.

use crate::{
    gpu_read::{GpuReader, Plane},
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
    os::fd::{OwnedFd, RawFd},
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
        let mut latest = self.latest.lock().unwrap();
        if let Some(e) = &latest.error {
            return Err(e.clone());
        }
        if latest.seq == self.taken {
            return Ok(false);
        }
        self.taken = latest.seq;
        (frame.width, frame.height, frame.format) = (latest.frame.width, latest.frame.height, latest.frame.format);
        // The frame's old buffer goes back to be filled next: no second copy of the picture.
        std::mem::swap(&mut frame.data, &mut latest.frame.data);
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

/// One format offer. Only packed 4-byte formats, so the frame goes to ffmpeg as it comes.
/// Without `modifiers` it asks for memory the loop can map; with them for a dmabuf in one of
/// these layouts. The producer picks the one it can draw into (DONT_FIXATE), except that a
/// single one is fixed: it then allocates without a second round.
fn offer(fps: u32, modifiers: &[u64]) -> Result<Vec<u8>, String> {
    let mut object = pod::object!(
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
    let modifiers: Vec<i64> = modifiers.iter().map(|m| *m as i64).collect();
    let modifier = match modifiers[..] {
        [] => None,
        [one] => Some((pod::PropertyFlags::MANDATORY, pod::Value::Long(one))),
        [default, ..] => Some((
            pod::PropertyFlags::MANDATORY | pod::PropertyFlags::DONT_FIXATE,
            pod::Value::Choice(pod::ChoiceValue::Long(spa::utils::Choice(spa::utils::ChoiceFlags::empty(), spa::utils::ChoiceEnum::Enum { default, alternatives: modifiers }))),
        )),
    };
    if let Some((flags, value)) = modifier {
        object.properties.push(pod::Property { key: spa::param::format::FormatProperties::VideoModifier.as_raw(), flags, value });
    }
    Ok(pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &pod::Value::Object(object)).map_err(|e| format!("PipeWire: format: {e:?}"))?.0.into_inner())
}

const DRM_FORMAT_MOD_LINEAR: u64 = 0;
// linux/dma-buf.h: _IOW('b', 0, struct dma_buf_sync), one u64 of flags.
// ponytail: the number of the generic ioctl layout (x86, ARM, RISC-V); PowerPC and MIPS encode the direction differently.
const DMA_BUF_IOCTL_SYNC: u64 = 0x4008_6200;
const DMA_BUF_SYNC_READ: u64 = 1;
const DMA_BUF_SYNC_END: u64 = 4;

/// A dmabuf mapped for one read. PipeWire maps only what the producer marked mappable,
/// and a compositor that renders straight into the buffer does not mark it.
struct Mapped {
    at: *mut libc::c_void,
    len: usize,
    fd: RawFd,
}

impl Mapped {
    fn new(fd: RawFd) -> Option<Self> {
        // SAFETY: syscalls on a descriptor the dequeued buffer keeps open; each result is checked.
        unsafe {
            // A dmabuf says its size only this way; the producer's size fields mean nothing.
            let len = libc::lseek(fd, 0, libc::SEEK_END);
            libc::lseek(fd, 0, libc::SEEK_SET);
            if len <= 0 {
                return None;
            }
            let at = libc::mmap(std::ptr::null_mut(), len as usize, libc::PROT_READ, libc::MAP_SHARED, fd, 0);
            if at == libc::MAP_FAILED {
                return None;
            }
            // Waits for the rendering into it. A refusal leaves a frame that may be a moment old.
            libc::ioctl(fd, DMA_BUF_IOCTL_SYNC as _, &DMA_BUF_SYNC_READ);
            Some(Self { at, len: len as usize, fd })
        }
    }
}

impl std::ops::Deref for Mapped {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: `at` is a live read mapping of `len` bytes until drop.
        unsafe { std::slice::from_raw_parts(self.at.cast(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the mapping and the descriptor are the ones `new` took.
        unsafe {
            libc::ioctl(self.fd, DMA_BUF_IOCTL_SYNC as _, &(DMA_BUF_SYNC_READ | DMA_BUF_SYNC_END));
            libc::munmap(self.at, self.len);
        }
    }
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

    // Mapped memory comes first and is what most compositors hand out. The dmabuf offer is for
    // the ones that have nothing else (niri up to 26.04): any layout the GPU can read back,
    // or without a GPU to ask only the linear one, which can be mapped. The driver takes up
    // to a second to load, so only niri's recordings pay for it.
    let gpu = std::env::var_os("NIRI_SOCKET").and_then(|_| GpuReader::new());
    let mut layouts = gpu.as_ref().map(GpuReader::modifiers).unwrap_or_default();
    if !layouts.contains(&DRM_FORMAT_MOD_LINEAR) {
        layouts.push(DRM_FORMAT_MOD_LINEAR);
    }
    let (mapped, dmabuf) = (offer(fps, &[])?, offer(fps, &layouts)?);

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
            let Some(format) = format_of(info.format()) else { return };
            let datas = buffer.datas_mut();
            if let Some(gpu) = &gpu
                && matches!(format, PixelFormat::Bgrx | PixelFormat::Bgra)
                && datas.first().is_some_and(|d| d.type_() == spa::buffer::DataType::DmaBuf && !d.chunk().flags().contains(spa::buffer::ChunkFlags::CORRUPTED))
            {
                let planes: Vec<Plane> = datas.iter().map(|d| Plane { fd: d.fd(), offset: d.chunk().offset(), stride: d.chunk().stride().max(0) as u32 }).collect();
                let mut latest = on_frame.lock().unwrap();
                if gpu.read(&planes, width as u32, height as u32, info.modifier(), format == PixelFormat::Bgra, &mut latest.frame.data) {
                    (latest.frame.width, latest.frame.height, latest.frame.format) = (width as u32, height as u32, format);
                    latest.seq += 1;
                    return;
                }
            }
            // Only linear rows can be read from a mapping.
            let Some(data) = datas.first_mut() else { return };
            if data.type_() == spa::buffer::DataType::DmaBuf && info.modifier() != DRM_FORMAT_MOD_LINEAR {
                return;
            }
            let row = width * 4;
            let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
            let stride = if data.chunk().stride() > 0 { data.chunk().stride() as usize } else { row };
            let corrupted = data.chunk().flags().contains(spa::buffer::ChunkFlags::CORRUPTED);
            let dmabuf = data.type_() == spa::buffer::DataType::DmaBuf;
            let mapped;
            let bytes: &[u8] = if dmabuf {
                let Some(map) = Mapped::new(data.fd()) else { return };
                mapped = map;
                &mapped
            } else {
                let Some(bytes) = data.data() else { return };
                bytes
            };
            // The chunk describes memory another process filled: every bound is checked before a row is read.
            // A dmabuf's chunk carries no size; its length came from the file itself.
            let needed = height.saturating_sub(1) * stride + row;
            if corrupted || row == 0 || height == 0 || stride < row || (!dmabuf && needed > size) || offset + needed > bytes.len() {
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

    let mut params = [Pod::from_bytes(&mapped).ok_or("PipeWire: format pod")?, Pod::from_bytes(&dmabuf).ok_or("PipeWire: format pod")?];
    stream
        .connect(spa::utils::Direction::Input, Some(node), pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS, &mut params)
        .map_err(failed("cannot connect the stream"))?;

    while !quit.load(Relaxed) && latest.lock().unwrap().error.is_none() {
        mainloop.loop_().iterate(pw::loop_::Timeout::Finite(Duration::from_millis(50)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu_read::MOD_INVALID;
    use std::os::fd::{AsRawFd, FromRawFd};

    /// The dmabuf offer differs from the mapped one only by the layouts, which the producer must honor.
    #[test]
    fn the_dmabuf_offer_names_mandatory_layouts() {
        let props = |modifiers: &[u64]| {
            let bytes = offer(30, modifiers).unwrap();
            let (_, pod::Value::Object(object)) = pod::deserialize::PodDeserializer::deserialize_any_from(&bytes).unwrap() else { panic!("not an object") };
            object.properties
        };
        let modifier = spa::param::format::FormatProperties::VideoModifier.as_raw();
        let found = |modifiers: &[u64]| props(modifiers).into_iter().find(|p| p.key == modifier).map(|p| (p.flags, p.value));
        assert_eq!(found(&[]), None);
        assert_eq!(found(&[0]), Some((pod::PropertyFlags::MANDATORY, pod::Value::Long(0))));
        let (flags, value) = found(&[7, MOD_INVALID, 0]).unwrap();
        assert_eq!(flags, pod::PropertyFlags::MANDATORY | pod::PropertyFlags::DONT_FIXATE);
        let pod::Value::Choice(pod::ChoiceValue::Long(choice)) = value else { panic!("not a choice") };
        assert_eq!(choice.1, spa::utils::ChoiceEnum::Enum { default: 7, alternatives: vec![7, MOD_INVALID as i64, 0] });
        assert_eq!(props(&[7, 0]).len(), props(&[]).len() + 1);
    }

    /// A real dmabuf (memory handed to the udmabuf driver) reads back through the mapping.
    /// Skipped where the device is missing or closed to the user.
    #[test]
    fn a_dmabuf_is_mapped_at_its_own_length_and_read() {
        #[repr(C)]
        struct Create {
            memfd: u32,
            flags: u32,
            offset: u64,
            size: u64,
        }
        // linux/udmabuf.h: _IOW('u', 0x42, struct udmabuf_create).
        const UDMABUF_CREATE: u64 = 0x4018_7542;
        let Ok(device) = std::fs::File::open("/dev/udmabuf") else { return };
        let len = 2 * 4096;
        // SAFETY: plain syscalls; every descriptor ends in an owner that closes it.
        let (memory, dmabuf) = unsafe {
            let memory = OwnedFd::from_raw_fd(libc::memfd_create(c"unisic-test".as_ptr(), libc::MFD_ALLOW_SEALING));
            assert_eq!(libc::ftruncate(memory.as_raw_fd(), len as i64), 0);
            assert_eq!(libc::fcntl(memory.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK), 0);
            let fd = libc::ioctl(device.as_raw_fd(), UDMABUF_CREATE as _, &Create { memfd: memory.as_raw_fd() as u32, flags: 0, offset: 0, size: len as u64 });
            assert!(fd >= 0, "udmabuf: {}", std::io::Error::last_os_error());
            (memory, OwnedFd::from_raw_fd(fd))
        };
        let pattern: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        std::os::unix::fs::FileExt::write_all_at(&std::fs::File::from(memory), &pattern, 0).unwrap();
        let mapped = Mapped::new(dmabuf.as_raw_fd()).expect("a mapping");
        assert_eq!(&*mapped, &pattern[..]);
        assert!(Mapped::new(device.as_raw_fd()).is_none(), "not a dmabuf: no length, no mapping");
    }
}
