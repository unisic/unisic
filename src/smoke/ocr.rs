// The smoke test's steps that act on recognised words (SmokeTests.cpp: ocrHighlightCheck,
// autoRedactCheck) and its background removal step (backgroundRemovalCheck).

use super::{Image, centred, draw_text, text_item};
use gpui::{App, AppContext, Task};
use page_edit::editor::{
    ops::{self, Marks},
    session::{self, Session},
};
use std::{sync::Arc, time::Instant};
use unisic_annotate::ocr::Glyph;
use unisic_capture::image::{Rgba, imageops};
use unisic_i18n::tr;
use unisic_ocr::background;

/// ocrBoxTestImage: two bold numbers side by side.
pub(super) fn box_image() -> Image {
    let mut img = Image::from_pixel(400, 120, Rgba([255; 4]));
    centred(&mut img, [20., 20., 170., 80.], "1234", 56., true);
    centred(&mut img, [210., 20., 170., 80.], "5678", 56., true);
    img
}

/// autoRedactTestImage: an address, a mail and a toolbar line whose two words lie far apart.
fn redact_image() -> Image {
    let mut img = Image::from_pixel(900, 240, Rgba([255; 4]));
    let size = 34.;
    let lines = [([30., 60.], "server 192.168.10.20"), ([30., 130.], "mail jan@example.com"), ([30., 200.], "Settings"), ([760., 200.], "copy")];
    // drawText(QPoint) places the baseline, which lies `size` under a Text mark's origin.
    let items = lines.map(|([x, y], text)| {
        let mut item = text_item([x, y - size], text.into(), [0, 0, 0, 255], size);
        item.style.bold = false;
        item
    });
    draw_text(&mut img, &items);
    img
}

pub(super) fn highlight_redact(cx: &mut App) -> Task<String> {
    recognised(cx, box_image, highlight_check)
}

pub(super) fn auto_redact(cx: &mut App) -> Task<String> {
    recognised(cx, redact_image, auto_redact_check)
}

/// ocrBoxes on `image`, then `check` over the words: the recogniser's error is the FAIL.
fn recognised(cx: &mut App, image: fn() -> Image, check: fn(Vec<Glyph>, Image) -> String) -> Task<String> {
    let options = session::ocr_options(cx);
    cx.background_spawn(async move {
        let image = image();
        match session::recognise(&image, &options) {
            Err(e) => format!("FAIL ({e})"),
            Ok(words) => check(words, image),
        }
    })
}

/// An editor session in the pick mode over `base` with `words` recognised on it.
fn picked(words: Vec<Glyph>, base: Arc<Image>) -> Option<(Session, Marks)> {
    let marks = Marks::on(base);
    let mut s = Session::default();
    let job = s.start_ocr_pick(marks.base())?;
    s.finish_ocr_pick(job.seq, Ok(words));
    Some((s, marks))
}

fn width() -> f32 {
    unisic_tools::Drawing::default().width
}

fn highlight_check(words: Vec<Glyph>, base: Image) -> String {
    if words.is_empty() {
        return "FAIL (no glyphs)".into();
    }
    let base = Arc::new(base);
    let Some((mut s, mut marks)) = picked(words, base.clone()) else {
        return "FAIL (no pick mode)".into();
    };
    let drawing = unisic_tools::Drawing::default();
    s.ocr.select_all();
    s.highlight_ocr_selection(&mut marks, session::ocr_highlight_color(drawing.color(), drawing.color.is_none(), true), drawing.width);
    let highlighted = marks.items().len();
    if highlighted == 0 {
        return "FAIL (highlight not added)".into();
    }
    marks.undo();
    if !marks.items().is_empty() {
        return "FAIL (highlight batch needs more than one undo)".into();
    }
    marks.redo();
    if marks.items().len() != highlighted {
        return "FAIL (highlight redo)".into();
    }
    // The pick mode stays on after a highlight with nothing selected: the next selection follows.
    s.ocr.select_all();
    s.redact_ocr_selection(&mut marks, drawing.width);
    if marks.items().len() <= highlighted {
        return "FAIL (redaction not added)".into();
    }
    if ops::rendered(&marks, &[]) == *base {
        return "FAIL (annotations missing from export)".into();
    }
    format!("PASS ({highlighted} highlight bars + redaction, one undo)")
}

