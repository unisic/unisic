//! Text recognition for Unisic: PaddleOCR (PP-OCRv6 tiny) on an ONNX Runtime loaded at run time,
//! a barcode pass in front of it, and the sensitive-text finder Auto-redact uses.
//!
//! Everything here blocks; call it from a background thread.

pub mod paddle;
pub mod sensitive;

use image::RgbaImage;
use ort::environment::Environment;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// One recognized glyph (single symbol or letter), in reading order. `line` groups glyphs into
/// text lines and `space_before` marks a word boundary, so a copied range keeps its spacing.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrWord {
    /// Left, top, width, height in image pixels.
    pub rect: [i32; 4],
    /// The glyph, usually one character.
    pub text: String,
    /// 0-based text-line index.
    pub line: i32,
    /// 0..100: the line's recognition score times 100.
    pub confidence: f32,
    /// A space precedes this glyph.
    pub space_before: bool,
}

const DET_MODEL: &str = "PP-OCRv6_det_tiny.onnx";
const REC_MODEL: &str = "PP-OCRv6_rec_tiny.onnx";

// Found from the binary, as an AppImage or tarball sets no variable; UNISIC_GPUI_MODELS overrides
// it, and a debug build falls back to the crate's own copy so `cargo run` and the tests work.
fn model(file: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::var_os("UNISIC_GPUI_MODELS").filter(|d| !d.is_empty()) {
        dirs.push(dir.into());
    }
    if let Some(bin) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        dirs.push(bin.join("../share/unisic/models"));
        dirs.push(bin.join("share/unisic/models"));
    }
    #[cfg(debug_assertions)]
    dirs.push(concat!(env!("CARGO_MANIFEST_DIR"), "/models").into());
    dirs.into_iter().map(|d| d.join(file)).find(|p| p.is_file())
}

// ORT_DYLIB_PATH names the one library to use. Otherwise the soname upstream, Fedora, Arch and the
// Flatpak install, then the unversioned name.
fn runtime_candidates() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os("ORT_DYLIB_PATH").filter(|p| !p.is_empty()) {
        return vec![path.into()];
    }
    let names: &[&str] = if cfg!(windows) {
        &["onnxruntime.dll"]
    } else if cfg!(target_os = "macos") {
        &["libonnxruntime.1.dylib", "libonnxruntime.dylib"]
    } else {
        &["libonnxruntime.so.1", "libonnxruntime.so"]
    };
    names.iter().map(PathBuf::from).collect()
}

// dlopen()s ONNX Runtime once per process. ort refuses a library older than the API it was built
// for (1.20) with an error, so nothing is called on a runtime that cannot answer.
fn runtime() -> Result<&'static Environment, String> {
    static RUNTIME: OnceLock<Result<Environment, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            let mut why = String::new();
            for path in runtime_candidates() {
                match ort::init_from(&path) {
                    Ok(builder) => {
                        return builder
                            .with_name("unisic")
                            .with_telemetry(false)
                            .build()
                            .map_err(|e| format!("ONNX Runtime is not loaded ({e})"));
                    }
                    Err(ort::LoadDynamicError::BadVersion { version_str, .. }) => {
                        why = format!("ONNX Runtime {version_str} is too old, 1.{} or newer is needed", ort::MINOR_VERSION);
                    }
                    Err(e) if why.is_empty() => why = e.to_string(),
                    Err(_) => {}
                }
            }
            Err(format!("ONNX Runtime is not loaded ({why})"))
        })
        .as_ref()
        .map_err(String::clone)
}

fn setup() -> Result<(&'static Environment, PathBuf, PathBuf), String> {
    let env = runtime()?;
    let find = |file: &str| model(file).ok_or_else(|| format!("ONNX Runtime or the model is missing ({file} not found)"));
    Ok((env, find(DET_MODEL)?, find(REC_MODEL)?))
}

/// Whether PaddleOCR can run: ONNX Runtime loads and both model files are found. The error says
/// which one is missing. The runtime is probed once per process; the model files every call.
pub fn paddle_usable() -> Result<(), String> {
    setup().map(|_| ())
}

// The original falls back to Tesseract when PaddleOCR fails. Tesseract would be a system link
// dependency, so it is not in this port and the PaddleOCR failure is the error.
fn run_paddle(image: &RgbaImage) -> Result<(String, Vec<OcrWord>), String> {
    // Four threads: the original measured 107 ms a screenshot against 144 ms with every core and
    // 197 ms with one.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
    setup().and_then(|(env, det, rec)| paddle::recognize(env, &det, &rec, image, threads)).map_err(|why| {
        // Without this the failure would read as "No text found" and nobody would report it.
        format!("Text recognition failed (PaddleOCR: {why}). Please report this - Settings › General › Activity log has the details.")
    })
}

