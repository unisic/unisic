//! The editor window after EditorWindow.qml: its state, what its controls and keys ask of
//! it, and the save, copy and paste a picture takes. The four layouts are in `parts`, the
//! menus and dialogs in `menus`, the zoomable picture in `stage`.

use super::{
    keys,
    layout::{Frame, Layout},
    menus::{Dialog, Menu, MenuKind, ResizeForm},
    ops::{self, Marks, Turn},
    view::{Stage, View},
};
use gpui::{
    App, AppContext as _, ClipboardEntry, ClipboardItem, Context, FocusHandle, Global, Image, ImageFormat, Keystroke, PathPromptOptions, Pixels, Point, RenderImage,
    SharedString, Window,
};
use image::RgbaImage;
use std::{path::PathBuf, sync::Arc, time::Instant};
use unisic_annotate::Arrange;
use unisic_kit::theme::{BACKGROUND_DEEP, PRIMARY};
use unisic_tools::{
    Drawing, Entry, Layer, Tool, editor_sequence,
    props::Action,
    tools::{Group, editor_group_of},
};

/// The Edit page's "Editor defaults", with the original's values. The page writes them
/// (`EditPage::defaults`, set as the global when it renders) and every new editor reads them here; this is the one place a
/// settings store has to feed once there is one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Defaults {
    pub layout: Layout,
    pub stroke_color: u32,
    pub stroke_width: f32,
    /// Kept for the settings store; the text tool has no size option yet.
    pub text_size: f32,
    /// Both are what a new editor does anyway while nothing is remembered between runs.
    pub reset_colors: bool,
    pub reset_tools: bool,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults { layout: Layout::Panels, stroke_color: 0xFF4757, stroke_width: 4., text_size: 22., reset_colors: false, reset_tools: false }
    }
}

impl Global for Defaults {}

impl Defaults {
    pub fn get(cx: &App) -> Defaults {
        cx.try_global::<Defaults>().copied().unwrap_or_default()
    }
}

/// What the session behind the window does: the upload, the printer, text recognition and
/// what is built on it, the sticker library.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SessionCommand {
    Upload,
    Print,
    /// "Copy text": the whole picture's text to the clipboard.
    OcrCopyText,
    /// Opens (or closes) the auto-redact review.
    AutoRedact,
    /// "Select text…": enters the text selection mode.
    StartOcrPick,
    CopyOcrSelection,
    HighlightOcrSelection,
    RedactOcrSelection,
    OcrSelectAll,
    ClearOcrMode,
    StickerLibrary,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Save,
    SaveAs,
    /// saveAs(format): a new file of that type where captures go.
    SaveFormat(&'static str),
    Copy,
    /// Ctrl+Enter: copy, then close.
    CopyAndClose,
    Paste,
    Insert,
    Turn(Turn),
    Resize,
    ApplyCrop,
    Undo,
    Redo,
    /// A tool chip: a second click puts the tool down.
    Tool(Tool),
    /// A letter, or a member of the open group: no toggle.
    Pick(Tool),
    /// A group chip of the floating bar, by its place in EDITOR_GROUPS.
    Group(usize),
    Duplicate,
    Arrange(Arrange),
    Delete,
    SelectAll,
    Nudge(f32, f32),
    /// A row of the shape list, top of the stack first; with Ctrl or Shift it toggles.
    Row(usize, bool),
    DeleteRow(usize),
    Escape,
    ZoomIn,
    ZoomOut,
    Fit,
    Actual,
    ToggleZoom,
    Menu(MenuKind),
    Session(SessionCommand),
    Minimize,
    Maximize,
    /// The floating layout's Back chip.
    Back,
    Close,
}

