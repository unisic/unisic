#include "OverlayController.h"
#include "AppContext.h"
#include "capture/CaptureManager.h"
#include "capture/KWinWindowGeometry.h"
#include "editor/AnnotationCanvas.h"
#include <QGuiApplication>
#include <QScreen>
#include <QQmlEngine>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQuickWindow>
#include <QQuickItem>
#include <QPointer>
#include <QDebug>
#include <memory>
#include <LayerShellQt/window.h>
#include <QMargins>

OverlayController::OverlayController(AppContext *app, QObject *parent)
    : QObject(parent), m_app(app)
{
    // m_screens caches raw QScreen* across the async freeze round-trip;
    // a monitor unplug would leave dangling pointers, so just cancel.
    connect(qGuiApp, &QGuiApplication::screenRemoved, this, [this] {
        if (active())
            cancel();
    });
}

QString OverlayController::purposeName(Purpose p)
{
    switch (p) {
    case Purpose::Measure: return QStringLiteral("measure");
    case Purpose::Ocr:     return QStringLiteral("ocr");
    case Purpose::Gif:     return QStringLiteral("gif");
    case Purpose::Video:   return QStringLiteral("video");
    case Purpose::Scroll:  return QStringLiteral("scroll");
    case Purpose::Shot:    break;
    }
    return QStringLiteral("shot");
}

void OverlayController::pickAnnotatedImage(ImageCallback cb, Purpose purpose, int initialTool)
{
    if (active()) return;
    m_imageCb = std::move(cb);
    m_regionCb = nullptr;
    m_initialTool = initialTool;
    begin(true, purpose);
}

void OverlayController::pickRegion(RegionCallback cb, Purpose purpose)
{
    if (active()) return;
    m_regionCb = std::move(cb);
    m_imageCb = nullptr;
    m_initialTool = AnnotationCanvas::None;
    begin(false, purpose);
}

void OverlayController::begin(bool annotationTools, Purpose purpose)
{
    m_starting = true;
    m_annotationTools = annotationTools;
    m_purpose = purpose;
    m_copyRequested = false; // never inherit a Ctrl+C from a previous session
    m_readTextRequested = false;
    m_screens = QGuiApplication::screens().toVector();
    m_frozen.clear();
    m_frozen.resize(m_screens.size());

    // Stale-callback guard: a cancel()+retrigger must not let the previous
    // freeze capture overwrite state and spawn a second set of windows.
    const int gen = ++m_generation;

    // Ask NOW, in parallel with the freeze: the overlay takes the focus as
    // soon as it maps, so a query fired any later would report the overlay
    // itself. The answer usually lands after the windows are up, which is why
    // the QML side binds a property instead of reading a value once.
    if (!m_activeWindowLogical.isNull()) {
        m_activeWindowLogical = QRect();
        emit activeWindowKnownChanged();
    }
    if (KWinWindowGeometry::isAvailable()) {
        auto *geom = new KWinWindowGeometry(this);
        geom->queryActiveWindow([this, geom, gen](const QRect &rect, const QString &err) {
            geom->deleteLater();
            if (gen != m_generation || !err.isEmpty() || rect.isEmpty())
                return;
            m_activeWindowLogical = rect;
            emit activeWindowKnownChanged();
        });
    }

    m_app->captureManager()->captureAllScreens(m_screens,
        [this, gen](const QVector<QImage> &imgs, const QString &err) {
            if (gen != m_generation)
                return;
            if (!err.isEmpty()) {
                qWarning() << "Freeze capture failed:" << err;
                if (err != QLatin1String("cancelled"))
                    m_app->showToast(m_app->captureErrorGuidance(err), true);
                cancel();
                return;
            }
            m_frozen = imgs;
            createWindows();
        });
}

