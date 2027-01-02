// The Unisic window in gpui: chrome after unisic/qml/Main.qml (44 px header, 76 px
// rail, frameless with its own window buttons and resize edges), pages in src/pages.
// A Windows release build opens no console window: its stderr goes to the log file.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod cli;
mod link;
mod migrate;
mod pages;
mod search;
mod smoke;

use gpui::{
    AnimationExt as _, AnyView, AnyWindowHandle, App, AppContext, AssetSource, Bounds, Context, CursorStyle, Div, Entity, FocusHandle,
    FontWeight, Global, KeyBinding, MouseButton, Pixels, Point, QuitMode, ResizeEdge, ScrollHandle, SharedString, Stateful,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, actions, div, img,
    prelude::*, px, relative, size,
};
use gpui_platform::application;
use page_capture::Aside;
use pages::Page;
use unisic_i18n::{tr, trc};
use std::{borrow::Cow, cell::Cell, path::{Path, PathBuf}, rc::Rc, time::Duration};
use unisic_kit::{anim::AnimateExt, kit, theme::*};
use unisic_shell::{Action, instance::{Command, Start}};

actions!(
    unisic,
    [
        ShowCapture, ShowRecord, ShowClips, ShowEdit, ShowHistory, ShowFunic, ShowServers, ShowSettings, FocusSearch,
        HideWindow, QuitApp, ToggleShortcuts, ToggleFullScreen
    ]
);

// The SVGs and PNGs under assets/, embedded by build.rs and sorted by path.
static ASSETS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/assets.rs"));

struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ASSETS.binary_search_by_key(&path, |(p, _)| p).ok().map(|i| Cow::Borrowed(ASSETS[i].1)))
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

struct Unisic {
    page: Page,
    page_view: AnyView,
    focus: FocusHandle,
    search: Entity<kit::TextInput>,
    // The header search's highlighted result and the words it was picked among: new
    // words start again at the first row.
    pick: (String, usize),
    results: ScrollHandle,
    // The capture history, newest first: Capture's Recent and History show it.
    history: Entity<Vec<unisic_history::Entry>>,
    // Where a press on the bare header landed; a drag past 6 px from it moves the window.
    press: Option<Point<Pixels>>,
    // useSystemDecoration as last asked of the compositor.
    system_decoration: bool,
    // windowGlass as last asked of the platform.
    glass: unisic_kit::chrome::Backdrop,
    // On the whole screen for the first run's tour, until it ends.
    touring: bool,
    // What the last capture had this window do, to be undone as it was done.
    aside: Aside,
    // HeaderSearch's width, measured from the last frame: it gives way to the pills.
    search_width: Rc<Cell<f32>>,
    // Ends with the window: a closed one left waiting would take the next one's wake.
    _pills: gpui::Task<()>,
}

