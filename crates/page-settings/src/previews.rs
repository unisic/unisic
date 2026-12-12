// The live previews of the Settings page, after unisic/qml/components: what they draw
// follows the settings, so a preview shows what the feature will do.

use gpui::{Animation, AnimationExt, Div, FontWeight, Window, div, linear_color_stop, linear_gradient, prelude::*, px};
use std::time::Duration;
use unisic_kit::{kit::*, theme::*};

// shortcut: the width of a card in the default 1060 px window; measure the slot once the window resizes.
pub const CARD: f32 = 655.;

/// ClipOsdPill's four tones.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Rec,
    Busy,
    Ok,
    Error,
}

struct Pill {
    tone: Tone,
    title: &'static str,
    detail: &'static str,
}

const PILLS: [Pill; 3] = [
    Pill { tone: Tone::Rec, title: "Instant replay on", detail: "Keeping the last 5 min" },
    Pill { tone: Tone::Busy, title: "Saving clip…", detail: "" },
    Pill { tone: Tone::Ok, title: "Clip saved", detail: "Unisic_Replay_2026-05-14_21-08-33_Hades II.mp4" },
];

// What a pill adds around its texts: the padding, the 18 px icon and the gap.
const PILL_CHROME: f32 = 3. * SPACING_M + 18.;

fn pill(p: &Pill, look: &str, max: f32, window: &Window) -> Div {
    osd_pill(p.tone, p.title.into(), p.detail, look, max, window)
}

/// ClipOsdPill in `look` ("pill", "compact", "dot", "tinted"), at most `max` wide: the
/// preview here and the indicator on the screen are this one drawing.
pub fn osd_pill(kind: Tone, title: gpui::SharedString, detail: &str, look: &str, max: f32, window: &Window) -> Div {
    struct P<'a> {
        tone: Tone,
        title: gpui::SharedString,
        detail: &'a str,
    }
    let p = &P { tone: kind, title, detail };
    let tone = match p.tone {
        Tone::Rec => rgb(REC_DOT),
        Tone::Busy => rgb(ACCENT),
        Tone::Ok => rgb(SUCCESS),
        Tone::Error => rgb(DANGER),
    };
    let tinted = look == "tinted";
    let mark = match p.tone {
        Tone::Ok => icon("checkmark", 18.).text_color(tone).into_any_element(),
        Tone::Error => icon("close", 18.).text_color(tone).into_any_element(),
        _ => {
            let dot = div().size(px(10.)).rounded_full().bg(tone);
            let dot = if p.tone == Tone::Busy {
                // 450 ms down to a quarter and 450 ms back.
                let pulse = Animation::new(Duration::from_millis(900)).repeat();
                dot.with_animation("saving", pulse, |d, t| d.opacity(1. - 0.75 * (1. - (2. * t - 1.).abs()))).into_any_element()
            } else {
                dot.into_any_element()
            };
            div().size(px(18.)).flex().items_center().justify_center().child(dot).into_any_element()
        }
    };
    let text_max = max - PILL_CHROME;
    let detail = (!p.detail.is_empty() && look != "compact").then(|| {
        let shown = elide_middle(window, p.detail, text_max, FONT_S, FontWeight::NORMAL, None);
        div().text_size(px(FONT_S)).text_color(alpha(REC_BADGE_TEXT, 0.75)).child(shown)
    });
    let texts = div()
        .flex()
        .flex_col()
        .max_w(px(text_max))
        .child(
            div()
                .text_size(px(FONT_M))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if tinted { tone } else { rgb(REC_BADGE_TEXT) })
                .truncate()
                .child(p.title.clone()),
        )
        .children(detail);
    // The height is the row's (two lines of text at most) plus the padding.
    let h = if look == "dot" { 18. } else { line_height(FONT_M) + if p.detail.is_empty() || look == "compact" { 0. } else { line_height(FONT_S) } } + 2. * SPACING_S + 4.;
    div()
        .h(px(h))
        .when(look == "dot", |d| d.w(px(h)))
        .when(look != "dot", |d| d.px(px(SPACING_M)).max_w(px(max)))
        .rounded_full()
        .bg(REC_BADGE_BG)
        .border(px(if tinted { 2. } else { 1. }))
        .border_color(if tinted { tone } else { alpha(REC_BADGE_TEXT, 0.18) })
        .flex()
        .items_center()
        .justify_center()
        .gap(px(SPACING_M))
        .child(mark)
        .when(look != "dot", |d| d.child(texts))
}

