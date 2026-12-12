#include "GifRecorder.h"
#include "ClickCapture.h"
#include "KeyCapture.h"
#include "InputPermission.h"
#include <QHash>
#include <QPainter>
#include <QPainterPath>
#include <ctime>
#include "Settings.h"
#include "MatroskaRawStream.h"
#include "StreamGeometry.h"
#include "VideoQuality.h"
#include "capture/ScreenCastSession.h"
#include <QGuiApplication>
#include "record/IScreenGrabber.h"
#include "record/PipeWireGrabber.h"
#include "media/FfmpegUtil.h"
#include "editor/ImageEffects.h"
#include "FilenameTemplate.h"
#include "record/X11ShmGrabber.h"
#include "record/PwDump.h"
#include "capture/KWinScreencasting.h"
#include <QCursor>
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QStandardPaths>
#include <QSettings>
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QSaveFile>
#include <QRegularExpression>
#include <QUuid>
#include <QScreen>
#include <QSet>
#include <QDebug>
#include <QMutex>
#include <QtConcurrent>
#include <algorithm>
#include <climits>
#include <csignal>
#include <cstring>
#include <memory>
#include <unistd.h>
#include <sys/stat.h>

// ffmpeg probing/filters/teardown live in unisic-kit's FfmpegUtil (shared
// with Unisic Studio): encoders/encoderUsable, gifPaletteGenFilter/
// gifPaletteUseFilter, hardwareEncoderAvailable/hardwareEncoderWorks and the
// non-blocking stopProcess escalation.

// "auto" (the default) picks a hardware encoder that really works, else falls
// back to software. An explicit choice is honoured as-is - including software.
QString GifRecorder::resolvedVideoEncoder() const
{
    const QString choice = m_settings->videoEncoder();
    if (choice != QLatin1String("auto"))
        return choice;
    if (FfmpegUtil::hardwareEncoderWorks(QStringLiteral("nvenc")))
        return QStringLiteral("nvenc");
    if (FfmpegUtil::hardwareEncoderWorks(QStringLiteral("vaapi")))
        return QStringLiteral("vaapi");
    return QStringLiteral("software");
}

// The replay ring's hardware H.264 encoder ("nvenc", "vaapi", "amf", "qsv"),
// or empty for software. The ring encodes for as long as it runs, so "auto"
// takes the first that really encodes here: NVIDIA, then VAAPI (AMD and Intel
// on Linux), then AMF (AMD on Windows), then Quick Sync (Intel on Windows).
// An explicit NVENC/VAAPI choice is used only when it encodes too: a listed
// but broken encoder would stop the ring, where x264 keeps it running.
static constexpr const char *kReplayEncoders[] = {"nvenc", "vaapi", "amf", "qsv"};
static QString replayHardwareEncoder(const QString &choice)
{
    if (choice == QLatin1String("nvenc") || choice == QLatin1String("vaapi"))
        return FfmpegUtil::hardwareEncoderWorks(choice) ? choice : QString();
    if (choice != QLatin1String("auto"))
        return {};
    for (const char *id : kReplayEncoders) {
        if (FfmpegUtil::hardwareEncoderWorks(QLatin1String(id)))
            return QLatin1String(id);
    }
    return {};
}

GifRecorder::GifRecorder(Settings *settings, QObject *parent)
    : QObject(parent), m_settings(settings)
{
    m_sampler.setTimerType(Qt::PreciseTimer);
    connect(&m_sampler, &QTimer::timeout, this, &GifRecorder::sampleFrame);
    m_maxTimer.setSingleShot(true);
    connect(&m_maxTimer, &QTimer::timeout, this, &GifRecorder::stop);
    // 1 s - the elapsed clock displays whole seconds (sidebar pill, REC
    // badge), so ticking 4x/s only woke the GUI thread three extra times per
    // second for identical text, recording-long, even with the window hidden.
    m_elapsedTick.setInterval(1000);
    m_elapsedTick.setTimerType(Qt::CoarseTimer);
    connect(&m_elapsedTick, &QTimer::timeout, this, &GifRecorder::elapsedChanged);
    m_stopWatchdog.setInterval(5000);
    m_stopWatchdog.setTimerType(Qt::CoarseTimer);
    connect(&m_stopWatchdog, &QTimer::timeout, this, &GifRecorder::stopWatchdogTick);
}

GifRecorder::~GifRecorder()
{
    // The copy worker writes into the snapshot dir; join it before the
    // members it reports to go away.
    if (m_replaySnapshot) {
        m_replaySnapshot->future().cancel();
        m_replaySnapshot->waitForFinished();
        // Its finished handler, which hands the copy to an export, never runs now.
        QDir(m_replaySnapshotDir).removeRecursively();
        m_replaySnapshotDir.clear();
    }
    abort();
    // A session export still running at quit: its half-written file goes, but
    // its segments are the only copy of the session, so they are moved out of
    // the name the next ring start sweeps, as a failed export does. An export
    // that had already ended well keeps its file and drops the segments.
    for (QProcess *p : findChildren<QProcess *>(Qt::FindDirectChildrenOnly)) {
        const QString dir = p->property("sessionDir").toString();
        if (dir.isEmpty())
            continue;
        const QString out = p->property("sessionOut").toString();
        p->disconnect(this);
        p->kill();
        p->waitForFinished(3000);
        if (p->exitStatus() == QProcess::NormalExit && p->exitCode() == 0) {
            QDir(dir).removeRecursively();
            continue;
        }
        QFile::remove(out);
        qWarning() << "Session export interrupted by quit, its segments are kept in"
                   << keepFailedSession(dir);
    }
}

static const QString kKeptMarker = QStringLiteral("unisic-kept-session");

static bool isKeptSession(const QString &dir)
{
    return QFileInfo::exists(dir + QLatin1Char('/') + kKeptMarker);
}

// Moves a session's segments out of every name a ring start sweeps and says
// where they now are; a failed rename leaves them in place, marked kept.
QString GifRecorder::keepFailedSession(const QString &dir)
{
    const QString kept = QFileInfo(dir).path() + QLatin1Char('/') + QCoreApplication::applicationName()
                         + QStringLiteral("-failed-session-") + QUuid::createUuid().toString(QUuid::WithoutBraces);
    if (QDir().rename(dir, kept))
        return kept;
    QFile marker(dir + QLatin1Char('/') + kKeptMarker);
    if (!marker.open(QIODevice::WriteOnly))
        m_keptInPlace << dir;
    return dir;
}

bool GifRecorder::isWriting(const QString &path) const
{
    const QString file = QFileInfo(path).canonicalFilePath();
    if (file.isEmpty())
        return false;
    QStringList outs{m_outPath, m_replayExportPath};
    for (QProcess *p : findChildren<QProcess *>(Qt::FindDirectChildrenOnly))
        outs << p->property("sessionOut").toString();
    return std::ranges::any_of(outs, [&file](const QString &out) {
        return !out.isEmpty() && QFileInfo(out).canonicalFilePath() == file;
    });
}

void GifRecorder::watchProgress(QProcess *p, qint64 totalMs, qreal from, qreal to)
{
    p->setProcessChannelMode(QProcess::SeparateChannels);
    emit saveProgress(from);
    // Read even without a length: an unread stdout pipe fills and stalls ffmpeg.
    connect(p, &QProcess::readyReadStandardOutput, this, [this, p, totalMs, from, to] {
        while (p->canReadLine()) {
            const QByteArray line = p->readLine().trimmed();
            if (totalMs > 0 && line.startsWith("out_time_us=")) {
                const qreal done = qBound(0.0, line.mid(12).toLongLong() / (totalMs * 1000.0), 1.0);
                emit saveProgress(from + (to - from) * done);
            }
        }
    });
}

static QString restoreTokenKey(GifRecorder::SourceType source, QScreen *screen)
{
    if (source == GifRecorder::Window)
        return QStringLiteral("record/portalRestoreTokenWindow");
    // Region: per-monitor token. A restore token silently replays the monitor
    // it was created with - reusing one recorded on another screen streams the
    // WRONG monitor and the region crop lands elsewhere (dual-monitor bug).
    if (source == GifRecorder::Region && screen && !screen->name().isEmpty())
        return QStringLiteral("record/portalRestoreTokenMonitor@") + screen->name();
    return QStringLiteral("record/portalRestoreTokenMonitor");
}

int GifRecorder::elapsedSeconds() const
{
    if (!m_elapsed.isValid())
        return 0;
    // The readout shows RECORDED time, not wall-clock: it freezes at the moment
    // of a pause and excludes every completed pause, matching the final file
    // (which has the paused spans excised).
    const qint64 base = m_paused ? m_pauseStartMs : m_elapsed.elapsed();
    return int(qMax<qint64>(0, base - m_pausedTotalMs) / 1000);
}

void GifRecorder::togglePause()
{
    if (m_paused) {
        if (m_state != Recording)
            return;
        const qint64 now = m_elapsed.elapsed();
        m_pauseIntervals.append({m_pauseStartMs, now});
        m_pausedTotalMs += now - m_pauseStartMs;
        m_paused = false;
        m_elapsedTick.start();
        if (m_maxRemainingMs > 0) {
            m_maxTimer.start(int(m_maxRemainingMs));
            m_maxRemainingMs = 0;
        }
        emit pausedChanged();
        emit elapsedChanged();
    } else {
        if (!canPause())
            return;
        m_paused = true;
        m_pauseStartMs = m_elapsed.elapsed();
        // Freeze the recorded-time readout and hold the max-duration budget so a
        // long pause can't trip the auto-stop.
        m_elapsedTick.stop();
        if (m_maxTimer.isActive()) {
            // remainingTime() truncates to int ms and reads 0 for an overdue-but-
            // undispatched timer; clamp so resume still re-arms (and immediately
            // trips the already-exhausted budget) instead of losing the auto-stop.
            m_maxRemainingMs = qMax(1, m_maxTimer.remainingTime());
            m_maxTimer.stop();
        }
        emit pausedChanged();
        emit elapsedChanged();
    }
}

void GifRecorder::start(Output output, SourceType source, const QRect &cropPhysical, QScreen *screen,
                        bool holdForCommit, qreal streamScale)
{
    if (m_state != Idle)
        return;
    // Sweep temp intermediates orphaned by a crash/SIGKILL (multi-GB each in
    // ~/.cache/unisic) once, here rather than in the constructor: one-shot CLI
    // invocations (--export-settings etc.) construct a recorder but never
    // record, and sweeping there would unlink the *live* temp of a concurrent
    // recording instance that shares the cache dir.
    // Once per PROCESS, not per recorder: the replay ring and a recording run
    // side by side, and the second one's first start would unlink the live
    // files of the first.
    static bool orphansSwept = false;
    if (!orphansSwept) {
        orphansSwept = true;
        QDir cache(QStandardPaths::writableLocation(QStandardPaths::CacheLocation));
        const QStringList stale = cache.entryList({QStringLiteral("unisic-rec-*")}, QDir::Files);
        for (const QString &f : stale)
            cache.remove(f);
        // A FIFO is not QDir::Files - the audio pipe orphaned by a hard crash
        // needs QDir::System to match; replay snapshot dirs are directories.
        const QStringList staleFifos = cache.entryList({QStringLiteral("unisic-audio-*.fifo")},
                                                       QDir::System);
        for (const QString &f : staleFifos)
            cache.remove(f);
        const QStringList staleSaves = cache.entryList({QStringLiteral("unisic-replay-save-*")},
                                                       QDir::Dirs | QDir::NoDotAndDotDot);
        for (const QString &d : staleSaves)
            QDir(cache.filePath(d)).removeRecursively();
    }
    // Warm the ffmpeg encoder probe off the GUI thread while the portal
    // dialog / stream negotiation runs - without this the first beginEncoding
    // blocks the UI for up to 5 s on the synchronous "ffmpeg -encoders"
    // round-trip. Keep the watcher so beginEncoding can gate on it (a portal
    // restore token can beat the warm-up) instead of touching the blocking
    // magic-static on the GUI thread. One-shot CLI invocations never reach
    // start(), so the global pool never holds process exit for the probe.
    // The hardware probes are warmed on the first MP4 or replay start even
    // when an earlier GIF start warmed the rest: one recorder serves all three
    // formats.
    const bool warmHw = (output == Mp4 || output == Replay) && !m_hwProbeWarmed;
    if (!m_probeWarmed || warmHw) {
        m_probeWarmed = true;
        m_hwProbeWarmed = m_hwProbeWarmed || warmHw;
        m_probeWatcher.setFuture(QtConcurrent::run([warmHw] {
            (void)FfmpegUtil::encoders();
            (void)FfmpegUtil::supportsShortestBufDuration();
            (void)FfmpegUtil::inputThreadQueueSize(2);
            // The replay ring and MP4 ask these on the GUI thread
            // (beginEncoding); a cold probe there would block it for up to
            // 8 s each. All of them, so a later encoder setting finds its
            // answer cached.
            if (warmHw) {
                for (const char *id : kReplayEncoders)
                    (void)FfmpegUtil::hardwareEncoderWorks(QLatin1String(id));
            }
        }));
    }
    m_state = Starting;
    m_holdForCommit = holdForCommit;
    m_armed = false;
    m_committed = false;
    m_heldStreamSize = QSize();
    m_output = output;
    m_keepSession = output == Replay && m_settings->clipKeepSession();
    m_sessionGame = m_replayGame;
    m_source = source;
    m_crop = (source == Region) ? cropPhysical : QRect();
    m_streamScale = streamScale;
    m_encodeCrop = {};
    m_encodeSize = {};
    m_targetScreen = screen;
    m_lastFrame.clear();
    m_lastSampledSeq = 0;
    m_holdDirty = true;
    m_monitorRetryDone = false;
    m_nativeStream = false;
    m_castScreen = nullptr;

    // BOTH grabbers are compiled in; which one runs is a per-SESSION choice, not
    // a build one. X11 session: the ScreenCast portal has no working path there,
    // so grab the monitor directly with XShm; Windows has no portal at all and
    // grabs the same way (DXGI, X11ShmGrabber_win.cpp). Window source is not
    // offered on either, so it still falls through to the portal (which will
    // just fail there).
    if (m_source != Window && X11ShmGrabber::isAvailable()) {
        openX11Session();
        return;
    }
    openPortalSession();
}

// CLOCK_MONOTONIC now, in ns - the one clock shared by PipeWire frame pts,
// CursorSample::tMonoNs and libinput's click timestamps.
static qint64 monoNowNs()
{
    struct timespec ts = {};
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return qint64(ts.tv_sec) * 1000000000LL + ts.tv_nsec;
}

QScreen *GifRecorder::screenWithoutOwnWindows() const
{
    if (m_source != Screen)
        return nullptr;
    // Runtime, not #ifdef: shared code stays free of platform blocks (AGENTS.md).
    if (QGuiApplication::platformName() == QLatin1String("windows"))
        return m_targetScreen.data();
    return m_nativeStream ? m_castScreen.data() : nullptr;
}

void GifRecorder::setOwnFrame(const QRect &physLocal, QScreen *screen, const QColor &accent,
                              const QColor &contrast)
{
    m_ownFrame = screen ? physLocal : QRect();
    m_holdDirty = true;
    m_ownFrameScreen = screen;
    m_ownFrameAccent = accent;
    m_ownFrameContrast = contrast;
}

// The own frame's region in encoded-frame px, and one logical px in the same
// units. Empty unless this is a native monitor stream of the framed screen:
// through the portal, on X11 or over a window stream the real frame is either
// in the picture already or not part of it.
QRectF GifRecorder::ownFrameInEncoded(qreal *unit) const
{
    if (m_ownFrame.isEmpty() || !m_nativeStream || m_source != Screen || !m_castScreen
        || m_castScreen != m_ownFrameScreen || m_streamSize.isEmpty())
        return {};
    const qreal dpr = m_castScreen->devicePixelRatio();
    const qreal physW = m_castScreen->geometry().width() * dpr;
    if (physW <= 0)
        return {};
    const qreal s = m_streamSize.width() / physW;
    *unit = dpr * s;
    return QRectF(m_ownFrame.x() * s, m_ownFrame.y() * s, m_ownFrame.width() * s,
                  m_ownFrame.height() * s)
        .translated(-QPointF(m_encodeCrop.topLeft()));
}

