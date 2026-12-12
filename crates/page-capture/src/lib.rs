// Strona Capture wg unisic/qml/pages/CapturePage.qml: kafle po lewej, inspektor po prawej.
// Geometria zawsze z galezi `compact` QML, bo okno 1060x700 daje strone nizsza niz 760 px.
const COMPACT: bool = true;
// Flip to see Recent with no captures; else the samples fill it until the first real one.
const SHOW_EMPTY: bool = false;

pub mod after;
pub mod card;
pub mod files;
pub mod preview;
pub mod region;
pub mod scroll;
mod selection;

use unisic_capture::{Image, Target};
use unisic_history::{Entry, label};
use unisic_kit::{kit::*, theme::*};
use gpui::{
    App, AppContext, BorderStyle, Bounds, Canvas, ClickEvent, Context, Div, Entity, Font, FontWeight, Global, LineCap,
    LineJoin, PathBuilder, PathStyle, Pixels, Point, Rgba, ShapedLine, SharedString, StrokeOptions, TextAlign,
    TextRun, AsyncWindowContext, WeakEntity, Window, canvas, div, fill, point, prelude::*, px, quad, rgb, size,
};
use std::time::Duration;

/// Set while a full screen shot is taken: the main window then draws nothing, see `shoot`.
pub struct HiddenForCapture(pub bool);

impl Global for HiddenForCapture {}

/// What the capture and the steps after it follow. THE place to wire unisic-settings
/// in: load into this global at startup and save it when it changes. Until then it
/// starts from the original's defaults (and UNISIC_GPUI_OPTIONS) and lasts one run.
#[derive(Default)]
pub struct CaptureOptions(pub unisic_after::Options);

impl Global for CaptureOptions {}

pub fn options(cx: &App) -> unisic_after::Options {
    cx.try_global::<CaptureOptions>().map(|o| o.0.clone()).unwrap_or_default()
}

/// UNISIC_GPUI_OPTIONS="delay=3;format=jpg": options for this run, see Options::set.
pub fn dev_options(cx: &mut App) {
    if let Ok(list) = std::env::var("UNISIC_GPUI_OPTIONS")
        && let Err(e) = cx.default_global::<CaptureOptions>().0.set_all(&list)
    {
        eprintln!("UNISIC_GPUI_OPTIONS: {e}");
    }
}

/// The region just confirmed on a screen, kept for Repeat last region. `rect` is in
/// the pixels of the screen's image, `image_width` wide over `geometry`'s logical width.
pub(crate) fn remember_region(screen: &str, geometry: [i32; 4], image_width: u32, rect: [i32; 4], cx: &mut App) {
    let scale = image_width as f64 / geometry[2].max(1) as f64;
    let logical = rect.map(|v| (v as f64 / scale).round() as i32);
    if !screen.is_empty() && logical[2] > 1 && logical[3] > 1 {
        cx.default_global::<CaptureOptions>().0.last_region = Some((screen.into(), logical));
    }
}

/// `rect`, in the monitor's logical pixels, out of its image; cut to what is on it.
fn crop_logical(monitor: &unisic_capture::Monitor, rect: [i32; 4]) -> Result<Image, String> {
    let (w, h) = monitor.image.dimensions();
    let scale = w as f64 / monitor.geometry[2].max(1) as f64;
    let [x, y, right, bottom] = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]].map(|v| (v as f64 * scale).round().max(0.) as u32);
    let (right, bottom) = (right.min(w), bottom.min(h));
    if x >= right || y >= bottom {
        return Err("That region is no longer on the screen".into());
    }
    Ok(unisic_capture::image::imageops::crop_imm(&monitor.image, x, y, right - x, bottom - y).to_image())
}

/// AppContext::recaptureLastRegion: the same rectangle of the same screen, no overlay.
fn recapture(screen: &str, rect: [i32; 4]) -> Result<Image, String> {
    let monitors = region::freeze().map_err(|e| e.to_string())?;
    let monitor = monitors.iter().find(|m| m.name == screen).ok_or("The screen that region was on is no longer connected")?;
    crop_logical(monitor, rect)
}

/// Deletes history entries: out of the store, the files to the trash, then out of `history`.
pub fn delete(entries: Vec<Entry>, history: Entity<Vec<Entry>>, cx: &mut App) {
    let ids: Vec<_> = entries.iter().map(Entry::id).collect();
    let gone = cx.background_spawn(async move { unisic_history::delete(&ids) });
    cx.spawn(async move |cx| match gone.await {
        Ok(gone) => history.update(cx, |list, cx| {
            list.retain(|e| !gone.contains(&e.id()));
            cx.notify();
        }),
        Err(e) => eprintln!("unisic-gpui: capture history: {e}"),
    })
    .detach();
}

