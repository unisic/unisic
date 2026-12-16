// Saving a capture, after ImageEncode.cpp and AppContext::saveImageTo. Blocking.

use crate::{Options, template};
use image::{DynamicImage, ExtendedColorType, ImageEncoder, RgbaImage, codecs};
use jiff::Zoned;
use unisic_i18n::{arg, tr};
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
        "jpg" if image.pixels().any(|p| p.0[3] < 255) => note = Some(tr("Saved as PNG to keep transparency").to_string()),
        "jpg" => {
            let rgb = DynamicImage::ImageRgba8(image.clone()).into_rgb8();
            let encoder = codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality.clamp(1, 100));
            match encoder.write_image(&rgb, w, h, ExtendedColorType::Rgb8) {
                Ok(()) => return Ok(Encoded { bytes, ext: "jpg", note }),
                Err(_) => note = Some(arg(tr("%1 could not hold this image. Saved as PNG"), &[&"JPG"])),
            }
        }
        // WebP stops at 16383 px a side, which a stitched scrolling capture can pass;
        // the encoder does not check and would write a file nothing opens.
        "webp" if w.max(h) > 16383 => note = Some(arg(tr("%1 could not hold this image. Saved as PNG"), &[&"WEBP"])),
        // Lossy below 100, as libwebp behind Qt's plugin; the image crate writes lossless
        // only, so ffmpeg's libwebp does it, and lossless stands in where it cannot.
        "webp" if quality < 100 && let Some(bytes) = lossy_webp(image, quality) => return Ok(Encoded { bytes, ext: "webp", note }),
        "webp" => match codecs::webp::WebPEncoder::new_lossless(&mut bytes).write_image(image, w, h, ExtendedColorType::Rgba8) {
            Ok(()) => return Ok(Encoded { bytes, ext: "webp", note }),
            Err(_) => note = Some(arg(tr("%1 could not hold this image. Saved as PNG"), &[&"WEBP"])),
        },
        // Nothing here writes GIF; ffmpeg does, when it is installed.
        "gif" => match still_gif(image, quality) {
            Some(bytes) => return Ok(Encoded { bytes, ext: "gif", note }),
            None => note = Some(tr("GIF needs ffmpeg. Saved as PNG").into()),
        },
        _ => {}
    }
    bytes.clear();
    png(image, &mut bytes)?;
    Ok(Encoded { bytes, ext: "png", note })
}

/// An opaque picture goes without its alpha channel, as Qt writes it: a quarter fewer
/// bytes to compress, and a smaller file. The RGB copy is 3 bytes a pixel, for the call.
fn png(image: &RgbaImage, bytes: &mut Vec<u8>) -> io::Result<()> {
    let (w, h) = image.dimensions();
    // zlib level 2: 2326x1310 comes out 7% under the C++ file in 85 ms; Default takes 250 ms
    // for 2% less, and the editor saves on the UI thread.
    let encoder = codecs::png::PngEncoder::new_with_quality(bytes, codecs::png::CompressionType::Level(2), codecs::png::FilterType::Adaptive);
    if image.pixels().all(|p| p.0[3] == 255) {
        let rgb: Vec<u8> = image.pixels().flat_map(|p| [p.0[0], p.0[1], p.0[2]]).collect();
        encoder.write_image(&rgb, w, h, ExtendedColorType::Rgb8)
    } else {
        encoder.write_image(image, w, h, ExtendedColorType::Rgba8)
    }
    .map_err(io::Error::other)
}