impl Unisic {
    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            // Clips copied into the folders while Unisic was open.
            if matches!(page, Page::Clips | Page::History) {
                page_record::adopt::look(cx);
            }
            self.page_view = page.view(&self.history, cx);
            cx.notify();
        }
    }

    fn rail_item(&self, page: Page, window: &Window, cx: &mut Context<Self>) -> kit::Animated<Stateful<Div>> {
        let icon = match page {
            Page::Capture => "line-camera",
            Page::Record => "line-record",
            Page::Clips => "line-film",
            Page::Edit => "line-pencil",
            Page::History => "line-history",
            Page::Funic => "line-cloud",
            Page::Servers => "line-upload",
            Page::Settings => "line-sliders",
        };
        kit::sidebar_item(window, icon, trc("Main", page.label()), self.page == page)
            .on_click(cx.listener(move |this, _, _, cx| this.go(page, cx)))
    }

    /// A dialog of the page's own is up (Main.qml's activePageItem.modalOpen).
    fn page_modal(&self, cx: &App) -> bool {
        let view = match self.page_view.clone().downcast::<page_history::HistoryPage>() {
            Ok(page) => return page.read(cx).modal_open(),
            Err(view) => view,
        };
        let view = match view.downcast::<page_funic::FunicPage>() {
            Ok(page) => return page.read(cx).modal_open(),
            Err(view) => view,
        };
        let view = match view.downcast::<page_servers::ServersPage>() {
            Ok(page) => return page.read(cx).modal_open(),
            Err(view) => view,
        };
        view.downcast::<page_settings::SettingsPage>().is_ok_and(|page| page.read(cx).modal_open())
    }

    /// The header search's rows for the words in it, and the captures listed under them.
    fn results(&mut self, cx: &App) -> (Vec<search::Row>, Vec<unisic_history::Entry>) {
        let query = self.search.read(cx).text().trim().to_owned();
        let funic = !page_servers::funic::servers(cx).is_empty();
        let rows = search::matches(&query, &page_settings::TABS[..page_settings::tabs()], funic);
        let captures = if query.is_empty() { Vec::new() } else { search::captures(self.history.read(cx), &query) };
        if self.pick.0 != query {
            self.pick = (query, 0);
        }
        (rows, captures)
    }

    /// HeaderSearch's dismiss: the words go and the field lets go of the keyboard.
    fn dismiss_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.clear(window, cx));
        if self.search.read(cx).focus_handle().is_focused(window) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    // The list closing with words still in the field is a cancel, the same as Escape:
    // the field losing the keyboard, to a press elsewhere or another window.
    fn search_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search.read(cx).text().trim().is_empty() {
            self.dismiss_search(window, cx);
        }
    }

    fn run_result(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (rows, captures) = self.results(cx);
        self.dismiss_search(window, cx);
        match rows.get(at) {
            Some(row) => search::run(row.run.clone(), window, cx),
            None => captures.get(at - rows.len()).into_iter().for_each(|e| search::open(e, cx)),
        }
    }

    // Up and Down pick a row, wrapping, and scroll it into view; Return runs it.
    fn search_key(&mut self, e: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (rows, captures) = self.results(cx);
        let total = rows.len() + captures.len();
        if total == 0 {
            return;
        }
        let at = self.pick.1;
        match e.keystroke.key.as_str() {
            "down" => self.pick.1 = (at + 1) % total,
            "up" => self.pick.1 = (at + total - 1) % total,
            "enter" => {
                cx.stop_propagation();
                return self.run_result(at, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        // The Captures heading sits between the two kinds of rows.
        let at = self.pick.1;
        self.results.scroll_to_item(if at < rows.len() { at } else { at + 1 });
        cx.notify();
    }

    // The flyout under the field, while the field has the keyboard and words.
    fn flyout(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (rows, captures) = self.results(cx);
        if rows.is_empty() || !self.search.read(cx).focused(window) {
            return None;
        }
        let pick = self.pick.1;
        let count = rows.len();
        let item = |ix: usize, row: Stateful<Div>, cx: &mut Context<Self>| {
            row.on_hover(cx.listener(move |this, &h: &bool, _, cx| {
                if h {
                    this.pick.1 = ix;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.run_result(ix, window, cx)))
        };
        let mut list = Vec::new();
        for (ix, r) in rows.into_iter().enumerate() {
            list.push(item(ix, search::row(ix, r.title, r.sub, r.icon, None, ix == pick), cx).into_any_element());
        }
        if !captures.is_empty() {
            list.push(kit::section_label(tr("Captures")).flex_none().pl(px(8.)).pt(px(8.)).pb(px(4.)).into_any_element());
        }
        for (i, e) in captures.into_iter().enumerate() {
            let ix = count + i;
            let (title, sub, icon) = search::capture_row(&e);
            let row = search::row(ix, title, sub, icon, e.thumb.clone(), ix == pick);
            let row = if e.file.as_os_str().is_empty() { row } else { kit::drag_out(row, e.file.as_path().into(), e.thumb.as_deref().map(Into::into)) };
            list.push(item(ix, row, cx).into_any_element());
        }
        // UFlyout: 6 px under the field, never closer than 8 px to the window's bottom.
        let top = (CHROME_TOP + 30.) / 2. + 6.;
        let room = f32::from(window.viewport_size().height) - top - 8.;
        let list = div()
                // Not the app-wide asset cache, which would keep every thumbnail ever found.
                .image_cache(kit::drawn_only("results"))
                .id("results")
                .absolute()
                .top(px(36.))
                .left_0()
                .w(px(self.search_width.get().max(360.)))
                .max_h(px(room))
                .occlude()
                .flex()
                .flex_col()
                .p(px(5.))
                .rounded(px(10.))
                .map(|d| if unisic_kit::theme::liquid() { unisic_kit::kit::menu_surface(d, rgb(SURFACE)) } else { d.bg(rgb(SURFACE)).border_1().border_color(alpha(ACCENT, 0.18)) })
                .overflow_y_scroll()
                .track_scroll(&self.results)
                .children(list);
        Some(gpui::deferred(unisic_kit::kit::appear(list, "results", ANIM_FAST, cx)))
    }

    fn rail(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut top = div().flex().flex_col().gap(px(4.));
        let funic = self.page == Page::Funic || !page_servers::funic::servers(cx).is_empty();
        for (i, page) in Page::RAIL.into_iter().filter(|p| funic || *p != Page::Funic).enumerate() {
            // Main.qml splits the make pages from the look-back pages after Edit.
            if i == 4 {
                top = top.child(
                    div()
                        .h(px(13.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().w(px(28.)).h(px(1.)).bg(alpha(ACCENT, 0.14))),
                );
            }
            top = top.child(self.rail_item(page, window, cx));
        }
        div()
            .w(px(RAIL_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .py(px(SPACING_M))
            // Liquid Glass: the rail is the window's glass itself, as a macOS sidebar.
            .when(!unisic_kit::theme::liquid(), |d| d.bg(bar(BACKGROUND)))
            .border_r_1()
            .border_color(rim(alpha(ACCENT, 0.08)))
            .child(top)
            .child(self.rail_item(Page::Settings, window, cx))
    }

    /// `bare`: only the drag strip and the window buttons, laid over an open
    /// dialog, which covers the title bar.
    fn header(&mut self, bare: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let left = div()
            .flex()
            .items_center()
            .gap(px(10.))
            // A Mac app shows its icon in the Dock, never beside the traffic lights.
            .when(!cfg!(target_os = "macos"), |d| d.child(img("unisic.svg").size(px(20.)).grayscale(cfg!(debug_assertions)).flex_none()))
            .child(
                div()
                    .text_size(px(FONT_M))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Unisic"),
            )
            .child(
                div()
                    .id("version")
                    .role(gpui::Role::Button)
                    .aria_label(unisic_i18n::arg(tr("What's new in Unisic %1"), &[&env!("CARGO_PKG_VERSION")]))
                    .occlude()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .bg(alpha(ACCENT, 0.08))
                    .hover_fade(|s| s.bg(alpha(ACCENT, 0.18)))
                    .tab_stop(1., 3.)
                    .cursor_pointer()
                    .font_family(FONT_MONO)
                    .text_size(px(11.))
                    .text_color(TEXT_SECONDARY)
                    .tooltip(unisic_kit::feedback::tip(format!("What's new\n{}", unisic_shell::notes::build())))
                    .on_click(|_, _, cx| unisic_shell::notes::open(cx))
                    .child(env!("CARGO_PKG_VERSION")),
            )
            .when(unisic_shell::notes::unseen(unisic_kit::settings::get(cx)), |d| d.child(patch_hint()));

        let pills = Pills::now(cx);
        // The caret stays in the field while Up and Down pick a result under it.
        let search = div()
            .relative()
            .on_key_down(cx.listener(Self::search_key))
            .child(kit::header_search(&self.search).w(px(self.search_width.get())))
            .children(self.flyout(window, cx));

        let right = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .when(!bare, |d| {
                d.children(pills.recording.map(|(secs, paused, can_pause)| recording_pill(secs, paused, can_pause)))
                    .children(pills.activity.map(|(what, value)| activity_pill(what, value)))
                    .when(pills.replay, |d| d.child(replay_pill()))
                    .children(unisic_shell::update::news(cx).map(update_button))
            })
            .when(unisic_kit::chrome::own_buttons(window), |d| {
                d.child(div().w(px(SPACING_S)))
                    // macOS cannot minimize a window it has over the whole screen.
                    .when(!unisic_kit::chrome::simple_full_screen(window), |d| d.child(window_button("minus", 14., tr("Minimize")).on_click(|_, window, _| window.minimize_window())))
                    .child(window_button("window", 13., trc("EditorWindow", "Maximize")).on_click(|_, window, _| match unisic_kit::chrome::full_screen(window) {
                        true => unisic_kit::chrome::leave_full_screen(window),
                        false => window.zoom_window(),
                    }))
                    .child(window_button("close", 14., tr("Close")).on_click(|_, window, cx| {
                        if may_close(cx) {
                            window.remove_window();
                        }
                    }))
            });

        div()
            .relative()
            .h(px(CHROME_TOP))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(unisic_kit::chrome::title_left(SPACING_L - 4.)))
            .pr(px(6.))
            .when(!bare, |d| d.border_b_1().border_color(alpha(ACCENT, 0.10)))
            .when(!bare && unisic_kit::theme::liquid(), |d| d.bg(rgb(PRIMARY)))
            .when(bare, |d| d.absolute().top_0().left_0().right_0().justify_end().occlude())
            .when(unisic_kit::chrome::own_title(window) && !unisic_kit::chrome::full_screen(window), |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &gpui::MouseDownEvent, window, _| {
                        if e.click_count == 2 {
                            this.press = None;
                            unisic_kit::chrome::title_double_click(window);
                        } else {
                            this.press = Some(e.position);
                        }
                    }),
                )
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.press = None))
                .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, window, _| {
                    if let Some(p) = this.press
                        && ((e.position.x - p.x).abs() > px(6.) || (e.position.y - p.y).abs() > px(6.))
                    {
                        this.press = None;
                        unisic_kit::chrome::start_move(window);
                    }
                }))
            })
            .map(|d| {
                if bare {
                    return d.child(right);
                }
                d.on_children_prepainted({
                    let width = self.search_width.clone();
                    move |b, window, cx| {
                        if let [all, left, right] = b[..] {
                            let side = f32::from(left.right() - all.left()).max(f32::from(all.right() - right.left())) + 12.;
                            let w = search_width(f32::from(all.size.width), side);
                            if width.replace(w) != w {
                                // A refresh while drawing is ignored.
                                window.defer(cx, |window, _| window.refresh());
                            }
                        }
                    }
                })
                // First, so the pills draw over it where a narrow window makes them meet.
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(search),
                )
                .child(left)
                .child(right)
            })
    }
}

/// Main.qml's HeaderSearch width: centred, clear of the wider side by 12 px, 160 to 440 px.
fn search_width(header: f32, side: f32) -> f32 {
    (header - 2. * side).clamp(160., 440.)
}

/// The 38x30 minimize, maximize and close buttons of the frameless window.
// The one-time nudge after an update: until the notes are opened it points at the chip,
// a few pulses each time the window is made, then full opacity.
fn patch_hint() -> impl IntoElement {
    let arrow = kit::icon("chevron-down", 14.)
        .text_color(rgb(ACCENT))
        .with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2)));
    div()
        .id("patch-hint")
        .role(gpui::Role::Button)
        .aria_label(tr("See patch notes"))
        .flex()
        .items_center()
        .gap(px(2.))
        .cursor_pointer()
        .text_size(px(FONT_S))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(ACCENT))
        .on_click(|_, _, cx| unisic_shell::notes::open(cx))
        .child(arrow)
        .child(tr("See patch notes"))
        .with_animation("patch-hint", gpui::Animation::new(Duration::from_millis(3 * 1300)), |d, t| d.opacity(pulse(t)))
}

// Three times 1 to 0.4 and back, each half eased in and out (Easing.InOutQuad).
fn pulse(t: f32) -> f32 {
    let half = (t * 6.).min(5.999);
    let x = half.fract();
    let eased = if x < 0.5 { 2. * x * x } else { 1. - (-2. * x + 2.).powi(2) / 2. };
    let fall = if (half as u32) % 2 == 0 { eased } else { 1. - eased };
    if t >= 1. { 1. } else { 1. - 0.6 * fall }
}

fn window_button(icon: &'static str, icon_size: f32, name: &'static str) -> kit::Animated<Stateful<Div>> {
    kit::icon_button(icon, icon, icon_size, false).aria_label(name).occlude().h(px(30.))
}

