//! Text recognition for Unisic: PaddleOCR (PP-OCRv6 tiny) on an ONNX Runtime loaded at run time,
//! Tesseract as the other engine, a barcode pass in front of both, and the sensitive-text finder
//! Auto-redact uses.
//!
//! Everything here blocks; call it from a background thread.

pub mod background;
pub mod paddle;
pub mod sensitive;
pub mod tesseract;
#[cfg(target_os = "macos")]
mod vision;

use image::RgbaImage;
use ort::environment::Environment;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use unisic_i18n::tr;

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

// Found from the binary, as an AppImage or tarball sets no variable; UNISIC_MODELS overrides
// it, and a debug build falls back to the crate's own copy so `cargo run` and the tests work.
fn model(file: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::var_os("UNISIC_MODELS").filter(|d| !d.is_empty()) {
        dirs.push(dir.into());
    }
    if let Some(bin) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        dirs.push(bin.join("../share/unisic/models"));
        dirs.push(bin.join("share/unisic/models"));
        // A macOS app bundle: Contents/MacOS/<bin> beside Contents/Resources.
        dirs.push(bin.join("../Resources/models"));
    }
    #[cfg(debug_assertions)]
    dirs.push(concat!(env!("CARGO_MANIFEST_DIR"), "/models").into());
    dirs.into_iter().map(|d| d.join(file)).find(|p| p.is_file())
}

// ORT_DYLIB_PATH names the one library to use. Otherwise the copy the background removal
// download unpacked, named outright so an older system runtime cannot shadow it; on Windows then
// the plain name, which can find Windows ML's older copy in System32. On Linux then the one an
// AppImage or tarball carries in <bin>/../lib, the soname upstream, Fedora, Arch and the Flatpak
// install, the unversioned name, and Debian's libonnxruntime.so.1.<minor>.
fn runtime_candidates() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os("ORT_DYLIB_PATH").filter(|p| !p.is_empty()) {
        return vec![path.into()];
    }
    if cfg!(target_os = "macos") {
        return ["libonnxruntime.1.dylib", "libonnxruntime.dylib", "/opt/homebrew/lib/libonnxruntime.dylib", "/usr/local/lib/libonnxruntime.dylib"].map(PathBuf::from).to_vec();
    }
    background::finish_delete();
    let mut paths: Vec<PathBuf> = background::downloaded_runtime().into_iter().collect();
    if cfg!(windows) {
        // Beside the exe by full path, so Windows ML's older copy in System32 never shadows it.
        if let Some(bin) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
            paths.push(bin.join("onnxruntime.dll"));
        }
        paths.push("onnxruntime.dll".into());
        return paths;
    }
    if let Some(bin) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        paths.push(bin.join("../lib").join(background::RUNTIME_FILE));
    }
    paths.extend(["libonnxruntime.so.1", "libonnxruntime.so"].map(PathBuf::from));
    let debian = PathBuf::from(format!("/usr/lib/{}-linux-gnu", std::env::consts::ARCH));
    let mut versioned: Vec<PathBuf> = std::fs::read_dir(debian)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("libonnxruntime.so.1.")))
        .collect();
    versioned.sort_by(|a, b| b.cmp(a));
    paths.extend(versioned);
    paths
}

/// The ONNX Runtime this process loaded, for good: ORT does not survive being unloaded.
struct Loaded {
    env: Environment,
    version: String,
}

struct Probe {
    loaded: Option<&'static Loaded>,
    /// Why nothing loaded: the first library's error, or the newest one too old for OCR.
    why: String,
}

// The version of the library at `path`, read the way ort reads it, before ort is given it.
fn version_of(path: &Path) -> Result<(libloading::Library, String), String> {
    // SAFETY: loading runs the library's initializers; ONNX Runtime's are safe to run and undo.
    // dlerror's text, which names the file, is the error's source.
    let lib = unsafe { libloading::Library::new(path) }.map_err(|e| std::error::Error::source(&e).map_or_else(|| e.to_string(), ToString::to_string))?;
    // SAFETY: OrtGetApiBase has this signature in every release, and GetVersionString returns a
    // static NUL-terminated string.
    let version = unsafe {
        let get = lib.get::<unsafe extern "system" fn() -> *const ort::sys::OrtApiBase>(b"OrtGetApiBase").map_err(|e| e.to_string())?;
        let base = get();
        if base.is_null() {
            return Err(format!("{} has no ONNX Runtime API", path.display()));
        }
        std::ffi::CStr::from_ptr(((*base).GetVersionString)()).to_string_lossy().into_owned()
    };
    Ok((lib, version))
}

