// Servers, after unisic/qml/pages/DestinationsPage.qml: the upload order, its
// failure-chain switch and the edit sheet, over unisic-upload's store.
mod draft;
pub mod funic;
pub mod sources;

use draft::Draft;
use unisic_i18n::{arg, tr, trc};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, CursorStyle, DispatchPhase, Div, ElementId, Entity, FocusHandle, FontWeight, GlobalElementId,
    InspectorElementId, KeyDownEvent, LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Role, ScrollHandle,
    SharedString, Stateful, WeakEntity, Window, canvas, div, prelude::*, px, relative,
};
use std::{io, path::Path, sync::Arc, time::Duration};
use unisic_kit::{
    anim::*,
    input::{Leave, Pills, TextInput},
    kit::*,
    settings,
    theme::*,
    toast::show_toast,
};
use unisic_upload::{Destination, Job, Options, Uploads};

const BODY: &[&str] = &["Multipart form-data (upload the file)", "Custom JSON body"];

const CHAIN_HELP: &str = "Drag a server to the top to make it the default. When the default fails, the next server down the list gets the capture; servers that still need setup are skipped. A server picked by hand (right-click Upload on the capture card) is never swapped for another.";

// A row and the gap under it: the list's slots.
const PITCH: f32 = 56. + 8.;
const GLIDE: Duration = Duration::from_millis(150);

// The server in hand, and the slot it was picked up from.
struct Drag {
    name: String,
    from: usize,
}

// What the next frame does about focus: `render` is where the window is.
#[derive(Default, PartialEq)]
enum Refocus {
    #[default]
    Keep,
    Remember,
    Restore,
}

enum Test {
    Idle,
    Running(Arc<Job>),
    Done(Result<String, String>),
}

// Connect Funic's sheet: the address typed, then the code while the browser approves.
enum Funic {
    Address(String),
    Waiting { typed: String, code: String, job: Arc<Job> },
}

pub struct ServersPage {
    uploads: Uploads,
    editing: Option<Draft>,
    funic: Option<Funic>,
    // Counts the sheets opened. Its fields are keyed by it, so each sheet starts from
    // the server it was opened for and not from what the last one held.
    sheet: usize,
    // The sheet's scrolled part, which the variable chips stay inside.
    sheet_scroll: ScrollHandle,
    drag: Option<Drag>,
    test: Test,
    // What is wrong with the store itself (a damaged file, no curl): it stays over
    // the list. What merely happened is a toast.
    problem: Option<SharedString>,
    // The sheet's own focus: Tab stays inside whatever it holds.
    sheet_focus: FocusHandle,
    page_focus: FocusHandle,
    // Where the keyboard was when the sheet opened, to go back there when it closes.
    opener: Option<FocusHandle>,
    refocus: Refocus,
    // UNISIC_SERVERS_KEYS, until the first frame sends them.
    dev_keys: Option<String>,
}

/// The top of the list is the active server and `activeDestination` names it. On a
/// load the named one moves up (UploadManager::moveActiveToTop), then the setting
/// names the top, for a config that names a server deleted since, or none.
pub fn agree(uploads: &mut Uploads, cx: &mut App) -> io::Result<()> {
    let named = match settings::text(cx, "activeDestination") {
        // The pruned 0x0.st points at the default instead.
        n if n == "0x0.st" => "catbox.moe".to_string(),
        n => n,
    };
    let moved = uploads.set_active(&named);
    name_top(uploads, cx);
    moved
}

/// After a write to the store: a reorder, a delete, a rename or an import can change
/// the top, and the setting follows (UploadManager::persistDestinations).
fn name_top(uploads: &Uploads, cx: &mut App) {
    funic::refresh(uploads, cx);
    if let Some(top) = uploads.active()
        && settings::text(cx, "activeDestination") != top.name
    {
        settings::set(cx, "activeDestination", top.name.clone());
    }
}

impl ServersPage {
    /// The edit sheet is up, so the window's drop and Ctrl+V stand down (DestinationsPage.qml's modalOpen).
    pub fn modal_open(&self) -> bool {
        self.editing.is_some() || self.funic.is_some()
    }

    pub fn new(cx: &mut Context<Self>) -> Self {
        // One small file, read where the page is built: the list is there on the first frame.
        let uploads = Uploads::open_default().unwrap_or_else(|e| {
            let mut uploads = Uploads::open(std::env::temp_dir().join("unisic"));
            uploads.problem = Some(arg(tr("No data folder (%1). Servers are kept in the temporary folder for now."), &[&e]));
            uploads
        });
        Self::over(uploads, cx)
    }

    fn over(mut uploads: Uploads, cx: &mut Context<Self>) -> Self {
        if let Err(e) = agree(&mut uploads, cx) {
            uploads.problem = Some(arg(tr("Couldn't save the upload servers: %1"), &[&e]));
        }
        let problem = uploads.problem.clone().or_else(|| {
            unisic_upload::find_curl()
                .is_none()
                .then(|| tr("The curl program was not found. Install curl: Unisic uploads through it.").to_string())
        });
        let mut this = Self {
            uploads,
            editing: None,
            sheet: 0,
            sheet_scroll: ScrollHandle::new(),
            drag: None,
            test: Test::Idle,
            problem: problem.map(Into::into),
            sheet_focus: cx.focus_handle(),
            page_focus: cx.focus_handle(),
            opener: None,
            refocus: Refocus::Keep,
            funic: None,
            dev_keys: std::env::var("UNISIC_SERVERS_KEYS").ok(),
        };
        this.dev(cx);
        this
    }

