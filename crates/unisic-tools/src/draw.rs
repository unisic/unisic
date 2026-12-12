//! The drawing side the overlay and the editor share: the tool's options, the tool keys, the
//! marks dragged out with the pointer, and the cache of the layer that shows them.

use crate::{Action, Tool, Tools};
use gpui::{Keystroke, RenderImage, Window};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use unisic_annotate::{Annotations, Color, DEFAULT_COLOR, DEFAULT_WIDTH, HIGHLIGHT_COLOR, Head, Item, Mods, Point, SIZE, Shape};

pub struct Drawing {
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
    /// The mark being dragged out and where it was pressed.
    current: Option<(Point, Item)>,
    /// The text or callout being typed into. Not a mark until committed.
    editing: Option<Item>,
    /// The mark the Edit tool selected: its place among the marks.
    selected: Option<usize>,
    /// The selected mark while it is dragged: the handle (None moves the mark), the press,
    /// the mark as it was, and whether it changed yet.
    grab: Option<(Option<usize>, Point, Item, bool)>,
    /// Bumped on every change to the marks, so whoever shows them knows its layer is stale.
    rev: u64,
}

impl Default for Drawing {
    fn default() -> Self {
        Drawing {
            tools: Tools::default(),
            color: None,
            width: DEFAULT_WIDTH,
            spot_round: false,
            measure_box: false,
            head: Head::Filled,
            fill: false,
            step_size: SIZE,
            typed: None,
            current: None,
            editing: None,
            selected: None,
            grab: None,
            rev: 0,
        }
    }
}

/// A digit typed with a tool that has a width: it goes on the number being typed while
/// that stays a width (1 to 64), else it starts a new one.
fn type_width(typed: Option<u32>, digit: u32) -> Option<u32> {
    let v = typed.map_or(digit, |t| t * 10 + digit);
    Some(if v > 64 { digit } else { v }).filter(|&v| v > 0)
}

/// A drag remakes the layer at most this often (30 a second); pointer moves in between
/// show the last one.
const DRAG_FRAME: Duration = Duration::from_millis(33);

/// The last picture of the marks, with what it was made for and when.
pub struct Layer<K>(Option<(K, Instant, Arc<RenderImage>)>);

impl<K> Default for Layer<K> {
    fn default() -> Self {
        Layer(None)
    }
}

impl<K: PartialEq> Layer<K> {
    pub fn clear(&mut self, window: &mut Window) {
        if let Some((_, _, old)) = self.0.take() {
            let _ = window.drop_image(old);
        }
    }

    /// The layer for `key`, from `make` (RGBA) unless the last one still stands. While
    /// `dragging`, a layer `same` says is for the same place is kept for a frame.
    // shortcut: remakes the whole layer, at most 30 times a second during a drag; redraw
    // only the dragged item's bounds if a full 4K picture still lags.
    pub fn get(&mut self, key: K, dragging: bool, same: impl Fn(&K, &K) -> bool, window: &mut Window, make: impl FnOnce() -> image::RgbaImage) -> Arc<RenderImage> {
        if let Some((k, made, image)) = &self.0 {
            if *k == key {
                return image.clone();
            }
            if dragging && same(k, &key) && made.elapsed() < DRAG_FRAME {
                // The next frame catches up, so a drag that stops still ends up exact.
                window.request_animation_frame();
                return image.clone();
            }
        }
        let mut image = make();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
        }
        let image = Arc::new(RenderImage::new([image::Frame::new(image)]));
        if let Some((_, _, old)) = self.0.replace((key, Instant::now(), image.clone())) {
            let _ = window.drop_image(old);
        }
        image
    }
}

