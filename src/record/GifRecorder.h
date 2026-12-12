#pragma once
#include <QObject>
#include <QRect>
#include <QTimer>
#include <QElapsedTimer>
#include <QProcess>
#include <QPointer>
#include <QFutureWatcher>
#include <QImage>
#include <QList>
#include <functional>
#include <memory>
#include <vector>

#include "AudioCapture.h"
#include "CursorOverlayPainter.h"
#include "CursorSmoother.h"
#include "KeystrokeOverlayPainter.h"

class ScreenCastSession;
class IScreenGrabber;
class PipeWireGrabber;
class ClickCapture;
class KeyCapture;
class Settings;
class QScreen;
class KWinScreencasting;
class KWinScreencastStream;

// GIF (and MP4) screen recording:
//   portal ScreenCast -> PipeWireGrabber (latest frame) -> fixed-FPS sampler
//   -> ffmpeg #1 (rawvideo stdin -> lossless temp .mkv)
//   -> on stop: ffmpeg #2 (palettegen/paletteuse two-pass -> .gif)
// Region recording records the full monitor stream and crops in ffmpeg.
//
// On KWin (with the zkde_screencast interface granted by the installed desktop
// file) the portal is skipped entirely - the app names the source itself (Spectacle's
// model): Screen streams the monitor under the cursor (or the explicit
// target), Region gets a compositor-side cropped stream (no ffmpeg crop),
// Window resolves a uuid via KWin's interactive picker. No share dialog, no
// restore tokens. Any native-path failure falls back to the portal, mirroring
// KWinScreenShot2 -> PortalScreenshot for stills.
class GifRecorder : public QObject
{
    Q_OBJECT
public:
    enum Output { Gif, Mp4, WebM, Replay };
    enum SourceType { Screen, Region, Window };

    explicit GifRecorder(Settings *settings, QObject *parent = nullptr);
    ~GifRecorder() override;

    bool recording() const { return m_state != Idle; }
    SourceType sourceType() const { return m_source; } // valid while recording
    // The screen a full-screen recording films when the frames it gets leave
    // Unisic's own windows out, else null. KWin's native output stream hides
    // the requesting process's windows; on Windows the direct grab honors
    // WDA_EXCLUDEFROMCAPTURE (RecordBorderController_win.cpp). Through the
    // portal or XShm everything on screen is filmed, a REC badge included.
    QScreen *screenWithoutOwnWindows() const;
    bool instantReplayActive() const { return m_state != Idle && m_output == Replay; }
    // The longest clip the running ring can give (s), 0 when none runs: a
    // short ring keeps the length it started with, whatever the setting says now.
    int replayRingSeconds() const { return instantReplayActive() ? m_replayRingSeconds : 0; }
    // Pause/resume: the frame sampler keeps writing (frozen) frames and audio
    // keeps flowing so the intermediate stays A/V-synced through the gap; the
    // paused wall-clock spans are excised from BOTH streams before conversion.
    // Not offered for instant replay (the ring records continuously).
    bool paused() const { return m_paused; }
    bool canPause() const { return m_state == Recording && m_output != Replay; }
    void togglePause();
    int elapsedSeconds() const;
    // Encoder probes and the GIF palette filters live in unisic-kit's
    // FfmpegUtil (media/FfmpegUtil.h) - shared with Unisic Studio.
    // videoEncoder(), with "auto" resolved to a working hardware encoder or
    // software.
    QString resolvedVideoEncoder() const;
    // ffmpeg args that excise the given paused wall-clock spans (ms) from `input`
    // into `output`, cutting the SAME ranges from video and audio so they stay
    // synced. Public so the dev/smoke harness exercises the exact filtergraph.
    // Audio args for the shareable container (MP4/WebM), shared by the
    // recorder's own conversion, the instant-replay export and the trimmer:
    // every recorded track is mapped, and optional per-track names are written
    // in the two forms MP4 needs. Public so the dev/smoke harness runs the
    // exact same arguments.
    static QStringList finalAudioArgs(bool webm, const QStringList &trackTitles = {});
    // Trimmer variant of the audio args: one gain per input audio stream, in
    // stream order. Negative = drop the track, 1.0 = unchanged, anything else
    // becomes a volume filter (which forces the audio re-encode either way).
    // Public for the same dev/smoke reason as finalAudioArgs.
    static QStringList audioEditArgs(bool webm, const QList<double> &gains);
    // Same, for a recording whose track `mixTrack` is the recorder's own mix
    // of the others: the original mix is dropped and REBUILT by amixing the
    // kept stems at their edited gains, so a stem edit is audible in the one
    // track players actually play. The rebuilt mix is output track 1 (named
    // mixTitle), the edited stems follow.
    static QStringList audioRemixArgs(bool webm, const QList<double> &gains, int mixTrack,
                                      const QString &mixTitle);
    static QStringList pauseExciseArgs(const QString &input, const QString &output,
                                       const QList<QPair<qint64, qint64>> &intervalsMs,
                                       bool hasAudio);
    // Completed ring segments, oldest first (file names in `dir`).
    static QStringList ringOrder(const QString &dir);
    static int replaySegmentCount(int seconds)
    { return qBound(3, qBound(10, seconds, 3600) / 2 + 2, 1802); }

