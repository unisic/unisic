//! The stage: the picture, zoomed and panned (canvasFlick), with the pointer's gestures.

use super::{
    layout::Layout,
    ops,
    view::thumb,
    window::Editor,
};
use gpui::{
    Bounds, Context, CursorStyle, DispatchPhase, Div, ElementInputHandler, EntityInputHandler, HitboxBehavior, Modifiers, Stateful, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PinchEvent, Pixels, Point, Role, ScrollDelta, ScrollEvent, UTF16Selection, Window, canvas, div, fill, outline, point, prelude::*, px, size,
};
use std::{ops::Range, time::{Duration, Instant}};
use unisic_i18n::{arg, tr};
use unisic_kit::{kit::{drop_shadow, txt}, theme::*};
use unisic_tools::{Tool, draw};

/// How long a cut out's gap takes to close.
const CLOSE: Duration = Duration::from_millis(220);

/// The wheel notches in a scroll event's `lines`, which each platform counts its own way.
fn notches(lines: f32, os: &str) -> f32 {
    match os {
        // An event a notch, its size only the system's acceleration.
        "macos" if lines != 0. => lines.signum(),
        // shortcut: how many lines a notch is, is a setting gpui does not pass on. Whole lines are a notch, parts of one a finer wheel's,
        // taken at the default of 3.
        "windows" if lines != 0. && lines.fract() == 0. => lines.signum(),
        "windows" => (lines / 3.).clamp(-1., 1.),
        _ => lines / 3.,
    }
}

impl Editor {
    /// handMode: the left button pans instead of drawing.
    fn hand(&self) -> bool {
        self.space || (self.drawing.tools.active == Tool::Select && !self.session.ocr_mode && self.drawing.picker().is_none())
    }

    /// A window position from the stage's corner.
    fn local(&self, p: Point<Pixels>) -> (f32, f32) {
        (f32::from(p.x) - self.frame.stage.x, f32::from(p.y) - self.frame.stage.y)
    }

    /// A window position as an image pixel.
    fn at(&self, p: Point<Pixels>) -> ops::P {
        self.stage().place(&self.view).to_image(self.local(p))
    }

    fn on_picture(&self, p: ops::P) -> bool {
        let [_, _, w, h] = self.bounds();
        (0. ..=w).contains(&p[0]) && (0. ..=h).contains(&p[1])
    }

    /// Mid-gesture another button's press does nothing: the gesture is its own button's to
    /// end, and no half-drawn mark is copied. Whether this press was such a one; one over a
    /// bar counts too, as Wayland's moves name only the last button pressed.
    fn cross(&mut self, button: MouseButton) -> bool {
        let left = self.bar.is_some() || self.crop_drag || self.drawing.dragging() || self.session.ocr.dragging();
        self.crossed = self.pan.is_some_and(|(own, _)| own != button) || (left && button != MouseButton::Left);
        self.crossed
    }

