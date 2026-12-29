//! EditorSession: what the editor does with its picture beyond drawing on it. The status
//! line and whether the last thing said counts as exported, upload, text recognition (the
//! pick mode, Copy text, the Auto-redact scan), printing and Insert picture.
//!
//! Nothing here blocks or touches the window. Each long operation is a `begin` that says
//! what is going on and hands out a job, a blocking function for a background thread, and a
//! `finish` that says how it went. What the window owes the user afterwards (a text for the
//! clipboard, a toast) comes back as an `After` for `apply`. `Editor::session` in window.rs
//! is the caller of all of it.

use super::ops::{self, Marks};
use gpui::{App, AppContext as _, ClipboardItem, ClipboardKind};
use image::RgbaImage;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use unisic_i18n::{arg, tr, trc, trn};
use unisic_annotate::{
    Color, Point,
    ocr::{Finding, Glyph, Ocr},
};

pub const OCR_HINT: &str = "Text recognized - click a line, double-click a word, or drag for letters · Ctrl+A all · Ctrl+C copy";
pub const INSERT_TITLE: &str = "Insert a picture";

/// The Insert dialog's filter: what this build can open, under the name the save dialogs'
/// filter already has in every language.
pub fn insert_filter() -> String {
    let name = tr("Images (*.png *.jpg *.jpeg *.webp)").rsplit_once('(').map_or("", |(name, _)| name);
    format!("{name}(*.{})", ops::OPEN_EXTENSIONS.join(" *."))
}

/// A base picture's identity: the words recognised on one are good for that one only.
type Base = Arc<RgbaImage>;

/// What the window still has to do after a step: this module has no App of its own.
#[derive(Debug, Default, PartialEq)]
pub struct After {
    /// Text for the clipboard.
    pub copy: Option<String>,
    pub toast: Option<String>,
    /// The toast is an error.
    pub important: bool,
}

impl After {
    fn toast(text: impl Into<String>) -> After {
        After { toast: Some(text.into()), ..After::default() }
    }
}

pub fn apply(after: After, cx: &mut App) {
    if let Some(text) = after.copy {
        cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(text));
    }
    if let Some(text) = after.toast {
        unisic_kit::feedback::show_toast(cx, text, after.important);
    }
}

/// An upload under way: the picture as it was when it started.
pub struct UploadJob {
    pub image: RgbaImage,
    /// The file this picture is in the history as: its entry gets the link.
    pub history_file: Option<PathBuf>,
    /// `Session::edits` when it started.
    pub edits: u64,
}

/// A recognition under way, for the pick mode it was started in.
pub struct OcrJob {
    pub image: Base,
    pub seq: u64,
}

/// The recognition for the Highlight tool's text-aware strokes.
pub struct GlyphJob {
    pub image: Base,
}

pub struct Session {
    /// The status line's text; empty shows the picture's size.
    pub status: String,
    /// Whether the last thing said was a finished save, copy or upload: nothing to lose on close.
    pub exported: bool,
    /// Counts the finished exports, so the status line flashes once for each.
    pub flashes: u32,
    /// Counts the changes `sync` saw; an upload compares it to know of edits made meanwhile.
    pub edits: u64,
    seen: u64,
    uploads: u32,
    pub ocr_busy: bool,
    pub ocr_mode: bool,
    /// The recognised text and its selection. Empty outside the pick mode unless a scan left
    /// its words for the review.
    pub ocr: Ocr,
    /// What Auto-redact found in `ocr`.
    pub findings: Vec<Finding>,
    /// The picture the pick mode or the kept words belong to.
    ocr_base: Option<Base>,
    /// Bumped whenever the pick mode changes, so a recognition from before is dropped.
    seq: u64,
    ocr_error: String,
    scan_pending: bool,
    /// The scan entered the pick mode itself and leaves it when it is done.
    scan_leaves_ocr: bool,
    glyphs: Option<(Base, Vec<Glyph>)>,
    glyphs_asked: Option<Base>,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            status: String::new(),
            // A picture nothing was done to has nothing to lose.
            exported: true,
            flashes: 0,
            edits: 0,
            seen: 0,
            uploads: 0,
            ocr_busy: false,
            ocr_mode: false,
            ocr: Ocr::default(),
            findings: Vec::new(),
            ocr_base: None,
            seq: 0,
            ocr_error: String::new(),
            scan_pending: false,
            scan_leaves_ocr: false,
            glyphs: None,
            glyphs_asked: None,
        }
    }
}

fn same(a: &Option<Base>, b: &Base) -> bool {
    a.as_ref().is_some_and(|a| Arc::ptr_eq(a, b))
}

impl Session {
    pub fn set_status(&mut self, text: impl Into<String>, exported: bool) {
        (self.status, self.exported) = (text.into(), exported);
        if exported && !self.status.is_empty() {
            self.flashes = self.flashes.wrapping_add(1);
        }
    }