impl Drawing {
    pub fn color(&self) -> Color {
        self.color.unwrap_or(if self.tools.active == Tool::Highlight { HIGHLIGHT_COLOR } else { DEFAULT_COLOR })
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Whether the pointer is drawing or moving a mark right now.
    pub fn dragging(&self) -> bool {
        self.current.is_some() || self.grab.is_some()
    }

    /// What goes over the marks: the one being dragged out, and the text being typed with
    /// its caret (a typed bar at the end: drawn like the text, never committed).
    pub fn pending(&self) -> impl Iterator<Item = Item> {
        let editing = self.editing.clone().map(|mut item| {
            item.shape.text_mut().map(|t| t.push('|'));
            item
        });
        self.current.as_ref().map(|(_, item)| item.clone()).into_iter().chain(editing)
    }

    pub fn has_pending(&self) -> bool {
        self.current.is_some() || self.editing.is_some()
    }

    /// `bounds` (left, top, right, bottom) is where marks may go: the overlay's selection,
    /// the editor's whole picture.
    pub fn act<B: Clone>(&mut self, action: Action, marks: &mut Annotations<B>, bounds: [f32; 4]) {
        self.edit_commit(marks, bounds);
        self.typed = None;
        match action {
            Action::Pick(tool) => self.tools.pick(tool),
            Action::Shapes => self.tools.toggle_shapes(),
            Action::Undo => self.history(marks, Annotations::undo),
            Action::Redo => self.history(marks, Annotations::redo),
            Action::Color(c) => self.color = Some([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]),
            Action::Width(w) => self.width = w,
            Action::SpotRound(round) => self.spot_round = round,
            Action::MeasureBox(boxed) => self.measure_box = boxed,
            Action::Head(head) => self.head = head,
            Action::Fill(fill) => self.fill = fill,
            Action::StepSize(size) => self.step_size = size,
        }
    }

    /// Delete, the width digits, undo and redo, and with `letters` the tool shortcuts.
    /// The action the key stands for, when it is not handled here already.
    pub fn key<B: Clone>(&mut self, key: &Keystroke, letters: bool, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let m = &key.modifiers;
        if matches!(key.key.as_str(), "delete" | "backspace") && self.delete_selected(marks) {
            return true;
        }
        // shortcut: the digits are the width field, as there is no text field on the overlay
        // to type it in; replace with an editable combo when the kit has one.
        if !m.modified()
            && self.tools.active.has_width()
            && let Some(digit) = key.key.parse::<u32>().ok().filter(|d| *d < 10)
        {
            self.typed = type_width(self.typed, digit);
            self.width = self.typed.map_or(self.width, |w| w as f32);
            return true;
        }
        let action = match key.key.as_str() {
            "z" if m.control => Some(if m.shift { Action::Redo } else { Action::Undo }),
            "y" if m.control => Some(Action::Redo),
            k if !m.modified() && letters => Tool::for_key(k).map(Action::Pick),
            _ => None,
        };
        action.inspect(|&a| self.act(a, marks, bounds)).is_some()
    }

    /// A key while a text is typed: Enter commits (Shift+Enter breaks the line), Escape
    /// drops what was typed, Backspace takes a character back, anything printable goes in.
    /// Every key is taken then, so a letter never switches the tool mid-word.
    // shortcut: plain key events, so no IME composition or dead keys and no caret movement;
    // give the canvas an input handler (unisic-kit's TextInput has one) when that is needed.
    pub fn edit_key<B: Clone>(&mut self, key: &Keystroke, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let Some(item) = &mut self.editing else { return false };
        let m = &key.modifiers;
        match key.key.as_str() {
            "escape" => {
                item.shape.text_mut().map(String::clear);
                self.edit_commit(marks, bounds);
            }
            "enter" if !m.shift => _ = self.edit_commit(marks, bounds),
            "enter" => self.edit_type("\n"),
            "backspace" => {
                item.shape.text_mut().map(String::pop);
                self.rev += 1;
            }
            _ if !m.control && !m.platform => self.edit_type(key.key_char.as_deref().unwrap_or_default()),
            _ => {}
        }
        true
    }

    pub fn edit_type(&mut self, typed: &str) {
        if let Some(text) = self.editing.as_mut().and_then(|item| item.shape.text_mut()) {
            text.push_str(typed);
            self.rev += 1;
        }
    }

    /// Turns what was typed into a mark: a callout grown around its words (kept even when
    /// empty, as a drawn bubble), a text only when it has any. Whether a text was open.
    pub fn edit_commit<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let Some(mut item) = self.editing.take() else { return false };
        unisic_annotate::fit_callout(&mut item, bounds);
        marks.add(item);
        self.rev += 1;
        true
    }

