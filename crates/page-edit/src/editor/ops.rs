//! What the editor does to the picture itself (AnnotationCanvas: applyCrop, rotateImage,
//! flipImage, scaleImage, insertImageAnnot) and how it reads and writes files.

use gpui::{ClipboardEntry, ClipboardItem};
use image::{RgbaImage, imageops};
use std::{io, path::Path, sync::Arc};
use unisic_annotate::{Annotations, DEFAULT_COLOR, Item, Picture, Point, Shape};
use unisic_tools::Drawing;

/// The picture under the marks is part of the history: a crop or a turn undoes like a mark.
pub type Marks = Annotations<Arc<RgbaImage>>;
pub type P = Point;

/// scaleImage's limits: 4 bytes a pixel, so 64 MP is a 256 MB base.
pub const MAX_SIDE: u32 = 16384;
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// What the dialogs offer to open; the file's content decides, not its name.
// shortcut: no AVIF, which the original opens through Qt's plugin: the image crate needs
// the native dav1d for it. Add the feature if a pure-Rust decoder lands. No SVG either: it
// has no decoder for one, so offering it would only end in the "Could not open" toast.
pub const OPEN_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"];

pub fn size(marks: &Marks) -> (u32, u32) {
    marks.base().dimensions()
}

pub fn bounds(marks: &Marks) -> [f32; 4] {
    let (w, h) = size(marks);
    [0., 0., w as f32, h as f32]
}

/// The picture with every mark burned in: what Save, Copy and the turns work on.
pub fn rendered(marks: &Marks, pending: &[Item]) -> RgbaImage {
    rendered_without(marks, &[], pending)
}

/// `rendered`, leaving out the marks at `skip`.
pub fn rendered_without(marks: &Marks, skip: &[usize], pending: &[Item]) -> RgbaImage {
    let mut image = (**marks.base()).clone();
    let (w, h) = image.dimensions();
    let kept = marks.items().iter().enumerate().filter(|(i, _)| !skip.contains(i)).map(|(_, item)| item);
    unisic_annotate::composite(&mut image, w, h, [0., 0.], kept.chain(pending));
    image
}

/// The text mode's scrim, `scrim` at 90 of 255 over the picture, kept off every pixel a
/// mark changed: the original draws the marks again over it, so a fresh highlight or
/// redaction stays in sight while the mode chains them.
pub fn scrim_unmarked(image: &mut RgbaImage, base: &RgbaImage, scrim: [u8; 3]) {
    const A: u32 = 90;
    for (p, b) in image.pixels_mut().zip(base.pixels()) {
        if p != b {
            continue;
        }
        // `scrim` over `p`, both straight alpha; `out` is the new alpha times 255.
        let under = u32::from(p[3]) * (255 - A);
        let out = A * 255 + under;
        for c in 0..3 {
            p[c] = ((u32::from(scrim[c]) * A * 255 + u32::from(p[c]) * under) / out) as u8;
        }
        p[3] = (out / 255) as u8;
    }
}

/// Keeps the pixels between `a` and `b`; the marks stay where they were on the picture.
pub fn crop(marks: &mut Marks, a: Point, b: Point) -> bool {
    let (w, h) = size(marks);
    let (l, t) = (a[0].min(b[0]).floor().clamp(0., w as f32) as u32, a[1].min(b[1]).floor().clamp(0., h as f32) as u32);
    let (r, bt) = (a[0].max(b[0]).ceil().clamp(0., w as f32) as u32, a[1].max(b[1]).ceil().clamp(0., h as f32) as u32);
    if r <= l || bt <= t || (r - l, bt - t) == (w, h) {
        return false;
    }
    let base = imageops::crop_imm(&**marks.base(), l, t, r - l, bt - t).to_image();
    let mut items = marks.items().to_vec();
    items.iter_mut().for_each(|i| i.move_by([-(l as f32), -(t as f32)]));
    marks.rebase(Arc::new(base), items);
    true
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn {
    Left,
    Right,
    FlipH,
    FlipV,
}

// shortcut: the marks are burned in first (replaceBaseFlattened), so they turn with the
// picture but stop being editable until an undo; map each mark through the transform if
// re-editing after a turn ever matters.
fn flatten(marks: &mut Marks, to: impl FnOnce(&RgbaImage) -> RgbaImage) {
    let base = to(&rendered(marks, &[]));
    marks.rebase(Arc::new(base), Vec::new());
}

/// replaceBaseFlattened: `image` becomes the picture, the marks burned into it, as one undo step.
pub fn replace_flattened(marks: &mut Marks, image: RgbaImage) {
    marks.rebase(Arc::new(image), Vec::new());
}

/// How the picture lies against the one opened: a horizontal flip when `flip`, then `rot`
/// quarter turns clockwise.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Orientation {
    pub flip: bool,
    pub rot: u8,
}

