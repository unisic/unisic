//! Annotations drawn on a capture, after unisic's AnnotationCanvas: the items in image
//! pixels, their undo history, and `composite`, which burns them into the image.

pub mod ocr;
mod raster;
mod text;

pub use raster::{composite, composite_over};
pub use text::{Layout, TextStyle, callout_at, callout_tail_height, families as font_families, fit_callout, measure, text_bounds};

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
/// A blur's strength, the original's, which is also the least: under it text could be read.
pub const BLUR: f32 = 10.;
/// A filled shape's inside until the user picks a colour (m_fillColor).
pub const FILL_COLOR: Color = [255, 71, 87, 60];
/// A step marker released closer than this to its press is a click.
pub const STEP_DRAG: f32 = 4.;
/// How far above its top edge a selected mark's rotation grip sits, in screen pixels.
pub const GRIP_DISTANCE: f32 = 32.;
/// Undo depth (pushUndo).
const HISTORY: usize = 100;
/// What the distinct bases of the undo stack may weigh together, but for its last 8 entries.
const HISTORY_BYTES: usize = 256 << 20;
/// Changes of one property of one mark within this long are one undo step.
const COALESCE: std::time::Duration = std::time::Duration::from_millis(900);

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
    /// Its strength: the side of the block each blurred pixel averages.
    Blur(Point, Point, f32),
    /// Its cell is max(8, 3 * width).
    Pixelate(Point, Point),
    /// A hole in the dim that every spotlight shares, a box or the ellipse in it, and the
    /// look of that shared outside (the drawing keeps it the same on all of them).
    Spotlight { a: Point, b: Point, round: bool, outside: Outside },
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
    /// A picture pasted or inserted over the image, scaled into the box; `src` is the part
    /// of it shown (left, top, right, bottom in its own pixels), None for all of it.
    Image { a: Point, b: Point, picture: std::sync::Arc<Picture>, src: Option<[f32; 4]> },
    /// A highlighter band: a box multiplied onto the image (Rect mode, a text-aware
    /// stroke's lines, highlighted OCR text).
    Band(Point, Point),
    /// Only while dragged: the sticker fitted into the box, its aspect kept.
    Sticker { a: Point, b: Point, picture: std::sync::Arc<Picture> },
    /// Only while dragged: the band of columns (a drag wider than tall) or rows that a cut
    /// out takes away.
    CutOut(Point, Point),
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
            Shape::Blur(a, b, _) | Shape::Pixelate(a, b) | Shape::Spotlight { a, b, .. } | Shape::Magnify { a, b, .. } => Some((a, b)),
            Shape::Callout { a, b, .. } | Shape::Measure { a, b, .. } | Shape::Erase(a, b) | Shape::Image { a, b, .. } => Some((a, b)),
            Shape::Band(a, b) | Shape::Sticker { a, b, .. } | Shape::CutOut(a, b) => Some((a, b)),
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
    /// An open head at each end; the port's own, after the original's three.
    BothOpen,
}

impl Head {
    /// A head at the tail too.
    pub fn both(self) -> bool {
        matches!(self, Head::Both | Head::BothOpen)
    }

    /// Two strokes instead of the triangle.
    pub fn open(self) -> bool {
        matches!(self, Head::Open | Head::BothOpen)
    }
}

/// How the area outside the spotlights looks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Outside {
    /// Blurred as well as darkened (spotBlur).
    pub blur: bool,
    /// How dark, in percent.
    pub dim: u8,
    /// How soft the blur: the picture is taken down to 1/soft of its size and back up.
    pub soft: u8,
}

impl Outside {
    pub const DIM: (u8, u8) = (0, 90);
    pub const SOFT: (u8, u8) = (2, 40);
}

impl Default for Outside {
    /// The original's look: alpha 150 of 255, a twelfth.
    fn default() -> Self {
        Outside { blur: false, dim: 59, soft: 12 }
    }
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
    /// How far a bent line's or arrow's middle is off the middle between its ends; [0, 0] is straight.
    pub bend: Point,
    /// Degrees clockwise about the middle of its box. Only what `can_rotate` accepts holds
    /// one: the effect marks sample the image through an axis-aligned box.
    pub angle: f32,
    /// Corner radius in image pixels, for rectangular marks (`can_round`).
    pub radius: f32,
    /// What `fill` paints the inside with.
    pub fill_color: Color,
    /// A text's font and dressing. A callout keeps the default: only its size is its own.
    pub style: TextStyle,
    /// Set on the bars auto-redaction placed.
    pub redact: Option<Redact>,
}

/// An auto-redaction bar's finding. The bars of one finding share `group` (1 and up).
#[derive(Clone, Debug, PartialEq)]
pub struct Redact {
    pub kind: String,
    pub group: u32,
    /// Switched off in the review: kept, outlined in the editor, left out of exports.
    pub off: bool,
    /// The text it covers, whitespace collapsed.
    pub text: String,
}

/// arrangeSelected's directions.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Arrange {
    ToFront,
    Forward,
    Backward,
    ToBack,
}

/// The keys held during a drag: Shift constrains, Alt works from the centre, Ctrl draws a
/// freehand stroke straight and crops a picture being resized.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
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

/// The box `[l, t, r, b]` around a selection with handle `handle` dragged by `d`, as
/// `Item::resized` moves a rectangle, but stopping at a pixel instead of turning over:
/// words and numbers have no mirror image.
pub fn resized_box([l, t, r, b]: [f32; 4], handle: usize, d: Point, mods: Mods) -> [f32; 4] {
    let grow = if mods.alt { 2. } else { 1. };
    let stop = |d: f32, away: bool, len: f32| {
        let least = (len.min(1.) - len) / grow;
        if away { d.max(least) } else { d.min(-least) }
    };
    let d = [stop(d[0], matches!(handle, 2 | 4 | 7), r - l), stop(d[1], handle > 4, b - t)];
    Item::new(Shape::Rect([l, t], [r, b]), FILL_COLOR, 0.).resized(handle, d, mods).bounds()
}

impl Item {
    pub fn new(shape: Shape, color: Color, width: f32) -> Item {
        Item { shape, color, width, size: SIZE, fill: false, head: Head::Filled, bend: [0., 0.], angle: 0., radius: 0., fill_color: FILL_COLOR, style: TextStyle::default(), redact: None }
    }

    /// A bent line's or arrow's curve, a quadratic: tail, control point, tip.
    pub(crate) fn curve(&self) -> Option<[Point; 3]> {
        match self.shape {
            Shape::Line(a, b) | Shape::Arrow(a, b) if self.bend != [0., 0.] => Some([a, [0, 1].map(|i| (a[i] + b[i]) / 2. + 2. * self.bend[i]), b]),
            _ => None,
        }
    }

    /// Makes a line or an arrow bent by less than `near` straight.
    pub fn straighten(&mut self, near: f32) {
        if let Shape::Line(a, b) | Shape::Arrow(a, b) = self.shape {
            let (d, bend) = ([b[0] - a[0], b[1] - a[1]], self.bend);
            if (d[0] * bend[1] - d[1] * bend[0]).abs() < near * dist(a, b) {
                self.bend = [0., 0.];
            }
        }
    }

    pub fn can_rotate(&self) -> bool {
        matches!(self.shape, Shape::Rect(..) | Shape::Ellipse(..) | Shape::Callout { .. } | Shape::Image { .. })
    }

    /// Whether this mark's corners can be rounded.
    pub fn can_round(&self) -> bool {
        match self.shape {
            Shape::Rect(..) | Shape::Blur(..) | Shape::Pixelate(..) | Shape::Magnify { .. } | Shape::Erase(..) | Shape::Image { .. } => true,
            Shape::Spotlight { round: false, .. } => true,
            Shape::Band(..) => !self.fill,
            _ => false,
        }
    }

    /// The largest corner radius that fits this mark (half its shorter side).
    pub fn max_radius(&self) -> f32 {
        let [l, t, r, b] = self.bounds();
        ((r - l).min(b - t) / 2.).max(0.)
    }