    /// The Edit tool's selection; another tool keeps none.
    fn selected(&self) -> Option<usize> {
        self.selected.filter(|_| self.tools.active == Tool::Edit)
    }

    pub fn delete_selected<B: Clone>(&mut self, marks: &mut Annotations<B>) -> bool {
        let Some(i) = self.selected() else { return false };
        marks.remove(i);
        self.selected = None;
        self.rev += 1;
        true
    }

    /// The selected mark's box and handles, for the canvas to outline.
    pub fn chrome<B: Clone>(&self, marks: &Annotations<B>) -> Option<([f32; 4], Vec<Point>)> {
        let item = marks.items().get(self.selected()?)?;
        Some((item.bounds(), item.handles()))
    }

    fn history<B: Clone>(&mut self, marks: &mut Annotations<B>, step: fn(&mut Annotations<B>) -> bool) {
        // The marks an undo brings back are not the ones the selection counted.
        self.selected = None;
        if step(marks) {
            self.rev += 1;
        }
    }

    /// With a drawing tool, a press starts a mark (also outside `bounds`, as in
    /// AnnotationCanvas; only the part inside is kept). `pixel` is the picture's colour at a
    /// point, for the eyedropper. Whether the press was taken.
    pub fn press<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point, pixel: impl Fn(Point) -> Option<Color>) -> bool {
        self.typed = None;
        // A click away from the text being typed ends it, and only that.
        if self.edit_commit(marks, bounds) {
            return true;
        }
        let tool = self.tools.active;
        if tool == Tool::Select {
            return false;
        }
        if tool == Tool::Edit {
            // A handle of the selected mark first, then whichever mark is under the pointer;
            // a press on nothing deselects.
            let items = marks.items();
            let handle = self.selected.and_then(|i| items.get(i)?.handle_at(p, unisic_annotate::HANDLE_REACH));
            let hit = if handle.is_some() { self.selected } else { marks.hit(p) };
            self.selected = hit;
            self.grab = hit.map(|i| (handle, p, items[i].clone(), false));
            return true;
        }
        let color = self.color();
        let shape = match tool {
            Tool::Pen => Shape::Pen(vec![p]),
            Tool::Highlight => Shape::Highlight(vec![p]),
            Tool::Line => Shape::Line(p, p),
            Tool::Arrow => Shape::Arrow(p, p),
            Tool::Rect => Shape::Rect(p, p),
            Tool::Ellipse => Shape::Ellipse(p, p),
            Tool::Blur => Shape::Blur(p, p),
            Tool::Pixelate => Shape::Pixelate(p, p),
            Tool::Spotlight => Shape::Spotlight { a: p, b: p, round: self.spot_round },
            Tool::Magnify => Shape::Magnify { a: p, b: p, src: None },
            Tool::Measure => Shape::Measure { a: p, b: p, boxed: self.measure_box },
            Tool::SmartErase => Shape::Erase(p, p),
            Tool::Eyedropper => {
                // The pixel under the pointer becomes the colour every tool draws with.
                self.color = pixel(p).or(self.color);
                return true;
            }
            Tool::Callout => Shape::Callout { a: p, b: p, text: String::new() },
            Tool::Text => {
                self.editing = Some(Item::new(Shape::Text { at: p, text: String::new() }, color, self.width));
                self.rev += 1;
                return true;
            }
            Tool::Step => Shape::Step { at: p, n: marks.next_step(), source: Some(p) },
            _ => return true,
        };
        let width = if tool == Tool::Step { 2. } else { self.width };
        let mut item = Item::new(shape, color, width);
        (item.fill, item.head) = (self.fill && tool.has_fill(), self.head);
        if tool == Tool::Step {
            item.size = self.step_size;
        }
        self.current = Some((p, item));
        self.rev += 1;
        true
    }

    /// Drags the mark being drawn to `p`; with the button up, the release was missed
    /// (outside the window) and this is it. Whether a mark was being drawn.
    pub fn move_to<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point, held: bool, mods: Mods) -> bool {
        if !held && self.grab.take().is_some() {
            return true;
        }
        if let (Some((handle, start, original, changed)), Some(i)) = (&mut self.grab, self.selected) {
            // From the mark as it was, so a box dragged through itself flips and comes back.
            let mut item = original.clone();
            match handle {
                Some(h) => item.resize(*h, p),
                None => item.move_by([p[0] - start[0], p[1] - start[1]]),
            }
            if let Some(mark) = marks.edit(i, !*changed) {
                *mark = item;
            }
            *changed = true;
            self.rev += 1;
            return true;
        }
        match &mut self.current {
            None => return false,
            Some((start, item)) if held => item.drag_to(*start, p, mods),
            Some(_) => return self.release(marks, bounds, p, mods),
        }
        self.rev += 1;
        true
    }

    pub fn release<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point, mods: Mods) -> bool {
        if self.grab.take().is_some() {
            return true;
        }
        let Some((start, mut item)) = self.current.take() else { return false };
        item.release_at(start, p, mods);
        item.place(bounds);
        let tiny = item.is_tiny();
        if let Shape::Callout { a, b, .. } = &mut item.shape {
            // A click gives the default bubble; either way its words are typed next.
            if tiny {
                (*a, *b) = unisic_annotate::callout_at(start, item.width, item.size, bounds);
            }
            self.editing = Some(item);
        } else {
            marks.add(item);
        }
        self.rev += 1;
        true
    }
}

