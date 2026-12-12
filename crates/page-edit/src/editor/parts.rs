//! The editor's bars and pills in the four layouts, and the window's render.

use super::{
    layout::{CHIP, Frame, HEADER_H, Layout, PILL_PAD, Parts, RAIL_CHIP, Rect},
    menus::{MenuKind, delete_label},
    ops,
    window::{Command, Editor, SessionCommand},
};
use gpui::{
    AnyElement, App, ClickEvent, Context, CursorStyle, Decorations, Div, FontWeight, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ResizeEdge, Role, SharedString, Stateful, Window, div, img, prelude::*, px, relative, rgb,
};
use std::rc::Rc;
use unisic_kit::{kit::*, theme::*};
use unisic_tools::{
    Entry, Tool,
    draw::Listed,
    props::{self, Act},
    tools::EDITOR_GROUPS,
};

const BOLD: FontWeight = FontWeight::BOLD;
const SEMI: FontWeight = FontWeight::SEMIBOLD;
const MEDIUM: FontWeight = FontWeight::MEDIUM;
/// alpha(accent, 0.08): the rail's and the status bar's edge.
const EDGE: gpui::Rgba = alpha(ACCENT, 0.08);

fn place(r: Rect) -> Div {
    div().absolute().left(px(r.x)).top(px(r.y)).w(px(r.w)).h(px(r.h))
}

/// A 1 px line along one edge, drawn over the box so it takes no room in it.
fn hairline(color: gpui::Rgba, edge: fn(Div) -> Div) -> Div {
    edge(div().absolute()).bg(color)
}

fn bottom(d: Div) -> Div {
    d.left_0().right_0().bottom_0().h(px(1.))
}

fn top(d: Div) -> Div {
    d.left_0().right_0().top_0().h(px(1.))
}

fn left(d: Div) -> Div {
    d.left_0().top_0().bottom_0().w(px(1.))
}

fn right(d: Div) -> Div {
    d.right_0().top_0().bottom_0().w(px(1.))
}

/// Sep, upright: 9 wide, its line at most 24 long.
fn sep(length: f32, floating: bool) -> Div {
    let line = div().w(px(1.)).h(px(length.min(24.))).bg(if floating { ACCENT_18 } else { ACCENT_14 });
    div().w(px(9.)).h(px(length)).flex_none().flex().items_center().justify_center().child(line)
}

/// Sep, lying in the rail: 38 x 13 with a 24 px line.
fn sep_rail() -> Div {
    div().w(px(RAIL_CHIP.0)).h(px(13.)).flex_none().flex().items_center().justify_center().child(div().w(px(24.)).h(px(1.)).bg(ACCENT_14))
}

/// Pill: the floating layout's rounded, shadowed box. It swallows the pointer, so nothing
/// under it draws or zooms.
fn pill(r: Rect) -> Div {
    let edge = div().absolute().inset_0().rounded(px(20.)).border_1().border_color(ACCENT_14);
    place(r).occlude().rounded(px(20.)).bg(alpha(SURFACE, 0.88)).shadow(drop_shadow(SHADOW, 16., 40.)).child(edge)
}

/// A compact UButton's width: its padding, the icon and the label.
fn button_width(window: &Window, label: &str, icon: bool, variant: Variant) -> f32 {
    let (weight, glyph) = if variant == Variant::Outline { (MEDIUM, 15.) } else { (SEMI, 16.) };
    28. + if icon { glyph + 7. } else { 0. } + text_width(window, label, FONT_S + 1., weight, None)
}

/// The redaction kinds' singular names.
fn kind_name(kind: &str) -> &str {
    match kind {
        "ip" => "IP address",
        "email" => "E-mail",
        "number" => "Long number",
        "secret" => "Password or key",
        "card" => "Card number",
        "iban" => "IBAN",
        "mac" => "MAC address",
        other => other,
    }
}

/// shapeName: a row of the shape list.
pub fn shape_name(a: &Listed) -> String {
    if a.tool == Some(Tool::Step) {
        return format!("Step {}", a.number);
    }
    if !a.redact_kind.is_empty() {
        return format!("Redaction · {}", kind_name(&a.redact_kind));
    }
    let name = a.tool.map_or("Image", |t| t.spec().label);
    let text = a.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { name.to_owned() } else { format!("{name} · {text}") }
}

/// UWindowResizer: 7 px edges and 14 px corners over the frameless window.
fn resize_zone(edge: ResizeEdge) -> Div {
    const B: f32 = 7.;
    const C: f32 = 14.;
    let d = div().absolute().occlude().on_mouse_down(MouseButton::Left, move |_, window, _| window.start_window_resize(edge));
    match edge {
        ResizeEdge::Left => d.left_0().top(px(C)).bottom(px(C)).w(px(B)),
        ResizeEdge::Right => d.right_0().top(px(C)).bottom(px(C)).w(px(B)),
        ResizeEdge::Top => d.top_0().left(px(C)).right(px(C)).h(px(B)),
        ResizeEdge::Bottom => d.bottom_0().left(px(C)).right(px(C)).h(px(B)),
        ResizeEdge::TopLeft => d.top_0().left_0().size(px(C)),
        ResizeEdge::TopRight => d.top_0().right_0().size(px(C)),
        ResizeEdge::BottomLeft => d.bottom_0().left_0().size(px(C)),
        ResizeEdge::BottomRight => d.bottom_0().right_0().size(px(C)),
    }
    .cursor(match edge {
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    })
}