#[derive(Clone, PartialEq)]
enum Shot {
    Now(Target),
    Region,
    /// Repeat last region.
    Last,
}

const DELAYS: [u32; 4] = [0, 3, 5, 10];

pub struct CapturePage {
    // Seconds left of the delay before a capture, for the line under the title.
    countdown: Option<u32>,
    strip_top: [f32; 1],
    destination: usize,
    busy: bool,
    // Why the last capture failed; a saved one shows up in Recent instead.
    error: Option<SharedString>,
    // The capture history, newest first, shared with History.
    history: Entity<Vec<Entry>>,
    // A dev hook asks for a capture at startup, as if its tile was clicked: a region
    // hook (see region::dev_hooks), or UNISIC_GPUI_SHOOT=fullscreen|window|region|last.
    dev_shot: Option<Shot>,
    // This desktop can take a scrolling capture; the tile is disabled until that is known.
    scroll_ok: bool,
}

// The servers ServersPage lists, and what the face says under each name.
const DESTINATIONS: &[&str] = &["catbox.moe", "Imgur (anonymous)", "my-sftp"];
const DESTINATION_KINDS: [&str; 3] = ["HTTP upload", "HTTP upload", "curl command"];

impl CapturePage {
    pub fn new(history: Entity<Vec<Entry>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<CaptureOptions>(|_, cx| cx.notify()).detach();
        let dev_shot = match std::env::var("UNISIC_GPUI_SHOOT").as_deref() {
            Ok("fullscreen") => Some(Shot::Now(Target::FullScreen)),
            Ok("window") => Some(Shot::Now(Target::ActiveWindow)),
            Ok("monitor") => Some(Shot::Now(Target::ActiveScreen)),
            Ok("last") => Some(Shot::Last),
            Ok("region") => Some(Shot::Region),
            Ok(other) => {
                eprintln!("UNISIC_GPUI_SHOOT: want fullscreen, window, region or last, got {other:?}");
                None
            }
            Err(_) => (region::dev_mode() || scroll::dev_mode()).then_some(Shot::Region),
        };
        let supported = scroll::supported(cx);
        cx.spawn(async move |this, cx| {
            let ok = supported.await;
            let _ = this.update(cx, |this, cx| {
                this.scroll_ok = ok;
                cx.notify();
            });
        })
        .detach();
        Self {
            countdown: None,
            strip_top: [0.],
            destination: 0,
            busy: false,
            error: None,
            history,
            dev_shot,
            scroll_ok: false,
        }
    }

