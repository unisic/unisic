// History, after unisic/qml/pages/HistoryPage.qml: a grid of past captures with a
// search field, kind filters, a selection bar and two confirmations. The captures
// are the shared history; what the page keeps of its own is keyed by entry id,
// because a filter change renumbers every row.
pub mod actions;
mod trashed;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity,
    FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, SharedString, Stateful, Window, anchored, deferred, div,
    point, prelude::*, px, relative,
};
use page_capture::{after, files, preview};
use unisic_i18n::{arg, tr, trc};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};
use unisic_history::{
    Id,
    filter::{Filter, rows_between},
    label,
};
use unisic_kit::{
    feedback::{show_toast, tip},
    flick::Flick,
    input::{TextInput, text_field},
    kit::*,
    theme::*,
    tiles::*,
};

type Capture = unisic_history::Entry;

/// Keeps `history` equal to the list on disk: loads it now, and again whenever the file
/// is written, so a capture the command line took shows without a restart, or a file in
/// a capture folder comes or goes, so a capture deleted elsewhere leaves. Sizes are read
/// from the files at each load. Between changes nothing runs: a thread sleeps in the
/// store's watch. The store's problems become toasts.
pub fn follow(history: Entity<Vec<unisic_history::Entry>>, cx: &mut gpui::App) {
    let (said, problems) = async_channel::bounded::<String>(8);
    unisic_history::on_problem(move |text| {
        // More than a toast can show at once stays on stderr.
        if let Err(e) = said.try_send(text) {
            eprintln!("unisic: {}", e.into_inner());
        }
    });
    cx.spawn(async move |cx| {
        while let Ok(text) = problems.recv().await {
            cx.update(|cx| show_toast(cx, text, true));
        }
    })
    .detach();
    // One list waits at most: the loader blocks until the page took it, the kernel keeps the changes meanwhile.
    let (loaded, lists) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let store = match unisic_history::Store::default_location() {
            Ok(store) => store,
            Err(e) => {
                eprintln!("unisic: capture history: {e}");
                return;
            }
        };
        let watch = store.watch().unwrap_or_else(|e| {
            eprintln!("unisic: capture history watch: {e}");
            unisic_history::Watch::polling()
        });
        // Beside the first load, which must not wait for the trash.
        std::thread::spawn(|| {
            let pruned = unisic_history::Store::default_location().and_then(|store| store.prune_trashed());
            if let Err(e) = pruned {
                eprintln!("unisic: captures in the trash: {e}");
            }
        });
        follow_loop(&store, &loaded, watch, std::time::Duration::from_millis(250), std::time::Duration::from_secs(5));
    });
    cx.spawn(async move |cx| {
        while let Ok(list) = lists.recv().await {
            history.update(cx, |shown, cx| {
                if *shown != list {
                    *shown = list;
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

fn follow_loop(
    store: &unisic_history::Store,
    loaded: &async_channel::Sender<Vec<unisic_history::Entry>>,
    mut watch: unisic_history::Watch,
    retry_min: std::time::Duration,
    retry_max: std::time::Duration,
) {
    let mut seen = None;
    let mut folder = false;
    let mut retry = retry_min;
    loop {
        if loaded.is_closed() {
            return;
        }
        // The time first: a write between the two is then picked up next round.
        let at = store.modified();
        if folder || at != seen || seen.is_none() {
            // load() tidies the file, which wakes the watch once more; the time says it is ours.
            match store.load() {
                Ok(mut list) => {
                    retry = retry_min;
                    seen = store.modified();
                    watch.follow(&list);
                    list.iter_mut().for_each(unisic_history::Entry::read_file);
                    if loaded.send_blocking(list).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    eprintln!("unisic: capture history: {e}");
                    std::thread::sleep(retry);
                    retry = (retry * 2).min(retry_max);
                    continue;
                }
            }
        }
        match watch.wait() {
            Ok(change) => {
                retry = retry_min;
                folder = change == unisic_history::Change::Folder;
            }
            Err(e) => {
                eprintln!("unisic: capture history watch: {e}");
                std::thread::sleep(retry);
                retry = (retry * 2).min(retry_max);
                watch = store.watch().unwrap_or_else(|_| unisic_history::Watch::polling());
                folder = true;
            }
        }
    }
}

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

/// UNISIC_HISTORY="select=0,2;star;menu=1": what a pointer would do, half a second
/// after the page is up. Steps: select=<rows>, all, star, unstar, copy-paths, zip=<file>,
/// delete, confirm, clear, menu=<row>, pick=<label>, search=<text>, kind=<kind>,
/// starred, focus, key=<key>, ctrl=<key>, open=<row>, copy=<row>, fav=<row>, trash.
/// With the trash open: list, select=<rows>, all, kind=<kind>, restore, restore-all,
/// key=<key>, ctrl=<key>, back.
const DEV: &str = "UNISIC_HISTORY";

#[derive(Clone, Copy)]
enum Confirm {
    /// Every capture the filter shows: the whole history without one.
    ClearAll,
    DeleteSelected,
}

/// What a row of the More menu does.
#[derive(Clone, Copy, PartialEq)]
enum Act {
    CopyAs(&'static str),
    Upload,
    Qr,
    Pin,
    Ocr,
    Print,
    Convert(&'static str),
    /// The uploaded copy, on the connected Funic server.
    Unsend,
    Delete,
}

struct MenuItem {
    label: SharedString,
    icon: &'static str,
    enabled: bool,
    hint: &'static str,
    separator: bool,
    act: Act,
}

/// The right button held since a press on a tile: dragged over others it selects them,
/// released where it went down it opens that tile's menu.
struct Sweep {
    from: Id,
    /// The selection before it, which the drag only adds to.
    before: HashSet<Id>,
    moved: bool,
}

pub struct HistoryPage {
    history: Entity<Vec<Capture>>,
    filter: Filter,
    search: Entity<TextInput>,
    selection: HashSet<Id>,
    // The entry Shift-click extends the selection from; by id, since rows shift when a
    // capture arrives or the filter changes. None once the selection empties.
    anchor: Option<Id>,
    // GridView.currentIndex: the row the keyboard acts on, ringed while the grid has focus.
    cursor: usize,
    focus: FocusHandle,
    // The entry whose More menu is open, and the row the keyboard is on in it.
    menu: Option<(Id, Option<usize>)>,
    // Where a right click opened the menu, in window coordinates; None under the More button.
    menu_at: Option<Point<Pixels>>,
    sweep: Option<Sweep>,
    confirm: Option<Confirm>,
    grid_scroll: ScrollHandle,
    // MiddleScroll on the grid.
    flick: Flick,
    // Columns and cell height as last drawn, for the arrow keys.
    layout: (usize, f32),
    // The dev script, until the first frame starts it.
    dev: Option<String>,
    // The captures in the trash, shown in place of the page while open.
    trash: Option<Entity<trashed::TrashView>>,
}

impl HistoryPage {
    /// A confirmation is up, so the window's drop and Ctrl+V stand down (HistoryPage.qml's modalOpen).
    pub fn modal_open(&self) -> bool {
        self.confirm.is_some()
    }

    pub fn new(history: Entity<Vec<Capture>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |this, history, cx| {
            // An entry deleted elsewhere (the capture card) is no longer selected.
            let ids: HashSet<Id> = history.read(cx).iter().map(Capture::id).collect();
            this.selection.retain(|id| ids.contains(id));
            if this.selection.is_empty() {
                this.anchor = None;
            }
            // A list update can add, remove or reorder a tile's menu rows (and move tiles).
            this.menu = None;
            this.menu_at = None;
            cx.notify();
        })
        .detach();
        let grid_scroll = ScrollHandle::new();
        Self {
            history,
            filter: Filter::default(),
            search: cx.new(|cx| TextInput::new(&"history-search".into(), "", cx)),
            selection: HashSet::new(),
            anchor: None,
            cursor: 0,
            focus: cx.focus_handle().tab_stop(true),
            menu: None,
            menu_at: None,
            sweep: None,
            confirm: None,
            flick: Flick::new(&grid_scroll),
            grid_scroll,
            layout: (1, 1.),
            dev: std::env::var(DEV).ok(),
            trash: None,
        }
    }

    fn open_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !unisic_history::trashed::LISTED {
            if let Some(home) = std::env::home_dir() {
                cx.open_with_system(&home.join(".Trash"));
            }
            return;
        }
        (self.menu, self.menu_at, self.sweep) = (None, None, None);
        self.clear_selection();
        let view = cx.new(trashed::TrashView::new);
        cx.subscribe_in(&view, window, |this, _, _: &trashed::Closed, window, cx| {
            this.trash = None;
            window.focus(&this.focus, cx);
            cx.notify();
        })
        .detach();
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
        // A test would read the user's own trash.
        #[cfg(not(test))]
        view.update(cx, |view, cx| view.load(cx));
        self.trash = Some(view);
        cx.notify();
    }

    fn dev_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, arg) = step.split_once('=').unwrap_or((step, ""));
        if let Some(trash) = &self.trash {
            return trash.update(cx, |view, cx| view.dev_step(name.trim(), arg, cx));
        }
        let shown = self.shown(cx);
        let row = |arg: &str| arg.parse::<usize>().ok().and_then(|r| shown.get(r).cloned());
        match name.trim() {
            "select" => self.selection.extend(arg.split(',').filter_map(row).map(|e| e.id())),
            "all" => self.selection.extend(shown.iter().map(Capture::id)),
            "star" => self.star_selected(true, cx),
            "unstar" => self.star_selected(false, cx),
            "copy-paths" => self.copy_paths(cx),
            "zip" => self.export_zip(Some(arg.into()), cx),
            "delete" => self.confirm = Some(Confirm::DeleteSelected),
            "clear" => self.confirm = Some(Confirm::ClearAll),
            "confirm" => self.accept(cx),
            "menu" => self.menu = row(arg).map(|e| (e.id(), None)),
            "pick" => {
                let open = self.menu.take().and_then(|(id, _)| shown.iter().find(|e| e.id() == id));
                if let Some(e) = open
                    && let Some(item) = menu_items(e, cx).into_iter().find(|i| i.label.as_ref() == arg && i.enabled)
                {
                    self.run(item.act, e, cx);
                }
            }
            "search" => self.filter.search = arg.trim().into(),
            "kind" => self.filter.kind = arg.into(),
            "starred" => self.filter.favorites ^= true,
            "key" => drop(self.key(arg, false, window, cx)),
            "ctrl" => drop(self.key(arg, true, window, cx)),
            "focus" => window.focus(&self.focus, cx),
            "trash" => self.open_trash(window, cx),
            "open" => row(arg).iter().for_each(|e| activate(e, cx)),
            "copy" => row(arg).iter().for_each(|e| files::copy_entry(e, cx)),
            "fav" => row(arg).iter().for_each(|e| self.set_favorite(vec![e.id()], !e.favorite, cx)),
            other => eprintln!("{DEV}: unknown step {other}"),
        }
        cx.notify();
    }

    /// The entries the filter lets through, in the list's order.
    fn shown(&self, cx: &App) -> Vec<Capture> {
        let list = self.history.read(cx);
        self.filter.rows(list).into_iter().map(|i| list[i].clone()).collect()
    }

    /// What Clear all removes: the captures shown, without the starred ones.
    fn clearable(&self, cx: &App) -> Vec<Capture> {
        self.shown(cx).into_iter().filter(|e| !e.favorite).collect()
    }

    fn selected(&self, cx: &App) -> Vec<Capture> {
        self.history.read(cx).iter().filter(|e| self.selection.contains(&e.id())).cloned().collect()
    }

    fn toggle_select(&mut self, id: Id) {
        if !self.selection.remove(&id) {
            self.selection.insert(id);
        }
        if self.selection.is_empty() {
            self.anchor = None;
        }
    }

    fn clear_selection(&mut self) {
        self.selection.clear();
        self.anchor = None;
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.clear(window, cx));
        self.filter.search.clear();
    }

    // The thumbnail's click: Shift extends from the anchor, Ctrl or a staged batch
    // toggles, a plain click opens the capture.
    fn click_tile(&mut self, row: usize, e: &Capture, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = row;
        window.focus(&self.focus, cx);
        let m = ev.modifiers();
        if m.shift {
            let shown = self.shown(cx);
            match self.anchor.and_then(|id| shown.iter().position(|s| s.id() == id)) {
                Some(anchor) => {
                    let range = rows_between(anchor as isize, row as isize, shown.len());
                    self.selection.extend(shown[range].iter().map(Capture::id));
                }
                None => self.toggle_select(e.id()),
            }
            self.anchor = Some(e.id());
        } else if m.control || !self.selection.is_empty() {
            // A staged batch turns plain clicks into toggles: opening a preview
            // mid-batch would be a surprise, and the batch is one Escape away.
            self.toggle_select(e.id());
            self.anchor = Some(e.id());
        } else {
            activate(e, cx);
        }
    }

    // The pointer over the tile in `row` with the right button held: every tile from the
    // one pressed to this one is selected, and those the drag backed out of are not.
    fn sweep_to(&mut self, row: usize, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Right) {
            self.sweep = None;
            return;
        }
        let shown = self.shown(cx);
        let Some(sweep) = &mut self.sweep else { return };
        let Some(from) = shown.iter().position(|e| e.id() == sweep.from) else { return };
        if (from == row && !sweep.moved) || row >= shown.len() || (sweep.moved && self.cursor == row) {
            return;
        }
        sweep.moved = true;
        self.selection = sweep.before.clone();
        self.selection.extend(shown[rows_between(from as isize, row as isize, shown.len())].iter().map(Capture::id));
        self.anchor = Some(shown[row].id());
        self.cursor = row;
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        if k.modifiers.alt || k.modifiers.platform {
            return;
        }
        if self.key(&k.key, k.modifiers.control, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// The grid's keys. True when the key was one of them.
    fn key(&mut self, key: &str, ctrl: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let shown = self.shown(cx);
        if self.confirm.is_some() {
            // Cancel is the focused choice of a destructive dialog, so Return is not Delete.
            if key == "escape" {
                self.confirm = None;
            }
            return true;
        }
        if let Some((id, at)) = self.menu {
            let entry = shown.iter().find(|e| e.id() == id);
            let items = entry.map(|e| menu_items(e, cx)).unwrap_or_default();
            let live: Vec<usize> = (0..items.len()).filter(|&i| items[i].enabled).collect();
            let walk = |delta: isize| {
                if live.is_empty() {
                    return None;
                }
                let n = live.len() as isize;
                let here = at.and_then(|at| live.iter().position(|&i| i == at));
                let next = here.map_or(if delta > 0 { 0 } else { n - 1 }, |h| (h as isize + delta + n) % n);
                live.get(next as usize).copied()
            };
            match key {
                "escape" => {
                    self.menu = None;
                    self.menu_at = None;
                }
                "down" => self.menu = Some((id, walk(1))),
                "up" => self.menu = Some((id, walk(-1))),
                "enter" | "space" => {
                    self.menu = None;
                    self.menu_at = None;
                    if let (Some(item), Some(e)) = (at.and_then(|at| items.get(at)).filter(|i| i.enabled), entry) {
                        self.run(item.act, e, cx);
                    }
                }
                _ => return false,
            }
            return true;
        }
        self.cursor = self.cursor.min(shown.len().saturating_sub(1));
        let cur = shown.get(self.cursor);
        let (cols, _) = self.layout;
        let step = |cursor: usize, by: isize| {
            let to = cursor as isize + by;
            if to >= 0 && (to as usize) < shown.len() { to as usize } else { cursor }
        };
        match (key, ctrl) {
            ("escape", _) => {
                if !self.selection.is_empty() {
                    self.clear_selection();
                } else if !self.search.read(cx).text().is_empty() {
                    self.clear_search(window, cx);
                }
            }
            ("a", true) => self.selection.extend(shown.iter().map(Capture::id)),
            ("space", _) if cur.is_some() => {
                self.toggle_select(cur.unwrap().id());
                self.anchor = Some(cur.unwrap().id());
            }
            ("enter", _) if cur.is_some() => activate(cur.unwrap(), cx),
            ("c", true) if cur.is_some() => files::copy_entry(cur.unwrap(), cx),
            ("delete", _) => {
                // Selection first: Delete on a staged batch must not silently delete
                // only the focused tile instead.
                if !self.selection.is_empty() {
                    self.confirm = Some(Confirm::DeleteSelected);
                } else if let Some(e) = cur {
                    page_capture::delete(vec![e.clone()], self.history.clone(), cx);
                }
            }
            ("left", false) => self.cursor = step(self.cursor, -1),
            ("right", false) => self.cursor = step(self.cursor, 1),
            ("up", false) => self.cursor = step(self.cursor, -(cols as isize)),
            ("down", false) => self.cursor = step(self.cursor, cols as isize),
            _ => return false,
        }
        if matches!(key, "left" | "right" | "up" | "down") {
            reveal_tile(&self.grid_scroll, self.cursor, self.layout);
        }
        true
    }

    /// The store and the list at once: the page shows the star before the file is written.
    fn set_favorite(&mut self, ids: Vec<Id>, favorite: bool, cx: &mut Context<Self>) {
        self.history.update(cx, |list, cx| {
            list.iter_mut().filter(|e| ids.contains(&e.id())).for_each(|e| e.favorite = favorite);
            cx.notify();
        });
        cx.background_spawn(async move {
            if let Err(e) = unisic_history::Store::default_location().and_then(|store| store.set_favorite(&ids, favorite)) {
                eprintln!("unisic: capture history: {e}");
            }
        })
        .detach();
    }

    fn star_selected(&mut self, favorite: bool, cx: &mut Context<Self>) {
        self.set_favorite(self.selection.iter().copied().collect(), favorite, cx);
    }

    fn copy_paths(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<String> = self.selected(cx).iter().filter(|e| saved(e)).map(|e| e.file.to_string_lossy().into_owned()).collect();
        if paths.is_empty() {
            return show_toast(cx, tr("Nothing to copy: none of the selected captures has a local file"), false);
        }
        let count = paths.len();
        files::copy_text(paths.join("\n"), cx);
        show_toast(cx, arg(tr("Copied %1 file paths"), &[&count]), false);
    }

    fn upload_selected(&mut self, cx: &mut Context<Self>) {
        let Some(upload) = after::UPLOAD_FILE else { return };
        let files: Vec<PathBuf> = self.selected(cx).iter().filter(|e| saved(e)).map(|e| e.file.clone()).collect();
        if files.is_empty() {
            return show_toast(cx, tr("Nothing to upload: none of the selected captures has a local file"), false);
        }
        files.iter().for_each(|file| upload(file, cx));
    }

    /// App.exportEntriesToZipDialog. `dest` skips the dialog, for the dev switch.
    fn export_zip(&mut self, dest: Option<PathBuf>, cx: &mut Context<Self>) {
        // Resolved first, so the dialog only opens when there is something to archive.
        let files: Vec<PathBuf> = self.selected(cx).iter().filter(|e| saved(e) && e.file.exists()).map(|e| e.file.clone()).collect();
        if files.is_empty() {
            return show_toast(cx, tr("None of the selected captures are saved on disk."), true);
        }
        let home = std::env::home_dir().unwrap_or_default();
        let asked = dest.is_none().then(|| cx.prompt_for_new_path_with(&home, Some("unisic-captures.zip"), Some(tr("Export captures to ZIP")), &unisic_kit::dialog::name_filters(tr("ZIP archive (*.zip)"))));
        cx.spawn(async move |_, cx| {
            let dest = match (dest, asked) {
                (Some(dest), _) => dest,
                (None, Some(asked)) => match unisic_kit::dialog::answer(asked, cx).await {
                    Some(dest) => dest,
                    None => return,
                },
                (None, None) => return,
            };
            cx.update(|cx| show_toast(cx, arg(tr("Exporting %1 captures…"), &[&files.len()]), false));
            let done = cx.background_spawn(async move { actions::export_zip(&files, &dest) }).await;
            cx.update(|cx| match done {
                Ok(said) => show_toast(cx, said, false),
                Err(said) => show_toast(cx, said, true),
            });
        })
        .detach();
    }

    /// The confirmation's destructive button.
    fn accept(&mut self, cx: &mut Context<Self>) {
        let gone = match self.confirm.take() {
            // Starred captures stay, both the entry and the file: the store keeps them.
            Some(Confirm::ClearAll) => self.clearable(cx),
            Some(Confirm::DeleteSelected) => self.selected(cx),
            None => return,
        };
        self.clear_selection();
        page_capture::delete(gone, self.history.clone(), cx);
    }

    fn run(&mut self, act: Act, e: &Capture, cx: &mut Context<Self>) {
        let file = e.file.clone();
        let hook = |hook: after::FileHook, cx: &mut Context<Self>| {
            if let Some(hook) = hook {
                hook(&file, cx);
            }
        };
        match act {
            Act::CopyAs(format) => match actions::copy_as_text(&e.file, &e.url, format) {
                Ok(text) => {
                    files::copy_text(text, cx);
                    show_toast(cx, tr("Copied to clipboard"), false);
                }
                Err(said) => show_toast(cx, said, true),
            },
            Act::Upload => hook(after::UPLOAD_FILE, cx),
            Act::Qr => {
                if let Some(qr) = after::SHOW_QR {
                    qr(&e.url, cx);
                }
            }
            Act::Pin => preview::open(&e.file, cx),
            Act::Ocr => hook(after::OCR_FILE, cx),
            Act::Print => hook(after::PRINT_FILE, cx),
            Act::Convert(format) => {
                let quality = page_capture::options(cx).quality;
                let history = self.history.clone();
                let converted = cx.background_spawn(async move {
                    // Each conversion is a second file beside the original, so the tile it makes is its own.
                    actions::convert(&file, format, quality).map(|(out, image)| unisic_history::record(&out, &image))
                });
                cx.spawn(async move |_, cx| {
                    let converted = converted.await;
                    cx.update(|cx| match converted {
                        Ok(entry) => {
                            show_toast(cx, arg(tr("Saved %1"), &[&files::file_name(&entry.file)]), false);
                            history.update(cx, |list, cx| {
                                list.insert(0, entry);
                                unisic_history::cap(list);
                                cx.notify();
                            });
                        }
                        Err(said) => {
                            let important = said != actions::already(format);
                            show_toast(cx, said, important);
                        }
                    });
                })
                .detach();
            }
            Act::Unsend => {
                if let Some((server, name)) = page_servers::funic::for_link(&e.delete_url, cx) {
                    page_servers::funic::delete_sent(server, name, cx);
                }
            }
            Act::Delete => page_capture::delete(vec![e.clone()], self.history.clone(), cx),
        }
    }

    fn menu(&self, e: &Capture, at: Option<usize>, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let items = menu_items(e, cx);
        // measureContentWidth: the widest row, never under 220.
        let width = items
            .iter()
            .map(|i| {
                let hint = if i.hint.is_empty() { 0. } else { 12. + text_width(window, i.hint, FONT_S, FontWeight::NORMAL, None) };
                10. + 17. + 10. + text_width(window, &i.label, FONT_M, FontWeight::NORMAL, None) + hint + 10. + 14.
            })
            .fold(220f32, f32::max)
            .ceil();
        let rows = items.into_iter().enumerate().map(|(ix, item)| {
            let (act, entry) = (item.act, e.clone());
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .when(item.separator, |d| d.child(div().mx(px(6.)).h(px(1.)).bg(DIVIDER)))
                .child(
                    div()
                        .id(("menu-row", ix))
                        .role(gpui::Role::MenuItem)
                        .aria_label(item.label.clone())
                        .h(px(36.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(RADIUS_S))
                        .text_size(px(FONT_M))
                        .text_color(rgb(TEXT_PRIMARY))
                        .when(!item.enabled, |d| d.opacity(0.4))
                        .hover_fade({
                            let enabled = item.enabled;
                            move |s| if enabled { s.bg(rgb(TERTIARY)) } else { s }
                        })
                        .when(item.enabled, |d| {
                            d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.menu = None;
                                this.run(act, &entry, cx);
                                cx.notify();
                            }))
                        })
                        // The keyboard's row, ringed as UFocusRing does.
                        .when(at == Some(ix), |d| d.border_1().border_color(rgb(ACCENT)).px(px(9.)))
                        .child(icon(item.icon, 17.))
                        .child(div().flex_1().min_w_0().truncate().child(item.label))
                        .when(!item.hint.is_empty(), |d| d.child(div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(item.hint))),
                )
        });
        let room = f32::from(window.viewport_size().height) - 16.;
        let place = match self.menu_at {
            // At the pointer, down and right, as a context menu.
            Some(p) => anchored().position(p).anchor(gpui::Anchor::TopLeft),
            // Up when there is room, as UFlyout: the strip sits at the tile's bottom edge.
            None => anchored().anchor(gpui::Anchor::BottomLeft).offset(point(px(0.), px(-4.))),
        };
        deferred(
            place.snap_to_window_with_margin(px(8.)).child(
                div()
                    .id("more-menu")
                    .debug_selector(|| "more-menu".into())
                    .occlude()
                    .w(px(width))
                    .max_h(px(room))
                    .overflow_y_scroll()
                    .p(px(5.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .rounded(px(RADIUS_M))
                    .map(|d| unisic_kit::kit::menu_surface(d, rgb(SURFACE_HI)))
                    .line_height(relative(1.36))
                    .font_weight(FontWeight::NORMAL)
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        cx.notify();
                    }))
                    .children(rows),
            ),
        )
        .with_priority(1)
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        row: usize,
        e: &Capture,
        grid: Grid,
        current: bool,
        now: &label::Zoned,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = e.id() as u64 as usize;
        let saved = saved(e);
        let selected = self.selection.contains(&e.id());
        let selecting = !self.selection.is_empty();
        let kind = e.kind.as_str();
        let file_name = files::file_name(&e.file);
        let badge: SharedString = if kind != "image" {
            if saved { file_name.rsplit('.').next().unwrap_or("").to_uppercase().into() } else if kind == "gif" { tr("GIF").into() } else { "VIDEO".into() }
        } else if !e.url.is_empty() {
            "UPLOADED".into()
        } else {
            "".into()
        };
        let name: String = if !e.url.is_empty() {
            e.url.clone()
        } else if saved {
            file_name
        } else {
            tr("(not saved)").into()
        };
        let time = label::tile_time(e.time, now);
        let dims = if kind == "image" && e.width > 0 { format!("{}×{}", e.width, e.height) } else { String::new() };
        let size = if e.size > 0 { label::size_text(e.size) } else { String::new() };
        let meta = [&time, &dims, &size].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        let kind_label = match kind {
            "image" => tr("Image"),
            "gif" => tr("GIF"),
            "video" => trc("HistoryPage", "Recording"),
            other => other,
        };
        // The tile's spoken identity: file name or link, kind, time.
        let spoken = if time.is_empty() { arg(tr("%1, %2"), &[&name, &kind_label]) } else { arg(tr("%1, %2, %3"), &[&name, &kind_label, &time]) };
        // Inside a disabled strip every button reads disabled too, as `enabled` propagates in QML.
        let live = !selecting;
        let strip_button = |key: &'static str, glyph: &'static str, name: &'static str, enabled: bool, run: fn(&mut Self, &Capture, &mut Context<Self>), cx: &mut Context<Self>| {
            let entry = e.clone();
            small_button((key, id), glyph, name, enabled && live, cx.listener(move |this, _, _, cx| run(this, &entry, cx)))
        };
        let mut strip_buttons = vec![
            strip_button("copy", "content-copy", if kind == "image" { tr("Copy image") } else { tr("Copy file") }, saved, |_, e, cx| files::copy_entry(e, cx), cx),
            strip_button(
                "link",
                "globe",
                tr("Copy link"),
                !e.url.is_empty(),
                |_, e, cx| files::copy_link(e.url.clone(), cx),
                cx,
            ),
            strip_button("open", "folder-open", tr("Open file"), saved, |_, e, cx| cx.open_with_system(&e.file), cx),
        ];
        if kind == "image" && saved {
            strip_buttons.push(strip_button(
                "edit",
                "edit",
                tr("Edit (overwrites the file on save)"),
                after::EDIT_FILE.is_some(),
                |_, e, cx| after::EDIT_FILE.iter().for_each(|edit| edit(&e.file, cx)),
                cx,
            ));
        }
        if kind != "image" && saved {
            strip_buttons.push(strip_button(
                "trim",
                "cut",
                trc("HistoryPage", "Trim recording"),
                after::TRIM_FILE.is_some(),
                |_, e, cx| after::TRIM_FILE.iter().for_each(|trim| trim(&e.file, cx)),
                cx,
            ));
        }
        let menu_open = self.menu.filter(|(open, _)| *open == e.id());
        let entry_id = e.id();
        let more = div()
            .relative()
            .child(
                menu_button(("more", id), live)
                    .when(live, |b| {
                        b.tooltip(tip(tr("More"))).on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.menu = if this.menu.is_some_and(|(open, _)| open == entry_id) { None } else { Some((entry_id, None)) };
                            this.menu_at = None;
                            // The menu's keys come through the grid.
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }))
                    })
                    .when(menu_open.is_some(), |b| b.bg(alpha(ACCENT, 0.18))),
            )
            .children(menu_open.map(|(_, at)| div().absolute().top_0().left_0().child(self.menu(e, at, window, cx))));

        let (entry, drag_file, drag_thumb) = (e.clone(), Arc::<Path>::from(e.file.as_path()), e.thumb.as_deref().map(Arc::<Path>::from));
        let thumb = mark(tile_box(id, grid, if kind == "image" { "image" } else { "camera-video" }, menu_open.is_some()), "thumb", row)
            .when(saved, |d| drag_out(d.cursor_pointer(), drag_file, drag_thumb))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.click_tile(row, &entry, ev, window, cx);
                cx.notify();
            }))
            // A right click opens the More menu where the pointer is, on release: until
            // then it may still become a drag that selects.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.sweep = Some(Sweep { from: entry_id, before: this.selection.clone(), moved: false });
                    window.focus(&this.focus, cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if this.sweep.is_some() {
                    this.sweep_to(row, ev, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseUpEvent, _, cx| {
                    if live && this.sweep.take().is_some_and(|s| !s.moved && s.from == entry_id) {
                        this.menu = Some((entry_id, None));
                        this.menu_at = Some(ev.position);
                        cx.notify();
                    }
                }),
            )
            .children(e.thumb.as_deref().map(|t| thumbnail(Arc::<Path>::from(t))))
            .when(selected, |d| d.child(tile_ring()))
            .when(!badge.is_empty(), |d| d.child(tile_badge(badge, grid)))
            .child(
                mark(tile_check(id, selected), "select", row)
                    .aria_label(tr("Select this capture"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_select(entry_id);
                        this.anchor = Some(entry_id);
                        cx.notify();
                    })),
            )
            .child({
                let favorite = e.favorite;
                mark(tile_star(id, favorite), "star", row)
                    .aria_label(tr("Star this capture"))
                    .aria_description(tr("Starred captures survive Clear all"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_favorite(vec![entry_id], !favorite, cx);
                    }))
            })
            .child(tile_strip(selecting, strip_buttons.into_iter().chain([more.into_any_element()])));

        let text = TileText { spoken, name, ink: rgb(if e.url.is_empty() { TEXT_PRIMARY } else { ACCENT }), meta, starred: e.favorite };
        tile(id, grid, text, thumb, selected, current, window)
    }

    fn confirm_dialog(&self, which: Confirm, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (title, text, ok) = match which {
            Confirm::ClearAll if self.filter.filtering() => (
                tr("Clear only what is shown?"),
                arg(
                    tr("Captures that go to the trash: %1. Everything the filter hides stays.\n\nStarred (favorite) captures are kept, both the entry and the file."),
                    &[&self.clearable(cx).len()],
                ),
                tr("Clear shown"),
            ),
            Confirm::ClearAll => (
                tr("Clear the whole history?"),
                tr("This removes every history entry AND moves the capture files to the trash.\n\nStarred (favorite) captures are kept, both the entry and the file.").into(),
                tr("Clear all"),
            ),
            Confirm::DeleteSelected => (
                tr("Delete the selected captures?"),
                tr("This moves the selected capture files to the trash.\n\nStarred (favorite) captures in the selection are kept - un-star them first.").into(),
                tr("Delete"),
            ),
        };
        let close = cx.listener(|this, _, _, cx| {
            this.confirm = None;
            cx.notify();
        });
        let accept = cx.listener(|this, _, _, cx| {
            this.accept(cx);
            cx.notify();
        });
        confirm_dialog(title, text, ok, close, accept, window, cx)
    }
}

