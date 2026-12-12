#include "EditorSession.h"
#include "AnnotationCanvas.h"
#include "AppContext.h"
#include "FilenameTemplate.h"
#include "Settings.h"
#include <QPointer>
#include <QFileInfo>
#include <QVector>
#include <QFileDialog>
#include <QDir>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QFutureWatcher>
#include <QtConcurrentRun>
#include <QUrl>
#include <QDateTime>

EditorSession::EditorSession(AppContext *app, const QImage &image,
                             const QString &overwritePath, quint64 historyId, QObject *parent)
    : QObject(parent), m_app(app), m_image(image), m_overwritePath(overwritePath),
      m_historyId(historyId)
{
}

EditorSession::~EditorSession() = default;

void EditorSession::bindCanvas(AnnotationCanvas *canvas)
{
    m_canvas = canvas;
    if (m_canvas) {
        m_canvas->setImage(m_image);
        // setImage converts to premultiplied ARGB32, detaching into a NEW
        // buffer - keeping the original here pinned TWO full-res copies for
        // the editor window's lifetime. Re-share the canvas's buffer instead
        // (pixel-identical; only the internal format differs).
        m_image = m_canvas->image();
        // Text-aware Highlight: when the user selects the Highlight tool the
        // canvas asks (once) for glyph boxes. OCR the clean base off-thread and
        // feed them back so a plain highlight drag over text snaps to the line.
        // If no language data is installed the recognizer returns nothing and
        // the highlighter simply stays a plain rectangle.
        connect(m_canvas, &AnnotationCanvas::glyphBoxesRequested, this, [this] {
            if (!m_canvas)
                return;
            QPointer<AnnotationCanvas> canvas(m_canvas);
            const QImage base = m_canvas->image();
            m_app->ocrBoxes(base, [canvas, key = base.cacheKey()](const QVector<OcrWord> &words, const QString &) {
                if (canvas)
                    canvas->setGlyphBoxes(words, key);
            });
        });
        connect(m_canvas, &AnnotationCanvas::historyChanged, this, [this] { ++m_edits; });
        connect(m_canvas, &AnnotationCanvas::liveTextChanged, this, [this] { ++m_edits; });
    }
}

void EditorSession::removeBackground()
{
    if (!m_canvas)
        return;
    setStatus(tr("Removing the background…"), false);
    QPointer<AnnotationCanvas> canvas(m_canvas);
    const quint64 edits = m_edits;
    m_app->backgroundRemover()->remove(m_canvas->rendered(), this,
                                       [this, canvas, edits](const QImage &img, const QString &err) {
        if (!err.isEmpty())
            setStatus(err, false);
        else if (!canvas || edits != m_edits)
            setStatus(tr("The picture changed while the background was being removed - run it again"), false);
        else {
            canvas->replaceBaseFlattened(img);
            setStatus(tr("Background removed"), false);
        }
    });
}

QImage EditorSession::composited() const
{
    return m_canvas ? m_canvas->rendered() : m_image;
}

void EditorSession::setStatus(const QString &s, bool exported)
{
    m_status = s;
    m_statusExported = exported;
    emit statusTextChanged();
}

QString EditorSession::filePath() const
{
    if (!m_savedPath.isEmpty())
        return m_savedPath;
    if (!m_overwritePath.isEmpty())
        return m_overwritePath;
    if (m_historyId == 0)
        return {};
    return m_app->history()->entryById(m_historyId)
        .value(QStringLiteral("filePath")).toString();
}

QString EditorSession::fileName() const
{
    const QString path = filePath();
    return path.isEmpty() ? QString() : QFileInfo(path).fileName();
}

