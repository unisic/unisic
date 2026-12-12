//! The editor window after EditorWindow.qml: the picture on a zoomable stage, the overlay's
//! tools around it in one of four layouts, and what a picture itself takes: crop, turns,
//! resize, an inserted image, save and copy.

use super::{
    ops::{self, Marks, Turn},
    view::{Stage, View},
};
use gpui::{
    AnyElement, App, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, DispatchPhase, Div, FocusHandle, FontWeight, Global, Image, ImageFormat,
    KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels, Point, ScrollDelta,
    ScrollEvent, SharedString, Window, canvas, div, fill, outline, point, prelude::*, px, relative, rgb,
};
use image::RgbaImage;
use std::{path::PathBuf, rc::Rc, sync::Arc};
use unisic_kit::{kit::*, theme::*};
use unisic_tools::{
    Drawing, Layer, Tool,
    props::{self, CHIP, GAP, ICON, tool_chip_for},
    tools::editor_tools,
};

/// Settings > Editor > Layout.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Layout {
    /// The tools in a rail on the left, the active tool's options in a column on the right.
    #[default]
    Panels,
    /// The rail, with the options in a bar across the top.
    Top,
    /// The options bar, with the tools in a pill over the bottom of the picture.
    Bottom,
    /// The picture fills the window and the controls float over it in pills.
    Floating,
}

impl Layout {
    pub const ALL: [Layout; 4] = [Layout::Panels, Layout::Top, Layout::Bottom, Layout::Floating];

    pub fn id(self) -> &'static str {
        ["panels", "top", "bottom", "floating"][self as usize]
    }

    pub fn label(self) -> &'static str {
        ["Panels", "Top bar", "Bottom bar", "Floating"][self as usize]
    }
}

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

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Save,
    SaveAs,
    Copy,
    Paste,
    Insert,
    Turn(Turn),
    Resize,
    ApplyCrop,
    NextLayout,
    ZoomIn,
    ZoomOut,
    Fit,
    Actual,
    ToggleZoom,
    Close,
}

/// The resize dialog's two numbers, as typed.
#[derive(Clone, PartialEq, Debug)]
pub struct ResizeForm {
    start: (u32, u32),
    fields: [String; 2],
    /// Which field the keys go to: 0 the width, 1 the height.
    focus: usize,
    keep: bool,
    refused: bool,
}

impl ResizeForm {
    fn new(start: (u32, u32)) -> Self {
        ResizeForm { start, fields: [start.0.to_string(), start.1.to_string()], focus: 0, keep: true, refused: false }
    }

    /// With the aspect kept, the other field follows the one just typed in.
    fn follow(&mut self) {
        let (from, to) = (self.focus, 1 - self.focus);
        let (a, b) = if from == 0 { (self.start.0, self.start.1) } else { (self.start.1, self.start.0) };
        if let Some(v) = self.fields[from].parse::<u64>().ok().filter(|&v| self.keep && v > 0) {
            self.fields[to] = ((v as f64 * b as f64 / a as f64).round() as u64).max(1).to_string();
        }
    }

    fn key(&mut self, key: &str) {
        match key {
            "tab" => self.focus = 1 - self.focus,
            "backspace" => {
                self.fields[self.focus].pop();
                self.follow();
            }
            // Plain digits only, five of them: 16384 is the longest side there is.
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() && self.fields[self.focus].len() < 5 => {
                self.fields[self.focus].push_str(k);
                self.follow();
            }
            _ => {}
        }
        self.refused = false;
    }

