// History, after unisic/qml/pages/HistoryPage.qml: a grid of past captures with
// kind filters, a selection bar and two confirmations. The captures come from the
// shared history; stars, selection and the dialogs are local state only.
use unisic_kit::{kit::*, theme::*};
use gpui::{
    AnchoredPositionMode, AnyElement, ClickEvent, Context, Div, ElementId, Entity, FontWeight, ScrollHandle,
    SharedString, Stateful, Window, anchored, deferred, div,
    linear_color_stop, linear_gradient, point, prelude::*, px, relative, retain_all, rgb,
};
use std::{path::Path, sync::Arc};
use unisic_history::label;

/// Keeps `history` equal to the list on disk: loads it now, and again whenever the file
/// changes, so a capture the command line took shows without a restart.
pub fn follow(history: Entity<Vec<unisic_history::Entry>>, cx: &mut gpui::App) {
    cx.spawn(async move |cx| {
        let mut seen = None;
        loop {
            let loaded = cx
                .background_spawn(async move {
                    let store = unisic_history::Store::default_location()?;
                    // The time first: a write between the two is then picked up next round.
                    let at = store.modified();
                    if at == seen {
                        return Ok(None);
                    }
                    // load() tidies the file, which moves the time once more.
                    store.load().map(|list| Some((list, at)))
                })
                .await;
            match loaded {
                Ok(Some((list, at))) => {
                    seen = at;
                    history.update(cx, |shown, cx| {
                        if *shown != list {
                            *shown = list;
                            cx.notify();
                        }
                    });
                }
                Ok(None) => {}
                Err(e) => eprintln!("unisic-gpui: capture history: {e}"),
            }
            // shortcut: one stat a second, a file watcher if that ever shows in a profile.
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
        }
    })
    .detach();
}

// Flip to see the page with no history at all; else the samples fill it until the
// first real capture, as their made-up dates would not sort among real ones.
const SHOW_EMPTY: bool = false;

// (label, HistoryFilterModel.kindFilter). Clips and Sessions are recordings
// told apart by the entry's origin.
const KINDS: [(&str, &str); 6] = [
    ("All", ""),
    ("Images", "image"),
    ("GIFs", "gif"),
    ("Recordings", "video"),
    ("Clips", "replay"),
    ("Sessions", "session"),
];

// Heights of the tile's two footer lines: 11 px monospace and 12 px sans at
// the 1.36 em line height set on the page root.
const NAME_LINE: f32 = 15.;
const META_LINE: f32 = 17.;

#[derive(Clone)]
struct Entry {
    kind: &'static str,
    category: &'static str,
    file: SharedString,
    url: SharedString,
    group: SharedString,
    time: SharedString,
    dims: SharedString,
    size: SharedString,
    thumb: Option<Arc<Path>>,
    favorite: bool,
    selected: bool,
}