QString EditorSession::dragUri()
{
    const QString source = filePath();
    if (m_edits == 0 && !source.isEmpty() && QFileInfo::exists(source))
        return QUrl::fromLocalFile(source).toString(QUrl::FullyEncoded);
    if (!m_dragFile.isEmpty() && m_dragEdits == m_edits && QFileInfo::exists(m_dragFile))
        return QUrl::fromLocalFile(m_dragFile).toString(QUrl::FullyEncoded);
    if (m_dragEncoding)
        return {}; // dragUriReady follows, the finished handler re-checks the edits

    if (!m_dragDir)
        m_dragDir = std::make_shared<QTemporaryDir>(); // 0700, removed with the session
    if (!m_dragDir->isValid()) {
        QMetaObject::invokeMethod(this, [this] { emit dragUriReady(QString()); }, Qt::QueuedConnection);
        return {};
    }
    // Named like the picture, since a file manager or a mail client keeps the name.
    const QString name = source.isEmpty()
        ? FilenameTemplate::expand(QString(), 0, QDateTime::currentDateTime()) + QStringLiteral(".png")
        : FilenameTemplate::withExtension(QFileInfo(source).fileName(), QStringLiteral("png"));
    const QString f = m_dragDir->filePath(name);
    const QImage img = composited(); // the render stays here: the canvas is GUI-thread
    const quint64 edits = m_edits;
    m_dragEncoding = true;
    auto *watcher = new QFutureWatcher<bool>(this);
    connect(watcher, &QFutureWatcher<bool>::finished, this, [this, watcher, f, edits] {
        const bool ok = watcher->result();
        watcher->deleteLater();
        m_dragEncoding = false;
        if (ok) {
            if (!m_dragFile.isEmpty() && m_dragFile != f)
                QFile::remove(m_dragFile);
            m_dragFile = f;
            m_dragEdits = edits;
        }
        // An edit landed while encoding: this file is stale, encode again.
        const QString uri = ok ? dragUri() : QString();
        if (!ok || !uri.isEmpty())
            emit dragUriReady(uri);
    });
    // quality 80 = zlib level 1, so the drag starts soon after the press.
    watcher->setFuture(QtConcurrent::run([img, f, dir = m_dragDir]() mutable {
        const bool ok = img.save(f, "PNG", 80);
        dir.reset(); // before finished is reported, so the session's close removes it
        return ok;
    }));
    return {};
}

QString EditorSession::save()
{
    const QImage img = composited();
    // Editing an existing capture from history: overwrite the original file in
    // place and refresh its history thumbnail, rather than making a new file.
    if (!m_overwritePath.isEmpty()) {
        const QFileInfo fi(m_overwritePath);
        const QString want =
            FilenameTemplate::extensionFor(m_app->settings()->imageFormat());
        // "Convert opened images to my format": a file that arrived in some
        // other format leaves as a NEW file in the chosen one, beside the
        // original. Never in place - the extension would then disagree with the
        // bytes, and a lossy re-encode over someone's only copy of the source
        // is not something a Save button should be able to do silently.
        if (m_app->settings()->convertIncoming()
            && !FilenameTemplate::sameFormat(fi.suffix(), want)) {
            const QString path = m_app->saveImageTo(img, fi.absolutePath(),
                                                    fi.completeBaseName() + QLatin1Char('.') + want);
            if (path.isEmpty()) {
                setStatus(tr("Save failed"));
                return {};
            }
            // Its own file, so its own tile - the original keeps the one it has.
            m_app->history()->addEntry(path, img, QStringLiteral("image"));
            m_savedPath = path;
            setStatus(tr("Saved as %1").arg(QFileInfo(path).fileName()), true);
            return path;
        }
        // Encoded for the extension the file already has, so a .jpg keeps the
        // quality setting instead of Qt's default and a .gif goes through
        // ffmpeg instead of failing silently.
        if (m_app->overwriteImageFile(img, m_overwritePath)) {
            m_app->history()->refreshEntry(m_overwritePath, img);
            m_savedPath = m_overwritePath;
            setStatus(tr("Saved (overwrote %1)").arg(fi.fileName()), true);
            return m_overwritePath;
        }
        setStatus(tr("Save failed"));
        return {};
    }
    const QString path = m_app->saveImageAuto(img);
    if (!path.isEmpty()) {
        // The capture that opened this editor already has a history entry. If it
        // is still file-less (auto-save off), this save belongs to THAT entry -
        // adding another would leave the same capture on two tiles. An entry
        // that already points at a file gets a genuinely new one instead, since
        // this save produced a second file on disk.
        if (m_historyId != 0
            && m_app->history()->entryById(m_historyId)
                   .value(QStringLiteral("filePath")).toString().isEmpty()
            && m_app->history()->setFilePathById(m_historyId, path))
            m_app->history()->refreshEntry(path, img); // thumbnail of the EDITED image
        else
            m_app->history()->addEntry(path, img, QStringLiteral("image"));
        m_savedPath = path;
        setStatus(tr("Saved to %1").arg(path), true);
    } else {
        setStatus(tr("Save failed"));
    }
    return path;
}

