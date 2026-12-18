//! Tesseract, the engine for the scripts PaddleOCR cannot read (OcrEngine.cpp's Tesseract half).
//! The original links libtesseract; here it is dlopen()ed through its C API, so a system without
//! it still runs PaddleOCR.

use crate::{OcrWord, engine_failed};
use image::RgbaImage;
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Said when libtesseract does not load, in Settings and as the OCR error.
pub const NOT_INSTALLED: &str = "Tesseract is not installed, so OCR can't recognize anything with it yet. Install it, e.g. “tesseract”.";

// tesseract::PageSegMode and PageIteratorLevel.
const PSM_OSD_ONLY: c_int = 0;
const PSM_SPARSE_TEXT: c_int = 11;
const RIL_TEXTLINE: c_int = 2;
const RIL_WORD: c_int = 3;
const RIL_SYMBOL: c_int = 4;

type Handle = *mut c_void;

struct Api {
    create: unsafe extern "C" fn() -> Handle,
    delete: unsafe extern "C" fn(Handle),
    init: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    set_image: unsafe extern "C" fn(Handle, *const u8, c_int, c_int, c_int, c_int),
    set_resolution: unsafe extern "C" fn(Handle, c_int),
    set_mode: unsafe extern "C" fn(Handle, c_int),
    recognize: unsafe extern "C" fn(Handle, Handle) -> c_int,
    text: unsafe extern "C" fn(Handle) -> *mut c_char,
    delete_text: unsafe extern "C" fn(*const c_char),
    iterator: unsafe extern "C" fn(Handle) -> Handle,
    detect: unsafe extern "C" fn(Handle, *mut c_int, *mut f32, *mut *const c_char, *mut f32) -> c_int,
    end: unsafe extern "C" fn(Handle),
    it_delete: unsafe extern "C" fn(Handle),
    it_page: unsafe extern "C" fn(Handle) -> Handle,
    it_text: unsafe extern "C" fn(Handle, c_int) -> *mut c_char,
    it_confidence: unsafe extern "C" fn(Handle, c_int) -> f32,
    it_next: unsafe extern "C" fn(Handle, c_int) -> c_int,
    page_begins: unsafe extern "C" fn(Handle, c_int) -> c_int,
    page_box: unsafe extern "C" fn(Handle, c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_int) -> c_int,
    _lib: Library,
}

// Fedora and Arch name the library after 5.x's minor version, Debian after the major one;
// Ubuntu 22.04 still has 4.x, whose C API is the same.
fn load() -> Result<Api, String> {
    #[cfg(not(target_os = "macos"))]
    let names = ["libtesseract.so.5", "libtesseract.so.5.5", "libtesseract.so.5.4", "libtesseract.so.5.3", "libtesseract.so.4", "libtesseract.so"];
    // Homebrew's prefix is not on the loader's path: Apple silicon, then Intel.
    #[cfg(target_os = "macos")]
    let names = ["/opt/homebrew/lib/libtesseract.5.dylib", "/opt/homebrew/lib/libtesseract.dylib", "/usr/local/lib/libtesseract.5.dylib", "libtesseract.dylib"];
    // SAFETY: libtesseract runs no code on load that depends on us.
    let lib = names.into_iter().find_map(|n| unsafe { Library::new(n) }.ok()).ok_or_else(|| "libtesseract not found".to_owned())?;
    // SAFETY: the types are the C API's (tesseract/capi.h), unchanged since 4.0.
    unsafe {
        macro_rules! f {
            ($name:literal) => {
                *lib.get(concat!($name, "\0").as_bytes()).map_err(|e| e.to_string())?
            };
        }
        Ok(Api {
            create: f!("TessBaseAPICreate"),
            delete: f!("TessBaseAPIDelete"),
            init: f!("TessBaseAPIInit3"),
            set_image: f!("TessBaseAPISetImage"),
            set_resolution: f!("TessBaseAPISetSourceResolution"),
            set_mode: f!("TessBaseAPISetPageSegMode"),
            recognize: f!("TessBaseAPIRecognize"),
            text: f!("TessBaseAPIGetUTF8Text"),
            delete_text: f!("TessDeleteText"),
            iterator: f!("TessBaseAPIGetIterator"),
            detect: f!("TessBaseAPIDetectOrientationScript"),
            end: f!("TessBaseAPIEnd"),
            it_delete: f!("TessResultIteratorDelete"),
            it_page: f!("TessResultIteratorGetPageIteratorConst"),
            it_text: f!("TessResultIteratorGetUTF8Text"),
            it_confidence: f!("TessResultIteratorConfidence"),
            it_next: f!("TessResultIteratorNext"),
            page_begins: f!("TessPageIteratorIsAtBeginningOf"),
            page_box: f!("TessPageIteratorBoundingBox"),
            _lib: lib,
        })
    }
}

fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(load).as_ref().map_err(Clone::clone)
}

/// Whether libtesseract loads.
pub fn installed() -> bool {
    api().is_ok()
}

// One TessBaseAPI, ended and deleted when dropped. A fresh one per call keeps this reentrant.
struct Base(&'static Api, Handle);

impl Base {
    fn new(api: &'static Api) -> Self {
        // SAFETY: a plain constructor.
        Base(api, unsafe { (api.create)() })
    }

    fn init(&self, dir: Option<&str>, langs: &str) -> bool {
        let (Ok(dir), Ok(langs)) = (dir.map(CString::new).transpose(), CString::new(langs)) else { return false };
        // SAFETY: both strings outlive the call; a null datapath is Tesseract's own default.
        unsafe { (self.0.init)(self.1, dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()), langs.as_ptr()) == 0 }
    }

    // Tesseract copies the pixels, so they need not outlive the call.
    fn set_image(&self, pixels: &[u8], width: u32, height: u32, bytes: u32) {
        // SAFETY: `pixels` holds width * height * bytes bytes, rows packed.
        unsafe {
            (self.0.set_image)(self.1, pixels.as_ptr(), width as c_int, height as c_int, bytes as c_int, (width * bytes) as c_int);
            // Screenshots have no DPI; this also silences Tesseract's warning about it.
            (self.0.set_resolution)(self.1, 96);
        }
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        // SAFETY: the handle came from TessBaseAPICreate and is not used after this.
        unsafe {
            (self.0.end)(self.1);
            (self.0.delete)(self.1);
        }
    }
}

// Takes a string Tesseract allocated.
fn owned(api: &Api, text: *mut c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated string from Tesseract, freed once here.
    let s = unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned();
    unsafe { (api.delete_text)(text) };
    Some(s)
}

// The tessdata directories the loader consults. TESSDATA_PREFIX, when set, is the only one:
// naming packs from the distro dirs there would name packs Init then refuses to load. The
// AppImage and tarball carry eng/pol/osd in <bin>/../share/tessdata, appended, not set as the
// prefix, so the host's own packs still count.
fn tessdata_dirs() -> Vec<PathBuf> {
    if let Some(prefix) = std::env::var_os("TESSDATA_PREFIX").filter(|p| !p.is_empty()) {
        return vec![PathBuf::from(&prefix), Path::new(&prefix).join("tessdata")];
    }
    // The last two are Homebrew's, on Apple silicon and on Intel.
    ["/usr/share/tesseract/tessdata", "/usr/share/tessdata", "/usr/share/tesseract-ocr/5/tessdata", "/usr/share/tesseract-ocr/4.00/tessdata", "/opt/homebrew/share/tessdata", "/usr/local/share/tessdata"]
        .into_iter()
        .map(PathBuf::from)
        .chain(std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.join("share/tessdata"))))
        .collect()
}

fn tessdata_dir_with(code: &str) -> Option<PathBuf> {
    tessdata_dirs().into_iter().find(|d| d.join(format!("{code}.traineddata")).is_file())
}

/// OcrEngine::scriptDetectionAvailable: the osd pack is installed.
pub fn script_detection_available() -> bool {
    tessdata_dir_with("osd").is_some()
}

/// Every installed language pack, joined with "+" and English first (Tesseract weights the first
/// most), from the first tessdata dir that has any. "" when there is none. osd (script detection)
/// and equ (maths) are not text languages.
pub fn detected_languages() -> String {
    for dir in tessdata_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut langs: Vec<String> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "traineddata"))
            .filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned()))
            .filter(|code| !code.is_empty() && code != "osd" && code != "equ")
            .collect();
        if langs.is_empty() {
            continue;
        }
        langs.sort();
        if let Some(at) = langs.iter().position(|c| c == "eng") {
            let eng = langs.remove(at);
            langs.insert(0, eng);
        }
        return langs.join("+");
    }
    String::new()
}