/// AppContext::uploadFromHistory's re-encode: the picture in `bytes`, sent as `name`,
/// in the upload format `ext` (from `template::upload_format`), encoded as a save would
/// be; the name takes the extension the bytes earned, and the mime type comes along.
/// None, to send it as it is, when it is in that format already, is no picture this
/// build reads, or moves: an animated GIF, WebP or PNG would lose its frames.
pub fn for_upload(bytes: &[u8], name: &str, ext: &str, quality: u8) -> Option<(Vec<u8>, String, &'static str)> {
    use image::{AnimationDecoder, ImageFormat};
    let suffix = Path::new(name).extension().map_or(String::new(), |s| s.to_string_lossy().into_owned());
    if template::same_format(&suffix, ext) {
        return None;
    }
    let format = image::guess_format(bytes).ok()?;
    let read = || io::Cursor::new(bytes);
    let moves = match format {
        ImageFormat::Gif => codecs::gif::GifDecoder::new(read()).ok()?.into_frames().take(2).count() > 1,
        ImageFormat::WebP => codecs::webp::WebPDecoder::new(read()).ok()?.has_animation(),
        ImageFormat::Png => codecs::png::PngDecoder::new(read()).ok()?.is_apng().ok()?,
        _ => false,
    };
    if moves {
        return None;
    }
    let image = image::load_from_memory_with_format(bytes, format).ok()?.into_rgba8();
    let encoded = encode(&image, ext, quality).ok()?;
    Some((encoded.bytes, template::with_extension(name, encoded.ext), template::mime_for(encoded.ext)))
}

/// `for_upload` for the file at `path`, which is only read whole once its first bytes
/// say it is a picture: a large video stays on disk.
pub fn file_for_upload(path: &Path, ext: &str, quality: u8) -> Option<(Vec<u8>, String, &'static str)> {
    use std::io::Read;
    let name = path.file_name()?.to_string_lossy();
    if template::same_format(&path.extension().unwrap_or_default().to_string_lossy(), ext) {
        return None;
    }
    let mut head = Vec::new();
    fs::File::open(path).and_then(|f| f.take(64).read_to_end(&mut head)).ok()?;
    image::guess_format(&head).ok()?;
    for_upload(&fs::read(path).ok()?, &name, ext, quality)
}

/// Whether an ffmpeg is on PATH, which a still GIF needs.
pub fn ffmpeg_available() -> bool {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).is_file()))
}

/// FfmpegUtil::encodeStillGif: PNG on ffmpeg's stdin, GIF back on its stdout, so no
/// temp file is left behind. A GIF has no quality scale: the setting buys palette
/// entries, and only the full palette pays for error diffusion, which LZW packs badly.
fn still_gif(image: &RgbaImage, quality: u8) -> Option<Vec<u8>> {
    let (colors, dither) = match quality.clamp(1, 100) {
        ..40 => (64, "none"),
        40..75 => (128, "bayer:bayer_scale=5"),
        _ => (256, "sierra2_4a"),
    };
    // alpha_threshold keeps GIF's one transparent entry; without it transparency turns black.
    let graph = format!("split[a][b];[a]palettegen=max_colors={colors}[p];[b][p]paletteuse=dither={dither}:alpha_threshold=128");
    let out = through_ffmpeg(image, &["-vf", &graph, "-frames:v", "1", "-f", "gif"])?;
    out.starts_with(b"GIF8").then_some(out)
}

/// A lossy WebP at `quality` (1 to 99), alpha kept, by ffmpeg's libwebp encoder.
fn lossy_webp(image: &RgbaImage, quality: u8) -> Option<Vec<u8>> {
    let quality = quality.clamp(1, 99).to_string();
    let out = through_ffmpeg(image, &["-frames:v", "1", "-c:v", "libwebp", "-quality", &quality, "-f", "webp"])?;
    (out.starts_with(b"RIFF") && out.get(8..12) == Some(b"WEBP")).then_some(out)
}

