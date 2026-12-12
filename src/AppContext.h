#pragma once
#include <QObject>
#include <QImage>
#include <QColor>
#include <QPointF>
#include <QRect>
#include <QSize>
#include <QHash>
#include <QPointer>
#include <QStringList>
#include <QVariantMap>
#include <QVector>
#include <functional>
#include <atomic>
#include <memory>
#include <qqmlregistration.h>
#include "ocr/OcrWord.h"

#include "Settings.h"
#include "upload/UploadManager.h"
#include "history/HistoryStore.h"
#include "record/GifRecorder.h"
#include "update/UpdateChecker.h"
#include "editor/BackgroundRemover.h"
#include "hotkeys/ShortcutBinder.h"
#include "hotkeys/PrintKeyRelay.h"

class QQmlEngine;
class QQmlComponent;
class QMenu;
class QIcon;
class QSystemTrayIcon;
class QTranslator;
class QDBusServiceWatcher;
class QFileSystemWatcher;
class FolderWatch;
class GameDetector;
class QQuickWindow;
class QMimeData;
class QScreen;
class QTimer;
class QProcess;
class CaptureManager;
class OverlayController;
class GlobalHotkeys;
class PortalGlobalShortcuts;
class X11Hotkeys;
class GifRecorder;
class OcrEngine;
class AnnotationCanvas;
class CaptureNotification;
class DesktopNotifier;
class NotificationInhibitor;
class ExternalActionRunner;
class PreviewController;
class LayerShellNotifier;
class ClipOsd;
class ScrollCaptureController;

// Application facade exposed to QML as the "App" context property.
// Owns every subsystem and implements the after-capture pipeline
// (save / clipboard / editor / upload / history).
class AppContext : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("Context property")

    Q_PROPERTY(Settings *settings READ settings CONSTANT)
    Q_PROPERTY(UploadManager *uploads READ uploads CONSTANT)
    Q_PROPERTY(HistoryStore *history READ history CONSTANT)
    Q_PROPERTY(UpdateChecker *updater READ updater CONSTANT)
    Q_PROPERTY(BackgroundRemover *backgroundRemover READ backgroundRemover CONSTANT)
    Q_PROPERTY(bool recording READ recording NOTIFY recordingChanged)
    Q_PROPERTY(bool converting READ converting NOTIFY recordingChanged)
    Q_PROPERTY(bool instantReplayActive READ instantReplayActive NOTIFY recordingChanged)
    // The game GameDetector sees right now, empty when none (or it has no
    // name). The detector runs only while it is needed, see updateGameDetector.
    Q_PROPERTY(QString currentGame READ currentGame NOTIFY currentGameChanged)
    // The running ring was started by Settings::instantReplayAuto: the record
    // controls stay usable, a recording stops it and it comes back afterwards.
    Q_PROPERTY(bool autoReplayActive READ autoReplayActive NOTIFY recordingChanged)
    Q_PROPERTY(int replayRingSeconds READ replayRingSeconds NOTIFY recordingChanged)
    // 0..1 while a recording or a replay is written out, -1 otherwise.
    Q_PROPERTY(qreal saveProgress READ saveProgress NOTIFY saveProgressChanged)
    // Paused mid-recording; recordingCanPause gates the pause button (off for
    // instant replay and while not actively recording).
    Q_PROPERTY(bool recordingPaused READ recordingPaused NOTIFY recordingChanged)
    Q_PROPERTY(bool recordingCanPause READ recordingCanPause NOTIFY recordingChanged)
    Q_PROPERTY(int recordSeconds READ recordSeconds NOTIFY recordSecondsChanged)
    Q_PROPERTY(bool recordingAvailable READ recordingAvailable NOTIFY recordingAvailableChanged)
    // Why recording is off, so the UI can name the actual missing piece. PipeWire
    // is a hard build requirement, so the only cause left is runtime: the desktop
    // ships no org.freedesktop.impl.portal.ScreenCast backend - Cinnamon, MATE
    // and XFCE run -xapp, LXQt runs -lxqt; neither implements ScreenCast. A
    // running pipewire daemon says nothing about that: it serves audio on those
    // desktops with no screen-cast portal in sight.
    Q_PROPERTY(bool capScreenCastPortal READ capScreenCastPortal NOTIFY recordingAvailableChanged)
    // X11 session: frames come from XShm instead of the ScreenCast portal, so
    // recording works on desktops that ship no portal backend at all (Cinnamon,
    // MATE, XFCE on Xorg). CONSTANT: the QPA platform is fixed for the process.
    Q_PROPERTY(bool capX11Capture READ capX11Capture CONSTANT)
    // Window-source recording still needs the portal (or KWin) window picker -
    // the X11 backend grabs a monitor rect and has no window source, so the
    // Window button must stay disabled on an X11-only desktop.
    Q_PROPERTY(bool capRecordWindowSource READ capRecordWindowSource NOTIFY recordingAvailableChanged)
    // No StatusNotifier host (GNOME without the AppIndicator extension, bare
    // wlroots): close must actually close, not hide into a tray that isn't there.
    Q_PROPERTY(bool trayAvailable READ trayAvailable NOTIFY trayAvailableChanged)
    // True while a hotkey recorder in Settings is capturing a key combo. The
    // built-in window Shortcuts (Ctrl+W/Q/1-6/… in Main.qml) gate on this
    // (`enabled: !App.shortcutRecording`) so they never steal the combo the
    // user is trying to bind - otherwise Ctrl+Q would quit the app mid-bind.
    Q_PROPERTY(bool shortcutRecording READ shortcutRecording NOTIFY shortcutRecordingChanged)
    // True when the capture card is shown on the layer-shell overlay (KWin/wlroots)
    // rather than as a native notification - lets the UI expose card-only options
    // (e.g. corner position, which a native notification server controls itself).
    Q_PROPERTY(bool layerShellActive READ layerShellActive CONSTANT)
    // Developer build (F8 smoke test; capability options stay editable). False in
    // a release build, where unsupported options are shown greyed-out instead.
    Q_PROPERTY(bool devBuild READ devBuild CONSTANT)
    // Compositor capabilities, resolved once at startup. The UI uses them to
    // enable/grey the matching options. capCustomNotification rides on
    // layer-shell (KWin/wlroots/COSMIC); capRecordBorder additionally covers the
    // KWin fullscreen fallback, plain X11 sessions and the XWayland helper
    // (GNOME); capNativeNotification on a running notification server (absent
    // on e.g. a bare Sway).
    Q_PROPERTY(bool capNativeNotification READ capNativeNotification CONSTANT)
    Q_PROPERTY(bool capCustomNotification READ capCustomNotification CONSTANT)
    Q_PROPERTY(bool capRecordBorder READ capRecordBorder CONSTANT)
    Q_PROPERTY(bool capDoNotDisturb READ capDoNotDisturb CONSTANT)
    Q_PROPERTY(bool capScreenshotCursor READ capScreenshotCursor CONSTANT)
    // The portal's metadata cursor mode, which the recording cursor overlay is
    // built on. Optional in the ScreenCast spec, so it can be absent.
    Q_PROPERTY(bool capCursorMetadata READ capCursorMetadata CONSTANT)
    // KWin-native screencasting (zkde_screencast): recordings start without the
    // portal share dialog - the app names the source itself. False off KWin, or
    // when the installed desktop file does not carry the X-KDE-Wayland-Interfaces
    // grant.
    Q_PROPERTY(bool capKWinRecord READ capKWinRecord CONSTANT)
    // QtMultimedia QML module present → the trim editor shows a live video
    // preview; otherwise it degrades to the slider-only range picker.
    Q_PROPERTY(bool capVideoPlayback READ capVideoPlayback CONSTANT)
    Q_PROPERTY(bool scrollCaptureActive READ scrollCaptureActive NOTIFY scrollCaptureActiveChanged)
    Q_PROPERTY(QString smokeTestLog READ smokeTestLog NOTIFY smokeTestChanged)
    Q_PROPERTY(bool smokeTestRunning READ smokeTestRunning NOTIFY smokeTestChanged)
    // Reflects an XDG autostart .desktop in ~/.config/autostart (the Background
    // portal in a Flatpak, a value under HKCU's Run key on Windows). WRITE
    // creates or removes it; the command carries --tray-only so login starts
    // hidden. Defined per platform in src/platform/DesktopShell*.cpp.
    Q_PROPERTY(bool autostartEnabled READ autostartEnabled WRITE setAutostartEnabled NOTIFY autostartEnabledChanged)
    // Absolute paths of user-supplied tray icons dropped into trayIconsDir();
    // the settings gallery lists these as pickable presets (live via a watcher).
    Q_PROPERTY(QStringList trayIconPresets READ trayIconPresets NOTIFY trayIconPresetsChanged)
    // App-shipped tray icons (qrc ":/resources/icons/tray/*"), fixed at build.
    Q_PROPERTY(QStringList bundledTrayIcons READ bundledTrayIcons CONSTANT)
    // The tray-menu entries as {id, label, icon, group, locked} in menu order.
    // Locked ones (Open, Quit) are included so the Settings preview shows the
    // whole menu.
    // Labels are translated here (the same strings the menu shows), so a
    // property rather than a function: it re-notifies when the language flips.
    Q_PROPERTY(QVariantList trayMenuEntries READ trayMenuEntries NOTIFY trayMenuEntriesChanged)
    // Contrast colour for the (monochrome) bundled presets: light on a dark
    // system scheme, dark on a light one. Follows the OS light/dark, live.
    Q_PROPERTY(QColor trayContrastColor READ trayContrastColor NOTIFY trayContrastColorChanged)
    // Open post-capture editors - quit-on-close must not destroy unsaved work.
    Q_PROPERTY(int editorWindowsOpen READ editorWindowsOpen NOTIFY editorWindowsOpenChanged)
    // Settings > Upload's watched folder is a folder that is being watched.
    Q_PROPERTY(bool watchFolderActive READ watchFolderActive NOTIFY watchFolderActiveChanged)
    // Tesseract is a hard build requirement, but its language data is a separate
    // RUNTIME install: with no traineddata OCR can't recognize anything yet -
    // the OCR settings surface an install hint on this.
    Q_PROPERTY(bool ocrHasLanguages READ ocrHasLanguages CONSTANT)
    // The OCR engine ids this build can run, platform default first
    // (OcrEngines::available()). Settings shows its engine row only when there
    // is a choice, which is decided per platform and never changes at runtime.
    Q_PROPERTY(QStringList ocrEngines READ ocrEngines CONSTANT)
    // Windows OCR can run: an OCR language is installed for one of the user's
    // Windows languages. Asked once per session by checkOcrEngines() (the
    // Settings engine row calls it), off the GUI thread; optimistic until the
    // answer lands, false off Windows once asked.
    Q_PROPERTY(bool windowsOcrUsable READ windowsOcrUsable NOTIFY ocrEngineStateChanged)
    // The engine OCR actually runs (OcrEngines::effective()).
    Q_PROPERTY(QString ocrEffectiveEngine READ ocrEffectiveEngine NOTIFY ocrEngineStateChanged)
    // ffmpeg is in PATH. Recording already reports its own absence when it
    // fails; this exists so the GIF actions can grey out with a reason BEFORE
    // the user picks one, rather than failing afterwards.
    Q_PROPERTY(bool ffmpegAvailable READ ffmpegAvailable CONSTANT)
    // Source URL for the Settings watermark preview. It carries a revision
    // that changes whenever any watermark setting does, because QML caches a
    // provider image by its URL and would otherwise show the first render for
    // the rest of the session.
    Q_PROPERTY(QString watermarkPreviewSource READ watermarkPreviewSource NOTIFY watermarkPreviewChanged)
    Q_PROPERTY(QString replayWatermarkPreviewSource READ replayWatermarkPreviewSource NOTIFY replayWatermarkPreviewChanged)
    Q_PROPERTY(bool vaapiAvailable READ vaapiAvailable NOTIFY recordingCapabilitiesChanged)
    Q_PROPERTY(bool nvencAvailable READ nvencAvailable NOTIFY recordingCapabilitiesChanged)
    Q_PROPERTY(bool perAppAudioAvailable READ perAppAudioAvailable CONSTANT)
    Q_PROPERTY(bool audioInputListAvailable READ audioInputListAvailable CONSTANT)
    // "pipewire" | "wasapi" - lets the audio settings word their hints.
    Q_PROPERTY(QString audioBackend READ audioBackend CONSTANT)
    // A working global-hotkey backend? KGlobalAccel on KDE, the GlobalShortcuts
    // portal elsewhere; false (niri/sway…) switches the Hotkeys settings tab
    // to the compositor-binds explanation instead of dead recorders.
    Q_PROPERTY(bool hotkeysAvailable READ hotkeysAvailable NOTIFY hotkeysAvailableChanged)
    // "kglobalaccel" | "portal" | "" - lets the UI tailor its hints.
    Q_PROPERTY(QString hotkeyBackend READ hotkeyBackend NOTIFY hotkeysAvailableChanged)
    // actionId -> {keys, owner, kind, refused} for every action whose key another owner
    // holds, so Settings > Hotkeys can mark the row instead of a toast on every
    // launch. kind: "release" | "dev" (Unisic's other build owns it), "app"
    // (another KGlobalAccel component, `owner` is "component/action"), or
    // "unknown" (the backend only says it is taken). One entry per action.
    Q_PROPERTY(QVariantMap hotkeyConflicts READ hotkeyConflicts NOTIFY hotkeyConflictsChanged)
    // With no hotkey backend: whether this desktop's own custom-shortcut store
    // can be written for us (COSMIC/GNOME/Cinnamon/Xfce), and its display name.
    // Lets the Hotkeys tab offer a one-click "bind these commands" install.
    Q_PROPERTY(bool desktopShortcutsAuto READ desktopShortcutsAuto NOTIFY hotkeysAvailableChanged)
    Q_PROPERTY(QString desktopShortcutName READ desktopShortcutName NOTIFY hotkeysAvailableChanged)
    Q_PROPERTY(QString toastText READ toastText NOTIFY toastChanged)
    // Baked in at compile time (CMake): semantic version + CI build number
    // ("dev" for local builds) + git-commit date of the built state
    // (YYYYMMDD-HHMM, empty when unknown). Shown in the sidebar footer.
    Q_PROPERTY(QString appVersion READ appVersion CONSTANT)
    Q_PROPERTY(QString changelogVersion READ changelogVersion CONSTANT)
    Q_PROPERTY(QString buildNumber READ buildNumber CONSTANT)
    Q_PROPERTY(QString buildDate READ buildDate CONSTANT)
    // True until the user opens the release notes for the RUNNING version: drives
    // the blinking "See patch notes" hint pointing at the version label after an
    // update. Cleared by markPatchNotesSeen().
    Q_PROPERTY(bool patchNotesUnseen READ patchNotesUnseen NOTIFY patchNotesUnseenChanged)

