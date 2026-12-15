//! Zoom and pan of the editor's stage, after canvasFlick in EditorWindow.qml. Lengths are
//! logical pixels; a zoom of 1 shows one image pixel on one device pixel.

/// The widest the zoomed picture may get in device pixels (texCap).
const TEX_CAP: f32 = 6000.;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct View {
    /// 0 fits the window (never upscaling); anything else is the zoom itself.
    pub zoom: f32,
    /// How far the content is scrolled (contentX, contentY).
    pub scroll: (f32, f32),
}

/// Where the picture stands in the stage for one frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placed {
    /// Logical pixels per image pixel.
    pub scale: f32,
    /// The picture's top-left corner from the stage's.
    pub origin: (f32, f32),
    pub size: (f32, f32),
}

impl Placed {
    pub fn to_image(&self, p: (f32, f32)) -> [f32; 2] {
        [(p.0 - self.origin.0) / self.scale, (p.1 - self.origin.1) / self.scale]
    }
}

/// How far from the stage's edge a press takes the scrollbar: its 5 px and the 2 px each side.
const BAR_REACH: f32 = 9.;

/// A scrollbar's thumb on a track `along` long, scrolled `from` of `whole`: its start and
/// length, when the content runs past the track.
pub fn thumb(along: f32, from: f32, whole: f32) -> Option<(f32, f32)> {
    (whole > along + 0.5).then(|| (from / whole * along, (along / whole * along).max(24.).min(along)))
}

/// The stage: its size, the room a fitted picture keeps clear (padSide, padTop, padBottom),
/// how far past the bottom it may still pan (bottomMargin), the image in pixels and the
/// display's scale factor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stage {
    pub size: (f32, f32),
    pub pad: (f32, f32, f32),
    pub margin: f32,
    pub image: (u32, u32),
    pub dpr: f32,
}

impl Stage {
    fn image(&self) -> (f32, f32) {
        (self.image.0.max(1) as f32, self.image.1.max(1) as f32)
    }

    /// availW, availH: the clear area.
    pub fn avail(&self) -> (f32, f32) {
        ((self.size.0 - 2. * self.pad.0).max(1.), (self.size.1 - self.pad.1 - self.pad.2).max(1.))
    }

    pub fn fit(&self) -> f32 {
        let ((iw, ih), (aw, ah)) = (self.image(), self.avail());
        (aw * self.dpr / iw).min(ah * self.dpr / ih).min(1.)
    }

    /// The zoom cap: 4, or less where the picture would pass the texture cap, but never
    /// under the fit.
    pub fn max_zoom(&self) -> f32 {
        let (iw, ih) = self.image();
        self.fit().max(4f32.min(TEX_CAP / iw).min(TEX_CAP / ih))
    }

    /// Under the fit only where the fit is already under 0.1, or it would zoom in.
    pub fn min_zoom(&self) -> f32 {
        self.fit().min(0.1)
    }

    pub fn scale_of(&self, view: &View) -> f32 {
        if view.zoom > 0. { view.zoom.min(self.max_zoom()) } else { self.fit() }
    }

    /// The picture's size on screen and the scrolled content's (contentWidth, contentHeight).
    pub fn content(&self, scale: f32) -> ((f32, f32), (f32, f32)) {
        let (iw, ih) = self.image();
        let canvas = (iw * scale / self.dpr, ih * scale / self.dpr);
        (canvas, (self.size.0.max(canvas.0 + 2. * self.pad.0), self.size.1.max(canvas.1 + self.pad.1 + self.pad.2)))
    }

    pub fn place(&self, view: &View) -> Placed {
        let scale = self.scale_of(view);
        let ((canvas, _), (aw, ah)) = (self.content(scale), self.avail());
        let scroll = self.clamped(view, scale);
        let at = (self.pad.0 + ((aw - canvas.0) / 2.).max(0.), self.pad.1 + ((ah - canvas.1) / 2.).max(0.));
        Placed { scale: scale / self.dpr, origin: (at.0 - scroll.0, at.1 - scroll.1), size: canvas }
    }

    /// clampPan.
    pub fn clamped(&self, view: &View, scale: f32) -> (f32, f32) {
        let (_, content) = self.content(scale);
        (view.scroll.0.clamp(0., content.0 - self.size.0), view.scroll.1.clamp(0., content.1 - self.size.1 + self.margin.max(0.)))
    }

