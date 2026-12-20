//! The overlay's keys and double click, in the order OverlayWindow.qml's Keys.onPressed
//! and AnnotationCanvas::mouseDoubleClickEvent take them.

use super::{Session, drawing::bounds};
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
            if let Some(i) = self.drawn() {
                let screen = &mut self.screens[i];
                self.drawing.double_click(&mut screen.marks, bounds(screen.selection.rect), [p.0 as f32, p.1 as f32]);
            }
        } else if self.screens[index].selection.exists() {
            self.confirm(cx);
        }
        cx.notify();
    }

    /// With a mark selected, Escape lets it go instead of cancelling the capture.
    fn deselect(&mut self) -> bool {
        let Some(i) = self.drawn().filter(|_| !self.drawing.selection().is_empty()) else { return false };
        self.drawing.select(&mut self.screens[i].marks, None);
        true
    }

    /// OverlayController::confirmAndCopy: only with a selection, so a bare Ctrl+C leaves
    /// nothing armed for a later Enter.
    fn confirm_copy(&mut self, cx: &mut Context<Self>) {
        if self.drawn().is_some() {
            cx.set_global(CopyAsked(true));
            self.confirm(cx);
        }
    }

    /// The ruler's Ctrl+C: the sizes as text, and the overlay stays up.
    fn copy_measures(&mut self, cx: &mut Context<Self>) {
        let text = self.drawn().map(|i| self.screens[i].marks.measures_text("readable")).unwrap_or_default();
        if text.is_empty() {
            show_toast(cx, tr("Nothing measured yet - Ctrl+drag to measure"), false);
        } else {
            crate::files::copy_text(text, cx);
            show_toast(cx, tr("Measurements copied"), false);
        }
    }

    /// selectAll on overlay `index`; the other screens let theirs go, as a press does.
    pub(super) fn whole_screen(&mut self, index: usize) {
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
        }
        });
        (session, picked)
    }

    fn press(session: &Entity<Session>, key: &'static str, index: usize, cx: &mut TestAppContext) {
        session.update(cx, |s, cx| s.key(&Keystroke::parse(key).unwrap(), index, None, cx));
        cx.run_until_parked();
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
        cx.run_until_parked();
        assert!(picked.borrow().is_none(), "nothing selected yet");
        session.update(cx, |s, cx| {
            s.screens[0].selection.set((10., 10.), (50., 40.));
            s.double_click(0, (20., 20.), cx)
        });
        cx.run_until_parked();
        assert_eq!(picked.borrow().as_ref().unwrap().as_ref().unwrap().as_ref().unwrap().dimensions(), (40, 30));
    }

    #[gpui::test]
    fn a_monitor_unplugged_cancels(cx: &mut TestAppContext) {
        cx.simulate_display_added(DisplayId::new(7), None);
        let (session, picked) = session(Purpose::Shot, cx);
        session.update(cx, |s, _| s.whole_screen(0));
        cx.simulate_display_added(DisplayId::new(8), None);
        cx.run_until_parked();
        assert!(picked.borrow().is_none(), "a monitor plugged in leaves it be");
        cx.simulate_display_removed(DisplayId::new(7));
        cx.run_until_parked();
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
    fn tool_options_go_to_the_editor_defaults_unless_a_mark_is_selected(cx: &mut TestAppContext) {
        use super::super::toolbar::Action;
        use unisic_tools::Action as Draw;
        let (session, _) = session(Purpose::Shot, cx);
        session.update(cx, |s, cx| {
            s.whole_screen(0);
            s.act(Action::Draw(Draw::Width(12.)), cx);
        });
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| settings::int(cx, "editorStrokeWidth")), 12);
        // Restyling a selected mark leaves the defaults alone.
        session.update(cx, |s, cx| {
            s.drawing.tools.pick(Tool::Rect);
            s.draw_press(0, (10., 10.), Default::default());
            s.draw_move((60., 60.), true, Default::default());
            s.draw_release((60., 60.), Default::default());
            s.act(Action::Draw(Draw::Width(2.)), cx);
        });
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| settings::int(cx, "editorStrokeWidth")), 12);
        // A stroke colour picked in the popup is no recent one on the overlay.
        press(&session, "escape", 0, cx);
        session.update(cx, |s, cx| {
            s.act(Action::Draw(Draw::MoreColors), cx);
            s.act(Action::Draw(Draw::Hsv(120., 1., 1.)), cx);
            s.act(Action::Draw(Draw::PickerDone), cx);
        });
        cx.run_until_parked();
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
            assert_eq!(s.chrome(0).unwrap().outlines.len(), 2);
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
