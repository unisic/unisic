//! The opening of the Welcome tour: the blades of the app's icon come together, fill the
//! window, shut and open again on the tour, as the shutter of a camera does. A first run's
//! tour ends the same way: they shut over it, the window leaves the full screen behind
//! them, and they open on the app.

use gpui::{App, Bounds, Div, FontWeight, IntoElement, PathBuilder, Pixels, Rgba, Size, Window, canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px};
use std::f32::consts::{FRAC_PI_3, PI};
use std::time::{Duration, Instant};
use unisic_kit::anim::mix;
use unisic_kit::theme::*;

use crate::Shell;

// The icon's own colors (assets/unisic.svg), the same under every theme: its tile, its
// blades clockwise from the right, and the brand's violet between the two.
const TILE: [u32; 2] = [0x2E236C, 0x17153B];
const BLADES: [u32; 6] = [0xEDE0F4, 0xDCC6E8, 0xC8ACD6, 0xB597C6, 0xA487C0, 0xD4BDE2];
const VIOLET: u32 = 0x433D8B;

/// How far the icon's blades reach in a window of the usual size; larger on a larger one.
const MARK: f32 = 84.;

// When each part begins, in milliseconds.
const NAME: f32 = 520.;
const CLOSE: f32 = 1300.;
const OPEN: f32 = 1760.;
const END: f32 = 2600.;
/// The player takes about this long from its start to the first sound.
const SOUND_LEAD: f32 = 80.;
/// The most one frame moves it on: a slow first frame does not eat the beginning.
const STEP: Duration = Duration::from_millis(34);

/// The longest it waits for the window to be on the whole screen before it starts, or off
/// it behind the shut blades, in milliseconds.
const WAIT: f32 = 600.;

/// Where an opening is: how far in, and when its last frame was drawn.
pub(crate) struct Opening {
    at: f32,
    drawn: Option<Instant>,
    /// At the tour's end: over the tour until the blades shut, then over the app.
    leaving: bool,
    waited: f32,
}

impl Opening {
    /// None where the motion is reduced: the tour is there at once.
    pub(crate) fn start(cx: &App) -> Option<Self> {
        (!cx.reduce_motion()).then_some(Self { at: 0., drawn: None, leaving: false, waited: 0. })
    }

    /// The end of the tour: from the blades shutting on.
    pub(crate) fn leave(cx: &App) -> Option<Self> {
        Self::start(cx).map(|o| Self { at: CLOSE, leaving: true, ..o })
    }

    /// Whether the tour is still to close, once the blades are shut.
    fn over_tour(&self) -> bool {
        self.leaving && self.at < OPEN
    }
}

/// The tour's place in the middle of a whole screen with room around it.
pub(crate) fn card(window: &Window) -> Option<Bounds<Pixels>> {
    let (screen, card) = (window.viewport_size(), unisic_kit::chrome::WINDOW);
    let room = screen.width >= card.width + px(48.) && screen.height >= card.height + px(48.);
    (room && unisic_kit::chrome::full_screen(window)).then(|| Bounds::centered_at(point(screen.width / 2., screen.height / 2.), card))
}

/// The circumradius of the hexagon that leaves the middle of the window in sight, as far as
/// `reach` from it, once the blades are open.
fn clear(reach: f32) -> f32 {
    // Its sides are nearer than its corners.
    reach / (PI / 6.).cos() + 4.
}

fn half_diagonal(size: Size<Pixels>) -> f32 {
    f32::from(size.width).hypot(f32::from(size.height)) / 2.
}

/// What is behind the tour on the whole screen: the blades, open around its card.
pub(crate) fn around(card: Bounds<Pixels>, window: &Window) -> Div {
    let iris = Iris::at(END, half_diagonal(window.viewport_size()), MARK, Some(half_diagonal(card.size)));
    div().size_full().relative().bg(backdrop()).child(iris.layer(END))
}

fn backdrop() -> gpui::Background {
    linear_gradient(180., linear_color_stop(rgb(TILE[0]), 0.), linear_color_stop(rgb(TILE[1]), 1.))
}

/// A part's progress, 0 to 1, `length` milliseconds from `from`.
fn part(at: f32, from: f32, length: f32) -> f32 {
    ((at - from) / length).clamp(0., 1.)
}

fn in_out(t: f32) -> f32 {
    if t < 0.5 { 4. * t * t * t } else { 1. - (2. - 2. * t).powi(3) / 2. }
}

/// The blades at one moment: the circumradius of the hexagon between them, the radius they
/// reach out to, how far they are turned, how far their color is from the icon's, and how
/// far they have sunk into the ground behind them.
struct Iris {
    hole: f32,
    reach: f32,
    turn: f32,
    deep: f32,
    dim: f32,
}

