//! Annotations drawn on a capture, after unisic's AnnotationCanvas: the items in image
//! pixels, their undo history, and `composite`, which burns them into the image.

mod raster;
mod text;

pub use raster::composite;
pub use text::{callout_at, callout_tail_height, fit_callout, measure, text_bounds};

/// How near a press takes a handle of the selected mark (hitAnnotHandle).
pub const HANDLE_REACH: f32 = 12.;

pub type Point = [f32; 2];
/// Straight (not premultiplied) RGBA.
pub type Color = [u8; 4];

/// The stroke a new item starts with (m_color, m_strokeWidth).
pub const DEFAULT_COLOR: Color = [0xFF, 0x47, 0x57, 0xFF];
pub const DEFAULT_WIDTH: f32 = 4.;
/// The highlighter's colour until the user picks one.
pub const HIGHLIGHT_COLOR: Color = [255, 234, 112, 255];
/// m_stepSize and m_fontSize: a marker's radius is max(14, 0.9 * size), a text's size
/// is its font's pixel size.
pub const SIZE: f32 = 22.;
/// The alpha of a filled shape's inside (m_fillColor).
pub const FILL_ALPHA: u8 = 60;
/// A step marker released closer than this to its press is a click.
pub const STEP_DRAG: f32 = 4.;
/// How far above its top edge a selected mark's rotation grip sits, in screen pixels.
pub const GRIP_DISTANCE: f32 = 24.;
/// Undo depth (pushUndo).
const HISTORY: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Pen(Vec<Point>),
    /// A marker stroke multiplied onto the image.
    Highlight(Vec<Point>),
    Line(Point, Point),
    /// Tail, tip.
    Arrow(Point, Point),
    Rect(Point, Point),
    Ellipse(Point, Point),
    /// A numbered circle at `at`. Dragged away from where it was pressed, it keeps a
    /// leader back to that `source` point.
    Step { at: Point, n: u32, source: Option<Point> },
    Blur(Point, Point),
    /// Its cell is max(8, 3 * width).
    Pixelate(Point, Point),
    /// A hole in the dim that every spotlight shares, a box or the ellipse in it.
    Spotlight { a: Point, b: Point, round: bool },
    /// While dragged the box is the source and `src` is None; placed, the box is the loupe
    /// showing `src` (left, top, right, bottom).
    Magnify { a: Point, b: Point, src: Option<[f32; 4]> },
    /// A distance line with end ticks and a "px, degrees" label, or with `boxed` a box
    /// labelled with its size.
    Measure { a: Point, b: Point, boxed: bool },
    /// The smart eraser: the box filled with the background around it.
    Erase(Point, Point),
    /// Lines of bold text; `at` is the top-left, the first baseline one font size below.
    Text { at: Point, text: String },
    /// A bubble with a tail off its bottom left, its words wrapped and centred inside.
    Callout { a: Point, b: Point, text: String },
    /// A picture pasted or inserted over the image, scaled into the box.
    Image { a: Point, b: Point, picture: std::sync::Arc<Picture> },
}

/// An inserted picture's pixels, premultiplied as tiny-skia draws them.
#[derive(PartialEq)]
pub struct Picture {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Picture {
    /// From straight-alpha RGBA; None when `rgba` is not `width` x `height` pixels.
    pub fn new(width: u32, height: u32, mut rgba: Vec<u8>) -> Option<Picture> {
        if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
            return None;
        }
        raster::premultiply(&mut rgba);
        Some(Picture { width, height, data: rgba })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn data(&self) -> &[u8] {
        &self.data
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Picture({} x {})", self.width, self.height)
    }
}

/// What Shift does to a drag.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Snap {
    /// Only the 8 px grid.
    Grid,
    /// The nearest 45 degrees, at the same length.
    Angle,
    Square,
}

impl Shape {
    fn snap(&self) -> Snap {
        match self {
            Shape::Line(..) | Shape::Arrow(..) | Shape::Measure { .. } => Snap::Angle,
            Shape::Rect(..) | Shape::Ellipse(..) | Shape::Spotlight { .. } | Shape::Magnify { .. } | Shape::Callout { .. } | Shape::Image { .. } => Snap::Square,
            _ => Snap::Grid,
        }
    }

    /// The two corners a drag spans, for the shapes made that way.
    fn corners_mut(&mut self) -> Option<(&mut Point, &mut Point)> {
        match self {
            Shape::Line(a, b) | Shape::Arrow(a, b) | Shape::Rect(a, b) | Shape::Ellipse(a, b) => Some((a, b)),
            Shape::Blur(a, b) | Shape::Pixelate(a, b) | Shape::Spotlight { a, b, .. } | Shape::Magnify { a, b, .. } => Some((a, b)),
            Shape::Callout { a, b, .. } | Shape::Measure { a, b, .. } | Shape::Erase(a, b) | Shape::Image { a, b, .. } => Some((a, b)),
            _ => None,
        }
    }

