// The frame around a region being recorded, after unisic/qml/RecordBorder.qml: a layer
// surface over the region's monitor that draws only outside the region, so no source
// records it, and takes input only on its badge.

use crate::session::{self, Session};
use gpui::{
    Animation, AnimationExt, AsyncApp, Bounds, ClickEvent, Context, Entity, FontWeight, Pixels, Render, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions, canvas, div, point, prelude::*, px, size,
};
use page_capture::region::{self, Place};
use std::{cell::Cell, rc::Rc, time::Duration};
use unisic_kit::{anim::AnimateExt, kit, theme::*};
use unisic_record::Phase;

pub struct Border {
    place: Place,
    /// Only the countdown number, in the middle of the screen: for a screen or window
    /// recording, which has no frame. Closed before the first frame, since it covers what is recorded.
    only: bool,
    /// The recorded window's logical size, for the countdown disc: RecordBorder.qml's countdownRef.
    reference: Option<[f32; 2]>,
    /// The badge's bounds, as last given to the compositor as the input region.
    input: Rc<Cell<Option<Bounds<Pixels>>>>,
}

pub async fn open(place: Place, only: bool, reference: Option<[f32; 2]>, session: Entity<Session>, cx: &mut AsyncApp) -> Result<WindowHandle<Border>, String> {
    unisic_shell::forceblur::note();
    let [x, y, w, h] = place.geometry.map(|v| v as f32);
    let display = cx.update(|cx| region::display_for(&place.screen, place.geometry, &cx.displays()));
    #[cfg(target_os = "linux")]
    let kind = {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        gpui::WindowKind::LayerShell(LayerShellOptions {
            // As the scrolling capture's overlay: KWin's blur forks skip a "dock".
            namespace: "dock".into(),
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            exclusive_zone: Some(px(-1.)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        })
    };
    #[cfg(not(target_os = "linux"))]
    let kind = gpui::WindowKind::PopUp;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))),
        kind,
        display_id: display.map(|d| d.id()),
        focus: false,
        show: true,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("app.unisic.UnisicGpui".into()),
        titlebar: None,
        ..Default::default()
    };
    let opened = cx.update(|cx| {
        cx.open_window(options, move |window, cx| {
            // Nothing until the badge is laid out: the frame must never eat a click.
            window.set_input_region(Some(&[]));
            #[cfg(windows)]
            page_capture::through::pass(window);
            cx.new(|cx| {
                cx.observe(&session, |_, _, cx| cx.notify()).detach();
                Border { place, only, reference, input: Default::default() }
            })
        })
    });
    opened.await.map_err(|e| e.to_string())
}

/// RecordBorder.qml's disc: 0.42 of the target's short side. A region's, or a window's
/// (`reference`, its stream size), is floored so a small one still reads; a whole screen's is capped.
fn disc(w: f32, h: f32, only: bool, reference: Option<[f32; 2]>) -> f32 {
    match (only, reference) {
        (true, Some([rw, rh])) if rw > 0. && rh > 0. => (0.42 * rw.min(rh)).max(40.),
        (true, _) => (0.42 * w.min(h)).min(220.),
        (false, _) => (0.42 * w.min(h)).max(40.),
    }
}

/// mm:ss, h:mm:ss from an hour on.
pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