pub fn mods(m: &gpui::Modifiers) -> Mods {
    Mods { shift: m.shift, alt: m.alt }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_type_a_width() {
        let typed = |keys: &[u32]| keys.iter().fold(None, |t, &d| type_width(t, d));
        assert_eq!((typed(&[1]), typed(&[1, 3]), typed(&[6, 4]), typed(&[0]), typed(&[1, 0])), (Some(1), Some(13), Some(64), None, Some(10)));
        assert_eq!((typed(&[6, 5]), typed(&[1, 3, 2]), typed(&[0, 7])), (Some(5), Some(2), Some(7)), "past 64 a new number starts");
    }

    #[test]
    fn a_drag_becomes_a_mark_and_the_edit_tool_moves_it() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let none = |_| None;
        assert!(!d.press(&mut marks, b, [5., 5.], none), "Select leaves the press to the caller");
        d.act(Action::Pick(Tool::Rect), &mut marks, b);
        assert!(d.press(&mut marks, b, [10., 10.], none) && d.move_to(&mut marks, b, [60., 40.], true, Mods::default()));
        assert!(d.dragging() && d.pending().count() == 1 && marks.is_empty());
        d.release(&mut marks, b, [60., 40.], Mods::default());
        assert_eq!(marks.items()[0].shape, Shape::Rect([10., 10.], [60., 40.]));

        d.act(Action::Pick(Tool::Edit), &mut marks, b);
        d.press(&mut marks, b, [10., 20.], none);
        d.move_to(&mut marks, b, [15., 30.], true, Mods::default());
        d.release(&mut marks, b, [15., 30.], Mods::default());
        assert_eq!(marks.items()[0].shape, Shape::Rect([15., 20.], [65., 50.]));
        assert!(d.chrome(&marks).is_some() && d.delete_selected(&mut marks) && marks.is_empty());

        d.act(Action::Pick(Tool::Eyedropper), &mut marks, b);
        d.press(&mut marks, b, [1., 1.], |_| Some([1, 2, 3, 255]));
        assert_eq!(d.color(), [1, 2, 3, 255]);
    }
}
