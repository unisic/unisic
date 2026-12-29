// Saving a capture, after ImageEncode.cpp and AppContext::saveImageTo. Blocking.

use crate::{Options, template};
use image::{DynamicImage, ExtendedColorType, ImageEncoder, RgbaImage, codecs};
use jiff::Zoned;
use unisic_i18n::{arg, tr};
use unisic_settings::NOTE;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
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

/// `bytes`, an image file just encoded, with `NOTE` in it unless imageNote is off.
pub fn signed(bytes: Vec<u8>) -> Vec<u8> {
    if unisic_settings::IMAGE_NOTE.load(std::sync::atomic::Ordering::Relaxed) { with_note(bytes) } else { bytes }
}

/// A PNG, JPEG or GIF gets it as its comment; WebP has none, so there it is the EXIF
/// description. Any other format comes back as it was. The pixels are not touched.
fn with_note(mut bytes: Vec<u8>) -> Vec<u8> {
    let note = NOTE.as_bytes();
    if bytes.starts_with(b"\x89PNG") && bytes.len() > 33 {
        let chunk = [b"tEXtComment\0", note].concat();
        let chunk = [&(chunk.len() as u32 - 4).to_be_bytes()[..], &chunk, &crc32(&chunk).to_be_bytes()].concat();
        // Right after IHDR, which is always first and always this long.
        bytes.splice(33..33, chunk);
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) && bytes.len() > 6 {
        // A JFIF header has to stay first.
        let at = if bytes[3] == 0xE0 { 4 + u16::from_be_bytes([bytes[4], bytes[5]]) as usize } else { 2 };
        if at <= bytes.len() {
            bytes.splice(at..at, [&[0xFF, 0xFE], &(note.len() as u16 + 2).to_be_bytes()[..], note].concat());
        }
    } else if bytes.starts_with(b"GIF89a") && bytes.last() == Some(&0x3B) {
        bytes.pop();
        bytes.extend(unisic_settings::gif_note());
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return webp_with_note(&bytes).unwrap_or(bytes);
    }
    bytes
}

/// EXIF is only allowed in WebP's extended layout, whose header repeats the size and
/// says what the file holds.
fn webp_with_note(bytes: &[u8]) -> Option<Vec<u8>> {
    use image::ImageDecoder;
    use unisic_settings::WEBP_EXIF as EXIF;
    const ALPHA: u8 = 0x10;
    let mut out = bytes.to_vec();
    if out.get(12..16)? == b"VP8X" {
        *out.get_mut(20)? |= EXIF;
    } else {
        let decoder = codecs::webp::WebPDecoder::new(io::Cursor::new(bytes)).ok()?;
        let (w, h) = decoder.dimensions();
        let flags = if decoder.color_type().has_alpha() { EXIF | ALPHA } else { EXIF };
        let (w, h) = ((w - 1).to_le_bytes(), (h - 1).to_le_bytes());
        out.splice(12..12, [b"VP8X\x0A\0\0\0", &[flags, 0, 0, 0][..], &w[..3], &h[..3]].concat());
    }
    out.extend(unisic_settings::webp_note());
    let size = out.len() as u32 - 8;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// PNG's checksum. Bit by bit: it only ever sees the note.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, b| (0..8).fold(crc ^ *b as u32, |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())))
}

/// The quality of each compression level past none. A palette's sizes step down at the same
/// places, see `palette`.
pub const LEVELS: [u8; 4] = [75, 50, 30, 10];

/// `format` and `quality` at a compression level: a PNG goes down to a palette, and nothing
/// gets a better quality than the settings give it.
pub fn at_level(level: usize, format: &'static str, quality: u8) -> (&'static str, u8) {
    match level.checked_sub(1) {
        Some(l) => (if format == "png" { "png8" } else { format }, LEVELS[l].min(quality)),
        None => (format, quality),
    }
}

/// `format`, or the save format, and its quality, at the automatic compression level.
pub fn from_settings(s: &unisic_settings::Settings, format: Option<&'static str>) -> (&'static str, u8) {
    at_level(s.image_compression().max(0) as usize, format.unwrap_or_else(|| template::save_format(&s.image_format())), s.image_quality().clamp(1, 100) as u8)
}

/// `image` as a file of the `format`, with the note in it.
pub fn encode(image: &RgbaImage, format: &str, quality: u8) -> io::Result<Encoded> {
    let encoded = encode_plain(image, format, quality)?;
    Ok(Encoded { bytes: signed(encoded.bytes), ..encoded })
}

