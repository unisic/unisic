# Resource contract: CPU, wakeups, memory, processes

Unisic sits in the tray all day. Whatever it does while the user is not looking is paid for in battery and fan noise, so every rule here is a gate: a change that breaks one is not done, however correct it is otherwise. Read this before adding a timer, an animation, a child process, a thread, a cache or queue, or any work that runs per frame or per tick.

## Budgets

Measured on a Release build with `scripts/perf-sample.sh <pid> 60` (per-thread CPU and voluntary context switches from `/proc`, plus child processes). A change must leave every row at or under its number, on the same machine, before and after.

| State | Unisic CPU (one core) | Wakeups/s | Children | Measured |
|---|---:|---:|---:|---|
| Tray only, nothing happening | 0% (0 ticks in 60 s) | under 1 | 0 | 0%, 0.02 |
| Main window open, untouched | under 0.1% | under 1 | 0 | 0.006%, 0.04 |
| Replay buffer, still screen, 2560x1440 at 45 fps, `h264_nvenc` | under 3% | under 100 | 1 ffmpeg under 4% | 1.9%, 84, ffmpeg 2.8% |
| Replay buffer, moving screen, same setup, about 30 frames/s delivered | under 25% | - | 1 ffmpeg under 17% | 23.5% (GUI 11.8, PipeWire 11.7), ffmpeg 15.3% |
| After a recording, a capture or the editor closes | back to the tray row within 10 s | | 0 | |

`RssAnon` must be flat across the sample in the two idle rows and must return to its starting value after 30 repeats of the operation you touched.

The moving-screen row is the cost of the design, not a target to be proud of: each frame is copied once on the PipeWire thread, written once through a pipe and read once by ffmpeg, 14.7 MB at 1440p each time. Lower it only by removing a copy (dmabuf to the encoder, encoding in process). Two things that look like fixes were measured and are not: a 1 MB pipe (`F_SETPIPE_SZ`) cut the writer's wakeups from about 500/s to 110/s and RAISED CPU on both ends by about 25%, because the 64 KB chunks stop fitting the cache; and a worker thread for the write moves the cost without removing it.

## The rules

**1. Nothing runs without a consumer.** Every recurring source (a `QTimer` that repeats, a QML `Timer`, an animation with `loops: Animation.Infinite`, a `Behavior` on a value that keeps changing, a poll, a watcher) names in its own code who consumes its result, and stops when that consumer is gone or cannot see it.
- A QML item's `visible` stays true while its window is hidden to the tray. Gate on the window too: `running: root.visible && root.Window.window !== null && root.Window.window.visible` (`qml/components/RecentStrip.qml` is the reference). The picker that asked PipeWire for its application list every 3 s with the window closed was gated on `root.visible` alone.
- C++: start the timer where the consumer appears and stop it where it leaves, both in the same commit. A timer started in a constructor with no `stop()` in the file does not pass review.
- An event beats a poll: a D-Bus signal, `QFileSystemWatcher`, a `QProcess` signal, a NOTIFY. A poll needs a written reason why no event exists, an interval of 1 s or more, and the same gates as above.

**2. A child process exists only while a user-visible job needs it.** `ffmpeg`, `curl`, `grim`, `pw-dump`, `pw-record`, `kbuildsycoca6`, the helpers.
- Started by a user action or by a consumer that is on screen, never by a timer that also runs hidden.
- One per job. Starting a second while the first runs is a bug: guard on the member that owns the process, not on a state that changes later (`GifRecorder::beginEncoding` spawned two encoders in the gap before `started`).
- Its `QProcess` has a parent, and every exit path (finished, failed, canceled, app quit, signal) ends it. After the job, `pgrep -P <pid>` prints nothing.
- Output it produces is read once, by whoever asked for it. A scan of `PATH`, of a directory or of `pw-dump` is fetched when its view opens (`onAboutToShow`), not in a binding that is evaluated when the app starts.

**3. The GUI thread never waits.** No `waitForFinished`, `waitForStarted`, `waitForReadyRead`, blocking `QDBusInterface` call, `QDBusInterface` construction (it introspects synchronously), `QFile::readAll()` on a file the user chose, or `QImage` encode of a full capture, on any path a user can trigger more than once. Use the signal, `QDBusPendingCallWatcher`, or `QtConcurrent` with the result delivered through a context object. Anything over 8 ms on the GUI thread is a dropped frame. The existing bounded waits are teardown paths; do not add to them, and a new one needs its worst case in the commit message.
- A result that is the same for the whole session is computed once and stored (`AppContext::noteForceBlur` made a blocking KWin call on every recording start).

