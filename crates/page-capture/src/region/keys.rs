//! The overlay's keys and double click, in the order OverlayWindow.qml's Keys.onPressed
//! and AnnotationCanvas::mouseDoubleClickEvent take them.

use super::Session;
use crate::selection::{Rect, Selection};
use gpui::{Context, Keystroke};
use unisic_i18n::{arg, tr};
use unisic_kit::feedback::show_toast;
use unisic_tools::Tool;

/// OverlayController::takeCopyRequested: the overlay was confirmed with Ctrl+C, so the
/// capture is copied even with auto-copy off. Cleared when an overlay opens.
pub(crate) struct CopyAsked(pub bool);

impl gpui::Global for CopyAsked {}

/// The toolbar's Read text button (confirmAndReadText): the shot goes to the editor's
/// text pick instead of the after-capture steps.
pub(crate) struct ReadTextAsked(pub bool);

impl gpui::Global for ReadTextAsked {}

impl Session {
    /// The open text box takes every key and the waiting eyedropper only Escape; then the
    /// selected marks, the overlay's own keys and last the tool letters. `index` is the
    /// overlay with the focus, `colour` the hex under its loupe.
    pub(super) fn key(&mut self, key: &Keystroke, index: usize, colour: Option<String>, cx: &mut Context<Self>) {
        let m = key.modifiers;
        // The pointer has not moved yet: the screen with the keyboard is drawn on.
        if self.early.is_none() {
            self.draw_here(index, cx);
        }
        if self.edit_key(key) {
            return cx.notify();
        }
        if self.drawing.picking().is_some() {
            if key.key == "escape" {
                self.drawing.back_to_picker();
                cx.notify();
            }
            return;
        }
        // A mark under way: Escape calls the drag off, nothing else gets in between.
        if self.drawing.dragging() {
            if key.key == "escape"
                && let Some((drawing, marks, _)) = self.canvas()
            {
                drawing.cancel(marks);
                cx.notify();
            }
            return;
        }
        // The colour popup's own keys.
        if self.drawing.picker().is_some() {
            self.tool_key(key, cx);
            return;
        }
        let measuring = self.drawing.tools.active == Tool::Measure;
        let step = if m.shift { 10 } else { 1 };
        let cmd = unisic_kit::kit::cmd(&m);
        match key.key.as_str() {
            "escape" if self.deselect() => {}
            "escape" => self.finish(Ok(None), cx),
            "enter" | "space" => self.confirm(cx),
            "c" if cmd && measuring => self.copy_measures(cx),
            "c" if cmd && self.purpose.tools() => self.confirm_copy(cx),
            "tab" if measuring => self.drawing.measure_box = !self.drawing.measure_box,
            "a" if cmd => self.whole_screen(index),
            "w" if !m.modified() && self.active_window.is_some() => self.select_window(),
            "c" if !m.modified() && colour.is_some() => {
                let hex = colour.unwrap_or_default();
                crate::files::copy_text(hex.clone(), cx);
                show_toast(cx, arg(tr("Copied %1"), &[&hex]), false);
            }
            _ if self.tool_key(key, cx) => {}
            "left" => self.nudge(-step, 0),
            "right" => self.nudge(step, 0),
            "up" => self.nudge(0, -step),
            "down" => self.nudge(0, step),
            _ => return,
        }
        cx.notify();
    }

    /// The second press of a double click on overlay `index`: with the Edit tool it opens
    /// a text or callout again, otherwise it captures the selection.
    pub(super) fn double_click(&mut self, index: usize, p: (f64, f64), cx: &mut Context<Self>) {
        if self.drawing.tools.active == Tool::Edit {
            if let Some((drawing, marks, area)) = self.canvas() {
                drawing.double_click(marks, area, [p.0 as f32, p.1 as f32]);
            }
        } else if self.screens[index].selection.exists() || self.part(index).is_some() {
            self.confirm(cx);
        }
        cx.notify();
    }

    /// With a mark selected, Escape lets it go instead of cancelling the capture.
    pub(super) fn deselect(&mut self) -> bool {
        let Some(i) = self.drawn().filter(|_| !self.drawing.selection().is_empty()) else { return false };
        self.drawing.select(&mut self.screens[i].marks, None);
        true
    }

    /// OverlayController::confirmAndCopy: only with a selection, so a bare Ctrl+C leaves
    /// nothing armed for a later Enter.
    fn confirm_copy(&mut self, cx: &mut Context<Self>) {
        if self.drawn().is_some() || self.span.is_some() {
            cx.set_global(CopyAsked(true));
            self.confirm(cx);
        }
    }

    /// The ruler's Ctrl+C: the sizes as text, and the overlay stays up.
    fn copy_measures(&mut self, cx: &mut Context<Self>) {
        let text = self.drawn().map(|i| self.screens[i].marks.measures_text("readable")).unwrap_or_default();
        if text.is_empty() {
            show_toast(cx, unisic_kit::kit::chords(tr("Nothing measured yet - Ctrl+drag to measure")), false);
        } else {
            crate::files::copy_text(text, cx);
            show_toast(cx, tr("Measurements copied"), false);
        }
    }