    /// Call after anything that may have changed the marks or the picture. Counts the edit,
    /// and leaves the pick mode when the picture under it was replaced (a turn, a resize, an
    /// undo back over one): its boxes would lie on the wrong pixels.
    pub fn sync(&mut self, marks: &Marks) {
        if marks.changes() != self.seen {
            self.seen = marks.changes();
            self.edits += 1;
        }
        if self.ocr_mode && !same(&self.ocr_base, marks.base()) {
            self.leave_ocr_mode();
        }
    }

    pub fn copied(&mut self) {
        self.set_status(tr("Copied to clipboard"), true);
    }

    pub fn uploading(&self) -> bool {
        self.uploads > 0
    }

    /// `image` is the picture with its marks; Ctrl+U starts another while one runs, as in
    /// the original.
    pub fn begin_upload(&mut self, image: RgbaImage, history_file: Option<PathBuf>) -> UploadJob {
        self.uploads += 1;
        self.set_status(trc("EditorSession", "Uploading…"), false);
        UploadJob { image, history_file, edits: self.edits }
    }

    /// `edits` is the job's. An edit made while it uploaded is not in the upload, so the
    /// picture still counts as unsaved.
    pub fn finish_upload(&mut self, edits: u64, result: Result<unisic_upload::Links, String>) -> After {
        self.uploads = self.uploads.saturating_sub(1);
        match result {
            Ok(links) => {
                // The original says "link copied" whatever the options did with the link.
                self.set_status(arg(tr("Uploaded, link copied: %1"), &[&links.link()]), edits == self.edits);
                After { copy: links.copy.then(|| links.link().to_owned()), toast: Some(links.toast(links.copy)), important: false }
            }
            Err(e) => {
                self.set_status(arg(trc("EditorSession", "Upload failed: %1"), &[&e]), false);
                After::default()
            }
        }
    }

    fn has_words(&self, base: &Base) -> bool {
        !self.ocr.glyphs().is_empty() && (self.ocr_mode || same(&self.ocr_base, base))
    }

    /// Escape or Done in the pick mode: the words go with it.
    pub fn leave_ocr_mode(&mut self) {
        self.seq += 1;
        (self.ocr, self.ocr_base) = (Ocr::default(), None);
        self.findings.clear();
        (self.ocr_mode, self.ocr_busy) = (false, false);
    }

    /// Enters the pick mode on `base`, the picture without its marks: they would be read as
    /// text. Words a scan left for this picture are used again, the model takes seconds and
    /// would give the same boxes; otherwise the job to run through `recognise`.
    pub fn start_ocr_pick(&mut self, base: &Base) -> Option<OcrJob> {
        (self.scan_pending, self.scan_leaves_ocr) = (false, false);
        self.ocr_error.clear();
        let reuse = !self.ocr_mode && self.has_words(base);
        if !self.has_words(base) {
            self.ocr = Ocr::default();
            self.findings.clear();
        }
        self.seq += 1;
        (self.ocr_mode, self.ocr_base) = (true, Some(base.clone()));
        if reuse {
            self.set_status(tr(OCR_HINT), false);
            return None;
        }
        self.ocr_busy = true;
        self.set_status(tr("Recognizing text…"), false);
        Some(OcrJob { image: base.clone(), seq: self.seq })
    }

    /// `seq` is the job's. A result for a pick mode since left or restarted is dropped.
    pub fn finish_ocr_pick(&mut self, seq: u64, result: Result<Vec<Glyph>, String>) {
        if seq != self.seq || !self.ocr_mode {
            return;
        }
        let (glyphs, error) = match result {
            Ok(glyphs) => (glyphs, String::new()),
            Err(e) => (Vec::new(), e),
        };
        self.ocr = Ocr::new(glyphs);
        self.findings = findings(&self.ocr);
        self.ocr_busy = false;
        self.ocr_error = error.clone();
        if self.scan_pending {
            self.scan_pending = false;
            if std::mem::take(&mut self.scan_leaves_ocr) {
                // The review works on the picture, not in the pick mode; the words stay for it.
                self.seq += 1;
                self.ocr_mode = false;
                self.ocr.clear_selection();
            }
            self.report_sensitive(&error);
        } else if !error.is_empty() {
            self.set_status(error, false);
        } else if self.ocr.glyphs().is_empty() {
            self.set_status(tr("No text found"), false);
        } else {
            self.set_status(tr(OCR_HINT), false);
        }
    }

    /// Words as a finished scan leaves them: out of the pick mode, kept for `base`. For the
    /// Developer pane's check, which has no model to wait for.
    pub fn seed(&mut self, base: &Base, glyphs: Vec<Glyph>) {
        self.leave_ocr_mode();
        self.start_ocr_pick(base);
        self.finish_ocr_pick(self.seq, Ok(glyphs));
        self.seq += 1;
        self.ocr_mode = false;
    }

    /// Ctrl+C in the pick mode.
    pub fn copy_ocr_selection(&mut self) -> After {
        let text = self.ocr.selected_text();
        if text.is_empty() {
            self.set_status(tr("No text selected"), false);
            return After::default();
        }
        self.set_status(tr("Copied selected text"), true);
        After { copy: Some(text), ..After::default() }
    }

