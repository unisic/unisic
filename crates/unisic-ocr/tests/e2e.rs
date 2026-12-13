//! The whole pipeline on a rendered picture. Needs ONNX Runtime and a system font; without either
//! the test says so and passes.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use image::{Rgba, RgbaImage};

fn font() -> Option<FontVec> {
    let fc = std::process::Command::new("fc-match").args(["-f", "%{file}", "sans"]).output().ok();
    let fc = fc.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    ["/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf"]
        .map(String::from)
        .into_iter()
        .chain(fc)
        .find_map(|path| FontVec::try_from_vec(std::fs::read(path).ok()?).ok())
}

/// Draws black `text` and returns the ink's bounds: left, top, right, bottom (exclusive).
fn draw(img: &mut RgbaImage, font: &FontVec, text: &str, x: f32, baseline: f32, px: f32) -> [i32; 4] {
    let scaled = font.as_scaled(PxScale::from(px));
    let mut ink = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    let (mut caret, mut prev) = (x, None);
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        if let Some(prev) = prev {
            caret += scaled.kern(prev, id);
        }
        let glyph = id.with_scale_and_position(px, point(caret, baseline));
        caret += scaled.h_advance(id);
        prev = Some(id);
        let Some(outline) = font.outline_glyph(glyph) else { continue };
        let bounds = outline.px_bounds();
        outline.draw(|gx, gy, coverage| {
            let (x, y) = (bounds.min.x as i32 + gx as i32, bounds.min.y as i32 + gy as i32);
            if coverage < 0.05 || x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
                return;
            }
            let v = (255.0 * (1.0 - coverage.min(1.0))) as u8;
            let p = img.get_pixel_mut(x as u32, y as u32);
            *p = Rgba([p[0].min(v), p[1].min(v), p[2].min(v), 255]);
            ink = [ink[0].min(x), ink[1].min(y), ink[2].max(x + 1), ink[3].max(y + 1)];
        });
    }
    ink
}

/// The glyphs as a selection is copied: a newline between lines, a space where one was read.
fn joined(words: &[unisic_ocr::OcrWord]) -> String {
    let mut out = String::new();
    for (i, g) in words.iter().enumerate() {
        if i > 0 && g.line != words[i - 1].line {
            out.push('\n');
        } else if i > 0 && g.space_before {
            out.push(' ');
        }
        out.push_str(&g.text);
    }
    out
}

#[test]
fn reads_rendered_text() {
    if let Err(why) = unisic_ocr::paddle_usable() {
        println!("skipped: {why}");
        return;
    }
    let Some(font) = font() else {
        println!("skipped: no system font found");
        return;
    };
    let mut img = RgbaImage::from_pixel(640, 220, Rgba([255; 4]));
    let lines = ["Hello World 2024", "Unisic reads text"];
    let ink = [draw(&mut img, &font, lines[0], 40.0, 80.0, 36.0), draw(&mut img, &font, lines[1], 40.0, 160.0, 36.0)];

    let text = unisic_ocr::recognize(&img, &Default::default()).expect("recognize");
    println!("text: {text:?}");
    assert_eq!(text, lines.join("\n"));

    let words = unisic_ocr::recognize_boxes(&img, &Default::default()).expect("recognize_boxes");
    for g in &words {
        println!("{:?} line {} space {} conf {:.1} {:?}", g.text, g.line, g.space_before, g.confidence, g.rect);
    }
    assert_eq!(joined(&words), text);
    assert_eq!(words.iter().map(|g| g.line).max(), Some(1));

    // Each glyph sits inside its line's ink, give or take the detector's margin, and the glyphs
    // of a line run left to right.
    let slack = 6;
    for (i, g) in words.iter().enumerate() {
        let [l, t, r, b] = ink[g.line as usize];
        let [x, y, w, h] = g.rect;
        assert!(w >= 1 && h >= 1, "{g:?}");
        assert!(x >= l - slack && x + w <= r + slack, "{g:?} outside {l}..{r}");
        assert!(y >= t - slack && y + h <= b + slack, "{g:?} outside {t}..{b}");
        assert!(g.confidence >= 50.0 && g.confidence <= 100.0, "{g:?}");
        if i > 0 && words[i - 1].line == g.line {
            assert!(x >= words[i - 1].rect[0], "{g:?} left of its predecessor");
        } else {
            assert!(!g.space_before, "a line's first glyph has no space before it: {g:?}");
        }
    }
    let spaced: Vec<&str> = words.iter().filter(|g| g.space_before).map(|g| g.text.as_str()).collect();
    assert_eq!(spaced, ["W", "2", "r", "t"]);

    // A strip wider than 8:1 is read between black bands; its boxes map back past them.
    let (top, height) = (ink[0][1] as u32 - 8, 40);
    let strip = image::imageops::crop_imm(&img, 0, top, 640, height).to_image();
    let words = unisic_ocr::recognize_boxes(&strip, &Default::default()).expect("strip");
    assert_eq!(joined(&words), lines[0]);
    for g in &words {
        let [_, y, _, h] = g.rect;
        assert!(y >= 0 && y + h <= height as i32, "{g:?} outside the strip");
        assert!(y <= 8 + slack && y + h >= ink[0][3] - top as i32 - slack, "{g:?} misses the ink");
    }

    // Turned a quarter clockwise the line reads top to bottom: one box per glyph, stacked.
    let tall = image::imageops::rotate90(&image::imageops::crop_imm(&img, 0, top - 20, 320, height + 40).to_image());
    let words = unisic_ocr::recognize_boxes(&tall, &Default::default()).expect("tall");
    println!("tall: {:?}", words.iter().map(|g| (g.text.as_str(), g.rect)).collect::<Vec<_>>());
    assert_eq!(joined(&words), lines[0]);
    for pair in words.windows(2) {
        assert!(pair[1].rect[1] >= pair[0].rect[1], "{pair:?}");
        assert_eq!(pair[1].rect[0], pair[0].rect[0]);
    }
}

