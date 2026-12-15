//! A glyph from the desktop's icon theme in the app's colour, after the system branch of
//! unisic-kit/src/theme/IconImageProvider.cpp.

use gpui::RenderImage;
use image::{Frame, RgbaImage, imageops};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};
use unisic_settings::icons;

/// Glyphs kept, by name, size and colour (the provider's m_cache). A full table answers
/// "not in the theme" for a new key, so the bundled glyph shows and nothing is dropped
/// or redrawn: about 45 tools in 2 colours fill a third of it.
const KEPT: usize = 256;

type Key = (String, u32, u32);
static GLYPHS: Mutex<Option<HashMap<Key, Option<Arc<RenderImage>>>>> = Mutex::new(None);

/// The theme's `name` at `side` px, flattened to `rgb` when it is a line glyph. A filled
/// icon comes in its own colours, but only when `bundled` says the app has no glyph of
/// that name; None is "draw the bundled glyph". The first ask for a key reads the theme
/// (unisic_settings::icons::find) and one icon file; later asks are a table hit.
pub fn glyph(name: &str, side: u32, rgb: u32, bundled: impl FnOnce() -> bool) -> Option<Arc<RenderImage>> {
    let mut kept = GLYPHS.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_with(HashMap::new);
    let key = (name.to_owned(), side, rgb);
    if let Some(hit) = kept.get(&key) {
        return hit.clone();
    }
    if kept.len() >= KEPT {
        return None;
    }
    let made = icons::find(name, side).and_then(|file| drawn(&file, side, rgb, bundled()));
    kept.insert(key, made.clone());
    made
}

fn drawn(file: &Path, side: u32, rgb: u32, bundled: bool) -> Option<Arc<RenderImage>> {
    let mut image = raster(file, side)?;
    if icons::tintable(&image) {
        icons::tint(&mut image, rgb);
    } else if bundled {
        return None;
    }
    // BGRA for gpui.
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([Frame::new(image)])))
}

/// The icon file fitted into `side` px, straight alpha. Reads at most 4 MB.
fn raster(file: &Path, side: u32) -> Option<RgbaImage> {
    let bytes = icons::read_up_to(file, 4 << 20);
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        let image = image::load_from_memory(&bytes).ok()?.into_rgba8();
        let scale = side as f32 / image.width().max(image.height()).max(1) as f32;
        let fit = |v: u32| ((v as f32 * scale).round() as u32).max(1);
        return Some(imageops::resize(&image, fit(image.width()), fit(image.height()), imageops::FilterType::Triangle));
    }
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(&bytes, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let scale = side as f32 / size.width().max(size.height());
    let (w, h) = (((size.width() * scale).round() as u32).max(1), ((size.height() * scale).round() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let rgba = pixmap.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    RgbaImage::from_raw(w, h, rgba.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_glyph_is_flattened_and_a_filled_icon_gives_way_to_the_bundled_one() {
        let dir = std::env::temp_dir().join(format!("unisic-sysicon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = |name: &str, body: &str| {
            let file = dir.join(name);
            std::fs::write(&file, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">{body}</svg>"#)).unwrap();
            file
        };
        let line = svg("line.svg", r#"<rect width="16" height="4" fill="black"/>"#);
        let filled = svg("filled.svg", r#"<rect width="16" height="12" fill="red"/>"#);

        // Flattened to the colour asked for, as BGRA, at the size asked for.
        let glyph = drawn(&line, 32, 0x102030, true).unwrap();
        assert_eq!((glyph.size(0).width.0, glyph.size(0).height.0), (32, 32));
        assert_eq!(glyph.as_bytes(0).unwrap()[..4], [0x30, 0x20, 0x10, 255]);
        // A filled body keeps its colours where the app has no glyph of its own.
        assert!(drawn(&filled, 32, 0x102030, true).is_none());
        assert_eq!(drawn(&filled, 32, 0x102030, false).unwrap().as_bytes(0).unwrap()[..4], [0, 0, 255, 255]);
        assert!(drawn(&dir.join("absent.svg"), 32, 0, false).is_none());

        // A picture is fitted into the side, its shape kept.
        let png = dir.join("wide.png");
        RgbaImage::from_pixel(64, 32, image::Rgba([1, 2, 3, 255])).save(&png).unwrap();
        let wide = raster(&png, 16).unwrap();
        assert_eq!((wide.width(), wide.height()), (16, 8));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_name_outside_the_theme_is_asked_once_and_the_table_is_bounded() {
        let asked = std::cell::Cell::new(0);
        let name = "unisic-no-such-icon";
        for _ in 0..3 {
            assert!(glyph(name, 16, 0, || { asked.set(asked.get() + 1); true }).is_none());
        }
        // The theme has no such name, so nobody is asked about a bundled twin.
        assert_eq!(asked.get(), 0);
        // A name with a slash is refused before any file is asked for.
        for i in 0..KEPT as u32 + 9 {
            glyph("no/such", i, 0, || true);
        }
        assert!(GLYPHS.lock().unwrap().as_ref().unwrap().len() <= KEPT);
    }
}