void OverlayController::createWindows()
{
    for (int i = 0; i < m_frozen.size(); ++i) {
        if (m_frozen[i].isNull()) {
            const QString name = (i < m_screens.size() && m_screens[i])
                                     ? m_screens[i]->name()
                                     : QString::number(i);
            qWarning() << "Freeze capture returned a null image for screen" << name;
            m_app->showToast(tr("Screen capture failed for screen %1").arg(name), true);
            cancel();
            return;
        }
    }

    QQmlEngine *engine = m_app->qmlEngine();
    QQmlComponent component(engine, QUrl(QStringLiteral("qrc:/qt/qml/Unisic/qml/OverlayWindow.qml")));
    if (component.isError()) {
        m_app->reportBrokenWindow(component);
        cancel();
        return;
    }

    // The deferred activation below is a Wayland fix (xdg_activation on a
    // bufferless surface). xcb and Windows keep showFullScreen() and the
    // immediate requestActivate(): a delayed one can lose the foreground
    // right a hotkey grants there.
    const bool wayland = QGuiApplication::platformName().startsWith(QLatin1String("wayland"));
    for (int i = 0; i < m_screens.size(); ++i) {
        QScreen *screen = m_screens[i];
        // Parented to the window below — a context parented to this
        // app-lifetime controller would leak one per screen per invocation.
        auto *ctx = new QQmlContext(engine->rootContext(), this);
        ctx->setContextProperty(QStringLiteral("overlayController"), this);
        ctx->setContextProperty(QStringLiteral("annotationToolsEnabled"), m_annotationTools);
        ctx->setContextProperty(QStringLiteral("overlayPurpose"), purposeName(m_purpose));

        QObject *obj = component.create(ctx);
        auto *win = qobject_cast<QQuickWindow *>(obj);
        if (!win) {
            delete obj;
            delete ctx;
            continue;
        }
        ctx->setParent(win);
        win->setScreen(screen);
        win->setGeometry(screen->geometry());

        if (auto *canvas = win->findChild<AnnotationCanvas *>(QStringLiteral("overlayCanvas"))) {
            QImage img = m_frozen[i];
            canvas->setImage(img);
            if (m_initialTool != AnnotationCanvas::None) {
                // Dedicated full-screen tool modes start with the complete
                // frozen output selected, so the first drag measures/draws
                // immediately and Enter can export without a crop gesture.
                canvas->selectAll();
                canvas->setTool(m_initialTool);
            } else if (m_annotationTools && m_app->settings()->rememberRegion()) {
                // Remember-region preference: open with the last confirmed
                // region already selected on its screen — adjust or just
                // confirm. Stored as "<screen>|<x>,<y>,<w>,<h>" in LOGICAL px
                // of that screen (same format recaptureLastRegion parses);
                // the frozen image can be scaled, so rescale into image px.
                const QString stored = m_app->settings()->lastCaptureRegion();
                const int bar = stored.indexOf(QLatin1Char('|'));
                if (bar > 0 && stored.left(bar) == screen->name()) {
                    const QStringList parts = stored.mid(bar + 1).split(QLatin1Char(','));
                    bool ok = parts.size() == 4;
                    int v[4] = {};
                    for (int k = 0; k < 4 && ok; ++k)
                        v[k] = parts[k].toInt(&ok);
                    if (ok && v[2] > 2 && v[3] > 2 && screen->geometry().width() > 0) {
                        const double s = double(img.width()) / screen->geometry().width();
                        canvas->setSelectionRect(QRectF(v[0] * s, v[1] * s,
                                                        v[2] * s, v[3] * s));
                    }
                }
            }
        }

        // The first overlay takes the focus once it is mapped (first frame
        // swapped), never before - see the fullscreen branch below for why.
        // Connected BEFORE showing: the threaded render loop can swap that
        // frame before control returns here, and a missed signal would leave
        // no overlay focused (Escape/Enter dead until the pointer moves).
        // A layer surface takes the keyboard by itself (exclusive
        // interactivity), so the wait costs it nothing either.
        if (wayland && m_windows.isEmpty()) {
            connect(win, &QQuickWindow::frameSwapped, win,
                    [win] { win->requestActivate(); }, Qt::SingleShotConnection);
        }

        bool shown = false;
        // A fullscreen toplevel can't sit above a fullscreen application on
        // Wayland, so region/window selection over a fullscreen game/video
        // failed. A layer-shell OVERLAY surface can - with exclusive keyboard so
        // Escape/Enter and the text tool still receive input. Runtime, not build:
        // GNOME/mutter and X11 offer no layer-shell at all.
        if (m_app->layerShellAvailable()) {
            win->resize(screen->geometry().size());
            if (auto *ls = LayerShellQt::Window::get(win)) {
                using LW = LayerShellQt::Window;
                ls->setLayer(LW::LayerOverlay);
                ls->setScope(QStringLiteral("unisic-overlay"));
                ls->setExclusiveZone(-1);
                ls->setKeyboardInteractivity(LW::KeyboardInteractivityExclusive);
                ls->setAnchors(LW::Anchors(LW::AnchorTop | LW::AnchorBottom
                                           | LW::AnchorLeft | LW::AnchorRight));
                ls->setMargins(QMargins(0, 0, 0, 0));
            }
            win->show();
            shown = true;
        }
        if (!shown && !wayland) {
            win->showFullScreen();
        } else if (!shown) {
            // Not showFullScreen(): QWindow::showFullScreen() also calls
            // requestActivate(), and on Wayland that sends an xdg_activation
            // request for a surface that has no buffer yet. cosmic-comp files
            // an activation on an unmapped surface as a pending activation
            // carrying the ACTIVE output's workspace, and map_window() then
            // places the window there and ignores the output named in
            // set_fullscreen - so from the second overlay of a session on (the
            // first key press is what gives Qt a serial to ask a token with)
            // every overlay landed on the monitor with focus, stacked, and the
            // other monitors had none. Whether the token beats the first frame
            // is a race (Qt 6.8 loses it, 6.11 mostly wins), so no activation
            // may be requested before the window has drawn. setVisible(true)
            // keeps the fullscreen state set here; show() would reset it.
            // QtWayland's xdg-shell plugin ALSO asks for a token on every show
            // (requestActivateOnShow) right after the initial, bufferless
            // commit; _q_showWithoutActivating is the property it checks to
            // skip that (present in the 6.8 the AppImage bundles and in 6.11).
            win->setProperty("_q_showWithoutActivating", true);
            win->setWindowStates(Qt::WindowFullScreen);
            win->setVisible(true);
        }
        m_windows.append(win);
        m_windowScreens.append(screen);
    }
    if (!m_windows.isEmpty()) {
        m_starting = false;
        if (!wayland)
            m_windows.first()->requestActivate();
        // Each canvas took its own copy — don't pin a second full-resolution
        // image per monitor for the overlay's whole lifetime.
        m_frozen.clear();
    } else {
        cancel();
    }
}