pub struct Editor {
    pub(super) marks: Marks,
    pub(super) drawing: Drawing,
    pub(super) layer: Layer<(u64, u64)>,
    pub(super) view: View,
    /// The window as last laid out: the pointer and the keys measure against it.
    pub(super) frame: Frame,
    pub(super) dpr: f32,
    pub(super) layout: Layout,
    /// The file this picture was opened from: Save overwrites it.
    pub(super) path: Option<PathBuf>,
    /// Where the last save went.
    pub(super) saved: Option<PathBuf>,
    /// `marks.changes()` at the last export; anything else is unsaved work.
    exported: u64,
    pub(super) status: SharedString,
    /// The Crop tool's rectangle in image pixels, and whether it is being dragged out.
    pub(super) crop: Option<(ops::P, ops::P)>,
    pub(super) crop_drag: bool,
    /// A pan under way: where the pointer last was.
    pub(super) pan: Option<Point<Pixels>>,
    /// Space is held: every tool is the hand.
    pub(super) space: bool,
    /// A press on a bar of the frameless window that may become a window move.
    pub(super) press: Option<Point<Pixels>>,
    pub(super) dialog: Option<Dialog>,
    pub(super) menu: Option<Menu>,
    /// When a press outside closed a menu: the click that follows on its button is that press.
    pub(super) menu_closed: Option<(MenuKind, Instant)>,
    /// lastInGroup: the member each folded group last had active.
    last_in_group: Vec<(&'static str, Tool)>,
    // seam: session. The session sets these; the window only shows them.
    pub(super) ocr_mode: bool,
    pub(super) ocr_busy: bool,
    pub(super) ocr_selection: bool,
    pub(super) uploading: bool,
    /// The floating stage's vignette, made once.
    pub(super) vignette: Arc<RenderImage>,
    pub(super) focus: FocusHandle,
}

impl Editor {
    pub fn new(image: RgbaImage, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let defaults = Defaults::get(cx);
        let mut drawing = Drawing::default();
        let c = defaults.stroke_color;
        drawing.color = Some([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        drawing.width = defaults.stroke_width;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Space held when the window loses the keyboard would never see its release.
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.space = false;
                cx.notify();
            }
        })
        .detach();
        Editor {
            marks: Marks::on(Arc::new(image)),
            drawing,
            layer: Layer::default(),
            view: View::default(),
            frame: Frame::default(),
            dpr: window.scale_factor(),
            layout: defaults.layout,
            path,
            saved: None,
            exported: 0,
            status: SharedString::default(),
            crop: None,
            crop_drag: false,
            pan: None,
            space: false,
            press: None,
            dialog: None,
            menu: None,
            menu_closed: None,
            last_in_group: Vec::new(),
            ocr_mode: false,
            ocr_busy: false,
            ocr_selection: false,
            uploading: false,
            vignette: vignette(),
            focus,
        }
    }

    /// overwriteMode: Save goes over the file the picture came from.
    pub(super) fn overwrites(&self) -> bool {
        self.path.is_some() && self.saved.is_none()
    }