    /// A region picked as for a shot, then captured while the user scrolls it. Our window
    /// stays down and lets clicks through until the capture ends, as the original's
    /// scroll isolation keeps it.
    fn scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let hide = window.is_window_active();
        let owner = window.window_handle();
        let history = self.history.clone();
        if hide {
            cx.set_global(HiddenForCapture(true));
            window.set_input_region(Some(&[]));
            window.refresh();
        }
        cx.spawn_in(window, async move |this, cx| {
            if hide {
                cx.background_executor().timer(Duration::from_millis(180)).await;
            }
            let frozen = cx.background_spawn(async { unisic_capture::capture_monitors() }).await;
            let _ = cx.update(|_, cx| {
                let done = move |picked, cx: &mut App| {
                    if hide {
                        let _ = owner.update(cx, |_, window, cx| {
                            cx.set_global(HiddenForCapture(false));
                            window.set_input_region(None);
                            window.refresh();
                        });
                    }
                    cx.spawn(async move |cx| keep(this, history, picked, cx).await).detach()
                };
                match frozen {
                    Ok(monitors) => scroll::open(monitors, Some(owner.window_id()), cx, done),
                    Err(e) => done(Err(e.to_string()), cx),
                }
            });
        })
        .detach();
    }

    /// A region is every monitor frozen, then picked from on the overlays.
    fn shoot(&mut self, shot: Shot, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let options = options(cx);
        let last = match (&shot, &options.last_region) {
            (Shot::Last, None) => {
                self.error = Some("No region to re-capture yet - take a region screenshot first".into());
                return cx.notify();
            }
            (Shot::Last, Some(last)) => Some(last.clone()),
            _ => None,
        };
        self.busy = true;
        // The last capture's card would be in this one.
        card::dismiss(cx);
        let owner = window.window_handle().window_id();
        let history = self.history.clone();
        cx.spawn_in(window, async move |this, cx| {
            // AppContext::withDelay: a line of text once a second, not a surface of its
            // own, which would be in the shot.
            for left in (1..=options.delay_secs).rev() {
                let _ = this.update(cx, |this, cx| {
                    this.countdown = Some(left);
                    cx.notify();
                });
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
            // AppContext::hideOwnWindowForCapture: hide for a full screen shot, and only while
            // this window has focus, which says it is on screen and not minimized.
            // gpui has no hide on Wayland, so the transparent client-decorated window draws
            // nothing instead. Not for Window: a window that draws nothing is still the
            // active one; unisic-capture picks the one under ours instead.
            let hide = cx
                .update(|window, cx| {
                    let hide = options.hide_window && shot != Shot::Now(Target::ActiveWindow) && window.is_window_active();
                    if hide {
                        cx.set_global(HiddenForCapture(true));
                        window.refresh();
                    }
                    hide
                })
                .unwrap_or(false);
            let _ = this.update(cx, |this, cx| {
                this.countdown = None;
                cx.notify();
            });
            if hide {
                // kSelfHideSettleMs: let the compositor show a frame without us.
                cx.background_executor().timer(Duration::from_millis(180)).await;
            }
            // Through the window, not the page: the page may be gone by now, the window must come back.
            let unhide = |cx: &mut AsyncWindowContext| {
                let _ = cx.update(|window, cx| {
                    cx.set_global(HiddenForCapture(false));
                    window.refresh();
                });
            };
            let cursor = options.cursor;
            let shot = match (shot, last) {
                (Shot::Now(target), _) => cx.background_spawn(async move { unisic_capture::capture_with(target, cursor).map_err(|e| e.to_string()) }),
                (Shot::Last, Some((screen, rect))) => cx.background_spawn(async move { recapture(&screen, rect) }),
                _ => {
                    let frozen = cx.background_spawn(async { region::freeze() }).await;
                    if hide {
                        unhide(cx);
                    }
                    match frozen {
                        Err(e) => keep(this, history, Err(e.to_string()), cx).await,
                        Ok(monitors) => {
                            let _ = cx.update(|_, cx| {
                                region::open(monitors, Some(owner), cx, move |picked, cx| {
                                    cx.spawn(async move |cx| keep(this, history, picked, cx).await).detach()
                                })
                            });
                        }
                    }
                    return;
                }
            }
            .await;
            if hide {
                unhide(cx);
            }
            keep(this, history, shot.map(Some), cx).await;
        })
        .detach();
    }
}

/// Runs the after-capture steps on a shot, or shows why it failed. `None` was
/// cancelled and only frees the page for the next one.
async fn keep(
    this: WeakEntity<CapturePage>,
    history: Entity<Vec<Entry>>,
    shot: Result<Option<Image>, String>,
    cx: &mut impl AppContext,
) {
    let problem = match shot {
        Ok(Some(image)) => Some(after::finish(image, &history, cx).await),
        Ok(None) => None,
        Err(e) => Some(Some(e)),
    };
    let _ = this.update(cx, |this, cx| {
        this.busy = false;
        if let Some(problem) = problem {
            this.error = problem.map(Into::into);
        }
        cx.notify();
    });
}

// (etykieta, podpis, czy to czesc kroku powyzej)
const STEPS: [(&str, &str, bool); 5] = [
    ("Save to disk automatically", "/home/user/Pictures/Unisic", false),
    ("Copy image to clipboard", "Ready to paste anywhere", false),
    ("Upload to the server", "To catbox.moe", false),
    ("Copy link to clipboard", "When the upload finishes", true),
    ("Open the editor", "Annotate and share from there", false),
];

// (nazwa, opis, plakietka)
const RECENT: [(&str, &str, &str); 4] = [
    ("Unisic_2025-06-12_14-12-03.png", "Just now · 1920×1080", "Uploaded"),
    ("Unisic_2025-06-12_13-58-47.png", "14 min ago · 1280×720", ""),
    ("Unisic_2025-06-12_10-22-15.png", "4 h ago · 2560×1440", ""),
    ("Unisic_2025-06-11_18-30-20.png", "Yesterday · 840×560", ""),
];

/// RecentStrip's delegate texts for one history entry.
fn recent_item(e: &Entry, now: &label::Zoned) -> Recent {
    let ext = e.file.extension().unwrap_or_default().to_string_lossy();
    let (badge, video) = match e.kind.as_str() {
        "image" => ("".into(), false),
        "gif" => ("GIF".into(), true),
        _ => (ext.to_uppercase().into(), true),
    };
    // Dimensions only for a still: a recording's would need a demux.
    let size = if video { label::size_text(e.size) } else { format!("{}×{}", e.width, e.height) };
    Recent {
        name: e.file.file_name().unwrap_or_default().to_string_lossy().into_owned().into(),
        meta: [label::ago(e.time, now), size].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
        badge,
        video,
        thumb: e.thumb.as_deref().map(Into::into),
    }
}