    /// The four corner-radius handles inside the box (TL, TR, BR, BL) in image pixels.
    /// Empty when the mark cannot be rounded or is too small for them not to crowd the
    /// resize handles.
    pub fn corner_handles(&self, inset: f32) -> Vec<Point> {
        if !self.can_round() {
            return Vec::new();
        }
        let [l, t, r, b] = self.bounds();
        let (w, h) = (r - l, b - t);
        if w.min(h) < inset * 2.5 {
            return Vec::new();
        }
        let d = self.radius.max(inset).min(w / 2.).min(h / 2.);
        [[l + d, t + d], [r - d, t + d], [r - d, b - d], [l + d, b - d]].map(|p| self.turned(p, false)).to_vec()
    }

    /// The corner radius of the mark (as it was at `start`, on `corner` 0..=3) with the
    /// pointer dragged to `p`. Dragging inward along the diagonal grows it smoothly from
    /// where it stood; `snap` steps by 4 px.
    pub fn rounded(&self, corner: usize, start: Point, p: Point, snap: bool) -> f32 {
        if !self.can_round() || corner > 3 {
            return self.radius;
        }
        let (q0, q) = (self.turned(start, true), self.turned(p, true));
        let sx = if matches!(corner, 0 | 3) { 1. } else { -1. };
        let sy = if matches!(corner, 0 | 1) { 1. } else { -1. };
        let delta = ((q[0] - q0[0]) * sx + (q[1] - q0[1]) * sy) / 2.;
        let max = self.max_radius();
        let raw = (self.radius.min(max) + delta).clamp(0., max.floor());
        if snap { (raw / 4.).round() * 4. } else { raw.round() }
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
            shape => self.curve().is_none() && shape.clone().corners_mut().is_some_and(|(a, b)| dist(*a, *b) < 3.),
        }
    }

    /// The box around the mark (left, top, right, bottom).
    pub fn bounds(&self) -> [f32; 4] {
        let span = |points: &[Point]| {
            points.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |[l, t, r, b], p| [l.min(p[0]), t.min(p[1]), r.max(p[0]), b.max(p[1])])
        };
        if let Some(curve @ [a, c, b]) = self.curve() {
            // Where the curve turns back along an axis, if it does between its ends.
            let turn = |i: usize| {
                let t = (a[i] - c[i]) / (a[i] - 2. * c[i] + b[i]);
                if t > 0. && t < 1. { on_curve(curve, t, t) } else { a }
            };
            return span(&[a, b, turn(0), turn(1)]);
        }
        match &self.shape {
            Shape::Pen(points) | Shape::Highlight(points) => span(points),
            Shape::Step { at, .. } => {
                let r = step_radius(self.size);
                [at[0] - r, at[1] - r, at[0] + r, at[1] + r]
            }
            Shape::Text { at, text } => text_bounds(*at, text, self.size, &self.style),
            shape => shape.clone().corners_mut().map(|(a, b)| span(&[*a, *b])).unwrap_or_default(),
        }
    }

    /// A box sure to hold all of the mark's ink, to draw it alone on a clear layer over the
    /// rest; None for a mark whose look depends on the picture under it (it blends with it,
    /// samples it or cuts it) and for a measure, whose label sits off the line.
    pub fn ink_bounds(&self) -> Option<[f32; 4]> {
        if let (Shape::CutOut(a, b), None) = (&self.shape, &self.redact) {
            // The band and its dashed edges reach across the whole canvas; whoever draws it clips.
            let (columns, far, pad) = ((b[0] - a[0]).abs() >= (b[1] - a[1]).abs(), 1e6, 2.);
            let i = if columns { 0 } else { 1 };
            let (lo, hi) = (a[i].min(b[i]) - pad, a[i].max(b[i]) + pad);
            return Some(if columns { [lo, -far, hi, far] } else { [-far, lo, far, hi] });
        }
        if self.redact.is_some()
            || matches!(
                self.shape,
                Shape::Highlight(_) | Shape::Band(..) | Shape::Blur(..) | Shape::Pixelate(..) | Shape::Spotlight { .. } | Shape::Magnify { .. } | Shape::Erase(..) | Shape::CutOut(..) | Shape::Measure { .. }
            )
        {
            return None;
        }
        let [l, t, r, b] = self.bounds();
        let mut points = vec![[l, t], [r, t], [l, b], [r, b]];
        match &self.shape {
            Shape::Step { source: Some(s), .. } => points.push(*s),
            Shape::Callout { .. } => points.extend(callout_tail([l, t, r, b]).into_iter().flatten()),
            _ => {}
        }
        // Wide enough for caps, heads, outlines, step numbers and text shadows.
        let pad = self.width * 3. + self.size + 16.;
        let points = points.into_iter().map(|p| if self.can_rotate() { self.turned(p, false) } else { p });
        let [l, t, r, b] = points.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |[l, t, r, b], p| [l.min(p[0]), t.min(p[1]), r.max(p[0]), b.max(p[1])]);
        Some([l - pad, t - pad, r + pad, b + pad])
    }

    /// Where a mark that reads the picture under it can change pixels or read them: blur,
    /// pixelate, erase (it samples a few pixels past its edge) and the loupe (its frame sits
    /// past its edge). Drawn over that much of the untouched picture, it needs nothing else.
    pub fn picture_bounds(&self) -> Option<[f32; 4]> {
        let pad = match self.shape {
            _ if self.redact.is_some() => return None,
            Shape::Blur(..) | Shape::Pixelate(..) => 0.,
            Shape::Erase(..) => 4.,
            Shape::Magnify { .. } => self.width + 2.,
            _ => return None,
        };
        let [l, t, r, b] = self.bounds();
        Some([l - pad, t - pad, r + pad, b + pad])
    }

    fn is_line(&self) -> bool {
        matches!(self.shape, Shape::Line(..) | Shape::Arrow(..) | Shape::Measure { .. })
    }

    /// annotAt for one mark, with 6 px of slack around thin ink.
    pub fn hit(&self, p: Point) -> bool {
        self.hit_within(p, 6.)
    }

    /// annotAt's first pass: a stroke or an outline is hit near its ink, anything solid
    /// anywhere inside. `floor` is 6 screen pixels in image pixels.
    pub fn hit_within(&self, p: Point, floor: f32) -> bool {
        let p = self.turned(p, true);
        let tol = (self.width / 2. + 3.).max(floor);
        let on = |a: Point, b: Point| {
            let (d, len) = ([b[0] - a[0], b[1] - a[1]], dist(a, b));
            // Points a resize pushed together still make a stroke.
            if len < 1. {
                return dist(p, a) <= tol;
            }
            let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (len * len)).clamp(0., 1.);
            dist(p, [a[0] + t * d[0], a[1] + t * d[1]]) <= tol
        };
        if let Some(curve) = self.curve() {
            let at = |i: u8| on_curve(curve, i as f32 / 32., i as f32 / 32.);
            return (0..32).any(|i| on(at(i), at(i + 1)));
        }
        let [l, t, r, b] = self.bounds();
        let inside = |grow: f32| p[0] >= l - grow && p[0] <= r + grow && p[1] >= t - grow && p[1] <= b + grow;
        match &self.shape {
            Shape::Pen(points) | Shape::Highlight(points) => match points[..] {
                [dot] => dist(p, dot) <= tol,
                _ => points.windows(2).any(|s| on(s[0], s[1])),
            },
            Shape::Line(a, b) | Shape::Arrow(a, b) | Shape::Measure { a, b, boxed: false } => dist(p, *a) <= tol || dist(p, *b) <= tol || on(*a, *b),
            Shape::Step { at, .. } => dist(*at, p) <= step_radius(self.size),
            Shape::Ellipse(..) | Shape::Spotlight { round: true, .. } => {
                let (w, h) = (r - l, b - t);
                if w < 1. || h < 1. {
                    return false;
                }
                let d = ((p[0] - (l + r) / 2.) / (w / 2.)).powi(2) + ((p[1] - (t + b) / 2.) / (h / 2.)).powi(2);
                let band = tol / w.max(h);
                if self.fill || matches!(self.shape, Shape::Spotlight { .. }) { d <= 1. } else { d >= (1. - band).powi(2) && d <= (1. + band).powi(2) }
            }
            Shape::Rect(..) if !self.fill => inside(tol) && !inside(-tol),
            Shape::Measure { .. } => inside(tol) && !inside(-tol),
            Shape::Callout { .. } => {
                let tail = callout_tail([l, t, r, b]);
                if self.fill {
                    inside(0.) || tail.is_some_and(|[a, tip, c]| in_triangle(p, a, tip, c))
                } else {
                    (inside(tol) && !inside(-tol)) || tail.is_some_and(|[a, tip, c]| on(a, tip) || on(tip, c))
                }
            }
            Shape::Text { .. } => inside(tol),
            _ => inside(0.),
        }
    }

    /// annotAt's second pass: the inside of an outline, once nothing was hit by its ink.
    pub fn hit_inside(&self, p: Point) -> bool {
        if self.fill {
            return false;
        }
        let p = self.turned(p, true);
        let [l, t, r, b] = self.bounds();
        let boxed = p[0] >= l && p[0] <= r && p[1] >= t && p[1] <= b;
        match self.shape {
            Shape::Rect(..) | Shape::Measure { boxed: true, .. } => boxed,
            Shape::Callout { .. } => boxed || callout_tail([l, t, r, b]).is_some_and(|[a, tip, c]| in_triangle(p, a, tip, c)),
            Shape::Ellipse(..) => r - l >= 1. && b - t >= 1. && ((p[0] - (l + r) / 2.) / ((r - l) / 2.)).powi(2) + ((p[1] - (t + b) / 2.) / ((b - t) / 2.)).powi(2) <= 1.,
            _ => false,
        }
    }

    /// The box of all that is drawn: with the stroke, an arrow's head, a callout's tail and
    /// a measure's ticks and label, turned with the mark. What a marquee tests.
    pub fn reach_bounds(&self) -> [f32; 4] {
        let [mut l, mut t, mut r, mut b] = self.bounds();
        let pad = self.width / 2. + if matches!(self.shape, Shape::Arrow(..)) { arrow_head_len(self.width) } else { 0. };
        match &self.shape {
            Shape::Measure { a, b: end, boxed: false } => {
                let font = (self.width * 4.).floor().max(12.);
                let (len, tick) = (dist(*a, *end).max(1e-3), (self.width * 2.5).max(8.) / 2.);
                let half = [(end[1] - a[1]) / len * tick, -(end[0] - a[0]) / len * tick];
                let label = [(a[0] + end[0]) / 2. - half[0] * 1.8, (a[1] + end[1]) / 2. - half[1] * 1.8];
                let grow = (tick).max(0.);
                (l, t, r, b) = ((l - grow).min(label[0] - 4.5 * font), (t - grow).min(label[1] - 0.9 * font), (r + grow).max(label[0] + 4.5 * font), (b + grow).max(label[1] + 0.9 * font));
            }
            Shape::Callout { .. } => b += callout_tail_height(b - t),
            // An underline's line runs up to 1.5 times its thickness below the band.
            Shape::Band(..) if self.fill => b += ((b - t) * 0.1).max(2.) * 1.5,
            _ => {}
        }
        let (l, t, r, b) = (l - pad, t - pad, r + pad, b + pad);
        if self.angle == 0. || !self.can_rotate() {
            return [l, t, r, b];
        }
        // Turned about the middle of the plain box, as it is drawn.
        [[l, t], [r, t], [r, b], [l, b]].map(|p| self.turned(p, false)).iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |[l, t, r, b], p| [l.min(p[0]), t.min(p[1]), r.max(p[0]), b.max(p[1])])
    }

    /// The points the selected mark is resized by: a line's or an arrow's two ends and the
    /// middle that bends it, a measure's ends, a box's corners and sides row by row, none
    /// for the marks that only move (pen, highlight, text, step).
    pub fn handles(&self) -> Vec<Point> {
        let [l, t, r, b] = self.bounds();
        let (cx, cy) = ((l + r) / 2., (t + b) / 2.);
        match self.shape.clone().corners_mut() {
            Some((a, b)) if matches!(self.shape, Shape::Line(..) | Shape::Arrow(..)) => vec![*a, *b, [0, 1].map(|i| (a[i] + b[i]) / 2. + self.bend[i])],
            Some((a, b)) if self.is_line() => vec![*a, *b],
            Some(_) => [[l, t], [cx, t], [r, t], [l, cy], [r, cy], [l, b], [cx, b], [r, b]].map(|p| self.turned(p, false)).to_vec(),
            None => Vec::new(),
        }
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

    /// The mark (as it was at the press) with handle `handle` dragged by `d`. A line's end:
    /// Shift snaps it to the grid and 45 degrees about the other end, Alt mirrors the other
    /// end about the middle, and a bend turns and stretches along; the middle bends it.
    /// A box: Shift keeps its ratio, Alt grows it about its middle, Ctrl on a picture
    /// crops instead of scaling. A box dragged through itself flips.
    pub fn resized(&self, handle: usize, d: Point, mods: Mods) -> Item {
        let mut item = self.clone();
        let (line, [l, t, r, b], angle) = (self.is_line(), self.bounds(), self.angle);
        let Some((a, c)) = item.shape.corners_mut() else { return item };
        if line {
            if handle == 2 {
                item.bend = [item.bend[0] + d[0], item.bend[1] + d[1]];
                return item;
            }
            let chord = [c[0] - a[0], c[1] - a[1]];
            let (first, mid) = (handle == 0, [(a[0] + c[0]) / 2., (a[1] + c[1]) / 2.]);
            let end = if first { *a } else { *c };
            let pivot = if mods.alt { mid } else if first { *c } else { *a };
            let moved = [end[0] + d[0], end[1] + d[1]];
            let moved = if mods.shift { constrain(Snap::Angle, pivot, moved) } else { moved };
            let other = if mods.alt { [2. * mid[0] - moved[0], 2. * mid[1] - moved[1]] } else { pivot };
            (*a, *c) = if first { (moved, other) } else { (other, moved) };
            item.bend = carried(item.bend, chord, [c[0] - a[0], c[1] - a[1]]);
            return item;
        }
        if handle > 7 {
            return item;
        }
        let (sin, cos) = (-angle).to_radians().sin_cos();
        let d = [d[0] * cos - d[1] * sin, d[0] * sin + d[1] * cos];
        let (hx, hy) = ([-1., 0., 1., -1., 1., -1., 0., 1.][handle], [-1., -1., -1., 0., 0., 1., 1., 1.][handle]);
        let (w0, h0, grow) = (r - l, b - t, if mods.alt { 2. } else { 1. });
        let (mut w, mut h) = (w0 + hx * d[0] * grow, h0 + hy * d[1] * grow);
        if mods.shift && w0 != 0. && h0 != 0. {
            let (kx, ky) = (w / w0, h / h0);
            if hx != 0. && hy != 0. {
                let k = if kx.abs() >= ky.abs() { kx } else { ky };
                (w, h) = (w0 * k, h0 * k);
            } else if hx != 0. {
                h = h0 * kx.abs();
            } else {
                w = w0 * ky.abs();
            }
        }
        let crop = match &self.shape {
            Shape::Image { picture, src, .. } if mods.ctrl && w0 > 0. && h0 > 0. => Some((picture.size(), *src)),
            _ => None,
        };
        if crop.is_some() {
            (w, h) = (w.max(1.), h.max(1.));
        }
        let side = |h: f32, mid: f32, lo: f32, hi: f32, len: f32| if h == 0. || mods.alt { mid - len / 2. } else if h > 0. { lo } else { hi - len };
        let (mut x, mut y) = (side(hx, (l + r) / 2., l, r, w), side(hy, (t + b) / 2., t, b, h));
        if let Some(((pw, ph), src)) = crop {
            let whole = [0., 0., pw as f32, ph as f32];
            let s0 = src.unwrap_or(whole);
            let (kx, ky) = ((s0[2] - s0[0]) / w0, (s0[3] - s0[1]) / h0);
            let (sl, st) = (s0[0] + (x - l) * kx, s0[1] + (y - t) * ky);
            let part = [sl.max(0.), st.max(0.), (sl + w * kx).min(whole[2]), (st + h * ky).min(whole[3])];
            (x, y, w, h) = (l + (part[0] - s0[0]) / kx, t + (part[1] - s0[1]) / ky, (part[2] - part[0]) / kx, (part[3] - part[1]) / ky);
            if let Shape::Image { src, .. } = &mut item.shape {
                *src = (part != whole).then_some(part);
            }
        }
        let Some((a, c)) = item.shape.corners_mut() else { return item };
        (*a, *c) = ([x, y], [x + w, y + h]);
        if angle != 0. {
            // The new box turns about a new middle: moved so the edge across stays put.
            let (c0, c1) = ([(l + r) / 2., (t + b) / 2.], [x + w / 2., y + h / 2.]);
            let (sin, cos) = angle.to_radians().sin_cos();
            let v = [c1[0] - c0[0], c1[1] - c0[1]];
            item.move_by([c0[0] + v[0] * cos - v[1] * sin - c1[0], c0[1] + v[0] * sin + v[1] * cos - c1[1]]);
        }
        item
    }

    /// The angle of the mark (as it was at `press`, on the grip) with the pointer at `p`:
    /// it turns by what the pointer turned about the middle. `snap`: steps of 15 degrees.
    pub fn rotated(&self, press: Point, p: Point, snap: bool) -> f32 {
        let c = self.center();
        let turn = |q: Point| (q[1] - c[1]).atan2(q[0] - c[0]).to_degrees();
        let deg = turn(p) - (turn(press) - self.angle);
        (if snap { (deg / 15.).round() * 15. } else { deg }) % 360.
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

    /// The mark carried along as the box `from` around a selection becomes `to` (left, top,
    /// right, bottom). Words and step markers grow with the box, lines keep their thickness.
    pub fn fitted(&self, from: [f32; 4], to: [f32; 4]) -> Item {
        let mut item = self.clone();
        let k = [0, 1].map(|i| if from[i + 2] > from[i] { (to[i + 2] - to[i]) / (from[i + 2] - from[i]) } else { 1. });
        let map = |p: &mut Point| *p = [0, 1].map(|i| to[i] + (p[i] - from[i]) * k[i]);
        if let Some((a, b)) = item.shape.corners_mut() {
            map(a);
            map(b);
            item.bend = [item.bend[0] * k[0], item.bend[1] * k[1]];
            return item;
        }
        match &mut item.shape {
            Shape::Pen(points) | Shape::Highlight(points) => points.iter_mut().for_each(map),
            Shape::Text { at, .. } => {
                map(at);
                item.size = (item.size * k[0]).max(1.);
            }
            Shape::Step { at, .. } => {
                map(at);
                // From the size step_radius draws, and never under it.
                let least = 14. / 0.9;
                item.size = (item.size.max(least) * k[0]).max(least);
            }
            _ => {}
        }
        item
    }

    /// Ends a drag inside `bounds` (left, top, right, bottom). The magnifier's drag picked
    /// its source: the mark becomes the loupe, `zoom` times as large, centred on the source
    /// and kept inside the bounds. A source under 4 px stays unplaced, so `add` drops it.
    pub fn place(&mut self, bounds: [f32; 4], zoom: f32) {
        let Shape::Magnify { a, b, src } = &mut self.shape else { return };
        let side = |i: usize| {
            let (lo, hi) = (a[i].min(b[i]).max(bounds[i]), a[i].max(b[i]).min(bounds[i + 2]));
            let size = (zoom * (hi - lo)).min(bounds[i + 2] - bounds[i]);
            let at = ((lo + hi - size) / 2.).min(bounds[i + 2] - size).max(bounds[i]);
            (hi - lo >= 4.).then_some((lo, hi, at, at + size))
        };
        if let (Some((l, r, x0, x1)), Some((t, btm, y0, y1))) = (side(0), side(1)) {
            (*a, *b, *src) = ([x0, y0], [x1, y1], Some([l, t, r, btm]));
        }
    }

    /// A placed loupe's magnification: its box over its source, across.
    pub fn zoom(&self) -> Option<f32> {
        let Shape::Magnify { a, b, src: Some(s) } = &self.shape else { return None };
        (s[2] > s[0]).then(|| (b[0] - a[0]).abs() / (s[2] - s[0]))
    }

    /// A placed loupe grows or shrinks about its middle to show its source `zoom` times.
    pub fn set_zoom(&mut self, zoom: f32) {
        let Shape::Magnify { a, b, src: Some(s) } = &mut self.shape else { return };
        let (cx, cy) = ((a[0] + b[0]) / 2., (a[1] + b[1]) / 2.);
        let (hw, hh) = (zoom * (s[2] - s[0]) / 2., zoom * (s[3] - s[1]) / 2.);
        (*a, *b) = ([cx - hw, cy - hh], [cx + hw, cy + hh]);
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
    /// What the last step took from `redo`, kept until the next one for `revert`.
    cut: Vec<(Vec<Item>, u32, B)>,
    /// Counts every undo step taken, undone or redone: what "edited since the save" compares.
    changes: u64,
    /// The last coalesced step: the property, the primary mark and when.
    run: Option<(u32, usize, std::time::Instant)>,
    /// A base's size in bytes and whether two are the same one, for the memory cap.
    weigh: Option<Weigh<B>>,
    /// The oldest steps the last one pushed out of a full history, kept until the next one
    /// for `revert`.
    let_go: Vec<(Vec<Item>, u32, B)>,
    /// How many steps a full history let go of.
    trimmed: usize,
}

type Weigh<B> = (fn(&B) -> usize, fn(&B, &B) -> bool);

impl<B: Clone> Annotations<B> {
    pub fn on(base: B) -> Self {
        Annotations { items: Vec::new(), steps: 0, base, undo: Vec::new(), redo: Vec::new(), cut: Vec::new(), changes: 0, run: None, weigh: None, let_go: Vec::new(), trimmed: 0 }
    }

    /// Caps the history's memory: but for the last 8, the oldest entries go while that frees a
    /// base and the distinct bases among neighbors weigh over 256 MiB.
    pub fn weighed(mut self, bytes: fn(&B) -> usize, same: fn(&B, &B) -> bool) -> Self {
        self.weigh = Some((bytes, same));
        self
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
        // Never called off, so the pictures it pushed out need not wait for the next step.
        self.let_go.clear();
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
    pub fn add(&mut self, item: Item) -> bool {
        if item.is_tiny() {
            return false;
        }
        self.add_all(vec![item]);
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
        self.hit_within(p, 6.)
    }

    /// annotAt: the topmost mark whose ink is under `p`, else the topmost outline around it.
    /// `floor` is 6 screen pixels in image pixels.
    pub fn hit_within(&self, p: Point, floor: f32) -> Option<usize> {
        self.items.iter().rposition(|item| item.hit_within(p, floor)).or_else(|| self.items.iter().rposition(|item| item.hit_inside(p)))
    }

    /// Every mark to change in place. Changes of the same `prop` with the same `primary`
    /// mark within 900 ms are one undo step (a slider dragged, an arrow key held).
    pub fn edit_coalesced(&mut self, prop: u32, primary: usize) -> &mut Vec<Item> {
        let now = std::time::Instant::now();
        if self.run.is_some_and(|(p, i, at)| p == prop && i == primary && now.duration_since(at) < COALESCE) {
            self.changes += 1;
        } else {
            self.push_undo();
        }
        self.run = Some((prop, primary, now));
        &mut self.items
    }

    /// Ends a coalesced run: the selection changed or the marks were rearranged.
    pub fn break_run(&mut self) {
        self.run = None;
    }

    /// Puts back what the last undo step holds, and what that step took from redo and from a
    /// full history: a drag called off.
    pub fn revert(&mut self) {
        if let Some(s) = self.undo.pop() {
            (self.items, self.steps, self.base) = s;
            self.redo = std::mem::take(&mut self.cut);
            self.trimmed -= self.let_go.len();
            self.undo.splice(0..0, self.let_go.drain(..));
            self.run = None;
            self.changes += 1;
        }
    }

    /// Appends finished marks as one undo step, numbering the step markers among them. One
    /// cut and pasted back keeps its number, as no other marker has it.
    pub fn add_all(&mut self, items: Vec<Item>) {
        if items.is_empty() {
            return;
        }
        self.push_undo();
        for mut item in items {
            if let Shape::Step { n, .. } = &mut item.shape {
                if *n == 0 || self.items.iter().any(|i| matches!(i.shape, Shape::Step { n: other, .. } if other == *n)) {
                    *n = self.next_step();
                }
                self.steps = self.steps.max(*n);
            }
            self.items.push(item);
        }
    }

    /// `add_all` for copies of marks: the bars of a redaction get a group of their own.
    pub fn add_copies(&mut self, mut copies: Vec<Item>) {
        let (mut next, mut groups) = (self.max_group(), Vec::<(u32, u32)>::new());
        for r in copies.iter_mut().filter_map(|copy| copy.redact.as_mut()) {
            r.group = match groups.iter().find(|g| g.0 == r.group) {
                Some(g) => g.1,
                None => {
                    next += 1;
                    groups.push((r.group, next));
                    next
                }
            };
        }
        self.add_all(copies);
    }

    /// duplicateSelected: copies of `selected` on top in their stacking order, `off` right
    /// and down. A step marker's copy takes the next number. The copies' places, in
    /// `selected`'s order.
    pub fn duplicate(&mut self, selected: &[usize], off: f32) -> Vec<usize> {
        let mut order: Vec<usize> = selected.iter().copied().filter(|&i| i < self.items.len()).collect();
        order.sort_unstable();
        let first = self.items.len();
        let copy = |&i: &usize| {
            let mut copy = self.items[i].clone();
            copy.move_by([off, off]);
            copy
        };
        self.add_copies(order.iter().map(copy).collect());
        selected.iter().filter_map(|i| order.iter().position(|o| o == i)).map(|at| first + at).collect()
    }

    /// arrangeSelected: moves `selected` as a block, its own order kept. Where every mark
    /// went (old place to new), or None when nothing moved (and no undo step was made).
    pub fn arrange(&mut self, selected: &[usize], to: Arrange) -> Option<Vec<usize>> {
        let n = self.items.len();
        let picked = |i: usize| selected.contains(&i);
        // order[k]: the old place of the mark now at k.
        let mut order: Vec<usize> = (0..n).collect();
        match to {
            Arrange::ToFront => order.sort_by_key(|&i| picked(i)),
            Arrange::ToBack => order.sort_by_key(|&i| !picked(i)),
            Arrange::Forward => {
                for i in (0..n.saturating_sub(1)).rev() {
                    if picked(order[i]) && !picked(order[i + 1]) {
                        order.swap(i, i + 1);
                    }
                }
            }
            Arrange::Backward => {
                for i in 1..n {
                    if picked(order[i]) && !picked(order[i - 1]) {
                        order.swap(i, i - 1);
                    }
                }
            }
        }
        if order.iter().enumerate().all(|(k, &i)| k == i) {
            return None;
        }
        self.push_undo();
        self.run = None;
        let mut old: Vec<Option<Item>> = std::mem::take(&mut self.items).into_iter().map(Some).collect();
        self.items = order.iter().filter_map(|&i| old[i].take()).collect();
        let mut went = vec![0; n];
        order.iter().enumerate().for_each(|(k, &i)| went[i] = k);
        Some(went)
    }

    /// The highest redaction group in use.
    pub fn max_group(&self) -> u32 {
        self.items.iter().filter_map(|i| i.redact.as_ref()).map(|r| r.group).max().unwrap_or(0)
    }

    /// measuresText: a line per measure in stacking order, as "readable", "plain" or "css".
    pub fn measures_text(&self, format: &str) -> String {
        let lines = self.items.iter().filter_map(|i| match i.shape {
            Shape::Measure { a, b, boxed: true } => {
                let (w, h) = ((b[0] - a[0]).abs().round(), (b[1] - a[1]).abs().round());
                Some(match format {
                    "plain" => format!("{w}x{h}"),
                    "css" => format!("width: {w}px; height: {h}px"),
                    _ => format!("{w} × {h}"),
                })
            }
            Shape::Measure { a, b, .. } => {
                let len = dist(a, b).round();
                Some(match format {
                    "plain" => format!("{len}"),
                    "css" => format!("{len}px"),
                    _ => format!("{len} px"),
                })
            }
            _ => None,
        });
        lines.collect::<Vec<_>>().join("\n")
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
        self.run = None;
        self.changes += 1;
        self.redo.push((std::mem::take(&mut self.items), self.steps, self.base.clone()));
        (self.items, self.steps, self.base) = s;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.run = None;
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

    /// Differs from what it began as, for all undo can tell: an empty history that let steps
    /// go does not lead back to the start.
    pub fn touched(&self) -> bool {
        self.trimmed > 0 || self.can_undo()
    }

    fn push_undo(&mut self) {
        self.let_go.clear();
        if self.undo.len() == HISTORY {
            self.let_go.push(self.undo.remove(0));
        }
        self.undo.push((self.items.clone(), self.steps, self.base.clone()));
        if let Some((bytes, same)) = self.weigh {
            let weight = |undo: &[(Vec<Item>, u32, B)]| {
                let distinct = undo.iter().enumerate().filter(|(i, s)| *i == 0 || !same(&undo[i - 1].2, &s.2));
                distinct.map(|(_, s)| bytes(&s.2)).sum::<usize>()
            };
            // A base the last 8 share is held either way: its older steps cost nothing.
            let frees = |undo: &[(Vec<Item>, u32, B)]| undo.len() > 8 && !same(&undo[0].2, &undo[undo.len() - 8].2);
            while frees(&self.undo) && weight(&self.undo) > HISTORY_BYTES {
                self.let_go.push(self.undo.remove(0));
            }
        }
        self.trimmed += self.let_go.len();
        self.cut = std::mem::take(&mut self.redo);
        self.run = None;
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

/// `arrow_parts` for a bent arrow: the shaft as a curve of its own, then the heads at the tip
/// and (with `both`) at the tail, each pointing along the stretch of curve it covers.
pub(crate) fn bent_arrow_parts(curve: [Point; 3], width: f32, both: bool) -> (Option<[Point; 3]>, [Option<[Point; 3]>; 2]) {
    let [tail, control, tip] = curve;
    // How far along `c` the head at its end begins; None for a curve all under that head.
    let neck = |c: [Point; 3]| {
        let clear = |t: f32| dist(on_curve(c, t, t), c[2]) >= arrow_head_len(width) * 0.82;
        let mut from = (0..64u8).rev().map(|i| i as f32 / 64.).find(|&t| clear(t))?;
        let mut to = from + 1. / 64.;
        for _ in 0..12 {
            let mid = (from + to) / 2.;
            *(if clear(mid) { &mut from } else { &mut to }) = mid;
        }
        Some(from)
    };
    let end = neck(curve);
    let start = if both { neck([tip, control, tail]).map(|t| 1. - t) } else { Some(0.) };
    let shaft = start.zip(end).filter(|(s, e)| s < e).map(|(s, e)| [(s, s), (s, e), (e, e)].map(|(u, v)| on_curve(curve, u, v)));
    let head = |neck: Option<f32>, back: Point, at: Point| arrow_parts(neck.map_or(back, |t| on_curve(curve, t, t)), at, width).1;
    (shaft, [head(end, tail, tip), if both { head(start, tip, tail) } else { None }])
}

/// The point of a quadratic at `u` when `u == v`, else the control point of its part from
/// `u` to `v`.
fn on_curve([a, c, b]: [Point; 3], u: f32, v: f32) -> Point {
    [0, 1].map(|i| (1. - u) * (1. - v) * a[i] + (u * (1. - v) + v * (1. - u)) * c[i] + u * v * b[i])
}

/// `v` turned and stretched the way `from` is into `to`.
fn carried(v: Point, from: Point, to: Point) -> Point {
    let square = from[0] * from[0] + from[1] * from[1];
    if square < 1. {
        return v;
    }
    let (k, s) = ((to[0] * from[0] + to[1] * from[1]) / square, (to[1] * from[0] - to[0] * from[1]) / square);
    [v[0] * k - v[1] * s, v[0] * s + v[1] * k]
}

/// calloutPath's tail under the bubble `[l, t, r, b]`: right end of its base, tip, left end.
/// None for a bubble too small to have one.
pub fn callout_tail([l, t, r, b]: [f32; 4]) -> Option<[Point; 3]> {
    let (w, h) = (r - l, b - t);
    if w < 12. || h < 12. {
        return None;
    }
    let (radius, tail_w) = ((w.min(h) / 4.).min(12.), (w * 0.24).clamp(12., 42.));
    let left = l + radius.max(tail_w * 0.35);
    let right = (r - radius).min(left + tail_w);
    Some([[right, b - 1.], [left - tail_w * 0.42, b + callout_tail_height(h)], [left, b - 1.]])
}

fn in_triangle(p: Point, a: Point, b: Point, c: Point) -> bool {
    let side = |u: Point, v: Point| (p[0] - v[0]) * (u[1] - v[1]) - (u[0] - v[0]) * (p[1] - v[1]);
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    !((d1 < 0. || d2 < 0. || d3 < 0.) && (d1 > 0. || d2 > 0. || d3 > 0.))
}

fn dist(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_and_an_arrow_bend_through_their_middle_handle() {
        bends_through_its_middle(Shape::Line);
        bends_through_its_middle(Shape::Arrow);
        // A ruler measures the distance between its ends: it stays straight.
        let ruler = Shape::Measure { a: [0., 0.], b: [100., 0.], boxed: false };
        assert_eq!(Item::new(ruler, DEFAULT_COLOR, 4.).handles().len(), 2);
    }

    fn bends_through_its_middle(shape: fn(Point, Point) -> Shape) {
        let near = |a: Point, b: Point| dist(a, b) < 0.01;
        let none = Mods::default();
        let straight = Item::new(shape([0., 0.], [100., 0.]), DEFAULT_COLOR, 4.);
        let bent = straight.resized(2, [10., 40.], none);
        assert_eq!((bent.shape.clone(), bent.handles()), (straight.shape.clone(), vec![[0., 0.], [100., 0.], [60., 40.]]));
        assert!(near(on_curve(bent.curve().unwrap(), 0.5, 0.5), [60., 40.]), "the curve runs through the handle");
        // Hit along the curve and no longer along the line between the ends.
        assert!(bent.hit([60., 40.]) && !bent.hit([50., 0.]) && straight.hit([50., 0.]));
        // The box is the curve's own: every point of it inside, each side touched.
        let points: Vec<Point> = (0..=1000).map(|i| on_curve(bent.curve().unwrap(), i as f32 / 1000., i as f32 / 1000.)).collect();
        let most = points.iter().fold(f32::MIN, |m, p| m.max(p[1]));
        let [l, t, r, b] = bent.bounds();
        assert!((l, t, r) == (0., 0., 100.) && (b - most).abs() < 0.01, "{:?} {most}", bent.bounds());
        // An end takes the bend with it: a quarter turn at the same length, then twice as long.
        assert!(near(bent.resized(1, [-100., 100.], none).bend, [-40., 10.]));
        assert!(near(bent.resized(1, [100., 0.], none).bend, [20., 80.]));
        // Moved and stretched in a selection's box, it stays the same curve.
        let (from, to) = (bent.bounds(), [10., 10., 60., 210.]);
        assert!(bent.fitted(from, to).bounds().iter().zip(to).all(|(a, b)| (a - b).abs() < 0.01));
        let mut item = bent.clone();
        item.move_by([5., 5.]);
        assert_eq!(item.handles()[2], [65., 45.]);
        // Near the line it is straight again; with its ends together there is no line.
        item.straighten(39.);
        assert_eq!(item.bend, [10., 40.]);
        item.straighten(41.);
        assert_eq!(item.bend, [0., 0.]);
        let mut ring = Item { bend: [0., 30.], ..Item::new(shape([5., 5.], [5., 5.]), DEFAULT_COLOR, 4.) };
        ring.straighten(5.);
        assert!(ring.curve().is_some() && !ring.is_tiny() && ring.bounds().iter().all(|v| v.is_finite()));
    }

    #[test]
    fn a_callouts_words_lay_out_line_by_line_in_the_middle_of_the_bubble() {
        let text = "one two three four five six seven";
        let mut bubble = Item::new(Shape::Callout { a: [0., 0.], b: [200., 200.], text: text.into() }, DEFAULT_COLOR, 4.);
        bubble.size = 20.;
        let layout = Layout::of(&bubble).expect("words");
        let lines = layout.lines();
        assert!(lines.len() > 1 && lines.iter().all(|r| !text[r.clone()].starts_with(' ')) && lines.last().unwrap().end == text.len(), "{lines:?}");
        let (left, right) = (layout.caret(lines[0].start), layout.caret(lines[0].end));
        assert!(((left[0] + right[0]) / 2. - 100.).abs() < 1. && layout.caret(lines[1].start)[1] > left[1]);
        assert_eq!(layout.line_at(left[1] - 50.), 0);
    }

    #[test]
    fn hits_ink_and_the_topmost_mark() {
        let mut rect = Item::new(Shape::Rect([10., 10.], [110., 90.]), DEFAULT_COLOR, 4.);
        assert!(rect.hit([10., 50.]) && rect.hit([114., 50.]) && !rect.hit([60., 50.]) && !rect.hit([120., 50.]));
        rect.fill = true;
        assert!(rect.hit([60., 50.]));
        let ring = Item::new(Shape::Ellipse([0., 0.], [100., 60.]), DEFAULT_COLOR, 4.);
        assert!(ring.hit([100., 30.]) && ring.hit([50., 1.]) && !ring.hit([50., 5.]) && !ring.hit([50., 30.]) && !ring.hit([2., 2.]));
        let arrow = Item::new(Shape::Arrow([0., 0.], [100., 100.]), DEFAULT_COLOR, 4.);
        assert!(arrow.hit([52., 48.]) && arrow.hit([103., 103.]) && !arrow.hit([60., 40.]) && !arrow.hit([110., 110.]));
        let pen = Item::new(Shape::Pen(vec![[0., 0.], [50., 0.], [50., 50.]]), DEFAULT_COLOR, 2.);
        assert!(pen.hit([25., 5.]) && pen.hit([46., 30.]) && !pen.hit([25., 25.]));
        assert!(Item::new(Shape::Pen(vec![[5., 5.]]), DEFAULT_COLOR, 2.).hit([5., 5.]), "a click with the pen leaves a dot");
        let step = Item::new(Shape::Step { at: [50., 50.], n: 1, source: Some([200., 50.]) }, DEFAULT_COLOR, 2.);
        assert!(step.hit([60., 60.]) && !step.hit([68., 68.]) && !step.hit([150., 50.]));
        assert!(Item::new(Shape::Blur([0., 0.], [40., 40.], BLUR), DEFAULT_COLOR, 2.).hit([20., 20.]));

        let mut marks = <Annotations>::default();
        marks.add(Item::new(Shape::Blur([0., 0.], [100., 100.], BLUR), DEFAULT_COLOR, 2.));
        marks.add(line([0., 50.], [100., 50.]));
        assert_eq!((marks.hit([50., 52.]), marks.hit([50., 80.]), marks.hit([150., 80.])), (Some(1), Some(0), None));
    }

    #[test]
    fn handles_resize_and_marks_move() {
        let mut rect = Item::new(Shape::Rect([110., 90.], [10., 10.]), DEFAULT_COLOR, 4.);
        assert_eq!(rect.handles(), [[10., 10.], [60., 10.], [110., 10.], [10., 50.], [110., 50.], [10., 90.], [60., 90.], [110., 90.]]);
        rect.resize(7, [150., 120.]);
        assert_eq!(rect.bounds(), [10., 10., 150., 120.]);
        rect.resize(3, [30., 999.]);
        assert_eq!(rect.bounds(), [30., 10., 150., 120.], "a side handle moves one edge");
        rect.resize(1, [999., 200.]);
        assert_eq!(rect.bounds(), [30., 120., 150., 200.], "dragged past the far edge it flips");
        rect.move_by([-30., 5.]);
        assert_eq!(rect.bounds(), [0., 125., 120., 205.]);

        let mut arrow = Item::new(Shape::Arrow([100., 100.], [20., 30.]), DEFAULT_COLOR, 4.);
        assert_eq!(arrow.handles(), [[100., 100.], [20., 30.], [60., 65.]]);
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
        r.drag_to([50., 50.], [70., 60.], Mods { shift: false, alt: true, ctrl: false });
        assert_eq!(r.shape, Shape::Rect([30., 40.], [70., 60.]));
        r.drag_to([50., 50.], [70., 60.], Mods { shift: true, alt: true, ctrl: false });
        assert_eq!(r.shape, Shape::Rect([28., 28.], [72., 72.]));
        // Letting go of Alt mid-drag goes back to the press corner.
        r.release_at([50., 50.], [70., 60.], Mods::default());
        assert_eq!(r.shape, Shape::Rect([50., 50.], [70., 60.]));
        let mut l = Item::new(Shape::Arrow([0., 0.], [0., 0.]), DEFAULT_COLOR, 2.);
        l.drag_to([0., 0.], [3., 81.], Mods { shift: true, alt: false, ctrl: false });
        assert!(matches!(l.shape, Shape::Arrow(a, b) if a == [0., 0.] && near(b, [0., 80.])));
    }

    #[test]
    fn magnifier_drag_becomes_a_loupe_twice_its_source() {
        let loupe = |a: Point, b: Point| {
            let mut m = Item::new(Shape::Magnify { a, b, src: None }, DEFAULT_COLOR, 2.);
            m.place([0., 0., 200., 100.], 2.);
            m
        };
        assert_eq!(loupe([60., 40.], [100., 60.]).shape, Shape::Magnify { a: [40., 30.], b: [120., 70.], src: Some([60., 40., 100., 60.]) });
        // Pushed back inside, and never larger than the bounds.
        assert_eq!(loupe([10., 10.], [-20., 90.]).shape, Shape::Magnify { a: [0., 0.], b: [20., 100.], src: Some([0., 10., 10., 90.]) });
        let mut a = <Annotations>::default();
        assert!(!a.add(loupe([50., 50.], [53., 80.])), "a source under 4 px is no loupe");
        assert!(a.add(loupe([50., 50.], [60., 80.])));
        let mut m = loupe([60., 40.], [100., 60.]);
        assert_eq!(m.zoom(), Some(2.));
        m.set_zoom(4.);
        assert_eq!((m.zoom(), &m.shape), (Some(4.), &Shape::Magnify { a: [0., 10.], b: [160., 90.], src: Some([60., 40., 100., 60.]) }));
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

    #[test]
    fn outlines_are_hit_inside_only_when_no_ink_is() {
        let mut marks = <Annotations>::default();
        marks.add(Item::new(Shape::Rect([0., 0.], [100., 100.]), DEFAULT_COLOR, 4.));
        marks.add(line([20., 50.], [80., 50.]));
        marks.add(Item::new(Shape::Ellipse([200., 0.], [300., 100.]), DEFAULT_COLOR, 4.));
        // The line's ink wins over the box around it; off the line the box's inside is taken.
        assert_eq!((marks.hit([50., 51.]), marks.hit([50., 20.]), marks.hit([250., 50.]), marks.hit([203., 3.])), (Some(1), Some(0), Some(2), None));
        // The slack is 6 screen pixels: zoomed out, more image pixels.
        assert_eq!((marks.hit([50., 70.]), marks.hit_within([50., 70.], 25.)), (Some(0), Some(1)));
        let boxed = Item::new(Shape::Measure { a: [0., 0.], b: [100., 100.], boxed: true }, DEFAULT_COLOR, 4.);
        assert!(!boxed.hit([50., 50.]) && boxed.hit_inside([50., 50.]) && boxed.hit([100., 0.]), "a size box is hit as a rectangle");
        assert_eq!(boxed.handles().len(), 2);
        let marker = Item::new(Shape::Highlight(vec![[0., 0.], [50., 0.]]), DEFAULT_COLOR, 12.);
        assert!(marker.hit([25., 0.]) && marker.hit([0., 0.]) && !marker.hit([25., 40.]));
        let mut bubble = Item::new(Shape::Callout { a: [0., 0.], b: [100., 60.], text: String::new() }, DEFAULT_COLOR, 4.);
        let [_, tip, _] = callout_tail([0., 0., 100., 60.]).unwrap();
        assert_eq!(tip, [12. - 24. * 0.42, 75.]);
        assert!(bubble.hit([tip[0] + 1., tip[1] - 2.]) && !bubble.hit([50., 30.]) && bubble.hit_inside([50., 30.]));
        bubble.fill = true;
        assert!(bubble.hit([50., 30.]) && bubble.hit([8., 66.]) && !bubble.hit_inside([50., 30.]));
        let mut hole = Item::new(Shape::Spotlight { a: [0., 0.], b: [100., 100.], round: true, outside: Outside::default() }, DEFAULT_COLOR, 4.);
        assert!(hole.hit([50., 50.]) && !hole.hit([3., 3.]));
        hole.shape = Shape::Spotlight { a: [0., 0.], b: [100., 100.], round: false, outside: Outside::default() };
        assert!(hole.hit([3., 3.]));
        // A marquee tests the box with the stroke, the head and the tail.
        assert_eq!(line([0., 0.], [10., 0.]).reach_bounds(), [-2., -2., 12., 2.]);
        assert_eq!(Item::new(Shape::Arrow([0., 0.], [10., 0.]), DEFAULT_COLOR, 4.).reach_bounds(), [-20., -20., 30., 20.]);
        assert_eq!(bubble.reach_bounds()[3], 60. + 15. + 2.);
    }

    #[test]
    fn resizing_honours_shift_alt_and_ctrl() {
        let none = Mods::default();
        let (shift, alt, ctrl) = (Mods { shift: true, ..none }, Mods { alt: true, ..none }, Mods { ctrl: true, ..none });
        let rect = Item::new(Shape::Rect([0., 0.], [100., 50.]), DEFAULT_COLOR, 4.);
        assert_eq!(rect.resized(7, [20., 30.], none).bounds(), [0., 0., 120., 80.]);
        // Shift keeps the ratio by the larger factor; a side handle scales the other side about the middle.
        assert_eq!(rect.resized(7, [20., 30.], shift).bounds(), [0., 0., 160., 80.]);
        assert_eq!(rect.resized(4, [100., 0.], shift).bounds(), [0., -25., 200., 75.]);
        // Alt grows about the middle, twice as fast.
        assert_eq!(rect.resized(7, [10., 10.], alt).bounds(), [-10., -10., 110., 60.]);
        assert_eq!(rect.resized(0, [10., 5.], none).bounds(), [10., 5., 100., 50.]);
        // Through itself it flips.
        assert_eq!(rect.resized(4, [-150., 0.], none).bounds(), [-50., 0., 0., 50.]);
        let line = line([0., 0.], [100., 0.]);
        assert_eq!(line.resized(1, [0., 40.], none).shape, Shape::Line([0., 0.], [100., 40.]));
        let Shape::Line(_, end) = line.resized(1, [-4., 96.], shift).shape else { panic!() };
        assert!(dist(end, [96., 96.]) < 1e-3, "the 8 px grid, then 45 degrees at the same length: {end:?}");
        assert_eq!(line.resized(0, [0., 10.], alt).shape, Shape::Line([0., 10.], [100., -10.]));
        // Ctrl on a picture crops it: the box shrinks, the picture's scale stays.
        let picture = std::sync::Arc::new(Picture::new(200, 100, vec![0; 200 * 100 * 4]).unwrap());
        let pic = Item::new(Shape::Image { a: [0., 0.], b: [100., 50.], picture, src: None }, DEFAULT_COLOR, 1.);
        let cropped = pic.resized(4, [-50., 0.], ctrl);
        assert!(matches!(cropped.shape, Shape::Image { a: [0., 0.], b: [50., 50.], src: Some([0., 0., 100., 100.]), .. }), "{:?}", cropped.shape);
        // Pulled out again past the picture's edge it stops there, whole.
        let back = cropped.resized(4, [80., 0.], ctrl);
        assert!(matches!(back.shape, Shape::Image { a: [0., 0.], b: [100., 50.], src: None, .. }), "{:?}", back.shape);
        assert!(matches!(pic.resized(4, [-50., 0.], none).shape, Shape::Image { b: [50., 50.], src: None, .. }));
        // A turned box keeps the edge across from the handle in place.
        let mut turned = rect.clone();
        turned.angle = 90.;
        let grown = turned.resized(4, [0., 20.], none);
        let near = |a: Point, b: Point| dist(a, b) < 1e-3;
        assert!(near(grown.handles()[3], turned.handles()[3]) && near(grown.handles()[4], [50., 95.]), "{:?}", grown.handles());
    }

    #[test]
    fn the_grip_turns_by_what_the_pointer_turned() {
        let mut r = Item::new(Shape::Rect([0., 0.], [100., 100.]), DEFAULT_COLOR, 4.);
        r.angle = 10.;
        // Pressed a little off the grip's line, the mark does not jump.
        assert_eq!(r.rotated([55., 0.], [55., 0.], false), 10.);
        assert!((r.rotated([50., 0.], [100., 50.], false) - 100.).abs() < 1e-3);
        assert_eq!(r.rotated([50., 0.], [99., 48.], true), 105.);
    }

    #[test]
    fn marks_are_arranged_and_duplicated_as_a_block() {
        let mut marks = <Annotations>::default();
        for x in 0..5 {
            marks.add(line([x as f32 * 10., 0.], [x as f32 * 10., 50.]));
        }
        let xs = |m: &Annotations| m.items().iter().map(|i| i.bounds()[0] as u32 / 10).collect::<Vec<_>>();
        assert_eq!(marks.arrange(&[1, 3], Arrange::ToFront), Some(vec![0, 3, 1, 4, 2]));
        assert_eq!(xs(&marks), [0, 2, 4, 1, 3]);
        assert_eq!((marks.arrange(&[3, 4], Arrange::ToFront), marks.arrange(&[3, 4], Arrange::Forward)), (None, None));
        let before = marks.changes();
        assert_eq!(marks.arrange(&[0, 2], Arrange::Forward), Some(vec![1, 0, 3, 2, 4]));
        assert_eq!((xs(&marks), marks.changes()), (vec![2, 0, 1, 4, 3], before + 1));
        assert_eq!(marks.arrange(&[1, 3], Arrange::Backward), Some(vec![1, 0, 3, 2, 4]));
        assert_eq!(xs(&marks), [0, 2, 4, 1, 3]);
        assert_eq!(marks.arrange(&[4], Arrange::ToBack), Some(vec![1, 2, 3, 4, 0]));
        assert_eq!(xs(&marks), [3, 0, 2, 4, 1]);

        marks.add_step([5., 5.], DEFAULT_COLOR);
        // Copies go on top in stacking order, 16 px off; the answer is in the selection's order.
        assert_eq!(marks.duplicate(&[5, 0], 16.), [7, 6]);
        assert_eq!(marks.items()[6].bounds()[..2], [46., 16.]);
        assert!(matches!(marks.items()[7].shape, Shape::Step { at: [21., 21.], n: 2, .. }));
        assert!(marks.undo() && marks.items().len() == 6 && marks.next_step() == 2);
    }

    #[test]
    fn quick_changes_of_one_property_are_one_undo_step() {
        let mut marks = <Annotations>::default();
        marks.add(line([0., 0.], [10., 0.]));
        for _ in 0..3 {
            marks.edit_coalesced(7, 0)[0].move_by([1., 0.]);
        }
        assert_eq!(marks.items()[0].bounds()[0], 3.);
        marks.edit_coalesced(8, 0)[0].width = 9.;
        marks.break_run();
        marks.edit_coalesced(8, 0)[0].width = 10.;
        assert!(marks.undo() && marks.items()[0].width == 9.);
        assert!(marks.undo() && marks.items()[0].width == 4. && marks.items()[0].bounds()[0] == 3.);
        assert!(marks.undo() && marks.items()[0].bounds()[0] == 0.);
        assert!(marks.undo() && marks.is_empty() && !marks.can_undo());
    }

    #[test]
    fn history_drops_its_oldest_bases_over_256_mib() {
        let mut marks = Annotations::on(0u32).weighed(|_| 100 << 20, |a, b| a == b);
        // Ten steps on one base weigh it once.
        for _ in 0..10 {
            marks.add(line([0., 0.], [10., 0.]));
        }
        assert_eq!(marks.undo.len(), 10);
        // A third distinct base is over the cap, but the last 8 steps hold all three: letting
        // the older ones go would free nothing, nor does a drag called off cost a step.
        for base in 1..4 {
            marks.rebase(base, Vec::new());
        }
        marks.add(line([0., 0.], [10., 0.]));
        marks.edit(0, true);
        marks.revert();
        assert_eq!((marks.undo.len(), marks.trimmed), (14, 0));
        // Once they do not, the oldest entries go, down to 8.
        for base in 4..40 {
            marks.rebase(base, Vec::new());
        }
        assert_eq!((marks.undo.len(), marks.let_go.len()), (8, 0));
        // A drag that would let 50 marks on an old base go puts them back when called off.
        for _ in 0..50 {
            marks.add(line([0., 0.], [10., 0.]));
        }
        for base in 40..45 {
            marks.rebase(base, Vec::new());
        }
        for _ in 0..3 {
            marks.add(line([0., 0.], [10., 0.]));
        }
        let kept = (marks.undo.len(), marks.trimmed);
        assert!(kept.0 > 50);
        marks.edit(0, true);
        assert!(marks.undo.len() <= 9);
        marks.revert();
        assert_eq!((marks.undo.len(), marks.trimmed), kept);
        while marks.undo() {}
        assert!(*marks.base() == 39 && marks.touched(), "the first of the kept is not the picture it began with");
    }

    #[test]
    fn measures_are_listed_in_three_formats() {
        let mut marks = <Annotations>::default();
        marks.add(Item::new(Shape::Measure { a: [0., 0.], b: [30., 40.], boxed: false }, DEFAULT_COLOR, 4.));
        marks.add(Item::new(Shape::Measure { a: [0., 0.], b: [30., 40.], boxed: true }, DEFAULT_COLOR, 4.));
        assert_eq!((marks.measures_text("readable"), marks.measures_text("plain"), marks.measures_text("css")), ("50 px\n30 × 40".into(), "50\n30x40".into(), "50px\nwidth: 30px; height: 40px".into()));
    }

    #[test]
    fn a_selections_box_carries_its_marks_and_never_turns_over() {
        let from = [0., 0., 100., 50.];
        assert_eq!(resized_box(from, 7, [100., 50.], Mods::default()), [0., 0., 200., 100.]);
        assert_eq!(resized_box(from, 0, [500., 500.], Mods::default()), [99., 49., 100., 50.]);
        assert_eq!(resized_box(from, 4, [-20., 9.], Mods { alt: true, ..Mods::default() }), [20., 0., 80., 50.]);
        let shift = Mods { shift: true, ..Mods::default() };
        assert_eq!(resized_box(from, 7, [100., 0.], shift), [0., 0., 200., 100.]);
        let to = [10., 10., 210., 110.];
        let pen = Item::new(Shape::Pen(vec![[0., 0.], [100., 50.]]), FILL_COLOR, 3.).fitted(from, to);
        assert_eq!((pen.shape, pen.width), (Shape::Pen(vec![[10., 10.], [210., 110.]]), 3.));
        let step = Item { size: 20., ..Item::new(Shape::Step { at: [50., 25.], n: 1, source: Some([5., 5.]) }, FILL_COLOR, 2.) }.fitted(from, to);
        assert_eq!((step.shape, step.size), (Shape::Step { at: [110., 60.], n: 1, source: Some([5., 5.]) }, 40.));
        // A flat selection has no height to stretch: nothing divides by it.
        let line = Item::new(Shape::Line([0., 5.], [100., 5.]), FILL_COLOR, 2.).fitted([0., 5., 100., 5.], [0., 5., 50., 5.]);
        assert_eq!(line.shape, Shape::Line([0., 5.], [50., 5.]));
    }

    #[test]
    fn a_reverted_step_leaves_nothing_to_undo_or_redo() {
        let mut marks: Annotations = Annotations::default();
        marks.add_step([20., 20.], FILL_COLOR);
        let before = marks.items().to_vec();
        marks.duplicate(&[0], 0.);
        marks.revert();
        assert_eq!((marks.items(), marks.next_step(), marks.can_redo()), (&before[..], 2, false));
        marks.undo();
        assert!(marks.is_empty() && !marks.can_undo());
    }
}
