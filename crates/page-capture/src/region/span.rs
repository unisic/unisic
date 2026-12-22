//! A new selection dragged over a screen's edge onto others: one rectangle on the desktop,
//! of which each screen shows and gives its part. It can be captured, recorded or canceled;
//! there is nothing to resize, nudge or draw on.

use super::{Screen, Session, picture};
use crate::scroll::Spot;
use crate::selection::{Rect, Selection, scale};
use unisic_capture::{Image, image::{Rgba, imageops}};
use unisic_tools::Tool;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    /// Left, top, right, bottom in the desktop's layout.
    pub rect: [f64; 4],
    /// The screen the drag ended on, which has the toolbar and the size badge.
    pub end: usize,
}

impl Screen {
    /// Image pixels per desktop pixel.
    fn scale(&self) -> (f64, f64) {
        scale(self.size, (self.geometry[2].into(), self.geometry[3].into()))
    }

    fn desktop(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let (sx, sy) = self.scale();
        (f64::from(self.geometry[0]) + x / sx, f64::from(self.geometry[1]) + y / sy)
    }

    fn local(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let (sx, sy) = self.scale();
        ((x - f64::from(self.geometry[0])) * sx, (y - f64::from(self.geometry[1])) * sy)
    }

    /// What of a desktop rectangle is on this screen, in its image pixels.
    fn part(&self, [l, t, r, b]: [f64; 4]) -> Option<Rect> {
        let mut part = Selection::new(self.size.0, self.size.1);
        part.set(self.local((l, t)), self.local((r, b)));
        Some(part.rect).filter(|r| r.width() > 0 && r.height() > 0)
    }

    fn corners(&self, r: Rect) -> [(f64, f64); 2] {
        [self.desktop((r.left.into(), r.top.into())), self.desktop((r.right.into(), r.bottom.into()))]
    }
}

impl Session {
    /// The drag on overlay `index` is at `p`, in its image pixels: past its edge and on
    /// another screen, the selection becomes a span, and back on this one it is none.
    pub(super) fn span_to(&mut self, index: usize, p: (f64, f64)) {
        self.span = self.spanned(index, p);
    }

    fn spanned(&self, index: usize, p: (f64, f64)) -> Option<Span> {
        let screen = &self.screens[index];
        let start = screen.selection.start().filter(|_| self.spans)?;
        // Two pixels are no selection, as on one screen.
        if screen.selection.whole().contains(p) || (p.0 - start.0).abs() <= 2. || (p.1 - start.1).abs() <= 2. {
            return None;
        }
        let (a, b) = (screen.desktop(start), screen.desktop(p));
        let drag = [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)];
        let on: Vec<usize> = (0..self.screens.len()).filter(|&i| self.screens[i].part(drag).is_some()).collect();
        if on.iter().all(|&i| i == index) {
            return None;
        }
        // Cut to what the screens hold, on their whole pixels.
        let rect = on.iter().filter_map(|&i| Some(self.screens[i].corners(self.screens[i].part(drag)?))).fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[l, t, r, b], [from, to]| [l.min(from.0), t.min(from.1), r.max(to.0), b.max(to.1)],
        );
        let under = |i: &usize| self.screens[*i].selection.whole().contains(self.screens[*i].local(b));
        // Let go where there is no screen, the bar stays where the drag began.
        let end = on.iter().copied().find(under).unwrap_or(if on.contains(&index) { index } else { on[0] });
        Some(Span { rect, end })
    }

    /// The span's part on screen `index`, in its image pixels.
    pub(super) fn part(&self, index: usize) -> Option<Rect> {
        self.screens[index].part(self.span?.rect)
    }

    /// The whole span in the image pixels of a screen it is on: past its edges, so the frame
    /// has no line where the screens meet.
    pub(super) fn outline(&self, index: usize) -> Option<[f64; 4]> {
        self.part(index)?;
        let [l, t, r, b] = self.span?.rect;
        let ((l, t), (r, b)) = (self.screens[index].local((l, t)), self.screens[index].local((r, b)));
        Some([l, t, r, b])
    }

    /// The drag on overlay `index` ended. Whether capture on release (`on`) takes what it made.
    pub(super) fn release(&mut self, index: usize, on: bool) -> bool {
        let selection = &mut self.screens[index].selection;
        if self.span.is_none() {
            return super::confirms_on_release(selection, self.purpose, on);
        }
        // From here on the span is the only selection there is.
        selection.clear();
        self.drawing.tools.pick(Tool::Select);
        self.purpose.tools() && on
    }

    /// Where a recording of the span is: on the screen the drag ended on, past its edges.
    pub(super) fn span_spot(&self) -> Option<Spot> {
        let end = self.span?.end;
        let [left, top, right, bottom] = self.outline(end)?.map(|v| v.round() as i32);
        Some(Spot { rect: Rect { left, top, right, bottom }, window: false, ..self.screens[end].spot(&self.screens) })
    }

    /// The scale of the span's picture, the largest of its screens' so none loses pixels,
    /// and its size.
    fn span_scale(&self) -> Option<((f64, f64), (u32, u32))> {
        let [l, t, r, b] = self.span?.rect;
        let on = (0..self.screens.len()).filter(|&i| self.part(i).is_some()).map(|i| self.screens[i].scale());
        let (sx, sy) = on.fold((0f64, 0f64), |(x, y), s| (x.max(s.0), y.max(s.1)));
        Some(((sx, sy), (((r - l) * sx).round() as u32, ((b - t) * sy).round() as u32)))
    }

    pub(super) fn span_size(&self) -> Option<(u32, u32)> {
        Some(self.span_scale()?.1)
    }

    /// Makes the span's picture: each screen's part with its marks, side by side as on the
    /// desktop, and black where there is no screen. It may resize whole screens, so it is
    /// for another thread.
    pub(super) fn stitch(&self) -> Option<impl FnOnce() -> Image + Send + use<>> {
        let [left, top, ..] = self.span?.rect;
        let ((sx, sy), size) = self.span_scale()?;
        let parts: Vec<_> = (0..self.screens.len())
            .filter_map(|i| {
                let (screen, r) = (&self.screens[i], self.part(i)?);
                let [from, to] = screen.corners(r).map(|(x, y)| (((x - left) * sx).round() as u32, ((y - top) * sy).round() as u32));
                // Rounded layouts put equal scales a little apart: a pixel repeated, not a blur.
                let same = (sx / screen.scale().0 - 1.).abs() < 0.01;
                let filter = if same { imageops::FilterType::Nearest } else { imageops::FilterType::Triangle };
                Some((screen.image.clone(), screen.size.0, r, screen.marks.items().to_vec(), from, (to.0 - from.0, to.1 - from.1), filter))
            })
            .collect();
        Some(move || {
            let mut out = Image::from_pixel(size.0, size.1, Rgba([0, 0, 0, 255]));
            for (image, width, r, marks, (x, y), (w, h), filter) in parts {
                let mut part = picture(&image, width, r, &marks);
                if part.dimensions() != (w, h) {
                    part = imageops::resize(&part, w, h, filter);
                }
                imageops::replace(&mut out, &part, x.into(), y.into());
            }
            out
        })
    }
}
