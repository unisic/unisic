#pragma once
#include <QObject>
#include <QPointer>
#include <QSize>
#include <QVariantList>
#include <qqmlregistration.h>

class QProcess;

// Per-window backend for the trim editor. Both of its jobs exist so the window
// can show what the saved file will really contain:
//
//  - the filmstrip: ONE ffmpeg pass renders N evenly spaced frames into a single
//    tiled PNG (`fps=N/duration,scale=-1:h,tile=Nx1`) that the timeline slices
//    with Image.sourceClipRect — one process and one decode instead of N, and no
//    regeneration when the window is resized (the strip is over-sampled and the
//    timeline picks the tile nearest each cell's time).
//  - the keyframe table: a stream-copy cut can only START on a keyframe, so the
//    lossless mode snaps the in-point onto this list and draws it as ticks.
//    Probed from packet flags (demux only, no decoding) and only when the user
//    actually turns lossless on.
class TrimController : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("Created by AppContext")
    Q_PROPERTY(QString sourcePath READ sourcePath CONSTANT)
    Q_PROPERTY(qreal duration READ duration CONSTANT)
    // Seconds per source frame (from ffprobe avg_frame_rate; 0 = unknown).
    // The window uses it to preview the last frame the cut CONTAINS — the
    // out-point itself is the first excluded frame.
    Q_PROPERTY(qreal frameDuration READ frameDuration CONSTANT)
    // GIF has no keyframes to cut on and no stream-copy path — it is always
    // re-rendered through palettegen/paletteuse.
    Q_PROPERTY(bool gif READ gif CONSTANT)
    Q_PROPERTY(QString filmstrip READ filmstrip NOTIFY filmstripChanged)
    Q_PROPERTY(int filmstripTiles READ filmstripTiles NOTIFY filmstripChanged)
    Q_PROPERTY(int filmstripState READ filmstripState NOTIFY filmstripChanged)
    Q_PROPERTY(QVariantList keyframes READ keyframes NOTIFY keyframesChanged)
    Q_PROPERTY(int keyframeState READ keyframeState NOTIFY keyframesChanged)
    // Audio tracks of the source ({index, label} per stream, in stream order),
    // so the window can offer per-track volume/mute on export. Empty for GIF
    // and for a soundless recording.
    Q_PROPERTY(QVariantList audioTracks READ audioTracks NOTIFY audioTracksChanged)
    // The audio probe has answered (with or without tracks). A clip export
    // that cuts segments names every track in its filter graph, so it waits.
    Q_PROPERTY(bool audioReady READ audioReady NOTIFY audioTracksChanged)
    // ffprobe could not list the tracks: joining parts stays refused, and the
    // window says why instead of a Save that silently does nothing.
    Q_PROPERTY(bool audioFailed READ audioFailed NOTIFY audioTracksChanged)
    // Source frame size from ffprobe (0 = unknown): the crop frame's aspect.
    Q_PROPERTY(int videoWidth READ videoWidth CONSTANT)
    Q_PROPERTY(int videoHeight READ videoHeight CONSTANT)

public:
    enum ProbeState { Idle, Busy, Ready, Failed };
    Q_ENUM(ProbeState)

    TrimController(const QString &path, qreal duration, qreal frameDuration = 0,
                   QSize videoSize = {}, QObject *parent = nullptr);
    ~TrimController() override;

    QString sourcePath() const { return m_path; }
    qreal duration() const { return m_duration; }
    qreal frameDuration() const { return m_frameDuration; }
    bool gif() const { return m_gif; }
    QString filmstrip() const { return m_stripUrl; }
    int filmstripTiles() const { return m_tiles; }
    int filmstripState() const { return m_stripState; }
    QVariantList keyframes() const { return m_keyframes; }
    int keyframeState() const { return m_keyframeState; }
    QVariantList audioTracks() const { return m_audioTracks; }
    // A failed probe is not "no audio": a multi-part cut names every track,
    // so without the list it would drop the sound.
    bool audioReady() const { return m_gif || (m_audioProbed && !m_audioFailed); }
    bool audioFailed() const { return !m_gif && m_audioFailed; }
    int videoWidth() const { return m_videoSize.width(); }
    int videoHeight() const { return m_videoSize.height(); }

    // Render the tiled strip. No-op once one exists or while one is rendering.
    Q_INVOKABLE void buildFilmstrip(int tiles, int tileHeight);
    // Probe the video keyframe timestamps. No-op for GIF, or once loaded.
    Q_INVOKABLE void loadKeyframes();
    // The keyframe at or before t — where a stream-copy cut would really start.
    // Snapping backwards (never forwards) can only keep frames the user asked
    // for; falls back to t when the table is empty or still loading.
    Q_INVOKABLE qreal snapStart(qreal t) const;
    // Probe the audio streams (index + display label). No-op for GIF or once
    // a probe ran.
    Q_INVOKABLE void loadAudioTracks();
    // Decode the frame at t at full size as PNG (frameGrabbed), off the GUI
    // thread. Ignored while one is still decoding.
    Q_INVOKABLE void grabFrame(qreal t);

signals:
    void frameGrabbed(const QByteArray &png);
    void frameGrabFailed();
    void filmstripChanged();
    void keyframesChanged();
    void audioTracksChanged();

private:
    void setFilmstripState(int state);
    void setKeyframeState(int state);

    QString m_path;
    qreal m_duration = 0;
    qreal m_frameDuration = 0;
    bool m_gif = false;
    QSize m_videoSize;

    QString m_stripPath;      // temp PNG, removed with this object
    QString m_stripUrl;
    int m_tiles = 0;
    int m_stripState = Idle;
    QPointer<QProcess> m_stripProc;

    QVariantList m_keyframes; // seconds, ascending
    int m_keyframeState = Idle;
    QPointer<QProcess> m_keyframeProc;

    QVariantList m_audioTracks;
    bool m_audioProbed = false;
    bool m_audioFailed = false; // probed, but ffprobe could not answer
    QPointer<QProcess> m_audioProc;
    QPointer<QProcess> m_frameProc;
};