    pub fn can_pan(&self, view: &View) -> bool {
        let (_, content) = self.content(self.scale_of(view));
        content.0 > self.size.0 + 0.5 || content.1 > self.size.1 + 0.5 || self.margin > 0.5
    }

    /// Whether the whole picture is inside the clear area: only then it casts a shadow.
    pub fn fits(&self, view: &View) -> bool {
        let ((canvas, _), (aw, ah)) = (self.content(self.scale_of(view)), self.avail());
        canvas.0 <= aw + 0.5 && canvas.1 <= ah + 0.5
    }

    /// A left press at `at` (from the stage's corner) on a scrollbar: the axis (0 across,
    /// 1 down) and how far along the thumb it holds. Off the thumb it holds the middle,
    /// so the thumb comes under the pointer (QQuickScrollBar::handlePress).
    pub fn bar_at(&self, view: &View, at: (f32, f32)) -> Option<(usize, f32)> {
        let scale = self.scale_of(view);
        let (scroll, content) = (self.clamped(view, scale), self.content(scale).1);
        let (at, size) = ([at.0, at.1], [self.size.0, self.size.1]);
        (0..2).find_map(|axis| {
            let (start, length) = thumb(size[axis], [scroll.0, scroll.1][axis], [content.0, content.1][axis])?;
            let hold = at[axis] - start;
            (at[1 - axis] >= size[1 - axis] - BAR_REACH).then(|| (axis, if (0. ..=length).contains(&hold) { hold } else { length / 2. }))
        })
    }

    /// The thumb `bar_at` holds, dragged to the pointer at `at`.
    pub fn bar_drag(&self, view: &mut View, (axis, hold): (usize, f32), at: (f32, f32)) {
        let scale = self.scale_of(view);
        let (along, whole) = if axis == 0 { (self.size.0, self.content(scale).1.0) } else { (self.size.1, self.content(scale).1.1) };
        let to = ([at.0, at.1][axis] - hold) / along * whole;
        if axis == 0 { view.scroll.0 = to } else { view.scroll.1 = to }
        view.scroll = self.clamped(view, scale);
    }

    pub fn pan_by(&self, view: &mut View, d: (f32, f32)) {
        view.scroll = (view.scroll.0 - d.0, view.scroll.1 - d.1);
        view.scroll = self.clamped(view, self.scale_of(view));
    }

    /// Zooms to `z` with the image pixel under `anchor` (the middle of the clear area when
    /// None) staying where it is.
    pub fn zoom_to(&self, view: &mut View, z: f32, anchor: Option<(f32, f32)>) {
        let (aw, ah) = self.avail();
        let anchor = anchor.unwrap_or((self.pad.0 + aw / 2., self.pad.1 + ah / 2.));
        view.scroll = self.clamped(view, self.scale_of(view));
        let before = self.place(view);
        let at = before.to_image(anchor);
        view.zoom = z.clamp(self.min_zoom(), self.max_zoom());
        view.scroll = (0., 0.);
        let after = self.place(view);
        view.scroll = (after.origin.0 + at[0] * after.scale - anchor.0, after.origin.1 + at[1] * after.scale - anchor.1);
        view.scroll = self.clamped(view, view.zoom);
    }

    pub fn zoom_by(&self, view: &mut View, f: f32, anchor: Option<(f32, f32)>) {
        self.zoom_to(view, self.scale_of(view) * f, anchor)
    }