QByteArray GifRecorder::compositeCursorOverlay(const QByteArray &encoded, qint64 nowNs)
{
    const bool wantCursor = m_cursorOverlayActive && m_cursorOverlay.hasContent(nowNs);
    const bool wantKeys = m_keystrokeOverlayActive && m_keystrokes.hasContent(nowNs);
    const bool wantStamp = !m_replayStamp.isNull();
    qreal unit = 1;
    const QRectF ownFrame = ownFrameInEncoded(&unit);
    if (encoded.isEmpty() || (!wantCursor && !wantKeys && !wantStamp && ownFrame.isEmpty()))
        return encoded;

    // The frames are kept in the stream's native byte order (see
    // PipeWireGrabber::pixelFormat) - wrap them in the QImage format whose
    // in-memory bytes match, so nothing has to be swizzled per frame.
    const QString pf = m_grabber ? m_grabber->pixelFormat() : QString();
    QImage::Format fmt;
    if (pf == QLatin1String("bgra"))      fmt = QImage::Format_ARGB32;
    else if (pf == QLatin1String("bgr0")) fmt = QImage::Format_RGB32;
    else if (pf == QLatin1String("rgba")) fmt = QImage::Format_RGBA8888;
    else if (pf == QLatin1String("rgb0")) fmt = QImage::Format_RGBX8888;
    else return encoded;   // unknown order: ship the frame rather than corrupt it

    const qsizetype need = qsizetype(m_encodeSize.width()) * m_encodeSize.height() * 4;
    if (encoded.size() != need)
        return encoded;

    // Composite into a REUSED scratch buffer: resize only when the geometry
    // changes, so a 4K recording does not realloc ~33 MB every sample.
    // QProcess may still hold the previous frame (shallow write): a fresh buffer
    // then, since writing into a shared one would first deep-copy it.
    if (m_overlayFrame.size() != need || !m_overlayFrame.isDetached())
        m_overlayFrame = QByteArray(need, Qt::Uninitialized);
    memcpy(m_overlayFrame.data(), encoded.constData(), size_t(need));

    QImage img(reinterpret_cast<uchar *>(m_overlayFrame.data()),
               m_encodeSize.width(), m_encodeSize.height(),
               m_encodeSize.width() * 4, fmt);
    QPainter p(&img);
    if (!ownFrame.isEmpty()) {
        // RecordBorder.qml's look: a 3 px accent band outside the region with
        // a 1 px contrast line on each side, in logical px scaled to the stream.
        const auto band = [&p](const QRectF &outer, qreal w, const QColor &c) {
            QPainterPath ring;
            ring.addRect(outer);
            ring.addRect(outer.adjusted(w, w, -w, -w));
            p.fillPath(ring, c);
        };
        const qreal bw = 3 * unit;
        band(ownFrame.adjusted(-bw - unit, -bw - unit, bw + unit, bw + unit), unit, m_ownFrameContrast);
        band(ownFrame.adjusted(-bw, -bw, bw, bw), bw, m_ownFrameAccent);
        band(ownFrame.adjusted(-unit, -unit, unit, unit), unit, m_ownFrameContrast);
    }
    if (wantStamp)
        p.drawImage(m_replayStampAt, m_replayStamp);
    if (wantCursor)
        m_cursorOverlay.paint(p, nowNs);
    if (wantKeys)
        m_keystrokes.paint(p, nowNs);
    p.end();
    return m_overlayFrame;
}

void GifRecorder::startClickCapture()
{
    if (!m_settings->cursorClickRipple() || !m_cursorOverlay.style().ripple || m_clicks)
        return;
    // Reading global pointer buttons needs access to /dev/input, i.e. the
    // `input` group. Most desktop users are NOT in it, so this has to be a
    // graceful degrade to halo-only, never an error: the ripple is a garnish,
    // the recording is the point.
    if (InputPermission::probe() != InputPermission::Available)
        return;
    m_clicks = new ClickCapture(this);
    connect(m_clicks, &ClickCapture::buttonEvent, this,
            [this](qint64 tUsec, int button, bool pressed) {
                Q_UNUSED(button)
                if (!pressed || m_paused)
                    return;
                // libinput reports microseconds; everything else here is ns.
                m_cursorOverlay.addClick(tUsec * 1000LL);
            });
    m_clicks->start();
}

void GifRecorder::stopClickCapture()
{
    if (!m_clicks)
        return;
    m_clicks->stop();
    m_clicks->deleteLater();
    m_clicks = nullptr;
}

void GifRecorder::startKeyCapture()
{
    const bool wanted = m_output == Replay ? m_settings->clipKeystrokes() : m_settings->recordKeystrokes();
    if (!wanted || m_keys)
        return;
    // Same access story as clicks: /dev/input needs the `input` group, and
    // most desktop users are not in it - degrade to no badge, never an error.
    if (InputPermission::probe() != InputPermission::Available)
        return;
    m_keystrokes.reset();
    if (m_keystrokeTheme) {
        KeystrokeOverlayPainter::Style st = m_keystrokes.style();
        const QPair<QColor, QColor> colors = m_keystrokeTheme();
        if (colors.first.isValid())
            st.badgeBg = colors.first;
        if (colors.second.isValid())
            st.badgeText = colors.second;
        m_keystrokes.setStyle(st);
    }
    m_keys = new KeyCapture(this);
    connect(m_keys, &KeyCapture::keyEvent, this,
            [this](qint64 tUsec, quint32 code, bool pressed) {
                // Paused spans are excised later - a badge armed during one
                // would pop in fully faded mid-recording. Releases still pass
                // so a modifier held across the pause can't stick on the badge.
                if (m_paused && pressed)
                    return;
                // libinput reports microseconds; everything else here is ns.
                m_keystrokes.keyEvent(code, pressed, tUsec * 1000LL);
            });
    m_keys->start();
    m_keystrokeOverlayActive = true;
}

void GifRecorder::stopKeyCapture()
{
    m_keystrokeOverlayActive = false;
    if (!m_keys)
        return;
    m_keys->stop();
    m_keys->deleteLater();
    m_keys = nullptr;
}

// The one cursor-mode wish, shared verbatim by the portal's cursor_mode and
// KWin's zkde_screencast pointer enum (same wire values). Highlighting the
// pointer means asking for Metadata, which STOPS the compositor drawing the
// pointer into the stream - from then on m_cursorOverlay is the only thing
// that draws it. Metadata is optional in the portal spec and an unsupported
// mode fails SelectSources outright, so a portal without it silently degrades
// to the plain embedded cursor rather than killing the recording (KWin's own
// protocol always understands Metadata - the probe only gates the portal).
// A direct grab (X11 session, Windows) never has the pointer in its frames and
// always delivers it as data, so it needs no probe, and the overlay is its only
// pointer even with the highlight off.
uint GifRecorder::resolveCursorMode(bool directGrab)
{
    m_cursorOverlayActive = false;
    uint cursorMode = m_settings->includeCursor()
                          ? uint(ScreenCastSession::CursorMode::Embedded)
                          : uint(ScreenCastSession::CursorMode::Hidden);
    if (m_settings->includeCursor() && m_settings->cursorHighlight()) {
        if (directGrab || m_nativeStream
            || (ScreenCastSession::availableCursorModes()
                & uint(ScreenCastSession::CursorMode::Metadata))) {
            cursorMode = uint(ScreenCastSession::CursorMode::Metadata);
            m_cursorOverlayActive = true;
        } else {
            qWarning() << "GifRecorder: portal has no metadata cursor mode,"
                          " recording with the plain embedded cursor";
        }
    }

    // The overlay draws the system cursor 1:1 with a halo and click ripples.
    // Pointer size / custom images / glide are deliberately NOT here - that
    // styling is Unisic Studio's job; a recorder keeps the pointer true to the
    // desktop. The pointer is smoothed only to kill the raw metadata jitter,
    // using CursorSmoother's default (Studio-tuned) parameters.
    CursorOverlayPainter::Style style;
    style.highlight = m_settings->cursorHighlightHalo();
    style.highlightColor = QColor(m_settings->cursorHighlightColor());
    style.ripple = m_settings->cursorClickRipple();
    if (directGrab && m_settings->includeCursor() && !m_cursorOverlayActive) {
        // Highlight off: the bare pointer the compositor embeds on the portal
        // path, so no halo and no ripples either.
        style.highlight = false;
        style.ripple = false;
        m_cursorOverlayActive = true;
    }
    m_cursorOverlay.setStyle(style);
    m_cursorOverlay.reset();
    m_cursorSmoother = CursorSmoother();
    return cursorMode;
}

// KWin-native screencast: the app names the source, KWin answers with a
// PipeWire node id on the DEFAULT session daemon - no share dialog, no restore
// token. Returns false when the interface is unavailable at RUNTIME (not KWin,
// or the installed desktop file lacks
// X-KDE-Wayland-Interfaces=zkde_screencast_unstable_v1) - the caller then opens
// the portal. A stream-level failure AFTER a successful request also retries
// via the portal once, mirroring KWinScreenShot2's auth fallback for
// screenshots.
bool GifRecorder::tryOpenKWinStream()
{
    if (!m_kwinCast)
        m_kwinCast = new KWinScreencasting(this);
    if (!m_kwinCast->isAvailable())
        return false;
    if (m_source == Region && !m_kwinCast->regionStreamsSupported())
        return false; // pre-Plasma-6 protocol: portal + ffmpeg crop still works

    m_nativeStream = true;
    const auto mode = KWinScreencasting::CursorMode(resolveCursorMode());

    KWinScreencastStream *stream = nullptr;
    if (m_source == Region && m_targetScreen) {
        // The overlay's crop is PHYSICAL pixels local to its screen; the
        // protocol wants GLOBAL logical coordinates. toAlignedRect rounds
        // OUTWARD so a fractional-scale edge can never shave the selection.
        // Scaling must be the REAL output scale for native pixels: the
        // screen's DPR is 2 on a 1.5x output and recorded 459x191 logical as
        // 918x382 instead of 688x286.
        const qreal dpr = m_targetScreen->devicePixelRatio();
        const QRectF logical(m_targetScreen->geometry().x() + m_crop.x() / dpr,
                             m_targetScreen->geometry().y() + m_crop.y() / dpr,
                             m_crop.width() / dpr, m_crop.height() / dpr);
        stream = m_kwinCast->createRegionStream(logical.toAlignedRect(),
                                                m_streamScale > 0 ? m_streamScale : dpr, mode);
    } else if (m_source == Window && !m_windowUuid.isEmpty()) {
        m_windowNamed = true;
        stream = m_kwinCast->createWindowStream(std::exchange(m_windowUuid, QString()), mode);
    } else if (m_source == Window) {
        // Interactive pick: KWin's own click-a-window mode resolves the uuid.
        openKWinWindowStream(mode);
        return true;
    } else {
        // Full screen: the explicit target, else the monitor under the
        // cursor - with one monitor that is simply the only one, with more it
        // records where the user is working, no dialog either way.
        QScreen *screen = m_targetScreen ? m_targetScreen.data()
                                         : QGuiApplication::screenAt(QCursor::pos());
        if (!screen)
            screen = QGuiApplication::primaryScreen();
        stream = m_kwinCast->createOutputStream(screen, mode);
        m_castScreen = screen;
    }
    if (!stream) {
        m_nativeStream = false;
        return false; // let the portal handle it
    }
    adoptKWinStream(stream);
    return true;
}

// Wire the created/failed/closed answers of a requested native stream.
void GifRecorder::adoptKWinStream(KWinScreencastStream *stream)
{
    m_kwinStream = stream;
    connect(stream, &KWinScreencastStream::created, this, [this](quint32 nodeId) {
        if (m_state != Starting)
            return;
        attachStream(-1, nodeId);
    });
    connect(stream, &KWinScreencastStream::failed, this, [this](const QString &error) {
        if (m_state != Starting)
            return;
        // Native refusal (permission revoked mid-flight, protocol error):
        // fall back to the portal once rather than failing the recording.
        qWarning() << "KWin screencast stream failed:" << error << "- falling back to the portal";
        delete m_kwinStream;
        m_kwinStream = nullptr;
        m_nativeStream = false;
        if (!m_monitorRetryDone) {
            m_monitorRetryDone = true;
            openPortalSession();
        } else {
            fail(error);
        }
    });
    connect(stream, &KWinScreencastStream::closed, this, [this] {
        // The compositor ended the cast (output unplugged, window closed):
        // finalize what we have - same semantics as the portal's sessionClosed.
        if (m_state == Recording)
            stop();
        else if (m_state == Starting)
            fail(tr("Screen sharing was stopped"));
    });
}

// KWin's interactive window pick (org.kde.KWin queryWindowInfo): the cursor
// becomes a picker, the clicked window's uuid feeds stream_window. Escape
// cancels with an error reply - treated as a cancelled recording, not a
// portal fallback (the portal would only re-ask with its own picker).
void GifRecorder::openKWinWindowStream(uint cursorMode)
{
    QDBusMessage msg = QDBusMessage::createMethodCall(
        QStringLiteral("org.kde.KWin"), QStringLiteral("/KWin"),
        QStringLiteral("org.kde.KWin"), QStringLiteral("queryWindowInfo"));
    QDBusPendingCall call = QDBusConnection::sessionBus().asyncCall(msg, 60000);
    auto *watcher = new QDBusPendingCallWatcher(call, this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this,
            [this, cursorMode, attempt = m_attempt](QDBusPendingCallWatcher *w) {
                w->deleteLater();
                if (m_state != Starting || attempt != m_attempt)
                    return;
                QDBusPendingReply<QVariantMap> reply = *w;
                const QString uuid = reply.isValid()
                                         ? reply.value().value(QStringLiteral("uuid")).toString()
                                         : QString();
                if (uuid.isEmpty()) {
                    fail(tr("No window was picked"));
                    return;
                }
                KWinScreencastStream *stream =
                    m_kwinCast->createWindowStream(uuid, KWinScreencasting::CursorMode(cursorMode));
                if (!stream) {
                    fail(tr("Failed to start the window recording"));
                    return;
                }
                adoptKWinStream(stream);
            });
}

void GifRecorder::openPortalSession()
{
    // KDE first: the compositor-native path needs no share dialog and no
    // restore token - the app names the source itself (Spectacle's model).
    if (!m_monitorRetryDone && tryOpenKWinStream())
        return;

    m_session = new ScreenCastSession(this);
    connect(m_session, &ScreenCastSession::ready, this, &GifRecorder::onStreamReady);
    connect(m_session, &ScreenCastSession::failed, this, [this](const QString &e) { fail(e); });
    connect(m_session, &ScreenCastSession::sessionClosed, this, [this] {
        // Sharing stopped from the system UI: finalize what we have.
        if (m_state == Recording)
            stop();
        else if (m_state == Starting)
            fail(tr("Screen sharing was stopped"));
    });
    connect(m_session, &ScreenCastSession::restoreTokenChanged, this, [this](const QString &token) {
        // A window Unisic named (a game's) is not the user's pick: keep the
        // manual Window recording's token out of its reach.
        if (m_source == Window && m_windowNamed)
            return;
        const QString key = restoreTokenKey(m_source, m_targetScreen);
        if (token.isEmpty())
            m_settings->raw()->remove(key);
        else
            m_settings->raw()->setValue(key, token);
    });
    const ScreenCastSession::CursorMode cursorMode =
        ScreenCastSession::CursorMode(resolveCursorMode());


    // Window source → portal WINDOW picker; otherwise a monitor.
    // Full-screen recording on a multi-monitor setup: do NOT send the stored
    // restore token. The system share dialog is the screen selector, and a
    // token suppresses it while silently replaying whatever was picked when it
    // was created - including an "entire workspace" share, which recorded BOTH
    // screens with no dialog to say otherwise (dual-monitor bug). With one
    // monitor there is nothing to choose, so the token keeps its silent-start
    // convenience; Region keeps its per-monitor tokens (the overlay already
    // names the target screen and onStreamReady verifies the stream).
    QString restoreToken =
        m_settings->raw()->value(restoreTokenKey(m_source, m_targetScreen)).toString();
    if ((m_source == Screen && QGuiApplication::screens().size() > 1)
        || (m_source == Window && m_windowNamed))
        restoreToken.clear();
    m_session->start(cursorMode, m_source == Window ? 2u : 1u, restoreToken);
}

void GifRecorder::commit()
{
    if (m_state != Starting || !m_armed || m_committed)
        return;
    m_committed = true;
    beginEncoding(m_heldStreamSize);
}

