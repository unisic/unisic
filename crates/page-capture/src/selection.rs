// The region overlay's selection, after unisic's AnnotationCanvas in selection mode.
// Everything is in frozen-image pixels, so the crop is exactly what the overlay showed.

/// Whole image pixels, right and bottom exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        (self.left as f64..=self.right as f64).contains(&x) && (self.top as f64..=self.bottom as f64).contains(&y)
    }

    /// Corners and edge middles in AnnotationCanvas order: top row, sides, bottom row.
    pub fn handles(&self) -> [(f64, f64); 8] {
        let (l, t, r, b) = (self.left as f64, self.top as f64, self.right as f64, self.bottom as f64);
        let (cx, cy) = ((l + r) / 2., (t + b) / 2.);
        [(l, t), (cx, t), (r, t), (l, cy), (r, cy), (l, b), (cx, b), (r, b)]
    }
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    /// `last` is where the pointer was; `held` that Ctrl has been down since the press, as
    /// after a hotkey with it, and does not move anything until let go.
    New { had: bool, last: (f64, f64), held: bool },
    Move { from: Rect },
    Resize { handle: usize, from: Rect },
}

/// What a point is over, for the cursor and the handle hover colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Handle(usize),
    Inside,
    Outside,
}

pub struct Selection {
    size: (i32, i32),
    pub rect: Rect,
    drag: Option<(Drag, (f64, f64))>,
    /// clickSelectsAll: a bare click takes the whole screen. Off on the recording and
    /// scrolling pickers, where a stray click must not start anything.
    pub click_selects_all: bool,
    /// The windows a bare click picks, the front one first, in image pixels.
    pub windows: Vec<Rect>,
    /// Live hovered control or window rect updated as the pointer moves before a selection.
    pub hovered: Option<Rect>,
    /// The window the last bare click picked; the selection is that window while it equals it.
    pub picked: Option<Rect>,
}

impl Selection {
    pub fn new(width: u32, height: u32) -> Self {
        Self { size: (width as i32, height as i32), rect: Rect::default(), drag: None, click_selects_all: true, windows: Vec::new(), hovered: None, picked: None }
    }

    /// hasSelection: anything 2 px or thinner is not one.
    pub fn exists(&self) -> bool {
        self.rect.width() > 2 && self.rect.height() > 2
    }