    // cropPhysical: region in stream (physical) pixels; empty = full stream.
    // For Window source the portal picks the window; crop is ignored.
    // holdForCommit: negotiate the portal immediately (so the GNOME share dialog
    // is resolved first), then emit armed() when the stream is live and WAIT -
    // encoding does not begin until commit() is called. The caller runs the
    // countdown / start cue in between, so nothing (no countdown number, no start
    // sound) lands in the recording.
    void start(Output output, SourceType source = Screen, const QRect &cropPhysical = {},
               QScreen *screen = nullptr, bool holdForCommit = false, qreal streamScale = 0);
    // Keystroke-badge colors (bg, text) resolved from the ACTIVE theme when key
    // capture starts. The Theme singleton lives in QML and the recorder cannot
    // reach it; a provider dodges the engine-vs-recorder construction order -
    // recording always starts long after the engine is up. Invalid colors from
    // the provider keep the built-in defaults.
    void setKeystrokeThemeProvider(std::function<QPair<QColor, QColor>()> provider)
    { m_keystrokeTheme = std::move(provider); }
    // Release a holdForCommit start: begin encoding now. No-op unless armed.
    void commit();
    // Stream size stashed at armed() (physical px). Lets the pre-recording
    // countdown scale its disc to a window recording's actual size.
    QSize armedStreamSize() const { return m_heldStreamSize; }
    void stop();     // finalize -> converting -> finished()
    // Dev harness only: SIGSTOPs the live recording encoder so a following
    // stop() exercises the stop-flush watchdog + temp-salvage path for real.
    bool devFreezeEncoderForTest();
    void abort();    // discard everything
    // A file this recorder's ffmpeg is still writing (a recording, a clip, a
    // session export): it holds still between writes and is not in History yet.
    bool isWriting(const QString &path) const;
    void saveInstantReplay();
    // The game being played, for the names of the files the ring writes.
    // Empty when none; the session keeps the last game seen while it ran.
    void setReplayGame(const QString &name);
    // KWin hides every window of the process that asked for a native stream,
    // so a monitor stream never shows our own record frame. While a region
    // recording's frame is up, this recorder paints it into its frames itself
    // (the replay ring beside a recording). physLocal: the framed region in
    // physical px local to `screen`; an empty rect clears it.
    void setOwnFrame(const QRect &physLocal, QScreen *screen, const QColor &accent,
                     const QColor &contrast);
    // Rebuilds the burned-in watermark from the settings (see the .cpp).
    void buildReplayStamp();
    // The recording watermark over `img`, as recordings burn it in (and Settings previews it).
    static QImage stampReplayWatermark(const Settings *settings, const QImage &img,
                                       const QString &game);
    // The next Window-source start streams this KWin window (a uuid from
    // KWinWindowGeometry::queryWindow) without asking anyone to pick one.
    // Used once, then forgotten.
    void setWindowUuid(const QString &uuid) { m_windowUuid = uuid; }
    // KWin can stream a given window: KDE, outside a sandbox, with the
    // screencast protocol granted to the installed desktop file.
    bool canStreamWindow();
    // How much a ring that keeps the whole session holds: past it the oldest
    // two seconds go, as in the short ring. Disk, at the replay encode's
    // bitrate: about 2-15 GB per hour.
    static constexpr int kSessionSeconds = 4 * 3600;

signals:
    // Portal sharing approved and the stream is live, but encoding is HELD until
    // commit(). The UI runs the countdown / start cue on this, so the share
    // dialog is resolved BEFORE the countdown and nothing leaks into the file.
    void armed();
    void started();
    void converting();
    // origin: "replay" for a clip out of the replay ring, "session" for the
    // whole ring written out when it stops (Settings::clipKeepSession), empty
    // for a recording the user started and stopped. All three produce an .mp4,
    // so the path alone cannot tell them apart, and history files them apart.
    void finished(const QString &filePath, const QString &origin = {});
    void failed(const QString &error);
    // Something went wrong but the recording goes on (an application's sound
    // could not be captured); AppContext shows it as an important toast.
    void problem(const QString &message);
    void replayExportFailed(const QString &error);
    // 0..1 while a stopped recording is converted or a replay is written out.
    // The receiver resets it on finished/failed/replayExportFailed.
    void saveProgress(qreal fraction);
    void elapsedChanged();
    void pausedChanged();

private:
    enum State { Idle, Starting, Recording, Converting };

