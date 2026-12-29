//! The timeline: the clips side by side in the order they play, a ruler over them, and what
//! the pointer and the keys do to them. It counts seconds of the saved file; the recording's
//! own seconds are `Edit::locate` and `Edit::place` away. The clip acted on is always the one
//! under the playhead, which a click moves.

use super::*;
use gpui::Corners;
use unisic_record::trim::Clip;

/// The buttons over the timeline and the time marks on it.
pub const TOOLS_H: f32 = 28.;
pub const RULER_H: f32 = 22.;
pub const TRACK_H: f32 = 64.;
pub const SPEEDS: [f64; 10] = [0.25, 0.5, 0.75, 1., 1.25, 1.5, 1.75, 2., 3., 4.];
pub const SPEED_NAMES: &[&str] = &["0.25×", "0.5×", "0.75×", "1×", "1.25×", "1.5×", "1.75×", "2×", "3×", "4×"];
/// Room after the last clip, as a share of the timeline: its end can be drawn out there.
pub(super) const TAIL: f64 = 1.04;
/// How near, in px, an edge or the playhead jumps onto a cut.
const SNAP: f32 = 6.;
/// How far the pointer goes, in px, before a press is a drag.
const SLACK: f32 = 5.;

/// What is under the pointer on the row of clips.
#[derive(Debug, PartialEq)]
enum Hit {
    Body(usize),
    /// The start or, with true, the end of a clip.
    Edge(usize, bool),
    Nothing,
}

/// An edge of a clip being dragged, all of it as it was at the press.
#[derive(Clone)]
pub(super) struct Trimming {
    pub ix: usize,
    pub end: bool,
    press_x: f32,
    pub moving: bool,
    clips: Vec<Clip>,
    view_start: f64,
    /// Where the edge jumps to, in seconds of the recording.
    snaps: Vec<f64>,
}

/// The step between two labels of the ruler that leaves them at least 70 px apart.
fn ruler_step(px_per_second: f64) -> f64 {
    const STEPS: [f64; 14] = [0.1, 0.2, 0.5, 1., 2., 5., 10., 15., 30., 60., 120., 300., 600., 1800.];
    STEPS.into_iter().find(|s| s * px_per_second >= 70.).unwrap_or_else(|| (70. / px_per_second / 3600.).ceil() * 3600.)
}

fn ruler_label(t: f64, step: f64) -> String {
    let tenths = (t * 10.).round() as u64;
    let (m, s) = (tenths / 600, tenths % 600);
    if step < 1. { format!("{m}:{:02}.{}", s / 10, s % 10) } else { format!("{m}:{:02}", s / 10) }
}

impl Trim {
    /// The clip under the playhead.
    pub(super) fn current(&self) -> usize {
        self.edit.locate(self.playhead).0
    }

    /// One edit made at once: a step of its own for undo, however soon the next one follows.
    pub(super) fn step(&mut self, act: impl FnOnce(&mut Self)) {
        self.record_history();
        act(self);
        self.snap_to_keyframes();
        self.record_history();
    }

    /// A cut after an earlier one closes off the piece between them: the playhead stays on that
    /// piece's last frame, so Delete, the speed and the outline are about it, not the rest.
    /// Playing on would leave it, so that stops.
    pub(super) fn split(&mut self) {
        self.selected = None;
        self.step(|t| {
            if let Some(second @ 2..) = t.edit.split(t.playhead) {
                t.player.pause();
                t.playhead = t.clip_end(second - 1);
            }
        });
    }

    /// The clips after it close the gap, so the playhead lands on the next one.
    pub(super) fn delete_clip(&mut self) {
        let ix = self.current();
        let (at, before) = (self.edit.start_of(ix), self.edit.length());
        let mut gone = false;
        self.step(|t| {
            gone = t.edit.remove(ix);
            if gone {
                t.playhead = at;
            }
        });
        if gone {
            // What really went: a copy keeps the part after the last keyframe.
            let length = before - self.edit.length();
            self.removed = Some((arg(tr("Deleted %1 s"), &[&format_args!("{length:.1}")]).into(), self.edit.clone(), Instant::now()));
        }
    }

    pub(super) fn duplicate(&mut self) {
        let ix = self.current();
        self.step(|t| {
            if t.edit.duplicate(ix) {
                t.playhead = t.edit.start_of(ix + 1);
            }
        });
    }

    /// Swaps the clip under the playhead with the one before or after it; the playhead rides along.
    pub(super) fn shift_clip(&mut self, later: bool) {
        let (ix, source) = self.edit.locate(self.playhead);
        let gap = if later { ix + 2 } else { ix.wrapping_sub(1) };
        if gap <= self.edit.clips.len() {
            self.step(|t| {
                let to = t.edit.reorder(ix, gap);
                t.playhead = t.edit.place(to, source);
            });
        }
    }

    /// Everything before the playhead goes, or everything after it.
    pub(super) fn keep_side(&mut self, after: bool) {
        self.step(|t| {
            if t.edit.keep_side(t.playhead, after) {
                t.playhead = if after { 0. } else { t.end_preview() };
            }
        });
    }

    /// The part of the clip before the playhead goes, or the part after it.
    pub(super) fn trim_side(&mut self, end: bool) {
        let (ix, source) = self.edit.locate(self.playhead);
        let into = self.playhead - self.edit.start_of(ix);
        if into >= MIN_CLIP && self.edit.clips[ix].length() - into >= MIN_CLIP {
            let duration = self.duration();
            self.step(|t| {
                t.edit.trim(ix, end, source, duration);
                t.playhead = if end { t.clip_end(ix) } else { t.edit.start_of(ix) };
            });
        }
    }

