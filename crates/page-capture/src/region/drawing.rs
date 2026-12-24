//! The overlay's drawing side: the shared drawing (unisic-tools) pointed at the screen that
//! holds the selection (or the pointer, with capture on release), and the layer that shows
//! its marks there.

use super::{
    Overlay, Session, crop,
    toolbar::{self, Action},
};
use crate::selection::Rect;
use gpui::{AnyElement, App, Context, Keystroke, RenderImage, Window};
use unisic_kit::settings;
use unisic_tools::props;
use std::sync::Arc;
use unisic_annotate::{Mods, Point};
pub(super) use unisic_tools::draw::mods;

/// The overlay's last layer: made for a drawing's rev and a selection.
pub(super) type Layer = unisic_tools::Layer<(Option<u64>, u64, Rect)>;

/// Where the layer goes and the layer, then the same for the marks a drag changes; both
/// places in image pixels.
type Shown = ([f32; 4], Arc<RenderImage>, Option<([f32; 4], Arc<RenderImage>)>);

impl Session {
    /// The one screen that takes marks: the one holding the selection, or `early` before
    /// there is one. None takes any on a span.
    pub(super) fn drawn(&self) -> Option<usize> {
        if self.span.is_some() {
            return None;
        }
        self.screens.iter().position(|s| s.selection.exists()).or(self.early)
    }

    /// Where on screen `index` marks go and show: its selection, or with `early` all of it
    /// until the selection is made. All of it under a span too, so that a drag that changes
    /// the span does not remake the layer.
    pub(super) fn area(&self, index: usize) -> Option<Rect> {
        let selection = &self.screens[index].selection;
        if self.part(index).is_some() || self.early.is_some() && (!selection.exists() || selection.start().is_some()) {
            return Some(selection.whole());
        }
        selection.exists().then_some(selection.rect)
    }

    /// The drawing, the marks it works on and where they may go.
    pub(super) fn canvas(&mut self) -> Option<(&mut unisic_tools::Drawing, &mut unisic_annotate::Annotations, [f32; 4])> {
        let i = self.drawn()?;
        let area = bounds(self.area(i)?);
        Some((&mut self.drawing, &mut self.screens[i].marks, area))
    }

    /// The pointer is on overlay `index`. Capture on release leaves no time to draw on a
    /// selection, so there the tools work before it, on the pointer's screen. Not in the
    /// middle of a drag or a text.
    pub(super) fn draw_here(&mut self, index: usize, cx: &mut Context<Self>) {
        let busy = self.drawing.dragging() || self.drawing.editing() || self.screens.iter().any(|s| s.selection.dragging());
        if self.early == Some(index) || busy || !self.purpose.tools() || !settings::flag(cx, "captureOnRelease") {
            return;
        }
        if !self.screens.iter().any(|s| s.selection.exists()) {
            self.draw_on(index);
        }
        self.early = Some(index);
        cx.notify();
    }

    /// Before the drawing goes to screen `index`: what is typed or selected on another one is
    /// let go, as the selected marks are places in that screen's marks.
    pub(super) fn draw_on(&mut self, index: usize) {
        if self.drawn() != Some(index) {
            self.edit_commit();
            self.deselect();
        }
    }