    /// What typing changes, for the marks that hold text.
    pub fn text_mut(&mut self) -> Option<&mut String> {
        match self {
            Shape::Text { text, .. } | Shape::Callout { text, .. } => Some(text),
            _ => None,
        }
    }
}

/// arrowHeadStyle, in its order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Head {
    #[default]
    Filled,
    /// Two strokes instead of the triangle.
    Open,
    /// A filled head at each end.
    Both,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub shape: Shape,
    pub color: Color,
    pub width: f32,
    /// The font's pixel size for a text or a callout, the marker size for a step.
    pub size: f32,
    /// Rect, ellipse and callout: the inside tinted with the colour.
    pub fill: bool,
    /// An arrow's head.
    pub head: Head,
    /// Degrees clockwise about the middle of its box. Only what `can_rotate` accepts holds
    /// one: the effect marks sample the image through an axis-aligned box.
    pub angle: f32,
}

/// The keys held during a drag: Shift constrains, Alt draws from the centre.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
}

/// shiftConstrainedPoint: the pointer snapped to an 8 px grid, then a line kept at its
/// length on the nearest 45 degrees, or a box made square.
pub fn constrain(snap: Snap, origin: Point, p: Point) -> Point {
    let p = p.map(|v| (v / 8.).round() * 8.);
    let (dx, dy) = (p[0] - origin[0], p[1] - origin[1]);
    match snap {
        Snap::Grid => return p,
        Snap::Square => {
            let side = dx.abs().max(dy.abs());
            return [origin[0] + side.copysign(dx), origin[1] + side.copysign(dy)];
        }
        Snap::Angle => {}
    }
    let len = dx.hypot(dy);
    if len < 0.001 {
        return origin;
    }
    let quarter = std::f32::consts::FRAC_PI_4;
    let (sin, cos) = ((dy.atan2(dx) / quarter).round() * quarter).sin_cos();
    [origin[0] + cos * len, origin[1] + sin * len]
}

impl Item {
    pub fn new(shape: Shape, color: Color, width: f32) -> Item {
        Item { shape, color, width, size: SIZE, fill: false, head: Head::Filled, angle: 0. }
    }

    pub fn can_rotate(&self) -> bool {
        matches!(self.shape, Shape::Rect(..) | Shape::Ellipse(..) | Shape::Callout { .. } | Shape::Image { .. })
    }

    pub fn center(&self) -> Point {
        let [l, t, r, b] = self.bounds();
        [(l + r) / 2., (t + b) / 2.]
    }

    /// `p` turned by the mark's angle about its middle (`back`: the other way, into the
    /// space where its box is axis-aligned).
    pub fn turned(&self, p: Point, back: bool) -> Point {
        if self.angle == 0. {
            return p;
        }
        let (c, (sin, cos)) = (self.center(), (if back { -self.angle } else { self.angle }).to_radians().sin_cos());
        let d = [p[0] - c[0], p[1] - c[1]];
        [c[0] + d[0] * cos - d[1] * sin, c[1] + d[0] * sin + d[1] * cos]
    }

    /// The corners of its box as they stand on the image, clockwise from the top left.
    pub fn outline(&self) -> [Point; 4] {
        let [l, t, r, b] = self.bounds();
        [[l, t], [r, t], [r, b], [l, b]].map(|p| self.turned(p, false))
    }

    /// Where the rotation grip sits: `distance` above the middle of the top edge.
    pub fn grip(&self, distance: f32) -> Option<Point> {
        let [l, t, r, _] = self.bounds();
        self.can_rotate().then(|| self.turned([(l + r) / 2., t - distance], false))
    }

    /// Turns the mark so its grip points at `p`; `snap` keeps to steps of 15 degrees.
    pub fn rotate_to(&mut self, p: Point, snap: bool) {
        if !self.can_rotate() {
            return;
        }
        let c = self.center();
        // The grip is straight up at 0 degrees.
        let angle = (p[0] - c[0]).atan2(c[1] - p[1]).to_degrees();
        self.angle = if snap { (angle / 15.).round() * 15. } else { angle } % 360.;
    }