    /// The last frame of a clip: half a frame in, so it is never the next clip's first.
    pub(super) fn clip_end(&self, ix: usize) -> f64 {
        let start = self.edit.start_of(ix);
        start + (self.edit.clips[ix].length() - self.frame() / 2.).max(0.)
    }

    /// A stream copy starts on a keyframe: with it on, every clip's start goes to the one before.
    pub(super) fn snap_to_keyframes(&mut self) {
        if let Some(clips) = self.keys().map(|keys| edit::snapped(&self.edit.clips, keys, self.duration())) {
            self.edit.clips = clips;
        }
    }

    /// Whether the next save copies the streams: every start sits on a keyframe.
    pub(super) fn copies(&self) -> bool {
        self.keys().is_some_and(|keys| trim::joined(&self.edit.clips).iter().all(|c| (trim::snap_start(keys, c.from, self.duration()) - c.from).abs() < 0.001))
    }

    pub(super) fn speed(&self) -> usize {
        let speed = self.edit.clips[self.current()].speed;
        SPEEDS.iter().position(|s| *s == speed).unwrap_or(3)
    }

    /// Plays the clip under the playhead, or every clip, at another speed. The playhead stays
    /// on its frame.
    pub(super) fn set_speed(&mut self, speed: usize, all: bool, cx: &mut Context<Self>) {
        let speed = SPEEDS[speed.min(SPEEDS.len() - 1)];
        let (ix, source) = self.edit.locate(self.playhead);
        let clips = if all { 0..self.edit.clips.len() } else { ix..ix + 1 };
        if clips.clone().any(|i| !self.edit.can_play_at(i, speed)) {
            return unisic_kit::feedback::show_toast(cx, tr("A clip this short cannot play that fast"), true);
        }
        self.step(|t| {
            t.edit.clips[clips].iter_mut().for_each(|c| c.speed = speed);
            t.playhead = t.edit.place(ix, source);
        });
    }

    // Geometry.

    fn px_per_second(&self, window: &Window) -> f64 {
        f64::from(Self::track_w(window)) / self.view_len.max(0.001)
    }

    /// The second under `x` of the window, also before the first clip and after the last.
    fn raw_time(&self, x: f32, window: &Window) -> f64 {
        self.view_start + f64::from(x - 20.) / self.px_per_second(window)
    }

    pub(super) fn time_at(&self, x: f32, window: &Window) -> f64 {
        self.raw_time(x, window).clamp(0., self.edit.length())
    }

    /// Where second `t` is, in px from the timeline's left side.
    pub(super) fn x_of(&self, t: f64, window: &Window) -> f32 {
        ((t - self.view_start) * self.px_per_second(window)) as f32
    }

    /// The second of the recording under `x` of the window for the clip `ix`, kept inside it.
    pub(super) fn source_at(&self, ix: usize, x: f32, window: &Window) -> f64 {
        let clip = self.edit.clips[ix];
        (clip.from + (self.raw_time(x, window) - self.edit.start_of(ix)) * clip.speed).clamp(clip.from, clip.to)
    }

    /// Where the clip `ix` plays the part `r` of a track, in px from the timeline's left side.
    pub(super) fn region_x(&self, ix: usize, r: &Region, window: &Window) -> Option<(f32, f32)> {
        let clip = self.edit.clips[ix];
        let (from, to) = (r.from.max(clip.from), r.to.min(clip.to));
        (from < to).then(|| (self.x_of(self.edit.place(ix, from), window), self.x_of(self.edit.place(ix, to), window)))
    }

    /// The left and right side of each clip, in px from the timeline's left side.
    pub(super) fn blocks(&self, window: &Window) -> Vec<(f32, f32)> {
        let mut start = 0.;
        self.edit.clips.iter().map(|c| {
            let from = start;
            start += c.length();
            (self.x_of(from, window), self.x_of(start, window))
        }).collect()
    }

    /// `x` in px from the timeline's left side. An edge is at most a quarter of its clip, so
    /// a narrow one can still be picked up.
    fn hit(&self, x: f32, window: &Window) -> Hit {
        let blocks = self.blocks(window);
        for (ix, &(a, b)) in blocks.iter().enumerate() {
            let reach = ((b - a) / 4.).min(10.);
            if (a..b).contains(&x) {
                return if x < a + reach { Hit::Edge(ix, false) } else if x >= b - reach { Hit::Edge(ix, true) } else { Hit::Body(ix) };
            }
        }
        // The first start and the last end have nothing beside them to be taken for.
        let (first, last) = (blocks[0].0, blocks[blocks.len() - 1].1);
        if (first - 8. ..first).contains(&x) {
            Hit::Edge(0, false)
        } else if (last..last + 8.).contains(&x) {
            Hit::Edge(blocks.len() - 1, true)
        } else {
            Hit::Nothing
        }
    }

    /// The gap a clip let go at `x` of the window falls into: before the first clip whose
    /// middle is right of it.
    fn gap_at(&self, x: f32, window: &Window) -> usize {
        self.blocks(window).iter().filter(|(a, b)| (a + b) / 2. < x - 20.).count()
    }

    /// The timeline second at `x` of the window, or the cut beside it.
    fn scrub_time(&self, x: f32, window: &Window) -> f64 {
        let t = self.time_at(x, window);
        let near = f64::from(SNAP) / self.px_per_second(window);
        (0..self.edit.clips.len()).map(|ix| self.edit.start_of(ix)).find(|cut| (cut - t).abs() < near).unwrap_or(t)
    }