const EDGES: [ResizeEdge; 8] = [
    ResizeEdge::Left,
    ResizeEdge::Right,
    ResizeEdge::Top,
    ResizeEdge::Bottom,
    ResizeEdge::TopLeft,
    ResizeEdge::TopRight,
    ResizeEdge::BottomLeft,
    ResizeEdge::BottomRight,
];

impl Editor {
    /// Wires a control to a command. It takes the press, so the bar under it does not
    /// start moving the window.
    fn on<E: StatefulInteractiveElement>(&self, e: E, command: Command, cx: &mut Context<Self>) -> E {
        e.occlude().on_click(cx.listener(move |this, _, window, cx| this.command(command, window, cx)))
    }

    /// A ToolChip of `size` wired to `command`; the label is its hover tip.
    #[allow(clippy::too_many_arguments)]
    fn chip(&self, icon: &'static str, glyph: f32, label: impl Into<SharedString>, active: bool, enabled: bool, size: (f32, f32), radius: f32, command: Command, cx: &mut Context<Self>) -> AnyElement {
        let chip = tool_chip(icon, glyph, label, active, enabled).w(px(size.0)).h(px(size.1)).rounded(px(radius));
        if enabled { self.on(chip, command, cx).into_any_element() } else { chip.into_any_element() }
    }

    /// A compact UButton of the options: 34 high in a panel, 44 in the pill.
    fn option_button(&self, id: &'static str, label: &'static str, icon: &'static str, variant: Variant, enabled: bool, command: Command, cx: &mut Context<Self>) -> AnyElement {
        let (h, r) = if self.layout.floating() { (44., 14.) } else { (34., 8.) };
        let b = button(id, label, icon, variant, true).h(px(h)).rounded(px(r));
        if enabled { self.on(b, command, cx).into_any_element() } else { disabled(b, 0.4).into_any_element() }
    }