QRectF OverlayController::selectionForScreen(const QRect &globalLogical, const QScreen *screen,
                                             const QSize &imageSize)
{
    if (!screen || globalLogical.isEmpty() || imageSize.isEmpty())
        return {};
    const QRect g = screen->geometry();
    if (g.width() <= 0 || g.height() <= 0)
        return {};
    // Clip first, THEN drop the screen origin: a window half off this monitor
    // would otherwise map to negative coordinates in the frozen image.
    const QRect local = globalLogical.intersected(g).translated(-g.topLeft());
    if (local.width() <= 2 || local.height() <= 2)
        return {};
    // The frozen image can be scaled against the logical geometry (portal
    // path), so the factor comes from the image, never from the DPR.
    const double sx = double(imageSize.width()) / g.width();
    const double sy = double(imageSize.height()) / g.height();
    return QRectF(local.x() * sx, local.y() * sy, local.width() * sx, local.height() * sy);
}

void OverlayController::selectActiveWindow()
{
    if (m_activeWindowLogical.isEmpty())
        return;
    // A window straddling two monitors gets selected on the one holding most
    // of it, and that overlay is activated: Enter must confirm the screen the
    // rectangle is actually on, not the one the pointer happened to be over.
    int best = -1;
    qint64 bestArea = 0;
    for (int i = 0; i < m_windows.size(); ++i) {
        QScreen *screen = m_windowScreens.value(i);
        if (!screen)
            continue;
        const QRect part = m_activeWindowLogical.intersected(screen->geometry());
        const qint64 area = qint64(part.width()) * part.height();
        if (area > bestArea) {
            bestArea = area;
            best = i;
        }
    }
    if (best < 0)
        return;
    auto *canvas = m_windows[best]->findChild<AnnotationCanvas *>(QStringLiteral("overlayCanvas"));
    if (!canvas)
        return;
    const QRectF sel = selectionForScreen(m_activeWindowLogical, m_windowScreens[best],
                                          canvas->image().size());
    if (sel.isEmpty())
        return;
    canvas->setSelectionRect(sel);
    m_windows[best]->requestActivate();
}

