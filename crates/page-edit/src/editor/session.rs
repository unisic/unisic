//! EditorSession: what the editor does with its picture beyond drawing on it. The status
//! line and whether the last thing said counts as exported, upload, text recognition (the
//! pick mode, Copy text, the Auto-redact scan), printing and Insert picture.
//!
//! Nothing here blocks or touches the window. Each long operation is a `begin` that says
//! what is going on and hands out a job, a blocking function for a background thread, and a
//! `finish` that says how it went. What the window owes the user afterwards (a text for the
//! clipboard, a toast) comes back as an `After` for `apply`. With `self.session: Session`
//! and `self.marks: ops::Marks` on the window:
//!
//! ```ignore
//! // After anything that may have changed the marks or the picture (or first thing in render):
//! self.session.sync(&self.marks);
//!
//! // Copy button, once the image is on the clipboard:
//! self.session.copied();
//!
//! // Upload (Ctrl+U); `file` is the file this picture is in the history as, if any:
//! let job = self.session.begin_upload(self.composited(), file);
//! cx.spawn(async move |this, cx| {
//!     let (edits, result) = (job.edits, cx.background_spawn(async move { session::upload_blocking(&job) }).await);
//!     this.update(cx, |this, cx| {
//!         this.session.sync(&this.marks);
//!         session::apply(this.session.finish_upload(edits, result), cx);
//!         cx.notify();
//!     })
//! }).detach();
//!
//! // More > Select text… (and the review's "Select text to cover…"):
//! if let Some(job) = self.session.start_ocr_pick(self.marks.base()) { self.recognise(job, cx) }
//! // Auto-redact button, with the review opening next to it:
//! if let Some(job) = self.session.scan_sensitive(self.marks.base()) { self.recognise(job, cx) }
//! fn recognise(&mut self, job: session::OcrJob, cx: &mut Context<Self>) {
//!     cx.spawn(async move |this, cx| {
//!         let (seq, result) = (job.seq, cx.background_spawn(async move { session::recognise(&job.image) }).await);
//!         this.update(cx, |this, cx| { this.session.finish_ocr_pick(seq, result); cx.notify() })
//!     }).detach();
//! }
//! // The review closing: self.session.end_sensitive_scan();   Escape or Done: self.session.leave_ocr_mode();
//! // The pick mode's pointer and painting go to `self.session.ocr` (unisic_annotate::ocr::Ocr).
//!
//! // In OCR mode: Ctrl+C, Highlight, Redact:
//! session::apply(self.session.copy_ocr_selection(), cx);
//! self.session.highlight_ocr_selection(&mut self.marks, colour, width);   // colour: session::ocr_highlight_color(..)
//! self.session.redact_ocr_selection(&mut self.marks, width);
//! // The review's switches:
//! self.session.auto_redact(&mut self.marks, &[kind], width);   self.marks.remove_redactions(kind);
//! self.marks.set_redaction_covered(group, on);
//!
//! // The Highlight tool's text-aware strokes (glyphBoxesRequested), whenever that tool is picked:
//! if let Some(job) = self.session.begin_glyph_boxes(self.marks.base()) {
//!     cx.spawn(async move |this, cx| {
//!         let result = cx.background_spawn({ let image = job.image.clone(); async move { session::recognise(&image) } }).await;
//!         this.update(cx, |this, _| this.session.finish_glyph_boxes(job, result))
//!     }).detach();
//! }
//! self.drawing.glyphs = self.session.glyph_boxes(self.marks.base()).map(<[_]>::to_vec);
//!
//! // Copy text (the whole picture's text, a barcode first):
//! session::apply(session::copy_text_started(), cx);
//! let image = self.composited();
//! cx.spawn(async move |_, cx| {
//!     let result = cx.background_spawn(async move { session::copy_text_blocking(&image) }).await;
//!     cx.update(|cx| session::apply(session::copy_text_done(result), cx))
//! }).detach();
//!
//! // Print… (Ctrl+P); `name` is the edited file's name:
//! let (image, title) = (self.composited(), session::print_title(name));
//! cx.spawn(async move |this, cx| {
//!     let result = cx.background_spawn(async move { session::print_blocking(&image, &title) }).await;
//!     this.update(cx, |this, cx| { this.session.finish_print(result); cx.notify() })
//! }).detach();
//!
//! // Insert picture, with the path the open dialog gave (title INSERT_TITLE, types INSERT_EXTENSIONS):
//! session::apply(session::insert_image_file(&mut self.marks, &path, centre), cx);
//!
//! // The Auto-redact list (self.review: Option<review::Review>), as a late child of the root.
//! // Opening: self.review = Some(review::Review::open_from(button_bounds, floating_layout));
//! let entity = cx.entity();
//! root.children(self.review.as_mut().map(|r| {
//!     let counts = unisic_annotate::ocr::sensitive_counts(&self.session.findings);
//!     review::render(r, &counts, &self.marks.redactions(), self.session.ocr_busy, &self.session.status, window,
//!         move |event, _, cx| entity.update(cx, |this, cx| { this.review_event(event); cx.notify() }))
//! }))
//! // review_event: Close -> self.review = None, end_sensitive_scan(); Kind / Finding -> the
//! // switches above; SelectText -> close, then start_ocr_pick.
//!
//! // The sticker library (self.library: Option<stickers::Library>), as the root's last child.
//! // Opening: self.library = Some(stickers::Library::open_for(&self.sticker));
//! root.children(self.library.as_ref().map(|l| stickers::render(l, &self.sticker, window,
//!     move |event, _, cx| entity.update(cx, |this, cx| { this.sticker_event(event); cx.notify() }))))
//! // sticker_event: Close -> self.library = None; otherwise
//! // if let Some(s) = library.handle(&event) { stickers::add_recent(&s); self.pick_sticker(s); self.library = None }
//! // pick_sticker (also the quick row, stickers::quick_row(), and the pointer, stickers::POINTER):
//! // self.sticker = s; stickers::choose(&mut self.drawing, &self.sticker);
//! ```