impl Entry {
    /// A capture from the history, its texts worded for `now`.
    fn real(e: &unisic_history::Entry, now: &label::Zoned) -> Self {
        let kind = match e.kind.as_str() {
            "gif" => "gif",
            "video" => "video",
            _ => "image",
        };
        Self {
            kind,
            category: kind,
            file: e.file.file_name().unwrap_or_default().to_string_lossy().into_owned().into(),
            url: SharedString::default(),
            group: label::date_group(e.time, now).into(),
            time: label::tile_time(e.time, now).into(),
            dims: if kind == "image" { format!("{}×{}", e.width, e.height).into() } else { SharedString::default() },
            size: label::size_text(e.size).into(),
            thumb: e.thumb.as_deref().map(Into::into),
            favorite: false,
            selected: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
const fn entry(
    kind: &'static str,
    category: &'static str,
    file: &'static str,
    url: &'static str,
    group: &'static str,
    time: &'static str,
    dims: &'static str,
    size: &'static str,
    favorite: bool,
) -> Entry {
    Entry {
        kind,
        category,
        file: SharedString::new_static(file),
        url: SharedString::new_static(url),
        group: SharedString::new_static(group),
        time: SharedString::new_static(time),
        dims: SharedString::new_static(dims),
        size: SharedString::new_static(size),
        thumb: None,
        favorite,
        selected: false,
    }
}

const SAMPLES: [Entry; 12] = [
    entry("image", "image", "Screenshot_2025-06-14_14-32-08.png", "", "Today", "14:32", "1920×1080", "1.2 MiB", false),
    entry("image", "image", "Screenshot_2025-06-14_13-58-11.png", "https://i.imgur.com/Xk3d9Qa.png", "Today", "13:58", "2560×1440", "2.4 MiB", true),
    entry("gif", "gif", "Recording_2025-06-14_11-05-41.gif", "", "Today", "11:05", "", "3.8 MiB", false),
    entry("video", "video", "Recording_2025-06-14_09-12-03.mp4", "", "Today", "09:12", "", "48 MiB", false),
    entry("video", "replay", "Replay_2025-06-14_08-40-17.mp4", "", "Today", "08:40", "", "21 MiB", false),
    entry("image", "image", "", "", "Yesterday", "Yesterday 23:10", "", "", false),
    entry("image", "image", "Screenshot_2025-06-13_22-47-15.png", "", "Yesterday", "Yesterday 22:47", "1366×768", "412 KiB", true),
    entry("video", "session", "Session_2025-06-13_20-03-12.mkv", "", "Yesterday", "Yesterday 20:03", "", "1.6 GiB", false),
    entry("image", "image", "Screenshot_2025-06-11_16-20-44.png", "https://files.catbox.moe/8f2k1d.png", "Earlier this week", "11 Jun 16:20", "1280×720", "684 KiB", false),
    entry("gif", "gif", "Recording_2025-06-10_09-33-55.gif", "", "Earlier this week", "10 Jun 09:33", "", "7.1 MiB", false),
    entry("image", "image", "Screenshot_2025-05-28_10-02-31.png", "", "May", "28 May 10:02", "3840×2160", "5.9 MiB", false),
    entry("video", "video", "Recording_2025-05-21_18-19-47.mp4", "", "May", "21 May 18:19", "", "132 MiB", false),
];

#[derive(Clone, Copy)]
enum Confirm {
    ClearAll,
    DeleteSelected,
}

pub struct HistoryPage {
    entries: Vec<Entry>,
    kind: usize,
    starred: bool,
    uploaded: bool,
    // Row in the filtered list that Shift-click extends the selection from.
    anchor: Option<usize>,
    confirm: Option<Confirm>,
    // The search field's text, lower-cased: a name or link has to contain it.
    query: String,
    grid_scroll: ScrollHandle,
}

impl HistoryPage {
    pub fn new(history: Entity<Vec<unisic_history::Entry>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |this, history, cx| {
            this.sync(history.read(cx));
            cx.notify();
        })
        .detach();
        let mut page = Self {
            entries: Vec::new(),
            kind: 0,
            starred: false,
            uploaded: false,
            anchor: None,
            query: String::new(),
            confirm: None,
            grid_scroll: ScrollHandle::new(),
        };
        page.sync(history.read(cx));
        page
    }

    /// Takes the history's list, which drops the selection.
    fn sync(&mut self, list: &[unisic_history::Entry]) {
        let now = label::Zoned::now();
        self.entries = list.iter().map(|e| Entry::real(e, &now)).collect();
        if self.entries.is_empty() && !SHOW_EMPTY {
            self.entries = SAMPLES.to_vec();
        }
        self.anchor = None;
    }

    fn shown(&self) -> Vec<usize> {
        let kind = KINDS[self.kind].1;
        (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                (kind.is_empty() || e.category == kind)
                    && (!self.starred || e.favorite)
                    && (!self.uploaded || !e.url.is_empty())
                    && [&e.file, &e.url].iter().any(|s| s.to_lowercase().contains(&self.query))
            })
            .collect()
    }

    fn selection_count(&self) -> usize {
        self.entries.iter().filter(|e| e.selected).count()
    }

    fn clear_selection(&mut self) {
        self.entries.iter_mut().for_each(|e| e.selected = false);
        self.anchor = None;
    }

    // The thumbnail's click: Shift extends from the anchor, Ctrl or a staged
    // batch toggles, a plain click would open the capture (backend, so nothing).
    fn click_tile(&mut self, row: usize, id: usize, ev: &ClickEvent) {
        let m = ev.modifiers();
        if m.shift {
            match self.anchor {
                Some(a) => {
                    let shown = self.shown();
                    for &i in &shown[a.min(row)..=a.max(row).min(shown.len() - 1)] {
                        self.entries[i].selected = true;
                    }
                }
                None => self.entries[id].selected ^= true,
            }
            self.anchor = Some(row);
        } else if m.control || self.selection_count() > 0 {
            self.entries[id].selected ^= true;
            self.anchor = Some(row);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        row: usize,
        id: usize,
        cell: (f32, f32),
        thumb_h: f32,
        selecting: bool,
        load_thumb: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let e = &self.entries[id];
        let saved = !e.file.is_empty();
        let badge: SharedString = if e.kind == "gif" {
            "GIF".into()
        } else if e.kind == "video" {
            if saved { e.file.rsplit('.').next().unwrap_or("").to_uppercase().into() } else { "VIDEO".into() }
        } else if !e.url.is_empty() {
            "UPLOADED".into()
        } else {
            "".into()
        };
        let name = if !e.url.is_empty() { &e.url } else if saved { &e.file } else { "(not saved)" };
        let meta = [&e.time, &e.dims, &e.size].map(|s| s.as_ref()).into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let thumb_w = cell.0 - 16.;
        // Inside a disabled strip every button reads disabled too, as `enabled` propagates in QML.
        let live = !selecting;
        let strip_button = |key: &'static str, name: &'static str, enabled: bool, cx: &mut Context<Self>| {
            if !(enabled && live) {
                // Inert, not disabled(): QML lets the click fall through to the thumbnail.
                return icon_button_inert((key, id), name, 16.).size(px(30.)).into_any_element();
            }
            icon_button((key, id), name, 16., false)
                .size(px(30.))
                .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .into_any_element()
        };
        let strip_buttons = vec![
            strip_button("copy", "content-copy", saved, cx),
            strip_button("link", "globe", !e.url.is_empty(), cx),
            strip_button("open", "folder-open", saved, cx),
        ];

        let thumb = div()
            .id(("thumb", id))
            .relative()
            .w_full()
            .h(px(thumb_h))
            .rounded(px(8.))
            .bg(rgb(BACKGROUND))
            .border_1()
            .border_color(alpha(ACCENT, 0.12))
            .group_hover("tile", |s| s.border_color(alpha(ACCENT, 0.45)))
            .when(saved, |d| d.cursor_pointer())
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.click_tile(row, id, ev);
                cx.notify();
            }))
            // The glyph shows until the thumbnail is in, and for good without one,
            // centred on the part the action strip leaves free.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .pb(px(38.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(if e.kind == "image" { "image" } else { "camera-video" }, 24.)),
            )
            .children(e.thumb.clone().filter(|_| load_thumb).map(thumbnail))
            .when(e.selected, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-1.))
                        .left(px(-1.))
                        .right(px(-1.))
                        .bottom(px(-1.))
                        .rounded(px(8.))
                        .border_2()
                        .border_color(rgb(ACCENT)),
                )
            })
            .when(!badge.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(33.))
                        .top(px(7.))
                        .max_w(px(thumb_w - 34. - 38.))
                        .h(px(18.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .bg(alpha(MEDIA_BASE, 0.72))
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(MEDIA_TEXT))
                        .child(div().truncate().child(badge)),
                )
            })
            .child(
                div()
                    .id(("select", id))
                    .absolute()
                    .top(px(5.))
                    .left(px(5.))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .border_1()
                    .when(e.selected, |d| d.bg(rgb(ACCENT)).border_color(rgb(ACCENT)).child(icon("checkmark", 14.)))
                    .when(!e.selected, |d| d.bg(alpha(MEDIA_BASE, 0.5)).border_color(alpha(MEDIA_TEXT, 0.6)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.entries[id].selected ^= true;
                        this.anchor = Some(row);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id(("star", id))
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
                    .child(icon(if e.favorite { "star-filled" } else { "star" }, 15.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.entries[id].favorite ^= true;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(38.))
                    .overflow_hidden()
                    .when(selecting, |d| d.opacity(0.42))
                    // QML's three-stop gradient, as two two-stop halves.
                    .child(
                        div().absolute().top_0().left_0().right_0().h(relative(0.45)).bg(linear_gradient(
                            180.,
                            linear_color_stop(alpha(MEDIA_BASE, 0.), 0.),
                            linear_color_stop(alpha(MEDIA_BASE, 0.65), 1.),
                        )),
                    )
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(relative(0.55))
                            .rounded_b(px(7.))
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(alpha(MEDIA_BASE, 0.65), 0.),
                                linear_color_stop(alpha(MEDIA_BASE, 0.85), 1.),
                            )),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .pt(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(2.))
                            .children(strip_buttons)
                            .when(e.kind == "image" && saved, |d| d.child(strip_button("edit", "edit", true, cx)))
                            .when(e.kind != "image" && saved, |d| d.child(strip_button("trim", "cut", true, cx)))
                            .child(
                                menu_button(("more", id), live)
                                    .when(live, |b| b.on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))),
                            ),
                    ),
            );

        div().w(px(cell.0)).h(px(cell.1)).p(px(2.)).child(
            div()
                .group("tile")
                .size_full()
                .p(px(6.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(px(10.))
                .when(e.selected, |d| d.bg(alpha(ACCENT, 0.10)))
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
                                .text_color(if e.url.is_empty() { rgb(TEXT_PRIMARY) } else { rgb(ACCENT) })
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(elide_middle(window, name, thumb_w, 11., FontWeight::NORMAL, Some(FONT_MONO))),
                        )
                        .child(
                            div()
                                .h(px(META_LINE))
                                .line_height(px(META_LINE))
                                .text_size(px(FONT_S))
                                .text_color(TEXT_SECONDARY)
                                .truncate()
                                .child(meta),
                        ),
                ),
        )
    }

    fn confirm_dialog(&self, which: Confirm, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (title, text, ok) = match which {
            Confirm::ClearAll => (
                "Clear the whole history?",
                "This removes every history entry AND moves the capture files to the trash.\n\nStarred (favorite) captures are kept, both the entry and the file.",
                "Clear all",
            ),
            Confirm::DeleteSelected => (
                "Delete the selected captures?",
                "This moves the selected capture files to the trash.\n\nStarred (favorite) captures in the selection are kept - un-star them first.",
                "Delete",
            ),
        };
        let vp = window.viewport_size();
        // Both buttons only close: what Clear all and Delete do lives in the backend.
        fn close(this: &mut HistoryPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<HistoryPage>) {
            this.confirm = None;
            cx.notify();
        }
        // A Popup on the window overlay in QML, so it dims the header and rail too.
        deferred(
            anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.), px(0.))).child(
                div()
                    .id("confirm-scrim")
                    .w(vp.width)
                    .h(vp.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(MODAL_SCRIM)
                    .line_height(relative(1.36))
                    .occlude()
                    .on_click(cx.listener(close))
                    .child(
                        div()
                            .id("confirm")
                            .occlude()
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
                                    .child(
                                        div()
                                            .text_size(px(FONT_L))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(TEXT_PRIMARY))
                                            .child(title),
                                    )
                                    .child(div().text_size(px(FONT_M)).text_color(TEXT_SECONDARY).child(text)),
                            )
                            .child(
                                div()
                                    // Column spacing, the 6 px footer gap, column spacing.
                                    .mt(px(SPACING_M + SPACING_S + SPACING_M))
                                    .flex()
                                    .justify_end()
                                    .gap(px(SPACING_S))
                                    .child(button("confirm-cancel", "Cancel", "", Variant::Ghost, true).on_click(cx.listener(close)))
                                    .child(button("confirm-ok", ok, "", Variant::Danger, true).on_click(cx.listener(close))),
                            ),
                    ),
            ),
        )
        .into_any_element()
    }
}