fn encode_plain(image: &RgbaImage, format: &str, quality: u8) -> io::Result<Encoded> {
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
        // The palette keeps one see-through entry, so soft edges would turn jagged.
        _ if template::save_format(format) == "png8" => match image.pixels().any(|p| !matches!(p.0[3], 0 | 255)) {
            true => note = Some(tr("Soft transparent edges need every color. Saved as a full PNG").into()),
            false => match png8(image, quality) {
                Some(bytes) => return Ok(Encoded { bytes, ext: "png", note }),
                None => note = Some(tr("PNG with 256 colors needs ffmpeg. Saved as a full PNG").into()),
            },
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
        // By whole pixels: collecting them pushed byte by byte, some three times slower.
        let mut rgb = vec![0; w as usize * h as usize * 3];
        rgb.chunks_exact_mut(3).zip(image.as_raw().chunks_exact(4)).for_each(|(to, from)| to.copy_from_slice(&from[..3]));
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
/// temp file is left behind.
fn still_gif(image: &RgbaImage, quality: u8) -> Option<Vec<u8>> {
    let out = through_ffmpeg(image, &["-vf", &palette(quality), "-frames:v", "1", "-f", "gif"])?;
    out.starts_with(b"GIF8").then_some(out)
}

/// A PNG of at most 256 colors.
fn png8(image: &RgbaImage, quality: u8) -> Option<Vec<u8>> {
    let mut out = through_ffmpeg(image, &["-vf", &palette(quality), "-frames:v", "1", "-c:v", "png", "-f", "image2pipe"])?;
    // ffmpeg puts a pixel shape of 0:1 after the header, which says nothing and is metadata.
    if out.get(37..41) == Some(b"pHYs") {
        out.drain(33..54);
    }
    out.starts_with(b"\x89PNG").then_some(out)
}

/// A palette has no quality scale: the setting buys its entries, and only the full
/// palette pays for error diffusion, which packs badly.
fn palette(quality: u8) -> String {
    let (colors, dither) = match quality.clamp(1, 100) {
        ..20 => (32, "none"),
        20..40 => (64, "none"),
        40..75 => (128, "bayer:bayer_scale=5"),
        _ => (256, "sierra2_4a"),
    };
    // alpha_threshold keeps GIF's one transparent entry; without it transparency turns black.
    format!("split[a][b];[a]palettegen=max_colors={colors}[p];[b][p]paletteuse=dither={dither}:alpha_threshold=128")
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
    let (w, h) = image.dimensions();
    let mut png = Vec::new();
    codecs::png::PngEncoder::new(&mut png).write_image(image, w, h, ExtendedColorType::Rgba8).ok()?;
    let mut command = Command::new("ffmpeg");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command.args(["-hide_banner", "-y", "-nostats", "-loglevel", "error", "-f", "image2pipe", "-i", "-"]).args(args).arg("-");
    // The editor saves on the UI thread: a hung ffmpeg must not hold the window for good.
    piped(command, png, Duration::from_secs(30))
}

/// What `command` writes to stdout when fed `input`. None when it fails, or has not
/// finished within `limit` and is killed. No thread is joined: a wrapper's own child can
/// hold the pipes after the kill.
fn piped(mut command: Command, input: Vec<u8>, limit: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + limit;
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    // Two threads: the child may fill its stdout pipe before it has read all of stdin.
    let (mut stdin, mut stdout) = (child.stdin.take()?, child.stdout.take()?);
    let (tell_fed, fed) = mpsc::channel();
    std::thread::spawn(move || tell_fed.send(stdin.write_all(&input).is_ok()));
    let (tell_out, out) = mpsc::channel();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        tell_out.send(stdout.read_to_end(&mut all).map(|_| all))
    });
    let out = out.recv_timeout(limit);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let fed = fed.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?;
    let out = out.ok()?.ok()?;
    (fed && status.success()).then_some(out)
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
    // Encoded before it is named: the extension is only known once the encoder has
    // answered, and the clash check has to see the real one.
    let Encoded { bytes, ext, note } = encode(image, format, quality)?;
    write_named(&bytes, dir, stem, ext).map(|path| Saved { path, note })
}