impl Iris {
    /// `cover`: from the middle of the window to its corner.
    /// `mark`: how far the blades reach as the icon. `card`: the same as `cover` for the
    /// tour's card, which the blades stay around; without one they leave the window.
    fn at(at: f32, cover: f32, mark: f32, card: Option<f32>) -> Self {
        let (enter, grow, shut, open) = (OUT_CUBIC(part(at, 0., 900.)), in_out(part(at, CLOSE, 440.)), in_out(part(at, CLOSE, 400.)), in_out(part(at, OPEN, END - OPEN)));
        // The icon's proportions: its hexagon is 128 where the blades reach 340.
        let hole = if at < OPEN { mark * 128. / 340. * enter * (1. - shut) } else { clear(card.unwrap_or(cover)) * open };
        Self {
            hole,
            reach: (mark * (0.8 + 0.2 * enter) + cover * 1.1 * grow).max(hole * 1.2),
            turn: -FRAC_PI_3 * (1. - enter) + FRAC_PI_3 * shut + FRAC_PI_3 * open,
            deep: 0.72 * grow,
            dim: if card.is_some() { open } else { 0. },
        }
    }

    /// The tour's end: in from where they were around it, and out of the window.
    fn leaving(at: f32, cover: f32, card: Option<f32>) -> Self {
        if at >= OPEN {
            let open = Self::at(at, cover, MARK, None);
            return Self { turn: open.turn + 2. * FRAC_PI_3, ..open };
        }
        let (rest, shut) = (Self::at(END, cover, MARK, card), in_out(part(at, CLOSE, 400.)));
        let hole = rest.hole * (1. - shut);
        Self { hole, reach: (cover * 1.1).max(hole * 1.2), turn: rest.turn + FRAC_PI_3 * shut, dim: rest.dim * (1. - shut), ..rest }
    }

    fn layer(self, at: f32) -> impl IntoElement {
        canvas(|_, _, _| {}, move |bounds, _, window, _| self.paint(at, bounds, window)).absolute().inset_0()
    }

    /// The outline of blade `i` around the middle, `over` pixels under the next one so that
    /// nothing shows through where they meet.
    fn blade(&self, i: usize, over: f32) -> Vec<(f32, f32)> {
        let corner = |i: usize| self.turn + (i as f32 - 0.5) * FRAC_PI_3;
        // Out from a corner of the hexagon along the side that ends in it, to the reach.
        let out = |i: usize| {
            let (a, way) = (corner(i), corner(i) + FRAC_PI_3);
            let along = self.hole * (way - a).cos();
            let length = (along * along + self.reach * self.reach - self.hole * self.hole).max(0.).sqrt() - along;
            let start = (self.hole * a.cos(), self.hole * a.sin());
            (start, (start.0 + length * way.cos(), start.1 + length * way.sin()))
        };
        let ((a, b), (c, d)) = (out(i), out(i + 1));
        let from = b.1.atan2(b.0);
        let sweep = (d.1.atan2(d.0) - from).rem_euclid(2. * PI);
        let way = corner(i + 1) + FRAC_PI_3 + PI / 2.;
        let under = |p: (f32, f32)| (p.0 + over * way.cos(), p.1 + over * way.sin());
        let arc = (0..=24).map(|n| from + sweep * n as f32 / 24.).map(|t| (self.reach * t.cos(), self.reach * t.sin()));
        std::iter::once(a).chain(arc).chain([under(d), under(c), c]).collect()
    }

    fn paint(&self, at: f32, bounds: Bounds<Pixels>, window: &mut Window) {
        let middle = bounds.center();
        for (i, color) in BLADES.into_iter().enumerate() {
            // One after another, each 60 ms behind the last.
            let shown = OUT_CUBIC(part(at, 60. * i as f32, 420.));
            if shown == 0. {
                continue;
            }
            let color: Rgba = mix(mix(rgb(color), rgb(VIOLET), self.deep), rgb(TILE[0]), 0.6 * self.dim);
            let shade = mix(color, rgb(TILE[1]), 0.08 + 0.3 * self.deep);
            // Overlapping only once whole: see-through blades would show the overlap.
            let points = self.blade(i, if shown < 1. { 0. } else { 1. });
            let mut path = PathBuilder::fill();
            for (n, (x, y)) in points.into_iter().enumerate() {
                let p = point(middle.x + px(x), middle.y + px(y));
                if n == 0 { path.move_to(p) } else { path.line_to(p) }
            }
            path.close();
            if let Ok(path) = path.build() {
                let fade = |c: Rgba| Rgba { a: c.a * shown, ..c };
                window.paint_path(path, linear_gradient(180., linear_color_stop(fade(color), 0.), linear_color_stop(fade(shade), 1.)));
            }
        }
    }
}