use super::ops::{self, Marks};
use gpui::{App, ClipboardItem};
use image::RgbaImage;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use unisic_annotate::{
    Color, Point,
    ocr::{Finding, Glyph, Ocr},
};

pub const OCR_HINT: &str = "Text recognized - click a line, double-click a word, or drag for letters · Ctrl+A all · Ctrl+C copy";
pub const INSERT_TITLE: &str = "Insert a picture";
// shortcut: no svg, which the original's filter offers: this build has no SVG image
// decoder, so offering it would only end in the "Could not open" toast.
pub const INSERT_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

/// A base picture's identity: the words recognised on one are good for that one only.
type Base = Arc<RgbaImage>;

/// What the window still has to do after a step: this module has no App of its own.
#[derive(Debug, Default, PartialEq)]
pub struct After {
    /// Text for the clipboard.
    pub copy: Option<String>,
    pub toast: Option<String>,
}

impl After {
    fn toast(text: impl Into<String>) -> After {
        After { copy: None, toast: Some(text.into()) }
    }
}

pub fn apply(after: After, cx: &mut App) {
    if let Some(text) = after.copy {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
    if let Some(text) = after.toast {
        crate::open::show_toast(text, cx);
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
        self.set_status("Copied to clipboard", true);
    }

    pub fn uploading(&self) -> bool {
        self.uploads > 0
    }

    /// `image` is the picture with its marks; Ctrl+U starts another while one runs, as in
    /// the original.
    pub fn begin_upload(&mut self, image: RgbaImage, history_file: Option<PathBuf>) -> UploadJob {
        self.uploads += 1;
        self.set_status("Uploading…", false);
        UploadJob { image, history_file, edits: self.edits }
    }

    /// `edits` is the job's. An edit made while it uploaded is not in the upload, so the
    /// picture still counts as unsaved.
    pub fn finish_upload(&mut self, edits: u64, result: Result<unisic_upload::Links, String>) -> After {
        self.uploads = self.uploads.saturating_sub(1);
        match result {
            Ok(links) => {
                // The original says "link copied" whatever the options did with the link.
                self.set_status(format!("Uploaded, link copied: {}", links.link()), edits == self.edits);
                let toast = if !links.note.is_empty() {
                    links.note.clone()
                } else if links.url.is_empty() {
                    "Uploaded".into()
                } else if links.copy {
                    "Uploaded, link copied".into()
                } else {
                    format!("Uploaded: {}", links.link())
                };
                After { copy: links.copy.then(|| links.link().to_owned()), toast: Some(toast) }
            }
            Err(e) => {
                self.set_status(format!("Upload failed: {e}"), false);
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
            self.set_status(OCR_HINT, false);
            return None;
        }
        self.ocr_busy = true;
        self.set_status("Recognizing text…", false);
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
            self.set_status("No text found", false);
        } else {
            self.set_status(OCR_HINT, false);
        }
    }

    /// Ctrl+C in the pick mode.
    pub fn copy_ocr_selection(&mut self) -> After {
        let text = self.ocr.selected_text();
        if text.is_empty() {
            self.set_status("No text selected", false);
            return After::default();
        }
        self.set_status("Copied selected text", true);
        After { copy: Some(text), toast: None }
    }

    /// Marker bands over the selected text, one undo step. `color` is `ocr_highlight_color`'s.
    pub fn highlight_ocr_selection(&mut self, marks: &mut Marks, color: Color, width: f32) {
        let items = self.ocr.highlight(color, width);
        self.commit_bars(marks, items, "Highlighted selected text");
    }

    /// Black bars over the selected text, one undo step.
    pub fn redact_ocr_selection(&mut self, marks: &mut Marks, width: f32) {
        let items = self.ocr.redact(width);
        self.commit_bars(marks, items, "Redacted selected text");
    }

    fn commit_bars(&mut self, marks: &mut Marks, items: Vec<unisic_annotate::Item>, done: &str) {
        if items.is_empty() {
            return self.set_status("No text selected", false);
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
            ("", 0) => "Nothing sensitive found".into(),
            ("", 1) => "Found 1 item to cover".into(),
            ("", n) => format!("Found {n} items to cover"),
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

    // shortcut: says so on the status line, where the original's print dialog is its own
    // feedback; drop the success line once there is a dialog.
    pub fn finish_print(&mut self, result: Result<(), String>) {
        self.set_status(result.map_or_else(|e| e, |()| "Sent to the printer".into()), false);
    }
}

/// highlightOcrSelection's colour: marker yellow until the user picked a stroke colour.
pub fn ocr_highlight_color(stroke: Color, stroke_auto: bool, touched: bool) -> Color {
    if stroke_auto || !touched { [255, 234, 112, 255] } else { stroke }
}

/// The glyphs of `image` in reading order. Blocking: seconds on a large picture. A missing
/// ONNX Runtime or model is the Err, in words for the user.
pub fn recognise(image: &RgbaImage) -> Result<Vec<Glyph>, String> {
    let glyph = |w: unisic_ocr::OcrWord| {
        let [l, t, width, height] = w.rect.map(|v| v as f32);
        Glyph { rect: [l, t, l + width, t + height], text: w.text, line: w.line, space_before: w.space_before }
    };
    Ok(unisic_ocr::recognize_boxes(image)?.into_iter().map(glyph).collect())
}

/// What the detectors find in the recognised text, as byte ranges of `ocr.all_text()`.
pub fn findings(ocr: &Ocr) -> Vec<Finding> {
    let text = ocr.all_text().0;
    // The detectors count chars.
    let bytes: Vec<usize> = text.char_indices().map(|(b, _)| b).chain([text.len()]).collect();
    let found = unisic_ocr::sensitive::find(&text).into_iter();
    found.map(|m| Finding { start: bytes[m.start], len: bytes[m.start + m.len] - bytes[m.start], kind: m.kind.into() }).collect()
}

/// Sends the job's picture to the active server. Blocking.
pub fn upload_blocking(job: &UploadJob) -> Result<unisic_upload::Links, String> {
    let dir = unisic_upload::data_dir().map_err(|e| e.to_string())?.join("uploads");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Named like a capture: the server shows the name.
    let file = unisic_capture::save_new(&job.image, &dir).map_err(|e| e.to_string())?;
    let result = unisic_upload::upload_file(&file, &unisic_upload::Job::default());
    let _ = std::fs::remove_file(&file);
    let links = result?;
    // shortcut: a picture that is in no history entry gets none for its link, where the
    // original adds a link-only tile; add one once the history store takes an entry without a file.
    if let (Some(of), false) = (&job.history_file, links.url.is_empty()) {
        let _ = unisic_history::Store::default_location().and_then(|store| store.set_links(of, links.link(), &links.delete_url));
    }
    Ok(links)
}

/// Copy text (AppContext::ocrImage): the toast while it runs.
pub fn copy_text_started() -> After {
    After::toast("Recognizing text…")
}

/// The text of the whole picture, a barcode's payload first. Blocking.
pub fn copy_text_blocking(image: &RgbaImage) -> Result<String, String> {
    unisic_ocr::recognize(image)
}

pub fn copy_text_done(result: Result<String, String>) -> After {
    match result {
        Err(e) => After::toast(e),
        Ok(text) if text.is_empty() => After::toast("No text found"),
        Ok(text) => After { copy: Some(text), toast: Some("Text copied".into()) },
    }
}

/// Insert picture: the file at `path` as a mark centred on `centre`.
pub fn insert_image_file(marks: &mut Marks, path: &Path, centre: Point) -> After {
    if ops::insert_file(marks, path, centre) {
        return After::default();
    }
    After::toast(format!("Could not open {} as a picture", path.file_name().unwrap_or_default().to_string_lossy()))
}

/// The remover is a separate model the original downloads; this port has none, and the
/// window hides the control as the original does without it.
pub fn background_remover_available() -> bool {
    false
}

/// The print job's name: the edited file's, or the app's for a fresh capture.
pub fn print_title(file_name: Option<&str>) -> String {
    file_name.unwrap_or("Unisic").to_owned()
}

fn print_command(title: &str, file: &Path) -> (&'static str, Vec<std::ffi::OsString>) {
    ("lp", vec!["-t".into(), title.into(), "--".into(), file.into()])
}

// shortcut: straight to the default printer through CUPS, no dialog to pick a printer or
// a page setup (gpui has none, the original uses Qt's), and nothing on Windows; go
// through the print portal and ShellExecute "print" when that matters.
/// Prints `image`. Blocking, for the time `lp` takes to queue the file.
pub fn print_blocking(image: &RgbaImage, title: &str) -> Result<(), String> {
    if cfg!(windows) {
        return Err("Printing is not part of this build yet".into());
    }
    let dir = unisic_upload::data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("print-{}.png", std::process::id()));
    ops::save(image, &file).map_err(|e| format!("Printing failed: {e}"))?;
    let (program, args) = print_command(title, &file);
    // lp copies the file into the spool before it returns.
    let output = std::process::Command::new(program).args(args).output();
    let _ = std::fs::remove_file(&file);
    match output {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("Printing failed: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("Printing needs CUPS (the lp command was not found)".into()),
        Err(e) => Err(format!("Printing failed: {e}")),
    }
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
        assert_eq!(after, After { copy: Some("https://h.test/a.png".into()), toast: Some("Uploaded, link copied".into()) });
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
        assert_eq!(s.copy_ocr_selection(), After { copy: Some("mail bob@example.com now".into()), toast: None });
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

        s.finish_print(Err("Printing needs CUPS (the lp command was not found)".into()));
        assert_eq!(said(&s), ("Printing needs CUPS (the lp command was not found)".into(), false));
        assert!(!background_remover_available());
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

    #[test]
    fn upload_toasts_follow_the_options() {
        let mut s = Session::default();
        let toast = |s: &mut Session, links| s.finish_upload(0, Ok(links));
        let quiet = unisic_upload::Links { url: "https://h.test/a".into(), ..Default::default() };
        assert_eq!(toast(&mut s, quiet), After { copy: None, toast: Some("Uploaded: https://h.test/a".into()) });
        assert_eq!(toast(&mut s, unisic_upload::Links::default()), After { copy: None, toast: Some("Uploaded".into()) });
        let short = unisic_upload::Links { short_url: "https://s.test/x".into(), note: "imgur failed, uploaded to ftp. timeout".into(), ..links("https://h.test/a") };
        assert_eq!(toast(&mut s, short), After { copy: Some("https://s.test/x".into()), toast: Some("imgur failed, uploaded to ftp. timeout".into()) });
        assert_eq!(s.status, "Uploaded, link copied: https://s.test/x");
    }

    #[test]
    fn the_scan_reports_in_english_plurals_and_leaves_the_mode_it_entered() {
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
        assert_eq!(copy_text_done(Ok("hello".into())), After { copy: Some("hello".into()), toast: Some("Text copied".into()) });
        assert_eq!(copy_text_done(Err("Text recognition failed".into())), After::toast("Text recognition failed"));
        assert_eq!(copy_text_blocking(&RgbaImage::new(0, 0)), Err("No image to recognize".into()));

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
        let (program, args) = print_command("my shot.png", Path::new("/tmp/data dir/print-1.png"));
        assert_eq!((program, args), ("lp", ["-t", "my shot.png", "--", "/tmp/data dir/print-1.png"].map(Into::into).to_vec()));
        assert_eq!(ocr_highlight_color([1, 2, 3, 255], false, true), [1, 2, 3, 255]);
        assert_eq!(ocr_highlight_color([1, 2, 3, 255], true, true), [255, 234, 112, 255]);
        assert_eq!(ocr_highlight_color([1, 2, 3, 255], false, false), [255, 234, 112, 255]);
    }

    /// Text drawn into a picture, recognised, scanned and covered: the saved image has the
    /// address under a black bar and the words beside it untouched.
    #[test]
    fn auto_redact_covers_an_address_end_to_end() {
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
        let result = recognise(&job.image);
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