    /// The most of the timeline that is ever shown.
    pub(super) fn whole(&self) -> f64 {
        self.edit.length() * TAIL
    }

    pub(super) fn set_view(&mut self, start: f64, len: f64) {
        // A cut makes the timeline shorter without changing its scale; that stays allowed.
        let most = self.whole().max(self.view_len);
        self.view_len = len.min(most).max(self.whole().min(1.));
        self.view_start = start.min(self.whole() - self.view_len).max(0.);
    }

    pub(super) fn fit(&mut self) {
        self.view_len = self.whole();
        self.view_start = 0.;
    }

    pub(super) fn zoom_around(&mut self, t: f64, factor: f64) {
        self.set_view(t - (t - self.view_start) / factor, self.view_len / factor);
    }

    // Pointer.

    fn scrub_press(&mut self, x: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let resume = self.player.playing();
        self.player.pause();
        self.drag = Some(Drag::Scrub { resume });
        self.scrub_to(self.scrub_time(x, window));
        cx.notify();
    }

    fn track_press(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let press_x = f32::from(e.position.x);
        self.selected = None;
        match self.hit(press_x - 20., window) {
            Hit::Edge(ix, end) => {
                self.focus.focus(window, cx);
                self.player.pause();
                let clip = self.edit.clips[ix];
                let mut snaps = vec![clip.from + (self.playhead - self.edit.start_of(ix)) * clip.speed];
                snaps.extend(self.edit.clips.iter().enumerate().filter(|(i, _)| *i != ix).flat_map(|(_, c)| [c.from, c.to]));
                let (clips, view_start) = (self.edit.clips.clone(), self.view_start);
                self.drag = Some(Drag::Trim(Trimming { ix, end, press_x, moving: false, clips, view_start, snaps }));
            }
            // A single clip has nowhere to go: dragging it scrubs.
            Hit::Body(ix) if self.edit.clips.len() > 1 => {
                self.focus.focus(window, cx);
                self.drag = Some(Drag::Clip { ix, press_x, moving: false });
            }
            _ => self.scrub_press(press_x, window, cx),
        }
        cx.notify();
    }

    pub(super) fn track_moved(&mut self, x: f32, window: &mut Window) {
        match self.drag.clone() {
            Some(Drag::Scrub { .. }) => self.scrub_to(self.scrub_time(x, window)),
            Some(Drag::Clip { ix, press_x, moving }) if moving || (x - press_x).abs() >= SLACK => {
                self.player.pause();
                self.drag = Some(Drag::Clip { ix, press_x, moving: true });
            }
            Some(Drag::Trim(mut drag)) if drag.moving || (x - drag.press_x).abs() >= SLACK => {
                drag.moving = true;
                let before = drag.clips[drag.ix];
                let scale = before.speed / self.px_per_second(window);
                let edge = if drag.end { before.to } else { before.from };
                let to = edge + f64::from(x - drag.press_x) * scale;
                let near = f64::from(SNAP) * scale;
                let to = drag.snaps.iter().copied().filter(|s| (s - to).abs() < near).min_by(|a, b| (a - to).abs().total_cmp(&(b - to).abs())).unwrap_or(to);
                self.edit.clips.clone_from(&drag.clips);
                self.edit.trim(drag.ix, drag.end, to, self.duration());
                self.snap_to_keyframes();
                if !drag.end {
                    // The clips after it stay where they are on screen, so the edge follows the pointer.
                    self.view_start = drag.view_start - (before.length() - self.edit.clips[drag.ix].length());
                }
                let at = if drag.end { self.clip_end(drag.ix) } else { self.edit.start_of(drag.ix) };
                self.drag = Some(Drag::Trim(drag));
                self.scrub_to(at);
            }
            _ => {}
        }
    }

    pub(super) fn track_released(&mut self, drag: Drag, x: f32, window: &mut Window) {
        match drag {
            Drag::Scrub { resume: true } => self.play_pause(),
            Drag::Clip { ix, moving: true, .. } => {
                let gap = self.gap_at(x, window);
                self.step(|t| {
                    let to = t.edit.reorder(ix, gap);
                    t.playhead = t.edit.start_of(to);
                });
                self.seek_to(self.playhead);
            }
            Drag::Clip { .. } => self.seek_to(self.time_at(x, window)),
            Drag::Trim(Trimming { moving: true, .. }) => {
                self.record_history();
                self.set_view(self.view_start, self.view_len);
            }
            Drag::Trim(_) => self.seek_to(self.time_at(x, window)),
            _ => {}
        }
    }

    pub(super) fn cancel_drag(&mut self) {
        if let Some(Drag::Trim(drag)) = self.drag.take() {
            self.edit.clips = drag.clips;
            self.set_view(drag.view_start, self.view_len);
        }
    }

    /// A drag past the timeline's side takes the timeline along. Called on every tick.
    pub(super) fn scroll_drag(&mut self, window: &mut Window) -> bool {
        if !matches!(self.drag, Some(Drag::Scrub { .. } | Drag::Clip { moving: true, .. })) {
            return false;
        }
        let x = f32::from(window.mouse_position().x);
        let past = (x - 20. - Self::track_w(window)).max(0.) + (x - 20.).min(0.);
        let before = self.view_start;
        if past != 0. {
            // Up to one and a half screens a second.
            self.set_view(before + f64::from((past / 40.).clamp(-1., 1.)) * self.view_len * 0.025, self.view_len);
        }
        let scrolled = before != self.view_start;
        if scrolled {
            self.track_moved(x, window);
        }
        scrolled
    }

