//! The captures in the system's trash, to look through and put back. Shown in place of
//! the History page, which hands the keyboard over with it. Nothing here deletes.
use super::{DEV, KINDS, mark, seg_width};
use gpui::{
    AnyElement, ClickEvent, Context, EventEmitter, FocusHandle, KeyDownEvent, Role, ScrollHandle, SharedString, Task, Window, div, prelude::*, px, relative,
};
use page_capture::files;
use std::{
    collections::HashSet,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use unisic_history::{
    Store,
    filter::{Filter, rows_between},
    label,
    trashed::{Item, Trashed},
};
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{feedback::show_toast, flick::Flick, kit::*, theme::*, tiles::*};

/// How often, and how many times, the trash is read again for a file just deleted.
const AGAIN: Duration = Duration::from_secs(2);
const TRIES: usize = 15;
/// The folders captures are saved in, as the settings name them.
const FOLDERS: [&str; 4] = ["saveDirectory", "videoSaveDirectory", "clipSaveDirectory", "clipSessionDirectory"];

/// The view is done with: Back, or Escape with nothing selected.
pub struct Closed;

pub struct TrashView {
    /// None until the trash is read.
    items: Option<Vec<Item>>,
    /// Why it could not be read.
    fail: Option<String>,
    filter: Filter,
    /// By `Item::key`: rows shift when the list is read again.
    selection: HashSet<u64>,
    anchor: Option<u64>,
    cursor: usize,
    pub focus: FocusHandle,
    scroll: ScrollHandle,
    flick: Flick,
    layout: (usize, f32),
    /// Files are being put back.
    busy: bool,
    /// Reads the trash, then draws the thumbnails missing. Ends with the view.
    load: Task<()>,
}

impl EventEmitter<Closed> for TrashView {}

impl TrashView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let scroll = ScrollHandle::new();
        Self {
            items: None,
            fail: None,
            filter: Filter::default(),
            selection: HashSet::new(),
            anchor: None,
            cursor: 0,
            focus: cx.focus_handle().tab_stop(true),
            flick: Flick::new(&scroll),
            scroll,
            layout: (1, 1.),
            busy: false,
            load: Task::ready(()),
        }
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        self.fail = None;
        let folders: Vec<PathBuf> = FOLDERS.iter().map(|name| unisic_kit::settings::text(cx, name)).filter(|f| !f.is_empty()).map(PathBuf::from).collect();
        self.load = cx.spawn(async move |this, cx| {
            for _ in 0..TRIES {
                let folders = folders.clone();
                let found = cx.background_spawn(async move { Store::default_location()?.trashed(&folders) }).await;
                let moving = found.as_ref().is_ok_and(|t| t.moving);
                if this.update(cx, |this, cx| this.loaded(found, cx)).is_err() {
                    return;
                }
                if !moving {
                    break;
                }
                cx.background_executor().timer(AGAIN).await;
            }
            let Ok(bare) = this.read_with(cx, |this, _| {
                this.items.iter().flatten().filter(|i| i.entry.thumb.is_none() && i.entry.kind != "video").cloned().collect::<Vec<_>>()
            }) else {
                return;
            };
            for item in bare {
                let key = item.key;
                // One that cannot be drawn keeps the glyph.
                let Ok(thumb) = cx.background_spawn(async move { Store::default_location()?.draw_trashed(&item) }).await else { continue };
                let drawn = this.update(cx, |this, cx| {
                    if let Some(item) = this.items.iter_mut().flatten().find(|i| i.key == key) {
                        item.entry.thumb = Some(thumb);
                        cx.notify();
                    }
                });
                if drawn.is_err() {
                    return;
                }
            }
        });
        cx.notify();
    }

    fn loaded(&mut self, found: io::Result<Trashed>, cx: &mut Context<Self>) {
        match found {
            Ok(found) => {
                let keys: HashSet<u64> = found.items.iter().map(|i| i.key).collect();
                self.selection.retain(|key| keys.contains(key));
                self.anchor = self.anchor.filter(|key| keys.contains(key));
                self.items = Some(found.items);
            }
            Err(e) => {
                self.items = None;
                self.clear_selection();
                self.fail = Some(e.to_string());
            }
        }
        cx.notify();
    }

    fn shown(&self) -> Vec<Item> {
        self.items.iter().flatten().filter(|i| self.filter.accepts(&i.entry)).cloned().collect()
    }

    fn clear_selection(&mut self) {
        self.selection.clear();
        self.anchor = None;
    }

    fn toggle(&mut self, key: u64) {
        if !self.selection.remove(&key) {
            self.selection.insert(key);
        }
        self.anchor = (!self.selection.is_empty()).then_some(key);
    }

    fn restore(&mut self, items: Vec<Item>, cx: &mut Context<Self>) {
        if items.is_empty() || self.busy {
            return;
        }
        self.busy = true;
        let count = items.len();
        // Goes on without the view: what was asked for is put back, and told about.
        cx.spawn(async move |this, cx| {
            let failed = cx.background_spawn(async move { Store::default_location().map(|store| store.restore(&items)) }).await;
            cx.update(|cx| {
                let (said, bad) = outcome(count, failed);
                show_toast(cx, said, bad);
            });
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.clear_selection();
                this.load(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn restore_selected(&mut self, cx: &mut Context<Self>) {
        let picked = self.items.iter().flatten().filter(|i| self.selection.contains(&i.key)).cloned().collect();
        self.restore(picked, cx);
    }

    // As on the History page: Shift extends, Ctrl or a staged batch toggles, a plain
    // click opens the file where it is.
    fn click(&mut self, row: usize, item: &Item, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = row;
        window.focus(&self.focus, cx);
        let m = ev.modifiers();
        if m.shift {
            let shown = self.shown();
            match self.anchor.and_then(|key| shown.iter().position(|s| s.key == key)) {
                Some(anchor) => {
                    let range = rows_between(anchor as isize, row as isize, shown.len());
                    self.selection.extend(shown[range].iter().map(|i| i.key));
                    self.anchor = Some(item.key);
                }
                None => self.toggle(item.key),
            }
        } else if m.control || !self.selection.is_empty() {
            self.toggle(item.key);
        } else {
            cx.open_with_system(&item.held);
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        if k.modifiers.alt || k.modifiers.platform {
            return;
        }
        if self.key(&k.key, k.modifiers.control, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn key(&mut self, key: &str, ctrl: bool, cx: &mut Context<Self>) -> bool {
        let shown = self.shown();
        self.cursor = self.cursor.min(shown.len().saturating_sub(1));
        let cur = shown.get(self.cursor);
        let by = match (key, ctrl) {
            ("escape", _) if self.selection.is_empty() => {
                cx.emit(Closed);
                return true;
            }
            ("escape", _) => {
                self.clear_selection();
                return true;
            }
            ("a", true) => {
                self.selection.extend(shown.iter().map(|i| i.key));
                return true;
            }
            ("space", _) => {
                cur.iter().for_each(|i| self.toggle(i.key));
                return true;
            }
            ("enter", _) => {
                cur.iter().for_each(|i| cx.open_with_system(&i.held));
                return true;
            }
            ("left", false) => -1,
            ("right", false) => 1,
            ("up", false) => -(self.layout.0 as isize),
            ("down", false) => self.layout.0 as isize,
            _ => return false,
        };
        self.cursor = self.cursor.checked_add_signed(by).filter(|&to| to < shown.len()).unwrap_or(self.cursor);
        reveal_tile(&self.scroll, self.cursor, self.layout);
        true
    }

    pub fn dev_step(&mut self, name: &str, arg: &str, cx: &mut Context<Self>) {
        let shown = self.shown();
        let row = |arg: &str| arg.parse::<usize>().ok().and_then(|r| shown.get(r));
        match name {
            "list" => {
                for (row, i) in shown.iter().enumerate() {
                    let thumb = if i.entry.thumb.is_some() { "drawn" } else { "bare" };
                    println!("{DEV}: {row} {} {} {thumb} {}", i.entry.category(), i.deleted, i.entry.file.display());
                }
                println!("{DEV}: {} selected, {} shown", self.selection.len(), shown.len());
            }
            "select" => self.selection.extend(arg.split(',').filter_map(row).map(|i| i.key)),
            "all" => self.selection.extend(shown.iter().map(|i| i.key)),
            "kind" => self.filter.kind = arg.into(),
            "restore" => self.restore_selected(cx),
            "restore-all" => self.restore(shown, cx),
            "key" => drop(self.key(arg, false, cx)),
            "ctrl" => drop(self.key(arg, true, cx)),
            "back" => cx.emit(Closed),
            other => eprintln!("{DEV}: unknown step {other} in the trash"),
        }
        cx.notify();
    }

    fn tile(&self, row: usize, item: &Item, grid: Grid, current: bool, now: &label::Zoned, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (id, key, e) = (item.key as usize, item.key, &item.entry);
        let selected = self.selection.contains(&key);
        let live = self.selection.is_empty() && !self.busy;
        let name = files::file_name(&e.file);
        let time = label::tile_time(item.deleted, now);
        let dims = if e.kind == "image" && e.width > 0 { format!("{}×{}", e.width, e.height) } else { String::new() };
        let size = if e.size > 0 { label::size_text(e.size) } else { String::new() };
        let meta = [&time, &dims, &size].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        let kind = match e.kind.as_str() {
            "image" => tr("Image"),
            "gif" => tr("GIF"),
            _ => trc("HistoryPage", "Recording"),
        };
        let badge: SharedString = if e.kind == "image" { "".into() } else { name.rsplit('.').next().unwrap_or("").to_uppercase().into() };
        let button = |part: &'static str, glyph, name, run: fn(&mut Self, &Item, &mut Context<Self>), cx: &mut Context<Self>| {
            let item = item.clone();
            small_button((part, id), glyph, name, live, cx.listener(move |this, _, _, cx| run(this, &item, cx)))
        };
        let strip = [
            button("open", "folder-open", tr("Open file"), |_, i, cx| cx.open_with_system(&i.held), cx),
            button("restore", "edit-undo", tr("Restore"), |this, i, cx| this.restore(vec![i.clone()], cx), cx),
        ];
        let clicked = item.clone();
        let thumb = mark(tile_box(id, grid, if e.kind == "image" { "image" } else { "camera-video" }, false), "thumb", row)
            .cursor_pointer()
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.click(row, &clicked, ev, window, cx);
                cx.notify();
            }))
            .children(e.thumb.as_deref().map(|t| thumbnail(Arc::<Path>::from(t))))
            .when(selected, |d| d.child(tile_ring()))
            .when(!badge.is_empty(), |d| d.child(tile_badge(badge, grid)))
            .child(mark(tile_check(id, selected), "select", row).aria_label(tr("Select this capture")).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle(key);
                cx.notify();
            })))
            .child(tile_strip(!live, strip));
        let spoken = arg(tr("%1, %2, %3"), &[&name, &kind, &time]);
        tile(id, grid, TileText { spoken, name, ink: rgb(TEXT_PRIMARY), meta, starred: false }, thumb, selected, current, window).into_any_element()
    }

    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(e) = &self.fail {
            let again = button("again", tr("Try again"), "", Variant::Tonal, true).on_click(cx.listener(|this, _, _, cx| this.load(cx)));
            return empty_grid("line-trash", arg(tr("Could not read the trash: %1"), &[e]), Some(again)).into_any_element();
        }
        match &self.items {
            None => empty_grid("line-trash", tr("Loading…"), None),
            Some(items) if items.is_empty() => empty_grid("line-trash", tr("No captures in the trash."), None),
            Some(_) => {
                let reset = button("reset-filters", tr("Reset filters"), "", Variant::Tonal, true).on_click(cx.listener(|this, _, _, cx| {
                    this.filter = Filter::default();
                    cx.notify();
                }));
                empty_grid("line-search", tr("No capture matches the current search and filters."), Some(reset))
            }
        }
        .into_any_element()
    }
}

