// Native wlr-screencopy, the protocol grim speaks (wlroots compositors, niri, Hyprland),
// after unisic/src/capture/GrimScreenshot.cpp: one frame per output into a wl_shm buffer,
// then the outputs laid out where the compositor places them. The connection is ours
// alone; dropping it at the end frees every Wayland object made on it.

use crate::{Image, Target};
use image::imageops;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    fs::File,
    os::{fd::AsFd, unix::fs::FileExt},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    backend::WaylandError,
    delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::WlBuffer,
        wl_callback::{self, WlCallback},
        wl_output::{self, WlOutput},
        wl_registry::WlRegistry,
        wl_shm::{self, WlShm},
        wl_shm_pool::WlShmPool,
    },
};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1::ZxdgOutputManagerV1,
    zxdg_output_v1::{self, ZxdgOutputV1},
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

pub fn capture(target: &Target, cursor: bool) -> Result<Image, String> {
    let only = match target {
        Target::ActiveWindow => return Err("wlr-screencopy captures outputs, not windows".into()),
        Target::Screen(name) => Some(name.as_str()),
        Target::FullScreen | Target::ActiveScreen => None,
    };
    Ok(compose(capture_outputs(only, cursor)?.into_iter().map(|(_, image, rect)| (image, rect)).collect()))
}

/// Each output's name and logical [x, y, width, height], from any Wayland compositor.
pub fn outputs() -> Result<Vec<(String, [i32; 4])>, String> {
    let (_conn, _globals, _queue, state, _) = connect()?;
    Ok(state.outputs.iter().map(|o| (o.name.clone().unwrap_or_default(), o.rect())).collect())
}

/// `outputs`, each with its device pixels per logical pixel.
pub fn layout() -> Result<Vec<(String, [i32; 4], f32)>, String> {
    let (_conn, _globals, _queue, state, _) = connect()?;
    Ok(state.outputs.iter().map(|o| (o.name.clone().unwrap_or_default(), o.rect(), o.scale())).collect())
}

/// One picture per output, or of the one named, with its name and logical rect.
pub fn capture_outputs(only: Option<&str>, cursor: bool) -> Result<Vec<(String, Image, [i32; 4])>, String> {
    let (_conn, globals, mut queue, mut state, wl_outputs) = connect()?;
    let qh = queue.handle();
    let manager: ZwlrScreencopyManagerV1 =
        globals.bind(&qh, 1..=3, ()).map_err(|_| "the compositor has no zwlr_screencopy_manager_v1")?;
    let picked: Vec<usize> = match only {
        Some(name) => {
            let found = state.outputs.iter().position(|o| o.name.as_deref() == Some(name));
            let names: Vec<_> = state.outputs.iter().filter_map(|o| o.name.as_deref()).collect();
            vec![found.ok_or_else(|| format!("no output named {name}; there are {}", names.join(", ")))?]
        }
        None => (0..wl_outputs.len()).collect(),
    };
    if picked.is_empty() {
        return Err("the compositor lists no outputs".into());
    }
    for (n, &output) in picked.iter().enumerate() {
        manager.capture_output(cursor as i32, &wl_outputs[output], &qh, n);
        state.shots.push(Shot { output, ..Default::default() });
    }
    dispatch_until(&mut queue, &mut state, |s| s.shots.iter().all(|shot| shot.done.is_some()))?;

    let mut parts = Vec::new();
    for shot in &state.shots {
        let output = &state.outputs[shot.output];
        let name = output.name.clone().unwrap_or_default();
        let image = shot.image().map_err(|e| format!("{}: {e}", output.name.as_deref().unwrap_or("output")))?;
        parts.push((name, upright(image, shot.y_invert, output.transform), output.rect()));
    }
    Ok(parts)
}

type Connected = (Connection, GlobalList, EventQueue<State>, State, Vec<WlOutput>);