    pub(super) fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Draw(a) => {
                // A hidden shape is not the one the Shapes chip goes back to.
                let hidden = settings::text(cx, "hiddenTools");
                if a == props::Action::Shapes && !unisic_tools::shapes(&hidden).any(|t| t == self.drawing.tools.shape) {
                    self.drawing.tools.shape = unisic_tools::shapes(&hidden).next().unwrap_or(self.drawing.tools.shape);
                }
                if let Some((drawing, marks, area)) = self.canvas() {
                    drawing.act(a, marks, area);
                }
            }
            Action::Confirm => return self.confirm(cx),
            Action::Scroll => return self.scroll_instead(cx),
            Action::ReadText => {
                cx.set_global(super::ReadTextAsked(true));
                return self.confirm(cx);
            }
            Action::Cancel => return self.finish(Ok(None), cx),
            Action::Delete => _ = self.delete_selected(),
            Action::Sound(name) => settings::toggle(cx, name),
        }
        cx.notify();
    }

    /// The tool letters, once there is somewhere to draw (before it, a tool would leave the
    /// user unable to select), and undo/redo. Whether the key was taken.
    pub(super) fn tool_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let taken = self.purpose.tools()
            && self.canvas().is_some_and(|(drawing, marks, area)| drawing.key(key, unisic_tools::Tool::for_key, marks, area));
        if taken {
            cx.notify();
        }
        taken
    }

    pub(super) fn edit_key(&mut self, key: &Keystroke) -> bool {
        self.canvas().is_some_and(|(drawing, marks, area)| drawing.edit_key(key, marks, area))
    }

    pub(super) fn edit_commit(&mut self) -> bool {
        self.canvas().is_some_and(|(drawing, marks, area)| drawing.edit_commit(marks, area))
    }

    pub(super) fn delete_selected(&mut self) -> bool {
        self.canvas().is_some_and(|(drawing, marks, _)| drawing.delete_selected(marks))
    }

    /// The secondary button on a mark shown at overlay `index` deletes it, one undo step.
    /// `reach`: image pixels per logical one. Whether it did.
    pub(super) fn delete_at(&mut self, index: usize, p: (f64, f64), reach: f32) -> bool {
        if self.drawn() != Some(index) || self.drawing.dragging() || !self.area(index).is_some_and(|r| r.contains(p)) {
            return false;
        }
        self.edit_commit();
        self.drawing.reach = reach;
        let marks = &mut self.screens[index].marks;
        let Some(mark) = self.drawing.mark_at(marks, at(p)) else { return false };
        // The mark just drawn is let go first, or its options would stay for the next one.
        self.drawing.select(marks, None);
        self.drawing.select(marks, Some(mark));
        self.drawing.delete_selected(marks)
    }

    /// The selected marks' boxes, handles and grip on screen `index`, for the overlay to outline.
    pub(super) fn chrome(&self, index: usize) -> Option<unisic_tools::Chrome> {
        self.drawing.chrome(&self.screens.get(index).filter(|_| self.drawn() == Some(index))?.marks)
    }

    /// With a drawing tool, a press on the screen being drawn on starts a mark and a press on
    /// any other does nothing. With none, it goes to the selection. Whether it was taken.
    pub(super) fn draw_press(&mut self, index: usize, p: (f64, f64), mods: Mods) -> bool {
        let tool = self.drawing_tool();
        if self.drawn() != Some(index) || !(tool || self.screens[index].selection.exists()) {
            let typed = self.edit_commit();
            if !tool {
                self.deselect();
            }
            return typed || tool;
        }
        let screen = &self.screens[index];
        let (image, width) = (screen.image.clone(), screen.size.0 as usize);
        let Some((drawing, marks, area)) = self.canvas() else { return false };
        drawing.press(marks, area, at(p), mods, |p| {
            let (x, y) = (p[0].floor() as usize, p[1].floor() as usize);
            let i = (y * width + x) * 4;
            let &[b, g, r, _] = image.as_bytes(0).filter(|_| x < width)?.get(i..i + 4)?.as_array()?;
            Some([r, g, b, 255])
        })
    }

    pub(super) fn draw_move(&mut self, p: (f64, f64), held: bool, mods: Mods) -> bool {
        self.canvas().is_some_and(|(drawing, marks, area)| drawing.move_to(marks, area, at(p), held, mods))
    }

    /// The handle, grip or mark the pointer is over on the screen being drawn on.
    pub(super) fn draw_over(&self, p: (f64, f64)) -> Option<unisic_tools::Over> {
        self.drawing.over(&self.screens[self.drawn()?].marks, at(p))
    }

    pub(super) fn draw_release(&mut self, p: (f64, f64), mods: Mods) -> bool {
        self.canvas().is_some_and(|(drawing, marks, area)| drawing.release(marks, area, at(p), mods))
    }

    pub(super) fn drawing_tool(&self) -> bool {
        self.drawing.tools.active != unisic_tools::Tool::Select
    }
}

