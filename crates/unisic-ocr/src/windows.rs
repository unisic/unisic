//! Windows OCR (Windows.Media.Ocr), the default engine on Windows: no language data to bundle,
//! it reads the languages installed for the user's Windows account. After the original's
//! WindowsOcr_win.cpp and WindowsOcr.h.

use crate::OcrWord;
use unicode_segmentation::UnicodeSegmentation;

/// WindowsOcr::appendWordGlyphs: Windows OCR reports word boxes and no letter boxes, while the
/// editor selects per glyph. The word box is split into equal slices, one per grapheme, laid out
/// right to left for right-to-left text, so every slice stays inside the word and in order.
pub(crate) fn word_glyphs(out: &mut Vec<OcrWord>, word: [i32; 4], text: &str, line: i32, space_before: bool) {
    let parts: Vec<&str> = text.graphemes(true).collect();
    let n = parts.len() as i64;
    let [left, top, w, h] = word;
    if n == 0 || w <= 0 || h <= 0 {
        return;
    }
    let rtl = unicode_bidi::get_base_direction(text) == unicode_bidi::Direction::Rtl;
    for (i, part) in parts.iter().enumerate() {
        let slot = if rtl { n - 1 - i as i64 } else { i as i64 };
        let x0 = left + (w as i64 * slot / n) as i32;
        let x1 = left + (w as i64 * (slot + 1) / n) as i32;
        out.push(OcrWord { rect: [x0, top, (x1 - x0).max(1), h], text: (*part).to_owned(), line, confidence: 0., space_before: space_before && i == 0 });
    }
}

/// QSize::scaled with Qt::KeepAspectRatio into a `max` square: the size the engine is given when
/// a side is above its MaxImageDimension.
pub(crate) fn fit(w: u32, h: u32, max: u32) -> (u32, u32) {
    if w <= max && h <= max {
        return (w, h);
    }
    let rw = (u64::from(max) * u64::from(w) / u64::from(h.max(1))) as u32;
    let size = if rw <= max { (rw, max) } else { (max, (u64::from(max) * u64::from(h) / u64::from(w.max(1))) as u32) };
    (size.0.max(1), size.1.max(1))
}

/// A word box of the deskewed picture back on the capture: rotated `angle` degrees clockwise
/// about the center of the `size` picture the engine read, bounded, scaled by `scale` and
/// widened to whole pixels (QTransform::mapRect, then QRectF::toAlignedRect).
pub(crate) fn on_capture(rect: [f64; 4], angle: Option<f64>, size: (u32, u32), scale: (f64, f64)) -> [i32; 4] {
    let [x, y, w, h] = rect;
    let (mut x0, mut y0, mut x1, mut y1) = (x, y, x + w, y + h);
    if let Some(angle) = angle {
        let (sin, cos) = angle.to_radians().sin_cos();
        let (cx, cy) = (f64::from(size.0) / 2., f64::from(size.1) / 2.);
        let corners = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)].map(|(px, py)| {
            let (dx, dy) = (px - cx, py - cy);
            (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
        });
        x0 = corners.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
        x1 = corners.iter().map(|c| c.0).fold(f64::NEG_INFINITY, f64::max);
        y0 = corners.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
        y1 = corners.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max);
    }
    let (left, top) = ((x0 * scale.0).floor() as i32, (y0 * scale.1).floor() as i32);
    [left, top, (x1 * scale.0).ceil() as i32 - left, (y1 * scale.1).ceil() as i32 - top]
}