/// The green arrow of an update, there while the tray's entry is, and the same click.
fn update_button(label: String) -> kit::Animated<Stateful<Div>> {
    kit::icon_button_ink("update", "line-save", 18., false, SUCCESS, label, (38., 30.))
        .occlude()
        .on_click(|_, _, cx| unisic_shell::update::clicked(cx))
}

/// What the header's pills show (Main.qml's headerRight).
#[derive(Clone, PartialEq)]
struct Pills {
    /// Seconds, paused, can pause; None while no recording runs or while it is written out.
    recording: Option<(u64, bool, bool)>,
    /// "Saving…" or "Uploading…" and how far, when known.
    activity: Option<(&'static str, Option<f32>)>,
    replay: bool,
}

impl Pills {
    fn now(cx: &mut App) -> Self {
        use page_record::RecordPhase::*;
        let recording = page_record::session::status(cx).and_then(|s| match s.phase {
            Encoding | Done => None,
            phase => Some((s.elapsed.as_secs(), phase == Paused, matches!(phase, Recording | Paused))),
        });
        Pills {
            recording,
            activity: activity(page_record::saving(), unisic_upload::in_flight()),
            replay: page_record::replay::replay(cx).read(cx).active(),
        }
    }

    /// Whether what they show moves by itself. The replay ring only starts and stops.
    fn running(&self) -> bool {
        self.recording.is_some() || self.activity.is_some()
    }
}

/// The activity pill: a save before an upload, as `saving ? saveProgress : uploads.progress`.
fn activity(saving: Option<Option<f32>>, uploading: Option<Option<f32>>) -> Option<(&'static str, Option<f32>)> {
    saving.map(|v| (tr("Saving…"), v)).or(uploading.map(|v| (trc("Main", "Uploading…"), v)))
}

fn activity_text(what: &str, value: Option<f32>) -> String {
    value.map_or(what.to_string(), |v| format!("{what} {}%", (v * 100.).round()))
}

fn pill(tint: u32) -> Div {
    div()
        .h(px(30.))
        .flex()
        .items_center()
        .rounded(px(RADIUS_S))
        .bg(alpha(tint, 0.12))
        .border_1()
        .border_color(alpha(tint, 0.28))
}

/// A 26x24 button of a pill; the pill is label enough, so it names itself to a reader only.
fn pill_button(id: &'static str, icon: &'static str, label: &'static str) -> kit::Animated<Stateful<Div>> {
    kit::icon_button(id, icon, 13., false).occlude().w(px(26.)).h(px(24.)).aria_label(label)
}

/// The recording pill: a blinking dot (steady while paused), the time, pause and stop.
fn recording_pill(secs: u64, paused: bool, can_pause: bool) -> Div {
    let dot = div().size(px(8.)).rounded_full().bg(rgb(DANGER));
    let dot = if paused {
        dot.into_any_element()
    } else {
        // To 0.2 and back in 600 ms each, linear.
        gpui::AnimationExt::with_animation(dot, "rec-pill-dot", unisic_kit::anim::pulse(1200), |d, t| {
            d.opacity(if t < 0.5 { 1. - 1.6 * t } else { 0.2 + 1.6 * (t - 0.5) })
        })
        .into_any_element()
    };
    let time = page_record::clock(secs) + if paused { " (paused)" } else { "" };
    pill(DANGER)
        .gap(px(SPACING_S))
        .pl(px(SPACING_S + 2.))
        .pr(px(2.))
        .child(dot)
        .child(div().font_family(FONT_MONO).text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).child(time))
        .child(
            div()
                .flex()
                .when(can_pause, |d| {
                    let (icon, label) = if paused { ("play", tr("Resume recording")) } else { ("pause", tr("Pause recording")) };
                    d.child(pill_button("pill-pause", icon, label).on_click(|_, _, cx| page_record::session::toggle_pause(cx)))
                })
                .child(pill_button("pill-stop", "stop", trc("AppContext", "Stop recording")).on_click(|_, _, cx| page_record::session::stop(cx))),
        )
}

/// A save or an upload under way, its progress as a bar along the bottom.
fn activity_pill(what: &'static str, value: Option<f32>) -> Stateful<Div> {
    let text = |t: String| div().text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).child(t);
    let label = activity_text(what, value);
    pill(ACCENT)
        .id("activity")
        .relative()
        .overflow_hidden()
        .px(px(SPACING_S + 2.))
        .role(gpui::Role::ProgressIndicator)
        .aria_label(SharedString::from(label.clone()))
        // Sized for "100%" so the pill does not twitch as the digits change.
        .child(text(format!("{what} 100%")).invisible())
        .child(div().absolute().inset_0().flex().items_center().justify_center().child(text(label)))
        .children(value.map(|v| div().absolute().left_0().bottom_0().h(px(3.)).w(relative(v.max(0.))).bg(rgb(ACCENT))))
}

/// The instant replay pill: a steady dot, Clips, and stop. The last pill, so none moves it.
fn replay_pill() -> Div {
    pill(DANGER)
        .gap(px(SPACING_S))
        .pl(px(SPACING_S + 2.))
        .pr(px(2.))
        .child(div().size(px(8.)).rounded_full().bg(rgb(DANGER)))
        .child(div().text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).child(trc("Main", "Clips")))
        .child(pill_button("pill-replay-stop", "stop", tr("Stop replay")).on_click(|_, _, cx| page_record::replay::stop(cx)))
}

/// UWindowResizer: 7 px edges and 14 px corners over the frameless window.
fn resize_zone(edge: ResizeEdge) -> Div {
    const B: f32 = 7.;
    const C: f32 = 14.;
    let d = div()
        .absolute()
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, window, _| window.start_window_resize(edge));
    match edge {
        ResizeEdge::Left => d.left_0().top(px(C)).bottom(px(C)).w(px(B)),
        ResizeEdge::Right => d.right_0().top(px(C)).bottom(px(C)).w(px(B)),
        ResizeEdge::Top => d.top_0().left(px(C)).right(px(C)).h(px(B)),
        ResizeEdge::Bottom => d.bottom_0().left(px(C)).right(px(C)).h(px(B)),
        ResizeEdge::TopLeft => d.top_0().left_0().size(px(C)),
        ResizeEdge::TopRight => d.top_0().right_0().size(px(C)),
        ResizeEdge::BottomLeft => d.bottom_0().left_0().size(px(C)),
        ResizeEdge::BottomRight => d.bottom_0().right_0().size(px(C)),
    }
    .cursor(match edge {
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    })
}