/// `image` as PNG on ffmpeg's stdin, `args` (the output options) applied, and what it
/// writes to stdout. None without ffmpeg or when it fails.
fn through_ffmpeg(image: &RgbaImage, args: &[&str]) -> Option<Vec<u8>> {
    use std::process::{Command, Stdio};
    let (w, h) = image.dimensions();
    let mut png = Vec::new();
    codecs::png::PngEncoder::new(&mut png).write_image(image, w, h, ExtendedColorType::Rgba8).ok()?;
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-hide_banner", "-y", "-nostats", "-loglevel", "error", "-f", "image2pipe", "-i", "-"])
        .args(args)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Fed from a thread: ffmpeg may fill its stdout pipe before it has read all of stdin.
    let mut stdin = ffmpeg.stdin.take()?;
    let feed = std::thread::spawn(move || stdin.write_all(&png));
    let out = ffmpeg.wait_with_output().ok()?;
    let fed = feed.join().ok()?.is_ok();
    (fed && out.status.success()).then_some(out.stdout)
}

/// saveImageAuto: into the save folder (`default_folder` when the options name none)
/// under the template's name, never over an existing file.
pub fn save_auto(image: &RgbaImage, options: &Options, default_folder: Option<&Path>, now: &Zoned) -> io::Result<Saved> {
    let dir = folder(options, default_folder, now).ok_or_else(|| io::Error::other("no save folder"))?;
    save_named(image, &dir, &template::expand(&options.template, options.counter, now), &options.format, options.quality)
}

/// The folder saveImageAuto writes into: the save folder (`default_folder` when the
/// options name none), in its yyyy-MM subfolder when dateSubfolders is on.
pub fn folder(options: &Options, default_folder: Option<&Path>, now: &Zoned) -> Option<PathBuf> {
    let mut dir = options.folder.as_deref().or(default_folder)?.to_path_buf();
    if options.date_subfolders {
        dir.push(now.strftime("%Y-%m").to_string());
    }
    Some(dir)
}