void GifRecorder::onStreamReady(int fd, uint nodeId, const QSize &portalSize, const QPoint &pos)
{
    // Wrong-monitor guard (dual-monitor): the region crop is LOCAL to the
    // screen it was drawn on, so a stream of a different monitor records a
    // misplaced area. Happens when a stale restore token replays a previously
    // picked monitor - or a whole-workspace share, which arrives as ONE stream
    // spanning every monitor whose position equals a primary-monitor target,
    // so the reported SIZE has to be checked too - or the user shares the
    // wrong entry in the portal dialog. StreamGeometry::streamMatchesScreen
    // tells a workspace/other-monitor stream apart from the one legitimate
    // mismatch, a fractional-scaling rescale of the right monitor.
    if (m_source == Region && m_targetScreen
        && !StreamGeometry::streamMatchesScreen(
               pos, portalSize, m_targetScreen->geometry(),
               m_targetScreen->devicePixelRatio(),
               m_targetScreen->virtualGeometry().size(),
               int(QGuiApplication::screens().size()))) {
        ::close(fd); // dup'd for us - nobody else will
        m_settings->raw()->remove(restoreTokenKey(m_source, m_targetScreen));
        m_session->disconnect(this);
        m_session->deleteLater();
        m_session = nullptr;
        if (!m_monitorRetryDone) {
            // One self-heal round: re-open without the token so the picker
            // shows and the user can share the monitor the region is on.
            m_monitorRetryDone = true;
            openPortalSession();
            return;
        }
        fail(tr("The shared screen doesn't match the one the region was selected on - pick \"%1\" in the sharing dialog")
                 .arg(m_targetScreen->name()));
        return;
    }
    attachStream(fd, nodeId);
}

// Common tail of both stream paths: wire a PipeWireGrabber onto the negotiated
// node. fd is the portal's OpenPipeWireRemote fd, or -1 on the KWin-native
// path (the grabber then connects to the default PipeWire daemon).
// Shared by both grabber backends: connect the base signals and start the
// input-capture overlays. Does not construct or start the grabber - the caller
// owns that (the start() signature differs per backend).
void GifRecorder::wireGrabber(IScreenGrabber *grabber)
{
    connect(grabber, &IScreenGrabber::formatReady, this, &GifRecorder::beginEncoding);
    // Guard by state: a streamError queued from the capture thread just before
    // stop() is still delivered during Converting (disconnect doesn't cancel
    // already-posted metacalls) and would abort the finalizing recording.
    connect(grabber, &IScreenGrabber::streamError, this, [this](const QString &e) {
        if (m_state == Starting || m_state == Recording)
            fail(e);
    });
    if (m_cursorOverlayActive) {
        // Queued by default (emitted from the capture thread).
        connect(grabber, &IScreenGrabber::cursorShapeChanged, this,
                [this](int id, const QImage &img, const QPoint &hotspot) {
                    m_cursorOverlay.setShape(id, img, hotspot);
                });
        startClickCapture();
    }
    startKeyCapture();   // independent of the cursor overlay mode
}

void GifRecorder::attachStream(int fd, uint nodeId)
{
    auto *pw = new PipeWireGrabber(this);
    m_grabber = pw;
    wireGrabber(pw);
    // Cap the negotiated stream framerate at the rate the sampler consumes so
    // the compositor throttles delivery instead of running onProcess's full-
    // frame copy at monitor refresh (most of those copies would be discarded).
    const int targetFps = qBound(1, m_output == Gif ? m_settings->gifFps()
                                                    : m_settings->videoFps(), 60);
    if (!pw->start(fd, nodeId, targetFps, m_cursorOverlayActive))
        fail(tr("Failed to connect to the PipeWire stream"));
}

void GifRecorder::openX11Session()
{
    // Pick the target monitor: the explicit target, else the screen under the
    // cursor - matching the single-monitor stream the Wayland path records.
    QScreen *scr = m_targetScreen ? m_targetScreen.data() : nullptr;
    if (!scr)
        scr = QGuiApplication::screenAt(QCursor::pos());
    if (!scr)
        scr = QGuiApplication::primaryScreen();
    if (!scr) {
        fail(tr("No screen is available to record"));
        return;
    }
    m_targetScreen = scr;
    // XShmGetImage (and DXGI/BitBlt on Windows) never grabs the pointer, so the
    // XFixes/GetCursorInfo-fed overlay is the ONLY cursor source here: it is on
    // whenever the cursor is wanted, and the highlight setting only decides
    // whether it adds the halo and ripples.
    resolveCursorMode(true);
    // Grab the WHOLE monitor and let beginEncoding apply m_crop, exactly as the
    // Wayland monitor stream - so the region crop, cursor offset and rescale
    // logic downstream are unchanged.
    const QRect rootRect = X11ShmGrabber::screenRect(scr);
    auto *x = new X11ShmGrabber(this);
    m_grabber = x;
    wireGrabber(x);
    const int targetFps = qBound(1, m_output == Gif ? m_settings->gifFps()
                                                    : m_settings->videoFps(), 60);
    if (!x->start(rootRect, targetFps, m_cursorOverlayActive))
        fail(tr("Failed to start X11 screen capture"));
}