public:
    using UploadDone = std::function<void(const QString &url, const QString &error)>;

    explicit AppContext(QObject *parent = nullptr);
    ~AppContext() override;

    void initialize(QQmlEngine *engine);

    Settings *settings() const { return m_settings; }
    UploadManager *uploads() const { return m_uploads; }
    HistoryStore *history() const { return m_history; }
    UpdateChecker *updater() const { return m_updater; }
    BackgroundRemover *backgroundRemover() const { return m_bgRemover; }
    CaptureManager *captureManager() const { return m_capture; }
    QQmlEngine *qmlEngine() const { return m_engine; }

    bool scrollCaptureActive() const;
    // A capture is being prepared or is on screen: another one would be refused.
    bool captureBusy() const;
    ScrollCaptureController *scrollCaptureController() const { return m_scrollCapture; }
    void startScrollCapture(const QRect &physRegion, QScreen *screen, qreal scale = 0);
    void onScrollRegionPicked(const QRect &physRegion, QScreen *screen, qreal scale = 0);

    bool recording() const;
    bool converting() const;
    bool instantReplayActive() const { return m_replay->instantReplayActive(); }
    bool autoReplayActive() const { return m_replayAuto && instantReplayActive(); }
    int replayRingSeconds() const { return m_replay->replayRingSeconds(); }
    QString currentGame() const;
    qreal saveProgress() const { return m_saveProgress; }
    bool recordingPaused() const { return m_recorder->paused(); }
    bool recordingCanPause() const { return m_recorder->canPause(); }
    int recordSeconds() const;
    bool recordingAvailable() const;
    bool capScreenCastPortal() const;
    bool capX11Capture() const;
    bool capRecordWindowSource() const;
    bool trayAvailable() const { return m_tray != nullptr; }
    bool shortcutRecording() const { return m_shortcutRecording; }
    bool layerShellActive() const { return m_layerNotifier != nullptr; }
    bool devBuild() const
    {
#ifdef UNISIC_DEV_BUILD
        return true;
#else
        return false;
#endif
    }
    bool capNativeNotification() const;
    bool capCustomNotification() const; // layer-shell OR the GNOME XWayland card
    // Empty when the card IS available; otherwise the one reason it is not,
    // for the diagnostics report and the smoke log.
    QString customNotificationReason() const;
    bool capRecordBorder() const;
    bool capVideoPlayback() const;
    // GNOME/mutter (Wayland, no layer-shell, no KWin) with an X socket: the
    // styled capture card rides the --notification-helper XWayland process.
    bool capNotificationHelper() const;
    bool capDoNotDisturb() const;
    bool capScreenshotCursor() const;
    bool capCursorMetadata() const;
    bool capKWinRecord() const;
    // Whether click ripples can be captured here: "" when they can, else the
    // ready-to-show reason that /dev/input is unavailable.
    Q_INVOKABLE QString clickCaptureBlockedReason() const;
    // Same probe for the keystroke badge (it reads the same /dev/input
    // devices), with key-specific wording.
    Q_INVOKABLE QString keystrokeCaptureBlockedReason() const;
    // The shell command that would unblock the two rows above, or "" when
    // nothing the user can type would help (already allowed, or a build with
    // no libinput at all). Reading /dev/input is a GROUP membership, not a
    // portal permission: no dialog can ask for it, so the UI has to hand the
    // command over itself.
    Q_INVOKABLE QString inputAccessFixCommand() const;
    // A copy-pasteable plain-text dump of everything a bug report needs: app
    // version/build, Qt, desktop/session, runtime capabilities, and which
    // external tools (ffmpeg, wl-clipboard, Tesseract language packs) are
    // present. No build-feature section: every gate is a hard requirement, so
    // the answer would be "yes" ten times over and tell a reporter nothing.
    // Zero telemetry - nothing leaves the machine on its own; the user pastes
    // this into an issue. Wired to the "Copy diagnostics" button.
    Q_INVOKABLE QString systemDiagnostics() const;
    // systemDiagnostics() plus the previous run's crash report and the recent
    // log. Separate from the plain one so "Copy diagnostics" stays a small,
    // obviously safe paste and the bigger one is an explicit choice.
    Q_INVOKABLE QString diagnosticsWithLog() const;
    // The in-app log viewer: the redacted ring, and a counter that moves
    // whenever a line is added (polled, so nothing is emitted per line).
    Q_INVOKABLE QString recentLog() const;
    Q_INVOKABLE double logRevision() const;
    Q_INVOKABLE QString logFilePath() const;
    Q_INVOKABLE bool hasPreviousCrash() const;
    // Latched on the report's own content: the same crash never nags twice, a
    // different one is reported again.
    Q_INVOKABLE bool hasUnseenCrash() const;
    Q_INVOKABLE void markCrashNoticeSeen();
    Q_INVOKABLE void showLogInFileManager();
    // Screenshots counted in unisic.stats (today, month, year, total, readable,
    // path), for the Statistics row. Read from disk on each call.
    Q_INVOKABLE QVariantMap captureStats() const;
    // Runtime dependencies and whether each is satisfied, as a list of
    // {label, ok, detail} maps for the first-run system check to render.
    // Package recipes require them; a missing one means the install was altered
    // or broken and drives hasDependencyWarnings.
    Q_INVOKABLE QVariantList dependencyReport() const;
    // Card dimensions for the in-window notification preview, read from the one
    // style->size table both notification hosts size their real surfaces with -
    // a preview with its own copy would drift the moment a style is retuned.
    Q_INVOKABLE QSize notifCardSize(const QString &style) const;
    // True when any `warn` dependency is missing - gates the one-shot first-run
    // system-check popup so a fully-provisioned machine never sees it.
    Q_INVOKABLE bool hasDependencyWarnings() const;
    // Name of the screenshot backend the next capture tries first (Capture
    // page status line). Read on demand: a KWin auth denial changes it.
    Q_INVOKABLE QString screenshotBackend() const;
    // True when the compositor exposes wlr-layer-shell - the selection overlay
    // uses it so it can appear ABOVE a fullscreen application.
    bool layerShellAvailable() const { return m_layerShellAvailable; }
    bool recordBorderViaHelper() const;
    QStringList recordBorderHelperArgs(QRect physRegion, QScreen *screen, int countdown,
                                       bool countdownOnly) const;
    // Developer smoke-test: sequentially exercises the main app paths and logs
    // pass/fail/skip. Bound to F8 (dev build only) and the Settings > Developer
    // button. smokeTestLog is the running transcript shown in the debug panel.
    Q_INVOKABLE void runSmokeTest();
    // Per-action manual triggers for the Developer tab (dev build only): each
    // exercises ONE path in isolation. Capture/record reuse the public entry
    // points; these three cover the non-capture paths with a throwaway image.
    Q_INVOKABLE void devTestNotification();
    // Shows the card with a deliberately non-default order without changing
    // the saved setting, so the ordered action row can be checked by eye.
    Q_INVOKABLE void devTestNotificationOrder();
    // Drives the settings hover preview without a pointer: show, then withdraw
    // after 3 s exactly as leaving the row does.
    Q_INVOKABLE void devTestActiveWindowGeometry();
    Q_INVOKABLE void devTestGameArt();
    void gameArtCheck(std::function<void(const QString &)> done);
    Q_INVOKABLE void devTestGameArtWikipedia();
    void gameArtWikipediaCheck(std::function<void(const QString &)> done);
    Q_INVOKABLE void devTestCardPreview();
    Q_INVOKABLE void devTestEditor();
    Q_INVOKABLE void devTestEditorZoom();
    // Lays an editor out as panels and as floating pills and checks neither
    // covers the fitted image or spills the text tool's options.
    Q_INVOKABLE void devTestEditorLayouts();
    Q_INVOKABLE void devTestEditorFullScreen();
    Q_INVOKABLE void devTestEditorChrome();
    Q_INVOKABLE void devTestShapeGroups();
    // Right click on a shape in a real editor opens its menu (see shapeMenuCheck).
    Q_INVOKABLE void devTestShapeMenu();
    Q_INVOKABLE void devTestStickerLibrary();
    // Auto-redact's findings list on a real editor (see redactReviewCheck).
    Q_INVOKABLE void devTestRedactReview();
    Q_INVOKABLE void devTestLeaveField();
    // The Capture page at the window's current size: tiles inside the column,
    // Recent in whole rows that fill the page without scrolling it.
    Q_INVOKABLE void devTestCapturePage();
    Q_INVOKABLE void devTestHeaderSearch();
    Q_INVOKABLE void devTestHistory();
    Q_INVOKABLE void devTestFavoriteHistory();
    Q_INVOKABLE void devTestEditFromHistory();
    Q_INVOKABLE void devTestHistoryDrag();
    Q_INVOKABLE void devTestNotificationDrag();
    Q_INVOKABLE void devTestEditorDrag();
    Q_INVOKABLE void devTestHistoryFilter();
    Q_INVOKABLE void devTestCaptureStats();
    Q_INVOKABLE void devTestImgurSetup();
    Q_INVOKABLE void devTestVgyMe();
    // GitHub Pages (parked, docs/dev/architecture.md):
    // Q_INVOKABLE void devTestGitHubPages();
    Q_INVOKABLE void devTestUploadChain();
    Q_INVOKABLE void devTestCurlDestination();
    Q_INVOKABLE void devTestTemplateVars();
    Q_INVOKABLE void devTestStaticGif();
    Q_INVOKABLE void devTestImageConvert();
    Q_INVOKABLE void devTestCopyLast();
    Q_INVOKABLE void devTestClipboardHistory();
    Q_INVOKABLE void devTestShowInFolder();
    Q_INVOKABLE void devTestRecordBorder();
    // Probe the KWin-native screencast path end to end without recording:
    // request an output stream of the cursor's screen, report the node id (or
    // the failure), close it. Non-interactive.
    Q_INVOKABLE void devTestKWinRecord();
    Q_INVOKABLE void devTestX11Record();
    Q_INVOKABLE void devTestX11Hotkeys();
    Q_INVOKABLE void devTestDiagLog();
    Q_INVOKABLE void devTestCrashReport();
    Q_INVOKABLE void devTestPreview();
    Q_INVOKABLE void devTestPreviewFromHistory();
    Q_INVOKABLE void devTestPreviewScreenHop();
    Q_INVOKABLE void devTestHotkeyBinds();
    Q_INVOKABLE void devTestUpload();
    // The server editor's "Test upload": guard + a real curl transport against
    // a scratch file:// target, plus the promise that nothing is persisted.
    Q_INVOKABLE void devTestDestinationTest();
    // S3 signing: a curl destination with an S3 region against a local stand-in.
    Q_INVOKABLE void devTestS3Signing();
    // Drag and drop import: the router behind the main window's DropArea.
    Q_INVOKABLE void devTestImportDrop();
    // Ctrl+V import: clipboard pixels and a copied file.
    Q_INVOKABLE void devTestClipboardImport();
    // The Record page's Video/GIF mode segment (a persisted setting, because
    // the page Loader is destroyed on every navigation).
    Q_INVOKABLE void devTestRecordPageMode();
    Q_INVOKABLE void devTestTrayMenu();
    Q_INVOKABLE void devTestSettingsRoundTrip();
    Q_INVOKABLE void devTestInstallChannel();
    Q_INVOKABLE void devTestCaptureSound();
    Q_INVOKABLE void devTestRecordingSound();
    Q_INVOKABLE void devTestRecordStartSound();
    Q_INVOKABLE void devTestTrashSound();
    Q_INVOKABLE void devTestAltHotkeys();
    Q_INVOKABLE void devTestDesktopShortcuts();
    Q_INVOKABLE void devTestTextRender();
    Q_INVOKABLE void devTestKeystrokeBadge();
    Q_INVOKABLE void devTestCustomTheme();
    Q_INVOKABLE void devTestShapeEdit();
    Q_INVOKABLE void devTestMagnify();
    Q_INVOKABLE void devTestSpotlight();
    Q_INVOKABLE void devTestStepPointer();
    Q_INVOKABLE void devTestUnderline();
    Q_INVOKABLE void devTestReadText();
    Q_INVOKABLE void devTestImageTransform();
    Q_INVOKABLE void devTestCutOut();
    Q_INVOKABLE void devTestStickers();
    Q_INVOKABLE void devTestEyedropper();
    Q_INVOKABLE void devTestPixelLoupe();
    Q_INVOKABLE void devTestCaptureOnRelease();
    Q_INVOKABLE void devTestOverlayMode();
    Q_INVOKABLE void devTestOverlayPreview();
    Q_INVOKABLE void devTestOcrBoxes();
    Q_INVOKABLE void devTestOcrHighlight();
    Q_INVOKABLE void devTestAutoRedact();
    Q_INVOKABLE void devTestCursorOverlay();
    Q_INVOKABLE void devTestStylePresets();
    Q_INVOKABLE void devTestOcrAutoLang();
    Q_INVOKABLE void devTestOcrEngine();
    Q_INVOKABLE void devTestClipboardPaste();
    Q_INVOKABLE void devTestCaptureDelay();
    Q_INVOKABLE void devTestCopyAs();
    Q_INVOKABLE void devTestCopyFile();
    Q_INVOKABLE void devTestWatermark();
    Q_INVOKABLE void devTestWatermarkPreview();
    Q_INVOKABLE void devTestCallout();
    Q_INVOKABLE void devTestShiftSnap();
    Q_INVOKABLE void devTestPenLine();
    Q_INVOKABLE void devTestQrPreview();
    Q_INVOKABLE void devTestQrText();
    Q_INVOKABLE void devTestShareSources();
    Q_INVOKABLE void devTestShortenLink();
    Q_INVOKABLE void devTestPrint();
    Q_INVOKABLE void devTestTrashAfterUpload();
    Q_INVOKABLE void devTestBackgroundRemoval();
    Q_INVOKABLE void devTestDiagnostics();
    Q_INVOKABLE void devTestSystemCheck();
    Q_INVOKABLE void devTestWelcome();
    Q_INVOKABLE void devTestDoNotDisturb();
    Q_INVOKABLE void devTestHideOnCapture();
    Q_INVOKABLE void devTestExternalAction();
    Q_INVOKABLE void devTestExternalActionTimeout();
    Q_INVOKABLE void devTestTaskPreset();
    Q_INVOKABLE void devTestCliOutput();
    Q_INVOKABLE void devTestMeasureTools();
    Q_INVOKABLE void devTestHardwareEncoder();
    Q_INVOKABLE void devTestFreezeRecorder();
    Q_INVOKABLE void devTestPerAppAudio();
    Q_INVOKABLE void devTestInstantReplay();
    Q_INVOKABLE void devTestTrimRecording();
    Q_INVOKABLE void devTestTrimCut();
    Q_INVOKABLE void devTestPauseExcise();
    Q_INVOKABLE void devTestVideoQuality();
    Q_INVOKABLE void devTestAudioTracks();
    Q_INVOKABLE void devTestAudioInputs();
    Q_INVOKABLE void devTestAudioCapture();
    Q_INVOKABLE void devTestTrimAudio();
    Q_INVOKABLE void devTestCursorCapability();
    Q_INVOKABLE void devTestLanguage();
    Q_INVOKABLE void devTestUpdateCheck();
    Q_INVOKABLE void devTestZipExport();
    Q_INVOKABLE void devTestUpdateAvailable();
    Q_INVOKABLE void devTestAutoRestart();
    Q_INVOKABLE void devTestInstallerUpdate();
    Q_INVOKABLE void devTestStagedUpdate();
    Q_INVOKABLE void devTestCountdown();
    Q_INVOKABLE void devTestFullscreenCountdown();
    Q_INVOKABLE void devTestSaveDialog();
    Q_INVOKABLE void devTestFilename();
    Q_INVOKABLE void devTestScrollStitch();
    Q_INVOKABLE void devTestScrollHandoff();
    QString smokeTestLog() const { return m_smokeLog; }
    bool smokeTestRunning() const { return m_smokeRunning; }
    int editorWindowsOpen() const { return m_editorWindows; }
    bool watchFolderActive() const;
    bool ocrHasLanguages() const;
    QStringList ocrEngines() const;
    bool windowsOcrUsable() const { return m_windowsOcrUsable; }
    QString ocrEffectiveEngine() const;
    Q_INVOKABLE void checkOcrEngines();
    bool ffmpegAvailable() const;
    QString watermarkPreviewSource() const;
    QString replayWatermarkPreviewSource() const;
    // The %game% a replay watermark preview shows: the game now, else the last one played.
    QString replayPreviewGame() const;
    bool vaapiAvailable() const { return m_vaapiAvailable; }
    bool nvencAvailable() const { return m_nvencAvailable; }
    bool perAppAudioAvailable() const;
    QString audioBackend() const;
    Q_INVOKABLE QVariantList audioApplicationNodes() const; // synchronous (dev/smoke only)
    // Async variant for the UI: enumerates off-thread and emits
    // audioApplicationNodesReady so opening the audio dropdown never blocks.
    Q_INVOKABLE void requestAudioApplicationNodes();
    // Capture-capable input devices (Audio/Source nodes: mics and virtual
    // sources), same pw-dump transport and threading as the app nodes above.
    bool audioInputListAvailable() const;
    Q_INVOKABLE QVariantList audioInputDevices() const; // synchronous (dev/smoke only)
    Q_INVOKABLE void requestAudioInputDevices();
    // Install the QTranslators for the current uiLanguage setting (swapping any
    // previously installed ones). Called once before the engine loads and again
    // whenever the language setting changes (live retranslate + tray rebuild).
    Q_INVOKABLE void applyLanguage();
    bool hotkeysAvailable() const;
    QString hotkeyBackend() const { return m_hotkeyBackend; }
    QVariantMap hotkeyConflicts() const { return m_hotkeyConflicts; }
    bool desktopShortcutsAuto() const;
    QString desktopShortcutName() const;
    bool autostartEnabled() const;
    void setAutostartEnabled(bool on);
    QStringList trayIconPresets() const;  // image files in trayIconsDir()
    QStringList bundledTrayIcons() const; // qrc-bundled preset icons
    QVariantList trayMenuEntries() const;
    QColor trayContrastColor() const;
    QString toastText() const { return m_toast; }
    QString appVersion() const { return QStringLiteral(UNISIC_VERSION); }
    QString buildNumber() const { return QStringLiteral(UNISIC_BUILD); }
    // In the .cpp: the generated unisic_build_date.h changes on every commit -
    // including it here would recompile every AppContext.h dependent each time.
    QString buildDate() const;
    // Release notes (markdown) in `lang` ("en"/"pl"): the `### English`/
    // `### Polski` block of the bundled CHANGELOG.md section whose `##`
    // heading matches changelogVersion(). Empty when there is no such entry.
    // Shown when the user clicks the version label.
    Q_INVOKABLE QString changelog(const QString &lang) const;
    // The version whose section changelog() returns - appVersion() in a
    // release build. A dev build shows the TOP (newest) section instead: work
    // for the next release accumulates under its future heading, which would
    // otherwise stay invisible in-app until the version bump.
    QString changelogVersion() const;
    bool patchNotesUnseen() const { return m_settings->lastSeenVersion() != appVersion(); }
    // Record the running version as seen so the hint stops (idempotent).
    Q_INVOKABLE void markPatchNotesSeen();

    // Capture entry points (also bound to hotkeys and tray).
    // One-shot override used by `unisic --delay SECONDS --region` et al. It is
    // consumed by the next screenshot delay and never writes the saved default.
    void setNextCaptureDelayMs(int delayMs);
    void setNextCaptureOutput(const QString &path, const QString &format, bool toStdout);
    Q_INVOKABLE void captureFullScreen();
    Q_INVOKABLE void captureRegion();
    Q_INVOKABLE void captureMeasure();
    Q_INVOKABLE void captureScroll();
    // Single monitor: the screen under the cursor (fallback: primary).
    Q_INVOKABLE void captureScreenUnderCursor();
    // Single monitor picked by its QScreen name (tray submenu, `--screen`);
    // an empty name is the screen under the cursor.
    Q_INVOKABLE void captureScreenNamed(const QString &name);
    // Repeat the last region capture's exact rect without opening the overlay
    // (ShareX "repeat last capture"). Errors as a toast when no region is
    // stored or its screen is gone.
    Q_INVOKABLE void recaptureLastRegion();
    // Region selection -> OCR/QR -> clipboard. No save/history/notification.
    Q_INVOKABLE void captureRegionOcr();
    Q_INVOKABLE void captureWindow();
    Q_INVOKABLE QString pickWatermarkImage(bool replay = false);
    // THE watermark step: the after-capture pipeline and the Settings preview
    // both go through here, so a preview cannot show something the capture
    // will not do. Returns the source unchanged (still implicitly shared, no
    // full-frame copy) when the watermark is off or has nothing to stamp.
    QImage stampWatermark(const QImage &source) const;
    // Bring a file you already have into the app: an image opens in the editor,
    // a recording in the trim window. One entry point, routed by what the file
    // actually is - the two windows are the same ones a capture would open.
    // kind: "image" (editor), "video" (trim window), or empty for both. It only
    // preselects the dialog's filter - where the file actually lands is decided
    // by what it IS (editableKindFor), so picking an mp4 under "Images" still
    // opens the trim window instead of failing.
    Q_INVOKABLE void openFileForEditing(const QString &kind = {});
    // THE router: a path already on disk goes to the window that can take it
    // (image -> editor, recording -> trim window, anything else -> a toast).
    // openFileForEditing, the main window's drop target and the clipboard
    // paste all end here, so there is exactly one routing rule to maintain.
    // NOT openFile(), which hands the path to the DESKTOP's default app.
    Q_INVOKABLE void openPath(const QString &path);
    // A drop payload that carries file references. Picks the first entry
    // Unisic can actually open (the editor and the trim window are both
    // single-document, so a whole folder would bury the desktop) and says out
    // loud what happened to the rest. Remote urls are refused, not downloaded.
    Q_INVOKABLE void openDroppedUrls(const QVariantList &urls);
    // A drop that carries PIXELS instead of a file (a drag out of a browser).
    // Returns false when the bytes are not a decodable image, so the caller
    // can try the next offered mime type before giving up.
    Q_INVOKABLE bool openImageData(const QByteArray &data);
    // Ctrl+V in the main window: clipboard image -> a NEW editor document (no
    // overwrite path, so Ctrl+S saves a fresh capture), else the first copied
    // file url Unisic can open, through openPath() - the same rule a drop
    // follows. Never fails silently. The routing itself lives in
    // pasteMimeData(), which takes the payload from anywhere.
    Q_INVOKABLE void pasteFromClipboard();
    // "image" | "video" | "" - which window (if any) can take this file. Split
    // out of openFileForEditing so the routing is checkable without a dialog.
    static QString editableKindFor(const QString &path);
    Q_INVOKABLE void openTrimRecording(const QString &path);
    // Write the selection to a new file next to the source.
    // lossless=false (the default): the selection is re-encoded, so the cut
    // lands on the exact frame the trim window previewed. lossless=true: a
    // stream copy, which is instant but can only START on a keyframe - the trim
    // window snaps its in-point onto one first (TrimController::snapStart), so
    // what it showed is still what gets written. GIF ignores the flag: its
    // demuxer cannot seek and stream-copying one produces a file that starts at
    // 0 and ignores the range, so a GIF is always re-rendered. audioGains is
    // one value per audio track in stream order (-1 drops the track, 1.0
    // leaves it, anything else is a volume factor); empty or all-1.0 keeps the
    // audio untouched (stream copy in lossless mode). Any edit re-encodes the
    // audio only - the video keeps its lossless/exact behaviour either way.
    // mixTrack >= 0 names the recording's own mix track (trim window detects
    // it): on any edit that track is rebuilt by amixing the kept stems at
    // their gains, so the edit is audible in the track players actually play.
    Q_INVOKABLE void trimRecording(const QString &path, qreal startSeconds, qreal endSeconds,
                                   bool lossless = false,
                                   const QVariantList &audioGains = {},
                                   int mixTrack = -1);
    // The clip editor's export, trimRecording's superset. Keys: path,
    // segments ([[start, end], ...] seconds, ascending: the kept spans,
    // joined in order), lossless, gains, mixTrack (as above), titles (one
    // per audio track, written back when spans are joined), crop {x, y, w,
    // h} in source pixels with width/height the source size, shortSide (px
    // of the shorter output side, 0 = as is, never upscales) and name (the
    // output's base name, empty = "<source>-trimmed"). A stream copy is only
    // possible for one span with no crop or scale; anything else re-encodes.
    // The output path, or "" when it was refused before starting (the window
    // keeps its edits). clipExportFinished(output, ok) ends every started one.
    Q_INVOKABLE QString exportClip(const QVariantMap &options);
    Q_INVOKABLE void startGifRegion();
    Q_INVOKABLE void startGifFullScreen();
    Q_INVOKABLE void startVideoScreen();
    Q_INVOKABLE void startVideoRegion();
    Q_INVOKABLE void startVideoWindow();
    Q_INVOKABLE void stopRecording();
    Q_INVOKABLE void togglePauseRecording();
    Q_INVOKABLE void startInstantReplay();
    Q_INVOKABLE void stopInstantReplay();
    Q_INVOKABLE void saveInstantReplay();

    Q_INVOKABLE void copyText(const QString &text);
    // A QR code of any text up to 2048 bytes: an upload link, or what was copied.
    Q_INVOKABLE void showQr(const QString &text);
    // Sharing what you already have (src/upload/UploadSources.cpp). Each goes
    // through the same failure chain and after-upload actions as a capture.
    Q_INVOKABLE void uploadAnyFile();       // file dialog, any type
    Q_INVOKABLE void uploadPath(const QString &path);
    Q_INVOKABLE void devTestWatchFolder();
    Q_INVOKABLE void uploadClipboard();     // a copied file, image or text
    Q_INVOKABLE void qrFromClipboard();     // QR code of the copied text
    // What uploadClipboard() sends for this payload: "files", "image", "text",
    // or "" for nothing it can upload. Pure, so the routing is checkable
    // without touching the real clipboard.
    static QString clipboardUploadKind(const QMimeData *mime);
    // The name copied text is uploaded under: the filename template, .txt.
    QString clipboardTextFileName() const;
    // Text representations of a capture. The data URI encode is asynchronous
    // because a full-resolution PNG must never stall the GUI thread.
    void copyImageAs(const QImage &img, const QString &filePath, const QString &url,
                     const QString &format, std::function<void(bool)> done = {});
    Q_INVOKABLE void openFile(const QString &path);
    Q_INVOKABLE void openDirectory(const QString &path);
    // Opens the containing folder with the file pre-selected
    // (org.freedesktop.FileManager1.ShowItems, explorer /select on Windows;
    // falls back to openDirectory).
    Q_INVOKABLE void showInFileManager(const QString &path);
    // Reopens the first-run welcome card (Settings → General → Diagnostics).
    // Main.qml answers with an instance that does NOT consume the one-shot
    // latch, so a manual peek can't hide the card from a genuine first run.
    Q_INVOKABLE void showWelcome();
    // "text/uri-list" payload for dragging a history capture out to another
    // app (file manager, or a video editor like LosslessCut). Fully-encoded so
    // spaces/# in the path survive the drop (external consumers percent-decode).
    Q_INVOKABLE QString fileDragUri(const QString &path) const;
    // important: shown even when the user disabled notifications (errors
    // must not vanish silently).
    Q_INVOKABLE void showToast(const QString &text, bool important = false);
    // A window whose QML failed to load: a broken build, so the user is asked to report it.
    void reportBrokenWindow(const QQmlComponent &component);
    // Every quit that starts in the UI goes through here instead of Qt.quit(),
    // purely so the log names the path that ended the process. `reason` is a
    // fixed English tag for the log, never shown to the user.
    Q_INVOKABLE void quitApp(const QString &reason);
    Q_INVOKABLE void ocrFile(const QString &path);   // OCR an image file, copy text
    Q_INVOKABLE QString formatShortcut(int key, int modifiers, int nativeScanCode = 0) const;
    Q_INVOKABLE void setShortcutRecording(bool recording);
    Q_INVOKABLE void applyHotkeys();
    // Push ONE just-edited action - never re-asserts the app's possibly-stale
    // copies of the others (that used to clobber KCM edits).
    Q_INVOKABLE void applyHotkey(const QString &actionId);
    // Run a hotkey action's entry point directly. Used by the `--hotkey <id>`
    // CLI, which is what the desktop custom-shortcut bindings spawn on desktops
    // without a native hotkey backend.
    Q_INVOKABLE void runHotkeyAction(const QString &actionId) { dispatchHotkey(actionId); }
    // Write / clear Unisic's capture actions in the desktop's own custom-shortcut
    // store (COSMIC/GNOME/Cinnamon/Xfce). Returns false + toasts on failure.
    Q_INVOKABLE bool installDesktopShortcuts();
    Q_INVOKABLE void removeDesktopShortcuts();
    // Copy-paste guidance (the exact commands + where to add them) for desktops
    // we can't write automatically - and as a fallback everywhere.
    Q_INVOKABLE QString desktopShortcutManualText() const;
    Q_INVOKABLE QString exportSettings(const QUrl &file);   // "" on success, else error
    Q_INVOKABLE QString importSettings(const QUrl &file);
    // Native (DE) file picker + export/import in one call - the QML FileDialog
    // fell back to an ugly non-native dialog under the forced Basic style.
    Q_INVOKABLE void exportSettingsDialog();
    Q_INVOKABLE void importSettingsDialog();
    // Export the selected history entries (by id) to a ZIP: resolve to on-disk
    // files, open a native save dialog, then archive. Linux shells out to
    // Info-ZIP (`zip`; missing → an actionable toast), Windows writes the
    // archive with the linked libarchive (see writeZip).
    Q_INVOKABLE void exportEntriesToZipDialog(const QVariantList &ids);
    // Archive `files` into destPath.zip asynchronously. `done` (if set) receives
    // (ok, message); otherwise the outcome is toasted. Used by the history export
    // and the dev/smoke harness.
    void exportFilesToZip(const QStringList &files, const QString &destPath,
                          std::function<void(bool, const QString &)> done = {});
    Q_INVOKABLE QString filenamePreview() const;
    // The tokens the filename template understands, for the settings field to
    // offer as chips and draw as pills. Same shape as
    // UploadManager::templateHelp, and for the same reason: the list comes from
    // the code that performs the substitution, never from the QML.
    Q_INVOKABLE QVariantMap filenameHelp() const;
    // Custom tray icon. addTrayIcon = pick a file, COPY it into trayIconsDir;
    // selectTrayIcon = pick a known path (gallery tile; "" reverts to default);
    // clear = default. trayIconsDir = the folder the user drops their icons into.
    Q_INVOKABLE void addTrayIcon();
    Q_INVOKABLE void selectTrayIcon(const QString &path);
    Q_INVOKABLE void clearTrayIcon();
    Q_INVOKABLE QString trayIconsDir() const;
    // Recolored PNG data: URL of a bundled monochrome preset for the gallery
    // thumbnail (so the preview matches the recolored tray icon). color is
    // passed in (App.trayContrastColor) so the binding refreshes on a scheme flip.
    Q_INVOKABLE QString trayIconThumb(const QString &path, const QColor &color) const;

    // Used by EditorSession / CaptureNotification. fileName: reuse a name
    // computed once per capture (save and upload must agree); empty = generate.
    // allowAutoConvert=false turns OFF the over-size re-encode for a save whose
    // format the user just picked by hand ("Save as GIF", "Convert to WebP"):
    // silently rewriting that into something else would undo the one decision
    // the click was.
    QString saveImageAuto(const QImage &img, const QString &fileName = {},
                          bool allowAutoConvert = true);
    QString saveImageTo(const QImage &img, const QString &dir, const QString &fileName = {},
                        bool allowAutoConvert = true);
    // Saves an image directly to targetPath without a collision-dedup suffix,
    // encoded according to the target file's extension. Used when the path was
    // explicitly chosen by the user (e.g. Save As dialog).
    QString saveImageExact(const QImage &img, const QString &targetPath,
                           bool allowAutoConvert = true);
    // Overwrites an EXISTING image file in place with `img`, encoded for the
    // extension that file already has (so a .jpg keeps the quality setting and
    // a .gif goes through ffmpeg instead of failing). Toasts and returns false
    // when nothing could be written. The editor's overwrite-save calls this.
    bool overwriteImageFile(const QImage &img, const QString &path);
    // The format an UPLOAD should be encoded in: the upload-format setting when
    // it is set, otherwise "" meaning "follow the save format". One place, so
    // the capture, the notification card and the editor cannot disagree.
    QString uploadImageFormat() const;
    // template + extension. formatOverride is for a one-off save in something
    // other than the format Settings picked (the editor's "Save as GIF");
    // empty means follow the setting.
    QString makeFileName(const QString &formatOverride = {}) const;
    // Rewrites an existing capture into `format` (png/jpg/webp/gif) beside
    // itself, keeping the original. Returns the new path, or "" after a toast.
    // The history tile's one-off "Save as GIF" calls this.
    Q_INVOKABLE QString convertFileTo(const QString &path, const QString &format);
    void copyImageToClipboard(const QImage &img);
    // Puts a saved file on the clipboard as the file (see makeFileMime).
    void copyFileToClipboard(const QString &path);
    // Play the selected capture-sound cue (General > Capture sound). No-op
    // when "off" or no player (pw-play/paplay/aplay) is present.
    void playCaptureSound();
    // Same, for finished recordings/GIFs (General > Recording sound) -
    // a separate cue with its own setting.
    void playRecordingSound();
    // Cue the instant recording begins (after the countdown), own setting.
    void playRecordStartSound();
    // Fixed trash cue for explicit deletions - always the bundled "trash"
    // sound, deliberately not user-configurable.
    void playTrashSound();
    // Preview the selected capture sound from the settings UI.
    Q_INVOKABLE void previewCaptureSound() { playCaptureSound(); }
    Q_INVOKABLE void previewRecordingSound() { playRecordingSound(); }
    Q_INVOKABLE void previewRecordStartSound() { playRecordStartSound(); }
    // Live preview of the capture card while the user edits its style, corner or
    // edge margin: the REAL card, on the real screen, through the real path (the
    // layer surface or the XWayland helper), with a placeholder image. A drawn
    // mock-up would have to guess what only the compositor knows - where panels
    // and docks push the card to - which is the one thing worth previewing.
    // Re-entrant: each call replaces the card still on screen, so dragging a
    // slider re-renders it live. Never fires the native-notification fallback:
    // an unwanted desktop notification is not a preview.
    // `overrides` (setting name -> value, see NotifCard::settingKeys) renders a
    // card for values the user has NOT saved - pointing at "Top left" in the
    // dropdown must show a top-left card without committing it. Empty = preview
    // exactly what is saved.
    Q_INVOKABLE void previewCapturePopup(const QVariantMap &overrides = {});
    Q_INVOKABLE void hideCapturePopupPreview();
    // "Copy last capture" hotkey: put the most recent screenshot of this
    // session back on the clipboard (toast when none exists yet).
    Q_INVOKABLE void copyLastCapture();
    // Ids for the Settings combo: "off", the bundled cues, then any user
    // files dropped into ~/.config/unisic/sounds (basenames incl. extension).
    Q_INVOKABLE QStringList captureSoundIds() const;
    // Pick an audio file and COPY it into the user sounds dir (the player is
    // only ever handed bundled cues or files from that dir - never an
    // arbitrary config-supplied path). Returns the new id, "" on cancel/fail.
    Q_INVOKABLE QString addCustomSound();
    // historyId: the entry this capture already owns, so the upload URL updates
    // it instead of adding a second tile (0 = no entry yet).
    void uploadImage(const QImage &img, UploadDone done, quint64 historyId = 0);
    void openEditor(const QImage &img, const QString &overwritePath = {}, quint64 historyId = 0,
                    bool pickText = false);
    // Floating, pinnable, translucent preview of a capture. Returns false when
    // the window could not be created. `sourcePath` is the file the image came
    // from (history); the preview then offers edit/copy/upload/OCR on it.
    bool openPreview(const QImage &img, const QString &sourcePath = {});
    // Re-open a saved capture from history; editor save() overwrites it in place.
    Q_INVOKABLE void editFromHistory(const QString &filePath);
    // Open a saved capture from history in the floating pinned preview.
    Q_INVOKABLE void previewFromHistory(const QString &filePath);
    // Copy a saved image file's pixels to the clipboard (history card).
    Q_INVOKABLE void copyImageFromHistory(const QString &filePath);
    Q_INVOKABLE void copyAsFromHistory(const QString &filePath, const QString &url,
                                       const QString &format);
    // Upload a saved capture file (history card) to the active destination and
    // write the resulting URL back onto its history entry. `watchedDir` (the
    // watched folder's canonical path) marks a watched-folder upload: the file
    // must really be in that folder, and the job ends when the watch changes.
    Q_INVOKABLE void uploadFromHistory(const QString &filePath, const QString &watchedDir = {});
    // Print a saved image file (history card) through printImage.
    Q_INVOKABLE void printFromHistory(const QString &filePath);
    void ocrImage(const QImage &img);                // OCR + copy recognized text
    // OCR the image and deliver per-word boxes on the GUI thread (editor's
    // selectable-text overlay). Empty words + a message on failure/no-OCR.
    void ocrBoxes(const QImage &img, std::function<void(const QVector<OcrWord> &, const QString &)> cb);
    // The Tesseract language spec every OCR path actually uses: auto-detected
    // installed langpacks when ocrAutoLanguage is on, else the manual spec.
    QString effectiveOcrLanguages() const;
    // Upload for the capture popup: reuses the existing history entry (by path)
    // instead of adding a new one, and reflects progress back on the popup.
    // Empty `destination` runs the failure chain; a name (the Upload button's
    // right-click picker) goes to exactly that server.
    void uploadFromNotification(CaptureNotification *n, const QImage &img, const QString &path,
                                const QString &destination = {});
    // Desktop-aware "what to do about it" suffix for capture failures.
    QString captureErrorGuidance(const QString &err);

