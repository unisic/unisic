//! The overlay's drawing side: the shared drawing (unisic-tools) pointed at the screen that
//! holds the selection, and the layer that shows its marks over the selection.

use super::{
    Overlay, Session, crop,
    toolbar::{self, Action},
};
use gpui::{AnyElement, App, Context, Keystroke, RenderImage, Window};
use unisic_kit::settings;
use unisic_tools::props;
use std::sync::Arc;
use unisic_annotate::{Mods, Point};
pub(super) use unisic_tools::draw::mods;

/// The overlay's last layer: made for a drawing's rev and a selection.
pub(super) type Layer = unisic_tools::Layer<(Option<u64>, u64, crate::selection::Rect)>;

impl Session {
    /// The screen holding the selection, the only one that takes marks.
    pub(super) fn drawn(&self) -> Option<usize> {
        self.screens.iter().position(|s| s.selection.exists())
    }

    pub(super) fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Draw(a) => {
                // A hidden shape is not the one the Shapes chip goes back to.
                let hidden = settings::text(cx, "hiddenTools");
                if a == props::Action::Shapes && !unisic_tools::shapes(&hidden).any(|t| t == self.drawing.tools.shape) {
                    self.drawing.tools.shape = unisic_tools::shapes(&hidden).next().unwrap_or(self.drawing.tools.shape);
                }
                if let Some(i) = self.drawn() {
                    let screen = &mut self.screens[i];
                    self.drawing.act(a, &mut screen.marks, bounds(screen.selection.rect));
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
        }
        cx.notify();
    }

    /// The tool letters, once a selection exists (before it, a tool would leave the user
    /// unable to select), and undo/redo. Whether the key was taken.
    pub(super) fn tool_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.drawn().filter(|_| self.purpose.tools()) else { return false };
        let screen = &mut self.screens[i];
        let taken = self.drawing.key(key, unisic_tools::Tool::for_key, &mut screen.marks, bounds(screen.selection.rect));
        if taken {
            cx.notify();
        }
        taken
    }

    pub(super) fn edit_key(&mut self, key: &Keystroke) -> bool {
        let Some(i) = self.drawn() else { return false };
        let screen = &mut self.screens[i];
        self.drawing.edit_key(key, &mut screen.marks, bounds(screen.selection.rect))
    }

    pub(super) fn edit_commit(&mut self) -> bool {
        let Some(i) = self.drawn() else { return false };
        let screen = &mut self.screens[i];
        self.drawing.edit_commit(&mut screen.marks, bounds(screen.selection.rect))
    }

    pub(super) fn delete_selected(&mut self) -> bool {
        self.drawn().is_some_and(|i| self.drawing.delete_selected(&mut self.screens[i].marks))
    }

    /// The selected marks' boxes, handles and grip on screen `index`, for the overlay to outline.
    pub(super) fn chrome(&self, index: usize) -> Option<unisic_tools::Chrome> {
        self.drawing.chrome(&self.screens.get(index).filter(|_| self.drawn() == Some(index))?.marks)
    }

    /// With a drawing tool, a press on the screen holding the selection starts a mark and a
    /// press on any other screen does nothing. Whether the press was taken.
    pub(super) fn draw_press(&mut self, index: usize, p: (f64, f64), mods: Mods) -> bool {
        if !self.screens[index].selection.exists() {
            return self.edit_commit() || self.drawing_tool();
        }
        let screen = &mut self.screens[index];
        let (image, width) = (screen.image.clone(), screen.size.0 as usize);
        self.drawing.press(&mut screen.marks, bounds(screen.selection.rect), at(p), mods, |p| {
            let (x, y) = (p[0].floor() as usize, p[1].floor() as usize);
            let i = (y * width + x) * 4;
            let &[b, g, r, _] = image.as_bytes(0).filter(|_| x < width)?.get(i..i + 4)?.as_array()?;
            Some([r, g, b, 255])
        })
    }

    pub(super) fn draw_move(&mut self, p: (f64, f64), held: bool, mods: Mods) -> bool {
        let Some(i) = self.drawn() else { return false };
        let screen = &mut self.screens[i];
        self.drawing.move_to(&mut screen.marks, bounds(screen.selection.rect), at(p), held, mods)
    }

    /// The handle, grip or mark the pointer is over on the screen being drawn on.
    pub(super) fn draw_over(&self, p: (f64, f64)) -> Option<unisic_tools::Over> {
        self.drawing.over(&self.screens[self.drawn()?].marks, at(p))
    }

    pub(super) fn draw_release(&mut self, p: (f64, f64), mods: Mods) -> bool {
        let Some(i) = self.drawn() else { return false };
        let screen = &mut self.screens[i];
        self.drawing.release(&mut screen.marks, bounds(screen.selection.rect), at(p), mods)
    }

    pub(super) fn drawing_tool(&self) -> bool {
        self.drawing.tools.active != unisic_tools::Tool::Select
    }
}

