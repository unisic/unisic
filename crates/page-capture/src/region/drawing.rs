//! The overlay's drawing side: the toolbar's actions, the tool keys, marks dragged out
//! with the pointer, and the layer that shows them over the selection.

use super::{
    Overlay, Session, crop,
    toolbar::{self, Action},
    tools::{Tool, Tools},
};
use gpui::{AnyElement, App, Context, Keystroke, RenderImage, Window};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use unisic_annotate::{Annotations, Color, DEFAULT_COLOR, DEFAULT_WIDTH, HIGHLIGHT_COLOR, Head, Item, Mods, Point, SIZE, Shape};
use unisic_capture::image::Frame;

pub(super) struct Drawing {
    pub tools: Tools,
    /// None until the user picks one, so the highlighter can bring its own yellow.
    pub color: Option<Color>,
    pub width: f32,
    /// Whether a spotlight is an ellipse (spotlightShape).
    pub spot_round: bool,
    /// Whether Measure draws a size box instead of a distance (measureMode).
    pub measure_box: bool,
    pub head: Head,
    /// Whether a rectangle, an ellipse or a callout gets its inside tinted.
    pub fill: bool,
    pub step_size: f32,
    /// The width typed so far with the digit keys.
    typed: Option<u32>,
    /// The mark being dragged out, its screen and where it was pressed.
    current: Option<(usize, Point, Item)>,
    /// The text or callout being typed into, and its screen. Not a mark until committed.
    editing: Option<(usize, Item)>,
    /// The mark the Edit tool selected: its screen and its place among the marks.
    selected: Option<(usize, usize)>,
    /// The selected mark while it is dragged: the handle (None moves the mark), the press,
    /// the mark as it was, and whether it changed yet.
    grab: Option<(Option<usize>, Point, Item, bool)>,
    /// Bumped on every change to the marks, so an overlay knows its layer is stale.
    rev: u64,
}

impl Default for Drawing {
    fn default() -> Self {
        Drawing { tools: Tools::default(), color: None, width: DEFAULT_WIDTH, spot_round: false, measure_box: false, head: Head::Filled, fill: false, step_size: SIZE, typed: None, current: None, editing: None, selected: None, grab: None, rev: 0 }
    }
}

impl Drawing {
    fn color(&self) -> Color {
        self.color.unwrap_or(if self.tools.active == Tool::Highlight { HIGHLIGHT_COLOR } else { DEFAULT_COLOR })
    }
}

/// A digit typed with a tool that has a width: it goes on the number being typed while
/// that stays a width (1 to 64), else it starts a new one.
fn type_width(typed: Option<u32>, digit: u32) -> Option<u32> {
    let v = typed.map_or(digit, |t| t * 10 + digit);
    Some(if v > 64 { digit } else { v }).filter(|&v| v > 0)
}

/// The overlay's last layer: the drawing's rev and the selection it was made for, and when.
pub(super) type Layer = Option<((u64, crate::selection::Rect), Instant, Arc<RenderImage>)>;

/// A drag remakes the layer at most this often (30 a second); pointer moves in between
/// show the last one.
const DRAG_FRAME: Duration = Duration::from_millis(33);

