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
    App, AppContext as _, Bounds, ClipboardItem, ClipboardKind, Context, Entity, FocusHandle, Image, ImageFormat, Keystroke, MouseButton, Pixels, Point, RenderImage,
    SharedString, Subscription, Task, Window,
};
use image::RgbaImage;
use std::{
    path::PathBuf,
    sync::Arc,
    time::Instant,
};
use unisic_after::{save, template};
use unisic_annotate::Arrange;
use unisic_i18n::{arg, tr, trn};
use unisic_kit::{
    input::TextInput,
    theme::{BACKGROUND_DEEP, PRIMARY, rgb},
};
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
    /// How much smaller the saves and uploads of this window get, an index into `COMPRESSION`.
    Compress(usize),
    Copy,
    /// Ctrl+Enter: copy, then close.
    CopyAndClose,
    /// Ctrl+X: the selected marks go, for a paste in this window.
    Cut,
    Paste,
    Insert,
    Turn(Turn),
    /// Back to the orientation the picture was opened in.
    Unturn,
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
    /// Asks, then moves the file the title names to the trash and closes.
    Trash,
    Menu(MenuKind),
    Session(SessionCommand),
    Minimize,
    Maximize,
    /// The floating layout's Back chip.
    Back,
    Close,
}

/// The picture as it was before a cut out, drawn in two halves while the second slides
/// over the band that went.
pub(super) struct Closing {
    pub image: std::sync::Arc<gpui::RenderImage>,
    pub columns: bool,
    pub from: f32,
    pub gone: f32,
    pub size: (f32, f32),
    pub start: Instant,
}

