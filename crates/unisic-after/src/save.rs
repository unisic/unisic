// Saving a capture, after ImageEncode.cpp and AppContext::saveImageTo. Blocking.

use crate::{Options, template};
use image::{DynamicImage, ExtendedColorType, ImageEncoder, RgbaImage, codecs};
use jiff::Zoned;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// The bytes of one image file and the extension they earned, which is png when the
/// asked format could not hold the picture; `note` then says why, for the user.
pub struct Encoded {
    pub bytes: Vec<u8>,
    pub ext: &'static str,
    pub note: Option<String>,
}

pub struct Saved {
    pub path: PathBuf,
    pub note: Option<String>,
}

pub fn encode(image: &RgbaImage, format: &str, quality: u8) -> io::Result<Encoded> {
    let (w, h) = image.dimensions();
    let mut bytes = Vec::new();
    let mut note = None;
    match template::extension_for(format) {
        // JPEG has no alpha: a transparent capture would flatten to black.
        "jpg" if image.pixels().any(|p| p.0[3] < 255) => note = Some("Saved as PNG to keep transparency".to_string()),
        "jpg" => {
            let rgb = DynamicImage::ImageRgba8(image.clone()).into_rgb8();
            let encoder = codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality.clamp(1, 100));
            match encoder.write_image(&rgb, w, h, ExtendedColorType::Rgb8) {
                Ok(()) => return Ok(Encoded { bytes, ext: "jpg", note }),
                Err(_) => note = Some("JPG could not hold this image. Saved as PNG".into()),
            }
        }
        // shortcut: lossless only, the image crate has no lossy WebP encoder, so quality
        // does nothing here; link libwebp if smaller files are asked for.
        // WebP stops at 16383 px a side, which a stitched scrolling capture can pass;
        // the encoder does not check and would write a file nothing opens.
        "webp" if w.max(h) > 16383 => note = Some("WEBP could not hold this image. Saved as PNG".into()),
        "webp" => match codecs::webp::WebPEncoder::new_lossless(&mut bytes).write_image(image, w, h, ExtendedColorType::Rgba8) {
            Ok(()) => return Ok(Encoded { bytes, ext: "webp", note }),
            Err(_) => note = Some("WEBP could not hold this image. Saved as PNG".into()),
        },
        // A still GIF went through ffmpeg in the original; here it is always the fallback.
        "gif" => note = Some("GIF is not supported yet. Saved as PNG".into()),
        _ => {}
    }
    bytes.clear();
    codecs::png::PngEncoder::new(&mut bytes).write_image(image, w, h, ExtendedColorType::Rgba8).map_err(io::Error::other)?;
    Ok(Encoded { bytes, ext: "png", note })
}

/// saveImageAuto: into the save folder (`default_folder` when the options name none)
/// under the template's name, never over an existing file.
pub fn save_auto(image: &RgbaImage, options: &Options, default_folder: Option<&Path>, now: &Zoned) -> io::Result<Saved> {
    let mut dir = options.folder.as_deref().or(default_folder).ok_or_else(|| io::Error::other("no save folder"))?.to_path_buf();
    if options.date_subfolders {
        dir.push(now.strftime("%Y-%m").to_string());
    }
    let wrap = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", dir.display()));
    // Encoded before it is named: the extension is only known once the encoder has
    // answered, and the clash check below has to see the real one.
    let Encoded { bytes, ext, note } = encode(image, &options.format, options.quality)?;
    fs::create_dir_all(&dir).map_err(wrap)?;
    let stem = template::expand(&options.template, options.counter, now);
    let mut n = 0;
    loop {
        let path = dir.join(if n == 0 { format!("{stem}.{ext}") } else { format!("{stem}-{n}.{ext}") });
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return write_or_remove(file, &path, &bytes).map(|()| Saved { path, note }).map_err(wrap),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(wrap(e)),
        }
    }
}

/// `--output`: exactly this file, replaced, in the format its suffix names; a path
/// without an image suffix gets `format`'s. Fails rather than write another format or
/// name, so a script never reads the previous run's file.
pub fn save_exact(image: &RgbaImage, path: &Path, format: &str) -> io::Result<PathBuf> {
    let suffix = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let mut path = path.to_path_buf();
    let want = if ["png", "jpg", "jpeg", "webp"].contains(&suffix.as_str()) {
        template::extension_for(&suffix)
    } else {
        let want = template::extension_for(format);
        path.as_mut_os_string().push(format!(".{want}"));
        want
    };
    let wrap = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    let encoded = encode(image, want, Options::default().quality)?;
    if encoded.ext != want {
        let why = encoded.note.unwrap_or_default();
        return Err(io::Error::other(format!("{}: not written as {want} ({why})", path.display())));
    }
    let file = fs::File::create(&path).map_err(wrap)?;
    write_or_remove(file, &path, &encoded.bytes).map_err(wrap)?;
    Ok(path)
}