impl Session {
    pub(super) fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        self.edit_commit();
        self.drawing.typed = None;
        match action {
            Action::Pick(tool) => self.drawing.tools.pick(tool),
            Action::Shapes => self.drawing.tools.toggle_shapes(),
            Action::Undo => self.history(Annotations::undo),
            Action::Redo => self.history(Annotations::redo),
            Action::Confirm => return self.confirm(cx),
            Action::Scroll => return self.scroll_instead(cx),
            Action::Cancel => return self.finish(Ok(None), cx),
            Action::Color(c) => self.drawing.color = Some([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]),
            Action::Width(w) => self.drawing.width = w,
            Action::SpotRound(round) => self.drawing.spot_round = round,
            Action::MeasureBox(boxed) => self.drawing.measure_box = boxed,
            Action::Head(head) => self.drawing.head = head,
            Action::Fill(fill) => self.drawing.fill = fill,
            Action::StepSize(size) => self.drawing.step_size = size,
        }
        cx.notify();
    }

    /// The tool letters, once a selection exists (before it, a tool would leave the user
    /// unable to select), and undo/redo. Whether the key was taken.
    pub(super) fn tool_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.scroll {
            return false;
        }
        let m = &key.modifiers;
        if matches!(key.key.as_str(), "delete" | "backspace") && self.delete_selected() {
            cx.notify();
            return true;
        }
        // shortcut: the digits are the width field, as there is no text field on the overlay
        // to type it in; replace with an editable combo when the kit has one.
        if !m.modified()
            && self.drawing.tools.active.has_width()
            && let Some(digit) = key.key.parse::<u32>().ok().filter(|d| *d < 10)
        {
            self.drawing.typed = type_width(self.drawing.typed, digit);
            self.drawing.width = self.drawing.typed.map_or(self.drawing.width, |w| w as f32);
            cx.notify();
            return true;
        }
        let action = match key.key.as_str() {
            "z" if m.control => Some(if m.shift { Action::Redo } else { Action::Undo }),
            "y" if m.control => Some(Action::Redo),
            k if !m.modified() && self.screens.iter().any(|s| s.selection.exists()) => Tool::for_key(k).map(Action::Pick),
            _ => None,
        };
        action.inspect(|&a| self.act(a, cx)).is_some()
    }

    /// A key while a text is typed: Enter commits (Shift+Enter breaks the line), Escape
    /// drops what was typed, Backspace takes a character back, anything printable goes in.
    /// Every key is taken then, so a letter never switches the tool mid-word.
    // shortcut: plain key events, so no IME composition or dead keys and no caret movement;
    // give the overlay an input handler (unisic-kit's TextInput has one) when that is needed.
    pub(super) fn edit_key(&mut self, key: &Keystroke) -> bool {
        let Some((_, item)) = &mut self.drawing.editing else { return false };
        let m = &key.modifiers;
        match key.key.as_str() {
            "escape" => {
                item.shape.text_mut().map(String::clear);
                self.edit_commit();
            }
            "enter" if !m.shift => _ = self.edit_commit(),
            "enter" => self.edit_type("\n"),
            "backspace" => {
                item.shape.text_mut().map(String::pop);
                self.drawing.rev += 1;
            }
            _ if !m.control && !m.platform => self.edit_type(key.key_char.as_deref().unwrap_or_default()),
            _ => {}
        }
        true
    }

    pub(super) fn edit_type(&mut self, typed: &str) {
        if let Some(text) = self.drawing.editing.as_mut().and_then(|(_, item)| item.shape.text_mut()) {
            text.push_str(typed);
            self.drawing.rev += 1;
        }
    }

    /// Turns what was typed into a mark: a callout grown around its words (kept even when
    /// empty, as a drawn bubble), a text only when it has any. Whether a text was open.
    pub(super) fn edit_commit(&mut self) -> bool {
        let Some((index, mut item)) = self.drawing.editing.take() else { return false };
        let screen = &mut self.screens[index];
        unisic_annotate::fit_callout(&mut item, bounds(screen.selection.rect));
        screen.marks.add(item);
        self.drawing.rev += 1;
        true
    }

    /// The Edit tool's selection; another tool keeps none.
    fn selected(&self) -> Option<(usize, usize)> {
        self.drawing.selected.filter(|_| self.drawing.tools.active == Tool::Edit)
    }

    pub(super) fn delete_selected(&mut self) -> bool {
        let Some((index, i)) = self.selected() else { return false };
        self.screens[index].marks.remove(i);
        self.drawing.selected = None;
        self.drawing.rev += 1;
        true
    }

    /// The selected mark's box and handles on screen `index`, for the overlay to outline.
    pub(super) fn chrome(&self, index: usize) -> Option<([f32; 4], Vec<Point>)> {
        let (_, i) = self.selected().filter(|s| s.0 == index)?;
        let item = self.screens[index].marks.items().get(i)?;
        Some((item.bounds(), item.handles()))
    }

    fn history(&mut self, step: fn(&mut Annotations) -> bool) {
        // The marks an undo brings back are not the ones the selection counted.
        self.drawing.selected = None;
        if let Some(screen) = self.screens.iter_mut().find(|s| s.selection.exists())
            && step(&mut screen.marks)
        {
            self.drawing.rev += 1;
        }
    }

    /// With a drawing tool, a press on the screen holding the selection starts a mark (also
    /// outside the selection, as in AnnotationCanvas; only the part inside is kept) and a
    /// press on any other screen does nothing. Whether the press was taken.
    pub(super) fn draw_press(&mut self, index: usize, p: (f64, f64)) -> bool {
        self.drawing.typed = None;
        // A click away from the text being typed ends it, and only that.
        if self.edit_commit() {
            return true;
        }
        let tool = self.drawing.tools.active;
        if tool == Tool::Select {
            return false;
        }
        let screen = &mut self.screens[index];
        if !screen.selection.exists() {
            return true;
        }
        let p = at(p);
        if tool == Tool::Edit {
            // A handle of the selected mark first, then whichever mark is under the pointer;
            // a press on nothing deselects.
            let marks = screen.marks.items();
            let selected = self.drawing.selected.filter(|s| s.0 == index).map(|s| s.1);
            let handle = selected.and_then(|i| marks.get(i)?.handle_at(p, unisic_annotate::HANDLE_REACH));
            let hit = if handle.is_some() { selected } else { screen.marks.hit(p) };
            self.drawing.selected = hit.map(|i| (index, i));
            self.drawing.grab = hit.map(|i| (handle, p, marks[i].clone(), false));
            return true;
        }
        let color = self.drawing.color();
        let shape = match tool {
            Tool::Pen => Shape::Pen(vec![p]),
            Tool::Highlight => Shape::Highlight(vec![p]),
            Tool::Line => Shape::Line(p, p),
            Tool::Arrow => Shape::Arrow(p, p),
            Tool::Rect => Shape::Rect(p, p),
            Tool::Ellipse => Shape::Ellipse(p, p),
            Tool::Blur => Shape::Blur(p, p),
            Tool::Pixelate => Shape::Pixelate(p, p),
            Tool::Spotlight => Shape::Spotlight { a: p, b: p, round: self.drawing.spot_round },
            Tool::Magnify => Shape::Magnify { a: p, b: p, src: None },
            Tool::Measure => Shape::Measure { a: p, b: p, boxed: self.drawing.measure_box },
            Tool::SmartErase => Shape::Erase(p, p),
            Tool::Eyedropper => {
                // The pixel under the pointer becomes the colour every tool draws with.
                let (x, y) = (p[0].floor() as usize, p[1].floor() as usize);
                let i = (y * screen.size.0 as usize + x) * 4;
                if x < screen.size.0 as usize
                    && let Some(&[b, g, r, _]) = screen.image.as_bytes(0).and_then(|bytes| bytes.get(i..i + 4)?.as_array())
                {
                    self.drawing.color = Some([r, g, b, 255]);
                }
                return true;
            }
            Tool::Callout => Shape::Callout { a: p, b: p, text: String::new() },
            Tool::Text => {
                self.drawing.editing = Some((index, Item::new(Shape::Text { at: p, text: String::new() }, color, self.drawing.width)));
                self.drawing.rev += 1;
                return true;
            }
            Tool::Step => Shape::Step { at: p, n: screen.marks.next_step(), source: Some(p) },
            _ => return true,
        };
        let width = if tool == Tool::Step { 2. } else { self.drawing.width };
        let mut item = Item::new(shape, color, width);
        (item.fill, item.head) = (self.drawing.fill && tool.has_fill(), self.drawing.head);
        if tool == Tool::Step {
            item.size = self.drawing.step_size;
        }
        self.drawing.current = Some((index, p, item));
        self.drawing.rev += 1;
        true
    }

    /// Drags the mark being drawn to `p`; with the button up, the release was missed
    /// (outside every overlay) and this is it. Whether a mark was being drawn.
    pub(super) fn draw_move(&mut self, p: (f64, f64), held: bool, mods: Mods) -> bool {
        if !held && self.drawing.grab.take().is_some() {
            return true;
        }
        if let (Some((handle, start, original, changed)), Some((index, i))) = (&mut self.drawing.grab, self.drawing.selected) {
            // From the mark as it was, so a box dragged through itself flips and comes back.
            let (p, mut item) = (at(p), original.clone());
            match handle {
                Some(h) => item.resize(*h, p),
                None => item.move_by([p[0] - start[0], p[1] - start[1]]),
            }
            if let Some(mark) = self.screens[index].marks.edit(i, !*changed) {
                *mark = item;
            }
            *changed = true;
            self.drawing.rev += 1;
            return true;
        }
        match &mut self.drawing.current {
            None => return false,
            Some((_, start, item)) if held => item.drag_to(*start, at(p), mods),
            Some(_) => return self.draw_release(p, mods),
        }
        self.drawing.rev += 1;
        true
    }

    pub(super) fn draw_release(&mut self, p: (f64, f64), mods: Mods) -> bool {
        if self.drawing.grab.take().is_some() {
            return true;
        }
        let Some((index, start, mut item)) = self.drawing.current.take() else { return false };
        item.release_at(start, at(p), mods);
        let bounds = bounds(self.screens[index].selection.rect);
        item.place(bounds);
        let tiny = item.is_tiny();
        if let Shape::Callout { a, b, .. } = &mut item.shape {
            // A click gives the default bubble; either way its words are typed next.
            if tiny {
                (*a, *b) = unisic_annotate::callout_at(start, item.width, item.size, bounds);
            }
            self.drawing.editing = Some((index, item));
        } else {
            self.screens[index].marks.add(item);
        }
        self.drawing.rev += 1;
        true
    }

    pub(super) fn drawing_tool(&self) -> bool {
        self.drawing.tools.active != Tool::Select
    }
}