    pub fn title(&self) -> &'static str {
        if self.overwrites() { "Unisic Editor (editing saved image)" } else { "Unisic Editor" }
    }

    /// dirty: there is work no save, copy or upload has taken out.
    pub fn edited(&self) -> bool {
        self.marks.can_undo() && self.marks.changes() != self.exported
    }

    pub(super) fn file_name(&self) -> String {
        let path = self.saved.as_ref().or(self.path.as_ref());
        path.and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy().into_owned())
    }

    pub(super) fn bounds(&self) -> [f32; 4] {
        ops::bounds(&self.marks)
    }

    /// The stage with the picture as it is now (a crop changes it between two paints).
    pub(super) fn stage(&self) -> Stage {
        let f = &self.frame;
        Stage { size: (f.stage.w.max(1.), f.stage.h.max(1.)), pad: f.pad, margin: f.margin, image: ops::size(&self.marks), dpr: self.dpr }
    }

    /// setStatus: `exported` says the picture left the editor, so closing does not ask.
    pub(super) fn set_status(&mut self, status: impl Into<SharedString>, exported: bool) {
        self.status = status.into();
        if exported {
            self.exported = self.marks.changes();
        }
    }

    pub(super) fn say(&mut self, status: impl Into<SharedString>) {
        self.set_status(status, false);
    }

    /// The window's status line when the session has nothing to say.
    pub(super) fn status_line(&self) -> SharedString {
        if !self.status.is_empty() {
            return self.status.clone();
        }
        let (w, h) = ops::size(&self.marks);
        format!("{w} × {h} px · {} shape(s) · PNG", self.marks.items().len()).into()
    }

    /// commitPendingText: a text still being typed becomes a mark before anything exports,
    /// turns or scans the picture.
    pub(super) fn commit_text(&mut self) {
        let bounds = self.bounds();
        self.drawing.edit_commit(&mut self.marks, bounds);
    }

    fn composited(&mut self) -> RgbaImage {
        self.commit_text();
        ops::rendered(&self.marks, &[])
    }

    pub(super) fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        let bounds = self.bounds();
        self.drawing.act(action, &mut self.marks, bounds);
        self.after_tool();
        cx.notify();
    }

    /// canvas.tool = t.
    fn pick(&mut self, tool: Tool) {
        let bounds = self.bounds();
        self.drawing.act(Action::Pick(tool), &mut self.marks, bounds);
        self.after_tool();
    }

    fn after_tool(&mut self) {
        let tool = self.drawing.tools.active;
        if tool != Tool::Crop {
            self.crop = None;
        }
        if let Some(group) = editor_group_of(tool) {
            self.last_in_group.retain(|(id, _)| *id != group.id);
            self.last_in_group.push((group.id, tool));
        }
    }

    /// The tool chips of this layout: the rail's every tool, or the floating bar's groups.
    pub(super) fn sequence(&self) -> Vec<Entry> {
        // shortcut: no hidden-tools setting yet, so every tool shows; pass it here when the
        // settings store has it.
        editor_sequence(self.layout.floating(), "")
    }

    /// groupPick: the member a group chip stands for.
    pub(super) fn group_pick(&self, group: &Group, members: &[Tool]) -> Tool {
        let last = self.last_in_group.iter().find(|(id, _)| *id == group.id).map(|(_, t)| *t);
        last.filter(|t| members.contains(t)).unwrap_or(members[0])
    }

    /// activeEntry: the floating bar's group that holds the active tool.
    pub(super) fn active_group(&self) -> Option<(&'static Group, Vec<Tool>)> {
        self.sequence().into_iter().find_map(|e| match e {
            Entry::Group(g, members) if members.contains(&self.drawing.tools.active) => Some((g, members)),
            _ => None,
        })
    }

    /// The image pixel in the middle of the picture: where a paste or an insert lands.
    fn centre(&self) -> ops::P {
        let [_, _, w, h] = self.bounds();
        [w / 2., h / 2.]
    }

    /// commitBeforeRow: a list row's place in the stack once the text being typed is
    /// committed; None when the row was that text and committing emptied it away.
    fn stack_index(&mut self, row: usize) -> Option<usize> {
        let before = self.marks.items().len();
        self.commit_text();
        let after = self.marks.items().len();
        // The row counted from the top of a list that may just have lost or gained a mark.
        let at = before.checked_sub(row + 1)?;
        (at < after).then_some(at)
    }

    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let stage = self.stage();
        let menu = self.menu.take();
        match command {
            Command::Save => {
                self.commit_text();
                if self.overwrites() { self.dialog = Some(Dialog::Overwrite) } else { self.save(cx) }
            }
            Command::SaveAs => {
                self.commit_text();
                self.save_as(cx)
            }
            Command::SaveFormat(ext) => self.save_format(ext, cx),
            Command::Copy => self.copy(cx),
            Command::CopyAndClose => {
                self.copy(cx);
                return self.command(Command::Close, window, cx);
            }
            Command::Paste => self.paste(cx),
            Command::Insert => self.insert_dialog(cx),
            Command::Turn(turn) => {
                self.commit_text();
                ops::turn(&mut self.marks, turn);
                self.changed_picture();
            }
            Command::Resize => {
                self.commit_text();
                self.dialog = Some(Dialog::Resize(ResizeForm::new(ops::size(&self.marks))));
            }
            Command::ApplyCrop => self.apply_crop(),
            Command::Undo => self.act(Action::Undo, cx),
            Command::Redo => self.act(Action::Redo, cx),
            Command::Tool(tool) => self.pick(if self.drawing.tools.active == tool { Tool::Select } else { tool }),
            Command::Pick(tool) => self.pick(tool),
            Command::Group(at) => {
                let entry = self.sequence().into_iter().find_map(|e| match e {
                    Entry::Group(g, members) if std::ptr::eq(g, &unisic_tools::tools::EDITOR_GROUPS[at]) => Some((g, members)),
                    _ => None,
                });
                if let Some((group, members)) = entry {
                    // toggleGroup: the open group closes, another opens on its last member.
                    let open = members.contains(&self.drawing.tools.active);
                    self.pick(if open { Tool::Select } else { self.group_pick(group, &members) });
                }
            }
            Command::Duplicate => _ = self.drawing.duplicate_selected(&mut self.marks),
            Command::Arrange(to) => _ = self.drawing.arrange_selected(&mut self.marks, to),
            Command::Delete => _ = self.drawing.delete_selected(&mut self.marks),
            Command::SelectAll => self.drawing.select_all(&mut self.marks),
            Command::Nudge(x, y) => _ = self.drawing.nudge(&mut self.marks, [x, y]),
            Command::Row(row, toggle) => {
                if let Some(at) = self.stack_index(row) {
                    self.drawing.select_index(&mut self.marks, at, toggle);
                }
            }
            Command::DeleteRow(row) => {
                if let Some(at) = self.stack_index(row) {
                    self.drawing.select_index(&mut self.marks, at, false);
                    self.drawing.delete_selected(&mut self.marks);
                }
            }
            Command::Escape => {
                // seam: session. An open auto-redact review closes here, before the text mode.
                if self.drawing.picker().is_some() {
                    self.drawing.close_picker();
                } else if self.ocr_mode {
                    self.session(SessionCommand::ClearOcrMode, window, cx);
                } else if !self.drawing.selection().is_empty() {
                    self.drawing.select(&mut self.marks, None);
                } else if self.crop.is_some() {
                    self.crop = None;
                } else {
                    return self.command(Command::Close, window, cx);
                }
            }
            Command::ZoomIn => stage.zoom_by(&mut self.view, 1.2, None),
            Command::ZoomOut => stage.zoom_by(&mut self.view, 1. / 1.2, None),
            Command::Fit => self.view = View::default(),
            Command::Actual => stage.zoom_to(&mut self.view, stage.max_zoom().min(1.), None),
            Command::ToggleZoom => stage.toggle(&mut self.view, None),
            Command::Menu(kind) => {
                // The press that closed the menu was on its own button: it stays closed.
                let closed = self.menu_closed.take().is_some_and(|(k, at)| k == kind && at.elapsed().as_millis() < 400);
                if !closed && menu.is_none_or(|m| m.kind != kind) {
                    self.commit_text();
                    self.menu = Some(Menu { kind, at: None, index: None });
                }
            }
            Command::Session(what) => self.session(what, window, cx),
            Command::Minimize => window.minimize_window(),
            Command::Maximize => window.zoom_window(),
            // shortcut: Back only closes; the original also raises the main window
            // (App.showMainWindowRequested), which the app shell owns.
            Command::Back | Command::Close => {
                if self.may_close() {
                    window.remove_window();
                }
            }
        }
        cx.notify();
    }

    /// What the session does. Each arm is where its back end plugs in; until then the
    /// window says what it would have done and keeps its own state straight.
    pub(super) fn session(&mut self, what: SessionCommand, _window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(what, SessionCommand::OcrSelectAll | SessionCommand::ClearOcrMode | SessionCommand::StickerLibrary) {
            self.commit_text();
        }
        match what {
            // seam: session. Sets `uploading`, says "Uploading…", then "Uploaded, link copied: %1"
            // through set_status(.., true) or "Upload failed: %1".
            SessionCommand::Upload => self.say("Upload is not available in this build"),
            // seam: session
            SessionCommand::Print => self.say("Printing is not available in this build"),
            // seam: session. The app answers with its own toast, not the status line.
            SessionCommand::OcrCopyText => self.say("Text recognition is not available in this build"),
            // seam: session. Scans, then opens the review anchored to the button pressed.
            SessionCommand::AutoRedact => self.say("Auto-redact is not available in this build"),
            // seam: session. Sets `ocr_busy` and says "Recognizing text…" until the words arrive.
            SessionCommand::StartOcrPick => {
                self.pick(Tool::Select);
                (self.ocr_mode, self.ocr_busy, self.ocr_selection) = (true, false, false);
                self.say("No text found");
            }
            // seam: session. "Copied selected text" through set_status(.., true).
            SessionCommand::CopyOcrSelection => self.say("No text selected"),
            // seam: session. "Highlighted selected text".
            SessionCommand::HighlightOcrSelection => self.say("No text selected"),
            // seam: session. "Redacted selected text".
            SessionCommand::RedactOcrSelection => self.say("No text selected"),
            // seam: session. Sets `ocr_selection`.
            SessionCommand::OcrSelectAll => {}
            // seam: session
            SessionCommand::ClearOcrMode => {
                (self.ocr_mode, self.ocr_busy, self.ocr_selection) = (false, false, false);
                self.status = SharedString::default();
            }
            // seam: session
            SessionCommand::StickerLibrary => self.say("The sticker library is not available in this build"),
        }
        cx.notify();
    }

    /// A crop, a turn, a resize or a cut out: nothing selected is where it was, and the view fits again.
    pub(super) fn changed_picture(&mut self) {
        self.crop = None;
        self.drawing.select(&mut self.marks, None);
        if self.view.zoom > self.stage().max_zoom() {
            self.view = View::default();
        }
    }

    pub(super) fn apply_crop(&mut self) {
        let Some((a, b)) = self.crop.take() else { return };
        self.commit_text();
        if ops::crop(&mut self.marks, a, b) {
            self.changed_picture();
            self.view = View::default();
        }
    }

    /// A finished cut out drag leaves the picture without that band.
    pub(super) fn take_cut(&mut self) {
        if let Some((columns, from, to)) = self.drawing.cut.take()
            && ops::cut_out(&mut self.marks, columns, from, to)
        {
            self.changed_picture();
        }
    }

    /// Whether the window may go; with unsaved work it asks first.
    pub fn may_close(&mut self) -> bool {
        if self.edited() && self.dialog != Some(Dialog::Discard) {
            self.dialog = Some(Dialog::Discard);
            return false;
        }
        true
    }

    /// Save: over the file the picture came from, or as a new capture where captures go.
    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let image = self.composited();
        let result = match self.path.as_ref().filter(|_| self.saved.is_none()) {
            // A file this build cannot write (it only reads it) leaves as a PNG beside it.
            Some(path) => {
                let to = if ops::format_for(path).is_some() { path.clone() } else { path.with_extension("png") };
                ops::save(&image, &to).map(|()| to)
            }
            None => new_capture(&image, "png"),
        };
        match result {
            Ok(to) => {
                let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let overwrote = self.path.as_ref() == Some(&to);
                let beside = self.overwrites() && !overwrote;
                self.set_status(
                    if overwrote {
                        format!("Saved (overwrote {name})")
                    } else if beside {
                        format!("Saved as {name}")
                    } else {
                        format!("Saved to {}", to.display())
                    },
                    true,
                );
                if !overwrote {
                    record(to.clone(), image, cx);
                }
                self.saved = Some(to);
            }
            Err(_) => self.say("Save failed"),
        }
    }

    fn save_format(&mut self, ext: &'static str, cx: &mut Context<Self>) {
        let image = self.composited();
        match new_capture(&image, ext) {
            Ok(to) => self.saved_to(to, image, cx),
            Err(_) => self.say("Save failed"),
        }
    }

    fn saved_to(&mut self, to: PathBuf, image: RgbaImage, cx: &mut Context<Self>) {
        self.set_status(format!("Saved to {}", to.display()), true);
        record(to.clone(), image, cx);
        self.saved = Some(to);
    }

    pub(super) fn save_to(&mut self, mut to: PathBuf, cx: &mut Context<Self>) {
        // A name without a type the encoder knows is a PNG.
        if ops::format_for(&to).is_none() {
            to.as_mut_os_string().push(".png");
        }
        let image = self.composited();
        match ops::save(&image, &to) {
            Ok(()) => self.saved_to(to, image, cx),
            Err(_) => self.say("Save failed"),
        }
        cx.notify();
    }

    /// saveAsDialog: beside the file being edited under its name, else where captures go.
    fn save_as(&mut self, cx: &mut Context<Self>) {
        let (dir, name) = match self.path.as_ref().filter(|_| self.saved.is_none()) {
            Some(p) => (p.parent().map(PathBuf::from), p.file_name().map(|n| n.to_string_lossy().into_owned())),
            None => (unisic_capture::default_folder(), None),
        };
        let dir = dir.unwrap_or_default();
        let _ = std::fs::create_dir_all(&dir);
        let chosen = cx.prompt_for_new_path(&dir, Some(name.as_deref().unwrap_or("Untitled.png")));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(to))) = chosen.await {
                let _ = this.update(cx, |this, cx| this.save_to(to, cx));
            }
        })
        .detach();
    }

    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        let image = self.composited();
        let mut png = std::io::Cursor::new(Vec::new());
        if image.write_to(&mut png, image::ImageFormat::Png).is_ok() {
            cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png.into_inner())));
            // A copy counts as taken out, like a save: closing does not ask.
            self.set_status("Copied to clipboard", true);
        }
    }

    pub(super) fn insert(&mut self, picture: RgbaImage, at: Option<ops::P>) {
        let at = at.unwrap_or_else(|| self.centre());
        self.commit_text();
        ops::insert(&mut self.marks, picture, at);
    }

    /// Ctrl+V: the clipboard's image goes over the picture as a mark.
    // shortcut: images only; the original also pastes clipboard text as a text mark, which
    // needs a commitText on the canvas.
    fn paste(&mut self, cx: &mut Context<Self>) {
        let picture = cx.read_from_clipboard().and_then(|item| {
            item.entries().iter().find_map(|e| match e {
                ClipboardEntry::Image(i) => image::load_from_memory(&i.bytes).ok().map(|i| i.into_rgba8()),
                _ => None,
            })
        });
        if let Some(p) = picture {
            self.insert(p, None);
        }
    }

    fn insert_dialog(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Insert a picture".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let loaded = cx.background_spawn(async move { ops::load(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok(p) => this.insert(p, None),
                    // shortcut: the status line, where the original raises an error toast.
                    Err(_) => this.say(format!("Could not open {name} as a picture")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.dialog.is_some() {
            return self.dialog_key(key, window, cx);
        }
        if self.menu.is_some() {
            return self.menu_key(key, window, cx);
        }
        let bounds = self.bounds();
        if self.drawing.picker().is_some() {
            self.drawing.key(key, |_| None, &mut self.marks, bounds);
            return;
        }
        // A text being typed takes every key first.
        if self.drawing.has_pending() && !self.drawing.dragging() {
            if let Some(key) = keys::text_key(key) {
                self.drawing.edit_key(&key, &mut self.marks, bounds);
            }
            return;
        }
        if let Some(command) = keys::shortcut(key, self.ocr_mode, !self.drawing.selection().is_empty()) {
            return self.command(command, window, cx);
        }
        // Held Space turns any tool into the hand.
        if key.key == "space" && !key.modifiers.modified() {
            self.space = true;
        }
    }
}

