// The Unisic window in gpui: chrome after unisic/qml/Main.qml (44 px header, 76 px
// rail, frameless with its own window buttons and resize edges), pages in src/pages.
mod pages;

use gpui::{
    AnyView, App, AppContext, AssetSource, Bounds, Context, CursorStyle, Decorations, Div, Entity, FocusHandle,
    FontWeight, Global, KeyBinding, MouseButton, Pixels, Point, QuitMode, ResizeEdge, SharedString, Stateful,
    TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowHandle, WindowOptions, actions, div, img,
    prelude::*, px, relative, size,
};
use gpui_platform::application;
use page_capture::region::Purpose;
use pages::Page;
use std::{borrow::Cow, cell::Cell, path::{Path, PathBuf}, rc::Rc, time::Duration};
use unisic_capture::Target;
use unisic_kit::{anim::AnimateExt, kit, theme::*};
use unisic_shell::{Action, instance::{Command, Start}};

actions!(
    unisic,
    [ShowCapture, ShowRecord, ShowClips, ShowEdit, ShowHistory, ShowServers, ShowSettings, FocusSearch]
);

// shortcut: reads assets from the source tree, so the binary runs only next to its
// checkout; embed them (include_bytes! or a build script) before shipping a binary.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let file = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets")).join(path);
        Ok(std::fs::read(file).ok().map(Cow::Owned))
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
    // The capture history, newest first: Capture's Recent and History show it.
    history: Entity<Vec<unisic_history::Entry>>,
    // Where a press on the bare header landed; a drag past 6 px from it moves the window.
    press: Option<Point<Pixels>>,
    // HeaderSearch's width, measured from the last frame: it gives way to the pills.
    search_width: Rc<Cell<f32>>,
}

