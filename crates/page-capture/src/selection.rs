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

    fn contains(&self, (x, y): (f64, f64)) -> bool {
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
    New { had: bool },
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
}

impl Selection {
    pub fn new(width: u32, height: u32) -> Self {
        Self { size: (width as i32, height as i32), rect: Rect::default(), drag: None }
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

    /// setSelectionRect: rounded to whole pixels and cut to the image.
    pub fn set(&mut self, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) {
        let (w, h) = self.size;
        let (l, r) = (x0.min(x1).round() as i32, x0.max(x1).round() as i32);
        let (t, b) = (y0.min(y1).round() as i32, y0.max(y1).round() as i32);
        self.rect = Rect { left: l.clamp(0, w), top: t.clamp(0, h), right: r.clamp(0, w), bottom: b.clamp(0, h) };
    }

    /// rememberRegion's preselection: `[x, y, w, h]` in the logical pixels of a screen
    /// `logical_width` wide, scaled into the frozen image, which can be larger.
    pub fn set_logical(&mut self, [x, y, w, h]: [i32; 4], logical_width: i32) {
        if w > 2 && h > 2 && logical_width > 0 {
            let s = self.size.0 as f64 / logical_width as f64;
            self.set((x as f64 * s, y as f64 * s), ((x + w) as f64 * s, (y + h) as f64 * s));
        }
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
        let from = self.rect;
        let drag = match self.hit(p, tolerance) {
            _ if ctrl && self.exists() && from.contains(p) => Drag::Move { from },
            Hit::Handle(handle) => Drag::Resize { handle, from },
            Hit::Inside => Drag::Move { from },
            Hit::Outside => {
                let had = self.exists();
                self.set(p, p);
                Drag::New { had }
            }
        };
        self.drag = Some((drag, p));
    }

    pub fn drag_to(&mut self, p: (f64, f64)) {
        let Some((drag, start)) = self.drag else { return };
        let (dx, dy) = (p.0 - start.0, p.1 - start.1);
        match drag {
            Drag::New { .. } => self.set(start, p),
            Drag::Move { from } => {
                let (w, h) = self.size;
                let left = (from.left + dx.round() as i32).clamp(0, (w - from.width()).max(0));
                let top = (from.top + dy.round() as i32).clamp(0, (h - from.height()).max(0));
                self.rect = Rect { left, top, right: left + from.width(), bottom: top + from.height() };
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
    /// True when this gesture made the selection there is now, which capture on
    /// release confirms; a move or a resize did not.
    pub fn release(&mut self) -> bool {
        if let Some((Drag::New { had: false }, _)) = self.drag
            && !self.exists()
        {
            self.rect = Rect { left: 0, top: 0, right: self.size.0, bottom: self.size.1 };
        }
        matches!(self.drag.take(), Some((Drag::New { .. }, _))) && self.exists()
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

    fn dragged(s: &mut Selection, from: (f64, f64), to: (f64, f64)) {
        s.press(from, TOL, false);
        s.drag_to(to);
        s.release();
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
        dragged(&mut s, (40., 40.), (41., 41.));
        assert_eq!(s.rect, rect(0, 0, 200, 100));

        // A click outside an existing selection clears it instead.
        let mut s = Selection::new(200, 100);
        s.set((10., 10.), (50., 50.));
        dragged(&mut s, (150., 80.), (150., 80.));
        assert!(!s.exists());
        // The next one, from nothing, selects everything again.
        dragged(&mut s, (150., 80.), (150., 80.));
        assert_eq!(s.rect, rect(0, 0, 200, 100));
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
        s.drag_to((31., 41.));
        s.release();
        assert_eq!(s.rect, rect(30, 40, 40, 50));
    }

    #[test]
    fn only_a_gesture_that_made_the_selection_is_taken_on_release() {
        let release = |s: &mut Selection, from, to| {
            s.press(from, TOL, false);
            s.drag_to(to);
            s.release()
        };
        let mut s = Selection::new(200, 100);
        // A click on an empty overlay takes the whole screen.
        assert!(release(&mut s, (50., 50.), (50., 50.)));
        assert_eq!(s.rect, rect(0, 0, 200, 100));
        s.set((10., 10.), (60., 40.));
        assert!(!release(&mut s, (30., 20.), (40., 30.)), "a move");
        assert!(!release(&mut s, (60., 40.), (90., 60.)), "a resize");
        assert!(release(&mut s, (100., 50.), (150., 90.)), "a new one over the old");
        // A click with a selection up drops it and takes nothing.
        assert!(!release(&mut s, (5., 95.), (5., 95.)));
        assert!(!s.exists());
    }

    #[test]
    fn a_remembered_region_is_scaled_into_the_image() {
        let mut s = Selection::new(3840, 2160);
        s.set_logical([100, 50, 400, 300], 1920);
        assert_eq!(s.rect, rect(200, 100, 1000, 700));
        let mut thin = Selection::new(200, 100);
        thin.set_logical([10, 10, 2, 50], 200);
        assert!(!thin.exists());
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