impl Render for Unisic {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The compositor may refuse client decorations; then it draws the title bar
        // and the buttons, like Main.qml with useSystemDecoration on.
        if self.aside == Aside::Down {
            return div().id("unisic").track_focus(&self.focus);
        }
        let system = unisic_kit::settings::get(cx).use_system_decoration();
        if system != self.system_decoration {
            self.system_decoration = system;
            window.request_decorations(unisic_kit::chrome::decorations(system));
        }
        unisic_kit::chrome::follow_glass(window, &mut self.glass);
        let frameless = unisic_kit::chrome::frameless(window);
        if self.touring && !unisic_shell::dialogs::first_tour(cx) {
            self.touring = false;
            unisic_kit::chrome::leave_full_screen(window);
        }
        let full = unisic_kit::chrome::full_screen(window);
        let resizable = frameless && !window.is_maximized() && !full;
        let shutter = unisic_shell::dialogs::shutter(window, cx);
        let dialog = unisic_shell::dialogs::overlay(window, cx);
        let strip = (dialog.is_some() && (unisic_kit::chrome::own_title(window) || full)).then(|| {
            // An id of its own: the header under the dialog has the same buttons, and with
            // one id they share the click state and the covered one takes the click.
            let strip = div().id("window-strip").absolute();
            let strip = match unisic_shell::dialogs::card(window, cx) {
                Some(card) => strip.top(card.top()).left(card.left()).w(card.size.width),
                None => strip.top_0().left_0().right_0(),
            };
            strip.child(self.header(true, window, cx))
        });
        let modal = dialog.is_some() || shutter.is_some() || self.page_modal(cx);
        let link = if modal { None } else { link::question(window, cx) };
        let modal = modal || link.is_some();
        div()
            .id("unisic")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ShowCapture, _, cx| this.go(Page::Capture, cx)))
            .on_action(cx.listener(|this, _: &ShowRecord, _, cx| this.go(Page::Record, cx)))
            .on_action(cx.listener(|this, _: &ShowClips, _, cx| this.go(Page::Clips, cx)))
            .on_action(cx.listener(|this, _: &ShowEdit, _, cx| this.go(Page::Edit, cx)))
            .on_action(cx.listener(|this, _: &ShowHistory, _, cx| this.go(Page::History, cx)))
            .on_action(cx.listener(|this, _: &ShowFunic, _, cx| this.go(Page::Funic, cx)))
            .on_action(cx.listener(|this, _: &ShowServers, _, cx| this.go(Page::Servers, cx)))
            .on_action(cx.listener(|this, _: &ShowSettings, _, cx| this.go(Page::Settings, cx)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.search.update(cx, |s, cx| s.focus_all(window, cx))
            }))
            // Main.qml hideToTray: with no tray icon to come back from, minimise instead.
            .on_action(|_: &HideWindow, window, cx| match cx.global::<unisic_shell::Shell>().tray_shown {
                true => {
                    cx.global_mut::<Main>().parked = true;
                    window.remove_window();
                }
                false => window.minimize_window(),
            })
            .on_action(|_: &QuitApp, _, cx| {
                let verdict = leave(false, false, busy(cx), editors(cx));
                act(verdict, "Ctrl+Q / quit action", cx);
            })
            .on_action(|_: &ToggleShortcuts, _, cx| unisic_shell::dialogs::toggle_shortcuts(cx))
            // F11 (#154). Leaving full screen restores the state before it: the compositor
            // keeps that, where Qt's showNormal had to be told about a maximized window.
            .on_action(|_: &ToggleFullScreen, window, _| match unisic_kit::chrome::simple_full_screen(window) {
                true => unisic_kit::chrome::leave_full_screen(window),
                false => window.toggle_fullscreen(),
            })
            // The open router: files dragged over and dropped, or Ctrl+V that no text field
            // took. Off while a dialog owns the window: the editor would open behind it.
            .when(!modal, |d| {
                d.on_drag_move(|e: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                    let verdict = page_edit::open::verdict(e.drag(cx).paths());
                    page_edit::open::drag_over(verdict, cx)
                })
                .on_drop(|paths: &gpui::ExternalPaths, _, cx| page_edit::open::open_dropped(paths.paths(), false, cx))
                // A drag with no local file: links from a browser, or bare image bytes.
                .on_drag_move(|e: &gpui::DragMoveEvent<gpui::ExternalData>, _, cx| {
                    let verdict = page_edit::open::data_verdict(e.drag(cx));
                    page_edit::open::drag_over(verdict, cx)
                })
                .on_drop(|data: &gpui::ExternalData, _, cx| page_edit::open::open_dropped_data(data, cx))
                .on_key_down(|e: &gpui::KeyDownEvent, window, cx| {
                    // Tab walks the window's stops (QML's activeFocusOnTab chain).
                    let m = e.keystroke.modifiers;
                    if e.keystroke.key == "tab" && !m.control && !m.alt && !m.platform {
                        if m.shift { window.focus_prev(cx) } else { window.focus_next(cx) }
                        cx.stop_propagation();
                    }
                    if e.keystroke.key == "v" && unisic_kit::kit::cmd(&e.keystroke.modifiers) && !e.keystroke.modifiers.shift {
                        page_edit::open::paste(cx);
                    }
                    // A dev build's smoke test, from any page.
                    if e.keystroke.key == "f8" && page_settings::dev::BUILD {
                        page_settings::dev::run_smoke_test(cx);
                    }
                })
            })
            .relative()
            .size_full()
            .flex()
            .flex_col()
            // Liquid Glass: the window's glass shows only where the rail is; the header
            // and the page paint over it.
            .bg(unisic_kit::theme::root(PRIMARY))
            .font_family(FONT_FAMILY)
            .text_size(px(FONT_M))
            .line_height(relative(LINE_HEIGHT))
            .text_color(rgb(TEXT_PRIMARY))
            .child(self.header(false, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.rail(window, cx))
                    // The page slot is bounded both ways, so a page root can be size_full
                    // and scroll inside; kit::page_size gives the same size as a number.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .when(unisic_kit::theme::liquid(), |d| d.bg(rgb(PRIMARY)))
                            // A fresh id per page fades each page in as it is opened.
                            .child(unisic_kit::kit::appear(div().size_full().child(self.page_view.clone()), ("page", self.page as usize), ANIM_FAST, cx)),
                    ),
            )
            .children(page_edit::open::drop_overlay(cx).filter(|_| !modal))
            .children(unisic_kit::feedback::toast_layer(window, cx))
            .children(link)
            .children(dialog)
            .children(strip)
            .children(shutter)
            // Over the dialogs too, which take every press under them.
            .when(resizable, |d| {
                d.children(
                    [
                        ResizeEdge::Left,
                        ResizeEdge::Right,
                        ResizeEdge::Top,
                        ResizeEdge::Bottom,
                        ResizeEdge::TopLeft,
                        ResizeEdge::TopRight,
                        ResizeEdge::BottomLeft,
                        ResizeEdge::BottomRight,
                    ]
                    .map(resize_zone),
                )
            })
    }
}

/// `--upload <file>`: to the active server, the link on stdout. No clipboard: there is
/// no window to own it once this process exits.
fn cli_upload(file: &Path) -> i32 {
    match unisic_upload::upload_file(file, &unisic_upload::Job::default()) {
        Ok(links) => {
            if !links.note.is_empty() {
                eprintln!("unisic: {}", links.note);
            }
            if links.url.is_empty() {
                eprintln!("unisic: uploaded to {}, which gives no link", links.server);
            } else {
                println!("{}", links.link());
                // A file that is in the history gets its link there: the server's own,
                // as the original keeps it, not the short one.
                let stored = unisic_history::Store::default_location()
                    .and_then(|store| store.set_links(file, &links.url, &links.delete_url));
                if let Err(e) = stored {
                    eprintln!("unisic: capture history: {e}");
                }
            }
            0
        }
        Err(e) => {
            eprintln!("unisic: upload failed: {e}");
            1
        }
    }
}

/// `--output`: one shot, written to the path or stdout, no window. 0 written, 1 failed
/// or cancelled, with the reason on stderr (cliCaptureFinished).
fn cli_output(run: unisic_shell::instance::Run, output: PathBuf, format: String) -> i32 {
    let code = Rc::new(Cell::new(1));
    let result = code.clone();
    application().with_assets(Assets).with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
        unisic_kit::settings::init(cx);
        unisic_kit::chrome::exit_on_quit(code.clone(), cx);
        page_capture::cli_shot(run, cx, move |picked, cx| {
            let saved = match picked {
                Ok(Some(image)) => page_capture::after::save_cli(image, &output, &format, cx),
                Ok(None) => Err(tr("Capture canceled").into()),
                Err(e) => Err(e),
            };
            if let Err(e) = &saved {
                eprintln!("{e}");
            }
            code.set(if saved.is_ok() { 0 } else { 1 });
            cx.quit();
        });
    });
    result.get()
}

fn install_desktop_file() {
    // Flatpak exports its own, and the desktop sees no file of the sandbox.
    if std::env::var_os("FLATPAK_ID").is_some() {
        return;
    }
    match unisic_capture::ensure_desktop_file(&unisic_update::stage::launcher(), unisic_shell::replace::wanted()) {
        Ok(Some(path)) => eprintln!("installed {}", path.display()),
        Ok(None) => {}
        Err(e) => eprintln!("unisic: desktop file: {e}"),
    }
}

/// What the shell's actions work on: the history, and the main window while it is open.
struct Main {
    history: Entity<Vec<unisic_history::Entry>>,
    window: Option<WindowHandle<Unisic>>,
    // Asked for and not up yet: a second Show must not open a second window.
    opening: bool,
    /// The window went to the tray (Ctrl+W, or close to tray): closing the last other
    /// window then leaves the app there. A `--tray-only` start is parked too.
    parked: bool,
    /// Where the window was last, for the next one: closing to the tray ends it.
    place: Option<WindowBounds>,
    /// The editor windows open: a closed one can no longer be asked what it was.
    editors: Vec<gpui::WindowId>,
    /// The heap handed back a moment after a window closes; a newer close replaces it.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    trim: Option<gpui::Task<()>>,
}