void GifRecorder::beginEncoding(const QSize &streamSize)
{
    if (m_state != Starting)
        return;
    // The ffmpeg encoder probe (blocking magic-static, warmed off-thread in
    // start()) can lose the race to a portal restore-token fast path; defer the
    // whole setup until it finishes rather than freezing the GUI on the probe.
    // Re-entry is safe: a spurious extra call sees a non-Starting state above.
    if (m_probeWarmed && !m_probeWatcher.isFinished()) {
        connect(&m_probeWatcher, &QFutureWatcher<void>::finished, this,
                [this, streamSize, attempt = m_attempt] {
                    if (attempt == m_attempt)
                        beginEncoding(streamSize);
                }, Qt::SingleShotConnection);
        return;
    }
    // Encoder already spawned, its started signal still pending: a second
    // formatReady must not orphan it.
    if (m_ffmpeg)
        return;
    // Commit hold. The portal share dialog is resolved FIRST; reaching here means
    // it was approved and the stream is live. Announce arming (the caller runs
    // the countdown / start cue) and WAIT - encoding begins only on commit(), so
    // no countdown number and no start sound can land in the recording.
    if (m_holdForCommit && !m_committed) {
        if (!m_armed) {
            m_armed = true;
            m_heldStreamSize = streamSize;
            emit armed();
        }
        return;
    }
    if (!streamSize.isValid() || streamSize.width() < 2 || streamSize.height() < 2) {
        fail(tr("PipeWire returned an invalid stream size"));
        return;
    }
    m_streamSize = streamSize;
    QRect sourceRect(QPoint(0, 0), m_streamSize);
    QRect c = sourceRect;

    // KWin-native region streams arrive PRE-CROPPED by the compositor - the
    // stream IS the selection, so the ffmpeg crop (and the fractional-scale
    // rescale below, which compares against full-monitor sizes) must not run.
    if (m_source == Region && !m_nativeStream) {
        QRect crop = m_crop.normalized();
        if (m_targetScreen) {
            const qreal dpr = m_targetScreen->devicePixelRatio();
            const QSize expected(qRound(m_targetScreen->geometry().width() * dpr),
                                 qRound(m_targetScreen->geometry().height() * dpr));
            if (!expected.isEmpty() && expected != m_streamSize) {
                // The portal stream is the monitor at a DIFFERENT pixel size
                // than the overlay assumed (fractional scaling on GNOME, or a
                // logically-sized stream). Rescale the crop by the ratio
                // instead of recording a misplaced region.
                const qreal sx = qreal(m_streamSize.width()) / expected.width();
                const qreal sy = qreal(m_streamSize.height()) / expected.height();
                qWarning() << "Recording stream size differs from the selected screen -"
                           << "rescaling crop" << crop << "by" << sx << sy;
                crop = QRect(qRound(crop.x() * sx), qRound(crop.y() * sy),
                             qRound(crop.width() * sx), qRound(crop.height() * sy));
            }
        }
        c = crop.intersected(sourceRect);
    }

    // yuv420p (MP4/WebM) requires even dimensions - enforce for every source,
    // not just Region: window streams are frequently odd-sized.
    c.setWidth(c.width() & ~1);
    c.setHeight(c.height() & ~1);
    if (c.width() < 2 || c.height() < 2) {
        fail(m_source == Region
                 ? tr("Selected recording region is outside the chosen screen stream")
                 : tr("Recording stream is too small"));
        return;
    }
    m_encodeCrop = c;
    m_encodeSize = c.size();
    buildReplayStamp();

    const int fps = qBound(1, m_output == Gif ? m_settings->gifFps() : m_settings->videoFps(), 60);
    m_fps = fps;
    m_framesWritten = 0;
    m_videoOriginMs = -1;
    m_lastPtsMs = -1;
    m_paused = false;
    m_pauseStartMs = 0;
    m_pausedTotalMs = 0;
    m_maxRemainingMs = 0;
    m_pauseIntervals.clear();
    const QString ext = m_output == Gif ? QStringLiteral("gif")
                      : m_output == WebM ? QStringLiteral("webm")
                                         : QStringLiteral("mp4");
    const QDateTime nowDt = QDateTime::currentDateTime();
    const QString stamp = nowDt.toString(QStringLiteral("yyyy-MM-dd_HH-mm-ss"));
    // Milliseconds for the temp video and the audio FIFOs: an aborted take's
    // files are removed only once its ffmpeg exits (up to a second later),
    // which must not hit the next take started within the same second.
    const QString tempStamp = nowDt.toString(QStringLiteral("yyyy-MM-dd_HH-mm-ss-zzz"));
    // Optional per-month subfolders (yyyy-MM) - same knob as screenshots
    // (Settings::dateSubfolders), applied to recordings too so the option
    // actually buckets GIFs/videos and not just images. mkpath creates the
    // subfolder as well.
    QString outDir = m_settings->videoSaveDirectory();
    if (m_settings->dateSubfolders())
        outDir += QLatin1Char('/') + nowDt.toString(QStringLiteral("yyyy-MM"));
    QDir().mkpath(outDir);
    // Lossless intermediate goes to disk-backed XDG cache, NOT TempLocation:
    // /tmp is tmpfs on Fedora, and minutes of lossless 4K would
    // exhaust RAM (max duration defaults to unlimited) and lose the recording
    // when ffmpeg's write hits ENOSPC.
    const QString tmpBase = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
    QDir().mkpath(tmpBase);
    if (m_output == Replay) {
        // A session ring grows to tens of GB: it lives on the sessions disk,
        // which also keeps the rename aside on one filesystem. The cache when
        // that folder cannot be made (an unmounted drive).
        const QString sessionBase = sessionRingBase(m_settings);
        QString ringBase = tmpBase;
        if (m_keepSession && QDir().mkpath(sessionBase) && QFileInfo(sessionBase).isWritable())
            ringBase = sessionBase;
        // Sessions a crash left behind; a running session export keeps its own.
        QStringList exporting;
        for (QProcess *p : findChildren<QProcess *>(Qt::FindDirectChildrenOnly))
            exporting << p->property("sessionDir").toString();
        m_keptInPlace.removeIf([](const QString &d) { return !QFileInfo::exists(d); });
        exporting << m_keptInPlace;
        // Named after the application: the release and the dev build run side
        // by side and may share the sessions folder, and each would otherwise
        // wipe the other's live ring and sweep its exporting sessions
        // ("unisic-replay-ring" for the release, as before).
        const QString ringName = QCoreApplication::applicationName() + QStringLiteral("-replay-ring");
        m_replayDir = ringBase + QLatin1Char('/') + ringName;
        // A session exported in place (its rename failed) still owns that name.
        if (exporting.contains(m_replayDir) || isKeptSession(m_replayDir))
            m_replayDir += QStringLiteral("-session-") + QUuid::createUuid().toString(QUuid::WithoutBraces);
        QDir(m_replayDir).removeRecursively();
        for (const QString &base : {tmpBase, sessionBase}) {
            for (const QFileInfo &stale : QDir(base).entryInfoList(
                     {ringName + QStringLiteral("-session-*")}, QDir::Dirs | QDir::NoDotAndDotDot)) {
                if (!exporting.contains(stale.absoluteFilePath()) && !isKeptSession(stale.absoluteFilePath()))
                    QDir(stale.absoluteFilePath()).removeRecursively();
            }
        }
        QDir().mkpath(m_replayDir);
        m_tempPath = m_replayDir + QStringLiteral("/segment-%03d.mkv");
        m_outPath.clear();
    } else {
        m_tempPath = tmpBase + QStringLiteral("/unisic-rec-%1.mkv").arg(tempStamp);
        m_outPath = outDir + QStringLiteral("/Unisic_%1.%2").arg(stamp, ext);
    }

    // Feed ffmpeg the stream's native byte order (bgr0/bgra/rgb0/rgba) so the
    // grabber's onProcess stays a plain row memcpy; the encoder's swscale does
    // any conversion far faster than a per-pixel swizzle on the PipeWire thread.
    QString pixFmt = QStringLiteral("bgra");
    if (m_grabber)
        pixFmt = m_grabber->pixelFormat();

    // -nostats: with MergedChannels the progress spam would otherwise grow
    // unbounded in the QProcess read buffer for the whole recording.
    QStringList args{QStringLiteral("-y"),
                     QStringLiteral("-nostats"), QStringLiteral("-loglevel"), QStringLiteral("error"),
                     // Streamed Matroska, not rawvideo: each frame carries the
                     // time it was sampled (see MatroskaRawStream.h). Size,
                     // pixel order and nominal rate are in the header that the
                     // started handler writes first.
                     QStringLiteral("-f"), QStringLiteral("matroska")};
    // A raw packet is a whole frame. 512 here can make ffmpeg retain tens of
    // gigabytes independently of QProcess's bounded writeCap; two frames absorb
    // hand-off jitter without recreating a second large frame reservoir.
    args << FfmpegUtil::inputThreadQueueSize(2) << QStringLiteral("-i") << QStringLiteral("-");
    const QByteArray streamHeader = MatroskaRawStream::header(
        m_encodeSize.width(), m_encodeSize.height(), pixFmt, fps);

    // Audio inputs are added after raw screen input 0.
    int nextInput = 1;

    // Optional audio - video output only (GIF has none). The system output and
    // the microphone (AudioCapture) are followed by an optional PipeWire
    // application node captured through a bounded kernel FIFO (pw-record
    // writes raw PCM; no audio accumulates in RAM).
    m_hasAudio = false;
    m_audioTrackTitles.clear();
    m_audioCaptures.clear();
    // The names travel INTO the file (Matroska title, MP4 handler_name), so an
    // editor shows "Microphone" rather than "Track 2". Indexed together with
    // audioInputs everywhere below.
    QStringList audioLabels;
    QVector<int> audioInputs;
    // ffmpeg input index -> volume, for the inputs not left at 100 %.
    QHash<int, double> inputGain;
    if (m_output != Gif) {
        struct Wanted {
            AudioCapture::Source source;
            QString label;
            int volume; // percent
        };
        QList<Wanted> wanted;
        // Instant replay has its own switches (Settings > Clips).
        const bool replay = m_output == Replay;
        // Only clips have their own volumes (Settings > Clips).
        if (replay ? m_settings->clipSystemAudio() : m_settings->recordSystemAudio())
            wanted.append({AudioCapture::Source::System, tr("System audio"),
                           replay ? m_settings->clipSystemVolume() : 100});
        if (replay ? m_settings->clipMicrophone() : m_settings->recordMicrophone())
            wanted.append({AudioCapture::Source::Microphone, tr("Microphone"),
                           replay ? m_settings->clipMicrophoneVolume() : 100});
        for (const Wanted &w : wanted) {
            QString error;
            auto capture = AudioCapture::open(w.source, m_settings->microphoneSource(), &error);
            if (!capture) {
                fail(error);
                return;
            }
            args << capture->ffmpegInput();
            if (w.volume != 100)
                inputGain.insert(nextInput, qBound(0, w.volume, 200) / 100.0);
            audioInputs << nextInput++;
            audioLabels << w.label;
            m_audioCaptures.push_back(std::move(capture));
        }
    }
    // ffmpeg input indices of the app-audio FIFOs. The only audio inputs that
    // can end before the recording does.
    QList<int> fifoInputs;
    // pw-record serial per FIFO, same order as m_audioFifoPaths.
    QStringList appSerials;
    const QStringList apps = m_output == Gif ? QStringList()
                                             : m_settings->recordAppAudioApps();
    if (!apps.isEmpty()
        && !QStandardPaths::findExecutable(QStringLiteral("pw-record")).isEmpty()) {
        // Resolved now, not when the user ticked the app: a serial is only
        // good for the stream it named. pw-dump takes ~10 ms (2.5 s cap).
        // ponytail: streams an app opens AFTER this point are not picked up;
        // that needs a pw-dump --monitor watcher.
        constexpr int kMaxAppStreams = 8; // processes + FIFOs + ffmpeg inputs
        const QList<PwDump::AppStream> streams = PwDump::appStreams(PwDump::nodes());
        for (const PwDump::AppStream &st : streams) {
            if (!apps.contains(st.app))
                continue;
            if (appSerials.size() == kMaxAppStreams) {
                qWarning() << "unisic: application audio capped at" << kMaxAppStreams << "streams";
                break;
            }
            const QString fifo = tmpBase + QStringLiteral("/unisic-audio-%1-%2.fifo")
                                               .arg(tempStamp).arg(appSerials.size());
            QFile::remove(fifo);
            if (::mkfifo(QFile::encodeName(fifo).constData(), 0600) != 0)
                continue;
            m_audioFifoPaths << fifo;
            appSerials << st.serial;
            args << FfmpegUtil::inputThreadQueueSize(1024)
                 << QStringLiteral("-f") << QStringLiteral("s16le")
                 << QStringLiteral("-ar") << QStringLiteral("48000")
                 << QStringLiteral("-ac") << QStringLiteral("2")
                 << QStringLiteral("-i") << fifo;
            audioInputs << nextInput++;
            fifoInputs << audioInputs.last();
            audioLabels << st.label;
        }
        if (appSerials.isEmpty())
            qWarning() << "unisic: none of the selected applications is playing audio:" << apps;
    }
    // Where AudioCapture records applications itself (Windows process
    // loopback). These never end before the recording does, so they are plain
    // audio inputs, not FIFOs. An application that cannot be captured costs
    // its track, not the recording, the same as a quiet one above.
    for (const AudioCapture::AppTarget &target : AudioCapture::applicationTargets(apps)) {
        QString error;
        auto capture = AudioCapture::open(AudioCapture::Source::Application, target.device, &error);
        if (!capture) {
            qWarning() << "unisic: could not capture the audio of" << target.label << error;
            emit problem(tr("Recording without the sound of %1: %2").arg(target.label, error));
            continue;
        }
        args << capture->ffmpegInput();
        audioInputs << nextInput++;
        audioLabels << target.label;
        m_audioCaptures.push_back(std::move(capture));
    }

    // Lossless RGB intermediate: libx264rgb (fastest) when the ffmpeg has GPL
    // x264, else utvideo (fast intra-only RGB), else FFV1 - fallbacks for an
    // ffmpeg built without GPL x264.
    //
    // Both x264 paths use -tune zerolatency, which swaps x264's frame threads
    // for sliced threads. Frame threads (~1.5 per core, 24 on a 16-thread box)
    // hold the first packet back by that many frames, and with audio under
    // -shortest that deadlocks ffmpeg 7+ at the start: its scheduler pauses the
    // audio inputs until the video stream has a packet, while the -shortest
    // sync queue keeps the video frames from the encoder until the audio
    // catches up. Measured with ffmpeg 9.0.2: a 7 s test got its first video
    // packet at 6.8 s, a live recording never got one (0-byte temp after
    // 7 min) and its audio was lost. Throughput is unchanged (98 fps at
    // 2560x1440 both ways) and the frame timestamps pass through untouched.
    const QSet<QString> &encoders = FfmpegUtil::encoders();
    // Applied to the video input before the encoder, through filter_complex.
    QString videoFilter;
    // MP4 with a working hardware encoder writes the final H.264 right here,
    // the replay ring's way, and conversion only remuxes it. Measured on 10 s
    // of synthetic 2560x1440 at 45 fps (ffmpeg 9.0.2, RTX 4060 Ti): the
    // lossless temp cost 21.4 s of CPU and its NVENC conversion 16.1 s more,
    // this 2.7 s with the remux, and the temp is 40 MB instead of 225 MB. The low-latency
    // settings make the file ~14% larger at the same quality setting.
    // Only the two the MP4 encoder setting offers: AMF and Quick Sync stay the
    // replay ring's.
    QString liveHw = m_output == Mp4 ? replayHardwareEncoder(m_settings->videoEncoder()) : QString();
    if (liveHw != QLatin1String("nvenc") && liveHw != QLatin1String("vaapi"))
        liveHw.clear();
    m_liveEncoded = !liveHw.isEmpty();
    if (m_output == Replay || m_liveEncoded) {
        // Hardware encoding (replayHardwareEncoder picks which). Measured on
        // 10 s of 2560x1440 at 45 fps: NVENC 3.1 s of CPU against libx264
        // ultrafast's 21.4 s, at the same size. NVENC and AMF take the BGRx
        // frames as they are and convert on the GPU; VAAPI and Quick Sync get
        // NV12 from swscale (~1 core at 1440p45 here), still far under x264.
        // shortcut: VAAPI could upload BGRx and convert with scale_vaapi, once
        //  someone can test it on AMD and Intel hardware.
        // All of them produce BT.601 limited range, the pixels swscale gives
        // libx264; setparams tags it so (NVENC would tag full-range GBR from
        // the input, AMF picks its conversion matrix from the tag).
        // Every one runs without frame reordering or a deep queue, for the
        // same -shortest start deadlock -tune zerolatency avoids for x264
        // below, and turns the forced keyframes into IDR frames: the segment
        // muxer cuts on those and each segment must decode alone.
        const QString hw = m_liveEncoded ? liveHw : replayHardwareEncoder(m_settings->videoEncoder());
        const QString quality = QString::number(UnisicVideo::crfFromPercent(m_settings->videoQualityPercent()));
        const QString tags = QStringLiteral("setparams=range=tv:colorspace=smpte170m");
        if (hw == QLatin1String("nvenc")) {
            videoFilter = tags;
            args << QStringLiteral("-c:v") << QStringLiteral("h264_nvenc")
                 << QStringLiteral("-preset") << QStringLiteral("p1")
                 << QStringLiteral("-tune") << QStringLiteral("ll")
                 << QStringLiteral("-zerolatency") << QStringLiteral("1")
                 << QStringLiteral("-rc") << QStringLiteral("vbr")
                 << QStringLiteral("-cq") << quality
                 << QStringLiteral("-b:v") << QStringLiteral("0")
                 << QStringLiteral("-forced-idr") << QStringLiteral("1");
        } else if (hw == QLatin1String("amf")) {
            videoFilter = tags;
            args << QStringLiteral("-c:v") << QStringLiteral("h264_amf")
                 << QStringLiteral("-usage") << QStringLiteral("lowlatency")
                 << QStringLiteral("-quality") << QStringLiteral("speed")
                 << QStringLiteral("-rc") << QStringLiteral("cqp")
                 << QStringLiteral("-qp_i") << quality << QStringLiteral("-qp_p") << quality
                 << QStringLiteral("-bf") << QStringLiteral("0")
                 << QStringLiteral("-async_depth") << QStringLiteral("1")
                 << QStringLiteral("-forced_idr") << QStringLiteral("1");
        } else if (hw == QLatin1String("vaapi")) {
            videoFilter = QStringLiteral("format=nv12,") + tags + QStringLiteral(",hwupload");
            args << QStringLiteral("-vaapi_device") << QStringLiteral("/dev/dri/renderD128")
                 << QStringLiteral("-c:v") << QStringLiteral("h264_vaapi")
                 << QStringLiteral("-qp") << QString::number(qBound(1, quality.toInt(), 40))
                 << QStringLiteral("-bf") << QStringLiteral("0")
                 << QStringLiteral("-async_depth") << QStringLiteral("1");
        } else if (hw == QLatin1String("qsv")) {
            videoFilter = QStringLiteral("format=nv12,") + tags;
            // -q:v selects constant QP in h264_qsv.
            args << QStringLiteral("-c:v") << QStringLiteral("h264_qsv")
                 << QStringLiteral("-preset") << QStringLiteral("veryfast")
                 << QStringLiteral("-q:v") << quality
                 << QStringLiteral("-bf") << QStringLiteral("0")
                 << QStringLiteral("-async_depth") << QStringLiteral("1")
                 << QStringLiteral("-forced_idr") << QStringLiteral("1");
        } else if (encoders.contains(QStringLiteral("libx264")) || encoders.isEmpty()) {
            args << QStringLiteral("-c:v") << QStringLiteral("libx264")
                 << QStringLiteral("-preset") << QStringLiteral("ultrafast")
                 << QStringLiteral("-tune") << QStringLiteral("zerolatency")
                 << QStringLiteral("-crf")
                 << QString::number(UnisicVideo::crfFromPercent(m_settings->videoQualityPercent()));
        } else if (encoders.contains(QStringLiteral("libopenh264"))) {
            args << QStringLiteral("-c:v") << QStringLiteral("libopenh264")
                 << QStringLiteral("-b:v") << QStringLiteral("6M");
        } else {
            args << QStringLiteral("-c:v") << QStringLiteral("mpeg4")
                 << QStringLiteral("-q:v") << QStringLiteral("3");
        }
        if (hw.isEmpty())
            args << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p");
    } else if (encoders.contains(QStringLiteral("libx264rgb")) || encoders.isEmpty()) {
        args << QStringLiteral("-c:v") << QStringLiteral("libx264rgb")
             << QStringLiteral("-preset") << QStringLiteral("ultrafast")
             << QStringLiteral("-tune") << QStringLiteral("zerolatency")
             << QStringLiteral("-qp") << QStringLiteral("0");
    } else if (encoders.contains(QStringLiteral("utvideo"))) {
        args << QStringLiteral("-c:v") << QStringLiteral("utvideo");
    } else {
        args << QStringLiteral("-c:v") << QStringLiteral("ffv1");
    }

    QStringList filters;
    QString videoMap = QStringLiteral("0:v");
    if (!videoFilter.isEmpty()) {
        filters << QStringLiteral("[0:v]") + videoFilter + QStringLiteral("[vout]");
        videoMap = QStringLiteral("[vout]");
    }

    // Separate tracks keep each source as its own stream, so the microphone can
    // be moved in an editor without the system audio following it. Mixing (the
    // default) is what a player expects, and one source is one stream either way.
    // Separate mode STILL leads with a full mix as track 1: players play only
    // the first audio track, so a stems-only file sounded like "no microphone"
    // to anyone who just watched it. Editors read the stems behind it.
    const bool separateTracks = m_settings->separateAudioTracks() && audioInputs.size() >= 2;
    QString audioMap;
    QStringList trackMaps;
    const auto volumeFilter = [&](int input) {
        return QStringLiteral("[%1:a]volume=%2").arg(input).arg(QString::number(inputGain.value(input), 'f', 2));
    };
    if (separateTracks) {
        QString mixInputs;
        for (const int input : std::as_const(audioInputs)) {
            // The app-audio FIFO can end before the recording does (pw-record
            // dies, the node goes away). As its own stream under -shortest that
            // truncates the WHOLE file to however long it lived - measured: a
            // FIFO closing after 1 s ended a 3 s capture at 1 s. apad keeps the
            // stream alive with silence so the video pipe stays the shortest
            // input; asplit feeds the same padded signal to the mix and to the
            // stem. amix's duration=longest does the same job for mixed audio,
            // which is why this only shows up with separate tracks.
            if (fifoInputs.contains(input)) {
                filters << QStringLiteral("[%1:a]apad,asplit=2[fifomix%1][fifostem%1]").arg(input);
                mixInputs += QStringLiteral("[fifomix%1]").arg(input);
                trackMaps << QStringLiteral("[fifostem%1]").arg(input);
            } else if (inputGain.contains(input)) {
                // A filter output feeds one consumer: split it for the mix and the stem.
                filters << volumeFilter(input) + QStringLiteral(",asplit=2[gmix%1][gstem%1]").arg(input);
                mixInputs += QStringLiteral("[gmix%1]").arg(input);
                trackMaps << QStringLiteral("[gstem%1]").arg(input);
            } else {
                mixInputs += QStringLiteral("[%1:a]").arg(input);
                trackMaps << QStringLiteral("%1:a").arg(input);
            }
        }
        filters << mixInputs
                       + QStringLiteral("amix=inputs=%1:duration=longest:normalize=0[mix]")
                             .arg(audioInputs.size());
        trackMaps.prepend(QStringLiteral("[mix]"));
        audioLabels.prepend(tr("Mix"));
    } else if (audioInputs.size() == 1) {
        const int input = audioInputs.first();
        if (inputGain.contains(input)) {
            filters << volumeFilter(input) + QStringLiteral("[aout]");
            audioMap = QStringLiteral("[aout]");
        } else {
            audioMap = QStringLiteral("%1:a").arg(input);
        }
    } else if (audioInputs.size() >= 2) {
        QString labels;
        for (int index : std::as_const(audioInputs)) {
            if (inputGain.contains(index)) {
                filters << volumeFilter(index) + QStringLiteral("[g%1]").arg(index);
                labels += QStringLiteral("[g%1]").arg(index);
            } else {
                labels += QStringLiteral("[%1:a]").arg(index);
            }
        }
        filters << labels + QStringLiteral("amix=inputs=%1:duration=longest:normalize=0[aout]")
                             .arg(audioInputs.size());
        audioMap = QStringLiteral("[aout]");
    }
    if (!filters.isEmpty())
        args << QStringLiteral("-filter_complex") << filters.join(QLatin1Char(';'));

    args << QStringLiteral("-map") << videoMap;
    // Keep the sampled timestamps as they are. Muxers without variable frame
    // rate (the replay ring's segment muxer) otherwise resample to the 1 ms
    // time base: measured 30 frames in, 702 out.
    args << QStringLiteral("-fps_mode") << QStringLiteral("passthrough");

    // Audio mux: one source maps straight through, two or more are mixed unless
    // the user asked for separate tracks. Stored as lossless FLAC in the
    // intermediate (convertVideo re-encodes to AAC/Opus).
    if (!audioInputs.isEmpty()) {
        if (separateTracks) {
            for (int i = 0; i < trackMaps.size(); ++i)
                args << QStringLiteral("-map") << trackMaps.at(i)
                     << QStringLiteral("-metadata:s:a:%1").arg(i)
                     << QStringLiteral("title=%1").arg(audioLabels.value(i));
        } else {
            args << QStringLiteral("-map") << audioMap;
            if (audioInputs.size() == 1 && !audioLabels.isEmpty())
                args << QStringLiteral("-metadata:s:a:0")
                     << QStringLiteral("title=%1").arg(audioLabels.first());
        }
        args << QStringLiteral("-c:a") << QStringLiteral("flac");
        // -shortest lets a never-EOF pulse capture end together with the video
        // pipe. But an app-audio FIFO CAN EOF early (pw-record dies / the target
        // node vanishes); with -shortest that truncates the WHOLE recording to a
        // fraction of a second. When app audio is the SOLE source, drop it: our
        // explicit stop closes the video pipe and kills pw-record so ffmpeg still
        // ends, and a mid-recording pw-record death just ends the audio stream
        // instead of the file. Mixed FIFOs and nothing else end too: amix's
        // duration=longest stops at the last one to close. Separate tracks
        // are the exception - every FIFO there is apad-ed and never ends, so
        // without -shortest the encode would run forever.
        //
        // -shortest_buf_duration caps how much the -shortest sync queue holds
        // (default 10 s of RAW frames, ~4.4 GB at 2560x1440@30) and so bounds
        // the start deadlock described above for every encoder that delays
        // its first packet, not just x264: utvideo's frame threads hit it too
        // (7 s test: 12.5 s total at the default, 6.8 s at 0.5). It drops
        // nothing, the queue still outputs every frame it was given.
        if (separateTracks || audioInputs.size() > fifoInputs.size()) {
            args << QStringLiteral("-shortest");
            if (FfmpegUtil::supportsShortestBufDuration())
                args << QStringLiteral("-shortest_buf_duration") << QStringLiteral("0.5");
        }
        m_hasAudio = true;
        // Mixed sources have no name to carry - the one stream is all of them.
        if (separateTracks || audioInputs.size() == 1)
            m_audioTrackTitles = separateTracks ? audioLabels
                                                : QStringList{audioLabels.value(0)};
    }
    if (m_output == Replay) {
        const int segments = m_keepSession ? kSessionSeconds / 2 + 2
                                           : replaySegmentCount(m_settings->instantReplaySeconds());
        m_replayWrap = segments;
        m_replayRingSeconds = m_keepSession ? 3600 : qBound(10, m_settings->instantReplaySeconds(), 3600);
        // The segment muxer can only cut on a keyframe. libx264(rgb) at
        // -preset ultrafast has no forced GOP, so keyint defaults to 250 frames
        // (~4-8s) and every "2s" segment is really ~8s - the ring then holds far
        // more than the requested window and an early Save-replay (before two
        // segments exist) yields nothing. Force an IDR every 2s so segment_time
        // is honoured and replaySegmentCount's /2 maths hold.
        args << QStringLiteral("-force_key_frames") << QStringLiteral("expr:gte(t,n_forced*2)")
             << QStringLiteral("-f") << QStringLiteral("segment")
             << QStringLiteral("-segment_time") << QStringLiteral("2")
             << QStringLiteral("-segment_wrap") << QString::number(segments)
             << QStringLiteral("-reset_timestamps") << QStringLiteral("1")
             // The completed segments in order, newest last (see ringOrder).
             // wrap - 1 entries at most, or the oldest could name the file
             // being rewritten; no more than a clip needs, so a session ring
             // rewrites a small list every 2 s rather than hours of names.
             // A session ring lists the longest clip there is (about 30 KB):
             // the clip length can grow while it runs and the session has it.
             << QStringLiteral("-segment_list") << m_replayDir + QStringLiteral("/ring.txt")
             << QStringLiteral("-segment_list_type") << QStringLiteral("flat")
             << QStringLiteral("-segment_list_size")
             << QString::number(qMin(segments - 1, replaySegmentCount(m_keepSession ? 3600
                                                       : m_settings->instantReplaySeconds())))
             << m_tempPath;
    } else {
        args << m_tempPath;
    }

    m_ffmpeg = new QProcess(this);
    m_ffmpeg->setProcessChannelMode(QProcess::MergedChannels);
    connect(m_ffmpeg, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if ((m_state == Recording || m_state == Starting) && error == QProcess::FailedToStart)
            fail(tr("ffmpeg could not be started. Is it installed?"));
    });
    connect(m_ffmpeg, &QProcess::finished, this,
            [this](int code, QProcess::ExitStatus status) {
        auto *rec = m_ffmpeg;
        if (!rec)
            return;
        const QByteArray out = rec->readAll();
        m_ffmpeg = nullptr;
        rec->deleteLater();
        m_audioCaptures.clear();
        m_stopWatchdog.stop();

        if (m_state == Recording || m_state == Starting) {
            if (!out.isEmpty())
                qWarning() << out;
            fail(status == QProcess::CrashExit
                     ? tr("Recording encoder crashed")
                     : tr("Recording encoder stopped unexpectedly (code %1)").arg(code));
            return;
        }
        if (m_state != Converting)
            return;
        if (code != 0 || status == QProcess::CrashExit) {
            if (!out.isEmpty())
                qWarning() << out;
            // Salvage before fail(): fail() -> abort() deletes m_tempPath, but
            // an encoder that was watchdog-killed (or died on ENOSPC etc.)
            // leaves a readable trailer-less mkv behind - ffmpeg reads it back
            // to the last complete cluster ("File ended prematurely" warning,
            // verified on a real wedge: 143 s of a 166 s recording recovered).
            // Converting that beats discarding the user's whole recording.
            const bool salvageable = m_output != Replay
                                     && QFileInfo(m_tempPath).size() > 0;
            if (!salvageable) {
                fail(tr("Recording encoder failed (code %1)").arg(code));
                return;
            }
            qWarning() << "GifRecorder: encoder exited uncleanly (code" << code
                       << ") - converting the salvageable temp anyway";
        }
        if (m_output == Replay) {
            // A clip still copying reads this ring: the rename below and
            // cleanup() run once it is done (its own finished handler, connected
            // first, has handed the copy to its export by then). Waiting on the
            // event loop keeps the window alive through an hour-long clip.
            if (m_replaySnapshot) {
                connect(m_replaySnapshot, &QFutureWatcherBase::finished, this, [this] {
                    if (m_state == Converting)
                        finishReplayRing();
                }, Qt::SingleShotConnection);
                return;
            }
            finishReplayRing();
        } else {
            maybeExcisePauses([this] {
                if (m_output == Gif)
                    convertToGif();
                else
                    convertVideo();
            });
        }
    });
    auto *encoder = m_ffmpeg;
    // Async spawn: FailedToStart lands in the errorOccurred handler above; the
    // old waitForStarted() here blocked the GUI for up to 3 s per spawn and
    // mis-reported a merely slow spawn as a failure. Recording state begins
    // once the process is really up; stop/abort during the spawn window is
    // covered by the identity + state guard (stopProcess also disconnects).
    connect(encoder, &QProcess::started, this, [this, encoder, fps, streamHeader] {
        if (m_ffmpeg != encoder || m_state != Starting)
            return;
        encoder->write(streamHeader);
        m_state = Recording;
        m_elapsed.start();
        m_elapsedTick.start();
        m_sampler.start(1000 / fps);
        const int maxSec = m_output == Gif ? m_settings->gifMaxDurationSec()
                                           : m_settings->videoMaxDurationSec();
        if (maxSec > 0)
            m_maxTimer.start(maxSec * 1000);
        emit started();
    });
    encoder->start(QStringLiteral("ffmpeg"), args);
    for (int i = 0; i < m_audioFifoPaths.size(); ++i) {
        auto *pw = new QProcess(this);
        m_appAudio << pw;
        connect(pw, &QProcess::errorOccurred, this,
                [this](QProcess::ProcessError error) {
            if (error == QProcess::FailedToStart
                && (m_state == Starting || m_state == Recording))
                fail(tr("pw-record could not capture the selected application audio"));
        });
        // A pw-record that exits mid-recording (the app closed its stream)
        // used to be silent. Surface it as a warning; the recording keeps
        // going on silence for that track (apad / amix duration=longest).
        connect(pw, &QProcess::finished, this,
                [](int code, QProcess::ExitStatus status) {
            if (status != QProcess::NormalExit || code != 0)
                qWarning() << "unisic: application-audio capture (pw-record) exited early, code" << code;
        });
        // node.dont-fallback: a target that vanished between pw-dump and here
        // must fail, not silently link to the default source. Measured on
        // PipeWire 1.6.9 / WirePlumber 0.5.18: without it, --target <gone>
        // recorded the microphone.
        pw->start(QStringLiteral("pw-record"),
                  {QStringLiteral("--target"), appSerials.at(i),
                   QStringLiteral("-P"), QStringLiteral("{ node.dont-fallback = true }"),
                   QStringLiteral("--rate"), QStringLiteral("48000"),
                   QStringLiteral("--channels"), QStringLiteral("2"),
                   QStringLiteral("--format"), QStringLiteral("s16"),
                   QStringLiteral("--raw"), m_audioFifoPaths.at(i)});
    }
}

