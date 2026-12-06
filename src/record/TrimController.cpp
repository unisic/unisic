#include "TrimController.h"
#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QProcess>
#include <QStandardPaths>
#include <QUrl>
#include <QtGlobal>
#include <algorithm>

TrimController::TrimController(const QString &path, qreal duration, qreal frameDuration,
                               QSize videoSize, QObject *parent)
    : QObject(parent), m_path(path), m_duration(duration), m_frameDuration(frameDuration),
      m_videoSize(videoSize)
{
    m_gif = QFileInfo(path).suffix().compare(QLatin1String("gif"), Qt::CaseInsensitive) == 0;
}

TrimController::~TrimController()
{
    // The strip is scratch: kill a render still in flight, then drop the file.
    if (m_stripProc) {
        m_stripProc->disconnect(this);
        m_stripProc->kill();
        m_stripProc->waitForFinished(1000);
    }
    if (m_keyframeProc) {
        m_keyframeProc->disconnect(this);
        m_keyframeProc->kill();
        m_keyframeProc->waitForFinished(1000);
    }
    if (m_audioProc) {
        m_audioProc->disconnect(this);
        m_audioProc->kill();
        m_audioProc->waitForFinished(1000);
    }
    if (m_frameProc) {
        m_frameProc->disconnect(this);
        m_frameProc->kill();
        m_frameProc->waitForFinished(1000);
    }
    if (!m_stripPath.isEmpty())
        QFile::remove(m_stripPath);
}

void TrimController::grabFrame(qreal t)
{
    if (m_frameProc)
        return;
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    if (ffmpeg.isEmpty()) {
        emit frameGrabFailed();
        return;
    }
    auto *proc = new QProcess(this);
    m_frameProc = proc;
    connect(proc, &QProcess::finished, this, [this, proc](int code, QProcess::ExitStatus status) {
        m_frameProc = nullptr;
        const QByteArray png = proc->readAllStandardOutput();
        proc->deleteLater();
        if (code != 0 || status != QProcess::NormalExit || png.isEmpty())
            emit frameGrabFailed();
        else
            emit frameGrabbed(png);
    });
    connect(proc, &QProcess::errorOccurred, this, [this, proc](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart)
            return;
        m_frameProc = nullptr;
        proc->deleteLater();
        emit frameGrabFailed();
    });
    // -ss before -i seeks to the keyframe, then decodes up to t: the exact frame.
    proc->start(ffmpeg, {QStringLiteral("-nostats"), QStringLiteral("-loglevel"), QStringLiteral("error"),
                         QStringLiteral("-ss"), QString::number(qMax<qreal>(0, t), 'f', 3),
                         QStringLiteral("-i"), m_path,
                         QStringLiteral("-frames:v"), QStringLiteral("1"),
                         QStringLiteral("-f"), QStringLiteral("image2pipe"),
                         QStringLiteral("-c:v"), QStringLiteral("png"), QStringLiteral("-")});
}

void TrimController::setFilmstripState(int state)
{
    if (m_stripState == state)
        return;
    m_stripState = state;
    emit filmstripChanged();
}

void TrimController::setKeyframeState(int state)
{
    if (m_keyframeState == state)
        return;
    m_keyframeState = state;
    emit keyframesChanged();
}