impl Global for Main {}

/// What closing the main window (`close`) or Ctrl+Q does, after Main.qml's onClosing and
/// quitApp. `to_tray`: close to tray is on and a tray shows our icon.
#[derive(Debug, PartialEq)]
enum Leave {
    Hide,
    Refuse(&'static str),
    Quit,
}

fn leave(close: bool, to_tray: bool, busy: bool, editors: usize) -> Leave {
    if close && to_tray {
        Leave::Hide
    } else if busy {
        Leave::Refuse(tr("Recording in progress. Stop it before closing"))
    } else if editors == 0 {
        Leave::Quit
    } else if close {
        Leave::Hide
    } else {
        Leave::Refuse(tr("Close the editor first (unsaved annotations)"))
    }
}

/// A recording or its encode, or a replay ring the user started (an automatic one may go).
fn busy(cx: &mut App) -> bool {
    let ring = page_record::replay::replay(cx).read(cx);
    let replay = ring.active() && !ring.auto();
    replay || page_record::session::status(cx).is_some()
}

/// What follows once the last editor has closed, after Main.qml's onEditorWindowsOpenChanged.
#[derive(Debug, PartialEq)]
enum Stranded {
    /// There is a way back, a window or the tray, or a capture is being taken. Its save (a
    /// file dialog too) counts nowhere, so once one began the app stays, as Main.qml's does.
    No,
    /// None, but work or another window is still up.
    Later,
    Quit,
}

/// The one rule for ending by itself: only an editor held the app open (the main window was
/// closed over it), and no tray shows. An overlay, a card, a preview or the trim window
/// closing never asks. `up`: work under way or a window left.
fn stranded(main: bool, to_tray: bool, editors: usize, capturing: bool, up: bool) -> Stranded {
    if capturing || main || to_tray || editors > 0 {
        Stranded::No
    } else if up {
        Stranded::Later
    } else {
        Stranded::Quit
    }
}

fn stranded_now(cx: &mut App) -> Stranded {
    let up = !cx.windows().is_empty() || busy(cx) || page_record::saving().is_some() || unisic_upload::in_flight().is_some();
    let capturing = page_capture::in_flight(cx);
    let (shell, main) = (cx.global::<unisic_shell::Shell>(), cx.global::<Main>());
    // Unlike Main.qml, a window parked with Ctrl+W stays parked.
    let to_tray = shell.tray_shown && (shell.options.close_to_tray || main.parked);
    stranded(main.opening || main.window.is_some(), to_tray, main.editors.len(), capturing, up)
}

/// Quits once nothing has been up for 2 s: a shot taken just before is still on its way to
/// its file and card. Looks twice a second and only until there is a way back.
fn last_editor_closed(cx: &mut App) {
    cx.spawn(async |cx| {
        let mut quiet = 0;
        loop {
            match cx.update(stranded_now) {
                Stranded::No => return,
                Stranded::Later => quiet = 0,
                Stranded::Quit if quiet < 4 => quiet += 1,
                Stranded::Quit => {
                    unisic_log::set_quit_reason("last editor closed with no window and no tray");
                    return cx.update(|cx| cx.quit());
                }
            }
            cx.background_executor().timer(Duration::from_millis(500)).await;
        }
    })
    .detach();
}

/// autoRestartBlockers, in its order. A capture and its selection overlay are one flag
/// here, so "selection overlay open" has no line of its own.
fn blockers(recording: bool, capturing: bool, editors: usize, window: bool) -> Vec<&'static str> {
    [(recording, tr("recording")), (capturing, tr("capture in progress")), (editors > 0, tr("editor windows open")), (window, tr("main window visible"))]
        .into_iter()
        .filter_map(|(on, what)| on.then_some(what))
        .collect()
}

fn restart_blockers(cx: &mut App) -> Vec<&'static str> {
    let capturing = unisic_shell::instance::CAPTURING.load(std::sync::atomic::Ordering::Relaxed);
    let main = cx.global::<Main>();
    let window = main.opening || main.window.is_some();
    // Unlike closing the app: an automatic replay ring counts too, its clip would be lost.
    let recording = page_record::replay::replay(cx).read(cx).active() || page_record::session::status(cx).is_some();
    blockers(recording, capturing, editors(cx), window)
}

/// A restart the user asked for may end the replay ring, but no recording and no open editor.
fn may_restart(cx: &mut App) -> bool {
    let verdict = leave(false, false, page_record::session::status(cx).is_some(), editors(cx));
    verdict == Leave::Quit || act(verdict, "", cx)
}

fn editors(cx: &App) -> usize {
    cx.global::<Main>().editors.len()
}

/// Carries out `verdict`; true when the window may go.
fn act(verdict: Leave, reason: &str, cx: &mut App) -> bool {
    match verdict {
        Leave::Hide => true,
        Leave::Refuse(text) => {
            unisic_kit::feedback::show_toast(cx, text, true);
            false
        }
        Leave::Quit => {
            unisic_log::set_quit_reason(reason);
            cx.quit();
            false
        }
    }
}

/// The main window's close button, or the compositor's.
fn may_close(cx: &mut App) -> bool {
    let shell = cx.global::<unisic_shell::Shell>();
    let to_tray = shell.options.close_to_tray && shell.tray_shown;
    let verdict = leave(true, to_tray, busy(cx), editors(cx));
    cx.global_mut::<Main>().parked = to_tray;
    act(verdict, "main window closed, hide-to-tray off or no tray", cx)
}

/// The main window on Settings, opened when there is none.
fn show_settings(cx: &mut App) {
    match cx.global::<Main>().window {
        Some(window) => {
            let _ = window.update(cx, |this, window, cx| {
                this.go(Page::Settings, cx);
                window.activate_window();
            });
        }
        None => open_window(Page::Settings, cx),
    }
}