#[cfg(windows)]
mod sys {
    use super::{fit, on_capture, word_glyphs};
    use crate::OcrWord;
    use image::RgbaImage;
    use std::sync::OnceLock;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::Buffer;
    use windows::Win32::System::WinRT::{IBufferByteAccess, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    use windows::core::{Error, Interface};

    // Joins the multithreaded apartment for one recognition and leaves it again. Declared before
    // every WinRT object, so it is dropped (and the apartment left) after them all.
    struct Apartment;

    impl Apartment {
        fn join() -> Result<Apartment, Error> {
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map(|()| Apartment)
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }

    fn hresult(e: &Error) -> String {
        format!("0x{:08x}", e.code().0 as u32)
    }

    // A thread of its own: the caller's may sit in a single-threaded apartment, where
    // RoInitialize fails and blocking on an async operation is not allowed.
    fn apart<T: Send>(run: impl FnOnce() -> T + Send) -> Option<T> {
        std::thread::scope(|s| s.spawn(run).join().ok())
    }

    /// WindowsOcr::usable: an OCR language is installed for one of the user's Windows languages.
    /// Probed once per process, as the original does, so installing one shows after a restart.
    pub fn usable() -> bool {
        static USABLE: OnceLock<bool> = OnceLock::new();
        *USABLE.get_or_init(|| {
            apart(|| {
                let Ok(_apartment) = Apartment::join() else { return false };
                OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
            })
            .unwrap_or(false)
        })
    }

    /// WindowsOcr::recognize: the text and, with `boxes`, the glyphs of `image`. `Err` says why
    /// the engine cannot run here; the caller then falls back to Tesseract.
    pub fn recognize(image: &RgbaImage, boxes: bool) -> Result<(String, Vec<OcrWord>), String> {
        apart(|| read(image, boxes)).unwrap_or_else(|| Err("the recognition thread panicked".into()))
    }

    fn read(image: &RgbaImage, boxes: bool) -> Result<(String, Vec<OcrWord>), String> {
        let (w, h) = image.dimensions();
        if w == 0 || h == 0 {
            return Err("no image".into());
        }
        let _apartment = Apartment::join().map_err(|e| format!("RoInitialize failed: {}", hresult(&e)))?;
        // An empty error (no failure code) is the null the call returns when none of the user's
        // profile languages has OCR installed.
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| {
            if e.code().is_ok() { "no Windows OCR language is installed for the user's languages".to_owned() } else { failure(e) }
        })?;
        winrt(&engine, image, boxes).map_err(failure)
    }

    fn failure(e: Error) -> String {
        format!("{} {}", hresult(&e), e.message())
    }

    fn winrt(engine: &OcrEngine, image: &RgbaImage, boxes: bool) -> Result<(String, Vec<OcrWord>), Error> {
        let (w, h) = image.dimensions();
        // The engine refuses a side above MaxImageDimension, so a larger capture is scaled down
        // and the boxes are mapped back.
        let (sw, sh) = fit(w, h, OcrEngine::MaxImageDimension()?);
        let scaled;
        let pixels = if (sw, sh) == (w, h) {
            image
        } else {
            scaled = image::imageops::resize(image, sw, sh, image::imageops::FilterType::Triangle);
            &scaled
        };
        let scale = (f64::from(w) / f64::from(sw), f64::from(h) / f64::from(sh));

        // Bgra8 premultiplied, rows tightly packed.
        let bytes = sw * sh * 4;
        let buffer = Buffer::Create(bytes)?;
        // The buffer's own memory, `bytes` long by the capacity just asked for.
        let out = unsafe { std::slice::from_raw_parts_mut(buffer.cast::<IBufferByteAccess>()?.Buffer()?, bytes as usize) };
        for (to, from) in out.chunks_exact_mut(4).zip(pixels.pixels()) {
            let [r, g, b, a] = from.0;
            let pre = |c: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
            to.copy_from_slice(&[pre(b), pre(g), pre(r), a]);
        }
        buffer.SetLength(bytes)?;
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, sw as i32, sh as i32, BitmapAlphaMode::Premultiplied)?;

        // ponytail: waits for the end, the port's recognition has no cancel flag; poll and Cancel() when it gets one.
        let result = engine.RecognizeAsync(&bitmap)?.join()?;

        // Word boxes of tilted text are in the deskewed picture.
        let angle = result.TextAngle().and_then(|a| a.Value()).ok();
        let (mut lines, mut glyphs) = (Vec::new(), Vec::new());
        for (line_no, line) in (&result.Lines()?).into_iter().enumerate() {
            lines.push(line.Text()?.to_string_lossy());
            if !boxes {
                continue;
            }
            for (i, word) in (&line.Words()?).into_iter().enumerate() {
                let r = word.BoundingRect()?;
                let rect = on_capture([r.X.into(), r.Y.into(), r.Width.into(), r.Height.into()], angle, (sw, sh), scale);
                word_glyphs(&mut glyphs, rect, &word.Text()?.to_string_lossy(), line_no as i32, i > 0);
            }
        }
        Ok((lines.join("\n").trim().to_owned(), glyphs))
    }
}

#[cfg(windows)]
pub use sys::{recognize, usable};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_box_is_cut_into_one_slice_a_grapheme() {
        let mut out = Vec::new();
        word_glyphs(&mut out, [10, 5, 30, 12], "abc", 2, true);
        assert_eq!(out.iter().map(|g| (g.rect, g.text.as_str(), g.line, g.space_before)).collect::<Vec<_>>(), [
            ([10, 5, 10, 12], "a", 2, true),
            ([20, 5, 10, 12], "b", 2, false),
            ([30, 5, 10, 12], "c", 2, false),
        ]);

        // Right to left: the first letter takes the rightmost slice. A combining mark stays with its letter.
        out.clear();
        word_glyphs(&mut out, [0, 0, 20, 8], "\u{5e9}\u{5b8}\u{5dc}", 0, false);
        assert_eq!(out.iter().map(|g| (g.rect, g.text.as_str())).collect::<Vec<_>>(), [([10, 0, 10, 8], "\u{5e9}\u{5b8}"), ([0, 0, 10, 8], "\u{5dc}")]);

        // More letters than pixels: every slice is still a pixel wide. No text or no box: nothing.
        out.clear();
        word_glyphs(&mut out, [4, 0, 2, 8], "abcd", 0, false);
        assert_eq!(out.iter().map(|g| (g.rect[0], g.rect[2])).collect::<Vec<_>>(), [(4, 1), (4, 1), (5, 1), (5, 1)]);
        out.clear();
        word_glyphs(&mut out, [0, 0, 20, 8], "", 0, false);
        word_glyphs(&mut out, [0, 0, 0, 8], "a", 0, false);
        assert!(out.is_empty());
    }

    #[test]
    fn a_large_capture_is_fitted_and_its_boxes_mapped_back() {
        assert_eq!(fit(800, 600, 2600), (800, 600));
        assert_eq!(fit(5200, 1300, 2600), (2600, 650));
        assert_eq!(fit(1300, 5200, 2600), (650, 2600));
        assert_eq!(fit(100_000, 1, 2600), (2600, 1));

        // Straight text: scaled by the fit and widened to whole pixels.
        assert_eq!(on_capture([10.2, 20.6, 30.1, 10.2], None, (2600, 650), (2., 2.)), [20, 41, 61, 21]);
        // A quarter turn clockwise about the center of a 100x100 picture: (10,20 30x10) lands on
        // (70,10 10x30), widened by the pixel the sine's rounding error spills into.
        let turned = on_capture([10., 20., 30., 10.], Some(90.), (100, 100), (1., 1.));
        let [l, t, r, b] = [turned[0], turned[1], turned[0] + turned[2], turned[1] + turned[3]];
        assert!((69..=70).contains(&l) && (9..=10).contains(&t) && (80..=81).contains(&r) && (40..=41).contains(&b), "{turned:?}");
    }
}