/// "1.26.0" as (1, 26); anything unreadable as (0, 0).
fn minor(version: &str) -> (u32, u32) {
    let mut parts = version.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

// The first runtime new enough for background removal, else the first new enough for OCR, which
// ort refuses below the API it was built for (1.20). Nothing is called on one that cannot answer.
fn probe() -> Probe {
    let mut why = String::new();
    let mut ocr_only = None;
    let mut chosen = None;
    for path in runtime_candidates() {
        match version_of(&path) {
            Ok((lib, version)) if minor(&version) >= background::MIN_RUNTIME => {
                chosen = Some((path, lib, version));
                break;
            }
            Ok((lib, version)) if minor(&version) >= (1, ort::MINOR_VERSION) => {
                if ocr_only.is_none() {
                    ocr_only = Some((path, lib, version));
                }
            }
            Ok((_, version)) => why = format!("ONNX Runtime {version} is too old, 1.{} or newer is needed", ort::MINOR_VERSION),
            Err(e) if why.is_empty() => why = e,
            Err(_) => {}
        }
    }
    // The handle is held until ort has its own, so the library is not unloaded in between.
    let Some((path, _lib, version)) = chosen.or(ocr_only) else {
        return Probe { loaded: None, why };
    };
    let env = ort::init_from(&path).map_err(|e| e.to_string()).and_then(|b| b.with_name("unisic").with_telemetry(false).build().map_err(|e| e.to_string()));
    match env {
        Ok(env) => Probe { loaded: Some(Box::leak(Box::new(Loaded { env, version }))), why: String::new() },
        Err(why) => Probe { loaded: None, why },
    }
}

static PROBE: Mutex<Option<Probe>> = Mutex::new(None);

// dlopen()s ONNX Runtime on first use. A probe that found nothing stands until `reprobe`.
fn runtime() -> Result<&'static Loaded, String> {
    let mut probe = PROBE.lock().unwrap_or_else(PoisonError::into_inner);
    let probe = probe.get_or_insert_with(self::probe);
    probe.loaded.ok_or_else(|| format!("ONNX Runtime is not loaded ({})", probe.why))
}

/// Looks again on the next use when nothing loaded yet; a loaded runtime stays until exit.
fn reprobe() {
    let mut probe = PROBE.lock().unwrap_or_else(PoisonError::into_inner);
    if probe.as_ref().is_some_and(|p| p.loaded.is_none()) {
        *probe = None;
    }
}

fn setup() -> Result<(&'static Environment, PathBuf, PathBuf), String> {
    let env = &runtime()?.env;
    let find = |file: &str| model(file).ok_or_else(|| format!("ONNX Runtime or the model is missing ({file} not found)"));
    Ok((env, find(DET_MODEL)?, find(REC_MODEL)?))
}

/// Whether PaddleOCR can run: ONNX Runtime loads and both model files are found. The error says
/// which one is missing. The runtime is probed once per process; the model files every call.
pub fn paddle_usable() -> Result<(), String> {
    setup().map(|_| ())
}

/// Windows and the Flatpak carry PaddleOCR's runtime and models, and no Tesseract.
pub fn paddle_only() -> bool {
    cfg!(windows) || (cfg!(target_os = "linux") && std::env::var_os("FLATPAK_ID").is_some())
}

/// The engine a stored `ocrEngine` id runs (OcrEngines::resolve and effective): an id this build
/// cannot run means Tesseract, and so does "paddle" while ONNX Runtime or its model is missing.
/// The stored id stays, so the engine comes back once it can run. Where [`paddle_only`], any id,
/// "windows" of older settings included, is PaddleOCR, whose failure is then the message. macOS
/// has Apple Vision only.
pub fn effective_engine(id: &str) -> &'static str {
    match id {
        _ if cfg!(target_os = "macos") => "vision",
        _ if paddle_only() => "paddle",
        "paddle" if paddle_usable().is_ok() => "paddle",
        _ => "tesseract",
    }
}

/// What a recognition runs with: the settings `ocrEngine`, `ocrAutoLanguage` and `ocrLanguages`.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub engine: String,
    pub auto_language: bool,
    pub languages: String,
}

