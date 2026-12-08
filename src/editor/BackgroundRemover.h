#pragma once
#include <QImage>
#include <QObject>
#include <QPointer>
#include <QProcess>
#include <QNetworkReply>
#include <QSysInfo>
#include <QTimer>
#include <qqmlregistration.h>

#include <functional>
#include <memory>

#include "ocr/PaddleOcr.h"

class QNetworkAccessManager;
class QNetworkReply;

// Cuts the subject out of a picture with BiRefNet lite (MIT) on ONNX Runtime.
//
// Nothing of it is linked, so it is the one feature of Unisic that is allowed
// to be missing (docs/dev/packaging.md "Background removal"): the runtime is
// dlopen()ed when first asked for - bundled in the Flatpak, a distro package
// anywhere else, or a one-time download into the user's data folder on x86_64
// Linux - and the 181 MB model is always a one-time download there too. No
// root, no compile gate: every build has the code.
//
// It also loads the runtime for OCR (PaddleOcr.h), whose model ships with the
// package: OCR needs ONNX Runtime 1.20, background removal 1.25, so one
// loaded runtime can serve OCR and still be too old for this feature.
class BackgroundRemover : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("Provided by AppContext")

    // Probing loads the runtime, so it happens on the first read of
    // runtimeFound, not at startup. True only for a runtime new enough for
    // background removal.
    Q_PROPERTY(bool runtimeFound READ runtimeFound NOTIFY stateChanged)
    Q_PROPERTY(QString runtimeInfo READ runtimeInfo NOTIFY stateChanged)
    Q_PROPERTY(bool modelInstalled READ modelInstalled NOTIFY stateChanged)
    Q_PROPERTY(bool ready READ ready NOTIFY stateChanged)
    // Linux only: Windows has no package to install and no download, so the
    // editor and Settings leave the feature out there.
    Q_PROPERTY(bool available READ available CONSTANT)
    // x86_64 Linux outside the Flatpak: a missing runtime is fetched with the model.
    Q_PROPERTY(bool canDownloadRuntime READ canDownloadRuntime CONSTANT)
    Q_PROPERTY(bool hasDownloads READ hasDownloads NOTIFY stateChanged)
    Q_PROPERTY(QString downloadSizeText READ downloadSizeText NOTIFY stateChanged)
    Q_PROPERTY(bool downloading READ downloading NOTIFY stateChanged)
    Q_PROPERTY(qreal progress READ progress NOTIFY progressChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY stateChanged)
    Q_PROPERTY(QString error READ error NOTIFY stateChanged)

public:
    using Done = std::function<void(const QImage &cutOut, const QString &error)>;

    explicit BackgroundRemover(QObject *parent = nullptr);
    ~BackgroundRemover() override;

    bool runtimeFound();
    QString runtimeInfo();
    bool modelInstalled() const;
    bool ready() { return runtimeFound() && modelInstalled(); }
    static bool available() { return QSysInfo::kernelType() == QLatin1String("linux"); }
    // The same runtime reading text with PaddleOCR: Linux, and on Windows as the
    // reader after Windows OCR (onnxruntime.dll bundled beside unisic.exe).
    // Background removal stays Linux-only.
    static bool ocrAvailable() { return available() || QSysInfo::kernelType() == QLatin1String("winnt"); }
    bool canDownloadRuntime() const;
    bool hasDownloads() const;
    QString downloadSizeText();
    bool downloading() const { return m_reply != nullptr || m_extracting; }
    qreal progress() const { return m_progress; }
    bool busy() const { return m_busy; }
    QString error() const { return m_error; }

    // OCR can run: the model files are there and a runtime loaded, or none was
    // looked for yet (probing loads it, which startup must not do; the first
    // run looks, and falls back to Tesseract without one).
    bool ocrUsable() const;
    // What an OCR run needs. Loads the runtime on first use; `api` is null
    // without one, `det`/`rec` are empty without the model files.
    PaddleOcr::Setup ocrSetup();

    // Fetches what is missing (the runtime when it can, then the model),
    // each checked against its pinned size and SHA-256 before it is kept.
    Q_INVOKABLE void download();
    Q_INVOKABLE void cancelDownload();
    // Removes the downloaded model and runtime. A runtime already loaded stays
    // mapped, and OCR keeps using it, until Unisic restarts; only then does OCR
    // fall back to the system's runtime, or Tesseract. The files go now.
    Q_INVOKABLE void deleteDownloads();

    // The picture with everything but the subject made transparent, off the
    // GUI thread. `done` runs on the GUI thread, and only while `context` is
    // alive; destroying `context` stops the run. One run at a time. The loaded
    // model stays in memory for a minute after a run, so the next one skips
    // the load.
    void remove(const QImage &img, QObject *context, Done done);

    static QString modelPath();

signals:
    void stateChanged();
    void progressChanged();

private:
    struct Runtime;
    void probe();
    void fetchNext();
    void fetch(int pin);
    void installRuntime(const QString &archive);
    void fail(const QString &message);
    QNetworkAccessManager *nam();

    std::shared_ptr<Runtime> m_rt;
    bool m_probed = false;
    QString m_runtimeInfo;
    QNetworkAccessManager *m_nam = nullptr;
    QPointer<QNetworkReply> m_reply;
    QList<int> m_queue;              // pins still to fetch, in order
    bool m_extracting = false;
    QPointer<QProcess> m_tar;        // the unpack in progress, killed by a cancel
    bool m_cancelled = false;
    qint64 m_doneBytes = 0;
    qint64 m_totalBytes = 0;
    qreal m_progress = 0;
    bool m_busy = false;
    QString m_error;
    QTimer m_idle;                   // drops the loaded model a minute after the last run
};
