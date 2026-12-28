// The grid of thumbnails History and Funic show, and the two dialogs their pages put up.
use crate::{
    anim::{Animated, appear},
    kit::*,
    theme::*,
};
use gpui::{
    AnchoredPositionMode, AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, FontWeight, KeyDownEvent, Rgba, Role, ScrollHandle,
    SharedString, Stateful, Window, anchored, deferred, div, linear_color_stop, linear_gradient, point, prelude::*, px, relative,
};
use std::rc::Rc;
use unisic_i18n::tr;

// Heights of the tile's two footer lines: 11 px monospace and 12 px sans at
// the 1.36 em line height set on the page root.
const NAME_LINE: f32 = 15.;
const META_LINE: f32 = 17.;

/// Where the tiles of a page `page_w` wide go.
#[derive(Clone, Copy)]
pub struct Grid {
    pub width: f32,
    pub cols: usize,
    pub cell: (f32, f32),
    pub thumb_h: f32,
}

impl Grid {
    pub fn new(page_w: f32) -> Grid {
        // Wider than the column by a tile's inset each side, so the thumbnails,
        // not their cells, line up with the header.
        let width = (page_w - 80.).max(0.) + 16.;
        let cols = ((width / 220.).floor() as usize).max(1);
        let cell_w = (width / cols as f32).floor();
        let thumb_h = ((cell_w - 16.) * 10. / 16.).round();
        Grid { width, cols, cell: (cell_w, thumb_h + NAME_LINE + META_LINE + 25.), thumb_h }
    }

    /// The row at the top of the view, and the rows to build of `count` tiles.
    // Only the rows in view and two either side are built, as GridView does: 500
    // tiles took 80 ms a frame in a debug build, so a wheel glide drew three frames.
    pub fn in_view(&self, scroll: &ScrollHandle, page_h: f32, count: usize) -> (usize, std::ops::Range<usize>) {
        let top = ((-f32::from(scroll.offset().y) + 4.) / self.cell.1).floor().max(0.) as usize;
        let last = (top + (page_h / self.cell.1).ceil() as usize + 3).min(count.div_ceil(self.cols));
        (top, top.saturating_sub(2).min(last)..last)
    }
}

/// Scrolls just far enough for the row of tile `at` to be whole, as GridView does.
pub fn reveal_tile(scroll: &ScrollHandle, at: usize, (cols, cell_h): (usize, f32)) {
    let view = f32::from(scroll.bounds().size.height);
    let top = (at / cols) as f32 * cell_h;
    let mut offset = scroll.offset();
    let scrolled = -f32::from(offset.y);
    if top < scrolled {
        offset.y = px(-top);
    } else if top + cell_h > scrolled + view {
        offset.y = px(-(top + cell_h - view));
    } else {
        return;
    }
    scroll.set_offset(offset);
}

/// What a tile shows under and around its thumbnail.
pub struct TileText {
    /// The tile's spoken identity: name, kind, time.
    pub spoken: String,
    pub name: String,
    pub ink: Rgba,
    pub meta: String,
    pub starred: bool,
}

/// One tile of the grid. `current` rings the keyboard's tile.
pub fn tile(id: usize, grid: Grid, text: TileText, thumb: impl IntoElement, selected: bool, current: bool, window: &Window) -> Div {
    let (w, h) = grid.cell;
    div().w(px(w)).h(px(h)).p(px(2.)).child(
        div()
            .id(("tile", id))
            .group("tile")
            .role(Role::ListItem)
            .aria_label(text.spoken)
            .when(text.starred, |d| d.aria_description(tr("Starred")))
            .aria_selected(selected)
            .size_full()
            // 6 px inside the card's 2 px ring, which only the keyboard's row shows.
            .p(px(4.))
            .border_2()
            .border_color(if current { alpha(ACCENT, 0.6) } else { alpha(ACCENT, 0.) })
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(px(10.))
            .when(selected, |d| d.bg(alpha(ACCENT, 0.10)))
            .child(thumb)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .h(px(NAME_LINE))
                            .line_height(px(NAME_LINE))
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .text_color(text.ink)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(elide_middle(window, &text.name, w - 16., 11., FontWeight::NORMAL, Some(FONT_MONO))),
                    )
                    .child(
                        div()
                            .h(px(META_LINE))
                            .line_height(px(META_LINE))
                            .text_size(px(FONT_S))
                            .text_color(TEXT_SECONDARY)
                            .truncate()
                            .child(text.meta),
                    ),
            ),
    )
}