/// Our own connection with every output's name and layout read.
fn connect() -> Result<Connected, String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let shm = globals.bind(&qh, 1..=1, ()).map_err(|_| "the compositor has no wl_shm")?;
    let wl_outputs: Vec<WlOutput> = globals
        .contents()
        .clone_list()
        .into_iter()
        .filter(|g| g.interface == WlOutput::interface().name)
        .enumerate()
        .map(|(i, g)| globals.registry().bind(g.name, g.version.min(4), &qh, i))
        .collect();
    // Older compositors name outputs and place them in logical space only through xdg-output.
    if let Ok(xdg) = globals.bind::<ZxdgOutputManagerV1, _, _>(&qh, 2..=3, ()) {
        for (i, output) in wl_outputs.iter().enumerate() {
            xdg.get_xdg_output(output, &qh, i);
        }
    }
    let outputs = wl_outputs.iter().map(|_| Output { scale: 1, ..Default::default() }).collect();
    let mut state = State { shm, outputs, shots: Vec::new(), synced: false };
    conn.display().sync(&qh, ());
    dispatch_until(&mut queue, &mut state, |s| s.synced)?;
    Ok((conn, globals, queue, state, wl_outputs))
}

#[derive(Default)]
struct Output {
    name: Option<String>,
    transform: u32,
    scale: i32,
    position: (i32, i32),
    /// The current mode, in buffer pixels before the transform.
    mode: (i32, i32),
    logical_position: Option<(i32, i32)>,
    logical_size: Option<(i32, i32)>,
}

impl Output {
    /// Logical [x, y, width, height]; without xdg-output, the turned mode over the scale.
    fn rect(&self) -> [i32; 4] {
        let (x, y) = self.logical_position.unwrap_or(self.position);
        let (w, h) = self.logical_size.unwrap_or_else(|| {
            let (w, h) = if self.transform % 2 == 1 { (self.mode.1, self.mode.0) } else { self.mode };
            (w / self.scale.max(1), h / self.scale.max(1))
        });
        [x, y, w, h]
    }

    /// The turned mode over the logical width, in the 120ths fractional scaling counts in.
    fn scale(&self) -> f32 {
        let wide = if self.transform % 2 == 1 { self.mode.1 } else { self.mode.0 };
        (wide as f32 / self.rect()[2].max(1) as f32 * 120.).round() / 120.
    }
}

#[derive(Default)]
struct Shot {
    output: usize,
    /// The first offered shm buffer this can read: format, width, height, stride.
    buffer: Option<(wl_shm::Format, u32, u32, u32)>,
    /// An offered format this cannot read, for the error.
    other_format: Option<WEnum<wl_shm::Format>>,
    file: Option<File>,
    y_invert: bool,
    done: Option<Result<(), String>>,
}

impl Shot {
    fn image(&self) -> Result<Image, String> {
        if let Some(Err(why)) = &self.done {
            return Err(why.clone());
        }
        let (Some((format, width, height, stride)), Some(file)) = (self.buffer, &self.file) else {
            return Err("frame ready without a buffer".into());
        };
        let mut raw = vec![0; stride as usize * height as usize];
        file.read_exact_at(&mut raw, 0).map_err(|e| format!("reading the frame: {e}"))?;
        // An output has no transparency, and compositors often leave that byte at 0.
        crate::pixels::pack(raw, width, height, stride as usize, blue_first(format) == Some(true), false, false)
    }
}

/// Whether a wl_shm format this reads stores blue first; None for one it cannot read.
fn blue_first(format: wl_shm::Format) -> Option<bool> {
    use wl_shm::Format::*;
    match format {
        Argb8888 | Xrgb8888 => Some(true),
        Abgr8888 | Xbgr8888 => Some(false),
        _ => None,
    }
}

struct State {
    shm: WlShm,
    outputs: Vec<Output>,
    shots: Vec<Shot>,
    synced: bool,
}

/// Hands the compositor a buffer for frame `n` to copy into.
fn copy(state: &mut State, frame: &ZwlrScreencopyFrameV1, n: usize, qh: &QueueHandle<State>) {
    let shot = &mut state.shots[n];
    // A second copy on one frame is a protocol error that kills the connection.
    if shot.file.is_some() || shot.done.is_some() {
        return;
    }
    let Some((format, width, height, stride)) = shot.buffer else {
        let offered = shot.other_format.map_or("none".into(), |f| format!("{f:?}"));
        shot.done = Some(Err(format!("no 8-bit RGB shm buffer offered (got {offered})")));
        return;
    };
    let file = (|| {
        let size = i32::try_from(u64::from(stride) * u64::from(height)).map_err(|_| "frame too large")?;
        let fd = rustix::fs::memfd_create("unisic-screencopy", rustix::fs::MemfdFlags::CLOEXEC)
            .and_then(|fd| rustix::fs::ftruncate(&fd, size as u64).map(|()| fd))
            .map_err(|e| format!("shared memory: {e}"))?;
        let pool = state.shm.create_pool(fd.as_fd(), size, qh, ());
        let buffer = pool.create_buffer(0, width as i32, height as i32, stride as i32, format, qh, ());
        pool.destroy();
        frame.copy(&buffer);
        Ok::<_, String>(File::from(fd))
    })();
    match file {
        Ok(file) => shot.file = Some(file),
        Err(why) => shot.done = Some(Err(why)),
    }
}

