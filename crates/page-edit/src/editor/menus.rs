//! The editor's menus (UMenuButton's popup) and its modal dialogs.

use super::{
    ops::{self, Turn},
    window::{Command, Editor, SessionCommand},
};
use gpui::{Anchor, AnyElement, Context, CursorStyle, Div, FontWeight, Keystroke, Role, Window, anchored, deferred, div, point, prelude::*, px};
use std::time::Instant;
use unisic_annotate::Arrange;
use unisic_i18n::{arg, tr, trc, trn};
use unisic_kit::{kit::*, settings::COMPRESSION, theme::*};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MenuKind {
    /// The split button's dropdown.
    Save,
    More,
    /// The levels, in place of the menu with the save rows.
    Compression,
    Arrange,
    /// A right click on a mark (editorShapeMenu).
    Shape,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Menu {
    pub kind: MenuKind,
    /// Where the shape menu opened, from the window's corner; the others hang off their button.
    pub at: Option<(f32, f32)>,
    /// The row the arrow keys are on.
    pub index: Option<usize>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub label: String,
    pub icon: &'static str,
    pub hint: &'static str,
    pub sep: bool,
    pub enabled: bool,
    pub command: Command,
}

fn item(label: &str, icon: &'static str, hint: &'static str, sep: bool, command: Command) -> Item {
    Item { label: label.into(), icon, hint, sep, enabled: true, command }
}

const ARRANGE: [(&str, &str, Arrange); 4] = [
    ("Bring to front", "Ctrl+Shift+]", Arrange::ToFront),
    ("Bring forward", "Ctrl+]", Arrange::Forward),
    ("Send backward", "Ctrl+[", Arrange::Backward),
    ("Send to back", "Ctrl+Shift+[", Arrange::ToBack),
];

/// saveActions. This port writes PNG unless told otherwise, so that row is the default.
/// A GIF is written by ffmpeg, so without it the row is greyed out.
fn save_items(ffmpeg: bool) -> Vec<Item> {
    let save = "document-save";
    vec![
        item(tr("Save as…"), save, "Ctrl+Shift+S", false, Command::SaveAs),
        item(tr("Save as PNG"), save, trc("EditorWindow", "Default"), true, Command::SaveFormat("png")),
        item(tr("Save as JPEG"), save, "", false, Command::SaveFormat("jpg")),
        item(tr("Save as WebP"), save, "", false, Command::SaveFormat("webp")),
        Item { enabled: ffmpeg, ..item(tr("Save as GIF"), save, if ffmpeg { "" } else { tr("Needs ffmpeg") }, false, Command::SaveFormat("gif")) },
        item(tr("Compression"), "transform-scale", "", true, Command::Menu(MenuKind::Compression)),
    ]
}

/// "Delete %n shape(s)" past one, as the chip and the menu both say it.
pub fn delete_label(count: usize) -> String {
    if count > 1 { trn("Delete %n shape(s)", count as i64) } else { tr("Delete shape").into() }
}

pub fn items(kind: MenuKind, floating: bool, selected: usize) -> Vec<Item> {
    items_with(kind, floating, selected, ffmpeg())
}

/// Looked for until it is found: the menu is built on every frame it is open, and ffmpeg may
/// be installed while the app runs.
fn ffmpeg() -> bool {
    static FOUND: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    FOUND.get().is_some() || unisic_after::save::ffmpeg_available() && FOUND.set(()).is_ok()
}

fn items_with(kind: MenuKind, floating: bool, selected: usize, ffmpeg: bool) -> Vec<Item> {
    let arrange = |first_sep: bool| ARRANGE.iter().enumerate().map(move |(i, (label, hint, to))| item(tr(label), "", hint, first_sep && i == 0, Command::Arrange(*to)));
    match kind {
        MenuKind::Save => save_items(ffmpeg),
        MenuKind::More => {
            let mut all = if floating { save_items(ffmpeg) } else { Vec::new() };
            all.extend([
                item(tr("Select text…"), "select", "", floating, Command::Session(SessionCommand::StartOcrPick)),
                item(tr("Rotate left"), "object-rotate-left", "", true, Command::Turn(Turn::Left)),
                item(tr("Rotate right"), "object-rotate-right", "", false, Command::Turn(Turn::Right)),
                item(tr("Flip horizontally"), "object-flip-horizontal", "", false, Command::Turn(Turn::FlipH)),
                item(tr("Flip vertically"), "object-flip-vertical", "", false, Command::Turn(Turn::FlipV)),
                item(tr("Original orientation"), "edit-undo", "", false, Command::Unturn),
                item(tr("Resize…"), "transform-scale", "", false, Command::Resize),
                item(tr("Print…"), "document-print", "Ctrl+P", true, Command::Session(SessionCommand::Print)),
                item(tr("Move to trash…"), "edit-delete", "", true, Command::Trash),
            ]);
            all
        }
        MenuKind::Compression => COMPRESSION.iter().enumerate().map(|(level, name)| item(trc("Compression", name), "", "", false, Command::Compress(level))).collect(),
        MenuKind::Arrange => arrange(false).collect(),
        MenuKind::Shape => {
            let mut all = vec![item(tr("Duplicate"), "", "Ctrl+D", false, Command::Duplicate)];
            all.extend(arrange(true));
            all.push(item(&delete_label(selected), "", "Del", true, Command::Delete));
            all
        }
    }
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
    pub fn new(start: (u32, u32)) -> Self {
        ResizeForm { start, fields: [start.0.to_string(), start.1.to_string()], focus: 0, keep: true, refused: false }
    }

    /// With the aspect kept, the other field follows the one just typed in.
    fn follow(&mut self, from: usize) {
        let (a, b) = if from == 0 { (self.start.0, self.start.1) } else { (self.start.1, self.start.0) };
        if let Some(v) = self.fields[from].parse::<u64>().ok().filter(|&v| self.keep && v > 0) {
            self.fields[1 - from] = ((v as f64 * b as f64 / a as f64).round() as u64).max(1).to_string();
        }
    }

    fn key(&mut self, key: &str) {
        match key {
            "tab" => self.focus = 1 - self.focus,
            "backspace" => {
                self.fields[self.focus].pop();
                self.follow(self.focus);
            }
            // [0-9]{1,5}: 16384 is the longest side there is.
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() && self.fields[self.focus].len() < 5 => {
                self.fields[self.focus].push_str(k);
                self.follow(self.focus);
            }
            _ => {}
        }
    }

    fn size(&self) -> Option<(u32, u32)> {
        Some((self.fields[0].parse().ok()?, self.fields[1].parse().ok()?))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Dialog {
    Overwrite,
    Discard,
    /// The file the title names, to the trash.
    Trash,
    Resize(ResizeForm),
}

impl Dialog {
    pub fn id(&self) -> &'static str {
        match self {
            Dialog::Overwrite => "overwrite",
            Dialog::Discard => "discard",
            Dialog::Trash => "trash",
            Dialog::Resize(_) => "resize",
        }
    }
}

impl Editor {
    pub(super) fn menu_items(&self, kind: MenuKind) -> Vec<Item> {
        let turned = self.orientation() != ops::Orientation::default();
        let mut all = items(kind, self.layout.floating(), self.drawing.selection().len());
        for row in &mut all {
            match row.command {
                Command::Unturn => row.enabled = turned,
                Command::Menu(MenuKind::Compression) => row.hint = trc("Compression", COMPRESSION[self.level]),
                Command::Compress(level) if level == self.level => row.icon = "checkmark",
                Command::Trash => row.enabled = self.named_file().is_some(),
                _ => {}
            }
        }
        all
    }

    /// A right click at `at` (window) on the image pixel `p`: the mark there is selected
    /// and gets its menu.
    pub(super) fn shape_menu(&mut self, at: (f32, f32), p: ops::P) {
        self.commit_text();
        self.drawing.select_at(&mut self.marks, p, true);
        if !self.drawing.selection().is_empty() {
            self.menu = Some(Menu { kind: MenuKind::Shape, at: Some(at), index: None });
        }
    }

    pub(super) fn menu_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut menu) = self.menu else { return };
        let count = items(menu.kind, self.layout.floating(), self.drawing.selection().len()).len();
        match key.key.as_str() {
            "escape" => self.menu = None,
            "down" => menu.index = Some(menu.index.map_or(0, |i| (i + 1) % count)),
            "up" => menu.index = Some(menu.index.map_or(count - 1, |i| (i + count - 1) % count)),
            "space" | "enter" => {
                self.menu = None;
                if let Some(item) = menu.index.and_then(|i| self.menu_items(menu.kind).into_iter().nth(i)).filter(|i| i.enabled) {
                    self.command(item.command, window, cx);
                }
            }
            _ => {}
        }
        if self.menu.is_some() {
            self.menu = Some(menu);
        }
    }

    /// The open menu of `kind`, to hang on its button: under it and flush right, or over
    /// it with `above`. The shape menu opens at the pointer instead.
    pub(super) fn menu_view(&self, kind: MenuKind, above: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.filter(|m| m.kind == kind)?;
        let all = self.menu_items(kind);
        let icons = all.iter().any(|i| !i.icon.is_empty());
        let rows = all.into_iter().enumerate().map(|(n, item)| {
            let command = item.command;
            let row = div()
                .id(("menu-row", n))
                .role(Role::MenuItem)
                .aria_label(item.label.clone())
                .h(px(36.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(RADIUS_S))
                .when(menu.index == Some(n), |d| d.bg(ACCENT_14))
                .map(|d| if item.enabled { d.cursor_pointer() } else { d.opacity(0.4) })
                .hover_fade({
                    let enabled = item.enabled;
                    move |d| if enabled { d.bg(ACCENT_14) } else { d }
                })
                .when(icons, |d| d.child(div().w(px(27.)).flex_none().when(!item.icon.is_empty(), |d| d.child(icon(item.icon, 16.)))))
                .child(txt(FONT_S + 1.).flex_1().whitespace_nowrap().child(item.label))
                .when(!item.hint.is_empty(), |d| d.child(txt(FONT_S).pl(px(24.)).whitespace_nowrap().text_color(TEXT_TERTIARY).child(item.hint)))
                .when(item.enabled, |d| d.on_click(cx.listener(move |this, _, window, cx| this.command(command, window, cx))));
            div().when(item.sep, |d| d.child(div().h(px(1.)).my(px(4.)).mx(px(6.)).bg(DIVIDER))).child(row)
        });
        let card = div()
            .id("editor-menu")
            .occlude()
            .min_w(px(220.))
            .p(px(6.))
            .flex()
            .flex_col()
            .rounded(px(RADIUS_M))
            .shadow(drop_shadow(SHADOW, 5., 28.))
            .map(|d| unisic_kit::kit::menu_surface(d, rgb(SURFACE)))
            .cursor(CursorStyle::Arrow)
            .children(rows)
            .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                if this.menu.take().is_some() {
                    this.menu_closed = Some((kind, Instant::now()));
                    cx.notify();
                }
            }));
        let popup = anchored().snap_to_window_with_margin(px(8.));
        Some(match menu.at {
            Some((x, y)) => deferred(popup.position(point(px(x), px(y))).child(card)).with_priority(2).into_any_element(),
            None => {
                let (corner, slot): (_, fn(Div) -> Div) = if above { (Anchor::BottomRight, |d| d.top(px(-4.))) } else { (Anchor::TopRight, |d| d.bottom(px(-4.))) };
                deferred(slot(div().absolute().right_0().size_0()).child(popup.anchor(corner).child(card))).with_priority(2).into_any_element()
            }
        })
    }

    /// The dialog's default button, or Escape.
    pub(super) fn dialog_done(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.dialog.take() {
            Some(Dialog::Overwrite) if accept => self.save(cx),
            Some(Dialog::Discard) if accept => window.remove_window(),
            Some(Dialog::Trash) if accept => self.trash(window, cx),
            Some(Dialog::Resize(mut form)) if accept => {
                let done = form.size().is_some_and(|(w, h)| w > 0 && h > 0 && ops::resize(&mut self.marks, w, h));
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

    pub(super) fn dialog_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        match (key.key.as_str(), &mut self.dialog) {
            ("escape", _) => self.dialog_done(false, window, cx),
            // A destructive dialog opens with Cancel focused.
            ("enter", Some(Dialog::Discard | Dialog::Trash)) => self.dialog_done(false, window, cx),
            ("enter", _) => self.dialog_done(true, window, cx),
            (k, Some(Dialog::Resize(form))) => form.key(k),
            _ => {}
        }
    }

    fn with_form(&mut self, change: impl FnOnce(&mut ResizeForm), cx: &mut Context<Self>) {
        if let Some(Dialog::Resize(form)) = &mut self.dialog {
            change(form);
        }
        cx.notify();
    }

    // shortcut: the overwrite question is drawn in the window, where the original asks
    // through the system's message box.
    pub(super) fn dialog_view(&self, dialog: &Dialog, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (title, text, accept, variant) = match dialog {
            Dialog::Trash => (tr("Move to the trash?"), "", tr("Delete"), Variant::Danger),
            Dialog::Overwrite => (tr("Overwrite file?"), tr("This replaces the original saved image with your edited version. This can't be undone."), tr("Save"), Variant::Filled),
            Dialog::Discard => (tr("Discard annotations?"), tr("You have unsaved annotations. Close the editor and discard them?"), trc("EditorWindow", "Discard"), Variant::Danger),
            Dialog::Resize(_) => (tr("Resize image"), tr("Up to 16384 px a side and 64 megapixels in total."), tr("Resize"), Variant::Filled),
        };
        let text = match dialog {
            Dialog::Trash => arg(tr("%1 goes to the trash. Changes you have not saved are lost."), &[&self.file_name()]),
            _ => text.to_owned(),
        };
        let form = match dialog {
            Dialog::Resize(form) => Some(form),
            _ => None,
        };
        let field = |i: usize, label: &'static str, form: &ResizeForm, cx: &mut Context<Self>| {
            let focused = form.focus == i;
            div()
                .id(label)
                .role(Role::TextInput)
                .aria_label(label)
                .w(px(110.))
                .h(px(40.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(RADIUS_M))
                .bg(rgb(SURFACE_HI))
                .border_1()
                .border_color(if focused { ACCENT_FULL } else { DIVIDER })
                .cursor(CursorStyle::IBeam)
                .child(txt(FONT_M).child(form.fields[i].clone()))
                .when(focused, |d| d.child(div().w(px(1.)).h(px(18.)).bg(rgb(ACCENT))))
                .on_click(cx.listener(move |this, _, _, cx| this.with_form(|f| f.focus = i, cx)))
        };
        let dim = |s: &'static str| txt(FONT_M).text_color(TEXT_SECONDARY).child(s);
        let width = f32::min(if form.is_some() { 380. } else { 440. }, f32::from(window.viewport_size().width) - 64.);
        let card = div()
            .id("editor-dialog")
            .occlude()
            .role(Role::Dialog)
            .aria_label(title)
            .w(px(width))
            .p(px(SPACING_XL))
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .rounded(px(RADIUS_L))
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(DIVIDER)
            .child(txt(FONT_L).font_weight(FontWeight::SEMIBOLD).child(title))
            .children(form.map(|f| {
                div().flex().items_center().gap(px(SPACING_S)).child(field(0, tr("Width in pixels"), f, cx)).child(dim("×")).child(field(1, tr("Height in pixels"), f, cx)).child(dim("px"))
            }))
            .children(form.map(|f| {
                let keep = switch("keep-aspect", f.keep).aria_label(tr("Keep aspect ratio")).on_click(cx.listener(|this, _, _, cx| {
                    this.with_form(
                        |f| {
                            f.keep = !f.keep;
                            f.follow(0);
                        },
                        cx,
                    )
                }));
                div().flex().items_center().gap(px(SPACING_M)).child(keep).child(txt(FONT_M).child(tr("Keep aspect ratio")))
            }))
            .when(form.is_none_or(|f| f.refused), |d| d.child(txt(FONT_S + 1.).text_color(if form.is_some() { rgb(DANGER) } else { TEXT_SECONDARY.rgba() }).child(text)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(SPACING_S))
                    .child(button("dialog-cancel", tr("Cancel"), "", Variant::Ghost, false).on_click(cx.listener(|this, _, window, cx| this.dialog_done(false, window, cx))))
                    .child(button("dialog-accept", accept, "", variant, false).on_click(cx.listener(|this, _, window, cx| this.dialog_done(true, window, cx)))),
            );
        let scrim = div()
            .id("editor-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(MODAL_SCRIM)
            // A press outside closes it, as Escape does.
            .on_click(cx.listener(|this, _, window, cx| this.dialog_done(false, window, cx)))
            .child(card.on_click(|_, _, cx| cx.stop_propagation()));
        unisic_kit::kit::appear(scrim, "editor-scrim", unisic_kit::theme::ANIM_MED, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(kind: MenuKind, floating: bool, selected: usize) -> Vec<(String, &'static str, bool)> {
        items_with(kind, floating, selected, true).into_iter().map(|i| (i.label, i.hint, i.sep)).collect()
    }

    #[test]
    fn gif_is_greyed_out_without_ffmpeg() {
        let gif = |ffmpeg| items_with(MenuKind::Save, false, 0, ffmpeg).into_iter().find(|i| i.command == Command::SaveFormat("gif")).map(|i| (i.hint, i.enabled));
        assert_eq!((gif(true), gif(false)), (Some(("", true)), Some(("Needs ffmpeg", false))));
    }

    #[test]
    fn the_arrange_rows_are_named_in_every_language() {
        for (label, ..) in ARRANGE {
            assert!(unisic_i18n::known("", "", label), "{label}");
        }
    }

    #[test]
    fn the_menus_row_by_row() {
        unisic_i18n::set_language("en");
        let more = labels(MenuKind::More, false, 0);
        assert_eq!(more.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), [
            "Select text…",
            "Rotate left",
            "Rotate right",
            "Flip horizontally",
            "Flip vertically",
            "Original orientation",
            "Resize…",
            "Print…",
            "Move to trash…"
        ]);
        assert_eq!(more.iter().map(|r| r.2).collect::<Vec<_>>(), [false, true, false, false, false, false, false, true, true]);
        assert_eq!(more[7].1, "Ctrl+P");
        // Floating has no split button: its rows lead the More menu, and Select text gets a divider.
        let floating = labels(MenuKind::More, true, 0);
        assert_eq!(floating[..6], labels(MenuKind::Save, false, 0)[..]);
        assert_eq!((floating.len(), &floating[6]), (15, &("Select text…".to_string(), "", true)));
        let save = labels(MenuKind::Save, false, 0);
        assert_eq!(save[0], ("Save as…".to_string(), "Ctrl+Shift+S", false));
        assert_eq!(save[1], ("Save as PNG".to_string(), "Default", true));
        assert_eq!(labels(MenuKind::Arrange, false, 1).iter().map(|r| r.1).collect::<Vec<_>>(), ["Ctrl+Shift+]", "Ctrl+]", "Ctrl+[", "Ctrl+Shift+["]);
        let shape = labels(MenuKind::Shape, false, 3);
        assert_eq!((shape.len(), &shape[0], &shape[1], &shape[5]), (
            6,
            &("Duplicate".to_string(), "Ctrl+D", false),
            &("Bring to front".to_string(), "Ctrl+Shift+]", true),
            &("Delete 3 shapes".to_string(), "Del", true)
        ));
        assert_eq!(labels(MenuKind::Shape, false, 1)[5].0, "Delete shape");
    }

    #[test]
    fn the_resize_form_keeps_the_aspect_and_takes_digits_only() {
        let mut f = ResizeForm::new((800, 400));
        for k in ["backspace", "backspace", "backspace", "4", "0", "x", "-"] {
            f.key(k);
        }
        assert_eq!((f.fields.clone(), f.size()), (["40".to_string(), "20".to_string()], Some((40, 20))));
        f.key("tab");
        f.keep = false;
        f.key("5");
        assert_eq!(f.size(), Some((40, 205)), "unlinked, the width stays");
        for _ in 0..4 {
            f.key("9");
        }
        assert_eq!(f.fields[1], "20599", "five digits at most");
        f.keep = true;
        f.follow(0);
        assert_eq!(f.size(), Some((40, 20)), "switching the aspect back on follows the width");
    }
}
