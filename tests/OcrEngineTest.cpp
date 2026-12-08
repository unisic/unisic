#include <QtTest>
#include <QFont>
#include <QImage>
#include <QPainter>
#include "ocr/OcrEngine.h"
#include "ocr/OcrEngines.h"
#include "ocr/WindowsOcr.h"

// The OCR engine choice (default per platform, fallback for an id this build
// cannot run), the word-to-glyph split the Windows engine relies on, and on
// Windows one real Windows.Media.Ocr run. Off Windows, a failed engine run
// must also come back with an error rather than an empty result.
class OcrEngineTest : public QObject
{
    Q_OBJECT
private slots:
    void defaultEngineIsFirstAndRunnable()
    {
        const QStringList engines = OcrEngines::available();
        QCOMPARE(engines.value(0), QStringLiteral(UNISIC_OCR_DEFAULT_ENGINE));
        QVERIFY(engines.contains(QStringLiteral("tesseract")));
        QCOMPARE(engines.contains(QStringLiteral("windows")), WindowsOcr::built());
        QCOMPARE(engines.contains(QStringLiteral("paddle")), !WindowsOcr::built());
        QCOMPARE(OcrEngines::resolve(QStringLiteral(UNISIC_OCR_DEFAULT_ENGINE)),
                 QStringLiteral(UNISIC_OCR_DEFAULT_ENGINE));
    }

    void foreignIdRunsTesseract()
    {
        QCOMPARE(OcrEngines::resolve(QString()), QStringLiteral("tesseract"));
        QCOMPARE(OcrEngines::resolve(QStringLiteral("no-such-engine")), QStringLiteral("tesseract"));
        // Settings imported from Windows into a build without the engine.
        QCOMPARE(OcrEngines::resolve(QStringLiteral("windows")),
                 WindowsOcr::built() ? QStringLiteral("windows") : QStringLiteral("tesseract"));
    }

    void unusableWindowsOcrRunsTesseract()
    {
        const QString windows = QStringLiteral("windows"), tesseract = QStringLiteral("tesseract");
        // No OCR language installed: Tesseract runs for the default and for an explicit pick alike.
        QCOMPARE(OcrEngines::effective(windows, false, true), tesseract);
        QCOMPARE(OcrEngines::effective(windows, true, true), OcrEngines::resolve(windows));
        QCOMPARE(OcrEngines::effective(tesseract, false, true), tesseract);
        QCOMPARE(OcrEngines::effective(tesseract, true, true), tesseract);
        QCOMPARE(OcrEngines::effective(QStringLiteral("no-such-engine"), true, true), tesseract);
        if (WindowsOcr::built())
            QCOMPARE(OcrEngines::effective(QStringLiteral(UNISIC_OCR_DEFAULT_ENGINE), false, true), tesseract);
    }

    void paddleRunsOnlyWithItsModel()
    {
        const QString paddle = QStringLiteral("paddle"), tesseract = QStringLiteral("tesseract");
        if (WindowsOcr::built()) {
            QCOMPARE(OcrEngines::effective(paddle, true, true), tesseract);
            return;
        }
        QCOMPARE(OcrEngines::effective(paddle, false, true), paddle);
        QCOMPARE(OcrEngines::effective(paddle, false, false), tesseract);
        QCOMPARE(OcrEngines::effective(tesseract, false, true), tesseract);
    }

    void wordSplitsIntoTilingGlyphs()
    {
        QVector<OcrWord> g;
        WindowsOcr::appendWordGlyphs(g, QRect(10, 5, 30, 12), QStringLiteral("abc"), 2, true);
        QCOMPARE(g.size(), 3);
        QCOMPARE(g[0].rect, QRect(10, 5, 10, 12));
        QCOMPARE(g[1].rect, QRect(20, 5, 10, 12));
        QCOMPARE(g[2].rect, QRect(30, 5, 10, 12));
        QCOMPARE(g[0].text + g[1].text + g[2].text, QStringLiteral("abc"));
        QVERIFY(g[0].spaceBefore);
        QVERIFY(!g[1].spaceBefore && !g[2].spaceBefore);
        for (const OcrWord &w : g)
            QCOMPARE(w.line, 2);

        // Appends after what is already there; no space before a line's first word.
        WindowsOcr::appendWordGlyphs(g, QRect(0, 30, 7, 10), QStringLiteral("xy"), 3, false);
        QCOMPARE(g.size(), 5);
        QVERIFY(!g[3].spaceBefore);
        QCOMPARE(g[3].rect.left(), 0);
        QCOMPARE(g[4].rect.right(), 6);
    }