void GifRecorder::sampleFrame()
{
    if (m_state != Recording || !m_grabber || !m_ffmpeg)
        return;
    // Bounded buffer: drop this sample instead of aborting the recording.
    // Scale with the frame size - a fixed 64 MB is only ~2 frames at 4K BGRA,
    // so a momentary encoder stall would drop samples immediately. But keep the
    // ceiling TIGHT: when the encoder can't sustain the frame rate at all
    // (software encode in a VM / GNOME on weak hardware), the backlog fills to
    // whatever this cap allows and just sits there for the whole recording -
    // ×30 measured as a standing 462 MB RSS at 1440p (~1 GB at 4K), and every
    // buffered byte also delays stop(): closeWriteChannel() flushes the entire
    // backlog through the encoder before conversion can begin. A sustained
    // deficit drops samples at ANY cap (the next frame's timestamp spans the gap),
    // so a big backlog buys nothing beyond burst absorption - ×6 (~200 ms at
    // 30 fps) absorbs the same stalls at a fraction of the memory.
    const qsizetype frameBytes = qsizetype(m_encodeSize.width()) * m_encodeSize.height() * 4;
    if (frameBytes <= 0)
        return;
    const qsizetype absoluteCap = qsizetype(192) * 1024 * 1024;
    const qsizetype queuedFrames = qBound(qsizetype(1), absoluteCap / frameBytes,
                                          qsizetype(6));
    const qsizetype writeCap = frameBytes * queuedFrames;
    if (m_ffmpeg->bytesToWrite() + frameBytes > writeCap)
        return;
    // ffmpeg's rawvideo demuxer slices stdin into fixed m_streamSize frames. If
    // the source renegotiated a different size mid-recording (e.g. a window was
    // resized), feeding the new-size frame would desync every subsequent frame
    // into corruption - hold the last good frame instead.
    const qsizetype expected = qsizetype(m_streamSize.width()) * m_streamSize.height() * 4;
    QByteArray frame;
    QByteArray encoded;
    quint64 seq = 0;
    bool fresh = false;
    // While paused, don't pull new frames: keep the pacing running (so video and
    // audio stay wall-clock-aligned in the intermediate) but repeat the last
    // frame - the whole paused span is excised later, so its content is moot and
    // a freeze is the cheapest thing to encode.
    if (!m_paused && m_grabber->latestFrame(frame, &seq) && frame.size() == expected) {
        if (seq == m_lastSampledSeq && !m_lastFrame.isEmpty()) {
            // Compositor streams are damage-driven: on a static screen no new
            // frame arrives, and re-cropping the identical buffer every tick
            // (alloc + row-by-row memcpy at the sample rate) produced byte-
            // identical output. Reuse the previous sample.
            encoded = m_lastFrame;
        } else {
            if (m_encodeCrop == QRect(QPoint(0, 0), m_streamSize)) {
                encoded = frame;
            } else {
                encoded.resize(qsizetype(m_encodeSize.width()) * m_encodeSize.height() * 4);
                const qsizetype srcStride = qsizetype(m_streamSize.width()) * 4;
                const qsizetype dstStride = qsizetype(m_encodeSize.width()) * 4;
                const char *src = frame.constData() + qsizetype(m_encodeCrop.y()) * srcStride
                                  + qsizetype(m_encodeCrop.x()) * 4;
                char *dst = encoded.data();
                for (int y = 0; y < m_encodeSize.height(); ++y) {
                    memcpy(dst, src, dstStride);
                    src += srcStride;
                    dst += dstStride;
                }
            }
            m_lastFrame = encoded;
            m_lastSampledSeq = seq;
            fresh = true;
        }
    } else {
        encoded = m_lastFrame; // no frame yet / renegotiated size: sample-and-hold
    }
    if (encoded.isEmpty())
        return;
    // New content stays owed until a write succeeds: the pacing gate below can
    // reject this tick, and the next one sees the same seq (fresh == false).
    if (fresh)
        m_holdDirty = true;

    // Cursor overlay. Drain every sample (not just the newest): the one-euro
    // filter is a time series, so skipping samples would change the smoothing.
    // While paused the pointer must freeze with the picture - the paused span
    // is excised later, so a pointer that kept moving would teleport across
    // the cut.
    if (m_cursorOverlayActive && m_grabber && !m_paused) {
        const QVector<CursorSample> samples = m_grabber->takeCursorSamples();
        for (const CursorSample &s : samples) {
            const QPointF sm = m_cursorSmoother.filter(s.x, s.y, s.tMonoNs);
            // Stream pixels -> encoded-frame pixels (region recording crops).
            m_cursorOverlay.setCursor(sm - QPointF(m_encodeCrop.topLeft()), s.visible, s.shapeId);
        }
    }

    // Pacing: the timer interval truncates (1000/30 = 33 ms -> 30.3 fps) and
    // backpressure drops ticks. Each frame is stamped with the time it was
    // sampled, so a dropped tick lowers the frame rate for that moment instead
    // of deleting time from the file, and nothing has to be duplicated to keep
    // the clock. The gate below only keeps the rate at or under m_fps.
    // Timestamps count from the first frame because ffmpeg starts the input
    // there; maybeExcisePauses shifts the pause spans by the same origin.
    const qint64 now = m_elapsed.elapsed();
    const qint64 target = now * m_fps / 1000 + 1;
    if (target <= m_framesWritten)
        return; // ahead of schedule
    const qint64 nowNs = monoNowNs();
    // Static screen: the frame the encoder already has stays on screen until
    // the next timestamp, so resending it at the sample rate pushed the same
    // 14.7 MB (1440p) through the pipe 45 times a second for nothing: 12% of
    // a core here plus 16% in ffmpeg, measured. Send it only as a keepalive,
    // which keeps segments, keyframes and audio interleaving moving.
    const bool animated = (m_cursorOverlayActive && m_cursorOverlay.hasContent(nowNs))
                          || (m_keystrokeOverlayActive && m_keystrokes.hasContent(nowNs));
    if (!fresh && !animated && !m_holdDirty && !m_paused && m_videoOriginMs >= 0
        && now - m_videoOriginMs - m_lastPtsMs < kHoldKeepaliveMs)
        return;
    if (m_cursorOverlayActive || m_keystrokeOverlayActive || !m_replayStamp.isNull()
        || !m_ownFrame.isEmpty())
        encoded = compositeCursorOverlay(encoded, nowNs);
    if (m_videoOriginMs < 0)
        m_videoOriginMs = now;
    const qint64 pts = qMax(now - m_videoOriginMs, m_lastPtsMs + 1);

    if (m_ffmpeg->write(MatroskaRawStream::frameHeader(pts, encoded.size())) <= 0)
        return;
    // The QByteArray overload: QProcess keeps a shallow copy of the frame
    // instead of memcpy-ing it into its buffer (measured as 45% of the GUI
    // thread at 1080p60 with the replay ring beside a recording).
    if (m_ffmpeg->write(encoded) == encoded.size()) {
        m_framesWritten = target;
        m_lastPtsMs = pts;
        // An overlay that just ended still needs one clean frame after it.
        m_holdDirty = animated;
    }
}

void GifRecorder::stop()
{
    if (m_state != Recording) {
        // fail() (not bare abort()): AppContext must get a signal so the QML
        // recording state refreshes; "cancelled" is filtered from toasts.
        if (m_state == Starting)
            fail(QStringLiteral("cancelled"));
        return;
    }
    m_convertTotalMs = qMax<qint64>(0, (m_paused ? m_pauseStartMs : m_elapsed.elapsed()) - m_pausedTotalMs);
    m_progressFrom = 0;
    // Stopped while paused: close the open span so its frozen tail (and the audio
    // that kept flowing under it) is excised like any other pause.
    if (m_paused) {
        m_pauseIntervals.append({m_pauseStartMs, m_elapsed.elapsed()});
        m_paused = false;
        emit pausedChanged();
    }
    // The file must end at the stop, not at the last keepalive.
    m_holdDirty = true;
    sampleFrame();
    m_state = Converting;
    m_sampler.stop();
    m_maxTimer.stop();
    m_elapsedTick.stop();
    emit converting();
    if (m_grabber) {
        // Detach and stop on a worker thread: pw_thread_loop_stop JOINS the
        // capture thread, and doing that on the GUI thread blocks the very
        // repaint that should show the "Encoding…" state. Once detached,
        // abort()/fail()/the destructor see m_grabber == nullptr and cannot
        // double-stop it; only the worker touches the object until its
        // deleteLater lands back on the GUI thread.
        IScreenGrabber *g = m_grabber;
        m_grabber = nullptr;
        g->disconnect(this);
        // Un-parent, or ~GifRecorder at app quit deletes the child on the GUI
        // thread while the worker is still inside g->stop() (use-after-free).
        g->setParent(nullptr);
        (void)QtConcurrent::run([g] {
            g->stop();
            QMetaObject::invokeMethod(g, "deleteLater", Qt::QueuedConnection);
        });
    }
    if (m_session) {
        m_session->disconnect(this);
        m_session->deleteLater();
        m_session = nullptr;
    }
    // Deleting the stream closes the native cast (KWin drops the node and its
    // "screen is being shared" indicator) - the portal-session equivalent.
    if (m_kwinStream) {
        m_kwinStream->disconnect(this);
        m_kwinStream->deleteLater();
        m_kwinStream = nullptr;
    }
    m_nativeStream = false;

    if (!m_ffmpeg) {
        fail(tr("Recording encoder is not running"));
        return;
    }
    for (QProcess *&pw : m_appAudio)
        FfmpegUtil::stopProcess(pw);
    m_appAudio.clear();
    stopClickCapture(); // release the libinput devices as soon as we stop drawing
    stopKeyCapture();
    m_ffmpeg->closeWriteChannel(); // EOF -> ffmpeg finalizes the file
    m_lastFrame.clear(); // don't pin a full raw frame through the whole conversion
    m_overlayFrame.clear(); // ditto for the overlay scratch copy
    // Watchdog: ffmpeg can wedge internally and never process the EOF - seen
    // in the field when the pulse @DEFAULT_MONITOR@ input stalled (PipeWire
    // link died): the -shortest sync queue waits for video timestamps that
    // will never come, stdin stops being read, closeWriteChannel() can never
    // drain, and the app sits in "Encoding…" forever while libpulse buffers
    // audio without bound (observed 5.3 GB RSS after 34 min). Progress-based,
    // not a fixed stop deadline: a legitimate slow flush (up to 192 MB of
    // backlog through a software encoder on a weak box) keeps bytesToWrite()
    // falling or the temp growing for minutes and must never be killed.
    m_stallBytes = -1;
    m_stallSize = -1;
    m_stallMs = 0;
    m_stopKillSent = false;
    m_stopWatchdog.start();
}