// Names a tile's control for the tests, which find it by "<part>-<row>" to press it.
#[cfg(test)]
fn mark(d: Stateful<Div>, part: &str, row: usize) -> Stateful<Div> {
    let name = format!("{part}-{row}");
    d.debug_selector(move || name)
}
#[cfg(not(test))]
fn mark(d: Stateful<Div>, _: &str, _: usize) -> Stateful<Div> {
    d
}

fn saved(e: &Capture) -> bool {
    !e.file.as_os_str().is_empty()
}

fn activate(e: &Capture, cx: &mut App) {
    if saved(e) {
        page_capture::open_capture(&e.file, cx);
    }
}

/// The More menu of one tile, UMenuButton.actions in HistoryPage.qml. A row whose
/// feature is not ported yet (see the hooks in page_capture::after) is there, disabled.
fn menu_items(e: &Capture, cx: &App) -> Vec<MenuItem> {
    let image = e.kind == "image" && saved(e);
    let mut items: Vec<MenuItem> = Vec::new();
    let mut push = |label: &str, icon: &'static str, enabled: bool, hint: &'static str, separator: bool, act: Act| {
        items.push(MenuItem { label: label.to_string().into(), icon, enabled, hint, separator, act });
    };
    let mut any = false;
    if image {
        push(tr("File path"), "document-open", true, "", false, Act::CopyAs("path"));
        // Only with the upload's link: a browser shows no local image outside the page's folder.
        if !e.url.is_empty() {
            push(tr("Markdown image"), "text-marked", true, "", false, Act::CopyAs("markdown"));
            push(tr("HTML image"), "text-html", true, "", false, Act::CopyAs("html"));
        }
        any = true;
    }
    if saved(e) {
        push(tr("Upload"), "upload-cloud", after::UPLOAD_FILE.is_some(), "", any, Act::Upload);
        any = true;
    }
    if !e.url.is_empty() {
        push(tr("Show QR code"), "view-preview", after::SHOW_QR.is_some(), "", any, Act::Qr);
    }
    if image {
        push(tr("Pin as floating preview"), "window-pin", true, "", false, Act::Pin);
        push(tr("Copy text (OCR)"), "ocr", after::OCR_FILE.is_some(), "", false, Act::Ocr);
        push(tr("Print…"), "document-print", after::PRINT_FILE.is_some(), "", false, Act::Print);
        // The format the file already is stays out: it would be a copy under another
        // name. GIF is greyed with the reason when ffmpeg is absent.
        let own = e.file.extension().unwrap_or_default().to_string_lossy().to_lowercase().replace("jpeg", "jpg");
        let ffmpeg = unisic_after::save::ffmpeg_available();
        let mut first = true;
        for (code, name) in [("png", "PNG"), ("jpg", "JPEG"), ("webp", "WebP"), ("gif", tr("GIF"))] {
            if code == own {
                continue;
            }
            let needs = code == "gif" && !ffmpeg;
            push(&arg(tr("Convert to %1"), &[&name]), "document-save", !needs, if needs { tr("Needs ffmpeg") } else { "" }, first, Act::Convert(code));
            first = false;
        }
    }
    if saved(e) && !image {
        push(tr("Play in a small window (picture in picture)"), "window-pin", true, "", false, Act::Pin);
    }
    let sent = page_servers::funic::for_link(&e.delete_url, cx).is_some();
    if sent {
        push(tr("Delete from Funic"), "folder-cloud", true, "", true, Act::Unsend);
    }
    let delete = if e.favorite { tr("Starred. Unstar to allow deleting") } else { tr("Delete (moves file to trash)") };
    push(delete, "edit-delete", !e.favorite, "", !sent, Act::Delete);
    items
}