fn auto_redact_check(words: Vec<Glyph>, base: Image) -> String {
    if words.is_empty() {
        return "FAIL (no glyphs)".into();
    }
    let base = Arc::new(base);
    let Some((mut s, mut marks)) = picked(words.clone(), base.clone()) else {
        return "FAIL (no pick mode)".into();
    };
    let n = s.auto_redact(&mut marks, &[], width());
    let found = marks.redactions();
    let kinds = found.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>().join(",");
    if !found.iter().any(|r| r.kind == "ip") || !found.iter().any(|r| r.kind == "email") {
        return format!("FAIL (found {})", if kinds.is_empty() { "nothing" } else { &kinds });
    }
    if s.auto_redact(&mut marks, &[], width()) != 0 || marks.redactions().len() != found.len() {
        return "FAIL (second run covered again)".into();
    }
    let covered = ops::rendered(&marks, &[]);
    if covered == *base {
        return "FAIL (redaction missing from export)".into();
    }
    marks.set_redaction_covered(found[0].group, false);
    if ops::rendered(&marks, &[]) == covered {
        return "FAIL (uncovered finding still exported)".into();
    }
    marks.undo();
    marks.undo();
    if !marks.items().is_empty() {
        return "FAIL (batch needs more than one undo)".into();
    }
    s.ocr.select_all();
    s.redact_ocr_selection(&mut marks, width());
    if marks.items().is_empty() {
        return "FAIL (selection not redacted)".into();
    }
    // A white gap proves nothing unless both words beside it are covered.
    let on_line = |g: &&Glyph| (160. ..=210.).contains(&((g.rect[1] + g.rect[3]) / 2.));
    let left = words.iter().filter(on_line).find(|g| g.rect[2] < 300.);
    let right = words.iter().filter(on_line).find(|g| g.rect[0] > 700.);
    let (Some(left), Some(right)) = (left, right) else {
        return "FAIL (OCR did not read both Settings and copy)".into();
    };
    let split = ops::rendered(&marks, &[]);
    let crop = |img: &Image, [l, t, r, b]: [f32; 4]| imageops::crop_imm(img, l as u32, t as u32, (r - l) as u32, (b - t) as u32).to_image();
    if [left, right].iter().any(|g| crop(&split, g.rect) == crop(&base, g.rect)) {
        return "FAIL (Settings or copy left uncovered)".into();
    }
    if *split.get_pixel(450, 188) != Rgba([255; 4]) {
        return "FAIL (bar spans the gap between Settings and copy)".into();
    }
    format!("PASS ({n} finding(s): {kinds}; one undo, uncover leaves the export, gap split)")
}

/// A red disc on flat grey: opaque in the middle and transparent in a corner once removed.
fn disc() -> Image {
    let (grey, red) = ([128f32; 3], [220f32, 30., 30.]);
    Image::from_fn(640, 480, |x, y| {
        let d = ((x as f32 + 0.5 - 320.).powi(2) + (y as f32 + 0.5 - 240.).powi(2)).sqrt();
        let a = (150.5 - d).clamp(0., 1.);
        let [r, g, b] = [0, 1, 2].map(|i| (grey[i] + (red[i] - grey[i]) * a).round() as u8);
        Rgba([r, g, b, 255])
    })
}

/// procStatusKb: a /proc/self/status field in MB, or n/a.
fn proc_mb(field: &str) -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = status.lines().find_map(|l| l.strip_prefix(field)).and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok());
    kb.map_or_else(|| "n/a".into(), |kb| format!("{} MB", kb / 1024))
}

