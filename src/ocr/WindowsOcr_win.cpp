#include "WindowsOcr.h"
#include <QImage>
#include <QRectF>
#include <QTransform>
#include <QStringList>
#include <roapi.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Graphics.Imaging.h>
#include <winrt/Windows.Media.Ocr.h>
#include <winrt/Windows.Storage.Streams.h>
#include <algorithm>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstring>
#include <memory>
#include <mutex>
#include <vector>

// Windows.Media.Ocr through the C++/WinRT projection MSYS2 ships as the
// header-only `cppwinrt` package (mingw-w64's own headers carry no
// windows.media.ocr.h, so the raw ABI route would mean hand-declaring vtables).

namespace {
namespace wf = winrt::Windows::Foundation;
namespace wgi = winrt::Windows::Graphics::Imaging;
namespace wmo = winrt::Windows::Media::Ocr;
namespace wss = winrt::Windows::Storage::Streams;

// Joins the multithreaded apartment for one recognition and leaves it again.
// A pool thread already in it gets S_FALSE, which still counts and is still
// paired; one already in a single-threaded apartment (RPC_E_CHANGED_MODE) must
// not block on an async operation, so it fails and Tesseract runs instead.
struct Apartment {
    HRESULT hr = RoInitialize(RO_INIT_MULTITHREADED);
    Apartment() = default;
    Apartment(const Apartment &) = delete;
    Apartment &operator=(const Apartment &) = delete;
    ~Apartment()
    {
        if (SUCCEEDED(hr))
            RoUninitialize();
    }
};

QString fromHstring(const winrt::hstring &s)
{
    return QString::fromWCharArray(s.c_str(), qsizetype(s.size()));
}

QString hresultText(HRESULT hr)
{
    return QStringLiteral("0x%1").arg(quint32(hr), 8, 16, QLatin1Char('0'));
}

// One recognition of an ARGB32_Premultiplied image. False with *why set when it
// was cancelled; a failed run throws its WinRT error to the caller.
bool recognizeOnce(const wmo::OcrEngine &engine, const QImage &img, const std::atomic_bool &cancelled,
                   wmo::OcrResult *out, QString *why)
{
    const auto bytes = std::uint32_t(img.sizeInBytes());
    wgi::SoftwareBitmap bitmap{nullptr};
    {
        // Scoped: the bitmap holds its own copy, so the buffer goes before the run.
        wss::Buffer buffer(bytes);
        std::memcpy(buffer.data(), img.constBits(), bytes);
        buffer.Length(bytes);
        bitmap = wgi::SoftwareBitmap::CreateCopyFromBuffer(buffer, wgi::BitmapPixelFormat::Bgra8, img.width(),
                                                           img.height(), wgi::BitmapAlphaMode::Premultiplied);
    }

    // Polled rather than get(), so quitting mid-recognition cancels the
    // operation instead of holding the thread pool (and the exit) until it ends.
    // Not op.wait_for() in a loop: each call assigns op.Completed, which an
    // async operation accepts once, so the second poll of a run longer than
    // one interval threw 0x80000018 (E_ILLEGAL_DELEGATE_ASSIGNMENT). One
    // handler, shared state it owns a reference to, so it may fire late.
    struct Done {
        std::mutex m;
        std::condition_variable cv;
        bool done = false;
    };
    const auto state = std::make_shared<Done>();
    const auto op = engine.RecognizeAsync(bitmap);
    op.Completed([state](const wf::IAsyncOperation<wmo::OcrResult> &, wf::AsyncStatus) {
        const std::lock_guard<std::mutex> lock(state->m);
        state->done = true;
        state->cv.notify_all();
    });
    {
        std::unique_lock<std::mutex> lock(state->m);
        while (!state->cv.wait_for(lock, std::chrono::milliseconds(100), [&] { return state->done; })) {
            if (cancelled.load()) {
                // Unlocked: the handler may run inside Cancel(). Cancel
                // completes the operation promptly; it is still awaited
                // so the apartment is not left with it running.
                lock.unlock();
                op.Cancel();
                lock.lock();
                state->cv.wait_for(lock, std::chrono::seconds(2), [&] { return state->done; });
                *why = QStringLiteral("cancelled");
                return false;
            }
        }
    }
    if (op.Status() == wf::AsyncStatus::Canceled) {
        *why = QStringLiteral("cancelled");
        return false;
    }
    *out = op.GetResults(); // throws the error of a failed run
    return true;
}

// Median height of the recognized words in image pixels, 0 when none.
double medianWordHeight(const wmo::OcrResult &result)
{
    std::vector<double> heights;
    for (const wmo::OcrLine &line : result.Lines())
        for (const wmo::OcrWord &word : line.Words())
            heights.push_back(word.BoundingRect().Height);
    if (heights.empty())
        return 0;
    const auto mid = heights.begin() + heights.size() / 2;
    std::nth_element(heights.begin(), mid, heights.end());
    return *mid;
}
} // namespace

bool WindowsOcr::built()
{
    return true;
}

bool WindowsOcr::usable()
{
    const Apartment apartment;
    if (FAILED(apartment.hr))
        return false;
    try {
        // The engine is a temporary, released before the apartment is left.
        return bool(wmo::OcrEngine::TryCreateFromUserProfileLanguages());
    } catch (const winrt::hresult_error &) {
        return false;
    } catch (const std::exception &) {
        return false;
    }
}