impl Render for HistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (page_w, page_h) = page_size(window);
        let compact = page_h < 760.;

        let total = self.entries.len();
        let shown = self.shown();
        let selected = self.selection_count();
        let filtering = self.kind != 0 || self.starred || self.uploaded;
        let count = match (total, filtering) {
            (0, _) => String::new(),
            (_, true) => format!("{} of {}", shown.len(), total),
            (_, false) => format!("{total} items"),
        };

        let header = div()
            .flex()
            .items_end()
            .gap(px(24.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(page_title("History"))
                    // Keeps its line when empty, so the header never changes height.
                    .child(div().min_h(px(18.)).truncate().text_size(px(13.)).text_color(TEXT_SECONDARY).child(count)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        text_field("history-search", "", "Search name or link", "magnify")
                            .on_change(cx.listener(|this, text: &str, _, cx| {
                                this.query = text.to_lowercase();
                                this.anchor = None;
                                cx.notify();
                            }))
                            .min_w(px(130.))
                            .h(px(36.)),
                    )
                    .child(header_button("clear-all", "Clear all", "line-trash", "").map(|b| {
                        if total == 0 {
                            return disabled(b, 0.45);
                        }
                        b.on_click(cx.listener(|this, _, _, cx| {
                            this.confirm = Some(Confirm::ClearAll);
                            cx.notify();
                        }))
                    })),
            );

        let filters = if selected == 0 {
            let seg_w = seg_width(window);
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    segmented(
                        "kinds",
                        &KINDS.map(|k| k.0),
                        Some(self.kind),
                        cx.listener(|this, ix: &usize, _, cx| {
                            this.kind = *ix;
                            cx.notify();
                        }),
                    )
                    .w(px(8. + 6. * seg_w + 5. * 2.)),
                )
                .child(div().w(px(4.)).h(px(36.)))
                .child(filter_toggle("starred", "star-filled", "Starred", self.starred).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.starred ^= true;
                        cx.notify();
                    },
                )))
                .child(filter_toggle("uploaded", "globe", "Uploaded", self.uploaded).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.uploaded ^= true;
                        cx.notify();
                    },
                )))
        } else {
            // Star, unstar, copy paths, upload and export all need the backend.
            let noop = |id: &'static str, name: &'static str| icon_button(id, name, 16., false).size(px(30.));
            div().flex().child(
                div()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(11.))
                    .rounded(px(9.))
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(alpha(ACCENT, 0.32))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(ACCENT))
                            .child(format!("{selected} selected")),
                    )
                    .child(div().w(px(8.)).h(px(1.)))
                    .child(noop("sel-star", "star-filled"))
                    .child(noop("sel-unstar", "star"))
                    .child(noop("sel-copy", "content-copy"))
                    .child(noop("sel-upload", "upload-cloud"))
                    .child(noop("sel-zip", "document-save"))
                    .child(icon_button("sel-delete", "edit-delete", 16., false).size(px(30.)).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.confirm = Some(Confirm::DeleteSelected);
                            cx.notify();
                        },
                    )))
                    .child(div().w(px(1.)).h(px(18.)).bg(alpha(ACCENT, 0.18)))
                    .child(icon_button("sel-cancel", "close", 16., false).size(px(30.)).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.clear_selection();
                            cx.notify();
                        },
                    ))),
            )
        };

        // Wider than the column by a tile's inset each side, so the thumbnails,
        // not their cells, line up with the header.
        let grid_w = (page_w - 80.).max(0.) + 16.;
        let cols = ((grid_w / 220.).floor() as usize).max(1);
        let cell_w = (grid_w / cols as f32).floor();
        let thumb_h = ((cell_w - 16.) * 10. / 16.).round();
        let cell_h = thumb_h + NAME_LINE + META_LINE + 25.;
        // The date heading follows whichever row is topmost, as GridView.indexAt does.
        let top_row = ((-f32::from(self.grid_scroll.offset().y) + 4.) / cell_h).floor().max(0.) as usize;
        let heading = shown.get(top_row * cols).map_or(SharedString::default(), |&i| self.entries[i].group.clone());
        // Thumbnails load for the rows in view and one either side, as GridView builds them.
        let in_view = top_row.saturating_sub(1)..top_row + (page_h / cell_h).ceil() as usize + 2;
        let tiles = shown
            .iter()
            .enumerate()
            .map(|(row, &id)| {
                let load = in_view.contains(&(row / cols));
                self.tile(row, id, (cell_w, cell_h), thumb_h, selected > 0, load, window, cx)
            })
            .collect::<Vec<_>>();

        let empty = (total == 0 || shown.is_empty()).then(|| {
            div().absolute().top(relative(0.28)).left_0().right_0().flex().justify_center().child(
                div()
                    .w_full()
                    .max_w(px(520.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.))
                    .child(icon(if total == 0 { "line-history" } else { "line-search" }, 32.))
                    .child(div().w_full().text_center().text_size(px(13.)).text_color(TEXT_SECONDARY).child(
                        if total == 0 {
                            "Nothing here yet. Captures and recordings will appear here with thumbnails."
                        } else {
                            "No capture matches the current search and filters."
                        },
                    ))
                    .when(total > 0, |d| {
                        d.child(button("reset-filters", "Reset filters", "", Variant::Tonal, true).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.kind = 0;
                                this.starred = false;
                                this.uploaded = false;
                                cx.notify();
                            }),
                        ))
                    }),
            )
        });

        let grid = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(section_label(&heading))
            .child(
                div()
                    // shortcut: keeps every thumbnail scrolled past, about 0.6 MB each, until
                    // the page closes; an evicting ImageCache if long histories need it.
                    .image_cache(retain_all("thumbs"))
                    .id("history-grid")
                    .mt(px(10.))
                    .ml(px(-8.))
                    .w(px(grid_w))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.grid_scroll)
                    // A click past the tiles deselects, like a file manager.
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.clear_selection();
                        cx.notify();
                    }))
                    .child(div().flex().flex_wrap().children(tiles)),
            )
            .children(empty);

        let dialog = self.confirm.map(|c| self.confirm_dialog(c, window, cx));

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(if compact { 18. } else { 24. }))
            .px(px(40.))
            .pt(px(if compact { 20. } else { 28. }))
            // Close to Qt's text heights, which follow the font's own metrics.
            .line_height(relative(1.36))
            .text_color(rgb(TEXT_PRIMARY))
            .child(header)
            .when(total > 0, |d| d.child(div().min_h(px(36.)).flex().items_center().child(filters)))
            .child(grid)
            .children(dialog)
    }
}

