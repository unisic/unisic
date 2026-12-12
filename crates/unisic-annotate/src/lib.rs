//! Annotations drawn on a capture, after unisic's AnnotationCanvas: the items in image
//! pixels, their undo history, and `composite`, which burns them into the image.

mod raster;

pub use raster::composite;

pub type Point = [f32; 2];
/// Straight (not premultiplied) RGBA.
pub type Color = [u8; 4];

/// The stroke a new item starts with (m_color, m_strokeWidth).
pub const DEFAULT_COLOR: Color = [0xFF, 0x47, 0x57, 0xFF];
pub const DEFAULT_WIDTH: f32 = 4.;
/// The highlighter's colour until the user picks one.
pub const HIGHLIGHT_COLOR: Color = [255, 234, 112, 255];
/// m_stepSize; a marker's radius is max(14, 0.9 * size).
pub const STEP_SIZE: f32 = 22.;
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
    /// Centre and number.
    Step(Point, u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub shape: Shape,
    pub color: Color,
    pub width: f32,
}

impl Item {
    /// Moves the end of a drag to `p`. A stroke keeps samples at least a third of its
    /// width apart, so a fast mouse does not pile up points.
    pub fn drag_to(&mut self, p: Point) {
        let min = (self.width / 3.).max(0.75);
        match &mut self.shape {
            Shape::Pen(points) | Shape::Highlight(points) => {
                if points.last().is_none_or(|&last| dist(last, p) >= min) {
                    points.push(p);
                }
            }
            Shape::Line(_, b) | Shape::Arrow(_, b) | Shape::Rect(_, b) | Shape::Ellipse(_, b) => *b = p,
            Shape::Step(..) => {}
        }
    }

    /// The release point always lands, even inside the sampling distance.
    pub fn release_at(&mut self, p: Point) {
        match &mut self.shape {
            Shape::Pen(points) | Shape::Highlight(points) if points.last() != Some(&p) => points.push(p),
            _ => self.drag_to(p),
        }
    }

    /// A drag shape shorter than 3 px is a slipped click, not a shape.
    pub fn is_tiny(&self) -> bool {
        match self.shape {
            Shape::Line(a, b) | Shape::Arrow(a, b) | Shape::Rect(a, b) | Shape::Ellipse(a, b) => dist(a, b) < 3.,
            _ => false,
        }
    }
}

/// The items and their undo and redo stacks. A snapshot keeps the step counter, so undoing
/// a marker hands its number to the next one.
#[derive(Default)]
pub struct Annotations {
    items: Vec<Item>,
    steps: u32,
    undo: Vec<(Vec<Item>, u32)>,
    redo: Vec<(Vec<Item>, u32)>,
}

impl Annotations {
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds a finished item unless it is tiny; says whether it was added.
    pub fn add(&mut self, item: Item) -> bool {
        if item.is_tiny() {
            return false;
        }
        self.push_undo();
        self.items.push(item);
        true
    }

    /// Places the next numbered step marker.
    pub fn add_step(&mut self, at: Point, color: Color) {
        self.push_undo();
        self.steps += 1;
        self.items.push(Item { shape: Shape::Step(at, self.steps), color, width: 2. });
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        self.redo.push((std::mem::take(&mut self.items), self.steps));
        (self.items, self.steps) = s;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.undo.push((std::mem::take(&mut self.items), self.steps));
        (self.items, self.steps) = s;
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
        self.undo.push((self.items.clone(), self.steps));
        self.redo.clear();
    }
}

pub fn step_radius() -> f32 {
    (STEP_SIZE * 0.9).max(14.)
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

    fn line(a: Point, b: Point) -> Item {
        Item { shape: Shape::Line(a, b), color: DEFAULT_COLOR, width: DEFAULT_WIDTH }
    }

    #[test]
    fn undo_redo_keep_step_numbers() {
        let mut a = Annotations::default();
        a.add_step([10., 10.], DEFAULT_COLOR);
        a.add_step([20., 10.], DEFAULT_COLOR);
        assert!(a.undo());
        a.add_step([30., 10.], DEFAULT_COLOR);
        assert_eq!(a.items()[1].shape, Shape::Step([30., 10.], 2));
        assert!(!a.can_redo(), "a new item drops the redo stack");
        assert!(a.undo() && a.undo());
        assert!(a.is_empty() && !a.undo());
        assert!(a.redo());
        assert_eq!(a.items().len(), 1);
        a.add_step([0., 0.], DEFAULT_COLOR);
        assert_eq!(a.items()[1].shape, Shape::Step([0., 0.], 2));
    }

    #[test]
    fn tiny_drags_are_dropped() {
        let mut a = Annotations::default();
        assert!(!a.add(line([5., 5.], [6., 7.])));
        assert!(a.add(line([5., 5.], [8., 7.])));
        assert!(!a.can_redo() && a.can_undo());
    }

    #[test]
    fn strokes_sample_and_keep_the_release_point() {
        let mut pen = Item { shape: Shape::Pen(vec![[0., 0.]]), color: DEFAULT_COLOR, width: 6. };
        pen.drag_to([1., 0.]);
        pen.drag_to([2., 0.]);
        pen.release_at([2.5, 0.]);
        assert_eq!(pen.shape, Shape::Pen(vec![[0., 0.], [2., 0.], [2.5, 0.]]));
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
