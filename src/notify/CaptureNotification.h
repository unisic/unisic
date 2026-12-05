#pragma once
#include <QObject>
#include <QImage>
#include <QPointF>
#include <QWindow>
#include <QString>
#include <QStringList>
#include <qqmlregistration.h>

class AppContext;

// Backing object for one in-app capture-preview popup (NotificationPopup.qml).
// Holds the captured image plus its saved path and forwards the popup's action
// buttons to AppContext. Created by AppContext; it and its window self-destruct
// when the window hides.
class CaptureNotification : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("Created by AppContext")

    Q_PROPERTY(QString thumbSource READ thumbSource CONSTANT)
    Q_PROPERTY(QString kind READ kind CONSTANT)
    Q_PROPERTY(QString filePath READ filePath NOTIFY stateChanged)
    Q_PROPERTY(QString fileName READ fileName NOTIFY stateChanged)
    Q_PROPERTY(QString url READ url NOTIFY stateChanged)
    Q_PROPERTY(bool uploading READ uploading NOTIFY stateChanged)
    // UploadManager::progress(job) of this card's own upload, -1 until it starts.
    Q_PROPERTY(qreal uploadProgress READ uploadProgress NOTIFY uploadProgressChanged)
    // Why the last upload failed; empty while none has. The card says so in
    // place - the main window, where toasts live, is usually hidden by then.
    Q_PROPERTY(QString uploadError READ uploadError NOTIFY stateChanged)
    // Server names for the Upload button's right-click menu.
    Q_PROPERTY(QStringList destinations READ destinations CONSTANT)

public:
    CaptureNotification(AppContext *app, const QImage &img, const QString &filePath,
                        const QString &kind, QObject *parent = nullptr);
    ~CaptureNotification() override;

    QString thumbSource() const { return m_thumbSource; }
    QString kind() const { return m_kind; }
    QString filePath() const { return m_filePath; }
    QString fileName() const;
    QString url() const { return m_url; }
    bool uploading() const { return m_uploading; }
    qreal uploadProgress() const;
    QString uploadError() const { return m_uploadError; }
    QStringList destinations() const;
    QString thumbFilePath() const { return m_thumbFile; } // local path for the notification image
    // The history entry created for this capture (0 = none). Save/upload use
    // it to address exactly this entry — never "the newest pathless one".
    quint64 historyId() const { return m_historyId; }
    void setHistoryId(quint64 id) { m_historyId = id; }

    void setUrl(const QString &url);
    void setUploading(bool on);
    // The UploadManager job carrying this card's upload, fallbacks included.
    void setUploadJob(quint64 job);
    void setUploadFailed(const QString &error);
    // The file went to the trash after its upload: the card keeps the link and,
    // for a screenshot, the pixels, so Save writes it again.
    void forgetFile();

    // A file URL the drop target can copy when the thumbnail is dragged out to
    // another app. Saved captures/recordings hand over their real file; an
    // unsaved (clipboard-only) image is written to a private temp PNG once so it
    // can still be dragged before the user explicitly saves. Not const — it may
    // materialize that temp file; call it at drag-start, never from a binding.
    Q_INVOKABLE QString dragUri();

    Q_INVOKABLE void edit();
    Q_INVOKABLE void preview();       // open the floating pinnable preview window
    Q_INVOKABLE void copyImage();
    Q_INVOKABLE void copyAs(const QString &format);
    Q_INVOKABLE void copyUrl();
    Q_INVOKABLE void showQr();
    Q_INVOKABLE void showInFolder();
    Q_INVOKABLE void openCapture();   // open the saved file (saving first if needed)
    Q_INVOKABLE void trim();          // recordings only: open the trim window on this file
    Q_INVOKABLE void save();
    Q_INVOKABLE void upload();
    // Exactly this server, no failure chain: it was picked by hand.
    Q_INVOKABLE void uploadTo(const QString &destination);
    // The server menu, at `at` in `card`'s coordinates; menuClosed() follows.
    Q_INVOKABLE void showUploadMenu(QWindow *card, const QPointF &at);
    Q_INVOKABLE void deleteCapture();
    Q_INVOKABLE void ocr();
    Q_INVOKABLE void dismiss();

signals:
    void stateChanged();
    void uploadProgressChanged();
    void closeRequested();
    void menuClosed();

private:
    AppContext *m_app;
    QImage m_image;
    QString m_filePath;
    QString m_kind;
    QString m_url;
    QString m_uploadError;
    QString m_thumbSource;
    QString m_thumbFile;
    QString m_dragFile;         // temp full-res PNG for dragging an unsaved capture
    quint64 m_historyId = 0;    // cached on-disk thumbnail, removed in the destructor
    bool m_uploading = false;
    quint64 m_uploadJob = 0;
};