    void splitKeepsGraphemesAndDirection()
    {
        QVector<OcrWord> g;
        // "e" + combining acute is ONE letter to select, not two.
        WindowsOcr::appendWordGlyphs(g, QRect(0, 0, 20, 10), QStringLiteral("e\u0301x"), 0, false);
        QCOMPARE(g.size(), 2);
        QCOMPARE(g[0].text, QStringLiteral("e\u0301"));

        // Hebrew reads right to left: the first letter takes the rightmost slice.
        g.clear();
        WindowsOcr::appendWordGlyphs(g, QRect(0, 0, 20, 10), QStringLiteral("\u05D0\u05D1"), 0, false);
        QCOMPARE(g.size(), 2);
        QCOMPARE(g[0].rect, QRect(10, 0, 10, 10));
        QCOMPARE(g[1].rect, QRect(0, 0, 10, 10));

        // More letters than pixels: every glyph keeps a box inside the word.
        g.clear();
        const QRect tiny(4, 4, 2, 6);
        WindowsOcr::appendWordGlyphs(g, tiny, QStringLiteral("abcde"), 0, false);
        QCOMPARE(g.size(), 5);
        for (const OcrWord &w : g)
            QVERIFY(!w.rect.isEmpty() && tiny.contains(w.rect));

        g.clear();
        WindowsOcr::appendWordGlyphs(g, QRect(0, 0, 20, 10), QString(), 0, false);
        WindowsOcr::appendWordGlyphs(g, QRect(), QStringLiteral("a"), 0, false);
        QVERIFY(g.isEmpty());
    }

    // The real recognizer, on the Windows CI runner. SKIPs where it cannot run
    // for a reason that is the machine's and not ours: not Windows, or no OCR
    // language installed for the user's profile languages.
    void windowsOcrReadsRenderedText()
    {
        if (!WindowsOcr::built())
            QSKIP("Windows OCR exists only in the Windows build");
        QImage img(640, 160, QImage::Format_ARGB32);
        img.fill(Qt::white);
        {
            QPainter p(&img);
            p.setPen(Qt::black);
            QFont f;
            f.setPixelSize(56);
            p.setFont(f);
            p.drawText(img.rect(), Qt::AlignCenter, QStringLiteral("Hello 2048"));
        }
        const std::atomic_bool cancelled{false};
        QVector<OcrWord> glyphs;
        QString text, why;
        const bool ok = WindowsOcr::recognize(img, cancelled, &glyphs, &text, &why);
        if (!ok && why.startsWith(QLatin1String("no Windows OCR language")))
            QSKIP(qPrintable(why));
        QVERIFY2(ok, qPrintable(why));
        QVERIFY2(text.contains(QLatin1String("2048")), qPrintable(text));
        QVERIFY2(glyphs.size() >= 4, qPrintable(QString::number(glyphs.size())));
        for (const OcrWord &w : glyphs)
            QVERIFY(img.rect().contains(w.rect));
    }

    // Screen text at 100% scale: 13 px labels, the size Windows OCR misread
    // before WindowsOcr::recognize read small text again scaled up.
    void windowsOcrReadsSmallScreenText()
    {
        if (!WindowsOcr::built())
            QSKIP("Windows OCR exists only in the Windows build");
        QImage img(360, 40, QImage::Format_ARGB32);
        img.fill(Qt::white);
        {
            QPainter p(&img);
            p.setPen(Qt::black);
            QFont f(QStringLiteral("Segoe UI"));
            f.setPixelSize(13);
            p.setFont(f);
            p.drawText(img.rect(), Qt::AlignCenter, QStringLiteral("Recording settings 2048"));
        }
        const std::atomic_bool cancelled{false};
        QString text, why;
        const bool ok = WindowsOcr::recognize(img, cancelled, nullptr, &text, &why);
        if (!ok && why.startsWith(QLatin1String("no Windows OCR language")))
            QSKIP(qPrintable(why));
        QVERIFY2(ok, qPrintable(why));
        QVERIFY2(text.contains(QLatin1String("2048")) && text.contains(QLatin1String("settings")), qPrintable(text));
    }

    // An engine that cannot run, with a Tesseract fallback that cannot run
    // either, must report it: an empty result reads as "No text found" and the
    // user never learns OCR is broken.
    void failedEngineReportsError()
    {
        if (WindowsOcr::built())
            QSKIP("PaddleOCR is not an engine of the Windows build");
        QImage img(64, 32, QImage::Format_ARGB32);
        img.fill(Qt::white);
        const QString noLang = QStringLiteral("no-such-lang");
        OcrEngine boxes, text; // no setPaddleSetup(): no runtime, no model
        boxes.setEngine(QStringLiteral("paddle"));
        text.setEngine(QStringLiteral("paddle"));
        QString boxesErr, textErr;
        bool boxesDone = false, textDone = false;
        boxes.recognizeBoxes(img, noLang, false, [&](const QVector<OcrWord> &, const QString &e) {
            boxesErr = e;
            boxesDone = true;
        });
        text.recognize(img, noLang, false, [&](const QString &, const QString &e) {
            textErr = e;
            textDone = true;
        });
        QTRY_VERIFY_WITH_TIMEOUT(boxesDone && textDone, 20000);
        QVERIFY2(boxesErr.contains(QLatin1String("PaddleOCR")), qPrintable(boxesErr));
        QVERIFY2(textErr.contains(QLatin1String("PaddleOCR")), qPrintable(textErr));
    }
};

QTEST_MAIN(OcrEngineTest)
#include "OcrEngineTest.moc"