/// The opening's next frame, to lay over the tour; None once it has played.
pub(crate) fn frame(window: &mut Window, cx: &mut App) -> Option<impl IntoElement + use<>> {
    let now = Instant::now();
    let (touring, full) = (crate::dialogs::first_tour(cx), unisic_kit::chrome::full_screen(window));
    let opening = cx.global_mut::<Shell>().opening.as_mut()?;
    let before = opening.at;
    let step = opening.drawn.replace(now).map_or(0., |last| (now - last).min(STEP).as_secs_f32() * 1000.);
    let over_tour = opening.over_tour();
    let resizing = if opening.leaving { before == OPEN && full } else { before == 0. && touring && !full };
    if resizing && opening.waited < WAIT {
        opening.waited += step;
    } else {
        opening.at += step;
    }
    if over_tour && opening.at >= OPEN {
        opening.at = OPEN;
    }
    let (at, leaving) = (opening.at, opening.leaving);
    if over_tour && at == OPEN {
        crate::dialogs::finish(cx);
    }
    if at >= END {
        cx.global_mut::<Shell>().opening = None;
        return None;
    }
    if (before..at).contains(&(CLOSE + 400. - SOUND_LEAD)) {
        crate::sound::shutter(cx);
    }
    window.request_animation_frame();
    let size = window.viewport_size();
    let (width, height) = (f32::from(size.width), f32::from(size.height));
    let mark = (width.min(height) * 0.12).clamp(MARK, 2. * MARK);
    let (cover, card) = (half_diagonal(size), card(window).map(|c| half_diagonal(c.size)));
    let iris = if leaving { Iris::leaving(at, cover, card) } else { Iris::at(at, cover, mark, card) };
    let (name, leave) = (OUT_CUBIC(part(at, NAME, 460.)), part(at, CLOSE, 160.));
    Some(
        div()
            .id("opening")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(|_, _, cx| {
                skip(cx);
            })
            // The blades cover the window by then; past them is the tour.
            .when(at < OPEN && !leaving, |d| d.bg(backdrop()))
            .child(iris.layer(at))
            .when(leave < 1. && !leaving, |d| d.child(wordmark(name, 1. - leave, mark / MARK))),
    )
}

fn wordmark(come: f32, stay: f32, scale: f32) -> Div {
    // The same distance over and under the middle keeps it below the blades at any height.
    div().absolute().inset_0().flex().items_center().justify_center().child(
        div()
            .relative()
            .top(px(scale * (128. + 10. * (1. - come))))
            .text_size(px(30. * scale))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(BLADES[0]))
            .opacity(come * stay)
            .child("Unisic"),
    )
}

/// A click or a key during the opening ends it.
pub(crate) fn skip(cx: &mut App) -> bool {
    let Some(opening) = cx.global_mut::<Shell>().opening.take() else { return false };
    if opening.over_tour() {
        crate::dialogs::finish(cx);
    }
    cx.refresh_windows();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tour must not show around the blades before they part, nor they after the end.
    #[test]
    fn the_blades_cover_the_window_when_they_shut_and_leave_it_at_the_end() {
        let cover = 640.;
        let shut = Iris::at(OPEN - 1., cover, MARK, None);
        assert!(shut.hole < 0.5 && shut.reach >= cover, "{} {}", shut.hole, shut.reach);
        let end = Iris::at(END, cover, MARK, None);
        assert!(end.hole * (PI / 6.).cos() >= cover);
        for at in [0., 700., CLOSE + 200., OPEN, OPEN + 300., END] {
            let iris = Iris::at(at, cover, MARK, Some(400.));
            assert!((0..6).all(|i| iris.blade(i, 1.).iter().all(|p| p.0.is_finite() && p.1.is_finite())), "{at}");
        }
    }

    /// The end of the tour starts with it all in sight, and has it covered as the window
    /// changes its size behind the blades.
    #[test]
    fn the_blades_come_in_over_the_tour_and_cover_it() {
        let cover = 640.;
        assert!(Iris::leaving(CLOSE, cover, None).hole * (PI / 6.).cos() >= cover);
        for at in [OPEN - 1., OPEN] {
            let shut = Iris::leaving(at, cover, Some(400.));
            assert!(shut.hole < 0.5 && shut.reach >= cover, "{at}: {} {}", shut.hole, shut.reach);
        }
        assert!(Iris::leaving(END, cover, Some(400.)).hole * (PI / 6.).cos() >= cover);
    }

    /// At rest the blades are the icon's: assets/unisic.svg's first one.
    #[test]
    fn a_blade_is_the_icons() {
        let icon = Iris { hole: 128., reach: 340., turn: 0., deep: 0., dim: 0. };
        let blade = icon.blade(0, 0.);
        for (n, (x, y)) in [(0, (110.9, -64.)), (1, (333.8, 64.7)), (25, (110.9, 321.4)), (28, (110.9, 64.))] {
            assert!((blade[n].0 - x).abs() < 0.3 && (blade[n].1 - y).abs() < 0.3, "{n}: {:?}", blade[n]);
        }
    }
}
