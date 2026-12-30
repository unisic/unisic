//! Funic: the files on a connected Funic server, as History shows the captures on this
//! computer. What is deleted here goes to the server's trash, which is the second tab.

mod details;
mod options;
mod previews;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, FontWeight, KeyDownEvent, Role, ScrollHandle, Stateful, Task, Window, div, point,
    prelude::*, px, relative,
};
use page_capture::files;
use page_servers::funic;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    time::Duration,
};
use unisic_history::{
    filter::rows_between,
    label::{self, Timestamp, Zoned},
};
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{
    combo::combo_box,
    feedback::{show_toast, tip},
    flick::Flick,
    input::{TextInput, text_field},
    kit::*,
    theme::*,
    tiles::*,
};
use unisic_upload::{
    Job,
    funic::{Collection, Fail, Item, Options, Query, Server, Space},
};

/// Files asked for at a time, and the most the server gives at once.
const PAGE: usize = 120;
const MOST: usize = 1000;
/// Previews downloaded side by side.
const FETCHES: usize = 4;
const TYPING: Duration = Duration::from_millis(250);
/// How often the list is read again while the server compresses one of its files.
const POLL: Duration = Duration::from_secs(10);
/// Between two questions about changes, so many at once are not a request each, and after a failed one.
const PAUSE: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(10);
/// Steps run half a second apart once the page is up, to test it without a mouse:
/// UNISIC_FUNIC="trash;files;select=0,1;delete" (docs/development.md).
const DEV: &str = "UNISIC_FUNIC";

const SORTS: [&str; 4] = ["Newest first", "Oldest first", "By name", "Largest first"];
const SORT_KEYS: [&str; 4] = ["new", "old", "name", "size"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// The list of another query.
    New,
    /// The list from its start.
    Fresh,
    /// The files after the ones listed.
    More,
    /// The list again, for what changed on the server. A failed one leaves the list as it is.
    Poll,
}

/// An answer the page waits for. Dropped, its transfer ends.
struct Load {
    kind: Kind,
    job: Arc<Job>,
    _task: Task<()>,
}

impl Drop for Load {
    fn drop(&mut self) {
        self.job.cancel();
    }
}

enum Preview {
    Loading,
    Ready(Arc<Path>),
    Missing,
}

#[derive(Clone)]
enum Confirm {
    Purge(Vec<String>),
    EmptyTrash,
    /// The settings about to be saved move this many files to the trash.
    Tidy(u64),
}

/// The names in the tag and collection lists. A list box takes them for good, so they are
/// leaked, a few bytes a name and only when they changed on the server.
#[derive(Default)]
struct Choices {
    collections: Vec<Collection>,
    /// The choice of every tag, then the tags.
    tags: &'static [&'static str],
    /// Two choices that are not a collection, then the collections.
    moves: &'static [&'static str],
}

fn leaked<'a>(own: usize, names: impl Iterator<Item = &'a String>) -> &'static [&'static str] {
    let names = names.map(|n| &*n.clone().leak());
    std::iter::repeat_n("", own).chain(names).collect::<Vec<_>>().leak()
}

pub struct FunicPage {
    server: Option<Server>,
    /// The connected servers' names, leaked as `Choices` are.
    hosts: &'static [&'static str],
    trash: bool,
    query: Query,
    search: Entity<TextInput>,
    list: Vec<Item>,
    /// The server has files past the ones listed.
    more: bool,
    fail: Option<Fail>,
    load: Option<Load>,
    /// Waits for changes on the server.
    watch: Option<Load>,
    /// The files changed while the list was being read.
    stale: bool,
    choices: Choices,
    /// The room on the server, when it tells.
    space: Space,
    /// The server's settings, when it lets the key change any.
    options: Option<Options>,
    asking: Option<Load>,
    /// Changes on their way to the server. The list is read again after the last one.
    changing: usize,
    selection: HashSet<String>,
    // The file Shift-click extends the selection from.
    anchor: Option<String>,
    cursor: usize,
    focus: FocusHandle,
    previews: HashMap<String, Preview>,
    confirm: Option<Confirm>,
    details: Option<details::Details>,
    settings: Option<options::Settings>,
    sheet_focus: FocusHandle,
    sheet_scroll: ScrollHandle,
    // What had the keyboard is gone: it goes to the settings when they are up, else to the grid.
    refocus: bool,
    scroll: ScrollHandle,
    flick: Flick,
    // Columns and cell height as last drawn, for the arrow keys.
    layout: (usize, f32),
    dev: Option<String>,
}