pub(super) fn bounds(r: crate::selection::Rect) -> [f32; 4] {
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
            scroll: !s.purpose.tools(),
            confirm: s.purpose.confirm(),
            can_scroll: s.scroll_ok,
            read_text: s.purpose == super::Purpose::Shot,
            icon: unisic_tools::props::OVERLAY_ICON,
            icons: unisic_tools::tools::Icons::read(cx),
            hidden: &hidden,
            position: &position,
        };
        let session = self.session.clone();
        toolbar::toolbar(sel, (f32::from(view.width), f32::from(view.height)), state, window, move |a, _, cx| {
            session.update(cx, |s, cx| s.act(a, cx))
        })
    }

    /// The selection with the marks burned in, laid over the frozen image, so the overlay
    /// shows exactly what confirm saves. Remade when the marks or the selection change.
    /// During a drag, the layer leaves out the marks it changes: they come on their own
    /// over their own area (in screen pixels), see `Drawing::live`.
    pub(super) fn layer(&mut self, window: &mut Window, cx: &App) -> Option<(Arc<RenderImage>, Option<([f32; 4], Arc<RenderImage>)>)> {
        let s = self.session.read(cx);
        let screen = &s.screens[self.index];
        let r = screen.selection.rect;
        if !screen.selection.exists() || (screen.marks.is_empty() && !s.drawing.has_pending()) {
            self.layer.clear(window);
            self.live_layer.clear(window);
            return None;
        }
        let clip = [r.left as f32, r.top as f32, r.right as f32, r.bottom as f32];
        let live = s.drawing.live(&screen.marks).and_then(|live| Some((live.area(clip)?, live)));
        let key = (live.as_ref().map(|(_, l)| l.press), if live.is_some() { 0 } else { s.drawing.rev() }, r);
        // Into and out of a drag's own layer at once: the layer before it still has the marks.
        let layer = self.layer.get(key, s.drawing.dragging(), |a, b| a.0 == b.0 && a.2 == b.2, window, || {
            let mut image = crop(&screen.image, screen.size.0, r);
            let (w, h) = image.dimensions();
            let (skip, pending): (&[usize], Vec<_>) = match &live {
                Some((_, live)) => (&live.skip, Vec::new()),
                None => (&[], s.drawing.pending().collect()),
            };
            let kept = screen.marks.items().iter().enumerate().filter(|(i, _)| !skip.contains(i)).map(|(_, item)| item);
            unisic_annotate::composite(&mut image, w, h, [clip[0], clip[1]], kept.chain(&pending));
            image
        });
        let live = match live {
            Some((area, live)) => Some((area, self.live_layer.get(s.drawing.rev(), false, |_, _| false, window, || {
                live.image(area, |[x, y, w, h]| {
                    let r = crate::selection::Rect { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 };
                    crop(&screen.image, screen.size.0, r)
                })
            }))),
            None => {
                self.live_layer.clear(window);
                None
            }
        };
        Some((layer, live))
    }
}