QString EditorSession::saveAs(const QString &format)
{
    const QImage img = composited();
    // The format is the point of the click, so the over-size auto-conversion
    // stays out of it.
    const QString path = m_app->saveImageAuto(img, m_app->makeFileName(format),
                                              /*allowAutoConvert=*/false);
    if (path.isEmpty()) {
        setStatus(tr("Save failed"));
        return {};
    }
    // Same one-capture-one-tile rule as save(): a capture whose entry has no
    // file yet claims this one; an entry that already points at a file gets a
    // second tile, because this really is a second file.
    if (m_historyId != 0
        && m_app->history()->entryById(m_historyId)
               .value(QStringLiteral("filePath")).toString().isEmpty()
        && m_app->history()->setFilePathById(m_historyId, path))
        m_app->history()->refreshEntry(path, img);
    else
        m_app->history()->addEntry(path, img, QStringLiteral("image"));
    m_savedPath = path;
    setStatus(tr("Saved to %1").arg(path), true);
    return path;
}

QString EditorSession::saveAsDialog()
{
    const QImage img = composited();
    if (img.isNull())
        return {};

    QString startDir;
    QString defaultName;
    if (!m_overwritePath.isEmpty()) {
        const QFileInfo fi(m_overwritePath);
        startDir = fi.absolutePath();
        defaultName = fi.fileName();
    } else {
        startDir = m_app->settings()->saveDirectory();
        if (m_app->settings()->dateSubfolders())
            startDir += QLatin1Char('/')
                      + QDateTime::currentDateTime().toString(QStringLiteral("yyyy-MM"));
        defaultName = m_app->makeFileName();
    }
    QDir().mkpath(startDir);

    const QString defaultPath = startDir + QLatin1Char('/') + defaultName;
    const QString filter = tr("Images (*.png *.jpg *.jpeg *.webp);;PNG image (*.png);;JPEG image (*.jpg *.jpeg);;WebP image (*.webp);;All files (*)");

    const QString chosen = QFileDialog::getSaveFileName(
        nullptr, tr("Save capture as…"), defaultPath, filter);
    if (chosen.isEmpty())
        return {};

    const QString path = m_app->saveImageExact(img, chosen, /*allowAutoConvert=*/false);
    if (path.isEmpty()) {
        setStatus(tr("Save failed"));
        return {};
    }

    if (m_historyId != 0
        && m_app->history()->entryById(m_historyId)
               .value(QStringLiteral("filePath")).toString().isEmpty()
        && m_app->history()->setFilePathById(m_historyId, path))
        m_app->history()->refreshEntry(path, img);
    else
        m_app->history()->addEntry(path, img, QStringLiteral("image"));
    m_savedPath = path;
    setStatus(tr("Saved to %1").arg(path), true);
    return path;
}

void EditorSession::copyToClipboard()
{
    m_app->copyImageToClipboard(composited());
    setStatus(tr("Copied to clipboard"), true);
}

void EditorSession::print()
{
    m_app->printImage(composited(), m_overwritePath.isEmpty() ? QStringLiteral("Unisic")
                                                              : QFileInfo(m_overwritePath).fileName());
}

void EditorSession::upload()
{
    setStatus(tr("Uploading…"));
    // The session dies with the editor window; the upload may outlive both.
    QPointer<EditorSession> self(this);
    const quint64 edits = m_edits;
    m_app->uploadImage(composited(), [self, edits](const QString &url, const QString &error) {
        if (!self)
            return;
        // An edit made while it uploaded is not in the upload: it stays unsaved.
        self->setStatus(error.isEmpty() ? tr("Uploaded, link copied: %1").arg(url)
                                        : tr("Upload failed: %1").arg(error),
                        error.isEmpty() && edits == self->m_edits);
    }, m_historyId); // one capture, one tile: the link lands on its own entry
}

void EditorSession::ocrCopyText()
{
    m_app->ocrImage(composited());
}