void TrimController::buildFilmstrip(int tiles, int tileHeight)
{
    if (m_stripState == Busy || !m_stripUrl.isEmpty() || m_duration <= 0)
        return;
    const QString ffmpeg = QStandardPaths::findExecutable(QStringLiteral("ffmpeg"));
    if (ffmpeg.isEmpty()) {
        setFilmstripState(Failed);
        return;
    }
    m_tiles = qBound(8, tiles, 96);
    const int height = qBound(32, tileHeight, 160);

    // One file per controller: QML's image cache is keyed by URL, so a reused
    // name would hand a second trim window the first one's strip.
    static quint32 serial = 0;
    const QString cache = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
    QDir().mkpath(cache);
    m_stripPath = QDir(cache).filePath(QStringLiteral("trim-strip-%1-%2.png")
                                       .arg(QCoreApplication::applicationPid()).arg(++serial));

    // fps = tiles/duration samples the clip evenly; tile= pads the last cell if
    // rounding lands one frame short, and -frames:v 1 drops a stray extra tile.
    const QString vf = QStringLiteral("fps=%1,scale=-1:%2,tile=%3x1")
                           .arg(QString::number(m_tiles / m_duration, 'f', 6))
                           .arg(height)
                           .arg(m_tiles);
    auto *proc = new QProcess(this);
    m_stripProc = proc;
    proc->setProcessChannelMode(QProcess::MergedChannels);
    connect(proc, &QProcess::finished, this, [this, proc](int code, QProcess::ExitStatus status) {
        if (m_stripProc != proc)
            return;
        m_stripProc = nullptr;
        proc->deleteLater();
        if (code != 0 || status != QProcess::NormalExit || !QFileInfo::exists(m_stripPath)) {
            setFilmstripState(Failed);
            return;
        }
        m_stripUrl = QUrl::fromLocalFile(m_stripPath).toString();
        setFilmstripState(Ready);
        emit filmstripChanged();
    });
    connect(proc, &QProcess::errorOccurred, this, [this, proc](QProcess::ProcessError error) {
        if (m_stripProc != proc || error != QProcess::FailedToStart)
            return;
        m_stripProc = nullptr;
        proc->deleteLater();
        setFilmstripState(Failed);
    });
    setFilmstripState(Busy);
    proc->start(ffmpeg, {QStringLiteral("-y"), QStringLiteral("-nostats"),
                         QStringLiteral("-loglevel"), QStringLiteral("error"),
                         QStringLiteral("-i"), m_path,
                         QStringLiteral("-vf"), vf,
                         QStringLiteral("-frames:v"), QStringLiteral("1"),
                         m_stripPath});
}

void TrimController::loadKeyframes()
{
    if (m_gif || m_keyframeState == Busy || m_keyframeState == Ready)
        return;
    const QString ffprobe = QStandardPaths::findExecutable(QStringLiteral("ffprobe"));
    if (ffprobe.isEmpty()) {
        setKeyframeState(Failed);
        return;
    }
    auto *proc = new QProcess(this);
    m_keyframeProc = proc;
    connect(proc, &QProcess::finished, this, [this, proc](int code, QProcess::ExitStatus status) {
        if (m_keyframeProc != proc)
            return;
        m_keyframeProc = nullptr;
        const QByteArray out = proc->readAllStandardOutput();
        proc->deleteLater();
        if (code != 0 || status != QProcess::NormalExit) {
            setKeyframeState(Failed);
            return;
        }
        m_keyframes.clear();
        // Sectioned CSV (csv=p=1): "packet,<pts_time>,<flags>" per packet — K
        // marks a keyframe — plus one "format,<start_time>" line. Reading flags
        // off packets never decodes anything. pts_time is ABSOLUTE: media with
        // a non-zero container start time (e.g. some phone/OBS files) number
        // their packets from start_time, while the window's timeline and
        // ffmpeg's input -ss are relative to the start of the file — so every
        // keyframe is rebased by subtracting start_time before use.
        qreal startTime = 0;
        QVector<qreal> raw;
        const QList<QByteArray> lines = out.split('\n');
        for (const QByteArray &line : lines) {
            const QList<QByteArray> cols = line.trimmed().split(',');
            if (cols.size() >= 2 && cols[0] == "format") {
                bool ok = false;
                const qreal s = cols[1].toDouble(&ok);   // "N/A" fails → keep 0
                if (ok)
                    startTime = s;
            } else if (cols.size() >= 3 && cols[0] == "packet"
                       && cols[2].trimmed().startsWith('K')) {
                bool ok = false;
                const qreal t = cols[1].toDouble(&ok);
                if (ok)
                    raw.append(t);
            }
        }
        for (const qreal t : raw) {
            const qreal rel = t - startTime;
            if (rel >= -0.001)
                m_keyframes.append(qMax<qreal>(0, rel));
        }
        std::sort(m_keyframes.begin(), m_keyframes.end(),
                  [](const QVariant &a, const QVariant &b) { return a.toDouble() < b.toDouble(); });
        setKeyframeState(m_keyframes.isEmpty() ? Failed : Ready);
        emit keyframesChanged();
    });
    connect(proc, &QProcess::errorOccurred, this, [this, proc](QProcess::ProcessError error) {
        if (m_keyframeProc != proc || error != QProcess::FailedToStart)
            return;
        m_keyframeProc = nullptr;
        proc->deleteLater();
        setKeyframeState(Failed);
    });
    setKeyframeState(Busy);
    proc->start(ffprobe, {QStringLiteral("-v"), QStringLiteral("error"),
                          QStringLiteral("-select_streams"), QStringLiteral("v:0"),
                          QStringLiteral("-show_entries"),
                          QStringLiteral("packet=pts_time,flags:format=start_time"),
                          QStringLiteral("-of"), QStringLiteral("csv=p=1"),
                          m_path});
}