impl Orientation {
    /// This one with `turn` after it. A flip runs the turns the other way, and a vertical
    /// flip is a horizontal one turned half round.
    pub fn then(self, turn: Turn) -> Self {
        let (flip, r) = (self.flip, self.rot);
        match turn {
            Turn::Right => Self { flip, rot: (r + 1) % 4 },
            Turn::Left => Self { flip, rot: (r + 3) % 4 },
            Turn::FlipH => Self { flip: !flip, rot: (4 - r) % 4 },
            Turn::FlipV => Self { flip: !flip, rot: (6 - r) % 4 },
        }
    }
}

/// Back to how the picture was opened from lying as `o`: its turns undone, then its flip,
/// in one undo step.
pub fn unturn(marks: &mut Marks, o: Orientation) {
    flatten(marks, |i| {
        let i = match (4 - o.rot) % 4 {
            1 => imageops::rotate90(i),
            2 => imageops::rotate180(i),
            3 => imageops::rotate270(i),
            _ => i.clone(),
        };
        if o.flip { imageops::flip_horizontal(&i) } else { i }
    })
}

pub fn turn(marks: &mut Marks, turn: Turn) {
    flatten(marks, |i| match turn {
        Turn::Left => imageops::rotate270(i),
        Turn::Right => imageops::rotate90(i),
        Turn::FlipH => imageops::flip_horizontal(i),
        Turn::FlipV => imageops::flip_vertical(i),
    })
}

/// Scales the picture to `w` x `h`; false when that is past the limits.
pub fn resize(marks: &mut Marks, w: u32, h: u32) -> bool {
    if w < 1 || h < 1 || w > MAX_SIDE || h > MAX_SIDE || w as u64 * h as u64 > MAX_PIXELS {
        return false;
    }
    if (w, h) != size(marks) {
        flatten(marks, |i| imageops::resize(i, w, h, imageops::FilterType::CatmullRom));
    }
    true
}

/// cutOut: takes the columns (else rows) from `from` to `to` out and closes the gap; false
/// when nothing or everything would go. Flattened like a turn.
pub fn cut_out(marks: &mut Marks, columns: bool, from: i32, to: i32) -> bool {
    let (w, h) = size(marks);
    let extent = if columns { w } else { h } as i32;
    let (from, to) = (from.min(to).clamp(0, extent) as u32, from.max(to).clamp(0, extent) as u32);
    if to - from < 1 || to - from >= extent as u32 {
        return false;
    }
    let gone = to - from;
    flatten(marks, |i| {
        let (ow, oh) = if columns { (w - gone, h) } else { (w, h - gone) };
        RgbaImage::from_fn(ow, oh, |x, y| {
            let skip = |v: u32| if v >= from { v + gone } else { v };
            *if columns { i.get_pixel(skip(x), y) } else { i.get_pixel(x, skip(y)) }
        })
    });
    true
}

/// Lays `picture` over the image as a mark centred on `centre`, scaled down once to 60% of
/// the image when it is larger, so a full-screen paste stays movable.
pub fn insert(marks: &mut Marks, mut picture: RgbaImage, centre: Point) -> bool {
    let (bw, bh) = size(marks);
    let (mut w, mut h) = picture.dimensions();
    let fit = (bw as f32 * 0.6 / w as f32).min(bh as f32 * 0.6 / h as f32);
    if fit < 1. {
        (w, h) = (((w as f32 * fit).round() as u32).max(1), ((h as f32 * fit).round() as u32).max(1));
        picture = imageops::resize(&picture, w, h, imageops::FilterType::CatmullRom);
    }
    let Some(picture) = Picture::new(w, h, picture.into_raw()) else { return false };
    let a = [(centre[0] - w as f32 / 2.).round(), (centre[1] - h as f32 / 2.).round()];
    marks.add(Item::new(Shape::Image { a, b: [a[0] + w as f32, a[1] + h as f32], picture: Arc::new(picture), src: None }, DEFAULT_COLOR, 1.))
}