/// `save_named` for a picture that is encoded already.
pub fn write_named(bytes: &[u8], dir: &Path, stem: &str, ext: &str) -> io::Result<PathBuf> {
    let wrap = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", dir.display()));
    fs::create_dir_all(dir).map_err(wrap)?;
    let mut n = 0;
    loop {
        let path = dir.join(fitted(stem, &if n == 0 { format!(".{ext}") } else { format!("-{n}.{ext}") }));
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return write_or_remove(file, &path, bytes).map(|()| path).map_err(wrap),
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
    let want = if names_image(&suffix) {
        template::extension_for(&suffix)
    } else {
        let want = template::extension_for(format);
        append_extension(&mut path, want);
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
    let image_suffix = names_image(&suffix);
    let asked = if image_suffix { suffix.as_str() } else { format };
    let Encoded { bytes, ext, note } = encode(image, asked, quality)?;
    let mut target = path.to_path_buf();
    // Any other dot is part of the name ("report v1.2"), and the dialog asked about that.
    if !image_suffix {
        append_extension(&mut target, ext);
    } else if !template::same_format(&suffix, ext) {
        target.set_extension(ext);
    }
    let stem = target.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut n = 0;
    while target != path && target.exists() {
        n += 1;
        target.set_file_name(fitted(&stem, &format!("-{n}.{ext}")));
    }
    let wrap = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", target.display()));
    fs::create_dir_all(target.parent().unwrap_or(Path::new("."))).map_err(wrap)?;
    // Written aside and renamed over, as QSaveFile: a failed write keeps the old file.
    let aside = target.with_file_name(fitted(&target.file_name().unwrap_or_default().to_string_lossy(), &format!(".{}.tmp", std::process::id())));
    write_or_remove(fs::File::create(&aside).map_err(wrap)?, &aside, &bytes)
        .and_then(|()| fs::rename(&aside, &target).inspect_err(|_| drop(fs::remove_file(&aside))))
        .map_err(wrap)?;
    Ok(Saved { path: target, note })
}

fn names_image(suffix: &str) -> bool {
    ["png", "jpg", "jpeg", "webp", "gif"].contains(&suffix)
}

fn append_extension(path: &mut PathBuf, ext: &str) {
    path.as_mut_os_string().push(format!(".{ext}"));
}

// `stem` and `tail` as one file name, the stem cut to the 255 bytes a name can take.
pub(crate) fn fitted(stem: &str, tail: &str) -> String {
    format!("{}{tail}", &stem[..stem.floor_char_boundary(255usize.saturating_sub(tail.len()))])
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
        let full = encode_plain(&opaque(), "webp", 100).unwrap();
        assert_eq!(chunk(&full.bytes), b"VP8L");
        assert_eq!(image::load_from_memory(&full.bytes).unwrap().to_rgba8(), opaque());
        if !ffmpeg_available() {
            return eprintln!("skipped the lossy half: no ffmpeg");
        }
        let mut clear = opaque();
        clear.put_pixel(0, 0, image::Rgba([10, 20, 30, 0]));
        let lossy = encode_plain(&clear, "webp", 50).unwrap();
        assert_eq!((lossy.ext, chunk(&lossy.bytes) != b"VP8L"), ("webp", true));
        let back = image::load_from_memory(&lossy.bytes).unwrap().to_rgba8();
        assert!(back.dimensions() == (16, 9) && back.get_pixel(0, 0).0[3] < 128);
    }

    /// Everything in `file` that is neither pixels nor what is needed to read them.
    fn extras(file: &[u8]) -> Vec<String> {
        let be = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let le = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let (mut at, mut found) = (0, Vec::new());
        let mut part = |name: &[u8], data: &[u8], plain: &[&str]| {
            let name = String::from_utf8_lossy(name).into_owned();
            if !plain.contains(&name.as_str()) {
                found.push(format!("{name}:{}", String::from_utf8_lossy(data)));
            }
        };
        if file.starts_with(b"\x89PNG") {
            at = 8;
            while at < file.len() {
                let len = be(at);
                assert_eq!(be(at + 8 + len) as u32, crc32(&file[at + 4..at + 8 + len]), "checksum");
                part(&file[at + 4..at + 8], &file[at + 8..at + 8 + len], &["IHDR", "PLTE", "tRNS", "IDAT", "IEND"]);
                at += 12 + len;
            }
        } else if file.starts_with(b"RIFF") {
            assert_eq!(le(4) + 8, file.len());
            at = 12;
            while at < file.len() {
                let len = le(at + 4);
                part(&file[at..at + 4], &file[at + 8..at + 8 + len], &["VP8X", "VP8L", "VP8 ", "ALPH"]);
                at += 8 + len.next_multiple_of(2);
            }
        } else {
            at = 2;
            while file[at + 1] != 0xDA {
                let len = u16::from_be_bytes([file[at + 2], file[at + 3]]) as usize;
                if file[at + 1] == 0xFE || file[at + 1] > 0xE0 && file[at + 1] < 0xF0 {
                    part(b"segment", &file[at + 4..at + 2 + len], &[]);
                }
                at += 2 + len;
            }
        }
        assert!(at <= file.len());
        found
    }

    #[test]
    fn a_saved_file_carries_the_note_and_no_other_metadata() {
        let mut clear = opaque();
        clear.put_pixel(3, 3, Rgba([0, 0, 0, 0]));
        for (picture, format, quality) in [(&opaque(), "png", 90), (&clear, "png", 90), (&opaque(), "png8", 90), (&opaque(), "jpg", 90), (&opaque(), "webp", 100), (&clear, "webp", 100), (&opaque(), "webp", 50), (&clear, "webp", 50), (&opaque(), "gif", 90)] {
            let plain = encode_plain(picture, format, quality).unwrap().bytes;
            let noted = with_note(plain.clone());
            let read = |file: &[u8]| image::load_from_memory(file).unwrap();
            assert_eq!(read(&noted), read(&plain), "{format} {quality}: the picture changed");
            assert_eq!(noted.windows(NOTE.len()).filter(|w| *w == NOTE.as_bytes()).count(), 1, "{format} {quality}");
            if !noted.starts_with(b"GIF8") {
                assert_eq!(extras(&plain), Vec::<String>::new(), "{format} {quality}");
                let found = extras(&noted);
                assert!(found.len() == 1 && found[0].contains(NOTE), "{format} {quality}: {found:?}");
            }
        }
        let other = b"BM, or a file cut short".to_vec();
        assert_eq!(with_note(other.clone()), other);
        for cut in [&b"\x89PNG"[..], &[0xFF, 0xD8, 0xFF], b"RIFF\0\0\0\0WEBP"] {
            assert_eq!(with_note(cut.to_vec()), cut);
        }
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
        // A palette holds clear pixels but no half clear ones, which stay a full PNG.
        let mut half = opaque();
        half.put_pixel(3, 3, Rgba([10, 20, 30, 128]));
        for (picture, whole) in [(&opaque(), false), (&clear, false), (&half, true)] {
            let png = encode(picture, "png8", 90).unwrap();
            assert_eq!((png.ext, png.note.is_some()), ("png", whole || !ffmpeg_available()));
            let back = image::load_from_memory(&png.bytes).unwrap().to_rgba8();
            assert!(back.pixels().zip(picture.pixels()).all(|(a, b)| a.0[3] == b.0[3]));
            assert!(!png.note.is_some() || back == *picture);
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
        assert_eq!(d.path, dir.join("d.txt.webp"));
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_dot_in_a_chosen_name_is_kept() {
        let dir = temp("dotted");
        let saved = save_chosen(&opaque(), &dir.join("report v1.2"), "png", 90).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(saved.path, dir.join("report v1.2.png"));
    }

    #[test]
    fn a_failed_rename_leaves_no_temporary_file() {
        let dir = temp("rename");
        fs::create_dir_all(dir.join("taken.png")).unwrap();
        assert!(save_chosen(&opaque(), &dir.join("taken.png"), "png", 90).is_err());
        let names: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name()).collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["taken.png"]);
    }

    #[test]
    fn a_saved_name_never_passes_255_bytes() {
        let dir = temp("long");
        let stem = "\u{6f22}".repeat(100);
        let names: Vec<usize> = (0..2).map(|_| save_named(&opaque(), &dir, &stem, "png", 90).unwrap().path.file_name().unwrap().len()).collect();
        fs::remove_dir_all(&dir).unwrap();
        // 83 whole characters each, then ".png" and "-1.png".
        assert_eq!(names, [253, 255]);
    }

    #[test]
    fn a_picture_encoded_already_is_saved_as_save_named_saves_it() {
        let dir = temp("encoded");
        let a = save_named(&opaque(), &dir, "shot", "png", 90).unwrap().path;
        let b = write_named(&encode(&opaque(), "png", 100).unwrap().bytes, &dir, "shot", "png").unwrap();
        let bytes = [&a, &b].map(|p| fs::read(p).unwrap());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!([a, b], [dir.join("shot.png"), dir.join("shot-1.png")]);
        assert!(bytes[0] == bytes[1], "a PNG has no quality");
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_converter_is_killed() {
        let mut sleep = Command::new("sleep");
        sleep.arg("30");
        let began = Instant::now();
        assert_eq!(piped(sleep, vec![0; 1 << 20], Duration::from_millis(200)), None);
        assert!(began.elapsed() < Duration::from_secs(10));
        assert_eq!(piped(Command::new("cat"), b"abc".to_vec(), Duration::from_secs(10)), Some(b"abc".to_vec()));
    }
}