/// Reads and dispatches events until `done` holds; a compositor that never answers
/// (a frame from a powered-off output) times out after 30 s like the other backends.
fn dispatch_until(queue: &mut EventQueue<State>, state: &mut State, done: impl Fn(&State) -> bool) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        queue.dispatch_pending(state).map_err(|e| e.to_string())?;
        if done(state) {
            return Ok(());
        }
        queue.flush().map_err(|e| e.to_string())?;
        let Some(guard) = queue.prepare_read() else { continue };
        let left = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec { tv_sec: left.as_secs() as i64, tv_nsec: left.subsec_nanos() as i64 };
        match poll(&mut [PollFd::new(&guard.connection_fd(), PollFlags::IN)], Some(&timeout)) {
            Ok(0) => return Err("timed out waiting for the compositor".into()),
            Ok(_) => match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.to_string()),
            },
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(format!("poll: {e}")),
        }
    }
}

/// Undoes the output transform: wl_output flips first and then turns content
/// counter-clockwise, so this turns clockwise first and then flips.
fn upright(mut image: Image, y_invert: bool, transform: u32) -> Image {
    if y_invert {
        imageops::flip_vertical_in_place(&mut image);
    }
    let mut image = match transform % 4 {
        1 => imageops::rotate90(&image),
        2 => imageops::rotate180(&image),
        3 => imageops::rotate270(&image),
        _ => image,
    };
    if transform >= 4 {
        imageops::flip_horizontal_in_place(&mut image);
    }
    image
}

/// Lays outputs out at their logical [x, y, width, height], at the highest scale any of
/// them has (as KWin renders a workspace shot); a lower-scale output is scaled up.
fn compose(parts: Vec<(Image, [i32; 4])>) -> Image {
    // One output keeps its own pixels; rounding its logical size could resample it.
    if parts.len() == 1 {
        return parts.into_iter().next().unwrap().0;
    }
    let scale = parts.iter().map(|(image, r)| image.width() as f64 / r[2].max(1) as f64).fold(1.0, f64::max);
    let x0 = parts.iter().map(|(_, r)| r[0]).min().unwrap_or(0);
    let y0 = parts.iter().map(|(_, r)| r[1]).min().unwrap_or(0);
    let x1 = parts.iter().map(|(_, r)| r[0] + r[2]).max().unwrap_or(0);
    let y1 = parts.iter().map(|(_, r)| r[1] + r[3]).max().unwrap_or(0);
    let px = |logical: i32| (logical as f64 * scale).round() as u32;
    let mut out = Image::new(px(x1 - x0), px(y1 - y0));
    for (image, [x, y, w, h]) in parts {
        let (w, h) = (px(w), px(h));
        let image =
            if image.dimensions() == (w, h) { image } else { imageops::resize(&image, w, h, imageops::FilterType::Triangle) };
        imageops::replace(&mut out, &image, px(x - x0).into(), px(y - y0).into());
    }
    out
}