fn open_window(start: Page, cx: &mut App) {
    if cx.global::<Main>().opening {
        return;
    }
    let history = cx.global::<Main>().history.clone();
    let centered = Bounds::centered(None, unisic_kit::chrome::WINDOW, cx);
    // On a screen that is still there. A Wayland compositor takes only the size; the place
    // comes from `keep_window_place` where it runs.
    let place = cx.global::<Main>().place;
    let place = place.filter(|p| cx.displays().iter().any(|d| d.bounds().contains(&p.get_bounds().center())));
    let system_decoration = unisic_kit::settings::get(cx).use_system_decoration();
    let touring = unisic_shell::dialogs::welcome(cx);
    let bounds = match touring {
        // Windows opens it so at once; elsewhere it is asked for below.
        true if cfg!(windows) => WindowBounds::Fullscreen(centered),
        true => WindowBounds::Windowed(centered),
        false => place.unwrap_or(WindowBounds::Windowed(centered)),
    };
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(bounds),
            window_min_size: Some(size(px(880.), px(560.))),
            window_decorations: Some(unisic_kit::chrome::decorations(system_decoration)),
            window_background: unisic_kit::chrome::background(),
            titlebar: Some(TitlebarOptions {
                title: Some("Unisic".into()),
                // macOS: the header is the title bar, under the system's window buttons.
                appears_transparent: unisic_kit::chrome::hide_system_title(),
                traffic_light_position: Some(unisic_kit::chrome::TRAFFIC_LIGHTS),
            }),
            app_owns_titlebar_drag: true,
            app_id: Some(unisic_shell::DESKTOP_ID.into()),
            ..Default::default()
        },
        move |window, cx| {
            unisic_kit::settings::follow_system(window);
            window.on_window_should_close(cx, |_, cx| may_close(cx));
            if touring && !cfg!(windows) {
                // Its second frame, so it is on the screen by then: a Linux desktop takes it back
                // to the place and the size it had there, and to a corner if it had none.
                window.on_next_frame(|window, _| window.on_next_frame(|window, _| unisic_kit::chrome::enter_full_screen(window)));
            }
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                cx.observe_window_bounds(window, |_, window, cx| cx.global_mut::<Main>().place = Some(window.window_bounds())).detach();
                let search = cx.new(|cx| kit::TextInput::new(&"search".into(), "", cx));
                let field = search.read(cx).focus_handle().clone();
                cx.on_blur(&field, window, Unisic::search_left).detach();
                cx.observe_window_activation(window, |this, window, cx| {
                    if !window.is_window_active() {
                        this.search_left(window, cx)
                    }
                })
                .detach();
                // hideWindowOnCapture takes the window off the screen, not only what it
                // draws: a recording has it down for minutes, and a window that draws
                // nothing is still in the task bar and takes the clicks.
                cx.observe_global_in::<page_capture::HiddenForCapture>(window, |this: &mut Unisic, window, cx| {
                    let now = page_capture::asked_aside(cx);
                    match (this.aside, now) {
                        (Aside::Stays, Aside::LeftOut) => unisic_kit::chrome::set_left_out(window, true),
                        (Aside::Stays, Aside::Down) => unisic_kit::chrome::set_shown_for_capture(window, false),
                        (Aside::LeftOut, Aside::Stays) => unisic_kit::chrome::set_left_out(window, false),
                        // In front by the time of a shot during a recording.
                        (Aside::LeftOut, Aside::Down) => {
                            unisic_kit::chrome::set_left_out(window, false);
                            unisic_kit::chrome::set_shown_for_capture(window, false);
                        }
                        (Aside::Down, Aside::Stays) => unisic_kit::chrome::set_shown_for_capture(window, true),
                        // That shot is over, the recording goes on.
                        (Aside::Down, Aside::LeftOut) => {
                            unisic_kit::chrome::set_left_out(window, true);
                            unisic_kit::chrome::set_shown_for_capture(window, true);
                        }
                        _ => return,
                    }
                    this.aside = now;
                    cx.notify();
                })
                .detach();
                // The pills read a recorder, the saves and the uploads, which say nothing while
                // they run: looked at four times a second then, redrawn only on a change, and
                // not at all until one begins.
                let pills = cx.spawn(async move |this, cx| {
                    let mut shown = None;
                    while let Ok(now) = this.update(cx, |_, cx| Pills::now(cx)) {
                        let running = now.running();
                        if shown.as_ref() != Some(&now) {
                            shown = Some(now);
                            let _ = this.update(cx, |_, cx| cx.notify());
                        }
                        match running {
                            true => cx.background_executor().timer(Duration::from_millis(250)).await,
                            false => unisic_upload::activity::began().await,
                        }
                    }
                });
                Unisic {
                    page: start,
                    page_view: start.view(&history, cx),
                    history,
                    focus,
                    search,
                    pick: (String::new(), 0),
                    results: ScrollHandle::new(),
                    press: None,
                    system_decoration,
                    glass: Default::default(),
                    touring,
                    aside: Aside::Stays,
                    search_width: Rc::new(Cell::new(440.)),
                    _pills: pills,
                }
            })
        },
    );
    cx.global_mut::<Main>().opening = true;
    cx.spawn(async move |cx| {
        let window = window.await;
        cx.update(|cx| {
            let main = cx.global_mut::<Main>();
            main.opening = false;
            match window {
                Ok(window) => (main.window, main.parked) = (Some(window), false),
                Err(e) => unisic_log::error(format_args!("main window: {e}")),
            }
            cx.activate(true);
        });
    })
    .detach();
}

