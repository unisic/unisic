//! The editor window after EditorWindow.qml: its state, what its controls and keys ask of
//! it, and the save, copy and paste a picture takes. The four layouts are in `parts`, the
//! menus and dialogs in `menus`, the zoomable picture in `stage`.

use super::{
    keys,
    layout::{Frame, Layout},
    menus::{Dialog, Menu, MenuKind, ResizeForm},
    ops::{self, Marks, Turn},
    review::{Review, ReviewEvent},
    session::{self, Session},
    stickers::{self, Library, StickerEvent},
    view::{Stage, View},
};
use gpui::{
    App, AppContext as _, Bounds, ClipboardItem, Context, FocusHandle, Image, ImageFormat, Keystroke, Pixels, Point, RenderImage,
    SharedString, Window,
};
use image::RgbaImage;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use unisic_after::{save, template};
use unisic_annotate::Arrange;
use unisic_i18n::{arg, tr, trn};
use unisic_kit::theme::{BACKGROUND_DEEP, PRIMARY, rgb};
use unisic_tools::{
    Drawing, Entry, Layer, Tool, editor_sequence,
    memory::Memory,
    props::Action,
    tools::{Group, editor_group_of},
};

/// The Edit page's "Editor defaults" the window itself starts with; the drawing's own are
/// `unisic_tools::memory`'s.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Defaults {
    pub layout: Layout,
}