    pub fn clear(&mut self) {
        self.rect = Rect::default();
        self.drag = None;
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Where the drag making a new selection began; None when none is or it moves or resizes.
    pub fn start(&self) -> Option<(f64, f64)> {
        self.drag.filter(|(drag, _)| matches!(drag, Drag::New { .. })).map(|(_, start)| start)
    }

    pub fn whole(&self) -> Rect {
        Rect { left: 0, top: 0, right: self.size.0, bottom: self.size.1 }
    }

    /// setSelectionRect: rounded to whole pixels and cut to the image.
    pub fn set(&mut self, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) {
        let (w, h) = self.size;
        let (l, r) = (x0.min(x1).round() as i32, x0.max(x1).round() as i32);
        let (t, b) = (y0.min(y1).round() as i32, y0.max(y1).round() as i32);
        self.rect = Rect { left: l.clamp(0, w), top: t.clamp(0, h), right: r.clamp(0, w), bottom: b.clamp(0, h) };
    }

    pub fn hit(&self, p: (f64, f64), tolerance: f64) -> Hit {
        if !self.exists() {
            return Hit::Outside;
        }
        // nearestHandle: the closest handle within reach wins.
        let mut best = None;
        let mut reach = tolerance;
        for (i, (hx, hy)) in self.rect.handles().into_iter().enumerate() {
            let d = (p.0 - hx).hypot(p.1 - hy);
            if d <= reach {
                (best, reach) = (Some(i), d);
            }
        }
        match best {
            Some(i) => Hit::Handle(i),
            None if self.rect.contains(p) => Hit::Inside,
            None => Hit::Outside,
        }
    }

    /// A press grabs a handle, moves from inside (anywhere inside with `ctrl`, handles
    /// included) or starts a new rectangle that replaces the old one.
    pub fn press(&mut self, p: (f64, f64), tolerance: f64, ctrl: bool) {
        self.picked = None;
        let from = self.rect;
        let drag = match self.hit(p, tolerance) {
            _ if ctrl && self.exists() && from.contains(p) => Drag::Move { from },
            Hit::Handle(handle) => Drag::Resize { handle, from },
            Hit::Inside => Drag::Move { from },
            Hit::Outside => {
                let had = self.exists();
                self.set(p, p);
                Drag::New { had, last: p, held: ctrl }
            }
        };
        self.drag = Some((drag, p));
    }

    /// The square from `from` towards `to` on its longer side, as in the editor, but inside
    /// the image: at an edge it stops growing instead of losing its shape.
    fn set_square(&mut self, from: (f64, f64), to: (f64, f64)) {
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let (x, y) = (from.0.round().clamp(0., w), from.1.round().clamp(0., h));
        let (dx, dy) = (to.0 - x, to.1 - y);
        let room = |d: f64, at: f64, size: f64| if d < 0. { at } else { size - at };
        let side = dx.abs().max(dy.abs()).round().min(room(dx, x, w)).min(room(dy, y, h));
        self.set((x, y), (x + side.copysign(dx), y + side.copysign(dy)));
    }

    /// `ctrl` while a new rectangle is drawn moves it, and letting go sizes it again. `shift`
    /// makes a new rectangle, or one pulled by a corner, a square.
    pub fn drag_to(&mut self, p: (f64, f64), ctrl: bool, shift: bool) {
        let Some((drag, start)) = self.drag else { return };
        let (dx, dy) = (p.0 - start.0, p.1 - start.1);
        match drag {
            Drag::New { had, last, held } => {
                let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
                let held = held && ctrl;
                let start = if ctrl && !held {
                    // Whole pixels, so the size stays the same wherever it goes.
                    let (dx, dy) = ((last.0 - start.0).round(), (last.1 - start.1).round());
                    let start = (p.0 - dx, p.1 - dy);
                    // A square need not reach the pointer: it keeps the size it has.
                    let (width, height) = if shift { (f64::from(self.rect.width()), f64::from(self.rect.height())) } else { (dx.abs(), dy.abs()) };
                    let left = if dx < 0. { start.0 - width } else { start.0 }.clamp(0., (w - width).max(0.));
                    let top = if dy < 0. { start.1 - height } else { start.1 }.clamp(0., (h - height).max(0.));
                    self.set((left, top), (left + width, top + height));
                    start
                } else {
                    // On another screen the start may be there too; see `Session::span_to`.
                    let start = if self.whole().contains(p) { (start.0.clamp(0., w), start.1.clamp(0., h)) } else { start };
                    if shift { self.set_square(start, p) } else { self.set(start, p) }
                    start
                };
                self.drag = Some((Drag::New { had, last: p, held }, start));
            }
            Drag::Move { from } => {
                let (w, h) = self.size;
                let left = (from.left + dx.round() as i32).clamp(0, (w - from.width()).max(0));
                let top = (from.top + dy.round() as i32).clamp(0, (h - from.height()).max(0));
                self.rect = Rect { left, top, right: left + from.width(), bottom: top + from.height() };
            }
            Drag::Resize { handle: handle @ (0 | 2 | 5 | 7), from } if shift => {
                let corners = from.handles();
                self.set_square(corners[7 - handle], (corners[handle].0 + dx, corners[handle].1 + dy));
            }
            Drag::Resize { handle, from } => {
                let [mut l, mut t, mut r, mut b] = [from.left, from.top, from.right, from.bottom].map(f64::from);
                match handle {
                    0 | 3 | 5 => l += dx,
                    2 | 4 | 7 => r += dx,
                    _ => {}
                }
                match handle {
                    0..=2 => t += dy,
                    5..=7 => b += dy,
                    _ => {}
                }
                self.set((l, t), (r, b));
            }
        }
    }

    /// A click that made no selection on an overlay with none before selects it all.
    /// Whether a new selection came of it, which captureOnRelease confirms.
    pub fn release(&mut self) -> bool {
        let Some((drag, start)) = self.drag.take() else { return false };
        if let Drag::New { had, .. } = drag
            && !self.exists()
        {
            if let Some(window) = self.hovered.filter(|w| w.contains(start)).or_else(|| self.window_at(start)) {
                (self.rect, self.picked) = (window, Some(window));
            } else if !had && self.click_selects_all {
                self.select_all();
            }
        }
        matches!(drag, Drag::New { .. }) && self.exists()
    }

    /// Whether the selection is the window a click picked, not an area the user made.
    pub fn is_window(&self) -> bool {
        self.picked == Some(self.rect)
    }

    /// The front window under `p`, which a bare click there picks.
    pub fn window_at(&self, p: (f64, f64)) -> Option<Rect> {
        self.windows.iter().copied().find(|w| w.contains(p))
    }

    /// selectAll: the whole image.
    pub fn select_all(&mut self) {
        self.rect = self.whole();
        self.drag = None;
    }

    /// nudgeSelection: the move stops at the image edge instead of shrinking the rectangle.
    pub fn nudge(&mut self, dx: i32, dy: i32) {
        if !self.exists() {
            return;
        }
        let r = self.rect;
        let dx = dx.clamp(-r.left, self.size.0 - r.right);
        let dy = dy.clamp(-r.top, self.size.1 - r.bottom);
        self.rect = Rect { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy };
    }
}

/// Image pixels per logical pixel on each axis; from the image, never from the
/// display scale, as a portal workspace shot can come back scaled.
pub fn scale(image: (u32, u32), logical: (f64, f64)) -> (f64, f64) {
    (image.0 as f64 / logical.0.max(1.), image.1 as f64 / logical.1.max(1.))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOL: f64 = 12.;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect { left, top, right, bottom }
    }

