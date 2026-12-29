// UTextField and HeaderSearch: a single-line editor whose state is an entity, after
// gpui's examples/input.rs. The editing rules work on byte offsets kept on char
// boundaries and are plain functions, tested without a window.
use crate::{
    anim::{Tween, clear, mix},
    kit::{icon, kbd},
    theme::*,
};
use gpui::{
    Action, App, BorderStyle, Role, Bounds, ClipboardItem, ClipboardKind, ContentMask, Context, CursorStyle, DispatchPhase, Div, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement, Interactivity, IntoElement, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, RenderOnce, ShapedLine, SharedString, Stateful, StatefulInteractiveElement, Style,
    StyleRefinement, Styled, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point,
    prelude::*, px, quad, relative, size,
};
use gpui::accesskit::{Node, TextPosition, TextSelection};
use std::{ops::Range, rc::Rc, time::Instant};
use unicode_segmentation::UnicodeSegmentation;
use unisic_i18n::tr;

/// The text field that last drew with the keyboard.
pub(crate) struct Typing(pub(crate) FocusHandle);
impl gpui::Global for Typing {}

/// A text field has the keyboard. Its typed letters still bubble as key downs (the
/// platform inserts them only if nobody stops them), so a parent with letter shortcuts
/// asks this first.
pub fn typing(window: &Window, cx: &App) -> bool {
    cx.try_global::<Typing>().is_some_and(|t| t.0.is_focused(window))
}

/// Takes the keyboard from the text field that has it, if one does.
pub fn leave_text_field(window: &mut Window, cx: &mut App) {
    if typing(window, cx) {
        window.blur(cx);
    }
}

actions!(
    unisic_text,
    [
        Backspace, Delete, Left, Right, SelectLeft, SelectRight, Home, End, SelectHome, SelectEnd, SelectAll,
        CopyText, CutText, PasteText, Leave
    ]
);

const CONTEXT: &str = "UTextField";
const CARET_W: f32 = 1.;
// UTextField's pills reach this far past their glyphs, less where a neighbour is close.
const PILL_PAD_X: f32 = 3.;
const PILL_PAD_Y: f32 = 1.;
// QPlatformTheme's PasswordMaskCharacter.
const BULLET: char = '\u{25CF}';

/// The editing keys, live only inside a focused field. Call once at startup.
pub fn bind_text_keys(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new("ctrl-a", SelectAll, c),
        KeyBinding::new("ctrl-c", CopyText, c),
        KeyBinding::new("ctrl-x", CutText, c),
        KeyBinding::new("ctrl-v", PasteText, c),
        KeyBinding::new("escape", Leave, c),
    ]);
    // Command as every Mac app; Ctrl above stays for a remote desktop from a PC (RustDesk).
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-a", SelectAll, c),
        KeyBinding::new("cmd-c", CopyText, c),
        KeyBinding::new("cmd-x", CutText, c),
        KeyBinding::new("cmd-v", PasteText, c),
    ]);
}

// One grapheme, so a flag, a skin-toned emoji or a letter with its accent goes in one
// Backspace.
fn prev_char(s: &str, at: usize) -> usize {
    s[..at].grapheme_indices(true).next_back().map_or(0, |(i, _)| i)
}

fn next_char(s: &str, at: usize) -> usize {
    s[at..].graphemes(true).next().map_or(at, |g| at + g.len())
}