impl Render for CapturePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(shot) = self.dev_shot.take() {
            cx.defer_in(window, |this, window, cx| if scroll::dev_mode() { this.scroll(window, cx) } else { this.shoot(shot, window, cx) });
        }
        let options = options(cx);
        let (page_w, page_h) = page_size(window);
        let w = (page_w - INSPECTOR_W - 2. * 40.).max(0.);
        // Kafle po 130 px i 12 px odstepu; w rzedzie tylko liczba, ktora dzieli cztery, jak w QML.
        let fits = ((w + 12.) / (130. + 12.)).floor();
        let per_row: f32 = if fits >= 4. { 4. } else if fits >= 2. { 2. } else { 1. };
        let card_w = ((w - (per_row - 1.) * 12.) / per_row).floor();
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
                    .child(page_title("Capture"))
                    .child(match (&self.error, self.countdown) {
                        (_, Some(left)) => txt(13.).text_color(rgb(TEXT_PRIMARY)).child(format!("Capture in {left}…")),
                        (None, _) => txt(13.).text_color(TEXT_SECONDARY).child(
                            "Screenshots open in the editor, where you annotate, then save, copy or upload.",
                        ),
                        (Some(note), _) => txt(13.).text_color(rgb(DANGER)).child(note.clone()),
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(header_button("openImage", "Open image", "line-image", ""))
                    .child(header_button("paste", "Paste", "line-clipboard", "Ctrl V")),
            );

        let one_screen = options.fullscreen_scope == "screen";
        let shots: [(&str, Art, &str, &str, &[&str]); 4] = [
            ("fullScreen", Art::FullScreen, "Full screen", if one_screen { "The monitor under the cursor" } else { "Every monitor at once" }, &["Meta", "Shift", "1"]),
            ("region", Art::Region, "Region", "Select, then annotate live", &["Meta", "Shift", "2"]),
            ("window", Art::Window, "Window", "The active window, frame included", &["Meta", "Shift", "3"]),
            ("scroll", Art::Scroll, "Scrolling", "A long page, stitched as it scrolls", &[]),
        ];
        let scroll_ok = self.scroll_ok;
        let shots = shots.map(|(id, art, title, sub, hotkey)| {
            let enabled = id != "scroll" || scroll_ok;
            let t = SourceTile { title, sub: sub.into(), hotkey, bindable: true, sub_lines: 2, enabled };
            let tile =
                source_tile(id, t, move |_k| div().size_full().child(tile_art(art, false).size_full()), card_w, COMPACT);
            let shot = match id {
                "fullScreen" => Shot::Now(if one_screen { Target::ActiveScreen } else { Target::FullScreen }),
                "window" => Shot::Now(Target::ActiveWindow),
                "region" => Shot::Region,
                "scroll" if enabled => {
                    return tile.on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.scroll(window, cx)));
                }
                _ => return tile,
            };
            tile.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.shoot(shot.clone(), window, cx)))
        });

        let more: [(&str, &str, &str, &str, &[&str]); 4] = [
            ("copyText", "line-text-scan", "Copy text", "OCR from a region", &["Meta", "Shift", "T"]),
            ("measure", "line-ruler", "Measure", "Distances and angles", &[]),
            ("recordGif", "line-film", "Record GIF", "Region, up to 30 s", &["Meta", "Shift", "G"]),
            ("recordVideo", "line-record", "Record video", "Region, MP4", &["Meta", "Shift", "R"]),
        ];
        let more = more.map(|(id, icon, title, sub, hotkey)| {
            let t = Tile { icon, icon_color: rgb(ACCENT), title, sub: sub.into(), hotkey, enabled: true };
            action_tile(id, t, card_w, COMPACT, window)
        });

        let history = self.history.read(cx);
        let recent: Vec<Recent> = if history.is_empty() && !SHOW_EMPTY {
            RECENT
                .into_iter()
                .map(|(name, meta, badge)| Recent {
                    name: name.into(),
                    meta: meta.into(),
                    badge: badge.into(),
                    video: false,
                    thumb: None,
                })
                .collect()
        } else {
            let now = label::Zoned::now();
            history.iter().map(|e| recent_item(e, &now)).collect()
        };
        let col = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(header)
            .child(section("Screenshot", div().flex().flex_wrap().gap(px(12.)).children(shots)))
            .child(section("More ways to capture", div().flex().flex_wrap().gap(px(12.)).children(more)))
            .child(recent_strip(
                "captureRecentGrid",
                "Recent",
                "Recent captures",
                "Your captures will show up here.",
                &recent,
                w,
                page_h - 2. * 20. - self.strip_top[0],
                qt_line(window),
            ));
        // watch_tops mierzy dzieci podanej kolumny, wiec ta siedzi w kolumnie main_column.
        let main = main_column("capture-main", [watch_tops(col, cx, [3], |p: &mut Self| &mut p.strip_top)]);

        let mut number = 0;
        // Kolejnosc jak AppContext::finishCapture: zapis, schowek, upload, link, edytor.
        let save_folder = options.folder.clone().or_else(unisic_capture::default_folder);
        let steps = [options.save, options.copy, options.upload, options.copy_link, options.open_editor];
        let step_rows = STEPS.iter().enumerate().map(|(i, &(label, sub, part))| {
            let on = steps[i];
            // Wiersz-czesc czeka na krok tuz nad nim i nie dostaje numeru.
            let enabled = !part || steps[i - 1];
            if !part {
                number += 1;
            }
            let marker = if part {
                div().w(px(24.)).flex_none().pl(px(7.)).child(step_marker(on, 10., None))
            } else {
                step_marker(on, 24., Some(number))
            };
            let sub_text = txt(12.).text_color(TEXT_SECONDARY).overflow_hidden().whitespace_nowrap();
            // Folder zapisu zachowuje oba konce sciezki.
            let sub_text = if i == 0 { sub_text.text_ellipsis_middle() } else { sub_text.text_ellipsis() };
            let sub: SharedString = match (i, &save_folder) {
                (0, Some(folder)) => folder.to_string_lossy().into_owned().into(),
                _ => sub.into(),
            };
            let name: SharedString = if part { label.into() } else { format!("Step {number}, {label}").into() };
            let switch = if enabled {
                mini_switch(("step", i), on).aria_label(name).on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    let o = &mut cx.default_global::<CaptureOptions>().0;
                    let step = [&mut o.save, &mut o.copy, &mut o.upload, &mut o.copy_link, &mut o.open_editor];
                    *step.into_iter().nth(i).unwrap() ^= true;
                }))
            } else {
                mini_switch_inert(("step", i), on).aria_label(name)
            };
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .py(px(6.))
                .when(!enabled, |d| disabled(d, 0.5))
                .child(marker)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(field_label(label))
                        .child(sub_text.child(sub)),
                )
                .child(switch)
        });

        let after = inspector_section(COMPACT, true)
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        txt(14.)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child("After capture"),
                    )
                    .child(
                        txt(12.)
                            .text_color(TEXT_SECONDARY)
                            .child("Runs top to bottom after every screenshot."),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .absolute()
                            .left(px(11.))
                            .top(px(22.))
                            .bottom(px(22.))
                            .w(px(2.))
                            .bg(alpha(ACCENT, 0.16)),
                    )
                    .children(step_rows),
            );

        let capture = inspector_section(COMPACT, false)
            .child(section_label("Capture"))
            .child(labeled(
                "Delay",
                segmented(
                    "delay",
                    &["Off", "3 s", "5 s", "10 s"],
                    DELAYS.iter().position(|&d| d == options.delay_secs),
                    cx.listener(|_, ix: &usize, _, cx| cx.default_global::<CaptureOptions>().0.delay_secs = DELAYS[*ix]),
                )
                .aria_label("Delay"),
            ))
            .child(inspector_row(
                "Include mouse cursor",
                "",
                mini_switch("cursor", options.cursor).aria_label("Include mouse cursor").on_click(cx.listener(
                    |_, _: &ClickEvent, _, cx| cx.default_global::<CaptureOptions>().0.cursor ^= true,
                )),
            ))
            // Wylaczone, dopoki nie ma zapamietanego regionu (domyslnie pusty).
            .child(
                div()
                    .id("repeat-region")
                    .h(px(38.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(11.))
                    .pr(px(11.))
                    .rounded(px(8.))
                    .bg(rgb(PRIMARY))
                    .border_1()
                    .border_color(alpha(ACCENT, 0.12))
                    .map(|d| {
                        if options.last_region.is_none() {
                            return d.opacity(0.5);
                        }
                        d.cursor_pointer()
                            .hover(|s| s.bg(rgb(SURFACE_TOP)))
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.shoot(Shot::Last, window, cx)))
                    })
                    .child(icon("line-repeat", 16.).text_color(rgb(ACCENT)))
                    .child(field_label("Repeat last region").min_w_0().truncate()),
            );

        let (name, kind) = (DESTINATIONS[self.destination], DESTINATION_KINDS[self.destination]);
        let upload = inspector_section(COMPACT, false)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_label("Upload to"))
                    .child(link("manage", "Manage")),
            )
            .child(
                // Lico narysowane na combo, jak w QML: kolor okna, nie karty.
                combo_box("destination", DESTINATIONS, self.destination)
                    .face(alpha(ACCENT, 0.12), alpha(ACCENT, 0.5), move |hover| {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .pl(px(11.))
                            .pr(px(11.))
                            .rounded(px(7.))
                            .bg(mix(rgb(PRIMARY), rgb(SURFACE_TOP), hover))
                            .child(
                                div()
                                    .size(px(28.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(7.))
                                    .bg(rgb(SECONDARY))
                                    .child(icon("line-upload", 16.).text_color(rgb(ACCENT))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(field_label(name).truncate())
                                    .child(txt(12.).text_color(TEXT_SECONDARY).truncate().child(kind)),
                            )
                            .child(icon("line-chevron-down", 16.).text_color(TEXT_SECONDARY))
                    })
                    .on_select(assign(cx, |s| &mut s.destination))
                    .w_full()
                    .h(px(48.))
                    .p_0()
                    .rounded(px(8.)),
            );

        let status = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(20.))
            .pt(px(10.))
            .pb(px(10.))
            .border_t_1()
            .border_color(alpha(ACCENT, 0.10))
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(alpha(SUCCESS, 0.14))
                    .child(div().size(px(8.)).rounded_full().bg(rgb(SUCCESS))),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        txt(12.)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child("Ready on Wayland"),
                    )
                    .child(
                        txt(11.)
                            .font_family(FONT_MONO)
                            .text_color(TEXT_SECONDARY)
                            .truncate()
                            .child("KWin ScreenShot2 · PipeWire"),
                    ),
            );

        page(
            main,
            inspector("capture-aside")
                .aria_label("Capture options")
                .child(after)
                .child(inspector_divider())
                .child(capture)
                .child(inspector_divider())
                .child(upload)
                // Spycha linie statusu na dol wysokiej kolumny.
                .child(div().flex_1())
                .child(status),
        )
    }
}