// Run as `ORT_DYLIB_PATH=/nonexistent/lib.so cargo test -p unisic-ocr`: a runtime that cannot be
// loaded is never a panic, and Tesseract reads instead (OcrEngines::effective).
#[test]
fn missing_runtime_means_tesseract() {
    let Some(path) = std::env::var_os("ORT_DYLIB_PATH").filter(|p| !std::path::Path::new(p).exists()) else {
        println!("skipped: ORT_DYLIB_PATH does not name a missing file");
        return;
    };
    let why = unisic_ocr::paddle_usable().expect_err("the runtime cannot load");
    println!("paddle_usable: {why}");
    assert!(why.starts_with("ONNX Runtime is not loaded"), "{why}");
    assert!(why.contains(&*path.to_string_lossy()), "{why}");
    assert_eq!(unisic_ocr::effective_engine("paddle"), "tesseract");
    let img = RgbaImage::from_pixel(64, 64, Rgba([255; 4]));
    let read = unisic_ocr::recognize_boxes(&img, &Default::default());
    println!("recognize_boxes: {read:?}");
    if unisic_ocr::tesseract::installed() {
        assert_eq!(read, Ok(Vec::new()));
    } else {
        assert_eq!(read, Err(unisic_ocr::tesseract::NOT_INSTALLED.into()));
    }
}

// The Tesseract engine with the packs found on the computer: the text, and glyph boxes that sit in
// the ink. Skipped without libtesseract or the English pack.
#[test]
fn tesseract_reads_rendered_text() {
    if !unisic_ocr::tesseract::installed() || !unisic_ocr::tesseract::detected_languages().split('+').any(|c| c == "eng") {
        println!("skipped: no Tesseract with the English pack");
        return;
    }
    let Some(font) = font() else {
        println!("skipped: no system font found");
        return;
    };
    let mut img = RgbaImage::from_pixel(640, 220, Rgba([255; 4]));
    let lines = ["Hello World 2024", "Unisic reads text"];
    let ink = [draw(&mut img, &font, lines[0], 40.0, 80.0, 36.0), draw(&mut img, &font, lines[1], 40.0, 160.0, 36.0)];
    for auto_language in [true, false] {
        let options = unisic_ocr::Options { engine: "tesseract".into(), auto_language, languages: "eng".into() };
        assert_eq!(unisic_ocr::recognize(&img, &options).as_deref(), Ok(lines.join("\n").as_str()));
        let words = unisic_ocr::recognize_boxes(&img, &options).expect("recognize_boxes");
        assert_eq!(joined(&words), lines.join("\n"));
        for g in &words {
            let [l, t, r, b] = ink[g.line as usize];
            let [x, y, w, h] = g.rect;
            assert!(x >= l - 2 && x + w <= r + 2 && y >= t - 2 && y + h <= b + 2, "{g:?} outside {:?}", ink[g.line as usize]);
            assert!(g.confidence > 50.0, "{g:?}");
        }
    }
    // A pack that is not there is said by name.
    let options = unisic_ocr::Options { engine: "tesseract".into(), auto_language: false, languages: "xyz".into() };
    assert_eq!(
        unisic_ocr::recognize(&img, &options),
        Err("OCR language data for \"xyz\" not found. Install the Tesseract language packs".into())
    );
}