void EditorSession::startOcrPick()
{
    if (!m_canvas)
        return;
    m_scanPending = m_scanLeavesOcr = false;
    m_ocrError.clear();
    // Words an auto-redact scan left for this same image are reused: running
    // the model again costs seconds and gives the same boxes.
    const bool reuse = !m_canvas->ocrMode() && m_canvas->hasOcrWords();
    m_canvas->setOcrMode(true);
    if (reuse) {
        setStatus(tr("Text recognized - click a line, double-click a word, or drag for letters · Ctrl+A all · Ctrl+C copy"));
        return;
    }
    m_canvas->setOcrBusy(true);
    setStatus(tr("Recognizing text…"));
    // OCR the clean base (annotations would interfere with recognition); word
    // boxes are in image-pixel space, which is the canvas's own coordinate
    // system, so they overlay exactly.
    QPointer<EditorSession> self(this);
    QPointer<AnnotationCanvas> canvas(m_canvas);
    // Capture the OCR sequence: if the user dismisses this pick (Escape),
    // starts another, or the base image changes before recognition returns,
    // the sequence advances and this now-stale result must be dropped rather
    // than repopulating a different/dismissed session with misaligned boxes.
    const quint64 seq = m_canvas->ocrSeq();
    m_app->ocrBoxes(m_canvas->image(), [self, canvas, seq](const QVector<OcrWord> &words, const QString &err) {
        if (!canvas || canvas->ocrSeq() != seq || !canvas->ocrMode())
            return;
        canvas->setOcrWords(words);
        if (self)
            self->m_ocrError = err;
        if (self && self->m_scanPending) {
            self->m_scanPending = false;
            if (self->m_scanLeavesOcr) {
                self->m_scanLeavesOcr = false;
                canvas->leaveOcrModeKeepingWords();
            }
            self->reportSensitive(err);
            return;
        }
        if (self) {
            if (!err.isEmpty())
                self->setStatus(err);
            else if (words.isEmpty())
                self->setStatus(tr("No text found"));
            else
                self->setStatus(tr("Text recognized - click a line, double-click a word, or drag for letters · Ctrl+A all · Ctrl+C copy"));
        }
    });
}

void EditorSession::copyOcrSelection()
{
    if (!m_canvas)
        return;
    const QString text = m_canvas->ocrSelectedText();
    if (text.isEmpty()) {
        setStatus(tr("No text selected"));
        return;
    }
    m_app->copyText(text);
    setStatus(tr("Copied selected text"), true);
}

void EditorSession::highlightOcrSelection()
{
    if (!m_canvas || !m_canvas->highlightOcrSelection()) {
        setStatus(tr("No text selected"));
        return;
    }
    setStatus(tr("Highlighted selected text"));
}

void EditorSession::redactOcrSelection()
{
    if (!m_canvas || !m_canvas->redactOcrSelection(false)) {
        setStatus(tr("No text selected"));
        return;
    }
    setStatus(tr("Redacted selected text"));
}

void EditorSession::scanSensitive()
{
    if (!m_canvas)
        return;
    if (m_canvas->ocrMode() ? !m_canvas->ocrBusy() : m_canvas->hasOcrWords()) {
        reportSensitive(m_canvas->ocrMode() ? m_ocrError : QString());
        return;
    }
    const bool enter = !m_canvas->ocrMode();
    if (enter)
        startOcrPick();
    m_scanPending = true;
    // A second scan while the first is pending keeps the first one's claim.
    m_scanLeavesOcr = m_scanLeavesOcr || enter;
}

void EditorSession::endSensitiveScan()
{
    m_scanPending = false;
    if (m_scanLeavesOcr && m_canvas)
        m_canvas->setOcrMode(false);
    m_scanLeavesOcr = false;
}

void EditorSession::reportSensitive(const QString &ocrError)
{
    int n = 0;
    const QVariantMap counts = m_canvas->sensitiveCounts();
    for (const QVariant &c : counts)
        n += c.toInt();
    if (!ocrError.isEmpty())
        setStatus(ocrError);
    else if (n > 0)
        setStatus(tr("Found %n item(s) to cover", "", n));
    else
        setStatus(tr("Nothing sensitive found"));
}

void EditorSession::insertImageFile(qreal imgX, qreal imgY)
{
    if (!m_canvas)
        return;
    // The dialog spins an event loop: the editor may close under it.
    QPointer<EditorSession> self(this);
    QPointer<AnnotationCanvas> canvas(m_canvas);
    const QString start = QStandardPaths::writableLocation(QStandardPaths::PicturesLocation);
    const QString path = QFileDialog::getOpenFileName(
        nullptr, tr("Insert a picture"), start.isEmpty() ? QDir::homePath() : start,
        tr("Images (*.png *.jpg *.jpeg *.webp *.bmp *.gif *.svg)"));
    if (path.isEmpty() || !self || !canvas)
        return;
    if (!canvas->insertImageFile(path, imgX, imgY))
        m_app->showToast(tr("Could not open %1 as a picture").arg(QFileInfo(path).fileName()), true);
}