fn step_marker(on: bool, side: f32, number: Option<usize>) -> Div {
    div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(if on { ACCENT } else { SURFACE }))
        .when(!on, |d| d.border(px(1.5)).border_color(rgb(TERTIARY)))
        .when_some(number, |d, n| {
            d.child(
                txt(11.)
                    .font_family(FONT_MONO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on { rgb(TEXT_ON_ACCENT) } else { TEXT_SECONDARY })
                    .child(n.to_string()),
            )
        })
}

#[derive(Clone, Copy)]
pub enum Art {
    FullScreen,
    Region,
    Window,
    Scroll,
}

/// Scena 220x132 z TileArt.qml, pomniejszona i wysrodkowana jak Loader w SourceTile.qml.
/// Przycina ja overflow_hidden rodzica, prostokatnie jak clip w QML.
pub fn tile_art(art: Art, rec: bool) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let k = (w / 220.).min(h / 132.).min(1.);
            let pen = Pen {
                k,
                x: f32::from(bounds.origin.x) + (w - 220. * k) / 2.,
                y: f32::from(bounds.origin.y) + (h - 132. * k) / 2.,
            };
            pen.paint(art, rec, window, cx);
        },
    )
}

struct Pen {
    k: f32,
    x: f32,
    y: f32,
}