fn bounds(r: Rect) -> [f32; 4] {
    [r.left, r.top, r.right, r.bottom].map(|v| v as f32)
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
        let props = unisic_tools::tools::context_props(s.drawing.tools.active, s.drawing.selected_tool(marks));
        let (hidden, position) = (settings::text(cx, "hiddenTools"), settings::text(cx, "overlayToolbarPosition"));
        let state = toolbar::State {
            drawing: &s.drawing,
            props,
            fonts: unisic_tools::props::fonts(cx),
            can_undo: marks.can_undo(),
            can_redo: marks.can_redo(),
            scroll: !s.purpose.tools() || s.span.is_some(),
            confirm: s.purpose.confirm(),
            can_scroll: s.scroll_ok,
            read_text: s.purpose == super::Purpose::Shot,
            sound: toolbar::sound(s.purpose, cx).is_some(),
            icon: unisic_tools::props::OVERLAY_ICON,
            icons: unisic_tools::tools::Icons::read(cx),
            hidden: &hidden,
            position: &position,
            bars: &self.bars,
        };
        let session = self.session.clone();
        toolbar::toolbar(sel, (f32::from(view.width), f32::from(view.height)), state, window, move |a, _, cx| {
            session.update(cx, |s, cx| s.act(a, cx))
        })
    }

    /// The `area` with the marks burned in, laid over the frozen image, so the overlay
    /// shows exactly what confirm saves. Remade when the marks or the area change.
    /// During a drag, the layer leaves out the marks it changes: they come on their own
    /// over their own area (in screen pixels), see `Drawing::live`.
    pub(super) fn layer(&mut self, window: &mut Window, cx: &App) -> Option<Shown> {
        let s = self.session.read(cx);
        let screen = &s.screens[self.index];
        let drawn = s.drawn() == Some(self.index);
        let Some(r) = s.area(self.index).filter(|_| !screen.marks.is_empty() || (drawn && s.drawing.has_pending())) else {
            self.layer.clear(window);
            self.live_layer.clear(window);
            return None;
        };
        let clip = bounds(r);
        let live = s.drawing.live(&screen.marks).or_else(|| s.drawing.live_marker()).filter(|_| drawn).and_then(|live| Some((live.area(clip)?, live)));
        // What is drawn on another screen leaves this one's layer as it is.
        let rev = if live.is_some() { 0 } else if drawn { s.drawing.rev() } else { u64::MAX };
        let key = (live.as_ref().map(|(_, l)| l.press), rev, r);
        // Into and out of a drag's own layer at once: the layer before it still has the marks.
        let layer = self.layer.get(key, drawn && s.drawing.dragging(), |a, b| a.0 == b.0 && a.2 == b.2, window, || {
            let mut image = crop(&screen.image, screen.size.0, r);
            let (w, h) = image.dimensions();
            let (skip, pending): (&[usize], Vec<_>) = match &live {
                Some((_, live)) => (&live.skip, Vec::new()),
                None => (&[], s.drawing.pending().filter(|_| drawn).collect()),
            };
            let kept = screen.marks.items().iter().enumerate().filter(|(i, _)| !skip.contains(i)).map(|(_, item)| item);
            unisic_annotate::composite(&mut image, w, h, [clip[0], clip[1]], kept.chain(&pending));
            image
        });
        let live = match live {
            Some((area, live)) => Some((area, self.live_layer.get(s.drawing.rev(), false, |_, _| false, window, || {
                live.image(area, |[x, y, w, h]| {
                    let (image, width, [ox, oy]) = if live.onto { (&layer, r.width() as u32, [r.left, r.top]) } else { (&screen.image, screen.size.0, [0, 0]) };
                    let (left, top) = (x as i32 - ox, y as i32 - oy);
                    crop(image, width, Rect { left, top, right: left + w as i32, bottom: top + h as i32 })
                })
            }))),
            None => {
                self.live_layer.clear(window);
                None
            }
        };
        Some((clip, layer, live))
    }
}