signals:
    // An exportClip() that started has ended; on failure the window that asked
    // stays open with its edits, so the user can retry.
    void clipExportFinished(const QString &output, bool ok);
    void audioApplicationNodesReady(const QVariantList &nodes);
    void audioInputDevicesReady(const QVariantList &devices);
    void recordingChanged();
    void currentGameChanged();
    void saveProgressChanged();
    void recordSecondsChanged();
    void toastChanged();
    void showMainWindowRequested();
    // A native-package update was discovered and can be installed via the
    // install.sh-in-a-terminal path - QML opens the "Install now?" prompt.
    void installerUpdatePromptRequested(const QString &version);
    // Re-opens the first-run welcome card on demand (Settings / Developer pane).
    void showWelcomeRequested();
    void cliCaptureReady(const QByteArray &data, const QString &error);
    // A `--output PATH` capture reached its end: written (ok), or failed or
    // cancelled, with `error` for the terminal when there is something to say.
    // The process that parsed --output off argv exits on it; a running instance
    // handed the command over the single-instance socket only replies to the
    // caller and keeps running, it is the user's app.
    void cliCaptureFinished(bool ok, const QString &error);
    void hotkeysAvailableChanged();
    void hotkeyConflictsChanged();
    void watermarkPreviewChanged();
    void replayWatermarkPreviewChanged();
    void recordingAvailableChanged();
    void scrollCaptureActiveChanged();
    void trayAvailableChanged();
    void shortcutRecordingChanged();
    void editorWindowsOpenChanged();
    void watchFolderActiveChanged();
    void ocrEngineStateChanged();
    void smokeTestChanged();
    void patchNotesUnseenChanged();
    void autostartEnabledChanged();
    void trayIconPresetsChanged();
    void trayMenuEntriesChanged();
    void trayContrastColorChanged();
    void recordingCapabilitiesChanged();

