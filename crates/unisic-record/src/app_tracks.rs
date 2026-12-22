// Application sound on tracks of its own. A watch on the PipeWire graph (pw-dump --monitor)
// gives each application that opens a playback stream a slot, a pw-record per stream reads
// it whichever device it plays on, and one thread writes every slot into the encoder's FIFO
// at the clock's pace, silence where nothing plays: a slot never holds the encoder up, and
// an application that starts playing an hour into a replay still gets its track.

use crate::{audio, ffmpeg};
use serde_json::Value;
use std::{
    collections::{HashSet, VecDeque},
    fs::{File, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::ChildStdout,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const RATE: usize = 48_000;
/// A stream joins its slot once this much is buffered: pw-record hands over a graph quantum
/// at a time, up to about 43 ms, and the writer takes 20 ms per tick.
const PRIME: usize = RATE * 60 / 1000;
/// Frames past the prime a stream may get ahead (a device clock faster than ours) before
/// the oldest are dropped.
const SLACK: usize = RATE / 5;
/// A stream buffers at most one second while nothing takes it.
const CAP: usize = RATE;
/// Streams read at once over all slots: a browser can open dozens.
const MAX_SOURCES: usize = 32;
/// Unwritten bytes a slot keeps while the encoder does not read.
const MAX_PENDING: usize = RATE * 4 * audio::STALL_SECONDS;

/// Interleaved s16 stereo samples of one stream.
#[derive(Default)]
pub(crate) struct Buf {
    samples: VecDeque<i16>,
    primed: bool,
    ended: bool,
}

#[derive(Default)]
struct Slot {
    app: String,
    sources: Vec<Arc<Mutex<Buf>>>,
}

#[derive(Default)]
struct State {
    slots: Vec<Slot>,
    /// pw-record per stream and the thread that reads it.
    readers: Vec<(ffmpeg::Child, JoinHandle<()>)>,
}

/// Running while it lives; dropping it stops every helper and closes the FIFOs.
pub(crate) struct AppTracks {
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<State>>,
    watcher: Option<(ffmpeg::Child, JoinHandle<()>)>,
    writer: Option<JoinHandle<()>>,
}

impl AppTracks {
    /// Feeds `fifos`, one per slot, from the applications in `apps` (all when empty). The
    /// slots' names go to `labels` as applications take them. Without pw-dump the FIFOs
    /// still get their silence, so the encoder runs on.
    pub fn start(fifos: &[PathBuf], apps: &[String], labels: audio::Labels, dir: &Path) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(State { slots: fifos.iter().map(|_| Slot::default()).collect(), readers: Vec::new() }));
        let writer = {
            let (fifos, stop, state) = (fifos.to_vec(), stop.clone(), state.clone());
            thread::Builder::new().name("unisic-app-audio".into()).spawn(move || write(&fifos, &state, &stop)).ok()
        };
        // macOS has no PipeWire: its one slot is the system sound, fed through `feed`.
        let watched = cfg!(target_os = "linux").then(|| ffmpeg::Child::helper_out("pw-dump", &["--monitor".into(), "--no-colors".into()], &dir.join("pw-dump.log")));
        let watcher = watched.and_then(|watched| match watched {
            Ok((child, out)) => {
                let (stop, state, apps, dir) = (stop.clone(), state.clone(), apps.to_vec(), dir.to_path_buf());
                let thread = thread::Builder::new().name("unisic-app-watch".into()).spawn(move || watch(out, &state, &apps, &labels, &stop, &dir));
                thread.ok().map(|thread| (child, thread))
            }
            Err(e) => {
                eprintln!("unisic-record: application tracks stay silent: {e}");
                None
            }
        });
        Self { stop, state, watcher, writer }
    }

    /// A source of slot `slot`, filled by the caller (macOS: ScreenCaptureKit's system sound).
    #[cfg(target_os = "macos")]
    pub fn feed(&self, slot: usize) -> Arc<Mutex<Buf>> {
        let buf = Arc::new(Mutex::new(Buf::default()));
        self.state.lock().unwrap().slots[slot].sources.push(buf.clone());
        buf
    }
}