    fn size(&self) -> Option<(u32, u32)> {
        Some((self.fields[0].parse().ok()?, self.fields[1].parse().ok()?))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Dialog {
    Overwrite,
    Discard,
    Resize(ResizeForm),
}

const HEADER_H: f32 = 44.;
const STATUS_H: f32 = 36.;
const BAR_H: f32 = 52.;
const INSPECTOR_W: f32 = 300.;
const RAIL_PAD: f32 = 8.;
pub const MIN_SIZE: (f32, f32) = (820., 480.);

pub struct Editor {
    pub(super) marks: Marks,
    pub(super) drawing: Drawing,
    layer: Layer<(u64, u64)>,
    pub(super) view: View,
    /// The stage as last painted: the pointer and the keys measure against it.
    stage: Stage,
    stage_origin: Point<Pixels>,
    pub(super) layout: Layout,
    /// The file this picture was opened from: Save overwrites it.
    pub(super) path: Option<PathBuf>,
    /// Where the last save went.
    pub(super) saved: Option<PathBuf>,
    /// `marks.changes()` at the last save or copy; anything else is unsaved work.
    exported: u64,
    pub(super) status: SharedString,
    /// The Crop tool's rectangle in image pixels, and whether it is being dragged out.
    pub(super) crop: Option<(ops::P, ops::P)>,
    crop_drag: bool,
    /// A pan under way: where the pointer last was.
    pan: Option<Point<Pixels>>,
    space: bool,
    pub(super) dialog: Option<Dialog>,
    focus: FocusHandle,
}

impl Editor {
    pub fn new(image: RgbaImage, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let defaults = Defaults::get(cx);
        let mut drawing = Drawing::default();
        // There is no region to select here, so the pointer starts as the mark picker.
        drawing.tools.pick(Tool::Edit);
        let c = defaults.stroke_color;
        drawing.color = Some([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        drawing.width = defaults.stroke_width;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let stage = Stage { size: (MIN_SIZE.0, MIN_SIZE.1), pad: SPACING_XL, image: image.dimensions(), dpr: window.scale_factor() };
        Editor {
            marks: Marks::on(Arc::new(image)),
            drawing,
            layer: Layer::default(),
            view: View::default(),
            stage,
            stage_origin: Point::default(),
            layout: defaults.layout,
            path,
            saved: None,
            exported: 0,
            status: SharedString::default(),
            crop: None,
            crop_drag: false,
            pan: None,
            space: false,
            dialog: None,
            focus,
        }
    }

    pub fn title(&self) -> &'static str {
        if self.path.is_some() { "Unisic Editor (editing saved image)" } else { "Unisic Editor" }
    }

    pub fn edited(&self) -> bool {
        self.marks.changes() != self.exported
    }

    fn file_name(&self) -> String {
        let path = self.saved.as_ref().or(self.path.as_ref());
        path.and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy().into_owned())
    }

    fn bounds(&self) -> [f32; 4] {
        ops::bounds(&self.marks)
    }

    /// The stage with the picture as it is now (a crop changes it between two paints).
    pub(super) fn stage_now(&self) -> Stage {
        self.stage()
    }

    fn stage(&self) -> Stage {
        Stage { image: ops::size(&self.marks), pad: if self.layout == Layout::Floating { SPACING_M } else { SPACING_XL }, ..self.stage }
    }

    fn say(&mut self, status: impl Into<SharedString>) {
        self.status = status.into();
    }

    /// The picture as Save and Copy take it: a text still being typed is committed first.
    fn composited(&mut self) -> RgbaImage {
        let bounds = self.bounds();
        self.drawing.edit_commit(&mut self.marks, bounds);
        ops::rendered(&self.marks, &[])
    }

    pub(super) fn act(&mut self, action: props::Action, cx: &mut Context<Self>) {
        let bounds = self.bounds();
        self.drawing.act(action, &mut self.marks, bounds);
        self.after_tool();
        cx.notify();
    }

    fn after_tool(&mut self) {
        if self.drawing.tools.active != Tool::Crop {
            self.crop = None;
        }
    }

    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = self.bounds();
        let stage = self.stage();
        match command {
            Command::Save if self.path.is_some() && self.saved.is_none() => self.dialog = Some(Dialog::Overwrite),
            Command::Save => self.save(cx),
            Command::SaveAs => self.save_as(cx),
            Command::Copy => self.copy(cx),
            Command::Paste => self.paste(cx),
            Command::Insert => self.insert_dialog(cx),
            Command::Turn(turn) => {
                self.drawing.edit_commit(&mut self.marks, bounds);
                ops::turn(&mut self.marks, turn);
                self.changed_picture();
            }
            Command::Resize => {
                self.drawing.edit_commit(&mut self.marks, bounds);
                self.dialog = Some(Dialog::Resize(ResizeForm::new(ops::size(&self.marks))));
            }
            Command::ApplyCrop => self.apply_crop(),
            Command::NextLayout => self.layout = Layout::ALL[(self.layout as usize + 1) % Layout::ALL.len()],
            Command::ZoomIn => stage.zoom_by(&mut self.view, 1.2, None),
            Command::ZoomOut => stage.zoom_by(&mut self.view, 1. / 1.2, None),
            Command::Fit => self.view = View::default(),
            Command::Actual => stage.zoom_to(&mut self.view, stage.max_zoom().min(1.), None),
            Command::ToggleZoom => stage.toggle(&mut self.view),
            Command::Close => {
                if self.may_close() {
                    window.remove_window();
                }
            }
        }
        cx.notify();
    }

    /// A crop, a turn or a resize: nothing selected is where it was, and the view fits again.
    fn changed_picture(&mut self) {
        self.crop = None;
        // Picking the tool again drops the selection the old picture had.
        let (tool, bounds) = (self.drawing.tools.active, self.bounds());
        self.drawing.act(props::Action::Pick(tool), &mut self.marks, bounds);
        if self.view.zoom > self.stage().max_zoom() {
            self.view = View::default();
        }
    }

    pub(super) fn apply_crop(&mut self) {
        let Some((a, b)) = self.crop.take() else { return };
        let bounds = self.bounds();
        self.drawing.edit_commit(&mut self.marks, bounds);
        if ops::crop(&mut self.marks, a, b) {
            self.changed_picture();
            self.view = View::default();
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
        let result = match &self.path {
            // A file this build cannot write (it only reads it) leaves as a PNG beside it.
            Some(path) => {
                let to = if ops::format_for(path).is_some() { path.clone() } else { path.with_extension("png") };
                ops::save(&image, &to).map(|()| to)
            }
            None => match unisic_capture::default_folder() {
                Some(dir) => unisic_capture::save_new(&image, &dir),
                None => Err(std::io::Error::other("no folder for captures")),
            },
        };
        match result {
            Ok(to) => {
                let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.say(if self.path.as_ref() == Some(&to) { format!("Saved (overwrote {name})") } else { format!("Saved to {}", to.display()) });
                if self.path.as_ref() != Some(&to) {
                    record(to.clone(), image, cx);
                }
                self.saved = Some(to);
                self.exported = self.marks.changes();
            }
            Err(e) => self.say(format!("Save failed: {e}")),
        }
    }

    pub(super) fn save_to(&mut self, mut to: PathBuf, cx: &mut Context<Self>) {
        // A name without a type the encoder knows is a PNG.
        if ops::format_for(&to).is_none() {
            to.as_mut_os_string().push(".png");
        }
        let image = self.composited();
        match ops::save(&image, &to) {
            Ok(()) => {
                self.say(format!("Saved to {}", to.display()));
                record(to.clone(), image, cx);
                self.saved = Some(to);
                self.exported = self.marks.changes();
            }
            Err(e) => self.say(format!("Save failed: {e}")),
        }
        cx.notify();
    }

    fn save_as(&mut self, cx: &mut Context<Self>) {
        let (dir, name) = match &self.path {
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
        match image.write_to(&mut png, image::ImageFormat::Png) {
            Ok(()) => {
                cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png.into_inner())));
                self.say("Copied to clipboard");
                // A copy counts as taken out, like a save: closing does not ask.
                self.exported = self.marks.changes();
            }
            Err(e) => self.say(format!("Copy failed: {e}")),
        }
    }