impl Pen {
    fn paint(&self, art: Art, rec: bool, window: &mut Window, cx: &mut App) {
        let accent = rgb(ACCENT);
        let secondary = rgb(SECONDARY);
        let tertiary = rgb(TERTIARY);
        match art {
            Art::FullScreen => {
                self.framed(window, [20., 28., 104., 66.], 4., 1.5, alpha(ACCENT, 0.16), accent);
                self.rect(window, [30., 38., 40., 5.], 2.5, alpha(ACCENT, 0.5));
                self.rect(window, [30., 50., 84., 34.], 3., tertiary);
                // Drugi monitor przygasa przy nagrywaniu; Item.opacity mnozy kazdy element osobno.
                let o = if rec { 0.4 } else { 1. };
                self.framed(window, [134., 38., 68., 48.], 4., 1.5, alpha(ACCENT, 0.16 * o), alpha(ACCENT, o));
                self.rect(window, [142., 46., 52., 30.], 3., alpha(TERTIARY, o));
                self.rect(window, [166.75, 84.75, 2.5, 22.5], 1.25, alpha(TERTIARY, o));
                self.rect(window, [154.75, 104.75, 26.5, 2.5], 1.25, alpha(TERTIARY, o));
                self.rect(window, [70.75, 92.75, 2.5, 14.5], 1.25, tertiary);
                self.rect(window, [56.75, 104.75, 30.5, 2.5], 1.25, tertiary);
                if rec {
                    self.rec_badge(window, cx, 20., 7.);
                }
            }
            Art::Region => {
                self.rect(window, [14., 14., 96., 64.], 4., secondary);
                self.rect(window, [96., 40., 110., 80.], 4., secondary);
                self.rect(window, [108., 54., 60., 5.], 2.5, tertiary);
                self.rect(window, [108., 66., 86., 40.], 3., tertiary);
                let dim = alpha(BACKGROUND_DEEP, 0.62);
                for r in [
                    [-2000., -2000., 4220., 2030.],
                    [-2000., 94., 4220., 2038.],
                    [-2000., 30., 2058., 64.],
                    [166., 30., 2054., 64.],
                ] {
                    self.rect(window, r, 0., dim);
                }
                for r in region_dashes() {
                    self.rect(window, r, 0., accent);
                }
                for (x, y) in [(55., 27.), (163., 27.), (55., 91.), (163., 91.)] {
                    self.framed(window, [x, y, 6., 6.], 0., 1.5, rgb(TEXT_PRIMARY), accent);
                }
                if rec {
                    self.rec_badge(window, cx, 58., 7.);
                } else {
                    let size_box = [84., 102., 56., 16.];
                    self.rect(window, size_box, 4., accent);
                    let line = self.shape(window, "1280×720", rgb(TEXT_ON_ACCENT));
                    let w = f32::from(line.width) / self.k;
                    self.text(window, cx, &line, 84. + (56. - w) / 2., 102. + 1.5);
                }
            }
            Art::Window => {
                let o = if rec { 0.3 } else { 0.55 };
                self.rect(window, [18., 16., 100., 70.], 5., alpha(SECONDARY, o));
                self.rect(window, [128., 62., 76., 56.], 5., alpha(SECONDARY, o));
                self.framed(window, [58., 34., 110., 78.], 6., 2., secondary, accent);
                self.rect(window, [58., 49.5, 110., 1.], 0., alpha(ACCENT, 0.4));
                self.rect(window, [65.5, 39.5, 5., 5.], 2.5, accent);
                self.rect(window, [74.5, 39.5, 5., 5.], 2.5, alpha(ACCENT, 0.5));
                self.rect(window, [68., 60., 54., 5.], 2.5, tertiary);
                self.rect(window, [68., 72., 90., 30.], 3., tertiary);
                if rec {
                    self.rec_badge(window, cx, 58., 12.);
                }
            }
            Art::Scroll => {
                self.rect(window, [70., -10., 80., 160.], 4., secondary);
                for (r, radius) in [
                    ([80., 4., 44., 5.], 2.5),
                    ([80., 16., 60., 22.], 3.),
                    ([80., 46., 52., 5.], 2.5),
                    ([80., 58., 60., 22.], 3.),
                    ([80., 88., 40., 5.], 2.5),
                    ([80., 100., 60., 22.], 3.),
                ] {
                    self.rect(window, r, radius, tertiary);
                }
                self.framed(window, [64., 40., 92., 50.], 3., 1.5, alpha(ACCENT, 0.14), accent);
                self.rect(window, [175.125, 35.125, 1.75, 59.75], 0.875, accent);
                // Grot: dwa paski 11.75x1.75 obrocone o +-53.13 st. wokol (173, 90) i (179, 90).
                self.stroke(window, [(170., 86.), (176., 94.), (182., 86.)], 1.75, accent);
            }
        }
    }