    /// selectAll on overlay `index`; the other screens let theirs go, as a press does.
    pub(super) fn whole_screen(&mut self, index: usize) {
        self.draw_on(index);
        self.span = None;
        for (i, screen) in self.screens.iter_mut().enumerate() {
            if i == index { screen.selection.select_all() } else { screen.selection.clear() }
        }
    }

    /// OverlayController::selectActiveWindow: on the screen holding most of the window.
    fn select_window(&mut self) {
        let Some([x, y, w, h]) = self.active_window else { return };
        let area = |g: [i32; 4]| {
            let (l, t, r, b) = (x.max(g[0]), y.max(g[1]), (x + w).min(g[0] + g[2]), (y + h).min(g[1] + g[3]));
            i64::from((r - l).max(0)) * i64::from((b - t).max(0))
        };
        let Some(best) = (0..self.screens.len()).filter(|&i| area(self.screens[i].geometry) > 0).max_by_key(|&i| area(self.screens[i].geometry)) else { return };
        let [left, top, right, bottom] = window_selection([x, y, w, h], self.screens[best].geometry, self.screens[best].size);
        self.draw_on(best);
        self.span = None;
        // W records the window's area, not the window: no screen keeps a picked window.
        for (i, screen) in self.screens.iter_mut().enumerate() {
            screen.selection.picked = None;
            if i == best { screen.selection.rect = Rect { left, top, right, bottom } } else { screen.selection.clear() }
        }
    }
}

/// OverlayController::selectionForScreen: `window` in the pixels of a `size` image of the
/// screen at `geometry`, cut to the image: left, top, right, bottom.
pub fn window_selection([x, y, w, h]: [i32; 4], [gx, gy, gw, gh]: [i32; 4], size: (u32, u32)) -> [i32; 4] {
    let (sx, sy) = (size.0 as f64 / gw.max(1) as f64, size.1 as f64 / gh.max(1) as f64);
    let (l, t) = (f64::from(x - gx) * sx, f64::from(y - gy) * sy);
    let mut selection = Selection::new(size.0, size.1);
    selection.set((l, t), (l + f64::from(w) * sx, t + f64::from(h) * sy));
    let r = selection.rect;
    [r.left, r.top, r.right, r.bottom]
}

#[cfg(test)]
mod tests {
    use super::super::{Picked, Purpose, Screen};
    use super::*;
    use gpui::{AppContext, DisplayId, Entity, RenderImage, TestAppContext};
    use std::{cell::RefCell, rc::Rc, sync::Arc};
    use unisic_capture::image::Frame;
    use unisic_kit::settings;

    /// Two 200 x 100 screens side by side, the right one at scale 2.
    fn session(purpose: Purpose, cx: &mut TestAppContext) -> (Entity<Session>, Rc<RefCell<Option<Picked>>>) {
        let dir = std::env::temp_dir().join(format!("unisic-overlay-keys-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        cx.update(|cx| settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let screen = |name: &str, geometry: [i32; 4], size: (u32, u32)| Screen {
            image: Arc::new(RenderImage::new([Frame::new(unisic_capture::Image::new(size.0, size.1))])),
            size,
            name: name.into(),
            geometry,
            selection: Selection::new(size.0, size.1),
            marks: Default::default(),
        };
        let picked = Rc::new(RefCell::new(None));
        let out = picked.clone();
        let session = cx.new(|cx| {
            let (drawing, memory) = super::super::new_drawing(purpose, cx);
            Session {
            screens: vec![screen("A", [0, 0, 200, 100], (200, 100)), screen("B", [200, 0, 100, 50], (200, 100))],
            windows: Vec::new(),
            done: Some(Box::new(move |p, _| *out.borrow_mut() = Some(p))),
            _watch: super::super::watch(None, cx),
            memory,
            shown: None,
            drawing,
            spot: Default::default(),
            purpose,
            scroll_ok: false,
            active_window: None,
            secondary_down: false,
            early: None,
            spans: purpose.tools(),
            span: None,
        }
        });
        (session, picked)
    }

    fn press(session: &Entity<Session>, key: &'static str, index: usize, cx: &mut TestAppContext) {
        session.update(cx, |s, cx| s.key(&Keystroke::parse(key).unwrap(), index, None, cx));
        cx.run_until_parked_with_frame();
    }

    fn rect(s: &Session, i: usize) -> Rect {
        s.screens[i].selection.rect
    }

    #[gpui::test]
    fn ctrl_a_takes_the_whole_screen_and_w_the_active_window(cx: &mut TestAppContext) {
        let (session, _) = session(Purpose::Shot, cx);
        press(&session, "ctrl-a", 1, cx);
        session.read_with(cx, |s, _| assert_eq!((rect(s, 0), rect(s, 1)), (Rect::default(), Rect { left: 0, top: 0, right: 200, bottom: 100 })));
        // Unknown, W is a tool letter or nothing.
        press(&session, "w", 0, cx);
        session.read_with(cx, |s, _| assert!(s.screens[1].selection.exists()));
        // Mostly on B (logical 220..300 of its 200..300), which is at scale 2.
        session.update(cx, |s, _| {
            s.active_window = Some([180, 10, 120, 30]);
            s.screens[1].selection.picked = Some(Rect { left: 0, top: 20, right: 200, bottom: 80 });
        });
        press(&session, "w", 0, cx);
        session.read_with(cx, |s, _| {
            assert!(!s.screens[1].selection.is_window(), "W records the window's area");
            assert!(!s.screens[0].selection.exists());
            assert_eq!(rect(s, 1), Rect { left: 0, top: 20, right: 200, bottom: 80 });
        });
    }

    #[gpui::test]
    fn escape_lets_a_mark_go_before_it_cancels(cx: &mut TestAppContext) {
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |s, cx| {
            s.whole_screen(0);
            s.drawing.tools.pick(Tool::Rect);
            s.draw_press(0, (10., 10.), Default::default());
            s.draw_move((60., 60.), true, Default::default());
            s.draw_release((60., 60.), Default::default());
            cx.notify();
        });
        session.read_with(cx, |s, _| assert_eq!(s.drawing.selection(), [0]));
        press(&session, "escape", 0, cx);
        session.read_with(cx, |s, _| assert!(s.drawing.selection().is_empty() && s.done.is_some()));
        assert!(picked.borrow().is_none());
        press(&session, "escape", 0, cx);
        assert!(matches!(*picked.borrow(), Some(Ok(None))));
    }