// The packs that write each non-Latin script OSD can name. Latin and its kin are what is left.
const SCRIPTS: &[(&str, &[&str])] = &[
    ("Arabic", &["ara", "fas", "urd", "pus", "uig", "snd", "ckb"]),
    ("Hebrew", &["heb", "yid"]),
    ("Han", &["chi_sim", "chi_tra", "chi_sim_vert", "chi_tra_vert"]),
    ("Japanese", &["jpn", "jpn_vert"]),
    ("Katakana", &["jpn", "jpn_vert"]),
    ("Hiragana", &["jpn", "jpn_vert"]),
    ("Hangul", &["kor", "kor_vert"]),
    ("Hangul_vert", &["kor", "kor_vert"]),
    ("Devanagari", &["hin", "mar", "san", "nep"]),
    ("Bengali", &["ben", "asm"]),
    ("Tamil", &["tam"]),
    ("Telugu", &["tel"]),
    ("Kannada", &["kan"]),
    ("Malayalam", &["mal"]),
    ("Gujarati", &["guj"]),
    ("Gurmukhi", &["pan"]),
    ("Thai", &["tha"]),
    ("Lao", &["lao"]),
    ("Khmer", &["khm"]),
    ("Myanmar", &["mya"]),
    ("Sinhala", &["sin"]),
    ("Tibetan", &["bod"]),
    ("Greek", &["ell", "grc"]),
    ("Cyrillic", &["rus", "ukr", "bul", "srp", "mkd", "bel", "kaz", "kir", "mon", "tgk"]),
    ("Georgian", &["kat"]),
    ("Armenian", &["hye"]),
    ("Ethiopic", &["amh", "tir"]),
];

/// The installed packs of `available` ("+"-joined) to read a picture OSD calls `script` with,
/// English first when installed. "" keeps them all: nothing fits, or the script is one OSD
/// confuses with Latin (Cyrillic and Greek share glyph shapes with it), where narrowing would read
/// a Latin page with the wrong pack.
pub fn languages_for_script(script: &str, available: &str) -> String {
    if ["Latin", "Cyrillic", "Greek", "Fraktur", "Fraktur_latin"].contains(&script) {
        return String::new();
    }
    let available: Vec<&str> = available.split('+').filter(|c| !c.is_empty()).collect();
    let mut picked: Vec<&str> = match SCRIPTS.iter().find(|(s, _)| *s == script) {
        Some((_, codes)) => codes.iter().copied().filter(|c| available.contains(c)).collect(),
        None => available.iter().copied().filter(|c| !SCRIPTS.iter().any(|(_, codes)| codes.contains(c))).collect(),
    };
    if picked.is_empty() {
        return String::new();
    }
    // Latin digits and addresses turn up in any script.
    picked.retain(|c| *c != "eng");
    if available.contains(&"eng") {
        picked.insert(0, "eng");
    }
    picked.join("+")
}

// The script OSD sees in `image`, narrowed to `available`'s packs for it; "" on any failure, so the
// caller loads them all.
fn script_languages(api: &'static Api, image: &RgbaImage, available: &str) -> String {
    let Some(dir) = tessdata_dir_with("osd") else { return String::new() };
    let base = Base::new(api);
    if !base.init(dir.to_str(), "osd") {
        return String::new();
    }
    base.set_image(image.as_raw(), image.width(), image.height(), 4);
    let (mut degrees, mut orient, mut name, mut confidence) = (0, 0f32, std::ptr::null(), 0f32);
    // SAFETY: out pointers to locals; the name is Tesseract's own, copied before the base goes.
    let script = unsafe {
        (api.set_mode)(base.1, PSM_OSD_ONLY);
        let ok = (api.detect)(base.1, &mut degrees, &mut orient, &mut name, &mut confidence) != 0;
        (ok && !name.is_null()).then(|| CStr::from_ptr(name).to_string_lossy().into_owned())
    };
    match script {
        Some(script) if confidence > 0. => languages_for_script(&script, available),
        _ => String::new(),
    }
}

// initTess: Tesseract's own default first (TESSDATA_PREFIX or the path it was built with), then
// each known dir unless the user pinned one.
fn init(base: &Base, langs: &str) -> bool {
    if base.init(None, langs) {
        return true;
    }
    if std::env::var_os("TESSDATA_PREFIX").is_some_and(|p| !p.is_empty()) {
        return false;
    }
    tessdata_dirs().iter().any(|d| d.is_dir() && base.init(d.to_str(), langs))
}