/// Where `unisic_shell::dispatch` ends: tiles, tray, hotkeys and second launches.
fn run_action(action: Action, cx: &mut App) {
    let main = cx.global::<Main>();
    let (history, window) = (main.history.clone(), main.window);
    match action {
        Action::Quit => cx.quit(),
        Action::Show => match window {
            Some(window) => {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
            None => open_window(Page::Capture, cx),
        },
        Action::CopyLast => page_capture::after::copy_last(cx),
        // A release build ignores it, as the original's runHotkeyAction does.
        Action::SmokeTest => page_settings::dev::run_smoke_test(cx),
        action if page_capture::ACTIONS.contains(&action) => {
            // The Capture page, when it is up, gets the window out of the shot and shows
            // a failure; closed to the tray or on another page the capture runs alone.
            let on_page = window.and_then(|window| {
                let run = window.update(cx, |this, window, cx| {
                    let Ok(page) = this.page_view.clone().downcast::<page_capture::CapturePage>() else { return false };
                    page.update(cx, |page, cx| page.run(action, window, cx));
                    true
                });
                run.ok()
            });
            if on_page != Some(true) {
                page_capture::headless(action, history, window.map(Into::into), cx);
            }
        }
        // What the file is decides where it opens; the action only names and orders the dialog.
        Action::EditImage => page_edit::open::open_dialog(page_edit::open::OpenKind::Image, cx),
        Action::TrimVideo => page_edit::open::open_dialog(page_edit::open::OpenKind::Video, cx),
        Action::UploadFile => page_servers::sources::upload_any_file(cx),
        Action::UploadClipboard => page_servers::sources::upload_clipboard(cx),
        Action::QrClipboard => page_servers::sources::qr_clipboard(page_capture::preview::show_qr, cx),
        action if page_record::ACTIONS.contains(&action) => {
            // The window steps aside only when hideWindowOnCapture is on: hideOwnWindowForCapture.
            let tray = unisic_shell::from_tray(cx);
            let hide = unisic_kit::settings::flag(cx, "hideWindowOnCapture");
            let owner = window
                .map(AnyWindowHandle::from)
                .filter(|w| w.update(cx, |_, window, cx| page_capture::step_aside(window, hide, false, tray, cx)).unwrap_or(false));
            page_record::run(action, owner, cx)
        }
        other => eprintln!("unisic: {} is not ported yet", other.id()),
    }
}

fn main() {
    // Two malloc arenas, set before any thread starts. glibc gives each thread its own,
    // 64 MB reserved apiece, and freed thumbnails and capture buffers left them half used:
    // 150 captures in a row left 212 MB of them; with two, the whole app stayed near 200 MB.
    // And a fixed 1 MB mmap threshold, as in the Qt app: glibc raises its own past the first
    // big block freed, and every picture after that leaves its pages in the arena. Setting
    // one stops glibc tuning the other, so smaller blocks would go back to the kernel each time.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: mallopt only sets a malloc parameter; no allocation is in flight on another thread yet.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 8 << 20);
    }
    // The folder of the packed ffmpeg goes first: Contents/Helpers of the macOS bundle, the
    // exe's own on Windows. An app opened from Finder gets PATH=/usr/bin:/bin:/usr/sbin:/sbin,
    // so Homebrew's folders go last. Set before any thread starts.
    #[cfg(any(windows, target_os = "macos"))]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let packed = std::env::current_exe().ok().and_then(|exe| {
            let dir = exe.parent()?;
            if cfg!(windows) { Some(dir.to_owned()) } else { Some(dir.parent()?.join("Helpers")) }
        });
        let brew: &[&str] = if cfg!(windows) { &[] } else { &["/opt/homebrew/bin", "/usr/local/bin"] };
        let dirs = packed.into_iter().chain(std::env::split_paths(&path)).chain(brew.iter().map(Into::into));
        if let Ok(path) = std::env::join_paths(dirs) {
            // SAFETY: no other thread exists yet to read the environment.
            unsafe { std::env::set_var("PATH", path) };
        }
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Answered before anything else starts, as the original's are.
    match args.iter().find(|a| *a == "--help" || *a == "--version").map(String::as_str) {
        Some("--help") => return print!("{}", cli::HELP),
        Some(_) => return println!("{}", unisic_log::VERSION),
        None => {}
    }
    // A helper process of this app (page_capture::helper): it draws on the X server what
    // its parent asks for and is no instance of its own.
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|flag| page_record::HELPERS.contains(&flag.as_str())) {
        return application().with_assets(Assets).with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
            unisic_kit::settings::init(cx);
            page_record::run_helper(&args[0], &args[1..], cx);
        });
    }
    let bad = |e: String| -> ! {
        eprintln!("{e}\n\n{}", cli::HELP);
        std::process::exit(2)
    };
    // The whole command line is checked before the first side effect: a bad one leaves no trace.
    let recording = cli::records(&args).then(|| page_record::cli::parse(&args)).flatten().map(|request| request.unwrap_or_else(|e| bad(e)));
    let cli = recording.is_none().then(|| cli::parse(&args).unwrap_or_else(|e| bad(e)));
    #[cfg(target_os = "linux")]
    if matches!(cli, Some(cli::Cli::Launch(_))) {
        unisic_shell::replace::run();
    }
    // Before anything reads or writes this app's settings or history.
    migrate::from_original();
    if let Some(request) = recording {
        install_desktop_file();
        unisic_update::stage::exec_staged();
        std::process::exit(page_record::cli::run(request, application().with_assets(Assets)));
    }
    let Some(cli) = cli else { return };
    // After the flags are known good: a staged newer build gets them as they are.
    unisic_update::stage::exec_staged();
    // --export-settings and --import-settings: batch modes, no window.
    if let Some(code) = unisic_upload::settings_cli(&args) {
        std::process::exit(code);
    }
    if let Some(file) = cli::value(&args, "--upload") {
        std::process::exit(cli_upload(Path::new(file)));
    }
    let command = match cli {
        cli::Cli::Output { run, path, format } => {
            if unisic_shell::instance::busy() {
                eprintln!("Another capture is already active");
                std::process::exit(1);
            }
            install_desktop_file();
            std::process::exit(cli_output(run, path, format));
        }
        // The window, --tray-only, a capture flag, --gif, --hotkey <id>. A running
        // instance takes those over, see below.
        cli::Cli::Launch(command) => command,
    };
    // UNISIC_SCROLL_PAGE: only the self-scrolling test page, see page_capture::scroll::page.
    if let Ok(spec) = std::env::var("UNISIC_SCROLL_PAGE") {
        application().with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
            if let Err(e) = page_capture::scroll::page::open(&spec, cx) {
                eprintln!("UNISIC_SCROLL_PAGE: {e}");
                cx.quit();
            }
        });
        return;
    }
    if let Ok(state) = std::env::var(page_capture::scroll::DEV_LOOK) {
        application().with_assets(Assets).run(move |cx: &mut App| {
            unisic_kit::settings::init(cx);
            if let Err(e) = page_capture::scroll::look(&state, cx) {
                eprintln!("{}: {e}", page_capture::scroll::DEV_LOOK);
                cx.quit();
            }
        });
        return;
    }
    // UNISIC_EDITOR: only an editor window, see page_edit::editor::dev.
    if let Ok(spec) = std::env::var(page_edit::editor::dev::DEV_EDITOR) {
        application().with_assets(Assets).with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
            unisic_kit::settings::init(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            if let Err(e) = page_edit::editor::dev::run(&spec, cx) {
                eprintln!("{}: {e}", page_edit::editor::dev::DEV_EDITOR);
                cx.quit();
            }
        });
        return;
    }
    // Before any thread starts: they inherit the signal mask this sets. Only here: the
    // shell reads the quit, so in the modes above, which have none, a signal just ends them.
    unisic_shell::instance::quit_on_signals();
    // Held until exit: dropping it removes the instance socket.
    let _instance = match unisic_shell::instance::start(&command) {
        Start::Forwarded(code) => {
            unisic_update::stage::came_up();
            std::process::exit(code)
        }
        Start::Primary(guard) => guard,
    };
    // Only here, in the window process: a batch mode's stderr is its output. Before the
    // settings and the history are read, so that what is wrong with them is in the log.
    unisic_log::install();
    let _panic = unisic_log::PanicGuard;
    // A first run waits on kbuildsycoca6 for a second or two; the window need not.
    std::thread::spawn(|| {
        install_desktop_file();
        if let Err(e) = unisic_capture::keep_window_place("Unisic") {
            eprintln!("unisic: window place: {e}");
        }
    });
    // KeyBinding::new parses without the host OS, so `secondary-` is rejected there.
    macro_rules! cmd {
        ($key:literal) => {
            if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
        };
    }
    let app = application().with_assets(Assets).with_quit_mode(QuitMode::Explicit);
    // A click on the Dock icon while no window is open.
    #[cfg(target_os = "macos")]
    app.on_reopen(|cx| unisic_shell::dispatch(Action::Show, cx));
    // macOS hands a unisic:// link to the running app, or right after starting it, never
    // on the command line: Info.plist's CFBundleURLTypes.
    #[cfg(target_os = "macos")]
    app.on_open_urls(|urls| {
        for url in urls {
            match cli::parse(&[url]) {
                Ok(cli::Cli::Launch(Command::Theme(id))) => unisic_shell::send(unisic_shell::Event::Theme(id)),
                Ok(cli::Cli::Launch(Command::File(link))) => unisic_shell::send(unisic_shell::Event::File(link)),
                Ok(cli::Cli::Launch(Command::Connect(host))) => unisic_shell::send(unisic_shell::Event::Connect(host)),
                Ok(_) => {}
                Err(e) => eprintln!("unisic: {e}"),
            }
        }
    });
    app.run(move |cx: &mut App| {
        unisic_kit::settings::init(cx);
        cx.bind_keys([
            KeyBinding::new(cmd!("1"), ShowCapture, None),
            KeyBinding::new(cmd!("2"), ShowRecord, None),
            KeyBinding::new(cmd!("3"), ShowClips, None),
            KeyBinding::new(cmd!("4"), ShowEdit, None),
            KeyBinding::new(cmd!("5"), ShowHistory, None),
            KeyBinding::new(cmd!("6"), ShowServers, None),
            KeyBinding::new(cmd!("7"), ShowSettings, None),
            KeyBinding::new(cmd!(","), ShowSettings, None),
            KeyBinding::new(cmd!("k"), FocusSearch, None),
            KeyBinding::new(cmd!("w"), HideWindow, None),
            KeyBinding::new(cmd!("q"), QuitApp, None),
            KeyBinding::new(cmd!("/"), ToggleShortcuts, None),
            KeyBinding::new("f11", ToggleFullScreen, None),
        ]);
        kit::bind_text_keys(cx);
        cx.on_window_closed(|cx, closed| {
            // glibc keeps what a closed editor or capture freed: four smoke runs left 286 MB
            // free in its arenas, of 537 MB. The trim runs off the main thread, once the
            // window's entities are gone, and holds the arena locks for 1 to 10 ms.
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            {
                // Again once gpui has let go of the GPU device, 10 min after the last window:
                // the driver frees 8 MB more into the arenas then.
                let soon = cx.background_executor().timer(Duration::from_secs(2));
                let later = cx.background_executor().timer(Duration::from_secs(602));
                let trim = cx.background_executor().spawn(async move {
                    soon.await;
                    // SAFETY: malloc_trim takes the allocator's own locks; no pointer is passed.
                    unsafe { libc::malloc_trim(0) };
                    later.await;
                    // SAFETY: as above.
                    unsafe { libc::malloc_trim(0) };
                });
                cx.global_mut::<Main>().trim = Some(trim);
            }
            let main = cx.global_mut::<Main>();
            // may_close or Ctrl+W already chose to hide it rather than quit.
            if main.window.is_some_and(|w| w.window_id() == closed) {
                main.window = None;
                // Closed while a recording left it out: the next window starts clean.
                cx.set_global(page_capture::HiddenForCapture::NO);
                unisic_shell::dialogs::window_closed(cx);
                return;
            }
            let editors = main.editors.len();
            main.editors.retain(|id| *id != closed);
            if editors > 0 && main.editors.is_empty() {
                last_editor_closed(cx);
            }
        })
        .detach();
        cx.observe_new::<page_edit::editor::Editor>(|_, window, cx| {
            if let Some(window) = window {
                let id = window.window_handle().window_id();
                cx.global_mut::<Main>().editors.push(id);
            }
        })
        .detach();
        // UNISIC_PAGE=capture|record|..|settings picks the first page.
        let start = std::env::var("UNISIC_PAGE").map_or(Page::Capture, |name| {
            Page::ALL
                .into_iter()
                .find(|p| p.label().eq_ignore_ascii_case(&name))
                .unwrap_or_else(|| {
                    eprintln!("UNISIC_PAGE: no page {name:?}, opening Capture");
                    Page::Capture
                })
        });
        let history = cx.new(|_| Vec::new());
        page_history::follow(history.clone(), cx);
        page_record::session::set_history(history.clone(), cx);
        page_record::init(cx);
        page_record::adopt::look(cx);
        cx.set_global(Main {
            history,
            window: None,
            opening: false,
            parked: matches!(command, Command::Tray),
            place: None,
            editors: Vec::new(),
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            trim: None,
        });
        // The watched folder; an uploaded file's History tile gets its link at once.
        page_servers::sources::init(
            |file, url, delete_url, cx| {
                cx.global::<Main>().history.clone().update(cx, |entries, cx| {
                    if let Some(entry) = entries.iter_mut().find(|e| e.file == file) {
                        (entry.url, entry.delete_url) = (url.into(), delete_url.into());
                        cx.notify();
                    }
                });
            },
            cx,
        );
        // Before the shell: a problem it meets at the start waits for the tray.
        unisic_kit::feedback::on_important(cx, |text, cx| {
            let main = cx.global::<Main>();
            if main.window.is_none() && !main.opening {
                unisic_shell::notify::problem(text.into(), cx);
            }
        });
        unisic_shell::run(cx, supported().leak(), run_action);
        unisic_shell::update::init(restart_blockers, may_restart, cx);
        unisic_shell::set_toast(|text, cx| unisic_kit::feedback::show_toast(cx, text, false), cx);
        // After the shell: it hands the tray its state.
        page_capture::dev_options(cx);
        let history = cx.global::<Main>().history.clone();
        cx.set_global(unisic_shell::DevCard(Rc::new(move |what, cx| page_capture::card::dev(what, history.clone(), cx))));
        if page_settings::dev::BUILD {
            cx.set_global(page_settings::dev::Probes(smoke::PROBES));
            cx.set_global(page_settings::dev::Buttons(smoke::BUTTONS));
            page_settings::dev::press_from_env(cx);
        }
        // A theme gallery link, at the start or from a second launch, and the tray's update
        // entry go to Settings, whose page takes them. Observed before any page is: this
        // runs first.
        cx.observe_global::<kit::ThemeLink>(|cx| {
            if cx.global::<kit::ThemeLink>().0.is_some() {
                show_settings(cx);
            }
        })
        .detach();
        cx.observe_global::<kit::SettingsAt>(|cx| {
            if cx.global::<kit::SettingsAt>().0.is_some() {
                show_settings(cx);
            }
        })
        .detach();
        cx.observe_global::<unisic_shell::FileLink>(|cx| {
            if cx.global::<unisic_shell::FileLink>().0.is_some() {
                run_action(Action::Show, cx);
                cx.refresh_windows();
            }
        })
        .detach();
        cx.observe_global::<unisic_shell::ConnectLink>(|cx| {
            if cx.global::<unisic_shell::ConnectLink>().0.is_some() {
                run_action(Action::Show, cx);
                cx.refresh_windows();
            }
        })
        .detach();
        let preview = cx.new(|_| page_settings::notif::NotifPreview::new(520.));
        cx.set_global(unisic_shell::welcome::CardPreview(preview.into()));
        match command {
            Command::Show => open_window(start, cx),
            Command::Theme(id) => cx.set_global(unisic_kit::kit::ThemeLink(Some(id))),
            Command::File(link) => cx.set_global(unisic_shell::FileLink(Some(link))),
            Command::Connect(host) => cx.set_global(unisic_shell::ConnectLink(Some(host))),
            // The original shows its window for these too, and runs the action 300 ms in,
            // once the window is up for the capture to take it out of the shot.
            Command::Run(run) => {
                open_window(start, cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                    cx.update(|cx| unisic_shell::launch(run, cx));
                })
                .detach();
            }
            Command::Tray => {
                // A desktop with no tray host would leave this start unreachable, so the
                // window comes up after all. Late, because at login the panel can take
                // many seconds to register its host.
                cx.spawn(async |cx| {
                    cx.background_executor().timer(Duration::from_secs(30)).await;
                    cx.update(|cx| {
                        if !cx.global::<unisic_shell::Shell>().tray_shown && cx.global::<Main>().window.is_none() {
                            open_window(Page::Capture, cx);
                        }
                    });
                })
                .detach();
            }
        }
        page_edit::open::dev(cx);
    });
}