    /// Moves the end of a drag that began at `start` to `p`. A stroke keeps samples at
    /// least a third of its width apart, so a fast mouse does not pile up points.
    pub fn drag_to(&mut self, start: Point, p: Point, mods: Mods) {
        let min = (self.width / 3.).max(0.75);
        let snap = self.shape.snap();
        if let Some((a, b)) = self.shape.corners_mut() {
            *b = if mods.shift { constrain(snap, start, p) } else { p };
            // Alt (as in Figma): the press point is the middle, its corner mirrors the pointer.
            *a = if mods.alt { [2. * start[0] - b[0], 2. * start[1] - b[1]] } else { start };
            return;
        }
        match &mut self.shape {
            Shape::Pen(points) | Shape::Highlight(points) => {
                if points.last().is_none_or(|&last| dist(last, p) >= min) {
                    points.push(p);
                }
            }
            Shape::Step { at, .. } => *at = p,
            _ => {}
        }
    }

    /// The release point always lands, even inside the sampling distance.
    pub fn release_at(&mut self, start: Point, p: Point, mods: Mods) {
        match &mut self.shape {
            Shape::Pen(points) | Shape::Highlight(points) if points.last() != Some(&p) => points.push(p),
            _ => self.drag_to(start, p, mods),
        }
        // A click that slipped is still a click: the marker sits on its point, no leader.
        if let Shape::Step { at, source, .. } = &mut self.shape
            && let Some(s) = *source
            && dist(*at, s) < STEP_DRAG
        {
            (*at, *source) = (s, None);
        }
    }

    /// A drag shape shorter than 3 px is a slipped click, not a shape.
    pub fn is_tiny(&self) -> bool {
        match &self.shape {
            Shape::Magnify { src: None, .. } => true,
            Shape::Text { text, .. } => text.trim().is_empty(),
            shape => shape.clone().corners_mut().is_some_and(|(a, b)| dist(*a, *b) < 3.),
        }
    }