impl Unisic {
    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            self.page_view = page.view(&self.history, cx);
            cx.notify();
        }
    }

    fn rail_item(&self, page: Page, cx: &mut Context<Self>) -> kit::Animated<Stateful<Div>> {
        let icon = match page {
            Page::Capture => "line-camera",
            Page::Record => "line-record",
            Page::Clips => "line-film",
            Page::Edit => "line-pencil",
            Page::History => "line-history",
            Page::Servers => "line-upload",
            Page::Settings => "line-sliders",
        };
        kit::sidebar_item(icon, page.label(), self.page == page)
            .on_click(cx.listener(move |this, _, _, cx| this.go(page, cx)))
    }

    fn rail(&self, cx: &mut Context<Self>) -> Div {
        let mut top = div().flex().flex_col().gap(px(4.));
        for (i, page) in Page::RAIL.into_iter().enumerate() {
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
            top = top.child(self.rail_item(page, cx));
        }
        div()
            .w(px(RAIL_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .py(px(SPACING_M))
            .bg(rgb(BACKGROUND))
            .border_r_1()
            .border_color(alpha(ACCENT, 0.08))
            .child(top)
            .child(self.rail_item(Page::Settings, cx))
    }

    fn header(&self, frameless: bool, cx: &mut Context<Self>) -> Div {
        let left = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(img("unisic.svg").size(px(20.)).flex_none())
            .child(
                div()
                    .text_size(px(FONT_M))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Unisic"),
            )
            .child(
                div()
                    .id("version")
                    .occlude()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .bg(alpha(ACCENT, 0.08))
                    .hover_fade(|s| s.bg(alpha(ACCENT, 0.18)))
                    .cursor_pointer()
                    .font_family(FONT_MONO)
                    .text_size(px(11.))
                    .text_color(TEXT_SECONDARY)
                    .child("0.8.10"),
            );

        let pills = Pills::now(cx);
        let search = kit::header_search(&self.search).w(px(self.search_width.get()));

        let right = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .children(pills.recording.map(|(secs, paused, can_pause)| recording_pill(secs, paused, can_pause)))
            .children(pills.activity.map(|(what, value)| activity_pill(what, value)))
            .when(pills.replay, |d| d.child(replay_pill()))
            .when(frameless, |d| {
                d.child(div().w(px(SPACING_S)))
                    .child(
                        window_button("minus", 14.)
                            .on_click(|_, window, _| window.minimize_window()),
                    )
                    .child(window_button("window", 13.).on_click(|_, window, _| window.zoom_window()))
                    .child(window_button("close", 14.).on_click(|_, window, _| window.remove_window()))
            });

        div()
            .relative()
            .h(px(CHROME_TOP))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(SPACING_L - 4.))
            .pr(px(6.))
            .border_b_1()
            .border_color(alpha(ACCENT, 0.10))
            .when(frameless, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &gpui::MouseDownEvent, window, _| {
                        if e.click_count == 2 {
                            this.press = None;
                            window.zoom_window();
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
                        window.start_window_move();
                    }
                }))
            })
            .on_children_prepainted({
                let width = self.search_width.clone();
                move |b, window, _| {
                    if let [all, left, right] = b[..] {
                        let side = f32::from(left.right() - all.left()).max(f32::from(all.right() - right.left())) + 12.;
                        let w = search_width(f32::from(all.size.width), side);
                        if width.replace(w) != w {
                            window.refresh();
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
    }
}

/// Main.qml's HeaderSearch width: centred, clear of the wider side by 12 px, 160 to 440 px.
fn search_width(header: f32, side: f32) -> f32 {
    (header - 2. * side).clamp(160., 440.)
}

/// The 38x30 minimize, maximize and close buttons of the frameless window.
fn window_button(icon: &'static str, icon_size: f32) -> kit::Animated<Stateful<Div>> {
    kit::icon_button(icon, icon, icon_size, false).occlude().h(px(30.))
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
}

/// The activity pill: a save before an upload, as `saving ? saveProgress : uploads.progress`.
fn activity(saving: Option<Option<f32>>, uploading: Option<Option<f32>>) -> Option<(&'static str, Option<f32>)> {
    saving.map(|v| ("Saving…", v)).or(uploading.map(|v| ("Uploading…", v)))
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
        gpui::AnimationExt::with_animation(dot, "rec-pill-dot", gpui::Animation::new(Duration::from_millis(1200)).repeat(), |d, t| {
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
                    let (icon, label) = if paused { ("play", "Resume recording") } else { ("pause", "Pause recording") };
                    d.child(pill_button("pill-pause", icon, label).on_click(|_, _, cx| page_record::session::toggle_pause(cx)))
                })
                .child(pill_button("pill-stop", "stop", "Stop recording").on_click(|_, _, cx| page_record::session::stop(cx))),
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

/// The instant replay pill: a steady dot, Clips, and stop. Last, so nothing moves it.
fn replay_pill() -> Div {
    pill(DANGER)
        .gap(px(SPACING_S))
        .pl(px(SPACING_S + 2.))
        .pr(px(2.))
        .child(div().size(px(8.)).rounded_full().bg(rgb(DANGER)))
        .child(div().text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).child("Clips"))
        .child(pill_button("pill-replay-stop", "stop", "Stop replay").on_click(|_, _, cx| page_record::replay::stop(cx)))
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
        if cx.try_global::<page_capture::HiddenForCapture>().is_some_and(|h| h.0) {
            return div().id("unisic").track_focus(&self.focus);
        }
        let frameless = matches!(window.window_decorations(), Decorations::Client { .. });
        let resizable = frameless && !window.is_maximized();
        let dialog = unisic_shell::dialogs::overlay(window, cx);
        let modal = dialog.is_some();
        div()
            .id("unisic")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ShowCapture, _, cx| this.go(Page::Capture, cx)))
            .on_action(cx.listener(|this, _: &ShowRecord, _, cx| this.go(Page::Record, cx)))
            .on_action(cx.listener(|this, _: &ShowClips, _, cx| this.go(Page::Clips, cx)))
            .on_action(cx.listener(|this, _: &ShowEdit, _, cx| this.go(Page::Edit, cx)))
            .on_action(cx.listener(|this, _: &ShowHistory, _, cx| this.go(Page::History, cx)))
            .on_action(cx.listener(|this, _: &ShowServers, _, cx| this.go(Page::Servers, cx)))
            .on_action(cx.listener(|this, _: &ShowSettings, _, cx| this.go(Page::Settings, cx)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.search.update(cx, |s, cx| s.focus_all(window, cx))
            }))
            // The open router: files dragged over and dropped, or Ctrl+V that no text field
            // took. Off while a dialog owns the window: the editor would open behind it.
            .when(!modal, |d| {
                d.on_drag_move(|e: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                    let verdict = page_edit::open::verdict(e.drag(cx).paths());
                    page_edit::open::drag_over(verdict, cx)
                })
                // gpui hands over local files only, so there is never a remote url to report.
                .on_drop(|paths: &gpui::ExternalPaths, _, cx| page_edit::open::open_dropped(paths.paths(), false, cx))
                .on_key_down(|e: &gpui::KeyDownEvent, _, cx| {
                    if e.keystroke.key == "v" && e.keystroke.modifiers.control && !e.keystroke.modifiers.shift {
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
            .bg(rgb(PRIMARY))
            .font_family(FONT_FAMILY)
            .text_size(px(FONT_M))
            .line_height(relative(LINE_HEIGHT))
            .text_color(rgb(TEXT_PRIMARY))
            .child(self.header(frameless, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.rail(cx))
                    // The page slot is bounded both ways, so a page root can be size_full
                    // and scroll inside; kit::page_size gives the same size as a number.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.page_view.clone()),
                    ),
            )
            .children(page_edit::open::drop_overlay(cx).filter(|_| !modal))
            .children(unisic_kit::feedback::toast_layer(window, cx))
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
            .children(dialog)
    }
}

const USAGE: &str = "usage: unisic-gpui [--fullscreen | --monitor | --screen <name> | --window | --region | --measure | --scroll] --output <path> [--format png|jpg|webp]
  --monitor takes the screen under the pointer, --screen the monitor of that name
  the file is written in the format its suffix names; --format is for a path without one
       unisic-gpui --export-settings <file> | --import-settings <file>
       unisic-gpui --upload <file>
  exits 0 when saved or uploaded, 1 when the capture, the save or the upload failed,
  2 on bad arguments, 3 when the region selection or the scrolling capture was cancelled
usage: unisic-gpui [--fullscreen | --window | --region | --measure | --scroll | --hotkey <id> | --tray-only]
  no --output: the running instance does it, or this one starts and stays";

/// `--upload <file>`: to the active server, the link on stdout. No clipboard: there is
/// no window to own it once this process exits.
fn cli_upload(file: &Path) -> i32 {
    match unisic_upload::upload_file(file, &unisic_upload::Job::default()) {
        Ok(links) => {
            if !links.note.is_empty() {
                eprintln!("unisic-gpui: {}", links.note);
            }
            if links.url.is_empty() {
                eprintln!("unisic-gpui: uploaded to {}, which gives no link", links.server);
            } else {
                println!("{}", links.link());
                // A file that is in the history gets its link there: the server's own,
                // as the original keeps it, not the short one.
                let stored = unisic_history::Store::default_location()
                    .and_then(|store| store.set_links(file, &links.url, &links.delete_url));
                if let Err(e) = stored {
                    eprintln!("unisic-gpui: capture history: {e}");
                }
            }
            0
        }
        Err(e) => {
            eprintln!("unisic-gpui: upload failed: {e}");
            1
        }
    }
}

/// Exit code of `--region`, `--measure` and `--scroll` when cancelled (Escape).
const CANCELLED: i32 = 3;

#[derive(Clone, Debug, PartialEq)]
enum Shot {
    Now(Target),
    /// The overlays, named for a shot, a measure or a scrolling capture.
    Region(Purpose),
}

/// No arguments opens the window; a capture flag takes one shot to --output and exits.
fn parse_cli(args: &[String]) -> Result<Option<(Shot, PathBuf, String)>, String> {
    if args.is_empty() {
        return Ok(None);
    }
    let (mut target, mut output, mut format) = (None, None, "png".to_string());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let t = match arg.as_str() {
            "--fullscreen" => Shot::Now(Target::FullScreen),
            "--window" => Shot::Now(Target::ActiveWindow),
            "--monitor" => Shot::Now(Target::ActiveScreen),
            "--screen" => Shot::Now(Target::Screen(args.next().ok_or("--screen needs a monitor's name")?.clone())),
            "--region" => Shot::Region(Purpose::Shot),
            "--measure" => Shot::Region(Purpose::Measure),
            "--scroll" => Shot::Region(Purpose::Scroll),
            "--output" => {
                output = Some(args.next().ok_or("--output needs a path")?.into());
                continue;
            }
            "--format" => {
                format = args.next().filter(|f| ["png", "jpg", "jpeg", "webp"].contains(&f.as_str())).ok_or("--format needs png, jpg or webp")?.clone();
                continue;
            }
            other => return Err(format!("unknown argument {other:?}")),
        };
        if target.replace(t).is_some() {
            return Err("pick one of --fullscreen, --monitor, --screen, --window, --region, --measure and --scroll".into());
        }
    }
    match (target, output) {
        (Some(target), Some(output)) => Ok(Some((target, output, format))),
        (Some(_), None) => Err("--output <path> is required".into()),
        (None, _) => Err("--output needs --fullscreen, --monitor, --screen, --window, --region, --measure or --scroll".into()),
    }
}

/// Overlays only, no main window: freeze, select, save the crop (or the scrolling
/// capture of it) to `output`.
fn cli_region(output: PathBuf, format: String, purpose: Purpose) -> i32 {
    let code = Rc::new(Cell::new(1));
    let result = code.clone();
    application().with_assets(Assets).with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
        unisic_kit::settings::init(cx);
        cx.spawn(async move |cx| {
            let frozen = cx.background_spawn(async { page_capture::region::freeze() }).await;
            cx.update(|cx| {
                let monitors = match frozen {
                    Ok(monitors) => monitors,
                    Err(e) => {
                        eprintln!("unisic-gpui: {e}");
                        return cx.quit();
                    }
                };
                let done = move |picked: page_capture::region::Picked, cx: &mut App| {
                    let saved = picked.and_then(|image| match image {
                        Some(image) => page_capture::after::save_cli(&image, &output, &format).map(|_| 0),
                        None => Ok(CANCELLED),
                    });
                    code.set(saved.unwrap_or_else(|e| {
                        eprintln!("unisic-gpui: {e}");
                        1
                    }));
                    cx.quit();
                };
                page_capture::region::open(purpose, monitors, None, cx, done)
            });
        })
        .detach();
    });
    result.get()
}