impl FunicPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.background_spawn(async { previews::prune() }).detach();
        cx.observe_global::<funic::Changed>(|this, cx| {
            if this.changing == 0 {
                this.reload(cx);
            }
        })
        .detach();
        let scroll = ScrollHandle::new();
        let mut this = Self {
            server: None,
            hosts: &[],
            trash: false,
            query: Query { sort: SORT_KEYS[0], ..Query::default() },
            search: cx.new(|cx| TextInput::new(&"funic-search".into(), "", cx)),
            list: Vec::new(),
            more: false,
            fail: None,
            load: None,
            watch: None,
            stale: false,
            choices: Choices::default(),
            space: Space::default(),
            options: None,
            asking: None,
            changing: 0,
            selection: HashSet::new(),
            anchor: None,
            cursor: 0,
            focus: cx.focus_handle().tab_stop(true),
            previews: HashMap::new(),
            confirm: None,
            details: None,
            settings: None,
            sheet_focus: cx.focus_handle(),
            sheet_scroll: ScrollHandle::new(),
            refocus: false,
            flick: Flick::new(&scroll),
            scroll,
            layout: (1, 1.),
            dev: std::env::var(DEV).ok(),
        };
        this.open(funic::servers(cx).first().cloned(), cx);
        this
    }

    /// A question or a sheet is up, so the window's drop and Ctrl+V stand down.
    pub fn modal_open(&self) -> bool {
        self.confirm.is_some() || self.details.is_some() || self.settings.is_some()
    }

    fn open(&mut self, server: Option<Server>, cx: &mut Context<Self>) {
        self.server = server;
        self.choices = Choices::default();
        self.space = Space::default();
        self.options = None;
        (self.query.tag, self.query.collection) = (String::new(), None);
        (self.confirm, self.details, self.settings) = (None, None, None);
        self.start_over(cx);
        self.reload(cx);
        self.watch(cx);
    }

    /// Reads the list again as soon as the files change on the server, by whichever client.
    fn watch(&mut self, cx: &mut Context<Self>) {
        self.watch = self.server.clone().map(|server| {
            let job = Arc::new(Job::default());
            let work = job.clone();
            let task = cx.spawn(async move |this, cx| {
                let mut seen = 0;
                loop {
                    let (server, job) = (server.clone(), work.clone());
                    match cx.background_spawn(async move { server.changes(seen, &job) }).await {
                        Ok(None) | Err(Fail::Key) => break,
                        Ok(Some(now)) => {
                            if now != seen && this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                                break;
                            }
                            seen = now;
                            cx.background_executor().timer(PAUSE).await;
                        }
                        Err(_) => cx.background_executor().timer(RETRY).await,
                    }
                }
            });
            Load { kind: Kind::Poll, job, _task: task }
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        // The last change under way reads it anyway.
        if self.changing > 0 {
            return;
        }
        if self.load.as_ref().is_some_and(|l| l.kind != Kind::Poll) {
            self.stale = true;
            return;
        }
        self.load(Kind::Poll, Duration::ZERO, cx);
        self.ask(cx);
    }

    fn show_trash(&mut self, trash: bool, cx: &mut Context<Self>) {
        if self.trash != trash {
            self.trash = trash;
            self.start_over(cx);
            self.reload(cx);
        }
    }

    /// Nothing listed until the answer: what was there belongs to another server or tab.
    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.list.clear();
        self.previews.clear();
        self.more = false;
        self.fail = None;
        self.to_top();
        cx.notify();
    }

    fn to_top(&mut self) {
        self.clear_selection();
        self.cursor = 0;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    /// The query changed: its files, once the typing stops. The old ones stay until then.
    fn requery(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.to_top();
        if !self.trash {
            self.load(Kind::New, wait, cx);
        }
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.load(Kind::Fresh, Duration::ZERO, cx);
        self.ask(cx);
    }

    /// Reads the list, instead of whatever was being read.
    fn load(&mut self, kind: Kind, wait: Duration, cx: &mut Context<Self>) {
        // More files push a refresh aside; it comes after them.
        self.stale |= kind == Kind::More && self.load.is_some();
        self.load = None;
        if matches!(kind, Kind::New | Kind::Fresh) {
            self.fail = None;
        }
        let Some(server) = self.server.clone() else { return };
        let (offset, limit) = match kind {
            Kind::More => (self.list.len(), PAGE),
            _ => (0, self.list.len().clamp(PAGE, MOST)),
        };
        let (trash, query, job) = (self.trash, self.query.clone(), Arc::new(Job::default()));
        let work = job.clone();
        let task = cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let got = cx.background_spawn(async move { if trash { server.trash(&work) } else { server.files(&query, offset, limit, &work) } }).await;
            let _ = this.update(cx, |this, cx| {
                this.load = None;
                this.loaded(kind, limit, got, cx);
                if std::mem::take(&mut this.stale) {
                    this.refresh(cx);
                } else if this.list.iter().any(|i| i.pending) {
                    this.load(Kind::Poll, POLL, cx);
                }
                cx.notify();
            });
        });
        self.load = Some(Load { kind, job, _task: task });
        cx.notify();
    }

    fn loaded(&mut self, kind: Kind, limit: usize, got: Result<Vec<Item>, Fail>, cx: &mut Context<Self>) {
        match (got, kind) {
            (Err(_), Kind::Poll) => {}
            (Err(e), Kind::More) => {
                self.more = false;
                show_toast(cx, e.text(), true);
            }
            (Err(e), Kind::New | Kind::Fresh) => {
                self.start_over(cx);
                self.fail = Some(e);
            }
            (Ok(got), kind) => {
                self.more = !self.trash && got.len() == limit;
                self.fail = None;
                if kind == Kind::More {
                    // A file added meanwhile moved the others down, so some come twice.
                    let listed: HashSet<&str> = self.list.iter().map(|i| i.name.as_str()).collect();
                    let new: Vec<Item> = got.into_iter().filter(|i| !listed.contains(i.name.as_str())).collect();
                    self.list.extend(new);
                } else {
                    // The keyboard stays on its file when others came above it.
                    let current = self.shown().get(self.cursor).filter(|_| kind != Kind::New).map(|i| i.name.clone());
                    self.list = got;
                    self.keep_listed();
                    if let Some(row) = current.and_then(|name| self.shown().iter().position(|i| i.name == name)) {
                        self.cursor = row;
                    }
                }
            }
        }
    }

    /// Nothing is remembered about a file that left the list.
    fn keep_listed(&mut self) {
        let listed: HashSet<&str> = self.list.iter().map(|i| i.name.as_str()).collect();
        self.selection.retain(|n| listed.contains(n.as_str()));
        self.previews.retain(|n, p| matches!(p, Preview::Loading) || listed.contains(n.as_str()));
        if self.selection.is_empty() {
            self.anchor = None;
        }
    }

    /// Reads the account's tags and collections, the space left and the settings. Without them the page works on.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else { return };
        let job = Arc::new(Job::default());
        let work = job.clone();
        let task = cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async move { (server.tags(&work).and_then(|t| Ok((t, server.collections(&work)?))), server.space(&work), server.options(&work)) }).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                let (choices, space, options) = got;
                this.space = space.unwrap_or_default();
                if let Ok(options) = options {
                    this.options = options;
                }
                cx.notify();
                if let Ok((tags, collections)) = choices {
                    this.choose_from(tags, collections, cx);
                }
            });
        });
        self.asking = Some(Load { kind: Kind::Fresh, job, _task: task });
    }

    fn choose_from(&mut self, tags: Vec<String>, collections: Vec<Collection>, cx: &mut Context<Self>) {
        if self.choices.tags.iter().skip(1).ne(tags.iter()) {
            self.choices.tags = leaked(1, tags.iter());
        }
        let names = |of: &[Collection]| of.iter().map(|c| (c.id, c.name.clone())).collect::<Vec<_>>();
        if names(&self.choices.collections) != names(&collections) {
            self.choices.moves = leaked(2, collections.iter().map(|c| &c.name));
            // The sheet's choice is a place in the old list.
            if let Some(d) = &mut self.details {
                d.collection = 0;
            }
        }
        self.choices.collections = collections;
        let gone = !self.query.tag.is_empty() && !tags.contains(&self.query.tag);
        let left = self.query.collection.is_some_and(|id| self.choices.collections.iter().all(|c| c.id != id));
        if gone {
            self.query.tag.clear();
        }
        if left {
            self.query.collection = None;
        }
        if gone || left {
            self.requery(Duration::ZERO, cx);
        }
        cx.notify();
    }

    /// The files shown. The server searches its files; its trash comes whole and is searched here.
    fn shown(&self) -> Vec<&Item> {
        let text = if self.trash { self.query.text.to_lowercase() } else { String::new() };
        self.list.iter().filter(|i| text.is_empty() || i.original.to_lowercase().contains(&text) || i.name.to_lowercase().contains(&text)).collect()
    }

    fn selected(&self) -> Vec<String> {
        self.shown().into_iter().filter(|i| self.selection.contains(&i.name)).map(|i| i.name.clone()).collect()
    }

    fn clear_selection(&mut self) {
        self.selection.clear();
        self.anchor = None;
    }

    fn toggle_select(&mut self, name: &str) {
        if !self.selection.remove(name) {
            self.selection.insert(name.into());
        }
        self.anchor = (!self.selection.is_empty()).then(|| name.into());
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.clear(window, cx));
        self.query.text.clear();
        self.requery(Duration::ZERO, cx);
    }

    fn filtering(&self) -> bool {
        !self.query.text.is_empty() || (!self.trash && (!self.query.tag.is_empty() || self.query.collection.is_some()))
    }

    // ---- What is done to the files ----

    /// Takes the files off the list, as the server is about to.
    fn drop_listed(&mut self, names: &[String]) {
        // An answer under way still has them.
        self.load = None;
        self.list.retain(|i| !names.contains(&i.name));
        self.keep_listed();
    }

    fn delete(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone().filter(|_| !names.is_empty()) else { return };
        self.drop_listed(&names);
        funic::delete(server, names, cx);
        cx.notify();
    }

    fn restore(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone().filter(|_| !names.is_empty()) else { return };
        self.drop_listed(&names);
        funic::restore(server, names, Vec::new(), cx);
        cx.notify();
    }

    fn accept(&mut self, cx: &mut Context<Self>) {
        let (names, all) = match self.confirm.take() {
            Some(Confirm::Purge(names)) => (names, false),
            Some(Confirm::EmptyTrash) => (self.list.iter().map(|i| i.name.clone()).collect(), true),
            Some(Confirm::Tidy(_)) => {
                self.refocus = true;
                return self.send_settings(cx);
            }
            None => return,
        };
        self.drop_listed(&names);
        self.send(cx, false, move |server, job| {
            server.purge((!all).then_some(&names), job)?;
            previews::forget(server, &names);
            Ok(())
        });
    }

    fn dismiss(&mut self) {
        self.confirm = None;
        self.refocus = true;
    }

    fn star(&mut self, names: Vec<String>, starred: bool, cx: &mut Context<Self>) {
        self.list.iter_mut().filter(|i| names.contains(&i.name)).for_each(|i| i.starred = starred);
        self.change(names, json!({ "starred": starred }), false, cx);
    }

    fn change(&mut self, names: Vec<String>, patch: Value, sheet: bool, cx: &mut Context<Self>) {
        if !names.is_empty() {
            self.send(cx, sheet, move |server, job| server.change(&names, patch, job));
        }
    }

    /// Sends one change. It goes through even when the page is left; `sheet` closes the
    /// details once the server took it.
    fn send(&mut self, cx: &mut Context<Self>, sheet: bool, work: impl FnOnce(&Server, &Job) -> Result<(), Fail> + Send + 'static) {
        let Some(server) = self.server.clone() else { return };
        self.load = None;
        self.changing += 1;
        let done = cx.background_spawn(async move { work(&server, &Job::default()) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            cx.update(|cx| {
                if let Err(e) = &done {
                    show_toast(cx, e.text(), true);
                }
                let _ = this.update(cx, |this, cx| {
                    this.changing -= 1;
                    match &mut this.details {
                        Some(_) if sheet && done.is_ok() => this.close_details(cx),
                        Some(details) if sheet => details.saving = false,
                        _ => {}
                    }
                    if this.changing == 0 {
                        this.reload(cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn copy_links(&self, names: &[String], cx: &mut App) {
        let Some(server) = self.server.as_ref().filter(|_| !names.is_empty()) else { return };
        let links: Vec<_> = names.iter().filter_map(|n| self.list.iter().find(|i| i.name == *n)).map(|i| server.link(i)).collect();
        if links.is_empty() {
            return;
        }
        files::copy_text(links.join("\n"), cx);
        show_toast(cx, if links.len() == 1 { trc("HistoryPage", "Link copied") } else { tr("Links copied") }, false);
    }

    /// Opens a file in the browser. One in the trash has no link, so it is selected.
    fn activate(&mut self, name: &str, cx: &mut Context<Self>) {
        match (&self.server, self.list.iter().find(|i| i.name == name)) {
            (Some(server), Some(item)) if !self.trash => cx.open_url(&server.link(item)),
            _ => self.toggle_select(name),
        }
    }

    // ---- Mouse and keys, as in History ----

    fn click_tile(&mut self, row: usize, name: &str, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = row;
        window.focus(&self.focus, cx);
        let m = ev.modifiers();
        if m.shift {
            let names: Vec<String> = self.shown().iter().map(|i| i.name.clone()).collect();
            match self.anchor.as_ref().and_then(|a| names.iter().position(|n| n == a)) {
                Some(anchor) => self.selection.extend(names[rows_between(anchor as isize, row as isize, names.len())].iter().cloned()),
                None => self.toggle_select(name),
            }
            self.anchor = Some(name.into());
        } else if m.control || !self.selection.is_empty() {
            self.toggle_select(name);
        } else {
            self.activate(name, cx);
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        if !k.modifiers.alt && !k.modifiers.platform && self.key(&k.key, k.modifiers.control, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// The grid's keys. True when the key was one of them.
    fn key(&mut self, key: &str, ctrl: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.confirm.is_some() {
            // Return is not Delete.
            if key == "escape" {
                self.dismiss();
            }
            return true;
        }
        let names: Vec<String> = self.shown().iter().map(|i| i.name.clone()).collect();
        let last = names.len().saturating_sub(1);
        self.cursor = self.cursor.min(last);
        let current = names.get(self.cursor).cloned();
        let (cols, cell_h) = self.layout;
        // Selection first: Delete on a staged batch is about the batch, not the ringed tile.
        let chosen = if self.selection.is_empty() { current.clone().into_iter().collect() } else { self.selected() };
        match (key, ctrl, current) {
            ("escape", ..) if !self.selection.is_empty() => self.clear_selection(),
            ("escape", ..) if !self.query.text.is_empty() => self.clear_search(window, cx),
            ("a", true, _) => self.selection.extend(names),
            ("space", _, Some(name)) => self.toggle_select(&name),
            ("enter", _, Some(name)) => self.activate(&name, cx),
            ("c", true, Some(_)) if !self.trash => self.copy_links(&chosen, cx),
            ("delete", _, Some(_)) if self.trash => self.confirm = Some(Confirm::Purge(chosen)),
            ("delete", _, Some(_)) => self.delete(chosen, cx),
            ("left" | "right" | "up" | "down" | "home" | "end", _, Some(_)) => {
                self.cursor = match key {
                    "left" => self.cursor.saturating_sub(1),
                    "right" => (self.cursor + 1).min(last),
                    "up" => self.cursor.checked_sub(cols).unwrap_or(self.cursor),
                    "down" if self.cursor + cols <= last => self.cursor + cols,
                    "home" => 0,
                    "end" => last,
                    _ => self.cursor,
                };
                reveal_tile(&self.scroll, self.cursor, (cols, cell_h));
            }
            _ => return false,
        }
        true
    }

    fn dev_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, arg) = step.split_once('=').unwrap_or((step, ""));
        let chosen = self.selected();
        match name.trim() {
            "trash" => self.show_trash(true, cx),
            "files" => self.show_trash(false, cx),
            "refresh" => self.reload(cx),
            "select" => {
                let names: Vec<String> = self.shown().iter().map(|i| i.name.clone()).collect();
                self.selection.extend(arg.split(',').filter_map(|r| names.get(r.parse::<usize>().ok()?).cloned()));
            }
            "star" => self.star(chosen, true, cx),
            "unstar" => self.star(chosen, false, cx),
            "delete" if self.trash => self.confirm = Some(Confirm::Purge(chosen)),
            "delete" => self.delete(chosen, cx),
            "restore" => self.restore(chosen, cx),
            "empty" => self.confirm = Some(Confirm::EmptyTrash),
            "confirm" => self.accept(cx),
            "details" => self.open_details(chosen, cx),
            "tag" => self.type_tags(arg, cx),
            "settings" => self.open_settings(cx),
            "set" => self.dev_set(arg, cx),
            "save" if self.settings.is_some() => self.save_settings(cx),
            "save" => self.save_details(cx),
            "search" => {
                self.query.text = arg.trim().into();
                self.requery(Duration::ZERO, cx);
            }
            "sort" => {
                self.query.sort = SORT_KEYS.into_iter().find(|k| *k == arg).unwrap_or(SORT_KEYS[0]);
                self.requery(Duration::ZERO, cx);
            }
            "key" => drop(self.key(arg, false, window, cx)),
            "focus" => window.focus(&self.focus, cx),
            "wait" => {}
            other => eprintln!("{DEV}: unknown step {other}"),
        }
        cx.notify();
    }

    /// Starts downloads for the tiles near the view, a few at a time: each one that ends
    /// redraws the page, which starts the next.
    fn fetch(&mut self, near: Vec<String>, cx: &mut Context<Self>) {
        let Some(server) = &self.server else { return };
        let trash = self.trash;
        let mut free = FETCHES.saturating_sub(self.previews.values().filter(|p| matches!(p, Preview::Loading)).count());
        for name in near {
            if free == 0 {
                break;
            }
            if self.previews.contains_key(&name) {
                continue;
            }
            free -= 1;
            self.previews.insert(name.clone(), Preview::Loading);
            let (from, file) = (server.clone(), name.clone());
            let got = cx.background_spawn(async move { previews::get(&from, &file, trash) });
            let server = server.clone();
            cx.spawn(async move |this, cx| {
                let got = got.await;
                let _ = this.update(cx, |this, cx| {
                    // Still the same list: a tab or server opened meanwhile asks for its own.
                    if this.server.as_ref() == Some(&server) && this.trash == trash && this.previews.contains_key(&name) {
                        this.previews.insert(name, got.map_or(Preview::Missing, Preview::Ready));
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    // ---- The page ----

    fn tile(&self, row: usize, item: &Item, grid: Grid, current: bool, now: &Zoned, window: &Window, cx: &mut Context<Self>) -> Div {
        let id = previews::hash(&item.name) as usize;
        let selected = self.selection.contains(&item.name);
        let live = self.selection.is_empty();
        let time = label::tile_time(at(item.deleted.unwrap_or(item.created), now), now);
        let left = item.expires.filter(|_| !self.trash).map(|e| time_left(e - now.timestamp().as_second()));
        let tags = item.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ");
        let meta = [time.clone(), label::size_text(item.size), left.unwrap_or_default(), tags].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let (kind, glyph) = match () {
            _ if item.video => (trc("HistoryPage", "Recording"), "camera-video"),
            _ if item.other() => (tr("File"), "line-file-text"),
            _ => (tr("Image"), "image"),
        };
        let badge = match () {
            _ if item.pending => tr("Compressing").to_uppercase(),
            _ if item.video || item.other() => item.name.rsplit('.').next().unwrap_or("").to_uppercase(),
            _ => String::new(),
        };
        let button = |key: &'static str, glyph, name, run: fn(&mut Self, String, &mut Context<Self>), cx: &mut Context<Self>| {
            let file = item.name.clone();
            small_button((key, id), glyph, name, live, cx.listener(move |this, _, _, cx| {
                run(this, file.clone(), cx);
                cx.notify();
            }))
        };
        let strip = if self.trash {
            vec![
                button("restore", "edit-undo", tr("Restore"), |this, n, cx| this.restore(vec![n], cx), cx),
                button("purge", "edit-delete", tr("Delete for good"), |this, n, _| this.confirm = Some(Confirm::Purge(vec![n])), cx),
            ]
        } else {
            vec![
                button("link", "line-link", tr("Copy link"), |this, n, cx| this.copy_links(&[n], cx), cx),
                button("open", "globe", tr("Open in the browser"), |this, n, cx| this.activate(&n, cx), cx),
                button("details", "configure", tr("Tags, collection and expiry"), |this, n, cx| this.open_details(vec![n], cx), cx),
                button("delete", "edit-delete", trc("HistoryPage", "Delete"), |this, n, cx| this.delete(vec![n], cx), cx),
            ]
        };
        let (clicked, checked, starred) = (item.name.clone(), item.name.clone(), item.name.clone());
        let thumb = mark(tile_box(id, grid, glyph, false), "thumb", row)
            .cursor_pointer()
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.click_tile(row, &clicked, ev, window, cx);
                cx.notify();
            }))
            .children(match self.previews.get(&item.name) {
                Some(Preview::Ready(path)) => Some(thumbnail(path.clone())),
                _ => None,
            })
            .when(selected, |d| d.child(tile_ring()))
            .when(!badge.is_empty(), |d| d.child(tile_badge(badge, grid)))
            .child(mark(tile_check(id, selected), "select", row).aria_label(tr("Select this file")).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.cursor = row;
                this.toggle_select(&checked);
                cx.notify();
            })))
            .when(!self.trash, |d| {
                let on = item.starred;
                d.child(mark(tile_star(id, on), "star", row).aria_label(trc("HistoryPage", if on { "Unstar" } else { "Star" })).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.star(vec![starred.clone()], !on, cx);
                    },
                )))
            })
            .child(tile_strip(!live, strip));
        let text = TileText {
            spoken: arg(tr("%1, %2, %3"), &[&item.original, &kind, &time]),
            name: item.original.clone(),
            ink: rgb(TEXT_PRIMARY),
            meta,
            starred: item.starred,
        };
        tile(id, grid, text, thumb, selected, current, window)
    }

    /// How full the account is, and what still fits.
    fn meter(&self) -> Option<Stateful<Div>> {
        let (full, left) = (self.space.full()?, self.space.left?);
        let low = full >= 0.95 || left == 0;
        let said = if left == 0 { tr("No space left").to_string() } else { arg(tr("%1 left"), &[&label::size_text(left)]) };
        // no size text for nothing
        let used = if self.space.used == 0 { "0 B".to_string() } else { label::size_text(self.space.used) };
        let of = arg(tr("%1 of %2"), &[&used, &label::size_text(self.space.used.saturating_add(left))]);
        let bar = div().w(px(180.)).h(px(4.)).flex_none().rounded(px(2.)).overflow_hidden().bg(rgb(SURFACE_HI_TOP));
        let fill = div().h_full().rounded(px(2.)).w(relative(full)).bg(rgb(if low { DANGER } else { ACCENT }));
        Some(
            div()
                .id("space")
                .self_start()
                .flex()
                .items_center()
                .gap(px(10.))
                .tooltip(tip(of))
                // a little is still something: the fill never gets thinner than it is high
                .child(bar.child(fill.when(self.space.used > 0, |d| d.min_w(px(4.)))))
                .child(div().text_size(px(FONT_S)).text_color(if low { rgb(DANGER) } else { TEXT_SECONDARY.rgba() }).child(said)),
        )
    }

    fn header(&self, shown: usize, cx: &mut Context<Self>) -> Div {
        let host = self.server.as_ref().map(Server::host).unwrap_or_default();
        let count = format!("{shown}{}", if self.more { "+" } else { "" });
        let said = if self.server.is_none() || self.list.is_empty() { host } else { format!("{host} · {}", arg(tr("%1 items"), &[&count])) };
        let mut search = text_field("funic-search", "", tr("Search files"), "magnify")
            .input(&self.search)
            .clear_on_escape()
            .on_change(cx.listener(|this, text: &str, _, cx| {
                if this.query.text != text.trim() {
                    this.query.text = text.trim().into();
                    this.requery(TYPING, cx);
                }
            }))
            .min_w(px(130.))
            .h(px(36.));
        search.style().flex_shrink = Some(1000.);
        let site = self.server.as_ref().map(|s| format!("{}/app", s.origin));
        div()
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
                    .child(page_title("Funic"))
                    .child(div().min_h(px(18.)).truncate().text_size(px(13.)).text_color(TEXT_SECONDARY).child(said))
                    .children(self.meter()),
            )
            .children(site.map(|site| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(search)
                    .when(!self.query.text.is_empty(), |d| {
                        d.child(div().id("clear-search-tip").tooltip(tip(tr("Clear search"))).child(
                            icon_button("clear-search", "close", 14., false)
                                .aria_label(tr("Clear search"))
                                .on_click(cx.listener(|this, _, window, cx| this.clear_search(window, cx))),
                        ))
                    })
                    .child(small_button("refresh", "line-refresh", tr("Refresh"), true, cx.listener(|this, _, _, cx| {
                        // A preview that failed is worth another try.
                        this.previews.retain(|_, p| !matches!(p, Preview::Missing));
                        this.reload(cx);
                    })))
                    .when(self.options.is_some(), |d| {
                        d.child(small_button("settings", "line-sliders", tr("Settings"), true, cx.listener(|this, _, _, cx| this.open_settings(cx))))
                    })
                    .child(small_button("site", "globe", tr("Open in the browser"), true, move |_, _, cx| cx.open_url(&site)))
            }))
    }

    fn filters(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let tabs = [tr("Files"), tr("Trash")];
        let widest = tabs.iter().map(|t| text_width(window, t, FONT_S, FontWeight::SEMIBOLD, None)).fold(0., f32::max).ceil() + 28.;
        let row = div().flex().flex_wrap().items_center().gap(px(8.)).child(
            segmented("funic-tabs", &tabs, Some(usize::from(self.trash)), cx.listener(|this, ix: &usize, _, cx| this.show_trash(*ix == 1, cx)))
                .aria_label(tr("Files or trash"))
                .w(px(10. + 2. * widest)),
        );
        let servers = funic::servers(cx);
        let row = if servers.len() < 2 {
            row
        } else {
            let at = servers.iter().position(|s| Some(s) == self.server.as_ref()).unwrap_or(0);
            row.child(combo_box("funic-server", self.hosts, at).label(|_, s| s).aria_label(tr("Server")).w(px(170.)).h(px(36.)).on_select(cx.listener(
                |this, ix: &usize, _, cx| {
                    let server = funic::servers(cx).get(*ix).cloned();
                    this.open(server, cx);
                },
            )))
        };
        if self.trash {
            return row.child(header_button("empty-trash", tr("Empty trash"), "line-trash", "").map(|b| {
                if self.list.is_empty() {
                    return disabled(b, 0.45);
                }
                b.on_click(cx.listener(|this, _, _, cx| {
                    this.confirm = Some(Confirm::EmptyTrash);
                    cx.notify();
                }))
            }));
        }
        let sort = SORT_KEYS.iter().position(|k| *k == self.query.sort).unwrap_or(0);
        let tag = self.choices.tags.iter().skip(1).position(|t| *t == self.query.tag).map_or(0, |i| i + 1);
        let collection = self.query.collection.and_then(|id| self.choices.collections.iter().position(|c| c.id == id)).map_or(0, |i| i + 1);
        row.child(combo_box("funic-sort", &SORTS, sort).label(|_, s| tr(s)).aria_label(tr("Sort by")).w(px(160.)).h(px(36.)).on_select(cx.listener(|this, ix: &usize, _, cx| {
            this.query.sort = SORT_KEYS[*ix];
            this.requery(Duration::ZERO, cx);
        })))
        .when(self.choices.tags.len() > 1, |d| {
            d.child(
                combo_box("funic-tag", self.choices.tags, tag)
                    .label(|ix, s| if ix == 0 { tr("All tags") } else { s })
                    .searchable()
                    .aria_label(tr("Tag"))
                    .w(px(150.))
                    .h(px(36.))
                    .on_select(cx.listener(|this, ix: &usize, _, cx| {
                        this.query.tag = this.choices.tags[*ix].into();
                        this.requery(Duration::ZERO, cx);
                    })),
            )
        })
        .when(!self.choices.collections.is_empty(), |d| {
            d.child(
                combo_box("funic-collection", &self.choices.moves[1..], collection)
                    .label(|ix, s| if ix == 0 { tr("All collections") } else { s })
                    .searchable()
                    .aria_label(tr("Collection"))
                    .w(px(170.))
                    .h(px(36.))
                    .on_select(cx.listener(|this, ix: &usize, _, cx| {
                        this.query.collection = ix.checked_sub(1).map(|i| this.choices.collections[i].id);
                        this.requery(Duration::ZERO, cx);
                    })),
            )
        })
    }

    fn selection_actions(&self, cx: &mut Context<Self>) -> Div {
        let action = |id: &'static str, glyph, name, run: fn(&mut Self, Vec<String>, &mut Context<Self>), cx: &mut Context<Self>| {
            small_button(id, glyph, name, true, cx.listener(move |this, _, _, cx| {
                run(this, this.selected(), cx);
                cx.notify();
            }))
        };
        let actions = if self.trash {
            vec![
                action("sel-restore", "edit-undo", tr("Restore"), Self::restore, cx),
                action("sel-purge", "edit-delete", tr("Delete for good"), |this, names, _| this.confirm = Some(Confirm::Purge(names)), cx),
            ]
        } else {
            vec![
                action("sel-star", "star-filled", trc("HistoryPage", "Star"), |this, names, cx| this.star(names, true, cx), cx),
                action("sel-unstar", "star", trc("HistoryPage", "Unstar"), |this, names, cx| this.star(names, false, cx), cx),
                action("sel-links", "line-link", tr("Copy links"), |this, names, cx| this.copy_links(&names, cx), cx),
                action("sel-details", "configure", tr("Tags, collection and expiry"), |this, names, cx| this.open_details(names, cx), cx),
                action("sel-delete", "edit-delete", trc("HistoryPage", "Delete"), Self::delete, cx),
            ]
        };
        let cancel = action("sel-cancel", "close", trc("HistoryPage", "Cancel"), |this, _, _| this.clear_selection(), cx);
        selection_bar(arg(tr("%1 selected"), &[&self.selected().len()]), actions, cancel)
    }

    /// What stands in the grid's place while it has no tiles.
    fn empty(&self, cx: &mut Context<Self>) -> Div {
        if self.server.is_none() {
            let go = button("go-servers", tr("Connect Funic"), "", Variant::Tonal, true).on_click(|_, window, cx| show_page("Servers", window, cx));
            return empty_grid("folder-cloud", tr("No Funic server is connected. Connect one on the Servers page."), Some(go));
        }
        if let Some(fail) = &self.fail {
            let next = match fail {
                Fail::Key => button("go-servers", tr("Servers"), "", Variant::Tonal, true).on_click(|_, window, cx| show_page("Servers", window, cx)),
                Fail::Other(_) => button("again", tr("Try again"), "", Variant::Tonal, true).on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
            };
            return empty_grid("folder-cloud", fail.text(), Some(next));
        }
        if self.list.is_empty() && self.load.is_some() {
            return empty_grid("folder-cloud", tr("Loading…"), None);
        }
        if self.filtering() {
            let reset = button("reset-filters", tr("Reset filters"), "", Variant::Tonal, true).on_click(cx.listener(|this, _, window, cx| {
                (this.query.tag, this.query.collection) = (String::new(), None);
                this.clear_search(window, cx);
            }));
            return empty_grid("line-search", tr("No file matches the current search and filters."), Some(reset));
        }
        if self.trash {
            return empty_grid("line-trash", tr("The trash is empty."), None);
        }
        empty_grid("folder-cloud", tr("Nothing on the server yet. What you upload to it will appear here."), None)
    }

    fn question(&self, confirm: &Confirm, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let title = match confirm {
            Confirm::EmptyTrash => tr("Empty the trash?").to_string(),
            Confirm::Purge(names) if names.len() == 1 => tr("Delete this file for good?").into(),
            Confirm::Purge(names) => arg(tr("Delete %1 files for good?"), &[&names.len()]),
            Confirm::Tidy(_) => tr("Move to the trash?").into(),
        };
        let (text, ok) = match confirm {
            Confirm::Tidy(files) => (arg(tr("Files old enough to go to the trash: %1. Those with a star stay."), &[files]), tr("Move to the trash")),
            _ => (tr("This cannot be undone.").into(), tr("Delete for good")),
        };
        confirm_dialog(
            title,
            text,
            ok,
            cx.listener(|this, _, _, cx| {
                this.dismiss();
                cx.notify();
            }),
            cx.listener(|this, _, _, cx| this.accept(cx)),
            window,
            cx,
        )
    }
}

impl Render for FunicPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (page_w, page_h) = page_size(window);
        let compact = page_h < 760.;
        if let Some(script) = self.dev.take() {
            cx.spawn_in(window, async move |this, cx| {
                for step in script.split(';') {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    if this.update_in(cx, |this, window, cx| this.dev_step(step, window, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        // The server was removed, or connected again with another key.
        let servers = funic::servers(cx);
        let hosts: Vec<String> = servers.iter().map(Server::host).collect();
        if self.hosts != hosts {
            self.hosts = leaked(0, hosts.iter());
        }
        if self.server.as_ref().map_or(!servers.is_empty(), |s| !servers.contains(s)) {
            let first = servers.first().cloned();
            self.open(first, cx);
        }
        if std::mem::take(&mut self.refocus) {
            let sheet = self.settings.is_some() && self.confirm.is_none();
            window.focus(if sheet { &self.sheet_focus } else { &self.focus }, cx);
        }

        let grid = Grid::new(page_w);
        let cols = grid.cols;
        self.layout = (cols, grid.cell.1);
        let count = self.shown().len();
        self.cursor = self.cursor.min(count.saturating_sub(1));
        let (top_row, in_view) = grid.in_view(&self.scroll, page_h, count);
        if self.more && in_view.end * cols >= count && self.changing == 0 && self.load.as_ref().is_none_or(|l| l.kind == Kind::Poll) {
            self.load(Kind::More, Duration::ZERO, cx);
        }
        let (from, near) = (in_view.start * cols, in_view.len() * cols);
        let wanted = self.shown().into_iter().skip(from).take(near).filter(|i| !i.pending).map(|i| i.name.clone()).collect();
        self.fetch(wanted, cx);

        let now = Zoned::now();
        let focused = self.focus.is_focused(window);
        let shown = self.shown();
        // Sorted by name or size, the files of one date are not together.
        let dated = self.trash || matches!(self.query.sort, "new" | "old");
        let heading = match shown.get(top_row * cols) {
            Some(i) if dated => label::date_group(at(i.deleted.unwrap_or(i.created), &now), &now),
            _ => String::new(),
        };
        let tiles: Vec<Div> =
            shown.iter().enumerate().skip(from).take(near).map(|(row, item)| self.tile(row, item, grid, focused && row == self.cursor, &now, window, cx)).collect();
        let empty = (count == 0).then(|| self.empty(cx));
        let header = self.header(count, cx);
        let row = if self.selection.is_empty() { self.filters(window, cx) } else { self.selection_actions(cx) };
        let over = match &self.confirm {
            Some(confirm) => Some(self.question(confirm, window, cx)),
            None => self.settings_sheet(page_h, cx).or_else(|| self.details_sheet(page_h, &now, cx)),
        };

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(if compact { 18. } else { 24. }))
            .px(px(40.))
            .pt(px(if compact { 20. } else { 28. }))
            .line_height(relative(1.36))
            .text_color(rgb(TEXT_PRIMARY))
            .child(header)
            .when(self.server.is_some(), |d| d.child(div().min_h(px(36.)).flex().items_center().child(row)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(section_label(&heading))
                    .child(
                        div()
                            .image_cache(drawn_only("funic-thumbs"))
                            .id("funic-grid")
                            .role(Role::List)
                            .aria_label(tr("Files on the server"))
                            .aria_description(tr("Arrow keys move, Space selects, Return opens, Delete removes"))
                            .track_focus(&self.focus)
                            .on_key_down(cx.listener(Self::on_key))
                            .mt(px(10.))
                            .ml(px(-8.))
                            .w(px(grid.width))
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
                            .child(
                                div()
                                    .h(px(count.div_ceil(cols) as f32 * grid.cell.1))
                                    .pt(px(in_view.start as f32 * grid.cell.1))
                                    .flex()
                                    .flex_wrap()
                                    .content_start()
                                    .children(tiles),
                            ),
                    )
                    .child(self.flick.layer())
                    .children(empty),
            )
            .children(over)
    }
}

/// A time the server gave; one no calendar holds reads as now.
fn at(seconds: i64, now: &Zoned) -> Timestamp {
    Timestamp::from_second(seconds).unwrap_or_else(|_| now.timestamp())
}

fn time_left(seconds: i64) -> String {
    match seconds.max(0) / 3600 {
        hours @ 0..48 => arg(tr("%1 h left"), &[&hours]),
        hours => arg(tr("%1 d left"), &[&(hours / 24)]),
    }
}

/// Names a test presses the tile's parts by.
#[cfg(test)]
fn mark(d: Stateful<Div>, part: &str, row: usize) -> Stateful<Div> {
    let name = format!("{part}-{row}");
    d.debug_selector(move || name)
}
#[cfg(not(test))]
fn mark(d: Stateful<Div>, _: &str, _: usize) -> Stateful<Div> {
    d
}

#[cfg(test)]
mod tests;