/// pasteClipboard: the item's image goes over the picture as a mark centred on `at`;
/// without one, its text does. False when it holds neither.
pub fn paste(marks: &mut Marks, drawing: &mut Drawing, item: &ClipboardItem, at: Point) -> bool {
    let picture = item.entries().iter().find_map(|e| match e {
        ClipboardEntry::Image(i) => image::load_from_memory(&i.bytes).ok().map(|i| i.into_rgba8()),
        _ => None,
    });
    match picture {
        Some(picture) => {
            drawing.edit_commit(marks, bounds(marks));
            insert(marks, picture, at)
        }
        None => paste_text(marks, drawing, item.text().unwrap_or_default(), at),
    }
}

/// A pasted text as a mark at `at`, in the Text tool's style. Blank text is not one.
pub fn paste_text(marks: &mut Marks, drawing: &mut Drawing, text: String, at: Point) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    drawing.edit_commit(marks, bounds(marks));
    let mut mark = Item::new(Shape::Text { at, text }, drawing.color(), drawing.width);
    (mark.size, mark.style) = (drawing.font_size, drawing.text_style.clone());
    marks.add(mark)
}

/// insertImageFile: the picture in `path`, turned as its EXIF says, laid down by `insert`.
/// False when the file does not decode.
pub fn insert_file(marks: &mut Marks, path: &Path, centre: Point) -> bool {
    crate::open::load(path).is_ok_and(|picture| insert(marks, picture, centre))
}

/// Reads an image file by its content. A name that says PNG over JPEG bytes still opens.
pub fn load(path: &Path) -> Result<RgbaImage, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    image::load_from_memory(&bytes).map(|i| i.into_rgba8()).map_err(|e| e.to_string())
}

/// Whether the file's first bytes are an image this build decodes.
pub fn is_image(path: &Path) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(64).read_to_end(&mut head)).is_ok() && image::guess_format(&head).is_ok_and(|f| f.reading_enabled())
}

/// The format a file name asks for; None for one this build cannot write.
pub fn format_for(path: &Path) -> Option<image::ImageFormat> {
    image::ImageFormat::from_path(path).ok().filter(|f| f.writing_enabled())
}

/// A PNG or a WebP at a compression level's quality. None where it stays lossless: no level,
/// or a WebP that ffmpeg could not make, as the file has to keep its type.
fn compressed(image: &RgbaImage, format: image::ImageFormat, quality: Option<u8>) -> io::Result<Option<unisic_after::save::Encoded>> {
    let (id, ext) = match format {
        image::ImageFormat::Png => ("png8", "png"),
        image::ImageFormat::WebP => ("webp", "webp"),
        _ => return Ok(None),
    };
    let Some(quality) = quality else { return Ok(None) };
    Ok(Some(unisic_after::save::encode(image, id, quality)?).filter(|e| e.ext == ext))
}

