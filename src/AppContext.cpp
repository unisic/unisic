#include "AppContext.h"
#include "unisic_build_date.h" // generated into the build dir (cmake/BuildDate.cmake)
#include "Settings.h"
#include "capture/CaptureManager.h"
#include "capture/KWinScreenShot2.h"
#include "capture/ScrollCaptureController.h"
#include "capture/KWinForceBlur.h"
#include "capture/KWinWindowGeometry.h"
#include "overlay/OverlayController.h"
#include "upload/UploadManager.h"
#include "upload/RegularFile.h"
#include "upload/FolderWatch.h"
#include "actions/ExternalActionRunner.h"
#include "history/HistoryStore.h"
#include "history/CaptureStats.h"
#include "history/HistoryFilterModel.h"
#include "hotkeys/GlobalHotkeys.h"
#include "hotkeys/ShortcutFormat.h"
#include "diag/CrashHandler.h"
#include "diag/DiagLog.h"
#include "diag/RuntimeTools.h"
#include "diag/SmokeSupport.h"
#include "notify/NativeSound.h"

#include <csignal>
#include <QTemporaryFile>
#include "update/UpdateChecker.h"
#include "update/VersionCompare.h"
#include "hotkeys/PortalGlobalShortcuts.h"
#include "hotkeys/X11Hotkeys.h"
#include "record/X11ShmGrabber.h"
#include "record/GameDetector.h"
#include "record/GameArt.h"
#include "record/GameMatch.h"
#include <QThread>
#include "record/AudioCapture.h"
#include "record/GifRecorder.h"
#include "record/VideoQuality.h"
#include "media/FfmpegUtil.h"
#include "record/InputPermission.h"
#include "record/CursorOverlayPainter.h"
#include "record/KeystrokeOverlayPainter.h"
#include <linux/input-event-codes.h>
#include "capture/ScreenCastSession.h"
#include "capture/KWinScreencasting.h"
#include <QCursor>
#include "record/RecordBorderController.h"
#include "record/TrimController.h"
#include "record/ClipGraph.h"
#include "editor/EditorSession.h"
#include "editor/ImageEffects.h"
#include "PreviewController.h"
#include "notify/NotifCard.h"
#include "notify/CaptureNotification.h"
#include "notify/DesktopNotifier.h"
#include "notify/NotificationInhibitor.h"
#include "notify/LayerShellNotifier.h"
#include "notify/ClipOsd.h"
#include <LayerShellQt/window.h>
#include <QMargins>
#include "theme/ThemeController.h"
#include "theme/ThemeJson.h"
#include "editor/AnnotationCanvas.h"
#include "ConfigPath.h"
#include "FilenameTemplate.h"
#include "ImageEncode.h"
#include <QSaveFile>
#include "ocr/OcrEngine.h"
#include "ocr/OcrEngines.h"
// zxing-cpp 3 removed MultiFormatWriter/BitMatrix in favour of CreateBarcode.
#if __has_include(<ZXing/MultiFormatWriter.h>)
#include <ZXing/BitMatrix.h>
#include <ZXing/MultiFormatWriter.h>
#else
#include <ZXing/CreateBarcode.h>
#include <ZXing/Barcode.h>
#endif
// Clipboard offers (the KDE force-image-copy hint), clipboard reads and drop
// payloads all speak QMimeData; KSystemClipboard consumes the same objects.
#include <QMimeData>
#include <KSystemClipboard>
#include <QGuiApplication>
#include <QtMath>
#include <QScreen>
#include <QRegion>
#include <QPointer>
#include <QClipboard>
#include <QQmlEngine>
#include <QQmlApplicationEngine>
#include <QTranslator>
#include <QLibraryInfo>
#include <QLocale>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQuickItem>
#include <QQuickWindow>
#include <QSystemTrayIcon>
#include <QMenu>
#include <QSet>
#include <QHash>
#include <QIcon>
#include <QSize>
#include <QColor>
#include <QPainter>
#include <QImageReader>
#include <QStyleHints>
#include <QFileSystemWatcher>
#include <QFutureWatcher>
#include <QFileDialog>
#include <QKeySequence>
#include <QDesktopServices>
#include <QDateTime>
#include <QElapsedTimer>
#include <QDir>
#include <QBuffer>
#include <QPageSize>
#include <QPdfWriter>
#include <QTimer>
#include <QProcess>
#include <QPainter>
#include <QFile>
#include <QFileInfo>
#include <QTemporaryFile>
#include <QTcpServer>
#include <QTcpSocket>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonValue>
#include <QRegularExpression>
#include <QUuid>
#include <QMetaProperty>
#include <QStandardPaths>
#include <QMouseEvent>
#include <QtConcurrentRun>
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusServiceWatcher>
#include <QDBusConnectionInterface>
#include <QDBusReply>
#include <QDebug>
#include <functional>
#include <memory>
#if defined(__GLIBC__)
#include <malloc.h>
#endif

AppContext::AppContext(QObject *parent)
    : QObject(parent)
    , m_settings(new Settings(this))
    , m_capture(new CaptureManager(m_settings, this))
    , m_overlay(new OverlayController(this, this))
    , m_uploads(new UploadManager(m_settings, this))
    , m_history(new HistoryStore(this))
    , m_hotkeys(new GlobalHotkeys(this))
    , m_recorder(new GifRecorder(m_settings, this))
    , m_replay(new GifRecorder(m_settings, this))
{
    m_notifier = new DesktopNotifier(this, this);
    m_dnd = new NotificationInhibitor(this);
    m_actionRunner = new ExternalActionRunner(this);
    // Created up front, not on first use: over data-control it learns the
    // current selection one roundtrip after it exists, so a lazy first read
    // (Upload clipboard, QR of copied text) found the clipboard empty.
    KSystemClipboard::instance();
    // Keystroke-badge colors follow the active theme (incl. custom themes).
    // Resolved lazily at key-capture start - m_engine is null here.
    const auto keystrokeTheme = [this]() -> QPair<QColor, QColor> {
        if (m_engine) {
            if (QObject *theme = m_engine->singletonInstance<QObject *>(
                    QStringLiteral("Unisic.Kit"), QStringLiteral("Theme")))
                return {theme->property("keystrokeBg").value<QColor>(),
                        theme->property("keystrokeText").value<QColor>()};
        }
        return {QColor(), QColor()};
    };
    m_recorder->setKeystrokeThemeProvider(keystrokeTheme);
    m_replay->setKeystrokeThemeProvider(keystrokeTheme);
    refreshWatermarkImage();
    connect(m_settings, &Settings::watermarkImagePathChanged,
            this, &AppContext::refreshWatermarkImage);
    // The Settings preview has to re-render on every knob the watermark has,
    // including the master switch (it shows the bare mock when off) and the
    // logo path (whose own handler above decodes the file first - connecting
    // after it means the preview never renders a stale logo).
    for (auto sig : { &Settings::watermarkEnabledChanged, &Settings::watermarkTextChanged,
                      &Settings::watermarkOpacityChanged, &Settings::watermarkPositionChanged,
                      &Settings::watermarkTypeChanged, &Settings::watermarkImagePathChanged,
                      &Settings::watermarkPatternChanged, &Settings::watermarkScaleChanged })
        connect(m_settings, sig, this, [this] {
            ++m_watermarkPreviewRev;
            emit watermarkPreviewChanged();
        });
    for (auto sig : { &Settings::replayWatermarkEnabledChanged, &Settings::replayWatermarkTextChanged,
                      &Settings::replayWatermarkOpacityChanged, &Settings::replayWatermarkPositionChanged,
                      &Settings::replayWatermarkTypeChanged, &Settings::replayWatermarkImagePathChanged,
                      &Settings::replayWatermarkScaleChanged })
        connect(m_settings, sig, this, [this] {
            ++m_replayWatermarkPreviewRev;
            emit replayWatermarkPreviewChanged();
            // A running recording picks the change up on its next frame.
            m_recorder->buildReplayStamp();
            m_replay->buildReplayStamp();
        });

    m_updater = new UpdateChecker(m_settings, this);
    m_bgRemover = new BackgroundRemover(this);
    // Tray entry follows availability flips only - stateChanged also fires per
    // download-progress chunk and would rebuild the tray continuously.
    connect(m_updater, &UpdateChecker::availabilityChanged, this, &AppContext::setupTray);
    connect(m_updater, &UpdateChecker::updateFound, this, [this](const QString &v) {
        // Also a system notification, once per version like the rest of this
        // handler: the in-app toast needs the window open, and the app spends
        // its day in the tray. Never while recording: the grab would film it.
        // shortcut: needs a tray (QSystemTrayIcon sends it through the
        // desktop's notification service); GNOME without the AppIndicator
        // extension gets the toast only. Upgrade to a direct
        // org.freedesktop.Notifications call if that matters.
        if (m_tray && m_settings->showNotifications() && !recording() && !instantReplayActive()) {
            m_trayMessageMs = QDateTime::currentMSecsSinceEpoch();
            m_tray->showMessage(tr("Unisic %1 is available").arg(v),
                                m_updater->canSelfUpdate()
                                    ? tr("It installs itself in the background. Click to open Unisic.")
                                    : m_updater->canInstallViaScript()
                                          ? tr("Click to open Unisic and install it.")
                                          : tr("Update it the way you installed Unisic. Click to open it."));
        }
        // Native package install: no silent self-update path, but we CAN offer to
        // run install.sh in a terminal. Ask instead of toasting - QML opens the
        // "Install now?" prompt (once per version, gated by updateFound itself).
        if (m_updater->canInstallViaScript()) {
            emit installerUpdatePromptRequested(v);
            return;
        }
        showToast(m_updater->canSelfUpdate()
                      ? tr("Unisic %1 is available - updating automatically").arg(v)
                      : tr("Unisic %1 is available").arg(v));
    });
    // The install.sh-in-a-terminal path started (or couldn't): tell the user.
    connect(m_updater, &UpdateChecker::installerLaunched, this,
            [this](bool ok, const QString &detail) {
                showToast(ok ? tr("Opened a terminal to install the update.")
                             : tr("Couldn't start the update: %1").arg(detail),
                          !ok);
            });
    connect(m_updater, &UpdateChecker::installed, this, [this](const QString &v) {
        setupTray(); // the entry flips to "Restart to update"
        if (tryUpdateRestart())
            return;
        // Busy right now - tell the user it's ready and keep retrying quietly
        // until the app goes idle (recording over, editors closed, window
        // hidden back into the tray).
        showToast(tr("Unisic %1 installed - it will start on the next launch").arg(v));
        if (!m_updateRestartTimer) {
            m_updateRestartTimer = new QTimer(this);
            m_updateRestartTimer->setInterval(60 * 1000);
            connect(m_updateRestartTimer, &QTimer::timeout, this, [this] {
                if (tryUpdateRestart())
                    m_updateRestartTimer->stop();
            });
        }
        m_updateRestartTimer->start();
    });

    connect(m_hotkeys, &GlobalHotkeys::activated, this, &AppContext::dispatchHotkey);
    // Live two-way sync: a KCM edit updates the app's stored/displayed key.
    connect(m_hotkeys, &GlobalHotkeys::shortcutChanged, this,
            &AppContext::syncHotkeyFromDaemon);
    // The new key may be free (drop the row's conflict mark) or held elsewhere.
    connect(m_hotkeys, &GlobalHotkeys::shortcutChanged, this,
            [this](const QString &actionId, const QString &portable) {
                recheckHotkeyConflict(actionId, GlobalHotkeys::keysFor(portable), false, true);
            });

    connect(m_recorder, &GifRecorder::started, this, &AppContext::recordingChanged);
    connect(m_recorder, &GifRecorder::pausedChanged, this, &AppContext::recordingChanged);
    connect(this, &AppContext::recordingChanged, this, &AppContext::flushHeldProblem);
    // Portal approved + stream live, but encoding is HELD: run the countdown /
    // start cue, then commit. The start sound is played here (before commit), not
    // on started(), so it is never captured in the recording.
    const auto onArmed = [this](GifRecorder *from) {
        if (!m_recordHoldActive || from != m_countdownTarget)
            return;
        const int secs = m_pendingCountdownSecs;
        m_pendingCountdownSecs = 0;
        if (secs > 0)
            runRecordCountdownVisuals(secs); // ends in commitRecordingAfterCue()
        else
            commitRecordingAfterCue();       // start-sound pre-roll only
    };
    connect(m_recorder, &GifRecorder::armed, this, [this, onArmed] { onArmed(m_recorder); });
    connect(m_replay, &GifRecorder::armed, this, [this, onArmed] { onArmed(m_replay); });
    // Badge/unbadge the tray icon as recording starts and stops.
    connect(this, &AppContext::recordingChanged, this, &AppContext::applyTrayIcon);
    connect(this, &AppContext::recordingChanged, this, &AppContext::updateGameDetector);
    connect(m_recorder, &GifRecorder::started, this, [this] {
        // Region recordings carry a pending rect. Gate on the LIVE recording
        // actually being a Region one: a stale pending rect (set by a region
        // callback whose start() no-op'd because another recording had already
        // begun) must never frame a full-screen/window recording - that frame
        // would be baked into the output.
        if (m_recorder->sourceType() == GifRecorder::Region && !m_pendingRecordRegion.isEmpty())
            showRecordBorder(m_pendingRecordRegion, m_pendingRecordScreen);
        // A full-screen recording has no outside for a frame, so it gets the
        // badge alone, and only where the frames leave our windows out: a badge
        // the recording films would be in every frame of it.
        else if (QScreen *s = m_recorder->screenWithoutOwnWindows())
            showRecordBorder(QRect(QPoint(), s->geometry().size() * s->devicePixelRatio()), s, 0, false,
                             QSize(), /*badgeOnly=*/true);
        // Our own window is in frame exactly like anything else: a recording
        // started from the Record page otherwise films the page that started it.
        // Here rather than at the trigger because the countdown renders as a
        // toast INSIDE that window; endCaptureIsolation() puts it back, and the
        // converting/failed signals that call it cover every way a recording can
        // end.
        hideOwnWindowForCapture();
        m_recordHoldsWindow = true;
    });
    // Never hides the window for the instant-replay ring: that rolls for as
    // long as the user leaves it armed, and taking the window away for an
    // open-ended period is not "for the duration of a capture", it is losing
    // the window.
    connect(m_replay, &GifRecorder::started, this, [this] {
        emit recordingChanged();
        const int secs = m_settings->instantReplaySeconds();
        const QString length = secs < 60 ? tr("%1 s").arg(secs) : tr("%1 min").arg(secs / 60);
        const QString keys = m_settings->hotkeyInstantReplay().section(QLatin1Char(','), 0, 0).trimmed();
        showClipIndicator(tr("Instant replay on"),
                          keys.isEmpty()
                              ? tr("Keeping the last %1").arg(length)
                              : tr("%1 saves the last %2")
                                    .arg(QKeySequence::fromString(keys, QKeySequence::PortableText)
                                             .toString(QKeySequence::NativeText),
                                         length),
                          QStringLiteral("rec"));
    });
    connect(m_recorder, &GifRecorder::elapsedChanged, this, &AppContext::recordSecondsChanged);
    connect(m_recorder, &GifRecorder::converting, this, [this] {
        m_converting = true;
        m_recordHoldsWindow = false;
        endCaptureIsolation();
        hideRecordBorder(); // capture is over; the frame must not linger over encoding
        emit recordingChanged();
        showToast(tr("Encoding…"));
    });
    connect(m_replay, &GifRecorder::converting, this, [this] {
        m_replayStopping = true; // stopping the ring encodes nothing
        emit recordingChanged();
        showClipIndicator(tr("Instant replay off"), QString(), QStringLiteral("rec"), 1800);
    });
    connect(m_recorder, &GifRecorder::finished, this, [this](const QString &path, const QString &origin) {
        m_converting = false;
        qInfo() << "Recording finished:" << (path.isEmpty() ? QStringLiteral("no file") : path);
        onRecordingFinished(path, origin);
    });
    connect(m_replay, &GifRecorder::finished, this, [this](const QString &path, const QString &origin) {
        // A clip leaves the ring running; an empty origin is the ring stopping.
        if (origin.isEmpty())
            m_replayStopping = false;
        if (path.isEmpty())
            qInfo() << "Instant replay stopped";
        else
            qInfo() << "Saved" << origin << path;
        onRecordingFinished(path, origin);
    });
    for (GifRecorder *r : {m_recorder, m_replay}) {
        connect(r, &GifRecorder::started, this, [r, this] {
            qInfo() << (r == m_replay ? "Instant replay started" : "Recording started");
        });
        connect(r, &GifRecorder::saveProgress, this, [this, r](qreal p) { setSaveProgress(p, r); });
        connect(r, &GifRecorder::replayExportFailed, this, [this, r] { setSaveProgress(-1, r); });
        connect(r, &GifRecorder::failed, this, [this, r] { setSaveProgress(-1, r); });
        // The ring stopping (no file) leaves a clip export it runs on the bar.
        connect(r, &GifRecorder::finished, this, [this, r](const QString &path) {
            if (r == m_recorder || !path.isEmpty())
                setSaveProgress(-1, r);
        });
    }
    connect(m_settings, &Settings::instantReplayAutoChanged, this, &AppContext::applyInstantReplayAuto);
    // Queued: the recorder signals before it is fully idle, and the ring must
    // read as stopped by then or the dot comes back after a stop.
    connect(this, &AppContext::recordingChanged, this, &AppContext::updateReplayDot, Qt::QueuedConnection);
    connect(m_replay, &GifRecorder::failed, this, &AppContext::updateReplayDot, Qt::QueuedConnection);
    connect(m_settings, &Settings::clipStatusDotChanged, this, &AppContext::updateReplayDot);
    connect(m_settings, &Settings::clipStatusCornerChanged, this, &AppContext::updateReplayDot);
    // After startup settles (portal probe, tray), not on the startup path. A
    // stop pressed before then (the emergency stop) cancels it too.
    QTimer::singleShot(3000, this, [this, gen = m_replayStartGen] {
        if (gen == m_replayStartGen)
            applyInstantReplayAuto();
    });
    // Up to 0.8.10-test8 GameMode's Steam Runtime helpers were taken for games.
    QStringList games = m_settings->recentGames();
    if (games.removeIf([](const QString &e) { return GameMatch::notAGame(e.section(QLatin1Char('\t'), 1, 1)); }) > 0)
        m_settings->setRecentGames(games);
    QTimer::singleShot(3000, this, &AppContext::fillGameCovers);
    // A key being typed changes on every character: ask once it rests.
    auto *keyRest = new QTimer(this);
    keyRest->setSingleShot(true);
    keyRest->setInterval(1500);
    connect(keyRest, &QTimer::timeout, this, &AppContext::fillGameCovers);
    connect(m_settings, &Settings::steamGridDbKeyChanged, keyRest, qOverload<>(&QTimer::start));
    connect(m_settings, &Settings::gameArtWikipediaChanged, keyRest, qOverload<>(&QTimer::start));
    connect(m_replay, &GifRecorder::replayExportFailed, this, [this](const QString &error) {
        showToast(tr("Instant replay failed: %1").arg(error), true);
        showClipIndicator(tr("Clip not saved"), error, QStringLiteral("error"), 4000);
    });
    // A failure can land before arming (portal denied): clear the pending
    // hold so a later recording can't inherit it.
    const auto dropHold = [this](GifRecorder *from) {
        if (m_countdownTarget != from)
            return;
        m_pendingCountdownSecs = 0;
        m_recordHoldActive = false;
        m_countdownTarget = nullptr;
        m_countdownTimer = nullptr; // its next tick sees it is stale and stops
    };
    connect(m_recorder, &GifRecorder::failed, this, [this, dropHold](const QString &e) {
        m_converting = false;
        m_recordHoldsWindow = false;
        endCaptureIsolation();
        dropHold(m_recorder);
        hideRecordBorder();
        emit recordingChanged();
        if (e != QLatin1String("cancelled"))
            showToast(tr("Recording failed: %1").arg(e), true);
    });
    connect(m_replay, &GifRecorder::failed, this, [this, dropHold](const QString &e) {
        m_replayStopping = false;
        dropHold(m_replay);
        emit recordingChanged();
        if (e != QLatin1String("cancelled"))
            showToast(tr("Instant replay failed: %1").arg(e), true);
    });

    // A history file that could not be trashed still gets its entry removed;
    // let the user know the file is still on disk.
    connect(m_history, &HistoryStore::fileTrashFailed, this, [this](const QString &path) {
        showToast(tr("Could not move %1 to trash; the file is still on disk").arg(path), true);
    });
    const auto showProblem = [this](const QString &message) { showToast(message, true); };
    connect(m_history, &HistoryStore::problem, this, showProblem);
    connect(m_uploads, &UploadManager::problem, this, showProblem);
    connect(m_recorder, &GifRecorder::problem, this, showProblem);
    connect(m_replay, &GifRecorder::problem, this, showProblem);
    if (!m_settings->corruptBackup().isEmpty())
        showProblem(tr("Your settings file was damaged. It was kept as %1 and the defaults were loaded.")
                        .arg(m_settings->corruptBackup()));

    // Fixed (non-configurable) trash cue on every explicit history deletion.
    connect(m_history, &HistoryStore::entryTrashed, this, &AppContext::playTrashSound);

    // Live-apply a custom tray icon the moment the setting changes (also covers
    // an import that rewrites trayIconPath).
    connect(m_settings, &Settings::trayIconPathChanged, this, &AppContext::applyTrayIcon);
    // Same for the entries the user hid or restored (also covers an import).
    connect(m_settings, &Settings::hiddenTrayItemsChanged, this, [this] {
        if (m_tray)
            setupTray();
    });

    // Follow the OS light/dark scheme: recolor the (monochrome) bundled preset
    // in the tray, and let the settings gallery re-render its thumbnails.
    if (auto *hints = QGuiApplication::styleHints()) {
        connect(hints, &QStyleHints::colorSchemeChanged, this, [this] {
            emit trayContrastColorChanged();
            applyTrayIcon();
        });
    }

    m_ocr = new OcrEngine(this);
    m_ocr->setEngine(ocrEffectiveEngine());
    m_ocr->setPaddleSetup([this] { return m_bgRemover->ocrSetup(); });
    connect(m_settings, &Settings::ocrEngineChanged, m_ocr, [this] {
        m_ocr->setEngine(ocrEffectiveEngine());
        emit ocrEngineStateChanged();
    });
    // The first OCR run, or Settings, looks for ONNX Runtime; without one
    // Settings shows Tesseract as the engine that runs.
    connect(m_bgRemover, &BackgroundRemover::stateChanged, this, [this] {
        m_ocr->setEngine(ocrEffectiveEngine());
        emit ocrEngineStateChanged();
    });
}

AppContext::~AppContext()
{
    // Keep registered shortcuts so they survive restarts (KGlobalAccel autoloads them).
    delete m_trayMenu; // QSystemTrayIcon::setContextMenu doesn't take ownership
    delete m_scrollCapture;
}

void AppContext::initialize(QQmlEngine *engine)
{
    m_engine = engine;
    engine->setUiLanguage(m_uiLanguage);
    setupTray();
    refreshAutostartIfStale();
    // Re-apply the UI language live when the setting changes (retranslate QML +
    // rebuild the tray menu). The initial install happens in main() before the
    // engine loads.
    connect(m_settings, &Settings::uiLanguageChanged, this, &AppContext::applyLanguage);

    // Detect layer-shell ONCE - it drives the on-top custom capture card, the
    // record-region border (so it works beyond KWin: wlroots…), and the preview
    // window. Elsewhere (GNOME, X11) these fall back or are unsupported.
    //
    // EXCEPT cosmic-comp. qtwayland's QWaylandWindow::setVisible(false) FIRST
    // destroys the surface's role (resetSurfaceRole → delete mShellSurface, i.e.
    // zwlr_layer_surface_v1.destroy) and only THEN unmaps it with
    // wl_surface.attach(nullptr)+commit - a commit on a now roleless surface.
    // wlroots and mutter tolerate that; cosmic-comp treats it as a protocol
    // violation and SILENTLY drops the socket (no wl_display.error event at all),
    // so Qt aborts with "The Wayland connection broke" the instant ANY layer
    // surface is torn down - which is after every capture card, region overlay and
    // record border (pop-os/cosmic-comp#1590, #2159; same class as the Ghostty
    // hide crash). Every teardown path hits it (close, setVisible(false),
    // deleteLater all route through setVisible(false)), and the order is inside
    // qtwayland - there is no in-app reorder. Until qtwayland unmaps-before-role or
    // cosmic-comp stops disconnecting, treat COSMIC as having no usable layer-shell:
    // the overlay falls back to a fullscreen toplevel (xdg teardown is fine here -
    // every Qt window on COSMIC proves it) and the card/border to the XWayland
    // override-redirect helper (the GNOME path - COSMIC ships XWayland too).
    // UNISIC_FORCE_LAYERSHELL=1 re-enables it once the upstream bug is gone.
    const bool cosmicLayerShellBroken =
        qEnvironmentVariable("XDG_CURRENT_DESKTOP").contains(QLatin1String("COSMIC"), Qt::CaseInsensitive)
        && qEnvironmentVariable("UNISIC_FORCE_LAYERSHELL") != QLatin1String("1");
    m_layerShellAvailable = !cosmicLayerShellBroken
                            && QGuiApplication::platformName().startsWith(QLatin1String("wayland"))
                            && LayerShellNotifier::compositorSupportsLayerShell();
    // On Windows the card host needs no layer-shell, and m_layerShellAvailable
    // stays false there so the overlay and record border keep their own paths.
    if (m_layerShellAvailable || LayerShellNotifier::placesCardItself())
        m_layerNotifier = new LayerShellNotifier(this, this);

    // Drop-in tray-icon folder: create it so it's discoverable and watch it so
    // the settings gallery live-updates when the user adds/removes an icon.
    QDir().mkpath(trayIconsDir());
    m_trayIconsWatcher = new QFileSystemWatcher(this);
    m_trayIconsWatcher->addPath(trayIconsDir());
    connect(m_trayIconsWatcher, &QFileSystemWatcher::directoryChanged, this, [this] {
        emit trayIconPresetsChanged();
        // If the currently-selected custom icon was just deleted, trayIcon()
        // now re-validates to the bundled default - refresh the live tray too.
        applyTrayIcon();
    });
    startWatchFolder();

    // Deferred to the first event-loop pass so the asynchronous registration
    // burst starts after the QML engine has loaded the window, and late enough
    // that startup toasts (e.g. a Ctrl+Esc conflict) have a UI to appear in.
    QTimer::singleShot(0, this, &AppContext::defineHotkeys);
    // Singularity rewrites labwc's rc.xml (our custom-shortcut store there) on
    // every login and shortcut edit, silently dropping Unisic's keybinds -
    // watch the store and re-assert them whenever they vanish.
    armDesktopShortcutReassert();

    // Daily release check + AppImage self-install (suppressed on dev builds
    // and when the setting is off - the checker logs why it stays quiet).
    m_updater->startAutoCheck();

    // ffmpeg's encoder list probe can take seconds on a cold filesystem. Run it
    // once off-thread; the watcher delivers its value on this object's thread.
    // The worker captures no QObject/QPointer, so teardown cannot race a weak
    // pointer's control block.
    auto *encoderProbe = new QFutureWatcher<QPair<bool, bool>>(this);
    connect(encoderProbe, &QFutureWatcher<QPair<bool, bool>>::finished, this,
            [this, encoderProbe] {
        const auto available = encoderProbe->result();
        encoderProbe->deleteLater();
        m_vaapiAvailable = available.first;
        m_nvencAvailable = available.second;
        emit recordingCapabilitiesChanged();
    });
    encoderProbe->setFuture(QtConcurrent::run([] {
        return qMakePair(
            FfmpegUtil::hardwareEncoderAvailable(QStringLiteral("vaapi")),
            FfmpegUtil::hardwareEncoderAvailable(QStringLiteral("nvenc")));
    }));

    // Async probe: is a ScreenCast portal backend actually present? (-xapp and
    // -lxqt desktops have none.) Optimistic until the reply lands.
    QDBusMessage msg = QDBusMessage::createMethodCall(
        QStringLiteral("org.freedesktop.portal.Desktop"),
        QStringLiteral("/org/freedesktop/portal/desktop"),
        QStringLiteral("org.freedesktop.DBus.Properties"), QStringLiteral("Get"));
    msg << QStringLiteral("org.freedesktop.portal.ScreenCast") << QStringLiteral("version");
    auto *watcher = new QDBusPendingCallWatcher(QDBusConnection::sessionBus().asyncCall(msg), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this](QDBusPendingCallWatcher *w) {
        const bool present = !w->isError();
        w->deleteLater();
        if (m_screenCastPortalPresent != present) {
            m_screenCastPortalPresent = present;
            emit recordingAvailableChanged();
            if (!present && !capX11Capture())
                qWarning() << "No ScreenCast portal backend on this desktop - recording disabled"
                              " (install a backend such as xdg-desktop-portal-wlr/-kde/-gnome)";
        }
    });
}

void AppContext::dispatchHotkey(const QString &action)
{
    // Emergency stop first, and NOT behind the shortcut-recorder guard:
    // it must fire even while the settings UI is capturing a key press.
    if (action == QLatin1String("stop-recording")) {
        // Everything that records, the replay ring included, and a ring
        // still looking up its window or waiting to retry.
        if (recording())
            stopRecording();
        stopInstantReplay();
        return;
    }
    if (m_shortcutRecording)
        return;
    if (action == QLatin1String("copy-last")) { copyLastCapture(); return; }
    if (action == QLatin1String("capture-fullscreen")) {
        // Bail BEFORE writing the one-shot task/destination when a capture is
        // already in flight: otherwise this second hotkey overwrites the shared
        // members, then captureX's in-flight guard clears them - wiping the
        // IN-FLIGHT capture's task preset + upload destination.
        if (m_captureInFlight || m_overlay->active()) return;
        m_nextCaptureTask = taskFromId(m_settings->fullScreenTask());
        m_nextCaptureDestination = m_settings->fullScreenTaskDestination();
        captureFullScreen();
    } else if (action == QLatin1String("capture-region")) {
        if (m_captureInFlight || m_overlay->active()) return;
        m_nextCaptureTask = taskFromId(m_settings->regionTask());
        m_nextCaptureDestination = m_settings->regionTaskDestination();
        captureRegion();
    } else if (action == QLatin1String("capture-scroll")) {
        if (m_captureInFlight || m_overlay->active() || scrollCaptureActive()) return;
        captureScroll();
    } else if (action == QLatin1String("capture-window")) {
        if (m_captureInFlight || m_overlay->active()) return;
        m_nextCaptureTask = taskFromId(m_settings->windowTask());
        m_nextCaptureDestination = m_settings->windowTaskDestination();
        captureWindow();
    }
    else if (action == QLatin1String("ocr-region")) captureRegionOcr();
    else if (action == QLatin1String("record-gif")) {
        if (recording()) stopRecording();
        else startGifRegion();
    } else if (action == QLatin1String("record-video")) {
        if (recording()) stopRecording();
        else startVideoRegion();
    } else if (action == QLatin1String("instant-replay")) {
        if (instantReplayActive()) saveInstantReplay();
        else startInstantReplay();
    } else if (action == QLatin1String("replay-toggle")) {
        // A ring still looking up its window counts as on: the toggle cancels it.
        if (instantReplayActive() || m_replayStarting) stopInstantReplay();
        else startInstantReplay();
    } else if (action == QLatin1String("record-screen")) {
        if (recording()) stopRecording();
        else startVideoScreen();
    } else if (action == QLatin1String("gif-screen")) {
        if (recording()) stopRecording();
        else startGifFullScreen();
    } else if (action == QLatin1String("record-window")) {
        if (recording()) stopRecording();
        else startVideoWindow();
    } else if (action == QLatin1String("pause-recording")) {
        if (recordingCanPause()) togglePauseRecording();
    } else if (action == QLatin1String("measure")) {
        if (m_captureInFlight || m_overlay->active()) return;
        captureMeasure();
    }
    else if (action == QLatin1String("edit-image")) openFileForEditing(QStringLiteral("image"));
    else if (action == QLatin1String("trim-video")) openFileForEditing(QStringLiteral("video"));
    else if (action == QLatin1String("upload-file")) uploadAnyFile();
    else if (action == QLatin1String("upload-clipboard")) uploadClipboard();
    else if (action == QLatin1String("qr-clipboard")) qrFromClipboard();
    else if (action == QLatin1String("smoke-test")) {
        if (devBuild()) runSmokeTest();
    }
}

AppContext::CaptureTask AppContext::taskFromId(const QString &id)
{
    if (id == QLatin1String("copy"))
        return {true, false, true, false, false};
    if (id == QLatin1String("edit"))
        return {true, false, false, true, false};
    if (id == QLatin1String("save"))
        return {true, true, false, false, false};
    if (id == QLatin1String("upload"))
        return {true, false, false, false, true};
    if (id == QLatin1String("copy-save"))
        return {true, true, true, false, false};
    if (id == QLatin1String("copy-edit"))
        return {true, false, true, true, false};
    if (id == QLatin1String("copy-upload"))
        return {true, false, true, false, true};
    if (id == QLatin1String("save-upload"))
        return {true, true, false, false, true};
    if (id == QLatin1String("copy-save-upload"))
        return {true, true, true, false, true};
    if (id == QLatin1String("all"))
        return {true, true, true, true, true};
    return {};
}

bool AppContext::recording() const { return m_recorder->recording(); }
bool AppContext::converting() const { return m_converting; }
int AppContext::recordSeconds() const { return m_recorder->elapsedSeconds(); }

bool AppContext::recordingAvailable() const
{
    // A runtime ScreenCast portal backend - Cinnamon/MATE/XFCE (-xapp) and LXQt
    // ship none, so the record UI must say so instead of failing with a raw
    // D-Bus error.
    // On an X11 session the portal is not the only way in: XShm grabs the
    // monitor directly, which is exactly how those portal-less desktops record.
    // Windows has no portal at all and grabs the same way (DXGI).
    return m_screenCastPortalPresent || capX11Capture();
}

bool AppContext::capX11Capture() const
{
    // Both grabbers are always compiled in; which one runs is decided per
    // session. The direct grab applies on an actual X11 session, and on Windows.
    return X11ShmGrabber::isAvailable();
}

bool AppContext::capRecordWindowSource() const
{
    // Window recording is resolved by the portal's window picker (or KWin's).
    // The X11 backend records a monitor rect and has no window source, so an
    // X11-only desktop can record screen and region but not a single window.
    // Windows records the target window's area instead (startVideoWindow).
    return m_screenCastPortalPresent || QGuiApplication::platformName() == QLatin1String("windows");
}

bool AppContext::capScreenCastPortal() const
{
    // Probed on the session bus at startup: a dev-tab "-" here means the
    // desktop ships no ScreenCast portal backend at all.
    return m_screenCastPortalPresent;
}

QStringList AppContext::ocrEngines() const
{
    return OcrEngines::available();
}

QString AppContext::ocrEffectiveEngine() const
{
    return OcrEngines::effective(m_settings->ocrEngine(), m_windowsOcrUsable, m_bgRemover->ocrUsable());
}

void AppContext::checkOcrEngines()
{
    if (m_ocrEnginesChecked)
        return;
    m_ocrEnginesChecked = true;
    if (!WindowsOcr::built()) {
        m_windowsOcrUsable = false;
        // Looks for ONNX Runtime now (one dlopen, when the OCR settings open),
        // so Settings names the engine that will really run.
        m_bgRemover->ocrSetup();
        m_ocr->setEngine(ocrEffectiveEngine());
        emit ocrEngineStateChanged();
        return;
    }
    // WinRT activation can take a moment and joins an apartment, so it runs on
    // a pool thread; the watcher is ours and dies with us if the answer is late.
    auto *probe = new QFutureWatcher<bool>(this);
    connect(probe, &QFutureWatcher<bool>::finished, this, [this, probe] {
        m_windowsOcrUsable = probe->result();
        probe->deleteLater();
        m_ocr->setEngine(ocrEffectiveEngine());
        emit ocrEngineStateChanged();
    });
    probe->setFuture(QtConcurrent::run(WindowsOcr::usable));
}

bool AppContext::ocrHasLanguages() const
{
    // Tesseract is always linked in, but the traineddata files are a separate
    // RUNTIME install - no build flag can answer this one.
    return !OcrEngine::detectedLanguages().isEmpty();
}

bool AppContext::ffmpegAvailable() const
{
    // Resolved once: the property is read from QML bindings (menu entries that
    // re-evaluate on every open), and a PATH walk per binding pass is a
    // filesystem hit nobody asked for. CONSTANT for the same reason - ffmpeg
    // appearing mid-session is not a case worth a file watcher.
    static const bool found =
        !QStandardPaths::findExecutable(QStringLiteral("ffmpeg")).isEmpty();
    return found;
}

bool AppContext::perAppAudioAvailable() const
{
    return AudioCapture::applicationListAvailable();
}

QString AppContext::audioBackend() const
{
    return AudioCapture::backend();
}

static QVariantList queryAudioApplicationNodesImpl()
{
    return AudioCapture::applications();
}

static QVariantList queryAudioInputDevicesImpl()
{
    return AudioCapture::inputDevices();
}

QVariantList AppContext::audioApplicationNodes() const
{
    return queryAudioApplicationNodesImpl();
}

void AppContext::requestAudioApplicationNodes()
{
    // pw-dump can stall for up to 2.5s on a cold/heavy PipeWire graph; running
    // it synchronously froze the whole UI when the audio dropdown opened.
    auto *watcher = new QFutureWatcher<QVariantList>(this);
    connect(watcher, &QFutureWatcher<QVariantList>::finished, this, [this, watcher] {
        const QVariantList nodes = watcher->result();
        watcher->deleteLater();
        emit audioApplicationNodesReady(nodes);
    });
    watcher->setFuture(QtConcurrent::run(queryAudioApplicationNodesImpl));
}

bool AppContext::audioInputListAvailable() const
{
    return AudioCapture::inputListAvailable();
}

QVariantList AppContext::audioInputDevices() const
{
    return queryAudioInputDevicesImpl();
}

void AppContext::requestAudioInputDevices()
{
    // Same off-thread rule as requestAudioApplicationNodes.
    auto *watcher = new QFutureWatcher<QVariantList>(this);
    connect(watcher, &QFutureWatcher<QVariantList>::finished, this, [this, watcher] {
        const QVariantList devices = watcher->result();
        watcher->deleteLater();
        emit audioInputDevicesReady(devices);
    });
    watcher->setFuture(QtConcurrent::run(queryAudioInputDevicesImpl));
}

QImage qrPreviewImage(const QString &url)
{
    const QByteArray utf8 = url.toUtf8();
    if (utf8.isEmpty() || utf8.size() > kQrMaxBytes)
        return {};
    try {
#if __has_include(<ZXing/MultiFormatWriter.h>)
        ZXing::MultiFormatWriter writer(ZXing::BarcodeFormat::QRCode);
        writer.setMargin(2).setEccLevel(2);
        const ZXing::BitMatrix bits = writer.encode(utf8.toStdString(), 360, 360);
        if (bits.width() <= 0 || bits.height() <= 0)
            return {};
        QImage image(bits.width(), bits.height(), QImage::Format_ARGB32_Premultiplied);
        for (int y = 0; y < bits.height(); ++y) {
            QRgb *row = reinterpret_cast<QRgb *>(image.scanLine(y));
            for (int x = 0; x < bits.width(); ++x)
                row[x] = bits.get(x, y) ? qRgba(0, 0, 0, 255) : qRgba(255, 255, 255, 255);
        }
        return image;
#else
        // symbol() is the bare module matrix (no quiet zone), Lum, dark = 0.
        // Scale it by a whole factor and centre it on the same 360 px canvas
        // with the same 2 px minimum margin the old writer produced.
        const ZXing::Barcode code = ZXing::CreateBarcodeFromText(
            utf8.toStdString(), ZXing::CreatorOptions(ZXing::BarcodeFormat::QRCode, "ecLevel=M"));
        const ZXing::ImageView sym = code.symbol();
        constexpr int side = 360, margin = 2;
        if (!code.isValid() || sym.width() <= 0 || sym.height() <= 0
            || sym.width() > side - 2 * margin || sym.height() > side - 2 * margin)
            return {};
        const int scale = std::min((side - 2 * margin) / sym.width(), (side - 2 * margin) / sym.height());
        const int left = (side - sym.width() * scale) / 2;
        const int top = (side - sym.height() * scale) / 2;
        QImage image(side, side, QImage::Format_ARGB32_Premultiplied);
        image.fill(qRgba(255, 255, 255, 255));
        for (int y = 0; y < side; ++y) {
            const int my = (y - top) / scale;
            if (y < top || my >= sym.height())
                continue;
            QRgb *row = reinterpret_cast<QRgb *>(image.scanLine(y));
            for (int x = left; x < left + sym.width() * scale; ++x)
                if (*sym.data((x - left) / scale, my) < 128)
                    row[x] = qRgba(0, 0, 0, 255);
        }
        return image;
#endif
    } catch (const std::exception &) {
        return {};
    }
}

QString AppContext::buildDate() const
{
    return QStringLiteral(UNISIC_BUILD_DATE);
}

QString AppContext::changelogVersion() const
{
#ifdef UNISIC_DEV_BUILD
    // Dev builds run the next release's code, so show the next release's
    // notes: the file is newest-first, take the first `## ` heading.
    QFile f(QStringLiteral(":/resources/CHANGELOG.md"));
    if (f.open(QIODevice::ReadOnly | QIODevice::Text)) {
        while (!f.atEnd()) {
            const QString t = QString::fromUtf8(f.readLine()).trimmed();
            if (t.startsWith(QLatin1String("## ")))
                return t.mid(3).trimmed();
        }
    }
#endif
    return appVersion();
}

QString AppContext::changelog(const QString &lang) const
{
    QFile f(QStringLiteral(":/resources/CHANGELOG.md"));
    if (!f.open(QIODevice::ReadOnly | QIODevice::Text))
        return QString();
    const QString verHeading = QStringLiteral("## ") + changelogVersion();
    const QString langHeading = QStringLiteral("### ")
        + (lang == QLatin1String("pl") ? QStringLiteral("Polski") : QStringLiteral("English"));
    const QStringList lines = QString::fromUtf8(f.readAll()).split(QLatin1Char('\n'));
    QStringList body;
    bool inVersion = false;
    bool inLang = false;
    for (const QString &line : lines) {
        const QString t = line.trimmed();
        // `### ` language sub-heading: switch language capture within the version.
        if (t.startsWith(QLatin1String("### "))) {
            if (inVersion)
                inLang = (t == langHeading);
            continue;
        }
        // `## ` version heading: enter our version; any later `## ` ends it.
        if (t.startsWith(QLatin1String("## "))) {
            if (!inVersion && t == verHeading) {
                inVersion = true;
                inLang = false;
                continue;
            }
            if (inVersion)
                break;
            continue;
        }
        if (inVersion && inLang)
            body.append(line);
    }
    return body.join(QLatin1Char('\n')).trimmed();
}

void AppContext::markPatchNotesSeen()
{
    if (m_settings->lastSeenVersion() == appVersion())
        return;
    m_settings->setLastSeenVersion(appVersion());
    emit patchNotesUnseenChanged();
}

bool AppContext::hotkeysAvailable() const
{
    return !m_hotkeyBackend.isEmpty();
}

QString AppContext::effectiveOcrLanguages() const
{
    // Auto-detect: recognize with every installed langpack. Fall back to the
    // manual spec when the scan finds nothing (libtesseract may still resolve a
    // baked-in TESSDATA_PREFIX we didn't enumerate), so Init never gets "".
    if (m_settings->ocrAutoLanguage()) {
        const QString detected = OcrEngine::detectedLanguages();
        if (!detected.isEmpty())
            return detected;
    }
    return m_settings->ocrLanguages();
}

void AppContext::ocrImage(const QImage &img)
{
    if (img.isNull()) {
        showToast(tr("Nothing to recognize"));
        return;
    }
    showToast(tr("Recognizing text…"));
    m_ocr->recognize(img, effectiveOcrLanguages(), m_settings->ocrAutoLanguage(), [this](const QString &text, const QString &err) {
        if (!err.isEmpty())
            showToast(err, true);
        else if (text.isEmpty())
            showToast(tr("No text found"));
        else {
            copyText(text);
            showToast(tr("Text copied"));
        }
    });
}

void AppContext::ocrFile(const QString &path)
{
    ocrImage(QImage(path));
}

void AppContext::ocrBoxes(const QImage &img,
                          std::function<void(const QVector<OcrWord> &, const QString &)> cb)
{
    if (img.isNull()) {
        cb({}, tr("Nothing to recognize"));
        return;
    }
    m_ocr->recognizeBoxes(img, effectiveOcrLanguages(), m_settings->ocrAutoLanguage(), std::move(cb));
}

// ---------------------------------------------------------------- language

// The one list of UI languages. `zh_CN`, not a bare `zh`, keeps the catalog
// name aligned with Qt's own qtbase_zh_CN.qm and QLocale("zh_CN"); a
// Traditional Chinese desktop falls back to English until a zh_TW catalog
// exists, rather than silently getting Simplified. Shared by applyLanguage()
// and the notification helper subprocess, which used to carry a second copy.
static QString resolveUiLanguage(const QString &pref)
{
    // Every language (incl. English) has its own .qm, so English text is
    // editable in i18n/unisic_en.ts without touching source strings.
    static const QStringList supported = {
        QStringLiteral("en"), QStringLiteral("pl"), QStringLiteral("es"),
        QStringLiteral("it"), QStringLiteral("fr"), QStringLiteral("ru"),
        QStringLiteral("de"), QStringLiteral("zh_CN")};
    if (supported.contains(pref))
        return pref;
    const QString sys = QLocale::system().name(); // e.g. "pl_PL", "zh_CN"
    if (supported.contains(sys))
        return sys;
    if (sys.startsWith(QLatin1String("zh")))
        return (sys.startsWith(QLatin1String("zh_TW"))
                || sys.startsWith(QLatin1String("zh_HK"))
                || sys.startsWith(QLatin1String("zh_MO")))
                   ? QStringLiteral("en")
                   : QStringLiteral("zh_CN");
    const QString two = sys.left(2);
    return supported.contains(two) ? two : QStringLiteral("en");
}

void AppContext::applyLanguage()
{
    const QString code = resolveUiLanguage(m_settings->uiLanguage());
    m_uiLanguage = code;
    if (m_engine)
        m_engine->setUiLanguage(code);

    if (m_appTranslator) {
        qApp->removeTranslator(m_appTranslator);
        delete m_appTranslator;
        m_appTranslator = nullptr;
    }
    if (m_qtTranslator) {
        qApp->removeTranslator(m_qtTranslator);
        delete m_qtTranslator;
        m_qtTranslator = nullptr;
    }
    if (!code.isEmpty()) {
        auto *appTr = new QTranslator(this);
        if (appTr->load(QStringLiteral(":/i18n/unisic_%1.qm").arg(code))) {
            qApp->installTranslator(appTr);
            m_appTranslator = appTr;
        } else {
            delete appTr;
        }
        // Qt's own dialog strings for the locale (from the system Qt install).
        auto *qtTr = new QTranslator(this);
        if (qtTr->load(QLocale(code), QStringLiteral("qtbase"), QStringLiteral("_"),
                       QLibraryInfo::path(QLibraryInfo::TranslationsPath))) {
            qApp->installTranslator(qtTr);
            m_qtTranslator = qtTr;
        } else {
            delete qtTr;
        }
    }
    // Live refresh (no-op before the engine has loaded): re-evaluate every qsTr
    // binding, and rebuild the C++-constructed tray menu.
    if (m_engine)
        m_engine->retranslate();
    if (m_tray)
        setupTray();
    emit trayMenuEntriesChanged();
}

void AppContext::quitApp(const QString &reason)
{
    DiagLog::setQuitReason(reason);
    QCoreApplication::quit();
}

void AppContext::showToast(const QString &text, bool important)
{
    // An important toast is a problem the user was shown; the activity log
    // keeps it, or a report pasted later has no trace of it.
    if (important)
        qWarning().noquote() << "Toast:" << text;
    if (!important && !m_settings->showNotifications())
        return;
    m_toast = text;
    emit toastChanged();
    // The toast lives in the main window; a problem raised while that window is
    // closed (the app spends its day in the tray) would otherwise reach nobody.
    // It goes out as a system notification instead, once a tray exists and no
    // recording or replay ring would film it; until then the latest one waits
    // (older ones are in the log).
    if (important && !mainWindowVisible()) {
        m_heldProblem = text;
        flushHeldProblem();
    }
}

void AppContext::flushHeldProblem()
{
    if (!m_heldProblem.isEmpty() && m_tray && !recording() && !instantReplayActive()) {
        m_trayMessageMs = QDateTime::currentMSecsSinceEpoch();
        m_tray->showMessage(QGuiApplication::applicationDisplayName(), std::exchange(m_heldProblem, {}),
                            QSystemTrayIcon::Warning);
    }
}

void AppContext::reportBrokenWindow(const QQmlComponent &component)
{
    qWarning().noquote() << component.errorString();
    showToast(tr("A Unisic window failed to open. Please report this - "
                 "Settings › General › Activity log has the details."), true);
}

QString AppContext::formatShortcut(int key, int modifiers, int nativeScanCode) const
{
    // Header-only helper so the Shift+digit unshift logic is unit-testable
    // (see tests/ShortcutFormatTest.cpp).
    return ShortcutFormat::portable(key, modifiers, nativeScanCode);
}

void AppContext::setShortcutRecording(bool recording)
{
    if (m_shortcutRecording == recording)
        return;
    m_shortcutRecording = recording;
    emit shortcutRecordingChanged();
    m_printKeyRelay.setActive(recording);
    // Our own native grabs take a bound chord before any window sees it:
    // RegisterHotKey turns the key into a WM_HOTKEY for the sink window and
    // XGrabKey (owner_events False) reports it to the root grab, so the
    // focused recorder never got a key one of our actions already owned. The
    // press went to dispatchHotkey, which drops it while recording, and the
    // field sat on "Press shortcut..." for good. bindX11Hotkeys() keeps only
    // the emergency stop while a recorder listens.
    if (m_hotkeyBackend == QLatin1String(UNISIC_HOTKEY_NATIVE_BACKEND))
        bindX11Hotkeys();
}

void AppContext::setNextCaptureDelayMs(int delayMs)
{
    // Keep the one-shot CLI input bounded even when it came from the local
    // socket. A forgotten multi-hour timer is worse than rejecting a typo.
    m_nextCaptureDelayMs = qBound(0, delayMs, 60 * 1000);
}

void AppContext::setNextCaptureOutput(const QString &path, const QString &format,
                                      bool toStdout)
{
    m_nextCaptureOutputPath = path;
    m_nextCaptureOutputFormat = format.toLower();
    m_nextCaptureToStdout = toStdout;
    // CLI output is a task of its own: do not also mutate clipboard, history,
    // editor or upload state from the resident process's personal defaults.
    m_nextCaptureTask = {true, !path.isEmpty(), false, false, false};
    m_nextCaptureDestination.clear();
}

void AppContext::clearCliCapture(const QString &error)
{
    const bool stdoutPending = m_nextCaptureToStdout;
    const bool filePending = !m_nextCaptureOutputPath.isEmpty();
    m_nextCaptureOutputPath.clear();
    m_nextCaptureOutputFormat.clear();
    m_nextCaptureToStdout = false;
    m_nextCaptureDestination.clear();
    m_nextCaptureDelayMs = -1; // a capture that never reached withDelay must not leave its --delay behind
    if (stdoutPending && !error.isEmpty())
        emit cliCaptureReady({}, error);
    // Nothing will arrive for a `--output PATH` run that was cancelled - say so,
    // and why, or the process that asked for it waits for a capture that is
    // not coming and then exits 1 without a word.
    if (filePending)
        emit cliCaptureFinished(false, error);
}

void AppContext::withDelay(std::function<void()> fn)
{
    const int delay = m_nextCaptureDelayMs >= 0
                      ? m_nextCaptureDelayMs : qMax(0, m_settings->captureDelayMs());
    m_nextCaptureDelayMs = -1; // a CLI override applies to exactly one capture
    if (delay < 1000) {
        QTimer::singleShot(delay, this, std::move(fn));
        return;
    }

    // A handful of once-per-second updates make the configured 3/5/10 s
    // timer tangible without a hot repaint loop or a capture-sized allocation.
    // This is intentionally a toast: a Wayland capture may be fullscreen,
    // window-only, or an overlay selected later, so no compositor surface can
    // be shown safely before every backend has started.
    const auto remaining = std::make_shared<int>((delay + 999) / 1000);
    showToast(tr("Capture in %1…").arg(*remaining));
    auto *timer = new QTimer(this);
    timer->setInterval(1000);
    connect(timer, &QTimer::timeout, this, [this, timer, remaining, fn = std::move(fn)]() mutable {
        if (--(*remaining) > 0) {
            showToast(tr("Capture in %1…").arg(*remaining));
            return;
        }
        timer->stop();
        timer->deleteLater();
        fn();
    });
    timer->start();
}

// ------------------------------------------------------------------ capture

// Appends actionable, DESKTOP-AWARE guidance when the failure looks like the
// classic "unauthorized run / missing backend" situation. The old text sent
// everyone to KDE tools - useless advice on GNOME or sway.
QString AppContext::captureErrorGuidance(const QString &err)
{
    QString text = tr("Capture failed: %1").arg(err);
    if (!(err.contains(QLatin1String("portal"), Qt::CaseInsensitive)
          || err.contains(QLatin1String("NoAuthorized"))
          || err.contains(QLatin1String("denied"), Qt::CaseInsensitive)))
        return text;
    const QString desktop = qEnvironmentVariable("XDG_CURRENT_DESKTOP");
    if (desktop.contains(QLatin1String("KDE"), Qt::CaseInsensitive))
        text += tr(". Install Unisic (sudo cmake --install build) and launch it from the "
                   "application menu so KDE authorizes it, and check that "
                   "xdg-desktop-portal-kde is running.");
    else if (desktop.contains(QLatin1String("GNOME"), Qt::CaseInsensitive))
        // "code 2" with no dialog = the permission store holds a sticky "no"
        // (a once-denied GNOME access dialog). GNOME Settings does not list
        // host apps, so name the actual repair command.
        text += tr(". GNOME is blocking silent screenshots for Unisic - run "
                   "\"flatpak permission-reset screenshot\" and retry, and check that "
                   "xdg-desktop-portal-gnome is running.");
    else if (!err.contains(QLatin1String("grim")))
        // The capture chain's own rescue may already carry grim advice
        // (with per-desktop rationale) - don't tell the user twice.
        text += tr(". Install 'grim' (works on sway/niri/Hyprland-style compositors) or an "
                   "xdg-desktop-portal backend for your desktop.");
    return text;
}

bool AppContext::nowInhibited() const
{
    return m_notifier && m_notifier->inhibited();
}

bool AppContext::capDoNotDisturb() const
{
    return NotificationInhibitor::supportedDesktop();
}

// The direct grabbers (X11 session, Windows) always deliver the cursor as data;
// only the portal has to be asked.
bool AppContext::capCursorMetadata() const
{
    return X11ShmGrabber::isAvailable()
        || (ScreenCastSession::availableCursorModes()
            & uint(ScreenCastSession::CursorMode::Metadata)) != 0;
}

KWinScreencasting *kwinScreencastProbe()
{
    static KWinScreencasting *probe = new KWinScreencasting(qApp);
    return probe;
}

bool AppContext::capKWinRecord() const
{
    // Runtime, not build: zkde_screencast needs an actual KWin session AND the
    // installed desktop file's X-KDE-Wayland-Interfaces grant.
    return kwinScreencastProbe()->isAvailable();
}

// The probe opens a udev context and enumerates the seat, so it runs ONCE per
// process: three callers ask (both Settings rows and the fix-command hint), and
// neither answer can change while the app runs - group membership only takes
// effect in a new login session anyway.
static InputPermission::Status inputStatus()
{
    static const InputPermission::Status s = InputPermission::probe();
    return s;
}

QString AppContext::clickCaptureBlockedReason() const
{
    switch (inputStatus()) {
    case InputPermission::Available:
        return {};
    case InputPermission::NoPermission:
        break;
    }
    return tr("Reading mouse clicks needs access to input devices. Run “%1”, then log out and back in.")
        .arg(InputPermission::fixHint());
}

QString AppContext::keystrokeCaptureBlockedReason() const
{
    switch (inputStatus()) {
    case InputPermission::Available:
        return {};
    case InputPermission::NoPermission:
        break;
    }
    return tr("Reading key presses needs access to input devices. Run “%1”, then log out and back in.")
        .arg(InputPermission::fixHint());
}

QString AppContext::inputAccessFixCommand() const
{
    return inputStatus() == InputPermission::NoPermission ? InputPermission::fixHint() : QString();
}

bool AppContext::capScreenshotCursor() const
{
    // Windows captures through GDI (KWinScreenShot2_win.cpp), which draws the
    // pointer in only when asked. Without this the switch sat greyed out with
    // the Linux portal explanation, so screenshots could not follow it.
    if (QGuiApplication::platformName() == QLatin1String("windows"))
        return true;
    const QString desktop = qEnvironmentVariable("XDG_CURRENT_DESKTOP");
    if (desktop.contains(QLatin1String("KDE"), Qt::CaseInsensitive))
        return true;
    if (!QStandardPaths::findExecutable(QStringLiteral("grim")).isEmpty()
        && !desktop.contains(QLatin1String("GNOME"), Qt::CaseInsensitive))
        return true;
    return false;
}

void AppContext::beginCaptureIsolation()
{
    // Decided HERE, at the trigger, because every path calls this exactly once
    // before any delay or portal dialog: by the time the window would go down
    // (after the delay, or on GifRecorder::started behind the share dialog) the
    // focus has moved on, so asking then could not tell where the capture came
    // from. A window already down for a running capture keeps its answer.
    if (!m_hiddenForCapture) {
        // focusWindow() is only ever one of our own windows. The editor, the
        // preview and the trim window have no transient parent; popups and
        // dialogs of the main window do, and count as the main window. No focus
        // at all means another application is in front: a main window hidden
        // then comes back through show(), which KWin maps ON TOP of that app,
        // so every hotkey capture pulled Unisic up over what the user was doing.
        // The tray menu takes the focus from our window too, but whoever opens
        // it from there is looking at Unisic, so a tray trigger counts as ours.
        const QWindow *focus = QGuiApplication::focusWindow();
        const QQuickWindow *main = mainWindow();
        m_otherWindowFocused = focus ? focus != main && focus->transientParent() != main
                                     : !m_trayTrigger;
    }
    if (m_settings->doNotDisturbWhileCapturing() && capDoNotDisturb())
        m_dnd->acquire();
}

void AppContext::endCaptureIsolation()
{
    if (m_dnd)
        m_dnd->release();
    if (!m_scrollHoldsWindow && !m_recordHoldsWindow)
        restoreOwnWindowAfterCapture();
}

void AppContext::endScrollIsolation()
{
    if (!m_scrollHoldsWindow)
        return;
    m_scrollHoldsWindow = false;
    endCaptureIsolation();
}

bool AppContext::hideOwnWindowForCapture()
{
    if (!m_settings->hideWindowOnCapture())
        return false;
    if (m_hiddenForCapture)
        return true; // already down for this capture - do not stack restores
    // The user is in the editor, another Unisic window or another application:
    // the main window is not what they are looking at, and show() afterwards
    // would map it on top of the window they are working in. Leave it be.
    if (m_otherWindowFocused)
        return false;
    QQuickWindow *win = mainWindow();
    if (!win || !win->isVisible())
        return false;
    // Minimized from the taskbar or a KWin shortcut, the window is still
    // "visible" to Qt: xdg-shell has no minimized state, KWin only marks the
    // surface suspended, which Qt reports as not exposed. Hiding it anyway
    // and calling show() afterwards un-minimized it, so every hotkey capture
    // pulled the window up out of the taskbar. Not on screen, not in the shot.
    if (!win->isExposed() || win->windowStates().testFlag(Qt::WindowMinimized))
        return false;
    win->hide();
    m_hiddenForCapture = win;
    return true;
}

void AppContext::restoreOwnWindowAfterCapture()
{
    if (!m_hiddenForCapture)
        return;
    QQuickWindow *win = m_hiddenForCapture;
    m_hiddenForCapture = nullptr;
    // show(), not showNormal()/requestActivate(): the editor window opens
    // straight after this on the default settings, and stealing focus back from
    // it is exactly the wrong end of the capture to be looking at.
    win->show();
}

void AppContext::withCaptureDelay(std::function<void()> fn)
{
    withDelay([this, fn = std::move(fn)]() mutable {
        if (!hideOwnWindowForCapture()) {
            fn();
            return;
        }
        QTimer::singleShot(kSelfHideSettleMs, this, std::move(fn));
    });
}

QQuickWindow *AppContext::mainWindow() const
{
    // rootObjects() lives on QQmlApplicationEngine (what main() passes in).
    auto *appEngine = qobject_cast<QQmlApplicationEngine *>(m_engine);
    if (!appEngine)
        return nullptr;
    const QList<QObject *> roots = appEngine->rootObjects();
    for (QObject *o : roots)
        if (auto *w = qobject_cast<QQuickWindow *>(o))
            return w;
    return nullptr;
}

void AppContext::captureFullScreen()
{
    // Preference: "full screen" can mean the whole workspace (default) or just
    // the monitor under the cursor. The single-screen path keeps its own guards
    // and inherits the full-screen task preset set by the caller.
    if (m_settings->fullscreenScope() == QLatin1String("screen")) {
        captureScreenUnderCursor();
        return;
    }
    // In-flight guard: hammering the hotkey must not stack portal requests.
    // Overlay guard: with the region-selection overlay open, a stray
    // fullscreen/window hotkey would capture the overlay's own dimming and
    // toolbar and push that garbage through the whole after-capture pipeline.
    if (m_captureInFlight || m_overlay->active()) {
        return;
    }
    const bool inhibited = nowInhibited();
    m_captureInFlight = true;
    beginCaptureIsolation();
    withCaptureDelay([this, inhibited] {
        // Re-check: with a capture delay configured, the region overlay may
        // have opened between the keypress and this deferred fire.
        if (m_overlay->active()) {
            m_captureInFlight = false;
            endCaptureIsolation();
            m_nextCaptureTask = {};
            clearCliCapture(tr("Another capture is already active"));
            return;
        }
        m_capture->captureWorkspace([this, inhibited](const QImage &img, const QString &err) {
            m_captureInFlight = false;
            endCaptureIsolation();
            if (!err.isEmpty()) {
                m_nextCaptureTask = {};
                clearCliCapture(err);
                if (err != QLatin1String("cancelled"))
                    showToast(captureErrorGuidance(err), true);
                return;
            }
            finishCapture(img, inhibited);
        });
    });
}

void AppContext::captureRegion()
{
    captureRegionWithTool(AnnotationCanvas::None);
}

void AppContext::captureMeasure()
{
    captureRegionWithTool(AnnotationCanvas::Measure);
}

void AppContext::captureScroll()
{
    if (m_captureInFlight || m_overlay->active() || scrollCaptureActive()) {
        return;
    }
    m_captureInFlight = true;
    beginCaptureIsolation();
    withCaptureDelay([this] {
        if (m_overlay->active() || scrollCaptureActive()) {
            m_captureInFlight = false;
            endCaptureIsolation();
            m_nextCaptureTask = {};
            clearCliCapture(tr("Another capture is already active"));
            return;
        }
        m_overlay->pickRegion([this](const QRect &physRegion, QScreen *screen, qreal scale) {
            onScrollRegionPicked(physRegion, screen, scale);
        }, OverlayController::Purpose::Scroll);
    });
}

void AppContext::onScrollRegionPicked(const QRect &physRegion, QScreen *screen, qreal scale)
{
    m_captureInFlight = false;
    const bool picked = !physRegion.isEmpty() && screen;
    // Start first: the session takes its own share of the isolation, so ending
    // the pick's share right after neither brings the main window back over
    // the region nor lets notifications in mid-scroll (#121).
    if (picked)
        startScrollCapture(physRegion, screen, scale);
    endCaptureIsolation();
    if (!picked) {
        m_nextCaptureTask = {};
        clearCliCapture(tr("Capture canceled"));
    }
}

void AppContext::startScrollCapture(const QRect &physRegion, QScreen *screen, qreal scale)
{
    // The stitcher refuses frames below this, so the capture would run and end
    // with nothing to show for it.
    if (physRegion.width() < ScrollStitcher::kMinFrameWidth
        || physRegion.height() < ScrollStitcher::kMinFrameHeight) {
        m_nextCaptureTask = {};
        clearCliCapture(tr("Selection is too small for scrolling capture"));
        showToast(tr("Selection is too small for scrolling capture"), true);
        return;
    }
    if (!m_scrollCapture) {
        m_scrollCapture = new ScrollCaptureController(this, m_engine, this);
        connect(m_scrollCapture, &ScrollCaptureController::activeChanged,
                this, &AppContext::scrollCaptureActiveChanged);
        connect(m_scrollCapture, &ScrollCaptureController::finished,
                this, [this](const QImage &img) {
            endScrollIsolation();
            finishCapture(img, nowInhibited());
            warnForceBlur(); // after finishCapture: its toast must not cover this one
        });
        // No image is coming: drop the one-shot task/output, or the next
        // capture inherits them and a `--output -` caller waits for a reply
        // that never arrives.
        connect(m_scrollCapture, &ScrollCaptureController::cancelled, this, [this] {
            endScrollIsolation();
            m_nextCaptureTask = {};
            clearCliCapture(tr("Capture canceled"));
        });
    }
    // The session is a capture for as long as it runs: our window stays out of
    // the region and notifications stay silenced until finished/cancelled. The
    // window itself went down (or deliberately did not) when the selection
    // was triggered; nothing new is hidden here. One share per session, also
    // when a second start replaces a running one.
    if (!m_scrollHoldsWindow) {
        beginCaptureIsolation();
        m_scrollHoldsWindow = true;
    }
    noteForceBlur();
    m_scrollCapture->start(physRegion, screen, scale);
    if (!m_scrollCapture->active())
        endScrollIsolation(); // no screen to capture on: no signal will end it
    emit scrollCaptureActiveChanged();
}

bool AppContext::scrollCaptureActive() const
{
    return m_scrollCapture && m_scrollCapture->active();
}

bool AppContext::captureBusy() const
{
    return m_captureInFlight || m_overlay->active() || scrollCaptureActive();
}

void AppContext::captureRegionWithTool(int initialTool)
{
    if (m_captureInFlight || m_overlay->active()) {
        return;
    }
    const bool inhibited = nowInhibited(); // before the fullscreen overlay opens
    m_captureInFlight = true;
    beginCaptureIsolation();
    withCaptureDelay([this, inhibited, initialTool] {
        if (m_overlay->active()) {
            m_captureInFlight = false;
            endCaptureIsolation();
            m_nextCaptureTask = {};
            clearCliCapture(tr("Another capture is already active"));
            return;
        }
        m_overlay->pickAnnotatedImage([this, inhibited](const QImage &img) {
            m_captureInFlight = false;
            endCaptureIsolation();
            if (!img.isNull() && m_overlay->takeReadTextRequested()) {
                // Read text (#159): the shot goes to the editor's text pick
                // only, so none of the after-capture actions run.
                m_nextCaptureTask = {};
                clearCliCapture(tr("Capture canceled"));
                openEditor(img, {}, 0, true);
            } else if (!img.isNull()) {
                // Persist the rect for re-capture BEFORE finishCapture so a
                // task preset that uploads/deletes still leaves the region.
                const QRect r = m_overlay->lastRegionLogical();
                if (!r.isEmpty())
                    m_settings->setLastCaptureRegion(
                        QStringLiteral("%1|%2,%3,%4,%5")
                            .arg(m_overlay->lastRegionScreen())
                            .arg(r.x()).arg(r.y()).arg(r.width()).arg(r.height()));
                finishCapture(img, inhibited, m_overlay->takeCopyRequested());
            }
            else
            {
                m_nextCaptureTask = {};
                clearCliCapture(tr("Capture canceled"));
            }
        }, initialTool == AnnotationCanvas::Measure ? OverlayController::Purpose::Measure
                                                  : OverlayController::Purpose::Shot,
           initialTool);
    });
}

void AppContext::captureScreenUnderCursor()
{
    captureOneScreen({});
}

void AppContext::captureScreenNamed(const QString &name)
{
    captureOneScreen(name);
}

void AppContext::captureOneScreen(const QString &name)
{
    if (m_captureInFlight || m_overlay->active()) { // see captureFullScreen
        return;
    }
    const bool inhibited = nowInhibited();
    m_captureInFlight = true;
    beginCaptureIsolation();
    withCaptureDelay([this, inhibited, name] {
        if (m_overlay->active()) { // re-check after the capture delay
            m_captureInFlight = false;
            endCaptureIsolation();
            m_nextCaptureTask = {};
            clearCliCapture(tr("Another capture is already active"));
            return;
        }
        auto done = [this, inhibited](const QImage &img, const QString &err) {
            m_captureInFlight = false;
            endCaptureIsolation();
            if (!err.isEmpty() || img.isNull()) {
                m_nextCaptureTask = {};
                clearCliCapture(err.isEmpty() ? tr("Empty capture") : err);
                if (err != QLatin1String("cancelled"))
                    showToast(captureErrorGuidance(err.isEmpty() ? tr("Empty capture") : err), true);
                return;
            }
            finishCapture(img, inhibited);
        };
        if (name.isEmpty()) {
            // Hint only: on KWin the compositor resolves the pointer's screen
            // itself (CaptureActiveScreen); QCursor::pos() is exact on Wayland only
            // while the pointer is over one of our windows (e.g. the tray menu).
            QScreen *screen = QGuiApplication::screenAt(QCursor::pos());
            if (!screen)
                screen = QGuiApplication::primaryScreen();
            m_capture->captureActiveScreen(screen, done);
            return;
        }
        // Looked up after the delay: a monitor unplugged meanwhile is an error
        // here, not a dangling QScreen in the capture backend.
        const QList<QScreen *> screens = QGuiApplication::screens();
        const auto it = std::find_if(screens.cbegin(), screens.cend(),
                                     [&name](const QScreen *s) { return s->name() == name; });
        if (it == screens.cend()) {
            QStringList names;
            for (const QScreen *s : screens)
                names.append(s->name());
            done({}, tr("No monitor named %1. Connected: %2").arg(name, names.join(QLatin1String(", "))));
            return;
        }
        m_capture->captureScreen(*it, done);
    });
}

void AppContext::recaptureLastRegion()
{
    if (m_captureInFlight || m_overlay->active()) { // see captureFullScreen
        return;
    }
    // "<screen>|<x>,<y>,<w>,<h>" in logical px of that screen (see
    // OverlayController::confirmFromWindow).
    const QString stored = m_settings->lastCaptureRegion();
    const int bar = stored.indexOf(QLatin1Char('|'));
    const QStringList parts = stored.mid(bar + 1).split(QLatin1Char(','));
    QRect rect;
    if (bar > 0 && parts.size() == 4) {
        bool okAll = true;
        int v[4];
        for (int i = 0; i < 4; ++i) {
            bool ok = false;
            v[i] = parts[i].toInt(&ok);
            okAll = okAll && ok;
        }
        if (okAll && v[2] > 1 && v[3] > 1)
            rect = QRect(v[0], v[1], v[2], v[3]);
    }
    if (rect.isEmpty()) {
        m_nextCaptureTask = {};
        clearCliCapture(tr("No region to re-capture"));
        showToast(tr("No region to re-capture yet - take a region screenshot first"), true);
        return;
    }
    QScreen *target = nullptr;
    const QString name = stored.left(bar);
    for (QScreen *s : QGuiApplication::screens())
        if (s->name() == name) { target = s; break; }
    if (!target) {
        m_nextCaptureTask = {};
        clearCliCapture(tr("Region's screen is no longer connected"));
        showToast(tr("The screen that region was on is no longer connected"), true);
        return;
    }
    const bool inhibited = nowInhibited();
    m_captureInFlight = true;
    beginCaptureIsolation();
    // The monitor can be unplugged during the delay or the async capture.
    const QPointer<QScreen> screenGuard(target);
    withCaptureDelay([this, inhibited, screenGuard, rect] {
        if (m_overlay->active()) { // re-check after the capture delay
            m_captureInFlight = false;
            endCaptureIsolation();
            m_nextCaptureTask = {};
            clearCliCapture(tr("Another capture is already active"));
            return;
        }
        if (!screenGuard) {
            m_captureInFlight = false;
            endCaptureIsolation();
            m_nextCaptureTask = {};
            clearCliCapture(tr("Region's screen is no longer connected"));
            return;
        }
        m_capture->captureScreen(screenGuard, [this, inhibited, screenGuard, rect](const QImage &img, const QString &err) {
            m_captureInFlight = false;
            endCaptureIsolation();
            if (!err.isEmpty() || img.isNull()) {
                m_nextCaptureTask = {};
                clearCliCapture(err.isEmpty() ? tr("Empty capture") : err);
                if (err != QLatin1String("cancelled"))
                    showToast(captureErrorGuidance(err.isEmpty() ? tr("Empty capture") : err), true);
                return;
            }
            // The stored rect is LOGICAL px; the captured image can be native
            // (KWin) or uniformly scaled (portal crop) - rescale, then crop.
            if (!screenGuard) {
                m_nextCaptureTask = {};
                clearCliCapture(tr("Region's screen is no longer connected"));
                return;
            }
            const double s = double(img.width()) / screenGuard->geometry().width();
            const QRectF scaled(rect.x() * s, rect.y() * s, rect.width() * s, rect.height() * s);
            const QRect crop = scaled.toAlignedRect().intersected(img.rect());
            if (crop.width() < 2 || crop.height() < 2) {
                m_nextCaptureTask = {};
                clearCliCapture(tr("Empty capture"));
                showToast(tr("The stored region no longer fits that screen"), true);
                return;
            }
            QImage out = img.copy(crop);
            out.setDevicePixelRatio(img.devicePixelRatio());
            finishCapture(out, inhibited);
        });
    });
}

void AppContext::captureRegionOcr()
{
    if (m_captureInFlight || m_overlay->active())
        return;
    m_captureInFlight = true;
    beginCaptureIsolation();
    withCaptureDelay([this] {
        if (m_overlay->active()) {
            m_captureInFlight = false;
            endCaptureIsolation();
            return;
        }
        m_overlay->pickAnnotatedImage([this](const QImage &img) {
            m_captureInFlight = false;
            endCaptureIsolation();
            if (!img.isNull())
                ocrImage(img);   // recognizes (QR first, then text) + copies
        }, OverlayController::Purpose::Ocr);
    });
}

void AppContext::captureWindow()
{
    if (m_captureInFlight || m_overlay->active()) { // see captureFullScreen
        return;
    }
    const bool inhibited = nowInhibited();
    m_captureInFlight = true;
    beginCaptureIsolation();
    withCaptureDelay([this, inhibited] {
        if (m_overlay->active()) { // re-check after the capture delay
            m_captureInFlight = false;
            endCaptureIsolation();
            m_nextCaptureTask = {};
            clearCliCapture(tr("Another capture is already active"));
            return;
        }
        m_capture->captureActiveWindow([this, inhibited](const QImage &img, const QString &err) {
            m_captureInFlight = false;
            endCaptureIsolation();
            if (!err.isEmpty()) {
                m_nextCaptureTask = {};
                clearCliCapture(err);
                if (err != QLatin1String("cancelled"))
                    showToast(captureErrorGuidance(err), true);
                return;
            }
            finishCapture(img, inhibited);
        });
    });
}

// ---------------------------------------------------------------- recording

void AppContext::startGifRegion()
{
    if (recording()) return;
    m_overlay->pickRegion([this](const QRect &phys, QScreen *screen, qreal scale) {
        if (phys.isEmpty()) return;
        m_pendingRecordRegion = phys;
        m_pendingRecordScreen = screen;
        startRecorderCountdown([this, phys, screen, scale](bool hold) {
            m_recorder->start(GifRecorder::Gif, GifRecorder::Region, phys, screen, hold, scale);
        });
    }, OverlayController::Purpose::Gif);
}

void AppContext::startGifFullScreen()
{
    if (recording()) return;
    m_pendingRecordRegion = QRect();
    m_pendingRecordScreen = nullptr; // stale region target would misplace the countdown
    startRecorderCountdown([this](bool hold) {
        m_recorder->start(GifRecorder::Gif, GifRecorder::Screen, {}, nullptr, hold);
    });
}

GifRecorder::Output AppContext::videoOutput() const
{
    return m_settings->videoFormat().compare(QLatin1String("webm"), Qt::CaseInsensitive) == 0
               ? GifRecorder::WebM : GifRecorder::Mp4;
}

void AppContext::startVideoScreen()
{
    if (recording()) return;
    m_pendingRecordRegion = QRect();
    m_pendingRecordScreen = nullptr;
    startRecorderCountdown([this](bool hold) {
        m_recorder->start(videoOutput(), GifRecorder::Screen, {}, nullptr, hold);
    });
}

void AppContext::startVideoRegion()
{
    if (recording()) return;
    m_overlay->pickRegion([this](const QRect &phys, QScreen *screen, qreal scale) {
        if (phys.isEmpty()) return;
        m_pendingRecordRegion = phys;
        m_pendingRecordScreen = screen;
        startRecorderCountdown([this, phys, screen, scale](bool hold) {
            m_recorder->start(videoOutput(), GifRecorder::Region, phys, screen, hold, scale);
        });
    }, OverlayController::Purpose::Video);
}

void AppContext::startVideoWindow()
{
    if (recording()) return;
    // Reachable from the tray menu and the dev pane too, not just the (disabled)
    // Window button: on an X11-only desktop there is no window picker, so say so
    // instead of opening a portal session that fails with a raw D-Bus error.
    if (!capRecordWindowSource()) {
        showToast(tr("Recording a single window needs a window picker this desktop "
                     "does not provide - record the screen or a region instead."), true);
        return;
    }
    if (QGuiApplication::platformName() == QLatin1String("windows")) {
        startVideoWindowArea();
        return;
    }
    m_pendingRecordRegion = QRect();
    m_pendingRecordScreen = nullptr; // stale target would misplace the countdown
    startRecorderCountdown([this](bool hold) {
        m_recorder->start(videoOutput(), GifRecorder::Window, {}, nullptr, hold);
    });
}

// Windows has no window picker and the direct grab records a monitor rect, so
// "a window" is the area of the window the active-window screenshot and the
// overlay's W key aim at, recorded as a region (what ShareX does). Asked here,
// at the trigger, before the countdown can take the foreground.
// shortcut: the area is fixed at the start, so moving the window or covering
// it shows in the recording; Windows.Graphics.Capture would follow the window.
// A window's logical rect as the region recorder wants it: physical pixels
// relative to the screen showing most of it (its centre may be off-screen),
// clipped to that screen. Empty when it is on no screen or too small to record.
static QRect windowCrop(const QRect &logical, QScreen **screenOut, qreal *dprOut)
{
    QScreen *screen = nullptr;
    qint64 best = 0;
    for (QScreen *s : QGuiApplication::screens()) {
        const QRect o = s->geometry().intersected(logical);
        if (qint64(o.width()) * o.height() > best) {
            best = qint64(o.width()) * o.height();
            screen = s;
        }
    }
    *screenOut = screen;
    if (!screen)
        return {};
    const QRect g = screen->geometry();
    const qreal dpr = screen->devicePixelRatio();
    *dprOut = dpr;
    const QRect phys = QRect(qRound((logical.x() - g.x()) * dpr), qRound((logical.y() - g.y()) * dpr),
                             qRound(logical.width() * dpr), qRound(logical.height() * dpr))
                           .intersected(QRect(0, 0, qRound(g.width() * dpr), qRound(g.height() * dpr)));
    return phys.width() < 2 || phys.height() < 2 ? QRect() : phys;
}

void AppContext::startVideoWindowArea()
{
    KWinWindowGeometry geom;
    QRect logical;
    QString error;
    // The Windows implementation answers inside the call.
    geom.queryActiveWindow([&](const QRect &r, const QString &e) {
        logical = r;
        error = e;
    });
    QScreen *screen = nullptr;
    qreal dpr = 1;
    const QRect phys = windowCrop(logical, &screen, &dpr);
    if (phys.isEmpty()) {
        qWarning() << "Window recording: no target window:" << error;
        showToast(tr("No window to record. Click the window first, then start the recording."), true);
        return;
    }
    m_pendingRecordRegion = phys;
    m_pendingRecordScreen = screen;
    startRecorderCountdown([this, phys, screen, dpr](bool hold) {
        m_recorder->start(videoOutput(), GifRecorder::Region, phys, screen, hold, dpr);
    });
}

void AppContext::stopRecording()
{
    m_recorder->stop();
}

void AppContext::togglePauseRecording()
{
    m_recorder->togglePause();
    // The GNOME/mutter record-border runs in a separate XWayland helper process
    // that renders its own badge - the reactive QML binding only reaches the KDE
    // in-process border. Push the pause state over the same stdin channel the
    // countdown uses so the helper's badge reads PAUSED and freezes its clock.
    if (m_recordBorderHelper && m_recordBorderHelper->state() != QProcess::NotRunning)
        m_recordBorderHelper->write(m_recorder->paused() ? "p1\n" : "p0\n");
}

void AppContext::startInstantReplay()
{
    if (instantReplayActive() || m_replayStarting) return;
    m_replayAuto = false;
    // Beside a running recording: no start cue, which would play into that
    // recording's sound.
    if (recording()) {
        startReplayRing(false);
        return;
    }
    m_pendingRecordRegion = {};
    m_pendingRecordScreen = nullptr;
    startRecorderCountdown([this](bool hold) { startReplayRing(hold); }, m_replay);
}

void AppContext::stopInstantReplay()
{
    dropReplayStart();
    m_replay->stop();
}

// A stop before the ring exists: the KWin lookup still in flight and an
// automatic retry still queued must not start it behind the user's back.
void AppContext::dropReplayStart()
{
    ++m_replayStartGen;
    m_replayStarting = false;
    m_replayWindowTries = 0;
    // A manual start holds for the start cue; with no recorder to fail, the
    // hold would block every later countdown.
    if (m_countdownTarget == m_replay && !m_replay->instantReplayActive()) {
        m_pendingCountdownSecs = 0;
        m_recordHoldActive = false;
        m_countdownTarget = nullptr;
        m_countdownTimer = nullptr;
    }
}

void AppContext::saveInstantReplay()
{
    if (!instantReplayActive()) {
        showToast(tr("Start instant replay first"), true);
        return;
    }
    // Before the save: a refusal inside it (no segment yet) replaces the pill.
    // Held until "Clip saved" or "Clip not saved"; the 2-minute cap only
    // matters if neither arrives.
    showClipIndicator(tr("Saving clip…"), QString(), QStringLiteral("busy"), 120000);
    m_replay->saveInstantReplay();
    showToast(tr("Saving instant replay…"));
}

void AppContext::updateReplayDot()
{
    const bool on = m_settings->clipStatusDot() && instantReplayActive() && !m_replayStopping
                    && !QCoreApplication::closingDown();
    if (!on && !m_clipOsd)
        return;
    if (!m_clipOsd)
        m_clipOsd = new ClipOsd(this, m_layerShellAvailable, this);
    m_clipOsd->setStatusDot(on, m_settings->clipStatusCorner());
}

void AppContext::showClipIndicator(const QString &title, const QString &detail,
                                   const QString &tone, int ms)
{
    if (!m_settings->clipIndicator() || QCoreApplication::closingDown())
        return;
    if (!m_clipOsd)
        m_clipOsd = new ClipOsd(this, m_layerShellAvailable, this);
    m_clipOsd->show(title, detail, tone, ms);
}

// One bar for every save in flight (a recording, a clip export, a trim): it
// shows the one furthest from done, and a job that ends clears only itself.
void AppContext::setSaveProgress(qreal p, const void *job)
{
    if (p < 0)
        m_saveJobs.remove(job);
    else
        m_saveJobs.insert(job, p);
    qreal shown = -1;
    for (const qreal v : std::as_const(m_saveJobs))
        shown = shown < 0 ? v : qMin(shown, v);
    if (qFuzzyCompare(m_saveProgress + 2, shown + 2))
        return;
    m_saveProgress = shown;
    emit saveProgressChanged();
}

// Settings::instantReplayAuto: "launch" keeps the ring running from startup,
// "game" while GameDetector sees a game. Started without the countdown, the
// start cue or hiding the window: nobody pressed anything. A ring the user
// stopped stays stopped until the mode changes or the next game starts.
// Cost while on: the replay encode itself (one ffmpeg, the ring on disk in
// the cache dir, up to an hour of video), plus GameDetector's 5 s poll.
void AppContext::updateGameDetector()
{
    const bool need = m_settings->instantReplayAuto() == QLatin1String("game") || instantReplayActive();
    if (need == bool(m_gameDetector))
        return;
    if (need) {
        m_gameDetector = new GameDetector(this);
        connect(m_gameDetector, &GameDetector::runningChanged, this, &AppContext::applyInstantReplayAuto);
        connect(m_gameDetector, &GameDetector::gameChanged, this, &AppContext::onGameChanged);
    } else {
        m_gameDetector->deleteLater();
        m_gameDetector = nullptr;
    }
    onGameChanged(currentGame());
}

QString AppContext::currentGame() const
{
    return m_gameDetector ? m_gameDetector->game() : QString();
}

static int gameCoverRank(const QString &cover);

// Names the files the ring writes, and puts the game on top of "Recently
// played" (Settings::recentGames, at most 12, one entry per name).
void AppContext::onGameChanged(const QString &name)
{
    m_recorder->setReplayGame(name);
    m_replay->setReplayGame(name);
    emit currentGameChanged();
    if (m_settings->replayWatermarkText().contains(QLatin1String("%game%"))) {
        ++m_replayWatermarkPreviewRev;
        emit replayWatermarkPreviewChanged();
    }
    if (name.isEmpty())
        return;
    // "<epoch>\t<name>[\t<cover path>]"; an older cover is kept when this
    // detector found none (a game seen through Steam once, by GameMode now).
    QStringList games = m_settings->recentGames();
    QString cover = m_gameDetector ? m_gameDetector->cover() : QString();
    games.removeIf([&name, &cover](const QString &entry) {
        if (entry.section(QLatin1Char('\t'), 1, 1) != name)
            return false;
        if (const QString older = entry.section(QLatin1Char('\t'), 2, 2); gameCoverRank(older) < gameCoverRank(cover))
            cover = older;
        return true;
    });
    QString entry = QString::number(QDateTime::currentSecsSinceEpoch()) + QLatin1Char('\t') + name;
    if (!cover.isEmpty())
        entry += QLatin1Char('\t') + cover;
    games.prepend(entry);
    m_settings->setRecentGames(games.mid(0, 12));
    fillGameCovers();
}

// Where a "Recently played" picture comes from, best first, in the order the
// user ranked them: SteamGridDB (own key), the launchers' own art on disk
// (Steam, Heroic, Lutris), Wikipedia, the game's icon; 5 is none.
static int gameCoverRank(const QString &cover)
{
    if (cover.isEmpty())
        return 5;
    if (!cover.startsWith(GameArt::dir() + QLatin1Char('/')))
        return 1;
    const QString base = QFileInfo(cover).completeBaseName();
    return base.endsWith(QLatin1String("-icon")) ? 4 : base.endsWith(QLatin1String("-wiki")) ? 3 : 0;
}

// Gives a "Recently played" entry this picture when it beats the one it has.
void AppContext::setGameCover(const QString &name, const QString &cover)
{
    QStringList games = m_settings->recentGames();
    for (QString &entry : games) {
        if (entry.section(QLatin1Char('\t'), 1, 1) != name)
            continue;
        if (gameCoverRank(cover) < gameCoverRank(entry.section(QLatin1Char('\t'), 2, 2))) {
            entry = entry.section(QLatin1Char('\t'), 0, 1) + QLatin1Char('\t') + cover;
            m_settings->setRecentGames(games);
        }
        return;
    }
}

// The steps after SteamGridDB: launcher art, then Wikipedia (when switched
// on), then the game's icon rendered from its desktop entry.
void AppContext::gameCoverFallback(const QString &name, const QString &local, const QString &icon)
{
    QString current;
    for (const QString &entry : m_settings->recentGames())
        if (entry.section(QLatin1Char('\t'), 1, 1) == name)
            current = entry.section(QLatin1Char('\t'), 2, 2);
    if (gameCoverRank(current) <= 1)
        return;
    if (!local.isEmpty())
        return setGameCover(name, local);
    const auto iconStep = [this, name, icon] {
        if (icon.isEmpty())
            return;
        QString path = GameArt::cached(name, QStringLiteral("-icon"));
        if (path.isEmpty()) {
            // QIcon::fromTheme is GUI-thread only, hence here and not in the pool.
            const QImage image = QFileInfo(icon).isAbsolute() ? QImage(icon)
                                                               : QIcon::fromTheme(icon).pixmap(256).toImage();
            if (image.isNull())
                return;
            QDir().mkpath(GameArt::dir());
            path = GameArt::dir() + QLatin1Char('/') + GameMatch::nameKey(name) + QStringLiteral("-icon.png");
            if (!image.save(path))
                return;
        }
        setGameCover(name, path);
    };
    if (!m_settings->gameArtWikipedia())
        return iconStep();
    m_gameArt->fetchWikipedia(name, [this, name, iconStep](const QString &path, const QString &error) {
        if (!error.isEmpty())
            qWarning() << "Wikipedia picture for" << name << "failed:" << error;
        if (path.isEmpty())
            return iconStep();
        setGameCover(name, path);
    });
}

// Pictures for "Recently played" entries that could get a better one: the
// local lookups (Heroic's library lists, a few MB, and the desktop entries)
// run on a pool thread, one round at a time; then each game walks the chain,
// SteamGridDB first when the user entered a key (GameArt).
void AppContext::fillGameCovers()
{
    if (m_coverLookup) {
        m_coverAgain = true;
        return;
    }
    const bool withKey = !m_settings->steamGridDbKey().trimmed().isEmpty();
    QStringList names;
    for (const QString &entry : m_settings->recentGames())
        if (gameCoverRank(entry.section(QLatin1Char('\t'), 2, 2)) > (withKey ? 0 : 1))
            names << entry.section(QLatin1Char('\t'), 1, 1);
    if (names.isEmpty())
        return;
    if (!m_gameArt)
        m_gameArt = new GameArt(this);
    QStringList appDirs = QStandardPaths::standardLocations(QStandardPaths::ApplicationsLocation);
    appDirs << QDir::homePath() + QStringLiteral("/.local/share/flatpak/exports/share/applications")
            << QStringLiteral("/var/lib/flatpak/exports/share/applications");
    using Found = QHash<QString, QPair<QString, QString>>; // name -> (launcher art, icon)
    auto *watcher = new QFutureWatcher<Found>(this);
    m_coverLookup = watcher;
    connect(watcher, &QFutureWatcher<Found>::finished, this, [this, watcher] {
        const Found found = watcher->result();
        watcher->deleteLater();
        m_coverLookup = nullptr;
        const QString apiKey = m_settings->steamGridDbKey();
        for (auto it = found.cbegin(); it != found.cend(); ++it) {
            const QString name = it.key(), local = it.value().first, icon = it.value().second;
            m_gameArt->fetch(apiKey, name, [this, name, local, icon](const QString &path, const QString &error) {
                if (!error.isEmpty())
                    qWarning() << "SteamGridDB picture for" << name << "failed:" << error;
                if (!path.isEmpty())
                    return setGameCover(name, path);
                gameCoverFallback(name, local, icon);
            });
        }
        if (std::exchange(m_coverAgain, false))
            fillGameCovers();
    });
    watcher->setFuture(QtConcurrent::run([names, appDirs] {
        Found found;
        for (const QString &name : names)
            found.insert(name, {GameMatch::launcherCover(name), GameMatch::desktopIcon(name, appDirs)});
        return found;
    }));
}

// A detector kept alive by a running ring answers in any mode: only "game" asks it.
bool AppContext::autoReplayWanted() const
{
    const QString mode = m_settings->instantReplayAuto();
    return mode == QLatin1String("launch")
           || (mode == QLatin1String("game") && m_gameDetector && m_gameDetector->running());
}

void AppContext::applyInstantReplayAuto()
{
    updateGameDetector();
    if (!autoReplayWanted()) {
        if (autoReplayActive())
            stopInstantReplay();
        return;
    }
    if (instantReplayActive() || m_replayStarting || (m_recordHoldActive && m_countdownTarget == m_replay)
        || !recordingAvailable())
        return;
    // The ring takes its region from startReplayRing, never from the pending
    // one: that belongs to a region recording maybe still waiting for its stream.
    m_replayAuto = true;
    startReplayRing(false);
}

// Settings::clipSource "window": the game's window when GameDetector knows
// the game's processes, else the window in front. On KDE a KWin window
// stream follows that window wherever it moves and whatever covers it; on
// Windows its area is recorded as a region; with no way to find a window
// (no KWin, a sandbox) the screen is. An automatic start waits up to 30 s
// for a game still loading to open its window. Where windows CAN be looked
// up, a failed lookup starts nothing and says so: widening to the screen
// would put every unrelated window into the buffer.
// Cost: one throwaway KWin script per start (KWinWindowGeometry).
void AppContext::startReplayRing(bool hold)
{
    if (m_settings->clipSource() != QLatin1String("window") || !KWinWindowGeometry::isAvailable()) {
        m_replay->start(GifRecorder::Replay, GifRecorder::Screen, {}, nullptr, hold);
        return;
    }
    const QList<qint64> pids = m_gameDetector && m_gameDetector->running() ? m_gameDetector->gamePids()
                                                                            : QList<qint64>();
    // No game and Unisic itself in front (Start pressed in this window): the
    // "window in front" would be Unisic, so there is no window to record, and
    // this desktop could look one up, so it does not widen to the screen.
    if (pids.isEmpty() && QGuiApplication::focusWindow()) {
        dropReplayStart();
        showToast(tr("No window to record: instant replay did not start"), true);
        return;
    }
    m_replayStarting = true;
    const int gen = m_replayStartGen;
    auto *geom = new KWinWindowGeometry(this);
    geom->queryWindow(pids, [this, geom, hold, pids, gen](const QRect &logical, const QString &uuid,
                                                          const QString &error) {
        geom->deleteLater();
        if (gen != m_replayStartGen)
            return; // stopped while KWin answered
        m_replayStarting = false;
        if (instantReplayActive())
            return; // started another way while KWin answered
        if (m_replayAuto && !autoReplayWanted()) {
            m_replayWindowTries = 0; // turned off, or the game ended, while KWin answered
            return;
        }
        // Another game started while KWin answered: look up its window instead.
        // Only the root pid is compared, the game's children come and go.
        if (m_replayAuto && (m_gameDetector && m_gameDetector->running()
                                 ? m_gameDetector->gamePids().value(0) : 0) != pids.value(0)) {
            m_replayWindowTries = 0;
            QTimer::singleShot(0, this, [this, gen] {
                if (gen == m_replayStartGen)
                    applyInstantReplayAuto();
            });
            return;
        }
        if (!uuid.isEmpty() && m_replay->canStreamWindow()) {
            m_replayWindowTries = 0;
            m_replay->setWindowUuid(uuid);
            m_replay->start(GifRecorder::Replay, GifRecorder::Window, {}, nullptr, hold);
            return;
        }
        QScreen *screen = nullptr;
        qreal dpr = 1;
        const QRect phys = windowCrop(logical, &screen, &dpr);
        if (!phys.isEmpty()) {
            m_replayWindowTries = 0;
            m_replay->start(GifRecorder::Replay, GifRecorder::Region, phys, screen, hold, dpr);
            return;
        }
        if (m_replayAuto && !pids.isEmpty() && m_replayWindowTries < 10) {
            ++m_replayWindowTries;
            // Still "starting" while the retry waits, so the on/off hotkey
            // cancels it (dropReplayStart) instead of starting a second ring.
            m_replayStarting = true;
            QTimer::singleShot(3000, this, [this, gen] {
                if (gen != m_replayStartGen) // stopped by the user meanwhile
                    return;
                m_replayStarting = false;
                applyInstantReplayAuto();
            });
            return;
        }
        qWarning() << "Instant replay: no window to record, not started:" << error;
        dropReplayStart();
        showToast(tr("No window to record: instant replay did not start"), true);
    });
}

void AppContext::startRecorderCountdown(std::function<void(bool)> begin, GifRecorder *target)
{
    if (!target)
        target = m_recorder;
    // start() ignores a non-Idle recorder and fires neither armed nor failed, so
    // the hold flag and the isolation share below would never be released.
    if (target->recording())
        return;
    // The replay ring rolls open-ended: no do-not-disturb for all of it.
    const bool isolate = target == m_recorder;
    // No countdown for the ring either: it keeps what already happened, so
    // there is no first frame to get ready for. Its start cue stays.
    const int secs = isolate ? qBound(0, m_settings->recordCountdownSec(), 10) : 0;
    const bool hasStartCue = m_settings->recordStartSound() != QLatin1String("off")
                             && m_settings->soundVolume() > 0;
    // No countdown AND no start cue: nothing to sequence - record immediately.
    if (secs <= 0 && !hasStartCue) {
        if (isolate)
            beginCaptureIsolation();
        begin(false);
        return;
    }
    if (m_recordHoldActive)
        return; // a second trigger while a hold is pending must not stack
    m_recordHoldActive = true;
    m_countdownTarget = target;
    if (isolate)
        beginCaptureIsolation();
    m_pendingCountdownSecs = secs;
    // Portal negotiates FIRST (its share dialog). The recorder holds encoding
    // until commit(); armed() drives the countdown/cue below, then commits.
    begin(true);
}

void AppContext::runRecordCountdownVisuals(int secs)
{
    // Region recordings: show the frame with the number ticking INSIDE it.
    // showRecordBorder() copies the region by value before hideRecordBorder()
    // clears m_pendingRecordRegion, so the later started-signal reshow is
    // skipped (pending rect now empty). Other sources - and the GNOME helper
    // frame without a region - use toasts.
    bool inFrame = false;
    if (!m_pendingRecordRegion.isEmpty() && m_pendingRecordScreen) {
        showRecordBorder(m_pendingRecordRegion, m_pendingRecordScreen, secs);
        // Both the in-process frame (KDE/wlroots) and the XWayland helper frame
        // (GNOME) render the number - the helper is fed over stdin.
        inFrame = (m_recordBorderWindow != nullptr || m_recordBorderHelper != nullptr);
    } else {
        // Full-screen and window recordings have no region frame, so a small
        // toast was the only cue that anything was happening - easy to miss on a
        // full-screen recording. Show the big countdown centered on the screen
        // instead, on the same layer-shell / XWayland-helper path as the region
        // frame. It is torn down the instant recording begins.
        QScreen *screen = QGuiApplication::screenAt(QCursor::pos());
        if (!screen)
            screen = QGuiApplication::primaryScreen();
        if (screen) {
            const qreal dpr = screen->devicePixelRatio() > 0 ? screen->devicePixelRatio() : 1.0;
            const QRect full(QPoint(0, 0),
                             QSize(qRound(screen->geometry().width() * dpr),
                                   qRound(screen->geometry().height() * dpr)));
            // Window recordings: scale the disc to the recorded window - the
            // stream is live by countdown time (armed), so its size is known
            // and the disc behaves like a region frame of that size. Full
            // screen keeps the capped whole-surface disc (no ref). The
            // window's POSITION is not knowable on Wayland, so the disc stays
            // centered on the screen; only its size tracks the target.
            QSize cdRef;
            if (m_countdownTarget && m_countdownTarget->sourceType() == GifRecorder::Window) {
                const QSize ss = m_countdownTarget->armedStreamSize();
                if (!ss.isEmpty())
                    cdRef = QSize(qRound(ss.width() / dpr), qRound(ss.height() / dpr));
            }
            showRecordBorder(full, screen, secs, /*countdownOnly=*/true, cdRef);
            inFrame = (m_recordBorderWindow != nullptr || m_recordBorderHelper != nullptr);
        }
    }
    if (!inFrame)
        showToast(tr("Recording in %1…").arg(secs));

    auto remaining = std::make_shared<int>(secs);
    auto *timer = new QTimer(this);
    m_countdownTimer = timer;
    timer->setInterval(1000);
    connect(timer, &QTimer::timeout, this, [this, timer, remaining, inFrame]() {
        // Canceled (its hold dropped) or replaced by a later countdown: a stale
        // tick must not commit or cue whatever holds the start now.
        if (timer != m_countdownTimer || !m_recordHoldActive) {
            timer->stop();
            timer->deleteLater();
            if (timer == m_countdownTimer)
                m_countdownTimer = nullptr;
            return;
        }
        if (--(*remaining) > 0) {
            if (inFrame)
                setRecordBorderCountdown(*remaining);
            else
                showToast(tr("Recording in %1…").arg(*remaining));
            return;
        }
        timer->stop();
        timer->deleteLater();
        m_countdownTimer = nullptr;
        commitRecordingAfterCue();
    });
    timer->start();
}

void AppContext::commitRecordingAfterCue()
{
    m_recordHoldActive = false;
    // Clear the countdown number FIRST so the compositor repaints without it -
    // otherwise the "1" leaks into the recording's first frames.
    const bool inFrame = (m_recordBorderWindow != nullptr || m_recordBorderHelper != nullptr);
    if (m_recordBorderCountdownOnly) {
        // Full-screen / window overlay: the surface sits OVER the recorded area,
        // so it must be gone entirely before the first frame, not just blanked.
        // The tail below lets the compositor repaint the bare screen first.
        hideRecordBorder();
    } else if (inFrame) {
        setRecordBorderCountdown(0);
    }
    // Play the start cue NOW, before encoding - it plays out through the speakers
    // and so is never captured in a system-audio recording.
    const bool hasStartCue = m_settings->recordStartSound() != QLatin1String("off")
                             && m_settings->soundVolume() > 0;
    if (hasStartCue)
        playRecordStartSound();
    // Tail before encoding actually starts: always enough for the cleared frame
    // to repaint, and - when a start cue plays - long enough for it to finish so
    // it isn't captured. Sized to the cue's own length (clamped) when known.
    int tail;
    if (hasStartCue) {
        const int dur = soundDurationMs(m_settings->recordStartSound());
        tail = qBound(150, dur > 0 ? dur + 70 : 550, 900);
    } else {
        tail = inFrame ? 150 : 0;
    }
    GifRecorder *target = std::exchange(m_countdownTarget, nullptr);
    if (!target)
        return; // its recorder failed meanwhile
    if (tail <= 0) {
        target->commit();
        return;
    }
    QTimer::singleShot(tail, target, [target]() { target->commit(); });
}

void AppContext::setRecordBorderCountdown(int n)
{
    if (m_recordBorderWindow)
        m_recordBorderWindow->setProperty("countdown", n);
    else if (m_recordBorderHelper
             && m_recordBorderHelper->state() != QProcess::NotRunning)
        m_recordBorderHelper->write(QByteArray("c") + QByteArray::number(n) + "\n");
}

bool AppContext::capNativeNotification() const
{
    return DesktopNotifier::available();
}

// One-liner FFmpeg version banner ("ffmpeg version 6.1 …"), or "" if ffmpeg is
// absent/hangs. Synchronous, but only ever runs behind a user click (the
// diagnostics button / smoke test), and is bounded to 1.5 s.
static QString ffmpegVersionLine()
{
    const QString exe = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    if (exe.isEmpty())
        return QString();
    QProcess p;
    p.start(exe, {QStringLiteral("-version")});
    if (!p.waitForFinished(1500)) {
        p.kill();
        p.waitForFinished(200);
        return QString();
    }
    return QString::fromLocal8Bit(p.readAllStandardOutput()).section(QLatin1Char('\n'), 0, 0).trimmed();
}

QString AppContext::systemDiagnostics() const
{
    // Deliberately NOT translated: this is a copy-paste technical artifact for
    // an issue report (English keys), same convention as the smoke-test log.
    const auto yn = [](bool b) { return b ? QStringLiteral("yes") : QStringLiteral("no"); };
    const auto tool = [](const QString &n) {
        const QString p = QStandardPaths::findExecutable(n);
        return p.isEmpty() ? QStringLiteral("%1: MISSING").arg(n)
                           : QStringLiteral("%1: %2").arg(n, p);
    };
    QStringList L;
    L << QStringLiteral("Unisic %1 (build %2)").arg(appVersion(), buildNumber());
    if (!buildDate().isEmpty())
        L << QStringLiteral("Build date: %1").arg(buildDate());
    L << QStringLiteral("Qt: %1 (runtime %2)").arg(QStringLiteral(QT_VERSION_STR),
                                                    QString::fromLatin1(qVersion()));
    L << QStringLiteral("App id: %1  ·  config: %2")
             .arg(QCoreApplication::applicationName(), m_settings->configPath());

    L << QString() << QStringLiteral("[Desktop]");
    L << QStringLiteral("XDG_CURRENT_DESKTOP: %1")
             .arg(qEnvironmentVariable("XDG_CURRENT_DESKTOP", QStringLiteral("(unset)")));
    L << QStringLiteral("XDG_SESSION_TYPE: %1")
             .arg(qEnvironmentVariable("XDG_SESSION_TYPE", QStringLiteral("(unset)")));
    L << QStringLiteral("Wayland display: %1")
             .arg(qEnvironmentVariableIsEmpty("WAYLAND_DISPLAY") ? QStringLiteral("(none)")
                                                                 : QStringLiteral("yes"));
    auto *bi = QDBusConnection::sessionBus().interface();
    const bool kwinOnBus = bi && bi->isServiceRegistered(QStringLiteral("org.kde.KWin"));
    L << QStringLiteral("KWin on bus: %1").arg(yn(kwinOnBus));
    if (kwinOnBus) {
        const QString blur = KWinForceBlur::blursThisApp(m_layerShellAvailable);
        L << QStringLiteral("Force blur (Better Blur): %1")
                 .arg(!blur.isEmpty() ? blur
                      : !KWinForceBlur::loadedGroup().isEmpty() ? QStringLiteral("loaded, leaves Unisic alone")
                                                                : QStringLiteral("not loaded"));
    }

    // There is no [Build features] section any more: every gate is a HARD build
    // requirement (CMake stops at configure time naming the missing package), so
    // ten hardcoded "yes" lines would tell a bug reporter nothing. What used to
    // be worth reading in that block was never the flag but the answer it
    // implied - "can this install actually record on KWin / on X11 / read the
    // mouse?" - and every one of those is a RUNTIME question, so they are asked
    // here instead.
    L << QString() << QStringLiteral("[Capabilities]");
    L << QStringLiteral("Recording (ScreenCast): %1").arg(yn(recordingAvailable()));
    L << QStringLiteral("ScreenCast portal backend: %1").arg(yn(capScreenCastPortal()));
    L << QStringLiteral("KWin-native screencast: %1").arg(yn(capKWinRecord()));
    L << QStringLiteral("Direct capture (XShm/DXGI): %1").arg(yn(capX11Capture()));
    L << QStringLiteral("Native notifications: %1").arg(yn(capNativeNotification()));
    L << QStringLiteral("Custom notification card: %1%2").arg(
             yn(capCustomNotification()),
             capCustomNotification() ? QString()
                                     : QStringLiteral(" (%1)").arg(customNotificationReason()));
    L << QStringLiteral("Record region frame: %1").arg(yn(capRecordBorder()));
    L << QStringLiteral("Screenshot cursor: %1").arg(yn(capScreenshotCursor()));
    L << QStringLiteral("Cursor metadata: %1").arg(yn(capCursorMetadata()));
    L << QStringLiteral("Video playback: %1").arg(yn(capVideoPlayback()));
    L << QStringLiteral("Do not disturb: %1").arg(yn(capDoNotDisturb()));
    // Not a build answer either: libinput is always linked, but reading
    // /dev/input needs the user in the `input` group (click ripples + the
    // pressed-key badge silently do nothing otherwise).
    L << QStringLiteral("Input device access (click/key overlays): %1")
             .arg(yn(inputStatus() == InputPermission::Available));
    L << QStringLiteral("Global hotkey backend: %1")
             .arg(m_hotkeyBackend.isEmpty() ? QStringLiteral("(none)") : m_hotkeyBackend);

    L << QString() << QStringLiteral("[External tools]");
    L << tool(QStringLiteral("ffmpeg"));
    const QString ffv = ffmpegVersionLine();
    if (!ffv.isEmpty())
        L << QStringLiteral("  %1").arg(ffv);
    L << tool(QStringLiteral("ffprobe"));
    L << tool(QStringLiteral("wl-copy"));
    L << tool(QStringLiteral("grim"));
    L << tool(QStringLiteral("pw-play"));
    const QString langs = OcrEngine::detectedLanguages();
    L << QStringLiteral("Tesseract langpacks: %1")
             .arg(langs.isEmpty() ? QStringLiteral("(none installed)") : langs);
    L << QStringLiteral("OCR script-detect (osd): %1")
             .arg(yn(OcrEngine::scriptDetectionAvailable()));
    L << QString() << QStringLiteral("[Log]");
    const QString lf = DiagLog::logFilePath();
    L << QStringLiteral("File: %1").arg(lf.isEmpty() ? QStringLiteral("(memory only)") : lf);
    L << QStringLiteral("Buffered lines: %1").arg(DiagLog::bufferedLineCount());
    const DiagLog::PreviousRun &prev = DiagLog::previousRun();
    L << QStringLiteral("Previous run: %1").arg(
        prev.outcome == DiagLog::PreviousRun::Crashed
            ? QStringLiteral("crashed (%1)").arg(prev.signalName)
        : prev.outcome == DiagLog::PreviousRun::Clean  ? QStringLiteral("clean exit")
        : prev.outcome == DiagLog::PreviousRun::Killed ? QStringLiteral("ended without a clean exit (kill/OOM/power)")
                                                       : QStringLiteral("unknown (no earlier log)"));

    return L.join(QLatin1Char('\n'));
}

QString AppContext::diagnosticsWithLog() const
{
    // What the user actually attaches to an issue: the static picture plus what
    // the app was DOING. Kept a separate invokable so the plain Copy
    // diagnostics button stays a small, obviously safe paste.
    QString out = systemDiagnostics();
    const DiagLog::PreviousRun &prev = DiagLog::previousRun();
    if (!prev.report.isEmpty())
        out += QStringLiteral("\n\n[Crash report from the previous run]\n") + prev.report;
    out += QStringLiteral("\n\n[Recent log]\n") + DiagLog::recentLines();
    return out;
}

QString AppContext::recentLog() const
{
    return DiagLog::recentLines();
}

double AppContext::logRevision() const
{
    return double(DiagLog::revision());
}

QString AppContext::logFilePath() const
{
    const QString p = DiagLog::logFilePath();
    return p.isEmpty() ? DiagLog::logDirPath() : p;
}

bool AppContext::hasPreviousCrash() const
{
    return DiagLog::previousRun().outcome == DiagLog::PreviousRun::Crashed;
}

bool AppContext::hasUnseenCrash() const
{
    const QString key = DiagLog::previousRunKey();
    return !key.isEmpty() && m_settings && m_settings->crashNoticeSeen() != key;
}

void AppContext::markCrashNoticeSeen()
{
    if (m_settings)
        m_settings->setCrashNoticeSeen(DiagLog::previousRunKey());
}

void AppContext::showLogInFileManager()
{
    const QString p = DiagLog::logFilePath();
    if (p.isEmpty()) {
        showToast(tr("No log file was opened for this run"), true);
        return;
    }
    showInFileManager(p);
}

QVariantMap AppContext::captureStats() const
{
    const QString path = CaptureStats::filePath();
    const CaptureStats::Counts c = CaptureStats::read(path, QDate::currentDate());
    return {{QStringLiteral("today"), c.today},
            {QStringLiteral("month"), c.month},
            {QStringLiteral("year"), c.year},
            {QStringLiteral("total"), c.total},
            {QStringLiteral("readable"), c.readable},
            {QStringLiteral("path"), path}};
}

QVariantList AppContext::dependencyReport() const
{
    QVariantList out;
    const auto add = [&out](const QString &label, bool ok, const QString &detail) {
        out.append(QVariantMap{{QStringLiteral("label"), label},
                               {QStringLiteral("ok"), ok},
                               {QStringLiteral("detail"), detail}});
    };

    const auto addExecutables = [&add, this](const QString &label,
                                              const QStringList &executables) {
        QStringList missing;
        for (const QString &executable : executables) {
            if (QStandardPaths::findExecutable(executable).isEmpty())
                missing.append(executable);
        }
        add(label, missing.isEmpty(),
            missing.isEmpty() ? tr("Found.")
                              : tr("Missing from this install: %1.").arg(missing.join(QStringLiteral(", "))));
    };

    const QList<RuntimeTools::Group> tools = RuntimeTools::required();
    for (const RuntimeTools::Group &g : tools)
        addExecutables(g.label, g.executables);

    if (RuntimeTools::needsVideoPlayback()) {
        const bool multimedia = capVideoPlayback();
        add(QStringLiteral("QtMultimedia"), multimedia,
            multimedia ? tr("Found.")
                       : tr("Missing from this install: %1.").arg(QStringLiteral("QtMultimedia")));
    }

    const bool haveLangs = ocrHasLanguages();
    add(tr("OCR language pack"), haveLangs,
        haveLangs ? tr("Found - text recognition (OCR) is ready.")
                  : tr("Missing. OCR is built in but no Tesseract language pack is installed. Install one, e.g. \"tesseract-langpack-eng\"."));
    if (haveLangs) {
        const bool osd = OcrEngine::scriptDetectionAvailable();
        add(tr("OCR auto-language (osd)"), osd,
            osd ? tr("Found - OCR detects the script of each capture automatically.")
                : tr("Missing from this install. The Tesseract \"osd\" pack is required for OCR script detection."));
    }
    return out;
}

QString AppContext::screenshotBackend() const
{
    return m_capture->backendName();
}

bool AppContext::hasDependencyWarnings() const
{
    const QVariantList rep = dependencyReport();
    for (const QVariant &v : rep) {
        if (!v.toMap().value(QStringLiteral("ok")).toBool())
            return true;
    }
    return false;
}

// Detect the player once (PipeWire → Pulse → ALSA → the OS's own, which
// only Windows has); shelling out keeps QtMultimedia off the dependency list.
static QString soundPlayer()
{
    static const QString player = [] {
        for (const QString &p : {QStringLiteral("pw-play"), QStringLiteral("paplay"),
                                 QStringLiteral("aplay")}) {
            const QString found = QStandardPaths::findExecutable(p);
            if (!found.isEmpty())
                return found;
        }
        return NativeSound::playerName();
    }();
    return player;
}

const QStringList &bundledSoundIds()
{
    static const QStringList ids{QStringLiteral("shutter"), QStringLiteral("click"),
                                 QStringLiteral("beep"), QStringLiteral("ding"),
                                 QStringLiteral("pop"), QStringLiteral("chime"),
                                 QStringLiteral("blip"), QStringLiteral("snap"),
                                 QStringLiteral("knock")};
    return ids;
}

// aplay and the OS's own player decode WAV only; OGG needs pw-play/paplay.
static bool soundPlayerTakesOgg()
{
    const QString player = soundPlayer();
    return QFileInfo(player).fileName() != QLatin1String("aplay")
           && (player.isEmpty() || player != NativeSound::playerName());
}

QImage devTestImage()
{
    QImage img(320, 200, QImage::Format_ARGB32);
    img.fill(QColor(0x2E, 0x23, 0x6C));
    return img;
}

// KDE Plasma / KWin: Klipper only copies an image into its HISTORY (the tray
// applet, i.e. paste-it-later) when the clipboard offer carries the
// x-kde-force-image-copy marker MIME. Plain image/png - what QClipboard and
// wl-copy advertise - is pasteable right now but is never recorded, so the
// shot drops out of history the moment anything else is copied (issue #51,
// reported by Augusto-Lescano). The marker is an empty payload wl-copy cannot
// attach, so the offer must be built as a QMimeData. Spectacle/Flameshot do
// exactly this. Ownership passes to KSystemClipboard::setMimeData.
QMimeData *makeForceImageMime(const QImage &img)
{
    auto *mime = new QMimeData;
    mime->setImageData(img);
    mime->setData(QStringLiteral("x-kde-force-image-copy"), QByteArray());
    return mime;
}

QMimeData *makeFileMime(const QString &path)
{
    const QUrl url = QUrl::fromLocalFile(path);
    auto *mime = new QMimeData;
    mime->setUrls({url});
    mime->setText(path);
    // What GTK file managers (Nautilus, Nemo) offer for a copied file.
    mime->setData(QStringLiteral("x-special/gnome-copied-files"),
                  QByteArrayLiteral("copy\n") + url.toEncoded());
    return mime;
}

QImage ocrBoxTestImage()
{
    QImage t(400, 120, QImage::Format_ARGB32);
    t.fill(Qt::white);
    QPainter p(&t);
    p.setPen(Qt::black);
    QFont f;
    f.setPixelSize(56);
    f.setBold(true);
    p.setFont(f);
    p.drawText(QRect(20, 20, 170, 80), Qt::AlignCenter, QStringLiteral("1234"));
    p.drawText(QRect(210, 20, 170, 80), Qt::AlignCenter, QStringLiteral("5678"));
    return t;
}

QImage autoRedactTestImage()
{
    QImage t(900, 240, QImage::Format_ARGB32);
    t.fill(Qt::white);
    QPainter p(&t);
    p.setPen(Qt::black);
    QFont f;
    f.setPixelSize(34);
    p.setFont(f);
    p.drawText(QPoint(30, 60), QStringLiteral("server 192.168.10.20"));
    p.drawText(QPoint(30, 130), QStringLiteral("mail jan@example.com"));
    p.drawText(QPoint(30, 200), QStringLiteral("Settings"));
    p.drawText(QPoint(760, 200), QStringLiteral("copy"));
    return t;
}

QString AppContext::autoRestartBlockers() const
{
    QStringList b;
    if (recording() || m_converting || (instantReplayActive() && !m_replayAuto))
        b << tr("recording");
    if (m_captureInFlight)
        b << tr("capture in progress");
    if (m_overlay && m_overlay->active())
        b << tr("selection overlay open");
    if (m_editorWindows > 0)
        b << tr("editor windows open");
    if (mainWindowVisible())
        b << tr("main window visible");
    return b.join(QStringLiteral(", "));
}

bool AppContext::mainWindowVisible() const
{
    // A window we hid for a capture counts as visible: it is coming back the
    // moment the capture ends, and restarting into an update in that gap would
    // make it never come back at all.
    if (m_hiddenForCapture)
        return true;
    QQuickWindow *win = mainWindow();
    if (!win)
        return true; // can't tell - be conservative, block the restart
    return win->isVisible();
}

bool AppContext::tryUpdateRestart()
{
    if (!m_updater->restartPending())
        return true; // nothing pending - also ends the retry timer
    const QString blockers = autoRestartBlockers();
    if (!blockers.isEmpty()) {
        qInfo() << "Update restart deferred:" << blockers;
        return false;
    }
    qInfo() << "Idle - restarting into the updated version";
    // Idle implies the window is hidden in the tray: come back the same way.
    m_updater->restartNow(true);
    return true;
}

void AppContext::previewCapturePopup(const QVariantMap &overrides)
{
    // Only the stylized card is previewable. With it off, showCaptureNotification
    // would fall through to a native desktop notification - hovering a settings
    // row must never post one of those to the user's notification history.
    if (!m_settings->showCapturePopup() || !m_settings->showNotifications())
        return;
    hideCapturePopupPreview();
    // inhibited=false: the user asked for this card by pointing at the setting;
    // muteOnFullscreen is about unattended capture feedback, not this.
    m_previewNotif = showCaptureNotification(devTestImage(), QString(),
                                             QStringLiteral("image"), false, overrides);
}

void AppContext::hideCapturePopupPreview()
{
    if (m_previewNotif)
        m_previewNotif->dismiss();
    m_previewNotif.clear();
}

void AppContext::destinationTestTransport(const QString &guard, int destsBefore,
                                          std::function<void(const QString &)> done)
{
    // The transport half runs curl against a PUT listener on the loopback
    // interface, so the check stays offline and costs nobody's upload quota.
    // Testing the user's real destination would put a stray file on their
    // server on every F8 run. (Not a file:// target: curl is restricted to
    // network protocols, see UploadManager::curlUpload.)
    if (QStandardPaths::findExecutable(QStringLiteral("curl")).isEmpty()) {
        done(QStringLiteral("guard %1, transport SKIP (curl missing)").arg(guard));
        return;
    }
    auto *server = new QTcpServer(this);
    if (!server->listen(QHostAddress::LocalHost, 0)) {
        server->deleteLater();
        done(QStringLiteral("guard %1, transport FAIL (no loopback listener)").arg(guard));
        return;
    }
    struct Put {
        QString path;
        qint64 bytes = 0;
        bool replied = false;
    };
    auto put = std::make_shared<Put>();
    connect(server, &QTcpServer::newConnection, server, [server, put] {
        QTcpSocket *sock = server->nextPendingConnection();
        auto buf = std::make_shared<QByteArray>();
        connect(sock, &QTcpSocket::readyRead, sock, [sock, buf, put] {
            buf->append(sock->readAll());
            const qsizetype end = buf->indexOf("\r\n\r\n");
            if (end < 0 || put->replied)
                return;
            const QByteArray head = buf->left(end);
            qint64 len = 0;
            for (const QByteArray &line : head.split('\n'))
                if (line.trimmed().toLower().startsWith("content-length:"))
                    len = line.mid(15).trimmed().toLongLong();
            if (buf->size() - (end + 4) < len)
                return;
            put->replied = true;
            put->path = QString::fromLatin1(head.split(' ').value(1));
            put->bytes = len;
            sock->write("HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            sock->disconnectFromHost();
        });
        connect(sock, &QTcpSocket::disconnected, sock, &QObject::deleteLater);
    });
    QVariantMap dest;
    dest[QStringLiteral("name")] = QStringLiteral("unisic-dev-test-destination");
    dest[QStringLiteral("type")] = QStringLiteral("curl");
    dest[QStringLiteral("requestUrl")] =
        QStringLiteral("http://127.0.0.1:%1/unisic-dev").arg(server->serverPort());
    dest[QStringLiteral("publicUrlBase")] = QStringLiteral("https://example.invalid/unisic-dev");

    auto answered = std::make_shared<bool>(false);
    QPointer<AppContext> self(this);
    QPointer<QTcpServer> serverGuard(server);
    // Answered on the check's own channel again (see destinationTestCheck).
    m_uploads->testDestination(dest, [self, answered, serverGuard, put, guard, destsBefore, done]
                               (bool ok, const QString &url, const QString &err) {
        if (serverGuard)
            serverGuard->deleteLater();
        if (!self || *answered)
            return;
        *answered = true;
        const bool fileOk = put->bytes > 0
                            && put->path == QLatin1String("/unisic-dev/unisic-test.png");
        const bool urlOk = url.endsWith(QLatin1String("unisic-test.png"));
        const bool cleanOk = self->m_uploads->destinationsJson().size() == destsBefore
                             && self->m_uploads->destination(QStringLiteral("unisic-dev-test-destination")).isEmpty();
        done(QStringLiteral("guard %1, transport %2, no side effects %3")
                 .arg(guard,
                      ok && fileOk && urlOk
                          ? QStringLiteral("PASS (%1 bytes uploaded, link built)").arg(put->bytes)
                          : QStringLiteral("FAIL (%1)")
                                .arg(err.isEmpty() ? QStringLiteral("nothing reached the listener (%1)").arg(put->path)
                                                   : err.left(80)),
                      cleanOk ? QStringLiteral("PASS")
                              : QStringLiteral("FAIL (the test saved the destination)")));
    });
    // A wedged curl must not stall the whole smoke run behind it.
    QTimer::singleShot(15000, this, [answered, serverGuard, guard, done] {
        if (serverGuard)
            serverGuard->deleteLater();
        if (*answered)
            return;
        *answered = true;
        done(QStringLiteral("guard %1, transport FAIL (timed out)").arg(guard));
    });
}

AppContext::CheckWindowCollector::CheckWindowCollector(AppContext *c)
    : ctx(c)
{
    ctx->m_collectCheckWindows = true;
    ctx->m_checkWindows.clear();
}

AppContext::CheckWindowCollector::~CheckWindowCollector()
{
    ctx->m_collectCheckWindows = false;
    for (const QPointer<QQuickWindow> &w : std::as_const(ctx->m_checkWindows)) {
        // During a smoke run the same windows are ALSO in m_smokeWindows; the
        // QPointers there simply go null, and the final cleanup step counts
        // whatever is left.
        if (w)
            w->close();
    }
    ctx->m_checkWindows.clear();
}

void AppContext::setHotkeyConflict(const QString &actionId, const QString &keys,
                                   const QString &owner, bool refused, bool keepRefused)
{
    if ((owner.isEmpty() && !refused) || keys.isEmpty()) {
        if (keepRefused && m_hotkeyConflicts.value(actionId).toMap().value(QStringLiteral("refused")).toBool())
            return;
        if (m_hotkeyConflicts.remove(actionId))
            emit hotkeyConflictsChanged();
        return;
    }
    // The two builds register separate components (GlobalHotkeys::COMPONENT),
    // so each sees the other as a foreign owner of a shared default key.
    QString kind = QStringLiteral("app");
    if (owner.isEmpty())
        kind = QStringLiteral("unknown");
    else if (owner.startsWith(QLatin1String("unisic/")))
        kind = QStringLiteral("release");
    else if (owner.startsWith(QLatin1String("unisic_dev/")))
        kind = QStringLiteral("dev");
    const QVariantMap entry{{QStringLiteral("keys"), keys},
                            {QStringLiteral("owner"), owner},
                            {QStringLiteral("kind"), kind},
                            {QStringLiteral("refused"), refused}};
    if (m_hotkeyConflicts.value(actionId).toMap() == entry)
        return;
    m_hotkeyConflicts.insert(actionId, entry);
    emit hotkeyConflictsChanged();
}

void AppContext::recheckHotkeyConflict(const QString &actionId, const QList<int> &keys,
                                       bool refused, bool keepRefused)
{
    if (keys.isEmpty()) {
        setHotkeyConflict(actionId, QString(), QString(), false, keepRefused);
        return;
    }
    auto remaining = std::make_shared<int>(keys.size());
    auto found = std::make_shared<std::pair<int, QString>>(0, QString());
    for (int key : keys) {
        m_hotkeys->keyOwnerAsync(
            key, this,
            [this, actionId, keys, refused, keepRefused, key, remaining, found](const QString &owner) {
                if (!found->first && !owner.isEmpty()
                    && !owner.startsWith(GlobalHotkeys::componentPrefix()))
                    *found = {key, owner};
                if (--*remaining != 0)
                    return;
                // Refused with no foreign owner found: still taken, owner unknown.
                const int shown = found->first ? found->first : (refused ? keys.first() : 0);
                if (shown)
                    qWarning().noquote() << QStringLiteral("Hotkey conflict: %1 %2 held by %3")
                                                .arg(actionId, QKeySequence(shown).toString(),
                                                     found->second.isEmpty() ? QStringLiteral("(unknown)")
                                                                             : found->second);
                setHotkeyConflict(actionId, shown ? QKeySequence(shown).toString() : QString(),
                                  found->second, refused, keepRefused);
            });
    }
}

QStringList AppContext::hotkeyBindStatus(int *unbound, bool heal, QStringList *conflicts)
{
    QStringList lines;
    int bad = 0;
    const auto acts = hotkeyActions();
    for (const HotkeyAction &a : acts) {
        bool ok = false;
        const QList<int> raw = m_hotkeys->activeKeys(a.id, &ok);
        const QString actual = GlobalHotkeys::portableFromKeys(raw);
        // Cross-component conflict: the daemon keeps the key in OUR binding
        // list while resolving the actual press to another component (a KWin
        // script, another app) - the action looks bound but never fires.
        if (conflicts && ok) {
            bool marked = false;
            for (int k : raw) {
                const QString owner = m_hotkeys->keyOwner(k);
                if (!owner.isEmpty() && !owner.startsWith(GlobalHotkeys::componentPrefix())) {
                    if (!marked)
                        setHotkeyConflict(a.id, QKeySequence(k).toString(), owner);
                    marked = true;
                    const QString line = QKeySequence(k).toString() + QStringLiteral(" (")
                                         + a.name + QStringLiteral(") → ") + owner;
                    conflicts->append(line);
                    lines << a.id + QStringLiteral(": CONFLICT ") + line;
                }
            }
            if (!marked)
                setHotkeyConflict(a.id, QString(), QString());
        }
        if (!ok) {
            lines << a.id + QStringLiteral(": query failed");
            ++bad;
        } else if (actual.isEmpty() && !a.keys.isEmpty()) {
            ++bad;
            if (heal && m_hotkeys->setShortcut(a.id, a.name, a.keys))
                lines << a.id + QStringLiteral(": was unbound, re-asserted ") + a.keys;
            else
                lines << a.id + QStringLiteral(": UNBOUND (stored ") + a.keys + QLatin1Char(')');
        } else if (heal && GlobalHotkeys::sameBinding(actual, a.keys)
                   && GlobalHotkeys::expandShiftDigitVariants(raw) != raw) {
            // Bound to the right key, but WITHOUT the shifted-symbol variant
            // alternates a Shift+digit binding needs on KWin/Wayland (older
            // builds bound only the digit form, which the compositor's
            // consumed-shift lookup never matches) - re-push to upgrade.
            m_hotkeys->setShortcut(a.id, a.name, a.keys);
            lines << a.id + QStringLiteral(": ") + actual
                     + QStringLiteral(" (upgraded with Shift+digit variants)");
        } else {
            // Bound, but not to what we store = a KCM edit - honor it in the
            // UI (daemon-authoritative display). Set-compare: the daemon
            // reorders alternates, and a mere reorder is not an edit.
            if (!GlobalHotkeys::sameBinding(actual, a.keys)) {
                syncHotkeyFromDaemon(a.id, actual);
            } else if (heal) {
                // Grab refresh: the binding can survive daemon-side while the
                // compositor's key grab is gone (observed live: shortcutKeys
                // reported the keys and invokeShortcut fired, yet physical
                // presses did nothing until the user re-assigned every key by
                // hand). Re-pushing the same keys is exactly what that manual
                // re-assign does - do it on every launch so the grab can
                // never stay stale.
                m_hotkeys->setShortcut(a.id, a.name, a.keys);
            }
            lines << a.id + QStringLiteral(": ")
                     + (actual.isEmpty() ? QStringLiteral("(none)") : actual);
        }
    }
    if (unbound)
        *unbound = bad;
    return lines;
}

void AppContext::hotkeyBindStatusAsync(
    bool heal,
    std::function<void(int, const QStringList &, const QStringList &)> done)
{
    struct State {
        QVector<HotkeyAction> actions;
        int index = 0;
        int bad = 0;
        bool heal = false;
        QStringList lines;
        QStringList conflicts;
        std::function<void(int, const QStringList &, const QStringList &)> done;
        std::function<void()> advance;
    };

    auto state = std::make_shared<State>();
    state->actions = hotkeyActions();
    state->heal = heal;
    state->done = std::move(done);
    const std::weak_ptr<State> weak = state;

    state->advance = [this, weak] {
        const auto state = weak.lock();
        if (!state)
            return;
        if (state->index >= state->actions.size()) {
            auto done = std::move(state->done);
            state->advance = {}; // release the recursive closure before callback
            if (done)
                done(state->bad, state->lines, state->conflicts);
            return;
        }

        const HotkeyAction action = state->actions.at(state->index++);
        m_hotkeys->activeKeysAsync(
            action.id, this,
            [this, state, action](bool ok, const QList<int> &raw) {
                const QString actual = GlobalHotkeys::portableFromKeys(raw);
                // First key of this action another component holds (0: none).
                auto found = std::make_shared<std::pair<int, QString>>(0, QString());

                const auto process = [this, state, action, ok, raw, actual, found] {
                    if (ok)
                        setHotkeyConflict(action.id,
                                          found->first ? QKeySequence(found->first).toString()
                                                       : QString(),
                                          found->second);
                    if (!ok) {
                        state->lines << action.id + QStringLiteral(": query failed");
                        ++state->bad;
                        state->advance();
                        return;
                    }
                    if (actual.isEmpty() && !action.keys.isEmpty()) {
                        ++state->bad;
                        if (!state->heal) {
                            state->lines << action.id + QStringLiteral(": UNBOUND (stored ")
                                             + action.keys + QLatin1Char(')');
                            state->advance();
                            return;
                        }
                        m_hotkeys->setShortcutAsync(
                            action.id, action.name, action.keys, this,
                            [this, state, action](bool accepted) {
                                // First launch beside a holder (e.g. Spectacle's
                                // Meta+Shift+R): unbound, so no owner was checked above.
                                recheckHotkeyConflict(action.id, GlobalHotkeys::keysFor(action.keys),
                                                      !accepted);
                                state->lines
                                    << (accepted
                                            ? action.id + QStringLiteral(": was unbound, re-asserted ")
                                                  + action.keys
                                            : action.id + QStringLiteral(": UNBOUND (stored ")
                                                  + action.keys + QLatin1Char(')'));
                                state->advance();
                            });
                        return;
                    }
                    if (state->heal && GlobalHotkeys::sameBinding(actual, action.keys)
                        && GlobalHotkeys::expandShiftDigitVariants(raw) != raw) {
                        m_hotkeys->setShortcutAsync(
                            action.id, action.name, action.keys, this,
                            [state, action, actual](bool) {
                                state->lines << action.id + QStringLiteral(": ") + actual
                                     + QStringLiteral(" (upgraded with Shift+digit variants)");
                                state->advance();
                            });
                        return;
                    }

                    const bool same = GlobalHotkeys::sameBinding(actual, action.keys);
                    if (!same)
                        syncHotkeyFromDaemon(action.id, actual);
                    const QString line = action.id + QStringLiteral(": ")
                        + (actual.isEmpty() ? QStringLiteral("(none)") : actual);
                    if (state->heal && same) {
                        // Refresh the compositor grab exactly as the synchronous
                        // path did, but continue only when the reply has landed.
                        m_hotkeys->setShortcutAsync(
                            action.id, action.name, action.keys, this,
                            [state, line](bool) {
                                state->lines << line;
                                state->advance();
                            });
                        return;
                    }
                    state->lines << line;
                    state->advance();
                };

                if (!ok || raw.isEmpty()) {
                    process();
                    return;
                }
                auto remaining = std::make_shared<int>(raw.size());
                for (int key : raw) {
                    m_hotkeys->keyOwnerAsync(
                        key, this,
                        [state, action, key, remaining, found, process](const QString &owner) {
                            if (!owner.isEmpty()
                                && !owner.startsWith(GlobalHotkeys::componentPrefix())) {
                                if (!found->first)
                                    *found = {key, owner};
                                const QString conflict = QKeySequence(key).toString()
                                    + QStringLiteral(" (") + action.name
                                    + QStringLiteral(") → ") + owner;
                                state->conflicts << conflict;
                                state->lines << action.id + QStringLiteral(": CONFLICT ")
                                                 + conflict;
                            }
                            if (--*remaining == 0)
                                process();
                        });
                }
            });
    };
    state->advance();
}

// F8 overwrites the clipboard several times over on purpose: "copy last
// capture" seeds it with a known image, the Klipper history-hint step copies
// another, and the canvas paste check writes text and an image straight through
// QClipboard. Losing whatever the user had copied is a real cost for a check
// they press casually, so the run takes the selection away and gives it back.
//
// A clipboard offer cannot simply be held onto: the QMimeData QClipboard hands
// out belongs to Qt, it dies with the next selection change, and its formats
// are served on demand BY THE SOURCE APPLICATION. Putting it back later
// therefore means pulling every format's bytes NOW - one real transfer each -
// so the snapshot is bounded. Blowing the budget drops the snapshot entirely
// rather than restoring half a clipboard; the log says which happened.
//
// What NO restore can undo is the clipboard HISTORY: on Plasma every copy the
// run makes lands in Klipper (that is what the x-kde-force-image-copy hint is
// for), and nothing can take those entries back out. The smoke log states it.
void AppContext::snapshotClipboardForSmoke()
{
    constexpr qint64 kBudget = 16 * 1024 * 1024;
    // Generous on purpose: an office suite offers a dozen-plus (mostly tiny)
    // flavours of one selection, and that is exactly the clipboard worth
    // protecting. The byte budget, not the count, is what bounds the cost.
    constexpr int kMaxFormats = 24;
    m_smokeClipboard.reset();
    m_smokeClipboardNote.clear();

    auto copy = std::make_unique<QMimeData>();
    const QMimeData *src = QGuiApplication::clipboard()->mimeData(QClipboard::Clipboard);
    if (!src) {
        m_smokeClipboard = std::move(copy); // nothing on it -> restore == clear
        return;
    }
    const QStringList formats = src->formats();
    const bool havePng = formats.contains(QLatin1String("image/png"));
    bool tookImage = false;
    qint64 total = 0;
    int taken = 0;
    for (const QString &f : formats) {
        // Qt's own synthesized types ("application/x-qt-image", the mime-type
        // name marker): they are rebuilt from the real formats on the way back
        // out, and copying them verbatim would put Qt internals on the wire.
        if (f.startsWith(QLatin1String("application/x-qt")))
            continue;
        if (f.startsWith(QLatin1String("image/"))) {
            // One encoding is enough - every consumer converts - and a picture
            // is usually offered in six of them, i.e. six full transfers.
            if (tookImage || (havePng && f != QLatin1String("image/png")))
                continue;
        }
        if (taken >= kMaxFormats) {
            m_smokeClipboardNote = QStringLiteral("it offers %1 formats").arg(formats.size());
            return;
        }
        const QByteArray bytes = src->data(f);
        if (bytes.isEmpty())
            continue;
        total += bytes.size();
        if (total > kBudget) {
            m_smokeClipboardNote = QStringLiteral("more than %1 MB on it").arg(kBudget >> 20);
            return;
        }
        copy->setData(f, bytes);
        ++taken;
        if (f.startsWith(QLatin1String("image/")))
            tookImage = true;
    }
    m_smokeClipboard = std::move(copy);
}

QString AppContext::restoreClipboardAfterSmoke()
{
    // A deferred wl-copy mirror scheduled by the run's copyImageToClipboard
    // must not land after this and take the selection back.
    ++m_clipboardSeq;
    if (!m_smokeClipboard)
        return QStringLiteral("not put back (%1) - it now holds the test image, and the run's "
                              "copies stay in the clipboard history")
            .arg(m_smokeClipboardNote.isEmpty() ? QStringLiteral("could not be read")
                                                : m_smokeClipboardNote);
    QMimeData *data = m_smokeClipboard.release();
    const int formats = data->formats().size();
    if (formats == 0) {
        delete data;
        QGuiApplication::clipboard()->clear(QClipboard::Clipboard);
        return QStringLiteral("emptied again - nothing was on it before the run "
                              "(the run's copies stay in the clipboard history)");
    }
    if (auto *bus = QDBusConnection::sessionBus().interface();
        bus && bus->isServiceRegistered(QStringLiteral("org.kde.KWin"))) {
        // The same path copyImageToClipboard uses on Plasma: data-control sets
        // the selection without a focused window, and Klipper's history then
        // ends on the user's own entry instead of on the smoke test's image.
        KSystemClipboard::instance()->setMimeData(data, QClipboard::Clipboard);
        return QStringLiteral("%1 format(s) put back - the run's copies stay in Klipper's history")
            .arg(formats);
    }
    QGuiApplication::clipboard()->setMimeData(data); // ownership passes to Qt
    return QStringLiteral("%1 format(s) put back - the run's copies stay in the clipboard history")
        .arg(formats);
}

void AppContext::smokeNext()
{
    if (m_smokeIdx >= m_smokeSteps.size()) {
        m_smokeRunning = false;
        // Tally the result tokens across the whole run (some lines carry more
        // than one, e.g. "OCR: PASS, QR: SKIP") so the last line answers the
        // only question that matters at a glance: did anything fail?
        const int pass = m_smokeLog.count(QStringLiteral("PASS"));
        const int fail = m_smokeLog.count(QStringLiteral("FAIL"));
        const int skip = m_smokeLog.count(QStringLiteral("SKIP"));
        smokeLog(QStringLiteral("=== smoke test done: %1 PASS, %2 FAIL, %3 SKIP%4 ===")
                     .arg(pass).arg(fail).arg(skip)
                     .arg(fail > 0 ? QStringLiteral(" - FAILURES PRESENT") : QString()));
        m_smokeSteps.clear();
        emit smokeTestChanged();
        return;
    }
    m_smokeSteps[m_smokeIdx++]();
}

bool AppContext::capNotificationHelper() const
{
    // The GNOME-shaped gap only: Wayland, no layer-shell, no KWin, but an X
    // socket exists so mutter can host the XWayland override-redirect card.
    // (UNISIC_NOTIFY_HELPER=1 forces it on any compositor for testing.)
    if (qEnvironmentVariable("UNISIC_NOTIFY_HELPER") == QLatin1String("1")
        && qEnvironmentVariableIsSet("DISPLAY"))
        return true;
    if (m_layerShellAvailable)
        return false;
    // X11 session: the helper is a plain X11 program, so it works on EVERY X11
    // WM - muffin/Cinnamon, metacity, xfwm, KWin's X11 backend. There is no
    // layer-shell on X11, and an in-process fullscreen transparent toplevel is
    // unredirected (renders black) exactly like on mutter, so the
    // override-redirect helper is the only way to get the stylized card here.
    // Checked BEFORE the KWin test on purpose: KWin-on-X11 has no layer-shell
    // either, so it needs the helper just as much as the others.
    if (QGuiApplication::platformName() == QLatin1String("xcb"))
        return qEnvironmentVariableIsSet("DISPLAY");
    if (!QGuiApplication::platformName().startsWith(QLatin1String("wayland")))
        return false;
    auto *bi = QDBusConnection::sessionBus().interface();
    if (bi && bi->isServiceRegistered(QStringLiteral("org.kde.KWin")))
        return false;
    return qEnvironmentVariableIsSet("DISPLAY");
}

bool AppContext::capCustomNotification() const
{
    return m_layerNotifier != nullptr || capNotificationHelper();
}

// Why the styled card is unavailable, for the diagnostics report and the smoke
// log. "no" on its own sends people looking in the wrong place. layer-shell-qt
// is a hard build requirement, so the answer is never the package: it is always
// this session, and on KDE layer-shell is the ONLY route (the XWayland helper is
// deliberately refused while KWin is running), so naming which of the three
// runtime causes hit is the whole point of the string.
QString AppContext::customNotificationReason() const
{
    if (capCustomNotification())
        return QString();
    if (!QGuiApplication::platformName().startsWith(QLatin1String("wayland")))
        return QStringLiteral("no layer-shell on X11 and no X display for the helper");
    if (qEnvironmentVariable("XDG_CURRENT_DESKTOP").contains(QLatin1String("COSMIC"),
                                                             Qt::CaseInsensitive))
        return QStringLiteral("layer-shell disabled on COSMIC (compositor bug)");
    return QStringLiteral("compositor does not offer wlr-layer-shell");
}

bool AppContext::showNotificationHelper(CaptureNotification *n, const QVariantMap &overrides)
{
    if (!n)
        return false;
    QScreen *screen = QGuiApplication::primaryScreen();
    if (!screen)
        return false;
    const QRect lg = screen->geometry();

    // Resolve the UI language exactly as applyLanguage() does, so the card's
    // qsTr strings render in the same language as the rest of the app.
    const QString lang = resolveUiLanguage(m_settings->uiLanguage());

    auto *proc = new QProcess(this);
    proc->setProgram(QCoreApplication::applicationFilePath());
    // The helper hosts the real NotificationPopup.qml; it reads the thumbnail
    // CaptureNotification already wrote to the cache (owned + removed by `n`).
    // Everything that shapes the card travels as ONE blob, read off Settings'
    // metaobject by NotifCard - the same values the layer-shell host reads
    // straight from Settings. Adding a card setting means adding it to
    // NotifCard::settingKeys(); this call site does not change.
    QJsonObject configJson = NotifCard::encodeConfig(m_settings, overrides);
    // The Upload button's right-click picker lists these (names only - the
    // server configs hold credentials and never leave this process).
    configJson.insert(QStringLiteral("destinations"),
                      QJsonArray::fromStringList(n->destinations()));
    const QString config = QString::fromUtf8(QJsonDocument(configJson).toJson(QJsonDocument::Compact));
    proc->setArguments({QStringLiteral("--notification-helper"),
                        screen->name(),
                        QString::number(lg.x()), QString::number(lg.y()),
                        QString::number(lg.width()), QString::number(lg.height()),
                        config,
                        lang,
                        n->kind(),
                        n->uploading() ? QStringLiteral("1") : QStringLiteral("0"),
                        n->url(),
                        n->thumbFilePath(),
                        n->filePath()});

    // stdout is the action protocol on both helpers, so the log takes stderr
    // ONLY - including a helper's crash block, which its own signal handler
    // writes there. One merged file keeps the interleaving readable.
    connect(proc, &QProcess::readyReadStandardError, this, [proc] {
        DiagLog::appendChildOutput(QStringLiteral("notif-helper"),
                                   proc->readAllStandardError());
    });

    // Route the card's action tokens (stdout) onto the real CaptureNotification.
    connect(proc, &QProcess::readyReadStandardOutput, n, [proc, n] {
        const QList<QByteArray> lines = proc->readAllStandardOutput().split('\n');
        for (const QByteArray &raw : lines) {
            const QString tok = QString::fromUtf8(raw).trimmed();
            if (tok.isEmpty())
                continue;
            if (tok == QLatin1String("edit"))              n->edit();
            else if (tok == QLatin1String("trim"))         n->trim();
            else if (tok == QLatin1String("preview"))      n->preview();
            else if (tok == QLatin1String("copy-image"))   n->copyImage();
            else if (tok.startsWith(QLatin1String("copy-as:"))) n->copyAs(tok.mid(8));
            else if (tok == QLatin1String("copy-url"))     n->copyUrl();
            else if (tok == QLatin1String("qr"))           n->showQr();
            else if (tok == QLatin1String("folder"))       n->showInFolder();
            else if (tok == QLatin1String("upload"))       n->upload();
            else if (tok.startsWith(QLatin1String("upload-to:"))) n->uploadTo(tok.mid(10));
            else if (tok == QLatin1String("ocr"))          n->ocr();
            else if (tok == QLatin1String("delete"))       n->deleteCapture();
            // "dismiss": the card is already closing itself; proc-finished cleans up.
        }
    });
    // Push url/upload-state changes back so the card's buttons update live. Bound
    // to `proc` as context: the connection is dropped when the helper is gone, so
    // a late upload-completion never writes to a dead pipe.
    connect(n, &CaptureNotification::stateChanged, proc, [proc, n] {
        if (proc->state() != QProcess::Running)
            return;
        // The error is percent-encoded: a server's message may carry the '|'
        // or the newline this line protocol splits on.
        const QString msg = QStringLiteral("state:%1|%2|%3|%4\n")
                                .arg(n->uploading() ? QStringLiteral("1") : QStringLiteral("0"),
                                     n->url(),
                                     QString::fromLatin1(QUrl::toPercentEncoding(n->uploadError())),
                                     n->filePath());
        proc->write(msg.toUtf8());
    });
    // edit()/delete()/dismiss() on `n` emit this - tell the card to close.
    connect(n, &CaptureNotification::closeRequested, proc, [proc] {
        if (proc->state() == QProcess::Running)
            proc->write("close\n");
    });
    connect(proc, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished), this,
            [this, proc, n](int, QProcess::ExitStatus) {
        m_notifHelpers.removeAll(proc);
        n->deleteLater();
        proc->deleteLater();
    });
    // stdin stays an open pipe so the helper quits (EOF) if THIS process dies.
    proc->start();
    if (!proc->waitForStarted(1500)) {
        proc->deleteLater();
        return false;
    }
    m_notifHelpers.append(proc);
    return true;
}

bool AppContext::capRecordBorder() const
{
    if (m_layerShellAvailable)
        return true; // layer-shell overlay: KWin, wlroots, COSMIC…
    if (!QGuiApplication::platformName().startsWith(QLatin1String("wayland")))
        return true; // X11 session: the override-redirect helper always works
    // KWin can still host the fullscreen-transparent border without layer-shell.
    auto *bi = QDBusConnection::sessionBus().interface();
    if (bi && bi->isServiceRegistered(QStringLiteral("org.kde.KWin")))
        return true;
    // GNOME and friends: the XWayland override-redirect helper only needs an X
    // socket (mutter spawns XWayland on demand when the helper connects).
    return qEnvironmentVariableIsSet("DISPLAY");
}

bool AppContext::capVideoPlayback() const
{
    // The trim editor imports QtMultimedia purely from QML (no C++ link), so the
    // capability is just "is the module's plugin installed in the QML import
    // path" - qt6-qtmultimedia ships the runtime plugin even without its -devel.
    static const bool ok = QFileInfo::exists(
        QLibraryInfo::path(QLibraryInfo::QmlImportsPath)
        + QStringLiteral("/QtMultimedia/qmldir"));
    return ok;
}

// Whether the record frame, and the scroll capture's frame and controls, are
// drawn by the XWayland helper (--record-border-helper) instead of in-process.
bool AppContext::recordBorderViaHelper() const
{
    // GNOME (Wayland, no layer-shell, no KWin): an in-process toplevel would
    // sink below the next window the user raises - mutter has no keep-above
    // for xdg_toplevel. Spawn the XWayland helper instead: mutter stacks
    // override-redirect X11 windows above every application window, and the
    // empty input shape keeps the frame click-through. The region travels as
    // monitor FRACTIONS because XWayland's coordinate space (logical vs
    // physical layout mode) need not match either of ours.
    // UNISIC_RECORD_BORDER=helper forces this path on any compositor (testing).
    const bool wayland = QGuiApplication::platformName().startsWith(QLatin1String("wayland"));
    // Native X11 session: the SAME helper, and for the same reason. An in-process
    // fullscreen transparent toplevel is unredirected by every mutter-family WM
    // (muffin/Cinnamon, metacity, and KWin's X11 backend honours the same
    // bypass-compositor path), so its transparency is never composited and the
    // frame shows up black - or not at all. An override-redirect window is
    // invisible to the WM, so it is never unredirected, never focused and always
    // stacks on top. The helper is a plain X11 program; on an X11 session it runs
    // natively rather than through XWayland.
    // UNISIC_RECORD_BORDER=inprocess forces the QML path back on for testing.
    const bool x11 = QGuiApplication::platformName() == QLatin1String("xcb")
                     && qEnvironmentVariable("UNISIC_RECORD_BORDER")
                            != QLatin1String("inprocess");
    auto *bi = QDBusConnection::sessionBus().interface();
    const bool kwin = bi && bi->isServiceRegistered(QStringLiteral("org.kde.KWin"));
    const bool forceHelper =
        qEnvironmentVariable("UNISIC_RECORD_BORDER") == QLatin1String("helper");
    return forceHelper || x11
        || (wayland && !m_layerShellAvailable && !kwin
            && qEnvironmentVariableIsSet("DISPLAY"));
}

// The helper's command line for a frame around `physRegion` (screen-local
// physical px). Callers append mode arguments after it.
QStringList AppContext::recordBorderHelperArgs(QRect physRegion, QScreen *screen, int countdown,
                                              bool countdownOnly) const
{
    const qreal hdpr = screen->devicePixelRatio() > 0 ? screen->devicePixelRatio() : 1.0;
    const QRect lg = screen->geometry();
    const QSizeF phys(lg.width() * hdpr, lg.height() * hdpr);
    // Overlay colors follow the active theme (incl. custom themes); the
    // fallbacks are the stock tokens. Alpha matters (pill/disc) → HexArgb.
    QColor accent(QStringLiteral("#C8ACD6"));
    QColor badgeBg(0, 0, 0, 200), badgeText(Qt::white), dot(QStringLiteral("#FF4D4D"));
    QColor cdBg(0, 0, 0, 140), cdNumber, frameContrast(0, 0, 0, 140);
    if (QObject *theme = m_engine->singletonInstance<QObject *>(
            QStringLiteral("Unisic.Kit"), QStringLiteral("Theme"))) {
        accent = theme->property("accent").value<QColor>();
        badgeBg = theme->property("recBadgeBg").value<QColor>();
        badgeText = theme->property("recBadgeText").value<QColor>();
        dot = theme->property("recDot").value<QColor>();
        cdBg = theme->property("countdownBg").value<QColor>();
        cdNumber = theme->property("countdownNumber").value<QColor>();
        frameContrast = theme->property("recordFrameContrast").value<QColor>();
    }
    if (!cdNumber.isValid())
        cdNumber = accent;
    const auto frac = [](double v) { return QString::number(v, 'f', 8); };
    return {QStringLiteral("--record-border-helper"),
            screen->name(),
            QString::number(lg.x()), QString::number(lg.y()),
            QString::number(lg.width()), QString::number(lg.height()),
            QString::number(qRound(phys.width())),
            QString::number(qRound(phys.height())),
            frac(physRegion.x() / phys.width()),
            frac(physRegion.y() / phys.height()),
            frac(physRegion.width() / phys.width()),
            frac(physRegion.height() / phys.height()),
            accent.name(QColor::HexRgb),
            QString::number(countdown),
            countdownOnly ? QStringLiteral("1") : QStringLiteral("0"),
            badgeBg.name(QColor::HexArgb),
            badgeText.name(QColor::HexArgb),
            dot.name(QColor::HexArgb),
            cdBg.name(QColor::HexArgb),
            cdNumber.name(QColor::HexArgb),
            frameContrast.name(QColor::HexArgb)};
}

void AppContext::showRecordBorder(QRect physRegion, QScreen *screen, int countdown,
                                  bool countdownOnly, const QSize &countdownRef, bool badgeOnly)
{
    hideRecordBorder(); // retire any stale frame first (also clears the flag)
    if (!m_engine || !screen || physRegion.isEmpty() || !capRecordBorder())
        return; // capRecordBorder(): layer-shell, KWin trick, X11 or XWayland helper
    // The helper is another process, which no stream leaves out.
    if (badgeOnly && recordBorderViaHelper())
        return;
    m_recordBorderCountdownOnly = countdownOnly;
    noteForceBlur();

    if (recordBorderViaHelper()) {
        auto *proc = new QProcess(this);
        proc->setProgram(QCoreApplication::applicationFilePath());
        // Same rule as the notification helper: stdout is the protocol, so
        // only stderr (warnings and its crash block) goes into the log.
        connect(proc, &QProcess::readyReadStandardError, this, [proc] {
            DiagLog::appendChildOutput(QStringLiteral("border-helper"),
                                       proc->readAllStandardError());
        });
        proc->setArguments(recordBorderHelperArgs(physRegion, screen, countdown, countdownOnly));
        // The helper's badge carries clickable stop/pause controls; a click there
        // arrives as a "stop"/"pause" line on the helper's stdout. Dispatch it
        // like the in-process border's buttons (the resulting paused state is
        // pushed back over stdin in togglePauseRecording()).
        connect(proc, &QProcess::readyReadStandardOutput, this, [this, proc] {
            const QByteArray out = proc->readAllStandardOutput();
            const QList<QByteArray> lines = out.split('\n');
            for (const QByteArray &line : lines) {
                const QByteArray cmd = line.trimmed();
                if (cmd == "pause")
                    togglePauseRecording();
                else if (cmd == "stop")
                    stopRecording();
            }
        });
        // stdin stays an open pipe on purpose: if THIS process dies without
        // reaching hideRecordBorder(), the helper sees EOF and quits - no
        // orphaned frame can outlive the recording.
        proc->start();
        m_recordBorderHelper = proc;
        return;
    }

    QQmlComponent component(m_engine, QUrl(QStringLiteral("qrc:/qt/qml/Unisic/qml/RecordBorder.qml")));
    if (component.isError()) {
        reportBrokenWindow(component);
        return;
    }

    // physRegion is screen-local physical pixels; the fullscreen window works in
    // logical pixels, so scale down. Snap OUTWARD (floor origin / ceil far edge)
    // so the frame's inner hole always ⊇ the true region, then pad 1px more on
    // every side. The extra pad matters under fractional scaling: beginEncoding()
    // rescales the crop by streamSize/expected and rounds x and w independently,
    // which can inflate the crop's trailing edge by a pixel and collapse a plain
    // floor/ceil margin to sub-pixel. The 1px slack keeps a full-physical-pixel
    // gap so no frame pixel can ever land inside the ffmpeg crop; it only shifts
    // the (already-outside-the-region) frame one logical pixel further out.
    const qreal dpr = screen->devicePixelRatio() > 0 ? screen->devicePixelRatio() : 1.0;
    const int left   = qFloor(physRegion.x() / dpr);
    const int top    = qFloor(physRegion.y() / dpr);
    const int right  = qCeil((physRegion.x() + physRegion.width()) / dpr);
    const int bottom = qCeil((physRegion.y() + physRegion.height()) / dpr);
    const int rx = left - 1;
    const int ry = top - 1;
    const int rw = (right - left) + 2;
    const int rh = (bottom - top) + 2;

    auto *ctx = new QQmlContext(m_engine->rootContext(), this);
    ctx->setContextProperty(QStringLiteral("regionX"), rx);
    ctx->setContextProperty(QStringLiteral("regionY"), ry);
    ctx->setContextProperty(QStringLiteral("regionW"), rw);
    ctx->setContextProperty(QStringLiteral("regionH"), rh);
    // Masks input to the badge so its stop/pause controls are clickable while the
    // rest of the frame stays click-through. Must exist before create() so QML
    // resolves the context property; its window is bound right after.
    auto *borderCtl = new RecordBorderController(this);
    ctx->setContextProperty(QStringLiteral("recordBorderCtl"), borderCtl);

    QObject *obj = component.create(ctx);
    auto *win = qobject_cast<QQuickWindow *>(obj);
    if (!win) {
        delete obj;
        delete ctx;
        delete borderCtl;
        return;
    }
    ctx->setParent(win);
    borderCtl->setParent(win);
    borderCtl->setWindow(win);
    if (badgeOnly && !borderCtl->hiddenFromCapture()) {
        win->deleteLater(); // takes ctx and borderCtl with it
        return;
    }
    win->setScreen(screen);
    // An in-process frame is invisible to a replay ring on KWin's native
    // stream (KWin hides the requesting process's windows), so the ring paints
    // it into the clip itself. The helper is another process: KWin shows it.
    // badgeOnly: no frame to paint, and the ring films that screen whole.
    if (!countdownOnly && !badgeOnly) {
        if (QObject *theme = m_engine->singletonInstance<QObject *>(
                QStringLiteral("Unisic.Kit"), QStringLiteral("Theme")))
            m_replay->setOwnFrame(physRegion, screen, theme->property("accent").value<QColor>(),
                                  theme->property("recordFrameContrast").value<QColor>());
    }
    // Pre-recording countdown number (0 = none) - RecordBorder.qml shows it
    // centered in the region and hides the REC badge while it ticks.
    win->setProperty("countdown", countdown);
    // countdownOnly: no frame, no badge, number centered on the whole surface.
    win->setProperty("countdownOnly", countdownOnly);
    win->setProperty("badgeOnly", badgeOnly);
    // Recorded-target size (logical px) the countdown disc scales to; 0 = whole
    // surface (position is unknowable on Wayland, so only the SIZE tracks it).
    win->setProperty("countdownRefW", countdownRef.width());
    win->setProperty("countdownRefH", countdownRef.height());
    // A countdown-only overlay has NO clickable controls, so make the whole
    // surface input-transparent - otherwise the full-screen layer surface eats
    // every click for the 3 s it is up (the region frame instead masks input to
    // just its badge, which is why it can't use this). Set before show() so the
    // empty input region is committed with the first frame, not a beat later.
    if (countdownOnly)
        win->setFlag(Qt::WindowTransparentForInput, true);

    if (m_layerShellAvailable) {
        // Fullscreen click-through OVERLAY layer surface - works beyond KWin
        // (wlroots, COSMIC). The QML window is WindowTransparentForInput, so
        // clicks pass through; anchoring all four edges fills the output.
        // setGeometry, NOT resize: layer-shell binds the surface to the wl_output
        // of QWindow::screen() at map time, and Qt re-resolves that screen from
        // the window GEOMETRY (screenForGeometry). A resize-only window still
        // sits at (0,0), which on a multi-monitor layout can overlap the OTHER
        // monitor more - setScreen() gets overridden and the frame maps on the
        // wrong output (region on DP-2 showed its REC frame on HDMI-A-1). The
        // overlay windows never hit this because they setGeometry the same way.
        win->setGeometry(screen->geometry());
        if (auto *ls = LayerShellQt::Window::get(win)) {
            using LW = LayerShellQt::Window;
            ls->setLayer(LW::LayerOverlay);
            ls->setScope(QStringLiteral("dock")); // not our own name: see ScrollCaptureController::createOverlayWindow (#121)
            ls->setExclusiveZone(-1); // cover the whole output, ignore panels
            ls->setKeyboardInteractivity(LW::KeyboardInteractivityNone);
            ls->setAnchors(LW::Anchors(LW::AnchorTop | LW::AnchorBottom
                                       | LW::AnchorLeft | LW::AnchorRight));
            ls->setMargins(QMargins(0, 0, 0, 0));
        }
        win->show();
        m_recordBorderWindow = win;
        return;
    }
    // KWin fullscreen-transparent fallback (compositor offers no layer-shell).
    // showFullScreen pins the surface to the screen origin (see the popup); the
    // window is input-transparent so it never steals focus or clicks.
    win->setGeometry(screen->geometry());
    win->create();
    win->showFullScreen();
    m_recordBorderWindow = win;
}

void AppContext::hideRecordBorder()
{
    m_pendingRecordRegion = QRect();
    m_recordBorderCountdownOnly = false;
    m_replay->setOwnFrame({}, nullptr, {}, {});
    if (m_recordBorderHelper) {
        QProcess *p = m_recordBorderHelper;
        m_recordBorderHelper = nullptr;
        connect(p, &QProcess::finished, p, &QObject::deleteLater);
        // Clean shutdown is the stdin EOF (the helper's only lifeline); the
        // delayed kill only reaps a wedged helper without blocking the GUI.
        p->closeWriteChannel();
        if (p->state() == QProcess::NotRunning)
            p->deleteLater();
        else
            QTimer::singleShot(1000, p, [p] {
                if (p->state() != QProcess::NotRunning)
                    p->kill();
            });
    }
    if (m_recordBorderWindow) {
        m_recordBorderWindow->close();
        m_recordBorderWindow->deleteLater();
        m_recordBorderWindow = nullptr;
    }
}

void AppContext::onRecordingFinished(const QString &path, const QString &origin)
{
    emit recordingChanged();
    if (path.isEmpty())
        return; // stopping the rolling replay ring creates no output by itself
    const QString kind = path.endsWith(QLatin1String(".gif")) ? QStringLiteral("gif")
                                                              : QStringLiteral("video");
    if (kind == QLatin1String("video")) {
        // QImage has no mp4/webm plugin - extract a poster frame via ffmpeg,
        // else every video gets a blank thumbnail in history and the popup.
        const QString posterPath = path + QStringLiteral(".poster.png");
        auto *proc = new QProcess(this);
        proc->setProperty("recordingPath", path); // not in History yet: the watched folder waits
        const auto completed = std::make_shared<bool>(false);
        connect(proc, &QProcess::finished, this,
                [this, proc, path, kind, posterPath, completed, origin](int, QProcess::ExitStatus) {
            if (*completed)
                return;
            *completed = true;
            proc->deleteLater();
            QImage thumb(posterPath);
            QFile::remove(posterPath);
            finishRecordingEntry(path, thumb, kind, origin);
        });
        connect(proc, &QProcess::errorOccurred, this,
                [this, proc, path, kind, posterPath, completed, origin](QProcess::ProcessError e) {
            if (e != QProcess::FailedToStart || *completed)
                return;
            *completed = true;
            proc->deleteLater();
            QFile::remove(posterPath);
            finishRecordingEntry(path, QImage(), kind, origin);
        });
        // Extract the poster already downscaled to thumbnail size: the only
        // consumer is a history/popup thumbnail (≤480 px), so a full-res 4K PNG
        // would just cost a ~30 MB GUI-thread decode and a second re-scale in
        // makeThumb. 960 px stays comfortably above every thumbnail target.
        proc->start(QStringLiteral("ffmpeg"),
                    {QStringLiteral("-y"), QStringLiteral("-nostats"),
                     QStringLiteral("-loglevel"), QStringLiteral("error"),
                     QStringLiteral("-i"), path,
                     QStringLiteral("-frames:v"), QStringLiteral("1"),
                     QStringLiteral("-vf"), QStringLiteral("scale='min(960,iw)':-2"),
                     posterPath});
        // Poster extraction should take a fraction of a second. Do not leave a
        // stuck ffmpeg process and its QProcess alive forever if a malformed
        // media file or a broken decoder blocks here.
        QTimer::singleShot(30000, proc, [proc] {
            if (proc->state() != QProcess::NotRunning) {
                qWarning() << "Timed out extracting video poster frame";
                proc->kill();
            }
        });
        return;
    }
    // First GIF frame, scaled DURING decode (Qt's gif handler honors
    // setScaledSize) - a full 8 MP LZW decode of a fullscreen GIF on the GUI
    // thread just to make a thumbnail is wasted work.
    QImageReader reader(path);
    const QSize orig = reader.size();
    if (orig.isValid() && (orig.width() > 960 || orig.height() > 960))
        reader.setScaledSize(orig.scaled(960, 960, Qt::KeepAspectRatio));
    QImage thumb = reader.read();
    if (thumb.isNull())
        thumb = QImage(path); // fall back to a full decode if the scaled read failed
    finishRecordingEntry(path, thumb, kind, origin);
}

void AppContext::finishRecordingEntry(const QString &path, const QImage &thumb, const QString &kind,
                                      const QString &origin)
{
    // Audible cue that the (possibly long) encode is done and the file exists -
    // the screenshot pipeline plays its own cue in finishCapture.
    playRecordingSound();

    const quint64 historyId = m_history->addEntry(path, thumb, kind, {}, {}, origin);
    showToast(tr("Saved %1").arg(path));
    if (m_settings->copyToClipboard())
        copyFileToClipboard(path);
    runExternalAction(thumb, path);
    if (origin == QLatin1String("replay")) {
        showClipIndicator(tr("Clip saved"), QFileInfo(path).fileName(), QStringLiteral("ok"), 3500);
        if (m_settings->clipOpenReplay())
            openTrimRecording(path);
    } else if (origin == QLatin1String("session")) {
        showClipIndicator(tr("Session saved"), QFileInfo(path).fileName(), QStringLiteral("ok"), 3500);
    }

    // Inhibition is sampled NOW, not at recording start: a recording can run
    // for minutes, and muteOnFullscreen must reflect what is on screen when
    // the card would appear (e.g. the recorded app went fullscreen mid-run).
    auto *notif = showCaptureNotification(thumb, path, kind, nowInhibited());
    QPointer<CaptureNotification> np(notif);

    // A kept session is up to an hour of everything on screen: it is only
    // ever sent by hand from History, never by the general upload switch.
    if ((m_settings->uploadAfterCapture() && origin != QLatin1String("session"))
        || (origin == QLatin1String("replay") && m_settings->clipUpload())) {
        if (np) np->setUploading(true);
        // A clip opened in the trim editor stays: the editor reads and exports from it.
        const bool editing = origin == QLatin1String("replay") && m_settings->clipOpenReplay();
        const quint64 job = m_uploads->uploadFile(path, [this, path, historyId, np, editing](const QString &url, const QString &del,
                                                                        const QString &err) {
            if (err.isEmpty()) {
                m_history->setUrl(path, url, del);
                afterUploadActions(url);
                if (np) np->setUrl(url);
                if (!editing)
                    trashAfterUpload(path, historyId, np);
            } else {
                showToast(tr("Upload failed: %1").arg(err), true);
                if (np) np->setUploadFailed(err);
            }
        });
        if (np && np->uploading())
            np->setUploadJob(job);
    }

    scheduleMemoryTrim();
    warnForceBlur();
}

void AppContext::noteForceBlur()
{
    if (m_forceBlurWarned || m_forceBlurChecked)
        return; // the verdict does a blocking D-Bus call: once per session
    m_forceBlurChecked = true;
    m_forceBlurWarning = KWinForceBlur::blursThisApp(m_layerShellAvailable);
    if (!m_forceBlurWarning.isEmpty())
        qWarning().noquote() << "Capture overlay is force-blurred:" << m_forceBlurWarning;
}

void AppContext::warnForceBlur()
{
    if (m_forceBlurWarning.isEmpty())
        return;
    m_forceBlurWarning.clear();
    m_forceBlurWarned = true;
    showToast(tr("Better Blur blurs the screen under Unisic's capture frame, so this capture came out blurred. "
                 "Exclude Unisic in Better Blur's window list (System Settings \u203A Desktop Effects) or turn the effect off."),
              true);
}

// ----------------------------------------------------------- after-capture

// Every enabled action runs immediately and independently the moment the
// capture lands - the editor no longer swallows the pipeline.
void AppContext::finishCapture(const QImage &img, bool inhibited, bool forceCopy)
{
    if (img.isNull()) {
        // Same reason as the cancel path in clearCliCapture(): a `--output` run
        // (file or stdout) has to hear it failed, and the one-shot state must not
        // leak into the next ordinary capture. The message is non-empty because
        // clearCliCapture() answers a stdout client only when it has one.
        m_nextCaptureTask = {};
        clearCliCapture(tr("Capture canceled"));
        return;
    }

    const CaptureTask task = m_nextCaptureTask;
    const QString uploadDestination = m_nextCaptureDestination;
    m_nextCaptureTask = {};
    m_nextCaptureDestination.clear();
    const QString cliOutputPath = m_nextCaptureOutputPath;
    const QString cliFormat = m_nextCaptureOutputFormat;
    const bool cliStdout = m_nextCaptureToStdout;
    const bool cliMode = cliStdout || !cliOutputPath.isEmpty();
    m_nextCaptureOutputPath.clear();
    m_nextCaptureOutputFormat.clear();
    m_nextCaptureToStdout = false;
    const bool saveEnabled = !cliOutputPath.isEmpty()
                             || (task.active ? task.save : m_settings->autoSave());
    const bool copyEnabled = task.active ? task.copy : m_settings->copyToClipboard();
    const bool editEnabled = task.active ? task.edit : m_settings->openEditor();
    const bool uploadEnabled = task.active ? task.upload : m_settings->uploadAfterCapture();

    // Watermark once before the normal independent fan-out. When disabled this
    // remains an implicitly shared QImage (no extra full-frame allocation);
    // when enabled the helper makes one writable output frame, rather than a
    // save/copy/upload-specific copy for each branch.
    const QImage output = stampWatermark(img);

    // Audible cue: a fullscreen capture is otherwise invisible (no overlay
    // flash), so play the shutter/selected sound the moment it lands.
    if (!cliMode)
        playCaptureSound();

    // One name per capture: save and upload must agree (a second-boundary or
    // %rand% template would otherwise produce two different names).
    const QString fileName = makeFileName();
    QString path;
    QString cliError;
    if (saveEnabled) {
        if (!cliOutputPath.isEmpty()) {
            // --output names one file: replace it, never dedupe to name-1.png or
            // auto-convert it, or the script that asked reads the previous run's
            // file. A path without an image suffix takes --format's.
            QString target = cliOutputPath;
            const QString suffix = QFileInfo(target).suffix().toLower();
            if (suffix != QLatin1String("png") && suffix != QLatin1String("jpg")
                && suffix != QLatin1String("jpeg") && suffix != QLatin1String("webp")
                && suffix != QLatin1String("gif"))
                target += QLatin1Char('.') + cliFormat;
            path = saveImageExact(output, target, false);
            // A JPEG that had to become a PNG for its alpha went to another name.
            if (path != target)
                cliError = tr("Could not save to %1").arg(target);
            if (path.isEmpty())
                showToast(cliError, true);
        } else if (m_settings->askWhereToSave()) {
            // Prompt for a destination per capture instead of writing straight
            // into the save folder. A cancelled dialog skips the save silently
            // (no error toast) - the capture still lives in memory/history.
            QString startDir = m_settings->saveDirectory();
            if (m_settings->dateSubfolders())
                startDir += QLatin1Char('/')
                          + QDateTime::currentDateTime().toString(QStringLiteral("yyyy-MM"));
            QDir().mkpath(startDir);
            const QString chosen = QFileDialog::getSaveFileName(
                nullptr, tr("Save capture"),
                startDir + QLatin1Char('/') + fileName,
                tr("Images (*.png *.jpg *.jpeg *.webp)"));
            if (!chosen.isEmpty()) {
                path = saveImageExact(output, chosen);
                if (path.isEmpty())
                    showToast(tr("Could not save to %1").arg(chosen), true);
            }
        } else {
            path = saveImageAuto(output, fileName);
            // A failed save must be LOUD: the rest of the pipeline continues (the
            // capture still exists in memory/history), but silently pretending it
            // was persisted loses data on unplugged/read-only/full save targets.
            if (path.isEmpty())
                showToast(tr("Could not save to %1. Check the save folder in Settings")
                              .arg(m_settings->saveDirectory()), true);
        }
    }
    if (copyEnabled || forceCopy)
        copyImageToClipboard(output);

    // Independent after-capture action. A saved file is passed directly;
    // otherwise runExternalAction creates one bounded, short-lived scratch PNG.
    if (!cliMode)
        runExternalAction(output, path);

    const bool uploading = uploadEnabled;
    // Register the history entry up front - even when uploading an unsaved
    // capture. The notification card then holds a real entry id, so a manual
    // Save / Show-in-folder from the card while the upload is still in flight
    // links the file to THIS entry instead of stranding it (setFilePathById(0)
    // silently missed). The thumbnail is generated now from `output`, so the
    // full image no longer stays pinned across the whole network transfer.
    // Counted before the history entry: the Statistics row re-reads the file
    // when the history model grows, so the count must already be on disk.
    if (!cliMode)
        CaptureStats::record(CaptureStats::filePath(), QDate::currentDate());
    quint64 historyId = cliMode ? 0
                                : m_history->addEntry(path, output, QStringLiteral("image"));

    auto *notif = cliMode ? nullptr
                          : showCaptureNotification(output, path, QStringLiteral("image"), inhibited);
    QPointer<CaptureNotification> np(notif);
    if (notif)
        notif->setHistoryId(historyId); // Save/upload address exactly this entry

    if (uploading) {
        if (np) np->setUploading(true);
        // Encode off-thread (100+ ms at 4K), start the upload in the GUI-thread
        // continuation. The full image is released once encoding finishes - the
        // history entry created above already carries its thumbnail, so nothing
        // needs the pixels for the duration of the transfer.
        // The uploaded copy may be a different format than the saved one, and
        // then it needs its own name: `fileName` is the SAVE name, extension
        // included. Same bytes-and-name rule as uploadImage.
        const QString upFmt = uploadImageFormat();
        encodeImageAsync(output, [this, path, np, historyId, fileName, upFmt,
                                  uploadDestination](const QByteArray &data, const QString &mime) {
            // Named from the mime the encoder answered with, not from upFmt:
            // the format asked for is not always the one that came back.
            const QString upName =
                upFmt.isEmpty() ? fileName
                                : FilenameTemplate::withExtension(
                                      fileName, FilenameTemplate::extensionForMime(mime));
            // The per-hotkey destination goes first, then the failure chain.
            const quint64 job = m_uploads->uploadData(data, upName, mime,
                [this, path, historyId, np](const QString &url, const QString &del, const QString &err) {
                    if (!err.isEmpty()) {
                        // The capture already lives in history (added before the
                        // upload) - a failure just leaves it there without a URL.
                        showToast(tr("Upload failed: %1").arg(err), true);
                        if (np) np->setUploadFailed(err);
                        return;
                    }
                    // Attach the URL to the pre-created entry by id; fall back to a
                    // fresh entry only if it was evicted during a long transfer.
                    if (!m_history->setUrlById(historyId, url, del))
                        m_history->addEntry(path, {}, QStringLiteral("image"), url, del);
                    afterUploadActions(url);
                    if (np) np->setUrl(url);
                    trashAfterUpload(path, historyId, np);
                }, uploadDestination);
            if (np && np->uploading())
                np->setUploadJob(job);
        }, upFmt);
    } else if (!path.isEmpty() && !cliMode) {
        showToast(tr("Saved %1").arg(path));
    }

    if (editEnabled)
        openEditor(output, {}, historyId);

    // Keep the newest screenshot for the "Copy last capture" hotkey - encoded
    // off-thread so the retained buffer is megabytes, not a pinned 4K QImage.
    if (cliStdout) {
        encodeImageAsync(output, [this](const QByteArray &data, const QString &) {
            emit cliCaptureReady(data, data.isEmpty() ? tr("Could not encode the capture")
                                                       : QString());
        }, cliFormat);
    } else if (!cliMode) {
        encodeImageAsync(output, [this](const QByteArray &data, const QString &) {
            m_lastCaptureData = data;
        });
    }

    // Advance the %i% counter once per capture (only when the template uses it),
    // so the next filename gets the next number.
    if (!cliMode && m_settings->filenameTemplate().contains(QLatin1String("%i%")))
        m_settings->setFilenameCounter(m_settings->filenameCounter() + 1);

    // `--output PATH` is one-shot: the file was written synchronously above and
    // setNextCaptureOutput() switched off clipboard, history, editor and upload,
    // so there is nothing left to wait for. The stdout variant has its own exit,
    // once the encoded bytes are on the pipe.
    if (cliMode && !cliStdout)
        emit cliCaptureFinished(cliError.isEmpty(), cliError);

    scheduleMemoryTrim();
}

void AppContext::copyLastCapture()
{
    const QImage img = QImage::fromData(m_lastCaptureData);
    if (img.isNull()) {
        showToast(tr("No capture to copy yet"), true);
        return;
    }
    copyImageToClipboard(img);
    showToast(tr("Copied to clipboard"));
}

QString AppContext::trashAfterUpload(const QString &path, quint64 historyId, CaptureNotification *card)
{
    // An after-capture program got this path and may still be reading it.
    if (!m_settings->afterUploadTrashFile() || path.isEmpty()
        || (m_settings->externalActionEnabled() && !m_settings->externalActionCommand().trimmed().isEmpty())
        || m_actionPaths.contains(path)) // switched off since, but its action still runs
        return {};
    // The trash, never a hard delete: the link may expire or die, and then the
    // trash is the only copy left.
    QString inTrash;
    if (!QFile::moveToTrash(path, &inTrash)) {
        showToast(tr("Uploaded, but %1 could not be moved to the trash").arg(path), true);
        return {};
    }
    // Before the event loop runs again, or the directory watcher prunes the
    // entry, link and all, for its missing file.
    m_history->setFilePathById(historyId, {});
    if (card)
        card->forgetFile();
    return inTrash;
}

void AppContext::afterUploadActions(const QString &url)
{
    // Read now: both are only set while the chain's callback runs (this one).
    const QString fellBackFrom = m_uploads->fallbackFrom();
    const QString fellBackTo = m_uploads->fallbackTo();
    const QString fellBackWhy = m_uploads->fallbackReason();
    // An FTP/SFTP destination with no public URL base succeeds with no link at
    // all: copying "" would wipe the clipboard and the toast would claim a link.
    if (url.isEmpty()) {
        if (fellBackFrom.isEmpty())
            showToast(tr("Uploaded"));
        else
            showToast(tr("%1 failed, uploaded to %2. %3").arg(fellBackFrom, fellBackTo, fellBackWhy), true);
        return;
    }
    const auto finish = [this, fellBackFrom, fellBackTo, fellBackWhy](const QString &finalUrl) {
        if (m_settings->afterUploadCopyLink()) {
            copyText(finalUrl);
            // Important when a fallback took over: the link lives on another
            // host than the one picked, with its own retention.
            if (fellBackFrom.isEmpty())
                showToast(tr("Uploaded, link copied"));
            else
                showToast(tr("%1 failed, uploaded to %2, link copied. %3").arg(fellBackFrom, fellBackTo, fellBackWhy), true);
        } else if (fellBackFrom.isEmpty()) {
            showToast(tr("Uploaded: %1").arg(finalUrl));
        } else {
            showToast(tr("%1 failed, uploaded to %2: %3. %4").arg(fellBackFrom, fellBackTo, finalUrl, fellBackWhy), true);
        }
        if (!m_settings->afterUploadOpenInBrowser())
            return;
        // The URL is extracted from the upload server's response (attacker-
        // controllable on a compromised/hostile destination). Only auto-open
        // web links - never file://, smb://, or a custom scheme wired to a
        // local handler.
        const QUrl u(finalUrl);
        const QString scheme = u.scheme().toLower();
        if (scheme == QLatin1String("http") || scheme == QLatin1String("https"))
            QDesktopServices::openUrl(u);
    };

    const QString scheme = QUrl(url).scheme().toLower();
    if (!m_settings->afterUploadShortenUrl()
        || (scheme != QLatin1String("http") && scheme != QLatin1String("https"))) {
        finish(url);
        return;
    }
    // A failed shortening costs only the short form: the full link goes on as
    // if shortening were off, and one toast says both.
    const QString service = m_settings->linkShortener();
    m_uploads->shortenUrl(service, url, [this, url, service, finish](const QString &shortUrl, const QString &error) {
        finish(shortUrl.isEmpty() ? url : shortUrl);
        if (shortUrl.isEmpty())
            showToast(tr("Uploaded, but %1 could not shorten the link (%2). The full link is used.")
                          .arg(UploadManager::shortenerName(service), error), true);
    });
}

// The one place the watermark settings are read. The Settings preview renders
// through here too, so a preview that shows a mark the capture would not get
// (or the reverse) is not expressible.
QImage AppContext::stampWatermark(const QImage &source) const
{
    if (!m_settings->watermarkEnabled())
        return source;
    const int opacity = m_settings->watermarkOpacity();
    const QString position = m_settings->watermarkPosition();
    const QString pattern = m_settings->watermarkPattern();
    const int scale = m_settings->watermarkScale();
    // A logo type with no file loaded falls back to the text stamp rather than
    // to nothing: "watermark on" must never silently mean "watermark off".
    if (m_settings->watermarkType() == QLatin1String("image") && !m_watermarkImage.isNull())
        return UnisicImageEffects::watermarkImage(source, m_watermarkImage, opacity,
                                                  position, pattern, scale);
    return UnisicImageEffects::watermarkText(source, m_settings->watermarkText(), opacity,
                                             position, pattern, scale);
}

QString AppContext::watermarkPreviewSource() const
{
    return QStringLiteral("image://watermark/%1").arg(m_watermarkPreviewRev);
}

QString AppContext::replayWatermarkPreviewSource() const
{
    return QStringLiteral("image://watermark/replay/%1").arg(m_replayWatermarkPreviewRev);
}

QString AppContext::replayPreviewGame() const
{
    const QString now = currentGame();
    if (!now.isEmpty())
        return now;
    const QStringList recent = m_settings->recentGames();
    const QString last = recent.isEmpty() ? QString() : recent.first().section(QLatin1Char('\t'), 1, 1);
    // A name the user would recognise as a game; never written anywhere.
    return last.isEmpty() ? QStringLiteral("Counter-Strike 2") : last;
}

QString AppContext::pickWatermarkImage(bool replay)
{
    const QString current = replay ? m_settings->replayWatermarkImagePath()
                                   : m_settings->watermarkImagePath();
    const QString start = current.isEmpty()
                              ? QStandardPaths::writableLocation(QStandardPaths::PicturesLocation)
                              : QFileInfo(current).absolutePath();
    const QString path = QFileDialog::getOpenFileName(
        nullptr, tr("Choose watermark image"), start.isEmpty() ? QDir::homePath() : start,
        tr("Images (*.png *.svg *.svgz *.jpg *.jpeg *.webp)"));
    if (path.isEmpty())
        return {};

    QImageReader reader(path);
    reader.setAutoTransform(true);
    const QSize sourceSize = reader.size();
    if (!sourceSize.isValid() || sourceSize.width() > 16384 || sourceSize.height() > 16384) {
        showToast(tr("The watermark image is invalid or too large"), true);
        return {};
    }
    reader.setScaledSize(sourceSize.scaled(QSize(1024, 1024), Qt::KeepAspectRatio));
    if (reader.read().isNull()) {
        showToast(tr("Could not load the watermark image"), true);
        return {};
    }
    if (replay)
        m_settings->setReplayWatermarkImagePath(path);
    else
        m_settings->setWatermarkImagePath(path);
    return path;
}

void AppContext::refreshWatermarkImage()
{
    m_watermarkImage = UnisicImageEffects::loadWatermark(m_settings->watermarkImagePath());
}

QString AppContext::editableKindFor(const QString &path)
{
    static const QStringList imageExt = {QStringLiteral("png"), QStringLiteral("jpg"),
                                         QStringLiteral("jpeg"), QStringLiteral("webp"),
                                         QStringLiteral("bmp"), QStringLiteral("tif"),
                                         QStringLiteral("tiff"), QStringLiteral("avif")};
    static const QStringList videoExt = {QStringLiteral("mp4"), QStringLiteral("webm"),
                                         QStringLiteral("gif"), QStringLiteral("mkv"),
                                         QStringLiteral("mov")};
    const QString ext = QFileInfo(path).suffix().toLower();
    if (imageExt.contains(ext))
        return QStringLiteral("image");
    // A .gif is two different things wearing one extension, and since captures
    // can be saved as GIF the still one is no longer hypothetical: it belongs
    // in the image editor, the recorded one in the trim window. Only the frame
    // count can tell them apart. imageCount() reads the header, not the frames
    // (measured at 0 ms for both a 4K still and a 20-frame animation), and
    // returns -1 for a file that is not there - which keeps the old answer.
    if (ext == QLatin1String("gif"))
        return QImageReader(path).imageCount() == 1 ? QStringLiteral("image")
                                                    : QStringLiteral("video");
    if (videoExt.contains(ext))
        return QStringLiteral("video");
    return {};
}

void AppContext::openFileForEditing(const QString &kind)
{
    // One dialog for both kinds: picking by extension beats making the user
    // choose "image or video?" before they have chosen the file. An image opens
    // in the very editor a screenshot opens; a recording in the trim window the
    // history's Trim button opens.
    const QString start = m_settings->saveDirectory().isEmpty()
                              ? QStandardPaths::writableLocation(QStandardPaths::PicturesLocation)
                              : m_settings->saveDirectory();
    const QString images = tr("Images (*.png *.jpg *.jpeg *.webp *.bmp *.tif *.tiff *.avif)");
    const QString videos = tr("Recordings (*.mp4 *.webm *.gif *.mkv *.mov)");
    const QString both = tr("Images and recordings (*.png *.jpg *.jpeg *.webp *.bmp *.tif *.tiff "
                            "*.avif *.mp4 *.webm *.gif *.mkv *.mov)");
    const QString anyFile = tr("All files (*)");
    QString filter;
    QString title;
    if (kind == QLatin1String("image")) {
        filter = images + QStringLiteral(";;") + videos + QStringLiteral(";;") + anyFile;
        title = tr("Open an image to edit");
    } else if (kind == QLatin1String("video")) {
        filter = videos + QStringLiteral(";;") + images + QStringLiteral(";;") + anyFile;
        title = tr("Open a recording to trim");
    } else {
        filter = both + QStringLiteral(";;") + images + QStringLiteral(";;") + videos
                 + QStringLiteral(";;") + anyFile;
        title = tr("Open image or recording");
    }
    const QString path = QFileDialog::getOpenFileName(
        nullptr, title, start.isEmpty() ? QDir::homePath() : start, filter);
    if (path.isEmpty())
        return; // cancelled

    openPath(path);
}

void AppContext::openPath(const QString &path)
{
    if (path.isEmpty())
        return;
    const QFileInfo info(path);
    if (!info.exists()) {
        showToast(tr("Can't find %1").arg(info.fileName()), true);
        return;
    }
    // A folder reaches here from a drop or a paste (never from the file
    // dialog). Answering "cannot edit this file type" would be a non-answer:
    // a folder is not a type, it is the wrong THING.
    if (info.isDir()) {
        showToast(tr("Unisic opens files, not folders"), true);
        return;
    }
    // What the file IS decides, not what the dialog was filtered to (nor what
    // the drag source claimed).
    const QString actual = editableKindFor(path);
    if (actual == QLatin1String("video"))
        openTrimRecording(path);
    else if (actual == QLatin1String("image"))
        editFromHistory(path);
    else
        showToast(tr("Unisic cannot edit this file type"), true);
}

void AppContext::openDroppedUrls(const QVariantList &urls)
{
    QStringList localFiles;
    bool sawRemote = false;
    for (const QVariant &v : urls) {
        const QUrl url = v.toUrl();
        if (url.isEmpty())
            continue;
        if (url.isLocalFile())
            localFiles << url.toLocalFile();
        else
            sawRemote = true;
    }
    if (localFiles.isEmpty()) {
        // A browser image drag offers an http url. Downloading it silently
        // would be a surprise (and a network call nobody asked for), so say no.
        showToast(sawRemote ? tr("Unisic can only open files from this computer")
                            : tr("Nothing to open in that drop"),
                  true);
        return;
    }
    // The first file Unisic can open wins; the count of the rest decides what
    // the note below is allowed to say.
    QString chosen;
    int openable = 0;
    for (const QString &p : std::as_const(localFiles)) {
        if (editableKindFor(p).isEmpty())
            continue;
        ++openable;
        if (chosen.isEmpty())
            chosen = p;
    }
    if (chosen.isEmpty()) {
        // Dragging a folder out of a file manager is the common miss (it has no
        // extension, so the loop above never picks it) and deserves a straight
        // answer instead of "cannot edit this file type".
        bool folder = false;
        for (const QString &p : std::as_const(localFiles))
            if (QFileInfo(p).isDir()) { folder = true; break; }
        showToast(folder ? tr("Unisic opens files, not folders")
                         : tr("Unisic cannot edit this file type"), true);
        return;
    }
    // The note below claims the drop worked, so it must not run ahead of the
    // one thing that can still refuse it: a stale drag whose file is gone gets
    // "Can't find ..." from openPath, and two toasts contradicting each other
    // are worse than one.
    //
    // Plain, NOT important: the drop did what it was asked to and the sentence
    // only says where the rest of the batch went. `important` is reserved for
    // failures (it overrides the user's "don't show notifications" choice), and
    // a note that reads as an error next to an editor that just opened
    // correctly is worse than no note.
    if (localFiles.size() > 1 && QFileInfo::exists(chosen)) {
        // Two different situations, and telling them apart matters: "drop them
        // one at a time" is only true advice when there really is another file
        // that WOULD open. Drop a PNG next to a .txt and the batch is already
        // finished - sending the user back for the .txt would send them after
        // something that can never open.
        showToast(openable > 1
                      ? tr("Opened %1. Drop one file at a time to open the others.")
                            .arg(QFileInfo(chosen).fileName())
                      : tr("Opened %1. Nothing else in that drop is a file Unisic can open.")
                            .arg(QFileInfo(chosen).fileName()));
    }
    openPath(chosen);
}

bool AppContext::openImageData(const QByteArray &data)
{
    if (data.isEmpty())
        return false;
    QImage img;
    if (!img.loadFromData(data))
        return false;
    // The bytes came from somewhere else's scene graph: force DPR 1 so the
    // editor treats them as plain image pixels (AnnotationCanvas' rule).
    img.setDevicePixelRatio(1.0);
    openEditor(img);
    return true;
}

void AppContext::pasteFromClipboard()
{
    // Reading needs no KDE branch: the KSystemClipboard/wl-copy machinery in
    // copyImageToClipboard is about OFFERING data, not taking it.
    pasteMimeData(QGuiApplication::clipboard()->mimeData());
}

void AppContext::pasteMimeData(const QMimeData *mime)
{
    if (!mime) {
        showToast(tr("The clipboard is empty"), true);
        return;
    }
    if (mime->hasImage()) {
        QImage img = qvariant_cast<QImage>(mime->imageData());
        if (!img.isNull()) {
            img.setDevicePixelRatio(1.0);
            // No overwrite path on purpose: a pasted image has no file of its
            // own, so Ctrl+S must save a NEW capture instead of writing over
            // whatever file the pixels originally came from.
            openEditor(img);
            return;
        }
    }
    // Same selection rule as a dropped payload (openDroppedUrls): the first
    // file Unisic can actually open wins, so a copied .txt lying next to the
    // PNG does not hijack the paste. If nothing in it is openable, the first
    // local file still goes to openPath, which says why it cannot be opened.
    const QList<QUrl> urls = mime->urls();
    QString firstLocal;
    for (const QUrl &url : urls) {
        if (!url.isLocalFile())
            continue;
        const QString p = url.toLocalFile();
        if (firstLocal.isEmpty())
            firstLocal = p;
        if (!editableKindFor(p).isEmpty()) {
            openPath(p);
            return;
        }
    }
    if (!firstLocal.isEmpty()) {
        openPath(firstLocal);
        return;
    }
    showToast(tr("The clipboard holds no image to paste"), true);
}

void AppContext::openTrimRecording(const QString &path)
{
    if (!QFileInfo::exists(path)) {
        showToast(tr("Recording file not found"), true);
        return;
    }
    const QString ffprobe = QStandardPaths::findExecutable(QStringLiteral("ffprobe"));
    if (ffprobe.isEmpty()) {
        showToast(tr("Trimming requires ffprobe from the ffmpeg package"), true);
        return;
    }
    auto *probe = new QProcess(this);
    const auto completed = std::make_shared<bool>(false);
    connect(probe, &QProcess::finished, this,
            [this, probe, path, completed](int code, QProcess::ExitStatus status) {
        if (*completed)
            return;
        *completed = true;
        const QByteArray output = probe->readAllStandardOutput();
        probe->deleteLater();
        // Keyed "name=value" lines (default writer, nk left on): the probe asks
        // for the duration AND the frame rate, and line order across sections
        // is not a contract worth leaning on.
        qreal duration = -1;
        qreal frameDur = 0;
        QSize size;
        const QList<QByteArray> lines = output.split('\n');
        for (const QByteArray &line : lines) {
            const int eq = line.indexOf('=');
            if (eq <= 0)
                continue;
            const QByteArray key = line.left(eq).trimmed();
            const QByteArray value = line.mid(eq + 1).trimmed();
            if (key == "duration") {
                bool ok = false;
                const qreal d = value.toDouble(&ok);
                if (ok)
                    duration = d;
            } else if (key == "width") {
                size.setWidth(value.toInt());
            } else if (key == "height") {
                size.setHeight(value.toInt());
            } else if (key == "avg_frame_rate") {
                // "30/1", "30000/1001"; "0/0" for unknown → stays 0.
                const int slash = value.indexOf('/');
                bool okNum = false, okDen = false;
                const qreal num = value.left(slash).toDouble(&okNum);
                const qreal den = value.mid(slash + 1).toDouble(&okDen);
                if (slash > 0 && okNum && okDen && num > 0 && den > 0)
                    frameDur = den / num;
            }
        }
        if (code != 0 || status != QProcess::NormalExit || duration <= 0) {
            showToast(tr("Could not read the recording duration"), true);
            return;
        }
        showTrimWindow(path, duration, frameDur, size);
    });
    connect(probe, &QProcess::errorOccurred, this,
            [this, probe, completed](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart || *completed)
            return;
        *completed = true;
        probe->deleteLater();
        showToast(tr("Trimming requires ffprobe from the ffmpeg package"), true);
    });
    probe->start(ffprobe, {QStringLiteral("-v"), QStringLiteral("error"),
                           QStringLiteral("-select_streams"), QStringLiteral("v:0"),
                           QStringLiteral("-show_entries"),
                           QStringLiteral("stream=avg_frame_rate,width,height:format=duration"),
                           QStringLiteral("-of"), QStringLiteral("default=nw=1"), path});
}

void AppContext::showTrimWindow(const QString &path, qreal duration, qreal frameDuration,
                                QSize videoSize)
{
    if (!m_engine)
        return;
    QQmlComponent component(m_engine, QUrl(QStringLiteral("qrc:/qt/qml/Unisic/qml/TrimWindow.qml")));
    if (component.isError()) {
        reportBrokenWindow(component);
        return;
    }
    auto *ctx = new QQmlContext(m_engine->rootContext(), this);
    auto *trim = new TrimController(path, duration, frameDuration, videoSize);
    ctx->setContextProperty(QStringLiteral("trimSourcePath"), path);
    ctx->setContextProperty(QStringLiteral("trimDuration"), duration);
    ctx->setContextProperty(QStringLiteral("trimController"), trim);
    QObject *object = component.create(ctx);
    if (auto *window = qobject_cast<QQuickWindow *>(object)) {
        ctx->setParent(window);
        trim->setParent(window);   // strip file dies with the window
        connect(window, &QQuickWindow::visibleChanged, window, [window](bool visible) {
            if (!visible) window->deleteLater();
        });
        if (m_smokeRunning)
            m_smokeWindows.append(window);
        window->show();
        window->requestActivate();
    } else {
        delete object;
        delete trim;
        delete ctx;
    }
}

void AppContext::runTrimStep(const QStringList &args,
                             std::function<void(bool, const QString &)> done,
                             qint64 progressMs, qreal from, qreal to, const void *progressJob)
{
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    if (ffmpeg.isEmpty()) {
        done(false, tr("Trimming requires ffmpeg"));
        return;
    }
    auto *process = new QProcess(this);
    // One progress entry per export, so two running exports never clear each
    // other's; a multi-stage export passes the same identity to every stage.
    const void *job = progressJob ? progressJob : process;
    const auto completed = std::make_shared<bool>(false);
    QStringList fullArgs = args;
    if (progressMs > 0) {
        // Progress on stdout, the diagnostic stays on stderr.
        fullArgs.prepend(QStringLiteral("pipe:1"));
        fullArgs.prepend(QStringLiteral("-progress"));
        setSaveProgress(from, job);
        connect(process, &QProcess::readyReadStandardOutput, this,
                [this, process, progressMs, from, to, job] {
            while (process->canReadLine()) {
                const QByteArray line = process->readLine().trimmed();
                if (line.startsWith("out_time_us=")) {
                    const qreal f = qBound(0.0, line.mid(12).toLongLong() / (progressMs * 1000.0), 1.0);
                    setSaveProgress(from + (to - from) * f, job);
                }
            }
        });
    } else {
        process->setProcessChannelMode(QProcess::MergedChannels);
    }
    const bool last = progressMs > 0 && to >= 1.0;
    connect(process, &QProcess::finished, this,
            [this, process, completed, done, progressMs, last, job](int code, QProcess::ExitStatus status) {
        if (*completed)
            return;
        *completed = true;
        const QString diagnostic = QString::fromUtf8(progressMs > 0 ? process->readAllStandardError()
                                                                    : process->readAll()).trimmed();
        process->deleteLater();
        const bool ok = code == 0 && status == QProcess::NormalExit;
        if (progressMs > 0 && (last || !ok))
            setSaveProgress(-1, job);
        done(ok, diagnostic);
    });
    connect(process, &QProcess::errorOccurred, this,
            [this, process, completed, done, progressMs, job](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart || *completed)
            return;
        *completed = true;
        process->deleteLater();
        if (progressMs > 0)
            setSaveProgress(-1, job);
        done(false, tr("Trimming requires ffmpeg"));
    });
    process->start(ffmpeg, fullArgs);
}

void AppContext::trimGif(const QString &path, const QString &output,
                         const QList<QPointF> &segments, const QString &videoTail, qint64 lengthMs)
{
    // A GIF cannot be seeked (input -ss silently yields the whole file) and
    // cannot be stream-copied mid-file, so the range is selected inside the
    // filter graph and the selection is re-rendered through the same two-pass
    // palettegen/paletteuse the recorder uses. setpts rebases the selection to
    // zero; without it the output keeps a `start` seconds of empty lead-in.
    // Every kept span is trimmed and joined in the graph (ClipGraph), then
    // cropped/scaled when the clip is reframed; it leaves as [v].
    const int quality = m_settings->gifQuality();
    const QString range = ClipGraph::build(segments, videoTail, {}, -1, {}, {}).filter;
    // The palette is scratch: it lives in the cache dir (NOT next to the
    // recording, where an exit mid-trim would leave a stray
    // "*-trimmed.gif.palette.png" forever), and stale ones from an earlier
    // crashed/quit run are swept here. The age gate keeps the sweep away from
    // a palette a concurrent trim is still using.
    const QString cacheDir = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
    QDir().mkpath(cacheDir);
    QDir cache(cacheDir);
    const QFileInfoList stale = cache.entryInfoList({QStringLiteral("trim-palette-*")},
                                                    QDir::Files);
    const QDateTime cutoff = QDateTime::currentDateTime().addSecs(-3600);
    for (const QFileInfo &fi : stale)
        if (fi.lastModified() < cutoff)
            QFile::remove(fi.absoluteFilePath());
    static quint32 paletteSerial = 0;
    const QString palette = cache.filePath(QStringLiteral("trim-palette-%1-%2.png")
                                               .arg(QCoreApplication::applicationPid())
                                               .arg(++paletteSerial));
    // Lives as long as either stage's callback: the progress identity of both.
    const auto job = std::make_shared<char>();
    runTrimStep({QStringLiteral("-y"), QStringLiteral("-nostats"),
                 QStringLiteral("-loglevel"), QStringLiteral("error"),
                 QStringLiteral("-i"), path,
                 QStringLiteral("-filter_complex"),
                 range + QStringLiteral(";[v]%1[p]").arg(FfmpegUtil::gifPaletteGenFilter(quality)),
                 QStringLiteral("-map"), QStringLiteral("[p]"),
                 palette},
                [this, path, output, palette, range, quality, lengthMs, job](bool ok, const QString &diagnostic) {
        if (!ok) {
            QFile::remove(palette);
            m_trimOutputs.removeOne(output);
            showToast(tr("Trim failed: %1").arg(diagnostic), true);
            emit clipExportFinished(output, false);
            return;
        }
        runTrimStep({QStringLiteral("-y"), QStringLiteral("-nostats"),
                     QStringLiteral("-loglevel"), QStringLiteral("error"),
                     QStringLiteral("-i"), path,
                     QStringLiteral("-i"), palette,
                     QStringLiteral("-filter_complex"),
                     range + QStringLiteral(";[v][1:v]%1[g]").arg(FfmpegUtil::gifPaletteUseFilter(quality)),
                     QStringLiteral("-map"), QStringLiteral("[g]"),
                     output},
                    [this, output, palette, job](bool ok2, const QString &diagnostic2) {
            QFile::remove(palette);
            m_trimOutputs.removeOne(output);
            if (!ok2) {
                QFile::remove(output);
                showToast(tr("Trim failed: %1").arg(diagnostic2), true);
                emit clipExportFinished(output, false);
                return;
            }
            onRecordingFinished(output);
            emit clipExportFinished(output, true);
        }, lengthMs, 0.5, 1.0, job.get());
    }, lengthMs, 0.0, 0.5, job.get());
}

void AppContext::trimRecording(const QString &path, qreal startSeconds, qreal endSeconds,
                               bool lossless, const QVariantList &audioGains, int mixTrack)
{
    exportClip({{QStringLiteral("path"), path},
                {QStringLiteral("segments"), QVariantList{QVariantList{startSeconds, endSeconds}}},
                {QStringLiteral("lossless"), lossless},
                {QStringLiteral("gains"), audioGains},
                {QStringLiteral("mixTrack"), mixTrack}});
}

QString AppContext::exportClip(const QVariantMap &options)
{
    const QString path = options.value(QStringLiteral("path")).toString();
    QList<QPointF> segments;
    qreal keptSeconds = 0;
    for (const QVariant &v : options.value(QStringLiteral("segments")).toList()) {
        const QVariantList pair = v.toList();
        if (pair.size() != 2)
            continue;
        const QPointF seg(qMax(0.0, pair.at(0).toDouble()), pair.at(1).toDouble());
        if (seg.y() - seg.x() < 0.01 || (!segments.isEmpty() && seg.x() < segments.last().y()))
            continue;   // empty, or out of order: the graph needs ascending spans
        segments << seg;
        keptSeconds += seg.y() - seg.x();
    }
    if (!QFileInfo::exists(path) || segments.isEmpty() || keptSeconds < 0.05) {
        showToast(tr("Invalid trim range"), true);
        return {};
    }
    if (QStandardPaths::findExecutable(QStringLiteral("ffmpeg")).isEmpty()) {
        showToast(tr("Trimming requires ffmpeg"), true);
        return {};
    }
    const QFileInfo source(path);
    // A clip title becomes the file name; whatever a file system or a shell
    // would trip over turns into a dash, and the name stays next to the source.
    QString base = options.value(QStringLiteral("name")).toString();
    base.replace(QRegularExpression(QStringLiteral("[/\\\\:*?\"<>|\\x00-\\x1f]")), QStringLiteral("-"));
    base = base.trimmed().left(120);
    if (base.isEmpty() || base.startsWith(QLatin1Char('.')))
        base = source.completeBaseName() + QStringLiteral("-trimmed");
    const QString stem = source.absolutePath() + QLatin1Char('/') + base;
    QString output = stem + QLatin1Char('.') + source.suffix();
    // Also past the names of exports still running: they exist only once ffmpeg writes.
    for (int i = 1; QFileInfo::exists(output) || m_trimOutputs.contains(output); ++i)
        output = stem + QStringLiteral("-%1.").arg(i) + source.suffix();
    m_trimOutputs.append(output); // released by every end of the export below

    const QVariantMap crop = options.value(QStringLiteral("crop")).toMap();
    const QString tail = ClipGraph::videoTail(
        options.value(QStringLiteral("width")).toInt(), options.value(QStringLiteral("height")).toInt(),
        crop.value(QStringLiteral("x")).toInt(), crop.value(QStringLiteral("y")).toInt(),
        crop.value(QStringLiteral("w")).toInt(), crop.value(QStringLiteral("h")).toInt(),
        options.value(QStringLiteral("shortSide")).toInt());
    const QString evenCrop = QStringLiteral("crop=trunc(iw/2)*2:trunc(ih/2)*2");
    const bool reframed = tail != evenCrop;
    const qint64 keptMs = qRound64(keptSeconds * 1000);

    showToast(tr("Trimming recording…"));
    const QString suffix = source.suffix().toLower();
    if (suffix == QLatin1String("gif")) {
        trimGif(path, output, segments, reframed ? tail : QString(), keptMs);
        return output;
    }

    // The trim window sends one gain per audio track; all-1.0 (or none) means
    // the audio is untouched and can stay a stream copy.
    QList<double> gains;
    bool audioEdited = false;
    for (const QVariant &value : options.value(QStringLiteral("gains")).toList()) {
        const double gain = value.toDouble();
        gains << gain;
        if (gain < 0 || !qFuzzyCompare(gain, 1.0))
            audioEdited = true;
    }
    const int mixTrack = options.value(QStringLiteral("mixTrack"), -1).toInt();
    const bool webm = suffix == QLatin1String("webm");
    const auto editArgs = [&] {
        return mixTrack >= 0 && mixTrack < gains.size()
                   ? GifRecorder::audioRemixArgs(webm, gains, mixTrack, tr("Mix"))
                   : GifRecorder::audioEditArgs(webm, gains);
    };
    // Cut from a clip or a session, the result is a clip too: it stays on
    // the Clips page instead of turning into a plain video.
    const QString category = m_history->categoryOfFile(path);
    const QString origin = category == QLatin1String("replay") || category == QLatin1String("session")
                               ? QStringLiteral("clip") : QString();
    const auto finish = [this, output, origin](bool ok, const QString &diagnostic) {
        m_trimOutputs.removeOne(output);
        if (!ok) {
            QFile::remove(output);
            showToast(tr("Trim failed: %1").arg(diagnostic), true);
            emit clipExportFinished(output, false);
            return;
        }
        onRecordingFinished(output, origin);
        emit clipExportFinished(output, true);
    };

    const QPointF first = segments.first();
    // A stream copy cannot crop, scale or join cuts; the window only offers
    // it for one plain segment, and anything else re-encodes here regardless.
    if (options.value(QStringLiteral("lossless")).toBool() && segments.size() == 1 && !reframed) {
        // The caller has already snapped the start onto a keyframe, so the
        // copy starts exactly there. make_zero rebases the timestamps instead of
        // leaning on a container edit list (which not every player honours).
        // Explicit maps, not `-c copy` alone: ffmpeg's default stream selection
        // keeps ONE audio stream, which silently dropped the stems of a
        // separate-tracks recording. A volume/mute edit re-encodes the audio
        // (a filter cannot run on a copied stream); the video is copied either
        // way, so the cut stays instant.
        QStringList args{QStringLiteral("-y"), QStringLiteral("-nostats"),
                         QStringLiteral("-loglevel"), QStringLiteral("error"),
                         QStringLiteral("-ss"), QString::number(first.x(), 'f', 3),
                         QStringLiteral("-i"), path,
                         QStringLiteral("-t"), QString::number(first.y() - first.x(), 'f', 3),
                         QStringLiteral("-avoid_negative_ts"), QStringLiteral("make_zero"),
                         QStringLiteral("-map"), QStringLiteral("0:v:0"),
                         QStringLiteral("-c:v"), QStringLiteral("copy")};
        if (audioEdited)
            args << editArgs();
        else
            args << QStringLiteral("-map") << QStringLiteral("0:a?")
                 << QStringLiteral("-c:a") << QStringLiteral("copy");
        args << output;
        runTrimStep(args, finish, keptMs);
        return output;
    }

    // Re-encode. With -ss/-t in front of -i ffmpeg seeks to the keyframe
    // before the first cut and decodes forward, so the file starts on the
    // exact frame and a cut late in an hour-long replay does not decode the
    // whole hour; every later span is then relative to that first frame.
    const int crf = UnisicVideo::crfFromPercent(m_settings->videoQualityPercent());
    QStringList pre, codec;
    QString hwTail;
    if (webm) {
        codec << QStringLiteral("-c:v") << QStringLiteral("libvpx-vp9")
              << QStringLiteral("-crf") << QString::number(crf)
              << QStringLiteral("-b:v") << QStringLiteral("0")
              << QStringLiteral("-deadline") << QStringLiteral("good")
              << QStringLiteral("-cpu-used") << QStringLiteral("4")
              << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p")
              << QStringLiteral("-row-mt") << QStringLiteral("1");
    } else if (m_settings->videoEncoder() == QLatin1String("vaapi")
               && FfmpegUtil::hardwareEncoderAvailable(QStringLiteral("vaapi"))) {
        pre << QStringLiteral("-vaapi_device") << QStringLiteral("/dev/dri/renderD128");
        hwTail = QStringLiteral(",format=nv12,hwupload");
        codec << QStringLiteral("-c:v") << QStringLiteral("h264_vaapi")
              << QStringLiteral("-qp") << QString::number(qBound(1, crf, 40))
              << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    } else if (m_settings->videoEncoder() == QLatin1String("nvenc")
               && FfmpegUtil::hardwareEncoderAvailable(QStringLiteral("nvenc"))) {
        codec << QStringLiteral("-c:v") << QStringLiteral("h264_nvenc")
              << QStringLiteral("-preset") << QStringLiteral("p4")
              << QStringLiteral("-cq") << QString::number(crf)
              << QStringLiteral("-b:v") << QStringLiteral("0")
              << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p")
              << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    } else if (FfmpegUtil::encoderUsable(QStringLiteral("libx264"))) {
        codec << QStringLiteral("-c:v") << QStringLiteral("libx264")
              << QStringLiteral("-preset") << QStringLiteral("veryfast")
              << QStringLiteral("-crf") << QString::number(crf)
              << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p")
              << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    } else {
        codec << QStringLiteral("-c:v") << QStringLiteral("libopenh264")
              << QStringLiteral("-b:v") << QStringLiteral("%1M").arg(qBound(2, (51 - crf) / 3, 16))
              << QStringLiteral("-pix_fmt") << QStringLiteral("yuv420p")
              << QStringLiteral("-movflags") << QStringLiteral("+faststart");
    }
    // tail always starts with a crop: yuv420p needs even dimensions (the
    // recorder enforces the same on its region), and an imported MP4/MOV/MKV
    // can be odd-sized - libx264 & friends abort "width not divisible by 2".
    QStringList args = QStringList{QStringLiteral("-y"), QStringLiteral("-nostats"),
                                   QStringLiteral("-loglevel"), QStringLiteral("error")}
                       + pre
                       + QStringList{QStringLiteral("-ss"), QString::number(first.x(), 'f', 3),
                                     QStringLiteral("-t"),
                                     QString::number(segments.last().y() - first.x(), 'f', 3),
                                     QStringLiteral("-i"), path};
    if (segments.size() == 1) {
        args << QStringLiteral("-vf") << tail + hwTail << codec
             << QStringLiteral("-map") << QStringLiteral("0:v:0");
        // Same audio args the recorder's own conversion uses, so a trim keeps
        // every track of a multi-track recording instead of the first one.
        // No names passed: this file is finished, and ffmpeg's metadata copy
        // carries the ones it already has.
        if (audioEdited)
            args << editArgs();
        else
            args << GifRecorder::finalAudioArgs(webm);
    } else {
        // Several kept spans: the audio has to be cut in the graph too, track
        // by track, so the titles go back on by hand (filters drop them).
        QList<QPointF> relative;
        for (const QPointF &seg : std::as_const(segments))
            relative << seg - QPointF(first.x(), first.x());
        QStringList titles;
        for (const QVariant &t : options.value(QStringLiteral("titles")).toList())
            titles << t.toString();
        const ClipGraph::Graph graph = ClipGraph::build(relative, tail + hwTail, gains, mixTrack,
                                                        titles, tr("Mix"));
        args << QStringLiteral("-filter_complex") << graph.filter
             << QStringLiteral("-map") << QStringLiteral("[v]") << codec << graph.audioArgs;
        if (!graph.audioArgs.isEmpty())
            args << QStringLiteral("-c:a") << (webm ? QStringLiteral("libopus") : QStringLiteral("aac"))
                 << QStringLiteral("-b:a") << (webm ? QStringLiteral("128k") : QStringLiteral("192k"));
    }
    args << output;
    runTrimStep(args, finish, keptMs);
    return output;
}

void AppContext::runExternalAction(const QImage &image, const QString &savedPath)
{
    if (!m_settings->externalActionEnabled()
        || m_settings->externalActionCommand().trimmed().isEmpty())
        return;
    // Clamped here, not in the runner: the self-tests deliberately arm a
    // one-second ceiling, and only the settings-driven path has bounds to obey.
    const int timeoutMs = qBound(ExternalActionRunner::kMinTimeoutSec,
                                 m_settings->externalActionTimeoutSec(),
                                 ExternalActionRunner::kMaxTimeoutSec) * 1000;
    const auto launch = [this, timeoutMs](const QString &input, bool temporary) {
        if (!temporary)
            m_actionPaths.append(input); // trashAfterUpload leaves it alone until the action ends
        m_actionRunner->run(m_settings->externalActionCommand(), input, temporary,
            [this, input, temporary](const QString &output, const QString &error) {
            if (!temporary)
                m_actionPaths.removeOne(input);
            if (!error.isEmpty()) {
                showToast(tr("External action failed: %1").arg(error), true);
                return;
            }
            if (!output.isEmpty()) {
                const QImage preview(output);
                m_history->addEntry(output, preview, QStringLiteral("image"));
                showToast(tr("External action created %1").arg(output));
            } else {
                showToast(tr("External action finished"));
            }
        }, timeoutMs);
    };
    if (!savedPath.isEmpty()) {
        launch(savedPath, false);
        return;
    }
    // Unsaved captures need a process-readable input. Encode off the GUI
    // thread, then remove the scratch file when the child exits.
    encodeImageAsync(image, [this, launch](const QByteArray &data, const QString &) {
        auto *tmp = new QTemporaryFile(
            QDir::tempPath() + QStringLiteral("/unisic-action-XXXXXX.png"), this);
        tmp->setAutoRemove(false);
        if (!tmp->open() || tmp->write(data) != data.size()) {
            const QString failedPath = tmp->fileName();
            tmp->deleteLater();
            if (!failedPath.isEmpty()) QFile::remove(failedPath);
            showToast(tr("Could not prepare the external action input"), true);
            return;
        }
        const QString path = tmp->fileName();
        tmp->close();
        tmp->deleteLater();
        launch(path, true);
    });
}

void AppContext::editFromHistory(const QString &filePath)
{
    QImage img(filePath);
    if (img.isNull()) {
        showToast(tr("Can't open %1 for editing").arg(QFileInfo(filePath).fileName()), true);
        return;
    }
    openEditor(img, filePath, m_history->idForFile(filePath));
}

void AppContext::previewFromHistory(const QString &filePath)
{
    QImage img(filePath);
    if (img.isNull()) {
        showToast(tr("Can't open %1 for preview").arg(QFileInfo(filePath).fileName()), true);
        return;
    }
    openPreview(img, filePath);
}

void AppContext::playCaptureSound()
{
    playSoundId(m_settings->captureSound());
}

void AppContext::playRecordingSound()
{
    playSoundId(m_settings->recordingSound());
}

void AppContext::playRecordStartSound()
{
    playSoundId(m_settings->recordStartSound());
}

void AppContext::playTrashSound()
{
    // Deliberately fixed: "trash" is bundled but NOT in captureSoundIds(), so
    // it never shows up in the sound combos and can't be reassigned.
    playSoundId(QStringLiteral("trash"));
}

void AppContext::playSoundId(const QString &id)
{
    if (id.isEmpty() || id == QLatin1String("off"))
        return;
    const QString player = soundPlayer();
    qInfo().noquote() << "[cue] id=" << id
                      << " player=" << (player.isEmpty() ? QStringLiteral("<NONE>") : player);
    if (player.isEmpty())
        return;

    QString file;
    // "trash" is a fixed internal cue: bundled in qrc, deliberately absent
    // from bundledSoundIds() so the settings combos never offer it.
    if (bundledSoundIds().contains(id) || id == QLatin1String("trash")) {
        // A player takes a filesystem path, not a qrc URL - extract the WAV to
        // the cache and reuse it. Size mismatch = the bundled cue changed in an
        // app update; re-extract, or the stale cached copy would play forever.
        const QString dir = QStandardPaths::writableLocation(QStandardPaths::CacheLocation)
                            + QStringLiteral("/sounds");
        QDir().mkpath(dir);
        file = dir + QLatin1Char('/') + id + QStringLiteral(".wav");
        QFile res(QStringLiteral(":/resources/sounds/%1.wav").arg(id));
        if (!QFile::exists(file) || QFileInfo(file).size() != res.size()) {
            // A copy out of qrc is read-only (0444), and Windows refuses to
            // delete a read-only file, so without this the stale cue stays.
            QFile::setPermissions(file, QFile::ReadOwner | QFile::WriteOwner);
            QFile::remove(file);
            res.copy(file);
        }
    } else {
        // User cue from ~/.config/unisic/sounds. Only a bare file name is
        // accepted - a hand-edited config must not smuggle an arbitrary path
        // to the player.
        if (QFileInfo(id).fileName() != id)
            return;
        file = UnisicConfig::soundsDir() + QLatin1Char('/') + id;
    }
    if (!QFile::exists(file)) {
        qWarning().noquote() << "[cue] file MISSING:" << file;
        return;
    }

    const int vol = qBound(0, m_settings->soundVolume(), 100);
    qInfo().noquote() << "[cue] file=" << file
                      << " size=" << QFileInfo(file).size() << " vol=" << vol;
    if (vol == 0)
        return; // muted

    if (player == NativeSound::playerName()) {
        if (!NativeSound::playWav(file))
            qWarning().noquote() << "[cue] FAILED native play id=" << id;
        return;
    }

    const QString base = QFileInfo(player).fileName();
    QStringList args{file};
    // Classify the cue as a short event/notification sound rather than the
    // player default ("Music"). WirePlumber then mixes it as a notification and
    // does NOT apply the Music-role stream-ducking that some setups (EasyEffects
    // chains, a Discord screen-share capture) failed to release - which left the
    // captured audio dead silent after a shutter cue.
    if (base == QLatin1String("pw-play"))
        args << QStringLiteral("--media-role") << QStringLiteral("Notification");
    else if (base == QLatin1String("paplay"))
        args << QStringLiteral("--property=media.role=event");
    // Per-player volume flags (only when not at 100% - the sample's own level).
    // pw-play: --volume takes a linear 0.0..1.0; paplay: 0..65536 (65536=100%);
    // aplay has no volume flag, so it always plays at the sample level.
    if (vol != 100) {
        if (base == QLatin1String("pw-play"))
            args << QStringLiteral("--volume") << QString::number(vol / 100.0, 'f', 2);
        else if (base == QLatin1String("paplay"))
            args << QStringLiteral("--volume") << QString::number(qRound(vol / 100.0 * 65536.0));
    }

    // TEMP DIAG: run the player verbose and capture its own output, plus the
    // audio-session env the QProcess inherits, so we can see whether pw-play
    // actually reaches "streaming" from inside the app or connects nowhere.
    QStringList dbgArgs = args;
    if (base == QLatin1String("pw-play"))
        dbgArgs.prepend(QStringLiteral("-v"));
    qInfo().noquote() << "[cue] exec:" << player << dbgArgs.join(QLatin1Char(' '));
    qInfo().noquote() << "[cue] env XDG_RUNTIME_DIR=" << QString::fromLocal8Bit(qgetenv("XDG_RUNTIME_DIR"))
                      << " WAYLAND_DISPLAY=" << QString::fromLocal8Bit(qgetenv("WAYLAND_DISPLAY"))
                      << " PULSE_SERVER=" << QString::fromLocal8Bit(qgetenv("PULSE_SERVER"))
                      << " PIPEWIRE_REMOTE=" << QString::fromLocal8Bit(qgetenv("PIPEWIRE_REMOTE"));
    auto *proc = new QProcess(this);
    proc->setProcessChannelMode(QProcess::MergedChannels);
    connect(proc, &QProcess::errorOccurred, this, [id](QProcess::ProcessError e) {
        qWarning().noquote() << "[cue] FAILED start id=" << id << " error=" << int(e);
    });
    connect(proc, &QProcess::finished, this, [proc, id](int code, QProcess::ExitStatus st) {
        qInfo().noquote() << "[cue] finished id=" << id << " exit=" << code << " status=" << int(st)
                          << "\n[cue-out] " << QString::fromUtf8(proc->readAllStandardOutput()).trimmed();
    });
    connect(proc, &QProcess::finished, proc, &QObject::deleteLater);
    connect(proc, &QProcess::errorOccurred, proc, &QObject::deleteLater);
    proc->start(player, dbgArgs);
}

int AppContext::soundDurationMs(const QString &id) const
{
    if (id.isEmpty() || id == QLatin1String("off"))
        return 0;
    QString path;
    if (bundledSoundIds().contains(id) || id == QLatin1String("trash"))
        path = QStringLiteral(":/resources/sounds/%1.wav").arg(id);
    else
        path = UnisicConfig::soundsDir() + QLatin1Char('/') + id;
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return -1;
    const QByteArray d = f.read(44);
    const qint64 total = f.size();
    f.close();
    // PCM WAV only: RIFF/WAVE header with a 32-bit byteRate at offset 28.
    if (d.size() < 44 || !d.startsWith("RIFF") || d.mid(8, 4) != "WAVE")
        return -1;
    const auto u32 = [&d](int o) {
        return quint32(quint8(d[o])) | (quint32(quint8(d[o + 1])) << 8)
             | (quint32(quint8(d[o + 2])) << 16) | (quint32(quint8(d[o + 3])) << 24);
    };
    const quint32 byteRate = u32(28);
    if (byteRate == 0 || total <= 44)
        return -1;
    return int((total - 44) * 1000 / byteRate);
}

QStringList AppContext::captureSoundIds() const
{
    QStringList ids{QStringLiteral("off")};
    ids += bundledSoundIds();
    QStringList exts{QStringLiteral("*.wav")};
    if (soundPlayerTakesOgg())
        exts << QStringLiteral("*.ogg") << QStringLiteral("*.oga");
    const QDir dir(UnisicConfig::soundsDir());
    ids += dir.entryList(exts, QDir::Files | QDir::Readable, QDir::Name);
    return ids;
}

QString AppContext::addCustomSound()
{
    const QString filter = soundPlayerTakesOgg() ? tr("Sounds (*.wav *.ogg *.oga)")
                                                 : tr("Sounds (*.wav)");
    const QString path = QFileDialog::getOpenFileName(
        nullptr, tr("Add capture sound"), QDir::homePath(), filter);
    if (path.isEmpty())
        return {}; // cancelled
    const QFileInfo src(path);
    static const QStringList okExt{QStringLiteral("wav"), QStringLiteral("ogg"),
                                   QStringLiteral("oga")};
    if (!okExt.contains(src.suffix().toLower())) {
        showToast(tr("Unsupported sound format (use WAV or OGG)"), true);
        return {};
    }
    const QString destDir = UnisicConfig::soundsDir();
    QString dest = destDir + QLatin1Char('/') + src.fileName();
    for (int i = 1; QFile::exists(dest); ++i)
        dest = destDir + QLatin1Char('/') + src.completeBaseName()
               + QStringLiteral("-%1.").arg(i) + src.suffix();
    if (!QFile::copy(path, dest)) {
        showToast(tr("Could not copy the sound file"), true);
        return {};
    }
    const QString id = QFileInfo(dest).fileName();
    showToast(tr("Added capture sound \"%1\"").arg(id));
    return id;
}

void AppContext::copyImageFromHistory(const QString &filePath)
{
    QImage img(filePath);
    if (img.isNull()) {
        showToast(tr("Can't open %1 to copy").arg(QFileInfo(filePath).fileName()), true);
        return;
    }
    copyImageToClipboard(img);
    showToast(tr("Image copied"));
}

void AppContext::copyAsFromHistory(const QString &filePath, const QString &url,
                                   const QString &format)
{
    if (filePath.isEmpty()) {
        showToast(tr("Save the capture first to copy its file path"), true);
        return;
    }
    copyImageAs({}, filePath, url, format);
}

void AppContext::printFromHistory(const QString &filePath)
{
    const QImage img(filePath);
    if (img.isNull()) {
        showToast(tr("Can't open %1 to print").arg(QFileInfo(filePath).fileName()), true);
        return;
    }
    printImage(img, QFileInfo(filePath).fileName());
}

QRectF AppContext::printImageRect(const QSize &image, const QRectF &area)
{
    QSizeF size = QSizeF(image) * 0.75; // 96 dpi pixels in 72 dpi points
    if (size.width() > area.width() || size.height() > area.height())
        size.scale(area.size(), Qt::KeepAspectRatio);
    QRectF r(QPointF(), size);
    r.moveCenter(area.center());
    return r;
}

QByteArray AppContext::printPdf(const QImage &img, const QVariantMap &pageSetup)
{
    double w = pageSetup.value(QStringLiteral("Width")).toDouble();
    double h = pageSetup.value(QStringLiteral("Height")).toDouble();
    if (w <= 0 || h <= 0) {
        w = 210;
        h = 297;
    }
    // Paper as portrait, then the orientation on top: backends disagree on
    // whether Width/Height are already turned, and this reads both the same.
    if (w > h)
        std::swap(w, h);
    const bool landscape = pageSetup.value(QStringLiteral("Orientation")).toString()
                               .endsWith(QLatin1String("landscape"));
    // The largest of the four margins on every side: whether the backend gives
    // them for the turned page or the upright paper, the image clears them.
    double marginMm = 0;
    for (const char *key : {"MarginTop", "MarginBottom", "MarginLeft", "MarginRight"})
        marginMm = std::max(marginMm, pageSetup.value(QLatin1String(key)).toDouble());

    QBuffer buf;
    buf.open(QIODevice::WriteOnly);
    {
        QPdfWriter pdf(&buf);
        pdf.setResolution(72); // device units are points
        pdf.setPageSize(QPageSize(QSizeF(w, h), QPageSize::Millimeter));
        pdf.setPageOrientation(landscape ? QPageLayout::Landscape : QPageLayout::Portrait);
        pdf.setPageMargins(QMarginsF());
        QPainter p(&pdf);
        const double m = marginMm * 72.0 / 25.4;
        const QRectF page(0, 0, pdf.width(), pdf.height());
        p.setRenderHint(QPainter::SmoothPixmapTransform);
        QRectF area = page.adjusted(m, m, -m, -m);
        // One deep margin (a 110 mm top) leaves no room on every side: then
        // each margin on its own edge, as the portal names them.
        if (area.width() <= 0 || area.height() <= 0) {
            const auto pt = [&pageSetup](const char *key) {
                return std::max(0.0, pageSetup.value(QLatin1String(key)).toDouble()) * 72.0 / 25.4;
            };
            area = page.adjusted(pt("MarginLeft"), pt("MarginTop"), -pt("MarginRight"), -pt("MarginBottom"));
            if (area.width() <= 0 || area.height() <= 0)
                area = page;
        }
        p.drawImage(printImageRect(img.size(), area), img);
    }
    return buf.data();
}

void AppContext::uploadFromHistory(const QString &filePath, const QString &watchedDir)
{
    if (filePath.isEmpty())
        return;
    // A watched-folder upload whose watch was cleared or moved since: it starts
    // nothing more, and its failure (the cancel included) stays quiet.
    // The epoch, not the path: turning the same folder off and on again must
    // not let an encode still running from the old watch send its file.
    const auto unwatched = [this, watchedDir, epoch = m_watchEpoch] {
        return !watchedDir.isEmpty()
               && (epoch != m_watchEpoch || !m_folderWatch
                   || m_folderWatch->canonicalPath() != watchedDir);
    };
    // Upload the FILE itself (works for images, GIFs and videos alike) and
    // attach the resulting URL to this entry so the card's link/copy-link
    // light up. afterUploadActions honours the copy-link / open-in-browser
    // settings, matching a capture-time upload.
    showToast(tr("Uploading %1…").arg(QFileInfo(filePath).fileName()));
    // Unless an upload format is set and this file is not already in it - then
    // the SAME rule as a capture-time upload applies, and the bytes on the wire
    // are a re-encode of this file. Only for a still image: a recording, or an
    // animated GIF, has more frames than a re-encode could carry, and
    // editableKindFor already tells those apart by frame count. The file on
    // disk is never touched.
    const QString upFmt = uploadImageFormat();
    // Not editableKindFor(): it would open the pathname before the checked
    // open below. The reader's own frame count tells an animated file apart,
    // and a recording has no image reader: both fall through to the file upload.
    if (!upFmt.isEmpty() && !FilenameTemplate::sameFormat(QFileInfo(filePath).suffix(), upFmt)) {
        // Read through the same no-symlink, regular-file handle the plain
        // upload uses: a watched folder's entry swapped for a link after the
        // checks must not get a file from elsewhere re-encoded and sent.
        QFile file;
        QImageReader reader;
        if (openRegularFile(filePath, file, watchedDir))
            reader.setDevice(&file);
        reader.setAutoTransform(true);
        // editableKindFor counts frames only for .gif; an animated WebP is
        // "image" there but would lose all frames but the first here.
        const QImage img = !reader.device() || reader.imageCount() > 1 ? QImage() : reader.read();
        if (!img.isNull()) {
            encodeImageAsync(img, [this, filePath, watchedDir, unwatched](const QByteArray &data,
                                                                          const QString &mime) {
                if (unwatched())
                    return;
                if (data.isEmpty()) {
                    showToast(tr("Could not encode %1 for upload")
                                  .arg(QFileInfo(filePath).fileName()), true);
                    return;
                }
                const QString name = FilenameTemplate::withExtension(
                    QFileInfo(filePath).fileName(), FilenameTemplate::extensionForMime(mime));
                const quint64 job = m_uploads->uploadData(data, name, mime,
                    [this, filePath, unwatched](const QString &url, const QString &del, const QString &err) {
                        if (!err.isEmpty()) {
                            if (!unwatched())
                                showToast(tr("Upload failed: %1").arg(err), true);
                            return;
                        }
                        // The link belongs to the tile of the file it came
                        // from: the re-encode exists only on the server.
                        m_history->setUrl(filePath, url, del);
                        afterUploadActions(url);
                    });
                if (!watchedDir.isEmpty())
                    noteWatchJob(job);
            }, upFmt);
            return;
        }
        // Unreadable as an image (a format Qt has no reader for): fall through
        // and send the file as it is rather than refusing the upload outright.
    }
    const quint64 job = m_uploads->uploadFile(filePath, [this, filePath, unwatched](const QString &url,
                                                                                const QString &del,
                                                                                const QString &err) {
        if (!err.isEmpty()) {
            if (!unwatched())
                showToast(tr("Upload failed: %1").arg(err), true);
            return;
        }
        m_history->setUrl(filePath, url, del);
        afterUploadActions(url);
    }, {}, watchedDir);
    if (!watchedDir.isEmpty())
        noteWatchJob(job);
}

void AppContext::openEditor(const QImage &img, const QString &overwritePath, quint64 historyId,
                            bool pickText)
{
    if (!m_engine)
        return;
    QQmlComponent component(m_engine, QUrl(QStringLiteral("qrc:/qt/qml/Unisic/qml/EditorWindow.qml")));
    if (component.isError()) {
        reportBrokenWindow(component);
        return;
    }
    auto *session = new EditorSession(this, img, overwritePath, historyId, this);
    auto *ctx = new QQmlContext(m_engine->rootContext(), session);
    ctx->setContextProperty(QStringLiteral("editorSession"), session);
    QObject *obj = component.create(ctx);
    if (auto *win = qobject_cast<QQuickWindow *>(obj)) {
        ++m_editorWindows;
        emit editorWindowsOpenChanged();
        if (m_smokeRunning)
            m_smokeWindows.append(win); // auto-closed by the smoke test's last step
        if (m_collectCheckWindows)
            m_checkWindows.append(win); // auto-closed by the dev check that opened it
        connect(win, &QQuickWindow::visibleChanged, session, [this, session, win](bool v) {
            if (!v) {
                win->deleteLater(); session->deleteLater(); scheduleMemoryTrim();
                --m_editorWindows;
                emit editorWindowsOpenChanged();
            }
        });
        // Centred on the screen the user is working on. Windows and X11 would
        // otherwise drop it at the system's default spot, the top-left corner.
        // A Wayland compositor ignores the position and places the window
        // itself, which centres it only because it maps at its final size
        // (see visible: false in EditorWindow.qml). setScreen first: the
        // window's size binding reads Screen.width, so the size is final only
        // once the screen is.
        if (QScreen *s = QGuiApplication::screenAt(QCursor::pos()))
            win->setScreen(s);
        if (QScreen *s = win->screen()) {
            const QRect area = s->availableGeometry();
            win->setPosition(area.x() + (area.width() - win->width()) / 2,
                             area.y() + (area.height() - win->height()) / 2);
        }
        win->show();
        win->requestActivate();
        if (pickText)
            session->startOcrPick(); // the canvas was bound in the window's onCompleted
    } else {
        delete obj;
        session->deleteLater();
    }
}

bool AppContext::openPreview(const QImage &img, const QString &sourcePath)
{
    if (!m_engine || img.isNull())
        return false;
    // A crash/SIGKILL with a preview open leaves its temp PNG behind - in /tmp
    // that's tmpfs, i.e. RAM until reboot. Sweep stale ones once per process
    // (never per call: another still-open preview owns its own temp file).
    // Namespace the temp files per app flavor (unisic / unisic-dev): the sweep
    // must only reap THIS flavor's leftovers, or a dev instance would delete the
    // PNG backing a stable instance's currently-open preview (both run side by
    // side by design).
    const QString previewPrefix = QCoreApplication::applicationName()
                                  + QStringLiteral("-preview-");
    static bool sweptStale = false;
    if (!sweptStale) {
        sweptStale = true;
        QDir tmpDir(QStandardPaths::writableLocation(QStandardPaths::TempLocation));
        const QStringList stale = tmpDir.entryList({previewPrefix + QStringLiteral("*.png")}, QDir::Files);
        for (const QString &f : stale)
            QFile::remove(tmpDir.filePath(f));
    }
    // Persist a full-res copy the tool window loads by path - keeps that window
    // trivial (no image provider) - and remove it when the window closes. The
    // PNG encode is 100+ ms at 4K, so it runs on a worker; the window is built
    // in the GUI-thread continuation.
    const QString tmp = QDir(QStandardPaths::writableLocation(QStandardPaths::TempLocation))
                            .filePath(previewPrefix +
                                      QUuid::createUuid().toString(QUuid::WithoutBraces) +
                                      QStringLiteral(".png"));
    // Parent the watcher to qApp, not this: if AppContext disappears while the
    // encode is finishing, the GUI-thread QPointer branch still removes the
    // private temp file. The shared guard also covers qApp shutting down before
    // the completion event; no QObject pointer crosses into the worker.
    struct PreviewTempCleanup {
        QString path;
        bool handedOff = false;
        ~PreviewTempCleanup() { if (!handedOff) QFile::remove(path); }
    };
    auto cleanup = std::make_shared<PreviewTempCleanup>();
    cleanup->path = tmp;
    auto *watcher = new QFutureWatcher<QPair<bool, QSize>>(qApp);
    QPointer<AppContext> self(this); // created, read and destroyed on the GUI thread
    connect(watcher, &QFutureWatcher<QPair<bool, QSize>>::finished, qApp,
            [watcher, self, cleanup, sourcePath] {
        const auto result = watcher->result();
        watcher->deleteLater();
        if (self) {
            cleanup->handedOff = result.first;
            self->finishOpenPreview(result.first, cleanup->path, result.second, sourcePath);
        }
    });
    watcher->setFuture(QtConcurrent::run([img, cleanup] {
        const bool ok = img.save(cleanup->path);
        // The capture can contain a password/bank page/private chat; /tmp is
        // world-listable, so lock the file to the owner (a UUID name is no
        // protection once the directory is listable).
        if (ok)
            QFile::setPermissions(cleanup->path,
                                  QFileDevice::ReadOwner | QFileDevice::WriteOwner);
        return qMakePair(ok, img.size());
    }));
    return true;
}

void AppContext::finishOpenPreview(bool saved, const QString &tmp, const QSize &imgSize,
                                   const QString &sourcePath)
{
    if (!saved || !m_engine) {
        QFile::remove(tmp);
        showToast(tr("Couldn't open preview"), true);
        return;
    }
    QQmlComponent component(m_engine, QUrl(QStringLiteral("qrc:/qt/qml/Unisic/qml/PreviewWindow.qml")));
    if (component.isError()) {
        reportBrokenWindow(component);
        QFile::remove(tmp);
        return;
    }
    // Create the controller BEFORE the component so QML resolves `previewCtl`
    // to the real object at bind time (a late setContextProperty wouldn't reach
    // handlers reliably - that left move/close as no-ops).
    auto *ctl = new PreviewController(m_layerShellAvailable, this);
    auto *ctx = new QQmlContext(m_engine->rootContext(), this);
    ctx->setContextProperty(QStringLiteral("previewImagePath"), QUrl::fromLocalFile(tmp).toString());
    ctx->setContextProperty(QStringLiteral("previewImageSize"), imgSize);
    ctx->setContextProperty(QStringLiteral("previewSourcePath"), sourcePath);
    ctx->setContextProperty(QStringLiteral("previewCtl"), ctl);
    QObject *obj = component.create(ctx);
    if (auto *win = qobject_cast<QQuickWindow *>(obj)) {
        ctx->setParent(win);
        ctl->setParent(win);
        ctl->setWindow(win);
        m_lastPreview = ctl;
        // Bind the surface to the monitor the user is working on BEFORE the
        // layer-shell configure - without this the fullscreen preview surface
        // lands on whatever output the compositor defaults to (usually the
        // primary), not the one the capture was taken/clicked on. Same rule as
        // LayerShellNotifier: the cursor's screen is the working screen.
        if (QScreen *s = QGuiApplication::screenAt(QCursor::pos()))
            win->setScreen(s);
        ctl->attach();   // configure layer-shell / flags before the window shows
        connect(win, &QQuickWindow::visibleChanged, win, [win, tmp, ctl](bool v) {
            if (!v && !ctl->hopping()) { // a screen hop hides and re-shows
                QFile::remove(tmp);
                win->deleteLater();
            }
        });
        // Belt-and-braces for exit paths where visibleChanged(false) never
        // fires (deleteLater is idempotent-safe here: remove of a gone file).
        connect(win, &QObject::destroyed, qApp, [tmp] { QFile::remove(tmp); });
        if (m_smokeRunning)
            m_smokeWindows.append(win); // auto-closed by the smoke test's last step
        win->show();
        win->requestActivate();
        return;
    }
    delete obj;
    delete ctl;
    delete ctx; // parented to AppContext - would otherwise outlive every failure
    QFile::remove(tmp);
}

void AppContext::uploadFromNotification(CaptureNotification *n, const QImage &img, const QString &path,
                                        const QString &destination)
{
    QPointer<CaptureNotification> np(n);
    if (n)
        n->setUploading(true);
    // Said on the card AND as a toast: the card is what is on screen, the
    // toast is what an open main window shows.
    const auto failed = [this, np, destination](const QString &err) {
        showToast(destination.isEmpty() ? tr("Upload failed: %1").arg(err)
                                        : tr("Upload to %1 failed: %2").arg(destination, err),
                  true);
        if (np) np->setUploadFailed(err);
    };
    // A recording's card carries the POSTER FRAME as its image - uploading
    // that would ship a still PNG instead of the GIF/video. Upload the media
    // file itself, exactly like finishRecordingEntry's auto-upload does.
    if (n && n->kind() != QLatin1String("image") && !path.isEmpty()) {
        auto cb = [this, path, np, failed](const QString &url, const QString &del, const QString &err) {
            if (!err.isEmpty()) {
                failed(err);
                return;
            }
            m_history->setUrl(path, url, del);
            afterUploadActions(url);
            if (np) np->setUrl(url);
        };
        const quint64 job = destination.isEmpty() ? m_uploads->uploadFile(path, cb)
                                                  : m_uploads->uploadFileTo({destination}, path, cb);
        if (np && np->uploading())
            np->setUploadJob(job);
        return;
    }
    const QString upFmt = uploadImageFormat();
    const QString baseName = path.isEmpty() ? makeFileName() : QFileInfo(path).fileName();
    // Same off-thread encode + conditional image retention as finishCapture.
    encodeImageAsync(img, [this, path, np, baseName, upFmt, destination, failed,
                           img = path.isEmpty() ? img : QImage()](const QByteArray &data, const QString &mime) {
        const QString fileName =
            upFmt.isEmpty() ? baseName
                            : FilenameTemplate::withExtension(
                                  baseName, FilenameTemplate::extensionForMime(mime));
        auto cb = [this, img, path, np, failed](const QString &url, const QString &del, const QString &err) {
            if (!err.isEmpty()) {
                failed(err);
                return;
            }
            if (!path.isEmpty())
                m_history->setUrl(path, url, del);
            // Unsaved capture: finishCapture already added a pathless
            // entry for it - attach the URL to exactly that entry (by the
            // card's history id). Fallback add only if it was evicted.
            else if (!np || !m_history->setUrlById(np->historyId(), url, del))
                m_history->addEntry({}, img, QStringLiteral("image"), url, del);
            afterUploadActions(url);
            if (np) np->setUrl(url);
        };
        const quint64 job = destination.isEmpty()
                                ? m_uploads->uploadData(data, fileName, mime, cb)
                                : m_uploads->uploadDataTo({destination}, data, fileName, mime, cb);
        if (np && np->uploading())
            np->setUploadJob(job);
    }, upFmt);
}

CaptureNotification *AppContext::showCaptureNotification(const QImage &img, const QString &path,
                                                         const QString &kind, bool inhibited,
                                                         const QVariantMap &overrides)
{
    // The master "Show notifications" switch promises complete silence - it
    // must cover capture cards (layer-shell AND native) exactly like toasts.
    // showCapturePopup only selects the STYLE: on = the stylized layer-shell
    // card (when the compositor supports it), off/unsupported = a native
    // desktop notification. It is no longer a second silence switch.
    if (!m_settings->showNotifications())
        return nullptr;
    // A real desktop notification (org.freedesktop.Notifications) with an inline
    // thumbnail and Open/Copy/Upload/Delete action buttons. The notification
    // server draws it, so it is always above other windows on every desktop -
    // unlike the old client-drawn fullscreen card, which Wayland would not keep
    // on top (a click elsewhere raised another window over it). The notifier
    // owns the returned object; callers may still poke its upload state.
    auto *notif = new CaptureNotification(this, img, path, kind, nullptr);
    // Clear the pointer BEFORE emitting closeRequested: both hosts close
    // asynchronously, and a rapid third capture must address the new card, not
    // send another close command to the one already retiring.
    const auto retireActivePopup = [this] {
        QPointer<CaptureNotification> previous = m_activePopupNotif;
        m_activePopupNotif.clear();
        if (previous)
            previous->dismiss();
    };
    if (m_layerNotifier && m_settings->showCapturePopup()) {
        // The layer card draws above everything. Only when the user opted in
        // (muteOnFullscreen) do we honour KDE's inhibition - which conflates a
        // fullscreen app, Do-Not-Disturb, AND stuck third-party inhibitors, so
        // auto-suppressing by default wrongly killed the user's own capture
        // feedback. Sampled when THIS capture began (before our own overlay).
        if (inhibited && m_settings->muteOnFullscreen()) {
            notif->deleteLater();
            return nullptr;
        }
        retireActivePopup();
        m_activePopupNotif = notif;
        m_layerNotifier->show(notif, overrides); // on-top custom card (layer-shell)
        return notif;
    }
    // GNOME/mutter (no layer-shell): the SAME styled NotificationPopup.qml rides
    // an XWayland override-redirect helper - the Steam-style toast, and the only
    // surface mutter keeps above everything. A plain Wayland window cannot be
    // placed by its own client, and the fullscreen-and-mask trick that works for
    // the capture overlay renders BLACK here: mutter unredirects fullscreen
    // surfaces, so their transparency is never composited.
    // showNotificationHelper owns `notif` for the card's lifetime.
    if (capNotificationHelper() && m_settings->showCapturePopup()) {
        if (inhibited && m_settings->muteOnFullscreen()) {
            notif->deleteLater();
            return nullptr;
        }
        retireActivePopup();
        if (showNotificationHelper(notif, overrides)) {
            m_activePopupNotif = notif;
            return notif;
        }
        // Could not spawn the helper → fall through to the native notification.
    }
    // A setting change or helper failure may route the newest capture through
    // the native server. Do not leave an older stylized card beside it.
    retireActivePopup();
    m_notifier->show(notif);          // native desktop notification
    return notif;
}

void AppContext::scheduleMemoryTrim()
{
#if defined(__GLIBC__)
    if (!m_trimTimer) {
        m_trimTimer = new QTimer(this);
        m_trimTimer->setSingleShot(true);
        m_trimTimer->setInterval(4000); // debounce bursts of captures
        connect(m_trimTimer, &QTimer::timeout, this, [] { malloc_trim(0); });
    }
    m_trimTimer->start();
#endif
}

QString AppContext::saveImageAuto(const QImage &img, const QString &fileName,
                                  bool allowAutoConvert)
{
    QString dir = m_settings->saveDirectory();
    // Optional per-month subfolders (yyyy-MM) keep a busy screenshots folder
    // tidy. saveImageTo mkpath()s the directory, so no separate mkdir here.
    if (m_settings->dateSubfolders())
        dir += QLatin1Char('/')
             + QDateTime::currentDateTime().toString(QStringLiteral("yyyy-MM"));
    return saveImageTo(img, dir, fileName, allowAutoConvert);
}

QString AppContext::makeFileName(const QString &formatOverride) const
{
    return FilenameTemplate::expand(m_settings->filenameTemplate(),
                                    m_settings->filenameCounter(),
                                    QDateTime::currentDateTime())
           + QLatin1Char('.')
           + FilenameTemplate::extensionFor(formatOverride.isEmpty()
                                                ? m_settings->imageFormat()
                                                : formatOverride);
}

QString AppContext::convertFileTo(const QString &path, const QString &format)
{
    const QString target = FilenameTemplate::extensionFor(format);
    const QFileInfo fi(path);
    if (!fi.exists()) {
        showToast(tr("Can't find %1").arg(fi.fileName()), true);
        return {};
    }
    if (FilenameTemplate::sameFormat(fi.suffix(), target)) {
        showToast(tr("Already a %1 file").arg(target.toUpper()));
        return {};
    }
    QImageReader reader(path);
    reader.setAutoTransform(true);
    // An animated source has more frames than any of these formats can hold,
    // and read() would quietly hand back frame one. Say no instead of throwing
    // the rest of the animation away on the user's behalf.
    if (reader.imageCount() > 1) {
        showToast(tr("%1 is animated. Trim it instead").arg(fi.fileName()), true);
        return {};
    }
    const QImage img = reader.read();
    if (img.isNull()) {
        showToast(tr("Can't read %1").arg(fi.fileName()), true);
        return {};
    }
    // Beside the original and under its own name, not the capture template's:
    // a converted file that answers to a different date than the shot it came
    // from is a file nobody can pair back up. saveImageTo picks the encoder off
    // the extension, de-duplicates the name, and turns a GIF with no ffmpeg
    // into a PNG with a toast - all of which is wanted here unchanged. The
    // over-size rule is NOT: this format is the one the user just clicked.
    const QString out = saveImageTo(img, fi.absolutePath(),
                                    fi.completeBaseName() + QLatin1Char('.') + target,
                                    /*allowAutoConvert=*/false);
    if (out.isEmpty()) {
        showToast(tr("Couldn't convert %1").arg(fi.fileName()), true);
        return {};
    }
    // A genuinely new file on disk earns its own tile - unlike an upload, which
    // is the same file gaining a link.
    m_history->addEntry(out, img, QStringLiteral("image"));
    showToast(tr("Saved %1").arg(QFileInfo(out).fileName()));
    return out;
}

QString AppContext::filenamePreview() const
{
    return makeFileName();
}

QVariantMap AppContext::filenameHelp() const
{
    return FilenameTemplate::help();
}

void AppContext::encodeImageAsync(const QImage &img,
                                  std::function<void(const QByteArray &, const QString &)> done,
                                  const QString &formatOverride)
{
    // Snapshot the settings on the GUI thread; the worker must not touch them.
    const QString fmt = formatOverride.isEmpty() ? m_settings->imageFormat().toLower()
                                                  : formatOverride.toLower();
    const int q = qBound(1, m_settings->imageQuality(), 100);
    auto *watcher = new QFutureWatcher<ImageEncode::Result>(this);
    connect(watcher, &QFutureWatcher<ImageEncode::Result>::finished, this,
            [watcher, done = std::move(done)] {
        const ImageEncode::Result encoded = watcher->result();
        watcher->deleteLater();
        done(encoded.bytes, encoded.mime);
    });
    watcher->setFuture(QtConcurrent::run([img, fmt, q] {
        // Same encoder the save path uses, so the uploaded bytes and the file on
        // disk can never be two different pictures. Its GIF branch blocks on
        // ffmpeg, which is exactly why this runs on a pool thread.
        return ImageEncode::encode(img, fmt, q);
    }));
}

QString AppContext::uploadImageFormat() const
{
    const QString fmt = m_settings->uploadFormat().trimmed().toLower();
    // "" and "same" both mean "whatever the save format is" - the combo stores
    // the empty string, the second spelling only guards a hand-edited config.
    if (fmt.isEmpty() || fmt == QLatin1String("same"))
        return {};
    return FilenameTemplate::extensionFor(fmt);
}

QString AppContext::autoConvertIfLarge(const QString &path, const QImage &img)
{
    if (!m_settings->autoConvertLarge() || path.isEmpty())
        return path;
    const QString target = FilenameTemplate::extensionFor(m_settings->autoConvertFormat());
    if (FilenameTemplate::sameFormat(QFileInfo(path).suffix(), target))
        return path;
    // MB as the user means it on a file listing: 1 MB = 1024 KB.
    const qint64 limit = qint64(qMax(1, m_settings->autoConvertOverMb())) * 1024 * 1024;
    const qint64 size = QFileInfo(path).size();
    if (size <= limit)
        return path;

    const ImageEncode::Result enc = ImageEncode::encode(img, target, m_settings->imageQuality());
    // Two ways to end up not converting, and both keep the file that already
    // exists: nothing came back (no ffmpeg for a GIF target, a refused encoder),
    // or the "smaller" format came out bigger, which a lossless-to-PNG target or
    // a screenshot of flat UI colours can absolutely do. A rule whose whole
    // purpose is a smaller file must never be allowed to produce a larger one.
    if (!enc.ok() || enc.format != target || enc.bytes.size() >= size)
        return path;

    const QFileInfo fi(path);
    QString out = fi.absolutePath() + QLatin1Char('/')
                  + FilenameTemplate::withExtension(fi.fileName(), target);
    for (int n = 1; QFile::exists(out); ++n)
        out = fi.absolutePath() + QLatin1Char('/') + fi.completeBaseName()
              + QStringLiteral("-%1.").arg(n) + target;
    QFile f(out);
    bool ok = f.open(QIODevice::WriteOnly) && f.write(enc.bytes) == enc.bytes.size();
    ok = f.flush() && ok; // a short write on a full disk must not read as saved
    f.close();
    if (!ok) {
        QFile::remove(out);
        return path; // the original is still there and still correct
    }
    // Only now is the original expendable. Removing it first would risk having
    // neither file if the write above failed.
    QFile::remove(path);
    // formattedDataSize, not a raw byte count: this sentence is the only proof
    // the user gets that the rule earned its keep, and "8,1 MiB instead of
    // 26,4 MiB" says that where "8493021" does not.
    showToast(tr("Over %1 MB, so it was converted to %2 (%3 instead of %4)")
                  .arg(m_settings->autoConvertOverMb())
                  .arg(target.toUpper(),
                       QLocale().formattedDataSize(enc.bytes.size(), 1),
                       QLocale().formattedDataSize(size, 1)));
    return out;
}

bool AppContext::overwriteImageFile(const QImage &img, const QString &path)
{
    if (path.isEmpty() || img.isNull())
        return false;
    const QString ext = QFileInfo(path).suffix();
    const ImageEncode::Result enc = ImageEncode::encode(img, ext, m_settings->imageQuality());
    // The file keeps its name, so a format the encoder had to swap out cannot
    // be written here at all - the bytes would not match the extension. Say so
    // instead: "Save as" is the way to change format, and it makes a new file.
    if (!enc.ok() || enc.format != FilenameTemplate::extensionFor(ext)) {
        showToast(enc.fallbackReason == QLatin1String("gif")
                      ? tr("GIF needs ffmpeg. Use Save as to write another format")
                      : tr("Can't write %1 back as %2. Use Save as")
                            .arg(QFileInfo(path).fileName(), ext.toUpper()),
                  true);
        return false;
    }
    // Written whole and only then swapped in: an interrupted write must not
    // leave the user's original file half-overwritten. QSaveFile is exactly
    // that, and it keeps the original's permissions.
    QSaveFile f(path);
    if (!f.open(QIODevice::WriteOnly)) {
        showToast(tr("Can't write %1").arg(QFileInfo(path).fileName()), true);
        return false;
    }
    f.write(enc.bytes);
    if (!f.commit()) {
        showToast(tr("Can't write %1").arg(QFileInfo(path).fileName()), true);
        return false;
    }
    return true;
}

QString AppContext::saveImageExact(const QImage &img, const QString &targetPath,
                                   bool allowAutoConvert)
{
    if (targetPath.isEmpty() || img.isNull())
        return {};

    QString ext = QFileInfo(targetPath).suffix().toLower();
    if (ext != QLatin1String("png") && ext != QLatin1String("jpg")
        && ext != QLatin1String("jpeg") && ext != QLatin1String("webp")
        && ext != QLatin1String("gif")) {
        ext = m_settings->imageFormat().toLower();
    }

    QImage stripped;
    if (m_settings->stripMetadata() && img.depth() >= 24
        && (!img.textKeys().isEmpty() || img.dotsPerMeterX() != 0 || img.dotsPerMeterY() != 0))
        stripped = QImage(img.constBits(), img.width(), img.height(),
                          img.bytesPerLine(), img.format()).copy();
    const QImage &toSave = stripped.isNull() ? img : stripped;

    const ImageEncode::Result enc =
        ImageEncode::encode(toSave, ext, m_settings->imageQuality());
    if (!enc.ok())
        return {};
    if (enc.fallbackReason == QLatin1String("alpha"))
        showToast(tr("Saved as PNG to keep transparency"));
    else if (enc.fallbackReason == QLatin1String("gif"))
        showToast(tr("GIF needs ffmpeg. Saved as PNG"));
    else if (enc.fallbackReason == QLatin1String("encoder"))
        showToast(tr("%1 could not hold this image. Saved as PNG").arg(ext.toUpper()));

    QString finalPath = targetPath;
    const QString targetExt = QFileInfo(targetPath).suffix();
    if (targetExt.isEmpty()) {
        finalPath += QLatin1Char('.') + enc.format;
    } else if (!FilenameTemplate::sameFormat(targetExt, enc.format)) {
        finalPath = QFileInfo(targetPath).path() + QLatin1Char('/')
                  + QFileInfo(targetPath).completeBaseName() + QLatin1Char('.') + enc.format;
    }
    // The save dialog / --output already settled whether targetPath may be
    // replaced. A path the encode changed (no suffix typed, or JPEG -> PNG for
    // alpha) was never shown to anyone, and QSaveFile would swap a same-named
    // file in without a word - dedupe it the way saveImageTo does.
    if (finalPath != targetPath) {
        const QFileInfo fi(finalPath);
        for (int n = 1; QFile::exists(finalPath); ++n)
            finalPath = fi.absolutePath() + QLatin1Char('/') + fi.completeBaseName()
                        + QStringLiteral("-%1.").arg(n) + fi.suffix();
    }

    QDir().mkpath(QFileInfo(finalPath).absolutePath());

    QSaveFile f(finalPath);
    if (!f.open(QIODevice::WriteOnly)) {
        showToast(tr("Can't write %1").arg(QFileInfo(finalPath).fileName()), true);
        return {};
    }
    f.write(enc.bytes);
    if (!f.commit()) {
        showToast(tr("Can't write %1").arg(QFileInfo(finalPath).fileName()), true);
        return {};
    }

    if (allowAutoConvert)
        finalPath = autoConvertIfLarge(finalPath, toSave);
    if (m_settings->openAfterSave())
        openFile(finalPath);
    return finalPath;
}

QString AppContext::saveImageTo(const QImage &img, const QString &dir, const QString &fileName,
                                bool allowAutoConvert)
{
    if (dir.isEmpty() || img.isNull())
        return {};
    QDir().mkpath(dir);
    QString name = fileName.isEmpty() ? makeFileName() : fileName;

    QString fmt = QFileInfo(name).suffix().toLower();
    if (fmt != QLatin1String("png") && fmt != QLatin1String("jpg")
        && fmt != QLatin1String("jpeg") && fmt != QLatin1String("webp")
        && fmt != QLatin1String("gif"))
        fmt = m_settings->imageFormat().toLower();

    // Metadata strip: rebuild from raw pixels so the written file carries no
    // text chunks, description or DPI. Captures normally have NONE (built from
    // raw screen pixels), so skip the full-frame copy unless there is actually
    // something to strip - the editor or a loaded source can add text/DPI. Only
    // ≥24bpp (the capture formats); a rebuild would drop an indexed palette.
    // Before the encode, so what is stripped is what gets encoded.
    QImage stripped;
    if (m_settings->stripMetadata() && img.depth() >= 24
        && (!img.textKeys().isEmpty() || img.dotsPerMeterX() != 0 || img.dotsPerMeterY() != 0))
        stripped = QImage(img.constBits(), img.width(), img.height(),
                          img.bytesPerLine(), img.format()).copy();
    const QImage &toSave = stripped.isNull() ? img : stripped;

    // Encode FIRST, name second, and that order is the whole correctness rule
    // here. Two of the four formats can refuse: JPEG cannot hold the alpha a
    // transparent capture has, and GIF needs an ffmpeg that may not be
    // installed. Both fall back to PNG, so the extension is only known after
    // the encode - and it has to be known before the collision-dedup loop, or
    // two transparent saves in the same second (or a pre-existing same-named
    // .png) both pass the .jpg existence check and silently overwrite one
    // another. Cost: the bytes are a second copy of the picture (~5-10 MB for a
    // 4K PNG next to its 33 MB of pixels), freed as soon as they are written.
    const ImageEncode::Result enc =
        ImageEncode::encode(toSave, fmt, m_settings->imageQuality());
    if (!enc.ok())
        return {};
    if (enc.fallbackReason == QLatin1String("alpha"))
        showToast(tr("Saved as PNG to keep transparency"));
    else if (enc.fallbackReason == QLatin1String("gif"))
        showToast(tr("GIF needs ffmpeg. Saved as PNG"));
    else if (enc.fallbackReason == QLatin1String("encoder"))
        showToast(tr("%1 could not hold this image. Saved as PNG").arg(fmt.toUpper()));
    name = FilenameTemplate::withExtension(name, enc.format);

    QString path = dir + QLatin1Char('/') + name;
    const QFileInfo fi(name);
    for (int n = 1; QFile::exists(path); ++n)
        path = dir + QLatin1Char('/') + fi.completeBaseName()
               + QStringLiteral("-%1.").arg(n) + fi.suffix();

    QFile out(path);
    bool ok = out.open(QIODevice::WriteOnly) && out.write(enc.bytes) == enc.bytes.size();
    ok = out.flush() && ok; // a short write on a full disk must not read as saved
    out.close();
    if (!ok) {
        QFile::remove(path);
        return {};
    }
    // After the write, so the rule sees the real file size rather than an
    // estimate - and before openAfterSave, so what opens is the file that
    // survived.
    if (allowAutoConvert)
        path = autoConvertIfLarge(path, toSave);
    if (m_settings->openAfterSave())
        openFile(path);
    return path;
}

// Resolved once - the old `sh -c "command -v wl-copy"` was a blocking
// fork/exec on the GUI thread on the hot path of every capture.
static QString wlCopyPath()
{
    static const QString path = QStandardPaths::findExecutable(QStringLiteral("wl-copy"));
    return path;
}

static void spawnWlCopy(AppContext *app, const QString &wlCopy, const QStringList &args,
                        const QByteArray &payload)
{
    auto *proc = new QProcess(app);
    QObject::connect(proc, &QProcess::finished, proc, &QObject::deleteLater);
    // finished() never fires on FailedToStart - without this the process
    // object (holding the payload in its write buffer) lingers until exit.
    QObject::connect(proc, &QProcess::errorOccurred, proc, &QObject::deleteLater);
    proc->start(wlCopy, args);
    proc->write(payload);
    proc->closeWriteChannel();
}

void AppContext::copyImageToClipboard(const QImage &img)
{
    QGuiApplication::clipboard()->setImage(img);
    // On Plasma re-assert the image through KSystemClipboard WITH the history
    // hint (above). data-control also sets the selection without a focused
    // window, so this alone is reliable - no wl-copy mirror needed here.
    if (auto *bus = QDBusConnection::sessionBus().interface();
        bus && bus->isServiceRegistered(QStringLiteral("org.kde.KWin"))) {
        KSystemClipboard::instance()->setMimeData(makeForceImageMime(img),
                                                  QClipboard::Clipboard);
        ++m_clipboardSeq; // a stale deferred wl-copy mirror must not clobber this
        return;
    }
    // Wayland: clipboard offers can be lost when no window has focus.
    // wl-copy (if present) makes it stick regardless. NOT under XWayland:
    // there Qt owns the X11 CLIPBOARD while wl-copy would set a second,
    // separate Wayland selection - two clipboards fighting.
    if (!QGuiApplication::platformName().startsWith(QLatin1String("wayland")))
        return; // includes "wayland-egl"; excludes xcb/XWayland
    const QString wlCopy = wlCopyPath();
    if (wlCopy.isEmpty())
        return;
    // PNG-encoding a 4K capture takes 100+ ms - keep it off the GUI thread.
    // QImage is implicitly shared and the worker only reads its copy.
    // The deferred wl-copy must not land STALE: two rapid captures can finish
    // encoding out of order, and the user may copy something else during the
    // encode - only the newest copy request may take the Wayland selection
    // (all m_clipboardSeq writers run on the GUI thread; no atomics needed).
    const quint64 seq = ++m_clipboardSeq;
    auto *watcher = new QFutureWatcher<QByteArray>(this);
    connect(watcher, &QFutureWatcher<QByteArray>::finished, this,
            [this, watcher, wlCopy, seq] {
        const QByteArray png = watcher->result();
        watcher->deleteLater();
        // QProcess stays on the GUI thread, and only the newest copy request
        // may take the Wayland selection.
        if (m_clipboardSeq == seq)
            spawnWlCopy(this, wlCopy,
                        {QStringLiteral("--type"), QStringLiteral("image/png")}, png);
    });
    watcher->setFuture(QtConcurrent::run([img] {
        QByteArray png;
        QBuffer buf(&png);
        buf.open(QIODevice::WriteOnly);
        img.save(&buf, "PNG");
        return png;
    }));
}

void AppContext::copyText(const QString &text)
{
    QGuiApplication::clipboard()->setText(text);
    if (!QGuiApplication::platformName().startsWith(QLatin1String("wayland")))
        return;
    ++m_clipboardSeq; // a newer text copy invalidates any in-flight image mirror
    const QString wlCopy = wlCopyPath();
    if (!wlCopy.isEmpty()) {
        auto *proc = new QProcess(this);
        connect(proc, &QProcess::finished, proc, &QObject::deleteLater);
        connect(proc, &QProcess::errorOccurred, proc, &QObject::deleteLater);
        proc->start(wlCopy, {});
        proc->write(text.toUtf8());
        proc->closeWriteChannel();
    }
}

// A recording goes on the clipboard as the FILE, the offer a file manager's
// Copy makes: a file manager or chat pastes it as the file, a text field gets
// the path. Never the bytes: a long GIF or MP4 would then sit whole in memory
// for as long as it is on the clipboard.
void AppContext::copyFileToClipboard(const QString &path)
{
    // Local first, so a synchronous read (X11, the smoke test) sees it; then
    // the same KWin re-assert copyImageToClipboard does, which lands without a
    // focused window - the case at the end of every recording.
    QGuiApplication::clipboard()->setMimeData(makeFileMime(path));
    ++m_clipboardSeq; // a stale deferred image mirror must not clobber this
    if (auto *bus = QDBusConnection::sessionBus().interface();
        bus && bus->isServiceRegistered(QStringLiteral("org.kde.KWin"))) {
        KSystemClipboard::instance()->setMimeData(makeFileMime(path), QClipboard::Clipboard);
        return;
    }
    if (!QGuiApplication::platformName().startsWith(QLatin1String("wayland")))
        return;
    if (const QString wlCopy = wlCopyPath(); !wlCopy.isEmpty())
        spawnWlCopy(this, wlCopy, {QStringLiteral("--type"), QStringLiteral("text/uri-list")},
                    QUrl::fromLocalFile(path).toEncoded() + "\r\n");
}

void AppContext::showQr(const QString &text)
{
    if (text.trimmed().isEmpty()) {
        showToast(tr("Nothing to turn into a QR code"), true);
        return;
    }
    if (const qsizetype bytes = text.toUtf8().size(); bytes > kQrMaxBytes) {
        showToast(tr("Too long for a QR code: %1 bytes, at most %2").arg(bytes).arg(kQrMaxBytes), true);
        return;
    }
    const QImage qr = qrPreviewImage(text);
    if (qr.isNull()) {
        // zxing-cpp is always linked in, so a null image can only be the encoder
        // refusing this payload (too long, or an unencodable byte sequence).
        showToast(tr("Could not create QR code"), true);
        return;
    }
    if (openPreview(qr))
        showToast(tr("QR code preview"));
}

void AppContext::copyImageAs(const QImage &img, const QString &filePath, const QString &url,
                             const QString &format, std::function<void(bool)> done)
{
    const auto copied = [this, done](const QString &text) {
        copyText(text);
        showToast(tr("Copied to clipboard"));
        if (done)
            done(true);
    };
    const auto failed = [this, done](const QString &reason) {
        showToast(reason, true);
        if (done)
            done(false);
    };

    if (format == QLatin1String("path") || format == QLatin1String("file")) {
        if (filePath.isEmpty()) {
            failed(tr("Save the capture first to copy its file path"));
            return;
        }
        if (format == QLatin1String("path")) {
            copied(filePath);
            return;
        }
        copyFileToClipboard(filePath);
        showToast(tr("Copied to clipboard"));
        if (done)
            done(true);
        return;
    }

    if (format == QLatin1String("markdown") || format == QLatin1String("html")) {
        // Prefer the public upload URL. A local file URI keeps the action useful
        // before upload too, while correctly escaping spaces and non-ASCII paths.
        const QString target = !url.isEmpty()
                               ? url : QUrl::fromLocalFile(filePath).toString(QUrl::FullyEncoded);
        if (target.isEmpty()) {
            failed(tr("Save or upload the capture first to copy it as a link"));
            return;
        }
        if (format == QLatin1String("markdown"))
            copied(QStringLiteral("![](%1)").arg(target));
        else
            copied(QStringLiteral("<img src=\"%1\" alt=\"\">").arg(target.toHtmlEscaped()));
        return;
    }

    failed(tr("Unknown copy format"));
}

// Editor flow: upload the composited image only (saving is a separate action).
// `historyId` is the entry this capture already owns (the editor knows it): the
// URL lands on THAT entry, so an uploaded capture stays one tile instead of
// splitting into "local file" + "uploaded link". 0 (a pasted/dropped image, the
// dev check) still makes a fresh entry, as does an entry evicted mid-transfer.
void AppContext::uploadImage(const QImage &img, UploadDone done, quint64 historyId)
{
    // The upload format is allowed to differ from the save format, so the name
    // is built from IT - a .png name on JPEG bytes is what an "unsupported
    // file type" from the server looks like an hour later.
    const QString upFmt = uploadImageFormat();
    const QString baseName = makeFileName(upFmt);
    encodeImageAsync(img, [this, img, baseName, done, historyId](const QByteArray &data, const QString &mime) {
        // The extension follows the bytes: the encoder can answer with a
        // different format than it was asked for, and the server is told the
        // truth either way.
        const QString fileName =
            FilenameTemplate::withExtension(baseName, FilenameTemplate::extensionForMime(mime));
        m_uploads->uploadData(data, fileName, mime,
            [this, img, done, historyId](const QString &url, const QString &del, const QString &err) {
                if (err.isEmpty()) {
                    if (!m_history->setUrlById(historyId, url, del))
                        m_history->addEntry({}, img, QStringLiteral("image"), url, del);
                    afterUploadActions(url);
                }
                if (done)
                    done(url, err);
            });
    }, upFmt);
}

void AppContext::openFile(const QString &path)
{
    QDesktopServices::openUrl(QUrl::fromLocalFile(path));
}

QString AppContext::fileDragUri(const QString &path) const
{
    if (path.isEmpty())
        return QString();
    // FullyEncoded: a bare "file:///a b.png" is rejected/truncated by many
    // drop targets - spaces must arrive as %20 in the uri-list.
    return QUrl::fromLocalFile(path).toString(QUrl::FullyEncoded);
}

void AppContext::openDirectory(const QString &path)
{
    const QString dir = path.isEmpty() ? m_settings->saveDirectory() : path;
    // On a fresh profile nothing has saved yet, so the default save dir may
    // not exist (defaultSaveDir deliberately has no mkpath side effect).
    QDir().mkpath(dir);
    QDesktopServices::openUrl(QUrl::fromLocalFile(dir));
}

void AppContext::showWelcome()
{
    emit showWelcomeRequested();
}

QSize AppContext::notifCardSize(const QString &style) const
{
    return NotifCard::sizeForStyle(style);
}

// --------------------------------------------------------- export / import

void AppContext::exportSettingsDialog()
{
    // Native picker: QFileDialog with the platform theme (KDE plasma-integration
    // / the portal on other DEs) is the desktop's own file dialog - the QML
    // FileDialog fell back to the Basic-styled Qt Quick dialog here.
    const QString path = QFileDialog::getSaveFileName(
        nullptr, tr("Export Unisic settings"),
        QDir::homePath() + QStringLiteral("/unisic-settings.json"),
        tr("Unisic settings (*.json)"));
    if (path.isEmpty())
        return; // cancelled
    const QString err = exportSettings(QUrl::fromLocalFile(path));
    showToast(err.isEmpty() ? tr("Settings exported") : err, !err.isEmpty());
}

void AppContext::importSettingsDialog()
{
    const QString path = QFileDialog::getOpenFileName(
        nullptr, tr("Import Unisic settings"), QDir::homePath(),
        tr("Unisic settings (*.json)"));
    if (path.isEmpty())
        return; // cancelled
    const QString err = importSettings(QUrl::fromLocalFile(path));
    showToast(err.isEmpty() ? tr("Settings imported") : err, !err.isEmpty());
}

void AppContext::exportEntriesToZipDialog(const QVariantList &ids)
{
    // Resolve the selection to on-disk files first, so a save dialog only opens
    // when there is actually something to archive (mirrors the Copy-paths guard).
    QStringList files;
    for (const QVariant &v : ids) {
        const QVariantMap e = m_history->entryById(v.toULongLong());
        const QString fp = e.value(QStringLiteral("filePath")).toString();
        if (!fp.isEmpty() && QFileInfo::exists(fp))
            files << fp;
    }
    if (files.isEmpty()) {
        showToast(tr("None of the selected captures are saved on disk."), true);
        return;
    }
    const QString path = QFileDialog::getSaveFileName(
        nullptr, tr("Export captures to ZIP"),
        QDir::homePath() + QStringLiteral("/unisic-captures.zip"),
        tr("ZIP archive (*.zip)"));
    if (path.isEmpty())
        return; // cancelled
    showToast(tr("Exporting %1 captures…").arg(files.size()));
    exportFilesToZip(files, path); // default reporting toasts the outcome
}

void AppContext::exportFilesToZip(const QStringList &files, const QString &destPath,
                                  std::function<void(bool, const QString &)> done)
{
    auto report = [this, done](bool ok, const QString &msg) {
        if (done)
            done(ok, msg);
        else
            showToast(msg, !ok);
    };

    const QString unavailable = zipUnavailableReason();
    if (!unavailable.isEmpty()) {
        report(false, unavailable);
        return;
    }

    QStringList real;
    for (const QString &f : files)
        if (!f.isEmpty() && QFileInfo::exists(f))
            real << f;
    if (real.isEmpty()) {
        report(false, tr("None of the selected captures are saved on disk."));
        return;
    }

    QString dest = destPath;
    if (!dest.endsWith(QLatin1String(".zip"), Qt::CaseInsensitive))
        dest += QLatin1String(".zip");

    // Unique names inside the archive. Duplicate basenames (e.g. two imported
    // files called screenshot.png) would otherwise overwrite each other; the
    // comparison ignores case because Windows and macOS unpack Shot.png and
    // shot.png onto the same file.
    QList<QPair<QString, QString>> members; // (name in the archive, file on disk)
    QSet<QString> used;
    for (const QString &f : real) {
        const QFileInfo fi(f);
        const QString base = fi.completeBaseName();
        const QString suf = fi.suffix();
        QString name = fi.fileName();
        for (int n = 2; used.contains(name.toCaseFolded()); ++n)
            name = suf.isEmpty() ? QStringLiteral("%1-%2").arg(base).arg(n)
                                 : QStringLiteral("%1-%2.%3").arg(base).arg(n).arg(suf);
        used.insert(name.toCaseFolded());
        members.append({name, f});
    }

    const int count = members.size();
    writeZip(members, dest, [this, dest, count, report](bool ok, const QString &failure) {
        if (ok)
            report(true, tr("Exported %1 captures to %2")
                             .arg(count)
                             .arg(QDir::toNativeSeparators(dest)));
        else
            report(false, failure);
    });
}

QString AppContext::exportSettings(const QUrl &file)
{
    QString path = file.isLocalFile() ? file.toLocalFile() : file.toString();
    if (path.isEmpty())
        return tr("No file selected");
    if (!path.endsWith(QLatin1String(".json"), Qt::CaseInsensitive))
        path += QLatin1String(".json");

    // Export the full *effective* configuration (defaults included) so the
    // file reproduces this setup on any machine.
    QJsonObject s;
    const QMetaObject *mo = m_settings->metaObject();
    for (int i = mo->propertyOffset(); i < mo->propertyCount(); ++i) {
        const QMetaProperty p = mo->property(i);
        // Read-only properties (build facts, and the bounds the UI reads) are
        // not configuration: importing them writes nothing, so exporting them
        // only puts keys in the file that cannot come back out of it.
        if (!p.isWritable())
            continue;
        s.insert(QString::fromLatin1(p.name()), QJsonValue::fromVariant(p.read(m_settings)));
    }

    // The selected UI theme lives in ThemeController (key ui/theme), not in
    // Settings, so include it explicitly.
    if (auto *tc = ThemeController::instance())
        s.insert(QStringLiteral("themeName"), tc->themeName());

    const QJsonObject root{
        {QStringLiteral("app"), QStringLiteral("unisic")},
        {QStringLiteral("version"), 1},
        {QStringLiteral("settings"), s},
        {QStringLiteral("destinations"), m_uploads->destinationsJson()},
    };
    QFile f(path);
    if (!f.open(QIODevice::WriteOnly | QIODevice::Truncate))
        return tr("Cannot write %1").arg(path);
    // The export embeds destination secrets (SFTP passwords, API keys) - lock it
    // to the owner before any bytes land (the CLI --export-settings path can
    // target a world-readable /tmp).
    f.setPermissions(QFileDevice::ReadOwner | QFileDevice::WriteOwner);
    // Verify the write really landed: a silent partial write (disk full, quota,
    // an unplugged USB/fuse target) must not be reported as a successful backup.
    const QByteArray json = QJsonDocument(root).toJson(QJsonDocument::Indented);
    if (f.write(json) != json.size() || !f.flush() || f.error() != QFileDevice::NoError) {
        f.close();
        QFile::remove(path); // don't leave a truncated secrets file behind
        return tr("Cannot write %1").arg(path);
    }
    f.close();
    showToast(tr("Settings exported to %1").arg(path));
    return {};
}

QString AppContext::importSettings(const QUrl &file)
{
    const QString path = file.isLocalFile() ? file.toLocalFile() : file.toString();
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return tr("Cannot read %1").arg(path);
    const QJsonObject root = QJsonDocument::fromJson(f.readAll()).object();
    if (root.value(QStringLiteral("app")).toString() != QLatin1String("unisic"))
        return tr("Not a Unisic settings file");

    const QJsonObject s = root.value(QStringLiteral("settings")).toObject();
    const QMetaObject *mo = m_settings->metaObject();
    const bool actionArmedBefore = m_settings->externalActionEnabled();
    const QString actionCommandBefore = m_settings->externalActionCommand();
    for (auto it = s.begin(); it != s.end(); ++it) {
        if (it.key() == QLatin1String("themeName")) {
            if (auto *tc = ThemeController::instance())
                tc->setThemeName(it.value().toString());
            continue;
        }
        const int idx = mo->indexOfProperty(it.key().toLatin1().constData());
        if (idx >= mo->propertyOffset())
            mo->property(idx).write(m_settings, it.value().toVariant());
        else if (it.key().contains(QLatin1Char('/'))) {
            QString k = it.key(); // legacy raw keys
            // Old exports kept General-tab keys in a "general" group - that
            // group name breaks INI round-trips (see Settings ctor migration);
            // fold to the top-level key it lives at now.
            if (k.startsWith(QLatin1String("general/")) || k.startsWith(QLatin1String("General/")))
                k = k.mid(k.indexOf(QLatin1Char('/')) + 1);
            m_settings->raw()->setValue(k, it.value().toVariant());
        }
    }
    m_settings->raw()->sync();

    // The after-capture command runs a program on every capture, so a settings
    // file from somebody else must not be able to switch it on, nor to swap the
    // command under an action that is already on - by property name or by the
    // legacy raw "actions/*" keys. The file may still turn it off, and a backup
    // keeps its command; the user reviews it and flips the switch themselves.
    bool actionDisarmed = false;
    if (m_settings->externalActionEnabled()
        && (!actionArmedBefore || m_settings->externalActionCommand() != actionCommandBefore)) {
        m_settings->setExternalActionEnabled(false);
        actionDisarmed = true;
    }

    if (root.value(QStringLiteral("destinations")).isArray())
        m_uploads->replaceAllDestinations(root.value(QStringLiteral("destinations")).toArray());

    m_settings->notifyAll();
    applyHotkeys();
    showToast(actionDisarmed
                  ? tr("Settings imported. The external action is off: check its command, then switch it on")
                  : tr("Settings imported"));
    return {};
}

// ---------------------------------------------------------------- shell

QVector<AppContext::HotkeyAction> AppContext::hotkeyActions() const
{
    return {
        {QStringLiteral("capture-fullscreen"), tr("Capture full screen"), m_settings->hotkeyFullScreen()},
        {QStringLiteral("capture-region"), tr("Capture region"), m_settings->hotkeyRegion()},
        {QStringLiteral("capture-scroll"), tr("Capture scrolling region"), m_settings->hotkeyScroll()},
        {QStringLiteral("capture-window"), tr("Capture active window"), m_settings->hotkeyWindow()},
        {QStringLiteral("record-gif"), tr("Record GIF (start/stop)"), m_settings->hotkeyGif()},
        {QStringLiteral("record-video"), tr("Record video (start/stop)"), m_settings->hotkeyRecord()},
        {QStringLiteral("ocr-region"), tr("OCR region (copy text)"), m_settings->hotkeyOcr()},
        {QStringLiteral("copy-last"), tr("Copy last capture"), m_settings->hotkeyCopyLast()},
        {QStringLiteral("instant-replay"), tr("Save clip (instant replay)"), m_settings->hotkeyInstantReplay()},
        {QStringLiteral("record-screen"), tr("Record video (full screen)"), m_settings->hotkeyRecordScreen()},
        {QStringLiteral("gif-screen"), tr("Record GIF (full screen)"), m_settings->hotkeyGifScreen()},
        {QStringLiteral("record-window"), tr("Record video (window)"), m_settings->hotkeyRecordWindow()},
        {QStringLiteral("pause-recording"), tr("Pause/resume recording"), m_settings->hotkeyPauseRecording()},
        {QStringLiteral("measure"), tr("Measure"), m_settings->hotkeyMeasure()},
        {QStringLiteral("edit-image"), tr("Edit an image"), m_settings->hotkeyEditImage()},
        {QStringLiteral("trim-video"), tr("Trim a video"), m_settings->hotkeyTrimVideo()},
        {QStringLiteral("upload-file"), tr("Upload a file…"), m_settings->hotkeyUploadFile()},
        {QStringLiteral("upload-clipboard"), tr("Upload clipboard"), m_settings->hotkeyUploadClipboard()},
        {QStringLiteral("qr-clipboard"), tr("QR code of copied text"), m_settings->hotkeyQrClipboard()},
        {QStringLiteral("replay-toggle"), tr("Instant replay on/off"), m_settings->hotkeyReplayToggle()},
    };
}

// The command a desktop custom shortcut runs: our own binary + `--hotkey <id>`,
// forwarded over the single-instance socket to a running Unisic. Both COSMIC
// (shlex) and the gsettings/xfconf command fields (g_shell_parse_argv) split
// the string, so shell-quote a binary path that carries anything special.
QString AppContext::hotkeyCommand(const QString &actionId) const
{
    QString bin = QCoreApplication::applicationFilePath();
    static const QRegularExpression unsafe(QStringLiteral("[^A-Za-z0-9_./:-]"));
    if (bin.contains(unsafe)) {
        bin.replace(QLatin1Char('\''), QLatin1String("'\\''"));
        bin = QLatin1Char('\'') + bin + QLatin1Char('\'');
    }
    return bin + QStringLiteral(" --hotkey ") + actionId;
}

QList<ShortcutBinder::Binding> AppContext::desktopShortcutBindings() const
{
    QList<ShortcutBinder::Binding> out;
    for (const HotkeyAction &a : hotkeyActions())
        out.append({a.id, a.name, a.keys, hotkeyCommand(a.id)});
    return out;
}

bool AppContext::desktopShortcutsAuto() const
{
    if (hotkeysAvailable())
        return false;
    return ShortcutBinder::autoInstallable(ShortcutBinder::detect());
}

QString AppContext::desktopShortcutName() const
{
    return ShortcutBinder::desktopName(ShortcutBinder::detect());
}

bool AppContext::installDesktopShortcuts()
{
    const ShortcutBinder::Backend b = ShortcutBinder::detect();
    if (!ShortcutBinder::autoInstallable(b)) {
        showToast(tr("This desktop can't be set up automatically - use the commands below."), true);
        return false;
    }
    const ShortcutBinder::Result r = ShortcutBinder::install(b, desktopShortcutBindings());
    if (!r.ok) {
        showToast(tr("Could not add shortcuts: %1").arg(r.error), true);
        return false;
    }
    m_settings->setDesktopShortcutsInstalled(true);
    QString msg = tr("Added %n shortcut(s) to %1", nullptr, r.written)
                      .arg(ShortcutBinder::desktopName(b));
    if (!r.skipped.isEmpty())
        msg += QLatin1Char(' ')
               + tr("(skipped, no mappable key: %1)").arg(r.skipped.join(QStringLiteral(", ")));
    // A custom shortcut loses to the desktop's own built-in one without a word
    // from either side, so this is the only chance to say why a key that was
    // just "added" does nothing. Important, so it shows even with toasts off.
    const bool clash = !r.taken.isEmpty();
    if (clash)
        msg += QLatin1Char(' ')
               + tr("%1 already uses these keys - change them in Hotkeys: %2")
                     .arg(ShortcutBinder::desktopName(b), r.taken.join(QStringLiteral(", ")));
    showToast(msg, clash);
    return true;
}

void AppContext::removeDesktopShortcuts()
{
    const ShortcutBinder::Backend b = ShortcutBinder::detect();
    const ShortcutBinder::Result r = ShortcutBinder::remove(b);
    if (!r.ok) {
        showToast(tr("Could not remove shortcuts: %1").arg(r.error), true);
    } else {
        m_settings->setDesktopShortcutsInstalled(false);
        showToast(tr("Removed Unisic shortcuts from %1").arg(ShortcutBinder::desktopName(b)));
    }
}

// Singularity regenerates ~/.config/labwc/rc.xml from its own template on login
// and on any shortcut edit - Unisic's injected keybinds do not survive
// (verified against dev.sinty.desktop.Shortcuts.WriteLabwcRcXml). While the
// app runs, a watcher puts them back; the immediate pass below covers the
// common case where the DE rewrote the store before Unisic started. Both are
// gated on the user having pressed "Add shortcuts" at least once (the
// persisted desktopShortcutsInstalled flag), so an explicit Remove sticks.
void AppContext::armDesktopShortcutReassert()
{
    const ShortcutBinder::Backend b = ShortcutBinder::detect();
    const QString path = ShortcutBinder::watchPath(b);
    if (path.isEmpty())
        return;

    const auto reassert = [this, b] {
        if (!m_settings->desktopShortcutsInstalled() || hotkeysAvailable())
            return;
        if (ShortcutBinder::present(b)) {
            m_shortcutReassertMisses = 0; // converged - the store kept our entries
            return;
        }
        // Give-up valve: convergence normally relies on the DE only
        // regenerating the store on login/edit. If a future Singularity starts
        // rewriting rc.xml in REACTION to foreign writes, this loop becomes a
        // 1 Hz file-rewrite war neither side can win - stop after a few
        // consecutive rounds instead of ping-ponging forever.
        constexpr int kReassertMissCap = 5;
        if (++m_shortcutReassertMisses > kReassertMissCap) {
            qWarning() << "Desktop shortcut re-assert: store wiped our entries"
                       << kReassertMissCap << "times in a row - giving up until the next launch";
            if (m_shortcutStoreWatcher) {
                m_shortcutStoreWatcher->deleteLater();
                m_shortcutStoreWatcher = nullptr;
            }
            return;
        }
        const ShortcutBinder::Result r = ShortcutBinder::install(b, desktopShortcutBindings());
        if (r.ok)
            qInfo() << "Re-asserted" << r.written << "desktop shortcuts in"
                    << ShortcutBinder::desktopName(b) << "(the desktop rewrote its store)";
        else if (!std::exchange(m_shortcutReassertFailShown, true))
            showToast(tr("Couldn't restore the Unisic shortcuts in %1: %2")
                          .arg(ShortcutBinder::desktopName(b), r.error), true);
        else
            qWarning() << "Desktop shortcut re-assert failed:" << r.error;
    };

    // The DE replaces the file by rename, which silently drops it from the
    // watcher - re-arm file AND dir on every pass (same rule as the theme
    // watcher). The dir watch also covers the file being briefly absent.
    m_shortcutStoreWatcher = new QFileSystemWatcher(this);
    const auto rearm = [this, path] {
        if (!m_shortcutStoreWatcher)
            return; // the give-up valve dropped the watcher; a queued debounce may still fire once
        if (QFile::exists(path) && !m_shortcutStoreWatcher->files().contains(path))
            m_shortcutStoreWatcher->addPath(path);
        const QString dir = QFileInfo(path).path();
        if (!m_shortcutStoreWatcher->directories().contains(dir))
            m_shortcutStoreWatcher->addPath(dir);
    };
    // Debounced: a regeneration fires several file+dir change signals in a
    // burst, and one pass right after it settles is enough.
    m_shortcutReassertDebounce = new QTimer(this);
    m_shortcutReassertDebounce->setSingleShot(true);
    m_shortcutReassertDebounce->setInterval(1000);
    connect(m_shortcutReassertDebounce, &QTimer::timeout, this, [rearm, reassert] {
        rearm();
        reassert();
    });
    const auto kick = [this](const QString &) { m_shortcutReassertDebounce->start(); };
    connect(m_shortcutStoreWatcher, &QFileSystemWatcher::fileChanged, this, kick);
    connect(m_shortcutStoreWatcher, &QFileSystemWatcher::directoryChanged, this, kick);
    rearm();
    reassert();
}

QString AppContext::desktopShortcutManualText() const
{
    return ShortcutBinder::manualText(ShortcutBinder::detect(), desktopShortcutBindings());
}

// Daemon-authoritative display: whatever key is ACTUALLY bound is what the
// settings UI must show - the stored string is just the app's last wish.
void AppContext::syncHotkeyFromDaemon(const QString &actionId, const QString &portable)
{
    // The daemon REORDERS alternate keys in its replies ("F9, Meta+F9" comes
    // back as "Meta+F9, F9"). A plain string compare in the setter would read
    // that as a KCM edit and persist it (with an immediate disk sync), flipping
    // the user's chip order right after they typed it. Compare set-wise and drop
    // pure reorders - only a genuine binding change should be stored.
    QString stored;
    for (const HotkeyAction &a : hotkeyActions())
        if (a.id == actionId) { stored = a.keys; break; }
    if (GlobalHotkeys::sameBinding(stored, portable))
        return;

    if (actionId == QLatin1String("capture-fullscreen")) m_settings->setHotkeyFullScreen(portable);
    else if (actionId == QLatin1String("capture-region")) m_settings->setHotkeyRegion(portable);
    else if (actionId == QLatin1String("capture-scroll")) m_settings->setHotkeyScroll(portable);
    else if (actionId == QLatin1String("capture-window")) m_settings->setHotkeyWindow(portable);
    else if (actionId == QLatin1String("record-gif")) m_settings->setHotkeyGif(portable);
    else if (actionId == QLatin1String("record-video")) m_settings->setHotkeyRecord(portable);
    else if (actionId == QLatin1String("ocr-region")) m_settings->setHotkeyOcr(portable);
    else if (actionId == QLatin1String("copy-last")) m_settings->setHotkeyCopyLast(portable);
    else if (actionId == QLatin1String("instant-replay")) m_settings->setHotkeyInstantReplay(portable);
    else if (actionId == QLatin1String("record-screen")) m_settings->setHotkeyRecordScreen(portable);
    else if (actionId == QLatin1String("gif-screen")) m_settings->setHotkeyGifScreen(portable);
    else if (actionId == QLatin1String("record-window")) m_settings->setHotkeyRecordWindow(portable);
    else if (actionId == QLatin1String("pause-recording")) m_settings->setHotkeyPauseRecording(portable);
    else if (actionId == QLatin1String("measure")) m_settings->setHotkeyMeasure(portable);
    else if (actionId == QLatin1String("edit-image")) m_settings->setHotkeyEditImage(portable);
    else if (actionId == QLatin1String("trim-video")) m_settings->setHotkeyTrimVideo(portable);
    else if (actionId == QLatin1String("upload-file")) m_settings->setHotkeyUploadFile(portable);
    else if (actionId == QLatin1String("upload-clipboard")) m_settings->setHotkeyUploadClipboard(portable);
    else if (actionId == QLatin1String("qr-clipboard")) m_settings->setHotkeyQrClipboard(portable);
    else if (actionId == QLatin1String("replay-toggle")) m_settings->setHotkeyReplayToggle(portable);
    else return;
    // Rare + important: flush so a SIGTERM/logout doesn't resurrect the stale key.
    m_settings->raw()->sync();
}

void AppContext::syncAllHotkeysFromDaemon()
{
    if (!m_hotkeys->available())
        return;
    const auto actions = hotkeyActions();
    for (const HotkeyAction &action : actions) {
        m_hotkeys->activeKeysAsync(
            action.id, this,
            [this, action](bool ok, const QList<int> &keys) {
                // A failed/timed-out query must not be mistaken for unbound;
                // that would wipe and persist the stored key.
                const QString actual = GlobalHotkeys::portableFromKeys(keys);
                if (ok && !GlobalHotkeys::sameBinding(actual, action.keys))
                    syncHotkeyFromDaemon(action.id, actual);
            });
    }
}

// Called once at startup (deferred past engine load): register each action +
// its default with autoloading so a key edited in KDE's Shortcuts KCM is
// honored, then pick the portal backend when KGlobalAccel isn't the answer.
void AppContext::defineHotkeys()
{
    // Stored bindings of the hotkeys removed in 0.7.4 - dead keys, drop them.
    m_settings->raw()->remove(QStringLiteral("hotkeys/screen"));
    m_settings->raw()->remove(QStringLiteral("hotkeys/recapture"));

    const QVector<HotkeyAction> acts = hotkeyActions();

    // X11 session: XGrabKey is the reliable global-hotkey path on non-KDE X11
    // (GNOME/Xorg, Xfce), and beats the flaky GlobalShortcuts portal there. On
    // KDE-X11 KGlobalAccel still owns hotkeys (handled by the branch below), but
    // UNISIC_HOTKEY_BACKEND=x11 forces this path for testing; =portal opts out.
    {
        const QString forced = qEnvironmentVariable("UNISIC_HOTKEY_BACKEND");
        const bool wantX11 = X11Hotkeys::isAvailable()
            && (forced == QLatin1String("x11")
                || (forced != QLatin1String("portal") && !m_hotkeys->available()));
        if (wantX11) {
            m_x11hotkeys = new X11Hotkeys(this);
            connect(m_x11hotkeys, &X11Hotkeys::activated, this, &AppContext::dispatchHotkey);
            m_hotkeyBackend = QStringLiteral(UNISIC_HOTKEY_NATIVE_BACKEND);
            bindX11Hotkeys();
            emit hotkeysAvailableChanged();
            return;
        }
    }

    if (m_hotkeys->available()) {
        m_hotkeyBackend = QStringLiteral("kglobalaccel");
        for (const HotkeyAction &a : acts)
            m_hotkeys->defineAction(a.id, a.name, a.keys);

        // Leftover from the abandoned one-time-heal scheme (see the verify
        // pass below, which now runs every launch).
        m_settings->raw()->remove(QStringLiteral("hotkeys/bootstrapped"));
        // Fixed emergency stop: ALWAYS Ctrl+Escape, not user-configurable.
        // Pushed with SetPresent|NoAutoloading on every startup, so even a KCM
        // edit is reverted at the next launch. Stock Plasma ships Ctrl+Esc
        // bound to "Show System Activity" - the daemon then refuses the grab.
        // Marked in hotkeyConflicts ("stop-recording") for the Hotkeys pane,
        // which names the owner (often Unisic's other build), not a toast on
        // every launch. Re-checked on acceptance too: the reply can accept a
        // key whose presses still resolve to another component.
        m_hotkeys->setShortcutAsync(
            QStringLiteral("stop-recording"), tr("Stop recording (emergency)"),
            QStringLiteral("Ctrl+Escape"), this, [this](bool accepted) {
                recheckHotkeyConflict(QStringLiteral("stop-recording"),
                                      GlobalHotkeys::keysFor(QStringLiteral("Ctrl+Escape")),
                                      !accepted);
                if (accepted)
                    return;
                qWarning() << "Ctrl+Escape emergency stop could not be bound (owned by another"
                              " component - on stock Plasma: Show System Activity)";
            });
#ifdef UNISIC_DEV_BUILD
        // Dev-only: F8 runs the smoke test. Fixed key (not user-configurable).
        m_hotkeys->setShortcutAsync(QStringLiteral("smoke-test"),
                                    tr("Developer smoke test"), QStringLiteral("F8"), this);
#endif
        // Upgrade path: older versions grabbed Ctrl+C for a 2s "quick-copy"
        // window (NoAutoloading), and a crash inside it left the grab bound
        // persistently. Release AND unregister the legacy action so a stale
        // grab can't hijack Ctrl+C and no phantom row lingers in the KCM.
        m_hotkeys->releaseShortcut(QStringLiteral("quick-copy"), tr("Copy last capture"));
        m_hotkeys->unregisterAction(QStringLiteral("quick-copy"));
        // Same for the quick-task chooser, dropped in 0.7.1: the tray menu
        // already offers every mode it did. Without this an upgraded install
        // keeps its Meta+Shift+Space grab (dead - nothing listens) and a
        // phantom KCM row for an action that no longer exists.
        m_hotkeys->releaseShortcut(QStringLiteral("quick-task"), tr("Open quick task chooser"));
        m_hotkeys->unregisterAction(QStringLiteral("quick-task"));
        // 0.7.4: screen-under-cursor and re-capture-last-region are no longer
        // hotkeys (the tray menu and CLI still expose both; the full-screen
        // scope preference and the persistent-region preference replace the
        // keys). Release + unregister so an upgraded install keeps no dead
        // grab and no phantom KCM row.
        m_hotkeys->releaseShortcut(QStringLiteral("capture-screen"), tr("Capture screen under cursor"));
        m_hotkeys->unregisterAction(QStringLiteral("capture-screen"));
        m_hotkeys->releaseShortcut(QStringLiteral("recapture-region"), tr("Re-capture last region"));
        m_hotkeys->unregisterAction(QStringLiteral("recapture-region"));
        // Purge any zombie component an OLDER binary registered under the
        // DESKTOP-file name (app.unisic.UnisicDev / app.unisic.Unisic) instead
        // of the fixed unique name. Such a duplicate still claims a key grab
        // (e.g. dev Meta+Shift+Q for capture-region) and routes presses to a
        // component this process never listens on, so the hotkey looked dead.
        // No-op when no such component exists (the normal case, incl. stable).
        m_hotkeys->cleanUpComponent(QGuiApplication::desktopFileName());
        // Verify + repair, EVERY launch, with real shortcutKeys queries - the
        // registration replies CANNOT be trusted for this: kglobalacceld
        // (observed live) answers an IsDefault setShortcut with the requested
        // keys even when it stored them into the default column only and the
        // ACTIVE binding stayed "none". That left every hotkey shown as
        // assigned in the UI yet silently dead until the user re-assigned
        // each one by hand. hotkeyBindStatusAsync asserts the stored key on any
        // action the daemon reports unbound, and syncs a KCM-edited key back
        // into the UI. A deliberate KCM unbind made while the app runs still
        // sticks: it arrives via yourShortcutsChanged and empties the stored
        // string, so there is nothing to assert on the next launch.
        // The backend is usable immediately. Verification continues as an
        // ordered asynchronous state machine, so a slow daemon cannot freeze
        // the already-visible window.
        emit hotkeysAvailableChanged();
        hotkeyBindStatusAsync(
            true, [this](int unbound, const QStringList &report,
                         const QStringList &conflicts) {
                if (unbound > 0)
                    qWarning().noquote()
                        << "Hotkey repair:\n" + report.join(QLatin1Char('\n'));
                // A key another component owns daemon-side never reaches us
                // even though it shows as bound. The rows in Settings > Hotkeys
                // carry it (hotkeyConflicts, set per action during the audit);
                // a toast on every launch only nagged about it.
                if (!conflicts.isEmpty())
                    qWarning().noquote()
                        << "Hotkey conflicts:\n" + conflicts.join(QLatin1Char('\n'));
            });
        return;
    }

    // Non-KDE: the GlobalShortcuts portal (GNOME 48+, Hyprland, …). The
    // interface can be present yet backed by a broken impl (xdp-gnome's is
    // hardwired to org.gnome.Shell), so the bind response is the real test.
    // Async probe: the blocking one D-Bus-activated the portal and could stall
    // startup by hundreds of ms on a cold session.
    PortalGlobalShortcuts::probeInterface(this, [this](bool present) {
        if (!present) {
            m_hotkeyBackend.clear();
            emit hotkeysAvailableChanged();
            return;
        }
        m_portalHotkeys = new PortalGlobalShortcuts(this);
        connect(m_portalHotkeys, &PortalGlobalShortcuts::activated,
                this, &AppContext::dispatchHotkey);
        connect(m_portalHotkeys, &PortalGlobalShortcuts::bindFinished, this,
                [this](bool ok, const QVariantMap &triggers) {
            const QString wanted = ok ? QStringLiteral("portal") : QString();
            if (m_hotkeyBackend != wanted) {
                m_hotkeyBackend = wanted;
                emit hotkeysAvailableChanged();
            }
            if (ok)
                qInfo() << "GlobalShortcuts bound via portal," << triggers.size()
                        << "trigger descriptions";
            else
                qWarning() << "GlobalShortcuts portal exists but has no working backend here"
                              " - falling back to compositor-binds guidance";
        });
        // Optimistic until the response lands - avoids flashing the
        // "unavailable" card during the round-trip.
        m_hotkeyBackend = QStringLiteral("portal");
        emit hotkeysAvailableChanged();
        bindPortalHotkeys();
    });
}

void AppContext::bindPortalHotkeys()
{
    if (!m_portalHotkeys)
        return;
    QVector<PortalGlobalShortcuts::Shortcut> list;
    const auto acts = hotkeyActions();
    for (const HotkeyAction &a : acts)
        list.append({a.id, a.name, PortalGlobalShortcuts::toPortalTrigger(a.keys)});
    list.append({QStringLiteral("stop-recording"), tr("Stop recording (emergency)"),
                 QStringLiteral("CTRL+Escape")});
    m_portalHotkeys->bind(list);
}

// Grab the whole set through XGrabKey (X11 session). Re-grabs everything (the
// backend has no per-action rebind); a key another client owns is marked in
// hotkeyConflicts, mirroring the KGlobalAccel path.
void AppContext::bindX11Hotkeys()
{
    // Only ever non-null when defineHotkeys() elected the X11 backend, so this
    // is the guard for "not an X11 session" as well.
    if (!m_x11hotkeys)
        return;
    QVector<X11Hotkeys::Shortcut> list;
    // While a Settings recorder listens, the action keys stay released so the
    // chord being recorded reaches it (see setShortcutRecording); the
    // emergency stop below stays, a recording must remain stoppable.
    if (!m_shortcutRecording) {
        const auto acts = hotkeyActions();
        for (const HotkeyAction &a : acts)
            list.append({a.id, a.keys});
    }
    // Fixed emergency stop, same key the other backends reserve (Windows,
    // whose Start menu owns Ctrl+Esc, gets its own: HotkeyDefaults.h).
    list.append({QStringLiteral("stop-recording"), QStringLiteral(UNISIC_HOTKEY_EMERGENCY_STOP)});
#ifdef UNISIC_DEV_BUILD
    // Dev-only F8 smoke test, the key the KGlobalAccel branch binds.
    list.append({QStringLiteral("smoke-test"), QStringLiteral("F8")});
#endif
    const QStringList conflicts = m_x11hotkeys->bind(list);
    if (!conflicts.isEmpty()) {
        qWarning().noquote() << QStringLiteral("Hotkey conflicts (%1):\n")
                                        .arg(QStringLiteral(UNISIC_HOTKEY_NATIVE_BACKEND))
                                    + conflicts.join(QLatin1Char('\n'));
    }
    // The emergency stop is grabbed even while a recorder listens.
    setHotkeyConflict(QStringLiteral("stop-recording"),
                      QStringLiteral(UNISIC_HOTKEY_EMERGENCY_STOP), QString(),
                      conflicts.contains(QStringLiteral("stop-recording")));
    // While a recorder listens the action keys were not grabbed at all, so the
    // empty answer says nothing about them: keep the marks until the re-grab.
    if (m_shortcutRecording)
        return;
    const auto acts = hotkeyActions();
    for (const HotkeyAction &a : acts)
        setHotkeyConflict(a.id, a.keys, QString(), conflicts.contains(a.id));
}

// Push ONE action's stored key to the system. KGlobalAccel: setShortcut with
// SetPresent|NoAutoloading, conflict marked in hotkeyConflicts + the daemon's actual
// key synced back into the UI. Portal: re-bind the whole set (the portal has
// no per-shortcut rebind; unchanged sets don't re-prompt on KDE/GNOME).
void AppContext::applyHotkey(const QString &actionId)
{
    if (m_hotkeyBackend == QLatin1String(UNISIC_HOTKEY_NATIVE_BACKEND)) {
        // A recorder hands its key over before it lets go, while the grabs
        // are released for it: they come back, with the new key, when it does.
        if (m_shortcutRecording)
            return;
        bindX11Hotkeys();
        return;
    }
    if (m_portalHotkeys && m_hotkeyBackend == QLatin1String("portal")) {
        bindPortalHotkeys();
        return;
    }
    if (!m_hotkeys->available())
        return;
    const auto acts = hotkeyActions();
    for (const HotkeyAction &action : acts) {
        if (action.id != actionId)
            continue;
        m_hotkeys->setShortcutAsync(
            action.id, action.name, action.keys, this,
            [this, action](bool accepted) {
                // Accepted: re-check what is active now (clears a stale mark).
                // Refused: name who holds the wished key on the row.
                recheckHotkeyConflict(action.id, GlobalHotkeys::keysFor(action.keys), !accepted);
                if (accepted)
                    return;
                // Show what is actually bound instead of the refused wish.
                m_hotkeys->activeKeysAsync(
                    action.id, this,
                    [this, action](bool ok, const QList<int> &keys) {
                        if (ok)
                            syncHotkeyFromDaemon(
                                action.id, GlobalHotkeys::portableFromKeys(keys));
                    });
            });
        return;
    }
}

// Bulk push (settings import, the explicit "Apply hotkeys" button): the app's
// stored keys are the user's intent here, so all five are asserted.
void AppContext::applyHotkeys()
{
    if (m_hotkeyBackend == QLatin1String(UNISIC_HOTKEY_NATIVE_BACKEND)) {
        if (m_shortcutRecording)
            return;
        bindX11Hotkeys();
        return;
    }
    if (m_portalHotkeys && m_hotkeyBackend == QLatin1String("portal")) {
        bindPortalHotkeys();
        return;
    }
    if (!m_hotkeys->available())
        return;
    const auto acts = hotkeyActions();
    if (acts.isEmpty())
        return;
    auto remaining = std::make_shared<int>(acts.size());
    auto allOk = std::make_shared<bool>(true);
    for (const HotkeyAction &action : acts) {
        m_hotkeys->setShortcutAsync(
            action.id, action.name, action.keys, this,
            [this, action, remaining, allOk](bool accepted) {
                recheckHotkeyConflict(action.id, GlobalHotkeys::keysFor(action.keys), !accepted);
                *allOk &= accepted;
                if (--*remaining != 0 || *allOk)
                    return;
                syncAllHotkeysFromDaemon();
            });
    }
}

// Defined later in this TU; forward-declared so the tray menu can tint the
// bundled monochrome icons to the menu's own text colour.
static QPixmap recolorPixmap(const QString &path, const QColor &color, const QSize &size);

// A QIcon from a bundled sym/<name>.svg, tinted to the menu text colour so it
// sits right in a native QMenu in both light and dark themes.
static QIcon trayMenuIcon(const QString &name, QColor c = QColor())
{
    if (!c.isValid())
        c = qApp->palette().color(QPalette::WindowText);
    QIcon icon;
    for (int s : {16, 22, 24}) {
        const QPixmap pm = recolorPixmap(
            QStringLiteral(":/resources/icons/sym/%1.svg").arg(name), c, QSize(s, s));
        if (!pm.isNull())
            icon.addPixmap(pm);
    }
    return icon;
}

namespace {

// One tray-menu entry. `id` is the stable key stored in Settings::hiddenTrayItems;
// a separator goes between groups, never inside one. `locked` entries ignore the
// hide list: the menu must always keep a way into the window and a way out.
struct TrayEntry {
    QString id;
    QString icon;
    QString label;
    int group;
    bool locked;
    std::function<void()> run;
};

constexpr int kTrayUpdateGroup = 3; // dynamic update entries sit between the groups below

// Every capture and recording mode the app has must be reachable from the tray,
// or it is a worse copy of the window; grouped so a dozen entries stay readable.
QVector<TrayEntry> trayEntryTable(AppContext *a)
{
    return {
        {QStringLiteral("region"), QStringLiteral("region"), AppContext::tr("Capture region"), 0, false, [a] { a->captureRegion(); }},
        {QStringLiteral("full-screen"), QStringLiteral("monitor"), AppContext::tr("Capture full screen"), 0, false, [a] { a->captureFullScreen(); }},
        {QStringLiteral("screen-under-cursor"), QStringLiteral("monitor"), AppContext::tr("Capture screen under cursor"), 0, false, [a] { a->captureScreenUnderCursor(); }},
        // No `run`: a submenu of the connected monitors, filled as the menu opens.
        {QStringLiteral("monitor-pick"), QStringLiteral("monitor"), AppContext::tr("Capture monitor"), 0, false, nullptr},
        {QStringLiteral("window"), QStringLiteral("window"), AppContext::tr("Capture window"), 0, false, [a] { a->captureWindow(); }},
        {QStringLiteral("scroll"), QStringLiteral("chevron-down"), AppContext::tr("Capture scrolling region"), 0, false, [a] { a->captureScroll(); }},
        {QStringLiteral("recapture"), QStringLiteral("region"), AppContext::tr("Re-capture last region"), 0, false, [a] { a->recaptureLastRegion(); }},
        {QStringLiteral("measure"), QStringLiteral("measure"), AppContext::tr("Measure"), 0, false, [a] { a->captureMeasure(); }},
        {QStringLiteral("ocr"), QStringLiteral("ocr"), AppContext::tr("Select text…"), 0, false, [a] { a->captureRegionOcr(); }},
        {QStringLiteral("video-region"), QStringLiteral("media-record"), AppContext::tr("Record video (region)"), 1, false, [a] { a->startVideoRegion(); }},
        {QStringLiteral("video-screen"), QStringLiteral("media-record"), AppContext::tr("Record video (full screen)"), 1, false, [a] { a->startVideoScreen(); }},
        {QStringLiteral("video-window"), QStringLiteral("media-record"), AppContext::tr("Record video (window)"), 1, false, [a] { a->startVideoWindow(); }},
        {QStringLiteral("gif-region"), QStringLiteral("gif"), AppContext::tr("Record GIF (region)"), 1, false, [a] { a->startGifRegion(); }},
        {QStringLiteral("gif-screen"), QStringLiteral("gif"), AppContext::tr("Record GIF (full screen)"), 1, false, [a] { a->startGifFullScreen(); }},
        {QStringLiteral("replay-start"), QStringLiteral("media-record"), AppContext::tr("Start instant replay"), 1, false, [a] { a->startInstantReplay(); }},
        {QStringLiteral("replay-save"), QStringLiteral("document-save"), AppContext::tr("Save instant replay"), 1, false, [a] { a->saveInstantReplay(); }},
        {QStringLiteral("stop-recording"), QStringLiteral("stop"), AppContext::tr("Stop recording"), 1, false, [a] {
            // The recording first; with none, the replay ring.
            if (a->recording()) a->stopRecording();
            else a->stopInstantReplay();
        }},
        {QStringLiteral("copy-last"), QStringLiteral("content-copy"), AppContext::tr("Copy last capture"), 2, false, [a] { a->copyLastCapture(); }},
        {QStringLiteral("upload-file"), QStringLiteral("upload-cloud"), AppContext::tr("Upload a file…"), 2, false, [a] { a->uploadAnyFile(); }},
        {QStringLiteral("upload-clipboard"), QStringLiteral("document-send"), AppContext::tr("Upload clipboard"), 2, false, [a] { a->uploadClipboard(); }},
        {QStringLiteral("qr-clipboard"), QStringLiteral("view-preview"), AppContext::tr("QR code of copied text"), 2, false, [a] { a->qrFromClipboard(); }},
        {QStringLiteral("open"), QStringLiteral("monitor"), AppContext::tr("Open Unisic"), kTrayUpdateGroup + 1, true, [a] { emit a->showMainWindowRequested(); }},
        {QStringLiteral("quit"), QStringLiteral("close"), AppContext::tr("Quit"), kTrayUpdateGroup + 1, true, [a] { a->quitApp(QStringLiteral("tray menu Quit")); }},
    };
}

QSet<QString> hiddenTrayIds(const Settings *settings)
{
    QSet<QString> ids;
    for (const QString &id : settings->hiddenTrayItems().split(QLatin1Char(','), Qt::SkipEmptyParts))
        ids.insert(id.trimmed());
    return ids;
}

} // namespace

QVariantList AppContext::trayMenuEntries() const
{
    QVariantList out;
    for (const TrayEntry &e : trayEntryTable(const_cast<AppContext *>(this))) {
        out.append(QVariantMap{{QStringLiteral("id"), e.id}, {QStringLiteral("label"), e.label},
                               {QStringLiteral("icon"), e.icon}, {QStringLiteral("group"), e.group},
                               {QStringLiteral("locked"), e.locked}});
    }
    return out;
}

// Windows draws the tray menu itself, with the light system style whatever the
// app's theme, so it is given the theme's colors here, on every open (the theme
// can change in between). Elsewhere the panel draws it (StatusNotifierItem's
// DBusMenu) in the desktop's own colors, and the icons keep the palette's tint.
void AppContext::styleTrayMenu(QMenu *menu)
{
    if (QGuiApplication::platformName() != QLatin1String("windows") || !m_engine)
        return;
    QObject *theme = m_engine->singletonInstance<QObject *>(QStringLiteral("Unisic.Kit"),
                                                           QStringLiteral("Theme"));
    if (!theme)
        return;
    const auto c = [theme](const char *token) {
        return theme->property(token).value<QColor>().name(QColor::HexArgb);
    };
    const QString sheet = QStringLiteral(
        "QMenu { background: %1; color: %2; border: 1px solid %3; padding: 4px; }"
        "QMenu::item { padding: 6px 24px 6px 8px; border-radius: 4px; }"
        "QMenu::item:selected { background: %4; }"
        "QMenu::item:disabled { color: %5; }"
        "QMenu::icon { padding-left: 10px; }"
        "QMenu::separator { height: 1px; background: %3; margin: 4px 8px; }"
        "QMenu::right-arrow { width: 8px; height: 8px; margin-right: 8px; }")
        .arg(c("surface"), c("textPrimary"), c("divider"), c("surfaceHi"), c("textTertiary"));
    if (menu->styleSheet() == sheet)
        return;
    const QColor text = theme->property("textPrimary").value<QColor>();
    const std::function<void(QMenu *)> apply = [&](QMenu *m) {
        m->setStyleSheet(sheet);
        for (QAction *a : m->actions()) {
            const QString icon = a->property("symIcon").toString();
            if (!icon.isEmpty())
                a->setIcon(trayMenuIcon(icon, text));
            if (a->menu())
                apply(a->menu());
        }
    };
    apply(menu);
}

QMenu *AppContext::buildTrayMenu()
{
    const QVector<TrayEntry> entries = trayEntryTable(this);
    const QSet<QString> hidden = hiddenTrayIds(m_settings);
    auto *menu = new QMenu;
    QHash<QString, QAction *> actions;
    int group = -1;
    bool separatorPending = false;
    // A separator is only worth drawing between two groups that both kept an
    // entry, so hiding a whole group never leaves a leading, trailing or
    // doubled line behind.
    auto enterGroup = [&](int g) {
        if (g == group)
            return;
        group = g;
        separatorPending = !menu->isEmpty();
    };
    auto flushSeparator = [&] {
        if (separatorPending)
            menu->addSeparator();
        separatorPending = false;
    };
    auto addEntry = [&](const TrayEntry &e) {
        enterGroup(e.group);
        if (!e.locked && hidden.contains(e.id))
            return;
        flushSeparator();
        if (!e.run) {
            QAction *sub = menu->addMenu(trayMenuIcon(e.icon), e.label)->menuAction();
            sub->setProperty("symIcon", e.icon);
            actions.insert(e.id, sub);
            return;
        }
        QAction *a = menu->addAction(trayMenuIcon(e.icon), e.label);
        a->setProperty("symIcon", e.icon);
        connect(a, &QAction::triggered, this, [this, run = e.run] {
            m_trayTrigger = true;
            run();
            m_trayTrigger = false;
        });
        actions.insert(e.id, a);
    };
    for (const TrayEntry &e : entries)
        if (e.group < kTrayUpdateGroup)
            addEntry(e);

    // Not hidable: an update is news, not a shortcut, and a tray-dwelling app
    // may never have a window up when the one-shot toast fires.
    enterGroup(kTrayUpdateGroup);
    if (m_updater && m_updater->restartPending()) {
        // The new version is already swapped in - one click finishes the job.
        flushSeparator();
        menu->addAction(tr("Restart to update to Unisic %1").arg(m_updater->latestVersion()),
                        m_updater, &UpdateChecker::restartNow);
    } else if (m_updater && m_updater->updateAvailable()
               && m_updater->canInstallViaScript()) {
        // Native package: one click runs install.sh in a terminal (sudo there).
        flushSeparator();
        menu->addAction(tr("Install update to Unisic %1").arg(m_updater->latestVersion()),
                        m_updater, &UpdateChecker::installViaScript);
    } else if (m_updater && m_updater->updateAvailable()) {
        flushSeparator();
        menu->addAction(tr("Update available - Unisic %1").arg(m_updater->latestVersion()),
                        this, [this] { emit showMainWindowRequested(); });
    }
    for (const TrayEntry &e : entries)
        if (e.group > kTrayUpdateGroup)
            addEntry(e);

    // The menu is built once, so anything state-dependent has to be refreshed
    // when it opens - otherwise it shows whatever was true at startup. An entry
    // the user hid has no action here, hence the null checks.
    connect(menu, &QMenu::aboutToShow, this, [this, menu, actions] {
        styleTrayMenu(menu);
        const bool replay = instantReplayActive();
        if (QAction *a = actions.value(QStringLiteral("replay-start")))
            a->setVisible(!replay);
        if (QAction *a = actions.value(QStringLiteral("replay-save")))
            a->setVisible(replay);
        if (QAction *a = actions.value(QStringLiteral("stop-recording")))
            a->setEnabled(recording() || replay);
        if (QAction *a = actions.value(QStringLiteral("recapture")))
            a->setEnabled(!m_settings->lastCaptureRegion().isEmpty());
        // Rebuilt on every open, so a monitor plugged in or a mode changed
        // since the last one shows up; a handful of actions at most.
        if (QAction *a = actions.value(QStringLiteral("monitor-pick"))) {
            const QList<QScreen *> screens = QGuiApplication::screens();
            // One monitor: "Capture full screen" already is that monitor.
            a->setVisible(screens.size() > 1);
            QMenu *sub = a->menu();
            sub->clear();
            for (const QScreen *s : screens) {
                const QSize px = s->geometry().size() * s->devicePixelRatio();
                sub->addAction(QStringLiteral("%1 (%2x%3)").arg(s->name()).arg(px.width()).arg(px.height()),
                               this, [this, name = s->name()] {
                                   m_trayTrigger = true;
                                   captureScreenNamed(name);
                                   m_trayTrigger = false;
                               });
            }
        }
    });
    return menu;
}

void AppContext::setupTray()
{
    if (!QSystemTrayIcon::isSystemTrayAvailable()) {
        // The StatusNotifier host can appear AFTER us (plasmashell/waybar
        // still starting, GNOME extension loading late) - watch for it and
        // build the tray then. Until it exists, trayAvailable stays false and
        // closing the window really closes it (no vanish-into-nothing trap).
        // ONE watcher for the app's lifetime: retries re-enter this branch and
        // must not stack additional watchers/match rules.
        if (m_trayWatcher)
            return;
        m_trayWatcher = new QDBusServiceWatcher(QStringLiteral("org.kde.StatusNotifierWatcher"),
                                                QDBusConnection::sessionBus(),
                                                QDBusServiceWatcher::WatchForRegistration, this);
        connect(m_trayWatcher, &QDBusServiceWatcher::serviceRegistered, this, [this] {
            // The HOST routinely lags the watcher name (waybar/extension
            // startup) and isSystemTrayAvailable() needs the host - poll a
            // few times instead of giving up after one shot.
            auto *retry = new QTimer(this);
            retry->setInterval(2000);
            auto attempts = std::make_shared<int>(0);
            connect(retry, &QTimer::timeout, this, [this, retry, attempts] {
                if (m_tray || ++*attempts > 15) {
                    retry->deleteLater();
                    return;
                }
                setupTray();
            });
            retry->start();
            if (!m_tray)
                setupTray();
        });
        return;
    }
    if (m_trayWatcher) {
        // deleteLater, not delete: this path is reachable from inside the
        // watcher's own serviceRegistered emission.
        m_trayWatcher->deleteLater();
        m_trayWatcher = nullptr;
    }
    // Rebuilt live (language switch, tray-icon change): drop the previous
    // icon and menu first, or every rebuild stacks ANOTHER StatusNotifierItem
    // next to the old one in the tray.
    delete m_tray;
    m_tray = nullptr;
    delete m_trayMenu;
    m_trayMenu = nullptr;
    m_tray = new QSystemTrayIcon(trayIcon(), this);
    m_trayMenu = buildTrayMenu();
    m_tray->setContextMenu(m_trayMenu);
    m_tray->setToolTip(QGuiApplication::applicationDisplayName());
    connect(m_tray, &QSystemTrayIcon::activated, this, [this](QSystemTrayIcon::ActivationReason r) {
        if (r == QSystemTrayIcon::Trigger)
            emit showMainWindowRequested();
    });
    // Qt's DBus tray reports messageClicked for ANY notification action on the
    // bus (QTBUG-112170, fixed in Qt 6.8.4), with no id to tell ours apart. Only
    // honour it while a notice this app posted could still be on screen.
    connect(m_tray, &QSystemTrayIcon::messageClicked, this, [this] {
        if (m_trayMessageMs <= 0 || QDateTime::currentMSecsSinceEpoch() - m_trayMessageMs > 60000)
            return;
        m_trayMessageMs = 0;
        emit showMainWindowRequested();
    });
    m_tray->show();
    emit trayAvailableChanged();
    flushHeldProblem(); // a startup problem (damaged history, settings) raised before the tray
}

// Render an image (SVG included) at `size` and flat-recolor it to `color`
// (SourceIn keeps the alpha shape, replaces every colour) - same recipe the
// tool-icon provider uses for monochrome glyphs.
static QPixmap recolorPixmap(const QString &path, const QColor &color, const QSize &size)
{
    QImageReader reader(path);
    reader.setScaledSize(size);
    QImage img = reader.read();
    if (img.isNull())
        return {};
    img = img.convertToFormat(QImage::Format_ARGB32_Premultiplied);
    if (color.isValid()) {
        QPainter p(&img);
        p.setCompositionMode(QPainter::CompositionMode_SourceIn);
        p.fillRect(img.rect(), color);
        p.end();
    }
    return QPixmap::fromImage(img);
}

// Bundled presets live in the read-only qrc tree; treat those as monochrome and
// recolor them. User-dropped files (arbitrary logos) are used as-is.
static bool isBundledTrayIcon(const QString &path)
{
    return path.startsWith(QLatin1String(":/resources/icons/tray/"));
}

bool AppContext::systemIsDark() const
{
    if (auto *h = QGuiApplication::styleHints()) {
        const Qt::ColorScheme s = h->colorScheme();
        if (s == Qt::ColorScheme::Dark) return true;
        if (s == Qt::ColorScheme::Light) return false;
    }
    // Unknown scheme: fall back to the window background's lightness.
    return qApp->palette().color(QPalette::Window).lightness() < 128;
}

QColor AppContext::trayContrastColor() const
{
    // Near-white on dark, near-black on light - strong contrast against whatever
    // panel the tray sits in, without banking on the exact system text colour.
    return systemIsDark() ? QColor(0xEC, 0xEC, 0xEC) : QColor(0x2B, 0x2B, 0x2B);
}

QIcon AppContext::recoloredTrayIcon(const QString &path) const
{
    const QColor c = trayContrastColor();
    QIcon icon;
    // A spread of sizes so the StatusNotifier host picks a crisp one.
    for (int s : {16, 22, 24, 32, 48, 64}) {
        const QPixmap pm = recolorPixmap(path, c, QSize(s, s));
        if (!pm.isNull())
            icon.addPixmap(pm);
    }
    return icon;
}

QIcon AppContext::trayIcon() const
{
    QIcon icon(QStringLiteral(":/resources/icons/unisic.svg"));
    const QString path = m_settings->trayIconPath();
    if (!path.isEmpty()) {
        QIcon chosen;
        if (isBundledTrayIcon(path))
            chosen = recoloredTrayIcon(path);
        if (chosen.isNull()) {
            QIcon custom(path);
            // availableSizes() is EMPTY for scalable SVGs (no discrete sizes) -
            // gate on whether a pixmap actually renders instead, so .svg works.
            if (!custom.isNull() && !custom.pixmap(QSize(64, 64)).isNull())
                chosen = custom;
        }
        if (!chosen.isNull())
            icon = chosen;
    }
#ifdef UNISIC_DEV_BUILD
    // GRAY tray icon = dev build - tells it apart from the stable app's when
    // both run side by side. Desaturate per-pixel: Format_Grayscale8 would
    // drop the alpha channel (see the project's Qt gotchas).
    QPixmap pm = icon.pixmap(QSize(64, 64));
    if (!pm.isNull()) {
        QImage img = pm.toImage().convertToFormat(QImage::Format_ARGB32);
        for (int y = 0; y < img.height(); ++y) {
            QRgb *line = reinterpret_cast<QRgb *>(img.scanLine(y));
            for (int x = 0; x < img.width(); ++x) {
                const int g = qGray(line[x]);
                line[x] = qRgba(g, g, g, qAlpha(line[x]));
            }
        }
        icon = QIcon(QPixmap::fromImage(img));
    }
#endif
    return icon;
}

QString AppContext::trayIconThumb(const QString &path, const QColor &color) const
{
    const QPixmap pm = recolorPixmap(path, color.isValid() ? color : trayContrastColor(),
                                     QSize(76, 76));
    if (pm.isNull())
        return {};
    QByteArray bytes;
    QBuffer buf(&bytes);
    buf.open(QIODevice::WriteOnly);
    pm.save(&buf, "PNG");
    return QStringLiteral("data:image/png;base64,") + QString::fromLatin1(bytes.toBase64());
}

QIcon AppContext::trayIconBadged() const
{
    QPixmap pm = trayIcon().pixmap(QSize(64, 64));
    if (pm.isNull())
        return trayIcon();
    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing);
    const int d = qRound(pm.width() * 0.44);           // recording dot
    const int m = qRound(pm.width() * 0.04);
    const QRect dot(pm.width() - d - m, pm.height() - d - m, d, d);
    p.setPen(Qt::NoPen);
    p.setBrush(QColor(0x17, 0x15, 0x3B));              // dark ring for contrast
    p.drawEllipse(dot.adjusted(-2, -2, 2, 2));
    p.setBrush(QColor(0xE7, 0x4C, 0x3C));              // recording red
    p.drawEllipse(dot);
    p.end();
    return QIcon(pm);
}

void AppContext::applyTrayIcon()
{
    if (!m_tray)
        return;
    // Badge the tray while ACTIVELY recording (not during encoding) so it's an
    // at-a-glance "recording now" and clears the instant the user stops.
    m_tray->setIcon((recording() && !converting()) || instantReplayActive() ? trayIconBadged() : trayIcon());
}

void AppContext::addTrayIcon()
{
    const QString start = QStandardPaths::writableLocation(QStandardPaths::PicturesLocation);
    const QString path = QFileDialog::getOpenFileName(
        nullptr, tr("Add a tray icon"), start.isEmpty() ? QDir::homePath() : start,
        tr("Images (*.png *.svg *.svgz *.xpm *.ico *.jpg *.jpeg *.webp)"));
    if (path.isEmpty())
        return; // cancelled
    QIcon test(path);
    if (test.isNull() || test.pixmap(QSize(64, 64)).isNull()) {
        showToast(tr("Could not load that image as an icon"), true);
        return;
    }

    const QString dir = trayIconsDir();
    QDir().mkpath(dir);
    const QFileInfo src(path);
    // Picked a file that already lives in the folder → just select it, no copy.
    if (src.absolutePath() == QDir(dir).absolutePath()) {
        selectTrayIcon(src.absoluteFilePath());
        return;
    }
    // Copy in under a non-clobbering name (never overwrite an existing preset).
    QString dest = dir + QLatin1Char('/') + src.fileName();
    for (int n = 1; QFile::exists(dest); ++n) {
        dest = dir + QLatin1Char('/') + src.completeBaseName()
             + QStringLiteral("-%1").arg(n)
             + (src.suffix().isEmpty() ? QString() : QLatin1Char('.') + src.suffix());
    }
    if (!QFile::copy(path, dest)) {
        showToast(tr("Could not copy the icon into %1").arg(dir), true);
        return;
    }
    // Selecting it rebuilds the gallery (the preset scan is live) and the folder
    // watcher fires too; both show the new tile, already highlighted.
    selectTrayIcon(dest);
    showToast(tr("Icon added to your tray icons"));
}

void AppContext::selectTrayIcon(const QString &path)
{
    if (path.isEmpty()) {
        m_settings->setTrayIconPath(QString()); // default
        return;
    }
    QIcon test(path);
    // Render check, not availableSizes(): scalable SVGs report zero discrete
    // sizes but render fine - an availableSizes() gate rejects every .svg.
    if (test.isNull() || test.pixmap(QSize(64, 64)).isNull()) {
        showToast(tr("Could not load that image as an icon"), true);
        return;
    }
    m_settings->setTrayIconPath(path); // → trayIconPathChanged → applyTrayIcon()
}

void AppContext::clearTrayIcon()
{
    m_settings->setTrayIconPath(QString()); // → applyTrayIcon() reverts to default
}

QString AppContext::trayIconsDir() const
{
    // A drop-in folder beside the config file (~/.config/unisic/tray-icons):
    // anything the user puts here shows up in the settings icon gallery.
    return QFileInfo(UnisicConfig::filePath()).absolutePath()
           + QStringLiteral("/tray-icons");
}

QStringList AppContext::trayIconPresets() const
{
    QDir d(trayIconsDir());
    if (!d.exists())
        return {};
    static const QStringList filters{
        QStringLiteral("*.png"), QStringLiteral("*.svg"), QStringLiteral("*.svgz"),
        QStringLiteral("*.xpm"), QStringLiteral("*.ico"), QStringLiteral("*.jpg"),
        QStringLiteral("*.jpeg"), QStringLiteral("*.webp")};
    QStringList out;
    const auto files = d.entryInfoList(filters, QDir::Files, QDir::Name);
    for (const QFileInfo &fi : files)
        out << fi.absoluteFilePath();
    return out;
}

QStringList AppContext::bundledTrayIcons() const
{
    // The Qt resource filesystem is listable via QDir. Paths come back as
    // ":/resources/icons/tray/<name>", which QIcon and QML Image both accept.
    QDir d(QStringLiteral(":/resources/icons/tray"));
    QStringList out;
    const auto files = d.entryList(QDir::Files, QDir::Name);
    for (const QString &f : files)
        out << QStringLiteral(":/resources/icons/tray/") + f;
    return out;
}
