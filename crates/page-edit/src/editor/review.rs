//! RedactReview: the Auto-redact list. The kinds of sensitive text the scan found, each
//! with a count and a switch, and under a kind that is on its findings one per row. It
//! hangs off the button that opened it and stays open over a press elsewhere: picking a
//! bar on the picture is part of reviewing. The window closes it (Escape, the button again).

use gpui::{AnyElement, App, Bounds, FontWeight, Pixels, ScrollHandle, Window, div, prelude::*, px};
use std::rc::Rc;
use unisic_annotate::ocr::Redaction;
use unisic_i18n::{tr, trn};
use unisic_kit::{kit::*, theme::*};

/// SensitiveText's kinds, the three people reach for first leading.
pub const KINDS: [&str; 7] = ["ip", "email", "number", "secret", "card", "iban", "mac"];
const KIND_H: f32 = 44.;
const FINDING_H: f32 = 36.;
const WIDTH: f32 = 360.;
const SWITCH_W: f32 = 50.;
// UFlyout: the gutter at the window's edges, the gap to the button, and the room under
// which a side is no longer worth staying on.
const MARGIN: f32 = 8.;
const GAP: f32 = 6.;
const MIN_ROOM: f32 = 80.;
const HINT: &str = "Switch on what to cover. A finding switched off stays visible in the saved image.";

pub fn kind_title(kind: &str) -> &'static str {
    match kind {
        "secret" => tr("Passwords and keys"),
        "email" => tr("E-mail addresses"),
        "iban" => tr("IBANs"),
        "card" => tr("Card numbers"),
        "mac" => tr("MAC addresses"),
        "ip" => tr("IP addresses"),
        _ => tr("Long numbers"),
    }
}