private:
    // captureScreenUnderCursor() with an empty name, captureScreenNamed() otherwise.
    void captureOneScreen(const QString &name);
    // The paste ROUTER, split from pasteFromClipboard() so a payload can be
    // routed without going near QClipboard: pixels -> a new editor document,
    // a local file url -> openPath(), anything else (and a null payload, which
    // is what an empty clipboard hands over) -> a toast that says why.
    void pasteMimeData(const QMimeData *mime);
    // uploadClipboard()'s sender, split off for the same reason.
    void uploadMimeData(const QMimeData *mime);
    bool systemIsDark() const;                        // OS light/dark scheme
    QIcon recoloredTrayIcon(const QString &path) const; // bundled preset -> contrast
    // The members below up to showInFolderCheck() are defined per platform in
    // src/platform/DesktopShell.cpp and DesktopShell_win.cpp.
    void refreshAutostartIfStale();       // rewrite if the binary/AppImage path moved
    void requestPortalAutostart(bool on); // Flatpak only: org.freedesktop.portal.Background
    // The archiver half of exportFilesToZip. `members` are (name in the
    // archive, file on disk) with the names already unique; `done` gets
    // (true, "") or (false, the message to show).
    void writeZip(const QList<QPair<QString, QString>> &members, const QString &dest,
                  std::function<void(bool, const QString &)> done);
    QString zipUnavailableReason() const; // why ZIP export cannot run, translated; "" when it can
    QString showInFolderCheck() const;    // smoke: can showInFileManager select the file?