fn cli_capture(target: Target, output: &Path, format: &str) -> i32 {
    let saved = unisic_capture::capture(target)
        .map_err(|e| e.to_string())
        .and_then(|image| page_capture::after::save_cli(&image, output, format));
    match saved {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("unisic-gpui: {e}");
            1
        }
    }
}

fn install_desktop_file() {
    match unisic_capture::ensure_desktop_file() {
        Ok(Some(path)) => eprintln!("installed {} (lets KWin take screenshots silently)", path.display()),
        Ok(None) => {}
        Err(e) => eprintln!("unisic-gpui: desktop file for KWin capture: {e}"),
    }
}

/// What the shell's actions work on: the history, and the main window while it is open.
struct Main {
    history: Entity<Vec<unisic_history::Entry>>,
    window: Option<WindowHandle<Unisic>>,
    // Asked for and not up yet: a second Show must not open a second window.
    opening: bool,
}

impl Global for Main {}

fn open_window(start: Page, cx: &mut App) {
    if cx.global::<Main>().opening {
        return;
    }
    let history = cx.global::<Main>().history.clone();
    let bounds = Bounds::centered(None, size(px(1060.), px(700.)), cx);
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(880.), px(560.))),
            window_decorations: Some(WindowDecorations::Client),
            titlebar: Some(TitlebarOptions {
                title: Some("Unisic".into()),
                ..Default::default()
            }),
            app_id: Some("app.unisic.UnisicGpui".into()),
            ..Default::default()
        },
        move |window, cx| {
            unisic_kit::settings::follow_system(window);
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                // The pills read a recorder, the saves and the uploads, which say nothing when
                // they change: looked at four times a second, redrawn only on a change.
                cx.spawn(async move |this, cx| {
                    let mut shown = None;
                    while let Ok(now) = this.update(cx, |_, cx| Pills::now(cx)) {
                        if shown.as_ref() != Some(&now) {
                            shown = Some(now);
                            let _ = this.update(cx, |_, cx| cx.notify());
                        }
                        cx.background_executor().timer(Duration::from_millis(250)).await;
                    }
                })
                .detach();
                Unisic {
                    page: start,
                    page_view: start.view(&history, cx),
                    history,
                    focus,
                    search: cx.new(|cx| kit::TextInput::new(&"search".into(), "", cx)),
                    press: None,
                    search_width: Rc::new(Cell::new(440.)),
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
                Ok(window) => main.window = Some(window),
                Err(e) => eprintln!("unisic-gpui: main window: {e}"),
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
                page_capture::headless(action, history, cx);
            }
        }
        // One dialog for both: what the file is decides where it opens.
        Action::EditImage | Action::TrimVideo => page_edit::open::open_dialog(cx),
        Action::UploadFile => page_servers::sources::upload_any_file(cx),
        Action::UploadClipboard => page_servers::sources::upload_clipboard(cx),
        Action::QrClipboard => page_servers::sources::qr_clipboard(page_capture::preview::show_qr, cx),
        action if page_record::ACTIONS.contains(&action) => {
            // The window steps aside only when the user is in it (or in its tray menu).
            let owner = window.map(|w| w.into()).filter(|w| unisic_shell::from_tray(cx) || cx.active_window() == Some(*w));
            page_record::run(action, owner, cx)
        }
        other => eprintln!("unisic-gpui: {} is not ported yet", other.id()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // --export-settings and --import-settings: batch modes, no window.
    if let Some(code) = unisic_settings::cli(&args) {
        std::process::exit(code);
    }
    if args.first().is_some_and(|a| a == "--upload") {
        let [_, file] = args.as_slice() else {
            eprintln!("unisic-gpui: --upload needs one file\n{USAGE}");
            std::process::exit(2)
        };
        std::process::exit(cli_upload(Path::new(file)));
    }
    if let Some(request) = page_record::cli::parse(&args) {
        let request = request.unwrap_or_else(|e| {
            eprintln!("unisic-gpui: {e}\n{USAGE}\n{}", page_record::cli::USAGE);
            std::process::exit(2)
        });
        install_desktop_file();
        std::process::exit(page_record::cli::run(request, application().with_assets(Assets)));
    }
    // Before any thread starts: they inherit the signal mask this sets. After the
    // recording CLI, which handles the signals itself.
    unisic_shell::instance::quit_on_signals();
    // The shell's own launches: the window, --tray-only, a capture flag with no
    // --output, --hotkey <id>. A running instance takes those over, see below.
    let command = Command::parse(&args).unwrap_or_else(|e| {
        eprintln!("unisic-gpui: {e}\n{USAGE}\n{}", page_record::cli::USAGE);
        std::process::exit(2)
    });
    let cli = if command.is_some() { None } else { parse_cli(&args).unwrap_or_else(|e| {
        eprintln!("unisic-gpui: {e}\n{USAGE}");
        std::process::exit(2)
    }) };
    if let Some((shot, output, format)) = cli {
        install_desktop_file();
        std::process::exit(match shot {
            Shot::Now(target) => cli_capture(target, &output, &format),
            Shot::Region(purpose) => cli_region(output, format, purpose),
        });
    }
    // UNISIC_GPUI_SCROLL_PAGE: only the self-scrolling test page, see page_capture::scroll::page.
    if let Ok(spec) = std::env::var("UNISIC_GPUI_SCROLL_PAGE") {
        application().with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
            if let Err(e) = page_capture::scroll::page::open(&spec, cx) {
                eprintln!("UNISIC_GPUI_SCROLL_PAGE: {e}");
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
    // UNISIC_GPUI_EDITOR: only an editor window, see page_edit::editor::dev.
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
    let command = command.unwrap_or(Command::Show);
    // Held until exit: dropping it removes the instance socket.
    let _instance = match unisic_shell::instance::start(command) {
        Start::Forwarded(code) => std::process::exit(code),
        Start::Primary(guard) => guard,
    };
    // A first run waits on kbuildsycoca6 for a second or two; the window need not.
    std::thread::spawn(install_desktop_file);
    application().with_assets(Assets).with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
        unisic_kit::settings::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-1", ShowCapture, None),
            KeyBinding::new("ctrl-2", ShowRecord, None),
            KeyBinding::new("ctrl-3", ShowClips, None),
            KeyBinding::new("ctrl-4", ShowEdit, None),
            KeyBinding::new("ctrl-5", ShowHistory, None),
            KeyBinding::new("ctrl-6", ShowServers, None),
            KeyBinding::new("ctrl-7", ShowSettings, None),
            KeyBinding::new("ctrl-,", ShowSettings, None),
            KeyBinding::new("ctrl-k", FocusSearch, None),
        ]);
        kit::bind_text_keys(cx);
        cx.on_window_closed(|cx, closed| {
            let main = cx.global_mut::<Main>();
            if main.window.is_some_and(|w| w.window_id() == closed) {
                main.window = None;
            }
            // Close to tray only while a tray host shows our icon: with none, a closed
            // window would leave a program nobody can reach.
            let shell = cx.global::<unisic_shell::Shell>();
            if cx.windows().is_empty() && !(shell.options.close_to_tray && shell.tray_shown) {
                cx.quit();
            }
        })
        .detach();
        // UNISIC_GPUI_PAGE=capture|record|..|settings picks the first page.
        let start = std::env::var("UNISIC_GPUI_PAGE").map_or(Page::Capture, |name| {
            Page::ALL
                .into_iter()
                .find(|p| p.label().eq_ignore_ascii_case(&name))
                .unwrap_or_else(|| {
                    eprintln!("UNISIC_GPUI_PAGE: no page {name:?}, opening Capture");
                    Page::Capture
                })
        });
        let history = cx.new(|_| Vec::new());
        page_history::follow(history.clone(), cx);
        page_record::session::set_history(history.clone(), cx);
        page_record::init(cx);
        cx.set_global(Main { history, window: None, opening: false });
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
        unisic_shell::run(cx, [page_capture::ACTIONS, page_record::ACTIONS].concat().leak(), run_action);
        unisic_shell::set_toast(|text, cx| unisic_kit::feedback::show_toast(cx, text, false), cx);
        // After the shell: it hands the tray its state.
        page_capture::dev_options(cx);
        match command {
            Command::Show => open_window(start, cx),
            // In the tray, or straight into the capture a flag asked for.
            Command::Tray | Command::Run(_) => {
                if let Command::Run(action) = command {
                    unisic_shell::dispatch(action, cx);
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<(Shot, PathBuf, String)>, String> {
        parse_cli(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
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

    #[test]
    fn cli() {
        assert_eq!(parse(&[]), Ok(None));
        assert_eq!(parse(&["--fullscreen", "--output", "/tmp/a.png"]), Ok(Some((Shot::Now(Target::FullScreen), "/tmp/a.png".into(), "png".into()))));
        assert_eq!(parse(&["--screen", "DP-1", "--output", "c.png"]), Ok(Some((Shot::Now(Target::Screen("DP-1".into())), "c.png".into(), "png".into()))));
        assert_eq!(parse(&["--monitor", "--output", "c.png"]), Ok(Some((Shot::Now(Target::ActiveScreen), "c.png".into(), "png".into()))));
        assert_eq!(parse(&["--output", "b.png", "--window"]), Ok(Some((Shot::Now(Target::ActiveWindow), "b.png".into(), "png".into()))));
        assert_eq!(parse(&["--region", "--output", "c.png"]), Ok(Some((Shot::Region(Purpose::Shot), "c.png".into(), "png".into()))));
        assert_eq!(parse(&["--output", "c.png", "--region"]), Ok(Some((Shot::Region(Purpose::Shot), "c.png".into(), "png".into()))));
        assert_eq!(parse(&["--scroll", "--output", "d.png"]), Ok(Some((Shot::Region(Purpose::Scroll), "d.png".into(), "png".into()))));
        assert_eq!(parse(&["--measure", "--output", "m.png"]), Ok(Some((Shot::Region(Purpose::Measure), "m.png".into(), "png".into()))));
        assert!(parse(&["--measure", "--region", "--output", "m.png"]).is_err());
        assert!(parse(&["--scroll", "--region", "--output", "d.png"]).is_err());
        assert!(parse(&["--fullscreen"]).is_err());
        assert!(parse(&["--region"]).is_err());
        assert!(parse(&["--output", "a.png"]).is_err());
        assert!(parse(&["--fullscreen", "--output"]).is_err());
        assert!(parse(&["--fullscreen", "--window", "--output", "a.png"]).is_err());
        assert!(parse(&["--region", "--fullscreen", "--output", "a.png"]).is_err());
        assert!(parse(&["--region", "--region", "--output", "a.png"]).is_err());
        assert!(parse(&["--area", "--output", "a.png"]).is_err());
        assert_eq!(parse(&["--region", "--format", "jpg", "--output", "e"]), Ok(Some((Shot::Region(Purpose::Shot), "e".into(), "jpg".into()))));
        assert!(parse(&["--region", "--format", "gif", "--output", "e"]).is_err());
        assert!(parse(&["--region", "--output", "e", "--format"]).is_err());
    }
}