fn badge_button(id: &'static str, icon: &'static str, label: &'static str) -> unisic_kit::anim::Animated<gpui::Stateful<gpui::Div>> {
    div()
        .id(id)
        .size(px(22.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover_fade(|d| d.bg(alpha(REC_BADGE_TEXT, 0.18)))
        .active(|d| d.bg(alpha(REC_BADGE_TEXT, 0.32)))
        .aria_label(label)
        .child(kit::icon(icon, 14.).text_color(rgb(REC_BADGE_TEXT)))
}

impl Render for Border {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [gx, gy, _, gh] = self.place.geometry;
        let counting = session::countdown(cx);
        let [x, y, w, h] = self.place.rect;
        let (x, y, w, h) = ((x - gx) as f32, (y - gy) as f32, w as f32, h as f32);
        let status = session::status(cx);
        let paused = status.is_some_and(|s| s.phase == Phase::Paused);
        let secs = status.map_or(0, |s| s.elapsed.as_secs());

        // Contrast, accent, contrast: 4 px in all, the innermost row touching the region.
        let frame = div()
            .absolute()
            .left(px(x - 4.))
            .top(px(y - 4.))
            .w(px(w + 8.))
            .h(px(h + 8.))
            .border_1()
            .border_color(RECORD_FRAME_CONTRAST)
            .child(
                div()
                    .size_full()
                    .border_2()
                    .border_color(rgb(ACCENT))
                    .child(div().size_full().border_1().border_color(RECORD_FRAME_CONTRAST)),
            );

        let dot = div().size(px(8.)).rounded_full().bg(rgb(REC_DOT));
        let dot = if paused {
            dot.into_any_element()
        } else {
            // 1 to 0.25 and back in 1.4 s.
            dot.with_animation("rec-dot", Animation::new(Duration::from_millis(1400)).repeat(), |d, t| {
                d.opacity(0.625 + 0.375 * (t * std::f32::consts::TAU).cos())
            })
            .into_any_element()
        };
        let input = self.input.clone();
        let badge = div()
            .flex_none()
            .relative()
            .h(px(28.))
            .px(px(7.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .bg(REC_BADGE_BG)
            .child(dot)
            .child(
                kit::txt(12.)
                    .font_weight(FontWeight::BOLD)
                    .whitespace_nowrap()
                    .text_color(rgb(REC_BADGE_TEXT))
                    .child(format!("{}  {}", if paused { "PAUSED" } else { "REC" }, clock(secs))),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(alpha(REC_BADGE_TEXT, 0.22)))
            .child(
                badge_button("rec-pause", if paused { "play" } else { "pause" }, if paused { "Resume recording" } else { "Pause recording" })
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| session::toggle_pause(cx))),
            )
            .child(badge_button("rec-stop", "stop", "Stop recording").on_click(cx.listener(|_, _: &ClickEvent, _, cx| session::stop(cx))))
            // Laid out over the badge, so its bounds are the badge's: the only place that takes clicks.
            .child(
                canvas(
                    move |bounds, window, _cx| {
                        if input.get() != Some(bounds) {
                            window.set_input_region(Some(&[bounds]));
                            // The poll starts with the badge, and reads where it is now.
                            #[cfg(windows)]
                            if input.get().is_none() {
                                let input = input.clone();
                                page_capture::through::watch(window, _cx, move || input.get().into_iter().collect());
                            }
                            input.set(Some(bounds));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        // Above the region, else below; with room in neither the badge stays away, as in the original.
        let badge_y = if y - 34. >= 0. {
            Some(y - 34.)
        } else if y + h + 34. <= gh as f32 {
            Some(y + h + 6.)
        } else {
            None
        };
        let badge_row = badge_y.map(|top| {
            // x = clamp(region x): the spacer gives way at the right edge.
            div().absolute().top(px(top)).left_0().right_0().flex().child(div().min_w_0().w(px(x.max(0.)))).child(badge)
        });
        let disc = disc(w, h, self.only, self.reference);
        let size = (disc * 0.62).max(24.);
        let number = (counting > 0).then(|| {
            div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).flex().items_center().justify_center().child(
                div().size(px(disc)).rounded_full().bg(COUNTDOWN_BG).border_2().border_color(rgb(ACCENT)).flex().items_center().justify_center().child(
                    kit::txt(size).font_weight(FontWeight::BOLD).text_color(rgb(COUNTDOWN_NUMBER)).child(counting.to_string()).with_animation(
                        // A new id for every number restarts the pulse: 1.4 times the size, settling in 320 ms.
                        ("rec-count", counting as usize),
                        Animation::new(Duration::from_millis(320)),
                        move |d, t| d.text_size(px(size * (1. + 0.4 * (1. - t).powi(3)))),
                    ),
                ),
            )
        });
        div()
            .size_full()
            .children((!self.only).then_some(frame))
            // The badge only once the recording runs: during the countdown nothing here takes a click.
            .children(badge_row.filter(|_| counting == 0 && !self.only))
            .children(number)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock() {
        assert_eq!(super::clock(0), "00:00");
        assert_eq!(super::clock(75), "01:15");
        assert_eq!(super::clock(3723), "1:02:03");
    }

    #[test]
    fn the_countdown_disc_follows_the_recorded_target() {
        use super::disc;
        assert_eq!(disc(2560., 1440., true, None), 220., "a whole screen is capped");
        assert!((disc(2560., 1440., true, Some([1000., 600.])) - 252.).abs() < 0.01, "a window is sized like a region of its size");
        assert_eq!(disc(2560., 1440., true, Some([50., 30.])), 40.);
        assert_eq!(disc(2560., 1440., true, Some([0., 0.])), 220.);
        assert_eq!(disc(80., 60., false, None), 40.);
    }
}