    fn draw_act(&self, cx: &mut Context<Self>) -> Act {
        let this = cx.entity();
        Rc::new(move |a, _: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.act(a, cx)))
    }

    /// The tool's options strip (ToolPropsBar) with its size. This is the one place it is
    /// asked for: the bar, pill and inspector variants plug in here.
    fn props_bar(&self, cx: &mut Context<Self>) -> Option<(AnyElement, (f32, f32))> {
        unisic_tools::props(&self.drawing, &self.draw_act(cx))
    }

    /// DragArea: a bar of the frameless window moves it after 6 px, and a double click
    /// maximizes. Either way the bar eats the pointer and the wheel.
    fn drag(&self, d: Div, frameless: bool, cx: &mut Context<Self>) -> Div {
        let d = d.occlude();
        if !frameless {
            return d;
        }
        d.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e: &MouseDownEvent, window, _| {
                if e.click_count == 2 {
                    this.press = None;
                    window.zoom_window();
                } else {
                    this.press = Some(e.position);
                }
            }),
        )
        .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.press = None))
        .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, _| {
            if let Some(p) = this.press
                && ((e.position.x - p.x).abs() > px(6.) || (e.position.y - p.y).abs() > px(6.))
            {
                this.press = None;
                window.start_window_move();
            }
        }))
    }

    /// focusInfo: what the inspector's header and the options pill name.
    fn focus_info(&self) -> (String, &'static str, &'static str) {
        let (selected, tool) = (self.drawing.selection().len(), self.drawing.tools.active);
        if self.ocr_mode {
            ("Select text".into(), if self.ocr_busy { "Recognizing…" } else { "Text recognition" }, "line-text-scan")
        } else if selected > 1 {
            (format!("{selected} shape(s) selected"), "Selected shapes", "line-square")
        } else if selected == 1 {
            let t = self.drawing.selected_tool(&self.marks);
            (t.map_or("Image", |t| t.spec().label).into(), "Selected shape", t.map_or("line-image", |t| t.spec().icon))
        } else if tool != Tool::Select {
            (tool.spec().label.into(), "Active tool", tool.spec().icon)
        } else {
            ("No tool".into(), if self.layout == Layout::Bottom { "Pick a tool below the image" } else { "Pick a tool on the left" }, "line-image")
        }
    }

    /// The floating title's second line, and whether the unsaved dot leads it.
    fn sub_line(&self) -> (SharedString, bool) {
        if !self.status.is_empty() {
            (self.status.clone(), false)
        } else if self.edited() {
            ("Unsaved changes".into(), true)
        } else {
            let (w, h) = ops::size(&self.marks);
            (format!("{w} × {h} px").into(), false)
        }
    }

    fn save_label(&self) -> &'static str {
        if self.overwrites() { "Overwrite" } else { "Save" }
    }

    fn upload_label(&self) -> &'static str {
        if self.uploading { "Uploading…" } else { "Upload" }
    }

    /// The tool chips in their order, for the rail (`pill` false) or a pill.
    fn tool_chips(&self, pill: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (size, radius, glyph) = if pill { ((CHIP, CHIP), 14., 20.) } else { ((RAIL_CHIP.0, self.frame.chip_h), 8., 18.) };
        let (active, enabled) = (self.drawing.tools.active, !self.ocr_mode);
        let entries = self.sequence().into_iter().map(|e| match e {
            Entry::Sep if pill => sep(CHIP, self.layout.floating()).into_any_element(),
            Entry::Sep => sep_rail().into_any_element(),
            Entry::Tool(t) => self.chip(t.spec().icon, glyph, t.spec().label_with_shortcut(), active == t, enabled, size, radius, Command::Tool(t), cx),
            Entry::Group(group, members) => {
                let pick = self.group_pick(group, &members).spec();
                // A group with a glyph of its own has no letter; the others borrow their member's.
                let label = match (group.icon, pick.key) {
                    (None, Some(k)) => format!("{} ({})", group.label, k.to_ascii_uppercase()),
                    _ => group.label.to_owned(),
                };
                let at = EDITOR_GROUPS.iter().position(|g| g.id == group.id).unwrap_or_default();
                self.chip(group.icon.unwrap_or(pick.icon), glyph, label, members.contains(&active), enabled, size, radius, Command::Group(at), cx)
            }
        });
        entries.collect()
    }

    /// selActions: Duplicate, Arrange and Delete for the selected marks.
    fn sel_actions(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let floating = self.layout.floating();
        let (s, r) = if floating { (44., 14.) } else { (34., 8.) };
        let arrange = icon_button("editorArrangeShapes", "object-order-front", 16., false).size(px(s)).rounded(px(r)).aria_label("Arrange");
        let label = delete_label(self.drawing.selection().len());
        // The kit's chip has no icon colour, and this one is the danger red.
        let delete = div()
            .id("editorDeleteShape")
            .role(Role::Button)
            .aria_label(label)
            .size(px(s))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(r))
            .cursor_pointer()
            .hover(|d| d.bg(ACCENT_18))
            .child(icon("line-trash", 18.).text_color(rgb(DANGER)));
        div()
            .id("editorSelActions")
            .flex()
            .items_center()
            .gap(px(2.))
            .child(self.chip("line-copy", 18., "Duplicate (Ctrl+D)", false, true, (s, s), r, Command::Duplicate, cx))
            .child(div().relative().child(self.on(arrange, Command::Menu(MenuKind::Arrange), cx)).children(self.menu_view(MenuKind::Arrange, floating, cx)))
            .child(self.on(delete, Command::Delete, cx))
    }

    /// ctxPanel's flow, item by item, with what it measures on one line; None while there
    /// is nothing to show.
    fn options(&self, window: &Window, cx: &mut Context<Self>) -> Option<(Vec<AnyElement>, f32)> {
        use SessionCommand::*;
        let floating = self.layout.floating();
        let (ocr, selected, tool) = (self.ocr_mode, !self.drawing.selection().is_empty(), self.drawing.tools.active);
        let group = self.active_group().filter(|_| floating && !ocr);
        let bar = if ocr { None } else { self.props_bar(cx) };
        let offers_redact = !ocr && !selected && matches!(tool, Tool::Blur | Tool::Pixelate);
        let crop = !ocr && tool == Tool::Crop && self.crop.is_some() && !self.crop_drag;
        if !(ocr || bar.is_some() || offers_redact || crop || (floating && (group.is_some() || selected))) {
            return None;
        }
        let (mut items, mut width) = (Vec::new(), 0.);
        let mut push = |e: AnyElement, w: f32| {
            width += w + if items.is_empty() { 0. } else { 6. };
            items.push(e);
        };
        if floating {
            let name = self.focus_info().0;
            let w = text_width(window, &name, FONT_S + 1., BOLD, None).ceil() + 14.;
            push(txt(FONT_S + 1.).h(px(CHIP)).pl(px(10.)).pr(px(4.)).flex().flex_none().items_center().whitespace_nowrap().font_weight(BOLD).child(name).into_any_element(), w);
        }
        if let Some((_, members)) = &group {
            let chips = members.iter().map(|&t| self.chip(t.spec().icon, 20., t.spec().label_with_shortcut(), tool == t, true, (CHIP, CHIP), 14., Command::Pick(t), cx));
            let n = members.len() as f32;
            push(div().id("editorGroupMembers").flex().flex_none().gap(px(2.)).children(chips.collect::<Vec<_>>()).into_any_element(), n * CHIP + (n - 1.) * 2.);
            if bar.is_some() {
                push(sep(CHIP, true).into_any_element(), 9.);
            }
        }
        if let Some((strip, (w, _))) = bar {
            push(div().id("editorPropsBar").flex_none().child(strip).into_any_element(), w);
        }
        let mut press = |id, label: &'static str, icon: &'static str, variant, enabled, what| {
            push(self.option_button(id, label, icon, variant, enabled, what, cx), button_width(window, label, !icon.is_empty(), variant));
        };
        if offers_redact {
            press("editorToolRedact", "Auto-redact", "line-redact", Variant::Filled, !self.ocr_busy, Command::Session(AutoRedact));
        }
        if crop {
            press("editorApplyCrop", "Apply crop", "line-crop", Variant::Filled, true, Command::ApplyCrop);
        }
        if ocr {
            let has = self.ocr_selection;
            press("ocr-copy", if self.ocr_busy { "Recognizing…" } else { "Copy selection" }, "edit-copy", Variant::Filled, has, Command::Session(CopyOcrSelection));
            press("ocr-highlight", "Highlight selection", "draw-highlight", Variant::Filled, has, Command::Session(HighlightOcrSelection));
            press("ocr-redact", "Redact selection", "edit-delete", Variant::Filled, has, Command::Session(RedactOcrSelection));
            press("ocr-all", "Select all", "", Variant::Tonal, !self.ocr_busy, Command::Session(OcrSelectAll));
            press("ocr-done", "Done", "close", Variant::Ghost, true, Command::Session(ClearOcrMode));
        }
        if floating && selected && !ocr {
            push(sep(CHIP, true).into_any_element(), 9.);
            push(self.sel_actions(cx).into_any_element(), 3. * CHIP + 4.);
        }
        Some((items, width))
    }

    /// rightCluster: undo and redo, the export actions, and the frameless window's buttons.
    fn cluster(&self, frameless: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let floating = self.layout.floating();
        let (size, radius, glyph, gap, bar) = if floating { ((CHIP, CHIP), 14., 19., 4., 24.) } else { ((32., 30.), 7., 16., 6., 20.) };
        let (h, save) = (size.1, self.save_label());
        let copy = if floating {
            self.chip("line-copy", glyph, "Copy (Ctrl+C)", false, true, size, radius, Command::Copy, cx)
        } else {
            self.on(button("editorCopy", "Copy", "line-copy", Variant::Outline, true).h(px(h)).rounded(px(radius)), Command::Copy, cx).into_any_element()
        };
        let save = if floating {
            self.chip("line-save", glyph, format!("{save} (Ctrl+S)"), false, true, size, radius, Command::Save, cx)
        } else {
            // USplitMenuButton: the action, and the dropdown with the other formats.
            let main = button("editorSave", save, "line-save", Variant::Outline, true).h(px(h)).rounded(px(radius));
            let more = icon_button("editorSaveMenu", "line-chevron-down", 14., false).w(px(24.)).h(px(h)).rounded(px(radius)).aria_label("More save options");
            div()
                .relative()
                .flex()
                .items_center()
                .child(self.on(main, Command::Save, cx))
                .child(self.on(more, Command::Menu(MenuKind::Save), cx))
                .children(self.menu_view(MenuKind::Save, false, cx))
                .into_any_element()
        };
        let upload = button("editorUpload", self.upload_label(), if floating { "line-upload" } else { "line-send" }, Variant::Filled, true).h(px(h)).rounded(px(radius));
        let upload = if self.uploading { disabled(upload, 0.4).into_any_element() } else { self.on(upload, Command::Session(SessionCommand::Upload), cx).into_any_element() };
        let more = icon_button("editorMore", "view-more", 16., false).w(px(size.0)).h(px(h)).rounded(px(radius)).aria_label("More");
        let more = div().relative().child(self.on(more, Command::Menu(MenuKind::More), cx)).children(self.menu_view(MenuKind::More, false, cx));
        let actions = div().id("editorActionRow").role(Role::Group).aria_label("Editor actions").flex().items_center().gap(px(gap)).child(copy).child(save).child(upload).child(more);
        let window_button = |name: &'static str, glyph: f32, label: &'static str, command, cx: &mut Context<Self>| {
            let b = icon_button(name, name, glyph, false).aria_label(label);
            self.on(if floating { b.size(px(36.)) } else { b.w(px(34.)).h(px(30.)) }, command, cx)
        };
        div()
            .id("editorActions")
            .flex()
            .items_center()
            .gap(px(gap))
            .child(self.chip("line-undo", glyph, "Undo (Ctrl+Z)", false, self.marks.can_undo(), size, radius, Command::Undo, cx))
            .child(self.chip("line-redo", glyph, "Redo (Ctrl+Shift+Z)", false, self.marks.can_redo(), size, radius, Command::Redo, cx))
            .child(sep(bar, floating))
            // In the text selection mode the export actions are there but dead.
            .child(if self.ocr_mode { disabled(actions, 0.4) } else { actions })
            .when(frameless, |d| {
                d.child(sep(bar, floating)).child(
                    div()
                        .flex()
                        .gap(px(2.))
                        .child(window_button("minus", 14., "Minimize", Command::Minimize, cx))
                        .child(window_button("window", 13., "Maximize", Command::Maximize, cx))
                        .child(window_button("close", 14., "Close", Command::Close, cx)),
                )
            })
    }

    /// What `cluster` measures.
    fn cluster_width(&self, frameless: bool, window: &Window) -> f32 {
        let floating = self.layout.floating();
        let (chip, gap, button) = if floating { (CHIP, 4., 36.) } else { (32., 6., 34.) };
        let upload = button_width(window, self.upload_label(), true, Variant::Filled);
        let (copy, save) = if floating {
            (chip, chip)
        } else {
            (button_width(window, "Copy", true, Variant::Outline), button_width(window, self.save_label(), true, Variant::Outline) + 24.)
        };
        let buttons = if frameless { gap + 9. + gap + 3. * button + 4. } else { 0. };
        2. * chip + 9. + copy + save + upload + chip + 6. * gap + buttons
    }

    /// zoomRow: out, the percentage, in; a panel adds Fit and 1:1.
    fn zoom_row(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let floating = self.layout.floating();
        let (zoom, can_out, can_in, fitted, actual) = self.zoom_state();
        let (w, h, r) = if floating { (40., 44., 14.) } else { (30., 28., 6.) };
        let step = |id: &'static str, glyph: &'static str, label: &'static str, enabled: bool, command, cx: &mut Context<Self>| {
            if enabled {
                self.on(icon_button(id, glyph, 14., false).w(px(w)).h(px(h)).aria_label(label), command, cx).into_any_element()
            } else {
                icon_button_inert(id, glyph, 14.).w(px(w)).h(px(h)).aria_label(label).into_any_element()
            }
        };
        let percent = format!("{}%", (zoom * 100.).round());
        let pct = div()
            .id("editorZoomPct")
            .role(Role::Button)
            .aria_label(format!("Zoom {percent}"))
            .w(px(self.percent_width(cx)))
            .h(px(h))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(r))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(SURFACE_TOP)))
            .map(|d| if floating { d.text_size(px(FONT_S + 1.)).font_weight(FontWeight::EXTRA_BOLD) } else { d.font_family(FONT_MONO).text_size(px(FONT_S)) })
            .child(percent);
        // TextChip.
        let text_chip = |id: &'static str, label: &'static str, active: bool, command, cx: &mut Context<Self>| {
            let chip = div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .h(px(26.))
                .px(px(10.))
                .flex()
                .flex_none()
                .items_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(FONT_S))
                .font_weight(MEDIUM)
                .text_color(if active { rgb(TEXT_PRIMARY) } else { TEXT_SECONDARY })
                .map(|d| if active { d.bg(rgb(SECONDARY)) } else { d.hover(|d| d.bg(rgb(SURFACE_TOP))) })
                .child(label);
            self.on(chip, command, cx)
        };
        div()
            .id("editorZoom")
            .role(Role::Group)
            .aria_label("Zoom")
            .flex()
            .items_center()
            .gap(px(2.))
            .child(step("editorZoomOut", "minus", "Zoom out (Ctrl+-)", can_out, Command::ZoomOut, cx))
            .child(self.on(pct, Command::ToggleZoom, cx))
            .child(step("editorZoomIn", "plus", "Zoom in (Ctrl++)", can_in, Command::ZoomIn, cx))
            .when(!floating, |d| {
                d.child(sep(18., false)).child(text_chip("editorZoomFit", "Fit", fitted, Command::Fit, cx)).child(text_chip("editorZoom100", "1:1", actual, Command::Actual, cx))
            })
    }

    /// The percentage's box: wide enough for "400%", so the row does not jump while zooming.
    // shortcut: "400%" is taken as 4 glyphs of the size's usual 0.62 em, with no window to
    // measure in here; both forms then sit on their minimum, as they do in the original.
    fn percent_width(&self, _cx: &Context<Self>) -> f32 {
        let (least, size) = if self.layout.floating() { (58., FONT_S + 1.) } else { (44., FONT_S) };
        f32::max(least, (4. * 0.62 * size + 12.).ceil())
    }

    fn zoom_width(&self, cx: &Context<Self>) -> f32 {
        40. + 2. + self.percent_width(cx) + 2. + 40.
    }

    /// WholeButton: an action on the whole picture, as a panel row or in the floating pill.
    fn whole_button(&self, id: &'static str, text: &'static str, glyph: &'static str, enabled: bool, compact: bool, what: SessionCommand, cx: &mut Context<Self>) -> AnyElement {
        let command = Command::Session(what);
        if compact {
            return self.chip(glyph, 18., text, false, enabled, (CHIP, CHIP), 14., command, cx);
        }
        let pill = self.layout.floating();
        let b = div().id(id).role(Role::Button).aria_label(text).flex().flex_none().items_center().whitespace_nowrap().text_size(px(FONT_S + 1.));
        let b = if pill {
            b.h(px(CHIP)).pl(px(12.)).pr(px(14.)).gap(px(8.)).rounded(px(14.)).font_weight(BOLD).hover(|d| d.bg(ACCENT_18)).child(icon(glyph, 18.).text_color(rgb(ACCENT)))
        } else {
            let edge = div().absolute().inset_0().rounded(px(8.)).border_1().border_color(ACCENT_12);
            b.relative().w_full().h(px(36.)).px(px(12.)).gap(px(10.)).rounded(px(8.)).font_weight(MEDIUM).bg(rgb(PRIMARY)).hover(|d| d.bg(rgb(SURFACE_TOP))).child(edge).child(icon(glyph, 16.).text_color(rgb(ACCENT)))
        };
        let b = b.child(text);
        if enabled { self.on(b.cursor_pointer(), command, cx).into_any_element() } else { b.opacity(0.4).into_any_element() }
    }

    /// The two whole-picture actions. Remove background has no back end in this port and is
    /// left out, as the original leaves it out without a remover.
    fn whole_buttons(&self, compact: bool, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let redact = if self.layout.floating() { "editorWholeRedact" } else { "editorPanelRedact" };
        [
            self.whole_button("editorWholeCopy", "Copy text", "line-text-scan", true, compact, SessionCommand::OcrCopyText, cx),
            self.whole_button(redact, "Auto-redact", "line-redact", !self.ocr_busy, compact, SessionCommand::AutoRedact, cx),
        ]
    }

    /// wholePill's row with its labels, and icon only.
    fn whole_widths(&self, window: &Window) -> (f32, f32) {
        let text = |t| text_width(window, t, FONT_S + 1., BOLD, None).ceil() + 52.;
        (text("Copy text") + 2. + text("Auto-redact"), 2. * CHIP + 2.)
    }

    /// The panels' header: the app, the file, and the cluster on the right.
    fn header(&self, frameless: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let w = self.frame.size.0;
        let width = |t: &str, size, weight| text_width(window, t, size, weight, None);
        let edited = self.edited();
        let fixed = 16. + 20. + 10. + width("Editor", FONT_S + 1., SEMI) + 10. + width("/", FONT_S + 1., FontWeight::NORMAL) + 10.;
        let mark = if edited { 10. + 6. + 10. + width("Edited", FONT_S, FontWeight::NORMAL) } else { 0. };
        let room = (w - 6. - self.cluster_width(frameless, window) - 12. - fixed - mark).max(0.);
        let name = elide_middle(window, &self.file_name(), room, FONT_S, FontWeight::NORMAL, Some(FONT_MONO));
        let title = div()
            .absolute()
            .left(px(16.))
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .whitespace_nowrap()
            .child(img("unisic.svg").size(px(20.)).flex_none())
            .child(txt(FONT_S + 1.).font_weight(SEMI).child("Editor"))
            .child(txt(FONT_S + 1.).text_color(alpha(ACCENT, 0.35)).child("/"))
            .child(txt(FONT_S).font_family(FONT_MONO).child(name))
            .when(edited, |d| d.child(div().size(px(6.)).rounded_full().bg(rgb(ACCENT))).child(txt(FONT_S).text_color(TEXT_SECONDARY).child("Edited")));
        let cluster = div().absolute().right(px(6.)).top_0().bottom_0().flex().items_center().child(self.cluster(frameless, cx));
        self.drag(place(Rect { x: 0., y: 0., w, h: HEADER_H }), frameless, cx).bg(rgb(PRIMARY)).child(hairline(ACCENT_10, bottom)).child(title).child(cluster)
    }

    /// The options bar of the top layout.
    // shortcut: one row, clipped at the window's edge; the original lets a long row wrap
    // down over the picture (editorOptionsRows).
    fn options_bar(&self, options: Option<Vec<AnyElement>>, frameless: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let bar = self.drag(place(Rect { x: 0., y: HEADER_H, w: self.frame.size.0, h: super::layout::OPTIONS_H }), frameless, cx).bg(rgb(SURFACE)).overflow_hidden();
        let row = div().absolute().left(px(12.)).right(px(12.)).top_0().bottom_0().flex().items_center().gap(px(6.));
        let row = match options {
            Some(items) => row.children(items),
            None => row.child(txt(FONT_S).pl(px(4.)).text_color(TEXT_TERTIARY).child("Pick a tool to see its options here.")),
        };
        bar.child(row).child(hairline(ACCENT_10, bottom)).id("editorOptionsBar").role(Role::Group).aria_label("Tool options")
    }

    fn rail(&self, r: Rect, cx: &mut Context<Self>) -> Stateful<Div> {
        let flow = div().absolute().left(px(9.)).top(px(8.)).bottom(px(8.)).flex().flex_col().flex_wrap().content_start().gap(px(2.));
        place(r).occlude().bg(rgb(BACKGROUND)).child(hairline(EDGE, right)).child(flow.children(self.tool_chips(false, cx))).id("editorToolRail").role(Role::Toolbar).aria_label("Annotation tools")
    }

    fn tool_pill(&self, r: Rect, frameless: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let flow = div().absolute().inset(px(PILL_PAD)).flex().flex_wrap().content_start().gap(px(2.));
        self.drag(pill(r), frameless, cx).child(flow.children(self.tool_chips(true, cx))).id("editorToolRail").role(Role::Toolbar).aria_label("Annotation tools")
    }

    fn status_bar(&self, r: Rect, frameless: bool, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let zoom = 30. + 2. + self.percent_width(cx) + 2. + 30. + 2. + 9. + 2. + text_width(window, "Fit", FONT_S, MEDIUM, None) + 20. + 2. + text_width(window, "1:1", FONT_S, MEDIUM, None) + 20.;
        let text = elide_middle(window, &self.status_line(), (r.w - 16. - zoom - 24.).max(0.), FONT_S - 1., FontWeight::NORMAL, Some(FONT_MONO));
        let label = txt(FONT_S - 1.).absolute().left(px(16.)).top_0().bottom_0().flex().items_center().whitespace_nowrap().font_family(FONT_MONO).text_color(TEXT_SECONDARY).child(text);
        let row = div().absolute().right(px(12.)).top_0().bottom_0().flex().items_center().child(self.zoom_row(cx));
        self.drag(place(r), frameless, cx).bg(rgb(BACKGROUND)).child(hairline(EDGE, top)).child(label).child(row).id("editorStatusBar")
    }

    /// The column on the right: what is in focus, its options, the whole-picture actions
    /// and the marks.
    fn inspector(&self, r: Rect, options: Option<Vec<AnyElement>>, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, sub, glyph) = self.focus_info();
        let heading = |t: &'static str| txt(11.).font_weight(SEMI).text_color(TEXT_SECONDARY).child(t.to_uppercase());
        let selected = !self.drawing.selection().is_empty() && !self.ocr_mode;
        let head = div()
            .relative()
            .h(px(70.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(20.))
            .pr(px(16.))
            .child(div().size(px(36.)).flex_none().flex().items_center().justify_center().rounded(px(9.)).bg(rgb(SECONDARY)).child(icon(glyph, 18.).text_color(rgb(ACCENT))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(txt(FONT_M).font_weight(SEMI).truncate().child(name))
                    .child(txt(FONT_S).text_color(TEXT_SECONDARY).truncate().child(sub)),
            )
            .when(selected, |d| d.child(self.sel_actions(cx)))
            .child(hairline(ACCENT_10, bottom));
        // In the top layout the options are in their bar.
        let body = (self.layout != Layout::Top).then(|| {
            let body = div().id("editorInspectorBody").relative().flex_none().px(px(20.)).py(px(16.)).flex().flex_wrap().items_center().gap(px(6.)).overflow_hidden();
            match options {
                Some(items) => body.role(Role::Group).aria_label("Tool options").children(items),
                None => body.child(txt(FONT_S).text_color(TEXT_TERTIARY).child("Pick a tool to see its options here.")),
            }
            .child(hairline(ACCENT_10, bottom))
        });
        let whole = div()
            .id("editorWholeImage")
            .role(Role::Group)
            .aria_label("On the whole image")
            .flex_none()
            .px(px(20.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(heading("On the whole image"))
            .children(self.whole_buttons(false, cx));
        let list = self.drawing.list(&self.marks);
        let shapes = (!list.is_empty()).then(|| {
            let rows = list.iter().rev().enumerate().map(|(row, a)| {
                let name = shape_name(a);
                let glyph = a.tool.map_or("line-image", |t| t.spec().icon);
                let [cr, cg, cb, ca] = a.color;
                let trash = icon_button(("shape-trash", row), "line-trash", 14., false).size(px(26.)).rounded(px(6.)).aria_label(format!("Delete {name}"));
                div()
                    .id(("shape-row", row))
                    .role(Role::ListItem)
                    .aria_label(name.clone())
                    .h(px(34.))
                    .flex_none()
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .map(|d| if a.selected { d.bg(rgb(SECONDARY)) } else { d.hover(|d| d.bg(rgb(SURFACE_TOP))) })
                    .child(icon(glyph, 16.))
                    .child(txt(FONT_S + 1.).flex_1().min_w_0().truncate().when(a.selected, |d| d.font_weight(SEMI)).child(name))
                    .when(ca > 0, |d| d.child(div().size(px(10.)).flex_none().rounded(px(3.)).bg(gpui::rgba(u32::from_be_bytes([cr, cg, cb, ca])))))
                    .child(self.on(trash, Command::DeleteRow(row), cx))
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        let m = e.modifiers();
                        this.command(Command::Row(row, m.control || m.shift), window, cx)
                    }))
            });
            let rows: Vec<_> = rows.collect();
            let count = txt(11.).font_family(FONT_MONO).text_color(TEXT_TERTIARY).child(list.len().to_string());
            div()
                .flex_none()
                .px(px(20.))
                .py(px(14.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().flex().items_center().justify_between().child(heading("Shapes")).child(count))
                .child(div().id("editorShapeList").role(Role::List).aria_label("Shapes").mx(px(-8.)).flex().flex_col().gap(px(1.)).children(rows))
        });
        place(r)
            .occlude()
            .bg(rgb(SURFACE))
            .id("editorInspector")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(head)
            .children(body)
            .child(whole.child(hairline(ACCENT_10, top)).relative())
            .children(shapes.map(|s| s.relative().child(hairline(ACCENT_10, top))))
            .child(hairline(ACCENT_10, left))
    }

    /// The floating layout's pills over the picture.
    fn pills(&self, options: Option<Vec<AnyElement>>, frameless: bool, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let f = self.frame.clone();
        let (sub, dot) = self.sub_line();
        let room = (f.title.w - PILL_PAD - CHIP - 12. - 18.).max(0.);
        let name = elide_middle(window, &self.file_name(), room, 16., BOLD, None);
        let sub = elide_middle(window, &sub, room - if dot { 12. } else { 0. }, FONT_S, SEMI, None);
        let title = self
            .drag(pill(f.title), frameless, cx)
            .child(div().absolute().left(px(PILL_PAD)).top(px(PILL_PAD)).child(self.chip("line-back", 20., "Back to Unisic", false, true, (CHIP, CHIP), 14., Command::Back, cx)))
            .child(
                div()
                    .absolute()
                    .left(px(PILL_PAD + CHIP + 12.))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .whitespace_nowrap()
                    .child(txt(16.).font_weight(BOLD).child(name))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when(dot, |d| d.child(div().size(px(6.)).flex_none().rounded_full().bg(rgb(ACCENT))))
                            .child(txt(FONT_S).font_weight(SEMI).text_color(TEXT_SECONDARY).child(sub)),
                    ),
            )
            .id("editorTitle");
        let actions = self.drag(pill(f.actions), frameless, cx).child(div().absolute().inset(px(PILL_PAD)).flex().items_center().child(self.cluster(frameless, cx))).id("editorActionsPill");
        let whole = div().absolute().inset(px(PILL_PAD)).flex().items_center().gap(px(2.)).children(self.whole_buttons(!f.whole_labelled, cx));
        let whole = self.drag(pill(f.whole), frameless, cx).child(whole).id("editorWholeImage").role(Role::Group).aria_label("On the whole image");
        let status = self.drag(pill(f.status), frameless, cx).child(div().absolute().inset(px(PILL_PAD)).flex().items_center().child(self.zoom_row(cx))).id("editorStatusBar");
        let mut all = vec![title.into_any_element(), actions.into_any_element()];
        all.extend(f.tools.map(|r| self.tool_pill(r, frameless, cx).into_any_element()));
        all.push(whole.into_any_element());
        if let (Some((r, wrapped)), Some(items)) = (f.options, options) {
            // On one line nothing may drop under the pill when a width is a pixel off.
            let flow = div().absolute().inset(px(PILL_PAD)).flex().when(wrapped, |d| d.flex_wrap()).items_center().justify_center().content_center().gap(px(6.)).children(items);
            all.push(self.drag(pill(r), frameless, cx).child(flow).id("editorToolOptions").role(Role::Group).aria_label("Tool options").into_any_element());
        }
        all.push(status.into_any_element());
        all
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(self.title());
        // The compositor may refuse client decorations; then it draws the title bar and
        // the buttons, like the original with useSystemDecoration on.
        let frameless = matches!(window.window_decorations(), Decorations::Client { .. });
        let resizable = frameless && !window.is_maximized() && !window.is_fullscreen();
        let (layout, floating) = (self.layout, self.layout.floating());
        let view = window.viewport_size();
        let (options, one_line) = self.options(window, cx).map_or((None, None), |(items, w)| (Some(items), Some(w)));
        let seps = self.sequence().iter().map(|e| *e == Entry::Sep).collect();
        let parts = if floating {
            let (title, dot) = self.sub_line();
            let sub = text_width(window, &title, FONT_S, SEMI, None) + if dot { 12. } else { 0. };
            Parts {
                seps,
                title: text_width(window, &self.file_name(), 16., BOLD, None).max(sub),
                cluster: self.cluster_width(frameless, window),
                whole: self.whole_widths(window),
                zoom: self.zoom_width(cx),
                options: one_line,
            }
        } else {
            Parts { seps, ..Parts::default() }
        };
        self.dpr = window.scale_factor();
        self.frame = Frame::new(layout, (f32::from(view.width), f32::from(view.height)), &parts);
        let f = self.frame.clone();
        let popup = props::color_popup(&self.drawing, &self.draw_act(cx));
        let stage = self.stage_view(window, cx);

        let mut bars: Vec<AnyElement> = Vec::new();
        if floating {
            bars = self.pills(options, frameless, window, cx);
        } else {
            let mut options = options;
            bars.extend(f.rail.map(|r| self.rail(r, cx).into_any_element()));
            bars.extend(f.tools.map(|r| self.tool_pill(r, frameless, cx).into_any_element()));
            bars.push(self.status_bar(f.status, frameless, window, cx).into_any_element());
            if layout == Layout::Top {
                bars.push(self.options_bar(options.take(), frameless, cx).into_any_element());
            }
            bars.extend(f.inspector.map(|r| self.inspector(r, options, cx).into_any_element()));
            bars.push(self.header(frameless, window, cx).into_any_element());
        }
        // The colour popup hangs under the top bars on the right, clear of the inspector.
        let popup = popup.map(|p| {
            let (x, y) = (f.inspector.map_or(f.size.0, |i| i.x) - props::POPUP.0 - SPACING_M, if floating { f.pad.1 } else { f.stage.y + SPACING_M });
            div().absolute().left(px(x)).top(px(y)).occlude().cursor(CursorStyle::Arrow).child(p)
        });

        div()
            .id("editorShortcutScope")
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
            .overflow_hidden()
            .bg(rgb(if floating { BACKGROUND_DEEP } else { PRIMARY }))
            .font_family(FONT_FAMILY)
            .text_size(px(FONT_M))
            .line_height(relative(LINE_HEIGHT))
            .text_color(rgb(TEXT_PRIMARY))
            .child(stage)
            .children(bars)
            .children(popup)
            .children(self.menu_view(MenuKind::Shape, false, cx))
            .children(self.dialog.clone().map(|d| self.dialog_view(&d, window, cx)))
            // WindowOutline and UWindowResizer, for the window that draws its own frame.
            .when(resizable, |d| d.child(div().absolute().inset_0().border_1().border_color(alpha(ACCENT, 0.30))).children(EDGES.map(resize_zone)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(tool: Option<Tool>, text: &str, number: u32, kind: &str) -> Listed {
        Listed { tool, color: [0; 4], text: text.into(), number, redact_kind: kind.into(), selected: false }
    }

    #[test]
    fn shape_rows_are_named_after_what_they_are() {
        assert_eq!(shape_name(&listed(Some(Tool::Step), "", 3, "")), "Step 3");
        assert_eq!(shape_name(&listed(Some(Tool::Blur), "a@b.c", 0, "email")), "Redaction · E-mail");
        assert_eq!(shape_name(&listed(Some(Tool::Text), " two\n  lines ", 0, "")), "Text · two lines");
        assert_eq!(shape_name(&listed(Some(Tool::Rect), "", 0, "")), "Rectangle");
        assert_eq!(shape_name(&listed(None, "", 0, "")), "Image");
    }
}