pub struct Editor {
    pub(super) marks: Marks,
    pub(super) drawing: Drawing,
    /// The marks last copied or cut, which Ctrl+V lays down again. Only until the window
    /// loses the keyboard: another app may have copied something since.
    pub(super) clip: Vec<unisic_annotate::Item>,
    /// Writes the drawing's options and the shared lists back to the settings.
    memory: Memory,
    /// The picture with its marks; during a drag, without the ones it changes.
    pub(super) layer: Layer<(Option<u64>, u64, u64, Option<[u8; 3]>)>,
    /// The marks a drag changes, alone over their own area; see `Drawing::live`.
    pub(super) live_layer: Layer<(u64, u64)>,
    /// A cut out's gap closing: the picture before it, the cut and when it went.
    pub(super) closing: Option<Closing>,
    /// The caret's blink: what it was at (the drawing's revision and the caret) and since
    /// when, so typing or moving it shows it again; and the wake for its next half.
    pub(super) blink: ((u64, usize), Instant),
    pub(super) blink_wake: Option<Task<()>>,
    /// How each picture of the undo history lies against the one opened, by its pixels;
    /// `orient_now` for one none was noted for.
    orientations: Vec<(std::sync::Weak<RgbaImage>, ops::Orientation)>,
    orient_now: ops::Orientation,
    pub(super) view: View,
    /// The window as last laid out: the pointer and the keys measure against it.
    pub(super) frame: Frame,
    /// The options' width and height as last laid out. The checks read it: elements built
    /// outside a draw go to gpui's fallback arena, which is never cleared, with every
    /// handle they hold.
    pub(super) options_size: Option<(f32, f32)>,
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
    /// windowGlass as last asked of the platform.
    pub(super) glass: unisic_kit::chrome::Backdrop,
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
    /// The handle, grip or mark under the pointer, for its shape.
    pub(super) over: Option<unisic_tools::Over>,
    /// The Eyedropper's readout: where the pointer is on the stage and the pixel under it.
    pub(super) sample: Option<((f32, f32), [u8; 4])>,
    /// The picture `drawing.glyphs` were asked for.
    glyphs_of: Option<Arc<RgbaImage>>,
    pub(super) toast: String,
    /// The Crop tool's rectangle in image pixels, and whether it is being dragged out.
    pub(super) crop: Option<(ops::P, ops::P)>,
    pub(super) crop_drag: bool,
    /// A pan under way: the button that holds it and where the pointer last was.
    pub(super) pan: Option<(MouseButton, Point<Pixels>)>,
    /// Another button was pressed during the gesture under way. Wayland's moves then name
    /// that button, and none once it is up, so only the gesture's own release ends it.
    pub(super) crossed: bool,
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
    /// The compression level, from 0 for none.
    pub(super) level: usize,
    /// Saves still being encoded.
    pub(super) saves: u32,
    /// The file's name being edited in place of the title, and the watch that takes it
    /// when the field loses the keyboard.
    pub(super) renaming: Option<(Entity<TextInput>, Subscription)>,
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
    pub fn new(image: impl Into<Arc<RgbaImage>>, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let defaults = Defaults::get(cx);
        let mut drawing = Drawing::default();
        let memory = Memory::open(&mut drawing, cx);
        // At rest the pointer selects and moves the marks.
        drawing.tools.active = Tool::Edit;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Space held when the window loses the keyboard would never see its release.
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                (this.space, this.clip) = (false, Vec::new());
                cx.notify();
            }
        })
        .detach();
        let this = cx.weak_entity();
        let follow = unisic_kit::settings::observe(cx, move |cx| _ = this.update(cx, Editor::follow_settings));
        let base = image.into();
        // Automatic compression is for captures: a file from elsewhere is not made worse by a save over it.
        let folder = save_options(cx).folder.or_else(unisic_capture::default_folder);
        let ours = path.as_ref().is_none_or(|p| folder.is_some_and(|f| p.starts_with(f)));
        let level = if ours { unisic_kit::settings::int(cx, "imageCompression").max(0) as usize } else { 0 };
        Editor {
            orientations: vec![(Arc::downgrade(&base), ops::Orientation::default())],
            marks: Marks::on(base).weighed(|b| b.as_raw().len(), Arc::ptr_eq),
            rings: Default::default(),
            drawing,
            clip: Vec::new(),
            memory,
            layer: Layer::default(),
            live_layer: Layer::default(),
            closing: None,
            blink: ((0, 0), Instant::now()),
            blink_wake: None,
            orient_now: ops::Orientation::default(),
            view: View::default(),
            frame: Frame::default(),
            options_size: None,
            dpr: window.scale_factor(),
            layout: defaults.layout,
            layout_seen: defaults.layout,
            hidden: unisic_kit::settings::text(cx, "hiddenTools"),
            system_decoration: unisic_kit::settings::get(cx).use_system_decoration(),
            glass: Default::default(),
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
            over: None,
            sample: None,
            glyphs_of: None,
            toast: String::new(),
            crop: None,
            crop_drag: false,
            pan: None,
            crossed: false,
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
            level,
            saves: 0,
            renaming: None,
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
        self.marks.touched() && self.marks.changes() != self.clean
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

    /// The file the title names: the last save, else the file the picture came from.
    pub(super) fn named_file(&self) -> Option<&PathBuf> {
        self.saved.as_ref().or(self.path.as_ref())
    }

    /// A click on the file's name: it becomes a field with the name, extension aside, selected.
    pub(super) fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(stem) = self.named_file().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()) else { return };
        if self.renaming.is_some() {
            return;
        }
        self.commit_text();
        // What is copied in the field is text: the marks kept for a paste would win over it.
        self.clip.clear();
        let input = cx.new(|cx| TextInput::new(&"editor-rename".into(), &stem, cx));
        input.update(cx, |i, cx| i.focus_all(window, cx));
        let focus = input.read(cx).focus_handle().clone();
        let left = cx.on_blur(&focus, window, |this, window, cx| this.finish_rename(true, window, cx));
        self.renaming = Some((input, left));
        cx.notify();
    }

    /// Return or leaving the field renames the file, Escape keeps its name. A name that
    /// is taken or not a name says so and leaves the file as it is.
    pub(super) fn finish_rename(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = self.renaming.take() else { return };
        window.focus(&self.focus, cx);
        cx.notify();
        let (Some(file), true) = (self.named_file().cloned(), accept) else { return };
        let name = input.read(cx).text().trim().to_owned();
        if file.file_stem().is_some_and(|s| s.to_string_lossy() == name) {
            return;
        }
        let from = file.clone();
        let renamed = cx.background_spawn(async move { unisic_history::Store::default_location().and_then(|store| store.rename(&file, &name)) });
        cx.spawn(async move |this, cx| {
            let renamed = renamed.await;
            let _ = this.update(cx, |this, cx| {
                match renamed {
                    Ok(to) => {
                        let from = std::path::absolute(&from).unwrap_or(from);
                        for p in [&mut this.saved, &mut this.path].into_iter().flatten() {
                            if std::path::absolute(&*p).is_ok_and(|a| a == from) {
                                *p = to.clone();
                            }
                        }
                        let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        this.say(arg(tr("Renamed to %1"), &[&name]));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => this.say(tr("A file with this name is already there")),
                    Err(_) => this.say(tr("Could not rename the file")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The confirmed `Command::Trash`.
    pub(super) fn trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.named_file().cloned() else { return };
        let name = self.file_name();
        let gone = cx.background_spawn(async move { unisic_history::delete_file(&file) });
        cx.spawn_in(window, async move |this, cx| {
            let gone = gone.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match gone {
                    Ok(true) => {
                        unisic_shell::sound::trash(cx);
                        window.remove_window();
                    }
                    Ok(false) => this.say(tr("Starred. Unstar to allow deleting")),
                    Err(e) => {
                        eprintln!("unisic: {name}: not moved to the trash: {e}");
                        this.say(arg(tr("Could not move %1 to trash; the file is still on disk"), &[&name]));
                    }
                }
                cx.notify();
            });
        })
        .detach();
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
        format!("{w} × {h} px · {} · {}", trn("%n shape(s)", self.marks.items().len() as i64), template::extension_for(&unisic_kit::settings::text(cx, "imageFormat")).to_uppercase()).into()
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
        if matches!(action, Action::Undo | Action::Redo) {
            self.orient_now = self.orientation();
        }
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
    /// committed. The list never shows that text.
    fn stack_index(&mut self, row: usize) -> Option<usize> {
        let (before, reopened) = (self.marks.items().len(), self.drawing.reopened());
        self.commit_text();
        let at = before.checked_sub(row + 1)?;
        // Words opened again went back under the marks above them, unless they were emptied.
        let under = self.marks.items().len() > before && reopened.is_some_and(|text| text <= at);
        Some(at + usize::from(under))
    }

    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let stage = self.stage();
        let menu = self.menu.take();
        // The selection counts places among the marks with the text being typed back in them.
        if matches!(command, Command::Cut | Command::Duplicate | Command::Arrange(_) | Command::Delete | Command::SelectAll | Command::Nudge(..)) {
            self.commit_text();
        }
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
            Command::Compress(level) => self.level = level,
            Command::Copy => self.copy(cx),
            Command::CopyAndClose => {
                self.copy(cx);
                return self.command(Command::Close, window, cx);
            }
            Command::Cut => {
                self.clip = self.drawing.copies(&self.marks, false);
                self.drawing.delete_selected(&mut self.marks);
            }
            Command::Paste => self.paste(cx),
            Command::Insert => self.insert_dialog(cx),
            Command::Turn(turn) => {
                self.commit_text();
                let o = self.orientation().then(turn);
                ops::turn(&mut self.marks, turn);
                self.note_orientation(o);
                self.changed_picture();
            }
            Command::Unturn => {
                let o = self.orientation();
                if o != ops::Orientation::default() {
                    self.commit_text();
                    ops::unturn(&mut self.marks, o);
                    self.note_orientation(ops::Orientation::default());
                    self.changed_picture();
                }
            }
            Command::Resize => {
                self.commit_text();
                self.dialog = Some(Dialog::Resize(ResizeForm::new(ops::size(&self.marks))));
            }
            Command::Trash => {
                if self.named_file().is_some() {
                    self.dialog = Some(Dialog::Trash);
                }
            }
            Command::ApplyCrop => self.apply_crop(),
            Command::Undo => self.act(Action::Undo, cx),
            Command::Redo => self.act(Action::Redo, cx),
            Command::Tool(tool) => self.pick(if self.drawing.tools.active == tool { Tool::Edit } else { tool }),
            Command::Pick(tool) => self.pick(tool),
            Command::Group(at) => {
                let entry = self.sequence().into_iter().find_map(|e| match e {
                    Entry::Group(g, members) if std::ptr::eq(g, &unisic_tools::tools::EDITOR_GROUPS[at]) => Some((g, members)),
                    _ => None,
                });
                if let Some((group, members)) = entry {
                    // toggleGroup: the open group closes, another opens on its last member.
                    let open = members.contains(&self.drawing.tools.active);
                    self.pick(if open { Tool::Edit } else { self.group_pick(group, &members) });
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
                } else if self.drawing.tools.active != Tool::Edit {
                    self.pick(Tool::Edit);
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
                self.session.sync(&self.marks);
                let job = self.session.begin_upload(image, file);
                // As an unsaved capture goes: the upload format, else the save format.
                let s = unisic_kit::settings::get(cx);
                let format = template::upload_format(&s.upload_format()).unwrap_or(template::save_format(&s.image_format()));
                let (format, quality) = save::at_level(self.level, format, s.image_quality().clamp(1, 100) as u8);
                let name = s.next_file_name();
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
                            this.changed_picture();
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
        if after.copy.is_some() {
            self.clip.clear();
        }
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
            ReviewEvent::Kind(kind, false) => {
                // The marks left count differently: nothing stays selected by its old place.
                self.drawing.select(&mut self.marks, None);
                self.marks.remove_redactions(kind);
            }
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
    /// How the picture lies against the one opened.
    pub(super) fn orientation(&self) -> ops::Orientation {
        let base = Arc::as_ptr(self.marks.base());
        self.orientations.iter().find(|(w, _)| w.as_ptr() == base).map_or(self.orient_now, |e| e.1)
    }

    /// The picture now lies as `o`. Only live pictures are kept, so the list is as long as
    /// the undo history at most, and a dead one's address is never met again.
    fn note_orientation(&mut self, o: ops::Orientation) {
        let base = Arc::as_ptr(self.marks.base());
        self.orientations.retain(|(w, _)| w.strong_count() > 0 && w.as_ptr() != base);
        self.orientations.push((Arc::downgrade(self.marks.base()), o));
        self.orient_now = o;
    }

    pub(super) fn changed_picture(&mut self) {
        // A crop or a resize keeps the way the picture lies.
        self.note_orientation(self.orientation());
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
        let Some((columns, from, to)) = self.drawing.cut.take() else { return };
        let (before, size) = (self.layer.last(), ops::size(&self.marks));
        if ops::cut_out(&mut self.marks, columns, from, to) {
            self.changed_picture();
            let (w, h) = ops::size(&self.marks);
            self.closing = before.map(|image| Closing {
                image,
                columns,
                from: from.min(to) as f32,
                gone: if columns { size.0 - w } else { size.1 - h } as f32,
                size: (size.0 as f32, size.1 as f32),
                start: Instant::now(),
            });
        }
    }

    /// Whether the window may go; with work nothing ever took out it asks first. After one
    /// save, copy or upload it never asks again, as in the original.
    pub fn may_close(&mut self) -> bool {
        // A second at most, and closing now would lose the word of a save that failed.
        if self.saves > 0 {
            return false;
        }
        self.commit_text();
        if self.marks.touched() && !self.exported && self.dialog != Some(Dialog::Discard) {
            self.dialog = Some(Dialog::Discard);
            return false;
        }
        true
    }

    /// Encodes with `work`, then tells `done`: at once without compression, and off the
    /// window's thread with it, which takes ffmpeg a moment. An edit made meanwhile is not in
    /// the file, so the picture then counts as unsaved.
    fn encode<T: Send + 'static>(&mut self, cx: &mut Context<Self>, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static) {
        if self.level == 0 {
            let result = work();
            return done(self, result, cx);
        }
        self.say(tr("Saving…"));
        self.saves += 1;
        self.session.sync(&self.marks);
        let edits = self.session.edits;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { work() }).await;
            let _ = this.update(cx, |this, cx| {
                this.saves -= 1;
                this.session.sync(&this.marks);
                let before = (this.exported, this.clean);
                done(this, result, cx);
                if this.session.edits != edits {
                    (this.exported, this.clean) = before;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The quality a compression level gives a file that is written over or named by hand.
    fn quality(&self) -> Option<u8> {
        self.level.checked_sub(1).map(|l| save::LEVELS[l])
    }

    /// Save: over the file the picture came from, or as a new capture where captures go.
    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        // Two at once would race for the same file.
        if self.saves > 0 {
            return;
        }
        let image = self.composited();
        let (options, quality, path) = (self.capture_options(None, cx), self.quality(), self.path.clone());
        let opens = path.is_none() && options.open_after_save;
        let work = move || {
            let result = match path {
                None => new_capture(&image, &options),
                // A file this build cannot write (it only reads it) leaves as a PNG beside it.
                Some(path) => {
                    let to = if ops::format_for(&path).is_some() { path } else { path.with_extension("png") };
                    ops::save(&image, &to, quality).map(|note| save::Saved { path: to, note })
                }
            };
            (image, result)
        };
        self.encode(cx, work, move |this, (image, result), cx| this.save_done(image, result, opens, cx));
    }

    fn save_done(&mut self, image: RgbaImage, result: std::io::Result<save::Saved>, opens: bool, cx: &mut Context<Self>) {
        match result {
            Ok(saved) => {
                let to = self.saved_file(saved, opens, cx);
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

    /// saveAs(format): a new capture in `ext`.
    fn save_format(&mut self, ext: &'static str, cx: &mut Context<Self>) {
        if self.saves > 0 {
            return;
        }
        let image = self.composited();
        let options = self.capture_options(Some(ext), cx);
        let opens = options.open_after_save;
        let work = move || {
            let result = new_capture(&image, &options);
            (image, result)
        };
        self.encode(cx, work, move |this, (image, result), cx| match result {
            Ok(saved) => {
                let to = this.saved_file(saved, opens, cx);
                // The whole picture goes on the clipboard too, a GIF as the GIF it saved;
                // the status keeps the saved name.
                // Without ffmpeg the GIF came out a PNG: the file's own type decides.
                let gif = to.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
                to_clipboard(&image, gif.then(|| to.clone()), cx);
                this.clip.clear();
                this.saved_to(to, image, cx);
            }
            Err(_) => this.say(tr("Save failed")),
        });
    }

    /// `save_options` in the format `ext`, or the one in the settings, at this window's level.
    fn capture_options(&self, ext: Option<&str>, cx: &App) -> unisic_after::Options {
        let options = save_options(cx);
        let (format, quality) = save::at_level(self.level, template::save_format(ext.unwrap_or(&options.format)), options.quality);
        unisic_after::Options { format: format.into(), quality, ..options }
    }

    /// The end of saveImageTo: the encoder's fallback as a toast, and the file opened
    /// when openAfterSave is on.
    fn saved_file(&mut self, saved: save::Saved, opens: bool, cx: &mut Context<Self>) -> PathBuf {
        let path = saved.path;
        if let Some(text) = saved.note {
            self.apply(session::After { toast: Some(text), ..Default::default() }, cx);
        }
        if opens {
            cx.open_with_system(&path);
        }
        path
    }

    fn saved_to(&mut self, to: PathBuf, image: RgbaImage, cx: &mut Context<Self>) {
        self.set_status(arg(tr("Saved to %1"), &[&to.display()]), true);
        record(to.clone(), image, cx);
        self.saved = Some(to);
    }

    pub(super) fn save_to(&mut self, to: PathBuf, cx: &mut Context<Self>) {
        let image = self.composited();
        // A name without a type the encoder knows is a PNG.
        let typed = ops::format_for(&to).is_some();
        let quality = self.quality();
        let work = move || {
            let exact = if typed { ops::save(&image, &to, quality) } else { Err(std::io::ErrorKind::Unsupported.into()) };
            let result = match exact {
                Ok(note) => Ok((save::Saved { path: to, note }, false)),
                // saveImageExact: a PNG of that name instead, beside any file already there, as
                // the dialog only asked about the name it was given.
                Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                    let name = if typed { to.file_stem() } else { to.file_name() };
                    let (dir, stem) = (to.parent().unwrap_or(std::path::Path::new(".")), name.unwrap_or_default().to_string_lossy());
                    let format = if quality.is_some() { "png8" } else { "png" };
                    save::save_named(&image, dir, &stem, format, quality.unwrap_or(90)).map(|saved| (saved, typed))
                }
                Err(e) => Err(e),
            };
            (image, result)
        };
        self.encode(cx, work, |this, (image, result), cx| match result {
            Ok((saved, gif_became_png)) => {
                if gif_became_png {
                    this.apply(session::gif_needs_ffmpeg(false), cx);
                }
                let to = this.saved_file(saved, false, cx);
                this.saved_to(to, image, cx);
            }
            Err(_) => this.say(tr("Save failed")),
        });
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
            if let Some(to) = unisic_kit::dialog::answer(chosen, cx).await {
                let _ = this.update(cx, |this, cx| this.save_to(to, cx));
            }
        })
        .detach();
    }

    /// The picture with its marks to the clipboard; the marks selected on purpose are also
    /// kept as marks, for a paste in this window.
    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        self.clip = if self.drawing.chosen() { self.drawing.copies(&self.marks, true) } else { Vec::new() };
        if to_clipboard(&self.composited(), None, cx) {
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

    /// Ctrl+V: the marks last copied here. Else the clipboard's image goes over the picture
    /// as a mark; without one, its text does, in the Text tool's style.
    fn paste(&mut self, cx: &mut Context<Self>) {
        self.commit_text();
        if !self.clip.is_empty() {
            // Inside the picture, whatever a crop or a turn has made of it since the copy.
            let ([l, t, r, b], boxes) = (self.bounds(), self.clip.iter().map(|i| i.bounds()));
            let around = boxes.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, i| [a[0].min(i[0]), a[1].min(i[1]), a[2].max(i[2]), a[3].max(i[3])]);
            let by = [(r - around[2]).min(0.).max(l - around[0]), (b - around[3]).min(0.).max(t - around[1])];
            self.clip.iter_mut().for_each(|i| i.move_by(by));
            self.drawing.paste(&mut self.marks, &mut self.clip);
            return self.after_tool();
        }
        let Some(item) = cx.read_clipboard(ClipboardKind::Standard) else { return };
        // The options are the user's again, not those of a mark that happens to be selected.
        self.drawing.select(&mut self.marks, None);
        let at = self.centre();
        if ops::paste(&mut self.marks, &mut self.drawing, &item, at) {
            self.take_new();
        }
    }

    /// The Edit tool takes hold of a mark that was just laid down, to put it in its place.
    fn take_new(&mut self) {
        if self.drawing.tools.active == Tool::Edit {
            let last = self.marks.items().len().checked_sub(1);
            self.drawing.select(&mut self.marks, last);
        }
    }

    pub(super) fn paste_text(&mut self, text: String) {
        let at = self.centre();
        ops::paste_text(&mut self.marks, &mut self.drawing, text, at);
    }

    fn insert_dialog(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(unisic_kit::dialog::open_file(tr(session::INSERT_TITLE), unisic_kit::dialog::pictures(), &session::insert_filter()));
        cx.spawn(async move |this, cx| {
            let Some(paths) = unisic_kit::dialog::answer(chosen, cx).await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| this.insert_file(&path, cx));
        })
        .detach();
    }

    /// A picture that cannot be read says so in the app's toast.
    pub(super) fn insert_file(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.commit_text();
        let (centre, before) = (self.centre(), self.marks.items().len());
        let after = session::insert_image_file(&mut self.marks, path, centre);
        if self.marks.items().len() > before {
            self.take_new();
        }
        self.apply(after, cx);
        cx.notify();
    }

    pub(super) fn key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        // The name field has every key; Return and Escape end it, before the field's own Escape.
        if self.renaming.is_some() {
            if let accept @ ("enter" | "escape") = key.key.as_str() {
                self.finish_rename(accept == "enter", window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.dialog.is_some() {
            return self.dialog_key(key, window, cx);
        }
        if self.menu.is_some() {
            return self.menu_key(key, window, cx);
        }
        // With the button down only Escape counts, and calls the drag off.
        if self.drawing.dragging() || self.crop_drag {
            if key.key == "escape" {
                let during = self.marks.changes();
                if !self.drawing.cancel(&mut self.marks) {
                    (self.crop, self.crop_drag) = (None, false);
                } else if self.marks.changes() != during && self.clean + 1 == during {
                    // The drag was the one change since the export, and it is gone.
                    self.clean = self.marks.changes();
                }
            }
            return;
        }
        let bounds = self.bounds();
        if self.drawing.picker().is_some() {
            self.drawing.key(key, |_| None, &mut self.marks, bounds);
            return;
        }
        // A text being typed takes every key first.
        if self.drawing.has_pending() {
            if let Some(clip) = keys::text_clip(key) {
                let selected = self.drawing.edit_selection().map(|(_, s)| s.to_owned());
                match (clip, selected) {
                    (keys::Clip::Paste, _) => {
                        if let Some(s) = cx.read_clipboard(ClipboardKind::Standard).and_then(|c| c.text()) {
                            self.drawing.edit_type(&s.replace("\r\n", "\n"));
                        }
                    }
                    (_, Some(s)) => {
                        self.clip.clear();
                        cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(s));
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
        // A search field (font, stickers) has the letters, not the tools.
        if unisic_kit::input::typing(window, cx) {
            return;
        }
        let shortcut = keys::shortcut(key, self.session.ocr_mode, !self.drawing.selection().is_empty());
        if let Some(command) = shortcut.filter(|c| self.review.is_none() || !matches!(c, Command::Pick(_) | Command::Tool(_))) {
            return self.command(command, window, cx);
        }
        // Held Space turns any tool into the hand, only when the canvas itself has focus
        // (otherwise Space activates the focused toolbar/inspector control).
        if key.key == "space" && !key.modifiers.modified() && self.focus.is_focused(window) {
            self.space = true;
        }
    }
}

/// saveImageAuto: `image` where captures go, under the file name template's name. Blocking.
fn new_capture(image: &RgbaImage, options: &unisic_after::Options) -> std::io::Result<save::Saved> {
    save::save_auto(image, options, unisic_capture::default_folder().as_deref(), &jiff::Zoned::now())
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
        ..Default::default()
    }
}

/// A new file of ours goes into the capture history, which the main window's list
/// follows on disk (`page_history::follow`).
/// `image` on the clipboard as a PNG, or with `gif`, that saved file's GIF first; false
/// when it would not encode.
fn to_clipboard(image: &RgbaImage, gif: Option<PathBuf>, cx: &mut App) -> bool {
    let Ok(save::Encoded { bytes: png, .. }) = save::encode(image, "png", 100) else { return false };
    // gpui offers Windows only the registered "PNG" format, which Paint, Office and most
    // programs do not paste: ours adds CF_DIBV5, as a capture's copy does. Off the UI
    // thread, gpui's clipboard only if ours could not take it.
    // A GIF goes through ours everywhere: gpui would offer its bytes alone, not the file.
    if cfg!(windows) || gif.is_some() {
        cx.spawn(async move |cx| {
            let left = cx
                .background_spawn(async move {
                    let copied = match &gif {
                        Some(path) => unisic_after::clipboard::copy_gif(path),
                        None => unisic_after::clipboard::copy_image(png.clone()),
                    };
                    // Which backend took a GIF, for the next report that its paste froze.
                    if gif.is_some() {
                        eprintln!("unisic-editor: GIF to the clipboard: {copied:?}");
                    }
                    copied.err().map(|_| gif.and_then(|path| std::fs::read(path).ok()).map_or(Image::from_bytes(ImageFormat::PNG, png), |b| Image::from_bytes(ImageFormat::GIF, b)))
                })
                .await;
            if let Some(image) = left {
                cx.update(|cx| cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_image(&image)));
            }
        })
        .detach();
    } else {
        cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_image(&Image::from_bytes(ImageFormat::PNG, png)));
    }
    true
}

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
        cx.update(|cx| settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(40, 30), None, window, cx));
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
    fn an_open_text_keeps_the_rows_right_and_asks_before_closing(cx: &mut gpui::TestAppContext) {
        use unisic_annotate::{DEFAULT_COLOR, Item, Shape};
        let dir = std::env::temp_dir().join(format!("unisic-edit-open-text-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(400, 300), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                let rect = |x: f32| Item::new(Shape::Rect([x, 100.], [x + 50., 150.]), DEFAULT_COLOR, 4.);
                let text = Item::new(Shape::Text { at: [10., 10.], text: "ab".into() }, DEFAULT_COLOR, 4.);
                let texts = |e: &Editor| e.marks.items().iter().map(|i| matches!(i.shape, Shape::Text { .. })).collect::<Vec<_>>();
                e.marks.edit_all(false).extend([rect(200.), text, rect(300.)]);
                let open = |e: &mut Editor| assert!(e.drawing.double_click(&mut e.marks, [0., 0., 400., 300.], [15., 20.]));
                // Rows count from the top: over the open text, then under it.
                open(e);
                e.command(Command::Row(1, false), window, cx);
                assert_eq!(e.drawing.selection(), [0]);
                open(e);
                e.command(Command::DeleteRow(0), window, cx);
                assert_eq!(texts(e), [false, true]);
                // Delete takes the open text, not the mark that slid into its place.
                e.marks.edit_all(false).push(rect(300.));
                open(e);
                e.command(Command::Delete, window, cx);
                assert_eq!(texts(e), [false, false]);
                e.command(Command::Undo, window, cx);
                assert_eq!(texts(e), [false, true, false]);
                e.marks.edit_all(false).pop();
                // Emptied words go, and the row still is the mark it showed.
                e.marks.edit_all(false).push(rect(300.));
                open(e);
                e.drawing.edit_type("");
                e.drawing.edit_key(&Keystroke::parse("backspace").unwrap(), &mut e.marks, [0., 0., 400., 300.]);
                e.command(Command::Row(0, false), window, cx);
                assert_eq!((texts(e), e.drawing.selection()), (vec![false, false], &[1][..]));
            })
        });
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(400, 300), None, window, cx));
        view.update(cx, |e, _| {
            assert!(e.may_close());
            e.pick(Tool::Text);
            e.drawing.press(&mut e.marks, [0., 0., 400., 300.], [20., 20.], Default::default(), |_| None);
            e.drawing.edit_type("ab");
            assert!(!e.may_close() && e.dialog == Some(Dialog::Discard), "the words being typed are unsaved work");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_picture_the_caller_keeps_is_shared_and_never_written(cx: &mut gpui::TestAppContext) {
        use unisic_annotate::{DEFAULT_COLOR, Item, Shape};
        let dir = std::env::temp_dir().join(format!("unisic-edit-shared-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let kept = Arc::new(crate::editor::dev::test_image(40, 30));
        let before = (*kept).clone();
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(kept.clone(), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                assert!(Arc::ptr_eq(e.marks.base(), &kept));
                e.marks.add(Item::new(Shape::Rect([5., 5.], [20., 20.]), DEFAULT_COLOR, 4.));
                assert!(e.composited() != before);
                // A turn, a cut, a crop and a resize each lie on a picture of their own.
                e.command(Command::Turn(ops::Turn::FlipV), window, cx);
                assert!(ops::cut_out(&mut e.marks, true, 2, 9) && ops::crop(&mut e.marks, [1., 1.], [20., 20.]) && ops::resize(&mut e.marks, 50, 60));
                assert!(!Arc::ptr_eq(e.marks.base(), &kept));
                while e.marks.undo() {}
                assert!(Arc::ptr_eq(e.marks.base(), &kept));
            })
        });
        assert!(*kept == before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn undo_holds_eight_big_pictures_not_a_hundred(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-edit-weight-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(4000, 3000), None, window, cx));
        cx.update(|_, cx| {
            view.update(cx, |e, _| {
                // 48 MB each: nine are over the 256 MB.
                let pictures: Vec<_> = (0..12).map(|_| Arc::new(RgbaImage::new(4000, 3000))).collect();
                pictures.iter().for_each(|p| e.marks.rebase(p.clone(), Vec::new()));
                assert_eq!(pictures.iter().filter(|p| Arc::strong_count(p) > 1).count(), 9);
                while e.marks.undo() {}
                assert!(e.edited(), "the picture it opened with is out of reach, so closing asks");
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn the_orientation_follows_undo_and_redo(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-edit-turns-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(40, 30), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                let mut rot = |e: &mut Editor, c| {
                    e.command(c, window, cx);
                    e.orientation().rot
                };
                let right = Command::Turn(ops::Turn::Right);
                assert_eq!([rot(e, right), rot(e, Command::Undo), rot(e, Command::Redo)], [1, 0, 1]);
                // A removed background leaves another picture lying the same way.
                ops::replace_flattened(&mut e.marks, RgbaImage::new(30, 40));
                e.changed_picture();
                assert_eq!([rot(e, right), rot(e, Command::Undo), rot(e, Command::Undo), rot(e, Command::Undo)], [2, 1, 1, 0]);
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_save_follows_the_format_and_the_name_template(cx: &mut gpui::TestAppContext) {
        use unisic_kit::settings;
        let _data = crate::TEST_DATA.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("unisic-edit-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The saves go into the capture history: this folder's, never the user's.
        unsafe { std::env::set_var("UNISIC_DATA", dir.join("data")) };
        let picture = RgbaImage::from_pixel(4, 3, image::Rgba([10, 20, 30, 255]));
        let opened = dir.join("opened.png");
        picture.save(&opened).unwrap();
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf")));
            settings::set(cx, "saveDirectory", dir.join("shots").to_string_lossy().into_owned());
            settings::set(cx, "filenameTemplate", "shot_%i%");
            settings::set(cx, "filenameCounter", 7);
            settings::set(cx, "imageFormat", "jpg");
            settings::set(cx, "imageCompression", 2);
        });
        for (path, level) in [(None, 2), (Some(dir.join("shots/2026-12/a.png")), 2), (Some(opened.clone()), 0)] {
            let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(picture.clone(), path, window, cx));
            assert_eq!(view.update(cx, |e, _| e.level), level);
        }
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(picture.clone(), Some(opened.clone()), window, cx));
        view.update(cx, |e, cx| {
            let options = save_options(cx);
            assert_eq!(new_capture(&picture, &options).unwrap().path, dir.join("shots/shot_7.jpg"));
            // A clash gets -1; the counter is the capture's to raise, not a save's.
            assert_eq!(new_capture(&picture, &options).unwrap().path, dir.join("shots/shot_7-1.jpg"));
            assert_eq!(settings::int(cx, "filenameCounter"), 7);
            // Save goes over the opened file, every time.
            e.save(cx);
            e.save(cx);
            assert!(e.session.status == "Saved (overwrote opened.png)" && e.overwrites());
            // Save As: the dialog asked about "taken", not about the file ".png" makes of it.
            std::fs::write(dir.join("taken.png"), "old").unwrap();
            e.save_to(dir.join("taken"), cx);
            assert_eq!((std::fs::read(dir.join("taken.png")).unwrap(), e.saved.clone()), (b"old".to_vec(), Some(dir.join("taken-1.png"))));
            e.save_to(dir.join("shot.v2"), cx);
            assert_eq!(e.saved, Some(dir.join("shot.v2.png")));
            // The name it did ask about is replaced.
            e.save_to(dir.join("taken.png"), cx);
            assert_ne!(std::fs::read(dir.join("taken.png")).unwrap(), b"old");
        });
        // A compressed save runs beside the window: it stays open for it, and an edit made
        // meanwhile is still unsaved.
        view.update(cx, |e, cx| {
            e.level = 4;
            e.save(cx);
            assert!(e.saves == 1 && !e.may_close());
            ops::replace_flattened(&mut e.marks, picture.clone());
        });
        cx.run_until_parked_with_frame();
        view.update(cx, |e, _| {
            assert!(e.saves == 0 && e.session.status == "Saved (overwrote opened.png)" && e.edited(), "{}", e.session.status);
            assert_eq!([save::at_level(0, "png", 90), save::at_level(4, "png", 90), save::at_level(1, "jpg", 40)], [("png", 90), ("png8", 10), ("jpg", 40)]);
        });
        // The history writes are background tasks: done before the folder goes.
        cx.run_until_parked_with_frame();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