/// The thumbnail's box. `glyph` shows until the picture is in, and for good without
/// one, centered on the part the action strip leaves free.
pub fn tile_box(id: usize, grid: Grid, glyph: &'static str, lit: bool) -> Stateful<Div> {
    div()
        .id(("thumb", id))
        .relative()
        .w_full()
        .h(px(grid.thumb_h))
        .rounded(px(8.))
        .bg(card_fill(rgb(BACKGROUND)))
        .border_1()
        .border_color(alpha(ACCENT, if lit { 0.45 } else { 0.12 }))
        .group_hover("tile", |s| s.border_color(alpha(ACCENT, 0.45)))
        .child(
            div()
                .absolute()
                .inset_0()
                .pb(px(38.))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph, 24.).text_color(TEXT_TERTIARY)),
        )
}

/// The selected tile's ring, over its thumbnail.
pub fn tile_ring() -> Div {
    div()
        .absolute()
        .top(px(-1.))
        .left(px(-1.))
        .right(px(-1.))
        .bottom(px(-1.))
        .rounded(px(8.))
        .border_2()
        .border_color(rgb(ACCENT))
}

/// The word between the check box and the star: what kind of file it is.
pub fn tile_badge(text: impl Into<SharedString>, grid: Grid) -> Div {
    div()
        .absolute()
        .left(px(33.))
        .top(px(7.))
        .max_w(px(grid.cell.0 - 16. - 34. - 38.))
        .h(px(18.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .bg(alpha(MEDIA_BASE, 0.72))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(MEDIA_TEXT))
        .child(div().truncate().child(text.into()))
}

pub fn tile_check(id: usize, selected: bool) -> Stateful<Div> {
    div()
        .id(("select", id))
        .role(Role::CheckBox)
        .absolute()
        .top(px(5.))
        .left(px(5.))
        .size(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .when(selected, |d| d.bg(rgb(ACCENT)).border_color(rgb(ACCENT)).child(icon("checkmark", 14.).text_color(rgb(TEXT_ON_ACCENT))))
        .when(!selected, |d| d.bg(alpha(MEDIA_BASE, 0.5)).border_color(alpha(MEDIA_TEXT, 0.6)))
        .cursor_pointer()
}

pub fn tile_star(id: usize, starred: bool) -> Stateful<Div> {
    div()
        .id(("star", id))
        .role(Role::CheckBox)
        .absolute()
        .top(px(5.))
        .right(px(5.))
        .size(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(alpha(MEDIA_BASE, 0.5))
        .cursor_pointer()
        .child(icon(if starred { "star-filled" } else { "star" }, 15.).text_color(rgb(if starred { ACCENT } else { MEDIA_TEXT })))
}

/// The strip of buttons along the thumbnail's bottom edge, faded while a batch is staged.
pub fn tile_strip(selecting: bool, buttons: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(38.))
        .when(selecting, |d| d.opacity(0.42))
        // QML's three-stop gradient, as two two-stop halves.
        .child(div().absolute().top_0().left_0().right_0().h(relative(0.45)).bg(linear_gradient(
            180.,
            linear_color_stop(alpha(MEDIA_BASE, 0.), 0.),
            linear_color_stop(alpha(MEDIA_BASE, 0.65), 1.),
        )))
        .child(div().absolute().bottom_0().left_0().right_0().h(relative(0.55)).rounded_b(px(7.)).bg(linear_gradient(
            180.,
            linear_color_stop(alpha(MEDIA_BASE, 0.65), 0.),
            linear_color_stop(alpha(MEDIA_BASE, 0.85), 1.),
        )))
        .child(div().absolute().inset_0().pt(px(6.)).flex().items_center().justify_center().gap(px(2.)).children(buttons))
}

/// The bar that stands in for the filters while tiles are selected.
pub fn selection_bar(said: String, actions: impl IntoIterator<Item = AnyElement>, cancel: AnyElement) -> Div {
    div().flex().child(
        div()
            .h(px(36.))
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(11.))
            .rounded(px(9.))
            .bg(control_fill(rgb(SURFACE)))
            .border_1()
            .border_color(alpha(ACCENT, 0.32))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(ACCENT)).child(said))
            .child(div().w(px(8.)).h(px(1.)))
            .children(actions)
            .child(div().w(px(1.)).h(px(18.)).bg(alpha(ACCENT, 0.18)))
            .child(cancel),
    )
}

/// What the grid says when it has no tiles, with a button under it or without.
pub fn empty_grid(glyph: &'static str, text: impl Into<SharedString>, action: Option<Animated<Stateful<Div>>>) -> Div {
    div().absolute().top(relative(0.28)).left_0().right_0().flex().justify_center().child(
        div()
            .w_full()
            .max_w(px(520.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.))
            .child(icon(glyph, 32.).text_color(TEXT_TERTIARY))
            .child(div().w_full().text_center().text_size(px(13.)).text_color(TEXT_SECONDARY).child(text.into()))
            .children(action),
    )
}

