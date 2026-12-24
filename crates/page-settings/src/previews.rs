// The live previews of the Settings page, after unisic/qml/components: what they draw
// follows the settings, so a preview shows what the feature will do.

use gpui::{AnimationExt, Div, FontWeight, Window, div, linear_color_stop, linear_gradient, prelude::*, px};
use unisic_i18n::{arg, trc};
use unisic_kit::{kit::*, theme::*};

// shortcut: the width of a card in the default 1060 px window; measure the slot once the window resizes.
pub const CARD: f32 = 655.;

/// The width a preview has in the window: CARD, less where the pane is narrower.
pub fn card_width(window: &Window) -> f32 {
    // What the sidebar, the category list and the gaps around the pane take.
    CARD.min(f32::from(window.viewport_size().width) - 380.)
}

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
    detail: String,
}

fn pills(replay_secs: i32) -> [Pill; 3] {
    let kept = arg(trc("AppContext", "Keeping the last %1"), &[&arg(trc("AppContext", "%1 s"), &[&replay_secs])]);
    [
        Pill { tone: Tone::Rec, title: trc("AppContext", "Instant replay on"), detail: kept },
        Pill { tone: Tone::Busy, title: trc("AppContext", "Saving clip…"), detail: String::new() },
        Pill { tone: Tone::Ok, title: trc("AppContext", "Clip saved"), detail: "Unisic_Replay_2026-05-14_21-08-33_Hades II.mp4".into() },
    ]
}

// What a pill adds around its texts: the padding, the 18 px icon and the gap.
const PILL_CHROME: f32 = 3. * SPACING_M + 18.;

fn pill(p: &Pill, look: &str, max: f32, window: &Window) -> Div {
    osd_pill(p.tone, p.title.into(), &p.detail, look, max, window)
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
                dot.with_animation("saving", unisic_kit::anim::pulse(900), |d, t| d.opacity(1. - 0.75 * (1. - (2. * t - 1.).abs()))).into_any_element()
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
    let detail = if look == "compact" { 0. } else { text_width(window, &p.detail, FONT_S, FontWeight::NORMAL, None) };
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
pub fn clip_osd(look: &str, dot_corner: &str, replay_secs: i32, window: &Window) -> Div {
    let each = card_width(window) - 2. * SPACING_M;
    let max = each.min(420.);
    let pills = pills(replay_secs);
    let (w1, _) = pill_widths(&pills[0], look, max, window);
    let (w2, _) = pill_widths(&pills[1], look, max, window);
    let (_, fit3) = pill_widths(&pills[2], look, max, window);
    // One row when the three titles fit whole (the file name gives way), else stacked.
    let in_row = w1 + w2 + fit3 + 2. * SPACING_M <= each;
    let third = if in_row { max.min(each - w1 - w2 - 2. * SPACING_M) } else { max };
    let row = div()
        .flex()
        .when(!in_row, |d| d.flex_col())
        .items_center()
        .justify_center()
        .gap(px(SPACING_M))
        .child(pill(&pills[0], look, max, window))
        .child(pill(&pills[1], look, max, window))
        .child(pill(&pills[2], look, third, window));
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
        .bg(card_fill(rgb(BACKGROUND_DEEP)))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(RADIUS_M))
                .bg(linear_gradient(180., linear_color_stop(alpha(TERTIARY, 0.30), 0.), linear_color_stop(alpha(SECONDARY, 0.16), 1.))),
        )
        .border_1()
        .border_color(DIVIDER)
        .flex()
        .items_center()
        .justify_center()
        .when(!look.is_empty(), |d| d.child(row))
        .when(!dot_corner.is_empty(), |d| d.child(dot))
}

/// UOverlayPreview's modes: the purpose, its icon and its name on the badge.
pub const MODES: [(u32, &str, &str); 5] = [
    (MODE_SHOT, "region", "Screenshot"),
    (MODE_MEASURE, "measure", "Measure"),
    (MODE_OCR, "ocr", "Read text"),
    (MODE_GIF, "gif", "Record GIF"),
    (MODE_VIDEO, "media-record", "Record video"),
];

// The four tools the mock toolbar shows (select, pen, smart eraser, magnifier): the
// catalog's icon and the line icon the "custom" style swaps in. Select has no line icon.
const BAR_TOOLS: [(&str, &str); 4] =
    [("select-rectangular", "select-rectangular"), ("draw-freehand", "line-pen"), ("draw-eraser", "line-eraser"), ("magnify", "line-magnify")];