/// Grey (Qt's qGray), inverted wherever the mean of the 49-pixel square around a pixel is below
/// mid-grey, so light text on a dark panel reads dark on light like the rest. Tesseract's own
/// per-line inversion misses such panels once sparse mode cuts them into fragments.
pub fn normalize_polarity(image: &RgbaImage) -> Vec<u8> {
    const R: usize = 24;
    const WIN: usize = 2 * R + 1;
    let (w, h) = (image.width() as usize, image.height() as usize);
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let grey: Vec<u8> = image.pixels().map(|p| ((p[0] as u32 * 11 + p[1] as u32 * 16 + p[2] as u32 * 5) / 32) as u8).collect();
    let mut out = vec![0u8; w * h];
    // Each row's sums over [x-R, x+R] in a ring of WIN rows, and the column sums of the rows in it.
    let mut ring = vec![0u16; WIN * w];
    let mut col = vec![0u32; w];
    let row_sums = |y: usize, ring: &mut [u16], col: &mut [u32]| {
        let row = &grey[y * w..(y + 1) * w];
        let dst = &mut ring[(y % WIN) * w..(y % WIN + 1) * w];
        let mut run: u32 = row[..=R.min(w - 1)].iter().map(|&v| v as u32).sum();
        for x in 0..w {
            dst[x] = run as u16;
            col[x] += run;
            if x + R + 1 < w {
                run += row[x + R + 1] as u32;
            }
            if x >= R {
                run -= row[x - R] as u32;
            }
        }
    };
    for y in 0..=R.min(h - 1) {
        row_sums(y, &mut ring, &mut col);
    }
    for y in 0..h {
        let cy = ((y + R + 1).min(h) - y.saturating_sub(R)) as u32;
        for x in 0..w {
            let cx = ((x + R + 1).min(w) - x.saturating_sub(R)) as u32;
            let v = grey[y * w + x];
            out[y * w + x] = if col[x] < 128 * cx * cy { 255 - v } else { v };
        }
        if y >= R {
            let leave = (y - R) % WIN;
            for x in 0..w {
                col[x] -= ring[leave * w + x] as u32;
            }
        }
        if y + R + 1 < h {
            row_sums(y + R + 1, &mut ring, &mut col);
        }
    }
    out
}

/// Recognizes with `langs` ("+"-joined), narrowed to the detected script's packs when `auto`.
/// `failed` is the error of an engine that ran first and failed: it stands in for Tesseract's own
/// errors and for an empty result. `boxes` reads glyph by glyph for the editor; otherwise the text.
pub(crate) fn read(image: &RgbaImage, langs: &str, auto: bool, boxes: bool, failed: Option<String>) -> Result<(String, Vec<OcrWord>), String> {
    let fail = |why: String| Err(failed.clone().unwrap_or(why));
    let api = match api() {
        Ok(api) => api,
        Err(_) => return fail(unisic_i18n::tr(NOT_INSTALLED).into()),
    };
    let mut langs = langs.to_owned();
    if auto {
        let picked = script_languages(api, image, &langs);
        if !picked.is_empty() {
            langs = picked;
        }
    }
    let base = Base::new(api);
    if !init(&base, &langs) {
        return fail(unisic_i18n::arg(unisic_i18n::tr("OCR language data for \"%1\" not found. Install the Tesseract language packs"), &[&langs]));
    }
    // Sparse text, not one block, for the glyphs: a screenshot is a scatter of labels and cards, and
    // one block joins a sidebar and the column beside it into garbled lines.
    if boxes {
        base.set_image(&normalize_polarity(image), image.width(), image.height(), 1);
        // SAFETY: a live handle.
        unsafe { (api.set_mode)(base.1, PSM_SPARSE_TEXT) };
    } else {
        base.set_image(image.as_raw(), image.width(), image.height(), 4);
    }
    // SAFETY: a live handle and no monitor.
    if unsafe { (api.recognize)(base.1, std::ptr::null_mut()) } != 0 {
        return fail(engine_failed("Tesseract", "Recognize() failed"));
    }
    let (text, words) = if boxes { (String::new(), glyphs(api, &base)) } else {
        // SAFETY: a live handle.
        (owned(api, unsafe { (api.text)(base.1) }).unwrap_or_default().trim().to_owned(), Vec::new())
    };
    match failed {
        Some(why) if text.is_empty() && words.is_empty() => Err(why),
        _ => Ok((text, words)),
    }
}