    pub(super) fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The press that closed a menu does nothing else.
        if self.dialog.is_some() || self.menu_closed.is_some_and(|(_, at)| at.elapsed().as_millis() < 50) {
            return;
        }
        window.focus(&self.focus, cx);
        cx.notify();
        if self.cross(e.button) {
            return;
        }
        let (p, bounds) = (self.at(e.position), self.bounds());
        match e.button {
            MouseButton::Middle => return self.pan = Some((e.button, e.position)),
            // A mark gets its menu, except while cropping; anywhere else the picture is copied.
            MouseButton::Right => {
                self.drawing.reach = 1. / self.stage().place(&self.view).scale;
                let tool = self.drawing.tools.active;
                if tool != Tool::Crop && !self.session.ocr_mode && self.drawing.mark_at(&self.marks, p).is_some() {
                    return self.shape_menu((f32::from(e.position.x), f32::from(e.position.y)), p);
                }
                self.commit_text();
                return self.copy(cx);
            }
            MouseButton::Left => {}
            _ => return,
        }
        if let Some(bar) = self.stage().bar_at(&self.view, self.local(e.position)) {
            return self.bar = Some(bar);
        }
        if self.session.ocr_mode && !self.space {
            let ocr = &mut self.session.ocr;
            return if e.click_count == 2 { ocr.double_click(p) } else { ocr.press(p) };
        }
        // The auto-redact review draws nothing: a press picks a bar, or pans off the marks.
        if self.review.is_some() && !self.space {
            self.drawing.reach = 1. / self.stage().place(&self.view).scale;
            let hit = self.drawing.mark_at(&self.marks, p);
            self.drawing.select(&mut self.marks, hit);
            if hit.is_none() {
                self.pan = Some((e.button, e.position));
            }
            return;
        }
        // The hand everywhere, and any tool on the margin round the picture, but for a
        // selected mark's handle or rotation grip reaching out there.
        self.drawing.reach = 1. / self.stage().place(&self.view).scale;
        let grabs = || matches!(self.drawing.over(&self.marks, p), Some(draw::Over::Grip | draw::Over::Corner | draw::Over::Handle(_)));
        if self.hand() || (!self.on_picture(p) && !grabs()) {
            if e.click_count == 2 {
                self.pan = None;
                let anchor = Some(self.local(e.position));
                return self.stage().toggle(&mut self.view, anchor);
            }
            return self.pan = Some((e.button, e.position));
        }
        if self.drawing.tools.active == Tool::Crop {
            (self.crop, self.crop_drag) = (Some((p, p)), true);
            return;
        }
        if self.drawing.edit_press(p, e.modifiers.shift, e.click_count) || (e.click_count == 2 && self.drawing.double_click(&mut self.marks, bounds, p)) {
            return;
        }
        // Nothing under the Edit tool to pick up: as with the hand, a double click zooms.
        if e.click_count == 2 && self.drawing.tools.active == Tool::Edit && self.drawing.over(&self.marks, p).is_none() {
            let anchor = Some(self.local(e.position));
            return self.stage().toggle(&mut self.view, anchor);
        }
        let base = self.marks.base().clone();
        self.drawing.press(&mut self.marks, bounds, p, draw::mods(&e.modifiers), |p| {
            let (x, y) = (p[0].floor(), p[1].floor());
            (x >= 0. && y >= 0.).then(|| base.get_pixel_checked(x as u32, y as u32).map(|p| p.0)).flatten()
        });
    }

    /// `on`: the pointer is on the stage itself, not on something lying over it.
    pub(super) fn mouse_move(&mut self, e: &MouseMoveEvent, on: bool, cx: &mut Context<Self>) {
        let held = e.pressed_button == Some(MouseButton::Left) || self.crossed;
        if let Some(bar) = self.bar {
            if held {
                let at = self.local(e.position);
                self.stage().bar_drag(&mut self.view, bar, at);
            } else {
                self.bar = None;
            }
            return cx.notify();
        }
        if let Some((button, last)) = self.pan {
            if e.pressed_button.is_none() && !self.crossed {
                self.pan = None;
            } else {
                self.stage().pan_by(&mut self.view, (f32::from(e.position.x - last.x), f32::from(e.position.y - last.y)));
                self.pan = Some((button, e.position));
            }
            return cx.notify();
        }
        let (p, bounds) = (self.at(e.position), self.bounds());
        if !held && (self.crop_drag || self.drawing.dragging() || (self.session.ocr_mode && self.session.ocr.dragging())) {
            // The release went unseen: this is it.
            cx.notify();
            return self.end_drag(p, &e.modifiers);
        }
        if self.session.ocr_mode {
            let reach = 5. / self.stage().place(&self.view).scale.max(0.05);
            let ocr = &mut self.session.ocr;
            let dragged = held && ocr.drag_to(p, reach);
            // No line lights up under a selection being dragged out.
            let hover = ocr.line_under(p).filter(|_| !ocr.dragging());
            if dragged || std::mem::replace(&mut self.ocr_hover, hover) != hover {
                cx.notify();
            }
            return;
        }
        if self.crop_drag {
            if let Some((_, b)) = &mut self.crop {
                *b = [p[0].clamp(0., bounds[2]), p[1].clamp(0., bounds[3])];
            }
            return cx.notify();
        }
        // Under a pill, a popup or a dialog nothing of the picture is pointed at.
        let p = if on || held { p } else { [-1e9; 2] };
        self.drawing.reach = 1. / self.stage().place(&self.view).scale;
        let moved = self.drawing.move_to(&mut self.marks, bounds, p, held, draw::mods(&e.modifiers));
        let over = self.drawing.over(&self.marks, p);
        let sample = (self.drawing.tools.active == Tool::Eyedropper && !self.hand())
            .then(|| {
                let (x, y) = (p[0].floor(), p[1].floor());
                (x >= 0. && y >= 0.).then(|| self.marks.base().get_pixel_checked(x as u32, y as u32)).flatten()
            })
            .flatten()
            .map(|c| (self.local(e.position), c.0));
        let sampled = std::mem::replace(&mut self.sample, sample) != sample;
        if moved || sampled || std::mem::replace(&mut self.over, over) != over {
            cx.notify();
        }
    }

    pub(super) fn mouse_up(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        cx.notify();
        // Only the button that holds the gesture ends it.
        let own = self.pan.map_or(MouseButton::Left, |(button, _)| button);
        if e.button != own {
            return;
        }
        self.crossed = false;
        if self.pan.take().is_some() {
            return;
        }
        if let Some(bar) = self.bar.take() {
            let at = self.local(e.position);
            return self.stage().bar_drag(&mut self.view, bar, at);
        }
        self.end_drag(self.at(e.position), &e.modifiers);
    }

    /// Lets go of what the left button was dragging over the picture.
    fn end_drag(&mut self, p: ops::P, modifiers: &Modifiers) {
        if std::mem::take(&mut self.crop_drag) {
            // A click without a drag keeps nothing to crop to.
            self.crop = self.crop.filter(|(a, b)| (a[0] - b[0]).abs() >= 1. && (a[1] - b[1]).abs() >= 1.);
            return;
        }
        if self.session.ocr_mode {
            return self.session.ocr.release(p);
        }
        let bounds = self.bounds();
        self.drawing.release(&mut self.marks, bounds, p, draw::mods(modifiers));
        self.take_cut();
    }

    /// A wheel notch zooms under the pointer, with Shift it pans sideways; a touchpad's two
    /// fingers pan, and zoom with Ctrl.
    pub(super) fn scroll(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let stage = self.stage();
        let anchor = Some(self.local(e.position));
        let (shift, control) = (e.modifiers.shift, e.modifiers.control);
        // shortcut: gpui gives a touchpad's scroll in pixels only, with no notch count
        // beside it; 120 px stand for one notch.
        let ((x, y), wheel) = match e.delta {
            ScrollDelta::Lines(d) => ([d.x, d.y].map(|d| notches(d, std::env::consts::OS) * 120.).into(), true),
            ScrollDelta::Pixels(d) => ((f32::from(d.x), f32::from(d.y)), false),
            // Windows set to scroll a screen at a time: one page is one notch.
            ScrollDelta::Pages(d) => ((d.x * 120., d.y * 120.), true),
        };
        // With Shift held the platforms report an upright scroll as a sideways one.
        let along = if shift && x.abs() > y.abs() { x } else { y };
        if control || (wheel && !shift && y != 0.) {
            stage.zoom_by(&mut self.view, 1.2f32.powf(along / 120.), anchor);
        } else {
            stage.pan_by(&mut self.view, if shift { (along, 0.) } else { (x, y) });
        }
        cx.notify();
    }

    /// Whether the caret shows now. It blinks while the window is active and wakes the view
    /// for its next half, one wake at a time; a change to the words shows it again.
    fn caret_blink(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        const HALF: Duration = Duration::from_millis(530);
        let Some((_, caret, _)) = self.drawing.typing().filter(|_| window.is_window_active()) else {
            self.blink_wake = None;
            return true;
        };
        let key = (self.drawing.rev(), caret);
        if self.blink.0 != key {
            self.blink = (key, Instant::now());
        }
        let since = self.blink.1.elapsed().as_millis();
        let half = HALF.as_millis();
        let next = Duration::from_millis((half - since % half) as u64);
        self.blink_wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(next).await;
            _ = this.update(cx, |_, cx| cx.notify());
        }));
        (since / half) % 2 == 0
    }

    /// The picture with its shadow, outline, crop frame and the selection's chrome. Presses
    /// and the wheel count where nothing lies over the stage; a drag goes on past its edge.
    pub(super) fn stage_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let scrim = self.session.ocr_mode.then(|| {
            let c = rgb(PRIMARY);
            [c.r, c.g, c.b].map(|c| (c * 255.).round() as u8)
        });
        let (marks, drawing) = (&self.marks, &self.drawing);
        let picture = self.bounds();
        // A drag draws what it changes on its own small layer, over one of the rest made at
        // its press, so it keeps up with the pointer on any size of picture.
        let live = drawing.live(marks).and_then(|live| Some((live.area(picture)?, live)));
        let key = match &live {
            Some((_, live)) => (Some(live.press), 0, 0, scrim),
            None => (None, self.drawing.rev(), self.marks.changes(), scrim),
        };
        // Into and out of a drag's own layer at once: the layer before it still has the marks.
        let layer = self.layer.get(key, drawing.dragging(), |a, b| a.0 == b.0, window, || {
            let mut image = match &live {
                Some((_, live)) => ops::rendered_without(marks, &live.skip, &[]),
                None => ops::rendered(marks, &drawing.pending().collect::<Vec<_>>()),
            };
            if let Some(scrim) = scrim {
                ops::scrim_unmarked(&mut image, marks.base(), scrim);
            }
            image
        });
        let live = match live {
            Some((area, live)) => Some((area, self.live_layer.get((drawing.rev(), marks.changes()), false, |_, _| false, window, || {
                live.image(area, |[x, y, w, h]| image::imageops::crop_imm(&**marks.base(), x, y, w, h).to_image())
            }))),
            None => {
                self.live_layer.clear(window);
                None
            }
        };
        // A cut out's gap closes over a moment, the picture's far side sliding over the band.
        let closing = match self.closing.take() {
            Some(c) if !cx.reduce_motion() && c.start.elapsed() < CLOSE => {
                window.request_animation_frame();
                let t = c.start.elapsed().as_secs_f32() / CLOSE.as_secs_f32();
                let shift = -c.gone * (1. - (1. - t).powi(3));
                let out = (c.image.clone(), c.columns, c.from, shift, c.size);
                self.closing = Some(c);
                Some(out)
            }
            Some(c) => {
                let _ = window.drop_image(c.image);
                None
            }
            None => None,
        };
        let (view, stage, crop, mut chrome) = (self.view, self.stage(), self.crop, self.drawing.chrome(&self.marks));
        if let Some(chrome) = &mut chrome {
            chrome.caret = self.caret_blink(window, cx);
        }
        let placed = stage.place(&view);
        let radius_badge = chrome.as_ref().and_then(|c| c.radius_badge).map(|(p, r)| ((placed.origin.0 + p[0] * placed.scale, placed.origin.1 + p[1] * placed.scale), r));
        let floating = self.layout == Layout::Floating;
        let cursor = if self.pan.is_some() {
            CursorStyle::ClosedHand
        } else if self.session.ocr_mode && !self.space {
            if self.ocr_hover.is_some() { CursorStyle::IBeam } else { CursorStyle::Arrow }
        } else if self.hand() || (self.review.is_some() && self.over != Some(draw::Over::Body)) {
            if stage.can_pan(&view) { CursorStyle::OpenHand } else { CursorStyle::Arrow }
        } else if self.review.is_some() {
            // The review only picks a bar: no move or resize to promise.
            CursorStyle::PointingHand
        } else if let Some(over) = self.over {
            over.cursor(self.drawing.dragging())
        } else if self.drawing.tools.active == Tool::Edit {
            CursorStyle::Arrow
        } else {
            CursorStyle::Crosshair
        };
        let scale = stage.scale_of(&view);
        let (scroll, content) = (stage.clamped(&view, scale), stage.content(scale).1);
        // The text mode: every line's band, the one under the pointer, and what is selected.
        let ocr = self.session.ocr_mode.then(|| (self.session.ocr.segments().iter().map(|s| s.band).collect::<Vec<_>>(), self.ocr_hover, self.session.ocr.selection_bars()));
        let vignette = floating.then(|| self.vignette.clone());
        let this = cx.entity();
        // An input method's words and a dead key's preedit reach the text being typed.
        let typing = (self.drawing.typing().is_some() && !self.drawing.dragging()).then(|| self.focus.clone());
        // What is selected in those words, and where the pointer turns to an I-beam over them.
        let picked = self.drawing.edit_selection().map(|(r, _)| self.drawing.edit_boxes(r)).unwrap_or_default();
        let words = self.drawing.typing().map(|(item, ..)| item.bounds());
        let (iw, ih) = ops::size(&self.marks);
        let f = self.frame.stage;
        div()
            .id("editor-stage")
            .role(Role::Canvas)
            .aria_label(tr("Annotation canvas"))
            .aria_description(arg(tr("%1 by %2 pixels"), &[&iw, &ih]))
            .absolute()
            .left(px(f.x))
            .top(px(f.y))
            .w(px(f.w))
            .h(px(f.h))
            .overflow_hidden()
            .bg(rgb(BACKGROUND_DEEP))
            .on_pinch(cx.listener(|this, e: &PinchEvent, _, cx| {
                let anchor = Some(this.local(e.position));
                this.stage().zoom_by(&mut this.view, 1. + e.delta, anchor);
                cx.notify();
            }))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let o = bounds.origin;
                        match vignette {
                            Some(v) => {
                                let at = Bounds::centered_at(bounds.center(), size(px(1800.), px(1200.)));
                                let _ = window.paint_image(at, at, Default::default(), v, 0, false);
                            }
                            // The dot grid: one dot in the middle of every 20 px tile.
                            None => {
                                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                                for y in 0..(h / 20.).ceil() as u32 {
                                    for x in 0..(w / 20.).ceil() as u32 {
                                        let dot = Bounds::new(o + point(px(x as f32 * 20. + 9.), px(y as f32 * 20. + 9.)), size(px(2.), px(2.)));
                                        window.paint_quad(fill(dot, ACCENT_10).corner_radii(px(1.)));
                                    }
                                }
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            // Under the picture while all of it shows; zoomed past the clear area it has none.
            .when(stage.fits(&view), |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(placed.origin.0))
                        .top(px(placed.origin.1))
                        .w(px(placed.size.0))
                        .h(px(placed.size.1))
                        .shadow(drop_shadow(SHADOW, 7.5, 20.)),
                )
            })
            .child(
                canvas(
                    move |bounds, window, _| {
                        let to = |x: f32, y: f32| bounds.origin + point(px(placed.origin.0 + x * placed.scale), px(placed.origin.1 + y * placed.scale));
                        let words = words.map(|[l, t, r, b]| window.insert_hitbox(Bounds::from_corners(to(l, t), to(r, b)), HitboxBehavior::Normal));
                        (window.insert_hitbox(bounds, HitboxBehavior::Normal), words)
                    },
                    move |bounds, (hitbox, words), window, cx| {
                        window.set_cursor_style(cursor, &hitbox);
                        if let Some(words) = &words {
                            window.set_cursor_style(CursorStyle::IBeam, words);
                        }
                        if let Some(focus) = &typing {
                            window.handle_input(focus, ElementInputHandler::new(bounds, this.clone()), cx);
                        }
                        let o = bounds.origin;
                        let to = |p: ops::P| point(px(placed.origin.0 + p[0] * placed.scale), px(placed.origin.1 + p[1] * placed.scale)) + o;
                        let (iw, ih) = (iw as f32, ih as f32);
                        let at = Bounds::from_corners(to([0., 0.]), to([iw, ih]));
                        window.paint_quad(outline(at.dilate(px(1.)), if floating { ACCENT_14 } else { ACCENT_12 }, gpui::BorderStyle::Solid));
                        match closing {
                            Some((old, columns, from, shift, (ow, oh))) => {
                                let (near, far) = if columns { ([from, ih], [from, 0.]) } else { ([iw, from], [0., from]) };
                                let whole = Bounds::from_corners(to([0., 0.]), to([ow, oh]));
                                let _ = window.paint_image(Bounds::from_corners(to([0., 0.]), to(near)), whole, Default::default(), old.clone(), 0, false);
                                let d = if columns { [shift, 0.] } else { [0., shift] };
                                let moved = Bounds::from_corners(to(d), to([ow + d[0], oh + d[1]]));
                                let _ = window.paint_image(Bounds::from_corners(to(far), to([iw, ih])), moved, Default::default(), old, 0, false);
                            }
                            None => {
                                let _ = window.paint_image(at, at, Default::default(), layer, 0, false);
                            }
                        }
                        if let Some(([l, t, r, b], live)) = live {
                            let area = Bounds::from_corners(to([l, t]), to([r, b]));
                            let _ = window.paint_image(area, area, Default::default(), live, 0, false);
                        }
                        for [l, t, r, b] in &picked {
                            window.paint_quad(fill(Bounds::from_corners(to([*l, *t]), to([*r, *b])), alpha(ACCENT, 0.45)));
                        }
                        if let Some((a, b)) = crop {
                            // What the crop drops is dimmed; a frame goes round what it keeps.
                            let (l, t, r, bt) = (a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1]));
                            let scrim = alpha(PRIMARY, 150. / 255.);
                            for (from, to_) in [([0., 0.], [iw, t]), ([0., bt], [iw, ih]), ([0., t], [l, bt]), ([r, t], [iw, bt])] {
                                window.paint_quad(fill(Bounds::from_corners(to(from), to(to_)), scrim));
                            }
                            window.paint_quad(outline(Bounds::from_corners(to([l, t]), to([r, bt])), rgb(ACCENT), gpui::BorderStyle::Solid));
                        }
                        // The scrim is in the layer, see `ops::scrim_unmarked`.
                        if let Some((bands, hover, bars)) = &ocr {
                            let grown = |box_: [f32; 4], x: f32, y: f32| {
                                let [l, t, r, b] = unisic_annotate::ocr::overhang(box_, x, y);
                                Bounds::from_corners(to([l, t]), to([r, b]))
                            };
                            for (k, band) in bands.iter().enumerate() {
                                let (inside, edge) = if *hover == Some(k) { (80., 230.) } else { (40., 170.) };
                                window.paint_quad(fill(grown(*band, 2., 1.), alpha(ACCENT, inside / 255.)).corner_radii(px(3.)).border_widths(px(1.)).border_color(alpha(ACCENT, edge / 255.)));
                            }
                            for bar in bars {
                                window.paint_quad(fill(grown(*bar, 1., 1.), alpha(ACCENT, 150. / 255.)));
                            }
                        }
                        if let Some(chrome) = &chrome {
                            draw::paint_chrome(chrome, to, window);
                        }
                        // The scrollbars, where the picture runs past the stage.
                        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                        if let Some((x, len)) = thumb(w, scroll.0, content.0) {
                            window.paint_quad(fill(Bounds::new(o + point(px(x), px(h - 7.)), size(px(len), px(5.))), ACCENT_32).corner_radii(px(2.5)));
                        }
                        if let Some((y, len)) = thumb(h, scroll.1, content.1) {
                            window.paint_quad(fill(Bounds::new(o + point(px(w - 7.), px(y)), size(px(5.), px(len))), ACCENT_32).corner_radii(px(2.5)));
                        }
                        let (e, over) = (this.clone(), hitbox.clone());
                        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                e.update(cx, |e, _| e.cross(ev.button));
                            } else if over.is_hovered(window) {
                                e.update(cx, |e, cx| e.mouse_down(ev, window, cx));
                            }
                        });
                        let (e, over) = (this.clone(), hitbox.clone());
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                e.update(cx, |e, cx| e.mouse_move(ev, over.is_hovered(window), cx));
                            }
                        });
                        let e = this.clone();
                        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                e.update(cx, |e, cx| e.mouse_up(ev, cx));
                            }
                        });
                        let (e, over) = (this.clone(), hitbox);
                        window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble && over.is_hovered(window) {
                                e.update(cx, |e, cx| e.scroll(ev, cx));
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            // Live radius readout pill while dragging a corner-radius handle (Figma/Paper style).
            .when_some(radius_badge, |d, ((x, y), r)| {
                d.child(
                    div()
                        .absolute()
                        .left(px(x + 14.))
                        .top(px(y + 14.))
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .bg(rgb(SURFACE_HI))
                        .border_1()
                        .border_color(ACCENT_18)
                        .shadow(drop_shadow(SHADOW, 2., 8.))
                        .child(txt(12.).font_family(FONT_MONO).text_color(rgb(TEXT_PRIMARY)).child(arg(tr("%1 px"), &[&r]))),
                )
            })
            // The Eyedropper says what it would pick, by the pointer.
            .when_some(self.sample.filter(|_| self.drawing.tools.active == Tool::Eyedropper), |d, ((x, y), [r, g, b, _])| {
                let hex = format!("#{r:02X}{g:02X}{b:02X}");
                d.child(
                    div()
                        .absolute()
                        .left(px(x + 18.))
                        .top(px(y + 18.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .bg(rgb(SURFACE_HI))
                        .shadow(drop_shadow(SHADOW, 2., 8.))
                        .child(div().size(px(14.)).rounded_full().border_1().border_color(DIVIDER).bg(gpui::rgb(u32::from_be_bytes([0, r, g, b]))))
                        .child(txt(12.).text_color(rgb(TEXT_PRIMARY)).child(hex)),
                )
            })
    }

    fn typed_text(&self) -> Option<&str> {
        self.drawing.typing().and_then(|(item, ..)| match &item.shape {
            unisic_annotate::Shape::Text { text, .. } | unisic_annotate::Shape::Callout { text, .. } => Some(text.as_str()),
            _ => None,
        })
    }

    /// The zoom, and whether out, in, Fit and 1:1 apply: (zoom, can out, can in, fitted, actual).
    pub(super) fn zoom_state(&self) -> (f32, bool, bool, bool, bool) {
        let stage = self.stage();
        let zoom = stage.scale_of(&self.view);
        (zoom, zoom > stage.min_zoom() + 0.001, zoom < stage.max_zoom() - 0.001, self.view.zoom == 0., self.view.zoom > 0. && (self.view.zoom - 1.).abs() < 0.001)
    }
}

/// The text being typed, for the platform's input method. Keys still type through
/// `Editor::key`; this takes the preedit and what an input method commits.
impl EntityInputHandler for Editor {
    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let text = self.typed_text()?;
        let r = from_utf16(text, range.start)..from_utf16(text, range.end);
        adjusted.replace(to_utf16(text, r.start)..to_utf16(text, r.end));
        Some(text[r].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let (text, caret) = (self.typed_text()?, self.drawing.typing()?.1);
        let r = self.drawing.edit_selection().map_or(caret..caret, |(r, _)| r);
        Some(UTF16Selection { range: to_utf16(text, r.start)..to_utf16(text, r.end), reversed: r.start == caret && r.end != caret })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let (text, marked) = (self.typed_text()?, self.drawing.typing()?.2?);
        Some(to_utf16(text, marked.start)..to_utf16(text, marked.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.drawing.edit_unmark();
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.drawing.edit_type(text);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        self.drawing.edit_mark(text);
        cx.notify();
    }

    /// Where those words are drawn, so the input method's candidates go under them.
    fn bounds_for_range(&mut self, range: Range<usize>, element: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let text = self.typed_text()?;
        let [l, t, r, b] = *self.drawing.edit_boxes(from_utf16(text, range.start)..from_utf16(text, range.end)).first()?;
        let placed = self.stage().place(&self.view);
        let to = |x: f32, y: f32| element.origin + point(px(placed.origin.0 + x * placed.scale), px(placed.origin.1 + y * placed.scale));
        Some(Bounds::from_corners(to(l, t), to(r, b)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let at = self.drawing.edit_index_at(self.at(p))?;
        Some(to_utf16(self.typed_text()?, at))
    }
}

fn to_utf16(s: &str, at: usize) -> usize {
    s[..at.min(s.len())].encode_utf16().count()
}

fn from_utf16(s: &str, at: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= at {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

#[cfg(test)]
mod tests {
    #[test]
    fn utf16_offsets_land_on_whole_characters() {
        let s = "a\u{e9}\u{1F600}b";
        assert_eq!([0, 1, 2, 4, 5].map(|i| super::from_utf16(s, i)), [0, 1, 3, 7, 8]);
        assert_eq!([0, 1, 3, 7, 8].map(|i| super::to_utf16(s, i)), [0, 1, 2, 4, 5]);
    }

    #[gpui::test]
    fn a_rotation_grip_off_the_picture_still_turns_the_mark(cx: &mut gpui::TestAppContext) {
        use super::{Editor, MouseButton, MouseDownEvent, Tool, ops, point, px};
        use image::RgbaImage;
        let dir = std::env::temp_dir().join(format!("unisic-edit-grip-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(200, 100), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                assert!(ops::insert(&mut e.marks, RgbaImage::new(40, 40), [100., 22.]));
                e.drawing.tools.active = Tool::Edit;
                e.drawing.select(&mut e.marks, Some(0));
                let place = e.stage().place(&e.view);
                let grip = e.marks.items()[0].grip(unisic_annotate::GRIP_DISTANCE / place.scale).unwrap();
                assert!(grip[1] < 0., "the grip is above the picture: {grip:?}");
                let position = point(px(e.frame.stage.x + place.origin.0 + grip[0] * place.scale), px(e.frame.stage.y + place.origin.1 + grip[1] * place.scale));
                e.mouse_down(&MouseDownEvent { button: MouseButton::Left, position, modifiers: Default::default(), click_count: 1, first_mouse: false }, window, cx);
                assert!(e.pan.is_none() && e.drawing.dragging());
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wheel_notch_is_one_everywhere() {
        use super::notches;
        for os in ["linux", "windows", "macos"] {
            assert_eq!([3., 0., -3.].map(|lines| notches(lines, os)), [1., 0., -1.], "{os}");
        }
        // A finer wheel's part of a notch, and two notches in one frame.
        assert_eq!([1.5, 6.].map(|lines| notches(lines, "linux")), [0.5, 2.]);
        // Acceleration on macOS.
        assert_eq!([0.1, 9.].map(|lines| notches(lines, "macos")), [1., 1.]);
        // Windows set to 1 line, 10 or one screen at a time, and half a notch of a finer wheel.
        assert_eq!([1., 10., u32::MAX as f32, -1., 1.5].map(|lines| notches(lines, "windows")), [1., 1., 1., -1., 0.5]);
    }

    #[gpui::test]
    fn a_drag_ends_with_its_own_button_and_shift_scrolls_sideways(cx: &mut gpui::TestAppContext) {
        use super::{Editor, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, Tool, point, px};
        let dir = std::env::temp_dir().join(format!("unisic-edit-buttons-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(image::RgbaImage::new(2000, 1500), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                let middle = point(px(e.frame.stage.x + e.frame.stage.w / 2.), px(e.frame.stage.y + e.frame.stage.h / 2.));
                let mut down = |e: &mut Editor, button, cx: &mut gpui::Context<Editor>| e.mouse_down(&MouseDownEvent { button, position: middle, modifiers: Default::default(), click_count: 1, first_mouse: false }, window, cx);
                let up = |e: &mut Editor, button, by: f32, cx: &mut gpui::Context<Editor>| e.mouse_up(&MouseUpEvent { button, position: middle + point(px(by), px(by)), modifiers: Default::default(), click_count: 1 }, cx);
                let drag = |e: &mut Editor, by: f32, pressed_button, cx: &mut gpui::Context<Editor>| e.mouse_move(&MouseMoveEvent { position: middle + point(px(by), px(by)), pressed_button, modifiers: Default::default() }, true, cx);
                let origin = |e: &Editor| e.stage().place(&e.view).origin;

                e.drawing.tools.active = Tool::Rect;
                down(e, MouseButton::Left, cx);
                drag(e, 10., Some(MouseButton::Left), cx);
                // Wayland's moves name the last button pressed, and none after any release.
                for other in [MouseButton::Right, MouseButton::Middle] {
                    down(e, other, cx);
                    drag(e, 15., Some(other), cx);
                    up(e, other, 10., cx);
                    drag(e, 10., None, cx);
                    assert!(e.drawing.dragging() && e.pan.is_none() && e.menu.is_none() && e.marks.is_empty(), "{other:?}");
                }
                drag(e, 40., None, cx);
                up(e, MouseButton::Left, 40., cx);
                let [l, _, r, _] = e.marks.items()[0].bounds();
                assert!(!e.drawing.dragging() && !e.crossed && (r - l) * e.stage().scale_of(&e.view) > 39.);

                // A pan too, whichever button holds it.
                e.drawing.tools.active = Tool::Select;
                e.stage().zoom_to(&mut e.view, 2., None);
                for (own, other) in [(MouseButton::Left, MouseButton::Middle), (MouseButton::Middle, MouseButton::Left)] {
                    down(e, own, cx);
                    down(e, other, cx);
                    up(e, other, 0., cx);
                    let before = origin(e);
                    drag(e, 10., None, cx);
                    assert!(origin(e) != before, "{own:?}");
                    up(e, own, 10., cx);
                    assert!(e.pan.is_none());
                }

                // Shift's scroll comes on x or on y; a notch pans as far as 120 px do.
                let mut scrolled = |e: &mut Editor, delta, shift| {
                    let (scale, (x, y)) = (e.stage().scale_of(&e.view), origin(e));
                    e.scroll(&ScrollEvent { position: middle, delta, modifiers: gpui::Modifiers { shift, ..Default::default() }, touch_phase: Default::default(), source: Default::default() }, cx);
                    assert_eq!(e.stage().scale_of(&e.view), scale);
                    let to = origin(e);
                    ((to.0 - x).round(), (to.1 - y).round())
                };
                assert_eq!(scrolled(e, ScrollDelta::Lines(point(3., 0.)), true), (120., 0.));
                assert_eq!(scrolled(e, ScrollDelta::Lines(point(0., -3.)), true), (-120., 0.));
                assert_eq!(scrolled(e, ScrollDelta::Pixels(point(px(30.), px(1.))), true), (30., 0.));
                assert_eq!(scrolled(e, ScrollDelta::Pixels(point(px(1.), px(-30.))), true), (-30., 0.));
                assert_eq!(scrolled(e, ScrollDelta::Pixels(point(px(5.), px(7.))), false), (5., 7.));
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_release_nobody_saw_ends_the_drag_where_the_pointer_is(cx: &mut gpui::TestAppContext) {
        use super::{Editor, MouseButton, MouseDownEvent, MouseMoveEvent, Tool, ops, point, px};
        use unisic_annotate::ocr::Glyph;
        let dir = std::env::temp_dir().join(format!("unisic-edit-unseen-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(image::RgbaImage::new(200, 100), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                let at = |e: &Editor, x: f32, y: f32| {
                    let place = e.stage().place(&e.view);
                    point(px(e.frame.stage.x + place.origin.0 + x * place.scale), px(e.frame.stage.y + place.origin.1 + y * place.scale))
                };
                let mut press = |e: &mut Editor, tool, x, y, cx: &mut gpui::Context<Editor>| {
                    e.drawing.pick(&mut e.marks, tool);
                    let position = at(e, x, y);
                    e.mouse_down(&MouseDownEvent { button: MouseButton::Left, position, modifiers: Default::default(), click_count: 1, first_mouse: false }, window, cx);
                };
                let to = |e: &mut Editor, x, y, pressed_button, on, cx: &mut gpui::Context<Editor>| {
                    let position = at(e, x, y);
                    e.mouse_move(&MouseMoveEvent { position, pressed_button, modifiers: Default::default() }, on, cx);
                };
                let left = Some(MouseButton::Left);

                // Back over a bar with the button up: the mark ends there, not off the picture.
                press(e, Tool::Rect, 20., 20., cx);
                to(e, 60., 60., left, true, cx);
                to(e, 90., 70., None, false, cx);
                assert!(!e.drawing.dragging());
                assert_eq!(e.marks.items()[0].bounds().map(f32::round), [20., 20., 90., 70.]);

                // Another button pressed over a bar ends nothing: the left one is still down.
                press(e, Tool::Rect, 110., 20., cx);
                to(e, 130., 40., left, true, cx);
                assert!(e.cross(MouseButton::Right));
                to(e, 140., 60., Some(MouseButton::Right), false, cx);
                to(e, 150., 70., None, false, cx);
                assert!(e.drawing.dragging() && e.marks.items().len() == 1);
                e.end_drag([150., 70.], &Default::default());
                (e.crossed, e.marks) = (false, ops::Marks::on(e.marks.base().clone()));

                // A cut out is made at once, not by the next click.
                press(e, Tool::CutOut, 50., 50., cx);
                to(e, 80., 50., left, true, cx);
                to(e, 90., 50., None, true, cx);
                assert_eq!(ops::size(&e.marks), (160, 100));

                // A crop too small to keep is dropped, as by a release seen.
                press(e, Tool::Crop, 50., 50., cx);
                to(e, 50., 50., None, true, cx);
                assert!(!e.crop_drag && e.crop.is_none());

                // And a selection of text stops following the pointer.
                let base = e.marks.base().clone();
                let glyphs = (0..3).map(|i| Glyph { rect: [10. + 20. * i as f32, 40., 30. + 20. * i as f32, 60.], text: "a".into(), line: 0, space_before: false }).collect();
                e.session.seed(&base, glyphs);
                e.session.ocr_mode = true;
                press(e, Tool::Select, 12., 50., cx);
                to(e, 60., 50., left, true, cx);
                assert!(e.session.ocr.dragging());
                to(e, 60., 50., None, true, cx);
                assert!(!e.session.ocr.dragging() && !e.session.ocr.selected_text().is_empty());
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_right_click_off_a_mark_or_with_crop_copies_the_picture(cx: &mut gpui::TestAppContext) {
        use super::{super::menus::MenuKind, Editor, MouseButton, MouseDownEvent, Tool, ops, point, px};
        use image::RgbaImage;
        let dir = std::env::temp_dir().join(format!("unisic-edit-right-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(40, 30), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                ops::insert(&mut e.marks, RgbaImage::new(10, 10), [20., 15.]);
                let mut right = |e: &mut Editor, tool, x: f32, y: f32| {
                    let place = e.stage().place(&e.view);
                    let position = point(px(e.frame.stage.x + place.origin.0 + x * place.scale), px(e.frame.stage.y + place.origin.1 + y * place.scale));
                    (e.drawing.tools.active, e.menu) = (tool, None);
                    cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(String::new()));
                    e.mouse_down(&MouseDownEvent { button: MouseButton::Right, position, modifiers: Default::default(), click_count: 1, first_mouse: false }, window, cx);
                    let copied = cx.read_clipboard(gpui::ClipboardKind::Standard).is_some_and(|c| c.entries().iter().any(|e| matches!(e, gpui::ClipboardEntry::Image(_))));
                    (e.menu.map(|m| m.kind), copied)
                };
                // Windows copies through its own clipboard code off the UI thread
                // (window::to_clipboard), never gpui's: there the status line tells.
                let copied = !cfg!(windows);
                assert_eq!(right(e, Tool::Pen, 20., 15.), (Some(MenuKind::Shape), false));
                assert_eq!(right(e, Tool::Pen, 2., 2.), (None, copied));
                assert_eq!(e.session.status, "Copied to clipboard");
                e.session.status.clear();
                assert_eq!(right(e, Tool::Crop, 20., 15.), (None, copied));
                assert_eq!(e.session.status, "Copied to clipboard");
                assert_eq!(right(e, Tool::Select, 20., 15.), (Some(MenuKind::Shape), false));
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn the_edit_tool_rests_copies_marks_and_calls_a_drag_off(cx: &mut gpui::TestAppContext) {
        use super::{Editor, MouseButton, MouseDownEvent, MouseMoveEvent, Tool, point, px};
        use gpui::{Keystroke, Modifiers};
        use unisic_annotate::{DEFAULT_COLOR, Item, Shape};
        let dir = std::env::temp_dir().join(format!("unisic-edit-rest-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, ref mut cx) = cx.add_window_view(|window, cx| Editor::new(image::RgbaImage::new(200, 100), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                let at = |e: &Editor, x: f32, y: f32| {
                    let place = e.stage().place(&e.view);
                    point(px(e.frame.stage.x + place.origin.0 + x * place.scale), px(e.frame.stage.y + place.origin.1 + y * place.scale))
                };
                let mut press = |e: &mut Editor, x, y, click_count, cx: &mut gpui::Context<Editor>| {
                    let position = at(e, x, y);
                    e.mouse_down(&MouseDownEvent { button: MouseButton::Left, position, modifiers: Default::default(), click_count, first_mouse: false }, window, cx);
                };
                let drag = |e: &mut Editor, x, y, cx: &mut gpui::Context<Editor>| {
                    let position = at(e, x, y);
                    e.mouse_move(&MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers: Default::default() }, true, cx);
                };
                assert_eq!(e.drawing.tools.active, Tool::Edit);
                e.marks.add(Item { fill: true, ..Item::new(Shape::Rect([20., 20.], [60., 60.]), DEFAULT_COLOR, 2.) });
                let whole = e.marks.items().to_vec();

                // A double click off the marks zooms and back; one on a mark does not.
                press(e, 150., 50., 2, cx);
                assert!(e.view.zoom != 0. && !e.drawing.dragging());
                press(e, 150., 50., 2, cx);
                assert!(e.view.zoom == 0.);

                // Escape during a drag puts the mark back; nothing else is taken meanwhile.
                (e.session.exported, e.session.status) = (true, "Saved".into());
                e.settle();
                press(e, 40., 40., 1, cx);
                drag(e, 90., 55., cx);
                assert!(e.drawing.dragging() && e.marks.items() != whole);
            })
        });
        let key = |cx: &mut gpui::VisualTestContext, spec: &'static str| {
            let mut key = Keystroke::parse(spec).unwrap();
            if cfg!(target_os = "macos") && key.modifiers.control {
                key.modifiers = Modifiers { platform: true, ..Default::default() };
            }
            cx.update(|window, cx| view.update(cx, |e, cx| e.key(&key, window, cx)));
        };
        let state = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| view.update(cx, |e, _| (e.marks.items().iter().map(|i| i.bounds()[0]).collect::<Vec<_>>(), e.drawing.selection().to_vec(), e.drawing.tools.active)));
        key(cx, "delete");
        assert_eq!(state(cx).0.len(), 1, "a key during a drag");
        key(cx, "escape");
        assert_eq!(state(cx), (vec![20.], vec![0], Tool::Edit));
        assert!(!cx.update(|_, cx| view.read(cx).edited()), "a drag called off leaves nothing to save");

        // Copied marks come back as marks, each paste further on, selected.
        key(cx, "ctrl-c");
        key(cx, "ctrl-v");
        key(cx, "ctrl-v");
        let (lefts, picked, _) = state(cx);
        assert!(lefts.len() == 3 && lefts[1] > 20. && (lefts[2] - 2. * lefts[1] + 20.).abs() < 0.01 && picked == [2], "{lefts:?} {picked:?}");
        key(cx, "ctrl-x");
        assert_eq!(state(cx).0.len(), 2);
        key(cx, "ctrl-v");
        assert_eq!(state(cx).0, lefts, "a cut comes back where it was");

        // Escape: the selection, the tool, and only then the window.
        key(cx, "r");
        key(cx, "escape");
        assert_eq!(state(cx).2, Tool::Edit);

        // A box just drawn is selected for its handles, yet Ctrl+C takes the picture.
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                e.drawing.pick(&mut e.marks, Tool::Rect);
                let b = [0., 0., 200., 100.];
                e.drawing.press(&mut e.marks, b, [100., 30.], Default::default(), |_| None);
                e.drawing.move_to(&mut e.marks, b, [140., 70.], true, Default::default());
                e.drawing.release(&mut e.marks, b, [140., 70.], Default::default());
                assert_eq!(e.drawing.selection(), [3]);
                e.copy(cx);
                assert!(e.clip.is_empty() && e.session.status == "Copied to clipboard");
                e.command(super::super::window::Command::SelectAll, window, cx);
                e.copy(cx);
                assert_eq!(e.clip.len(), 4);
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