bool WindowsOcr::recognize(const QImage &src, const std::atomic_bool &cancelled,
                           QVector<OcrWord> *glyphs, QString *text, QString *why)
{
    const auto fail = [why](const QString &reason) {
        if (why)
            *why = reason;
        return false;
    };
    if (src.isNull())
        return fail(QStringLiteral("no image"));
    // Declared before every WinRT object, so it outlives (and releases after) them all.
    const Apartment apartment;
    if (FAILED(apartment.hr))
        return fail(QStringLiteral("RoInitialize failed: ") + hresultText(apartment.hr));
    try {
        // null when none of the user's profile languages has OCR installed.
        const wmo::OcrEngine engine = wmo::OcrEngine::TryCreateFromUserProfileLanguages();
        if (!engine)
            return fail(QStringLiteral("no Windows OCR language is installed for the user's languages"));

        // Bgra8 premultiplied is QImage's ARGB32_Premultiplied on a little-endian
        // machine, rows tightly packed (4-byte pixels need no padding). The engine
        // refuses a side above MaxImageDimension, so a larger capture is scaled
        // down and the boxes are mapped back.
        QImage img = src.convertToFormat(QImage::Format_ARGB32_Premultiplied);
        const int maxSide = int(wmo::OcrEngine::MaxImageDimension());
        if (img.width() > maxSide || img.height() > maxSide)
            img = img.scaled(maxSide, maxSide, Qt::KeepAspectRatio, Qt::SmoothTransformation)
                      .convertToFormat(QImage::Format_ARGB32_Premultiplied);
        wmo::OcrResult result{nullptr};
        QString stopped;
        if (!recognizeOnce(engine, img, cancelled, &result, &stopped))
            return fail(stopped);

        // Windows OCR misreads or drops screen text a few pixels tall (UI
        // labels at 100% scale), so a capture whose words came out under
        // kSmallTextPx is read again scaled up to about kTargetTextPx, and one
        // with nothing found at all, twice the size. Two runs at most; the
        // larger copy is bounded by kMaxUpscalePixels (about 64 MB of BGRA,
        // two copies of it alive during the run: the QImage and the bitmap).
        // shortcut: both thresholds are a starting point, not measured per
        // font; raise kSmallTextPx if small text still comes back wrong.
        constexpr double kSmallTextPx = 20, kTargetTextPx = 32, kMaxFactor = 3;
        constexpr double kMaxUpscalePixels = 16e6;
        const double textPx = medianWordHeight(result);
        double factor = textPx <= 0 ? 2 : textPx < kSmallTextPx ? kTargetTextPx / textPx : 1;
        factor = std::min({factor, kMaxFactor, double(maxSide) / std::max(img.width(), img.height()),
                           std::sqrt(kMaxUpscalePixels / (double(img.width()) * img.height()))});
        if (factor >= 1.25 && !cancelled.load()) {
            const QImage big = img.scaled(qRound(img.width() * factor), qRound(img.height() * factor),
                                          Qt::IgnoreAspectRatio, Qt::SmoothTransformation)
                                   .convertToFormat(QImage::Format_ARGB32_Premultiplied);
            wmo::OcrResult again{nullptr};
            bool read = false;
            try {
                read = recognizeOnce(engine, big, cancelled, &again, &stopped) && again.Lines().Size() > 0;
            } catch (const winrt::hresult_error &) {
                // The first run's result stands.
            }
            if (cancelled.load())
                return fail(QStringLiteral("cancelled"));
            if (read) {
                result = again;
                img = big;
            }
        }
        const qreal sx = qreal(src.width()) / img.width();
        const qreal sy = qreal(src.height()) / img.height();

        // Word boxes of tilted text are in the deskewed picture; the text is
        // rotated TextAngle degrees clockwise about the picture's center back
        // onto the capture (Microsoft's own overlay sample does the same).
        QTransform deskew;
        if (const wf::IReference<double> angle = result.TextAngle()) {
            deskew.translate(img.width() / 2.0, img.height() / 2.0);
            deskew.rotate(angle.Value());
            deskew.translate(-img.width() / 2.0, -img.height() / 2.0);
        }
        QStringList lines;
        int lineNo = 0;
        for (const wmo::OcrLine &line : result.Lines()) {
            lines.append(fromHstring(line.Text()));
            if (glyphs) {
                bool firstWord = true;
                for (const wmo::OcrWord &word : line.Words()) {
                    const wf::Rect r = word.BoundingRect();
                    const QRectF onImg = deskew.mapRect(QRectF(r.X, r.Y, r.Width, r.Height));
                    const QRect box = QRectF(onImg.x() * sx, onImg.y() * sy, onImg.width() * sx,
                                             onImg.height() * sy)
                                          .toAlignedRect();
                    appendWordGlyphs(*glyphs, box, fromHstring(word.Text()), lineNo, !firstWord);
                    firstWord = false;
                }
            }
            ++lineNo;
        }
        if (text)
            *text = lines.join(QLatin1Char('\n')).trimmed();
        return true;
    } catch (const winrt::hresult_error &e) {
        return fail(hresultText(HRESULT(e.code())) + QLatin1Char(' ') + fromHstring(e.message()));
    } catch (const std::exception &e) {
        return fail(QString::fromLocal8Bit(e.what()));
    }
}