    /// Marker bands over the selected text, one undo step. `color` is `ocr_highlight_color`'s.
    pub fn highlight_ocr_selection(&mut self, marks: &mut Marks, color: Color, width: f32) {
        let items = self.ocr.highlight(color, width);
        self.commit_bars(marks, items, tr("Highlighted selected text"));
    }

    /// Black bars over the selected text, one undo step.
    pub fn redact_ocr_selection(&mut self, marks: &mut Marks, width: f32) {
        let items = self.ocr.redact(width);
        self.commit_bars(marks, items, tr("Redacted selected text"));
    }

    fn commit_bars(&mut self, marks: &mut Marks, items: Vec<unisic_annotate::Item>, done: &str) {
        if items.is_empty() {
            return self.set_status(tr("No text selected"), false);
        }
        marks.add_all(items);
        // The mode stays on, so the next selection can follow.
        self.ocr.clear_selection();
        self.set_status(done, false);
    }

    /// The Auto-redact button. Reports at once over words already there; otherwise enters
    /// the pick mode for as long as the recognition takes (the job to run) and reports when
    /// `finish_ocr_pick` gets its result. The scan covers nothing itself.
    pub fn scan_sensitive(&mut self, base: &Base) -> Option<OcrJob> {
        if if self.ocr_mode { !self.ocr_busy } else { self.has_words(base) } {
            let error = if self.ocr_mode { self.ocr_error.clone() } else { String::new() };
            self.report_sensitive(&error);
            return None;
        }
        let enter = !self.ocr_mode;
        // A second scan while the first is pending keeps the first one's claim.
        let leaves = self.scan_leaves_ocr || enter;
        let job = if enter { self.start_ocr_pick(base) } else { None };
        (self.scan_pending, self.scan_leaves_ocr) = (true, leaves);
        job
    }

    /// The review closed.
    pub fn end_sensitive_scan(&mut self) {
        self.scan_pending = false;
        if std::mem::take(&mut self.scan_leaves_ocr) {
            self.leave_ocr_mode();
        }
    }

    fn report_sensitive(&mut self, ocr_error: &str) {
        let text = match (ocr_error, self.findings.len()) {
            ("", 0) => tr("Nothing sensitive found").into(),
            ("", n) => trn("Found %n item(s) to cover", n as i64),
            (error, _) => error.to_owned(),
        };
        self.set_status(text, false);
    }

    /// A review switch turned on: bars over every finding of `kinds`, one undo step.
    pub fn auto_redact(&self, marks: &mut Marks, kinds: &[&str], width: f32) -> usize {
        marks.auto_redact(&self.ocr, &self.findings, kinds, width)
    }

    /// The glyph boxes of `base` for the Highlight tool, once recognised.
    pub fn glyph_boxes(&self, base: &Base) -> Option<&[Glyph]> {
        self.glyphs.as_ref().filter(|(of, _)| Arc::ptr_eq(of, base)).map(|(_, glyphs)| glyphs.as_slice())
    }

    /// The job that recognises them; None when they are there or already asked for.
    pub fn begin_glyph_boxes(&mut self, base: &Base) -> Option<GlyphJob> {
        if self.glyph_boxes(base).is_some() || same(&self.glyphs_asked, base) {
            return None;
        }
        // Boxes of a picture since replaced are of no use.
        self.glyphs = None;
        self.glyphs_asked = Some(base.clone());
        Some(GlyphJob { image: base.clone() })
    }

    /// Errors are dropped: the stroke just stays freehand.
    pub fn finish_glyph_boxes(&mut self, job: GlyphJob, result: Result<Vec<Glyph>, String>) {
        if same(&self.glyphs_asked, &job.image) {
            self.glyphs_asked = None;
            self.glyphs = result.ok().map(|glyphs| (job.image, glyphs));
        }
    }
}

/// highlightOcrSelection's colour: marker yellow until the user picked a stroke colour.
pub fn ocr_highlight_color(stroke: Color, stroke_auto: bool, touched: bool) -> Color {
    if stroke_auto || !touched { [255, 234, 112, 255] } else { stroke }
}

/// The OCR settings a recognition runs with, read where the job starts.
pub fn ocr_options(cx: &App) -> unisic_ocr::Options {
    let s = unisic_kit::settings::get(cx);
    unisic_ocr::Options { engine: s.ocr_engine(), auto_language: s.ocr_auto_language(), languages: s.ocr_languages() }
}

/// The glyphs of `image` in reading order. Blocking: seconds on a large picture. An engine that
/// cannot run is the Err, in words for the user.
pub fn recognise(image: &RgbaImage, options: &unisic_ocr::Options) -> Result<Vec<Glyph>, String> {
    let glyph = |w: unisic_ocr::OcrWord| {
        let [l, t, width, height] = w.rect.map(|v| v as f32);
        Glyph { rect: [l, t, l + width, t + height], text: w.text, line: w.line, space_before: w.space_before }
    };
    Ok(unisic_ocr::recognize_boxes(image, options)?.into_iter().map(glyph).collect())
}