// A short write on a full disk must not leave a cut-off file that looks saved.
fn write_or_remove(mut file: fs::File, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let written = file.write_all(bytes);
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-after-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn now() -> Zoned {
        jiff::civil::date(2026, 7, 18).at(9, 5, 3, 0).to_zoned(jiff::tz::TimeZone::UTC).unwrap()
    }

    fn opaque() -> RgbaImage {
        RgbaImage::from_fn(16, 9, |x, y| Rgba([x as u8 * 16, y as u8 * 28, 90, 255]))
    }

    #[test]
    fn each_format_decodes_as_itself() {
        for (format, ext, kind) in [
            ("png", "png", image::ImageFormat::Png),
            ("jpeg", "jpg", image::ImageFormat::Jpeg),
            ("webp", "webp", image::ImageFormat::WebP),
            ("bmp", "png", image::ImageFormat::Png),
        ] {
            let e = encode(&opaque(), format, 90).unwrap();
            assert_eq!((e.ext, e.note.is_none()), (ext, true), "{format}");
            assert_eq!(image::guess_format(&e.bytes).unwrap(), kind, "{format}");
            let back = image::load_from_memory(&e.bytes).unwrap().to_rgba8();
            assert_eq!(back.dimensions(), (16, 9));
            if ext != "jpg" {
                assert_eq!(back, opaque(), "{format} is lossless");
            }
        }
    }

    #[test]
    fn what_a_format_cannot_hold_becomes_png() {
        let mut clear = opaque();
        clear.put_pixel(3, 3, Rgba([0, 0, 0, 0]));
        let jpg = encode(&clear, "jpg", 90).unwrap();
        assert_eq!((jpg.ext, jpg.note.as_deref()), ("png", Some("Saved as PNG to keep transparency")));
        assert_eq!(image::load_from_memory(&jpg.bytes).unwrap().to_rgba8(), clear);
        let gif = encode(&opaque(), "gif", 90).unwrap();
        assert_eq!((gif.ext, gif.note.is_some()), ("png", true));
        let long = encode(&RgbaImage::new(1, 16384), "webp", 90).unwrap();
        assert_eq!((long.ext, long.note.is_some()), ("png", true));
    }

    #[test]
    fn auto_save_follows_the_options_and_never_overwrites() {
        let dir = temp("auto");
        let mut options = Options { template: "shot_%i%".into(), counter: 7, format: "jpg".into(), date_subfolders: true, ..Options::default() };
        let a = save_auto(&opaque(), &options, Some(&dir), &now()).unwrap();
        let b = save_auto(&opaque(), &options, Some(&dir), &now()).unwrap();
        options.folder = Some(dir.join("picked"));
        options.date_subfolders = false;
        let c = save_auto(&opaque(), &options, Some(&dir), &now()).unwrap();
        let kind = image::ImageReader::open(&b.path).unwrap().with_guessed_format().unwrap().format();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(a.path, dir.join("2026-07/shot_7.jpg"));
        assert_eq!(b.path, dir.join("2026-07/shot_7-1.jpg"));
        assert_eq!(c.path, dir.join("picked/shot_7.jpg"));
        assert_eq!(kind, Some(image::ImageFormat::Jpeg));
        assert!(save_auto(&opaque(), &Options::default(), None, &now()).is_err());
    }

    #[test]
    fn exact_save_keeps_the_name_it_was_given() {
        let dir = temp("exact");
        fs::create_dir_all(&dir).unwrap();
        let format_of = |p: &Path| image::ImageReader::open(p).unwrap().with_guessed_format().unwrap().format().unwrap();
        // The suffix wins over --format; without one --format names it.
        let a = save_exact(&opaque(), &dir.join("a.webp"), "jpg").unwrap();
        let b = save_exact(&opaque(), &dir.join("b"), "jpg").unwrap();
        let c = save_exact(&opaque(), &dir.join("c.txt"), "png").unwrap();
        fs::write(dir.join("d.png"), b"old").unwrap();
        let d = save_exact(&opaque(), &dir.join("d.png"), "png").unwrap();
        let mut clear = opaque();
        clear.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        let refused = save_exact(&clear, &dir.join("e.jpg"), "png");
        let got = (format_of(&a), format_of(&b), format_of(&c), format_of(&d), dir.join("e.jpg").exists(), dir.join("e.png").exists());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((a, b, c), (dir.join("a.webp"), dir.join("b.jpg"), dir.join("c.txt.png")));
        use image::ImageFormat::*;
        assert_eq!(got, (WebP, Jpeg, Png, Png, false, false));
        assert!(refused.is_err());
    }
}