/// saveAs(format): `image` as a new file of type `ext` where captures go, under the
/// default name.
fn new_capture(image: &RgbaImage, ext: &str) -> std::io::Result<PathBuf> {
    let dir = unisic_capture::default_folder().ok_or_else(|| std::io::Error::other("no folder for captures"))?;
    let png = unisic_capture::save_new(image, &dir)?;
    if ext == "png" {
        return Ok(png);
    }
    // shortcut: the default name comes from the PNG just written, which then goes; give
    // unisic-capture a save_new with a format when another caller needs one.
    let to = png.with_extension(ext);
    let saved = ops::save(image, &to);
    let _ = std::fs::remove_file(&png);
    saved.map(|()| to)
}

/// A new file of ours goes into the capture history.
// shortcut: written to the history store only; the main window's list picks it up on its
// next load, since that list belongs to the capture pipeline.
fn record(path: PathBuf, image: RgbaImage, cx: &mut App) {
    cx.background_spawn(async move { _ = unisic_history::record(&path, &image) }).detach();
}

/// The floating stage's backdrop: primary in the middle fading to backgroundDeep at three
/// quarters of the radius, 450 x 300 and drawn four times as large, as the original has it.
fn vignette() -> Arc<RenderImage> {
    let channel = |c: u32, shift: u32| ((c >> shift) & 0xFF) as f32;
    let image = RgbaImage::from_fn(450, 300, |x, y| {
        let t = (((x as f32 - 225.) / 225.).hypot((y as f32 - 150.) / 150.) / 0.75).min(1.);
        let mix = |shift: u32| (channel(PRIMARY, shift) + (channel(BACKGROUND_DEEP, shift) - channel(PRIMARY, shift)) * t).round() as u8;
        // BGRA, as the renderer takes it.
        image::Rgba([mix(0), mix(8), mix(16), 255])
    });
    Arc::new(RenderImage::new([image::Frame::new(image)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vignette_runs_from_primary_to_the_deep_background() {
        let v = vignette();
        let px = |x: usize, y: usize| {
            let bytes = v.as_bytes(0).expect("one frame");
            let i = (y * 450 + x) * 4;
            u32::from_be_bytes([0, bytes[i + 2], bytes[i + 1], bytes[i]])
        };
        assert_eq!((px(225, 150), px(0, 0), px(449, 150)), (PRIMARY, BACKGROUND_DEEP, BACKGROUND_DEEP));
    }
}