// Spectacle CaptureWindow parity: Ctrl+C on the overlay accepts the selection
// and forces a clipboard copy (even when auto-copy is off). The flag is
// consumed by the capture callback via takeCopyRequested().
void OverlayController::confirmAndCopy(QQuickWindow *win)
{
    // Same no-selection guard as confirmFromWindow — a bare Ctrl+C must not
    // leave the flag armed for an unrelated Enter-confirm later in the session.
    auto *canvas = win ? win->findChild<AnnotationCanvas *>(QStringLiteral("overlayCanvas")) : nullptr;
    if (!canvas || !canvas->hasSelection())
        return;
    m_copyRequested = true;
    confirmFromWindow(win);
}

void OverlayController::confirmAndReadText(QQuickWindow *win)
{
    auto *canvas = win ? win->findChild<AnnotationCanvas *>(QStringLiteral("overlayCanvas")) : nullptr;
    if (!canvas || !canvas->hasSelection())
        return;
    m_readTextRequested = true;
    confirmFromWindow(win);
}

// The selection is in frozen-IMAGE pixels; the region callback contract is
// PHYSICAL pixels (screen geometry * DPR). On the KWin path the frozen image
// is already native res so the two match and this is a no-op, but the portal
// workspace-crop fallback can hand back a logical / uniformly-scaled image -
// rescale so the recorder crops the right area instead of a mis-scaled quadrant.
static QRect physicalSelection(const AnnotationCanvas *canvas, const QScreen *screen)
{
    const QRectF sel = canvas->selectionRect();
    const QSize imgSize = canvas->image().size();
    const QSize physSize = screen
        ? QSize(qRound(screen->geometry().width() * screen->devicePixelRatio()),
                qRound(screen->geometry().height() * screen->devicePixelRatio()))
        : QSize();
    if (screen && !imgSize.isEmpty() && physSize != imgSize) {
        const double sx = double(physSize.width()) / imgSize.width();
        const double sy = double(physSize.height()) / imgSize.height();
        return QRectF(sel.x() * sx, sel.y() * sy,
                      sel.width() * sx, sel.height() * sy).toAlignedRect();
    }
    return sel.toAlignedRect();
}

void OverlayController::startScrollCapture(QQuickWindow *win)
{
    auto *canvas = win ? win->findChild<AnnotationCanvas *>(QStringLiteral("overlayCanvas")) : nullptr;
    if (!canvas || !canvas->hasSelection())
        return;

    const int idx = m_windows.indexOf(win);
    QScreen *screen = (idx >= 0 && idx < m_windowScreens.size()) ? m_windowScreens[idx] : nullptr;
    const QRect phys = physicalSelection(canvas, screen);
    const qreal scale = win->devicePixelRatio();

    auto regionCb = std::move(m_regionCb);
    auto imageCb = std::move(m_imageCb);
    m_regionCb = nullptr;
    m_imageCb = nullptr;
    closeAll();
    // When nobody asked for a region (a screenshot overlay switching to
    // scrolling), the scroll starts here, and BEFORE the shot's callback is
    // released: the session then already holds the capture isolation when
    // that callback ends its own share, so the main window does not come back
    // over the region being scrolled (#121). A scroll pick's callback starts
    // the session itself.
    if (!regionCb)
        m_app->startScrollCapture(phys, screen, scale);
    handOffScrollPick(regionCb, imageCb, phys, screen, scale);
}