/// What the detectors find in the recognised text, as byte ranges of `ocr.all_text()`.
pub fn findings(ocr: &Ocr) -> Vec<Finding> {
    let text = ocr.all_text().0;
    // The detectors count chars.
    let bytes: Vec<usize> = text.char_indices().map(|(b, _)| b).chain([text.len()]).collect();
    let found = unisic_ocr::sensitive::find(&text).into_iter();
    found.map(|m| Finding { start: bytes[m.start], len: bytes[m.start + m.len] - bytes[m.start], kind: m.kind.into() }).collect()
}

/// Sends the job's picture to the active server as `name` (the server shows it),
/// encoded in `format`, which takes over the extension. Its history entry gets the
/// link; a picture in none gets a tile with the link alone. Blocking.
pub fn upload_blocking(job: &UploadJob, name: &str, format: &str, quality: u8) -> Result<unisic_upload::Links, String> {
    let encoded = unisic_after::save::encode(&job.image, format, quality).map_err(|e| e.to_string())?;
    let (name, mime) = (unisic_after::template::with_extension(name, encoded.ext), unisic_after::template::mime_for(encoded.ext));
    let payload = unisic_upload::Payload::Data { bytes: encoded.bytes, name, mime: mime.into() };
    let uploads = unisic_upload::Uploads::open_default().map_err(|e| e.to_string())?;
    let links = unisic_upload::upload_payload_with(&uploads, &payload, &unisic_upload::Job::default())?;
    if !links.url.is_empty() {
        let stored = unisic_history::Store::default_location().and_then(|store| {
            let linked = match &job.history_file {
                Some(of) => store.set_links(of, links.link(), &links.delete_url)?,
                None => false,
            };
            if !linked {
                store.add_link(&job.image, links.link(), &links.delete_url)?;
            }
            Ok(())
        });
        if let Err(e) = stored {
            eprintln!("unisic: capture history: {e}");
        }
    }
    Ok(links)
}

/// Copy text (AppContext::ocrImage): the toast while it runs.
pub fn copy_text_started() -> After {
    After::toast(tr("Recognizing text…"))
}

/// The text of the whole picture, a barcode's payload first. Blocking.
pub fn copy_text_blocking(image: &RgbaImage, options: &unisic_ocr::Options) -> Result<String, String> {
    unisic_ocr::recognize(image, options)
}

pub fn copy_text_done(result: Result<String, String>) -> After {
    match result {
        Err(e) => After { important: true, ..After::toast(e) },
        Ok(text) if text.is_empty() => After::toast(tr("No text found")),
        Ok(text) => After { copy: Some(text), toast: Some(tr("Text copied").into()), important: false },
    }
}

/// A GIF without ffmpeg: over the file it came from it fails (overwriteImageFile), elsewhere a
/// PNG goes instead (saveImageExact).
pub fn gif_needs_ffmpeg(over_its_file: bool) -> After {
    if over_its_file {
        After { important: true, ..After::toast(tr("GIF needs ffmpeg. Use Save as to write another format")) }
    } else {
        After::toast(tr("GIF needs ffmpeg. Saved as PNG"))
    }
}

/// App.ocrFile: the text of a picture on disk, as Copy text has it.
pub fn ocr_file(path: &Path, cx: &mut App) {
    let Ok(image) = image::open(path) else { return apply(After::toast(tr("Nothing to recognize")), cx) };
    apply(copy_text_started(), cx);
    let (image, options) = (image.to_rgba8(), ocr_options(cx));
    let done = cx.background_spawn(async move { copy_text_blocking(&image, &options) });
    cx.spawn(async move |cx| {
        let result = done.await;
        cx.update(|cx| apply(copy_text_done(result), cx));
    })
    .detach();
}

/// Insert picture: the file at `path` as a mark centred on `centre`.
pub fn insert_image_file(marks: &mut Marks, path: &Path, centre: Point) -> After {
    if ops::insert_file(marks, path, centre) {
        return After::default();
    }
    After::toast(arg(tr("Could not open %1 as a picture"), &[&path.file_name().unwrap_or_default().to_string_lossy()]))
}


/// removeBackground's answer: the status line, and the picture to put in when nothing was
/// changed while it ran (`edits` when it started, and now).
pub fn background_removed(started: u64, now: u64, result: Result<RgbaImage, String>) -> (String, Option<RgbaImage>) {
    match result {
        Err(why) => (why, None),
        Ok(_) if started != now => (tr("The picture changed while the background was being removed - run it again").into(), None),
        Ok(cut) => (tr("Background removed").into(), Some(cut)),
    }
}