void TrimController::loadAudioTracks()
{
    if (m_gif || m_audioProbed || m_audioProc)
        return;
    const QString ffprobe = QStandardPaths::findExecutable(QStringLiteral("ffprobe"));
    if (ffprobe.isEmpty()) {
        m_audioProbed = true;
        m_audioFailed = true;
        emit audioTracksChanged();
        return;
    }
    auto *proc = new QProcess(this);
    m_audioProc = proc;
    connect(proc, &QProcess::finished, this, [this, proc](int code, QProcess::ExitStatus status) {
        if (m_audioProc != proc)
            return;
        m_audioProc = nullptr;
        const QByteArray out = proc->readAllStandardOutput();
        proc->deleteLater();
        m_audioProbed = true;
        if (code != 0 || status != QProcess::NormalExit) {
            m_audioFailed = true;
            emit audioTracksChanged();
            return;
        }
        // Label preference: Matroska `title`, then the MP4 `handler_name` the
        // recorder writes (skipping ffmpeg's own "SoundHandler" default, which
        // names the muxer and not the track), then a plain number.
        const QJsonArray streams = QJsonDocument::fromJson(out).object()
                                       .value(QStringLiteral("streams")).toArray();
        // The recorder's separate-tracks mode leads with a full mix as track 1
        // so players (which play only the first track) hear everything. In the
        // trimmer that track must not be edited directly - muting a stem would
        // change nothing audible, the mix still carries it. It is recognized by
        // the title the recorder wrote (every language Unisic ships) and the
        // window rebuilds it from the edited stems instead. First track only:
        // a foreign file whose later track happens to be called "Mix" is not
        // ours to rebuild.
        static const QSet<QString> kMixTitles{
            QStringLiteral("Mix"), QStringLiteral("Miks"),
            QStringLiteral("Mezcla"), QStringLiteral("Микс"),
            QStringLiteral("混合")};
        int n = 0;
        for (const QJsonValue &value : streams) {
            const QJsonObject tags = value.toObject().value(QStringLiteral("tags")).toObject();
            QString label = tags.value(QStringLiteral("title")).toString();
            // ffmpeg 8's MP4 muxer stores a track title as "name", not "title".
            if (label.isEmpty())
                label = tags.value(QStringLiteral("name")).toString();
            if (label.isEmpty()) {
                const QString handler = tags.value(QStringLiteral("handler_name")).toString();
                if (handler != QLatin1String("SoundHandler"))
                    label = handler;
            }
            const bool mix = n == 0 && kMixTitles.contains(label);
            if (label.isEmpty())
                label = tr("Track %1").arg(n + 1);
            m_audioTracks.append(QVariantMap{{QStringLiteral("index"), n},
                                             {QStringLiteral("label"), label},
                                             {QStringLiteral("mix"), mix}});
            ++n;
        }
        emit audioTracksChanged();
    });
    connect(proc, &QProcess::errorOccurred, this, [this, proc](QProcess::ProcessError error) {
        if (m_audioProc != proc || error != QProcess::FailedToStart)
            return;
        m_audioProc = nullptr;
        proc->deleteLater();
        m_audioProbed = true;
        m_audioFailed = true;
        emit audioTracksChanged();
    });
    proc->start(ffprobe, {QStringLiteral("-v"), QStringLiteral("error"),
                          QStringLiteral("-select_streams"), QStringLiteral("a"),
                          QStringLiteral("-show_entries"),
                          QStringLiteral("stream=index:stream_tags=title,name,handler_name"),
                          QStringLiteral("-of"), QStringLiteral("json"), m_path});
}

qreal TrimController::snapStart(qreal t) const
{
    if (m_keyframeState != Ready || m_keyframes.isEmpty())
        return t;
    qreal best = m_keyframes.first().toDouble();
    for (const QVariant &v : m_keyframes) {
        const qreal k = v.toDouble();
        if (k > t + 0.001)
            break;
        best = k;
    }
    return qBound(qreal(0), best, m_duration);
}