/// backgroundRemovalCheck. Seconds of CPU and about 2 GB at the peak when the model is there.
pub(super) fn background_removal() -> String {
    if !background::runtime_found() {
        let info = background::runtime_info();
        return format!("SKIP (no ONNX Runtime{})", if info.is_empty() { String::new() } else { format!(": {info}") });
    }
    if !background::model_installed() {
        return match background::remove(&super::dev_image()) {
            Err(_) => "SKIP (model not downloaded; refused cleanly)",
            Ok(_) => "FAIL (ran without the model)",
        }
        .into();
    }
    if background::busy() {
        return "SKIP (a removal is already running)".into();
    }
    let picture = disc();
    let started = Instant::now();
    let memory = tr("Background removal needs about %1 GB of free memory and %2 GB is free - close something and try again");
    let short_of_memory = |e: &str| memory.split("%1").flat_map(|part| part.split("%2")).all(|part| e.contains(part));
    let out = match background::remove(&picture) {
        // The refusals that come before any work: too little free memory or a run started
        // meanwhile, which are the machine, not a defect.
        Err(e) if short_of_memory(&e) || e == tr("Background removal is already running") => return format!("SKIP ({e})"),
        Err(e) => return format!("FAIL ({e})"),
        Ok(out) => out,
    };
    let ms = started.elapsed().as_millis();
    let alpha = |x, y| if out.dimensions() == picture.dimensions() { out.get_pixel(x, y)[3] as i32 } else { -1 };
    let (centre, corner) = (alpha(320, 240), alpha(10, 10));
    let pass = out.dimensions() == picture.dimensions() && centre > 200 && (0..50).contains(&corner);
    format!(
        "{} (centre alpha {centre}, corner alpha {corner}; {ms} ms, peak RSS {}, now {})",
        if pass { "PASS" } else { "FAIL" },
        proc_mb("VmHWM:"),
        proc_mb("VmRSS:")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(rect: [f32; 4], text: &str, line: i32, space_before: bool) -> Glyph {
        Glyph { rect, text: text.into(), line, space_before }
    }

    /// The words a recogniser reads off redact_image, one box a word.
    fn redact_words() -> Vec<Glyph> {
        vec![
            glyph([30., 34., 128., 66.], "server", 0, false),
            glyph([138., 34., 360., 66.], "192.168.10.20", 0, true),
            glyph([30., 104., 92., 136.], "mail", 1, false),
            glyph([102., 104., 360., 136.], "jan@example.com", 1, true),
            glyph([30., 174., 150., 206.], "Settings", 2, false),
            glyph([760., 174., 830., 206.], "copy", 2, true),
        ]
    }

    #[test]
    fn the_highlight_check_passes_on_both_numbers() {
        let words = vec![glyph([40., 35., 170., 90.], "1234", 0, false), glyph([230., 35., 360., 90.], "5678", 0, true)];
        let line = highlight_check(words, box_image());
        assert!(line.starts_with("PASS (") && line.ends_with(" highlight bars + redaction, one undo)"), "{line}");
        assert_eq!(highlight_check(Vec::new(), box_image()), "FAIL (no glyphs)");
    }

    #[test]
    fn the_auto_redact_check_passes_and_splits_the_toolbar_line() {
        assert_eq!(
            auto_redact_check(redact_words(), redact_image()),
            "PASS (2 finding(s): ip,email; one undo, uncover leaves the export, gap split)"
        );
        let no_copy = redact_words().into_iter().filter(|g| g.text != "copy").collect();
        assert_eq!(auto_redact_check(no_copy, redact_image()), "FAIL (OCR did not read both Settings and copy)");
        let no_address = redact_words().into_iter().filter(|g| !g.text.contains('@') && !g.text.contains("192")).collect();
        assert_eq!(auto_redact_check(no_address, redact_image()), "FAIL (found nothing)");
    }

    #[test]
    fn the_test_pictures_carry_their_text_where_the_checks_look() {
        let ink = |img: &Image, [l, t, r, b]: [u32; 4]| (t..b).flat_map(|y| (l..r).map(move |x| (x, y))).filter(|&(x, y)| img.get_pixel(x, y)[0] < 128).count();
        let boxes = box_image();
        assert!(ink(&boxes, [20, 20, 190, 100]) > 300 && ink(&boxes, [210, 20, 380, 100]) > 300);
        assert_eq!(ink(&boxes, [0, 0, 400, 15]) + ink(&boxes, [0, 105, 400, 120]), 0, "centred in the rects");
        let page = redact_image();
        assert!(ink(&page, [30, 170, 200, 205]) > 100 && ink(&page, [760, 170, 860, 205]) > 50, "Settings and copy");
        assert_eq!(ink(&page, [300, 160, 740, 215]), 0, "the gap on the toolbar line is paper");
    }

    #[test]
    fn the_disc_is_red_in_the_middle_and_grey_in_a_corner() {
        let d = disc();
        assert_eq!(*d.get_pixel(320, 240), Rgba([220, 30, 30, 255]));
        assert_eq!(*d.get_pixel(10, 10), Rgba([128, 128, 128, 255]));
        assert!(d.pixels().any(|p| p[1] > 30 && p[1] < 128), "the edge is antialiased");
        // Only Linux has /proc: elsewhere the smoke report says n/a.
        assert_eq!(proc_mb("VmRSS:").ends_with(" MB"), cfg!(target_os = "linux"));
        assert_eq!(proc_mb("NoSuchField:"), "n/a");
    }
}