    /// The box around the mark (left, top, right, bottom).
    pub fn bounds(&self) -> [f32; 4] {
        let span = |points: &[Point]| {
            points.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |[l, t, r, b], p| [l.min(p[0]), t.min(p[1]), r.max(p[0]), b.max(p[1])])
        };
        match &self.shape {
            Shape::Pen(points) | Shape::Highlight(points) => span(points),
            Shape::Step { at, .. } => {
                let r = step_radius(self.size);
                [at[0] - r, at[1] - r, at[0] + r, at[1] + r]
            }
            Shape::Text { at, text } => text_bounds(*at, text, self.size),
            shape => shape.clone().corners_mut().map(|(a, b)| span(&[*a, *b])).unwrap_or_default(),
        }
    }

    fn is_line(&self) -> bool {
        matches!(self.shape, Shape::Line(..) | Shape::Arrow(..) | Shape::Measure { boxed: false, .. })
    }

    /// annotAt for one mark: a stroke or an outline is hit near its ink, anything solid
    /// anywhere inside.
    pub fn hit(&self, p: Point) -> bool {
        let p = self.turned(p, true);
        let tol = (self.width / 2. + 3.).max(6.);
        let near = |a: Point, b: Point| {
            let (d, len2) = ([b[0] - a[0], b[1] - a[1]], dist(a, b).powi(2));
            let t = if len2 < 1. { 0. } else { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0., 1.) };
            dist(p, [a[0] + t * d[0], a[1] + t * d[1]]) <= tol
        };
        let [l, t, r, b] = self.bounds();
        let inside = |grow: f32| p[0] >= l - grow && p[0] <= r + grow && p[1] >= t - grow && p[1] <= b + grow;
        match &self.shape {
            Shape::Pen(points) => (0..points.len()).any(|i| near(points[i], points[(i + 1).min(points.len() - 1)])),
            Shape::Line(a, b) | Shape::Arrow(a, b) | Shape::Measure { a, b, boxed: false } => near(*a, *b),
            Shape::Step { at, .. } => dist(*at, p) <= step_radius(self.size),
            Shape::Ellipse(..) => {
                let (rx, ry) = ((r - l) / 2., (b - t) / 2.);
                if rx < 0.5 || ry < 0.5 {
                    return false;
                }
                let d = (((p[0] - l - rx) / rx).powi(2) + ((p[1] - t - ry) / ry).powi(2)).sqrt();
                if self.fill { d <= 1. } else { (d - 1.).abs() <= tol / rx.max(ry) }
            }
            Shape::Rect(..) | Shape::Measure { .. } | Shape::Callout { .. } if !self.fill => inside(tol) && !inside(-tol),
            _ => inside(0.),
        }
    }

    /// The points the selected mark is resized by: a line's two ends, a box's corners and
    /// sides row by row, none for the marks that only move (pen, highlight, text, step).
    pub fn handles(&self) -> Vec<Point> {
        let [l, t, r, b] = self.bounds();
        let (cx, cy) = ((l + r) / 2., (t + b) / 2.);
        match self.shape.clone().corners_mut() {
            Some((a, b)) if self.is_line() => vec![*a, *b],
            Some(_) => [[l, t], [cx, t], [r, t], [l, cy], [r, cy], [l, b], [cx, b], [r, b]].map(|p| self.turned(p, false)).to_vec(),
            None => Vec::new(),
        }
    }

    /// The handle nearest to `p` within `reach`: on a small mark a corner and the side
    /// next to it are both in range.
    pub fn handle_at(&self, p: Point, reach: f32) -> Option<usize> {
        let near = self.handles().into_iter().map(|h| dist(h, p)).enumerate().filter(|(_, d)| *d <= reach);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    /// Moves handle `handle` of `handles` to `p`.
    pub fn resize(&mut self, handle: usize, p: Point) {
        if self.angle != 0. && handle < 8 {
            // In the mark's own space, then moved back so the handle across from the
            // dragged one stays where it was: the new box turns about a new middle.
            let (fixed, p) = (self.handles()[7 - handle], self.turned(p, true));
            let angle = std::mem::take(&mut self.angle);
            self.resize(handle, p);
            self.angle = angle;
            let now = self.handles()[7 - handle];
            return self.move_by([fixed[0] - now[0], fixed[1] - now[1]]);
        }
        let (line, [mut l, mut t, mut r, mut b]) = (self.is_line(), self.bounds());
        let Some((a, c)) = self.shape.corners_mut() else { return };
        if line {
            *(if handle == 0 { a } else { c }) = p;
            return;
        }
        match handle {
            0 | 3 | 5 => l = p[0],
            2 | 4 | 7 => r = p[0],
            _ => {}
        }
        match handle {
            0..=2 => t = p[1],
            5..=7 => b = p[1],
            _ => {}
        }
        (*a, *c) = ([l, t], [r, b]);
    }

    /// A step's leader keeps pointing at its source and a loupe keeps showing its own.
    pub fn move_by(&mut self, d: Point) {
        let shift = |p: &mut Point| *p = [p[0] + d[0], p[1] + d[1]];
        if let Some((a, b)) = self.shape.corners_mut() {
            shift(a);
            shift(b);
            return;
        }
        match &mut self.shape {
            Shape::Pen(points) | Shape::Highlight(points) => points.iter_mut().for_each(shift),
            Shape::Step { at, .. } | Shape::Text { at, .. } => shift(at),
            _ => {}
        }
    }

    /// Ends a drag inside `bounds` (left, top, right, bottom). The magnifier's drag picked
    /// its source: the mark becomes the loupe, twice as large, centred on the source and
    /// kept inside the bounds. A source under 4 px stays unplaced, so `add` drops it.
    pub fn place(&mut self, bounds: [f32; 4]) {
        let Shape::Magnify { a, b, src } = &mut self.shape else { return };
        let side = |i: usize| {
            let (lo, hi) = (a[i].min(b[i]).max(bounds[i]), a[i].max(b[i]).min(bounds[i + 2]));
            let size = (2. * (hi - lo)).min(bounds[i + 2] - bounds[i]);
            let at = ((lo + hi - size) / 2.).min(bounds[i + 2] - size).max(bounds[i]);
            (hi - lo >= 4.).then_some((lo, hi, at, at + size))
        };
        if let (Some((l, r, x0, x1)), Some((t, btm, y0, y1))) = (side(0), side(1)) {
            (*a, *b, *src) = ([x0, y0], [x1, y1], Some([l, t, r, btm]));
        }
    }
}

/// The items and their undo and redo stacks. A snapshot keeps the step counter, so undoing
/// a marker hands its number to the next one, and the base: whatever the items lie on (the
/// editor's picture, nothing on the overlay), so a crop is one more step of the same history.
#[derive(Default)]
pub struct Annotations<B = ()> {
    items: Vec<Item>,
    steps: u32,
    base: B,
    undo: Vec<(Vec<Item>, u32, B)>,
    redo: Vec<(Vec<Item>, u32, B)>,
    /// Counts every undo step taken, undone or redone: what "edited since the save" compares.
    changes: u64,
}

impl<B: Clone> Annotations<B> {
    pub fn on(base: B) -> Self {
        Annotations { items: Vec::new(), steps: 0, base, undo: Vec::new(), redo: Vec::new(), changes: 0 }
    }

    pub fn changes(&self) -> u64 {
        self.changes
    }

    pub fn base(&self) -> &B {
        &self.base
    }

    /// A new base with the items that go on it, as one undo step.
    pub fn rebase(&mut self, base: B, items: Vec<Item>) {
        self.push_undo();
        (self.base, self.items) = (base, items);
    }

