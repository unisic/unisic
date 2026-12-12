//! The drawing side the overlay and the editor share: the tool's options, the tool keys, the
//! marks dragged out with the pointer, and the cache of the layer that shows them.

use crate::{Action, Tool, Tools};
use gpui::{Keystroke, RenderImage, Window};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;
use unisic_annotate::{Annotations, Color, DEFAULT_COLOR, DEFAULT_WIDTH, GRIP_DISTANCE, HANDLE_REACH, HIGHLIGHT_COLOR, Head, Item, Mods, Point, SIZE, Shape};

/// What a press on the selection took hold of.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hold {
    Move,
    Handle(usize),
    Rotate,
}

/// The selection while it is dragged: the press, the marks as they were, and whether
/// anything changed yet.
struct Grab {
    hold: Hold,
    start: Point,
    originals: Vec<(usize, Item)>,
    changed: bool,
}

/// What the canvas draws around the selection: each mark's box as it stands, and for a
/// single mark its handles and rotation grip.
pub struct Chrome {
    pub outlines: Vec<[Point; 4]>,
    pub handles: Vec<Point>,
    pub grip: Option<Point>,
}

/// The custom colour popup: hue 0 to 360, saturation and value 0 to 1, and the hex digits
/// typed so far.
#[derive(Clone, PartialEq, Debug)]
pub struct Picker {
    pub hsv: [f32; 3],
    pub typed: String,
}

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
    /// Image pixels per screen pixel, so handles keep their reach on screen at any zoom.
    pub reach: f32,
    /// The mark being dragged out and where it was pressed.
    current: Option<(Point, Item)>,
    /// The text or callout being typed into, and the caret as a byte offset into its words.
    /// Not a mark until committed.
    editing: Option<(Item, usize)>,
    /// The marks the Edit tool selected, the last one the primary.
    selected: Vec<usize>,
    grab: Option<Grab>,
    /// The custom colour popup, while it is open.
    picker: Option<Picker>,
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
            reach: 1.,
            current: None,
            editing: None,
            selected: Vec::new(),
            grab: None,
            picker: None,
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
    /// its caret (a typed bar: drawn like the text, never committed).
    pub fn pending(&self) -> impl Iterator<Item = Item> {
        let editing = self.editing.clone().map(|(mut item, caret)| {
            item.shape.text_mut().map(|t| t.insert(caret, '|'));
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
        // The popup's own actions leave a text being typed alone.
        if !matches!(action, Action::Hsv(..) | Action::MoreColors) {
            self.edit_commit(marks, bounds);
        }
        self.typed = None;
        if !matches!(action, Action::Hsv(..) | Action::Color(_)) {
            self.close_picker();
        }
        match action {
            Action::MoreColors => self.picker = Some(Picker { hsv: crate::color::to_hsv(self.color()), typed: String::new() }),
            Action::Hsv(h, s, v) => {
                self.color = Some(crate::color::from_hsv([h, s, v]));
                self.picker = Some(Picker { hsv: [h, s, v], typed: String::new() });
            }
            Action::Pick(tool) => self.tools.pick(tool),
            Action::Shapes => self.tools.toggle_shapes(),
            Action::Undo => self.history(marks, Annotations::undo),
            Action::Redo => self.history(marks, Annotations::redo),
            Action::Color(c) => {
                self.color = Some([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
                if self.picker.is_some() {
                    self.picker = Some(Picker { hsv: crate::color::to_hsv(self.color()), typed: String::new() });
                }
            }
            Action::Width(w) => self.width = w,
            Action::SpotRound(round) => self.spot_round = round,
            Action::MeasureBox(boxed) => self.measure_box = boxed,
            Action::Head(head) => self.head = head,
            Action::Fill(fill) => self.fill = fill,
            Action::StepSize(size) => self.step_size = size,
        }
    }

    /// The popup's keys, Delete, the arrows and Ctrl+A on the selection, the width digits,
    /// undo and redo, and the tool shortcuts `letters` knows. Whether the key was taken.
    pub fn key<B: Clone>(&mut self, key: &Keystroke, letters: fn(&str) -> Option<Tool>, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let m = &key.modifiers;
        if self.picker_key(key) {
            return true;
        }
        if matches!(key.key.as_str(), "delete" | "backspace") && self.delete_selected(marks) {
            return true;
        }
        // The arrows nudge the selected marks: a pixel, ten with Shift.
        let step = if m.shift { 10. } else { 1. };
        let nudge = match key.key.as_str() {
            "left" => Some([-step, 0.]),
            "right" => Some([step, 0.]),
            "up" => Some([0., -step]),
            "down" => Some([0., step]),
            _ => None,
        };
        if let Some(d) = nudge.filter(|_| !m.control && !m.alt && !self.selection().is_empty()) {
            let items = marks.edit_all(true);
            for &i in &self.selected {
                items[i].move_by(d);
            }
            self.rev += 1;
            return true;
        }
        if key.key == "a" && m.control && !marks.is_empty() {
            self.act(Action::Pick(Tool::Edit), marks, bounds);
            self.selected = (0..marks.items().len()).collect();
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
            k if !m.modified() => letters(k).map(Action::Pick),
            _ => None,
        };
        action.inspect(|&a| self.act(a, marks, bounds)).is_some()
    }

    /// A key while a text is typed: Enter commits (Shift+Enter breaks the line), Escape
    /// drops what was typed, the arrows, Home and End move the caret, Backspace and Delete
    /// take a whole grapheme (an emoji with its modifiers, a letter with its accents),
    /// anything printable goes in at the caret. Every key is taken then, so a letter never
    /// switches the tool mid-word.
    // shortcut: plain key events, so no IME composition or dead keys and no selection;
    // give the canvas an input handler (unisic-kit's TextInput has one) when that is needed.
    pub fn edit_key<B: Clone>(&mut self, key: &Keystroke, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let Some((item, caret)) = &mut self.editing else { return false };
        let Some(text) = item.shape.text_mut() else { return false };
        let m = &key.modifiers;
        // The grapheme boundaries before and after the caret.
        let before = text[..*caret].grapheme_indices(true).next_back().map_or(0, |(i, _)| i);
        let after = text[*caret..].graphemes(true).next().map_or(*caret, |g| *caret + g.len());
        let (mut typed, mut commit) = (None, false);
        match key.key.as_str() {
            "escape" => {
                text.clear();
                (*caret, commit) = (0, true);
            }
            "enter" if !m.shift => commit = true,
            "enter" => typed = Some("\n"),
            "backspace" => {
                text.replace_range(before..*caret, "");
                *caret = before;
            }
            "delete" => _ = text.replace_range(*caret..after, ""),
            "left" => *caret = before,
            "right" => *caret = after,
            "home" => *caret = text[..*caret].rfind('\n').map_or(0, |i| i + 1),
            "end" => *caret = text[*caret..].find('\n').map_or(text.len(), |i| *caret + i),
            _ if !m.control && !m.platform => typed = key.key_char.as_deref(),
            _ => {}
        }
        if let Some(typed) = typed {
            self.edit_type(typed);
        }
        if commit {
            self.edit_commit(marks, bounds);
        }
        self.rev += 1;
        true
    }

    pub fn edit_type(&mut self, typed: &str) {
        if let Some((item, caret)) = &mut self.editing
            && let Some(text) = item.shape.text_mut()
        {
            text.insert_str(*caret, typed);
            *caret += typed.len();
            self.rev += 1;
        }
    }

    /// Turns what was typed into a mark: a callout grown around its words (kept even when
    /// empty, as a drawn bubble), a text only when it has any. Whether a text was open.
    pub fn edit_commit<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4]) -> bool {
        let Some((mut item, _)) = self.editing.take() else { return false };
        unisic_annotate::fit_callout(&mut item, bounds);
        marks.add(item);
        self.rev += 1;
        true
    }

    /// The Edit tool's selection; another tool keeps none.
    pub fn selection(&self) -> &[usize] {
        if self.tools.active == Tool::Edit { &self.selected } else { &[] }
    }

    /// Selects the topmost mark: the one just inserted.
    pub fn select_last<B: Clone>(&mut self, marks: &Annotations<B>) {
        self.selected = marks.items().len().checked_sub(1).into_iter().collect();
        self.rev += 1;
    }

    pub fn delete_selected<B: Clone>(&mut self, marks: &mut Annotations<B>) -> bool {
        let mut gone = self.selection().to_vec();
        if gone.is_empty() {
            return false;
        }
        // From the top down, so the places below stay what they were.
        gone.sort_unstable_by(|a, b| b.cmp(a));
        let items = marks.edit_all(true);
        gone.into_iter().filter(|&i| i < items.len()).collect::<Vec<_>>().into_iter().for_each(|i| _ = items.remove(i));
        self.selected.clear();
        self.rev += 1;
        true
    }

    /// What to draw around the selection.
    pub fn chrome<B: Clone>(&self, marks: &Annotations<B>) -> Option<Chrome> {
        let items: Vec<&Item> = self.selection().iter().filter_map(|&i| marks.items().get(i)).collect();
        let single = (items.len() == 1).then(|| items[0]);
        (!items.is_empty()).then(|| Chrome {
            outlines: items.iter().map(|i| i.outline()).collect(),
            handles: single.map(Item::handles).unwrap_or_default(),
            grip: single.and_then(|i| i.grip(GRIP_DISTANCE * self.reach)),
        })
    }

    fn history<B: Clone>(&mut self, marks: &mut Annotations<B>, step: fn(&mut Annotations<B>) -> bool) {
        // The marks an undo brings back are not the ones the selection counted.
        self.selected.clear();
        if step(marks) {
            self.rev += 1;
        }
    }

    /// With a drawing tool, a press starts a mark (also outside `bounds`, as in
    /// AnnotationCanvas; only the part inside is kept). `pixel` is the picture's colour at a
    /// point, for the eyedropper. Whether the press was taken.
    pub fn press<B: Clone>(&mut self, marks: &mut Annotations<B>, bounds: [f32; 4], p: Point, mods: Mods, pixel: impl Fn(Point) -> Option<Color>) -> bool {
        self.typed = None;
        self.close_picker();
        // A click away from the text being typed ends it, and only that.
        if self.edit_commit(marks, bounds) {
            return true;
        }
        let tool = self.tools.active;
        if matches!(tool, Tool::Select | Tool::Crop) {
            return false;
        }
        if tool == Tool::Edit {
            // The grip or a handle of a single selected mark first, then whichever mark is
            // under the pointer: Shift adds it to the selection or takes it out, a press on
            // one of several keeps them all (to move together), on nothing deselects.
            let (items, reach) = (marks.items(), HANDLE_REACH * self.reach);
            let single = match self.selected[..] {
                [i] => items.get(i),
                _ => None,
            };
            let on_grip = single.and_then(|i| i.grip(GRIP_DISTANCE * self.reach)).is_some_and(|g| (g[0] - p[0]).hypot(g[1] - p[1]) <= reach);
            let hold = match single.and_then(|i| i.handle_at(p, reach)) {
                _ if on_grip => Hold::Rotate,
                Some(h) => Hold::Handle(h),
                None => Hold::Move,
            };
            if hold == Hold::Move {
                match (marks.hit(p), mods.shift) {
                    (Some(i), true) => match self.selected.iter().position(|&s| s == i) {
                        Some(at) => _ = self.selected.remove(at),
                        None => self.selected.push(i),
                    },
                    (Some(i), false) if !self.selected.contains(&i) => self.selected = vec![i],
                    (Some(_), false) => {}
                    (None, true) => {}
                    (None, false) => self.selected.clear(),
                }
            }
            let originals: Vec<(usize, Item)> = self.selected.iter().filter_map(|&i| Some((i, items.get(i)?.clone()))).collect();
            self.grab = (!originals.is_empty()).then_some(Grab { hold, start: p, originals, changed: false });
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
                self.editing = Some((Item::new(Shape::Text { at: p, text: String::new() }, color, self.width), 0));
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
        if let Some(grab) = &mut self.grab {
            // From the marks as they were, so a box dragged through itself flips and comes back.
            let items = marks.edit_all(!grab.changed);
            for (i, original) in &grab.originals {
                let mut item = original.clone();
                match grab.hold {
                    Hold::Handle(h) => item.resize(h, p),
                    Hold::Rotate => item.rotate_to(p, mods.shift),
                    Hold::Move => item.move_by([p[0] - grab.start[0], p[1] - grab.start[1]]),
                }
                if let Some(mark) = items.get_mut(*i) {
                    *mark = item;
                }
            }
            grab.changed = true;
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
            self.editing = Some((item, 0));
        } else {
            marks.add(item);
        }
        self.rev += 1;
        true
    }
}

impl Drawing {
    pub fn picker(&self) -> Option<&Picker> {
        self.picker.as_ref()
    }

    /// Closes the colour popup; the colour it leaves joins the recent ones.
    pub fn close_picker(&mut self) {
        if self.picker.take().is_some() {
            crate::color::remember(self.color());
        }
    }

    /// A key while the popup is open: hex digits type a colour (applied at six), Backspace
    /// takes one back, Enter and Escape close. Every key is taken then.
    fn picker_key(&mut self, key: &Keystroke) -> bool {
        let Some(picker) = &mut self.picker else { return false };
        match key.key.as_str() {
            "escape" | "enter" => self.close_picker(),
            "backspace" => _ = picker.typed.pop(),
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_hexdigit() && !key.modifiers.modified() => {
                if picker.typed.len() == 6 {
                    picker.typed.clear();
                }
                picker.typed.push_str(&k.to_ascii_uppercase());
                if let (6, Ok(c)) = (picker.typed.len(), u32::from_str_radix(&picker.typed, 16)) {
                    let typed = std::mem::take(&mut picker.typed);
                    self.color = Some([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
                    self.picker = Some(Picker { hsv: crate::color::to_hsv(self.color()), typed });
                }
            }
            _ => {}
        }
        true
    }
}

/// Paints the selection's chrome: each mark's outline as it stands (turned with it), and
/// for a single mark its round handles and the rotation grip on a stalk. `to` maps image
/// pixels to the window's. Never part of the saved picture.
pub fn paint_chrome(chrome: &Chrome, to: impl Fn(Point) -> gpui::Point<gpui::Pixels>, window: &mut gpui::Window) {
    use gpui::{BorderStyle, Bounds, PathBuilder, px, quad, rgb, size};
    use unisic_kit::theme::{ACCENT, PRIMARY};
    let line = |from: Point, to_: Point, window: &mut gpui::Window| {
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(to(from));
        path.line_to(to(to_));
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(ACCENT));
        }
    };
    for o in &chrome.outlines {
        for i in 0..4 {
            line(o[i], o[(i + 1) % 4], window);
        }
    }
    let dot = |p: Point, window: &mut gpui::Window| {
        let (c, d) = (to(p), px(11.));
        let at = Bounds::new(gpui::point(c.x - d / 2., c.y - d / 2.), size(d, d));
        window.paint_quad(quad(at, d / 2., rgb(ACCENT), px(1.), rgb(PRIMARY), BorderStyle::Solid));
    };
    if let (Some(grip), [o, ..]) = (chrome.grip, &chrome.outlines[..]) {
        line([(o[0][0] + o[1][0]) / 2., (o[0][1] + o[1][1]) / 2.], grip, window);
        dot(grip, window);
    }
    chrome.handles.iter().for_each(|&h| dot(h, window));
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
        let m = Mods::default();
        assert!(!d.press(&mut marks, b, [5., 5.], m, none), "Select leaves the press to the caller");
        d.act(Action::Pick(Tool::Rect), &mut marks, b);
        assert!(d.press(&mut marks, b, [10., 10.], m, none) && d.move_to(&mut marks, b, [60., 40.], true, Mods::default()));
        assert!(d.dragging() && d.pending().count() == 1 && marks.is_empty());
        d.release(&mut marks, b, [60., 40.], Mods::default());
        assert_eq!(marks.items()[0].shape, Shape::Rect([10., 10.], [60., 40.]));

        d.act(Action::Pick(Tool::Edit), &mut marks, b);
        d.press(&mut marks, b, [10., 20.], m, none);
        d.move_to(&mut marks, b, [15., 30.], true, Mods::default());
        d.release(&mut marks, b, [15., 30.], Mods::default());
        assert_eq!(marks.items()[0].shape, Shape::Rect([15., 20.], [65., 50.]));
        assert!(d.chrome(&marks).is_some() && d.delete_selected(&mut marks) && marks.is_empty());

        d.act(Action::Pick(Tool::Eyedropper), &mut marks, b);
        d.press(&mut marks, b, [1., 1.], m, |_| Some([1, 2, 3, 255]));
        assert_eq!(d.color(), [1, 2, 3, 255]);
    }

    fn key(k: &str) -> Keystroke {
        Keystroke { key: k.into(), ..Default::default() }
    }

    #[test]
    fn shift_selects_several_and_they_move_and_go_together() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let (none, m, shift) = (|_| None, Mods::default(), Mods { shift: true, ..Default::default() });
        for x in [10., 60., 110.] {
            marks.add(Item::new(Shape::Rect([x, 10.], [x + 30., 40.]), DEFAULT_COLOR, 4.));
        }
        d.act(Action::Pick(Tool::Edit), &mut marks, b);
        d.press(&mut marks, b, [10., 20.], m, none);
        d.release(&mut marks, b, [10., 20.], m);
        let one = d.chrome(&marks).unwrap();
        assert_eq!((one.outlines.len(), one.handles.len(), one.grip), (1, 8, Some([25., 10. - GRIP_DISTANCE])));
        d.press(&mut marks, b, [110., 20.], shift, none);
        d.release(&mut marks, b, [110., 20.], shift);
        let two = d.chrome(&marks).unwrap();
        assert!(two.outlines.len() == 2 && two.handles.is_empty() && two.grip.is_none(), "several: outlines only");
        // A drag on one of them moves both and leaves the third.
        d.press(&mut marks, b, [10., 20.], m, none);
        d.move_to(&mut marks, b, [10., 70.], true, m);
        d.release(&mut marks, b, [10., 70.], m);
        let tops: Vec<f32> = marks.items().iter().map(|i| i.bounds()[1]).collect();
        assert_eq!(tops, [60., 10., 60.]);
        assert!(d.key(&key("right"), Tool::for_key, &mut marks, b));
        assert_eq!(marks.items()[2].bounds()[0], 111.);
        // Shift on a selected one takes it out; Delete then removes the other only.
        d.press(&mut marks, b, [11., 70.], shift, none);
        d.release(&mut marks, b, [11., 70.], shift);
        assert!(d.delete_selected(&mut marks));
        assert_eq!(marks.items().iter().map(|i| i.bounds()[0]).collect::<Vec<_>>(), [11., 60.]);
        let all = Keystroke { modifiers: gpui::Modifiers { control: true, ..Default::default() }, ..key("a") };
        assert!(d.key(&all, Tool::for_key, &mut marks, b) && d.selection() == [0, 1]);
    }

    #[test]
    fn the_grip_turns_a_box() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        let (none, m) = (|_| None, Mods::default());
        marks.add(Item::new(Shape::Rect([50., 90.], [150., 110.]), DEFAULT_COLOR, 4.));
        d.act(Action::Pick(Tool::Edit), &mut marks, b);
        d.press(&mut marks, b, [50., 100.], m, none);
        d.release(&mut marks, b, [50., 100.], m);
        let grip = d.chrome(&marks).unwrap().grip.unwrap();
        d.press(&mut marks, b, grip, m, none);
        d.move_to(&mut marks, b, [180., 100.], true, m);
        d.release(&mut marks, b, [180., 100.], m);
        assert_eq!(marks.items()[0].angle, 90.);
        assert!(marks.undo() && marks.items()[0].angle == 0., "one undo step");
    }

    #[test]
    fn the_caret_steps_over_whole_graphemes() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 400., 400.]);
        d.act(Action::Pick(Tool::Text), &mut marks, b);
        d.press(&mut marks, b, [10., 10.], Mods::default(), |_| None);
        // A family emoji (five scalars joined), then e with a combining acute.
        d.edit_type("a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}e\u{301}");
        assert!(d.edit_key(&key("backspace"), &mut marks, b));
        d.edit_key(&key("left"), &mut marks, b);
        d.edit_type("b");
        d.edit_key(&key("right"), &mut marks, b);
        d.edit_key(&key("backspace"), &mut marks, b);
        d.edit_key(&key("home"), &mut marks, b);
        d.edit_key(&key("delete"), &mut marks, b);
        d.edit_type("x");
        d.edit_key(&key("end"), &mut marks, b);
        d.edit_type("!");
        assert!(d.edit_key(&key("enter"), &mut marks, b));
        assert_eq!(marks.items()[0].shape, Shape::Text { at: [10., 10.], text: "xb!".into() });
    }

    #[test]
    fn the_popup_types_a_hex_and_its_colour_becomes_recent() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 200., 200.]);
        d.act(Action::Pick(Tool::Rect), &mut marks, b);
        d.act(Action::MoreColors, &mut marks, b);
        for k in ["1", "2", "a", "b", "c", "d"] {
            assert!(d.key(&key(k), Tool::for_key, &mut marks, b), "the popup takes every key");
        }
        assert_eq!((d.color(), d.tools.active), ([0x12, 0xAB, 0xCD, 255], Tool::Rect));
        d.act(Action::Hsv(120., 1., 1.), &mut marks, b);
        assert!(d.picker().is_some() && d.color() == [0, 255, 0, 255]);
        d.key(&key("escape"), Tool::for_key, &mut marks, b);
        assert!(d.picker().is_none() && crate::color::recent().contains(&0x00FF00));
    }
}