// Qt's line height for the UI font: about 1.36 of the pixel size, rounded up.
fn line_height(size: f32) -> f32 {
    (size * 1.36).ceil()
}

/// How wide a pill is in `look` when it may take `max`, and the least that shows its whole title.
fn pill_widths(p: &Pill, look: &str, max: f32, window: &Window) -> (f32, f32) {
    if look == "dot" {
        let h = 18. + 2. * SPACING_S + 4.;
        return (h, h);
    }
    let title = text_width(window, p.title, FONT_M, FontWeight::SEMIBOLD, None);
    let detail = if look == "compact" { 0. } else { text_width(window, p.detail, FONT_S, FontWeight::NORMAL, None) };
    (max.min(title.max(detail).min(max - PILL_CHROME) + PILL_CHROME), title + PILL_CHROME)
}

/// ClipStatusDotMark: a dark ring around the red, so it reads on a bright scene and a dark one.
pub fn status_dot() -> Div {
    div()
        .size(px(16.))
        .rounded_full()
        .bg(REC_BADGE_BG)
        .border_1()
        .border_color(alpha(REC_BADGE_TEXT, 0.18))
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(px(8.)).rounded_full().bg(rgb(REC_DOT)))
}

/// ClipOsdPreview: the indicator in its three states on a mock scene, "" for no pills,
/// and the status dot in `dot_corner` ("" while it is off).
pub fn clip_osd(look: &str, dot_corner: &str, window: &Window) -> Div {
    let each = CARD - 2. * SPACING_M;
    let max = each.min(420.);
    let (w1, _) = pill_widths(&PILLS[0], look, max, window);
    let (w2, _) = pill_widths(&PILLS[1], look, max, window);
    let (_, fit3) = pill_widths(&PILLS[2], look, max, window);
    // One row when the three titles fit whole (the file name gives way), else stacked.
    let in_row = w1 + w2 + fit3 + 2. * SPACING_M <= each;
    let third = if in_row { max.min(each - w1 - w2 - 2. * SPACING_M) } else { max };
    let pills = div()
        .flex()
        .when(!in_row, |d| d.flex_col())
        .items_center()
        .justify_center()
        .gap(px(SPACING_M))
        .child(pill(&PILLS[0], look, max, window))
        .child(pill(&PILLS[1], look, max, window))
        .child(pill(&PILLS[2], look, third, window));
    let dot = status_dot()
        .absolute()
        .when(dot_corner.ends_with("left"), |d| d.left(px(10.)))
        .when(!dot_corner.ends_with("left"), |d| d.right(px(10.)))
        .when(dot_corner.starts_with("top"), |d| d.top(px(10.)))
        .when(!dot_corner.starts_with("top"), |d| d.bottom(px(10.)));
    div()
        .relative()
        .w_full()
        .min_h(px(132.))
        .py(px(SPACING_L))
        .rounded(px(RADIUS_M))
        // A game-like scene: the pill must hold up on a dark, busy picture.
        .bg(linear_gradient(180., linear_color_stop(alpha(TERTIARY, 0.30), 0.), linear_color_stop(alpha(SECONDARY, 0.16), 1.)))
        .border_1()
        .border_color(DIVIDER)
        .flex()
        .items_center()
        .justify_center()
        .when(!look.is_empty(), |d| d.child(pills))
        .when(!dot_corner.is_empty(), |d| d.child(dot))
}