void GifRecorder::stopWatchdogTick()
{
    if (m_state != Converting || !m_ffmpeg
        || m_ffmpeg->state() == QProcess::NotRunning) {
        m_stopWatchdog.stop();
        return;
    }
    const qint64 bytes = m_ffmpeg->bytesToWrite();
    // The replay ring's %03d pattern names no real file - size() is then a
    // constant and the stall test rides on bytesToWrite alone.
    const qint64 size = QFileInfo(m_tempPath).size();
    if (bytes != m_stallBytes || size != m_stallSize) {
        m_stallBytes = bytes;
        m_stallSize = size;
        m_stallMs = 0;
        return;
    }
    static const int limitMs = [] {
        const int env = qEnvironmentVariableIntValue("UNISIC_STOP_STALL_MS");
        return env > 0 ? env : 25000;
    }();
    m_stallMs += m_stopWatchdog.interval();
    if (m_stallMs < limitMs)
        return;
    if (!m_stopKillSent) {
        // SIGKILL, not terminate(): the graceful path needs ffmpeg's scheduler
        // to notice a flag, and a wedged scheduler is exactly what we're
        // escaping. The killed encoder lands in the finished handler as
        // CrashExit, where the trailer-less temp is salvaged into a normal
        // conversion. The watchdog keeps ticking: if the SIGKILL'd child is
        // never reaped (D-state on a dead network mount), finished() never
        // fires and the second stage below is the only way out.
        qWarning() << "GifRecorder: encoder made no progress for" << m_stallMs
                   << "ms after stop (bytesToWrite" << bytes << ", temp" << size
                   << ") - killing it and salvaging the temp";
        m_stopKillSent = true;
        m_stallMs = 0; // restart the clock for the reap wait
        m_ffmpeg->kill();
        return;
    }
    // Second stage: the kill never got reaped. Detach the process and salvage
    // the temp directly. The QProcess stays parented but is NOT deleted -
    // ~QProcess would wait on the unreapable child and hang the GUI thread.
    qWarning() << "GifRecorder: killed encoder was never reaped - salvaging without it";
    m_stopWatchdog.stop();
    QProcess *orphan = m_ffmpeg;
    m_ffmpeg = nullptr;
    orphan->disconnect(this);
    m_audioCaptures.clear();
    if (m_output == Replay || QFileInfo(m_tempPath).size() <= 0) {
        fail(tr("Recording encoder hung and nothing could be salvaged"));
        return;
    }
    maybeExcisePauses([this] {
        if (m_output == Gif)
            convertToGif();
        else
            convertVideo();
    });
}

bool GifRecorder::devFreezeEncoderForTest()
{
    if (!m_ffmpeg || m_ffmpeg->state() != QProcess::Running)
        return false;
    ::kill(pid_t(m_ffmpeg->processId()), SIGSTOP);
    return true;
}

// The ring's COMPLETED segments, oldest first, from the list ffmpeg rewrites
// after each one. Not from modification times: Windows keeps a file's
// directory entry (what a listing reads) at its last close while it is open
// for writing, so once the ring wraps, the segment being rewritten sorted as
// the oldest and a clip lost its last seconds and took the live file in.
// The time order stays as the fallback for a list caught mid-rewrite.
QStringList GifRecorder::ringOrder(const QString &dir)
{
    QFile list(dir + QStringLiteral("/ring.txt"));
    if (list.open(QIODevice::ReadOnly)) {
        QStringList names;
        for (const QByteArray &line : list.readAll().split('\n')) {
            const QString name = QString::fromUtf8(line.trimmed());
            if (name.startsWith(QLatin1String("segment-")) && name.endsWith(QLatin1String(".mkv")))
                names << name;
        }
        if (!names.isEmpty())
            return names;
    }
    QStringList names;
    for (const QFileInfo &f : QDir(dir).entryInfoList({QStringLiteral("segment-*.mkv")}, QDir::Files,
                                                      QDir::Time | QDir::Reversed))
        names << f.fileName();
    if (!names.isEmpty())
        names.removeLast(); // the newest is still being written
    return names;
}

// The replay ring's encoder has exited (stop()). A ring that keeps the
// session leaves its segments to the session export: moved aside (a rename,
// same directory) so cleanup() and the next ring cannot touch them.
void GifRecorder::finishReplayRing()
{
    QString session;
    QStringList segments;
    const QStringList titles = m_audioTrackTitles; // cleanup() clears them
    if (m_keepSession) {
        for (const QFileInfo &f : QDir(m_replayDir).entryInfoList(
                 {QStringLiteral("segment-*.mkv")}, QDir::Files, QDir::Time | QDir::Reversed)) {
            if (f.size() > 0)
                segments << f.fileName();
        }
        session = m_replayDir + QStringLiteral("-session-") + QUuid::createUuid().toString(QUuid::WithoutBraces);
        if (segments.isEmpty()) {
            session.clear();
        } else if (!QDir().rename(m_replayDir, session)) {
            // Exported where it lies: cleanup() skips it and the
            // next ring picks another directory (start()).
            session = m_replayDir;
            m_replayDir.clear();
        }
        // Marked kept before the export owns it: a crash or kill mid-export
        // must not let the next ring start sweep the only copy.
        if (!session.isEmpty() && !QFile(session + QLatin1Char('/') + kKeptMarker).open(QIODevice::WriteOnly))
            m_keptInPlace << session;
    }
    cleanup();
    emit finished({});
    if (!session.isEmpty()) {
        for (QString &name : segments)
            name.prepend(session + QLatin1Char('/'));
        exportReplaySnapshot(session, segments, titles, /*session=*/true);
    }
}

void GifRecorder::saveInstantReplay()
{
    if (m_output != Replay || m_replayExporter || m_replaySnapshot)
        return;
    // Starting has no segment yet either; the caller already shows "Saving".
    if (m_state != Recording && m_state != Starting)
        return;
    QStringList segments = m_state == Recording ? ringOrder(m_replayDir) : QStringList();
    if (segments.isEmpty()) {
        emit replayExportFailed(tr("Instant replay needs at least one completed segment"));
        return;
    }
    // COPY the completed files into an independent snapshot before
    // concatenating: a symlink (what QFile::link makes on Unix) OR even a hard link is insufficient, because segment_wrap
    // reopens the ring names with O_TRUNC and rewrites the SAME inode - ffmpeg
    // would then read a truncated/mutating file. Only a byte copy isolates the
    // export from the live ring.
    // A full ring's oldest file is the next one segment_wrap truncates, maybe
    // while the copy below reads it: leave it out.
    if (segments.size() > 1 && segments.size() + 1 >= m_replayWrap)
        segments.removeFirst();
    // A ring that keeps the whole session still saves a clip of the usual
    // length: the last instantReplaySeconds, as the short ring would hold.
    const int clipSegments = replaySegmentCount(m_settings->instantReplaySeconds()) - 2;
    while (segments.size() > clipSegments)
        segments.removeFirst();
    const QString snapshot = QStandardPaths::writableLocation(QStandardPaths::CacheLocation)
                             + QStringLiteral("/unisic-replay-save-")
                             + QUuid::createUuid().toString(QUuid::WithoutBraces);
    QDir().mkpath(snapshot);
    QStringList sources;
    for (const QString &name : std::as_const(segments))
        sources << m_replayDir + QLatin1Char('/') + name;
    // Off the GUI thread: an hour-long ring is gigabytes. Oldest first, which
    // stays ahead of the writer (one new segment every 2 s). Joined in the
    // destructor; IO = one read + one write of the ring, RAM = Qt's copy buffer.
    auto *watcher = new QFutureWatcher<QStringList>(this);
    m_replaySnapshot = watcher;
    m_replaySnapshotDir = snapshot; // the destructor's, until the export takes it
    const int count = int(sources.size());
    connect(watcher, &QFutureWatcherBase::progressValueChanged, this, [this, count](int done) {
        emit saveProgress(0.4 * done / count);
    });
    connect(watcher, &QFutureWatcherBase::finished, this,
            [this, watcher, snapshot, titles = m_audioTrackTitles, aborts = m_aborts] {
        const QStringList linked = watcher->future().resultCount() > 0 ? watcher->result() : QStringList();
        watcher->deleteLater();
        if (m_replaySnapshot == watcher) {
            m_replaySnapshot = nullptr;
            m_replaySnapshotDir.clear();
        }
        if (aborts != m_aborts) {
            QDir(snapshot).removeRecursively();
            return;
        }
        exportReplaySnapshot(snapshot, linked, titles);
    });
    emit saveProgress(0);
    watcher->setFuture(QtConcurrent::run([sources, snapshot](QPromise<QStringList> &promise) {
        promise.setProgressRange(0, int(sources.size()));
        QStringList linked;
        // A slow copy can fall behind the writer, which then rewrites a listed
        // segment (or the one being read) in place: stamp each file first and
        // fail the export if it changed before its copy finished.
        QList<std::pair<qint64, QDateTime>> stamps;
        for (const QString &source : sources) {
            const QFileInfo info(source);
            stamps.append({info.size(), info.lastModified()});
        }
        int number = 0;
        for (const QString &source : sources) {
            if (promise.isCanceled())
                return;
            const auto stamp = stamps.at(number);
            const QString target = snapshot + QStringLiteral("/%1.mkv").arg(number++, 4, 10, QLatin1Char('0'));
            // All or nothing: a missing segment would save a shorter clip as if whole.
            if (!QFile::copy(source, target))
                return;
            const QFileInfo after(source);
            if (after.size() != stamp.first || after.lastModified() != stamp.second) {
                qWarning() << "Instant replay: segment rewritten during the snapshot:" << source;
                return;
            }
            linked << target;
            promise.setProgressValue(number);
        }
        promise.addResult(linked);
    }));
}

bool GifRecorder::canStreamWindow()
{
    if (!m_kwinCast)
        m_kwinCast = new KWinScreencasting(this);
    return m_kwinCast->isAvailable();
}

// The replay watermark over `img`, as the ring burns it in. Shared with the
// Settings preview (WatermarkPreviewProvider), so the two cannot drift.
QImage GifRecorder::stampReplayWatermark(const Settings *settings, const QImage &img,
                                         const QString &game)
{
    // A logo is decoded here, not kept. %date% is the day the stamp is drawn.
    const int opacity = qBound(10, settings->replayWatermarkOpacity(), 100);
    const int scale = qBound(10, settings->replayWatermarkScale(), 400);
    const QString position = settings->replayWatermarkPosition();
    const QImage logo = settings->replayWatermarkType() == QLatin1String("image")
                            ? UnisicImageEffects::loadWatermark(settings->replayWatermarkImagePath())
                            : QImage();
    // A logo that cannot be read falls back to the text, like the
    // screenshot watermark: "on" must never quietly mean "off".
    return !logo.isNull()
               ? UnisicImageEffects::watermarkImage(img, logo, opacity, position,
                                                    QStringLiteral("single"), scale)
               : UnisicImageEffects::watermarkText(
                     img,
                     FilenameTemplate::expandStamp(settings->replayWatermarkText(), game,
                                                   QDate::currentDate()),
                     opacity, position, QStringLiteral("single"), scale);
}

// The recording watermark (every output, the replay ring included), drawn once
// into a frame-sized canvas and cropped to what it covers, so each frame blends
// only that box. Built at start, on a watermark setting change, and again when
// the game changes (setReplayGame): with a manual start the game detector only
// finds the game after the first frames, and %game% would otherwise stay empty
// for the whole recording. A no-op while idle (m_encodeSize is empty then).
void GifRecorder::buildReplayStamp()
{
    m_replayStamp = {};
    m_holdDirty = true;
    if (!m_settings->replayWatermarkEnabled() || m_encodeSize.isEmpty())
        return;
    QImage canvas(m_encodeSize, QImage::Format_ARGB32_Premultiplied);
    canvas.fill(Qt::transparent);
    canvas = stampReplayWatermark(m_settings, canvas, m_replayGame);
    int left = canvas.width(), top = canvas.height(), right = -1, bottom = -1;
    for (int y = 0; y < canvas.height(); ++y) {
        const QRgb *row = reinterpret_cast<const QRgb *>(canvas.constScanLine(y));
        for (int x = 0; x < canvas.width(); ++x) {
            if (qAlpha(row[x])) {
                left = qMin(left, x);
                right = qMax(right, x);
                top = qMin(top, y);
                bottom = y;
            }
        }
    }
    const QRect box = right < 0 ? QRect() : QRect(QPoint(left, top), QPoint(right, bottom));
    if (!box.isEmpty()) {
        m_replayStamp = canvas.copy(box);
        m_replayStampAt = box.topLeft();
    }
}

void GifRecorder::setReplayGame(const QString &name)
{
    const bool changed = name != m_replayGame;
    m_replayGame = name;
    if (!name.isEmpty() && m_state != Idle)
        m_sessionGame = name;
    if (changed && m_state != Idle
        && m_settings->replayWatermarkText().contains(QLatin1String("%game%")))
        buildReplayStamp();
}

// The hidden .unisic-ring a session left in the user's folder, once empty.
static void dropEmptyRingBase(const QString &ringOrSession)
{
    const QFileInfo base(QFileInfo(ringOrSession).path());
    if (base.fileName() == QLatin1String(".unisic-ring"))
        QDir().rmdir(base.filePath());
}

QString GifRecorder::clipDirectory(const Settings *settings)
{
    const QString dir = settings->clipSaveDirectory().trimmed();
    return dir.isEmpty() ? settings->videoSaveDirectory() : dir;
}

QString GifRecorder::sessionDirectory(const Settings *settings)
{
    const QString dir = settings->clipSessionDirectory().trimmed();
    return dir.isEmpty() ? clipDirectory(settings) : dir;
}

// Hidden, so the sessions folder shows recordings only.
// Absolute: ffmpeg reads concat entries relative to the list, and the stale
// sweep compares these paths with absolute ones.
QString GifRecorder::sessionRingBase(const Settings *settings)
{
    return QDir::cleanPath(QDir(sessionDirectory(settings)).absoluteFilePath(QStringLiteral(".unisic-ring")));
}

// "Unisic_Replay_<stamp>" or "Unisic_Session_<stamp>", "_<game>" after it
// when one was detected, with what a file name cannot hold made a dash.
QString GifRecorder::replayStem(const QString &kind, const QString &game) const
{
    QString stem = QStringLiteral("Unisic_%1_%2").arg(
        kind, QDateTime::currentDateTime().toString(QStringLiteral("yyyy-MM-dd_HH-mm-ss")));
    QString tag = game;
    tag.replace(QRegularExpression(QStringLiteral("[/\\\\:*?\"<>|\\x00-\\x1f]")), QStringLiteral("-"));
    tag = tag.trimmed().left(60);
    if (!tag.isEmpty() && !tag.startsWith(QLatin1Char('.')))
        stem += QLatin1Char('_') + tag;
    return stem;
}