impl Dispatch<ZwlrScreencopyFrameV1, usize> for State {
    fn event(
        state: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        &n: &usize,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use zwlr_screencopy_frame_v1::Event;
        let shot = &mut state.shots[n];
        match event {
            Event::Buffer { format, width, height, stride } => {
                match format {
                    WEnum::Value(f) if shot.buffer.is_none() && blue_first(f).is_some() => {
                        shot.buffer = Some((f, width, height, stride))
                    }
                    other => shot.other_format = Some(other),
                }
                // Before version 3 this one event is the whole offer; no buffer_done follows.
                if frame.version() < 3 {
                    copy(state, frame, n, qh);
                }
            }
            Event::BufferDone => copy(state, frame, n, qh),
            Event::Flags { flags } => {
                shot.y_invert = matches!(flags, WEnum::Value(f) if f.contains(zwlr_screencopy_frame_v1::Flags::YInvert))
            }
            Event::Ready { .. } => shot.done = Some(Ok(())),
            Event::Failed => shot.done = Some(Err("the compositor failed to copy the output".into())),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, usize> for State {
    fn event(state: &mut Self, _: &WlOutput, event: wl_output::Event, &i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let output = &mut state.outputs[i];
        match event {
            wl_output::Event::Geometry { x, y, transform, .. } => {
                output.position = (x, y);
                output.transform = transform.into();
            }
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. }
                if flags.contains(wl_output::Mode::Current) =>
            {
                output.mode = (width, height)
            }
            wl_output::Event::Scale { factor } => output.scale = factor,
            wl_output::Event::Name { name } => output.name = Some(name),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, usize> for State {
    fn event(state: &mut Self, _: &ZxdgOutputV1, event: zxdg_output_v1::Event, &i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let output = &mut state.outputs[i];
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => output.logical_position = Some((x, y)),
            zxdg_output_v1::Event::LogicalSize { width, height } => output.logical_size = Some((width, height)),
            zxdg_output_v1::Event::Name { name } => {
                output.name.get_or_insert(name);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn event(state: &mut Self, _: &WlCallback, event: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = event {
            state.synced = true;
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(State: ignore WlShm);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ZxdgOutputManagerV1);
delegate_noop!(State: ZwlrScreencopyManagerV1);

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn image(w: u32, h: u32, pixels: &[[u8; 4]]) -> Image {
        Image::from_raw(w, h, pixels.concat()).unwrap()
    }

    #[test]
    fn a_scale_is_the_mode_over_the_logical_width() {
        let at = |mode, transform, logical| Output { mode, transform, scale: 2, logical_size: logical, ..Default::default() }.scale();
        // 1.5 under KWin, which says 2 to an integer-scale client; turned; without xdg-output.
        assert_eq!([at((2560, 1440), 0, Some((1707, 960))), at((2560, 1440), 1, Some((960, 1707))), at((3840, 2160), 0, None)], [1.5, 1.5, 2.]);
    }

    #[test]
    fn outputs_side_by_side_at_the_highest_scale() {
        let (a, b) = ([1, 0, 0, 255], [2, 0, 0, 255]);
        // A scale-2 output of 2x1 logical pixels left of a scale-1 one; a gap stays clear.
        let hidpi = Image::from_pixel(4, 2, Rgba(a));
        let lodpi = Image::from_pixel(1, 1, Rgba(b));
        let out = compose(vec![(hidpi, [0, 0, 2, 1]), (lodpi, [2, 0, 1, 1])]);
        assert_eq!(out.dimensions(), (6, 2));
        assert_eq!(out.get_pixel(3, 1).0, a);
        assert_eq!(out.get_pixel(4, 0).0, b);
        assert_eq!(out.get_pixel(5, 1).0, b);
        // Negative positions count from the leftmost output.
        let out = compose(vec![(image(1, 1, &[a]), [-1, 0, 1, 1]), (image(1, 1, &[b]), [0, 1, 1, 1])]);
        assert_eq!(out.as_raw(), &[a, [0; 4], [0; 4], b].concat());
    }

    #[test]
    fn transforms_are_undone() {
        // A 2x1 buffer [p q] from an output turned 90 degrees counter-clockwise.
        let (p, q) = ([1, 1, 1, 255], [2, 2, 2, 255]);
        let buffer = image(2, 1, &[p, q]);
        assert_eq!(upright(buffer.clone(), false, 1).as_raw(), &[p, q].concat());
        assert_eq!(upright(buffer.clone(), false, 2).as_raw(), &[q, p].concat());
        assert_eq!(upright(buffer.clone(), false, 3).as_raw(), &[q, p].concat());
        assert_eq!(upright(buffer, false, 4).as_raw(), &[q, p].concat());
        let tall = image(1, 2, &[p, q]);
        assert_eq!(upright(tall, true, 0).as_raw(), &[q, p].concat());
    }
}