    #[gpui::test]
    fn escape_calls_a_drag_off_and_other_keys_wait_for_it(cx: &mut TestAppContext) {
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| {
            s.whole_screen(0);
            s.drawing.tools.pick(Tool::Rect);
            s.draw_press(0, (10., 10.), Default::default());
            s.draw_move((60., 60.), true, Default::default());
        });
        press(&session, "enter", 0, cx);
        session.read_with(cx, |s, _| assert!(s.drawing.dragging() && s.done.is_some()));
        press(&session, "escape", 0, cx);
        session.update(cx, |s, _| {
            assert!(!s.draw_release((60., 60.), Default::default()));
            assert!(!s.drawing.dragging() && s.screens[0].marks.is_empty() && s.screens[0].selection.exists());
        });
        assert!(picked.borrow().is_none());
        press(&session, "escape", 0, cx);
        assert!(matches!(*picked.borrow(), Some(Ok(None))));
    }

    #[gpui::test]
    fn the_secondary_button_cancels_when_let_go(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton, point, px};
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| s.whole_screen(0));
        let of = session.clone();
        let (_, ref mut cx) = cx.add_window_view(|_, cx| super::super::Overlay::new(of, 0, cx.focus_handle()));
        let (at, none) = (point(px(20.), px(20.)), Modifiers::none());
        // A release alone (the press was on the toolbar) and another button do nothing.
        cx.simulate_mouse_up(at, MouseButton::Right, none);
        cx.simulate_mouse_down(at, MouseButton::Middle, none);
        cx.simulate_mouse_up(at, MouseButton::Middle, none);
        // macOS: Ctrl let go before the button ends the press as the primary one.
        cx.simulate_mouse_down(at, MouseButton::Right, none);
        assert!(picked.borrow().is_none(), "not at the press");
        cx.simulate_mouse_up(at, MouseButton::Left, none);
        cx.simulate_mouse_up(at, MouseButton::Right, none);
        cx.run_until_parked_with_frame();
        assert!(picked.borrow().is_none());
        cx.simulate_mouse_down(at, MouseButton::Right, none);
        cx.simulate_mouse_up(at, MouseButton::Right, none);
        cx.run_until_parked_with_frame();
        assert!(matches!(*picked.borrow(), Some(Ok(None))));
    }

    #[gpui::test]
    fn the_secondary_button_on_a_mark_deletes_it_and_does_not_cancel(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton, point, px};
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| {
            s.whole_screen(0);
            s.drawing.tools.pick(Tool::Rect);
            s.draw_press(0, (10., 10.), Default::default());
            s.draw_move((60., 60.), true, Default::default());
            s.draw_release((60., 60.), Default::default());
            s.drawing.tools.pick(Tool::Select);
        });
        let of = session.clone();
        let (overlay, ref mut cx) = cx.add_window_view(|_, cx| super::super::Overlay::new(of, 0, cx.focus_handle()));
        let scale = overlay.read_with(cx, |o, _| o.scale);
        let click = |x: f64, y: f64, cx: &mut gpui::VisualTestContext| {
            let at = point(px((x / scale.0) as f32), px((y / scale.1) as f32));
            cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
            cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
            cx.run_until_parked_with_frame();
        };
        click(10., 30., cx);
        assert!(picked.borrow().is_none(), "the release after it does not cancel");
        session.update(cx, |s, _| {
            assert!(s.screens[0].marks.is_empty() && s.drawing.selection().is_empty());
            s.screens[0].marks.undo();
            assert_eq!(s.screens[0].marks.items().len(), 1);
        });
        // Beside the mark it cancels, as with none drawn.
        click(150., 30., cx);
        assert!(matches!(*picked.borrow(), Some(Ok(None))));
    }

    #[gpui::test]
    fn the_secondary_button_deletes_a_highlight_a_dot_and_a_box_of_the_ruler(cx: &mut TestAppContext) {
        use unisic_annotate::{Item, Shape};
        let (session, _) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| {
            s.whole_screen(0);
            let red = [255, 0, 0, 255];
            let marks = [
                (Shape::Rect([5., 5.], [150., 90.]), (30., 70.)),
                (Shape::Highlight(vec![[20., 20.], [60., 20.]]), (40., 22.)),
                (Shape::Pen(vec![[80., 20.]]), (81., 21.)),
                (Shape::Measure { a: [20., 40.], b: [60., 60.], boxed: true }, (60., 45.)),
            ];
            for (shape, _) in &marks {
                s.screens[0].marks.add(Item::new(shape.clone(), red, 4.));
            }
            // The rectangle is around the others, and goes last: its inside counts too.
            for (left, (shape, at)) in marks.iter().enumerate().rev() {
                assert!(s.delete_at(0, *at, 1.), "{shape:?}");
                assert_eq!(s.screens[0].marks.items().len(), left);
                assert!(s.screens[0].marks.items().iter().all(|i| i.shape != *shape));
            }
        });
    }

    #[gpui::test]
    fn deleting_a_mark_leaves_the_options_as_they_were_picked(cx: &mut TestAppContext) {
        let (session, _) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| {
            s.whole_screen(0);
            let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
            for (tool, color, x) in [(Tool::Arrow, red, 10.), (Tool::Rect, blue, 80.)] {
                s.drawing.tools.pick(tool);
                s.drawing.color = Some(color);
                draw(s, 0, (x, 10.), (x + 50., 60.));
            }
            assert!(s.delete_at(0, (35., 35.), 1.));
            assert_eq!(s.screens[0].marks.items().len(), 1);
            assert_eq!(s.drawing.color, Some(blue));
        });
    }

    fn draw(s: &mut Session, index: usize, a: (f64, f64), b: (f64, f64)) {
        s.draw_press(index, a, Default::default());
        s.draw_move(b, true, Default::default());
        s.draw_release(b, Default::default());
    }

    #[gpui::test]
    fn capture_on_release_draws_first_and_the_drag_after_it_captures(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton, point, px};
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |s, cx| {
            s.draw_here(0, cx);
            assert_eq!(s.drawn(), None, "off: a tool needs a selection");
            settings::set(cx, "captureOnRelease", true);
            s.draw_here(0, cx);
            assert_eq!((s.drawn(), s.drawing_tool()), (Some(0), false), "it opens on Select");
        });
        press(&session, "r", 0, cx);
        session.update(cx, |s, cx| {
            assert_eq!(s.drawing.tools.active, Tool::Rect);
            draw(s, 0, (10., 10.), (60., 60.));
            // On the other screen the first one's marks stay, let go.
            s.draw_here(1, cx);
            assert_eq!((s.drawn(), s.drawing.selection().len()), (Some(1), 0));
            draw(s, 1, (100., 50.), (150., 90.));
            // A text being typed is not cut short by the pointer passing over a screen.
            s.drawing.tools.pick(Tool::Text);
            s.draw_press(1, (20., 20.), Default::default());
            s.draw_here(0, cx);
            assert_eq!(s.drawn(), Some(1));
            s.edit_commit();
            s.draw_here(0, cx);
            assert_eq!([0, 1].map(|i| s.screens[i].marks.items().len()), [1, 1]);
            assert_eq!([0, 1].map(|i| s.area(i).unwrap().width()), [200, 200]);
            s.drawing.tools.pick(Tool::Select);
        });
        let of = session.clone();
        let (overlay, ref mut cx) = cx.add_window_view(|_, cx| super::super::Overlay::new(of, 0, cx.focus_handle()));
        let scale = overlay.read_with(cx, |o, _| o.scale);
        let at = |x: f64, y: f64| point(px((x / scale.0) as f32), px((y / scale.1) as f32));
        // From the mark's own edge: Select starts the region there and leaves the mark be.
        cx.simulate_mouse_down(at(10., 30.), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(80., 90.), MouseButton::Left, Modifiers::none());
        session.read_with(cx, |s, _| {
            assert_eq!(rect(s, 0), Rect { left: 10, top: 30, right: 80, bottom: 90 });
            assert!(s.drawing.selection().is_empty() && s.screens[0].marks.items().len() == 1);
            assert_eq!(s.area(0).unwrap().width(), 200, "the marks outside it still show");
        });
        cx.simulate_mouse_up(at(80., 90.), MouseButton::Left, Modifiers::none());
        cx.run_until_parked_with_frame();
        let picked = picked.borrow_mut().take().unwrap().unwrap().unwrap();
        assert_eq!(picked.dimensions(), (70, 60));
        assert_eq!((picked.get_pixel(50, 10).0[3], picked.get_pixel(30, 10).0[3]), (255, 0), "the mark's right edge is in it");
    }

    #[gpui::test]
    fn the_bar_before_a_selection_captures_the_whole_screen(cx: &mut TestAppContext) {
        let (session, picked) = session(Purpose::Shot, cx);
        press(&session, "enter", 1, cx);
        assert!(picked.borrow().is_none(), "off: nothing to capture");
        session.update(cx, |_, cx| settings::set(cx, "captureOnRelease", true));
        press(&session, "enter", 1, cx);
        assert_eq!(picked.borrow().as_ref().unwrap().as_ref().unwrap().as_ref().unwrap().dimensions(), (200, 100));
    }

    #[gpui::test]
    fn tab_switches_the_ruler_and_ctrl_c_captures_and_copies(cx: &mut TestAppContext) {
        let (session, picked) = session(Purpose::Ocr, cx);
        press(&session, "ctrl-c", 0, cx);
        assert!(picked.borrow().is_none() && cx.update(|cx| !cx.has_global::<CopyAsked>()), "nothing selected, nothing armed");
        session.update(cx, |s, _| {
            s.whole_screen(0);
            s.drawing.tools.pick(Tool::Measure);
        });
        press(&session, "tab", 0, cx);
        session.read_with(cx, |s, _| assert!(s.drawing.measure_box));
        press(&session, "tab", 0, cx);
        session.update(cx, |s, _| {
            assert!(!s.drawing.measure_box);
            s.drawing.tools.pick(Tool::Select);
        });
        press(&session, "ctrl-c", 0, cx);
        assert!(cx.update(|cx| cx.global::<CopyAsked>().0));
        assert_eq!(picked.borrow().as_ref().unwrap().as_ref().unwrap().as_ref().unwrap().dimensions(), (200, 100));
    }

    #[gpui::test]
    fn a_double_click_captures_the_selection(cx: &mut TestAppContext) {
        let (session, picked) = session(Purpose::Ocr, cx);
        session.update(cx, |s, cx| s.double_click(0, (5., 5.), cx));
        cx.run_until_parked_with_frame();
        assert!(picked.borrow().is_none(), "nothing selected yet");
        session.update(cx, |s, cx| {
            s.screens[0].selection.set((10., 10.), (50., 40.));
            s.double_click(0, (20., 20.), cx)
        });
        cx.run_until_parked_with_frame();
        assert_eq!(picked.borrow().as_ref().unwrap().as_ref().unwrap().as_ref().unwrap().dimensions(), (40, 30));
    }

    /// Drags on overlay 0 through `path`, in A's pixels, and lets go at its end;
    /// `each` looks at the session after every move. A is red and B blue.
    fn drag_over(session: &Entity<Session>, path: &[(f64, f64)], cx: &mut TestAppContext, each: impl FnMut(&Session, usize)) {
        drag_holding(gpui::Modifiers::none(), session, path, cx, each)
    }

    fn drag_holding(mods: gpui::Modifiers, session: &Entity<Session>, path: &[(f64, f64)], cx: &mut TestAppContext, mut each: impl FnMut(&Session, usize)) {
        use gpui::{MouseButton, point, px};
        session.update(cx, |s, _| {
            for (screen, bgra) in s.screens.iter_mut().zip([[0, 0, 255, 255], [255, 0, 0, 255]]) {
                let image = unisic_capture::Image::from_pixel(200, 100, unisic_capture::image::Rgba(bgra));
                screen.image = Arc::new(RenderImage::new([Frame::new(image)]));
            }
        });
        let of = session.clone();
        let (overlay, ref mut cx) = cx.add_window_view(|_, cx| super::super::Overlay::new(of, 0, cx.focus_handle()));
        let scale = overlay.read_with(cx, |o, _| o.scale);
        let at = |(x, y): (f64, f64)| point(px((x / scale.0) as f32), px((y / scale.1) as f32));
        cx.simulate_mouse_down(at(path[0]), MouseButton::Left, mods);
        for (i, &p) in path[1..].iter().enumerate() {
            cx.simulate_mouse_move(at(p), MouseButton::Left, mods);
            session.read_with(cx, |s, _| each(s, i));
        }
        cx.simulate_mouse_up(at(path[path.len() - 1]), MouseButton::Left, mods);
        cx.run_until_parked_with_frame();
    }

    #[gpui::test]
    fn a_drag_over_the_edge_selects_on_both_screens(cx: &mut TestAppContext) {
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| {
            s.whole_screen(1);
            s.drawing.tools.pick(Tool::Rect);
            draw(s, 1, (20., 45.), (60., 70.));
            s.drawing.tools.pick(Tool::Select);
        });
        drag_over(&session, &[(150., 20.), (250., 40.), (180., 40.), (250., 40.)], cx, |s, i| {
            if i == 1 {
                assert_eq!((s.span, rect(s, 0).right), (None, 180), "back on its own screen");
                return;
            }
            assert_eq!(s.span.map(|s| (s.rect, s.end)), Some(([150., 20., 250., 40.], 1)));
            // B's 50 x 20 of the desktop are 100 x 40 pixels.
            assert_eq!(s.part(0), Some(Rect { left: 150, top: 20, right: 200, bottom: 40 }));
            assert_eq!(s.part(1), Some(Rect { left: 0, top: 40, right: 100, bottom: 80 }));
            assert_eq!(s.outline(1), Some([-100., 40., 100., 80.]), "open at the edge");
            assert_eq!((s.span_size(), s.drawn()), (Some((200, 40)), None));
        });
        assert!(picked.borrow().is_none(), "capture on release is off");
        session.update(cx, |s, cx| {
            assert!(s.span.is_some() && s.screens.iter().all(|s| !s.selection.exists() && !s.selection.dragging()));
            s.double_click(1, (50., 60.), cx);
        });
        cx.run_until_parked_with_frame();
        let picked = picked.borrow_mut().take().unwrap().unwrap().unwrap();
        assert_eq!(picked.dimensions(), (200, 40));
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        assert_eq!([(0, 0), (99, 39), (100, 0), (199, 39)].map(|(x, y)| picked.get_pixel(x, y).0), [red, red, blue, blue]);
        assert_ne!(picked.get_pixel(120, 15).0, blue, "B's mark is in it");
        assert_eq!(cx.update(|cx| settings::text(cx, "lastCaptureRegion")), "", "one screen's region only");
    }

    #[gpui::test]
    fn a_selection_over_two_screens_is_black_where_there_is_none(cx: &mut TestAppContext) {
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |_, cx| settings::set(cx, "captureOnRelease", true));
        drag_over(&session, &[(150., 20.), (290., 80.)], cx, |s, _| {
            // Past B's lower edge, so A, where the drag began, keeps the bar.
            assert_eq!(s.span.map(|s| (s.rect, s.end)), Some(([150., 20., 290., 80.], 0)));
        });
        let picked = picked.borrow_mut().take().expect("captured on release").unwrap().unwrap();
        assert_eq!(picked.dimensions(), (280, 120));
        let at = |x, y| picked.get_pixel(x, y).0;
        assert_eq!([at(99, 119), at(100, 59), at(100, 60), at(279, 119)], [[255, 0, 0, 255], [0, 0, 255, 255], [0, 0, 0, 255], [0, 0, 0, 255]]);
    }

    #[gpui::test]
    fn shift_keeps_the_square_on_the_screen_it_was_started_on(cx: &mut TestAppContext) {
        let (shot, _) = session(Purpose::Shot, cx);
        drag_holding(gpui::Modifiers::shift(), &shot, &[(110., 20.), (130., 25.), (290., 80.)], cx, |s, i| {
            let side = [20, 80][i];
            assert_eq!((s.span.is_none(), rect(s, 0)), (true, Rect { left: 110, top: 20, right: 110 + side, bottom: 20 + side }));
        });
    }

    #[gpui::test]
    fn a_selection_over_two_screens_gives_way(cx: &mut TestAppContext) {
        let (shot, _) = session(Purpose::Shot, cx);
        let over = [(150., 20.), (250., 40.)];
        drag_over(&shot, &over, cx, |_, _| {});
        press(&shot, "right", 0, cx);
        press(&shot, "r", 0, cx);
        shot.read_with(cx, |s, _| assert!(s.span.is_some_and(|s| s.rect[0] == 150.) && !s.drawing_tool(), "no nudge, no tools"));
        press(&shot, "ctrl-a", 1, cx);
        shot.read_with(cx, |s, _| assert!(s.span.is_none() && rect(s, 1).width() == 200));
        drag_over(&shot, &over, cx, |s, _| assert!(s.screens.iter().all(|s| s.selection.start().is_some() || !s.selection.exists())));
        // A drag inside it does nothing, one beside it starts over.
        drag_over(&shot, &[(160., 30.), (180., 60.)], cx, |s, _| assert!(s.span.is_some() && !s.screens[0].selection.dragging()));
        drag_over(&shot, &[(10., 10.), (60., 50.)], cx, |s, _| assert!(s.span.is_none() && rect(s, 0).width() == 50));
    }

    #[gpui::test]
    fn a_recording_takes_an_area_over_two_screens_where_its_source_can(cx: &mut TestAppContext) {
        let over = [(150., 20.), (250., 40.)];
        for purpose in [Purpose::Video, Purpose::Gif] {
            let (session, picked) = session(purpose, cx);
            session.update(cx, |s, cx| {
                s.spans = true;
                settings::set(cx, "captureOnRelease", true);
            });
            drag_over(&session, &over, cx, |s, _| assert!(s.span.is_some(), "{purpose:?}"));
            assert!(picked.borrow().is_none(), "a recording starts on the button, not on release");
            press(&session, "enter", 0, cx);
            assert!(matches!(*picked.borrow(), Some(Ok(None))), "a place, no picture");
            // Told from B, where the drag ended: A's 50 desktop pixels are 100 of B's.
            let spot = session.read_with(cx, |s, _| s.spot.take()).unwrap();
            assert_eq!((spot.name.as_str(), spot.geometry, spot.window), ("B", [200, 0, 100, 50], false));
            assert_eq!(spot.rect, Rect { left: -100, top: 40, right: 100, bottom: 80 });
        }
        for purpose in [Purpose::Video, Purpose::Gif, Purpose::Scroll] {
            let (session, _) = session(purpose, cx);
            drag_over(&session, &over, cx, |s, _| assert_eq!((s.span, rect(s, 0).right), (None, 200), "{purpose:?}"));
        }
    }

    #[gpui::test]
    fn a_monitor_unplugged_cancels(cx: &mut TestAppContext) {
        cx.platform().simulate_display_added(DisplayId::new(7), None);
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| s.whole_screen(0));
        cx.platform().simulate_display_added(DisplayId::new(8), None);
        cx.run_until_parked_with_frame();
        assert!(picked.borrow().is_none(), "a monitor plugged in leaves it be");
        cx.platform().simulate_display_removed(DisplayId::new(7));
        cx.run_until_parked_with_frame();
        assert!(matches!(*picked.borrow(), Some(Ok(None))));
    }

    #[gpui::test]
    fn the_delete_chip_takes_the_marks_and_shapes_skip_a_hidden_one(cx: &mut TestAppContext) {
        use super::super::toolbar::Action;
        let (session, _) = session(Purpose::Shot, cx);
        session.update(cx, |s, cx| {
            s.whole_screen(0);
            s.drawing.tools.pick(Tool::Rect);
            s.draw_press(0, (10., 10.), Default::default());
            s.draw_move((60., 60.), true, Default::default());
            s.draw_release((60., 60.), Default::default());
            s.act(Action::Delete, cx);
            assert!(s.screens[0].marks.is_empty() && s.drawing.selection().is_empty());
            settings::set(cx, "hiddenTools", "rect,ellipse");
            s.drawing.tools.pick(Tool::Select);
            s.act(Action::Draw(unisic_tools::Action::Shapes), cx);
            assert_eq!(s.drawing.tools.active, Tool::Line, "the first shape left");
        });
    }

    #[gpui::test]
    fn the_sound_chips_are_the_record_pages_switches_and_only_a_videos(cx: &mut TestAppContext) {
        use super::super::toolbar::{Action, SOUND, sound};
        let (session, _) = session(Purpose::Video, cx);
        cx.update(|cx| {
            assert_eq!(sound(Purpose::Video, cx), Some([true, false]), "the defaults");
            for other in [Purpose::Shot, Purpose::Measure, Purpose::Ocr, Purpose::Gif, Purpose::Scroll] {
                assert_eq!(sound(other, cx), None, "{other:?}");
            }
        });
        session.update(cx, |s, cx| SOUND.iter().for_each(|&(_, _, name)| s.act(Action::Sound(name), cx)));
        cx.update(|cx| {
            assert_eq!(sound(Purpose::Video, cx), Some([false, true]));
            assert!(!settings::flag(cx, "recordSystemAudio") && settings::flag(cx, "recordMicrophone"));
        });
        session.read_with(cx, |s, _| assert!(s.done.is_some(), "the overlay stays up"));
    }

    #[gpui::test]
    fn the_sound_switches_take_the_click_and_let_a_drag_through(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton, point, px, size};
        let (session, picked) = session(Purpose::Video, cx);
        // A click there would pick this window.
        session.update(cx, |s, _| s.screens[0].selection.windows = vec![Rect { left: 0, top: 0, right: 200, bottom: 100 }]);
        let shown = session.clone();
        let (view, ref mut cx) = cx.add_window_view(|_, cx| super::super::Overlay::new(shown, 0, cx.focus_handle()));
        cx.simulate_resize(size(px(1000.), px(500.)));
        cx.run_until_parked_with_frame();
        let at = |name, cx: &mut gpui::VisualTestContext| cx.debug_bounds(name).expect(name).center();
        let mic = at("recordMicrophone", cx);
        // The first move activates the window, and the test platform then says 0, 0.
        cx.simulate_mouse_move(point(px(200.), px(300.)), None, Modifiers::default());
        cx.simulate_mouse_move(mic, None, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(view.read_with(cx, |v, _| v.pointer.is_some() && v.bars.borrow().len() == 1));
        assert!(view.read_with(cx, |v, cx| v.over_bar(cx) && !v.loupe_active(cx)));
        cx.simulate_click(mic, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.update(|_, cx| settings::flag(cx, "recordMicrophone") && settings::flag(cx, "recordSystemAudio")));
        // Beside the switches, on the badge's label.
        let label = at("recordSystemAudio", cx) - point(px(60.), px(0.));
        cx.simulate_click(label, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(session.read_with(cx, |s, _| s.done.is_some() && !s.screens[0].selection.exists() && !s.screens[0].selection.dragging()));
        assert!(picked.borrow().is_none());
        // A drag from elsewhere goes over the switches and ends on them, and flips none.
        cx.simulate_mouse_down(point(px(200.), px(300.)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(mic, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(mic, MouseButton::Left, Modifiers::default());
        cx.run_until_parked_with_frame();
        let r = session.read_with(cx, |s, _| rect(s, 0));
        assert_eq!((r.left, r.bottom), (40, 60));
        assert!((r.top - (f32::from(mic.y) / 5.) as i32).abs() <= 1, "{r:?}");
        assert!(cx.update(|_, cx| settings::flag(cx, "recordMicrophone") && settings::flag(cx, "recordSystemAudio")));
    }

    #[gpui::test]
    fn the_loupe_hides_over_the_toolbar_and_comes_back_beside_it(cx: &mut TestAppContext) {
        use gpui::{Modifiers, MouseButton, point, px, size};
        let (session, _) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| s.whole_screen(0));
        let (view, ref mut cx) = cx.add_window_view(|_, cx| super::super::Overlay::new(session.clone(), 0, cx.focus_handle()));
        cx.simulate_resize(size(px(1000.), px(500.)));
        cx.run_until_parked_with_frame();
        let bar = cx.debug_bounds("capture-toolbar").expect("the bar");
        let away = point(px(500.), px(100.));
        assert!(!bar.contains(&away));
        // Its middle, a chip near its edge, and the gap before the chips.
        for on in [bar.center(), bar.origin + point(px(24.), px(20.)), bar.origin + point(px(4.), px(20.))] {
            for (at, shows) in [(away, true), (on, false), (away, true)] {
                cx.simulate_mouse_move(at, None, Modifiers::default());
                cx.simulate_mouse_move(at, None, Modifiers::default());
                cx.run_until_parked_with_frame();
                assert_eq!(view.read_with(cx, |v, cx| v.loupe_active(cx)), shows, "{at:?}");
            }
        }
        // A drag that passes over the bar keeps it.
        cx.simulate_mouse_down(away, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(bar.center(), MouseButton::Left, Modifiers::default());
        assert!(view.read_with(cx, |v, cx| v.loupe_active(cx)));
        cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
        // Escape takes the selection and its bar away: nothing is left to hide it.
        cx.simulate_mouse_move(bar.center(), None, Modifiers::default());
        session.update(cx, |s, cx| {
            s.screens[0].selection.clear();
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert!(view.read_with(cx, |v, cx| v.bars.borrow().is_empty() && v.loupe_active(cx)));
    }

    #[gpui::test]
    fn tool_options_go_to_the_editor_defaults_unless_a_mark_is_selected(cx: &mut TestAppContext) {
        use super::super::toolbar::Action;
        use unisic_tools::Action as Draw;
        let (session, _) = session(Purpose::Shot, cx);
        session.update(cx, |s, cx| {
            s.whole_screen(0);
            s.act(Action::Draw(Draw::Width(12.)), cx);
        });
        cx.run_until_parked_with_frame();
        assert_eq!(cx.update(|cx| settings::int(cx, "editorStrokeWidth")), 12);
        // Restyling a selected mark leaves the defaults alone.
        session.update(cx, |s, cx| {
            s.drawing.tools.pick(Tool::Rect);
            s.draw_press(0, (10., 10.), Default::default());
            s.draw_move((60., 60.), true, Default::default());
            s.draw_release((60., 60.), Default::default());
            s.act(Action::Draw(Draw::Width(2.)), cx);
        });
        cx.run_until_parked_with_frame();
        assert_eq!(cx.update(|cx| settings::int(cx, "editorStrokeWidth")), 12);
        // A stroke colour picked in the popup is no recent one on the overlay.
        press(&session, "escape", 0, cx);
        session.update(cx, |s, cx| {
            s.act(Action::Draw(Draw::MoreColors), cx);
            s.act(Action::Draw(Draw::Hsv(120., 1., 1.)), cx);
            s.act(Action::Draw(Draw::PickerDone), cx);
        });
        cx.run_until_parked_with_frame();
        assert_eq!(cx.update(|cx| settings::text(cx, "recentColors")), "");
        assert_eq!(cx.update(|cx| settings::text(cx, "editorStrokeColor")), "#00ff00");
        // The next overlay starts from them.
        let (next, _) = cx.update(|cx| super::super::new_drawing(Purpose::Shot, cx));
        assert_eq!((next.width, next.color, next.keeps_recent), (12., Some([0, 255, 0, 255]), false));
    }

    #[gpui::test]
    fn the_edit_tool_takes_several_marks_and_turns_a_box(cx: &mut TestAppContext) {
        use super::super::toolbar::Action;
        let (session, _) = session(Purpose::Shot, cx);
        let m = Default::default();
        let shift = unisic_annotate::Mods { shift: true, ..m };
        session.update(cx, |s, cx| {
            s.whole_screen(0);
            s.drawing.tools.pick(Tool::Rect);
            for (a, b) in [((10., 10.), (50., 40.)), ((100., 50.), (150., 90.))] {
                s.draw_press(0, a, m);
                s.draw_move(b, true, m);
                s.draw_release(b, m);
            }
            s.act(Action::Draw(unisic_tools::Action::Pick(Tool::Edit)), cx);
            // A rubber band over both, drawn while it is pulled.
            s.draw_press(0, (2., 98.), m);
            s.draw_move((160., 2.), true, m);
            assert_eq!(s.chrome(0).and_then(|c| c.marquee), Some([2., 2., 160., 98.]));
            s.draw_release((160., 2.), m);
            assert_eq!(s.chrome(0).unwrap().outlines.len(), 3, "both and the box around them");
            // A click narrows to one, Shift+click adds the other back.
            s.draw_press(0, (10., 25.), m);
            s.draw_release((10., 25.), m);
            s.draw_press(0, (150., 70.), shift);
            s.draw_release((150., 70.), shift);
            assert_eq!(s.drawing.selection().len(), 2);
            // One alone shows the grip, which turns it.
            s.draw_press(0, (10., 25.), m);
            s.draw_release((10., 25.), m);
            let grip = s.chrome(0).unwrap().grip.unwrap();
            s.draw_press(0, (grip[0] as f64, grip[1] as f64), m);
            s.draw_move((80., 25.), true, m);
            s.draw_release((80., 25.), m);
            assert_ne!(s.screens[0].marks.items()[0].angle, 0.);
        });
    }
}