impl Defaults {
    pub fn get(cx: &App) -> Defaults {
        let layout = unisic_kit::settings::text(cx, "editorLayout");
        Defaults { layout: Layout::ALL.into_iter().find(|l| l.id() == layout).unwrap_or(Layout::Panels) }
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
    /// Opens the auto-redact review under the button of this id, or closes the one it opened.
    AutoRedact(&'static str),
    /// "Select text…": enters the text selection mode.
    StartOcrPick,
    CopyOcrSelection,
    HighlightOcrSelection,
    RedactOcrSelection,
    OcrSelectAll,
    ClearOcrMode,
    StickerLibrary,
    RemoveBackground,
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
    /// Writes the drawing's options and the shared lists back to the settings.
    memory: Memory,
    pub(super) layer: Layer<(u64, u64, Option<[u8; 3]>)>,
    pub(super) view: View,
    /// The window as last laid out: the pointer and the keys measure against it.
    pub(super) frame: Frame,
    pub(super) dpr: f32,
    pub(super) layout: Layout,
    /// editorLayout as last read: a change of it lays the window out again (layoutName),
    /// while the dev `layout` command holds until the setting moves.
    layout_seen: Layout,
    /// hiddenTools.
    hidden: String,
    /// The options strip's stickers, swatches and presets: one Tab stop each.
    pub(super) rings: [std::rc::Rc<unisic_kit::anim::Ring>; 3],
    /// useSystemDecoration as last asked of the compositor.
    pub(super) system_decoration: bool,
    /// Follows the settings while the window is open.
    _settings: gpui::Subscription,
    /// The file this picture was opened from: Save overwrites it.
    pub(super) path: Option<PathBuf>,
    /// Where the last save went.
    pub(super) saved: Option<PathBuf>,
    /// The status line, the upload and the recognised text.
    pub(super) session: Session,
    /// Something left the editor (a save, a copy, an upload): closing never asks again.
    exported: bool,
    /// `marks.changes()` at the last export: the "Edited" mark is anything since.
    clean: u64,
    /// The auto-redact list and the id of the button it hangs off.
    pub(super) review: Option<(Review, &'static str)>,
    /// Where the Auto-redact buttons were last painted.
    pub(super) redact_at: Vec<(&'static str, Bounds<Pixels>)>,
    pub(super) library: Option<Library>,
    /// The line of recognised text under the pointer.
    pub(super) ocr_hover: Option<usize>,
    /// The picture `drawing.glyphs` were asked for.
    glyphs_of: Option<Arc<RgbaImage>>,
    pub(super) toast: String,
    /// The Crop tool's rectangle in image pixels, and whether it is being dragged out.
    pub(super) crop: Option<(ops::P, ops::P)>,
    pub(super) crop_drag: bool,
    /// A pan under way: where the pointer last was.
    pub(super) pan: Option<Point<Pixels>>,
    /// The scrollbar a left press holds: its axis and the place on the thumb.
    pub(super) bar: Option<(usize, f32)>,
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
    /// The floating stage's vignette, made once.
    pub(super) vignette: Arc<RenderImage>,
    pub(super) focus: FocusHandle,
    /// A background removal this window started is running.
    pub(super) removing: bool,
}

impl Drop for Editor {
    // Closing the window stops its run rather than hold 2 GB for seconds more.
    fn drop(&mut self) {
        if self.removing {
            unisic_ocr::background::stop();
        }
    }
}

impl Editor {
    pub fn new(image: RgbaImage, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let defaults = Defaults::get(cx);
        let mut drawing = Drawing::default();
        let memory = Memory::open(&mut drawing, cx);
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
        let this = cx.weak_entity();
        let follow = unisic_kit::settings::observe(cx, move |cx| _ = this.update(cx, Editor::follow_settings));
        Editor {
            marks: Marks::on(Arc::new(image)),
            rings: Default::default(),
            drawing,
            memory,
            layer: Layer::default(),
            view: View::default(),
            frame: Frame::default(),
            dpr: window.scale_factor(),
            layout: defaults.layout,
            layout_seen: defaults.layout,
            hidden: unisic_kit::settings::text(cx, "hiddenTools"),
            system_decoration: unisic_kit::settings::get(cx).use_system_decoration(),
            _settings: follow,
            path,
            saved: None,
            session: Session::default(),
            exported: false,
            clean: 0,
            review: None,
            redact_at: Vec::new(),
            library: None,
            ocr_hover: None,
            glyphs_of: None,
            toast: String::new(),
            crop: None,
            crop_drag: false,
            pan: None,
            bar: None,
            space: false,
            press: None,
            dialog: None,
            menu: None,
            menu_closed: None,
            last_in_group: Vec::new(),
            vignette: vignette(rgb(PRIMARY), rgb(BACKGROUND_DEEP)),
            focus,
            removing: false,
        }
    }

    /// overwriteMode: Save goes over the file the picture came from.
    pub(super) fn overwrites(&self) -> bool {
        self.path.is_some()
    }

    pub fn title(&self) -> &'static str {
        if self.overwrites() { tr("Unisic Editor (editing saved image)") } else { tr("Unisic Editor") }
    }

    /// dirty: there is work no save, copy or upload has taken out.
    pub fn edited(&self) -> bool {
        self.marks.can_undo() && self.marks.changes() != self.clean
    }

    /// Shows the session the marks, and takes what it said about an export.
    pub(super) fn settle(&mut self) {
        self.session.sync(&self.marks);
        if std::mem::take(&mut self.session.exported) && !self.session.status.is_empty() {
            (self.exported, self.clean) = (true, self.marks.changes());
        }
    }

    /// `settle`, and the glyph boxes the Highlight tool's Text mode snaps to: asked for
    /// once per picture, when that tool is picked.
    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        self.settle();
        self.memory.follow(&self.drawing, cx);
        let base = self.marks.base().clone();
        if self.glyphs_of.as_ref().is_some_and(|of| !Arc::ptr_eq(of, &base)) {
            (self.drawing.glyphs, self.glyphs_of) = (None, None);
        }
        if self.drawing.tools.active != Tool::Highlight || self.glyphs_of.is_some() {
            return;
        }
        self.glyphs_of = Some(base.clone());
        self.drawing.glyphs = self.session.glyph_boxes(&base).map(<[_]>::to_vec);
        if let Some(job) = self.session.begin_glyph_boxes(&base) {
            let options = session::ocr_options(cx);
            cx.spawn(async move |this, cx| {
                let image = job.image.clone();
                let result = cx.background_spawn(async move { session::recognise(&image, &options) }).await;
                let _ = this.update(cx, |this, _| {
                    this.session.finish_glyph_boxes(job, result);
                    if let Some(of) = &this.glyphs_of {
                        this.drawing.glyphs = this.session.glyph_boxes(of).map(<[_]>::to_vec);
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn file_name(&self) -> String {
        let path = self.saved.as_ref().or(self.path.as_ref());
        path.and_then(|p| p.file_name()).map_or(tr("Untitled").into(), |n| n.to_string_lossy().into_owned())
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
    pub(super) fn set_status(&mut self, status: impl Into<String>, exported: bool) {
        self.session.set_status(status, exported);
        self.settle();
    }

    pub(super) fn say(&mut self, status: impl Into<String>) {
        self.set_status(status, false);
    }

    /// The window's status line when the session has nothing to say.
    pub(super) fn status_line(&self, cx: &App) -> SharedString {
        if !self.session.status.is_empty() {
            return self.session.status.clone().into();
        }
        let (w, h) = ops::size(&self.marks);
        format!("{w} × {h} px · {} · {}", trn("%n shape(s)", self.marks.items().len() as i64), unisic_kit::settings::text(cx, "imageFormat").to_uppercase()).into()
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
        let (library, file, sticker) = (action == Action::AllStickers, action == Action::PictureFile, matches!(action, Action::Sticker(_)));
        self.drawing.act(action, &mut self.marks, bounds);
        if library {
            self.library = Some(Library::open_for(&self.drawing.sticker_name, unisic_kit::settings::int(cx, "stickerTone") as usize));
        } else if file {
            self.insert_dialog(cx);
        } else if sticker {
            self.drawing.sticker = None;
        }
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
        // The chip that is lit, drawn once it is to be stamped.
        if tool == Tool::Sticker && self.drawing.sticker.is_none() {
            let name = self.drawing.sticker_name.clone();
            stickers::choose(&mut self.drawing, &name);
        }
        if let Some(group) = editor_group_of(tool) {
            self.last_in_group.retain(|(id, _)| *id != group.id);
            self.last_in_group.push((group.id, tool));
        }
    }

    /// The tool chips of this layout: the rail's every tool, or the floating bar's groups.
    pub(super) fn sequence(&self) -> Vec<Entry> {
        editor_sequence(self.layout.floating(), &self.hidden)
    }

    /// A settings change: the layout and the hidden tools follow, and the chips, the
    /// status line and the chrome draw again from what the settings now say.
    fn follow_settings(&mut self, cx: &mut Context<Self>) {
        let layout = Defaults::get(cx).layout;
        if layout != self.layout_seen {
            (self.layout, self.layout_seen) = (layout, layout);
        }
        self.hidden = unisic_kit::settings::text(cx, "hiddenTools");
        cx.notify();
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
                if self.drawing.picking().is_some() {
                    // Leaves the eyedropper without bringing the popup back.
                    let bounds = self.bounds();
                    self.drawing.act(Action::PickerClose, &mut self.marks, bounds);
                } else if self.drawing.picker().is_some() {
                    self.drawing.close_picker();
                } else if self.review.is_some() {
                    self.review_event(ReviewEvent::Close, cx);
                } else if self.session.ocr_mode {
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
            Command::Back => {
                // showMainWindowRequested: the shell raises the main window, or opens it again
                // from the tray.
                unisic_shell::dispatch(unisic_shell::Action::Show, cx);
                return self.command(Command::Close, window, cx);
            }
            Command::Close => {
                if self.may_close() {
                    window.remove_window();
                }
            }
        }
        cx.notify();
    }

    /// What the session does: each long step starts here, runs off the window's thread and
    /// comes back to say how it went.
    pub(super) fn session(&mut self, what: SessionCommand, _window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(what, SessionCommand::OcrSelectAll | SessionCommand::ClearOcrMode | SessionCommand::StickerLibrary) {
            self.commit_text();
        }
        let width = self.drawing.width;
        match what {
            SessionCommand::Upload => {
                let file = self.saved.clone().or_else(|| self.path.clone());
                let image = self.composited();
                let job = self.session.begin_upload(image, file);
                // As an unsaved capture goes: the upload format, else the save format.
                let s = unisic_kit::settings::get(cx);
                let format = unisic_after::template::upload_format(&s.upload_format()).unwrap_or(unisic_after::template::extension_for(&s.image_format()));
                let (name, quality) = (s.next_file_name(), s.image_quality().clamp(1, 100) as u8);
                cx.spawn(async move |this, cx| {
                    let edits = job.edits;
                    let result = cx.background_spawn(async move { session::upload_blocking(&job, &name, format, quality) }).await;
                    let _ = this.update(cx, |this, cx| {
                        this.session.sync(&this.marks);
                        let after = this.session.finish_upload(edits, result);
                        this.settle();
                        this.apply(after, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            SessionCommand::RemoveBackground => {
                self.set_status(tr("Removing the background…"), false);
                self.removing = true;
                let image = self.composited();
                self.session.sync(&self.marks);
                let edits = self.session.edits;
                cx.spawn(async move |this, cx| {
                    let result = cx.background_spawn(async move { unisic_ocr::background::remove(&image) }).await;
                    let _ = this.update(cx, |this, cx| {
                        this.removing = false;
                        this.session.sync(&this.marks);
                        let (status, cut) = session::background_removed(edits, this.session.edits, result);
                        if let Some(cut) = cut {
                            ops::replace_flattened(&mut this.marks, cut);
                            this.sync(cx);
                        }
                        this.set_status(status, false);
                        cx.notify();
                    });
                })
                .detach();
            }
            SessionCommand::Print => {
                let name = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
                crate::print::print(self.composited(), session::print_title(name.as_deref()), cx);
            }
            // The app answers with its own toasts, not the status line.
            SessionCommand::OcrCopyText => {
                self.apply(session::copy_text_started(), cx);
                let (image, options) = (self.composited(), session::ocr_options(cx));
                cx.spawn(async move |this, cx| {
                    let result = cx.background_spawn(async move { session::copy_text_blocking(&image, &options) }).await;
                    let _ = this.update(cx, |this, cx| this.apply(session::copy_text_done(result), cx));
                })
                .detach();
            }
            SessionCommand::AutoRedact(from) => {
                if self.review.as_ref().is_some_and(|(_, of)| *of == from) {
                    self.review_event(ReviewEvent::Close, cx);
                } else {
                    if let Some(job) = self.session.scan_sensitive(self.marks.base()) {
                        self.recognise(job, cx);
                    }
                    let anchor = self.redact_at.iter().find(|(id, _)| *id == from).map(|(_, at)| *at).unwrap_or_default();
                    self.review = Some((Review::open_from(anchor, self.layout.floating()), from));
                }
            }
            SessionCommand::StartOcrPick => {
                self.drawing.select(&mut self.marks, None);
                if let Some(job) = self.session.start_ocr_pick(self.marks.base()) {
                    self.recognise(job, cx);
                }
            }
            SessionCommand::CopyOcrSelection => {
                let after = self.session.copy_ocr_selection();
                self.apply(after, cx);
            }
            SessionCommand::HighlightOcrSelection => {
                let color = session::ocr_highlight_color(self.drawing.color(), self.drawing.color.is_none(), true);
                self.session.highlight_ocr_selection(&mut self.marks, color, width);
            }
            SessionCommand::RedactOcrSelection => self.session.redact_ocr_selection(&mut self.marks, width),
            SessionCommand::OcrSelectAll => self.session.ocr.select_all(),
            SessionCommand::ClearOcrMode => {
                self.session.leave_ocr_mode();
                self.ocr_hover = None;
            }
            SessionCommand::StickerLibrary => self.library = Some(Library::open_for(&self.drawing.sticker_name, unisic_kit::settings::int(cx, "stickerTone") as usize)),
        }
        self.settle();
        cx.notify();
    }

    fn recognise(&mut self, job: session::OcrJob, cx: &mut Context<Self>) {
        let options = session::ocr_options(cx);
        cx.spawn(async move |this, cx| {
            let seq = job.seq;
            let result = cx.background_spawn(async move { session::recognise(&job.image, &options) }).await;
            let _ = this.update(cx, |this, cx| {
                this.session.finish_ocr_pick(seq, result);
                cx.notify();
            });
        })
        .detach();
    }

    /// The clipboard and the toast a step of the session ends in.
    fn apply(&mut self, after: session::After, cx: &mut Context<Self>) {
        // Kept for the dev script's `state`: the toast shows in the main window.
        self.toast = after.toast.clone().unwrap_or_default();
        session::apply(after, cx);
        cx.notify();
    }

    /// What the auto-redact list asks for; every switch is one undo step.
    pub(super) fn review_event(&mut self, event: ReviewEvent, cx: &mut Context<Self>) {
        match event {
            ReviewEvent::Close => {
                self.review = None;
                self.session.end_sensitive_scan();
            }
            ReviewEvent::Kind(kind, true) => _ = self.session.auto_redact(&mut self.marks, &[kind], self.drawing.width),
            ReviewEvent::Kind(kind, false) => _ = self.marks.remove_redactions(kind),
            ReviewEvent::Finding(group, covered) => _ = self.marks.set_redaction_covered(group, covered),
            ReviewEvent::SelectText => {
                self.review_event(ReviewEvent::Close, cx);
                self.drawing.select(&mut self.marks, None);
                if let Some(job) = self.session.start_ocr_pick(self.marks.base()) {
                    self.recognise(job, cx);
                }
            }
        }
        self.settle();
        cx.notify();
    }

    /// What the sticker library asks for: a pick becomes the sticker and joins the quick row.
    pub(super) fn sticker_event(&mut self, event: StickerEvent, cx: &mut Context<Self>) {
        cx.notify();
        let Some(library) = &mut self.library else { return };
        if event == StickerEvent::Close {
            return self.library = None;
        }
        if let StickerEvent::Tone(t) = event {
            unisic_kit::settings::set(cx, "stickerTone", t as i64);
        }
        if let Some(sticker) = library.handle(&event) {
            unisic_tools::presets::use_sticker(&sticker);
            self.library = None;
            self.drawing.sticker_name = sticker;
            self.drawing.sticker = None;
            self.after_tool();
        }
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

    /// Whether the window may go; with work nothing ever took out it asks first. After one
    /// save, copy or upload it never asks again, as in the original.
    pub fn may_close(&mut self) -> bool {
        if self.marks.can_undo() && !self.exported && self.dialog != Some(Dialog::Discard) {
            self.dialog = Some(Dialog::Discard);
            return false;
        }
        true
    }

    /// Save: over the file the picture came from, or as a new capture where captures go.
    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let image = self.composited();
        let options = save_options(cx);
        let result = match self.path.clone() {
            None => self.new_capture(&image, &options, true, cx),
            Some(path) => match convert_incoming(&path, cx) {
                Some(want) => {
                    let (dir, stem) = (path.parent().unwrap_or(Path::new(".")), path.file_stem().unwrap_or_default().to_string_lossy());
                    save::save_named(&image, dir, &stem, want, options.quality).map(|saved| self.saved_file(saved, &image, &options, true, cx))
                }
                // A file this build cannot write (it only reads it) leaves as a PNG beside it.
                None => {
                    let to = if ops::format_for(&path).is_some() { path } else { path.with_extension("png") };
                    ops::save(&image, &to).map(|()| to)
                }
            },
        };
        match result {
            Ok(to) => {
                let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let overwrote = self.path.as_ref() == Some(&to);
                let beside = self.overwrites() && !overwrote;
                self.set_status(
                    if overwrote {
                        arg(tr("Saved (overwrote %1)"), &[&name])
                    } else if beside {
                        arg(tr("Saved as %1"), &[&name])
                    } else {
                        arg(tr("Saved to %1"), &[&to.display()])
                    },
                    true,
                );
                if overwrote {
                    let file = to.clone();
                    cx.background_spawn(async move { unisic_history::refresh(&file, &image) }).detach();
                } else {
                    record(to.clone(), image, cx);
                }
                self.saved = Some(to);
            }
            // overwriteImageFile: the file keeps its name, so it cannot become a PNG here.
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                self.apply(session::gif_needs_ffmpeg(true), cx);
                self.say(tr("Save failed"));
            }
            Err(_) => self.say(tr("Save failed")),
        }
    }

    /// saveAs(format): a new capture in `ext`; the format is the point, so no over-size
    /// conversion.
    fn save_format(&mut self, ext: &'static str, cx: &mut Context<Self>) {
        let image = self.composited();
        let options = unisic_after::Options { format: ext.into(), ..save_options(cx) };
        match self.new_capture(&image, &options, false, cx) {
            Ok(to) => self.saved_to(to, image, cx),
            Err(_) => self.say(tr("Save failed")),
        }
    }

    /// saveImageAuto: `image` where captures go, under the file name template's name.
    fn new_capture(&mut self, image: &RgbaImage, options: &unisic_after::Options, convert: bool, cx: &mut Context<Self>) -> std::io::Result<PathBuf> {
        let saved = save::save_auto(image, options, unisic_capture::default_folder().as_deref(), &jiff::Zoned::now())?;
        Ok(self.saved_file(saved, image, options, convert, cx))
    }

    /// The end of saveImageTo: the encoder's fallback as a toast, a file over the size
    /// limit converted when `convert`, and the file opened when openAfterSave is on.
    fn saved_file(&mut self, saved: save::Saved, image: &RgbaImage, options: &unisic_after::Options, convert: bool, cx: &mut Context<Self>) -> PathBuf {
        let mut path = saved.path;
        let mut said: Vec<String> = saved.note.into_iter().collect();
        if let (true, Some((over_mb, format))) = (convert, &options.convert_large)
            && let Some(done) = save::convert_if_large(&path, image, format, *over_mb, options.quality)
        {
            said.push(done.said(*over_mb, format));
            path = done.path;
        }
        for text in said {
            self.apply(session::After { toast: Some(text), ..Default::default() }, cx);
        }
        if options.open_after_save {
            cx.open_with_system(&path);
        }
        path
    }

    fn saved_to(&mut self, to: PathBuf, image: RgbaImage, cx: &mut Context<Self>) {
        self.set_status(arg(tr("Saved to %1"), &[&to.display()]), true);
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
            // saveImageExact: a PNG of that name instead, beside any file already there.
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                let (dir, stem) = (to.parent().unwrap_or(std::path::Path::new(".")), to.file_stem().unwrap_or_default().to_string_lossy());
                match unisic_after::save::save_named(&image, dir, &stem, "png", 90) {
                    Ok(saved) => {
                        self.apply(session::gif_needs_ffmpeg(false), cx);
                        self.saved_to(saved.path, image, cx);
                    }
                    Err(_) => self.say(tr("Save failed")),
                }
            }
            Err(_) => self.say(tr("Save failed")),
        }
        cx.notify();
    }

    /// saveAsDialog: beside the file being edited under its name, else where captures go.
    fn save_as(&mut self, cx: &mut Context<Self>) {
        let (dir, name) = match &self.path {
            Some(p) => (p.parent().map(PathBuf::from), p.file_name().map(|n| n.to_string_lossy().into_owned())),
            None => {
                let (options, now) = (save_options(cx), jiff::Zoned::now());
                let name = format!("{}.{}", template::expand(&options.template, options.counter, &now), template::extension_for(&options.format));
                (save::folder(&options, unisic_capture::default_folder().as_deref(), &now), Some(name))
            }
        };
        let dir = dir.unwrap_or_default();
        let _ = std::fs::create_dir_all(&dir);
        let chosen = cx.prompt_for_new_path_with(
            &dir,
            Some(name.as_deref().unwrap_or("Untitled.png")),
            Some(tr("Save capture as…")),
            &unisic_kit::dialog::name_filters(tr("Images (*.png *.jpg *.jpeg *.webp);;PNG image (*.png);;JPEG image (*.jpg *.jpeg);;WebP image (*.webp);;All files (*)")),
        );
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
            self.session.copied();
            self.settle();
        }
    }

    pub(super) fn insert(&mut self, picture: RgbaImage, at: Option<ops::P>) {
        let at = at.unwrap_or_else(|| self.centre());
        self.commit_text();
        ops::insert(&mut self.marks, picture, at);
    }

    /// Ctrl+V: the clipboard's image goes over the picture as a mark; without one, its
    /// text does, in the Text tool's style.
    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        let at = self.centre();
        ops::paste(&mut self.marks, &mut self.drawing, &item, at);
    }

    pub(super) fn paste_text(&mut self, text: String) {
        let at = self.centre();
        ops::paste_text(&mut self.marks, &mut self.drawing, text, at);
    }

    fn insert_dialog(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(unisic_kit::dialog::open_file(tr(session::INSERT_TITLE), unisic_kit::dialog::pictures(), tr("Images (*.png *.jpg *.jpeg *.webp *.bmp *.gif *.svg)")));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| this.insert_file(&path, cx));
        })
        .detach();
    }

    /// A picture that cannot be read says so in the app's toast.
    pub(super) fn insert_file(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.commit_text();
        let centre = self.centre();
        let after = session::insert_image_file(&mut self.marks, path, centre);
        self.apply(after, cx);
        cx.notify();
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
            if let Some(clip) = keys::text_clip(key) {
                let selected = self.drawing.edit_selection().map(|(_, s)| s.to_owned());
                match (clip, selected) {
                    (keys::Clip::Paste, _) => {
                        if let Some(s) = cx.read_from_clipboard().and_then(|c| c.text()) {
                            self.drawing.edit_type(&s.replace("\r\n", "\n"));
                        }
                    }
                    (_, Some(s)) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(s));
                        if clip == keys::Clip::Cut {
                            self.drawing.edit_type("");
                        }
                    }
                    _ => {}
                }
            } else if let Some(key) = keys::text_key(key) {
                self.drawing.edit_key(&key, &mut self.marks, bounds);
            }
            // Typed here: the platform must not hand the same letter to the input handler.
            cx.stop_propagation();
            return;
        }
        if let Some(command) = keys::shortcut(key, self.session.ocr_mode, !self.drawing.selection().is_empty()) {
            return self.command(command, window, cx);
        }
        // Held Space turns any tool into the hand.
        if key.key == "space" && !key.modifiers.modified() {
            self.space = true;
        }
    }
}

/// What a save follows, read now: the saving part of `page_capture::options`, which
/// this crate cannot call (page-capture depends on it). filenameCounter is the capture's
/// to count: a save here reads it and leaves it, as the original does.
fn save_options(cx: &App) -> unisic_after::Options {
    use unisic_kit::settings::{flag, int, text};
    unisic_after::Options {
        folder: Some(text(cx, "saveDirectory")).filter(|d| !d.is_empty()).map(Into::into),
        date_subfolders: flag(cx, "dateSubfolders"),
        template: text(cx, "filenameTemplate"),
        counter: int(cx, "filenameCounter"),
        format: text(cx, "imageFormat"),
        quality: int(cx, "imageQuality").clamp(1, 100) as u8,
        open_after_save: flag(cx, "openAfterSave"),
        convert_large: flag(cx, "autoConvertLarge").then(|| (int(cx, "autoConvertOverMb").max(0) as u32, text(cx, "autoConvertFormat"))),
        ..Default::default()
    }
}

/// convertIncoming: the format an opened file in another one leaves in, as a new file
/// beside it, never in its place; None saves over it.
fn convert_incoming(path: &Path, cx: &App) -> Option<&'static str> {
    let want = template::extension_for(&unisic_kit::settings::text(cx, "imageFormat"));
    let have = path.extension().unwrap_or_default().to_string_lossy();
    (unisic_kit::settings::flag(cx, "convertIncoming") && !template::same_format(&have, want)).then_some(want)
}

/// A new file of ours goes into the capture history, which the main window's list
/// follows on disk (`page_history::follow`).
fn record(path: PathBuf, image: RgbaImage, cx: &mut App) {
    cx.background_spawn(async move { _ = unisic_history::record(&path, &image) }).detach();
}

/// The floating stage's backdrop: primary in the middle fading to backgroundDeep at three
/// quarters of the radius, 450 x 300 and drawn four times as large, as the original has it.
// shortcut: made when the window opens, so a theme switched while an editor is up shows in
// its vignette only in the next editor. Rebuild on settings::observe if that matters.
fn vignette(from: gpui::Rgba, to: gpui::Rgba) -> Arc<RenderImage> {
    let image = RgbaImage::from_fn(450, 300, |x, y| {
        let t = (((x as f32 - 225.) / 225.).hypot((y as f32 - 150.) / 150.) / 0.75).min(1.);
        let mix = |from: f32, to: f32| ((from + (to - from) * t) * 255.).round() as u8;
        // BGRA, as the renderer takes it.
        image::Rgba([mix(from.b, to.b), mix(from.g, to.g), mix(from.r, to.r), 255])
    });
    Arc::new(RenderImage::new([image::Frame::new(image)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vignette_runs_from_primary_to_the_deep_background() {
        // Read once: a test that opens the settings applies a theme on another thread.
        let (from, to) = (rgb(PRIMARY), rgb(BACKGROUND_DEEP));
        let v = vignette(from, to);
        let px = |x: usize, y: usize| {
            let bytes = v.as_bytes(0).expect("one frame");
            let i = (y * 450 + x) * 4;
            [bytes[i + 2], bytes[i + 1], bytes[i]]
        };
        let of = |c: gpui::Rgba| [c.r, c.g, c.b].map(|v| (v * 255.).round() as u8);
        assert_eq!((px(225, 150), px(0, 0), px(449, 150)), (of(from), of(to), of(to)));
    }

    #[gpui::test]
    fn an_open_editor_follows_the_layout_the_hidden_tools_and_the_format(cx: &mut gpui::TestAppContext) {
        use unisic_kit::settings;
        unisic_i18n::set_language("en");
        let dir = std::env::temp_dir().join(format!("unisic-edit-follow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        cx.update(|cx| settings::init_with(cx, unisic_settings::Settings::open(dir.join("settings.json"))));
        let (view, cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(40, 30), None, window, cx));
        let pen = |e: &Editor| e.sequence().contains(&Entry::Tool(Tool::Pen));
        view.update(cx, |e, cx| {
            assert!(e.layout == Layout::Panels && pen(e));
            assert_eq!(e.status_line(cx), "40 × 30 px · 0 shapes · PNG");
            // The dev command's layout holds while other settings change.
            e.layout = Layout::Top;
        });
        cx.update(|_, cx| settings::set(cx, "hiddenTools", "pen"));
        view.update(cx, |e, _| assert!(e.layout == Layout::Top && !pen(e)));
        cx.update(|_, cx| {
            settings::set(cx, "editorLayout", "floating");
            settings::set(cx, "imageFormat", "webp");
        });
        view.update(cx, |e, cx| assert_eq!((e.layout, e.status_line(cx)), (Layout::Floating, "40 × 30 px · 0 shapes · WEBP".into())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_save_follows_the_format_the_name_template_and_convert_incoming(cx: &mut gpui::TestAppContext) {
        use unisic_kit::settings;
        let dir = std::env::temp_dir().join(format!("unisic-edit-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let picture = RgbaImage::from_pixel(4, 3, image::Rgba([10, 20, 30, 255]));
        let opened = dir.join("opened.png");
        picture.save(&opened).unwrap();
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("settings.json")));
            settings::set(cx, "saveDirectory", dir.join("shots").to_string_lossy().into_owned());
            settings::set(cx, "filenameTemplate", "shot_%i%");
            settings::set(cx, "filenameCounter", 7);
            settings::set(cx, "imageFormat", "jpg");
        });
        let (view, cx) = cx.add_window_view(|window, cx| Editor::new(picture.clone(), Some(opened.clone()), window, cx));
        view.update(cx, |e, cx| {
            let options = save_options(cx);
            assert_eq!(e.new_capture(&picture, &options, true, cx).unwrap(), dir.join("shots/shot_7.jpg"));
            // A clash gets -1; the counter is the capture's to raise, not a save's.
            assert_eq!(e.new_capture(&picture, &options, true, cx).unwrap(), dir.join("shots/shot_7-1.jpg"));
            assert_eq!(settings::int(cx, "filenameCounter"), 7);
            // Without convertIncoming Save goes over the opened file, every time.
            assert_eq!(convert_incoming(&opened, cx), None);
            e.save(cx);
            e.save(cx);
            assert!(e.session.status == "Saved (overwrote opened.png)" && e.overwrites());
        });
        cx.update(|_, cx| settings::set(cx, "convertIncoming", true));
        view.update(cx, |_, cx| assert_eq!((convert_incoming(&opened, cx), convert_incoming(&dir.join("b.JPEG"), cx)), (Some("jpg"), None)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