public:
    // The system print dialog, then the image on one page: the xdg-desktop-
    // portal Print portal on Linux, QPrintDialog on Windows. `title` names the
    // print job. Defined per platform in src/platform/DesktopShell*.cpp.
    void printImage(const QImage &img, const QString &title);
    // Pure: where the image goes on a page whose printable area is `area`, in
    // points. Printed at its on-screen size (96 dpi pixels), shrunk to fit when
    // larger, never enlarged, centred.
    static QRectF printImageRect(const QSize &image, const QRectF &area);
    // Pure: a one-page PDF of `img` laid out on the portal's page setup (Width,
    // Height and margins in mm, Orientation). A4 when the setup names no paper.
    static QByteArray printPdf(const QImage &img, const QVariantMap &pageSetup);
private:
    QIcon trayIcon() const;      // custom (Settings) if valid, else bundled default
    QIcon trayIconBadged() const;// trayIcon() + a red recording dot
    void applyTrayIcon();        // push trayIcon() to the live QSystemTrayIcon
    void startWatchFolder();     // follows Settings::watchFolder for good
    QMenu *buildTrayMenu();
    void styleTrayMenu(QMenu *menu);      // the tray menu minus Settings::hiddenTrayItems
    struct HotkeyAction {
        QString id;
        QString name;
        QString keys;
    };
    QVector<HotkeyAction> hotkeyActions() const;
    // The capture actions to expose as desktop custom shortcuts, each with its
    // spawn command `unisic --hotkey <id>` (shell-quoted binary path).
    QList<ShortcutBinder::Binding> desktopShortcutBindings() const;
    QString hotkeyCommand(const QString &actionId) const;
    // Watch a shortcut store the DESKTOP itself rewrites (Singularity's labwc
    // rc.xml) and silently re-install our entries when they disappear.
    void armDesktopShortcutReassert();
    QFileSystemWatcher *m_shortcutStoreWatcher = nullptr;
    QTimer *m_shortcutReassertDebounce = nullptr;
    // Consecutive re-installs whose entries the desktop wiped again before the
    // next pass - the give-up valve for a rewrite war (see reassert lambda).
    int m_shortcutReassertMisses = 0;
    bool m_shortcutReassertFailShown = false; // toast once per launch, then log only
    void dispatchHotkey(const QString &actionId);
    void bindPortalHotkeys();
    void bindX11Hotkeys();
    // Record (owner non-empty or refused) or drop the conflict of one action.
    // `refused`: the daemon would not take the key at all (an edit), so the row
    // keeps showing it until the next push of that action or the next launch;
    // keepRefused stops a later passive re-check from erasing that.
    void setHotkeyConflict(const QString &actionId, const QString &keys, const QString &owner,
                           bool refused = false, bool keepRefused = false);
    // Owner lookups for `keys` of one action, then setHotkeyConflict.
    void recheckHotkeyConflict(const QString &actionId, const QList<int> &keys, bool refused,
                               bool keepRefused = false);
    void syncHotkeyFromDaemon(const QString &actionId, const QString &portable);
    void syncAllHotkeysFromDaemon();
    // Query each action's live daemon binding; with heal, re-assert stored
    // keys on actions the daemon reports unbound. Lines for smoke/dev output.
    // `conflicts` (optional) collects keys that are in OUR binding yet resolve
    // to ANOTHER component daemon-side (e.g. a KWin script) - those actions
    // look bound but never fire, and healing cannot win the key back.
    QStringList hotkeyBindStatus(int *unbound, bool heal, QStringList *conflicts = nullptr);
    // Production counterpart: same daemon-authoritative audit without blocking
    // the GUI thread between actions, owner lookups or healing writes.
    void hotkeyBindStatusAsync(
        bool heal,
        std::function<void(int, const QStringList &, const QStringList &)> done);
    // Windows (editor/preview) opened while the smoke test runs - the final
    // step closes them so F8 leaves no manual cleanup behind.
    QVector<QPointer<QQuickWindow>> m_smokeWindows;
    // Same idea one scope down, for a dev CHECK that has to open real windows
    // to assert anything (the import routing opens four editors). RAII, so an
    // early "FAIL (...)" return still takes its windows with it.
    bool m_collectCheckWindows = false;
    QVector<QPointer<QQuickWindow>> m_checkWindows;
    struct CheckWindowCollector {
        explicit CheckWindowCollector(AppContext *ctx);
        ~CheckWindowCollector();
        AppContext *ctx;
    };
    // Export -> verify all properties serialized -> import back. Returns a
    // "PASS (...)"/"FAIL (...)" line shared by the smoke test and dev button.
    QString settingsRoundTripCheck();
    // Which packaging channel owns updates, and whether the update affordances
    // agree with it. The AUR case is the one that can go wrong silently: the
    // marker file is the only thing separating "your helper updates this" from
    // an "Install now" button that would pacman -U over the helper's package.
    QString installChannelCheck() const;
    // Loads the QML singleton and verifies the complete editor/overlay letter
    // mapping from the same ToolCatalog table the keyboard handlers consume.
    QString toolShortcutsCheck() const;
    // Builds the real UOverlayPreview and asserts it agrees with the overlay it
    // stands in for: one entry per OverlayController purpose, and a toolbar that
    // stays on the mock screen in every configured position.
    QString overlayPreviewCheck();
    // Read text (#159): the overlay's button arms the text pick only with a
    // selection, and the shot opens the editor in it with no after-capture action.
    QString readTextCheck();
    // Underline highlight through the editor's own glyph request (OCR on a
    // worker), not injected boxes. Async: done gets the PASS/FAIL line.
    void underlineCheck(std::function<void(const QString &)> done);
    // History search/filter model: seeds three entries covering every filter
    // dimension, asserts each filter, then removes them again.
    QString historyFilterCheck();
    QString trashAfterUploadCheck();
    void backgroundRemovalCheck(std::function<void(const QString &)> done);
    // unisic.stats: counts into a scratch file (never the user's), asserts the
    // day/month/year totals, and that the real file, if any, still parses.
    QString captureStatsCheck();
    // Imgur is unusable without a per-user Client-ID: assert no stored
    // destination kept the old shipped placeholder, and that an Imgur
    // destination without an ID fails fast with a message that says what to do
    // (instead of spending an upload on a 429 from Imgur).
    QString imgurSetupCheck();
    QString vgyMeCheck() const;
    // GitHub Pages (parked, docs/dev/architecture.md): the editor's five fields
    // compose an http destination that reads back unchanged, the link is the
    // public address plus the committed file's name, and the shipped preset
    // (no repository, no token) is refused before any request.
    // QString gitHubPagesCheck();
    // The failure chain: uploadChain() ordering, then a real chain over two
    // scratch servers that refuse before any request (Imgur with no Client-ID,
    // vgy.me with no key), so nothing leaves the machine. A hand-picked server
    // must not fall through to the next one.
    QString uploadChainCheck();
    // The two pieces of a curl destination that used to need a real server to
    // see: where the file is PUT (the %file% token, and the legacy append when
    // it is absent, with a file name that must not be able to climb out of the
    // target directory), and what curl's stdout is turned into. Pure string
    // work, so it runs offline.
    QString curlDestinationCheck() const;
    // Puts every template variable the destination editor offers as a chip
    // through the code that has to consume it. Guards the one way this feature
    // fails silently: a chip for a token nothing substitutes uploads the literal
    // "%file%" and looks fine until the link is dead.
    QString templateVarsCheck() const;
    // Encodes a small image to a still GIF and reads the result back: header,
    // frame count and size. Needs ffmpeg, so it reports SKIP without one -
    // which is also the state where saving a GIF falls back to PNG.
    QString staticGifCheck() const;
    // The OCR engine choice without running a recognizer: the platform default
    // is a runnable engine and listed first, an id this build cannot run reads
    // as Tesseract, and a word box splits into in-order glyph slices that tile
    // it (Windows OCR has no letter boxes). Ends with the engine in use.
    QString ocrEngineCheck() const;
    // The conversion policy every re-encode goes through (ImageEncode::encode):
    // the three formats Qt writes come back with their own magic numbers, a
    // transparent JPEG comes back a PNG with the reason attached, and the
    // renaming that has to follow it lands on the right dot. Ends with what the
    // upload / incoming / over-size settings are set to do right now.
    QString imageConvertCheck() const;
    // Renders the Settings watermark preview through the real pipeline step
    // and reports whether the mark landed on the mock capture.
    QString watermarkPreviewCheck() const;
    // The server editor's "Test upload" path (UploadManager::testDestination):
    // an unusable form must be refused before any request goes out, a usable
    // one must really travel the curl transport (scratch file:// target, so the
    // check stays offline), and neither may persist anything. Async - `done`
    // gets one summary line, shared by the smoke step and the dev button.
    void destinationTestCheck(std::function<void(const QString &)> done);
    // An S3 destination's PUT as a local listener sees it: curl on this machine
    // knows --aws-sigv4, the request carries the SigV4 scope, the payload hash
    // header S3 requires and the file's Content-Type, and the link is the
    // object's address. Async, offline.
    void s3SigningCheck(std::function<void(const QString &)> done);
    // Layer-shell preview moved to another monitor: opens a preview, hands
    // PreviewController::hopTo() the next screen's centre and checks the
    // window now lives there and survived the hide/show. Async, SKIP on one
    // screen or without layer-shell (the compositor moves a normal window).
    void previewHopCheck(std::function<void(const QString &)> done);
    // Second half of destinationTestCheck(), chained off the guard's answer.
    // Split out precisely so the guard can WAIT for its answer instead of
    // assuming an empty form is refused synchronously.
    void destinationTestTransport(const QString &guard, int destsBefore,
                                  std::function<void(const QString &)> done);
    // Drop import: file payload, pixel payload, multi-file drop, and the four
    // refusals (remote url, unsupported type, missing file, folder). Exercises
    // the real router, so it opens - and then closes - real editor windows.
    QString importDropCheck();
    // Ctrl+V import: clipboard image, a copied file, several copied files,
    // plain text and an empty clipboard. Feeds pasteMimeData() directly, so the
    // real clipboard is neither read nor written - a dev check may not
    // overwrite what the user has on it (see the note in the .cpp).
    QString clipboardImportCheck();
    // A finished recording's clipboard offer: the file, its path as text and
    // GTK's list, live on the real clipboard. Shared by F8 and the dev button.
    QString copyFileCheck();
    // Record page Video/GIF mode: persisted, or the choice dies with the Loader.
    QString recordPageModeCheck();
    // Tray menu: hidden entries really leave it, Open/Quit never can, and no
    // separator is left leading, trailing or doubled.
    QString trayMenuCheck();
    // Multi-binding daemon round-trip on a scratch action ("F9, Meta+F9").
    QString altHotkeysCheck();
    // Round-trips the desktop custom-shortcut writer on the real store (touches
    // only Unisic's own entries): install then remove, both must succeed.
    QString desktopShortcutsCheck();
    QString scrollStitchCheck() const;
    QString scrollHandoffCheck();
    void editorDragCheck(std::function<void(const QString &)> done);
    // Idle gate for the automatic post-update restart: empty = safe to
    // restart, else a comma-joined list of what blocks it (recording, open
    // editors, visible window…).
    QString autoRestartBlockers() const;
    bool mainWindowVisible() const;
    // Restart into an installed update when idle; false = deferred.
    bool tryUpdateRestart();

    // forceCopy: the overlay was confirmed with Ctrl+C (Spectacle semantics) -
    // copy to the clipboard even when auto-copy is off.
    void finishCapture(const QImage &img, bool inhibited, bool forceCopy = false);
    // What the region overlay's confirm hands on: the editor's text pick for
    // Read text (#159), else the after-capture actions; a null image cancels.
    void deliverOverlayShot(const QImage &img, bool inhibited);
    // Shared player behind playCaptureSound/playRecordingSound: resolves a
    // bundled or user sound id and spawns pw-play/paplay/aplay.
    void playSoundId(const QString &id);
    // Approx playback length (ms) of a bundled/custom cue from its WAV header;
    // -1 if unknown (e.g. an OGG custom). Sizes the pre-record start-cue tail.
    int soundDurationMs(const QString &id) const;
    // Pre-recording start sequence. Calls begin(holdForCommit) IMMEDIATELY so the
    // portal share dialog resolves FIRST; when a countdown or a start sound is
    // set, holdForCommit=true and the recorder waits for commit(). On armed() the
    // countdown/cue runs, then commitRecordingAfterCue() releases encoding so no
    // countdown number and no start sound land in the recording.
    // target: the recorder whose armed() the countdown commits (null = m_recorder).
    void startRecorderCountdown(std::function<void(bool)> begin, GifRecorder *target = nullptr);
    void startVideoWindowArea(); // Windows: the target window's area as a region
    // Ticks the visible countdown (region frame number or toast), then commits.
    void runRecordCountdownVisuals(int secs);
    // Clears the number, plays the start cue, then commit()s encoding after a
    // short tail (repaint settled + cue played out, so neither is recorded).
    void commitRecordingAfterCue();
    bool m_recordHoldActive = false; // a hold-for-commit recording is pending
    QTimer *m_countdownTimer = nullptr; // the live countdown tick, none when idle
    // Instant replay started on its own (Settings::instantReplayAuto).
    GameDetector *m_gameDetector = nullptr; // only while the mode is "game"
    bool m_replayAuto = false;          // the ring was started by the setting
    bool m_replayStarting = false;      // startReplayRing is looking for the window
    int m_replayWindowTries = 0;        // auto start waiting for the game's window
    int m_replayStartGen = 0;           // bumped by a stop: stale lookups and retries do nothing
    bool m_replayStopping = false;      // the ring is closing its last segment
    qreal m_saveProgress = -1;
    QHash<const void *, qreal> m_saveJobs; // per job; at most the two recorders + trims
    void applyInstantReplayAuto();
    bool autoReplayWanted() const; // the setting asks for the ring right now
    // GameDetector lives while the auto mode is "game" or a replay ring runs
    // (the clips and the session are named after the game); otherwise there
    // is no 5 s poll at all.
    void updateGameDetector();
    void startReplayRing(bool hold);
    void dropReplayStart(); // cancel a pending window lookup, its retry and its hold
    void onGameChanged(const QString &name);
    void fillGameCovers();
    void setGameCover(const QString &name, const QString &cover);
    void gameCoverFallback(const QString &name, const QString &local, const QString &icon);
    void setSaveProgress(qreal p, const void *job);
    // The on-screen clip pill (Settings > Clips > indicator); see ClipOsd.
    void showClipIndicator(const QString &title, const QString &detail, const QString &tone,
                           int ms = 2600);
    // The steady corner dot (Settings > Clips): on while the ring records.
    void updateReplayDot();
    bool m_recordBorderCountdownOnly = false; // frame is a bare countdown (full-screen/window)
    int m_pendingCountdownSecs = 0;  // visible countdown length for the hold
    CaptureNotification *showCaptureNotification(const QImage &img, const QString &path,
                                                 const QString &kind, bool inhibited,
                                                 const QVariantMap &overrides = {});
    // Spawn the GNOME XWayland card process for one capture. Returns false when
    // it could not be started (caller then falls back to a native notification).
    bool showNotificationHelper(CaptureNotification *n, const QVariantMap &overrides = {});
    // Are notifications inhibited RIGHT NOW (fullscreen app / DND / screen share)?
    // Sampled at each capture/record trigger - BEFORE our own fullscreen selection
    // overlay opens, so the overlay can't self-suppress the resulting card - and
    // threaded per-operation to the card (never a shared member: a screenshot
    // during a recording would otherwise clobber the recording's value).
    // Consulted by the layer-shell card only (the native path is server-suppressed).
    bool nowInhibited() const;
    void setupTray();
    void defineHotkeys();
    // origin ("" | "replay" | "session" | "clip") travels from
    // GifRecorder::finished or the clip export down to the history entry: the
    // file is an .mp4 either way, so nothing downstream can work out where it
    // came from.
    void onRecordingFinished(const QString &path, const QString &origin = {});
    void finishRecordingEntry(const QString &path, const QImage &thumb, const QString &kind,
                              const QString &origin = {});
    // Region recording marker: a transparent, click-through fullscreen surface
    // that draws a frame just OUTSIDE the recorded rect (physRegion, physical
    // px on screen) so the user sees what is being captured without the frame
    // landing inside the ffmpeg crop. Hosted on layer-shell (KWin/wlroots/
    // COSMIC), a KWin fullscreen-transparent fallback, or - GNOME - a separate
    // XWayland helper process (see RecordBorderHelper.h).
    // countdownOnly: draw ONLY the centered countdown number, no frame and no
    // REC badge, centered on the whole surface rather than a sub-region. Used
    // for full-screen / window recordings, which have no region frame - the
    // overlay exists only to answer "is it about to record" and is torn down
    // the instant recording begins (a persistent surface would be captured).
    // countdownRef: logical size the countdown disc scales to (the recorded
    // window's stream size) - empty = scale to the whole surface. In-process
    // frame only; the GNOME helper keeps its capped disc.
    void showRecordBorder(QRect physRegion, QScreen *screen, int countdown = 0,
                          bool countdownOnly = false,
                          const QSize &countdownRef = QSize(), bool badgeOnly = false);
    // Update the live frame's countdown number (in-process window via property,
    // XWayland helper via its stdin). 0 clears it as recording begins.
    void setRecordBorderCountdown(int n);
    void hideRecordBorder();
    void withDelay(std::function<void()> fn);
    // "Quick copy" grace window: when auto-copy-to-clipboard is off, the last
    // capture is held for a couple of seconds and Ctrl+C (grabbed globally via
    // KGlobalAccel for exactly that window) copies it, then the grab is released.
    // Encode off the GUI thread (a 4K PNG encode is 100+ ms): settings are
    // snapshotted here, the encode runs on a worker, and `done(data, mime)` is
    // delivered back on the GUI thread (dropped if AppContext died meanwhile).
    void encodeImageAsync(const QImage &img,
                          std::function<void(const QByteArray &, const QString &)> done,
                          const QString &formatOverride = {});
    // The over-size rule, applied to a file that was just written. Returns the
    // path the caller should go on using: the converted one when the re-encode
    // really came out smaller, the original one in every other case (rule off,
    // under the limit, already that format, no ffmpeg, or a "smaller" format
    // that turned out bigger). Never leaves both files behind.
    QString autoConvertIfLarge(const QString &path, const QImage &img);
    // Continuation of openPreview after the worker-thread PNG save.
    void finishOpenPreview(bool saved, const QString &tmp, const QSize &imgSize,
                           const QString &sourcePath);
    void afterUploadActions(const QString &url);
    // "Move the file to the trash" after an automatic upload: trashes `path`,
    // detaches it from history entry `historyId` (the link stays) and from the
    // card. Does nothing when the setting is off or an after-capture program
    // was handed the same file.
    // Returns where the file went in the trash, empty when it stayed.
    QString trashAfterUpload(const QString &path, quint64 historyId, CaptureNotification *card);
    // Everything that has to be kept off the screen while a capture or a
    // recording is running, and put back afterwards: the desktop's other
    // notifications (inhibitor) and our own main window. Paired - every capture
    // and recording path already called the two exactly once each, which is why
    // the window restore lives in end...() rather than at fourteen call sites.
    // The window does NOT go down here: see hideOwnWindowForCapture().
    void beginCaptureIsolation();
    void endCaptureIsolation();
    // Ends the share a running scrolling capture holds (startScrollCapture())
    // and puts the window back. No-op when the session holds none.
    void endScrollIsolation();
    // A full-screen transparent overlay (scroll frame, record frame) is about
    // to map: remember whether Better Blur will blur the screen under it
    // (KWinForceBlur). The toast lives in the main window, which is down for
    // the capture, so it is shown by warnForceBlur() once the result is in.
    void noteForceBlur();
    void warnForceBlur();
    // Take our own main window off screen so it cannot land in the shot. False =
    // nothing was hidden (setting off, window already down, no window yet), so
    // the caller need not wait for the compositor. Idempotent per capture.
    bool hideOwnWindowForCapture();
    // Put back exactly the window hideOwnWindowForCapture() took away, and only
    // if it took one away - a capture triggered by a hotkey while Unisic sat in
    // the tray must not pop the window open as its parting gift.
    void restoreOwnWindowAfterCapture();
    // withDelay(), plus the self-hide, in that order: the countdown toast for a
    // delay of a second or more renders INSIDE our own window, so the window can
    // only go away once the delay has run out. Every real capture uses this;
    // withDelay() alone is for the dev/smoke timing checks, which hide nothing.
    void withCaptureDelay(std::function<void()> fn);
    // The QML root window, or nullptr before the engine has produced one.
    QQuickWindow *mainWindow() const;
    // Hides the main window the way a capture does and puts it back, so the one
    // thing that must never regress - the window coming BACK - is proven rather
    // than assumed. Async (the restore is a later event-loop turn); `done` gets
    // PASS / FAIL(...) / SKIP(...). Shared by the smoke test and the Dev pane.
    void hideOnCaptureCheck(std::function<void(const QString &)> done);
    // Runs a deliberately hanging action against a short ceiling, so the guard
    // that stops a stuck helper program is proven to fire and to report in
    // words rather than assumed. Async; `done` gets PASS / FAIL(...) / SKIP(...).
    void externalActionTimeoutCheck(std::function<void(const QString &)> done);
    void captureRegionWithTool(int initialTool);
    void runExternalAction(const QImage &image, const QString &savedPath);
    void refreshWatermarkImage();
    void showTrimWindow(const QString &path, qreal duration, qreal frameDuration = 0,
                        QSize videoSize = {});
    // One ffmpeg step of a trim. `done(ok, diagnostic)` runs on the GUI thread;
    // the GIF cut chains two of these (palettegen, then paletteuse).
    void runTrimStep(const QStringList &args,
                     std::function<void(bool, const QString &)> done,
                     qint64 progressMs = 0, qreal from = 0, qreal to = 1,
                     const void *progressJob = nullptr);
    void trimGif(const QString &path, const QString &output, const QList<QPointF> &segments,
                 const QString &videoTail, qint64 lengthMs);
    // Dev harness: cut a generated clip both ways through the real trim path and
    // report whether the files came out where the selection said they would,
    // plus whether the timeline's filmstrip and keyframe table built. Async -
    // `done` gets one summary line. Shared by the smoke test and its button.
    void trimCutCheck(std::function<void(const QString &)> done);
    // Excise a known pause span from a generated clip and confirm the output
    // duration drops by that span (the recorder's real filtergraph).
    void pauseExciseCheck(std::function<void(const QString &)> done);
    // Multi-track audio, end to end: fixture with two named tracks ->
    // pause excise -> final MP4 conversion, asserting both survive with
    // their names.
    void audioTracksCheck(std::function<void(const QString &)> done);
    // Trimmer per-track audio edit: fixture with two tracks -> trim-style
    // ffmpeg run with one track dropped and one attenuated, asserting the
    // output keeps exactly the surviving track.
    void trimAudioCheck(std::function<void(const QString &)> done);
    // Live audio, end to end: the system output and the microphone are each
    // opened the way a recording opens them and read by ffmpeg for one second,
    // asserting a one-second file that took real time to fill.
    void audioCaptureCheck(std::function<void(const QString &)> done);
    struct CaptureTask {
        bool active = false;
        bool save = false;
        bool copy = false;
        bool edit = false;
        bool upload = false;
    };
    static CaptureTask taskFromId(const QString &id);
    void clearCliCapture(const QString &error = {});
    GifRecorder::Output videoOutput() const;
    // Coalesced, debounced malloc_trim(0): after a capture/record/upload cycle
    // frees large QImage/encode buffers, hand the pages back to the OS instead of
    // letting glibc's arena hold them for the app's whole tray lifetime.
    void scheduleMemoryTrim();

    QQmlEngine *m_engine = nullptr;
    // Resolved UI language ("en", "pl", ...), handed to the engine as
    // Qt.uiLanguage so QML formats dates in it, not in the system locale.
    QString m_uiLanguage;
    Settings *m_settings;
    CaptureManager *m_capture;
    OverlayController *m_overlay;
    UploadManager *m_uploads;
    HistoryStore *m_history;
    UpdateChecker *m_updater = nullptr;
    BackgroundRemover *m_bgRemover = nullptr;
    GlobalHotkeys *m_hotkeys;
    PortalGlobalShortcuts *m_portalHotkeys = nullptr;
    X11Hotkeys *m_x11hotkeys = nullptr;
    QString m_hotkeyBackend; // "kglobalaccel" | "portal" | "x11" | "win32" | ""
    QVariantMap m_hotkeyConflicts; // see hotkeyConflicts; at most one entry per action of our component
    GifRecorder *m_recorder;
    // The instant-replay ring has its own recorder, so a recording can run
    // beside it (the ring paints the record frame in: GifRecorder::setOwnFrame).
    // Cost while both run: a second grab and a second ffmpeg encode.
    GifRecorder *m_replay;
    GifRecorder *m_countdownTarget = nullptr; // whose armed() the countdown commits
    ScrollCaptureController *m_scrollCapture = nullptr;
    OcrEngine *m_ocr = nullptr;
    bool m_ocrEnginesChecked = false;
    bool m_windowsOcrUsable = true;
    QTranslator *m_appTranslator = nullptr; // bundled unisic_<lang>.qm
    QTranslator *m_qtTranslator = nullptr;  // Qt's own strings for the locale
    QSystemTrayIcon *m_tray = nullptr;
    // When the last "click to open" tray notice was posted; Qt's DBus tray
    // reports messageClicked for any notification action (QTBUG-112170).
    qint64 m_trayMessageMs = 0;
    QDBusServiceWatcher *m_trayWatcher = nullptr; // at most one, reused across retries
    QFileSystemWatcher *m_trayIconsWatcher = nullptr; // watches trayIconsDir() for drops
    FolderWatch *m_folderWatch = nullptr; // Settings > Upload > watched folder
    // Its uploads still running, canceled when the setting changes; pruned on
    // each insert, so bounded by the uploads in flight.
    QList<quint64> m_watchJobs;
    void noteWatchJob(quint64 job);
    // Bumped whenever the watched folder changes or turns off: work handed
    // over by an earlier watch carries the old value and sends nothing.
    quint64 m_watchEpoch = 0;
    // The launcher-art lookup for "Recently played" (one at a time, off the
    // GUI thread); a game seen meanwhile asks for another round.
    QObject *m_coverLookup = nullptr;
    class GameArt *m_gameArt = nullptr; // SteamGridDB, built on first use
    bool m_coverAgain = false;
    QTimer *m_trimTimer = nullptr;
    QTimer *m_updateRestartTimer = nullptr; // retries the idle auto-restart
    // Newest screenshot, encoded off-thread (megabytes, not a pinned 4K
    // QImage) - the "Copy last capture" hotkey decodes and copies it.
    QByteArray m_lastCaptureData;
    DesktopNotifier *m_notifier = nullptr; // native desktop-notification sender
    NotificationInhibitor *m_dnd = nullptr;
    ExternalActionRunner *m_actionRunner = nullptr;
    QStringList m_actionPaths; // saved files a running external action was given
    QStringList m_trimOutputs; // output names of clip exports still running
    LayerShellNotifier *m_layerNotifier = nullptr; // set when layer-shell is usable, and on Windows
    ClipOsd *m_clipOsd = nullptr;                  // built on the first clip event
    bool m_layerShellAvailable = false;            // compositor exposes zwlr_layer_shell_v1
    QPointer<QQuickWindow> m_recordBorderWindow; // live region-recording frame
    QPointer<PreviewController> m_lastPreview;   // newest preview, for previewHopCheck
    // Set only between hideOwnWindowForCapture() and restoreOwnWindowAfterCapture():
    // "this window was visible, we took it down, put it back". QPointer because
    // quitting from the tray mid-capture deletes it underneath us.
    QPointer<QQuickWindow> m_hiddenForCapture;
    // Another window (ours: editor, preview, trim; or another application's)
    // had focus when this capture was triggered. Set by beginCaptureIsolation();
    // hideOwnWindowForCapture() then leaves the main window alone.
    bool m_otherWindowFocused = false;
    // True while a tray menu action runs, which is synchronous up to
    // beginCaptureIsolation(): the menu took the focus, the user did not leave.
    bool m_trayTrigger = false;
    // A scrolling capture is running and holds one share of the capture
    // isolation. While it does, endCaptureIsolation() leaves the window down:
    // the selection and the shot before it end their own shares as the
    // session starts, and the window must stay out of the region (and out of
    // every slice) until endScrollIsolation().
    bool m_scrollHoldsWindow = false;
    // Same for a running recording: a screenshot ending mid-recording must not
    // show the window the recording started without. Cleared by converting/failed.
    bool m_recordHoldsWindow = false;
    QString m_forceBlurWarning;     // noteForceBlur() -> warnForceBlur()
    bool m_forceBlurWarned = false; // once per session is enough
    bool m_forceBlurChecked = false; // noteForceBlur() asks KWin once per session
    // The card currently shown as a settings preview. QPointer: the notifier (or
    // the helper's process exit) owns and destroys it whenever it closes itself.
    QPointer<CaptureNotification> m_previewNotif;
    // At most one stylized capture card is visible. The next capture dismisses
    // this object through its current host (layer-shell window or GNOME helper).
    QPointer<CaptureNotification> m_activePopupNotif;
    QProcess *m_recordBorderHelper = nullptr;    // XWayland helper frame (GNOME path)
    QList<QProcess *> m_notifHelpers; // current + asynchronously retiring GNOME cards
    QRect m_pendingRecordRegion;   // physical px; set on a region record, else empty
    QPointer<QScreen> m_pendingRecordScreen;
    QMenu *m_trayMenu = nullptr; // setContextMenu does not take ownership
    QString m_toast;
    QString m_heldProblem; // important toast not yet shown as a notification (no tray yet, or recording)
    void flushHeldProblem();
    bool m_screenCastPortalPresent = true; // optimistic until the async probe answers
    bool m_vaapiAvailable = false;
    bool m_nvencAvailable = false;
    int m_editorWindows = 0;
    bool m_converting = false;
    bool m_shortcutRecording = false;
    // Delivers Print Screen to a listening recorder on Windows (see its header).
    PrintKeyRelay m_printKeyRelay;
    bool m_captureInFlight = false; // re-entry guard for portal captures
    int m_nextCaptureDelayMs = -1;  // CLI-only one-shot override; -1 = settings
    CaptureTask m_nextCaptureTask;
    QString m_nextCaptureDestination; // one-shot per-hotkey upload override
    QString m_nextCaptureOutputPath;
    QString m_nextCaptureOutputFormat;
    bool m_nextCaptureToStdout = false;
    // Decoded once when the setting changes, never in the per-capture fan-out.
    // Capped in refreshWatermarkImage() so a logo cannot pin an enormous source.
    QImage m_watermarkImage;
    // Bumped by every watermark setting; the only thing it does is change the
    // preview's URL so QML re-requests it instead of reusing its cached pixmap.
    int m_watermarkPreviewRev = 0;
    int m_replayWatermarkPreviewRev = 0;
    // Monotonic copy-request id: the deferred wl-copy mirror only fires when
    // its request is still the newest (GUI-thread only, no atomics).
    quint64 m_clipboardSeq = 0;
    // Developer smoke-test runner state (sequential async steps).
    void smokeNext();
    void smokeLog(const QString &line);
    QString m_smokeLog;
    bool m_smokeRunning = false;
    QVector<std::function<void()>> m_smokeSteps;
    int m_smokeIdx = 0;
    // F8 writes the clipboard several times over (copy last capture, the
    // Klipper history hint, the canvas paste check), so the run snapshots what
    // was on it first and the cleanup step puts it back: a dev harness may
    // verify the clipboard, it may not eat what the user had on it. The copy is
    // owned here until QClipboard/KSystemClipboard takes ownership again; an
    // empty snapshot means the clipboard was empty and is cleared instead.
    // What a restore CANNOT undo is Plasma's clipboard history, which keeps
    // every entry the run copied - the smoke log says so.
    std::unique_ptr<QMimeData> m_smokeClipboard;
    QString m_smokeClipboardNote; // why there is no snapshot, for the log
    void snapshotClipboardForSmoke();
    QString restoreClipboardAfterSmoke();
};