/// saveImageTo: `stem` in `dir`, in `format` or the PNG it fell back to, never over an
/// existing file (a clash gets -1, -2 and so on).
pub fn save_named(image: &RgbaImage, dir: &Path, stem: &str, format: &str, quality: u8) -> io::Result<Saved> {
    let wrap = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", dir.display()));
    // Encoded before it is named: the extension is only known once the encoder has
    // answered, and the clash check below has to see the real one.
    let Encoded { bytes, ext, note } = encode(image, format, quality)?;
    fs::create_dir_all(dir).map_err(wrap)?;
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
pub fn save_exact(image: &RgbaImage, path: &Path, format: &str, quality: u8) -> io::Result<PathBuf> {
    let suffix = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let mut path = path.to_path_buf();
    let want = if ["png", "jpg", "jpeg", "webp", "gif"].contains(&suffix.as_str()) {
        template::extension_for(&suffix)
    } else {
        let want = template::extension_for(format);
        path.as_mut_os_string().push(format!(".{want}"));
        want
    };
    let wrap = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    let encoded = encode(image, want, quality)?;
    if encoded.ext != want {
        let why = encoded.note.unwrap_or_default();
        return Err(io::Error::other(format!("{}: not written as {want} ({why})", path.display())));
    }
    let file = fs::File::create(&path).map_err(wrap)?;
    write_or_remove(file, &path, &encoded.bytes).map_err(wrap)?;
    Ok(path)
}

/// saveImageExact for a file the save dialog picked, which already asked before
/// replacing it: its suffix names the format (else `format` does). A name the encoder
/// changed (no suffix, or a PNG for a JPEG's alpha) was never shown, so it never
/// replaces a file.
pub fn save_chosen(image: &RgbaImage, path: &Path, format: &str, quality: u8) -> io::Result<Saved> {
    let suffix = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    let asked = if ["png", "jpg", "jpeg", "webp", "gif"].contains(&suffix.as_str()) { suffix.as_str() } else { format };
    let Encoded { bytes, ext, note } = encode(image, asked, quality)?;
    let mut target = path.to_path_buf();
    if suffix.is_empty() {
        target.as_mut_os_string().push(format!(".{ext}"));
    } else if !template::same_format(&suffix, ext) {
        target.set_extension(ext);
    }
    let stem = target.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut n = 0;
    while target != path && target.exists() {
        n += 1;
        target.set_file_name(format!("{stem}-{n}.{ext}"));
    }
    let wrap = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", target.display()));
    fs::create_dir_all(target.parent().unwrap_or(Path::new("."))).map_err(wrap)?;
    // Written aside and renamed over, as QSaveFile: a failed write keeps the old file.
    let mut aside = target.clone().into_os_string();
    aside.push(format!(".{}.tmp", std::process::id()));
    let aside = PathBuf::from(aside);
    write_or_remove(fs::File::create(&aside).map_err(wrap)?, &aside, &bytes).and_then(|()| fs::rename(&aside, &target)).map_err(wrap)?;
    Ok(Saved { path: target, note })
}

/// What autoConvertIfLarge did: the capture is now `path`, `size` bytes where it had `was`.
pub struct Converted {
    pub path: PathBuf,
    pub size: u64,
    pub was: u64,
}

impl Converted {
    /// The toast that says so, for the rule "over `over_mb` MB, to `format`".
    pub fn said(&self, over_mb: u32, format: &str) -> String {
        let size = |bytes: u64| format!("{:.1} {}", bytes as f64 / 1024f64.powi(if bytes < 1 << 20 { 1 } else { 2 }), if bytes < 1 << 20 { "KiB" } else { "MiB" });
        arg(tr("Over %1 MB, so it was converted to %2 (%3 instead of %4)"), &[&over_mb, &format.to_uppercase(), &size(self.size), &size(self.was)])
    }
}

/// autoConvertIfLarge: a saved file over `over_mb` MB (of 1024 KB) is written again in
/// `format` beside it, and the first removed, when that comes out smaller. None keeps
/// the file: small enough, already that format, or nothing smaller came out.
pub fn convert_if_large(path: &Path, image: &RgbaImage, format: &str, over_mb: u32, quality: u8) -> Option<Converted> {
    let target = template::extension_for(format);
    if template::same_format(path.extension().and_then(|s| s.to_str()).unwrap_or(""), target) {
        return None;
    }
    let was = fs::metadata(path).ok()?.len();
    if was <= u64::from(over_mb.max(1)) * 1024 * 1024 {
        return None;
    }
    let encoded = encode(image, target, quality).ok()?;
    if encoded.ext != target || encoded.bytes.len() as u64 >= was {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let (mut out, mut n) = (path.with_extension(target), 0);
    loop {
        match fs::OpenOptions::new().write(true).create_new(true).open(&out) {
            Ok(file) => break write_or_remove(file, &out, &encoded.bytes).ok()?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(_) => return None,
        }
        out.set_file_name(format!("{stem}-{n}.{target}"));
    }
    // Only now: removing it first could leave neither file.
    let _ = fs::remove_file(path);
    Some(Converted { path: out, size: encoded.bytes.len() as u64, was })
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
    fn a_still_goes_up_in_the_upload_format_and_the_rest_as_it_is() {
        use crate::template::upload_format;
        assert_eq!([upload_format(""), upload_format(" same "), upload_format("JPEG"), upload_format("tga")], [None, None, Some("jpg"), Some("png")]);
        let png = encode(&opaque(), "png", 90).unwrap().bytes;
        let (bytes, name, mime) = for_upload(&png, "shot.png", "jpg", 90).unwrap();
        assert_eq!((image::guess_format(&bytes).unwrap(), name.as_str(), mime), (image::ImageFormat::Jpeg, "shot.jpg", "image/jpeg"));
        assert!(for_upload(&png, "shot.PNG", "png", 90).is_none(), "already in it");
        assert!(for_upload(b"plain text", "notes.txt", "png", 90).is_none(), "no picture");
        // Two frames: an animation keeps them by going up as it is.
        let mut gif = Vec::new();
        let frame = |c| image::Frame::new(RgbaImage::from_pixel(4, 4, Rgba([c, 0, 0, 255])));
        codecs::gif::GifEncoder::new(&mut gif).encode_frames([frame(0), frame(255)]).unwrap();
        assert!(for_upload(&gif, "a.gif", "png", 90).is_none());
        let mut still = Vec::new();
        codecs::gif::GifEncoder::new(&mut still).encode_frames([frame(0)]).unwrap();
        assert_eq!(for_upload(&still, "a.gif", "png", 90).unwrap().1, "a.png");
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
            if ext == "png" {
                assert_eq!(back, opaque(), "{format} is lossless");
            }
        }
    }

    #[test]
    fn webp_is_lossless_at_100_and_lossy_with_its_alpha_below() {
        let chunk = |b: &[u8]| b[12..16].to_vec();
        let full = encode(&opaque(), "webp", 100).unwrap();
        assert_eq!(chunk(&full.bytes), b"VP8L");
        assert_eq!(image::load_from_memory(&full.bytes).unwrap().to_rgba8(), opaque());
        if !ffmpeg_available() {
            return eprintln!("skipped the lossy half: no ffmpeg");
        }
        let mut clear = opaque();
        clear.put_pixel(0, 0, image::Rgba([10, 20, 30, 0]));
        let lossy = encode(&clear, "webp", 50).unwrap();
        assert_eq!((lossy.ext, chunk(&lossy.bytes) != b"VP8L"), ("webp", true));
        let back = image::load_from_memory(&lossy.bytes).unwrap().to_rgba8();
        assert!(back.dimensions() == (16, 9) && back.get_pixel(0, 0).0[3] < 128);
    }

    // stripMetadata holds by construction: nothing but pixels goes in, so no text,
    // DPI or EXIF comes out.
    #[test]
    fn a_saved_file_carries_no_metadata() {
        let png = encode(&opaque(), "png", 90).unwrap().bytes;
        for chunk in [b"tEXt", b"iTXt", b"zTXt", b"pHYs", b"eXIf", b"tIME"] {
            assert!(!png.windows(4).any(|w| w == chunk), "{}", String::from_utf8_lossy(chunk));
        }
        let jpg = encode(&opaque(), "jpg", 90).unwrap().bytes;
        assert!(!jpg.windows(4).any(|w| w == b"Exif"));
        let webp = encode(&opaque(), "webp", 90).unwrap().bytes;
        assert!(!webp.windows(4).any(|w| w == b"EXIF" || w == b"XMP "));
    }

    #[test]
    fn an_opaque_png_has_no_alpha_channel_and_a_transparent_one_keeps_it() {
        let mut clear = opaque();
        clear.put_pixel(3, 3, Rgba([0, 0, 0, 0]));
        for (picture, color) in [(opaque(), image::ColorType::Rgb8), (clear, image::ColorType::Rgba8)] {
            let png = encode(&picture, "png", 100).unwrap().bytes;
            let back = image::load_from_memory(&png).unwrap();
            assert_eq!((back.color(), back.to_rgba8()), (color, picture));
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
        if ffmpeg_available() {
            assert_eq!((gif.ext, gif.note), ("gif", None));
            assert!(gif.bytes.starts_with(b"GIF8"));
        } else {
            assert_eq!((gif.ext, gif.note.as_deref()), ("png", Some("GIF needs ffmpeg. Saved as PNG")));
        }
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
        let a = save_exact(&opaque(), &dir.join("a.webp"), "jpg", 90).unwrap();
        let b = save_exact(&opaque(), &dir.join("b"), "jpg", 90).unwrap();
        let c = save_exact(&opaque(), &dir.join("c.txt"), "png", 90).unwrap();
        fs::write(dir.join("d.png"), b"old").unwrap();
        let d = save_exact(&opaque(), &dir.join("d.png"), "png", 90).unwrap();
        let mut clear = opaque();
        clear.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        let refused = save_exact(&clear, &dir.join("e.jpg"), "png", 90);
        // A .gif path is a still GIF, or nothing without ffmpeg; never a PNG beside it.
        let gif = save_exact(&opaque(), &dir.join("f.gif"), "png", 90);
        assert_eq!(gif.is_ok(), ffmpeg_available());
        assert!(!dir.join("f.gif.png").exists());
        if gif.is_ok() {
            assert_eq!(format_of(&dir.join("f.gif")), image::ImageFormat::Gif);
        }
        let got = (format_of(&a), format_of(&b), format_of(&c), format_of(&d), dir.join("e.jpg").exists(), dir.join("e.png").exists());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((a, b, c), (dir.join("a.webp"), dir.join("b.jpg"), dir.join("c.txt.png")));
        use image::ImageFormat::*;
        assert_eq!(got, (WebP, Jpeg, Png, Png, false, false));
        assert!(refused.is_err());
    }

    #[test]
    fn a_chosen_file_is_replaced_and_a_changed_name_never_replaces_one() {
        let dir = temp("chosen");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.png"), b"old").unwrap();
        fs::write(dir.join("b.png"), b"other").unwrap();
        let mut clear = opaque();
        clear.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        let a = save_chosen(&opaque(), &dir.join("a.png"), "jpg", 90).unwrap();
        let b = save_chosen(&opaque(), &dir.join("b"), "png", 90).unwrap();
        let c = save_chosen(&clear, &dir.join("c.jpg"), "png", 90).unwrap();
        let d = save_chosen(&opaque(), &dir.join("d.txt"), "webp", 90).unwrap();
        let a_png = image::ImageReader::open(&a.path).unwrap().with_guessed_format().unwrap().format();
        let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name().into_string().unwrap()).filter(|n| n.contains("tmp")).collect();
        let other = fs::read(dir.join("b.png")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((a.path, a_png), (dir.join("a.png"), Some(image::ImageFormat::Png)));
        assert_eq!((b.path, other), (dir.join("b-1.png"), b"other".to_vec()));
        assert_eq!((c.path, c.note.is_some()), (dir.join("c.png"), true));
        assert_eq!(d.path, dir.join("d.webp"));
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_large_file_is_converted_only_when_that_makes_it_smaller() {
        let dir = temp("convert");
        fs::create_dir_all(&dir).unwrap();
        // Noise: some 3 MB as PNG, far less as JPEG.
        let mut seed = 7u32;
        let noise = RgbaImage::from_fn(1024, 768, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            Rgba([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8, 255])
        });
        let big = save_named(&noise, &dir, "big", "png", 90).unwrap().path;
        fs::write(dir.join("big.jpg"), b"taken").unwrap();
        let was = fs::metadata(&big).unwrap().len();
        assert!(convert_if_large(&big, &noise, "jpg", 50, 90).is_none(), "under the limit");
        assert!(convert_if_large(&big, &noise, "png", 1, 90).is_none(), "already that format");
        let done = convert_if_large(&big, &noise, "jpg", 1, 90).unwrap();
        // 1.5 MB on disk, and the PNG of the picture would be twice that.
        let small = dir.join("small.jpg");
        fs::write(&small, vec![0; 1536 * 1024]).unwrap();
        let bigger = convert_if_large(&small, &noise, "png", 1, 90).is_none() && small.exists() && !dir.join("small.png").exists();
        let gone = big.exists();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((done.path, done.was, gone), (dir.join("big-1.jpg"), was, false));
        assert!(done.size < was && was > 1024 * 1024);
        assert!(bigger);
        let said = Converted { path: PathBuf::new(), size: 512 * 1024, was: 3 << 20 }.said(2, "jpg");
        assert_eq!(said, "Over 2 MB, so it was converted to JPG (512.0 KiB instead of 3.0 MiB)");
    }
}
