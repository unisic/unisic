// A recording smaller than the screen: every frame is brought down so its shorter side has
// the pixels asked for, before the encoder sees it. KWin, ScreenCaptureKit and the Windows
// sources render smaller themselves; `Scaled` does it on the CPU for all others.

use crate::{
    overlay::{PointerSample, Sprite},
    source::{Frame, FrameSource},
};

/// The most pixels the shorter and the longer side of a recording may have, 0 for any.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    pub short: u32,
    pub long: u32,
}

/// What `limits` leave of a `w`x`h` picture, as pixels to keep out of so many; None when it
/// is within them.
fn share(w: u32, h: u32, limits: Limits) -> Option<(u32, u32)> {
    let over = [(limits.short, w.min(h)), (limits.long, w.max(h))].into_iter().filter(|(most, side)| *most > 0 && side > most);
    over.min_by(|a, b| (u64::from(a.0) * u64::from(b.1)).cmp(&(u64::from(b.0) * u64::from(a.1))))
}

/// The size of a `w`x`h` picture brought within `limits`, in even numbers; None when it
/// already is.
pub fn fit(w: u32, h: u32, limits: Limits) -> Option<(u32, u32)> {
    let (to, of) = share(w, h, limits)?;
    let even = |v: u32| ((f64::from(v) * f64::from(to) / f64::from(of) / 2.).round() as u32 * 2).max(2);
    Some((even(w), even(h)))
}

/// The scale to ask KWin for, which renders a `w`x`h` region (logical) at any. It takes the
/// scale in 1/256 and cuts the rest: rounded up, 720p is not 716 lines, but the longer side
/// never passes its limit.
#[cfg(any(target_os = "linux", test))]
pub fn cast_scale([w, h]: [i32; 2], scale: f64, limits: Limits) -> f64 {
    let px = |v: i32| (f64::from(v) * scale).round() as u32;
    let Some((to, of)) = share(px(w), px(h), limits) else { return scale };
    // The nudge is for a division that lands a hair beside a whole step.
    let steps = (f64::from(to) / f64::from(of) * scale * 256. - 1e-6).ceil();
    let most = (f64::from(limits.long) / f64::from(w.max(h)) * 256. + 1e-6).floor();
    (if limits.long > 0 { steps.min(most) } else { steps }) / 256.
}

/// For each of `to` pixels the first of the `from` pixels it covers and their shares, which
/// add up to 256.
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<u16>)> {
    let step = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (a, b) = (i as f64 * step, ((i + 1) as f64 * step).min(from as f64));
            let edge = |v: f64| ((v.clamp(a, b) - a) / (b - a) * 256.).round() as u16;
            let first = a as usize;
            (first, (first..(b.ceil() as usize).min(from)).map(|p| edge(p as f64 + 1.) - edge(p as f64)).collect())
        })
        .collect()
}

/// Shrinks pictures of four bytes a pixel, each new pixel the average of what it covers.
#[derive(Default)]
pub struct Shrink {
    sizes: [usize; 4],
    columns: Vec<(usize, Vec<u16>)>,
    rows: Vec<(usize, Vec<u16>)>,
}

impl Shrink {
    /// `to` is not bigger than `from` either way.
    pub fn run(&mut self, src: &[u8], from: (u32, u32), dst: &mut Vec<u8>, to: (u32, u32)) {
        let sizes = [from.0, from.1, to.0, to.1].map(|v| v as usize);
        let [w, _, out_w, out_h] = sizes;
        if self.sizes != sizes {
            (self.columns, self.rows, self.sizes) = (shares(w, out_w), shares(sizes[1], out_h), sizes);
        }
        dst.resize(out_w * out_h * 4, 0);
        // Up to four threads for a screen: on one, 5120x1440 to 4096x1152 took 16 ms, a whole
        // frame at 60 a second. A pointer's picture is not worth starting any.
        let threads = if out_h < 256 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) };
        let band = out_h.div_ceil(threads);
        let columns = &self.columns;
        std::thread::scope(|scope| {
            let mut bands = self.rows.chunks(band).zip(dst.chunks_mut(band * out_w * 4));
            let own = bands.next();
            for (rows, out) in bands {
                scope.spawn(move || shrink_rows(src, w, columns, rows, out));
            }
            if let Some((rows, out)) = own {
                shrink_rows(src, w, columns, rows, out);
            }
        });
    }
}