impl Render for HistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(script) = self.dev.take() {
            cx.spawn_in(window, async move |this, cx| {
                for step in script.split(';') {
                    cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                    if this.update_in(cx, |this, window, cx| this.dev_step(step, window, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        // Alone, so no key or button of the hidden list can act on it.
        if let Some(trash) = &self.trash {
            return trash.clone().into_any_element();
        }
        let (page_w, page_h) = page_size(window);
        let compact = page_h < 760.;

        let total = self.history.read(cx).len();
        let shown = self.shown(cx);
        let selected = self.selection.len();
        let count = match (total, self.filter.filtering()) {
            (0, _) => String::new(),
            (_, true) => arg(tr("%1 of %2"), &[&shown.len(), &total]),
            (_, false) => arg(tr("%1 items"), &[&total]),
        };
        let searching = !self.search.read(cx).text().is_empty();
        let (clear, nothing) = match self.filter.filtering() {
            true => (tr("Clear shown"), shown.iter().all(|e| e.favorite)),
            false => (tr("Clear all"), total == 0),
        };

        // The search field is the one elastic control: it gives width back before the
        // title has to elide.
        let mut search = text_field("history-search", "", tr("Search name or link"), "magnify")
            .input(&self.search)
            .clear_on_escape()
            .on_change(cx.listener(|this, text: &str, _, cx| {
                this.filter.search = text.trim().to_string();
                cx.notify();
            }))
            .min_w(px(130.))
            .h(px(36.));
        search.style().flex_shrink = Some(1000.);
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
                    .child(page_title(tr("History")))
                    // Keeps its line when empty, so the header never changes height.
                    .child(div().min_h(px(18.)).truncate().text_size(px(13.)).text_color(TEXT_SECONDARY).child(count)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(search)
                    .when(searching, |d| {
                        d.child(div().id("clear-search-tip").tooltip(tip(tr("Clear search"))).child(icon_button("clear-search", "close", 14., false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.clear_search(window, cx);
                                cx.notify();
                            }),
                        )))
                    })
                    .child(
                        header_button("open-trash", tr("Trash"), "line-trash", "")
                            .debug_selector(|| "open-trash".into())
                            .on_click(cx.listener(|this, _, window, cx| this.open_trash(window, cx))),
                    )
                    .child(header_button("clear-all", clear, "line-eraser", "").map(|b| {
                        if nothing {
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
                        &KINDS.map(|k| trc("HistoryPage", k.0)),
                        KINDS.iter().position(|k| k.1 == self.filter.kind),
                        cx.listener(|this, ix: &usize, _, cx| {
                            this.filter.kind = KINDS[*ix].1.into();
                            cx.notify();
                        }),
                    )
                    .aria_label(tr("Capture type"))
                    .w(px(8. + 6. * seg_w + 5. * 2.)),
                )
                .child(div().w(px(4.)).h(px(36.)))
                .child(filter_toggle("starred", "star-filled", tr("Starred"), self.filter.favorites).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.filter.favorites ^= true;
                        cx.notify();
                    },
                )))
                .child(filter_toggle("uploaded", "globe", trc("HistoryPage", "Uploaded"), self.filter.uploaded).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.filter.uploaded ^= true;
                        cx.notify();
                    },
                )))
        } else {
            // Icon-only: seven labelled actions overflow the window in longer languages.
            let action = |id: &'static str, glyph: &'static str, name: &'static str, live: bool, run: fn(&mut Self, &mut Context<Self>), cx: &mut Context<Self>| {
                small_button(id, glyph, trc("HistoryPage", name), live, cx.listener(move |this, _, _, cx| {
                    run(this, cx);
                    cx.notify();
                }))
            };
            let actions = [
                action("sel-star", "star-filled", "Star", true, |this, cx| this.star_selected(true, cx), cx),
                action("sel-unstar", "star", "Unstar", true, |this, cx| this.star_selected(false, cx), cx),
                action("sel-copy", "content-copy", "Copy paths", true, Self::copy_paths, cx),
                action("sel-upload", "upload-cloud", "Upload", after::UPLOAD_FILE.is_some(), Self::upload_selected, cx),
                action("sel-zip", "document-save", "Export ZIP", true, |this, cx| this.export_zip(None, cx), cx),
                action("sel-delete", "edit-delete", "Delete", true, |this, _| this.confirm = Some(Confirm::DeleteSelected), cx),
            ];
            let cancel = action("sel-cancel", "close", "Cancel", true, |this, _| this.clear_selection(), cx);
            selection_bar(arg(tr("%1 selected"), &[&selected]), actions, cancel)
        };

        let layout = Grid::new(page_w);
        let cols = layout.cols;
        self.layout = (cols, layout.cell.1);
        self.cursor = self.cursor.min(shown.len().saturating_sub(1));
        let now = label::Zoned::now();
        // The date heading follows whichever row is topmost, as GridView.indexAt does.
        let (top_row, in_view) = layout.in_view(&self.grid_scroll, page_h, shown.len());
        let heading = shown.get(top_row * cols).map_or(String::new(), |e| label::date_group(e.time, &now));
        let focused = self.focus.is_focused(window);
        let tiles = shown
            .iter()
            .enumerate()
            .skip(in_view.start * cols)
            .take(in_view.len() * cols)
            .map(|(row, e)| self.tile(row, e, layout, focused && row == self.cursor, &now, window, cx))
            .collect::<Vec<_>>();

        let empty = (total == 0 || shown.is_empty()).then(|| {
            if total == 0 {
                return empty_grid("line-history", tr("Nothing here yet. Captures and recordings will appear here with thumbnails."), None);
            }
            let reset = button("reset-filters", tr("Reset filters"), "", Variant::Tonal, true).on_click(cx.listener(|this, _, window, cx| {
                this.clear_search(window, cx);
                this.filter = Filter::default();
                cx.notify();
            }));
            empty_grid("line-search", tr("No capture matches the current search and filters."), Some(reset))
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
                    .image_cache(unisic_kit::kit::drawn_only("thumbs"))
                    .id("history-grid")
                    .role(gpui::Role::List)
                    .aria_label(tr("Capture history"))
                    .aria_description(tr("Arrow keys move, Space selects, Return opens, Delete removes"))
                    // The grid is the tab stop, not its tiles: Tab would otherwise walk a
                    // hundred captures one by one.
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::on_key))
                    .mt(px(10.))
                    .ml(px(-8.))
                    .w(px(layout.width))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.grid_scroll)
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        if this.menu.take().is_some() {
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(MouseButton::Right, cx.listener(|this, _, _, _| this.sweep = None))
                    .on_mouse_up_out(MouseButton::Right, cx.listener(|this, _, _, _| this.sweep = None))
                    // A click past the tiles deselects, like a file manager.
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
            .into_any_element()
    }
}