/// One finding's kind, as the shape list and a screen reader name it.
pub fn kind_name(kind: &str) -> &'static str {
    match kind {
        "secret" => tr("Password or key"),
        "email" => tr("E-mail"),
        "iban" => tr("IBAN"),
        "card" => tr("Card number"),
        "mac" => tr("MAC address"),
        "ip" => tr("IP address"),
        _ => tr("Long number"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// `on`: bars of this kind exist.
    Kind { kind: &'static str, found: usize, on: bool },
    Finding { kind: &'static str, group: u32, text: String, covered: bool },
}

/// The list: every kind in `KINDS`' order whatever was found, each followed by its findings.
/// `counts` is `sensitive_counts(&session.findings)`, `redactions` is `marks.redactions()`.
pub fn rows(counts: &[(String, usize)], redactions: &[Redaction]) -> Vec<Row> {
    let mut out = Vec::new();
    for kind in KINDS {
        let mine = || redactions.iter().filter(|r| r.kind == kind);
        let found = counts.iter().find(|c| c.0 == kind).map_or(0, |c| c.1);
        out.push(Row::Kind { kind, found, on: mine().next().is_some() });
        out.extend(mine().map(|r| Row::Finding { kind, group: r.group, text: r.text.clone(), covered: r.covered }));
    }
    out
}

pub fn count_text(found: usize) -> String {
    if found > 0 { trn("%n found", found as i64) } else { tr("None found").into() }
}

/// A kind's switch works to take its bars off, or to cover what a finished scan found.
pub fn kind_enabled(found: usize, on: bool, busy: bool) -> bool {
    on || (found > 0 && !busy)
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReviewEvent {
    Close,
    /// `session.auto_redact(marks, &[kind], width)` when on, `marks.remove_redactions(kind)` when off.
    Kind(&'static str, bool),
    /// `marks.set_redaction_covered(group, on)`.
    Finding(u32, bool),
    /// Close, then `session.start_ocr_pick`.
    SelectText,
}

/// Where the list goes, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub x: f32,
    pub width: f32,
    /// Its top edge under the button, or its bottom edge when `above`.
    pub edge: f32,
    /// The list scrolls past this.
    pub max_height: f32,
    pub above: bool,
}

/// UFlyout's rule for a list `want` tall on the button `anchor` (x, y, width, height): right
/// edges aligned and kept inside the window; under the button when it fits (over it for
/// `prefer_above`, the floating layout's bottom bar), else the side that fits, else the
/// roomier. `held` is the side it is on while open: it stays there until that side is of
/// no use, or until only the other one shows every row (the panel's button moves down
/// under a growing list).
pub fn place([ax, ay, aw, ah]: [f32; 4], (ww, wh): (f32, f32), want: f32, prefer_above: bool, held: Option<bool>) -> Placed {
    let room = |above: bool| if above { ay - GAP - MARGIN } else { wh - MARGIN - (ay + ah + GAP) };
    let above = match held {
        None => match (want <= room(false), want <= room(true)) {
            (true, true) => prefer_above,
            (below, above) if below != above => above,
            _ => room(true) > room(false),
        },
        Some(side) => {
            let need = want.min(MIN_ROOM);
            let side = if room(side) < need && room(!side) >= need && room(!side) > room(side) { !side } else { side };
            if want > room(side) && want <= room(!side) { !side } else { side }
        }
    };
    let width = WIDTH.min(ww - 2. * MARGIN).max(0.);
    Placed {
        x: (ax + aw - width).min(ww - width - MARGIN).max(MARGIN),
        width,
        edge: if above { ay - GAP } else { ay + ah + GAP },
        max_height: room(above).min(wh - 2. * MARGIN).max(0.),
        above,
    }
}

/// The open list: the button it hangs off and the side it is on.
pub struct Review {
    /// The button's box in the window; the window keeps it current while the list is open.
    pub anchor: Bounds<Pixels>,
    prefer_above: bool,
    above: Option<bool>,
    scroll: ScrollHandle,
}

impl Review {
    /// RedactReview.openFrom: `prefer_above` in the floating layout.
    pub fn open_from(anchor: Bounds<Pixels>, prefer_above: bool) -> Review {
        Review { anchor, prefer_above, above: None, scroll: ScrollHandle::new() }
    }
}

/// The list as a late child of the window's root (it places itself absolutely). `status`
/// is the session's, `busy` its `ocr_busy`.
pub fn render(
    review: &mut Review,
    counts: &[(String, usize)],
    redactions: &[Redaction],
    busy: bool,
    status: &str,
    window: &mut Window,
    on: impl Fn(ReviewEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on: Rc<dyn Fn(ReviewEvent, &mut Window, &mut App)> = Rc::new(on);
    let rows = rows(counts, redactions);
    let view = window.viewport_size();
    let (ww, wh) = (f32::from(view.width), f32::from(view.height));
    // QML's border lies inside the padding; gpui adds it outside.
    let pad = SPACING_M - 1.;
    let inner = WIDTH.min(ww - 2. * MARGIN) - 2. * SPACING_M;
    let line = (FONT_S * LINE_HEIGHT).ceil();
    let lines = |text: &str| (text_width(window, text, FONT_S, FontWeight::NORMAL, Some(FONT_FAMILY)) / inner.max(1.)).ceil().max(1.) * line;
    let status = if busy { tr("Recognizing…") } else { status };
    let head = 24. + if status.is_empty() { 0. } else { SPACING_XS + lines(status) } + if busy { 0. } else { SPACING_XS + lines(tr(HINT)) };
    let list: f32 = rows.iter().map(|r| if matches!(r, Row::Kind { .. }) { KIND_H } else { FINDING_H }).sum();
    let want = head + 34. + 2. * SPACING_S + list + 2. * SPACING_M;
    let a = review.anchor;
    let anchor = [a.origin.x, a.origin.y, a.size.width, a.size.height].map(f32::from);
    let placed = place(anchor, (ww, wh), want, review.prefer_above, review.above);
    review.above = Some(placed.above);

    let switch_for = |id: (&'static str, u32), checked: bool, enabled: bool, label: String, event: ReviewEvent| {
        let s = switch(id, checked).aria_label(label);
        if !enabled {
            return disabled(s, 1.);
        }
        let on = on.clone();
        s.on_click(move |_, window, cx| on(event.clone(), window, cx))
    };
    let row = |(i, r): (usize, &Row)| match r {
        Row::Kind { kind, found, on: is_on } => div()
            .h(px(KIND_H))
            .flex_none()
            .relative()
            .flex()
            .items_center()
            .when(i > 0, |d| d.child(div().absolute().top_0().left_0().right_0().h(px(1.)).bg(DIVIDER)))
            .child(
                txt(FONT_M)
                    .flex_1()
                    .min_w_0()
                    .mr(px(SPACING_S))
                    .truncate()
                    .text_color(if *found > 0 || *is_on { rgb(TEXT_PRIMARY) } else { TEXT_TERTIARY.rgba() })
                    .child(kind_title(kind)),
            )
            .when(!busy, |d| d.child(txt(FONT_S).flex_none().text_color(TEXT_SECONDARY).child(count_text(*found))))
            .child(div().w(px(SPACING_M)).flex_none())
            .child(switch_for(("redact-kind", i as u32), *is_on, kind_enabled(*found, *is_on, busy), kind_title(kind).into(), ReviewEvent::Kind(kind, !is_on))),
        Row::Finding { kind, group, text, covered } => div()
            .h(px(FINDING_H))
            .flex_none()
            .pl(px(SPACING_L))
            .flex()
            .items_center()
            .child(
                txt(FONT_S)
                    .flex_1()
                    .min_w_0()
                    .mr(px(SPACING_S + SPACING_M))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(if *covered { rgb(TEXT_PRIMARY) } else { TEXT_TERTIARY.rgba() })
                    .child(elide_middle(window, text, inner - SPACING_L - SPACING_S - SPACING_M - SWITCH_W, FONT_S, FontWeight::NORMAL, Some(FONT_FAMILY))),
            )
            .child(switch_for(("redact-finding", *group), *covered, true, format!("{}: {text}", kind_name(kind)), ReviewEvent::Finding(*group, !covered))),
    };
    let rows: Vec<_> = rows.iter().enumerate().map(row).collect();

    let (close, select) = (on.clone(), on.clone());
    let foot = button("redact-select-text", tr("Select text to cover…"), "select", Variant::Tonal, true).w_full();
    let foot = if busy { disabled(foot, 0.4) } else { foot.on_click(move |_, window, cx| select(ReviewEvent::SelectText, window, cx)) };
    let card = div()
        .id("redact-review")
        .occlude()
        .absolute()
        .left(px(placed.x))
        .w(px(placed.width))
        .max_h(px(placed.max_height))
        .p(px(pad))
        .flex()
        .flex_col()
        .gap(px(SPACING_S))
        .rounded(px(RADIUS_L))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(SPACING_XS))
                .child(
                    div()
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .child(txt(FONT_M).flex_1().min_w_0().mr(px(SPACING_S)).truncate().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).child(tr("Auto-redact")))
                        // shortcut: no "Close" hover tip, the kit's tip is laid out for a 40 px chip;
                        // give it one when the kit's tip takes its anchor's size.
                        .child(icon_button("redact-close", "close", 12., false).size(px(24.)).aria_label(tr("Close")).on_click(move |_, window, cx| close(ReviewEvent::Close, window, cx))),
                )
                .when(!status.is_empty(), |d| d.child(txt(FONT_S).text_color(TEXT_SECONDARY).child(status.to_owned())))
                .when(!busy, |d| d.child(txt(FONT_S).text_color(TEXT_TERTIARY).child(tr(HINT)))),
        )
        .child(div().id("redact-rows").flex_1().min_h_0().flex().flex_col().overflow_y_scroll().track_scroll(&review.scroll).children(rows))
        .child(foot);
    if placed.above { card.bottom(px(wh - placed.edge)) } else { card.top(px(placed.edge)) }.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redaction(group: u32, kind: &str, text: &str, covered: bool) -> Redaction {
        Redaction { group, kind: kind.into(), text: text.into(), covered }
    }

    #[test]
    fn kinds_keep_their_order_and_findings_follow_their_kind() {
        // The counts arrive in order of first appearance, the bars in stacking order.
        let counts = [("email".to_owned(), 2), ("secret".to_owned(), 1), ("ip".to_owned(), 3)];
        let bars = [redaction(2, "email", "b@c.example", false), redaction(1, "ip", "10.0.0.1", true), redaction(3, "email", "a@b.example", true)];
        let rows = rows(&counts, &bars);
        let kinds: Vec<_> = rows.iter().filter_map(|r| if let Row::Kind { kind, found, on } = r { Some((*kind, *found, *on)) } else { None }).collect();
        assert_eq!(kinds, [("ip", 3, true), ("email", 2, true), ("number", 0, false), ("secret", 1, false), ("card", 0, false), ("iban", 0, false), ("mac", 0, false)]);
        assert_eq!(rows[1], Row::Finding { kind: "ip", group: 1, text: "10.0.0.1".into(), covered: true });
        assert_eq!(rows[3], Row::Finding { kind: "email", group: 2, text: "b@c.example".into(), covered: false });
        assert_eq!(rows[4], Row::Finding { kind: "email", group: 3, text: "a@b.example".into(), covered: true });
        assert_eq!(rows.len(), 10);
        // Nothing found, nothing covered: the seven kinds all the same.
        assert_eq!(super::rows(&[], &[]).len(), 7);
    }

    #[test]
    fn counts_titles_and_the_switch_rule() {
        unisic_i18n::set_language("en");
        assert_eq!((count_text(0), count_text(1), count_text(12)), ("None found".into(), "1 found".into(), "12 found".into()));
        let titles = KINDS.map(kind_title);
        assert_eq!(titles, ["IP addresses", "E-mail addresses", "Long numbers", "Passwords and keys", "Card numbers", "IBANs", "MAC addresses"]);
        assert_eq!(KINDS.map(kind_name), ["IP address", "E-mail", "Long number", "Password or key", "Card number", "IBAN", "MAC address"]);
        // (found, on, busy)
        assert!(kind_enabled(2, false, false) && kind_enabled(0, true, false) && kind_enabled(0, true, true));
        assert!(!kind_enabled(0, false, false) && !kind_enabled(2, false, true));
    }

    #[test]
    fn the_list_hangs_off_its_button_inside_the_window() {
        let window = (1000., 700.);
        // A panel button near the top right: under it, right edges aligned.
        let p = place([800., 100., 150., 34.], window, 400., false, None);
        assert_eq!(p, Placed { x: 590., width: 360., edge: 140., max_height: 552., above: false });
        // The floating layout's bar at the bottom: over it, its bottom edge on the gap.
        let p = place([500., 640., 40., 40.], window, 400., true, None);
        assert_eq!((p.above, p.edge, p.max_height, p.x), (true, 634., 626., 180.));
        // Both sides fit: the preference decides.
        assert!(!place([500., 330., 40., 40.], window, 200., false, None).above);
        assert!(place([500., 330., 40., 40.], window, 200., true, None).above);
        // Neither fits: the roomier one, the list capped to it.
        let p = place([500., 400., 40., 40.], window, 600., false, None);
        assert_eq!((p.above, p.max_height), (true, 386.));
        // A button at the left edge and a narrow window: pulled inside, never wider than it.
        assert_eq!(place([10., 100., 40., 40.], window, 300., false, None).x, 8.);
        let p = place([10., 100., 40., 40.], (300., 700.), 300., false, None);
        assert_eq!((p.x, p.width), (8., 284.));
    }

    #[test]
    fn an_open_list_holds_its_side_while_that_is_usable() {
        let window = (1000., 700.);
        // Open below with 246 px of room: growing past it is no reason to jump while the
        // other side cannot show every row either...
        let below = [500., 400., 40., 40.];
        assert!(!place(below, window, 420., false, Some(false)).above);
        // ...but it moves when the other side shows them all,
        assert!(place(below, window, 380., false, Some(false)).above);
        // or when its own side is down to less than two rows.
        assert!(place([500., 600., 40., 40.], window, 600., false, Some(false)).above);
        // Held above with room to spare, though below would be the first choice now.
        assert!(place([500., 330., 40., 40.], window, 200., false, Some(true)).above);
    }
}