**4. Unchanged input produces no work.** Before doing work on a tick, a frame, a signal or a binding, compare against what was done last.
- Recording: a frame the encoder already has is not sent again (`GifRecorder::sampleFrame`, the 250 ms keepalive; `docs/dev/pipelines.md`). That one check took a still screen from 30% of a core to 5%.
- QML: a property that feeds a `Repeater`, `ListView` or `GridView` is assigned only when its content changed; a new JS array every time rebuilds every delegate. A NOTIFY signal is emitted only when the value differs.
- Painting: `update()` only for the rectangle that changed and only when something changed.

**5. Per-frame code copies nothing it does not have to.** In `sampleFrame`, the grabbers' process callbacks, `AnnotationCanvas::paint` and pointer-move handlers: no allocation, no `QImage`/`QByteArray` deep copy, no format conversion and no log line per frame. Reuse the buffer (`m_overlayFrame`, the grabber's three-slot pool) and pass shared `QByteArray`s (`QProcess::write(const QByteArray &)` keeps a reference, the `const char *` overload copies). The cheap test goes before the expensive work: the pacing gate sits above the overlay composite for that reason.

**6. Everything that holds memory has a byte limit and an owner.** A cache, queue, list, undo stack, log ring, thumbnail store or pending-write buffer states its limit in bytes (not in entries, when entries vary in size) next to its declaration, and evicts at it. A snapshot keeps the state, not the caches hanging off it (`AnnotationCanvas::pushUndo` strips `fxPatch`). A file is streamed, not read whole; where a format forces a whole read, refuse above a stated size (JSON-body upload: 64 MB).

**7. An asynchronous continuation is one-shot and scoped to its attempt.** A lambda connected to a signal that outlives the request takes a context object, `Qt::SingleShotConnection` where it must run once, and compares an attempt counter before it acts (`m_attempt` in `GifRecorder`). A raw pointer that can die in between (`QScreen`, a window, a page) is captured as `QPointer` and checked. A state flag set before an asynchronous step is cleared on every way out of it, including "the step silently did nothing".

**8. Lazy, and gone when done.** A subsystem is constructed at first use and released when its job ends: PipeWire streams, encoders, the editor window, OCR and ONNX sessions, decoded images. A hidden window that keeps a full-resolution image, a player or a canvas alive is a leak with a different name.

**9. Startup does only what the first frame needs.** No process spawn, disk scan, network call or blocking D-Bus call before the tray is up. Batch modes and the CLI forwarder never construct the UI.

## Done means measured

For any change under the rules above, the commit message or PR carries:
1. the cost, in the terms of the budget table: CPU, wakeups/s, memory, IO, processes;
2. `scripts/perf-sample.sh` output for the state it touches, before and after, from a Release build in a session where nothing else of Unisic runs;
3. for recording changes, the duration `ffprobe` reports for a still-screen and a moving-screen recording, against the wall time;
4. `pgrep -P <pid>` after the job: empty.

"It should be cheaper" is not a result. A number that did not improve means the change is reverted, as the pipe-size one was.

## Recurring sources that exist today

Adding a row here is part of adding the source.

| Source | Where | Interval | Runs only while |
|---|---|---:|---|
| Frame sampler | `GifRecorder::m_sampler` | 1000/fps ms | recording or replay buffer on; writes only per rule 4 |
| Elapsed tick | `GifRecorder::m_elapsedTick` | 1 s | recording |
| Game detector poll | `GameDetector::m_poll` | 5 s (about 1 ms per pass) | replay buffer on, or automatic start set to "game"; no event exists for a Steam or cloud game starting |
| Application audio list | `UAppAudioPicker.qml` | 3 s | picker and its window on screen |
| Recent strip refresh | `RecentStrip.qml` | 60 s | strip and its window on screen |
| Activity log reload | `ULogViewer.qml` | 1 s | log viewer and its window on screen, and following |
| Clip indicator pulse | `ClipOsdPill.qml` | animation | indicator on screen |
| Settings debounce sync | `Settings` | 800 ms, single shot | after a write |