    void onStreamReady(int fd, uint nodeId, const QSize &size, const QPoint &pos);
    // Create the ScreenCast session with the (per-monitor) restore token; used
    // by start() and by the wrong-monitor retry in onStreamReady. Tries the
    // KWin-native path first (tryOpenKWinStream), then the portal.
    void openPortalSession();
    // KWin-native zkde_screencast: true = a stream was requested (or is being
    // resolved) and the portal must NOT be opened; false = unavailable here,
    // caller continues with the portal.
    bool tryOpenKWinStream();
    // Wire created/failed/closed of a requested native stream.
    void adoptKWinStream(KWinScreencastStream *stream);
    // Interactive KWin window pick (queryWindowInfo) -> stream_window(uuid).
    void openKWinWindowStream(uint cursorMode);
    // Resolve the requested cursor mode (Hidden/Embedded/Metadata wire value,
    // shared by the portal and the KWin protocol) and arm m_cursorOverlayActive.
    // directGrab: the X11ShmGrabber source, whose frames never carry the pointer.
    uint resolveCursorMode(bool directGrab = false);
    // Attach the PipeWireGrabber to a negotiated stream. fd = the portal's
    // OpenPipeWireRemote fd, or -1 for the KWin-native path (default daemon).
    void attachStream(int fd, uint nodeId);
    // X11 session: skip the portal entirely and grab the target monitor with an
    // X11ShmGrabber (chosen at runtime when qApp is on the xcb QPA). The grabber
    // plays the role of the monitor stream, so beginEncoding/sampleFrame crop and
    // composite exactly as on the Wayland path.
    void openX11Session();
    // Wire the shared grabber signals (formatReady/streamError/cursorShapeChanged)
    // and start the input-capture overlays. Backend-agnostic: both grabbers call
    // this before their own start(). Does NOT construct or start the grabber.
    void wireGrabber(IScreenGrabber *grabber);
    void beginEncoding(const QSize &streamSize);
    void sampleFrame();
    void startClickCapture();
    void stopClickCapture();
    void startKeyCapture();
    void stopKeyCapture();
    // Draws the pointer/halo/ripples and the keystroke badge into a copy of
    // `encoded` and returns it, or returns `encoded` untouched when there is
    // nothing to draw.
    QByteArray compositeCursorOverlay(const QByteArray &encoded, qint64 nowNs);
    // If the user paused during the recording, excise those wall-clock spans
    // from the intermediate (video + audio together) before conversion, then run
    // `thenConvert`. With no pauses it calls `thenConvert` straight away.
    void maybeExcisePauses(std::function<void()> thenConvert);
    void convertToGif();                                     // pass 1: palettegen
    void convertToGifRender(int fps, const QString &paletteUse); // pass 2: paletteuse
    void convertVideo();          // resolves the encoder off-thread, then…
    void convertVideoWith(const QString &encoder); // …builds and runs ffmpeg
    void cleanup();
    void fail(const QString &msg);
    void stopWatchdogTick();