    /// The image pixel in the middle of the stage: where a paste or an insert lands.
    fn centre(&self) -> ops::P {
        let stage = self.stage();
        let p = stage.place(&self.view).to_image((stage.size.0 / 2., stage.size.1 / 2.));
        let [_, _, w, h] = self.bounds();
        [p[0].clamp(0., w), p[1].clamp(0., h)]
    }

    pub(super) fn insert(&mut self, picture: RgbaImage, at: Option<ops::P>) {
        let (bounds, at) = (self.bounds(), at.unwrap_or_else(|| self.centre()));
        self.drawing.edit_commit(&mut self.marks, bounds);
        if ops::insert(&mut self.marks, picture, at) {
            // Selected at once, so it can be dragged into place.
            self.drawing.act(props::Action::Pick(Tool::Edit), &mut self.marks, bounds);
            self.drawing.select_last(&mut self.marks);
            self.crop = None;
        }
    }

    /// Ctrl+V: the clipboard's image goes over the picture as a mark.
    // shortcut: images only; the original also pastes clipboard text as a text mark.
    fn paste(&mut self, cx: &mut Context<Self>) {
        let picture = cx.read_from_clipboard().and_then(|item| {
            item.entries().iter().find_map(|e| match e {
                ClipboardEntry::Image(i) => image::load_from_memory(&i.bytes).ok().map(|i| i.into_rgba8()),
                _ => None,
            })
        });
        match picture {
            Some(p) => self.insert(p, None),
            None => self.say("No image on the clipboard"),
        }
    }