/// The new `rows` of a picture `w` pixels wide, into `out`.
fn shrink_rows(src: &[u8], w: usize, columns: &[(usize, Vec<u16>)], rows: &[(usize, Vec<u16>)], out: &mut [u8]) {
    let mut line = vec![0u16; w * 4];
    for ((top, parts), out) in rows.iter().zip(out.chunks_exact_mut(columns.len() * 4)) {
        // The rows first, into one line: the compiler makes vector code of this loop. A sum
        // is at most 255 * 256, so 16 bits hold it with the rounding.
        line.fill(128);
        for (row, part) in src[top * w * 4..].chunks_exact(w * 4).zip(parts) {
            line.iter_mut().zip(row).for_each(|(sum, v)| *sum += u16::from(*v) * part);
        }
        for ((left, parts), pixel) in columns.iter().zip(out.chunks_exact_mut(4)) {
            let mut sum = [128u32; 4];
            for (px, part) in line[left * 4..].chunks_exact(4).zip(parts) {
                for (s, v) in sum.iter_mut().zip(px) {
                    *s += u32::from(v >> 8) * u32::from(*part);
                }
            }
            for (o, s) in pixel.iter_mut().zip(sum) {
                *o = (s >> 8) as u8;
            }
        }
    }
}

/// The pointer's places and pictures, taken in a full-size frame, for one `by` times its size.
pub fn shrink_pointer(samples: &mut [PointerSample], by: f64) {
    for s in samples.iter_mut().filter(|_| by < 1.) {
        (s.x, s.y) = (s.x * by, s.y * by);
        if let Some((sprite, hot)) = &mut s.bitmap {
            let small = |v: u32| (f64::from(v) * by).round().max(1.) as u32;
            let (width, height) = (small(sprite.width), small(sprite.height));
            let mut data = Vec::new();
            if !sprite.data.is_empty() {
                Shrink::default().run(&sprite.data, (sprite.width, sprite.height), &mut data, (width, height));
            }
            *sprite = Sprite { width, height, data };
            *hot = hot.map(|v| (f64::from(v) * by).round() as i32);
        }
    }
}

/// Brings every frame of `inner` within `limits` on the CPU.
pub struct Scaled<S> {
    inner: S,
    limits: Limits,
    whole: Frame,
    shrink: Shrink,
    by: f64,
}

impl<S> Scaled<S> {
    pub fn new(inner: S, limits: Limits) -> Self {
        Self { inner, limits, whole: Frame::default(), shrink: Shrink::default(), by: 1. }
    }
}

