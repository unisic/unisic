// KWin's own screencast protocol, zkde_screencast_unstable_v1 (the Spectacle path): the
// app names the region or window itself, so there is no share dialog. KWin hands back a
// PipeWire node. It offers the protocol only to apps whose installed desktop file lists
// it in X-KDE-Wayland-Interfaces; without that the bind fails and the caller falls back.

use crate::pw;
use std::time::{Duration, Instant};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry::WlRegistry,
};
use wayland_protocols_plasma::screencast::v1::client::{
    zkde_screencast_stream_unstable_v1::{self, ZkdeScreencastStreamUnstableV1},
    zkde_screencast_unstable_v1::ZkdeScreencastUnstableV1,
};

pub enum What {
    /// x, y, width, height in the desktop's logical layout, and the scale to render at.
    Region([i32; 4], f64),
    /// KWin's window id (a UUID).
    Window(String),
    /// The window the user clicks in KWin's pick, asked once the screencast is offered.
    Picked,
}

#[derive(Default)]
struct State(Option<Result<u32, String>>);

/// The connection is the session: KWin ends the stream when it goes.
struct Session(#[allow(dead_code)] Connection, #[allow(dead_code)] ZkdeScreencastStreamUnstableV1);

// One stream asked of KWin: its PipeWire node, and the session that keeps it alive.
fn request(what: What, pointer: u32) -> Result<(u32, Session), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let cast: ZkdeScreencastUnstableV1 = globals.bind(&qh, 3..=4, ()).map_err(|_| "KWin does not offer its screencast to this app")?;
    let stream = match what {
        What::Region([x, y, w, h], scale) => cast.stream_region(x, y, w.max(1) as u32, h.max(1) as u32, scale, pointer, &qh, ()),
        What::Window(uuid) => cast.stream_window(uuid, pointer, &qh, ()),
        What::Picked => cast.stream_window(crate::kwin_window::pick()?, pointer, &qh, ()),
    };
    let mut state = State::default();
    let asked = Instant::now();
    while state.0.is_none() {
        if asked.elapsed() > Duration::from_secs(5) {
            return Err("KWin did not answer the screencast request".into());
        }
        queue.blocking_dispatch(&mut state).map_err(|e| format!("Wayland: {e}"))?;
    }
    let node = state.0.take().expect("set by the loop above")?;
    Ok((node, Session(conn, stream)))
}

pub fn open(what: What, cursor: crate::source::Pointer, fps: u32) -> Result<pw::Stream, String> {
    let (node, session) = request(what, cursor.mode())?;
    let mut stream = pw::Stream::open(node, None, fps, cursor == crate::source::Pointer::Metadata, Box::new(session));
    // AppContext::showRecordBorder: KWin leaves the requesting app's windows out of the cast.
    stream.hides_own_windows = true;
    Ok(stream)
}

/// devTestKWinRecord: one stream of `rect` asked for and closed again, its PipeWire node
/// as the proof that KWin grants the protocol to this app.
pub fn probe(rect: [i32; 4]) -> Result<u32, String> {
    request(What::Region(rect, 1.0), crate::source::Pointer::Embedded.mode()).map(|(node, _)| node)
}

impl Dispatch<ZkdeScreencastStreamUnstableV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZkdeScreencastStreamUnstableV1,
        event: zkde_screencast_stream_unstable_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zkde_screencast_stream_unstable_v1::Event;
        state.0 = Some(match event {
            Event::Created { node } => Ok(node),
            Event::Failed { error } => Err(format!("KWin screencast: {error}")),
            Event::Closed => Err("KWin closed the screencast".into()),
            _ => return,
        });
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as wayland_client::Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(State: ZkdeScreencastUnstableV1);