/// The char boundary at or before `at`, so an offset from outside never splits a char.
fn floor(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn to_utf16(s: &str, at: usize) -> usize {
    s[..floor(s, at)].encode_utf16().count()
}

fn from_utf16(s: &str, at: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= at {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

/// What may go into one line: a line break becomes a space, other control chars go.
fn one_line(s: &str) -> String {
    s.chars().map(|c| if c == '\n' { ' ' } else { c }).filter(|c| !c.is_control()).collect()
}

/// The text and selection of a field. The caret is the end of `sel` that moves:
/// `sel.start` when `reversed`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Edit {
    text: String,
    sel: Range<usize>,
    reversed: bool,
}

impl Edit {
    fn new(text: &str) -> Self {
        let end = text.len();
        Self { text: text.to_owned(), sel: end..end, reversed: false }
    }

    fn caret(&self) -> usize {
        if self.reversed { self.sel.start } else { self.sel.end }
    }

    fn selected(&self) -> &str {
        &self.text[self.sel.clone()]
    }

    fn move_to(&mut self, at: usize) {
        let at = floor(&self.text, at);
        self.sel = at..at;
        self.reversed = false;
    }

    /// Moves the caret and leaves the other end of the selection where it was.
    fn select_to(&mut self, at: usize) {
        let at = floor(&self.text, at);
        let anchor = if self.reversed { self.sel.end } else { self.sel.start };
        self.reversed = at < anchor;
        self.sel = if self.reversed { at..anchor } else { anchor..at };
    }

    /// Without Shift a selection collapses to its own edge, as in QML.
    fn left(&mut self, select: bool) {
        let to = prev_char(&self.text, self.caret());
        if select {
            self.select_to(to);
        } else if self.sel.is_empty() {
            self.move_to(to);
        } else {
            self.move_to(self.sel.start);
        }
    }

    fn right(&mut self, select: bool) {
        let to = next_char(&self.text, self.caret());
        if select {
            self.select_to(to);
        } else if self.sel.is_empty() {
            self.move_to(to);
        } else {
            self.move_to(self.sel.end);
        }
    }

    fn jump(&mut self, at: usize, select: bool) {
        if select { self.select_to(at) } else { self.move_to(at) }
    }

    fn select_all(&mut self) {
        self.sel = 0..self.text.len();
        self.reversed = false;
    }

    /// UTextField.insertToken over the text alone: `token` over the selection or at the
    /// caret, the caret `back` chars before its end. `parked` is where the last token left
    /// the caret and where that token ends: a caret still there steps past it first, or
    /// two chips nest one variable in another. Returns the new parking place.
    fn insert_token(&mut self, token: &str, back: usize, parked: Option<(usize, usize)>) -> Option<(usize, usize)> {
        let mut at = self.sel.clone();
        if let Some((_, end)) = parked.filter(|&(caret, end)| at == (caret..caret) && end <= self.text.len()) {
            at = end..end;
        }
        self.replace(at.clone(), token);
        let end = at.start + token.len();
        let caret = end - token.chars().rev().take(back).map(char::len_utf8).sum::<usize>();
        self.move_to(caret);
        (back > 0).then_some((caret, end))
    }

    /// Puts `new` in place of `range`, with the caret after it.
    fn replace(&mut self, range: Range<usize>, new: &str) {
        let a = floor(&self.text, range.start);
        let b = floor(&self.text, range.end.max(a));
        self.text.replace_range(a..b, new);
        self.move_to(a + new.len());
    }

    /// The selection, or the char before the caret; false when there was nothing.
    fn backspace(&mut self) -> bool {
        if self.sel.is_empty() {
            let at = self.caret();
            self.sel = prev_char(&self.text, at)..at;
        }
        self.cut()
    }

    fn delete(&mut self) -> bool {
        if self.sel.is_empty() {
            let at = self.caret();
            self.sel = at..next_char(&self.text, at);
        }
        self.cut()
    }

    fn cut(&mut self) -> bool {
        if self.sel.is_empty() {
            return false;
        }
        self.replace(self.sel.clone(), "");
        true
    }
}

/// The char boundary whose x is nearest to `x`.
fn nearest(s: &str, x: f32, x_for: impl Fn(usize) -> f32) -> usize {
    s.char_indices()
        .map(|(i, _)| i)
        .chain([s.len()])
        .min_by(|&a, &b| (x_for(a) - x).abs().total_cmp(&(x_for(b) - x).abs()))
        .unwrap_or(0)
}

/// How far a `content` wide line is scrolled in a `width` wide field: while `follow`,
/// just enough to keep the caret in view; never past the end of the text.
fn scroll_for(scroll: f32, caret: f32, width: f32, content: f32, follow: bool) -> f32 {
    let s = if follow { scroll.min(caret).max(caret + CARET_W - width) } else { scroll };
    s.min(content + CARET_W - width).max(0.)
}

/// Left and right reach of each pill, `spans` being their glyph extents in order:
/// at most half the blank to the next pill, so two never overlap (UTextField's padL/R).
fn pill_pads(spans: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let gap = |i: usize| -> f32 {
        match (i.checked_sub(1).and_then(|p| spans.get(p)), spans.get(i)) {
            (Some(a), Some(b)) => ((b.0 - a.1) / 2.).floor().max(0.),
            _ => PILL_PAD_X,
        }
    };
    (0..spans.len()).map(|i| (gap(i).min(PILL_PAD_X), gap(i + 1).min(PILL_PAD_X))).collect()
}

/// Splits a field's text into runs, `true` for the ones drawn as pills.
pub type Pills = fn(&str) -> Vec<(&str, bool)>;

fn pill_ranges(text: &str, pills: Pills) -> Vec<Range<usize>> {
    pills(text)
        .into_iter()
        .filter(|r| r.1)
        // The runs are slices of `text`, so where each starts is its offset in it.
        .filter_map(|(s, _)| (s.as_ptr() as usize).checked_sub(text.as_ptr() as usize).map(|at| at..at + s.len()))
        .filter(|r| r.end <= text.len())
        .collect()
}

type OnChange = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// One field's editing state. Pages get theirs from `text_field`; the shell owns the
/// header search's so Ctrl+K can focus it.
pub struct TextInput {
    edit: Edit,
    focus: FocusHandle,
    marked: Option<Range<usize>>,
    // The line as last painted, where, and how far scrolled: for the mouse and the IME.
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    scroll: f32,
    selecting: bool,
    caret_on: bool,
    blinking: bool,
    blink_epoch: u32,
    border: Tween,
    hovered: bool,
    header: bool,
    escape_clears: bool,
    on_change: Option<OnChange>,
    dev_focus: bool,
    // Where the last insert_token left the caret inside its token, and the token's end.
    parked: Option<(usize, usize)>,
    // Selects and copies, never changes: a result shown in a field.
    read_only: bool,
    // echoMode Password: a bullet per char on screen, nothing to the clipboard.
    masked: bool,
}

impl TextInput {
    pub fn new(id: &ElementId, text: &str, cx: &mut Context<Self>) -> Self {
        Self {
            edit: Edit::new(text),
            focus: cx.focus_handle().tab_stop(true),
            marked: None,
            line: None,
            bounds: None,
            scroll: 0.,
            selecting: false,
            caret_on: true,
            blinking: false,
            blink_epoch: 0,
            border: Tween::new(0., Instant::now()),
            hovered: false,
            header: false,
            escape_clears: false,
            on_change: None,
            // UNISIC_FOCUS=<field id, e.g. search or field-1001002> focuses that field once it is drawn.
            dev_focus: std::env::var("UNISIC_FOCUS").is_ok_and(|v| v == id.to_string()),
            parked: None,
            read_only: false,
            masked: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.edit.text
    }

    /// Empties the field as if the user had, so `on_change` hears of it.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.edit.text.is_empty() {
            self.edit = Edit::default();
            self.edited(window, cx);
        }
    }

    /// HeaderSearch's focusField: focus with the whole text selected.
    pub fn focus_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.edit.select_all();
        self.moved(window, cx);
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Whether the field has the keyboard, as UTextField's inputActiveFocus.
    pub fn focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window) && window.is_window_active()
    }

    /// UTextField.insertToken: `token` over the selection, or at the caret, as if typed,
    /// with the caret `back` chars before its end (inside `$json:$`).
    pub fn insert_token(&mut self, token: &str, back: usize, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.read_only {
            return;
        }
        let parked = self.edit.insert_token(token, back, self.parked);
        self.marked = None;
        self.edited(window, cx);
        self.parked = parked;
    }

    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blink(window, cx);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Typing takes the caret back: the next token goes where the user put it.
        self.parked = None;
        self.moved(window, cx);
        window.notify_text_input_changed(&self.focus);
        if let Some(f) = self.on_change.clone() {
            let text = self.edit.text.clone();
            f(&text, window, cx);
        }
    }

    /// Shows the caret and blinks it from now on. The loop ends on its own once the
    /// field loses focus or the window goes inactive, so an idle field draws nothing.
    fn blink(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.caret_on = true;
        self.blinking = true;
        self.blink_epoch = self.blink_epoch.wrapping_add(1);
        let epoch = self.blink_epoch;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(CARET_BLINK).await;
                let more = cx.update(|window, cx| {
                    this.update(cx, |i, cx| {
                        if i.blink_epoch != epoch {
                            return false;
                        }
                        if !(i.focus.is_focused(window) && window.is_window_active()) {
                            i.blinking = false;
                            return false;
                        }
                        i.caret_on = !i.caret_on;
                        cx.notify();
                        true
                    })
                });
                if !matches!(more, Ok(Ok(true))) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The text as drawn: one bullet per char while masked.
    fn shown(&self) -> String {
        if self.masked { BULLET.to_string().repeat(self.edit.text.chars().count()) } else { self.edit.text.clone() }
    }

    /// Where byte `i` of the text sits in `shown()`.
    fn shown_ix(&self, i: usize) -> usize {
        if self.masked { self.edit.text[..floor(&self.edit.text, i)].chars().count() * BULLET.len_utf8() } else { i }
    }

    fn index_at(&self, p: Point<Pixels>) -> usize {
        match (&self.line, self.bounds) {
            (Some(line), Some(b)) if line.text.as_ref() == self.shown() => {
                nearest(&self.edit.text, f32::from(p.x - b.left()) + self.scroll, |i| f32::from(line.x_for_index(self.shown_ix(i))))
            }
            _ => self.edit.caret(),
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.index_at(e.position);
        self.edit.jump(at, e.modifiers.shift);
        self.selecting = true;
        self.moved(window, cx);
    }

    fn copy(&self, cx: &mut App) {
        if !self.edit.sel.is_empty() && !self.masked {
            cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(self.edit.selected().to_owned()));
        }
    }

    fn range16(&self, r: &Range<usize>) -> Range<usize> {
        to_utf16(&self.edit.text, r.start)..to_utf16(&self.edit.text, r.end)
    }

    fn range8(&self, r: &Range<usize>) -> Range<usize> {
        from_utf16(&self.edit.text, r.start)..from_utf16(&self.edit.text, r.end)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.range8(&range);
        adjusted.replace(self.range16(&r));
        Some(if self.masked { BULLET.to_string().repeat(self.edit.text[r].chars().count()) } else { self.edit.text[r].to_owned() })
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range16(&self.edit.sel), reversed: self.edit.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let r = range.map(|r| self.range8(&r)).or(self.marked.take()).unwrap_or(self.edit.sel.clone());
        self.edit.replace(r, &one_line(text));
        self.marked = None;
        self.edited(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let r = range.map(|r| self.range8(&r)).or(self.marked.clone()).unwrap_or(self.edit.sel.clone());
        let text = one_line(text);
        let at = floor(&self.edit.text, r.start);
        self.edit.replace(r, &text);
        self.marked = (!text.is_empty()).then(|| at..at + text.len());
        if let Some(s) = selected {
            self.edit.sel = at + from_utf16(&text, s.start)..at + from_utf16(&text, s.end.max(s.start));
        }
        self.edited(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, b) = (self.line.as_ref()?, self.bounds?);
        let r = self.range8(&range);
        let x = |i| b.left() + line.x_for_index(self.shown_ix(i)) - px(self.scroll);
        Some(Bounds::from_corners(point(x(r.start), b.top()), point(x(r.end), b.bottom())))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(to_utf16(&self.edit.text, self.index_at(p)))
    }
}

/// The painted line: text, selection, pills and caret, scrolled to keep the caret in view.
struct Line {
    input: Entity<TextInput>,
    caret: bool,
    selection: Hsla,
    pills: Option<Pills>,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let i = self.input.read(cx);
        let (focus, text, sel, caret, marked, scroll, selecting) = (
            i.focus.clone(),
            i.shown(),
            i.shown_ix(i.edit.sel.start)..i.shown_ix(i.edit.sel.end),
            i.shown_ix(i.edit.caret()),
            i.marked.clone().filter(|m| m.end <= i.edit.text.len()).map(|m| i.shown_ix(m.start)..i.shown_ix(m.end)),
            i.scroll,
            i.selecting,
        );
        let pills = self.pills.map(|f| pill_ranges(&text, f)).unwrap_or_default();
        if focus.is_focused(window) {
            cx.set_global(Typing(focus.clone()));
        }
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);

        let style = window.text_style();
        let run = |len, underline| TextRun {
            len,
            font: style.font(),
            color: style.color,
            background_color: None,
            underline,
            strikethrough: None,
        };
        let runs: Vec<TextRun> = match marked {
            // IME composition: underlined until it is committed.
            Some(m) => [
                run(m.start, None),
                run(m.len(), Some(UnderlineStyle { color: Some(style.color), thickness: px(1.), wavy: false })),
                run(text.len() - m.end, None),
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            None => vec![run(text.len(), None)],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(text.into(), font_size, &runs, None);
        let focused = focus.is_focused(window);
        let caret_x = f32::from(line.x_for_index(caret));
        let scroll = scroll_for(scroll, caret_x, f32::from(bounds.size.width), f32::from(line.width), focused);
        let x = |ix: usize| bounds.left() + line.x_for_index(ix) - px(scroll);

        // Pills clip to the field grown by their own reach, so one at the edge keeps its shape.
        let grown = Bounds::from_corners(
            point(bounds.left() - px(PILL_PAD_X), bounds.top() - px(PILL_PAD_Y)),
            point(bounds.right() + px(PILL_PAD_X), bounds.bottom() + px(PILL_PAD_Y)),
        );
        let spans: Vec<(f32, f32)> = pills.iter().map(|r| (f32::from(x(r.start)), f32::from(x(r.end)))).collect();
        window.with_content_mask(Some(ContentMask { bounds: grown }), |window| {
            for (&(a, b), (l, r)) in spans.iter().zip(pill_pads(&spans)) {
                let pill = Bounds::from_corners(
                    point(px(a - l), bounds.top() - px(PILL_PAD_Y)),
                    point(px(b + r), bounds.bottom() + px(PILL_PAD_Y)),
                );
                window.paint_quad(quad(pill, px(RADIUS_S), alpha(ACCENT, 0.18), px(1.), alpha(ACCENT, 0.5), BorderStyle::Solid));
            }
        });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if focused && !sel.is_empty() {
                window.paint_quad(fill(
                    Bounds::from_corners(point(x(sel.start), bounds.top()), point(x(sel.end), bounds.bottom())),
                    self.selection,
                ));
            }
            line.paint(point(bounds.left() - px(scroll), bounds.top()), window.line_height(), TextAlign::Left, None, window, cx)
                .ok();
            if self.caret {
                window.paint_quad(fill(
                    Bounds::new(point(x(caret), bounds.top()), size(px(CARET_W), bounds.size.height)),
                    rgb(TEXT_PRIMARY),
                ));
            }
        });

        // A drag selects past the field's edges too, so it listens to the whole window.
        if selecting {
            let input = self.input.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && e.dragging() {
                    input.update(cx, |i, cx| {
                        let at = i.index_at(e.position);
                        if i.selecting && at != i.edit.caret() {
                            i.edit.select_to(at);
                            i.moved(window, cx);
                        }
                    });
                }
            });
            let input = self.input.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    input.update(cx, |i, _| i.selecting = false);
                }
            });
        }
        self.input.update(cx, |i, _| {
            i.line = Some(line);
            i.bounds = Some(bounds);
            i.scroll = scroll;
        });
    }
}