    fn pt(&self, (x, y): (f32, f32)) -> Point<Pixels> {
        point(px(self.x + x * self.k), px(self.y + y * self.k))
    }

    fn bounds(&self, [x, y, w, h]: [f32; 4]) -> Bounds<Pixels> {
        Bounds::new(self.pt((x, y)), size(px(w * self.k), px(h * self.k)))
    }

    /// Box z TileArt.qml.
    fn rect(&self, window: &mut Window, r: [f32; 4], radius: f32, color: Rgba) {
        window.paint_quad(fill(self.bounds(r), color).corner_radii(px(radius * self.k)));
    }

    /// Framed z TileArt.qml: obrys wysrodkowany na krawedzi prostokata.
    fn framed(&self, window: &mut Window, [x, y, w, h]: [f32; 4], rx: f32, stroke: f32, inner: Rgba, border: Rgba) {
        let s = stroke / 2.;
        let radius = if rx > 0. { rx + s } else { 0. };
        window.paint_quad(quad(
            self.bounds([x - s, y - s, w + stroke, h + stroke]),
            px(radius * self.k),
            inner,
            px(stroke * self.k),
            border,
            BorderStyle::Solid,
        ));
    }

    fn stroke(&self, window: &mut Window, pts: [(f32, f32); 3], width: f32, color: Rgba) {
        let w = width * self.k;
        let mut path = PathBuilder::stroke(px(w)).with_style(PathStyle::Stroke(StrokeOptions {
            line_width: w,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        }));
        path.move_to(self.pt(pts[0]));
        for p in &pts[1..] {
            path.line_to(self.pt(*p));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }

    /// Napisy sceny: 9 px DemiBold monospace, skalowane razem z nia.
    fn shape(&self, window: &Window, text: &'static str, color: Rgba) -> ShapedLine {
        let font = Font { weight: FontWeight::SEMIBOLD, ..gpui::font(FONT_MONO) };
        let run = TextRun {
            len: text.len(),
            font,
            color: color.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(text.into(), px(9. * self.k), &[run], None)
    }

    // 13 px to wysokosc Text 9 px w Qt.
    fn text(&self, window: &mut Window, cx: &mut App, line: &ShapedLine, x: f32, y: f32) {
        let _ = line.paint(self.pt((x, y)), px(13. * self.k), TextAlign::Left, None, window, cx);
    }

    /// RecBadge z TileArt.qml.
    fn rec_badge(&self, window: &mut Window, cx: &mut App, x: f32, y: f32) {
        let line = self.shape(window, "00:12", rgb(REC_BADGE_TEXT));
        let w = f32::from(line.width) / self.k;
        self.rect(window, [x, y, 6. + 4. + w + 12., 16.], 8., REC_BADGE_BG);
        self.rect(window, [x + 6., y + 5., 6., 6.], 3., rgb(REC_DOT));
        self.text(window, cx, &line, x + 16., y + 1.5);
    }
}

/// Przerywana ramka zaznaczenia z RegionArt: kreska 5, przerwa 4, liczone dalej przez narozniki.
fn region_dashes() -> Vec<[f32; 4]> {
    let edges = [
        (58., 30., 1., 0., 108.),
        (166., 30., 0., 1., 64.),
        (166., 94., -1., 0., 108.),
        (58., 94., 0., -1., 64.),
    ];
    let mut out = Vec::new();
    let mut s0: f32 = 0.;
    for (ex, ey, dx, dy, len) in edges {
        let mut k = (s0 / 9.).floor();
        while k * 9. < s0 + len {
            let a = (k * 9.).max(s0) - s0;
            let b = (k * 9. + 5.).min(s0 + len) - s0;
            k += 1.;
            if b <= a {
                continue;
            }
            let (x1, y1, x2, y2) = (ex + dx * a, ey + dy * a, ex + dx * b, ey + dy * b);
            out.push(if dy == 0. {
                [x1.min(x2), y1 - 0.75, (x2 - x1).abs(), 1.5]
            } else {
                [x1 - 0.75, y1.min(y2), 1.5, (y2 - y1).abs()]
            });
        }
        s0 += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_is_cropped_in_the_screens_logical_pixels() {
        // A 2x screen: 200x100 logical, 400x200 pixels, each pixel its own colour.
        let image = Image::from_fn(400, 200, |x, y| unisic_capture::image::Rgba([x as u8, y as u8, 0, 255]));
        let monitor = unisic_capture::Monitor { name: "A".into(), geometry: [1920, 0, 200, 100], image };
        let crop = crop_logical(&monitor, [10, 20, 30, 40]).unwrap();
        assert_eq!(crop.dimensions(), (60, 80));
        assert_eq!(crop.get_pixel(0, 0).0, [20, 40, 0, 255]);
        // Past the edge is cut off, wholly outside is an error.
        assert_eq!(crop_logical(&monitor, [190, 90, 50, 50]).unwrap().dimensions(), (20, 20));
        assert!(crop_logical(&monitor, [200, 0, 50, 50]).is_err());
    }

    #[test]
    fn dashes_run_on_through_corners() {
        let d = region_dashes();
        assert_eq!(d[0], [58., 29.25, 5., 1.5]);
        // Kreska zaczeta 1 px przed prawym dolnym naroznikiem konczy sie na dolnej krawedzi.
        assert!(d.contains(&[165.25, 93., 1.5, 1.]) && d.contains(&[162., 93.25, 4., 1.5]));
    }
}