/// The print job's name: the edited file's, or the app's for a fresh capture.
pub fn print_title(file_name: Option<&str>) -> String {
    file_name.unwrap_or("Unisic").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use unisic_annotate::{Item, Shape};

    fn base() -> Base {
        Arc::new(RgbaImage::from_pixel(400, 100, Rgba([255; 4])))
    }

    /// `text` as one line of 10 px glyphs from x = 10, a space wherever it has one.
    fn line(text: &str) -> Vec<Glyph> {
        let mut out = Vec::new();
        let mut space = false;
        for (i, c) in text.chars().enumerate() {
            if c == ' ' {
                space = true;
                continue;
            }
            let x = 10. + i as f32 * 10.;
            out.push(Glyph { rect: [x, 40., x + 9., 56.], text: c.to_string(), line: 0, space_before: std::mem::take(&mut space) });
        }
        out
    }

    fn links(url: &str) -> unisic_upload::Links {
        unisic_upload::Links { url: url.into(), copy: true, ..Default::default() }
    }

    #[test]
    fn the_insert_dialog_offers_what_can_be_opened() {
        let filters = unisic_kit::dialog::name_filters(&insert_filter());
        assert!(filters.len() == 1 && !filters[0].name.is_empty());
        let offered: Vec<String> = filters[0].patterns.iter().map(|p| p.to_string()).collect();
        assert_eq!(offered, ops::OPEN_EXTENSIONS.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>());
        assert!(ops::OPEN_EXTENSIONS.iter().all(|e| image::ImageFormat::from_extension(e).is_some_and(|f| f.reading_enabled())));
    }

    #[test]
    fn only_a_finished_export_flashes_the_status_line() {
        let mut s = Session::default();
        s.set_status("Recognizing", false);
        s.set_status("", true);
        assert_eq!(s.flashes, 0);
        s.copied();
        s.set_status("Saved to /tmp/a.png", true);
        assert_eq!(s.flashes, 2, "each export restarts it");
    }

    #[test]
    fn every_status_and_whether_it_counts_as_exported() {
        let said = |s: &Session| (s.status.clone(), s.exported);
        let mut s = Session::default();
        assert_eq!(said(&s), (String::new(), true), "nothing done, nothing to lose");
        let mut marks = Marks::on(base());

        s.copied();
        assert_eq!(said(&s), ("Copied to clipboard".into(), true));

        let job = s.begin_upload((**marks.base()).clone(), None);
        assert_eq!((said(&s), s.uploading()), (("Uploading…".into(), false), true));
        let after = s.finish_upload(job.edits, Ok(links("https://h.test/a.png")));
        assert_eq!(said(&s), ("Uploaded, link copied: https://h.test/a.png".into(), true));
        assert_eq!(after, After { copy: Some("https://h.test/a.png".into()), toast: Some("Uploaded, link copied".into()), important: false });
        assert!(!s.uploading());
        let job = s.begin_upload((**marks.base()).clone(), None);
        assert_eq!(s.finish_upload(job.edits, Err("no server".into())), After::default());
        assert_eq!(said(&s), ("Upload failed: no server".into(), false));

        let job = s.start_ocr_pick(marks.base()).expect("nothing recognised yet");
        assert_eq!((said(&s), s.ocr_mode, s.ocr_busy), (("Recognizing text…".into(), false), true, true));
        s.finish_ocr_pick(job.seq, Ok(line("mail bob@example.com now")));
        assert_eq!((said(&s), s.ocr_mode, s.ocr_busy), ((OCR_HINT.into(), false), true, false));

        assert_eq!(s.copy_ocr_selection(), After::default());
        assert_eq!(said(&s), ("No text selected".into(), false));
        s.highlight_ocr_selection(&mut marks, [255, 234, 112, 255], 4.);
        s.redact_ocr_selection(&mut marks, 4.);
        assert_eq!((said(&s), marks.items().len()), (("No text selected".into(), false), 0));

        s.ocr.select_all();
        assert_eq!(s.copy_ocr_selection(), After { copy: Some("mail bob@example.com now".into()), toast: None, important: false });
        assert_eq!(said(&s), ("Copied selected text".into(), true));
        s.highlight_ocr_selection(&mut marks, [255, 234, 112, 255], 4.);
        assert_eq!(said(&s), ("Highlighted selected text".into(), false));
        assert!(matches!(marks.items()[0].shape, Shape::Band(..)) && s.ocr.selection().is_none(), "the selection is spent, the mode stays");
        s.ocr.select_all();
        s.redact_ocr_selection(&mut marks, 4.);
        assert_eq!((said(&s), marks.items().len(), s.ocr_mode), (("Redacted selected text".into(), false), 2, true));

        // The same picture again: no text, then the engine's own words.
        s.leave_ocr_mode();
        let job = s.start_ocr_pick(marks.base()).expect("leaving dropped the words");
        s.finish_ocr_pick(job.seq, Ok(Vec::new()));
        assert_eq!(said(&s), ("No text found".into(), false));
        let job = s.start_ocr_pick(marks.base()).expect("no words to use again");
        s.finish_ocr_pick(job.seq, Err("ONNX Runtime or the model is missing".into()));
        assert_eq!((said(&s), s.ocr_busy), (("ONNX Runtime or the model is missing".into(), false), false));
    }

    #[test]
    fn a_cut_out_goes_in_only_onto_the_picture_it_was_made_from() {
        let cut = RgbaImage::new(2, 2);
        assert_eq!(background_removed(3, 3, Ok(cut.clone())), ("Background removed".into(), Some(cut.clone())));
        assert_eq!(background_removed(3, 4, Ok(cut)), ("The picture changed while the background was being removed - run it again".into(), None));
        assert_eq!(background_removed(3, 3, Err("Background removal is already running".into())), ("Background removal is already running".into(), None));
    }

    #[test]
    fn an_upload_counts_as_exported_only_without_an_edit_meanwhile() {
        let mut s = Session::default();
        let mut marks = Marks::on(base());
        s.sync(&marks);
        let job = s.begin_upload((**marks.base()).clone(), None);
        // A second one started meanwhile keeps the button busy until both are back.
        let second = s.begin_upload((**marks.base()).clone(), None);
        marks.add(Item::new(Shape::Line([0., 0.], [50., 50.]), [255, 0, 0, 255], 4.));
        s.sync(&marks);
        s.sync(&marks);
        assert_eq!(s.edits, 1, "one change, however often it is looked at");
        s.finish_upload(job.edits, Ok(links("https://h.test/a")));
        assert_eq!((s.status.as_str(), s.exported, s.uploading()), ("Uploaded, link copied: https://h.test/a", false, true));
        s.finish_upload(second.edits, Ok(links("https://h.test/b")));
        assert!(!s.exported && !s.uploading());
        let job = s.begin_upload((**marks.base()).clone(), None);
        s.finish_upload(job.edits, Ok(links("https://h.test/c")));
        assert!(s.exported);
    }

    // Real curl against a loopback server of the test's own, in a data folder of its own.
    #[test]
    fn the_upload_goes_in_its_format_and_a_picture_in_no_entry_gets_a_link_tile() {
        use std::io::{BufRead, BufReader, Read, Write};
        if unisic_upload::find_curl().is_none() {
            return eprintln!("skipped: no curl");
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (sent, got) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut line, mut length) = (String::new(), 0);
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    if let Some(l) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = l.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                let _ = sent.send(body);
                let answer = r#"{"url":"https://h.test/e"}"#;
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            }
        });
        let _data = crate::TEST_DATA.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("unisic-page-edit-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        unsafe { std::env::set_var("UNISIC_DATA", &dir) };
        let mut uploads = unisic_upload::Uploads::open_default().unwrap();
        let local = serde_json::json!({ "name": "Local", "requestUrl": url, "fileFormName": "file", "urlPath": "$json:url$" });
        uploads.save_destination(serde_json::from_value(local).unwrap(), "").unwrap();
        uploads.set_active("Local").unwrap();
        let store = unisic_history::Store::default_location().unwrap();
        let mut s = Session::default();
        let picture = RgbaImage::from_pixel(6, 3, Rgba([30, 60, 90, 255]));

        let links = upload_blocking(&s.begin_upload(picture.clone(), None), "Screenshot.png", "jpg", 80).unwrap();
        let body = got.recv().unwrap();
        let has = |part: &[u8]| body.windows(part.len()).any(|w| w == part);
        assert!(links.url == "https://h.test/e" && has(b"filename=\"Screenshot.jpg\"") && has(b"\xff\xd8\xff"));
        let entries = store.load().unwrap();
        assert_eq!((entries.len(), entries[0].file.as_os_str().is_empty(), entries[0].width), (1, true, 6));

        // A picture History has gets the link on its own entry, and no second tile.
        let file = dir.join("kept.png");
        picture.save(&file).unwrap();
        store.add(&file, &picture).unwrap();
        upload_blocking(&s.begin_upload(picture, Some(file.clone())), "kept.png", "png", 80).unwrap();
        let entries = store.load().unwrap();
        assert_eq!((entries.len(), entries[0].file == file, entries[0].url.as_str()), (2, true, "https://h.test/e"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upload_toasts_follow_the_options() {
        let mut s = Session::default();
        let toast = |s: &mut Session, links| s.finish_upload(0, Ok(links));
        let quiet = unisic_upload::Links { url: "https://h.test/a".into(), ..Default::default() };
        assert_eq!(toast(&mut s, quiet), After { copy: None, toast: Some("Uploaded: https://h.test/a".into()), important: false });
        assert_eq!(toast(&mut s, unisic_upload::Links::default()), After { copy: None, toast: Some("Uploaded".into()), important: false });
        let short = unisic_upload::Links { short_url: "https://s.test/x".into(), server: "ftp".into(), fell_back_from: "imgur".into(), fell_back_why: "timeout".into(), ..links("https://h.test/a") };
        assert_eq!(toast(&mut s, short), After { copy: Some("https://s.test/x".into()), toast: Some("imgur failed, uploaded to ftp, link copied. timeout".into()), important: false });
        assert_eq!(s.status, "Uploaded, link copied: https://s.test/x");
    }

    #[test]
    fn the_scan_reports_in_english_plurals_and_leaves_the_mode_it_entered() {
        unisic_i18n::set_language("en");
        let mut s = Session::default();
        let base = base();
        let job = s.scan_sensitive(&base).expect("the scan has to recognise first");
        assert_eq!((s.status.as_str(), s.ocr_mode, s.ocr_busy), ("Recognizing text…", true, true));
        assert!(s.scan_sensitive(&base).is_none(), "a second press waits for the first");
        s.finish_ocr_pick(job.seq, Ok(line("bob@example.com")));
        assert_eq!((s.status.as_str(), s.exported, s.ocr_mode), ("Found 1 item to cover", false, false));
        assert_eq!(s.findings.len(), 1);

        // The words stay for the review and for a pick on the same picture.
        assert!(s.scan_sensitive(&base).is_none());
        assert_eq!(s.status, "Found 1 item to cover");
        s.end_sensitive_scan();
        assert!(s.start_ocr_pick(&base).is_none(), "the scan's words are used again");
        assert_eq!((s.status.as_str(), s.ocr_mode), (OCR_HINT, true));
        // In the mode the scan reports at once and leaves it on.
        assert!(s.scan_sensitive(&base).is_none());
        s.end_sensitive_scan();
        assert!(s.ocr_mode);
        s.leave_ocr_mode();

        for (text, said) in [("a@b.example c@d.example 192.168.10.20", "Found 3 items to cover"), ("plain words here", "Nothing sensitive found")] {
            let job = s.scan_sensitive(&base).expect("left the mode, the words went");
            s.finish_ocr_pick(job.seq, Ok(line(text)));
            assert_eq!(s.status, said);
            s.end_sensitive_scan();
            s.leave_ocr_mode();
        }
        let job = s.scan_sensitive(&base).unwrap();
        s.finish_ocr_pick(job.seq, Err("Text recognition failed (PaddleOCR: x).".into()));
        assert_eq!((s.status.as_str(), s.ocr_mode), ("Text recognition failed (PaddleOCR: x).", false));

        // The review closed before the recognition came back: the mode goes, the result is dropped.
        let mut s = Session::default();
        let job = s.scan_sensitive(&base).unwrap();
        s.end_sensitive_scan();
        assert!(!s.ocr_mode && !s.ocr_busy);
        s.finish_ocr_pick(job.seq, Ok(line("bob@example.com")));
        assert_eq!((s.status.as_str(), s.findings.len()), ("Recognizing text…", 0));
    }

    #[test]
    fn words_and_glyph_boxes_are_kept_for_their_picture_only() {
        let mut s = Session::default();
        let mut marks = Marks::on(base());
        let job = s.scan_sensitive(marks.base()).unwrap();
        s.finish_ocr_pick(job.seq, Ok(line("bob@example.com")));
        // A mark on the same picture keeps the words.
        marks.add(Item::new(Shape::Line([0., 0.], [50., 50.]), [255, 0, 0, 255], 4.));
        s.sync(&marks);
        assert!(s.start_ocr_pick(marks.base()).is_none());
        // A turn bakes a new picture: the mode is left, and a new pick recognises again.
        s.leave_ocr_mode();
        let job = s.scan_sensitive(marks.base()).unwrap();
        s.finish_ocr_pick(job.seq, Ok(line("bob@example.com")));
        ops::turn(&mut marks, ops::Turn::Left);
        s.sync(&marks);
        let job = s.start_ocr_pick(marks.base()).expect("another picture");
        // Undo brings the old picture back under a pick still running: its result is stale.
        marks.undo();
        s.sync(&marks);
        s.finish_ocr_pick(job.seq, Ok(line("late")));
        assert!(!s.ocr_mode && s.ocr.glyphs().is_empty());

        let first = marks.base().clone();
        let job = s.begin_glyph_boxes(&first).expect("none yet");
        assert!(s.begin_glyph_boxes(&first).is_none(), "asked once");
        assert!(s.glyph_boxes(&first).is_none());
        s.finish_glyph_boxes(job, Ok(line("ab")));
        assert_eq!(s.glyph_boxes(&first).map(<[_]>::len), Some(2));
        assert!(s.begin_glyph_boxes(&first).is_none(), "kept while the picture is the same");
        ops::turn(&mut marks, ops::Turn::Right);
        assert!(s.glyph_boxes(marks.base()).is_none());
        let job = s.begin_glyph_boxes(marks.base()).expect("a new picture");
        s.finish_glyph_boxes(job, Err("no model".into()));
        assert!(s.glyph_boxes(marks.base()).is_none() && s.begin_glyph_boxes(marks.base()).is_some(), "a failure may be asked again");
    }

    #[test]
    fn findings_are_byte_ranges_of_the_text() {
        // Two bytes a letter before the address.
        let ocr = Ocr::new(line("żółć bob@example.com"));
        let text = ocr.all_text().0;
        let found = findings(&ocr);
        assert_eq!(found.len(), 1);
        assert_eq!((&text[found[0].start..found[0].start + found[0].len], found[0].kind.as_str()), ("bob@example.com", "email"));
    }

    #[test]
    fn copy_text_insert_and_print_say_what_the_original_says() {
        assert_eq!(copy_text_started(), After::toast("Recognizing text…"));
        assert_eq!(copy_text_done(Ok(String::new())), After::toast("No text found"));
        assert_eq!(copy_text_done(Ok("hello".into())), After { copy: Some("hello".into()), toast: Some("Text copied".into()), important: false });
        assert_eq!(copy_text_done(Err("Text recognition failed".into())), After { important: true, ..After::toast("Text recognition failed") });
        assert_eq!(copy_text_blocking(&RgbaImage::new(0, 0), &Default::default()), Err("No image to recognize".into()));
        assert_eq!(gif_needs_ffmpeg(true), After { important: true, ..After::toast("GIF needs ffmpeg. Use Save as to write another format") });
        assert_eq!(gif_needs_ffmpeg(false), After::toast("GIF needs ffmpeg. Saved as PNG"));

        let mut marks = Marks::on(base());
        let dir = std::env::temp_dir().join(format!("unisic-session-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (bad, good) = (dir.join("notes.png"), dir.join("dot.png"));
        std::fs::write(&bad, b"not a picture").unwrap();
        assert_eq!(insert_image_file(&mut marks, &bad, [200., 50.]), After::toast("Could not open notes.png as a picture"));
        assert!(marks.is_empty());
        // Larger than the picture: scaled once into 60% of it, centred on the point.
        RgbaImage::from_pixel(800, 100, Rgba([0, 0, 255, 255])).save(&good).unwrap();
        assert_eq!(insert_image_file(&mut marks, &good, [200., 50.]), After::default());
        assert_eq!(marks.items()[0].bounds(), [80., 35., 320., 65.]);
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!((print_title(None), print_title(Some("shot.png"))), ("Unisic".to_owned(), "shot.png".to_owned()));
        assert_eq!(ocr_highlight_color([1, 2, 3, 255], false, true), [1, 2, 3, 255]);
        assert_eq!(ocr_highlight_color([1, 2, 3, 255], true, true), [255, 234, 112, 255]);
        assert_eq!(ocr_highlight_color([1, 2, 3, 255], false, false), [255, 234, 112, 255]);
    }

    /// Text drawn into a picture, recognised, scanned and covered: the saved image has the
    /// address under a black bar and the words beside it untouched.
    #[test]
    fn auto_redact_covers_an_address_end_to_end() {
        unisic_i18n::set_language("en");
        if let Err(why) = unisic_ocr::paddle_usable() {
            eprintln!("skipped: PaddleOCR cannot run here ({why})");
            return;
        }
        let mut page = RgbaImage::from_pixel(900, 220, Rgba([255; 4]));
        let mut text = Item::new(Shape::Text { at: [40., 40.], text: "Invoice sent to\nbob.smith@example.com today".into() }, [0, 0, 0, 255], 4.);
        (text.size, text.style.background, text.style.background_color) = (40., true, [255; 4]);
        unisic_annotate::composite(&mut page, 900, 220, [0., 0.], [&text]);
        let mut marks = Marks::on(Arc::new(page));
        let mut s = Session::default();

        let job = s.scan_sensitive(marks.base()).expect("recognition is needed");
        let result = recognise(&job.image, &Default::default());
        s.finish_ocr_pick(job.seq, result);
        let read = s.ocr.all_text().0;
        assert_eq!(s.status, "Found 1 item to cover", "recognised: {read:?}");
        assert_eq!(s.findings[0].kind, "email");
        let found = &read[s.findings[0].start..s.findings[0].start + s.findings[0].len];
        assert!(found.contains("@example.com"), "found {found:?}");

        assert_eq!(s.auto_redact(&mut marks, &["email"], 4.), 1);
        let bar = marks.items()[0].bounds();
        let out = ops::rendered(&marks, &[]);
        // The share of dark pixels in a box.
        let ink = |[l, t, r, b]: [f32; 4]| {
            let dark = (t as u32..b as u32).flat_map(|y| (l as u32..r as u32).map(move |x| (x, y))).filter(|&(x, y)| out.get_pixel(x, y)[0] < 128).count();
            dark as f32 / ((r as u32 - l as u32) * (b as u32 - t as u32)) as f32
        };
        assert!(bar[2] - bar[0] > 300. && bar[1] > 80., "the bar lies on the second line: {bar:?}");
        assert_eq!(ink([bar[0] + 2., bar[1] + 2., bar[2] - 2., bar[3] - 2.]), 1., "the address is solid black");
        // The first line and the word after the address still read as text: some ink, mostly paper.
        for beside in [[40., 40., 400., 80.], [bar[2] + 4., bar[1], 880., bar[3]]] {
            assert!(ink(beside) > 0.02 && ink(beside) < 0.5, "ink {} in {beside:?}", ink(beside));
        }
        // Switched off in the review, the bar stays out of the export.
        let group = marks.redactions()[0].group;
        assert!(marks.set_redaction_covered(group, false));
        let out = ops::rendered(&marks, &[]);
        assert!((bar[1] as u32..bar[3] as u32).any(|y| out.get_pixel(bar[0] as u32 + 2, y)[0] > 128));
    }
}