/// A field built by `text_field`, `token_field` or `header_search`.
#[derive(IntoElement)]
pub struct TextField {
    id: ElementId,
    base: Stateful<Div>,
    value: SharedString,
    placeholder: SharedString,
    icon: &'static str,
    pills: Option<Pills>,
    input: Option<Entity<TextInput>>,
    header: bool,
    escape_clears: bool,
    autofocus: bool,
    read_only: bool,
    masked: bool,
    inert: bool,
    on_change: Option<OnChange>,
}

/// UTextField, 260 by 40, with an optional icon on the left. `value` is the text it
/// starts with; from then on the field keeps what is typed (see `on_change`).
pub fn text_field(
    id: impl Into<ElementId>,
    value: impl Into<SharedString>,
    placeholder: impl Into<SharedString>,
    icon_name: &'static str,
) -> TextField {
    let id = id.into();
    let placeholder = placeholder.into();
    TextField {
        // Read by the text it shows while empty, unless the caller names it.
        base: div().id(id.clone()).w(px(260.)).h(px(40.)).when(!placeholder.is_empty(), |d| d.aria_label(placeholder.clone())),
        id,
        value: value.into(),
        placeholder,
        icon: icon_name,
        pills: None,
        input: None,
        header: false,
        escape_clears: false,
        autofocus: false,
        read_only: false,
        masked: false,
        inert: false,
        on_change: None,
    }
}