    /// Every mark to change in place, as one undo step when `undoable`.
    pub fn edit_all(&mut self, undoable: bool) -> &mut Vec<Item> {
        if undoable {
            self.push_undo();
        }
        &mut self.items
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds a finished item unless it is tiny; says whether it was added.
    pub fn add(&mut self, mut item: Item) -> bool {
        if item.is_tiny() {
            return false;
        }
        self.push_undo();
        if let Shape::Step { n, .. } = &mut item.shape {
            self.steps += 1;
            *n = self.steps;
        }
        self.items.push(item);
        true
    }

    /// The number the next step marker gets, for the one being dragged out.
    pub fn next_step(&self) -> u32 {
        self.steps + 1
    }

    /// Places the next numbered step marker, without a leader.
    pub fn add_step(&mut self, at: Point, color: Color) {
        self.add(Item::new(Shape::Step { at, n: 0, source: None }, color, 2.));
    }

    /// The topmost mark under `p`.
    pub fn hit(&self, p: Point) -> Option<usize> {
        self.items.iter().rposition(|item| item.hit(p))
    }

    /// Mark `index` to change in place. `undoable` makes what it is now an undo step: set
    /// it for the first change of a drag only.
    pub fn edit(&mut self, index: usize, undoable: bool) -> Option<&mut Item> {
        if undoable && index < self.items.len() {
            self.push_undo();
        }
        self.items.get_mut(index)
    }

    /// Deletes a mark. The step markers left keep their numbers.
    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.push_undo();
            self.items.remove(index);
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        self.changes += 1;
        self.redo.push((std::mem::take(&mut self.items), self.steps, self.base.clone()));
        (self.items, self.steps, self.base) = s;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.changes += 1;
        self.undo.push((std::mem::take(&mut self.items), self.steps, self.base.clone()));
        (self.items, self.steps, self.base) = s;
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn push_undo(&mut self) {
        if self.undo.len() == HISTORY {
            self.undo.remove(0);
        }
        self.undo.push((self.items.clone(), self.steps, self.base.clone()));
        self.redo.clear();
        self.changes += 1;
    }
}

pub fn step_radius(size: f32) -> f32 {
    (size * 0.9).max(14.)
}

/// The leader of a marker pulled away from `source`: a wedge from two points on the
/// circle's edge to its tip on the source. None while the source is under the circle.
pub fn step_leader(at: Point, source: Point, r: f32) -> Option<[Point; 3]> {
    let len = dist(at, source);
    if len <= r {
        return None;
    }
    let d = [(source[0] - at[0]) / len, (source[1] - at[1]) / len];
    let half = r * 0.35;
    let along = (r * r - half * half).sqrt();
    let base = |s: f32| [at[0] + d[0] * along - d[1] * half * s, at[1] + d[1] * along + d[0] * half * s];
    Some([source, base(1.), base(-1.)])
}

pub fn arrow_head_len(width: f32) -> f32 {
    (width * 4.5).max(12.)
}

/// An arrow as drawArrowHead paints it: the shaft (flat caps, stopped short of the tip so
/// it never pokes through, and left out when the arrow is shorter than its head) and the
/// head triangle, tip first.
pub fn arrow_parts(tail: Point, tip: Point, width: f32) -> (Option<(Point, Point)>, Option<[Point; 3]>) {
    let len = dist(tail, tip);
    let head = arrow_head_len(width);
    let shaft = (len > head * 0.9).then(|| {
        let k = 1. - head * 0.82 / len;
        (tail, [tail[0] + (tip[0] - tail[0]) * k, tail[1] + (tip[1] - tail[1]) * k])
    });
    let triangle = (len >= 1.).then(|| {
        let d = [(tail[0] - tip[0]) / len * head, (tail[1] - tip[1]) / len * head];
        let (sin, cos) = 26f32.to_radians().sin_cos();
        let rot = |s: f32| [tip[0] + d[0] * cos - d[1] * s, tip[1] + d[0] * s + d[1] * cos];
        [tip, rot(sin), rot(-sin)]
    });
    (shaft, triangle)
}

fn dist(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_ink_and_the_topmost_mark() {
        let mut rect = Item::new(Shape::Rect([10., 10.], [110., 90.]), DEFAULT_COLOR, 4.);
        assert!(rect.hit([10., 50.]) && rect.hit([114., 50.]) && !rect.hit([60., 50.]) && !rect.hit([120., 50.]));
        rect.fill = true;
        assert!(rect.hit([60., 50.]));
        let ring = Item::new(Shape::Ellipse([0., 0.], [100., 60.]), DEFAULT_COLOR, 4.);
        assert!(ring.hit([100., 30.]) && ring.hit([50., 3.]) && !ring.hit([50., 30.]) && !ring.hit([2., 2.]));
        let arrow = Item::new(Shape::Arrow([0., 0.], [100., 100.]), DEFAULT_COLOR, 4.);
        assert!(arrow.hit([52., 48.]) && arrow.hit([103., 103.]) && !arrow.hit([60., 40.]) && !arrow.hit([110., 110.]));
        let pen = Item::new(Shape::Pen(vec![[0., 0.], [50., 0.], [50., 50.]]), DEFAULT_COLOR, 2.);
        assert!(pen.hit([25., 5.]) && pen.hit([46., 30.]) && !pen.hit([25., 25.]));
        assert!(Item::new(Shape::Pen(vec![[5., 5.]]), DEFAULT_COLOR, 2.).hit([8., 8.]), "a dot");
        let step = Item::new(Shape::Step { at: [50., 50.], n: 1, source: Some([200., 50.]) }, DEFAULT_COLOR, 2.);
        assert!(step.hit([60., 60.]) && !step.hit([68., 68.]) && !step.hit([150., 50.]));
        assert!(Item::new(Shape::Blur([0., 0.], [40., 40.]), DEFAULT_COLOR, 2.).hit([20., 20.]));

        let mut marks = <Annotations>::default();
        marks.add(Item::new(Shape::Blur([0., 0.], [100., 100.]), DEFAULT_COLOR, 2.));
        marks.add(line([0., 50.], [100., 50.]));
        assert_eq!((marks.hit([50., 52.]), marks.hit([50., 80.]), marks.hit([150., 80.])), (Some(1), Some(0), None));
    }

    #[test]
    fn handles_resize_and_marks_move() {
        let mut rect = Item::new(Shape::Rect([110., 90.], [10., 10.]), DEFAULT_COLOR, 4.);
        assert_eq!(rect.handles(), [[10., 10.], [60., 10.], [110., 10.], [10., 50.], [110., 50.], [10., 90.], [60., 90.], [110., 90.]]);
        assert_eq!((rect.handle_at([108., 88.], HANDLE_REACH), rect.handle_at([60., 50.], HANDLE_REACH)), (Some(7), None));
        // 20 px tall: the corner wins over the side handle 10 px away from it.
        assert_eq!(Item::new(Shape::Rect([0., 0.], [100., 20.]), DEFAULT_COLOR, 4.).handle_at([1., 3.], HANDLE_REACH), Some(0));
        rect.resize(7, [150., 120.]);
        assert_eq!(rect.bounds(), [10., 10., 150., 120.]);
        rect.resize(3, [30., 999.]);
        assert_eq!(rect.bounds(), [30., 10., 150., 120.], "a side handle moves one edge");
        rect.resize(1, [999., 200.]);
        assert_eq!(rect.bounds(), [30., 120., 150., 200.], "dragged past the far edge it flips");
        rect.move_by([-30., 5.]);
        assert_eq!(rect.bounds(), [0., 125., 120., 205.]);

        let mut arrow = Item::new(Shape::Arrow([100., 100.], [20., 30.]), DEFAULT_COLOR, 4.);
        assert_eq!(arrow.handles(), [[100., 100.], [20., 30.]]);
        arrow.resize(1, [50., 60.]);
        assert_eq!(arrow.shape, Shape::Arrow([100., 100.], [50., 60.]), "the tip moves, the arrow keeps its direction");

        let mut step = Item::new(Shape::Step { at: [50., 50.], n: 3, source: Some([90., 50.]) }, DEFAULT_COLOR, 2.);
        step.move_by([10., 10.]);
        assert_eq!(step.shape, Shape::Step { at: [60., 60.], n: 3, source: Some([90., 50.]) });
        let mut pen = Item::new(Shape::Pen(vec![[0., 0.], [5., 9.]]), DEFAULT_COLOR, 2.);
        pen.move_by([1., 2.]);
        assert_eq!((pen.shape.clone(), pen.handles().len(), step.handles().len()), (Shape::Pen(vec![[1., 2.], [6., 11.]]), 0, 0));
    }

    #[test]
    fn a_turned_box_is_hit_resized_and_gripped_where_it_stands() {
        let mut r = Item::new(Shape::Rect([0., 40.], [100., 60.]), DEFAULT_COLOR, 4.);
        r.fill = true;
        assert_eq!(r.grip(24.), Some([50., 16.]));
        r.rotate_to([100., 50.], false);
        assert_eq!(r.angle, 90.);
        // A quarter turn: the wide box now stands tall about its middle (50, 50).
        assert!(r.hit([50., 5.]) && !r.hit([5., 50.]));
        let near = |a: Point, b: Point| dist(a, b) < 1e-3;
        assert!(near(r.outline()[0], [60., 0.]) && near(r.handles()[7], [40., 100.]) && near(r.grip(24.).unwrap(), [84., 50.]));
        // Its bottom-right handle pulled down: the top-left one across from it stays put.
        r.resize(7, [40., 140.]);
        assert!(near(r.handles()[0], [60., 0.]) && near(r.handles()[7], [40., 140.]), "{:?}", r.handles());
        r.rotate_to([57., 0.], true);
        assert_eq!(r.angle, 0., "snapped to 15 degree steps");
        let mut pen = Item::new(Shape::Pen(vec![[0., 0.], [9., 9.]]), DEFAULT_COLOR, 2.);
        pen.rotate_to([50., 0.], false);
        assert!(pen.angle == 0. && pen.grip(24.).is_none());
    }

    #[test]
    fn rebase_is_an_undo_step_with_its_base() {
        let mut a = Annotations::on(1u8);
        a.add(line([0., 0.], [10., 10.]));
        a.rebase(2, Vec::new());
        assert!(*a.base() == 2 && a.is_empty());
        assert!(a.undo() && *a.base() == 1 && a.items().len() == 1);
        assert!(a.redo() && *a.base() == 2 && a.is_empty());
    }

    #[test]
    fn a_drag_and_a_delete_are_one_undo_step_each() {
        let mut marks = <Annotations>::default();
        marks.add(line([0., 0.], [10., 10.]));
        marks.add(line([20., 0.], [30., 10.]));
        for (i, dx) in [5., 9.].into_iter().enumerate() {
            let mut moved = line([0., 0.], [10., 10.]);
            moved.move_by([dx, 0.]);
            *marks.edit(0, i == 0).unwrap() = moved;
        }
        assert_eq!(marks.items()[0].shape, Shape::Line([9., 0.], [19., 10.]));
        marks.remove(0);
        assert_eq!(marks.items().len(), 1);
        assert!(marks.edit(5, true).is_none());
        marks.remove(5);
        assert!(marks.undo() && marks.items().len() == 2 && marks.items()[0].shape == Shape::Line([9., 0.], [19., 10.]));
        assert!(marks.undo() && marks.items()[0].shape == Shape::Line([0., 0.], [10., 10.]));
        assert!(marks.undo() && marks.undo() && !marks.undo(), "out of range changed nothing");
    }

    fn line(a: Point, b: Point) -> Item {
        Item::new(Shape::Line(a, b), DEFAULT_COLOR, DEFAULT_WIDTH)
    }

    #[test]
    fn undo_redo_keep_step_numbers() {
        let mut a = <Annotations>::default();
        a.add_step([10., 10.], DEFAULT_COLOR);
        a.add_step([20., 10.], DEFAULT_COLOR);
        assert!(a.undo());
        a.add_step([30., 10.], DEFAULT_COLOR);
        assert_eq!(a.items()[1].shape, Shape::Step { at: [30., 10.], n: 2, source: None });
        assert!(!a.can_redo(), "a new item drops the redo stack");
        assert!(a.undo() && a.undo());
        assert!(a.is_empty() && !a.undo());
        assert!(a.redo());
        assert_eq!(a.items().len(), 1);
        a.add_step([0., 0.], DEFAULT_COLOR);
        assert_eq!(a.items()[1].shape, Shape::Step { at: [0., 0.], n: 2, source: None });
    }

    fn step(press: Point, release: Point) -> Item {
        let mut s = Item::new(Shape::Step { at: press, n: 0, source: Some(press) }, DEFAULT_COLOR, 2.);
        s.drag_to(press, [press[0] + 50., press[1]], Mods::default());
        s.release_at(press, release, Mods::default());
        s
    }

    #[test]
    fn dragged_step_keeps_its_source_and_a_click_does_not() {
        let mut a = <Annotations>::default();
        a.add(step([10., 10.], [12., 12.]));
        a.add(step([10., 10.], [90., 40.]));
        assert_eq!(a.items()[0].shape, Shape::Step { at: [10., 10.], n: 1, source: None });
        assert_eq!(a.items()[1].shape, Shape::Step { at: [90., 40.], n: 2, source: Some([10., 10.]) });
        assert!(a.undo());
        assert_eq!(a.next_step(), 2);
    }

    #[test]
    fn leader_runs_from_the_circle_edge_to_the_source() {
        let r = step_radius(SIZE);
        assert!(step_leader([50., 50.], [49. + r, 50.], r).is_none());
        let [tip, l, rt] = step_leader([50., 50.], [150., 50.], r).unwrap();
        assert_eq!(tip, [150., 50.]);
        for b in [l, rt] {
            assert!((dist(b, [50., 50.]) - r).abs() < 1e-3 && b[0] > 50.);
        }
        assert!((l[1] + rt[1] - 100.).abs() < 1e-4 && (l[1] - rt[1]).abs() > 10.);
    }

    #[test]
    fn tiny_drags_are_dropped() {
        let mut a = <Annotations>::default();
        assert!(!a.add(line([5., 5.], [6., 7.])));
        assert!(a.add(line([5., 5.], [8., 7.])));
        assert!(!a.can_redo() && a.can_undo());
    }

    #[test]
    fn strokes_sample_and_keep_the_release_point() {
        let mut pen = Item::new(Shape::Pen(vec![[0., 0.]]), DEFAULT_COLOR, 6.);
        let m = Mods::default();
        pen.drag_to([0., 0.], [1., 0.], m);
        pen.drag_to([0., 0.], [2., 0.], m);
        pen.release_at([0., 0.], [2.5, 0.], m);
        assert_eq!(pen.shape, Shape::Pen(vec![[0., 0.], [2., 0.], [2.5, 0.]]));
    }

    #[test]
    fn shift_constrains_and_alt_draws_from_the_centre() {
        let near = |a: Point, b: Point| dist(a, b) < 1e-3;
        // (131, 52) snaps to (128, 56): 21 degrees goes to 0 at the same length, 42 to 45.
        let len = 118f32.hypot(46.);
        assert!(near(constrain(Snap::Angle, [10., 10.], [131., 52.]), [10. + len, 10.]));
        assert!(near(constrain(Snap::Angle, [0., 0.], [80., 72.]), [80f32.hypot(72.) / 2f32.sqrt(); 2]));
        assert!(near(constrain(Snap::Angle, [0., 0.], [-3., -81.]), [0., -80.]));
        assert_eq!(constrain(Snap::Square, [10., 10.], [131., 52.]), [128., 128.]);
        assert_eq!(constrain(Snap::Square, [100., 100.], [60., 131.]), [64., 136.]);
        assert_eq!(constrain(Snap::Angle, [8., 8.], [9., 9.]), [8., 8.]);
        assert_eq!(constrain(Snap::Grid, [8., 8.], [21., 3.]), [24., 0.]);

        let mut r = Item::new(Shape::Rect([50., 50.], [50., 50.]), DEFAULT_COLOR, 2.);
        r.drag_to([50., 50.], [70., 60.], Mods { shift: false, alt: true });
        assert_eq!(r.shape, Shape::Rect([30., 40.], [70., 60.]));
        r.drag_to([50., 50.], [70., 60.], Mods { shift: true, alt: true });
        assert_eq!(r.shape, Shape::Rect([28., 28.], [72., 72.]));
        // Letting go of Alt mid-drag goes back to the press corner.
        r.release_at([50., 50.], [70., 60.], Mods::default());
        assert_eq!(r.shape, Shape::Rect([50., 50.], [70., 60.]));
        let mut l = Item::new(Shape::Arrow([0., 0.], [0., 0.]), DEFAULT_COLOR, 2.);
        l.drag_to([0., 0.], [3., 81.], Mods { shift: true, alt: false });
        assert!(matches!(l.shape, Shape::Arrow(a, b) if a == [0., 0.] && near(b, [0., 80.])));
    }

    #[test]
    fn magnifier_drag_becomes_a_loupe_twice_its_source() {
        let loupe = |a: Point, b: Point| {
            let mut m = Item::new(Shape::Magnify { a, b, src: None }, DEFAULT_COLOR, 2.);
            m.place([0., 0., 200., 100.]);
            m
        };
        assert_eq!(loupe([60., 40.], [100., 60.]).shape, Shape::Magnify { a: [40., 30.], b: [120., 70.], src: Some([60., 40., 100., 60.]) });
        // Pushed back inside, and never larger than the bounds.
        assert_eq!(loupe([10., 10.], [-20., 90.]).shape, Shape::Magnify { a: [0., 0.], b: [20., 100.], src: Some([0., 10., 10., 90.]) });
        let mut a = <Annotations>::default();
        assert!(!a.add(loupe([50., 50.], [53., 80.])), "a source under 4 px is no loupe");
        assert!(a.add(loupe([50., 50.], [60., 80.])));
    }

    #[test]
    fn arrow_geometry() {
        let (shaft, head) = arrow_parts([0., 0.], [100., 0.], 4.);
        let (a, b) = shaft.unwrap();
        assert_eq!(a, [0., 0.]);
        assert!((b[0] - (100. - 18. * 0.82)).abs() < 1e-3 && b[1] == 0.);
        let [tip, l, r] = head.unwrap();
        assert_eq!(tip, [100., 0.]);
        let back = 100. - 18. * 26f32.to_radians().cos();
        assert!((l[0] - back).abs() < 1e-3 && (r[0] - back).abs() < 1e-3);
        assert!((l[1] + r[1]).abs() < 1e-4 && (l[1].abs() - 18. * 26f32.to_radians().sin()).abs() < 1e-3);
        assert!(arrow_parts([0., 0.], [15., 0.], 4.).0.is_none(), "no shaft under 0.9 head lengths");
    }
}