    fn insert_dialog(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Insert image".into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let loaded = cx.background_spawn(async move { ops::load(&path).map_err(|e| format!("Can't open {}: {e}", path.display())) }).await;
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok(p) => this.insert(p, None),
                    Err(e) => this.say(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The dialog's default button, or Escape.
    fn dialog_done(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.dialog.take() {
            Some(Dialog::Overwrite) if accept => self.save(cx),
            Some(Dialog::Discard) if accept => window.remove_window(),
            Some(Dialog::Resize(mut form)) if accept => {
                let done = form.size().is_some_and(|(w, h)| ops::resize(&mut self.marks, w, h));
                if done {
                    self.changed_picture();
                } else {
                    form.refused = true;
                    self.dialog = Some(Dialog::Resize(form));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let m = &key.modifiers;
        if let Some(dialog) = &mut self.dialog {
            match (key.key.as_str(), dialog) {
                ("escape", _) => self.dialog_done(false, window, cx),
                ("enter", _) => self.dialog_done(true, window, cx),
                (k, Dialog::Resize(form)) => form.key(k),
                _ => {}
            }
            return;
        }
        let bounds = self.bounds();
        if self.drawing.edit_key(key, &mut self.marks, bounds) {
            return;
        }
        if self.crop.is_some() && matches!(key.key.as_str(), "enter" | "escape") {
            return if key.key == "enter" { self.apply_crop() } else { self.crop = None };
        }
        let command = match key.key.as_str() {
            "s" if m.control && m.shift => Some(Command::SaveAs),
            "s" if m.control => Some(Command::Save),
            "w" if m.control => Some(Command::Close),
            "c" if m.control => Some(Command::Copy),
            "v" if m.control => Some(Command::Paste),
            "=" | "+" if m.control => Some(Command::ZoomIn),
            "-" if m.control => Some(Command::ZoomOut),
            "0" if m.control => Some(Command::Fit),
            "1" if m.control => Some(Command::Actual),
            _ => None,
        };
        if let Some(command) = command {
            return self.command(command, window, cx);
        }
        if self.drawing.key(key, Tool::editor_key, &mut self.marks, bounds) {
            return self.after_tool();
        }
        // Held Space turns any tool into the hand.
        if key.key == "space" {
            self.space = true;
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_some() {
            return;
        }
        window.focus(&self.focus, cx);
        cx.notify();
        if e.button == MouseButton::Middle || (e.button == MouseButton::Left && self.space) {
            self.pan = Some(e.position);
            return;
        }
        if e.button != MouseButton::Left {
            return;
        }
        let (p, bounds) = (self.at(e.position), self.bounds());
        if self.drawing.tools.active == Tool::Crop {
            let p = [p[0].clamp(0., bounds[2]), p[1].clamp(0., bounds[3])];
            (self.crop, self.crop_drag) = (Some((p, p)), true);
            return;
        }
        let base = self.marks.base().clone();
        self.drawing.reach = 1. / self.stage().place(&self.view).scale;
        self.drawing.press(&mut self.marks, bounds, p, unisic_tools::draw::mods(&e.modifiers), |p| {
            let (x, y) = (p[0].floor(), p[1].floor());
            (x >= 0. && y >= 0.).then(|| base.get_pixel_checked(x as u32, y as u32).map(|p| p.0)).flatten()
        });
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let held = e.pressed_button == Some(MouseButton::Left);
        if let Some(last) = self.pan {
            if e.pressed_button.is_none() {
                self.pan = None;
            } else {
                self.stage().pan_by(&mut self.view, (f32::from(e.position.x - last.x), f32::from(e.position.y - last.y)));
                self.pan = Some(e.position);
            }
            return cx.notify();
        }
        let (p, bounds) = (self.at(e.position), self.bounds());
        if self.crop_drag {
            if let Some((_, b)) = &mut self.crop.filter(|_| held) {
                *b = [p[0].clamp(0., bounds[2]), p[1].clamp(0., bounds[3])];
                self.crop = self.crop.map(|(a, _)| (a, *b));
            } else {
                self.crop_drag = false;
            }
            return cx.notify();
        }
        if self.drawing.move_to(&mut self.marks, bounds, p, held, unisic_tools::draw::mods(&e.modifiers)) {
            cx.notify();
        }
    }

    fn mouse_up(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        cx.notify();
        if self.pan.take().is_some() {
            return;
        }
        if std::mem::take(&mut self.crop_drag) {
            // A click without a drag keeps nothing to crop to.
            self.crop = self.crop.filter(|(a, b)| (a[0] - b[0]).abs() >= 1. && (a[1] - b[1]).abs() >= 1.);
            return;
        }
        let (p, bounds) = (self.at(e.position), self.bounds());
        self.drawing.release(&mut self.marks, bounds, p, unisic_tools::draw::mods(&e.modifiers));
    }

    /// A mouse wheel zooms under the pointer; a touchpad's two fingers pan, and zoom with Ctrl.
    fn scroll(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let stage = self.stage();
        let anchor = Some((f32::from(e.position.x - self.stage_origin.x), f32::from(e.position.y - self.stage_origin.y)));
        match e.delta {
            ScrollDelta::Lines(d) => stage.zoom_by(&mut self.view, 1.2f32.powf(d.y.clamp(-3., 3.)), anchor),
            ScrollDelta::Pixels(d) if e.modifiers.control => stage.zoom_by(&mut self.view, 1.002f32.powf(f32::from(d.y)), anchor),
            ScrollDelta::Pixels(d) => stage.pan_by(&mut self.view, (f32::from(d.x), f32::from(d.y))),
        }
        cx.notify();
    }

    /// A window position as an image pixel.
    fn at(&self, p: Point<Pixels>) -> ops::P {
        self.stage().place(&self.view).to_image((f32::from(p.x - self.stage_origin.x), f32::from(p.y - self.stage_origin.y)))
    }
}

/// A new file of ours goes into the capture history.
// shortcut: written to the history store only; the main window's list picks it up on its
// next load, since that list belongs to the capture pipeline.
fn record(path: PathBuf, image: RgbaImage, cx: &mut App) {
    cx.background_spawn(async move { _ = unisic_history::record(&path, &image) }).detach();
}

/// Swallows presses on whatever it is the first child of, so a pill over the stage does
/// not also draw on the picture under it.
fn blocker() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, _, window, _| {
            window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && bounds.contains(&e.position) {
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && bounds.contains(&e.position) {
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

fn pill() -> Div {
    div()
        .relative()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(GAP))
        .px(px(12.))
        .py(px(7.))
        .rounded(px(27.))
        .bg(rgb(PRIMARY))
        .border_1()
        .border_color(DIVIDER)
        .shadow(drop_shadow(SHADOW, 5., 28.))
        .cursor(CursorStyle::Arrow)
        .child(blocker())
}

impl Editor {
    fn chip(&self, icon: &'static str, label: &'static str, enabled: bool, command: Command, cx: &mut Context<Self>) -> AnyElement {
        let chip = tool_chip(icon, ICON, label, false, enabled);
        if enabled { chip.on_click(cx.listener(move |this, _, window, cx| this.command(command, window, cx))).into_any_element() } else { chip.into_any_element() }
    }

    fn draw_act(&self, cx: &mut Context<Self>) -> props::Act {
        let this = cx.entity();
        Rc::new(move |a, _: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.act(a, cx)))
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let act = self.draw_act(cx);
        let history = |icon: &'static str, label: &'static str, enabled: bool, a: props::Action| -> AnyElement {
            let (chip, act) = (tool_chip(icon, ICON, label, false, enabled), act.clone());
            if enabled { chip.on_click(move |_, w, cx| act(a, w, cx)).into_any_element() } else { chip.into_any_element() }
        };
        let overwrite = self.path.is_some() && self.saved.is_none();
        div()
            .h(px(HEADER_H))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(GAP))
            .px(px(SPACING_M))
            .border_b_1()
            .border_color(DIVIDER)
            .child(txt(FONT_M).font_weight(FontWeight::SEMIBOLD).child("Editor"))
            .child(txt(FONT_S + 1.).text_color(TEXT_SECONDARY).min_w_0().overflow_hidden().whitespace_nowrap().child(self.file_name()))
            .when(self.edited(), |d| {
                d.child(txt(FONT_S - 1.).px(px(8.)).py(px(2.)).rounded(px(RADIUS_S)).bg(ACCENT_16).text_color(rgb(ACCENT)).child("Edited"))
            })
            .child(div().flex_1())
            .child(history("edit-undo", "Undo (Ctrl+Z)", self.marks.can_undo(), props::Action::Undo))
            .child(history("edit-redo", "Redo (Ctrl+Y)", self.marks.can_redo(), props::Action::Redo))
            .child(props::divider())
            .child(self.chip("line-image", "Insert image", true, Command::Insert, cx))
            .child(self.chip("object-rotate-left", "Rotate left", true, Command::Turn(Turn::Left), cx))
            .child(self.chip("object-rotate-right", "Rotate right", true, Command::Turn(Turn::Right), cx))
            .child(self.chip("object-flip-horizontal", "Flip horizontally", true, Command::Turn(Turn::FlipH), cx))
            .child(self.chip("object-flip-vertical", "Flip vertically", true, Command::Turn(Turn::FlipV), cx))
            .child(self.chip("transform-scale", "Resize", true, Command::Resize, cx))
            .child(props::divider())
            .child(self.chip("line-layout", "Next layout", true, Command::NextLayout, cx))
            .child(self.chip("line-copy", "Copy (Ctrl+C)", true, Command::Copy, cx))
            .child(self.chip("document-save", "Save as (Ctrl+Shift+S)", true, Command::SaveAs, cx))
            .child(
                button("save", if overwrite { "Overwrite" } else { "Save" }, "line-save", Variant::Filled, true)
                    .on_click(cx.listener(|this, _, window, cx| this.command(Command::Save, window, cx))),
            )
    }

    fn tools(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let act = self.draw_act(cx);
        editor_tools().map(|s| tool_chip_for(s.tool, self.drawing.tools.active == s.tool, &act)).collect()
    }

    /// The active tool's options, cell by cell; for Crop, its one button.
    fn options(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.drawing.tools.active == Tool::Crop {
            let ready = self.crop.is_some() && !self.crop_drag;
            let apply = button("apply-crop", "Apply crop", "checkmark", Variant::Filled, true);
            return vec![
                if ready {
                    apply.on_click(cx.listener(|this, _, window, cx| this.command(Command::ApplyCrop, window, cx))).into_any_element()
                } else {
                    disabled(apply, 0.4).into_any_element()
                },
                txt(FONT_S).text_color(TEXT_TERTIARY).child("Drag on the picture, then Enter").into_any_element(),
            ];
        }
        let (variant, max_width) = match self.layout {
            Layout::Panels => (props::Variant::Inspector, INSPECTOR_W - 2. * SPACING_M),
            Layout::Floating => (props::Variant::Pill, 0.),
            _ => (props::Variant::Bar, 0.),
        };
        let shown = unisic_tools::tools::context_props(self.drawing.tools.active, self.drawing.selected_tool(&self.marks));
        let quick = unisic_tools::presets::quick_stickers();
        let bar = props::Bar { variant, max_width, group_limit: max_width, recent: true, quick_stickers: &quick, fonts: props::fonts(cx) };
        props::props(&self.drawing, shown, &bar, &self.draw_act(cx)).map(|(bar, _)| bar).into_iter().collect()
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let (w, h) = ops::size(&self.marks);
        let stage = self.stage();
        let zoom = stage.scale_of(&self.view);
        let text = |id: &'static str, label: String, command: Command, cx: &mut Context<Self>| {
            button(id, label, "", Variant::Ghost, true).on_click(cx.listener(move |this, _, window, cx| this.command(command, window, cx)))
        };
        div()
            .h(px(STATUS_H))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(GAP))
            .px(px(SPACING_M))
            .border_t_1()
            .border_color(DIVIDER)
            .child(txt(FONT_S).text_color(TEXT_SECONDARY).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(self.status.clone()))
            .child(txt(FONT_S).text_color(TEXT_TERTIARY).child(format!("{w} x {h} px")))
            .child(self.chip("line-minus", "Zoom out (Ctrl+-)", zoom > stage.min_zoom(), Command::ZoomOut, cx))
            .child(text("zoom", format!("{}%", (zoom * 100.).round()), Command::ToggleZoom, cx))
            .child(self.chip("line-plus", "Zoom in (Ctrl++)", zoom < stage.max_zoom(), Command::ZoomIn, cx))
            .child(text("fit", "Fit".into(), Command::Fit, cx))
            .child(text("actual", "1:1".into(), Command::Actual, cx))
    }

    fn dialog_view(&self, dialog: &Dialog, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (title, text, accept, variant) = match dialog {
            Dialog::Overwrite => ("Overwrite file?", "This replaces the original saved image with your edited version. This can't be undone.", "Overwrite", Variant::Danger),
            Dialog::Discard => ("Discard annotations?", "You have unsaved annotations. Close the editor and discard them?", "Discard", Variant::Danger),
            Dialog::Resize(_) => ("Resize image", "Up to 16384 px a side and 64 megapixels in total.", "Resize", Variant::Filled),
        };
        let form = match dialog {
            Dialog::Resize(form) => Some(form),
            _ => None,
        };
        let field = |i: usize, label: &'static str, form: &ResizeForm, cx: &mut Context<Self>| {
            let focused = form.focus == i;
            div().flex_1().flex().flex_col().gap(px(4.)).child(txt(FONT_S).text_color(TEXT_SECONDARY).child(label)).child(
                div()
                    .id(label)
                    .h(px(40.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(RADIUS_M))
                    .bg(rgb(SURFACE_HI))
                    .border_1()
                    .border_color(if focused { ACCENT_FULL } else { DIVIDER })
                    .cursor_pointer()
                    .child(txt(FONT_M).child(form.fields[i].clone()))
                    .when(focused, |d| d.child(div().w(px(1.)).h(px(18.)).bg(rgb(ACCENT))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(Dialog::Resize(form)) = &mut this.dialog {
                            form.focus = i;
                        }
                        cx.notify();
                    })),
            )
        };
        let refused = form.is_some_and(|f| f.refused);
        let card = div()
            .id("editor-dialog")
            .occlude()
            .w(px(380.))
            .p(px(SPACING_XL))
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .rounded(px(RADIUS_L))
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(DIVIDER)
            .child(txt(FONT_L).font_weight(FontWeight::SEMIBOLD).child(title))
            .children(form.map(|form| div().flex().gap(px(SPACING_M)).child(field(0, "Width", form, cx)).child(field(1, "Height", form, cx))))
            .children(form.map(|form| {
                div().flex().items_center().gap(px(SPACING_M)).child(txt(FONT_S + 1.).flex_1().child("Keep aspect ratio")).child(
                    mini_switch("keep-aspect", form.keep).aria_label("Keep aspect ratio").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(Dialog::Resize(form)) = &mut this.dialog {
                            form.keep = !form.keep;
                            form.follow();
                        }
                        cx.notify();
                    })),
                )
            }))
            .child(txt(FONT_S + 1.).text_color(if refused { rgb(DANGER) } else { TEXT_SECONDARY }).child(text))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(SPACING_S))
                    .child(button("dialog-cancel", "Cancel", "", Variant::Ghost, false).on_click(cx.listener(|this, _, window, cx| this.dialog_done(false, window, cx))))
                    .child(button("dialog-accept", accept, "", variant, false).on_click(cx.listener(|this, _, window, cx| this.dialog_done(true, window, cx)))),
            );
        div().id("editor-scrim").occlude().absolute().inset_0().flex().items_center().justify_center().bg(MODAL_SCRIM).child(card)
    }

    /// The picture, the crop frame and the selection's chrome, with the pointer wired to the
    /// window: a drag goes on past the stage's edge.
    fn stage_view(&mut self, options: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let key = (self.drawing.rev(), self.marks.changes());
        let (marks, drawing) = (&self.marks, &self.drawing);
        let layer = self.layer.get(key, drawing.dragging(), |_, _| true, window, || ops::rendered(marks, &drawing.pending().collect::<Vec<_>>()));
        let (view, stage, crop, chrome) = (self.view, self.stage(), self.crop, self.drawing.chrome(&self.marks));
        let cursor = match self.drawing.tools.active {
            _ if self.pan.is_some() => CursorStyle::ClosedHand,
            _ if self.space => CursorStyle::OpenHand,
            Tool::Edit => CursorStyle::Arrow,
            _ => CursorStyle::Crosshair,
        };
        // A fitted picture stays clear of the pills; zoomed in, it runs on under them.
        let row = CHIP + 14. + SPACING_M;
        let band = match self.layout {
            Layout::Bottom => (0., row),
            Layout::Floating => (row + if options { row - SPACING_M + SPACING_S } else { 0. }, 0.),
            _ => (0., 0.),
        };
        let this = cx.entity();
        div().relative().flex_1().min_w_0().min_h_0().overflow_hidden().bg(rgb(BACKGROUND_DEEP)).cursor(cursor).child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let stage = Stage { size: (f32::from(bounds.size.width), f32::from(bounds.size.height)), dpr: window.scale_factor(), ..stage };
                    this.update(cx, |e, cx| {
                        // The bars were laid out from the stage of the frame before.
                        if e.stage.size != stage.size || e.stage.dpr != stage.dpr {
                            cx.notify();
                        }
                        (e.stage, e.stage_origin) = (stage, bounds.origin);
                    });
                    // Presses count over the whole stage, the band under a pill included.
                    let area = Bounds::from_corners(bounds.origin - point(px(0.), px(band.0)), bounds.bottom_right() + point(px(0.), px(band.1)));
                    let placed = stage.place(&view);
                    let to = |p: ops::P| point(px(placed.origin.0 + p[0] * placed.scale), px(placed.origin.1 + p[1] * placed.scale)) + bounds.origin;
                    let (iw, ih) = (stage.image.0 as f32, stage.image.1 as f32);
                    let at = Bounds::from_corners(to([0., 0.]), to([iw, ih]));
                    window.paint_quad(outline(at.dilate(px(1.)), DIVIDER, gpui::BorderStyle::Solid));
                    let _ = window.paint_image(at, at, Default::default(), layer, 0, false);
                    if let Some((a, b)) = crop {
                        // What the crop drops is dimmed; a frame goes round what it keeps.
                        let (l, t, r, bt) = (a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1]));
                        let scrim = alpha(PRIMARY, 150. / 255.);
                        for (from, to_) in [([0., 0.], [iw, t]), ([0., bt], [iw, ih]), ([0., t], [l, bt]), ([r, t], [iw, bt])] {
                            window.paint_quad(fill(Bounds::from_corners(to(from), to(to_)), scrim));
                        }
                        window.paint_quad(outline(Bounds::from_corners(to([l, t]), to([r, bt])), rgb(ACCENT), gpui::BorderStyle::Solid));
                    }
                    if let Some(chrome) = &chrome {
                        unisic_tools::draw::paint_chrome(chrome, to, window);
                    }
                    let e = this.clone();
                    window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble && area.contains(&ev.position) {
                            e.update(cx, |e, cx| e.mouse_down(ev, window, cx));
                        }
                    });
                    let e = this.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |e, cx| e.mouse_move(ev, cx));
                        }
                    });
                    let e = this.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |e, cx| e.mouse_up(ev, cx));
                        }
                    });
                    let e = this.clone();
                    window.on_mouse_event(move |ev: &ScrollEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && area.contains(&ev.position) {
                            e.update(cx, |e, cx| e.scroll(ev, cx));
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
            .top(px(band.0))
            .bottom(px(band.1)),
        )
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(self.title());
        let layout = self.layout;
        let (mut tools, mut options) = (Some(self.tools(cx)), Some(self.options(cx)));
        let hint = || txt(FONT_S + 1.).text_color(TEXT_TERTIARY).child("Pick a tool to see its options here.");
        let view_h = f32::from(window.viewport_size().height);
        let popup = props::color_popup(&self.drawing, &self.draw_act(cx)).map(|p| p.0);
        let mut stage = self.stage_view(options.as_ref().is_some_and(|o| !o.is_empty()), window, cx);

        // Top and Bottom: the options in a bar across the top.
        let bar = matches!(layout, Layout::Top | Layout::Bottom).then(|| {
            let cells = options.take().unwrap_or_default();
            div()
                .h(px(BAR_H))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(SPACING_M))
                .px(px(SPACING_M))
                .border_b_1()
                .border_color(DIVIDER)
                .when(cells.is_empty(), |d| d.child(hint()))
                .children(cells)
        });
        // Panels and Top: the tools in a rail that takes another column in a short window.
        let rail = matches!(layout, Layout::Panels | Layout::Top).then(|| {
            let tools = tools.take().unwrap_or_default();
            let room = (view_h - HEADER_H - STATUS_H - 2. * RAIL_PAD - if bar.is_some() { BAR_H } else { 0. }).max(CHIP);
            let per_column = ((room + GAP) / (CHIP + GAP)).floor().max(1.);
            let columns = (tools.len() as f32 / per_column).ceil();
            div()
                .h_full()
                .w(px(columns * (CHIP + GAP) - GAP + 2. * RAIL_PAD))
                .flex_none()
                .flex()
                .flex_col()
                .flex_wrap()
                .content_start()
                .gap(px(GAP))
                .p(px(RAIL_PAD))
                .border_r_1()
                .border_color(DIVIDER)
                .children(tools)
        });
        let inspector = (layout == Layout::Panels).then(|| {
            let cells = options.take().unwrap_or_default();
            div()
                .w(px(INSPECTOR_W))
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(SPACING_M))
                .p(px(SPACING_M))
                .border_l_1()
                .border_color(DIVIDER)
                .child(section_label(self.drawing.tools.active.spec().label))
                .when(cells.is_empty(), |d| d.child(hint()))
                .children(cells)
        });
        // Bottom and Floating: the tools in a pill over the picture; Floating hangs the
        // options under it in a pill of their own.
        if let Some(tools) = tools.take() {
            let row = |d: Div| d.absolute().left(px(SPACING_L)).right(px(SPACING_L)).flex().flex_col().items_center().gap(px(SPACING_S));
            let options = options.take().filter(|o| !o.is_empty());
            stage = stage.child(
                row(div())
                    .map(|d| if layout == Layout::Bottom { d.bottom(px(SPACING_M)) } else { d.top(px(SPACING_M)) })
                    .child(pill().children(tools))
                    .children(options.map(|o| pill().gap(px(SPACING_M)).children(o))),
            );
        }
        let stage = stage.children(popup.map(|p| {
            let top = if layout == Layout::Floating { 2. * SPACING_M + 2. * (CHIP + 14.) + SPACING_S } else { SPACING_M };
            div().absolute().top(px(top)).right(px(SPACING_M)).cursor(CursorStyle::Arrow).child(blocker()).child(p)
        }));

        div()
            .id("editor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| this.key(&e.keystroke, window, cx)))
            .on_key_up(cx.listener(|this, e: &KeyUpEvent, _, cx| {
                if e.keystroke.key == "space" {
                    this.space = false;
                    cx.notify();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PRIMARY))
            .font_family(FONT_FAMILY)
            .text_size(px(FONT_M))
            .line_height(relative(LINE_HEIGHT))
            .text_color(rgb(TEXT_PRIMARY))
            .child(self.header(cx))
            .children(bar)
            .child(div().flex_1().min_h_0().flex().children(rail).child(stage).children(inspector))
            .child(self.status_bar(cx))
            .children(self.dialog.clone().map(|d| self.dialog_view(&d, cx)))
    }
}

/// How large the window opens for a picture of `image` pixels: the picture at 1:1 plus the
/// chrome, at least the minimum that holds every control, at most 90% of the screen.
pub fn window_size(image: (u32, u32), dpr: f32, screen: (f32, f32), layout: Layout) -> (f32, f32) {
    let pad = 2. * SPACING_XL;
    let chrome = match layout {
        Layout::Panels => (CHIP + 2. * RAIL_PAD + INSPECTOR_W + pad, HEADER_H + STATUS_H + pad),
        Layout::Top => (CHIP + 2. * RAIL_PAD + pad, HEADER_H + BAR_H + STATUS_H + pad),
        Layout::Bottom => (pad, HEADER_H + BAR_H + STATUS_H + pad),
        Layout::Floating => (2. * SPACING_M, HEADER_H + STATUS_H + 2. * SPACING_M),
    };
    let fit = |image: u32, chrome: f32, min: f32, screen: f32| (image as f32 / dpr + chrome).max(min).min((screen * 0.9).max(min)).round();
    (fit(image.0, chrome.0, MIN_SIZE.0, screen.0), fit(image.1, chrome.1, MIN_SIZE.1, screen.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_follows_the_picture_between_its_minimum_and_the_screen() {
        let screen = (1920., 1080.);
        assert_eq!(window_size((100, 100), 1., screen, Layout::Floating), MIN_SIZE);
        assert_eq!(window_size((1000, 500), 1., screen, Layout::Panels), (1000. + 56. + 300. + 64., 500. + 44. + 36. + 64.));
        assert_eq!(window_size((8000, 8000), 1., screen, Layout::Top), (1728., 972.));
        assert_eq!(window_size((2000, 1000), 2., screen, Layout::Bottom), (1064., 500. + 44. + 52. + 36. + 64.));
    }

    #[test]
    fn the_resize_form_keeps_the_aspect_and_takes_digits_only() {
        let mut f = ResizeForm::new((400, 200));
        for k in ["backspace", "backspace", "backspace", "8", "0", "x", "0"] {
            f.key(k);
        }
        assert_eq!((f.fields.clone(), f.size()), (["800".into(), "400".into()], Some((800, 400))));
        f.key("tab");
        f.keep = false;
        f.key("backspace");
        assert_eq!(f.size(), Some((800, 40)));
        f.key("backspace");
        f.key("backspace");
        assert_eq!(f.size(), None);
        for _ in 0..9 {
            f.key("9");
        }
        assert_eq!(f.fields[1], "99999");
    }
}