    fn dragged(s: &mut Selection, from: (f64, f64), to: (f64, f64)) -> bool {
        s.press(from, TOL, false);
        s.drag_to(to, false, false);
        s.release()
    }

    #[test]
    fn drag_in_any_direction_gives_the_same_rectangle() {
        let corners = [((10., 20.), (110., 70.)), ((110., 70.), (10., 20.)), ((110., 20.), (10., 70.)), ((10., 70.), (110., 20.))];
        for (from, to) in corners {
            let mut s = Selection::new(200, 100);
            dragged(&mut s, from, to);
            assert_eq!(s.rect, rect(10, 20, 110, 70), "{from:?} to {to:?}");
        }
    }

    #[test]
    fn rounds_to_whole_pixels_and_stays_in_the_image() {
        let mut s = Selection::new(200, 100);
        dragged(&mut s, (10.4, 20.6), (-50., 300.));
        assert_eq!(s.rect, rect(0, 21, 10, 100));
        dragged(&mut s, (150., 50.), (900., -9.));
        assert_eq!(s.rect, rect(150, 0, 200, 50));
    }

    #[test]
    fn two_pixels_is_no_selection() {
        let mut s = Selection::new(200, 100);
        s.set((10., 10.), (12., 50.));
        assert!(!s.exists());
        s.set((10., 10.), (13., 13.));
        assert!(s.exists());
    }

    #[test]
    fn click_without_drag_selects_all_only_from_nothing() {
        let mut s = Selection::new(200, 100);
        assert!(dragged(&mut s, (40., 40.), (41., 41.)), "made, so captureOnRelease takes it");
        assert_eq!(s.rect, rect(0, 0, 200, 100));
        assert!(!dragged(&mut s, (50., 50.), (60., 60.)), "moved, not made");

        // A click outside an existing selection clears it instead.
        let mut s = Selection::new(200, 100);
        s.set((10., 10.), (50., 50.));
        dragged(&mut s, (150., 80.), (150., 80.));
        assert!(!s.exists());
        // The next one, from nothing, selects everything again.
        dragged(&mut s, (150., 80.), (150., 80.));
        assert_eq!(s.rect, rect(0, 0, 200, 100));

        // A picker for a recording ignores a bare click.
        let mut s = Selection::new(200, 100);
        s.click_selects_all = false;
        assert!(!dragged(&mut s, (40., 40.), (41., 41.)));
        assert!(!s.exists());
    }