// The recognized glyphs with their text line and whether a word starts at them.
fn glyphs(api: &'static Api, base: &Base) -> Vec<OcrWord> {
    let mut words = Vec::new();
    // SAFETY: a live handle; the iterator is deleted below and the page iterator is a view of it.
    let it = unsafe { (api.iterator)(base.1) };
    if it.is_null() {
        return words;
    }
    let page = unsafe { (api.it_page)(it) };
    let mut line = -1;
    loop {
        // SAFETY: `it` stays valid until deleted; out pointers to locals.
        unsafe {
            let line_start = (api.page_begins)(page, RIL_TEXTLINE) != 0;
            let word_start = (api.page_begins)(page, RIL_WORD) != 0;
            if line_start {
                line += 1;
            }
            let text = owned(api, (api.it_text)(it, RIL_SYMBOL)).unwrap_or_default();
            let (mut l, mut t, mut r, mut b) = (0, 0, 0, 0);
            if !text.trim().is_empty() && (api.page_box)(page, RIL_SYMBOL, &mut l, &mut t, &mut r, &mut b) != 0 {
                words.push(OcrWord {
                    // QRect(QPoint(l, t), QPoint(r, b)), as the original builds it.
                    rect: [l, t, r - l + 1, b - t + 1],
                    text,
                    line: line.max(0),
                    confidence: (api.it_confidence)(it, RIL_SYMBOL),
                    space_before: word_start && !line_start,
                });
            }
            if (api.it_next)(it, RIL_SYMBOL) == 0 {
                break;
            }
        }
    }
    unsafe { (api.it_delete)(it) };
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distinct_script_narrows_to_its_packs_with_english_first() {
        let all = "eng+ara+pol+jpn+rus";
        assert_eq!(languages_for_script("Arabic", all), "eng+ara");
        assert_eq!(languages_for_script("Japanese", all), "eng+jpn");
        // Latin, or a script with no table row, keeps what is not a known non-Latin pack.
        assert_eq!(languages_for_script("Vietnamese", all), "eng+pol");
        // Scripts OSD mistakes for Latin keep everything, as does a script with no pack.
        assert_eq!(languages_for_script("Cyrillic", all), "");
        assert_eq!(languages_for_script("Latin", all), "");
        assert_eq!(languages_for_script("Hangul", all), "");
        assert_eq!(languages_for_script("Arabic", "ara+fas"), "ara+fas");
    }

    #[test]
    fn a_dark_panel_turns_light_and_the_rest_stays() {
        let mut img = RgbaImage::from_pixel(160, 60, image::Rgba([255; 4]));
        for y in 0..60 {
            for x in 80..160 {
                img.put_pixel(x, y, image::Rgba([20, 20, 20, 255]));
            }
        }
        img.put_pixel(10, 10, image::Rgba([0, 0, 0, 255]));
        img.put_pixel(150, 30, image::Rgba([255; 4]));
        let out = normalize_polarity(&img);
        let at = |x: usize, y: usize| out[y * 160 + x];
        assert_eq!((at(5, 5), at(10, 10)), (255, 0));
        // 20 grey reads 235, the light glyph on it reads black.
        assert_eq!((at(155, 5), at(150, 30)), (235, 0));
        assert!(normalize_polarity(&RgbaImage::new(0, 0)).is_empty());
        assert_eq!(normalize_polarity(&RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]))), [255]);
    }

    #[test]
    fn installed_packs_are_listed_english_first_without_osd() {
        let dir = std::env::temp_dir().join(format!("unisic-tessdata-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for code in ["pol", "osd", "eng", "deu", "equ"] {
            std::fs::write(dir.join(format!("{code}.traineddata")), b"").unwrap();
        }
        // SAFETY: no other test in this crate reads TESSDATA_PREFIX.
        unsafe { std::env::set_var("TESSDATA_PREFIX", &dir) };
        let langs = detected_languages();
        unsafe { std::env::remove_var("TESSDATA_PREFIX") };
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(langs, "eng+deu+pol");
    }
}