impl Drop for AppTracks {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // Killing pw-dump ends the watcher's read; it adds nothing once stop is set.
        if let Some((child, thread)) = self.watcher.take() {
            drop(child);
            let _ = thread.join();
        }
        let readers = std::mem::take(&mut self.state.lock().unwrap().readers);
        for (child, thread) in readers {
            drop(child);
            let _ = thread.join();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

/// Reads the graph's changes and starts a pw-record for every new playback stream that has
/// a slot: its application's, or a free one.
fn watch(out: ChildStdout, state: &Mutex<State>, apps: &[String], labels: &audio::Labels, stop: &AtomicBool, dir: &Path) {
    // The ids of the playback streams seen; PipeWire reuses an id once its object is gone.
    let mut seen = HashSet::<u64>::new();
    for batch in serde_json::Deserializer::from_reader(std::io::BufReader::new(out)).into_iter::<Vec<Value>>() {
        let Ok(batch) = batch else { break };
        if stop.load(Relaxed) {
            break;
        }
        for object in batch {
            let Some(id) = object.get("id").and_then(Value::as_u64) else { continue };
            if object.get("info").is_none_or(Value::is_null) {
                seen.remove(&id);
                continue;
            }
            if seen.contains(&id) {
                continue;
            }
            let Some(stream) = audio::app_streams(std::slice::from_ref(&object)).pop() else { continue };
            seen.insert(id);
            add(&stream, state, apps, labels, dir);
        }
    }
}

fn add(stream: &audio::AppStream, state: &Mutex<State>, apps: &[String], labels: &audio::Labels, dir: &Path) {
    let mut state = state.lock().unwrap();
    // Readers of streams that ended are reaped here, so the list stays as long as what plays.
    state.readers.retain(|(_, thread)| !thread.is_finished());
    if state.readers.len() >= MAX_SOURCES || !(apps.is_empty() || apps.contains(&stream.app)) {
        return;
    }
    let Some(i) = state.slots.iter().position(|s| s.app == stream.app).or_else(|| state.slots.iter().position(|s| s.app.is_empty())) else { return };
    let log = dir.join(format!("pw-record-{}.log", stream.serial));
    let (child, out) = match ffmpeg::Child::helper_out("pw-record", &audio::pw_record_args(&stream.serial, Path::new("-")), &log) {
        Ok(started) => started,
        Err(e) => return eprintln!("unisic-record: {e}"),
    };
    let buf = Arc::new(Mutex::new(Buf::default()));
    let Ok(thread) = thread::Builder::new().name("unisic-app-read".into()).spawn({
        let buf = buf.clone();
        move || read(out, &buf)
    }) else {
        return;
    };
    if state.slots[i].app.is_empty() {
        state.slots[i].app = stream.app.clone();
        labels.lock().unwrap()[i] = stream.label.clone();
    }
    state.slots[i].sources.push(buf);
    state.readers.push((child, thread));
}

/// Moves pw-record's output into `buf` until it ends: its stream closed, or it was killed.
fn read(mut out: ChildStdout, buf: &Mutex<Buf>) {
    let mut chunk = [0u8; 16 * 1024];
    let mut odd = None::<u8>;
    loop {
        let n = match out.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let mut bytes = &chunk[..n];
        let first = odd.take().map(|low| {
            let sample = i16::from_le_bytes([low, bytes[0]]);
            bytes = &bytes[1..];
            sample
        });
        let (pairs, rest) = bytes.as_chunks::<2>();
        odd = rest.first().copied();
        push(buf, first.into_iter().chain(pairs.iter().map(|p| i16::from_le_bytes(*p))));
    }
    buf.lock().unwrap().ended = true;
}

/// Adds interleaved stereo samples to `buf`, keeping at most CAP frames.
pub(crate) fn push(buf: &Mutex<Buf>, samples: impl Iterator<Item = i16>) {
    let mut buf = buf.lock().unwrap();
    buf.samples.extend(samples);
    let over = buf.samples.len().saturating_sub(CAP * 2) & !1;
    buf.samples.drain(..over);
}

enum Fifo {
    /// Not opened yet: the encoder has not opened it for reading.
    Waiting,
    Open { file: File, began: Instant, queue: Queue },
    /// The encoder went away.
    Closed,
}

/// What a slot still owes its FIFO.
#[derive(Default)]
struct Queue {
    bytes: Vec<u8>,
    /// Frames the clock has asked for, and those of them that were queued.
    asked: usize,
    queued: usize,
}

impl Queue {
    /// Queues `mix`, the frames due since the last call. What a full queue has no room for is
    /// dropped, and silence takes its place later, so what follows stays with the picture.
    fn add(&mut self, mix: &[i16]) {
        let gap = self.asked - self.queued;
        let room = MAX_PENDING.saturating_sub(self.bytes.len()) / 4;
        let silence = gap.min(room);
        let frames = if silence == gap { (mix.len() / 2).min(room - silence) } else { 0 };
        self.bytes.resize(self.bytes.len() + silence * 4, 0);
        self.bytes.extend(mix[..frames * 2].iter().flat_map(|s| s.to_le_bytes()));
        self.queued += silence + frames;
        self.asked += mix.len() / 2;
    }
}

/// Writes each slot's mix into its FIFO, as much as the clock says is due since the FIFO
/// opened. Never blocks on the encoder: what it does not take waits, up to MAX_PENDING.
fn write(paths: &[PathBuf], state: &Mutex<State>, stop: &AtomicBool) {
    let mut fifos: Vec<Fifo> = paths.iter().map(|_| Fifo::Waiting).collect();
    let mut mix = Vec::<i16>::new();
    while !stop.load(Relaxed) {
        let mut playing = false;
        for (i, fifo) in fifos.iter_mut().enumerate() {
            if let Fifo::Waiting = fifo {
                // ENXIO until the encoder opens its end.
                if let Ok(file) = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&paths[i]) {
                    *fifo = Fifo::Open { file, began: Instant::now(), queue: Queue::default() };
                }
            }
            let Fifo::Open { file, began, queue } = fifo else { continue };
            let due = (began.elapsed().as_micros() as usize * RATE / 1_000_000).saturating_sub(queue.asked);
            mix.clear();
            mix.resize(due * 2, 0);
            playing |= take(&mut state.lock().unwrap().slots[i], &mut mix);
            queue.add(&mix);
            match file.write(&queue.bytes) {
                Ok(n) => {
                    queue.bytes.drain(..n);
                    // The room a stall took goes back.
                    if queue.bytes.is_empty() {
                        queue.bytes.shrink_to(RATE * 4);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => *fifo = Fifo::Closed,
            }
        }
        // ffmpeg opens its inputs one after another and holds all of them back to the one that
        // began last: eight slots opened 100 ms apart took a 60 fps recording down to 16.
        let waiting = fifos.iter().any(|fifo| matches!(fifo, Fifo::Waiting));
        // Silence can go in bigger pieces; a playing stream is taken while its prime lasts.
        let tick = match () {
            _ if waiting => 2,
            _ if playing => 20,
            _ => 100,
        };
        thread::sleep(Duration::from_millis(tick));
    }
}

/// Adds the slot's streams into `mix` (zeroed, whole frames). Whether any of them plays.
fn take(slot: &mut Slot, mix: &mut [i16]) -> bool {
    let frames = mix.len() / 2;
    let mut playing = false;
    slot.sources.retain(|source| {
        let mut buf = source.lock().unwrap();
        let held = buf.samples.len() / 2;
        if !buf.primed && (held >= PRIME || (buf.ended && held > 0)) {
            buf.primed = true;
        }
        if buf.primed {
            playing = true;
            // A faster device clock: the excess is dropped to keep the lag at the prime.
            let excess = held.saturating_sub(frames + PRIME + SLACK);
            buf.samples.drain(..excess * 2);
            let n = frames.min(buf.samples.len() / 2);
            for (out, sample) in mix.iter_mut().zip(buf.samples.drain(..n * 2)) {
                *out = out.saturating_add(sample);
            }
            // Run dry: silence until it has its prime again.
            if n < frames && !buf.ended {
                buf.primed = false;
            }
        }
        !(buf.ended && buf.samples.is_empty())
    });
    playing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(samples: &[i16], ended: bool) -> Arc<Mutex<Buf>> {
        Arc::new(Mutex::new(Buf { samples: samples.iter().copied().collect(), primed: false, ended }))
    }

    /// Slots that open late each start their track late, and the picture waits for the last.
    #[test]
    fn slots_opened_one_after_another_open_at_once() {
        let dir = std::env::temp_dir().join(format!("unisic-slots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths: Vec<PathBuf> = (0..8).map(|i| dir.join(format!("{i}.fifo"))).collect();
        paths.iter().for_each(|path| crate::make_fifo(path).unwrap());
        let state = Mutex::new(State { slots: paths.iter().map(|_| Slot::default()).collect(), readers: Vec::new() });
        let stop = AtomicBool::new(false);
        // As ffmpeg does: each open waits for the writer. On a thread nothing joins, as one the
        // writer never answers would hang the test.
        let (done, opened) = std::sync::mpsc::channel();
        let (began, slots) = (Instant::now(), paths.clone());
        thread::spawn(move || {
            let ends: Vec<File> = slots.iter().map(|path| File::open(path).unwrap()).collect();
            let _ = done.send((began.elapsed(), ends));
        });
        let opened = thread::scope(|scope| {
            scope.spawn(|| write(&paths, &state, &stop));
            let opened = opened.recv_timeout(Duration::from_secs(5));
            stop.store(true, Relaxed);
            opened
        });
        std::fs::remove_dir_all(&dir).unwrap();
        let (took, _ends) = opened.expect("every slot opened");
        assert!(took < Duration::from_millis(400), "eight slots took {took:?}");
    }

    #[test]
    fn a_slot_mixes_its_streams_once_primed() {
        let primed: Vec<i16> = vec![1000; PRIME * 2];
        let mut slot = Slot { app: "game".into(), sources: vec![source(&primed, false), source(&[30_000, 30_000], false)] };
        let mut mix = vec![0i16; 4];
        assert!(take(&mut slot, &mut mix));
        // The second stream waits for its prime; the first plays.
        assert_eq!(mix, [1000; 4]);

        // A stream that ended plays out what it holds, saturating, then leaves the slot.
        let mut slot = Slot { app: "game".into(), sources: vec![source(&[32_000, -32_000], true), source(&primed, false)] };
        let mut mix = vec![0i16; 4];
        take(&mut slot, &mut mix);
        assert_eq!(mix, [i16::MAX, -31_000, 1000, 1000]);
        assert_eq!(slot.sources.len(), 1);

        // Nothing buffered: silence, nothing playing.
        let mut slot = Slot::default();
        let mut mix = vec![0i16; 4];
        assert!(!take(&mut slot, &mut mix));
        assert_eq!(mix, [0; 4]);
    }

    #[test]
    fn a_slot_keeps_its_place_after_a_long_stall() {
        let cap = MAX_PENDING / 4;
        let mut queue = Queue::default();
        // The encoder reads nothing: the queue fills, and the last 100 frames find no room.
        queue.add(&vec![1; cap * 2]);
        queue.add(&[2; 200]);
        assert_eq!((queue.bytes.len(), queue.asked - queue.queued), (MAX_PENDING, 100));
        // It reads again: 100 frames of silence, then the new sound at its own time.
        queue.bytes.clear();
        queue.add(&[3; 20]);
        assert_eq!(queue.bytes.len(), 110 * 4);
        assert!(queue.bytes[..400].iter().all(|b| *b == 0));
        assert_eq!(queue.bytes[400..402], 3i16.to_le_bytes());
        assert_eq!((queue.asked, queue.queued), (cap + 110, cap + 110));
    }

    #[test]
    fn a_stream_that_runs_ahead_is_cut_back_to_its_prime() {
        let mut slot = Slot { app: "game".into(), sources: vec![source(&vec![7; (PRIME + SLACK + 10) * 2 + 20], false)] };
        let mut mix = vec![0i16; 20];
        take(&mut slot, &mut mix);
        assert_eq!(slot.sources[0].lock().unwrap().samples.len() / 2, PRIME + SLACK);
    }
}