/// What of the settings the overlay preview draws.
pub struct Overlay {
    pub mode: usize,
    pub badge: bool,
    /// "badge" or "icon".
    pub style: String,
    pub guides: bool,
    pub loupe: bool,
    /// overlayToolbarPosition: "follow", or an edge such as "top-left".
    pub toolbar: String,
    pub icon_size: i32,
    pub custom_icons: bool,
}

/// The selection of the mock scene `w` by `h`: narrower and to the left when the mode
/// is shown as a glyph, which needs the room beside it.
fn selection(o: &Overlay, w: f32, h: f32) -> (f32, f32, f32, f32) {
    if o.badge && o.style == "icon" {
        ((w * 0.12).round(), (h * 0.26).round(), (w * 0.36).round(), (h * 0.46).round())
    } else {
        ((w * 0.18).round(), (h * 0.26).round(), (w * 0.52).round(), (h * 0.46).round())
    }
}

/// Where the toolbar of size `bar` sits (bar.placeX and placeY).
fn toolbar_at(o: &Overlay, (sx, sy, sw, sh): (f32, f32, f32, f32), (w, h): (f32, f32), (bw, bh): (f32, f32)) -> (f32, f32) {
    const M: f32 = 6.;
    let clamp_x = |v: f32| v.min(w - bw - M).max(M);
    let clamp_y = |v: f32| v.min(h - bh - M).max(M);
    let pos = o.toolbar.as_str();
    let x = if pos == "follow" {
        clamp_x(sx + sw / 2. - bw / 2.)
    } else if pos.contains("left") {
        clamp_x(M)
    } else if pos.contains("right") {
        clamp_x(w - bw - M)
    } else {
        clamp_x(w / 2. - bw / 2.)
    };
    let y = if pos == "follow" {
        let below = sy + sh + M;
        if below + bh <= h - M { below } else { clamp_y(sy - bh - M) }
    } else if pos.contains("top") {
        clamp_y(M + if o.badge { 20. } else { 0. })
    } else if pos.contains("bottom") {
        clamp_y(h - bh - M)
    } else {
        clamp_y(h / 2. - bh / 2.)
    };
    (x.round(), y.round())
}

/// The mock toolbar's size in a scene `w` wide: four 40 px chips.
fn bar_size(w: f32) -> (f32, f32) {
    ((4. * 40. + 3. * 5. + 24f32).min(w - 12.), 54.)
}

/// What the toolbar icons are drawn at: an odd size snaps to the even step, and one off
/// the slider falls back to 24.
fn icon_px(stored: i32) -> f32 {
    if (16..=26).contains(&stored) { ((stored as f32) / 2.).round() * 2. } else { 24. }
}

/// Which mode indicator is drawn: the badge, the glyph, or neither with the badge off.
fn indicator(o: &Overlay) -> (bool, bool) {
    let glyph = o.badge && o.style == "icon";
    (o.badge && !glyph, glyph)
}

/// UModeGlyph's box in a `w` by `h` scene: left, top and side.
fn glyph_box(w: f32, h: f32) -> (f32, f32, f32) {
    let side = (w.min(h) * 0.26).round();
    (((w - side) / 2.).round(), ((h - side) / 2.).round(), side)
}

/// The smoke test's overlay preview step, past its mode entries: every toolbar position
/// on the original's 400 by 200 mock screen, the icon sizes, and the two indicators.
pub fn overlay_check() -> String {
    let (w, h) = (400., 200.);
    let look = |toolbar: &str, icon_size: i32, badge: bool, style: &str| Overlay {
        mode: 0,
        badge,
        style: style.into(),
        guides: true,
        loupe: true,
        toolbar: toolbar.into(),
        icon_size,
        custom_icons: false,
    };
    const POSITIONS: [&str; 10] =
        ["follow", "top-left", "top-center", "top-right", "middle-left", "middle-center", "middle-right", "bottom-left", "bottom-center", "bottom-right"];
    let bar = bar_size(w);
    for pos in POSITIONS {
        let o = look(pos, 24, true, "badge");
        let (x, y) = toolbar_at(&o, selection(&o, w, h), (w, h), bar);
        if x < 0. || y < 0. || x + bar.0 > w || y + bar.1 > h {
            return format!("FAIL ('{pos}' puts the toolbar at {x},{y} outside the screen)");
        }
    }
    for (stored, shown) in [(16, 16.), (24, 24.), (26, 26.), (19, 20.), (7, 24.), (40, 24.)] {
        let drawn = icon_px(stored);
        if drawn != shown {
            return format!("FAIL (icon size {stored} draws {drawn} px, expected {shown})");
        }
    }
    for style in ["badge", "icon"] {
        let o = look("follow", 24, true, style);
        let want_icon = style == "icon";
        let (badge, glyph) = indicator(&o);
        if badge == want_icon || glyph != want_icon {
            return format!("FAIL ('{style}' draws badge={badge} icon={glyph})");
        }
        if !want_icon {
            continue;
        }
        let (sx, sy, sw, sh) = selection(&o, w, h);
        let (gx, gy, side) = glyph_box(w, h);
        let meets = sx < gx + side && gx < sx + sw && sy < gy + side && gy < sy + sh;
        let holds = sx <= gx && sy <= gy && gx + side <= sx + sw && gy + side <= sy + sh;
        if !meets || holds {
            return format!("FAIL (the mock selection {} the glyph instead of cutting it)", if meets { "swallows" } else { "misses" });
        }
    }
    if indicator(&look("follow", 24, false, "icon")) != (false, false) {
        return "FAIL (the mode indicator survives its own switch)".into();
    }
    format!("PASS (5 modes, {} toolbar positions on screen, 6 icon sizes, 2 indicator styles)", POSITIONS.len())
}