    /// The dev switches: what a click would do, done once when the page opens.
    fn dev(&mut self, cx: &mut Context<Self>) {
        // UNISIC_SERVERS_EDIT=<server name, or + for a new one> opens the edit sheet,
        // funic:<address> Connect Funic's with the address typed.
        if let Ok(name) = std::env::var("UNISIC_SERVERS_EDIT") {
            if let Some(address) = name.strip_prefix("funic:") {
                self.open_funic(cx);
                self.funic = Some(Funic::Address(address.into()));
            }
            let draft = if name == "+" { Some(Draft::new_server()) } else { self.uploads.find(&name).map(Draft::of) };
            if let Some(draft) = draft {
                self.open_sheet(draft, cx);
            }
        }
        // UNISIC_SERVERS_DRAG=<name>:<slot>[:hold] drags a server to a slot (0 is
        // the top) and lets go, or with `hold` keeps it in hand.
        if let Ok(drag) = std::env::var("UNISIC_SERVERS_DRAG") {
            let mut parts = drag.split(':');
            if let (Some(name), Some(Ok(slot))) = (parts.next(), parts.next().map(str::parse)) {
                self.grab(name, cx);
                self.drag_to(slot, cx);
                if parts.next() != Some("hold") {
                    self.release(cx);
                }
            }
        }
        // UNISIC_SERVERS_DO=test|cancel|save|chain|delete:<name>|import:<path>
        let Ok(action) = std::env::var("UNISIC_SERVERS_DO") else { return };
        match action.split_once(':').unwrap_or((&action, "")) {
            ("test", _) => self.start_test(cx),
            // A test, and a second later what Cancel does while it runs.
            ("cancel", _) => {
                self.start_test(cx);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                    let _ = this.update(cx, |this, cx| this.close_sheet(cx));
                })
                .detach();
            }
            ("save", _) => self.save(cx),
            ("connect", _) => self.connect_funic(cx),
            ("chain", _) => self.toggle_chain(cx),
            ("delete", name) => self.remove(name, cx),
            ("import", path) => self.import(Path::new(path), cx),
            _ => {}
        }
    }

    fn open_sheet(&mut self, draft: Draft, cx: &mut Context<Self>) {
        self.cancel_test();
        self.editing = Some(draft);
        self.sheet += 1;
        self.sheet_scroll = ScrollHandle::new();
        self.refocus = Refocus::Remember;
        cx.notify();
    }

    fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.cancel_test();
        self.editing = None;
        self.cancel_funic();
        self.refocus = Refocus::Restore;
        cx.notify();
    }

    fn open_funic(&mut self, cx: &mut Context<Self>) {
        self.cancel_test();
        self.editing = None;
        self.funic = Some(Funic::Address(String::new()));
        self.sheet += 1;
        self.sheet_scroll = ScrollHandle::new();
        self.refocus = Refocus::Remember;
        cx.notify();
    }

    fn cancel_funic(&mut self) {
        if let Some(Funic::Waiting { job, .. }) = self.funic.take() {
            job.cancel();
        }
    }

    /// The browser opens the server's approval page; every 2 s, for as long as the
    /// server keeps the request (5 min), one curl asks whether it was approved.
    fn connect_funic(&mut self, cx: &mut Context<Self>) {
        use unisic_upload::funic;
        let Some(Funic::Address(typed)) = &self.funic else { return };
        let typed = typed.clone();
        let connect = match funic::origin(&typed).and_then(|o| funic::start(&o, &funic::device_name())) {
            Ok(c) => Arc::new(c),
            Err(e) => return show_toast(e, cx),
        };
        cx.open_url(&connect.url);
        let job = Arc::new(Job::default());
        self.funic = Some(Funic::Waiting { typed, code: connect.code.clone(), job: job.clone() });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut result = Err(tr("No approval came within 5 minutes").to_string());
            for _ in 0..150 {
                let (c, w) = (connect.clone(), job.clone());
                match cx.background_spawn(async move { funic::claim(&c, &w) }).await {
                    Ok(None) => {}
                    done => {
                        result = done.map(Option::unwrap_or_default);
                        break;
                    }
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if job.canceled() {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                // Only while it is still this sheet's request: closing the sheet dropped it.
                let Some(Funic::Waiting { typed, job: running, .. }) = &this.funic else { return };
                if !Arc::ptr_eq(running, &job) {
                    return;
                }
                let key = match result {
                    Ok(key) => key,
                    Err(e) => {
                        this.funic = Some(Funic::Address(typed.clone()));
                        cx.notify();
                        return show_toast(e, cx);
                    }
                };
                let dest = funic::destination(&connect.origin, &key);
                let name = dest.name.clone();
                match this.uploads.save_destination(dest, "").and_then(|()| this.uploads.set_active(&name)) {
                    Ok(()) => {
                        show_toast(arg(tr("Connected to “%1”"), &[&name]), cx);
                        name_top(&this.uploads, cx);
                        this.close_sheet(cx);
                    }
                    Err(e) => show_toast(arg(tr("Couldn't save the upload servers: %1"), &[&e]), cx),
                }
            });
        })
        .detach();
    }

    /// A test under way is stopped, its curl with it; its result is no longer wanted.
    fn cancel_test(&mut self) {
        if let Test::Running(job) = std::mem::replace(&mut self.test, Test::Idle) {
            job.cancel();
        }
    }

    /// A write to the store: a failure is shown, success shows in the list itself.
    fn stored(&mut self, result: io::Result<()>, cx: &mut Context<Self>) {
        if let Err(e) = result {
            show_toast(arg(tr("Couldn't save the upload servers: %1"), &[&e]), cx);
        }
        name_top(&self.uploads, cx);
        cx.notify();
    }

    fn toggle_chain(&mut self, cx: &mut Context<Self>) {
        settings::toggle(cx, "uploadFailureChain");
        cx.notify();
    }

    fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        // A built-in stays: its delete button is dimmed, and this is the same rule.
        if self.uploads.find(name).is_none_or(|d| d.builtin) {
            return;
        }
        let result = self.uploads.remove_destination(name);
        self.stored(result, cx);
    }

    fn import(&mut self, path: &Path, cx: &mut Context<Self>) {
        match self.uploads.import_sxcu(path) {
            Ok(name) => show_toast(arg(tr("Imported “%1”"), &[&name]), cx),
            Err(e) => show_toast(e, cx),
        }
        name_top(&self.uploads, cx);
        cx.notify();
    }

    /// The system's file dialog (on Linux the portal's FileChooser), then the import.
    fn pick_sxcu(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(unisic_kit::dialog::open_file(
            tr("Import ShareX uploader (.sxcu)"),
            "",
            &[tr("ShareX custom uploader (*.sxcu *.json)"), tr("All files (*)")].join(";;"),
        ));
        cx.spawn(async move |this, cx| {
            let Some(paths) = unisic_kit::dialog::answer(picked, cx).await else { return };
            let Some(path) = paths.first() else { return };
            let _ = this.update(cx, |this, cx| this.import(path, cx));
        })
        .detach();
    }

    fn start_test(&mut self, cx: &mut Context<Self>) {
        // A field that does not parse is said in a toast, and nothing is sent.
        let dest = match self.editing.as_ref().map(Draft::build) {
            Some(Ok(dest)) => dest,
            Some(Err(e)) => return show_toast(e, cx),
            None => return,
        };
        self.cancel_test();
        let job = Arc::new(Job::default());
        self.test = Test::Running(job.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let worker = job.clone();
            let result = cx.background_spawn(async move { unisic_upload::test_destination(&dest, &worker) }).await;
            let _ = this.update(cx, |this, cx| {
                // Only while it is still this sheet's test: closing the sheet dropped it.
                if matches!(&this.test, Test::Running(running) if Arc::ptr_eq(running, &job)) {
                    this.test = Test::Done(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.editing else { return };
        let dest = match draft.build_for_save(&self.uploads.names()) {
            Ok(dest) => dest,
            Err(e) => return show_toast(e, cx),
        };
        let original = draft.original().to_string();
        // In place: a renamed server keeps its rank.
        match self.uploads.save_destination(dest, &original) {
            Ok(()) => {
                name_top(&self.uploads, cx);
                self.close_sheet(cx);
            }
            Err(e) => show_toast(arg(tr("Couldn't save the upload servers: %1"), &[&e]), cx),
        }
    }

    fn server_row(&self, ix: usize, s: &Destination, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // The top server is the one every upload starts on.
        let default = ix == 0;
        let name = SharedString::from(s.name.clone());
        // By name, not by slot: a row keeps its state while the list moves under it.
        let id = |part: &str| ElementId::Name(format!("{part}-{name}").into());
        let (for_grab, for_keys, for_delete, draft) = (name.clone(), name.clone(), name.clone(), Draft::of(s));
        let held = self.drag.as_ref().is_some_and(|d| d.name == s.name);
        let focus = window.use_keyed_state(id("grip-focus"), cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone();
        let lit = held || focus.is_focused(window);
        let press_focus = focus.clone();
        // The grip: drag a server to the top and it is the default, with the failure
        // chain running down the list from there. Up and Down do the same from the keys.
        let grip = div()
            .id(id("grip"))
            .relative()
            .w(px(24.))
            .h(px(40.))
            .flex()
            .items_center()
            .justify_center()
            .cursor(if held { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .track_focus(&focus)
            .role(Role::Button)
            .aria_label(arg(tr("Move %1"), &[&name]))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.focus(&press_focus, cx);
                    this.grab(&for_grab, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| match e.keystroke.key.as_str() {
                "up" => this.move_by_key(&for_keys, false, cx),
                "down" => this.move_by_key(&for_keys, true, cx),
                _ => {}
            }))
            .fade(id("grip-fade"), 0., ANIM_FAST, move |d, _, h| {
                let shade = if lit { 1. } else { h };
                d.child(icon("drag-handle", 16.).text_color(mix(TEXT_TERTIARY, rgb(TEXT_PRIMARY), shade))).when(
                    h > 0. && !held,
                    // The tip is cut for a 40 px anchor; the grip is 24 wide.
                    |d| d.child(div().absolute().top_0().left(px(-8.)).size(px(40.)).child(hover_tip(tr("Drag to the top to make it the default").into(), h))),
                )
            });
        let row = div()
            .h(px(56.))
            .flex()
            .items_center()
            .pl(px(5.))
            .pr(px(8.))
            .rounded(px(10.))
            .bg(card_fill(rgb(if held { SURFACE_TOP } else { SURFACE })))
            .border_1()
            .border_color(if held { rgb(ACCENT) } else { alpha(ACCENT, if default { 0.55 } else { 0.10 }) })
            .child(grip)
            .child(
                div()
                    .ml(px(4.))
                    .size(px(34.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(control_fill(rgb(SECONDARY)))
                    .child(icon(if s.is_curl() { "lock" } else { "globe" }, 18.).text_color(rgb(ACCENT))),
            )
            .child(
                div()
                    .mx(px(12.))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child(name.clone()),
                            )
                            .when(default, |d| d.child(chip(trc("DestinationsPage", "Default"), ACCENT)))
                            .when(!s.needs().is_empty(), |d| d.child(chip(trc("DestinationsPage", s.needs()), DANGER))),
                    )
                    .child(
                        div()
                            .text_size(px(FONT_S))
                            .text_color(TEXT_SECONDARY)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis_middle()
                            .child(s.request_url.clone()),
                    ),
            )
            // Sized for both buttons on every row and laid out from the right, so Edit
            // stands in one column at the edge whether or not the row can be deleted
            // (a built-in server cannot).
            .child(
                div()
                    .w(px(2. * 38. + 2.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap(px(2.))
                    .when(!s.builtin, |d| {
                        d.child(
                            icon_button(id("delete"), "line-trash", 16., false)
                                .aria_label(arg(trc("DestinationsPage", "Delete %1"), &[&name]))
                                .on_click(cx.listener(move |this, _, _, cx| this.remove(&for_delete, cx))),
                        )
                    })
                    .child(
                        icon_button(id("edit"), "line-pencil", 16., false)
                            .aria_label(arg(tr("Edit %1"), &[&name]))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_sheet(draft.clone(), cx))),
                    ),
            );
        // QML's `move` transition: a row glides to its new slot in 150 ms, the one in
        // hand included, which swaps slot by slot instead of chasing the pointer.
        let slot = ix as f32;
        row.relative().ease_to(id("glide"), slot, GLIDE, OUT_CUBIC, move |d, at| d.top(px((at - slot) * PITCH)))
    }

    fn grab(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(from) = self.uploads.destinations.iter().position(|d| d.name == name) {
            self.drag = Some(Drag { name: name.into(), from });
            cx.notify();
        }
    }

    /// The server in hand goes to `slot`, in the list only: the file is written on release.
    fn drag_to(&mut self, slot: usize, cx: &mut Context<Self>) {
        let Some(drag) = &self.drag else { return };
        let list = &mut self.uploads.destinations;
        let Some(at) = list.iter().position(|d| d.name == drag.name) else { return };
        let slot = slot.min(list.len() - 1);
        if at != slot {
            let held = list.remove(at);
            list.insert(slot, held);
            cx.notify();
        }
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        let list = &mut self.uploads.destinations;
        if let Some(to) = list.iter().position(|d| d.name == drag.name)
            && to != drag.from
        {
            // Back where it was picked up, so the store makes the move and writes it.
            let held = list.remove(to);
            list.insert(drag.from, held);
            let result = self.uploads.move_destination(drag.from, to);
            self.stored(result, cx);
        }
        cx.notify();
    }

    /// Up and Down on a focused grip: one slot, saved at once.
    fn move_by_key(&mut self, name: &str, down: bool, cx: &mut Context<Self>) {
        let Some(at) = self.uploads.destinations.iter().position(|d| d.name == name) else { return };
        let to = if down { at + 1 } else { at.saturating_sub(1) };
        let result = self.uploads.move_destination(at, to);
        self.stored(result, cx);
    }

    // The result of a test upload, on top of the sheet's fields.
    fn test_banner(&self) -> Option<Div> {
        let sheet = self.sheet;
        let (color, title, detail, link) = match &self.test {
            Test::Idle => return None,
            Test::Running(_) => (TEXT_SECONDARY.rgba(), tr("Testing the upload…"), "", ""),
            Test::Done(Ok(url)) if url.is_empty() => (
                rgb(SUCCESS),
                tr("Upload worked, but no link came back. Set a public URL base so the copied link points at the uploaded file."),
                "",
                "",
            ),
            Test::Done(Ok(url)) => (rgb(SUCCESS), tr("Upload worked. The server answered with:"), "", url.as_str()),
            Test::Done(Err(e)) => (rgb(DANGER), tr("Upload failed"), e.as_str(), ""),
        };
        let running = matches!(self.test, Test::Running(_));
        Some(
            div()
                .p(px(SPACING_M - 1.))
                .rounded(px(RADIUS_M))
                .bg(card_fill(rgb(SURFACE)))
                .border_1()
                .border_color(if running { DIVIDER.rgba() } else { color })
                .flex()
                .flex_col()
                .gap(px(SPACING_XS))
                .child(div().text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).text_color(color).child(title))
                // A field only so the link can be selected and copied: it is a result.
                .when(!link.is_empty(), |d| {
                    d.child(
                        text_field(("test-link", sheet), link.to_string(), "", "")
                            .read_only()
                            .w_full()
                            .aria_label(tr("Upload test result")),
                    )
                })
                .when(!detail.is_empty(), |d| {
                    d.child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(detail.to_string()))
                }),
        )
    }

    fn edit_sheet(&self, s: &Draft, page_h: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        fn close(this: &mut ServersPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<ServersPage>) {
            this.close_sheet(cx);
        }
        let http = !s.curl;
        let (imgur, vgy_me, multipart) = (s.imgur(), s.vgy_me(), http && s.body == 0);
        let (page, sheet) = (cx.weak_entity(), self.sheet);
        let field = |id: &'static str, text: &str, placeholder: &'static str, set: fn(&mut Draft) -> &mut String| {
            text_field((id, sheet), text.to_string(), placeholder, "").w_full().on_change(typed(&page, set))
        };
        // The fields with variables keep their text here, where the chip bar types into it.
        let ids = ["url", "data", "url-path"];
        let texts = [&s.url, &s.data, &s.url_path];
        let inputs: [Entity<TextInput>; 3] =
            std::array::from_fn(|k| window.use_keyed_state((ids[k], sheet), cx, |_, cx| TextInput::new(&(ids[k], sheet).into(), texts[k], cx)));
        let vars = [if s.curl { URL_VARS_CURL } else { URL_VARS_HTTP }, DATA_VARS, PATH_VARS];
        let focused = inputs.iter().position(|i| i.read(cx).focused(window));
        let viewport = &self.sheet_scroll;
        // QML's VarField: the variables in the text are drawn as pills, and the focused
        // one offers them as chips.
        let var_field = |k: usize, name: &'static str, pills: Pills, placeholder: &'static str, set: fn(&mut Draft) -> &mut String| {
            mark(div(), ids[k])
                .relative()
                .w_full()
                .child(token_field((ids[k], sheet), "", pills, placeholder, "").over(&inputs[k]).w_full().aria_label(name).on_change(typed(&page, set)))
                .when(focused == Some(k), |d| d.child(var_bar(&inputs[k], vars[k], viewport)))
        };
        let note = |text: &'static str| div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(text);
        let pick = |set: fn(&mut Draft, usize)| {
            cx.listener(move |this, &ix: &usize, _, cx| {
                if let Some(draft) = &mut this.editing {
                    set(draft, ix);
                }
                cx.notify();
            })
        };
        let fields = div()
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .children(self.test_banner())
            // The caret lands here, so the sheet is usable from the keyboard as it opens.
            .child(labeled(tr("Name"), "", field("name", &s.name, tr("e.g. my-server"), |d| &mut d.name).aria_label(tr("Name")).autofocus()))
            .child(labeled(
                tr("Type"),
                tr("http for web APIs and public hosts, curl for FTP/SFTP and S3."),
                combo_box("type", &["http", "curl"], s.curl as usize).aria_label(tr("Type")).on_select(pick(|d, ix| d.curl = ix == 1)).w_full(),
            ))
            .child(labeled(
                tr("Request URL"),
                if s.curl {
                    tr("%file% is replaced by the file name. Without it the name is added at the end, which is what FTP and SFTP folders want.")
                } else {
                    tr("%file% is replaced by the file name. Without it the address is sent exactly as typed.")
                },
                var_field(
                    0,
                    tr("Request URL"),
                    file_runs,
                    if s.curl {
                        tr("sftp://host/path/  or  https://host/upload/%file%")
                    } else {
                        tr("https://host/api/upload  or  https://host/put/%file%")
                    },
                    |d| &mut d.url,
                ),
            ))
            .when(http, |d| {
                d.child(labeled(tr("Request body"), "", combo_box("body", BODY, s.body).aria_label(tr("Request body")).label(|_, o| tr(o)).on_select(pick(|d, ix| d.body = ix)).w_full()))
            })
            .when(multipart, |d| {
                d.child(labeled(tr("File form field name"), "", field("form-name", &s.form_name, "file", |d| &mut d.form_name).aria_label(tr("File form field name"))))
            })
            .when(http && s.body == 1, |d| {
                d.child(labeled(
                    tr("JSON body"),
                    tr("$base64$ is the file itself, $filename$ its name, $mime$ its type."),
                    var_field(1, tr("JSON body"), data_runs, r#"e.g. {"image":"$base64$","name":"$filename$"}"#, |d| &mut d.data),
                ))
            })
            .when(multipart && !vgy_me, |d| {
                d.child(labeled(
                    tr("Extra form fields (JSON)"),
                    "",
                    field("args", &s.args, r#"e.g. {"reqtype":"fileupload"}"#, |d| &mut d.args).aria_label(tr("Extra form fields (JSON)")),
                ))
            })
            .when(multipart && vgy_me, |d| {
                d.child(labeled(tr("vgy.me user key"), "", field("user-key", &s.user_key, tr("e.g. your-user-key"), |d| &mut d.user_key).aria_label(tr("vgy.me user key"))))
                    .child(note(
                        tr("User key from https://vgy.me/account/details#userkeys. Required because vgy.me does not allow anonymous uploads."),
                    ))
            })
            .child(labeled(
                tr("URL extractor"),
                if s.curl {
                    tr("Reads the link out of what the server answers. Leave it empty for a plain file server that answers nothing, and fill in the public URL base below instead.")
                } else {
                    ""
                },
                var_field(2, tr("URL extractor"), var_runs, tr("$text$, $json:files[0].url$ or $regex:…$"), |d| &mut d.url_path),
            ))
            .when(imgur, |d| {
                d.child(labeled(tr("Imgur Client-ID"), "", field("client-id", &s.client_id, tr("e.g. 1a2b3c4d5e6f7g8"), |d| &mut d.client_id).aria_label(tr("Imgur Client-ID"))))
                    .child(note(
                        tr("Unisic ships no Client-ID: it identifies the application, so a shared one would put every user on one daily cap. Register a free application at https://api.imgur.com/oauth2/addclient - pick “Anonymous usage without user authorization” - and paste its Client-ID here. Uploads stay anonymous; they never appear in your Imgur gallery."),
                    ))
            })
            .when(!imgur, |d| {
                d.child(labeled(
                    tr("Headers (JSON)"),
                    "",
                    field("headers", &s.headers, r#"e.g. {"Authorization":"Bearer x"}"#, |d| &mut d.headers).aria_label(tr("Headers (JSON)")),
                ))
            })
            .when(s.curl, |d| {
                d.child(labeled(tr("Credentials"), "", field("user", &s.user, tr("user:password (curl -u)"), |d| &mut d.user).aria_label(tr("Credentials"))))
                    .child(labeled(
                        tr("S3 region (optional)"),
                        tr("Set for Amazon S3 or an S3-compatible store (Cloudflare R2: auto, MinIO: us-east-1): the upload is then signed with Credentials as access-key:secret-key, the request URL is the bucket address ending in /%file%, and the link is the object's address unless a public URL base is set. A public object needs the store's own policy or an x-amz-acl header."),
                        field("s3-region", &s.s3_region, tr("e.g. eu-central-1"), |d| &mut d.s3_region).aria_label(tr("S3 region (optional)")),
                    ))
                    .child(labeled(
                        tr("Public URL base (optional)"),
                        tr("Where the uploaded file is reachable from. With neither this nor a URL extractor, a curl upload succeeds but no link can be copied."),
                        field("public-base", &s.public_base, tr("https://host/dir/"), |d| &mut d.public_base).aria_label(tr("Public URL base (optional)")),
                    ))
            });

        // Save and Test are always there, dimmed until there is an address (and, for
        // Save, a name). Anything else wrong is said in a toast when they are pressed.
        let testing = matches!(self.test, Test::Running(_));
        let can_test = !testing && !s.url.trim().is_empty();
        let can_save = !s.name.trim().is_empty() && !s.url.trim().is_empty();
        let footer = div()
            .flex()
            .flex_col()
            .gap(px(SPACING_S))
            .when(s.curl, |d| {
                d.child(note(
                    tr("A test upload really writes unisic-test.png to this server. Unisic cannot remove it again."),
                ))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        key_stop(
                            ("test-stop", sheet),
                            can_test,
                            button(
                                "test",
                                if testing { tr("Testing…") } else { tr("Test upload") },
                                "upload-cloud",
                                Variant::Tonal,
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.start_test(cx)))
                            .when(!can_test, |b| disabled(b, 0.4)),
                            |this, cx| this.start_test(cx),
                            window,
                            cx,
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(SPACING_M))
                            .child(key_stop(
                                ("cancel-stop", sheet),
                                true,
                                button("cancel", tr("Cancel"), "", Variant::Ghost, false).on_click(cx.listener(close)),
                                |this, cx| this.close_sheet(cx),
                                window,
                                cx,
                            ))
                            .child(key_stop(
                                ("save-stop", sheet),
                                can_save,
                                button("save", tr("Save"), "", Variant::Filled, false)
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                                    .when(!can_save, |b| disabled(b, 0.4)),
                                |this, cx| this.save(cx),
                                window,
                                cx,
                            )),
                    ),
            );
        let title = if s.original().is_empty() { tr("New server") } else { tr("Edit server") };
        self.frame(title, fields, footer, page_h, cx)
    }

    fn funic_sheet(&self, page_h: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        fn close(this: &mut ServersPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<ServersPage>) {
            this.close_sheet(cx);
        }
        let sheet = self.sheet;
        let cancel = key_stop(
            ("funic-cancel-stop", sheet),
            true,
            button("funic-cancel", tr("Cancel"), "", Variant::Ghost, false).on_click(cx.listener(close)),
            |this, cx| this.close_sheet(cx),
            window,
            cx,
        );
        let mut footer = div().flex().justify_end().gap(px(SPACING_M)).child(cancel);
        let body = match &self.funic {
            Some(Funic::Waiting { code, .. }) => div()
                .flex()
                .flex_col()
                .gap(px(SPACING_M))
                .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(tr("Your browser opens Funic. Sign in there and approve this code:")))
                .child(
                    div()
                        .text_size(px(FONT_XL * 1.6))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(code.clone()),
                )
                .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(tr("Waiting for approval…"))),
            _ => {
                let typed = match &self.funic {
                    Some(Funic::Address(t)) => t.clone(),
                    _ => String::new(),
                };
                let can = !typed.trim().is_empty();
                footer = footer.child(key_stop(
                    ("funic-connect-stop", sheet),
                    can,
                    button("funic-connect", tr("Connect"), "", Variant::Filled, false)
                        .on_click(cx.listener(|this, _, _, cx| this.connect_funic(cx)))
                        .when(!can, |b| disabled(b, 0.4)),
                    |this, cx| this.connect_funic(cx),
                    window,
                    cx,
                ));
                let page = cx.weak_entity();
                div().child(labeled(
                    tr("Server address"),
                    tr("Funic opens in your browser; approve there and Unisic gets a key of its own."),
                    text_field(("funic-address", sheet), typed, tr("e.g. img.example.com"), "")
                        .w_full()
                        .aria_label(tr("Server address"))
                        .autofocus()
                        .on_change(move |text, _, cx| {
                            let _ = page.update(cx, |this, cx| {
                                if let Some(Funic::Address(t)) = &mut this.funic {
                                    *t = text.into();
                                    cx.notify();
                                }
                            });
                        }),
                ))
            }
        };
        self.frame(tr("Connect Funic"), body, footer, page_h, cx)
    }

    /// The sheet over the page: a title, the part that scrolls, and the buttons. Tab goes
    /// round its own stops; Escape and a click beside it close it.
    fn frame(&self, title: &'static str, body: impl IntoElement, footer: impl IntoElement, page_h: f32, cx: &mut Context<Self>) -> AnyElement {
        fn close(this: &mut ServersPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<ServersPage>) {
            this.close_sheet(cx);
        }
        let sheet_focus = self.sheet_focus.clone();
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
                    .on_click(cx.listener(close)),
            )
            .child(
                div()
                    .id("sheet")
                    .occlude()
                    .track_focus(&self.sheet_focus)
                    // Tab goes round the sheet's own stops and never out to the page behind.
                    .capture_key_down(cx.listener(move |_, e: &KeyDownEvent, window, cx| {
                        if e.keystroke.key != "tab" {
                            return;
                        }
                        cx.stop_propagation();
                        tab_within(&sheet_focus, e.keystroke.modifiers.shift, window, cx);
                    }))
                    // Escape closes it like every other overlay. A focused field binds the
                    // key to its own Leave, so that is caught on the way down.
                    .capture_action(cx.listener(|this, _: &Leave, _, cx| this.close_sheet(cx)))
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "escape" {
                            this.close_sheet(cx);
                        }
                    }))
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
                            .child(title),
                    )
                    .child(
                        div()
                            .id("sheet-body")
                            .track_scroll(&self.sheet_scroll)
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
}

// A page that goes away takes its test upload with it.
impl Drop for ServersPage {
    fn drop(&mut self) {
        self.cancel_test();
        self.cancel_funic();
    }
}

/// A sheet button as a Tab stop: a ring while it has the keyboard, Enter and Space
/// press it. A button that does not apply is no stop, so Tab passes it by.
fn key_stop(
    id: (&'static str, usize),
    enabled: bool,
    button: impl IntoElement,
    press: fn(&mut ServersPage, &mut Context<ServersPage>),
    window: &mut Window,
    cx: &mut Context<ServersPage>,
) -> Stateful<Div> {
    let focus = window.use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone();
    let ring = enabled && focus.is_focused(window);
    div()
        .id(id)
        .relative()
        .when(enabled, |d| {
            d.track_focus(&focus).on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    press(this, cx);
                }
            }))
        })
        .child(button)
        .when(ring, |d| d.child(div().absolute().inset(px(-3.)).rounded(px(23.)).border_2().border_color(rgb(ACCENT))))
}