// session: the whole ring of a stopped session (its directory is the
// snapshot), written beside the clips as a recording to cut clips from. It
// runs alongside a clip export and outlives abort(): only the destructor
// stops it (the "sessionDir" property tells it which processes those are).
void GifRecorder::exportReplaySnapshot(const QString &snapshot, const QStringList &linked,
                                       const QStringList &trackTitles, bool session)
{
    // A clip's snapshot is a disposable copy. A session's is the only copy of
    // the whole session: a failed export keeps it, moved out of the name the
    // next ring start sweeps, and says where.
    const auto fail = [this, snapshot, session](const QString &error) {
        if (!session) {
            QDir(snapshot).removeRecursively();
            emit replayExportFailed(error);
            return;
        }
        const QString kept = keepFailedSession(snapshot);
        qWarning() << "Session export failed, its segments are kept in" << kept << ":" << error;
        emit replayExportFailed(tr("Session not saved. Its recording is kept in %1")
                                    .arg(QDir::toNativeSeparators(kept)));
    };
    if (linked.isEmpty()) {
        fail(tr("Could not snapshot the replay segments"));
        return;
    }
    QSaveFile concat(snapshot + QStringLiteral("/concat.txt"));
    if (!concat.open(QIODevice::WriteOnly)) {
        fail(tr("Could not prepare the replay export"));
        return;
    }
    // Every input sits beside the list, and ffmpeg resolves a bare name there.
    for (const QString &linkedPath : std::as_const(linked)) {
        QString path = QFileInfo(linkedPath).fileName();
        path.replace(QLatin1Char('\''), QLatin1String("'\\''"));
        concat.write("file '" + path.toUtf8() + "'\n");
    }
    const QString concatPath = concat.fileName();
    if (!concat.commit()) {
        fail(tr("Could not prepare the replay export"));
        return;
    }

    const QString outDir = session ? sessionDirectory(m_settings) : clipDirectory(m_settings);
    QDir().mkpath(outDir);
    const QString stem = session ? replayStem(QStringLiteral("Session"), m_sessionGame)
                                 : replayStem(QStringLiteral("Replay"), m_replayGame);
    QString out = outDir + QLatin1Char('/') + stem + QStringLiteral(".mp4");
    for (int i = 1; QFileInfo::exists(out); ++i)
        out = outDir + QLatin1Char('/') + stem + QStringLiteral("-%1.mp4").arg(i);
    auto *process = new QProcess(this);
    if (session) {
        process->setProperty("sessionDir", snapshot);
        process->setProperty("sessionOut", out);
    } else {
        m_replayExporter = process;
        m_replaySnapshotDir = snapshot;
        m_replayExportPath = out;
    }
    const auto completed = std::make_shared<bool>(false);
    watchProgress(process, qint64(linked.size()) * 2000, 0.4, 1); // 2 s segments
    connect(process, &QProcess::finished, this,
            [this, process, snapshot, out, completed, session, fail](int code, QProcess::ExitStatus status) {
        if (*completed)
            return;
        *completed = true;
        const QString diagnostic = QString::fromUtf8(process->readAllStandardError()).trimmed();
        if (m_replayExporter == process) {
            m_replayExporter = nullptr;
            m_replaySnapshotDir.clear();
            m_replayExportPath.clear();
        }
        process->deleteLater();
        if (code != 0 || status != QProcess::NormalExit) {
            QFile::remove(out);
            fail(diagnostic.isEmpty() ? tr("Instant replay export failed") : diagnostic);
            return;
        }
        QDir(snapshot).removeRecursively();
        dropEmptyRingBase(snapshot);
        emit finished(out, session ? QStringLiteral("session") : QStringLiteral("replay"));
    });
    connect(process, &QProcess::errorOccurred, this,
            [this, process, out, completed, fail](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart || *completed)
            return;
        *completed = true;
        if (m_replayExporter == process) {
            m_replayExporter = nullptr;
            m_replaySnapshotDir.clear();
            m_replayExportPath.clear();
        }
        process->deleteLater();
        QFile::remove(out);
        fail(tr("Instant replay export failed"));
    });
    QStringList exportArgs{QStringLiteral("-y"), QStringLiteral("-nostats"),
                           QStringLiteral("-loglevel"), QStringLiteral("error"),
                           QStringLiteral("-progress"), QStringLiteral("pipe:1"),
                           QStringLiteral("-f"), QStringLiteral("concat"),
                           QStringLiteral("-safe"), QStringLiteral("0"),
                           QStringLiteral("-i"), concatPath,
                           QStringLiteral("-c:v"), QStringLiteral("copy"),
                           QStringLiteral("-map"), QStringLiteral("0:v:0")};
    // Ring segments keep optional live audio as FLAC. MP4 does not support
    // FLAC portably, so only audio is converted; the already-encoded video
    // remains a zero-copy concat. Explicit maps: ffmpeg's default stream
    // selection would pick ONE audio stream and drop the rest.
    exportArgs << finalAudioArgs(/*webm=*/false, trackTitles)
               << QStringLiteral("-movflags") << QStringLiteral("+faststart") << out;
    process->start(QStringLiteral("ffmpeg"), exportArgs);
}

QStringList GifRecorder::finalAudioArgs(bool webm, const QStringList &trackTitles)
{
    // EVERY audio stream travels into the shareable container, not just the
    // first: with separate tracks on, a `0:a:0` here would hand the user back a
    // file with the microphone missing. '?' keeps the map a no-op on a
    // recording made without sound.
    QStringList args{QStringLiteral("-map"), QStringLiteral("0:a?")};
    if (webm)
        args << QStringLiteral("-c:a") << QStringLiteral("libopus")
             << QStringLiteral("-b:a") << QStringLiteral("128k");
    else
        args << QStringLiteral("-c:a") << QStringLiteral("aac")
             << QStringLiteral("-b:a") << QStringLiteral("192k");
    // MP4 does not carry the Matroska stream title, so the names are written
    // again on the way out. Verified with ffprobe: `title` lands as a `name`
    // tag and `handler_name` as the track handler, which is the one editors
    // read back - so both are set. A caller that has no names (the trimmer,
    // working on a finished file) passes none and ffmpeg's own metadata copy
    // carries whatever the input had.
    for (int i = 0; i < trackTitles.size(); ++i) {
        if (trackTitles.at(i).isEmpty())
            continue;
        args << QStringLiteral("-metadata:s:a:%1").arg(i)
             << QStringLiteral("title=%1").arg(trackTitles.at(i))
             << QStringLiteral("-metadata:s:a:%1").arg(i)
             << QStringLiteral("handler_name=%1").arg(trackTitles.at(i));
    }
    return args;
}

QStringList GifRecorder::audioEditArgs(bool webm, const QList<double> &gains)
{
    // Explicit per-track maps replace the blanket `0:a?`: a muted track is
    // simply not mapped, and `-filter:a:N` addresses OUTPUT audio streams, so
    // the filter index counts the kept tracks, not the source ones. Stream
    // metadata (the track titles) rides along on ffmpeg's default per-stream
    // metadata copy.
    QStringList args;
    int kept = 0;
    for (int i = 0; i < gains.size(); ++i) {
        const double gain = gains.at(i);
        if (gain < 0)
            continue;
        args << QStringLiteral("-map") << QStringLiteral("0:a:%1").arg(i);
        if (!qFuzzyCompare(gain, 1.0))
            args << QStringLiteral("-filter:a:%1").arg(kept)
                 << QStringLiteral("volume=%1").arg(QString::number(gain, 'f', 3));
        ++kept;
    }
    if (kept == 0)
        return args;    // every track muted: the file goes out video-only
    if (webm)
        args << QStringLiteral("-c:a") << QStringLiteral("libopus")
             << QStringLiteral("-b:a") << QStringLiteral("128k");
    else
        args << QStringLiteral("-c:a") << QStringLiteral("aac")
             << QStringLiteral("-b:a") << QStringLiteral("192k");
    return args;
}

QStringList GifRecorder::audioRemixArgs(bool webm, const QList<double> &gains, int mixTrack,
                                        const QString &mixTitle)
{
    // The gains are per input stream like audioEditArgs, but the mix track's
    // own entry is ignored: its replacement is amix of the kept stems, each
    // attenuated INSIDE the graph. The same source streams are also mapped
    // directly as the stems (legal: an input stream may feed -filter_complex
    // and be -map'ped in one command), with -filter:a:N carrying the same
    // gain - N counts OUTPUT audio streams, and stream 0 is the rebuilt mix.
    QStringList filters, legs;
    for (int i = 0; i < gains.size(); ++i) {
        if (i == mixTrack || gains.at(i) < 0)
            continue;
        filters << QStringLiteral("[0:a:%1]volume=%2[s%3]")
                       .arg(i).arg(QString::number(gains.at(i), 'f', 3)).arg(legs.size());
        legs << QStringLiteral("[s%1]").arg(legs.size());
    }
    if (legs.isEmpty())
        return {};      // every stem muted: the file goes out video-only
    filters << legs.join(QString())
                   + QStringLiteral("amix=inputs=%1:duration=longest:normalize=0[remix]")
                         .arg(legs.size());
    QStringList args{QStringLiteral("-filter_complex"), filters.join(QLatin1Char(';')),
                     QStringLiteral("-map"), QStringLiteral("[remix]"),
                     // Filtered streams inherit no source metadata; both title
                     // forms for the same reason finalAudioArgs writes both.
                     QStringLiteral("-metadata:s:a:0"),
                     QStringLiteral("title=%1").arg(mixTitle),
                     QStringLiteral("-metadata:s:a:0"),
                     QStringLiteral("handler_name=%1").arg(mixTitle)};
    int out = 1;
    for (int i = 0; i < gains.size(); ++i) {
        if (i == mixTrack || gains.at(i) < 0)
            continue;
        args << QStringLiteral("-map") << QStringLiteral("0:a:%1").arg(i);
        if (!qFuzzyCompare(gains.at(i), 1.0))
            args << QStringLiteral("-filter:a:%1").arg(out)
                 << QStringLiteral("volume=%1").arg(QString::number(gains.at(i), 'f', 3));
        ++out;
    }
    if (webm)
        args << QStringLiteral("-c:a") << QStringLiteral("libopus")
             << QStringLiteral("-b:a") << QStringLiteral("128k");
    else
        args << QStringLiteral("-c:a") << QStringLiteral("aac")
             << QStringLiteral("-b:a") << QStringLiteral("192k");
    return args;
}

QStringList GifRecorder::pauseExciseArgs(const QString &input, const QString &output,
                                         const QList<QPair<qint64, qint64>> &intervalsMs,
                                         bool hasAudio)
{
    // keep = a frame/sample whose timestamp is NOT inside any paused [t0,t1]
    // wall-clock span. Cutting the SAME ranges from video and audio preserves
    // their sync (both shift back by the cut length); setpts/asetpts restamp the
    // survivors onto a gapless timeline, so the container duration is the
    // recorded (un-paused) length. Commas inside the expression are protected by
    // the surrounding single quotes (there is no shell - ffmpeg sees them raw).
    QStringList inside;
    QStringList shifts;
    for (const auto &iv : intervalsMs) {
        if (iv.second <= iv.first)
            continue;
        const double startSec = iv.first / 1000.0;
        const double endSec = iv.second / 1000.0;
        const double durSec = endSec - startSec;
        inside << QStringLiteral("between(t,%1,%2)")
                      .arg(startSec, 0, 'f', 3)
                      .arg(endSec, 0, 'f', 3);
        shifts << QStringLiteral("%1/TB*gte(T,%2)")
                      .arg(durSec, 0, 'f', 3)
                      .arg(endSec, 0, 'f', 3);
    }
    const QString keep = inside.isEmpty()
                             ? QStringLiteral("1")
                             : QStringLiteral("not(%1)").arg(inside.join(QLatin1Char('+')));
    const QString shiftExpr = shifts.join(QLatin1Char('+'));
    const QString vf = shifts.isEmpty()
                           ? QStringLiteral("select='%1',setpts=PTS-STARTPTS").arg(keep)
                           : QStringLiteral("select='%1',setpts='PTS-STARTPTS-(%2)'").arg(keep, shiftExpr);
    const QString af = shifts.isEmpty()
                           ? QStringLiteral("aselect='%1',asetpts=PTS-STARTPTS").arg(keep)
                           : QStringLiteral("aselect='%1',asetpts='PTS-STARTPTS-(%2)'").arg(keep, shiftExpr);

    QStringList args{QStringLiteral("-y"), QStringLiteral("-nostats"),
                     QStringLiteral("-loglevel"), QStringLiteral("error"),
                     QStringLiteral("-i"), input,
                     QStringLiteral("-map"), QStringLiteral("0:v:0"),
                     QStringLiteral("-vf"), vf};
    // Re-encode losslessly with the same RGB codec the intermediate used, so the
    // final conversion is bit-for-bit unaffected by the excise pass.
    const QSet<QString> &encoders = FfmpegUtil::encoders();
    if (encoders.contains(QStringLiteral("libx264rgb")) || encoders.isEmpty())
        args << QStringLiteral("-c:v") << QStringLiteral("libx264rgb")
             << QStringLiteral("-preset") << QStringLiteral("ultrafast")
             << QStringLiteral("-qp") << QStringLiteral("0");
    else if (encoders.contains(QStringLiteral("utvideo")))
        args << QStringLiteral("-c:v") << QStringLiteral("utvideo");
    else
        args << QStringLiteral("-c:v") << QStringLiteral("ffv1");
    // 0:a? = EVERY audio stream: with separate tracks a `0:a:0` here would
    // silently drop the microphone from any recording that was paused.
    if (hasAudio)
        args << QStringLiteral("-map") << QStringLiteral("0:a?")
             << QStringLiteral("-af") << af
             << QStringLiteral("-c:a") << QStringLiteral("flac");
    args << output;
    return args;
}

void GifRecorder::maybeExcisePauses(std::function<void()> thenConvert)
{
    if (m_pauseIntervals.isEmpty()) {
        thenConvert();
        return;
    }

    const QString excised = m_tempPath + QStringLiteral(".cut.mkv");
    QFile::remove(excised);
    // The spans are on m_elapsed, which starts with the process; the file
    // starts at the first sampled frame (see sampleFrame), later than that.
    QVector<QPair<qint64, qint64>> spans;
    const qint64 origin = qMax<qint64>(0, m_videoOriginMs);
    for (const auto &iv : std::as_const(m_pauseIntervals)) {
        if (iv.second > origin)
            spans.append({qMax<qint64>(0, iv.first - origin), iv.second - origin});
    }
    const QStringList args = QStringList{QStringLiteral("-progress"), QStringLiteral("pipe:1")}
                             + pauseExciseArgs(m_tempPath, excised, spans, m_hasAudio);

    auto *conv = new QProcess(this);
    m_converter = conv;
    watchProgress(conv, m_convertTotalMs, 0, 0.3);
    connect(conv, &QProcess::finished, this,
            [this, conv, excised, thenConvert](int code, QProcess::ExitStatus status) {
        if (m_converter != conv)
            return;
        const QByteArray out = conv->readAllStandardError();
        m_converter = nullptr;
        conv->deleteLater();
        if (code != 0 || status == QProcess::CrashExit || !QFile::exists(excised)) {
            qWarning() << out;
            QFile::remove(excised);
            QFile::remove(m_tempPath);
            fail(tr("Removing the paused sections failed"));
            return;
        }
        QFile::remove(m_tempPath);
        m_tempPath = excised; // conversion now reads the paused-sections-removed file
        m_liveEncoded = false; // which is lossless RGB again, so it is encoded
        m_progressFrom = 0.3;
        thenConvert();
    });
    connect(conv, &QProcess::errorOccurred, this,
            [this, conv, excised](QProcess::ProcessError error) {
        if (m_converter != conv || error != QProcess::FailedToStart)
            return;
        m_converter = nullptr;
        conv->deleteLater();
        QFile::remove(excised);
        QFile::remove(m_tempPath);
        fail(tr("ffmpeg could not be started. Is it installed?"));
    });
    // FailedToStart lands in the errorOccurred handler above - no blocking wait.
    conv->start(QStringLiteral("ffmpeg"), args);
}

void GifRecorder::convertToGif()
{
    // Captured at recording start (beginEncoding): the intermediate's nominal
    // rate (its DefaultDuration) is m_fps, so reading a mid-recording gifFps() change here
    // would quadruple/drop every frame relative to the container rate.
    const int fps = m_fps;
    // quality: 0 = fast/small, 1 = balanced, 2 = best. The filters themselves
    // live in gifPaletteGenFilter/gifPaletteUseFilter - the trim editor renders
    // a GIF cut through the same two passes.
    const int q = qBound(0, m_settings->gifQuality(), 2);
    const QString dither = FfmpegUtil::gifPaletteUseFilter(q);

    // True two-pass. A single split-graph command (`split[a][b];[a]palettegen…`)
    // buffers every decoded [b] frame in RAM until palettegen hits EOF - ~3 GB
    // for 30 s of 1080p, >10 GB for 4K - driving the machine into swap. The
    // temp file is on disk anyway; decoding the lossless intermediate twice
    // is cheap by comparison.
    m_palettePath = m_tempPath + QStringLiteral(".palette.png");
    const QString vf = QStringLiteral("fps=%1,%2").arg(fps).arg(FfmpegUtil::gifPaletteGenFilter(q));

    auto *conv = new QProcess(this);
    m_converter = conv;
    // palettegen emits its one frame at EOF, so this pass only moves at the end.
    watchProgress(conv, m_convertTotalMs, m_progressFrom, m_progressFrom + (1 - m_progressFrom) * 0.25);
    connect(conv, &QProcess::finished, this, [this, conv, fps, dither](int code, QProcess::ExitStatus) {
        if (m_converter != conv)
            return;
        const QByteArray out = conv->readAllStandardError();
        m_converter = nullptr;
        conv->deleteLater();
        if (code != 0) {
            qWarning() << out;
            QFile::remove(m_tempPath);
            QFile::remove(m_palettePath);
            fail(tr("GIF conversion failed"));
            return;
        }
        convertToGifRender(fps, dither);
    });
    connect(conv, &QProcess::errorOccurred, this, [this, conv](QProcess::ProcessError error) {
        if (m_converter != conv || error != QProcess::FailedToStart)
            return;
        m_converter = nullptr;
        conv->deleteLater();
        QFile::remove(m_tempPath);
        fail(tr("ffmpeg could not be started. Is it installed?"));
    });
    conv->start(QStringLiteral("ffmpeg"),
                {QStringLiteral("-y"), QStringLiteral("-nostats"),
                 QStringLiteral("-loglevel"), QStringLiteral("error"),
                 QStringLiteral("-progress"), QStringLiteral("pipe:1"),
                 QStringLiteral("-i"), m_tempPath,
                 QStringLiteral("-vf"), vf, m_palettePath});
    // FailedToStart lands in the errorOccurred handler above - no blocking wait.
}

