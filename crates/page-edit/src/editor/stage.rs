//! The stage: the picture, zoomed and panned (canvasFlick), with the pointer's gestures.

use super::{
    layout::Layout,
    ops,
    view::thumb,
    window::Editor,
};
use gpui::{
    Bounds, Context, CursorStyle, DispatchPhase, Div, ElementInputHandler, EntityInputHandler, HitboxBehavior, Stateful, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PinchEvent, Pixels, Point, Role, ScrollDelta, ScrollEvent, UTF16Selection, Window, canvas, div, fill, outline, point, prelude::*, px, size,
};
use std::{ops::Range, time::{Duration, Instant}};
use unisic_i18n::{arg, tr};
use unisic_kit::{kit::{drop_shadow, txt}, theme::*};
use unisic_tools::{Tool, draw};

/// How long a cut out's gap takes to close.
const CLOSE: Duration = Duration::from_millis(220);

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

    pub(super) fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The press that closed a menu does nothing else.
        if self.dialog.is_some() || self.menu_closed.is_some_and(|(_, at)| at.elapsed().as_millis() < 50) {
            return;
        }
        window.focus(&self.focus, cx);
        cx.notify();
        let (p, bounds) = (self.at(e.position), self.bounds());
        match e.button {
            MouseButton::Middle => return self.pan = Some(e.position),
            // A mark under a drawing tool gets its menu; anywhere else the picture is copied.
            // Mid-gesture the press does nothing, so no half-drawn mark is copied.
            MouseButton::Right => {
                if self.drawing.dragging() || self.crop_drag {
                    return;
                }
                self.drawing.reach = 1. / self.stage().place(&self.view).scale;
                let tool = self.drawing.tools.active;
                if !matches!(tool, Tool::Select | Tool::Crop) && !self.session.ocr_mode && self.drawing.mark_at(&self.marks, p).is_some() {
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
        // The hand everywhere, and any tool on the margin round the picture.
        if self.hand() || !self.on_picture(p) {
            if e.click_count == 2 {
                self.pan = None;
                let anchor = Some(self.local(e.position));
                return self.stage().toggle(&mut self.view, anchor);
            }
            return self.pan = Some(e.position);
        }
        if self.drawing.tools.active == Tool::Crop {
            (self.crop, self.crop_drag) = (Some((p, p)), true);
            return;
        }
        self.drawing.reach = 1. / self.stage().place(&self.view).scale;
        if self.drawing.edit_press(p, e.modifiers.shift, e.click_count) || (e.click_count == 2 && self.drawing.double_click(&mut self.marks, bounds, p)) {
            return;
        }
        let base = self.marks.base().clone();
        self.drawing.press(&mut self.marks, bounds, p, draw::mods(&e.modifiers), |p| {
            let (x, y) = (p[0].floor(), p[1].floor());
            (x >= 0. && y >= 0.).then(|| base.get_pixel_checked(x as u32, y as u32).map(|p| p.0)).flatten()
        });
    }

    pub(super) fn mouse_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let held = e.pressed_button == Some(MouseButton::Left);
        if let Some(bar) = self.bar {
            if held {
                let at = self.local(e.position);
                self.stage().bar_drag(&mut self.view, bar, at);
            } else {
                self.bar = None;
            }
            return cx.notify();
        }
        if let Some(last) = self.pan {
            if e.pressed_button.is_none() {
                self.pan = None;
            } else {
                self.stage().pan_by(&mut self.view, (f32::from(e.position.x - last.x), f32::from(e.position.y - last.y)));
                self.pan = Some(e.position);
            }
            return cx.notify();
        }
        let (p, bounds) = (self.at(e.position), self.bounds());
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
            match &mut self.crop {
                Some((_, b)) if held => *b = [p[0].clamp(0., bounds[2]), p[1].clamp(0., bounds[3])],
                _ => self.crop_drag = false,
            }
            return cx.notify();
        }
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
        if let Some(bar) = self.bar.take() {
            let at = self.local(e.position);
            return self.stage().bar_drag(&mut self.view, bar, at);
        }
        if self.pan.take().is_some() {
            return;
        }
        if std::mem::take(&mut self.crop_drag) {
            // A click without a drag keeps nothing to crop to.
            self.crop = self.crop.filter(|(a, b)| (a[0] - b[0]).abs() >= 1. && (a[1] - b[1]).abs() >= 1.);
            return;
        }
        let (p, bounds) = (self.at(e.position), self.bounds());
        if self.session.ocr_mode {
            return self.session.ocr.release(p);
        }
        self.drawing.release(&mut self.marks, bounds, p, draw::mods(&e.modifiers));
        self.take_cut();
    }

    /// A wheel notch zooms under the pointer, with Shift it pans sideways; a touchpad's two
    /// fingers pan, and zoom with Ctrl.
    pub(super) fn scroll(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let stage = self.stage();
        let anchor = Some(self.local(e.position));
        match e.delta {
            ScrollDelta::Lines(d) if e.modifiers.shift && !e.modifiers.control => stage.pan_by(&mut self.view, (d.y * 120., 0.)),
            ScrollDelta::Lines(d) if d.y == 0. && !e.modifiers.control => stage.pan_by(&mut self.view, (d.x * 120., 0.)),
            ScrollDelta::Lines(d) => stage.zoom_by(&mut self.view, 1.2f32.powf(d.y), anchor),
            // shortcut: gpui gives a touchpad's scroll in pixels only, with no notch count
            // beside it; 120 px stand for one notch.
            ScrollDelta::Pixels(d) if e.modifiers.control => stage.zoom_by(&mut self.view, 1.2f32.powf(f32::from(d.y) / 120.), anchor),
            ScrollDelta::Pixels(d) if e.modifiers.shift => stage.pan_by(&mut self.view, (f32::from(d.y), 0.)),
            ScrollDelta::Pixels(d) => stage.pan_by(&mut self.view, (f32::from(d.x), f32::from(d.y))),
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
        let floating = self.layout == Layout::Floating;
        let cursor = if self.pan.is_some() {
            CursorStyle::ClosedHand
        } else if self.session.ocr_mode && !self.space {
            if self.ocr_hover.is_some() { CursorStyle::IBeam } else { CursorStyle::Arrow }
        } else if self.hand() {
            if stage.can_pan(&view) { CursorStyle::OpenHand } else { CursorStyle::Arrow }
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
                            if phase == DispatchPhase::Bubble && over.is_hovered(window) {
                                e.update(cx, |e, cx| e.mouse_down(ev, window, cx));
                            }
                        });
                        let e = this.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                e.update(cx, |e, cx| e.mouse_move(ev, cx));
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
    fn a_right_click_off_a_mark_or_with_crop_copies_the_picture(cx: &mut gpui::TestAppContext) {
        use super::{super::menus::MenuKind, Editor, MouseButton, MouseDownEvent, Tool, ops, point, px};
        use image::RgbaImage;
        let dir = std::env::temp_dir().join(format!("unisic-edit-right-{}", std::process::id()));
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let (view, cx) = cx.add_window_view(|window, cx| Editor::new(RgbaImage::new(40, 30), None, window, cx));
        cx.update(|window, cx| {
            view.update(cx, |e, cx| {
                ops::insert(&mut e.marks, RgbaImage::new(10, 10), [20., 15.]);
                let mut right = |e: &mut Editor, tool, x: f32, y: f32| {
                    let place = e.stage().place(&e.view);
                    let position = point(px(e.frame.stage.x + place.origin.0 + x * place.scale), px(e.frame.stage.y + place.origin.1 + y * place.scale));
                    (e.drawing.tools.active, e.menu) = (tool, None);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
                    e.mouse_down(&MouseDownEvent { button: MouseButton::Right, position, modifiers: Default::default(), click_count: 1, first_mouse: false }, window, cx);
                    let copied = cx.read_from_clipboard().is_some_and(|c| c.entries().iter().any(|e| matches!(e, gpui::ClipboardEntry::Image(_))));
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
                assert_eq!(right(e, Tool::Select, 20., 15.), (None, copied));
            })
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