    Settings *m_settings;
    bool m_holdForCommit = false; // wait for commit() before encoding
    bool m_armed = false;         // stream live, waiting for commit()
    bool m_committed = false;     // commit() received; encoding may proceed
    QSize m_heldStreamSize;       // stream size stashed while holding
    bool m_probeWarmed = false; // ffmpeg encoder probe kicked off once
    bool m_hwProbeWarmed = false; // ...and the hardware encoder probes too
    QFutureWatcher<void> m_probeWatcher; // gates beginEncoding until the probe warms
    ScreenCastSession *m_session = nullptr;
    IScreenGrabber *m_grabber = nullptr;
    QProcess *m_ffmpeg = nullptr;
    QProcess *m_converter = nullptr;
    // One pw-record per application stream, each into its own FIFO (paths
    // below, same order). At most kMaxAppStreams of each.
    QList<QProcess *> m_appAudio;
    // System audio and microphone inputs of m_ffmpeg. Released once that
    // ffmpeg has exited, never at stop(): the encoder still reads them while
    // it drains, and an input ending early would cut the file (-shortest).
    std::vector<std::unique_ptr<AudioCapture>> m_audioCaptures;
    QTimer m_sampler;
    QTimer m_maxTimer;
    QElapsedTimer m_elapsed;
    QTimer m_elapsedTick;
    // Stop-flush watchdog (see stop()): kills a recording encoder whose drain
    // makes no progress, so a wedged ffmpeg can't hold "Encoding…" forever.
    QTimer m_stopWatchdog;
    qint64 m_stallBytes = -1; // last observed bytesToWrite()
    qint64 m_stallSize = -1;  // last observed temp file size
    int m_stallMs = 0;        // how long both have been frozen
    bool m_stopKillSent = false; // stage 1 (SIGKILL) done; next stall = never-reaped child

    State m_state = Idle;
    Output m_output = Gif;
    SourceType m_source = Screen;
    bool m_hasAudio = false; // audio captured into the temp (video only)
    // The MP4 temp already holds the final H.264 from a hardware encoder:
    // conversion only remuxes it (no lossless intermediate, no second encode).
    bool m_liveEncoded = false;
    // One name per recorded audio track, in stream order; empty when the
    // sources were mixed into one stream (which no single name describes).
    QStringList m_audioTrackTitles;
    bool m_paused = false;
    qint64 m_pauseStartMs = 0;   // m_elapsed.elapsed() when the current pause began
    qint64 m_pausedTotalMs = 0;  // accumulated paused wall-clock (excluded from the readout)
    qint64 m_maxRemainingMs = 0; // max-duration budget held across a pause
    QVector<QPair<qint64, qint64>> m_pauseIntervals; // completed [startMs,endMs] spans to excise
    int m_fps = 15;
    qint64 m_framesWritten = 0; // wall-clock pacing (see sampleFrame)
    qint64 m_videoOriginMs = -1; // m_elapsed of the first frame: t=0 of the file
    qint64 m_lastPtsMs = -1;     // last frame timestamp written (kept strictly rising)
    QRect m_crop;
    QRect m_encodeCrop;
    QSize m_streamSize;
    QSize m_encodeSize;
    QPointer<QScreen> m_targetScreen;
    qreal m_streamScale = 0; // the overlay's real output scale, 0 = unknown
    bool m_monitorRetryDone = false; // one wrong-monitor self-heal per start()
    // KWin-native screencast (zkde_screencast). m_kwinCast binds the global
    // once and is reused across recordings; m_kwinStream is per-recording.
    // m_nativeStream marks the active recording as native: Region streams
    // arrive pre-cropped (skip the ffmpeg crop + geometry checks) and the
    // grabber connects to the default PipeWire daemon (fd -1).
    KWinScreencasting *m_kwinCast = nullptr;
    KWinScreencastStream *m_kwinStream = nullptr;
    bool m_nativeStream = false;
    QByteArray m_lastFrame;
    quint64 m_lastSampledSeq = 0; // grabber seq of m_lastFrame (skip re-crop when unchanged)
    // A held frame is resent at most this far apart (sampleFrame).
    static constexpr int kHoldKeepaliveMs = 250;
    bool m_holdDirty = true; // something drawn on the held frame changed since the last write