impl Default for Options {
    fn default() -> Self {
        Options { engine: "paddle".into(), auto_language: true, languages: "eng".into() }
    }
}

impl Options {
    // AppContext::effectiveOcrLanguages: automatic means every installed pack, the typed spec when
    // none is found (libtesseract may still know a tessdata dir of its own).
    fn tesseract_languages(&self) -> String {
        let found = if self.auto_language { tesseract::detected_languages() } else { String::new() };
        if found.is_empty() { self.languages.clone() } else { found }
    }
}

// Without this the failure would read as "No text found" and nobody would report it.
pub(crate) fn engine_failed(engine: &str, why: &str) -> String {
    unisic_i18n::arg(tr("Text recognition failed (%1: %2). Please report this - Settings › General › Activity log has the details."), &[&engine, &why])
}

// PaddleOCR when it is the engine, then Tesseract with that engine's failure
// standing in for an empty or failed read, as the original falls back.
fn run(image: &RgbaImage, options: &Options, boxes: bool) -> Result<(String, Vec<OcrWord>), String> {
    // Vision sets its own languages and always returns boxes.
    #[cfg(target_os = "macos")]
    let _ = (options, boxes);
    #[cfg(target_os = "macos")]
    return vision::recognize(image).map_err(|why| {
        eprintln!("unisic: OCR: Vision: {why}");
        engine_failed("Vision", &why)
    });
    #[allow(unreachable_code)]
    let mut failed = None;
    let engine = effective_engine(&options.engine);
    if engine == "paddle" {
        // Four threads: the original measured 107 ms a screenshot against 144 ms with every core
        // and 197 ms with one.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
        match setup().and_then(|(env, det, rec)| paddle::recognize(env, &det, &rec, image, threads)) {
            Ok(read) => return Ok(read),
            Err(why) => {
                eprintln!("unisic: OCR: PaddleOCR cannot run ({why}), using Tesseract");
                failed = Some(engine_failed("PaddleOCR", &why));
            }
        }
    }
    tesseract::read(image, &options.tesseract_languages(), options.auto_language, boxes, failed)
}

/// The text in `image`. A barcode in it wins: its payload is the result and nothing is recognized.
/// `Ok("")` means nothing was found; `Err` is a message for the user.
pub fn recognize(image: &RgbaImage, options: &Options) -> Result<String, String> {
    if image.width() == 0 || image.height() == 0 {
        return Err(tr("No image to recognize").into());
    }
    // A QR (or other code) in the region means the user wants its payload; recognizing the code's
    // pixels yields garbage.
    if let Some(payload) = read_barcode(image) {
        return Ok(payload);
    }
    run(image, options, false).map(|(text, _)| text)
}

/// The glyphs in `image`, in reading order. No barcode pass: a payload has no glyph geometry.
pub fn recognize_boxes(image: &RgbaImage, options: &Options) -> Result<Vec<OcrWord>, String> {
    if image.width() == 0 || image.height() == 0 {
        return Err(tr("No image to recognize").into());
    }
    run(image, options, true).map(|(_, glyphs)| glyphs)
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
        assert_eq!(recognize(&img, &Options::default()).as_deref(), Ok("https://unisic.example/s/Ab3?x=1"));
    }

    #[test]
    fn no_barcode_in_a_blank_or_empty_picture() {
        assert_eq!(read_barcode(&RgbaImage::from_pixel(200, 120, image::Rgba([255; 4]))), None);
        assert_eq!(read_barcode(&RgbaImage::new(0, 0)), None);
    }

    #[test]
    fn empty_image_is_an_error() {
        assert_eq!(recognize(&RgbaImage::new(0, 0), &Options::default()), Err("No image to recognize".into()));
        assert_eq!(recognize_boxes(&RgbaImage::new(0, 5), &Options::default()), Err("No image to recognize".into()));
    }

    // A debug build finds the crate's own copy of the models (the original's
    // modelShipsWithTheBuild).
    #[cfg(debug_assertions)]
    #[test]
    fn model_ships_with_the_crate() {
        if std::env::var_os("UNISIC_MODELS").is_some() {
            return;
        }
        assert!(model(DET_MODEL).is_some());
        let rec = model(REC_MODEL).expect("recognition model");
        assert_eq!(std::fs::metadata(rec).map(|m| m.len()).ok(), Some(4489813));
    }
}
