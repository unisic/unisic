#pragma once
#include <QObject>
#include <QRect>
#include <QPointer>
#include <QTimer>
#include <QSize>
#include "ScrollStitcher.h"

class QProcess;
class QQmlEngine;
class QQuickWindow;
class QScreen;
class AppContext;
class IScreenGrabber;
class ScreenCastSession;
class KWinScreencasting;
class KWinScreencastStream;

class ScrollCaptureController : public QObject
{
    Q_OBJECT
    Q_PROPERTY(int regionX READ regionX NOTIFY regionChanged)
    Q_PROPERTY(int regionY READ regionY NOTIFY regionChanged)
    Q_PROPERTY(int regionW READ regionW NOTIFY regionChanged)
    Q_PROPERTY(int regionH READ regionH NOTIFY regionChanged)
    Q_PROPERTY(int stitchedWidth READ stitchedWidth NOTIFY stitchedSizeChanged)
    Q_PROPERTY(int stitchedHeight READ stitchedHeight NOTIFY stitchedSizeChanged)
    Q_PROPERTY(int frameCount READ frameCount NOTIFY frameCountChanged)
    Q_PROPERTY(int previewRevision READ previewRevision NOTIFY previewRevisionChanged)
    Q_PROPERTY(bool active READ active NOTIFY activeChanged)
    Q_PROPERTY(bool lostTrack READ lostTrack NOTIFY statusChanged)
    Q_PROPERTY(bool full READ full NOTIFY statusChanged)
    Q_PROPERTY(int coveredRows READ coveredRows NOTIFY regionChanged)
    Q_PROPERTY(bool controlsShown READ controlsShown NOTIFY controlsShownChanged)

public:
    explicit ScrollCaptureController(AppContext *app, QQmlEngine *engine, QObject *parent = nullptr);
    ~ScrollCaptureController() override;

    int regionX() const { return m_regionX; }
    int regionY() const { return m_regionY; }
    int regionW() const { return m_regionW; }
    int regionH() const { return m_regionH; }
    // Bottom rows of the region under the controls (no room outside it).
    int coveredRows() const { return m_coveredRows; }

    int stitchedWidth() const { return m_stitcher.stitchedWidth(); }
    int stitchedHeight() const { return m_stitcher.stitchedHeight(); }
    int frameCount() const { return m_stitcher.frameCount(); }
    int previewRevision() const { return m_previewRevision; }
    bool active() const { return m_active; }
    bool lostTrack() const { return m_lostTrack; }
    bool full() const { return m_full; }
    bool controlsShown() const { return m_controlsShown; }

    // Logical px the floating badge needs above or below the region.
    static constexpr int kBadgeRoom = 58;

    QImage previewThumbnail(int maxW, int maxH) const;

    void start(const QRect &cropPhysical, QScreen *screen, qreal streamScale = 0);
    void stop();

    Q_INVOKABLE void finish();
    Q_INVOKABLE void cancel();
    Q_INVOKABLE void setInputRect(int x, int y, int w, int h);
    Q_INVOKABLE void setInputRects(int x1, int y1, int w1, int h1,
                                  int x2, int y2, int w2, int h2);

signals:
    void regionChanged();
    void stitchedSizeChanged();
    void frameCountChanged();
    void previewRevisionChanged();
    void activeChanged();
    void statusChanged();
    void controlsShownChanged();
    void finished(const QImage &image);
    void cancelled();   // ended without an image: cancel(), or finish() with no frames

private slots:
    void sampleTick();

private:
    void openGrabber();
    void openPortalSession();
    void openX11Session();
    void wireGrabber(IScreenGrabber *grabber);
    void failStart();
    void createOverlayWindow();
    void startHelper();
    void pushHelperState();
    void closeOverlayWindow();
    void setStatus(bool lostTrack, bool full);
    void setControlsShown(bool shown);
    void finishTick(const QImage &screen, const QRect &sel, int cut);
    void completeFinish(bool coveredRowsAdded);

    AppContext *m_app;
    QQmlEngine *m_engine;
    QPointer<QScreen> m_screen;
    qreal m_streamScale = 0; // the overlay's real output scale, 0 = unknown
    QRect m_cropPhysical;
    int m_regionX = 0;
    int m_regionY = 0;
    int m_regionW = 0;
    int m_regionH = 0;
    int m_coveredRows = 0;

    bool m_active = false;
    bool m_lostTrack = false;
    bool m_full = false;
    int m_unmatchedRun = 0;
    bool m_isRegionStream = false;
    quint64 m_lastSampledSeq = 0;
    int m_previewRevision = 0;
    QSize m_streamSize;
    bool m_controlsShown = false;
    int m_waitTicks = 0;
    int m_startTick = 0;    // m_waitTicks at the latest start frame
    QImage m_startRows;     // covered rows of the frame the image started from
    bool m_finishing = false;
    QImage m_finishRows;    // the covered rows of the last finishing sample

    ScrollStitcher m_stitcher;
    QTimer m_sampleTimer;

    IScreenGrabber *m_grabber = nullptr;
    ScreenCastSession *m_session = nullptr;
    KWinScreencasting *m_kwinCast = nullptr;
    KWinScreencastStream *m_kwinStream = nullptr;

    QPointer<QQuickWindow> m_window;
    // GNOME and X11: the frame and controls drawn by the XWayland helper.
    QPointer<QProcess> m_helper;
    QByteArray m_helperSent; // last state written, so a frame only writes on change
};
