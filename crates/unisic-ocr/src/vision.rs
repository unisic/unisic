//! Apple Vision on macOS: the system's text recognizer (macOS 10.15+) and its subject mask, the
//! "lift subject" model of macOS 14+. Both ship with the system, so nothing is bundled or fetched.

use crate::OcrWord;
use image::RgbaImage;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyClass;
use objc2::{AnyThread, msg_send, sel};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSObjectProtocol, NSRange};
use objc2_vision::{
    VNGenerateForegroundInstanceMaskRequest, VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizedText, VNRectangleObservation, VNRequest,
    VNRequestTextRecognitionLevel,
};

// kCVPixelFormatType_OneComponent32Float, 'L00f': what the scaled mask comes as.
const MASK_FORMAT: u32 = u32::from_be_bytes(*b"L00f");

fn message(e: Retained<NSError>) -> String {
    e.localizedDescription().to_string()
}

// Vision decodes the picture itself (CIImage imageWithData), so a BMP of the pixels is all it
// needs: no CGImage to build by hand.
fn handler(image: &RgbaImage) -> Result<Retained<VNImageRequestHandler>, String> {
    let mut bmp = Vec::with_capacity(image.as_raw().len() + 138);
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
        .map_err(|e| e.to_string())?;
    let data = NSData::with_bytes(&bmp);
    Ok(VNImageRequestHandler::initWithData_options(VNImageRequestHandler::alloc(), &data, &NSDictionary::new()))
}

fn perform(handler: &VNImageRequestHandler, request: &VNRequest) -> Result<(), String> {
    handler.performRequests_error(&NSArray::from_slice(&[request])).map_err(message)
}

/// The text and its glyphs in reading order, lines top to bottom, as PaddleOCR returns them.
pub fn recognize(image: &RgbaImage) -> Result<(String, Vec<OcrWord>), String> {
    let (w, h) = (image.width() as f64, image.height() as f64);
    autoreleasepool(|_| {
        let handler = handler(image)?;
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(true);
        // macOS 13+; before it the default languages read.
        if request.respondsToSelector(sel!(setAutomaticallyDetectsLanguage:)) {
            request.setAutomaticallyDetectsLanguage(true);
        }
        perform(&handler, &request)?;
        // Normalized, origin bottom left, to image pixels from the top left.
        let to_px = |b: objc2_core_foundation::CGRect| {
            let (x, y) = (b.origin.x * w, (1. - b.origin.y - b.size.height) * h);
            [x.round() as i32, y.round() as i32, (b.size.width * w).round() as i32, (b.size.height * h).round() as i32]
        };
        let mut lines: Vec<([i32; 4], Retained<VNRecognizedText>)> = request
            .results()
            .into_iter()
            .flatten()
            .filter_map(|line| Some((to_px(unsafe { line.boundingBox() }), line.topCandidates(1).firstObject()?)))
            .collect();
        // Vision's order is its own; rows by their top, then left to right.
        lines.sort_by_key(|(r, _)| (r[1] + r[3] / 2, r[0]));
        let mut text = String::new();
        let mut glyphs = Vec::new();
        for (row, (rect, candidate)) in lines.iter().enumerate() {
            let line = candidate.string().to_string();
            let confidence = candidate.confidence() * 100.;
            let count = line.chars().filter(|c| !c.is_whitespace()).count().max(1);
            let (mut at, mut nth, mut space) = (0, 0, false);
            for c in line.chars() {
                let units = c.len_utf16();
                if c.is_whitespace() {
                    (at, space) = (at + units, true);
                    continue;
                }
                let range = NSRange::new(at, units);
                let found: Result<Retained<VNRectangleObservation>, Retained<NSError>> = unsafe { msg_send![&**candidate, boundingBoxForRange: range, error: _] };
                // ponytail: an even share of the line where Vision has no box for a glyph.
                let cell = match found {
                    Ok(b) => to_px(unsafe { b.boundingBox() }),
                    Err(_) => [rect[0] + rect[2] * nth as i32 / count as i32, rect[1], (rect[2] / count as i32).max(1), rect[3]],
                };
                glyphs.push(OcrWord { rect: cell, text: c.to_string(), line: row as i32, confidence, space_before: space });
                (at, nth, space) = (at + units, nth + 1, false);
            }
            if row > 0 {
                text.push('\n');
            }
            text.push_str(&line);
        }
        Ok((text, glyphs))
    })
}

/// macOS 14+: the class is looked up, as calling it where it is missing would abort.
pub fn subject_mask_available() -> bool {
    AnyClass::get(c"VNGenerateForegroundInstanceMaskRequest").is_some()
}

/// The picture with everything but its subjects made transparent, at full size.
pub fn remove(image: &RgbaImage) -> Result<RgbaImage, String> {
    autoreleasepool(|_| {
        let handler = handler(image)?;
        let request = unsafe { VNGenerateForegroundInstanceMaskRequest::new() };
        perform(&handler, &request)?;
        let found = unsafe { request.results() }.and_then(|r| r.firstObject()).ok_or("no subject found")?;
        let mask = unsafe { found.generateScaledMaskForImageForInstances_fromRequestHandler_error(&found.allInstances(), &handler) }.map_err(message)?;
        apply(image, &mask)
    })
}

fn apply(image: &RgbaImage, mask: &CVPixelBuffer) -> Result<RgbaImage, String> {
    let (mw, mh) = (CVPixelBufferGetWidth(mask), CVPixelBufferGetHeight(mask));
    if CVPixelBufferGetPixelFormatType(mask) != MASK_FORMAT || mw == 0 || mh == 0 {
        return Err("unexpected mask format".into());
    }
    if unsafe { CVPixelBufferLockBaseAddress(mask, CVPixelBufferLockFlags::ReadOnly) } != 0 {
        return Err("cannot read the mask".into());
    }
    let (base, stride) = (CVPixelBufferGetBaseAddress(mask) as *const u8, CVPixelBufferGetBytesPerRow(mask));
    let mut out = image.clone();
    let (w, h) = out.dimensions();
    if !base.is_null() {
        for (x, y, p) in out.enumerate_pixels_mut() {
            // The scaled mask is the image's size; nearest sampling covers a rounding difference.
            let (mx, my) = ((x as usize * mw / w as usize).min(mw - 1), (y as usize * mh / h as usize).min(mh - 1));
            // SAFETY: locked, and (mx, my) is inside the mw x mh buffer of 4-byte floats, `stride` a row.
            let m = unsafe { (base.add(my * stride + mx * 4) as *const f32).read_unaligned() };
            p[3] = (p[3] as f32 * m.clamp(0., 1.)).round() as u8;
        }
    }
    unsafe { CVPixelBufferUnlockBaseAddress(mask, CVPixelBufferLockFlags::ReadOnly) };
    if base.is_null() { Err("cannot read the mask".into()) } else { Ok(out) }
}

// UNISIC_VISION_IMAGE=shot.png cargo test -p unisic-ocr vision -- --ignored --nocapture
#[test]
#[ignore = "needs an image with text and a subject in UNISIC_VISION_IMAGE"]
fn vision_reads_and_cuts_out() {
    let path = std::env::var("UNISIC_VISION_IMAGE").expect("UNISIC_VISION_IMAGE");
    let image = image::open(&path).unwrap().to_rgba8();
    let (text, words) = recognize(&image).unwrap();
    println!("{text}\n{} glyph boxes", words.len());
    assert!(!text.is_empty() && !words.is_empty());
    let cut = remove(&image).unwrap();
    assert!(cut.pixels().any(|p| p[3] == 0) && cut.pixels().any(|p| p[3] == 255));
}