/// Everything `run_action` handles; the tray and the Developer pane grey the rest.
fn supported() -> Vec<Action> {
    const OWN: &[Action] = &[Action::EditImage, Action::TrimVideo, Action::UploadFile, Action::UploadClipboard, Action::QrClipboard];
    [page_capture::ACTIONS, page_record::ACTIONS, OWN].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_svg_is_found_by_its_path() {
        assert!(ASSETS.len() > 100);
        for (path, bytes) in ASSETS {
            assert_eq!(Assets.load(path).unwrap().as_deref(), Some(*bytes), "{path}");
        }
        assert!(Assets.load("icons/no-such-icon.svg").unwrap().is_none());
    }

    #[test]
    fn an_update_restart_waits_for_each_thing_in_the_way_in_the_originals_order() {
        assert!(blockers(false, false, 0, false).is_empty());
        assert_eq!(blockers(true, true, 2, true), ["recording", "capture in progress", "editor windows open", "main window visible"]);
        assert_eq!(blockers(false, false, 1, false), ["editor windows open"]);
    }

    #[test]
    fn every_tray_row_has_a_handler() {
        let all = supported();
        let greyed: Vec<_> = unisic_shell::tray::MENU.iter().filter(|e| e.3 != unisic_shell::tray::LOCKED_GROUP && !all.contains(&e.1)).map(|e| e.2).collect();
        assert!(greyed.is_empty(), "{greyed:?}");
    }

    #[test]
    fn the_patch_hint_pulses_three_times_then_rests_readable() {
        let at = |t: f32| (pulse(t) * 100.).round() / 100.;
        assert_eq!([at(0.), at(1. / 6.), at(2. / 6.), at(3. / 6.), at(5. / 6.), at(1.)], [1., 0.4, 1., 0.4, 0.4, 1.]);
        assert!(at(1. / 12.) > 0.4 && at(1. / 12.) < 1.);
    }

    #[test]
    fn a_close_hides_or_waits_and_ctrl_q_never_leaves_work_behind() {
        let busy = Leave::Refuse("Recording in progress. Stop it before closing");
        let editors = Leave::Refuse("Close the editor first (unsaved annotations)");
        // Close: the tray wins over everything, then a recording, then open editors.
        assert_eq!(leave(true, true, true, 1), Leave::Hide);
        assert_eq!(leave(true, false, true, 1), busy);
        assert_eq!(leave(true, false, false, 2), Leave::Hide);
        assert_eq!(leave(true, false, false, 0), Leave::Quit);
        // Ctrl+Q ignores the tray.
        assert_eq!(leave(false, true, true, 0), busy);
        assert_eq!(leave(false, true, false, 1), editors);
        assert_eq!(leave(false, true, false, 0), Leave::Quit);
    }

    #[test]
    fn only_the_last_editor_with_no_way_back_ends_the_app() {
        assert_eq!(stranded(false, false, 0, false, false), Stranded::Quit);
        assert_eq!(stranded(false, false, 0, false, true), Stranded::Later);
        for (main, to_tray, editors, capturing) in [(true, false, 0, false), (false, true, 0, false), (false, false, 1, false), (false, false, 0, true)] {
            assert_eq!(stranded(main, to_tray, editors, capturing, false), Stranded::No);
        }
    }

    #[test]
    fn a_save_takes_the_activity_pill_before_an_upload() {
        assert_eq!(activity(None, None), None);
        assert_eq!(activity(Some(None), Some(Some(0.5))), Some(("Saving…", None)));
        assert_eq!(activity(None, Some(Some(0.5))), Some(("Uploading…", Some(0.5))));
        assert_eq!(activity_text("Saving…", None), "Saving…");
        assert_eq!(activity_text("Uploading…", Some(0.426)), "Uploading… 43%");
        // The search gives way to the pills, and is never narrower than 160 px.
        assert_eq!(search_width(1060., 200.), 440.);
        assert_eq!(search_width(1060., 400.), 260.);
        assert_eq!(search_width(880., 400.), 160.);
    }
}