/// What to say once `count` files were asked for, and whether it is a problem.
fn outcome(count: usize, failed: io::Result<Vec<(PathBuf, io::Error)>>) -> (String, bool) {
    match failed.as_deref() {
        Err(e) => (arg(tr("Could not read the trash: %1"), &[e]), true),
        Ok([]) if count == 1 => (tr("Restored").into(), false),
        Ok([]) => (arg(tr("Restored: %1"), &[&count]), false),
        Ok([(file, e)]) if e.kind() == ErrorKind::AlreadyExists => {
            (arg(tr("Could not restore %1: a file with this name is already there."), &[&files::file_name(file)]), true)
        }
        Ok([(file, e)]) => (arg(tr("Could not restore %1: %2"), &[&files::file_name(file), e]), true),
        Ok(failed) => (arg(tr("Restored: %1. Could not be restored: %2."), &[&(count - failed.len()), &failed.len()]), true),
    }
}

impl Render for TrashView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (page_w, page_h) = page_size(window);
        let compact = page_h < 760.;
        let total = self.items.as_ref().map_or(0, Vec::len);
        let shown = self.shown();
        let count = match (total, self.filter.filtering()) {
            (0, _) => String::new(),
            (_, true) => arg(tr("%1 of %2"), &[&shown.len(), &total]),
            (_, false) => arg(tr("%1 items"), &[&total]),
        };
        let all = if self.filter.filtering() { tr("Restore shown") } else { tr("Restore all") };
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
                    .child(page_title(tr("Trash")))
                    .child(div().min_h(px(18.)).truncate().text_size(px(13.)).text_color(TEXT_SECONDARY).child(count)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(header_button("trash-back", tr("Back"), "line-back", "").debug_selector(|| "trash-back".into()).on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))))
                    .child(header_button("restore-all", all, "line-undo", "").map(|b| {
                        if shown.is_empty() || self.busy {
                            return disabled(b, 0.45);
                        }
                        b.on_click(cx.listener(|this, _, _, cx| {
                            let shown = this.shown();
                            this.restore(shown, cx);
                        }))
                    })),
            );

        let filters = if self.selection.is_empty() {
            segmented(
                "trash-kinds",
                &KINDS.map(|k| trc("HistoryPage", k.0)),
                KINDS.iter().position(|k| k.1 == self.filter.kind),
                cx.listener(|this, ix: &usize, _, cx| {
                    this.filter.kind = KINDS[*ix].1.into();
                    cx.notify();
                }),
            )
            .aria_label(tr("Capture type"))
            .w(px(8. + 6. * seg_width(window) + 5. * 2.))
            .into_any_element()
        } else {
            let restore = small_button("sel-restore", "edit-undo", tr("Restore"), !self.busy, cx.listener(|this, _, _, cx| this.restore_selected(cx)));
            let cancel = small_button("sel-cancel", "close", trc("HistoryPage", "Cancel"), true, cx.listener(|this, _, _, cx| {
                this.clear_selection();
                cx.notify();
            }));
            selection_bar(arg(tr("%1 selected"), &[&self.selection.len()]), [restore], cancel).into_any_element()
        };

        let layout = Grid::new(page_w);
        let cols = layout.cols;
        self.layout = (cols, layout.cell.1);
        self.cursor = self.cursor.min(shown.len().saturating_sub(1));
        let now = label::Zoned::now();
        let (top_row, in_view) = layout.in_view(&self.scroll, page_h, shown.len());
        let heading = shown.get(top_row * cols).map_or(String::new(), |i| label::date_group(i.deleted, &now));
        let focused = self.focus.is_focused(window);
        let tiles = shown
            .iter()
            .enumerate()
            .skip(in_view.start * cols)
            .take(in_view.len() * cols)
            .map(|(row, i)| self.tile(row, i, layout, focused && row == self.cursor, &now, window, cx))
            .collect::<Vec<_>>();
        let empty = shown.is_empty().then(|| self.nothing(cx));

        let grid = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(section_label(&heading))
            .child(
                div()
                    .image_cache(drawn_only("trash-thumbs"))
                    .id("trash-grid")
                    .role(Role::List)
                    .aria_label(tr("Trash"))
                    .aria_description(tr("Arrow keys move, Space selects, Return opens"))
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::on_key))
                    .mt(px(10.))
                    .ml(px(-8.))
                    .w(px(layout.width))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        // Space let go is a click on the focused grid too.
                        if !matches!(ev, ClickEvent::Keyboard(_)) {
                            this.clear_selection();
                            cx.notify();
                        }
                    }))
                    .child(div().h(px(shown.len().div_ceil(cols) as f32 * layout.cell.1)).pt(px(in_view.start as f32 * layout.cell.1)).flex().flex_wrap().content_start().children(tiles)),
            )
            .child(self.flick.layer())
            .children(empty);

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(if compact { 18. } else { 24. }))
            .px(px(40.))
            .pt(px(if compact { 20. } else { 28. }))
            .line_height(relative(1.36))
            .text_color(rgb(TEXT_PRIMARY))
            .child(header)
            .when(total > 0, |d| d.child(div().min_h(px(36.)).flex().items_center().child(filters)))
            .child(grid)
    }
}