    #[test]
    fn a_click_picks_the_front_window_under_it() {
        let mut s = Selection::new(200, 100);
        s.click_selects_all = false;
        s.windows = vec![rect(50, 10, 90, 40), rect(0, 0, 150, 90)];
        assert!(dragged(&mut s, (60., 20.), (60., 20.)));
        assert_eq!(s.rect, rect(50, 10, 90, 40));
        assert!(s.is_window(), "a clicked window is recorded by itself");
        assert!(dragged(&mut s, (120., 80.), (120., 80.)));
        assert_eq!(s.rect, rect(0, 0, 150, 90));
        dragged(&mut s, (170., 95.), (170., 95.));
        assert!(!s.exists());
        assert!(dragged(&mut s, (10., 10.), (40., 40.)));
        assert_eq!(s.rect, rect(10, 10, 40, 40));
        assert!(!s.is_window(), "a drawn rectangle is an area");
    }

    #[test]
    fn second_drag_replaces_the_first() {
        let mut s = Selection::new(200, 100);
        dragged(&mut s, (10., 10.), (50., 50.));
        dragged(&mut s, (100., 60.), (150., 90.));
        assert_eq!(s.rect, rect(100, 60, 150, 90));
    }

    #[test]
    fn handles_resize_and_cross_over() {
        let mut s = Selection::new(200, 100);
        s.set((50., 20.), (100., 60.));
        // Bottom right corner, within reach but not on it.
        dragged(&mut s, (104., 63.), (124., 83.));
        assert_eq!(s.rect, rect(50, 20, 120, 80));
        // Left edge dragged past the right one turns the rectangle over.
        dragged(&mut s, (50., 50.), (150., 50.));
        assert_eq!(s.rect, rect(120, 20, 150, 80));
        // Top edge pulled out of the image stops at it.
        dragged(&mut s, (135., 20.), (135., -40.));
        assert_eq!(s.rect, rect(120, 0, 150, 80));
    }

    #[test]
    fn nearest_handle_wins_and_ctrl_moves_instead() {
        let mut s = Selection::new(200, 100);
        s.set((10., 10.), (20., 20.));
        // Corner 0 is at (10, 10), edge middle 1 at (15, 10): the nearer one wins.
        assert_eq!(s.hit((14., 10.), TOL), Hit::Handle(1));
        assert_eq!(s.hit((11., 11.), TOL), Hit::Handle(0));
        s.press((11., 11.), TOL, true);
        s.drag_to((31., 41.), false, false);
        s.release();
        assert_eq!(s.rect, rect(30, 40, 40, 50));
    }

    #[test]
    fn ctrl_moves_the_rectangle_being_drawn_and_letting_go_sizes_it_again() {
        let mut s = Selection::new(200, 100);
        s.press((10., 10.), TOL, false);
        s.drag_to((50.4, 40.4), false, false);
        assert_eq!(s.rect, rect(10, 10, 50, 40));
        for (to, left, top) in [((60.4, 45.4), 20, 15), ((61.3, 45.9), 21, 16), ((70.4, 50.4), 30, 20)] {
            s.drag_to(to, true, false);
            assert_eq!(s.rect, rect(left, top, left + 40, top + 30), "at {to:?}");
        }
        s.drag_to((90., 60.), false, false);
        assert_eq!(s.rect, rect(30, 20, 90, 60));
        // Against the edge it stops whole; let go there, it is sized from the edge.
        s.drag_to((40., 60.), true, false);
        assert_eq!(s.rect, rect(0, 20, 60, 60));
        s.drag_to((45., 70.), false, false);
        assert_eq!(s.rect, rect(0, 20, 45, 70));
        assert!(s.release());

        // Ctrl still down from a hotkey draws; pressed again, it moves.
        let mut s = Selection::new(200, 100);
        s.press((10., 10.), TOL, true);
        s.drag_to((50., 40.), true, false);
        assert_eq!(s.rect, rect(10, 10, 50, 40));
        s.drag_to((50., 40.), false, false);
        s.drag_to((60., 50.), true, false);
        assert_eq!(s.rect, rect(20, 20, 60, 50));
    }