/// UOverlayPreview: a mock screen with the capture overlay as the settings have it.
pub fn overlay(o: &Overlay, window: &Window) -> Div {
    // Inside the border.
    let (w, h) = (card_width(window) - 2., (card_width(window) * 0.5).round() - 2.);
    let sel @ (sx, sy, sw, sh) = selection(o, w, h);
    let (tint, glyph, name) = MODES[o.mode.min(MODES.len() - 1)];
    let name = trc("UOverlayPreview", name);
    let frame = if o.badge { tint } else { ACCENT };
    let at = |x: f32, y: f32, w: f32, h: f32| div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
    // The four bands around the selection: the dim, and the cut of the mode glyph.
    let bands = [(0., 0., w, sy), (0., sy + sh, w, h - sy - sh), (0., sy, sx, sh), (sx + sw, sy, w - sx - sw, sh)];
    let lines = (0..7).map(|i| {
        let x = (w * (0.06 + 0.13 * (i % 4) as f32)).round();
        let line_h = (h * 0.035).round().max(3.);
        at(x, (h * (0.12 + 0.16 * (i % 5) as f32)).round(), (w * if i % 3 == 0 { 0.22 } else { 0.14 }).round(), line_h)
            .rounded_full()
            .bg(if x < w / 2. { alpha(MEDIA_BASE, 0.22) } else { alpha(MEDIA_TEXT, 0.22) })
    });
    let handles = [(0., 0.), (0.5, 0.), (1., 0.), (0., 0.5), (1., 0.5), (0., 1.), (0.5, 1.), (1., 1.)]
        .map(|(fx, fy)| at(sx + fx * sw - 3., sy + fy * sh - 3., 6., 6.).rounded(px(1.)).bg(rgb(frame)));
    let size = format!("{} × {}", (sw * 4.).round(), (sh * 4.).round());
    let size_w = text_width(window, &size, 8., FontWeight::NORMAL, Some(FONT_MONO)) + 10.;
    let loupe = o.loupe.then(|| {
        at((w - 34.).min(sx + sw + 6.), (h - 34.).min(sy + sh + 6.), 30., 30.)
            .rounded(px(3.))
            .bg(REC_BADGE_BG)
            .border_1()
            .border_color(alpha(MEDIA_TEXT, 0.35))
            .flex()
            .flex_wrap()
            .content_center()
            .justify_center()
            // Four cells of 5 px and three 1 px gaps, inside the border.
            .px(px(2.5))
            .gap(px(1.))
            .children((0..16).map(|i| div().size(px(5.)).bg(if i == 5 { rgb(ACCENT) } else { alpha(MEDIA_TEXT, 0.18 + 0.04 * (i % 5) as f32) })))
    });
    let icon_size = icon_px(o.icon_size);
    let chips = BAR_TOOLS.iter().enumerate().map(|(i, (plain, line))| {
        let on = i == 0;
        div()
            .size(px(40.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_M))
            .when(on, |d| d.bg(rgb(ACCENT)))
            .child(icon(if o.custom_icons { line } else { plain }, icon_size).text_color(rgb(if on { TEXT_ON_ACCENT } else { TEXT_PRIMARY })))
    });
    let bar = bar_size(w);
    let (bx, by) = toolbar_at(o, sel, (w, h), bar);
    let toolbar = at(bx, by, bar.0, bar.1)
        .rounded(px(27.))
        .bg(linear_gradient(180., linear_color_stop(lighter(PRIMARY, 1.25), 0.), linear_color_stop(rgb(PRIMARY), 1.)))
        .opacity(0.97)
        .border_1()
        .border_color(DIVIDER)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .children(chips);
    let (as_badge, as_glyph) = indicator(o);
    let badge_w = text_width(window, name, 10., FontWeight::BOLD, None) + 11. + 4. + 16.;
    let ring = |inset: f32, width: f32, color: gpui::Rgba| {
        div().absolute().inset(px(inset)).rounded(px((RADIUS_M - inset).max(0.))).border(px(width)).border_color(color)
    };
    // UModeGlyph: one big glyph in the middle, cut out where the selection is.
    let (gx, gy, box_size) = glyph_box(w, h);
    let glyphs = bands.map(|(x, y, bw, bh)| {
        at(x, y, bw.max(0.), bh.max(0.))
            .overflow_hidden()
            .opacity(0.35)
            .child(icon(glyph, box_size).absolute().left(px(gx - x)).top(px(gy - y)).text_color(rgb(tint)))
    });
    div()
        .relative()
        .w(px(w + 2.))
        .h(px(h + 2.))
        .rounded(px(RADIUS_M))
        .overflow_hidden()
        .bg(rgb(MEDIA_BASE))
        .border_1()
        .border_color(DIVIDER)
        // A screen half light and half dark, with some lines of "content" on it.
        .child(at(0., 0., w / 2., h).bg(alpha(MEDIA_TEXT, 0.72)))
        .child(at(w / 2., 0., w / 2., h).bg(alpha(MEDIA_TEXT, 0.3)))
        .children(lines)
        .children(bands.map(|(x, y, bw, bh)| at(x, y, bw, bh).bg(alpha(PRIMARY, 150. / 255.))))
        .when(o.guides, |d| {
            d.child(at(sx + sw, 0., 1., h).bg(alpha(ACCENT, 0.45))).child(at(0., sy + sh, w, 1.).bg(alpha(ACCENT, 0.45)))
        })
        .child(at(sx, sy, sw, sh).border_2().border_color(rgb(frame)))
        .children(handles)
        .child(
            at(sx, (sy - 14. - 4.).max(2.), size_w, 14.)
                .rounded_full()
                .bg(REC_BADGE_BG)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(8.))
                .font_family(FONT_MONO)
                .text_color(rgb(REC_BADGE_TEXT))
                .child(size),
        )
        .children(loupe)
        .child(toolbar)
        .when(o.badge, |d| d.child(ring(0., 1., RECORD_FRAME_CONTRAST.rgba())).child(ring(1., 3., rgb(tint))).child(ring(4., 1., RECORD_FRAME_CONTRAST.rgba())))
        .when(as_glyph, |d| d.children(glyphs))
        .when(as_badge, |d| {
            d.child(
                at(((w - badge_w) / 2.).round(), 8., badge_w, 20.)
                    .rounded_full()
                    .bg(REC_BADGE_BG)
                    .border_1()
                    .border_color(rgb(tint))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .child(icon(glyph, 11.).text_color(rgb(tint)))
                    .child(div().text_size(px(10.)).font_weight(FontWeight::BOLD).text_color(rgb(REC_BADGE_TEXT)).child(name)),
            )
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_overlay_preview_check_passes() {
        assert_eq!(super::overlay_check(), "PASS (5 modes, 10 toolbar positions on screen, 6 icon sizes, 2 indicator styles)");
    }

    use super::*;

    fn look(toolbar: &str, badge: bool, style: &str) -> Overlay {
        Overlay { mode: 0, badge, style: style.into(), guides: true, loupe: true, toolbar: toolbar.into(), icon_size: 24, custom_icons: false }
    }

    #[test]
    fn the_mock_toolbar_sits_where_the_setting_says() {
        let (scene, bar) = ((600., 300.), (199., 54.));
        let place = |o: &Overlay| toolbar_at(o, selection(o, scene.0, scene.1), scene, bar);
        assert_eq!(selection(&look("follow", false, "badge"), 600., 300.), (108., 78., 312., 138.));
        assert_eq!(place(&look("follow", false, "badge")), (165., 222.), "under the selection, centred on it");
        // A scene too low to fit it underneath: above the selection, kept on the scene.
        let low = Overlay { toolbar: "follow".into(), ..look("", false, "badge") };
        assert_eq!(toolbar_at(&low, (108., 60., 312., 138.), (600., 240.), bar), (165., 6.));
        assert_eq!(place(&look("top-left", false, "badge")), (6., 6.));
        assert_eq!(place(&look("top", true, "badge")), (201., 26.), "under the mode badge");
        assert_eq!(place(&look("bottom-right", true, "badge")), (395., 240.));
        assert_eq!(place(&look("left", false, "badge")), (6., 123.));
        assert_eq!(selection(&look("follow", true, "icon"), 600., 300.), (72., 78., 216., 138.), "room for the glyph");
    }
}