/// A field's `on_change`: the text goes into the draft, and the page redraws, since
/// what is typed decides which fields apply and whether Save and Test do.
fn typed(
    page: &WeakEntity<ServersPage>,
    set: fn(&mut Draft) -> &mut String,
) -> impl Fn(&str, &mut Window, &mut App) + 'static {
    let page = page.clone();
    move |text, _, cx| {
        let _ = page.update(cx, |this, cx| {
            if let Some(draft) = &mut this.editing {
                *set(draft) = text.into();
                cx.notify();
            }
        });
    }
}

impl Render for ServersPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The Settings page changes these too.
        self.uploads.options = Options::of(settings::get(cx));
        // UNISIC_SERVERS_KEYS=tab,shift-tab,escape,down,... presses these keys in
        // this window, one every 150 ms, once the page is up: what a keyboard would do.
        if let Some(keys) = self.dev_keys.take() {
            // Leaked: the keystroke parser wants a 'static str, and this runs once per launch.
            let keys: &'static str = keys.leak();
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(450)).await;
                for key in keys.split(',') {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    let Ok(key) = gpui::Keystroke::parse(key) else { continue };
                    let _ = cx.update(|window, cx| window.dispatch_keystroke(key, cx));
                }
            })
            .detach();
        }
        match std::mem::take(&mut self.refocus) {
            Refocus::Remember => self.opener = window.focused(cx),
            // Back to where the keyboard was, when that is on this page; otherwise to the
            // page itself (QML's list), so Tab and the arrows go on working here.
            Refocus::Restore => match self.opener.take().filter(|o| self.page_focus.contains(o, window)) {
                Some(opener) => window.focus(&opener, cx),
                None => window.focus(&self.page_focus, cx),
            },
            Refocus::Keep => {}
        }
        let (_, page_h) = page_size(window);
        let compact = page_h < 760.;
        let top = if compact { 20. } else { 28. };

        let header = div()
            .w_full()
            .max_w(px(1120.))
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
                    .child(page_title(tr("Servers")))
                    .child(div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(if self.uploads.options.copy_link {
                        tr("Modular uploaders: custom HTTP APIs plus FTP/SFTP via curl. When an upload returns a link, it is copied to your clipboard.")
                    } else {
                        tr("Modular uploaders: custom HTTP APIs plus FTP/SFTP via curl.")
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(header_button("add", tr("Add custom server"), "line-plus", "").on_click(cx.listener(|this, _, _, cx| {
                        this.open_sheet(Draft::new_server(), cx);
                    })))
                    .child(
                        header_button("import", tr("Import .sxcu"), "folder-open", "")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_sxcu(cx))),
                    )
                    .child(
                        header_button("funic", tr("Connect Funic"), "line-link", "")
                            .on_click(cx.listener(|this, _, _, cx| this.open_funic(cx))),
                    ),
            );

        fn toggle_chain(this: &mut ServersPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<ServersPage>) {
            this.toggle_chain(cx);
        }
        let rows =
            self.uploads.destinations.iter().enumerate().map(|(i, s)| self.server_row(i, s, window, cx)).collect::<Vec<_>>();
        // While a server is in hand the whole window is listened to: the slot under
        // the pointer, not the distance travelled, so it is still right after the
        // page scrolls under a held card.
        let tracker = self.drag.is_some().then(|| {
            let page = cx.weak_entity();
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let (top, moved) = (bounds.top(), page.clone());
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let slot = (f32::from(e.position.y - top) / PITCH).floor().max(0.) as usize;
                            let _ = moved.update(cx, |this, cx| this.drag_to(slot, cx));
                        }
                    });
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = page.update(cx, |this, cx| this.release(cx));
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
        });
        let list = div()
            .w_full()
            .max_w(px(1120.))
            .pt(px(4.))
            .pb(px(top))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(self.problem.clone().map(|text| div().text_size(px(13.)).text_color(rgb(DANGER)).child(text)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_label(tr("Upload order")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .id("chain-caption")
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .cursor_pointer()
                                    .child(tr("Failure Chain"))
                                    .on_click(cx.listener(toggle_chain)),
                            )
                            .child(
                                mini_switch("chain", self.uploads.options.failure_chain)
                                    .aria_label(tr("Failure Chain"))
                                    .on_click(cx.listener(toggle_chain)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("chain-help")
                    .relative()
                    .text_size(px(FONT_S))
                    .text_color(TEXT_SECONDARY)
                    // Cut to two lines in a short window: the whole text is then in the tip.
                    .fade("chain-help-tip", 0., ANIM_FAST, move |d, _, h| {
                        d.child(div().when(compact, |d| d.line_clamp(2).text_ellipsis()).child(tr(CHAIN_HELP))).when(compact && h > 0., |d| {
                            d.child(gpui::deferred(
                                div().absolute().top_full().left_0().pt(px(4.)).opacity(h).child(
                                    div()
                                        .w(px(480.))
                                        .px(px(10.))
                                        .py(px(6.))
                                        .rounded(px(RADIUS_S))
                                        .bg(TOOLTIP_BG)
                                        .border_1()
                                        .border_color(alpha(0xFFFFFF, 0.18))
                                        .text_color(rgb(TOOLTIP_TEXT))
                                        .child(tr(CHAIN_HELP)),
                                ),
                            ))
                        })
                    }),
            )
            .child(div().h(px(4.)))
            .when(rows.is_empty(), |d| {
                d.child(div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(
                    tr("No upload destinations yet. Add one to send captures straight to your own server or a public host."),
                ))
            })
            .child(div().relative().flex().flex_col().gap(px(8.)).children(rows).children(tracker));

        let sheet = match &self.editing {
            Some(s) => Some(self.edit_sheet(&s.clone(), page_h, window, cx)),
            None => self.funic.is_some().then(|| self.funic_sheet(page_h, window, cx)),
        };

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            // Close to Qt's text heights, which follow the font's own metrics.
            .line_height(relative(1.36))
            .text_color(rgb(TEXT_PRIMARY))
            .track_focus(&self.page_focus)
            // Tab walks the grips; with the sheet up it has its own round.
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "tab" && !this.modal_open() {
                    tab_within(&this.page_focus, e.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().flex_none().px(px(40.)).pt(px(top)).child(header))
            .child(
                div()
                    .id("servers-list")
                    .flex_1()
                    .min_h_0()
                    .mt(px(if compact { 18. } else { 24. }))
                    .px(px(40.))
                    .overflow_y_scroll()
                    .child(list),
            )
            .children(sheet)
    }
}

// UploadManager::templateHelp's chips: token, label, what it stands for, and how many
// chars the caret goes back into the token (a path or pattern goes there).
type Var = (&'static str, &'static str, &'static str, usize);

// Only curl adds the name when the token is absent, so only its chip promises that.
const URL_VARS_CURL: &[Var] = &[(
    "%file%",
    "File name",
    "The name of the uploaded file. Without it the name is added at the end of the address, which is what FTP and SFTP folders want.",
    0,
)];
const URL_VARS_HTTP: &[Var] = &[("%file%", "File name", "The name of the uploaded file, put right into the address.", 0)];
const DATA_VARS: &[Var] = &[
    ("$base64$", "File as base64", "The whole file, base64-encoded, inline in the body.", 0),
    ("$filename$", "File name", "The name of the uploaded file.", 0),
    ("$mime$", "File type", "The file's MIME type, for example image/png.", 0),
];
const PATH_VARS: &[Var] = &[
    ("$text$", "Whole answer", "Everything the server answered, used as the link.", 0),
    ("$json:$", "Value from JSON", "A field of a JSON answer, by path: $json:data.link$ or $json:files[0].url$.", 1),
    ("$regex:$", "Match by pattern", "The first group a regular expression matches in the answer.", 1),
];

// UVarBar: the focused field's variables as chips, floating under it over the form so
// nothing below moves, and pulled up into the scrolled part when the field is at its
// bottom edge. The chips are no Tab stops: each field's hint names its variables.
fn var_bar(input: &Entity<TextInput>, vars: &'static [Var], viewport: &ScrollHandle) -> impl IntoElement + use<> {
    let chips = vars.iter().map(|&(token, label, description, back)| {
        let (label, description) = (tr(label), tr(description));
        let input = input.clone();
        mark(
            div()
                .id(token)
                .role(Role::Button)
                .aria_label(label)
                .aria_description(description)
                .h(px(28.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(14.))
                .border_1()
                .border_color(DIVIDER)
                .bg(control_fill(rgb(SURFACE)))
                .hover_fade(|d| d.bg(control_fill(rgb(SURFACE_HI))))
                .text_size(px(FONT_S))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(TEXT_SECONDARY)
                .cursor_pointer()
                .child(label)
                .on_click(move |_, window, cx| input.update(cx, |i, cx| i.insert_token(token, back, window, cx))),
            token,
        )
    });
    let bar = div()
        .absolute()
        .top_full()
        .mt(px(SPACING_XS))
        .left_0()
        .w_full()
        .p(px(SPACING_S))
        .flex()
        .flex_wrap()
        .gap(px(SPACING_XS))
        .rounded(px(RADIUS_M))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(DIVIDER)
        .occlude()
        .children(chips);
    gpui::deferred(Within { viewport: viewport.clone(), child: mark(bar, "var-bar").into_any_element() })
}

// Lays `child` out where it stands and moves it up or down into `viewport` when it
// would hang past either edge.
struct Within {
    viewport: ScrollHandle,
    child: AnyElement,
}

impl Element for Within {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        // The viewport was laid out this frame already: deferred elements come last.
        let room = self.viewport.bounds();
        let top = bounds.top().min(room.bottom() - bounds.size.height).max(room.top());
        window.with_element_offset(gpui::point(px(0.), top - bounds.top()), |window| self.child.prepaint(window, cx));
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
    }
}

// Tags an element for the tests, which find it by name.
#[cfg(test)]
fn mark<E: InteractiveElement>(e: E, name: &'static str) -> E {
    e.debug_selector(move || name.into())
}
#[cfg(not(test))]
fn mark<E>(e: E, _: &'static str) -> E {
    e
}

// The three fields' variables, in step with UploadManager::templateHelp's patterns.
// A URL extractor: \$(?:text|json:[^$]+|regex:[^$]+)\$.
fn var_runs(s: &str) -> Vec<(&str, bool)> {
    token_runs(s, '$', |body| body == "text" || ["json:", "regex:"].iter().any(|p| body.len() > p.len() && body.starts_with(p)))
}

// A request URL: %file%.
fn file_runs(s: &str) -> Vec<(&str, bool)> {
    token_runs(s, '%', |body| body == "file")
}

// A custom JSON body: \$(?:base64|filename|mime)\$.
fn data_runs(s: &str) -> Vec<(&str, bool)> {
    token_runs(s, '$', |body| matches!(body, "base64" | "filename" | "mime"))
}

// Runs of (text, is_variable): the spans UTextField pills, a variable being `var`
// between two `mark`s.
fn token_runs(s: &str, mark: char, var: fn(&str) -> bool) -> Vec<(&str, bool)> {
    let mut runs = Vec::new();
    let (mut from, mut plain) = (0, 0);
    while let Some(a) = s[from..].find(mark).map(|i| from + i) {
        let Some(e) = s[a + 1..].find(mark).map(|i| a + 1 + i) else { break };
        if !var(&s[a + 1..e]) {
            from = a + 1;
            continue;
        }
        if plain < a {
            runs.push((&s[plain..a], false));
        }
        runs.push((&s[a..=e], true));
        (from, plain) = (e + 1, e + 1);
    }
    if plain < s.len() {
        runs.push((&s[plain..], false));
    }
    runs
}

/// templateVarsCheck's upload half: every variable a field offers is drawn as one and
/// is one the sender resolves. Each line is a failure.
pub fn variable_fails() -> Vec<String> {
    use unisic_upload::{curl_target_url, extract_url, request_url_with_file_name};
    type Runs = fn(&str) -> Vec<(&str, bool)>;
    let fields: [(&str, &[Var], Runs, fn(&str) -> String); 3] = [
        ("requestUrl/curl", URL_VARS_CURL, file_runs, |t| curl_target_url(&format!("https://host/up/{t}"), "shot.png")),
        ("requestUrl/http", URL_VARS_HTTP, file_runs, |t| request_url_with_file_name(&format!("https://host/up/{t}"), "shot.png")),
        ("urlPath/http", PATH_VARS, var_runs, |t| extract_url(t, br#"{"x":"https://host/shot.png"}"#)),
    ];
    let mut fails = Vec::new();
    for (field, vars, runs, substitute) in fields {
        for &(token, _, _, back) in vars {
            // A chip whose caret goes back types a token the user still has to finish.
            let mut filled = token.to_owned();
            if back > 0 {
                filled.insert(token.len() - back, 'x');
            }
            if runs(&filled) != [(filled.as_str(), true)] {
                fails.push(format!("{field}: pattern misses {filled}"));
            }
            if substitute(&filled).contains(&filled) {
                fails.push(format!("{field}: {filled} not substituted"));
            }
        }
    }
    if request_url_with_file_name("https://api.host/v1/upload", "shot.png") != "https://api.host/v1/upload" {
        fails.push("requestUrl/http: a URL without the token was rewritten".into());
    }
    let mut body: Vec<&str> = DATA_VARS.iter().map(|v| v.0).collect();
    body.sort_unstable();
    let sent = "$base64$ $filename$ $mime$";
    if body.join(" ") != sent || data_runs(sent).iter().filter(|r| r.1).count() != 3 {
        fails.push(format!("data: offers {} (the sender substitutes $base64$,$filename$,$mime$)", body.join(",")));
    }
    fails
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext, px};
    use unisic_kit::settings;
    use unisic_upload::Uploads;

    #[test]
    fn every_offered_variable_is_drawn_and_resolved() {
        assert_eq!(super::variable_fails(), Vec::<String>::new());
        assert_eq!(super::var_runs("$json:$"), [("$json:$", false)], "an unfinished token is no variable yet");
    }

    #[gpui::test]
    fn the_setting_names_the_top_server(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-servers-agree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        cx.update(|cx| settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        let mut uploads = Uploads::open(&dir);
        let names = uploads.names();
        // A named server moves up on a load.
        cx.update(|cx| settings::set(cx, "activeDestination", names[2].clone()));
        cx.update(|cx| super::agree(&mut uploads, cx)).unwrap();
        assert_eq!(Uploads::open(&dir).names()[0], names[2]);
        // One deleted since leaves the top, and the setting names it.
        cx.update(|cx| settings::set(cx, "activeDestination", "gone"));
        cx.update(|cx| super::agree(&mut uploads, cx)).unwrap();
        assert_eq!(cx.update(|cx| settings::text(cx, "activeDestination")), names[2]);
        // The pruned 0x0.st gives way to catbox.moe.
        cx.update(|cx| settings::set(cx, "activeDestination", "0x0.st"));
        cx.update(|cx| super::agree(&mut uploads, cx)).unwrap();
        assert_eq!(cx.update(|cx| settings::text(cx, "activeDestination")), "catbox.moe");
        assert_eq!(uploads.names()[0], "catbox.moe");
        // A reorder: the setting follows the new top.
        uploads.move_destination(3, 0).unwrap();
        cx.update(|cx| super::name_top(&uploads, cx));
        assert_eq!(cx.update(|cx| settings::text(cx, "activeDestination")), uploads.names()[0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // The page in gpui's headless window, over a data folder of the test's own.
    fn page<'a>(name: &str, height: f32, cx: &'a mut TestAppContext) -> (gpui::Entity<super::ServersPage>, &'a mut VisualTestContext) {
        let dir = std::env::temp_dir().join(format!("unisic-servers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        cx.update(|cx| {
            unisic_kit::input::bind_text_keys(cx);
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf")));
        });
        let (view, cx) = cx.add_window_view(|_, cx| super::ServersPage::over(Uploads::open(&dir), cx));
        cx.simulate_resize(gpui::size(px(1000.), px(height)));
        view.update_in(cx, |p, window, cx| {
            window.activate_window();
            p.open_sheet(super::Draft::new_server(), cx);
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn click(name: &'static str, cx: &mut VisualTestContext) {
        let b = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on the page"));
        cx.simulate_click(b.center(), Modifiers::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_chip_types_its_variable_into_the_focused_field(cx: &mut TestAppContext) {
        let (view, cx) = page("chips", 1400., cx);
        assert!(cx.debug_bounds("var-bar").is_none(), "no chips until a field with variables has the keyboard");
        click("url", cx);
        assert!(cx.debug_bounds("%file%").is_some() && cx.debug_bounds("$text$").is_none(), "the URL's own chips");
        click("url-path", cx);
        // The second chip steps past the token the first left the caret in.
        click("$json:$", cx);
        click("$regex:$", cx);
        let field = cx.debug_bounds("url-path").unwrap();
        let bar = cx.debug_bounds("var-bar").unwrap();
        assert!(bar.top() > field.bottom(), "under the field it serves");
        let typed = format!("{}$json:$$regex:$", super::Draft::new_server().url_path);
        assert_eq!(view.read_with(cx, |p, _| p.editing.as_ref().unwrap().url_path.clone()), typed);
    }

    #[gpui::test]
    fn the_chips_of_a_field_at_the_bottom_edge_stay_in_the_sheet(cx: &mut TestAppContext) {
        let (view, cx) = page("edge", 640., cx);
        let room = view.read_with(cx, |p, _| p.sheet_scroll.bounds());
        let field = cx.debug_bounds("url-path").unwrap();
        // Scrolled so the field's bottom is the sheet's.
        view.update(cx, |p, cx| {
            let at = p.sheet_scroll.offset();
            p.sheet_scroll.set_offset(gpui::point(at.x, at.y - (field.bottom() - room.bottom())));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("url-path").unwrap().bottom(), room.bottom());
        click("url-path", cx);
        let bar = cx.debug_bounds("var-bar").unwrap();
        assert_eq!(bar.bottom(), room.bottom(), "pulled up over the field rather than hanging past the sheet");
    }

    #[test]
    fn var_runs_pills_only_variables() {
        assert_eq!(
            super::var_runs("https://x/$json:data.link$?a"),
            [("https://x/", false), ("$json:data.link$", true), ("?a", false)]
        );
        assert_eq!(super::var_runs("$5 $text$"), [("$5 ", false), ("$text$", true)]);
        assert_eq!(super::var_runs("$json:$"), [("$json:$", false)]);
        assert_eq!(super::file_runs("https://h/50%/%file%"), [("https://h/50%/", false), ("%file%", true)]);
        assert_eq!(super::data_runs(r#"{"a":"$base64$","b":"$text$"}"#), [(r#"{"a":""#, false), ("$base64$", true), (r#"","b":"$text$"}"#, false)]);
    }
}

// ---- unisic-kit primitives this page needs that kit.rs does not have yet ----
// gpui borders take layout space and QML's do not, so paddings below are the
// QML inset minus the 1 px border.

// The "Default" and "Needs …" chips on a server row.
fn chip(text: &'static str, color: u32) -> Div {
    div()
        .h(px(18.))
        .flex_none()
        .flex()
        .items_center()
        .px(px(5.))
        .rounded(px(9.))
        .bg(alpha(color, 0.18))
        .border_1()
        .border_color(alpha(color, 0.5))
        .text_size(px(11.))
        // The 16 px inside the border: a taller line box puts the label a pixel low.
        .line_height(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(legible(color, SURFACE, 0.18))
        .child(text)
}

// The edit sheet's Labeled: caption, control, optional hint.
fn labeled(label: &'static str, hint: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(SPACING_XS))
        .child(div().text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).text_color(TEXT_SECONDARY).child(label))
        .child(control)
        .when(!hint.is_empty(), |d| d.child(div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(hint)))
}