/// Encodes `image` for `path`'s extension. In memory first, so a failed encode leaves the
/// file that was there. A GIF is ffmpeg's, as in the original; without ffmpeg the error is
/// `Unsupported` and nothing is written. `quality` is a compression level's: none keeps
/// PNG and WebP lossless. Returns what the user should know about the file, if anything.
pub fn save(image: &RgbaImage, path: &Path, quality: Option<u8>) -> io::Result<Option<String>> {
    let format = format_for(path).ok_or_else(|| io::Error::other("no encoder for this file type"))?;
    let mut bytes = io::Cursor::new(Vec::new());
    let mut note = None;
    if format == image::ImageFormat::Gif {
        let gif = unisic_after::save::encode(image, "gif", quality.unwrap_or(90))?;
        if gif.ext != "gif" {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "GIF needs ffmpeg"));
        }
        bytes = io::Cursor::new(gif.bytes);
    } else if format == image::ImageFormat::Jpeg {
        // JPEG has no alpha: over white, like a page.
        let mut flat = image::RgbImage::new(image.width(), image.height());
        for (to, from) in flat.pixels_mut().zip(image.pixels()) {
            let a = from[3] as u32;
            to.0 = [0, 1, 2].map(|c| ((from[c] as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        }
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality.unwrap_or(90)).encode_image(&flat).map_err(io::Error::other)?;
        bytes = io::Cursor::new(unisic_after::save::signed(bytes.into_inner()));
    } else if let Some(small) = compressed(image, format, quality)? {
        (bytes, note) = (io::Cursor::new(small.bytes), small.note);
    } else {
        image.write_to(&mut bytes, format).map_err(io::Error::other)?;
        bytes = io::Cursor::new(unisic_after::save::signed(bytes.into_inner()));
    }
    // Beside it, then renamed over it: a full disk mid-write leaves the old file whole.
    // The old file's permissions carry over; a hard link to it keeps the old picture.
    let part = path.with_file_name(format!(".{}.{}.part", path.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    let written = std::fs::write(&part, bytes.into_inner())
        .and_then(|()| std::fs::metadata(path).map_or(Ok(()), |m| std::fs::set_permissions(&part, m.permissions())))
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map(|()| note)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn every_way_of_turning_goes_back_to_the_picture_opened() {
        let all = [Turn::Left, Turn::Right, Turn::FlipH, Turn::FlipV];
        for a in all {
            for b in all {
                for c in all {
                    let mut marks = ramp(3, 2);
                    let opened = marks.base().clone();
                    let mut o = Orientation::default();
                    for t in [a, b, c] {
                        turn(&mut marks, t);
                        o = o.then(t);
                    }
                    unturn(&mut marks, o);
                    assert_eq!(**marks.base(), *opened, "{a:?} {b:?} {c:?}: {o:?}");
                }
            }
        }
    }

    #[test]
    fn the_scrim_dims_the_picture_and_leaves_the_marks() {
        let base = RgbaImage::from_fn(3, 1, |x, _| Rgba([200, 100, 0, if x == 2 { 0 } else { 255 }]));
        let mut image = base.clone();
        image.put_pixel(1, 0, Rgba([255, 0, 0, 255]));
        scrim_unmarked(&mut image, &base, [0, 0, 255]);
        // 200 * 165 / 255 and 255 * 90 / 255, rounded down.
        assert_eq!(image.pixels().map(|p| p.0).collect::<Vec<_>>(), [[129, 64, 90, 255], [255, 0, 0, 255], [0, 0, 255, 90]]);
    }

    /// Every pixel tells its place: red is x, green is y.
    fn ramp(w: u32, h: u32) -> Marks {
        Marks::on(Arc::new(RgbaImage::from_fn(w, h, |x, y| Rgba([x as u8, y as u8, 0, 255]))))
    }

    fn rect(a: Point, b: Point) -> Item {
        let mut r = Item::new(Shape::Rect(a, b), [0, 0, 255, 255], 2.);
        r.fill = true;
        r
    }

    #[test]
    fn crop_keeps_the_marks_on_their_pixels_and_undoes() {
        let mut m = ramp(40, 30);
        m.add(rect([10., 10.], [20., 20.]));
        assert!(crop(&mut m, [5.2, 4.9], [25., 24.]));
        assert_eq!(size(&m), (20, 20));
        assert_eq!(m.base().get_pixel(0, 0).0, [5, 4, 0, 255]);
        assert_eq!(m.items()[0].bounds(), [5., 6., 15., 16.]);
        assert!(!crop(&mut m, [0., 0.], [20., 20.]), "the whole picture is no crop");
        assert!(!crop(&mut m, [50., 50.], [60., 60.]), "nor is one outside it");
        assert!(m.undo() && size(&m) == (40, 30) && m.items()[0].bounds() == [10., 10., 20., 20.]);
    }

    #[test]
    fn cut_out_closes_the_gap_and_burns_the_marks_in() {
        let mut m = ramp(40, 30);
        m.add(rect([0., 0.], [10., 10.]));
        assert!(cut_out(&mut m, true, 27, 23), "a backwards drag is the same strip");
        assert_eq!(size(&m), (36, 30));
        assert_eq!((m.base().get_pixel(22, 15).0, m.base().get_pixel(23, 15).0), ([22, 15, 0, 255], [27, 15, 0, 255]));
        assert!(m.is_empty() && m.base().get_pixel(4, 4).0[2] > 0);
        assert!(cut_out(&mut m, false, -4, 2));
        assert_eq!((size(&m), m.base().get_pixel(35, 0).0), ((36, 28), [39, 2, 0, 255]));
        assert!(!cut_out(&mut m, false, 2, 2) && !cut_out(&mut m, true, 0, 36) && !cut_out(&mut m, true, -3, 99));
        assert!(m.undo() && m.undo() && size(&m) == (40, 30) && m.items().len() == 1);
    }

    #[test]
    fn turns_move_the_pixels_and_burn_the_marks_in() {
        let mut m = ramp(4, 2);
        turn(&mut m, Turn::Right);
        // The top-left pixel goes to the top right.
        assert_eq!((size(&m), m.base().get_pixel(1, 0).0), ((2, 4), [0, 0, 0, 255]));
        turn(&mut m, Turn::Left);
        assert_eq!((size(&m), m.base().get_pixel(3, 1).0), ((4, 2), [3, 1, 0, 255]));
        turn(&mut m, Turn::FlipH);
        assert_eq!(m.base().get_pixel(0, 0).0, [3, 0, 0, 255]);
        turn(&mut m, Turn::FlipV);
        assert_eq!(m.base().get_pixel(0, 0).0, [3, 1, 0, 255]);

        let mut m = ramp(40, 30);
        m.add(rect([0., 0.], [10., 10.]));
        turn(&mut m, Turn::FlipH);
        assert!(m.is_empty() && m.base().get_pixel(35, 5).0[2] > 0 && m.base().get_pixel(5, 5).0[2] == 0);
        assert!(m.undo() && m.items().len() == 1);
    }

    #[test]
    fn resize_has_limits() {
        let mut m = ramp(40, 30);
        assert!(resize(&mut m, 20, 15) && size(&m) == (20, 15));
        assert!(resize(&mut m, 20, 15) && m.undo() && !m.can_undo(), "the same size is no undo step");
        assert!(!resize(&mut m, 0, 5) && !resize(&mut m, MAX_SIDE + 1, 1) && !resize(&mut m, 16384, 8192));
    }

    #[test]
    fn a_large_insert_is_scaled_to_the_picture() {
        let mut m = ramp(100, 100);
        assert!(insert(&mut m, RgbaImage::from_pixel(400, 200, Rgba([9, 9, 9, 255])), [50., 50.]));
        assert_eq!(m.items()[0].bounds(), [20., 35., 80., 65.]);
        assert!(insert(&mut m, RgbaImage::from_pixel(10, 10, Rgba([9, 9, 9, 255])), [50., 50.]));
        assert_eq!(m.items()[1].bounds(), [45., 45., 55., 55.]);
        assert_eq!(rendered(&m, &[]).get_pixel(50, 50).0, [9, 9, 9, 255]);
    }

    #[test]
    fn files_round_trip_by_extension_and_open_by_content() {
        let dir = std::env::temp_dir().join(format!("unisic-editor-ops-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = RgbaImage::from_fn(16, 8, |x, _| Rgba([x as u8 * 16, 100, 200, 255]));
        for ext in ["png", "webp", "bmp", "tiff"] {
            let path = dir.join(format!("a.{ext}"));
            save(&image, &path, None).unwrap();
            assert!(is_image(&path) && load(&path).unwrap() == image, "{ext}");
        }
        // ffmpeg's palette may move a colour; tests/gif.rs has the case without ffmpeg.
        if unisic_after::save::ffmpeg_available() {
            save(&image, &dir.join("a.gif"), None).unwrap();
            assert_eq!(load(&dir.join("a.gif")).unwrap().dimensions(), (16, 8));
        }
        // At a compression level every type keeps its name and gets smaller, step by step.
        let busy = RgbaImage::from_fn(256, 192, |x, y| Rgba([x as u8, (y as u8).wrapping_mul(x as u8), (x * 7 % 251) as u8, 255]));
        for ext in ["png", "jpg", "webp"] {
            let path = dir.join(format!("busy.{ext}"));
            let mut sizes = vec![];
            for quality in [None, Some(75), Some(50), Some(30), Some(10)] {
                save(&busy, &path, quality).unwrap();
                assert!(is_image(&path), "{ext}");
                sizes.push(std::fs::metadata(&path).unwrap().len());
            }
            let steps = if ext == "jpg" || unisic_after::save::ffmpeg_available() { 5 } else { 1 };
            assert!(sizes[..steps].windows(2).all(|w| w[1] < w[0]), "{ext} {sizes:?}");
        }
        let jpg = dir.join("a.jpg");
        save(&image, &jpg, None).unwrap();
        assert_eq!(load(&jpg).unwrap().dimensions(), (16, 8));
        // Named for the wrong format: the bytes decide.
        let liar = dir.join("b.png");
        std::fs::copy(&jpg, &liar).unwrap();
        assert!(is_image(&liar) && load(&liar).is_ok());
        let text = dir.join("c.png");
        std::fs::write(&text, "not a picture").unwrap();
        assert!(!is_image(&text) && load(&text).is_err());
        assert!(save(&image, &dir.join("a.avif"), None).is_err() && !dir.join("a.avif").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