    pub(super) fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The scale and the view belong to the drag until it ends.
        if self.drag.is_some() {
            return;
        }
        // A notch of the wheel is 3 lines on every platform, or a page: 120 px here.
        let delta = e.delta.pixel_delta(px(40.), gpui::size(px(120.), px(120.)));
        let (dx, dy) = (f32::from(delta.x) / 120., f32::from(delta.y) / 120.);
        // Shift+wheel pans, as a sideways wheel does; a plain wheel zooms around the pointer.
        let pan = if dx != 0. { dx } else if e.modifiers.shift { dy } else { 0. };
        if pan != 0. {
            self.set_view(self.view_start - f64::from(pan) * self.view_len * 0.1, self.view_len);
        } else if dy != 0. {
            self.zoom_around(self.time_at(f32::from(e.position.x), window), 1.25f64.powf(f64::from(dy)));
        }
        cx.notify();
    }

    // Views.

    /// The row over the timeline: the clip under the playhead, and what can be done with it.
    pub(super) fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (ix, count) = (self.current(), self.edit.clips.len());
        let button = |id: &'static str, label: &'static str, icon: &'static str, tip: &'static str, variant: Variant, enabled: bool, act: fn(&mut Self)| {
            let button = kit::button(id, label, icon, variant, true).h(px(TOOLS_H)).rounded(px(7.));
            if !enabled {
                return kit::disabled(button, 0.4).into_any_element();
            }
            button
                .tooltip(super::tip(tip))
                .on_click(cx.listener(move |this, _, _, cx| {
                    act(this);
                    cx.notify();
                }))
                .into_any_element()
        };
        let which = arg(tr("Clip %1 of %2"), &[&(ix + 1), &count]);
        let text = kit::txt(12.).text_color(TEXT_SECONDARY).child(format!("{which}  ·  {:.1} s", self.edit.clips[ix].length()));
        div()
            .h(px(TOOLS_H))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(text.flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis())
            .child(button("split", tr("Split"), "line-cut", tr("Split at the playhead (S)"), Variant::Tonal, self.edit.can_split(self.playhead), Self::split))
            .child(button("duplicate", tr("Duplicate"), "line-copy", tr("Duplicate this clip (D)"), Variant::Outline, !self.edit.full(), Self::duplicate))
            .child(button("delete-clip", tr("Delete"), "line-trash", tr("Delete this clip (Del)"), Variant::Outline, count > 1, Self::delete_clip))
    }

    /// The session's marks still in the edit, each where the timeline shows it first.
    pub(super) fn marks_shown(&self) -> Vec<(f64, Mark)> {
        let place = |m: &Mark| {
            let ix = self.edit.clips.iter().position(|c| (c.from..=c.to).contains(&m.at))?;
            Some((self.edit.place(ix, m.at), *m))
        };
        let mut shown: Vec<_> = self.marks.iter().filter_map(place).collect();
        shown.sort_by(|a, b| a.0.total_cmp(&b.0));
        shown
    }

    /// Moves the playhead to the next mark, or with `back` to the one before it.
    pub(super) fn next_mark(&mut self, back: bool) {
        let marks = self.marks_shown();
        let mut times = marks.iter().map(|m| m.0);
        let to = if back { times.rfind(|t| *t < self.playhead - 0.05) } else { times.find(|t| *t > self.playhead + 0.05) };
        if let Some(to) = to {
            self.seek_to(to);
        }
    }

    /// Time marks: a press on them moves the playhead, whatever is under it on the timeline.
    fn ruler(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = Self::track_w(window);
        let scale = self.px_per_second(window);
        let step = ruler_step(scale);
        let minor = step / 5.;
        let first = (self.view_start.max(0.) / minor).ceil() as u64;
        let marks = (first..)
            .map(|n| (n, self.x_of(n as f64 * minor, window)))
            .take_while(|(_, x)| *x <= width)
            .map(|(n, x)| {
                let major = n % 5 == 0;
                let line = div().absolute().left(px(x)).bottom_0().w(px(1.)).h(px(if major { 8. } else { 4. })).bg(TEXT_SECONDARY).opacity(if major { 0.7 } else { 0.35 });
                let text = major.then(|| ruler_label(n as f64 * minor, step)).filter(|text| x + 4. + text.len() as f32 * 6. <= width);
                let label = text.map(|text| div().absolute().left(px(x + 4.)).top_0().child(kit::txt(10.).font_family(FONT_MONO).text_color(TEXT_SECONDARY).child(text)));
                div().absolute().inset_0().child(line).children(label)
            })
            .collect::<Vec<_>>();
        let flags = self.marks_shown().into_iter().enumerate().filter_map(|(n, (at, mark))| {
            let x = self.x_of(at, window);
            let color = match mark.kind {
                MarkKind::Mark => rgb(ACCENT),
                MarkKind::Kill | MarkKind::Goal => rgb(SUCCESS),
                MarkKind::Death => rgb(DANGER),
                MarkKind::Round => rgb(TEXT_PRIMARY),
            };
            let flag = div()
                .id(("mark", n))
                .absolute()
                .left(px(x - 5.))
                .bottom_0()
                .w(px(10.))
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .cursor_pointer()
                .child(div().size(px(8.)).flex_shrink_0().rounded(px(2.)).bg(color))
                .child(div().w(px(2.)).flex_1().bg(color))
                .tooltip(super::tip(format!("{} {}", tr(mark.kind.title()), fmt(at))))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.seek_to(at);
                    cx.notify();
                }));
            (-5. ..=width + 5.).contains(&x).then_some(flag)
        }).collect::<Vec<_>>();
        div()
            .id("ruler")
            .relative()
            .w_full()
            .h(px(RULER_H))
            .overflow_hidden()
            .cursor(CursorStyle::ResizeLeftRight)
            .children(marks)
            .children(flags)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| this.scrub_press(f32::from(e.position.x), window, cx)))
    }

    /// The thumbnails of a clip `w` px wide whose left side is at `left`: each cell shows the
    /// tile nearest its own second of the recording. Only cells in view are painted, and the
    /// clip's first and last carry its round corners, which `overflow_hidden` does not cut.
    fn cells(&self, clip: Clip, left: f32, w: f32, window: &Window) -> Option<impl IntoElement> {
        let Loaded::Ready((strip, tiles)) = &self.strip else { return None };
        let (strip, tiles) = (strip.clone(), *tiles);
        let cell_w = (TRACK_H * self.probe.width.max(1) as f32 / self.probe.height.max(1) as f32).round().max(16.);
        let (width, per_px) = (Self::track_w(window), clip.speed / self.px_per_second(window));
        let from = (-left / cell_w).floor().max(0.) as usize;
        let to = (w.min(width - left).max(0.) / cell_w).ceil() as usize;
        let (duration, count) = (self.duration().max(0.001), (w / cell_w).ceil() as usize);
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            let at = |x: f32, w: f32| Bounds::new(bounds.origin + point(px(x), px(0.)), size(px(w), px(TRACK_H)));
            // The last cell is never narrower than the corner it carries.
            let edge = |i: usize| if i >= count { w } else { (i as f32 * cell_w).min(w - RADIUS_S).max(0.) };
            for i in from..to {
                let x = i as f32 * cell_w;
                let t = clip.from + f64::from(x + cell_w / 2.) * per_px;
                let tile = ((t / duration * f64::from(tiles)) as u32).min(tiles - 1);
                let (l, r) = (px(if i == 0 { RADIUS_S } else { 0. }), px(if i + 1 == count { RADIUS_S } else { 0. }));
                let corners = Corners { top_left: l, bottom_left: l, top_right: r, bottom_right: r };
                let _ = window.paint_image(at(edge(i), edge(i + 1) - edge(i)), at(x - tile as f32 * cell_w, tiles as f32 * cell_w), corners, strip.clone(), 0, false);
            }
        };
        Some(canvas(|_, _, _| {}, paint).absolute().inset_0())
    }

    pub(super) fn timeline(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = Self::track_w(window);
        let blocks = self.blocks(window);
        let (count, current) = (blocks.len(), self.current());
        let carried = if let Some(Drag::Clip { ix, press_x, moving: true }) = self.drag { Some((ix, press_x)) } else { None };
        let pointer = f32::from(window.mouse_position().x);
        // A screen reader's step: a second, as the original's handles.
        let me = cx.weak_entity();
        let says = move |f: Box<dyn Fn(&mut Self)>| {
            let me = me.clone();
            move |_: Option<&gpui::accesskit::ActionData>, _: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |this, cx| {
                    f(this);
                    cx.notify();
                });
            }
        };
        let speed_name = |clip: &Clip| SPEEDS.iter().position(|s| *s == clip.speed).map_or("", |i| SPEED_NAMES[i]);
        let block = |ix: usize, (a, b): (f32, f32)| {
            let clip = self.edit.clips[ix];
            // A hairline between two clips, taken from the later one.
            let (left, w) = (if ix > 0 { a + 2. } else { a }, (b - a - if ix > 0 { 2. } else { 0. }).max(1.));
            // The speed and the length, or as much of it as fits between the grips.
            let (speed, length) = (if clip.speed == 1. { "" } else { speed_name(&clip) }, format!("{:.1} s", clip.length()));
            let texts = [format!("{speed}  {length}").trim().to_string(), if speed.is_empty() { length } else { speed.into() }];
            let badge = texts.into_iter().map(|text| (text.chars().count() as f32 * 6. + 12., text)).find(|(text_w, _)| text_w + 24. <= w).map(|(text_w, text)| {
                // Stays in view while its clip is scrolled out to the left.
                let at = (12. - left).max(12.).min(w - text_w - 12.);
                div().absolute().left(px(at)).top(px(5.)).px(px(5.)).rounded(px(4.)).bg(alpha(MEDIA_BASE, 0.72)).child(kit::txt(10.).font_family(FONT_MONO).text_color(rgb(MEDIA_TEXT)).whitespace_nowrap().child(text))
            });
            div().absolute().left(px(left)).top_0().w(px(w)).h_full().rounded(px(RADIUS_S)).overflow_hidden().bg(control_fill(rgb(SECONDARY))).children(self.cells(clip, left, w, window)).children(badge)
        };
        let clips = blocks.iter().enumerate().filter(|(_, (a, b))| *b >= 0. && *a <= width).map(|(ix, &(a, b))| {
            let clip = self.edit.clips[ix];
            let held = matches!(&self.drag, Some(Drag::Trim(drag)) if drag.ix == ix);
            let grip = |end: bool| {
                let reach = ((b - a) / 4.).min(10.);
                let bar = (ix == current && reach >= 5.).then(|| {
                    let bar = if end { div().rounded_r(px(RADIUS_S)) } else { div().rounded_l(px(RADIUS_S)) };
                    bar.size_full().bg(if held { lighter(ACCENT, 1.2) } else { rgb(ACCENT) }).flex().items_center().justify_center().child(div().w(px(2.)).h(px(16.)).rounded(px(1.)).bg(alpha(TEXT_ON_ACCENT, 0.7)))
                });
                let (name, by) = if end { (tr("Trim end"), clip.to) } else { (tr("Trim start"), clip.from) };
                let duration = self.duration();
                let step = |d: f64| says(Box::new(move |t: &mut Self| t.step(|t| {
                    t.edit.trim(ix, end, by + d, duration);
                    t.playhead = if end { t.clip_end(ix) } else { t.edit.start_of(ix) };
                })));
                div()
                    .id((if end { "out" } else { "in" }, ix))
                    .when(ix == current, |d| {
                        d.role(gpui::Role::Slider).aria_label(name).aria_numeric_value(by).on_a11y_action(gpui::AccessibleAction::Increment, step(1.)).on_a11y_action(gpui::AccessibleAction::Decrement, step(-1.))
                    })
                    .absolute()
                    .top_0()
                    .h_full()
                    .w(px(reach))
                    .when(end, |d| d.right_0())
                    .when(!end, |d| d.left_0())
                    .cursor(CursorStyle::ResizeLeftRight)
                    .children(bar)
            };
            let label = arg(tr("Clip %1 of %2"), &[&(ix + 1), &count]);
            block(ix, (a, b))
                .id(("clip", ix))
                .role(gpui::Role::Button)
                .aria_label(format!("{label}, {:.1} s, {}", clip.length(), speed_name(&clip)))
                .on_a11y_action(gpui::AccessibleAction::Click, says(Box::new(move |t| t.seek_to(t.edit.start_of(ix)))))
                .when(count > 1, |d| d.cursor(CursorStyle::OpenHand))
                .when(carried.is_some_and(|(c, _)| c == ix), |d| d.opacity(0.35))
                .child(div().absolute().inset_0().rounded(px(RADIUS_S)).border_2().border_color(if ix == current { rgb(ACCENT) } else { alpha(ACCENT, 0.) }))
                .child(grip(false))
                .child(grip(true))
        });
        // Keyframe ticks, thinned to one per 3 px.
        let mut last = -3.;
        let ticks: Vec<_> = self
            .keys()
            .unwrap_or(&[])
            .iter()
            .flat_map(|k| self.edit.clips.iter().enumerate().filter(|(_, c)| (c.from..c.to).contains(k)).map(|(ix, _)| self.x_of(self.edit.place(ix, *k), window)))
            .filter(|kx| {
                let keep = (0. ..=width).contains(kx) && *kx - last >= 3.;
                if keep {
                    last = *kx;
                }
                keep
            })
            .map(|kx| div().absolute().left(px(kx)).bottom_0().w(px(1.)).h(px(7.)).bg(TEXT_SECONDARY).opacity(0.8))
            .collect();
        let state = match &self.strip {
            Loaded::Ready(_) => None,
            Loaded::Failed => Some(tr("No thumbnails for this file")),
            _ => Some(tr("Loading thumbnails…")),
        };
        // The clip in the hand, and where it goes when let go.
        let drop = carried.map(|(ix, press_x)| {
            let gap = self.gap_at(pointer, window);
            let at = if gap < count { blocks[gap].0 } else { blocks[count - 1].1 };
            let (a, b) = blocks[ix];
            let ghost = block(ix, (a + pointer - press_x, b + pointer - press_x)).opacity(0.85).border_2().border_color(rgb(TEXT_PRIMARY));
            div().absolute().inset_0().child(ghost).child(div().absolute().left(px(at - 1.)).top(px(-4.)).w(px(4.)).h(px(TRACK_H + 8.)).rounded(px(2.)).bg(rgb(TEXT_PRIMARY)))
        });
        div()
            .id("track")
            // The keys scrub at window level; this reports the value and names those keys.
            .role(gpui::Role::Slider)
            .aria_label(tr("Playhead"))
            .aria_description(arg(tr("%1 of %2 seconds. Arrow keys scrub, Home and End jump."), &[&format_args!("{:.1}", self.playhead), &format_args!("{:.1}", self.edit.length())]))
            .aria_numeric_value(self.playhead)
            .on_a11y_action(gpui::AccessibleAction::Increment, says(Box::new(|this| this.seek_to(this.playhead + 1.))))
            .on_a11y_action(gpui::AccessibleAction::Decrement, says(Box::new(|this| this.seek_to(this.playhead - 1.))))
            .relative()
            .w_full()
            .h(px(TRACK_H))
            .when(carried.is_some(), |d| d.cursor(CursorStyle::ClosedHand))
            .child(div().absolute().inset_0().rounded(px(RADIUS_S)).bg(alpha(SURFACE_HI, 0.5)))
            .child(div().absolute().inset_0().overflow_hidden().children(clips).children(ticks))
            .children(state.map(|text| div().absolute().inset_0().flex().items_center().justify_center().child(kit::txt(FONT_S).text_color(TEXT_TERTIARY).child(text))))
            .children(drop)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| this.track_press(e, window, cx)))
    }

    /// The ruler, the clips and the lanes, with the playhead and the pointer's time over all three.
    pub(super) fn board(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = Self::track_w(window);
        let height = RULER_H + TRACK_H + self.lanes_h();
        let line = |x: f32, color: gpui::Rgba, w: f32| div().absolute().left(px(x - w / 2.)).top(px(RULER_H - 6.)).w(px(w)).h(px(height - RULER_H + 6.)).bg(color);
        let head_x = self.x_of(self.playhead, window);
        let head = (-1. ..=width + 1.).contains(&head_x).then(|| {
            let knob = div().absolute().left(px(head_x - 5.)).top(px(RULER_H - 12.)).w(px(10.)).h(px(12.)).rounded(px(3.)).bg(rgb(TEXT_PRIMARY));
            // The dark edge keeps it in sight over a light picture.
            div().absolute().inset_0().child(line(head_x, alpha(MEDIA_BASE, 0.35), 4.)).child(line(head_x, rgb(TEXT_PRIMARY), 2.)).child(knob)
        });
        let hover = self.hover.filter(|x| self.drag.is_none() && *x >= 0. && self.x_of(self.edit.length(), window) >= *x).map(|x| {
            let time = kit::txt(10.).font_family(FONT_MONO).child(fmt(self.time_at(x + 20., window)));
            let label = div().absolute().left(px((x + 6.).min(width - 56.))).top_0().px(px(4.)).rounded(px(3.)).border_1().border_color(alpha(TEXT_PRIMARY, 0.25)).bg(rgb(SURFACE)).child(time);
            div().absolute().inset_0().child(line(x, alpha(TEXT_PRIMARY, 0.35), 1.)).child(label)
        });
        div()
            .id("board")
            .relative()
            .w_full()
            .child(self.ruler(window, cx))
            .child(self.timeline(window, cx))
            .children(self.lanes_view(window, cx))
            // Neither takes the pointer: a press goes to what is under them.
            .children(hover)
            .children(head)
            .children(self.part_bar(window, cx))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                this.hover = Some(f32::from(e.position.x) - 20.);
                cx.notify();
            }))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.hover = None;
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| this.wheel(e, window, cx)))
    }

    /// The speed of the clip under the playhead, and where it sits in the recording.
    pub(super) fn clip_rows(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let clip = self.edit.clips[self.current()];
        let mono = |text: String| kit::txt(12.).font_family(FONT_MONO).child(text);
        let speed = combo_box("speed", SPEED_NAMES, self.speed()).aria_label(tr("Speed")).w(px(100.)).on_select(cx.listener(|this, &ix: &usize, _, cx| {
            this.set_speed(ix, false, cx);
            cx.notify();
        }));
        let mut rows = vec![
            kit::inspector_row(tr("Speed"), "", speed).into_any_element(),
            kit::inspector_row(tr("Length"), "", mono(fmt(clip.length()))).into_any_element(),
            kit::inspector_row(tr("From the recording"), "", mono(format!("{} - {}", fmt(clip.from), fmt(clip.to)))).into_any_element(),
        ];
        if self.edit.clips.iter().any(|c| c.speed != clip.speed) {
            let all = kit::button("speed-all", tr("This speed for every clip"), "", Variant::Outline, true).h(px(30.)).rounded(px(7.)).on_click(cx.listener(|this, _, _, cx| {
                this.set_speed(this.speed(), true, cx);
                cx.notify();
            }));
            rows.insert(1, all.into_any_element());
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruler_labels_keep_apart_and_read_as_time() {
        for scale in [0.001, 0.02, 0.5, 7., 80., 600.] {
            assert!(ruler_step(scale) * scale >= 70. || scale > 700., "{scale}");
        }
        assert_eq!((ruler_step(7.), ruler_step(80.), ruler_step(400.)), (10., 1., 0.2));
        assert_eq!((ruler_label(75., 5.), ruler_label(75.2, 0.2)), ("1:15".into(), "1:15.2".into()));
    }

    #[gpui::test]
    fn clips_are_cut_moved_and_trimmed_with_the_pointer(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 10., frame_duration: 0., width: 1920, height: 1080 };
        let none = std::env::temp_dir().join(format!("unisic-trim-clips-{}.mp4", std::process::id()));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, None, window, cx));
        cx.run_until_parked_with_frame();
        // Drags along the clips, both ends in px from the timeline's left side.
        let drag = |cx: &mut gpui::VisualTestContext, from: f32, to: f32| {
            cx.run_until_parked_with_frame();
            let y = cx.update(|window, cx| f32::from(window.viewport_size().height) - DOCK_BOTTOM - view.read(cx).lanes_h() - TRACK_H / 2.);
            let at = |x: f32| point(px(20. + x), px(y));
            cx.simulate_mouse_down(at(from), MouseButton::Left, Default::default());
            cx.simulate_mouse_move(at((from + to) / 2.), MouseButton::Left, Default::default());
            cx.simulate_mouse_move(at(to), MouseButton::Left, Default::default());
            cx.simulate_mouse_up(at(to), MouseButton::Left, Default::default());
            cx.run_until_parked_with_frame();
        };
        let x = |cx: &mut gpui::VisualTestContext, t: f64| cx.update(|window, cx| view.read(cx).x_of(t, window));
        let key = |cx: &mut gpui::VisualTestContext, key: &'static str| {
            let stroke = Keystroke::parse(key).unwrap();
            cx.update(|window, cx| view.update(cx, |t, cx| t.key(&stroke, window, cx)));
        };
        let clips = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |t, _| t.edit.clips.iter().map(|c| [c.from, c.to, c.speed].map(|v| (v * 10.).round() as i32)).collect::<Vec<_>>());

        // A single clip: a press on it moves the playhead, and dragging goes on doing so.
        let (a, b) = (x(cx, 2.), x(cx, 4.));
        drag(cx, a, b);
        assert_eq!(view.read_with(cx, |t, _| ((t.playhead * 10.).round(), t.edited())), (40., false));
        key(cx, "s");
        let to = x(cx, 6.);
        drag(cx, to, to);
        key(cx, "s");
        assert_eq!(clips(cx), [[0, 40, 10], [40, 60, 10], [60, 100, 10]]);
        // The piece between the two cuts is the one Del takes, with no click on it first.
        assert_eq!(view.read_with(cx, |t, _| t.current()), 1);
        key(cx, "delete");
        assert_eq!(clips(cx), [[0, 40, 10], [60, 100, 10]]);
        // It says so until the next edit.
        assert_eq!(view.read_with(cx, |t, _| t.removed.as_ref().map(|r| r.0.to_string())).as_deref(), Some("Deleted 2.0 s"));
        cx.run_until_parked_with_frame();
        let undo = cx.debug_bounds("undo-delete").expect("the toast has a button").center();
        cx.simulate_click(undo, Default::default());
        assert_eq!((clips(cx).len(), view.read_with(cx, |t, _| t.removed.is_none())), (3, true));
        key(cx, "delete");
        key(cx, "ctrl-z");
        cx.update(|window, cx| view.update(cx, |t, cx| t.tick(window, cx)));
        assert!(view.read_with(cx, |t, _| t.removed.is_none()), "the keys took it back");
        // A click takes the clip under it, and Del closes the gap it leaves.
        let mid = x(cx, 5.);
        drag(cx, mid, mid);
        assert_eq!(view.read_with(cx, |t, _| t.current()), 1);
        key(cx, "delete");
        assert_eq!(clips(cx), [[0, 40, 10], [60, 100, 10]]);
        key(cx, "ctrl-z");
        assert_eq!(clips(cx).len(), 3, "one undo for one key");
        key(cx, "ctrl-z");
        assert_eq!(clips(cx).len(), 2, "two quick splits are two steps");
        key(cx, "ctrl-shift-z");

        // The last one goes first.
        let (from, to) = (x(cx, 8.), x(cx, 1.));
        drag(cx, from, to);
        assert_eq!(clips(cx), [[60, 100, 10], [0, 40, 10], [40, 60, 10]]);
        assert_eq!(view.read_with(cx, |t, _| t.current()), 0, "the playhead went along");
        // Twice as fast: the ones after it move up.
        cx.update(|_, cx| view.update(cx, |t, cx| t.set_speed(7, false, cx)));
        assert_eq!((clips(cx)[0], view.read_with(cx, |t, _| t.edit.length())), ([60, 100, 20], 8.));

        // Its end drawn back: the pointer went one second of the timeline, two of the recording.
        let (from, to) = (x(cx, 2.), x(cx, 1.));
        drag(cx, from - 3., to - 3.);
        assert_eq!(clips(cx), [[60, 80, 20], [0, 40, 10], [40, 60, 10]]);
        // The start of the second: what follows it keeps its place on screen until the release.
        let (from, to) = (x(cx, 1.), x(cx, 2.));
        drag(cx, from + 4., to + 4.);
        assert_eq!(clips(cx), [[60, 80, 20], [10, 40, 10], [40, 60, 10]]);
        assert_eq!(view.read_with(cx, |t, _| t.view_start), 0.);
        // The last end drawn out: the recording goes on after the cut.
        let (from, to) = (x(cx, 6.), x(cx, 7.));
        drag(cx, from + 2., to + 2.);
        assert_eq!(clips(cx)[2], [40, 70, 10]);

        // Everything before the playhead, then after it, and within the clip only.
        view.update(cx, |t, _| t.playhead = 2.);
        key(cx, "i");
        assert_eq!(clips(cx), [[20, 40, 10], [40, 70, 10]]);
        view.update(cx, |t, _| t.playhead = 3.);
        key(cx, "w");
        assert_eq!(clips(cx), [[20, 40, 10], [40, 50, 10]]);
        view.update(cx, |t, _| t.playhead = 1.);
        key(cx, "q");
        assert_eq!(clips(cx), [[30, 40, 10], [40, 50, 10]]);
        key(cx, "shift-right");
        assert_eq!(clips(cx), [[40, 50, 10], [30, 40, 10]]);
        key(cx, "d");
        assert_eq!(clips(cx), [[40, 50, 10], [30, 40, 10], [30, 40, 10]]);
        assert_eq!(view.read_with(cx, |t, _| t.current()), 2);
    }

    #[gpui::test]
    fn the_most_clips_there_can_be_draw_at_any_zoom(cx: &mut gpui::TestAppContext) {
        let probe = Probe { duration: 3600., frame_duration: 0., width: 1920, height: 1080 };
        let none = std::env::temp_dir().join(format!("unisic-trim-many-{}.mp4", std::process::id()));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Trim::new(none, probe, None, window, cx));
        view.update(cx, |t, cx| {
            let speeds = SPEEDS.iter().cycle();
            t.edit.clips = speeds.take(unisic_record::trim::MAX_CLIPS).enumerate().map(|(i, s)| Clip { from: i as f64 * 9., to: i as f64 * 9. + 0.5, speed: *s }).collect();
            t.fit();
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        view.update(cx, |t, cx| {
            t.zoom_around(2., 1e9);
            assert!(t.view_len == 1.);
            cx.notify();
        });
        cx.run_until_parked_with_frame();
    }
}