fn bounds(r: crate::selection::Rect) -> [f32; 4] {
    [r.left, r.top, r.right, r.bottom].map(|v| v as f32)
}

pub(super) fn mods(m: &gpui::Modifiers) -> Mods {
    Mods { shift: m.shift, alt: m.alt }
}

fn at(p: (f64, f64)) -> Point {
    [p.0 as f32, p.1 as f32]
}

impl Overlay {
    /// The toolbar by `sel`, this screen's selection in logical pixels.
    pub(super) fn toolbar(&self, sel: [f32; 4], window: &Window, cx: &App) -> AnyElement {
        let view = window.viewport_size();
        let s = self.session.read(cx);
        let marks = &s.screens[self.index].marks;
        let [r, g, b, _] = s.drawing.color();
        let state = toolbar::State {
            tools: &s.drawing.tools,
            can_undo: marks.can_undo(),
            can_redo: marks.can_redo(),
            color: u32::from_be_bytes([0, r, g, b]),
            width: s.drawing.width,
            scroll: s.scroll,
            confirm: s.confirm,
            can_scroll: s.scroll_ok,
            spot_round: s.drawing.spot_round,
            measure_box: s.drawing.measure_box,
            head: s.drawing.head,
            fill: s.drawing.fill,
            step_size: s.drawing.step_size,
        };
        let session = self.session.clone();
        toolbar::toolbar(sel, (f32::from(view.width), f32::from(view.height)), state, window, move |a, _, cx| {
            session.update(cx, |s, cx| s.act(a, cx))
        })
    }