    #[test]
    fn shift_makes_a_square_that_stays_in_the_image() {
        let mut s = Selection::new(200, 100);
        s.press((60.4, 50.), TOL, false);
        // The longer side counts, whichever way it is drawn.
        for (to, square) in [((90.6, 60.), rect(60, 50, 91, 81)), ((55., 20.), rect(30, 20, 60, 50)), ((40., 55.), rect(40, 50, 60, 70))] {
            s.drag_to(to, false, true);
            assert_eq!(s.rect, square, "to {to:?}");
        }
        // The lower edge stops it, also with the pointer past the image.
        for to in [(180., 60.), (400., 300.)] {
            s.drag_to(to, false, true);
            assert_eq!(s.rect, rect(60, 50, 110, 100), "to {to:?}");
        }
        s.drag_to((180., 60.), false, true);
        // Ctrl moves the square as it is; let go of both, it is a free rectangle again.
        s.drag_to((170., 40.), true, true);
        assert_eq!(s.rect, rect(50, 30, 100, 80));
        s.drag_to((170., 40.), false, false);
        assert_eq!(s.rect, rect(50, 30, 170, 40));
        s.drag_to((170., 40.), false, true);
        assert!(s.release());
        assert_eq!(s.rect, rect(50, 30, 120, 100));

        // A corner pulls a square out of the opposite one, an edge stays an edge.
        s.set((50., 30.), (80., 50.));
        s.press((50., 30.), 4., false);
        s.drag_to((40., 25.), false, true);
        s.release();
        assert_eq!(s.rect, rect(40, 10, 80, 50));
        s.press((80., 30.), 4., false);
        s.drag_to((100., 35.), false, true);
        s.release();
        assert_eq!(s.rect, rect(40, 10, 100, 50));
    }

    #[test]
    fn move_stops_at_the_edges_without_shrinking() {
        let mut s = Selection::new(200, 100);
        s.set((40., 40.), (100., 80.));
        dragged(&mut s, (70., 60.), (-500., 500.));
        assert_eq!(s.rect, rect(0, 60, 60, 100));
    }

    #[test]
    fn nudge_moves_and_clamps() {
        let mut s = Selection::new(200, 100);
        s.set((10., 10.), (60., 40.));
        s.nudge(1, 0);
        assert_eq!(s.rect, rect(11, 10, 61, 40));
        s.nudge(-10, -10);
        assert_eq!(s.rect, rect(1, 0, 51, 30));
        s.nudge(-10, 1000);
        assert_eq!(s.rect, rect(0, 70, 50, 100));
        let mut none = Selection::new(200, 100);
        none.nudge(5, 5);
        assert_eq!(none.rect, Rect::default());
    }

    #[test]
    fn logical_points_map_to_image_pixels_at_any_scale() {
        for (factor, logical, image) in [(1., (2560., 1440.), (2560, 1440)), (1.25, (2048., 1152.), (2560, 1440)), (2., (1280., 720.), (2560, 1440))] {
            let (sx, sy) = scale(image, logical);
            assert_eq!((sx, sy), (factor, factor));
            // A 100 x 50 logical drag from (40, 20) covers 100 x 50 times the scale in the image.
            let mut s = Selection::new(image.0, image.1);
            dragged(&mut s, (40. * sx, 20. * sy), (140. * sx, 70. * sy));
            let expect = |v: f64| (v * factor).round() as i32;
            assert_eq!(s.rect, rect(expect(40.), expect(20.), expect(140.), expect(70.)), "at {factor}");
            assert_eq!((s.rect.width(), s.rect.height()), (expect(100.), expect(50.)));
            // The far corner of the screen is the far corner of the image.
            dragged(&mut s, (0., 0.), (logical.0 * sx, logical.1 * sy));
            assert_eq!(s.rect, rect(0, 0, image.0 as i32, image.1 as i32));
        }
    }
}