// The kind segments share one width, the widest label's, as QML's segWidth.
fn seg_width(window: &Window) -> f32 {
    let widest = KINDS
        .iter()
        .map(|(label, _)| text_width(window, label, FONT_S, FontWeight::SEMIBOLD, None))
        .fold(0., f32::max);
    widest.ceil() + 28.
}

// ---- unisic-kit primitives this page needs that kit.rs does not have yet ----
// gpui borders take layout space and QML's do not, so paddings below are the
// QML inset minus the 1 px border.

// FilterToggle.
fn filter_toggle(id: &'static str, icon_name: &'static str, label: &'static str, checked: bool) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(36.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(11.))
        .rounded(px(9.))
        .border_1()
        .border_color(alpha(ACCENT, if checked { 0.45 } else { 0.10 }))
        .text_size(px(FONT_S))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when(checked, |d| d.bg(rgb(SECONDARY)).text_color(rgb(TEXT_PRIMARY)))
        .when(!checked, |d| d.bg(rgb(PRIMARY)).text_color(TEXT_SECONDARY).hover(|s| s.bg(rgb(SURFACE_TOP))))
        .child(icon(icon_name, 14.).text_color(if checked { rgb(ACCENT) } else { TEXT_SECONDARY }))
        .child(label)
}

// UMenuButton, flat and icon-only at 30 px, menu closed.
fn menu_button(id: impl Into<ElementId>, enabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_M))
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(alpha(ACCENT, 0.18))))
        .when(!enabled, |d| d.opacity(0.4))
        .child(icon("view-more", 18.))
}