void GifRecorder::convertToGifRender(int fps, const QString &paletteUse)
{
    const QString lavfi = QStringLiteral("fps=%1[x];[x][1:v]%2").arg(fps).arg(paletteUse);

    auto *conv = new QProcess(this);
    m_converter = conv;
    watchProgress(conv, m_convertTotalMs, m_progressFrom + (1 - m_progressFrom) * 0.25, 1);
    connect(conv, &QProcess::finished, this, [this, conv](int code, QProcess::ExitStatus) {
        if (m_converter != conv)
            return;
        const QByteArray out = conv->readAllStandardError();
        m_converter = nullptr;
        conv->deleteLater();
        QFile::remove(m_tempPath);
        QFile::remove(m_palettePath);
        if (code != 0) {
            qWarning() << out;
            fail(tr("GIF conversion failed"));
            return;
        }
        const QString path = m_outPath;
        cleanup();
        emit finished(path);
    });
    connect(conv, &QProcess::errorOccurred, this, [this, conv](QProcess::ProcessError error) {
        if (m_converter != conv || error != QProcess::FailedToStart)
            return;
        m_converter = nullptr;
        conv->deleteLater();
        QFile::remove(m_tempPath);
        QFile::remove(m_palettePath);
        fail(tr("ffmpeg could not be started. Is it installed?"));
    });
    conv->start(QStringLiteral("ffmpeg"),
                {QStringLiteral("-y"), QStringLiteral("-nostats"),
                 QStringLiteral("-loglevel"), QStringLiteral("error"),
                 QStringLiteral("-progress"), QStringLiteral("pipe:1"),
                 QStringLiteral("-i"), m_tempPath,
                 QStringLiteral("-i"), m_palettePath,
                 QStringLiteral("-lavfi"), lavfi, m_outPath});
    // FailedToStart lands in the errorOccurred handler above - no blocking wait.
}

void GifRecorder::convertVideo()
{
    // Resolving the "auto" encoder can probe hardware with a blocking QProcess
    // (up to 8 s per cold probe). The cache is warmed at startup, but a first
    // conversion racing that warm-up would stall the GUI - resolve on a pool
    // thread and hop back. Settings are read HERE, on the GUI thread; the
    // worker only touches the static, mutex-guarded probe cache.
    const QString choice = m_settings->videoEncoder();
    auto *watcher = new QFutureWatcher<QString>(this);
    connect(watcher, &QFutureWatcher<QString>::finished, this, [this, watcher] {
        const QString encoder = watcher->result();
        watcher->deleteLater();
        if (m_state != Converting)
            return; // aborted while the probe ran
        convertVideoWith(encoder);
    });
    const Output output = m_output;
    watcher->setFuture(QtConcurrent::run([choice, output]() -> QString {
        if (output == WebM) {
            // WebM carries only VP8/VP9/AV1 - the H.264 hardware paths never
            // applied, so conversion sat on libvpx-vp9 regardless of the
            // encoder setting. AV1 NVENC (RTX 40+) muxes into WebM fine and is
            // the escape hatch: measured on a 30 s 1440p clip, 5.0x realtime
            // vs libvpx's 1.4x, SSIM 0.9996 vs 0.9984. Probed HERE (pool
            // thread) so convertVideoWith never runs a cold 8 s probe on the
            // GUI thread. An explicit "software" (or "vaapi" - no AV1 VAAPI
            // path, see convertVideoWith) keeps VP9.
            if (choice != QLatin1String("software") && choice != QLatin1String("vaapi")
                && FfmpegUtil::hardwareEncoderWorks(QStringLiteral("av1-nvenc")))
                return QStringLiteral("av1-nvenc");
            return QStringLiteral("software");
        }
        if (choice != QLatin1String("auto"))
            return choice;
        if (FfmpegUtil::hardwareEncoderWorks(QStringLiteral("nvenc")))
            return QStringLiteral("nvenc");
        if (FfmpegUtil::hardwareEncoderWorks(QStringLiteral("vaapi")))
            return QStringLiteral("vaapi");
        return QStringLiteral("software");
    }));
}

void GifRecorder::convertVideoWith(const QString &encoder)
{
    // Re-encode the lossless temp into a shareable MP4 (H.264) or WebM (VP9).
    const int crf = UnisicVideo::crfFromPercent(m_settings->videoQualityPercent());
    QStringList args{QStringLiteral("-y"), QStringLiteral("-nostats"),
                     QStringLiteral("-loglevel"), QStringLiteral("error"),
                     QStringLiteral("-progress"), QStringLiteral("pipe:1"),
                     QStringLiteral("-i"), m_tempPath};
    if (m_liveEncoded) {
        args << QStringLiteral("-c:v") << QStringLiteral("copy")
             << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    } else if (m_output == WebM && encoder == QLatin1String("av1-nvenc")
        && FfmpegUtil::hardwareEncoderAvailable(QStringLiteral("av1-nvenc"))) {
        // -cq shares the 0-51 CRF scale; at 20 measured SSIM 0.9996 (above
        // VP9's 0.9984 at the same setting), file +18%. AV1 VAAPI is
        // deliberately NOT wired as a sibling: no hardware here to verify its
        // quality mapping on, and VAAPI listings lie (vp9_vaapi precedent).
        args << QStringLiteral("-c:v") << QStringLiteral("av1_nvenc")
             << QStringLiteral("-preset") << QStringLiteral("p4")
             << QStringLiteral("-cq") << QString::number(crf)
             << QStringLiteral("-b:v") << QStringLiteral("0")
             << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p");
    } else if (m_output == WebM) {
        // Without -deadline/-cpu-used libvpx-vp9 defaults to good/cpu-used 0,
        // i.e. 0.1–0.3× realtime - minutes of conversion for a 1-minute clip.
        // Re-tuning on a 16-thread box (30 s 1440p clip): cpu-used 5..8 and
        // tile-columns 0..3 all land within noise (19-22 s) - libvpx plateaus
        // near 4 cores here, so there is nothing further to win in these knobs.
        args << QStringLiteral("-c:v") << QStringLiteral("libvpx-vp9")
             << QStringLiteral("-crf") << QString::number(crf)
             << QStringLiteral("-b:v") << QStringLiteral("0")
             // deadline=realtime + cpu-used 5, measured on an 11 s 1440p clip:
             // 14.5 s -> 4.8 s, SSIM 0.99866 -> 0.99844 (invisible), file +15%.
             // Do NOT "improve" this to cpu-used 6 with deadline=good: that is
             // reproducibly 2.4x SLOWER than cpu-used 4, not faster.
             // There is no usable VP9 hardware path to fall back on either - a
             // listed vp9_vaapi failed to encode at all on the box this was
             // tuned on (AV1 NVENC above is the only hardware WebM escape).
             << QStringLiteral("-deadline") << QStringLiteral("realtime")
             << QStringLiteral("-cpu-used") << QStringLiteral("5")
             << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p")
             << QStringLiteral("-row-mt") << QStringLiteral("1");
    } else if (encoder == QLatin1String("vaapi")
               && FfmpegUtil::hardwareEncoderAvailable(QStringLiteral("vaapi"))) {
        const int qp = qBound(1, crf, 40);
        args << QStringLiteral("-vaapi_device") << QStringLiteral("/dev/dri/renderD128")
             << QStringLiteral("-vf") << QStringLiteral("format=nv12,hwupload")
             << QStringLiteral("-c:v") << QStringLiteral("h264_vaapi")
             << QStringLiteral("-qp") << QString::number(qp)
             << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    } else if (encoder == QLatin1String("nvenc")
               && FfmpegUtil::hardwareEncoderAvailable(QStringLiteral("nvenc"))) {
        args << QStringLiteral("-c:v") << QStringLiteral("h264_nvenc")
             << QStringLiteral("-preset") << QStringLiteral("p4")
             << QStringLiteral("-cq") << QString::number(crf)
             << QStringLiteral("-b:v") << QStringLiteral("0")
             << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p")
             << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    } else if (FfmpegUtil::encoders().contains(QStringLiteral("libx264"))
               || FfmpegUtil::encoders().isEmpty()) {
        args << QStringLiteral("-c:v") << QStringLiteral("libx264")
             << QStringLiteral("-preset") << QStringLiteral("veryfast")
             << QStringLiteral("-crf") << QString::number(crf)
             << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p")
             << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    } else {
        // No GPL x264: OpenH264. It has no CRF mode, so
        // approximate the quality setting with a bitrate.
        const int mbps = qBound(2, (51 - crf) / 3, 16);
        args << QStringLiteral("-c:v") << QStringLiteral("libopenh264")
             << QStringLiteral("-b:v") << QStringLiteral("%1M").arg(mbps)
             << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p")
             << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    }
    if (m_hasAudio)
        args << QStringLiteral("-map") << QStringLiteral("0:v:0")
             << finalAudioArgs(m_output == WebM, m_audioTrackTitles);
    args << m_outPath;

    auto *conv = new QProcess(this);
    m_converter = conv;
    watchProgress(conv, m_convertTotalMs, m_progressFrom, 1);
    connect(conv, &QProcess::finished, this, [this, conv](int c, QProcess::ExitStatus) {
        if (m_converter != conv)
            return;
        const QByteArray out = conv->readAllStandardError();
        m_converter = nullptr;
        conv->deleteLater();
        QFile::remove(m_tempPath);
        if (c != 0) {
            qWarning() << out;
            fail(tr("Video conversion failed"));
            return;
        }
        const QString path = m_outPath;
        cleanup();
        emit finished(path);
    });
    connect(conv, &QProcess::errorOccurred, this, [this, conv](QProcess::ProcessError error) {
        if (m_converter != conv || error != QProcess::FailedToStart)
            return;
        m_converter = nullptr;
        conv->deleteLater();
        QFile::remove(m_tempPath);
        fail(tr("ffmpeg could not be started. Is it installed?"));
    });
    // FailedToStart lands in the errorOccurred handler above - no blocking wait.
    conv->start(QStringLiteral("ffmpeg"), args);
}

void GifRecorder::abort()
{
    ++m_aborts;
    m_sampler.stop();
    m_maxTimer.stop();
    m_elapsedTick.stop();
    m_stopWatchdog.stop();
    stopClickCapture();
    stopKeyCapture();
    if (m_grabber) {
        m_grabber->stop();
        m_grabber->deleteLater();
        m_grabber = nullptr;
    }
    // fail() (and thus abort()) can run inside a ScreenCastSession signal
    // emission - deleting the sender there is UB, so defer.
    if (m_session) {
        m_session->disconnect(this);
        m_session->deleteLater();
        m_session = nullptr;
    }
    // Same deferred-delete rule: closing the wl stream object ends the cast.
    if (m_kwinStream) {
        m_kwinStream->disconnect(this);
        m_kwinStream->deleteLater();
        m_kwinStream = nullptr;
    }
    m_nativeStream = false;
    QStringList doomed = m_audioFifoPaths;
    if (!m_tempPath.isEmpty())
        doomed << m_tempPath;
    if (!m_palettePath.isEmpty())
        doomed << m_palettePath;
    // Aborting mid-conversion leaves a truncated file in the save directory.
    if (m_state == Converting && !m_outPath.isEmpty())
        doomed << m_outPath;
    // Every stop gets the whole list: whichever process exits last finds
    // nothing holding the files any more, whatever order they die in.
    FfmpegUtil::stopProcess(m_ffmpeg, doomed);
    m_audioCaptures.clear();
    FfmpegUtil::stopProcess(m_converter, doomed);
    for (QProcess *&pw : m_appAudio)
        FfmpegUtil::stopProcess(pw, doomed);
    m_appAudio.clear();
    // The stop drops the exporter's own finished handler, which owned its
    // snapshot copy and half-written output, so they go once that ffmpeg is
    // gone: Windows refuses to delete a file it still holds.
    QProcess *exporter = m_replayExporter;
    FfmpegUtil::stopProcess(m_replayExporter, doomed);
    if (exporter) {
        QObject::connect(exporter, &QObject::destroyed,
                         [out = m_replayExportPath, snapshot = m_replaySnapshotDir] {
                             if (!out.isEmpty())
                                 QFile::remove(out);
                             if (!snapshot.isEmpty())
                                 QDir(snapshot).removeRecursively();
                         });
        m_replayExportPath.clear();
        m_replaySnapshotDir.clear();
    }
    cleanup();
}

void GifRecorder::cleanup()
{
    m_state = Idle;
    ++m_attempt;
    // Return the exposed pause state to un-paused on EVERY termination (a fail()
    // while paused reaches here via abort() without going through togglePause),
    // so recordingPaused() can't report a stale "paused" after we go Idle.
    if (m_paused) {
        m_paused = false;
        emit pausedChanged();
    }
    m_pauseStartMs = 0;
    m_pausedTotalMs = 0;
    m_maxRemainingMs = 0;
    m_pauseIntervals.clear();
    m_tempPath.clear();
    m_palettePath.clear();
    m_outPath.clear();
    for (const QString &fifo : std::as_const(m_audioFifoPaths))
        QFile::remove(fifo);
    // Never delete an in-flight replay export's inputs/output: the Replay stop
    // path reaches cleanup() via the segment-muxer finished handler while a Save
    // may still be running. Its own finished/errorOccurred handlers own the
    // snapshot dir + output file; only reclaim them here when no exporter is live.
    if (!m_replayExporter && !m_replaySnapshot) {
        if (!m_replayExportPath.isEmpty())
            QFile::remove(m_replayExportPath);
        if (!m_replaySnapshotDir.isEmpty())
            QDir(m_replaySnapshotDir).removeRecursively();
        m_replayExportPath.clear();
        m_replaySnapshotDir.clear();
    }
    m_audioFifoPaths.clear();
    if (!m_replayDir.isEmpty()) {
        if (m_replaySnapshot) {
            // Only abort()/fail() reach here with a live copy (a normal stop waits
            // for it first), and abort() bumps m_aborts, so the result is discarded.
            m_replaySnapshot->future().cancel();
            m_replaySnapshot->waitForFinished(); // a clip copy still reads the ring
        }
        QDir(m_replayDir).removeRecursively();
        dropEmptyRingBase(m_replayDir);
    }
    m_replayDir.clear();
    m_encodeCrop = {};
    m_encodeSize = {};
    m_replayStamp = {};
    m_windowUuid.clear();
    m_windowNamed = false;
    m_targetScreen = nullptr;
    m_hasAudio = false;
    m_audioTrackTitles.clear();
    m_lastFrame.clear();
    m_elapsed.invalidate();
    emit elapsedChanged();
}

void GifRecorder::fail(const QString &msg)
{
    // Single-fire: a streamError/formatReady queued from the PipeWire thread
    // just before abort() is still delivered after it (disconnect/deleteLater
    // don't cancel already-posted queued calls) - without this guard a cancel
    // during Starting could re-enter here and emit a second failed().
    if (m_state == Idle)
        return;
    qWarning() << "GifRecorder:" << msg;
    // An involuntary end of a ring that keeps the session must not take the
    // session with it: abort() discards the ring, so its segments move first.
    QString kept;
    if (m_output == Replay && m_keepSession && !m_replayDir.isEmpty()
        && msg != QLatin1String("cancelled")) {
        const bool hasSegments = std::ranges::any_of(
            QDir(m_replayDir).entryInfoList({QStringLiteral("segment-*.mkv")}, QDir::Files),
            [](const QFileInfo &f) { return f.size() > 0; });
        if (hasSegments) {
            kept = keepFailedSession(m_replayDir);
            m_replayDir.clear();
        }
    }
    abort();
    emit failed(kept.isEmpty() ? msg
                               : msg + QLatin1String(". ")
                                     + tr("The session recording is kept in %1").arg(QDir::toNativeSeparators(kept)));
}