    // Cursor overlay. Only live when the portal granted CursorMetadata: in that
    // mode the compositor stops painting the pointer into the stream, so
    // m_cursorOverlay is what puts it back - alongside the halo and ripples.
    // m_lastFrame stays CLEAN (the overlay is composited into a separate
    // buffer): it is the sample-and-hold source, and baking a halo into it
    // would freeze that halo in place on every held frame.
    bool m_cursorOverlayActive = false;
    CursorOverlayPainter m_cursorOverlay;
    CursorSmoother m_cursorSmoother;
    ClickCapture *m_clicks = nullptr;
    // Keystroke badge (screenkey-style). Independent of the cursor overlay:
    // it works in every cursor mode (the badge draws over the frame whether
    // the compositor embedded the pointer or not). Active only when the
    // setting is on AND libinput access was actually granted.
    bool m_keystrokeOverlayActive = false;
    KeystrokeOverlayPainter m_keystrokes;
    KeyCapture *m_keys = nullptr;
    std::function<QPair<QColor, QColor>()> m_keystrokeTheme;
    QByteArray m_overlayFrame;   // scratch buffer for the composited frame
    QString m_tempPath;
    QString m_palettePath;
    QString m_outPath;
    QStringList m_audioFifoPaths;
    QString m_replayDir;
    QString m_replaySnapshotDir;
    QString m_replayExportPath;
    QProcess *m_replayExporter = nullptr;
    QFutureWatcher<QStringList> *m_replaySnapshot = nullptr; // copy phase of a replay save
    int m_replayWrap = 0;          // segment_wrap of the running ring
    int m_replayRingSeconds = 0;   // see replayRingSeconds()
    bool m_keepSession = false;    // this ring keeps the whole session
    // Session segments reported as kept where they lay (their rename failed):
    // no ring start may sweep them. Durable through a marker file inside the
    // folder; this list covers a folder the marker could not be written to.
    QStringList m_keptInPlace;
    // Bumped by abort() only: a clip snapshot copy still running then must not
    // start its export, while a normal stop lets a requested Save finish.
    quint64 m_aborts = 0;
    QString keepFailedSession(const QString &dir);
    QString m_replayGame;          // see setReplayGame
    QString m_sessionGame;
    QString m_windowUuid;
    // The window was named by Unisic (a game's), not picked: a portal fallback
    // must then show its picker, never replay the window a stored token names.
    bool m_windowNamed = false;
    // Bumped by cleanup(): a KWin window pick still pending from a stopped
    // attempt must not feed the next one that reached Starting meanwhile.
    quint64 m_attempt = 0;
    // The replay watermark, rendered once per ring and cropped to its own
    // pixels so each frame blends only that rectangle.
    QImage m_replayStamp;
    QPoint m_replayStampAt;
    // setOwnFrame(), and the monitor a native full-screen stream shows.
    QRect m_ownFrame;
    QPointer<QScreen> m_ownFrameScreen;
    QColor m_ownFrameAccent;
    QColor m_ownFrameContrast;
    QPointer<QScreen> m_castScreen;
    QRectF ownFrameInEncoded(qreal *unit) const;
    qint64 m_convertTotalMs = 0;   // recorded length, for conversion progress
    qreal m_progressFrom = 0;      // where the next conversion pass starts on the bar
    // Adds the ffmpeg "-progress pipe:1" reader to p (call before start): maps
    // out_time over totalMs onto [from, to] of saveProgress. Errors stay on stderr.
    void watchProgress(QProcess *p, qint64 totalMs, qreal from, qreal to);
    void finishReplayRing();
    void exportReplaySnapshot(const QString &snapshot, const QStringList &linked,
                              const QStringList &trackTitles, bool session = false);
    QString replayStem(const QString &kind, const QString &game) const;
    // Clips: clipSaveDirectory, else recordings. Sessions: clipSessionDirectory,
    // else the clips folder. The session ring sits hidden inside the latter.
    static QString clipDirectory(const Settings *settings);
    static QString sessionDirectory(const Settings *settings);
    static QString sessionRingBase(const Settings *settings);
};