/// The question before something is deleted: `ok` runs `accept`; Cancel and a click
/// beside it run `close`.
pub fn confirm_dialog(
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    ok: impl Into<SharedString>,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    accept: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let vp = window.viewport_size();
    let close = Rc::new(close);
    let cancel = close.clone();
    let card = div()
        .id("confirm")
        .debug_selector(|| "confirm".into())
        .occlude()
        .on_click(|_, _, cx| cx.stop_propagation())
        .w(px(440f32.min(f32::from(vp.width) - 2. * SPACING_XL)))
        .p(px(SPACING_XL - 1.))
        .flex()
        .flex_col()
        .rounded(px(RADIUS_L))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(SPACING_M))
                .child(div().text_size(px(FONT_L)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).child(title.into()))
                .child(div().text_size(px(FONT_M)).text_color(TEXT_SECONDARY).child(text.into())),
        )
        .child(
            div()
                // Column spacing, the 6 px footer gap, column spacing.
                .mt(px(SPACING_M + SPACING_S + SPACING_M))
                .flex()
                .justify_end()
                .gap(px(SPACING_S))
                .child(button("confirm-cancel", tr("Cancel"), "", Variant::Ghost, true).on_click(move |e, window, cx| cancel(e, window, cx)))
                .child(button("confirm-ok", ok, "", Variant::Danger, true).on_click(move |e, window, cx| {
                    cx.stop_propagation();
                    accept(e, window, cx);
                })),
        );
    let scrim = div()
        .id("confirm-scrim")
        .w(vp.width)
        .h(vp.height)
        .flex()
        .items_center()
        .justify_center()
        .bg(MODAL_SCRIM)
        .line_height(relative(1.36))
        .occlude()
        .on_click(move |e, window, cx| close(e, window, cx))
        .child(card);
    // A Popup on the window overlay in QML, so it dims the header and rail too.
    deferred(
        anchored()
            .position_mode(AnchoredPositionMode::Window)
            .position(point(px(0.), px(0.)))
            .child(appear(scrim, "confirm-scrim", ANIM_MED, cx)),
    )
    .with_priority(2)
    .into_any_element()
}

/// The sheet over a page: a title, the part that scrolls, and the buttons. Tab goes
/// round its own stops; Escape and a click beside it `close` it.
pub fn sheet(
    title: impl Into<SharedString>,
    body: impl IntoElement,
    footer: impl IntoElement,
    (focus, scroll): (&FocusHandle, &ScrollHandle),
    page_h: f32,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let scope = focus.clone();
    let close = Rc::new(close);
    let (leave, escape) = (close.clone(), close.clone());
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("sheet-scrim")
                .absolute()
                .inset_0()
                .bg(alpha(MEDIA_BASE, 0.55))
                .occlude()
                .on_click(move |_: &ClickEvent, window, cx| close(window, cx)),
        )
        .child(
            div()
                .id("sheet")
                .occlude()
                .track_focus(focus)
                // Tab goes round the sheet's own stops and never out to the page behind.
                .capture_key_down(move |e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key != "tab" {
                        return;
                    }
                    cx.stop_propagation();
                    tab_within(&scope, e.keystroke.modifiers.shift, window, cx);
                })
                // Escape closes it like every other overlay. A focused field binds the
                // key to its own Leave, so that is caught on the way down.
                .capture_action(move |_: &crate::input::Leave, window, cx| leave(window, cx))
                .on_key_down(move |e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "escape" {
                        escape(window, cx);
                    }
                })
                .w(px(520.))
                // Grows with the content but never past the page; only the fields scroll.
                .max_h(px((page_h - 2. * SPACING_L).max(0.)))
                .flex()
                .flex_col()
                .py(px(SPACING_XL - 1.))
                .rounded(px(RADIUS_XL))
                .bg(rgb(SURFACE_HI))
                .border_1()
                .border_color(DIVIDER)
                .child(
                    div()
                        .flex_none()
                        .px(px(SPACING_XL - 1.))
                        .truncate()
                        .text_size(px(FONT_XL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(title.into()),
                )
                .child(
                    div()
                        .id("sheet-body")
                        .track_scroll(scroll)
                        .my(px(SPACING_M))
                        .px(px(SPACING_XL - 1.))
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(body),
                )
                .child(div().flex_none().px(px(SPACING_XL - 1.)).child(footer)),
        )
        .into_any_element()
}

/// An icon button with its tooltip, or its inert face when it does not apply. Inert, not
/// `disabled`: the click falls through to what lies under it.
pub fn small_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    name: &'static str,
    live: bool,
    run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = id.into();
    if !live {
        return icon_button_inert(id, glyph, 16.).size(px(30.)).into_any_element();
    }
    div()
        .id(ElementId::NamedChild(std::sync::Arc::new(id.clone()), "tip".into()))
        .tooltip(crate::feedback::tip(name))
        .child(icon_button(id, glyph, 16., false).size(px(30.)).aria_label(name).on_click(move |e, window, cx| {
            cx.stop_propagation();
            run(e, window, cx);
        }))
        .into_any_element()
}