    /// toggleZoom: fit and 100% are the two views worth one click.
    pub fn toggle(&self, view: &mut View, anchor: Option<(f32, f32)>) {
        if view.zoom > 0. {
            view.zoom = 0.;
            view.scroll = self.clamped(view, self.fit());
        } else {
            self.zoom_to(view, self.max_zoom().min(1.), anchor)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(image: (u32, u32)) -> Stage {
        Stage { size: (800., 600.), pad: (32., 32., 32.), margin: 0., image, dpr: 1. }
    }

    #[test]
    fn fit_never_upscales_and_the_cap_follows_the_picture() {
        let small = stage((200, 100));
        assert_eq!((small.fit(), small.max_zoom(), small.min_zoom()), (1., 4., 0.1));
        let p = small.place(&View::default());
        assert_eq!((p.scale, p.origin, p.size), (1., (300., 250.), (200., 100.)));

        let wide = stage((3000, 1000));
        assert_eq!(wide.fit(), 736. / 3000.);
        assert_eq!(wide.max_zoom(), 2., "6000 px of texture over 3000 px of picture");
        let huge = stage((20000, 20000));
        assert!(huge.fit() < 0.1 && huge.max_zoom() == 0.3 && huge.min_zoom() == huge.fit());
        // A picture so large that even its fit is past the cap still fits.
        let vast = stage((100, 80000));
        assert_eq!(vast.max_zoom(), vast.fit().max(6000. / 80000.));

        // At 2x the same picture is half the zoom on screen and the cap halves.
        let hidpi = Stage { dpr: 2., ..small };
        assert_eq!((hidpi.place(&View::default()).size, hidpi.max_zoom()), ((100., 50.), 4.));
    }

    #[test]
    fn zoom_holds_the_pixel_under_the_anchor_and_stops_at_the_caps() {
        let s = stage((1000, 1000));
        let mut v = View::default();
        let anchor = (500., 200.);
        let before = s.place(&v).to_image(anchor);
        s.zoom_to(&mut v, 3., Some(anchor));
        let after = s.place(&v).to_image(anchor);
        assert!((before[0] - after[0]).abs() < 0.01 && (before[1] - after[1]).abs() < 0.01, "{before:?} {after:?}");
        s.zoom_by(&mut v, 10., None);
        assert_eq!(v.zoom, 4.);
        s.zoom_to(&mut v, 0.001, None);
        assert_eq!(v.zoom, 0.1);
        s.toggle(&mut v, None);
        assert_eq!(v, View::default());
        s.toggle(&mut v, None);
        assert_eq!(v.zoom, 1.);
    }

    #[test]
    fn a_scrollbar_drag_scrolls_and_a_press_off_the_thumb_holds_its_middle() {
        let s = stage((1000, 1000));
        let mut v = View::default();
        assert_eq!(s.bar_at(&v, (400., 595.)), None, "a fitted picture has no bars");
        s.zoom_to(&mut v, 2., None);
        let (_, content) = s.content(2.);
        let length = 800. / content.0 * 800.;
        v.scroll = (0., 0.);
        assert_eq!(s.bar_at(&v, (10., 595.)), Some((0, 10.)));
        assert_eq!(s.bar_at(&v, (10., 580.)), None, "above the bar is the picture");
        assert_eq!(s.bar_at(&v, (795., 300.)), Some((1, 600. / content.1 * 600. / 2.)));
        s.bar_drag(&mut v, (0, 10.), (110., 595.));
        assert_eq!(v.scroll.0, 100. / 800. * content.0);
        s.bar_drag(&mut v, (0, 10.), (1e6, 595.));
        assert_eq!(v.scroll.0, content.0 - 800.);
        assert_eq!(s.bar_at(&v, (5., 595.)), Some((0, length / 2.)));
    }

    #[test]
    fn pan_stops_at_the_edges() {
        let s = stage((1000, 1000));
        let mut v = View::default();
        assert!(!s.can_pan(&v));
        s.pan_by(&mut v, (-50., -50.));
        assert_eq!(v.scroll, (0., 0.), "a fitted picture does not pan");
        s.zoom_to(&mut v, 2., None);
        assert!(s.can_pan(&v));
        s.pan_by(&mut v, (1e6, 1e6));
        assert_eq!((v.scroll, s.place(&v).origin), ((0., 0.), (32., 32.)));
        s.pan_by(&mut v, (-1e6, -1e6));
        assert_eq!(v.scroll, (2064. - 800., 2064. - 600.));
    }

    #[test]
    fn the_pads_centre_the_picture_in_the_clear_area_and_the_margin_pans_past_it() {
        // Floating: 12 px at the sides, a pill row over the picture and 88 px under it.
        let s = Stage { size: (1100., 760.), pad: (12., 88., 88.), margin: 0., image: (800, 500), dpr: 1. };
        let p = s.place(&View::default());
        assert_eq!((s.avail(), p.scale, p.origin), ((1076., 584.), 1., (150., 130.)));
        assert!(s.fits(&View::default()) && !s.can_pan(&View::default()));
        let mut v = View::default();
        s.zoom_to(&mut v, 2., None);
        let centre = s.place(&v).to_image((12. + 538., 88. + 292.));
        assert!((centre[0] - 400.).abs() < 0.01 && (centre[1] - 250.).abs() < 0.01, "{centre:?}");
        assert!(!s.fits(&v));
        // Wrapped options lift the bottom: the fitted picture may pan up by the margin.
        let lifted = Stage { margin: 40., ..s };
        let mut v = View::default();
        assert!(lifted.can_pan(&v));
        lifted.pan_by(&mut v, (0., -100.));
        assert_eq!(v.scroll, (0., 40.));
    }
}