    /// The selection with the marks burned in, laid over the frozen image, so the overlay
    /// shows exactly what confirm saves. Remade when the marks or the selection change.
    // shortcut: redraws the whole selection, at most 30 times a second during a drag;
    // redraw only the dragged item's bounds if a full 4K selection still lags.
    pub(super) fn layer(&mut self, window: &mut Window, cx: &App) -> Option<Arc<RenderImage>> {
        let s = self.session.read(cx);
        let screen = &s.screens[self.index];
        let current = s.drawing.current.as_ref().filter(|(i, ..)| *i == self.index).map(|(.., item)| item);
        // The caret is a typed bar at the end: drawn like the text, never committed.
        let editing = s.drawing.editing.as_ref().filter(|(i, _)| *i == self.index).map(|(_, item)| {
            let mut item = item.clone();
            item.shape.text_mut().map(|t| t.push('|'));
            item
        });
        let r = screen.selection.rect;
        if !screen.selection.exists() || (screen.marks.is_empty() && current.is_none() && editing.is_none()) {
            if let Some((_, _, old)) = self.layer.take() {
                let _ = window.drop_image(old);
            }
            return None;
        }
        let key = (s.drawing.rev, r);
        if let Some((k, made, image)) = &self.layer {
            if *k == key {
                return Some(image.clone());
            }
            if (current.is_some() || s.drawing.grab.is_some()) && k.1 == r && made.elapsed() < DRAG_FRAME {
                // The next frame catches up, so a drag that stops still ends up exact.
                window.request_animation_frame();
                return Some(image.clone());
            }
        }
        let mut image = crop(&screen.image, screen.size.0, r);
        let (w, h) = image.dimensions();
        unisic_annotate::composite(&mut image, w, h, [r.left as f32, r.top as f32], screen.marks.items().iter().chain(current).chain(&editing));
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let image = Arc::new(RenderImage::new([Frame::new(image)]));
        if let Some((_, _, old)) = self.layer.replace((key, Instant::now(), image.clone())) {
            let _ = window.drop_image(old);
        }
        Some(image)
    }
}

#[cfg(test)]
mod tests {
    use super::type_width;

    #[test]
    fn digits_type_a_width() {
        let typed = |keys: &[u32]| keys.iter().fold(None, |t, &d| type_width(t, d));
        assert_eq!((typed(&[1]), typed(&[1, 3]), typed(&[6, 4]), typed(&[0]), typed(&[1, 0])), (Some(1), Some(13), Some(64), None, Some(10)));
        assert_eq!((typed(&[6, 5]), typed(&[1, 3, 2]), typed(&[0, 7])), (Some(5), Some(2), Some(7)), "past 64 a new number starts");
    }
}