// The kind segments share one width, the widest label's, as QML's segWidth.
fn seg_width(window: &Window) -> f32 {
    let widest = KINDS
        .iter()
        .map(|(label, _)| text_width(window, trc("HistoryPage", label), FONT_S, FontWeight::SEMIBOLD, None))
        .fold(0., f32::max);
    widest.ceil() + 28.
}

// ---- unisic-kit primitives this page needs that kit.rs does not have yet ----
// gpui borders take layout space and QML's do not, so paddings below are the
// QML inset minus the 1 px border.

// FilterToggle.
fn filter_toggle(id: &'static str, icon_name: &'static str, label: &'static str, checked: bool) -> unisic_kit::anim::Animated<Stateful<Div>> {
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
        .when(checked, |d| d.bg(control_fill(rgb(SECONDARY))).text_color(rgb(TEXT_PRIMARY)))
        .when(!checked, |d| d.bg(control_fill(rgb(PRIMARY))).text_color(TEXT_SECONDARY))
        .hover_fade(move |s| if checked { s } else { s.bg(control_fill(rgb(SURFACE_TOP))) })
        .child(icon(icon_name, 14.).text_color(if checked { rgb(ACCENT) } else { TEXT_SECONDARY.rgba() }))
        .child(label)
}

// UMenuButton, flat and icon-only at 30 px, menu closed.
fn menu_button(id: impl Into<ElementId>, enabled: bool) -> unisic_kit::anim::Animated<Stateful<Div>> {
    div()
        .id(id)
        .size(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_M))
        .when(enabled, |d| d.cursor_pointer())
        .hover_fade(move |s| if enabled { s.bg(alpha(ACCENT, 0.18)) } else { s })
        .when(!enabled, |d| d.opacity(0.4))
        .child(icon("view-more", 18.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};

    // The page in gpui's headless window over six captures with no files, and a data
    // folder of the tests' own, so a star or a delete never reaches the user's history.
    fn page(cx: &mut TestAppContext) -> (Entity<HistoryPage>, VisualTestContext) {
        page_of(6, cx)
    }

    fn page_of(n: u64, cx: &mut TestAppContext) -> (Entity<HistoryPage>, VisualTestContext) {
        let dir = std::env::temp_dir().join(format!("unisic-page-history-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Every test sets the same value, so the race between them is harmless.
        unsafe { std::env::set_var("UNISIC_DATA", &dir) };
        cx.update(unisic_kit::input::bind_text_keys);
        let image = image::RgbaImage::new(4, 4);
        let list: Vec<Capture> = (0..n)
            .map(|i| {
                let mut e = Capture::new(&dir.join(format!("shot-{i}.png")), &image);
                e.time = e.time - std::time::Duration::from_secs(i);
                e
            })
            .collect();
        let history = cx.new(|_| list);
        let (view, cx) = cx.add_window_view(|_, cx| HistoryPage::new(history, cx));
        cx.simulate_resize(gpui::size(px(1060.), px(700.)));
        cx.run_until_parked_with_frame();
        (view, cx)
    }

    fn press(name: &'static str, modifiers: Modifiers, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on the page")).center();
        cx.simulate_click(at, modifiers);
        cx.run_until_parked_with_frame();
    }

    // The selected rows of the list as shown, in order.
    fn picked(view: &Entity<HistoryPage>, cx: &mut VisualTestContext) -> Vec<usize> {
        view.update(cx, |v, cx| v.shown(cx).iter().enumerate().filter(|(_, e)| v.selection.contains(&e.id())).map(|(i, _)| i).collect())
    }

    #[gpui::test]
    fn only_the_rows_near_the_view_are_built_and_the_list_keeps_its_full_height(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page_of(500, cx);
        let (cols, cell_h) = view.read_with(cx, |v, _| v.layout);
        assert!(cx.debug_bounds("thumb-0").is_some());
        assert!(cx.debug_bounds(Box::leak(format!("thumb-{}", 10 * cols).into_boxed_str())).is_none());
        // The far end of the list is reachable: the box is as tall as every row.
        let max = view.read_with(cx, |v, _| f32::from(v.grid_scroll.max_offset().y));
        assert!(max >= (500usize.div_ceil(cols) - 4) as f32 * cell_h, "{max}");
        view.read_with(cx, |v, _| v.grid_scroll.set_offset(point(px(0.), px(-50. * cell_h))));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();
        let row50 = Box::leak(format!("thumb-{}", 50 * cols).into_boxed_str());
        let shown = cx.debug_bounds(row50).expect("row 50 is built once scrolled to");
        assert!(cx.debug_bounds("thumb-0").is_none(), "row 0 is still built");
        // Drawn where row 50 is: the built rows start at their own place, not the top.
        assert!(f32::from(shown.top()) < 300., "{shown:?}");
    }

    #[gpui::test]
    fn a_wheel_notch_glides_the_grid_120_px_and_a_held_middle_button_scrolls_it(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page_of(40, cx);
        let none = Modifiers::default();
        let top = |cx: &mut VisualTestContext| -f32::from(view.update(cx, |v, _| v.grid_scroll.offset().y));
        // Frames 16 ms apart, as many as `n`.
        // The wheel's glide runs on the test clock, the middle button on the real one.
        let frames = |n: usize, cx: &mut VisualTestContext| {
            for _ in 0..n {
                std::thread::sleep(std::time::Duration::from_millis(16));
                cx.advance_clock(std::time::Duration::from_millis(16));
                cx.update(|window, cx| window.run_next_frame_callbacks(cx));
                cx.run_until_parked_with_frame();
            }
        };
        let at = cx.debug_bounds("thumb-0").expect("a tile").center();
        cx.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(point(0., -3.)), ..Default::default() });
        // Not a jump: the notch's 120 px glide in.
        assert!(top(cx) < 120., "{}", top(cx));
        frames(20, cx);
        assert_eq!(top(cx), 120.);
        cx.simulate_mouse_down(at, MouseButton::Middle, none);
        cx.simulate_mouse_move(at + point(px(0.), px(40.)), MouseButton::Middle, none);
        frames(5, cx);
        // The release draws the frame still due first.
        cx.simulate_mouse_up(at, MouseButton::Middle, none);
        let held = top(cx);
        assert!(held > 140., "{held}");
        frames(5, cx);
        assert_eq!(top(cx), held);
    }

    #[gpui::test]
    fn clicks_select_with_ctrl_extend_with_shift_and_toggle_once_a_batch_is_staged(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        let none = Modifiers::default();
        press("thumb-1", Modifiers::control(), cx);
        assert_eq!(picked(&view, cx), [1]);
        press("thumb-4", Modifiers::shift(), cx);
        assert_eq!(picked(&view, cx), [1, 2, 3, 4]);
        // A plain click on a staged batch toggles, it does not open the capture.
        press("thumb-2", none, cx);
        assert_eq!(picked(&view, cx), [1, 3, 4]);
        press("thumb-5", none, cx);
        assert_eq!(picked(&view, cx), [1, 3, 4, 5]);
        // Shift goes from the last tile clicked, backwards too.
        press("thumb-3", Modifiers::shift(), cx);
        assert_eq!(picked(&view, cx), [1, 3, 4, 5]);
        press("thumb-0", Modifiers::shift(), cx);
        assert_eq!(picked(&view, cx), [0, 1, 2, 3, 4, 5]);
    }

    #[gpui::test]
    fn clear_all_takes_only_what_the_filter_shows_and_never_a_starred_capture(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        view.update(cx, |v, cx| {
            v.history.update(cx, |list, _| {
                list[1].kind = "gif".into();
                list[2].kind = "gif".into();
                list[2].favorite = true;
                list[3].kind = "video".into();
            });
            let ids: Vec<Id> = v.history.read(cx).iter().map(Capture::id).collect();
            let gone = |v: &HistoryPage, cx: &App| v.clearable(cx).iter().map(Capture::id).collect::<Vec<_>>();
            v.filter.kind = "gif".into();
            assert_eq!(gone(v, cx), [ids[1]]);
            v.filter.kind = "image".into();
            assert_eq!(gone(v, cx), [ids[0], ids[4], ids[5]]);
            v.filter.kind.clear();
            assert_eq!(gone(v, cx), [ids[0], ids[1], ids[3], ids[4], ids[5]]);
            v.filter.favorites = true;
            assert!(gone(v, cx).is_empty());
        });
    }

    #[gpui::test]
    fn shift_extends_from_the_entry_clicked_even_after_the_rows_move(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        press("thumb-1", Modifiers::control(), cx);
        // A capture arrives on top: the anchor's entry is row 2 now.
        view.update(cx, |v, cx| {
            let dir = std::env::temp_dir().join(format!("unisic-page-history-test-{}", std::process::id()));
            let mut newest = Capture::new(&dir.join("shot-new.png"), &image::RgbaImage::new(4, 4));
            newest.time = newest.time + std::time::Duration::from_secs(60);
            v.history.update(cx, |list, cx| {
                list.insert(0, newest);
                cx.notify();
            });
        });
        cx.run_until_parked_with_frame();
        press("thumb-4", Modifiers::shift(), cx);
        assert_eq!(picked(&view, cx), [2, 3, 4]);
        // Deleted elsewhere (the capture card), the batch leaves no anchor: Shift only toggles.
        view.update(cx, |v, cx| v.history.update(cx, |list, cx| {
            list.drain(2..=4);
            cx.notify();
        }));
        cx.run_until_parked_with_frame();
        assert_eq!(picked(&view, cx), [] as [usize; 0]);
        press("thumb-3", Modifiers::shift(), cx);
        assert_eq!(picked(&view, cx), [3]);
    }

    #[gpui::test]
    fn the_check_box_and_the_star_act_without_opening_the_capture(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        let none = Modifiers::default();
        press("select-2", none, cx);
        assert_eq!(picked(&view, cx), [2]);
        press("select-2", none, cx);
        assert_eq!(picked(&view, cx), [] as [usize; 0]);
        press("star-3", none, cx);
        assert!(view.update(cx, |v, cx| v.shown(cx)[3].favorite));
        // The star selects nothing.
        assert_eq!(picked(&view, cx), [] as [usize; 0]);
        press("star-3", none, cx);
        assert!(!view.update(cx, |v, cx| v.shown(cx)[3].favorite));
    }

    #[gpui::test]
    fn the_grid_keys_move_select_and_ask_before_deleting_a_batch(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        // The click gives the grid the keyboard and puts the cursor on its tile.
        press("thumb-0", Modifiers::control(), cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(picked(&view, cx), [] as [usize; 0]);
        cx.simulate_keystrokes("right right space");
        assert_eq!(view.update(cx, |v, _| v.cursor), 2);
        assert_eq!(picked(&view, cx), [2]);
        cx.simulate_keystrokes("left space");
        assert_eq!(picked(&view, cx), [1, 2]);
        // Past the ends the cursor stays.
        cx.simulate_keystrokes("left left left");
        assert_eq!(view.update(cx, |v, _| v.cursor), 0);
        let cols = view.update(cx, |v, _| v.layout.0);
        cx.simulate_keystrokes("down");
        assert_eq!(view.update(cx, |v, _| v.cursor), if cols < 6 { cols } else { 0 });
        cx.simulate_keystrokes("ctrl-a");
        assert_eq!(picked(&view, cx), [0, 1, 2, 3, 4, 5]);
        // Delete on a batch asks; Return does not confirm, Escape backs out and keeps the batch.
        cx.simulate_keystrokes("delete");
        assert!(view.update(cx, |v, _| matches!(v.confirm, Some(Confirm::DeleteSelected))));
        cx.simulate_keystrokes("enter");
        assert!(view.update(cx, |v, _| v.confirm.is_some()));
        cx.simulate_keystrokes("escape");
        assert!(view.update(cx, |v, _| v.confirm.is_none()));
        assert_eq!(view.update(cx, |v, cx| v.shown(cx).len()), 6);
        assert_eq!(picked(&view, cx).len(), 6);
        cx.simulate_keystrokes("escape");
        assert_eq!(picked(&view, cx), [] as [usize; 0]);
    }

    #[gpui::test]
    fn a_right_click_on_a_tile_opens_its_more_menu_at_the_pointer(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        let at = cx.debug_bounds("thumb-2").expect("a tile").center();
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        let id = view.update(cx, |v, cx| v.shown(cx)[2].id());
        assert_eq!(view.update(cx, |v, _| v.menu), Some((id, None)));
        cx.run_until_parked_with_frame();
        let menu = cx.debug_bounds("more-menu").expect("the menu is drawn");
        assert!((menu.origin.x - at.x).abs() < px(9.) && (menu.origin.y - at.y).abs() < px(9.), "{menu:?} at {at:?}");
        // Nothing got selected or opened on the way.
        assert_eq!(picked(&view, cx), [] as [usize; 0]);
    }

    #[gpui::test]
    fn a_right_drag_selects_the_tiles_it_passes_and_opens_no_menu(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        let none = Modifiers::default();
        let at = |n: &'static str, cx: &mut gpui::VisualTestContext| cx.debug_bounds(n).expect("a tile").center();
        let (one, two, three) = (at("thumb-1", cx), at("thumb-2", cx), at("thumb-3", cx));
        press("thumb-0", Modifiers::control(), cx);
        cx.simulate_mouse_down(one, MouseButton::Right, none);
        cx.simulate_mouse_move(one + point(px(4.), px(0.)), MouseButton::Right, none);
        assert_eq!(picked(&view, cx), [0]);
        cx.simulate_mouse_move(three, MouseButton::Right, none);
        assert_eq!(picked(&view, cx), [0, 1, 2, 3]);
        // Backing out lets go of a tile, and keeps what was selected before the drag.
        cx.simulate_mouse_move(two, MouseButton::Right, none);
        assert_eq!(picked(&view, cx), [0, 1, 2]);
        cx.simulate_mouse_up(two, MouseButton::Right, none);
        assert_eq!(view.update(cx, |v, _| v.menu), None);
        // Released, the pointer selects nothing more.
        cx.simulate_mouse_move(three, None, none);
        assert_eq!(picked(&view, cx), [0, 1, 2]);
    }

    #[gpui::test]
    fn the_trash_takes_the_keys_from_the_hidden_list_and_gives_them_back(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        press("select-1", Modifiers::default(), cx);
        press("open-trash", Modifiers::default(), cx);
        assert!(cx.debug_bounds("thumb-0").is_none(), "the history is still drawn");
        cx.simulate_keystrokes("ctrl-a space delete enter");
        view.read_with(cx, |v, cx| {
            assert!(v.trash.is_some() && v.selection.is_empty() && !v.modal_open());
            assert_eq!(v.history.read(cx).len(), 6);
        });
        cx.simulate_keystrokes("escape");
        assert!(view.read_with(cx, |v, _| v.trash.is_none()));
        // The history has the keyboard again.
        cx.simulate_keystrokes("ctrl-a");
        assert_eq!(picked(&view, cx).len(), 6);
    }

    #[gpui::test]
    fn the_more_menu_walks_only_its_live_rows(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        press("thumb-0", Modifiers::control(), cx);
        cx.simulate_keystrokes("escape");
        let (id, live) = view.update(cx, |v, cx| {
            let e = v.shown(cx)[0].clone();
            v.menu = Some((e.id(), None));
            cx.notify();
            let items = menu_items(&e, cx);
            (e.id(), (0..items.len()).filter(|&i| items[i].enabled).collect::<Vec<_>>())
        });
        assert!(!live.is_empty());
        cx.simulate_keystrokes("down");
        assert_eq!(view.update(cx, |v, _| v.menu), Some((id, Some(live[0]))));
        cx.simulate_keystrokes("up");
        assert_eq!(view.update(cx, |v, _| v.menu), Some((id, live.last().copied())));
        // The arrows are the menu's while it is open, not the grid's.
        assert_eq!(view.update(cx, |v, _| v.cursor), 0);
        cx.simulate_keystrokes("escape");
        assert_eq!(view.update(cx, |v, _| v.menu), None);
    }

    #[gpui::test]
    fn the_more_menu_closes_when_its_entry_changes_and_skips_stale_or_disabled_rows(cx: &mut TestAppContext) {
        let (view, ref mut cx) = page(cx);
        press("thumb-0", Modifiers::control(), cx);
        cx.simulate_keystrokes("escape");
        let id = view.update(cx, |v, cx| {
            let e = v.shown(cx)[0].clone();
            v.menu = Some((e.id(), Some(menu_items(&e, cx).len() - 1)));
            cx.notify();
            e.id()
        });
        // An upload finishes and the file is trashed, shrinking the entry's menu items.
        view.update(cx, |v, cx| {
            v.history.update(cx, |list, cx| {
                list[0].url = "https://h.test/x".into();
                list[0].file = PathBuf::new();
                cx.notify();
            });
        });
        cx.run_until_parked_with_frame();
        assert_eq!(view.update(cx, |v, _| v.menu), None);

        // An out-of-range index never panics on Enter.
        view.update(cx, |v, cx| {
            v.menu = Some((id, Some(99)));
            cx.notify();
        });
        cx.simulate_keystrokes("enter");
        assert_eq!(view.update(cx, |v, _| v.menu), None);
        assert_eq!(view.update(cx, |v, cx| v.shown(cx).len()), 6);

        // A disabled row (Delete on a starred entry) is never run on Enter.
        view.update(cx, |v, cx| {
            v.history.update(cx, |list, cx| {
                list[0].favorite = true;
                cx.notify();
            });
        });
        cx.run_until_parked_with_frame();
        view.update(cx, |v, cx| {
            let delete_ix = menu_items(&v.shown(cx)[0], cx).len() - 1;
            v.menu = Some((id, Some(delete_ix)));
            cx.notify();
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked_with_frame();
        assert_eq!(view.update(cx, |v, cx| v.shown(cx).len()), 6);
    }

    #[test]
    fn the_loader_still_loads_without_a_watch_and_retries_a_read_error() {
        let dir = std::env::temp_dir().join(format!("unisic-page-history-loader-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A directory at history.json forces store.load() to fail transiently on every OS.
        let blocker = dir.join("history.json");
        std::fs::create_dir_all(&blocker).unwrap();
        let store = unisic_history::Store::new(dir.clone());
        let (tx, rx) = async_channel::bounded(1);
        let worker = std::thread::spawn(move || {
            follow_loop(
                &store,
                &tx,
                unisic_history::Watch::polling(),
                std::time::Duration::from_millis(10),
                std::time::Duration::from_millis(40),
            );
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(matches!(rx.try_recv(), Err(async_channel::TryRecvError::Empty)));
        // Once the transient error clears, the same thread loads the list without restarting.
        std::fs::remove_dir(&blocker).unwrap();
        let shot = dir.join("shot.png");
        let image = image::RgbaImage::new(4, 4);
        image.save(&shot).unwrap();
        unisic_history::Store::new(dir.clone()).add(&shot, &image).unwrap();
        // A look between the two steps above finds no history yet and sends an empty list first.
        let list = std::iter::repeat_with(|| rx.recv_blocking().expect("loader recovered and sent list")).find(|list| !list.is_empty()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].file, shot);
        drop(rx);
        let _ = worker.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