/// A `text_field` that draws the runs `pills` marks as tokens, while editing too.
pub fn token_field(
    id: impl Into<ElementId>,
    value: impl Into<SharedString>,
    pills: Pills,
    placeholder: impl Into<SharedString>,
    icon_name: &'static str,
) -> TextField {
    TextField { pills: Some(pills), ..text_field(id, value, placeholder, icon_name) }
}

/// HeaderSearch, 440 by 30, over an input its owner keeps, so Ctrl+K can reach it.
pub fn header_search(input: &Entity<TextInput>) -> TextField {
    TextField {
        input: Some(input.clone()),
        header: true,
        ..text_field("search", "", tr("Search actions, settings and captures"), "line-search").w(px(440.)).h(px(30.))
    }
}

impl TextField {
    /// Edits `input`, which the caller keeps, so it can read and clear the text.
    pub fn input(mut self, input: &Entity<TextInput>) -> Self {
        self.input = Some(input.clone());
        self
    }

    /// Escape empties the field as well as leaving it.
    pub fn clear_on_escape(mut self) -> Self {
        self.escape_clears = true;
        self
    }

    /// QML's forceFocus on open: the field takes the keyboard when it is first drawn.
    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    /// QML's readOnly TextEdit: the text can be selected and copied, not changed,
    /// and always is `value`.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// echoMode Password: each char drawn as a bullet; copy and cut do nothing.
    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// Off the Tab chain, for a field under `disabled()`: its layer stops the pointer only.
    pub fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }

    /// Keeps the text in `input`, which the owner holds, so it can ask about and edit it.
    pub fn over(mut self, input: &Entity<TextInput>) -> Self {
        self.input = Some(input.clone());
        self
    }

    /// Called with the whole text after every edit.
    pub fn on_change(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl Styled for TextField {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for TextField {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for TextField {}

/// `text` as the run of characters a screen reader walks, and the character at a byte of it.
fn text_run(text: &str) -> (Node, impl Fn(usize) -> usize + use<>) {
    // The lengths are bytes: a longer cluster (a letter under a heap of marks) is read by chars.
    let starts: Vec<usize> = if text.graphemes(true).all(|g| g.len() <= 255) {
        text.grapheme_indices(true).map(|(at, _)| at).collect()
    } else {
        text.char_indices().map(|(at, _)| at).collect()
    };
    let lengths: Vec<u8> = starts.iter().zip(starts.iter().skip(1).chain([&text.len()])).map(|(a, b)| (b - a) as u8).collect();
    let blank = |k: usize| text[starts[k]..].starts_with(char::is_whitespace);
    // AccessKit counts these in a byte too, so the words past character 255 have no start.
    let words: Vec<u8> = (0..starts.len().min(256)).filter(|&k| k > 0 && blank(k - 1) && !blank(k)).map(|k| k as u8).collect();
    let mut run = Node::new(Role::TextRun);
    run.set_value(text);
    run.set_character_lengths(lengths);
    run.set_word_starts(words);
    (run, move |byte| starts.partition_point(|&at| at < byte))
}

fn act<A: Action>(
    input: &Entity<TextInput>,
    window: &Window,
    f: fn(&mut TextInput, &mut Window, &mut Context<TextInput>),
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    window.listener_for(input, move |i, _: &A, w, cx| f(i, w, cx))
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let TextField { id, base, value, placeholder, icon: icon_name, pills, input, header, escape_clears, autofocus, read_only, masked, inert, on_change } =
            self;
        let input = input.unwrap_or_else(|| {
            window.use_keyed_state(id.clone(), cx, |_, cx| {
                let mut input = TextInput::new(&id, &value, cx);
                input.dev_focus |= autofocus;
                input
            })
        });
        let focus = input.read(cx).focus.clone();
        let focused = focus.is_focused(window);
        // QML's activeFocus drops while the window is inactive; gpui's focus stays.
        let lit = focused && window.is_window_active();
        let now = Instant::now();
        let calm = cx.reduce_motion();
        let (empty, border, caret) = input.update(cx, |i, cx| {
            i.on_change = on_change;
            i.header = header;
            i.escape_clears = header || escape_clears;
            i.read_only = read_only;
            i.masked = masked;
            if read_only && i.edit.text != value.as_ref() {
                i.edit = Edit::new(&value);
            }
            if std::mem::take(&mut i.dev_focus) {
                let input = cx.entity();
                window.defer(cx, move |window, cx| {
                    input.update(cx, |i, cx| {
                        window.focus(&i.focus, cx);
                        i.moved(window, cx);
                        // UNISIC_TYPE=<text> is then typed into it.
                        if let Ok(t) = std::env::var("UNISIC_TYPE") {
                            i.replace_text_in_range(None, &t, window, cx);
                        }
                    })
                });
            }
            if !focused && !i.edit.sel.is_empty() {
                // persistentSelection is off in QML: leaving the field drops the selection.
                let at = i.edit.caret();
                i.edit.move_to(at);
            }
            if lit && !i.blinking {
                i.blink(window, cx);
            }
            let target = match (header, lit) {
                (true, true) => 0.45,
                (true, false) if i.hovered => 0.24,
                (true, false) => 0.10,
                (false, lit) => f32::from(u8::from(lit)),
            };
            i.border.set(target, now, ANIM_FAST, LINEAR);
            if !calm && i.border.running(now, ANIM_FAST) {
                window.request_animation_frame();
            }
            let border = if calm { i.border.target() } else { i.border.value(now, ANIM_FAST, LINEAR) };
            (i.edit.text.is_empty(), border, lit && i.caret_on)
        });

        // What a screen reader reads: the line as drawn, so bullets for a password, with the
        // caret and the selection. Made only while one listens.
        let spoken = window.is_a11y_active().then(|| {
            let i = input.read(cx);
            let (from, to) = (i.shown_ix(i.edit.sel.start), i.shown_ix(i.edit.sel.end));
            (i.shown(), if i.edit.reversed { (to, from) } else { (from, to) })
        });
        let line = Line {
            input: input.clone(),
            caret,
            selection: if header { alpha(ACCENT, 0.4).into() } else { rgb(TERTIARY).into() },
            pills,
        };
        // UTextField hides its placeholder while focused, HeaderSearch keeps it.
        let placeholder = (empty && (header || !lit)).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .truncate()
                .text_color(if header { TEXT_SECONDARY } else { TEXT_TERTIARY })
                .child(placeholder)
        });
        let content = div().flex_1().min_w_0().relative().text_color(rgb(TEXT_PRIMARY)).children(placeholder).child(line);
        let base = base
            .role(match (masked, header) {
                (true, _) => Role::PasswordInput,
                (_, true) => Role::SearchInput,
                _ => Role::TextInput,
            })
            .aria_disabled(inert)
            .when_some(spoken, |d, (text, (anchor, caret))| {
                d.a11y_synthetic_children(move |tree| {
                    let id = tree.synthetic_node_id("line");
                    let (run, at) = text_run(&text);
                    let position = |ix| TextPosition { node: id, character_index: at(ix) };
                    tree.parent_node().set_text_selection(TextSelection { anchor: position(anchor), focus: position(caret) });
                    if read_only {
                        tree.parent_node().set_read_only();
                    }
                    tree.push_child(id, run);
                })
            })
            .key_context(CONTEXT)
            .track_focus(&focus.clone().tab_stop(!inert))
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, window.listener_for(&input, TextInput::mouse_down))
            .on_action(act::<Backspace>(&input, window, |i, w, cx| if !i.read_only && i.edit.backspace() { i.edited(w, cx) }))
            .on_action(act::<Delete>(&input, window, |i, w, cx| if !i.read_only && i.edit.delete() { i.edited(w, cx) }))
            .on_action(act::<Left>(&input, window, |i, w, cx| { i.edit.left(false); i.moved(w, cx) }))
            .on_action(act::<Right>(&input, window, |i, w, cx| { i.edit.right(false); i.moved(w, cx) }))
            .on_action(act::<SelectLeft>(&input, window, |i, w, cx| { i.edit.left(true); i.moved(w, cx) }))
            .on_action(act::<SelectRight>(&input, window, |i, w, cx| { i.edit.right(true); i.moved(w, cx) }))
            .on_action(act::<Home>(&input, window, |i, w, cx| { i.edit.jump(0, false); i.moved(w, cx) }))
            .on_action(act::<SelectHome>(&input, window, |i, w, cx| { i.edit.jump(0, true); i.moved(w, cx) }))
            .on_action(act::<End>(&input, window, |i, w, cx| { i.edit.jump(i.edit.text.len(), false); i.moved(w, cx) }))
            .on_action(act::<SelectEnd>(&input, window, |i, w, cx| { i.edit.jump(i.edit.text.len(), true); i.moved(w, cx) }))
            .on_action(act::<SelectAll>(&input, window, |i, w, cx| { i.edit.select_all(); i.moved(w, cx) }))
            .on_action(act::<CopyText>(&input, window, |i, _, cx| i.copy(cx)))
            .on_action(act::<CutText>(&input, window, |i, w, cx| {
                i.copy(cx);
                if !i.read_only && !i.masked && i.edit.cut() {
                    i.edited(w, cx);
                }
            }))
            .on_action(act::<PasteText>(&input, window, |i, w, cx| {
                if let Some(text) = cx.read_clipboard(ClipboardKind::Standard).and_then(|c| c.text()) {
                    i.replace_text_in_range(None, &text, w, cx);
                }
            }))
            // Escape hands focus back (UTextField); HeaderSearch's dismiss also clears it.
            .on_action(act::<Leave>(&input, window, |i, w, cx| {
                if i.escape_clears && !i.edit.text.is_empty() {
                    i.edit = Edit::default();
                    i.edited(w, cx);
                }
                w.blur(cx);
                cx.notify();
            }))
            .flex()
            .items_center()
            .text_size(px(if header { 13. } else { FONT_M }));
        if header {
            return base
                .pl(px(9.))
                .pr(px(3.))
                .rounded(px(8.))
                .bg(control_fill(rgb(SURFACE)))
                .border_1()
                .border_color(alpha(ACCENT, border))
                .occlude()
                .on_hover(window.listener_for(&input, |i, &h: &bool, _, cx| {
                    i.hovered = h;
                    cx.notify();
                }))
                .child(icon(icon_name, 15.).text_color(TEXT_SECONDARY))
                // The Ctrl K cap gives its room to the text while the field has focus.
                .child(content.ml(px(8.)).mr(px(if lit { 4. } else { 8. })))
                .when(!lit, |d| d.child(kbd(format!("{} K", crate::kit::CMD))));
        }
        base.relative()
            .gap(px(7.))
            .pl(px(if icon_name.is_empty() { 13. } else { 11. }))
            .pr(px(13.))
            .rounded(px(RADIUS_M))
            .bg(control_fill(rgb(SURFACE_HI)))
            .border_1()
            .border_color(mix(DIVIDER, rgb(ACCENT), border))
            .when(!icon_name.is_empty(), |d| d.child(icon(icon_name, 15.).text_color(TEXT_TERTIARY)))
            .child(content)
            // The second pixel of the 2 px focus border, inside the first: gpui borders take room.
            .when(border > 0., |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(RADIUS_M - 1.))
                        .border_1()
                        .border_color(mix(clear(rgb(ACCENT)), rgb(ACCENT), border)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, caret: usize) -> Edit {
        Edit { text: text.into(), sel: caret..caret, reversed: false }
    }

    #[test]
    fn a_text_run_counts_characters_and_words() {
        // The last "e" carries a mark of its own: two chars, one character to walk over.
        let text = "za\u{17c} dome\u{301}";
        let (run, at) = text_run(text);
        assert_eq!(run.character_lengths(), [1, 1, 2, 1, 1, 1, 1, 3]);
        assert_eq!(run.word_starts(), [4]);
        assert_eq!((at(0), at(4), at(text.len())), (0, 3, 8));
        let marks = format!("e{}", "\u{301}".repeat(200));
        assert_eq!(text_run(&marks).0.character_lengths().iter().map(|&l| l as usize).sum::<usize>(), marks.len());
        assert_eq!(text_run("").1(0), 0);
    }

    #[test]
    fn arrows_step_over_whole_chars() {
        // "zażółć": ż, ó, ł, ć are two bytes each.
        let mut e = Edit::new("zażółć");
        e.left(false);
        assert_eq!(e.caret(), "zażół".len());
        e.jump(0, false);
        e.right(false);
        e.right(false);
        e.right(false);
        assert_eq!(&e.text[..e.caret()], "zaż");
        let mut e = at("a😀b", 1);
        e.right(false);
        assert_eq!(e.caret(), 5);
        e.left(false);
        assert_eq!(e.caret(), 1);
    }

    #[test]
    fn a_token_steps_past_the_one_it_left_the_caret_in() {
        let mut e = Edit::new("https://x/");
        let parked = e.insert_token("$json:$", 1, None);
        assert_eq!((e.text.as_str(), e.caret()), ("https://x/$json:$", "https://x/$json:".len()));
        let parked = e.insert_token("$regex:$", 1, parked);
        assert_eq!(e.text, "https://x/$json:$$regex:$");
        assert_eq!(parked, Some(("https://x/$json:$$regex:".len(), e.text.len())));
        // A caret the user moved is theirs: the token goes there.
        e.jump(0, false);
        assert_eq!(e.insert_token("$text$", 0, parked), None);
        assert!(e.text.starts_with("$text$https"));
        // Over a selection.
        e.select_all();
        e.insert_token("%file%", 0, None);
        assert_eq!(e.text, "%file%");
    }

    #[test]
    fn backspace_and_delete_take_one_char_or_the_selection() {
        let mut e = Edit::new("łódź");
        assert!(e.backspace());
        assert_eq!(e.text, "łód");
        e.jump(0, false);
        assert!(!e.backspace());
        assert!(e.delete());
        assert_eq!(e.text, "ód");
        let mut e = at("x😀y", 1);
        assert!(e.delete());
        assert_eq!(e.text, "xy");
        // A flag, a skin-toned thumb and an e with a combining accent: one press each.
        let mut e = Edit::new("a\u{1F1F5}\u{1F1F1}\u{1F44D}\u{1F3FD}e\u{301}");
        assert!(e.backspace() && e.backspace() && e.backspace());
        assert_eq!(e.text, "a");
        let mut e = Edit::new("abcdef");
        e.jump(1, false);
        e.jump(4, true);
        assert!(e.backspace());
        assert_eq!((e.text.as_str(), e.caret()), ("aef", 1));
        e.jump(3, false);
        assert!(!e.delete());
    }

    #[test]
    fn shift_selection_flips_around_its_anchor() {
        let mut e = at("abcd", 2);
        e.right(true);
        assert_eq!((e.sel.clone(), e.reversed), (2..3, false));
        e.left(true);
        e.left(true);
        assert_eq!((e.sel.clone(), e.reversed, e.caret()), (1..2, true, 1));
        e.jump(4, true);
        assert_eq!((e.sel.clone(), e.reversed), (2..4, false));
        // Without Shift the selection collapses to the side the arrow points at.
        e.left(false);
        assert_eq!(e.sel, 2..2);
        e.select_all();
        e.right(false);
        assert_eq!(e.sel, 4..4);
    }

    #[test]
    fn replace_types_over_the_selection_and_never_splits_a_char() {
        let mut e = Edit::new("gęś");
        e.select_all();
        e.replace(e.sel.clone(), "kot");
        assert_eq!((e.text.as_str(), e.caret()), ("kot", 3));
        let mut e = at("ę", 0);
        // 1 is inside "ę": it floors to 0, as an IME range off by a byte would.
        e.replace(1..1, "a");
        assert_eq!(e.text, "aę");
        e.move_to(2);
        assert_eq!(e.caret(), 1);
        assert_eq!(one_line("a\r\nb\tc"), "a bc");
    }

    #[test]
    fn utf16_offsets_count_an_emoji_twice() {
        let s = "a😀ż";
        assert_eq!(to_utf16(s, 0), 0);
        assert_eq!(to_utf16(s, 5), 3);
        assert_eq!(to_utf16(s, s.len()), 4);
        assert_eq!(from_utf16(s, 3), 5);
        assert_eq!(from_utf16(s, 4), s.len());
        // Half a surrogate pair rounds up to the next char.
        assert_eq!(from_utf16(s, 2), 5);
    }

    #[test]
    fn nearest_boundary_skips_inside_a_char() {
        // 10 px per byte; "ą" spans 10..30, so 18 lands on 10 and 22 on 30.
        let x = |i: usize| i as f32 * 10.;
        assert_eq!(nearest("aąb", 18., x), 1);
        assert_eq!(nearest("aąb", 22., x), 3);
        assert_eq!(nearest("aąb", -5., x), 0);
        assert_eq!(nearest("aąb", 99., x), 4);
        assert_eq!(nearest("", 5., x), 0);
    }

    #[test]
    fn scroll_keeps_the_caret_in_view() {
        assert_eq!(scroll_for(0., 50., 200., 80., true), 0.);
        assert_eq!(scroll_for(0., 250., 200., 250., true), 51.);
        assert_eq!(scroll_for(51., 0., 200., 250., true), 0.);
        assert_eq!(scroll_for(51., 250., 200., 250., false), 51.);
        // Deleting shrinks the text; no blank is left past its end.
        assert_eq!(scroll_for(100., 120., 200., 120., false), 0.);
    }

    #[test]
    fn pills_share_the_blank_between_them() {
        assert_eq!(pill_pads(&[(0., 10.)]), [(3., 3.)]);
        assert_eq!(pill_pads(&[(0., 10.), (10., 20.), (14., 30.)]), [(3., 0.), (0., 0.), (0., 3.)]);
        assert_eq!(pill_pads(&[(0., 10.), (15., 20.)]), [(3., 2.), (2., 3.)]);
    }

    struct Key {
        input: Option<Entity<TextInput>>,
    }

    impl gpui::Render for Key {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let id: ElementId = "key".into();
            let input = self.input.get_or_insert_with(|| cx.new(|cx| TextInput::new(&id, "", cx))).clone();
            div().size_full().child(text_field(id, "", "", "").over(&input).masked(true))
        }
    }

    #[gpui::test]
    fn a_masked_field_draws_bullets_and_keeps_its_text_off_the_clipboard(cx: &mut gpui::TestAppContext) {
        cx.update(bind_text_keys);
        let (view, ref mut cx) = cx.add_window_view(|_, _| Key { input: None });
        cx.update(|_, cx| cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string("before".into())));
        cx.simulate_click(point(px(60.), px(20.)), gpui::Modifiers::default());
        cx.simulate_input("sęk");
        cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-x");
        let input = view.read_with(cx, |v, _| v.input.clone().unwrap());
        input.read_with(cx, |i, _| {
            assert_eq!(i.text(), "sęk");
            assert_eq!(i.shown(), "\u{25CF}\u{25CF}\u{25CF}");
            assert_eq!(i.shown_ix("sę".len()), 2 * BULLET.len_utf8());
            assert_eq!(i.line.as_ref().map(|l| l.text.to_string()), Some(i.shown()));
        });
        assert_eq!(cx.update(|_, cx| cx.read_clipboard(ClipboardKind::Standard)).and_then(|c| c.text()).as_deref(), Some("before"));
    }

    #[test]
    fn pill_ranges_are_offsets_into_the_text() {
        fn dollars(s: &str) -> Vec<(&str, bool)> {
            vec![(&s[..3], false), (&s[3..9], true), (&s[9..], false)]
        }
        assert_eq!(pill_ranges("ż $text$ z", dollars), [3..9]);
    }

    // The main window's Ctrl+V (src/main.rs) is a key-down listener on its root, as here.
    struct Pasting {
        focus: FocusHandle,
        field: Entity<TextInput>,
        window_pastes: u32,
    }

    impl Render for Pasting {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, _, _| {
                    if e.keystroke.key == "v" && e.keystroke.modifiers.control {
                        this.window_pastes += 1;
                    }
                }))
                .child(text_field("field", "", "", "").over(&self.field))
        }
    }

    #[gpui::test]
    fn a_focused_field_takes_ctrl_v_and_the_window_never_hears_it(cx: &mut gpui::TestAppContext) {
        cx.update(bind_text_keys);
        let (view, ref mut cx) = cx.add_window_view(|_, cx| Pasting {
            focus: cx.focus_handle(),
            field: cx.new(|cx| TextInput::new(&"field".into(), "", cx)),
            window_pastes: 0,
        });
        cx.update(|_, cx| cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string("pasted".into())));
        let state = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |v, cx| (v.window_pastes, v.field.read(cx).text().to_owned()));
        view.update_in(cx, |v, window, cx| window.focus(&v.focus, cx));
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(state(cx), (1, "".into()));
        view.update_in(cx, |v, window, cx| v.field.update(cx, |f, cx| f.focus_all(window, cx)));
        cx.simulate_keystrokes("ctrl-v");
        assert_eq!(state(cx), (1, "pasted".into()));
    }

    // The editor's tool letters, as a parent of its font search.
    struct Letters {
        focus: FocusHandle,
        field: Entity<TextInput>,
        picked: String,
    }

    impl Render for Letters {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                    if !typing(window, cx) {
                        this.picked.push_str(&e.keystroke.key);
                    }
                }))
                .child(text_field("field", "", "", "").over(&self.field))
        }
    }

    #[gpui::test]
    fn letters_typed_in_a_field_are_not_a_parents_shortcuts(cx: &mut gpui::TestAppContext) {
        cx.update(bind_text_keys);
        let (view, ref mut cx) = cx.add_window_view(|_, cx| Letters {
            focus: cx.focus_handle(),
            field: cx.new(|cx| TextInput::new(&"field".into(), "", cx)),
            picked: String::new(),
        });
        let state = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |v, cx| (v.picked.clone(), v.field.read(cx).text().to_owned()));
        view.update_in(cx, |v, window, cx| window.focus(&v.focus, cx));
        cx.simulate_keystrokes("p");
        assert_eq!(state(cx), ("p".into(), "".into()));
        view.update_in(cx, |v, window, cx| v.field.update(cx, |f, cx| f.focus_all(window, cx)));
        cx.run_until_parked_with_frame();
        cx.simulate_input("arial");
        assert_eq!(state(cx), ("p".into(), "arial".into()));
    }
}