impl<S: FrameSource> FrameSource for Scaled<S> {
    fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
        if !self.inner.latest(&mut self.whole)? {
            return Ok(false);
        }
        let from = (self.whole.width, self.whole.height);
        let Some(to) = fit(from.0, from.1, self.limits) else {
            self.by = 1.;
            std::mem::swap(frame, &mut self.whole);
            return Ok(true);
        };
        self.by = f64::from(to.0) / f64::from(from.0);
        self.shrink.run(&self.whole.data, from, &mut frame.data, to);
        (frame.width, frame.height, frame.format) = (to.0, to.1, self.whole.format);
        Ok(true)
    }

    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn pointer(&mut self) -> Vec<PointerSample> {
        let mut samples = self.inner.pointer();
        shrink_pointer(&mut samples, self.by);
        samples
    }

    fn pointer_apart(&self) -> bool {
        self.inner.pointer_apart()
    }

    fn hides_own_windows(&self) -> bool {
        self.inner.hides_own_windows()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::PixelFormat;

    #[test]
    fn the_shorter_side_gets_the_size_and_nothing_grows() {
        let fit = |w, h, short| fit(w, h, Limits { short, long: 0 });
        assert_eq!(fit(2560, 1440, 1080), Some((1920, 1080)));
        assert_eq!(fit(3440, 1440, 720), Some((1720, 720)));
        assert_eq!(fit(1440, 2560, 1080), Some((1080, 1920)));
        assert_eq!(fit(1366, 768, 720), Some((1280, 720)));
        assert_eq!(fit(1921, 1081, 720), Some((1280, 720)));
        assert_eq!((fit(2560, 1440, 0), fit(1280, 720, 720), fit(1920, 1080, 1440)), (None, None, None));
    }

    #[test]
    fn a_picture_too_wide_for_the_encoder_gets_its_width() {
        let at = |w, h, short| fit(w, h, Limits { short, long: 4096 });
        assert_eq!(at(5120, 1440, 0), Some((4096, 1152)));
        assert_eq!(at(1440, 5120, 0), Some((1152, 4096)));
        assert_eq!((at(4096, 2304, 0), at(3840, 2160, 0)), (None, None));
        // The smaller of the two wins.
        assert_eq!((at(5120, 1440, 720), at(5120, 1440, 1080)), (Some((2560, 720)), Some((3840, 1080))));
        assert_eq!(at(7680, 1440, 1080), Some((4096, 768)));
    }

    #[test]
    fn kwin_is_asked_for_no_more_than_the_encoder_takes() {
        let ask = |w: i32, h: i32, scale, short, long| cast_scale([w, h], scale, Limits { short, long });
        assert_eq!(ask(5120, 1440, 1., 0, 4096), 204. / 256.);
        assert_eq!(ask(4096, 1152, 1.25, 0, 4096), 1.);
        assert_eq!((ask(1920, 1080, 1.5, 0, 4096), ask(2560, 1440, 1., 0, 0)), (1.5, 1.));
        // Rounded up for the shorter side, as before.
        assert_eq!(ask(1366, 768, 1., 720, 4096), 240. / 256.);
        assert_eq!(ask(5120, 1440, 1., 1080, 4096), 192. / 256.);
        for w in 4097..9000 {
            let asked = ask(w, 1440, 1., 0, 4096);
            assert!((f64::from(w) * asked).ceil() <= 4096., "{w}: {asked}");
        }
    }

    #[test]
    fn the_threads_leave_no_seam() {
        let (from, to) = ((1000u32, 900u32), (800u32, 721u32));
        let src: Vec<u8> = (0..from.0 * from.1 * 4).map(|i| (i * 7 % 251) as u8).collect();
        let (mut shrink, mut out) = (Shrink::default(), Vec::new());
        shrink.run(&src, from, &mut out, to);
        let mut whole = vec![0; out.len()];
        shrink_rows(&src, from.0 as usize, &shrink.columns, &shrink.rows, &mut whole);
        assert!(out == whole);
    }

    #[test]
    fn a_pixel_is_the_average_of_what_it_covers() {
        let (mut shrink, mut out) = (Shrink::default(), Vec::new());
        let gray = |values: &[u8]| values.iter().flat_map(|v| [*v; 4]).collect::<Vec<u8>>();
        shrink.run(&gray(&[0, 100, 200, 100, 200, 100]), (3, 2), &mut out, (1, 1));
        assert!(out.iter().all(|v| v.abs_diff(117) <= 1), "{out:?}");
        // 3 to 2: each new pixel is one and a half old ones.
        shrink.run(&gray(&[0, 90, 180]), (3, 1), &mut out, (2, 1));
        assert!(out[0].abs_diff(30) <= 1 && out[4].abs_diff(150) <= 1, "{out:?}");
        // White stays white and black black at every ratio, up to the last row and column.
        for from in [(1366, 768), (2561, 1441), (1441, 2561)] {
            let to = fit(from.0, from.1, Limits { short: 720, long: 0 }).unwrap();
            for v in [0u8, 255] {
                shrink.run(&vec![v; (from.0 * from.1 * 4) as usize], from, &mut out, to);
                assert_eq!(out.len(), (to.0 * to.1 * 4) as usize);
                assert!(out.iter().all(|o| *o == v), "{from:?} {v}");
            }
        }
    }

    struct One(u32, u32);

    impl FrameSource for One {
        fn latest(&mut self, frame: &mut Frame) -> Result<bool, String> {
            (frame.width, frame.height, frame.format) = (self.0, self.1, PixelFormat::Bgrx);
            frame.data.resize((self.0 * self.1 * 4) as usize, 9);
            Ok(true)
        }

        fn name(&self) -> &'static str {
            "one"
        }

        fn pointer(&mut self) -> Vec<PointerSample> {
            let sprite = Sprite { width: 32, height: 32, data: vec![255; 32 * 32 * 4] };
            vec![PointerSample { x: 100., y: 50., shape: 1, bitmap: Some((sprite, [8, 4])), ..Default::default() }]
        }

        fn pointer_apart(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_scaled_source_shrinks_the_pointer_with_the_frame() {
        let mut frame = Frame::default();
        let mut small = Scaled::new(One(400, 200), Limits { short: 100, long: 0 });
        assert!(small.latest(&mut frame).unwrap() && small.pointer_apart());
        assert_eq!((frame.width, frame.height, frame.format, frame.data.len()), (200, 100, PixelFormat::Bgrx, 80_000));
        let p = small.pointer().remove(0);
        let (sprite, hot) = p.bitmap.unwrap();
        assert_eq!((p.x, p.y, sprite.width, sprite.height, sprite.data.len(), hot), (50., 25., 16, 16, 1024, [4, 2]));
        // Small enough already: the frame and the pointer go through as they are.
        let mut same = Scaled::new(One(400, 200), Limits { short: 720, long: 0 });
        assert!(same.latest(&mut frame).unwrap());
        assert_eq!((frame.width, frame.height, same.pointer()[0].x), (400, 200, 100.));
    }
}