/// The text in `image`. A barcode in it wins: its payload is the result and nothing is recognized.
/// `Ok("")` means nothing was found; `Err` is a message for the user.
pub fn recognize(image: &RgbaImage) -> Result<String, String> {
    if image.width() == 0 || image.height() == 0 {
        return Err("No image to recognize".into());
    }
    // A QR (or other code) in the region means the user wants its payload; recognizing the code's
    // pixels yields garbage.
    if let Some(payload) = read_barcode(image) {
        return Ok(payload);
    }
    run_paddle(image).map(|(text, _)| text)
}

/// The glyphs in `image`, in reading order. No barcode pass: a payload has no glyph geometry.
pub fn recognize_boxes(image: &RgbaImage) -> Result<Vec<OcrWord>, String> {
    if image.width() == 0 || image.height() == 0 {
        return Err("No image to recognize".into());
    }
    run_paddle(image).map(|(_, glyphs)| glyphs)
}

/// The payload of the first barcode found in `image` (QR, Data Matrix, Aztec, PDF417, EAN/UPC,
/// Code 39/93/128, ITF, Codabar...), trimmed. `None` when there is none or it is empty.
pub fn read_barcode(image: &RgbaImage) -> Option<String> {
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    // Qt's qGray weights, which the original's Grayscale8 conversion uses.
    let luma: Vec<u8> = image.pixels().map(|p| ((p[0] as u32 * 11 + p[1] as u32 * 16 + p[2] as u32 * 5) / 32) as u8).collect();
    // The decoders see arbitrary screen pixels; a panic in one of them must not take the OCR run
    // (and its thread) with it.
    let found = std::panic::catch_unwind(move || {
        let mut hints = rxing::DecodeHints { TryHarder: Some(true), ..Default::default() };
        rxing::helpers::detect_in_luma_with_hints(luma, w, h, None, &mut hints)
    });
    let text = found.ok()?.ok()?.getText().trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rxing::Writer;

    fn qr(payload: &str) -> RgbaImage {
        let bits = rxing::MultiFormatWriter.encode(payload, &rxing::BarcodeFormat::QR_CODE, 0, 0).expect("encode");
        // Six pixels a module and a quiet zone around it.
        let (scale, quiet) = (6, 24);
        let mut img = RgbaImage::from_pixel(bits.getWidth() * scale + 2 * quiet, bits.getHeight() * scale + 2 * quiet, image::Rgba([255; 4]));
        for y in 0..bits.getHeight() * scale {
            for x in 0..bits.getWidth() * scale {
                if bits.get(x / scale, y / scale) {
                    img.put_pixel(x + quiet, y + quiet, image::Rgba([0, 0, 0, 255]));
                }
            }
        }
        img
    }

    #[test]
    fn barcode_payload_is_read_and_trimmed() {
        let img = qr("  https://unisic.example/s/Ab3?x=1 ");
        assert_eq!(read_barcode(&img).as_deref(), Some("https://unisic.example/s/Ab3?x=1"));
        // The text path returns the payload before any model runs, runtime or not.
        assert_eq!(recognize(&img).as_deref(), Ok("https://unisic.example/s/Ab3?x=1"));
    }

    #[test]
    fn no_barcode_in_a_blank_or_empty_picture() {
        assert_eq!(read_barcode(&RgbaImage::from_pixel(200, 120, image::Rgba([255; 4]))), None);
        assert_eq!(read_barcode(&RgbaImage::new(0, 0)), None);
    }

    #[test]
    fn empty_image_is_an_error() {
        assert_eq!(recognize(&RgbaImage::new(0, 0)), Err("No image to recognize".into()));
        assert_eq!(recognize_boxes(&RgbaImage::new(0, 5)), Err("No image to recognize".into()));
    }

    // A debug build finds the crate's own copy of the models (the original's
    // modelShipsWithTheBuild).
    #[cfg(debug_assertions)]
    #[test]
    fn model_ships_with_the_crate() {
        if std::env::var_os("UNISIC_GPUI_MODELS").is_some() {
            return;
        }
        assert!(model(DET_MODEL).is_some());
        let rec = model(REC_MODEL).expect("recognition model");
        assert_eq!(std::fs::metadata(rec).map(|m| m.len()).ok(), Some(4489813));
    }
}