bool OverlayController::handOffScrollPick(const RegionCallback &regionCb,
                                          const ImageCallback &imageCb,
                                          const QRect &phys, QScreen *screen, qreal scale)
{
    // Every overlay session owes its caller exactly one callback: that is
    // what clears AppContext's capture-in-flight guard and ends capture
    // isolation. Skipping it left the guard armed and blocked every later
    // capture and recording for the rest of the session.
    if (regionCb) {
        regionCb(phys, screen, scale);   // a scroll pick: the caller starts it
        return false;
    }
    if (imageCb)
        imageCb(QImage());        // a screenshot overlay switched to scrolling: release that shot
    return true;
}

void OverlayController::confirmFromWindow(QQuickWindow *win)
{
    auto *canvas = win ? win->findChild<AnnotationCanvas *>(QStringLiteral("overlayCanvas")) : nullptr;
    if (!canvas || !canvas->hasSelection())
        return;

    const int idx = m_windows.indexOf(win);
    QScreen *screen = (idx >= 0 && idx < m_windowScreens.size()) ? m_windowScreens[idx] : nullptr;

    if (m_imageCb) {
        const QImage result = canvas->renderedSelection();
        // Remember for re-capture: frozen-image px -> LOGICAL screen px (the
        // portal freeze can be uniformly scaled; per-screen factor).
        const QRectF sel = canvas->selectionRect();
        const QSize imgSize = canvas->image().size();
        const double ls = (screen && !imgSize.isEmpty())
            ? double(screen->geometry().width()) / imgSize.width() : 1.0;
        m_lastRegionLogical = QRectF(sel.x() * ls, sel.y() * ls,
                                     sel.width() * ls, sel.height() * ls).toAlignedRect();
        m_lastRegionScreen = screen ? screen->name() : QString();
        auto cb = std::move(m_imageCb);
        closeAll();
        cb(result);
    } else if (m_regionCb) {
        const QRect phys = physicalSelection(canvas, screen);
        auto cb = std::move(m_regionCb);
        const qreal scale = win->devicePixelRatio();
        closeAll();
        cb(phys, screen, scale);
    }
}

void OverlayController::cancel()
{
    ++m_generation;
    // Notify the pending callback of cancellation (empty result) BEFORE dropping
    // it. The caller (AppContext) clears its capture-in-flight guard, ends
    // Do-Not-Disturb and answers any CLI request from inside that callback.
    // Dropping the callback WITHOUT calling it — the old behaviour — leaked
    // m_captureInFlight = true after every Esc / Cancel / failed freeze, which
    // then blocked every subsequent capture ("Another capture is already
    // active"). The region consumers already treat an empty QRect as "no-op".
    auto imageCb = std::move(m_imageCb);
    auto regionCb = std::move(m_regionCb);
    m_imageCb = nullptr;
    m_regionCb = nullptr;
    closeAll();
    if (imageCb)
        imageCb(QImage());
    else if (regionCb)
        regionCb(QRect(), nullptr, 0);
}

void OverlayController::closeAll()
{
    // The QML text editor's onVisibleChanged never fires on window teardown, so the
    // flag would latch true forever (killing hover-based requestActivate) if the
    // session ends with the in-place text box still open. Clear it here — closeAll()
    // is the single choke point for every session teardown.
    setTextEditing(false);
    m_starting = false;
    const auto windows = m_windows;
    m_windows.clear();
    m_windowScreens.clear();
    for (QQuickWindow *w : windows) {
        w->close();
        w->deleteLater();
    }
    m_frozen.clear();
}
