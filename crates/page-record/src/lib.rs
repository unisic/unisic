// Strona Record wg unisic/qml/pages/RecordPage.qml: zrodla po lewej, opcje w inspektorze.
// Geometria zawsze z galezi `compact` QML, jak na Capture.
const COMPACT: bool = true;

mod border;
pub mod cli;
pub mod replay;
pub mod session;
pub mod trim;

use page_capture::{Art, recent_item, tile_art};
use unisic_kit::{kit::*, theme::*};
use gpui::{ClickEvent, Context, Div, Entity, FontWeight, SharedString, Stateful, Window, div, prelude::*, px, rgb};
use std::time::Duration;
use session::{Kind, Request};
use unisic_record::{
    Options, Output, Phase,
    audio::{self, AppEntry, Audio},
    source::Backend,
};

const FPS_VALUES: [u32; 4] = [15, 30, 45, 60];

/// The number a combo entry starts with: "30 s", "50%".
fn leading_number(entry: &str) -> u32 {
    entry.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0)
}

/// UNISIC_GPUI_RECORD="gif|video:screen|region|window[:seconds[:source]]" starts that
/// recording when the page opens; the seconds replace the page's duration limit.
/// UNISIC_GPUI_TRIM="<file>" opens that recording in the trim window at start, and
/// UNISIC_GPUI_TRIM_DO="seek:1,s,delete,save,state,..." then drives it, a step every 400 ms.
pub fn dev_trim(cx: &mut gpui::App) {
    if let Some(path) = std::env::var_os("UNISIC_GPUI_TRIM") {
        trim::open(path.into(), cx, |e, _| eprintln!("unisic-gpui: {e}"));
    }
    replay::dev(cx);
}

fn dev_request() -> Option<(bool, Kind, Option<u32>, Backend)> {
    let spec = std::env::var("UNISIC_GPUI_RECORD").ok()?;
    let parsed = (|| {
        let mut parts = spec.split(':');
        let gif = match parts.next()? {
            "gif" => true,
            "video" => false,
            _ => return None,
        };
        let kind = match parts.next()? {
            "screen" => Kind::Screen,
            "region" => Kind::Region,
            "window" => Kind::Window,
            _ => return None,
        };
        let secs = parts.next().map(|s| s.parse().ok()).unwrap_or(Some(0))?;
        let backend = parts.next().map_or(Some(Backend::Auto), Backend::parse)?;
        Some((gif, kind, (secs > 0).then_some(secs), backend))
    })();
    if parsed.is_none() {
        eprintln!("UNISIC_GPUI_RECORD: want gif|video:screen|region|window[:seconds[:source]], got {spec:?}");
    }
    parsed
}

const FPS: [&str; 4] = ["15 FPS", "30 FPS", "45 FPS", "60 FPS"];
// The UComboBox and UValueCombo lists of RecordPage.qml.
const GIF_QUALITY: &[&str] = &["Fast / small", "Balanced", "Best"];
const GIF_MAX: &[&str] = &["0 s", "5 s", "10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s"];
const VIDEO_QUALITY: &[&str] = &["25%", "40%", "50%", "60%", "75%", "90%", "100%"];
const VIDEO_MAX: &[&str] = &["0 s", "10 s", "30 s", "60 s", "120 s", "300 s", "600 s", "1800 s", "3600 s"];
const REPLAY: &[&str] = &["10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s", "1800 s", "3600 s"];

const GIF_TIPS: [&str; 4] = [
    "GIF has no audio track. For a clip with sound, switch to Video mode and record an MP4 or WebM instead.",
    "File size grows quickly with area, frame rate and duration. A small region at 15-30 FPS usually looks great and stays easy to share.",
    "Every recording is converted in two passes (a color palette first, then the frames), so colors stay crisp - the trade-off is a short encode after you stop.",
    "Instant replay always saves a video, never a GIF - its length and audio options live in Video mode.",
];

pub struct RecordPage {
    // The capture history, newest first; Recent shows its recordings of the mode's kind.
    history: Entity<Vec<unisic_history::Entry>>,
    // QML trzyma tryb w App.settings.recordPageMode, bo Loader niszczy strone; tu tylko stan widoku.
    mode: usize,
    format: usize,
    video_fps: usize,
    gif_fps: usize,
    cursor: bool,
    system_audio: bool,
    mic: bool,
    tracks: bool,
    /// Settings::recordAppAudioApps: the ticked applications, by binary.
    apps: Vec<String>,
    /// UAppAudioPicker's `seen`: in first-seen order; streams 0 is one gone quiet.
    seen: Vec<AppEntry>,
    app_audio: bool,
    gif_quality: usize,
    gif_max: usize,
    video_quality: usize,
    video_max: usize,
    strip_top: [f32; 1],
    /// What the last recording ended with: the saved file, or why there is none.
    note: Option<Result<SharedString, SharedString>>,
    dev: Option<(bool, Kind, Option<u32>, Backend)>,
}

impl RecordPage {
    pub fn new(history: Entity<Vec<unisic_history::Entry>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        let session = session::session(cx);
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        let replay = replay::replay(cx);
        cx.observe(&replay, |_, _, cx| cx.notify()).detach();
        // UAppAudioPicker: the list refreshes every 3 s while the picker shows (Video mode).
        let app_audio = audio::app_list_available();
        if app_audio {
            cx.spawn(async move |page, cx| {
                while let Ok(video) = page.read_with(cx, |page, _| page.mode == 0) {
                    if video {
                        let live = cx.background_spawn(async { audio::applications(&audio::app_streams(&audio::nodes())) }).await;
                        let merged = page.update(cx, |page, cx| {
                            if merge_apps(&mut page.seen, live) {
                                cx.notify();
                            }
                        });
                        if merged.is_err() {
                            break;
                        }
                    }
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                }
            })
            .detach();
        }
        // Domyslne wartosci z unisic/src/Settings.h: mp4, 30 i 15 FPS, wszystkie przelaczniki wylaczone.
        Self {
            history,
            mode: 0,
            format: 0,
            video_fps: 1,
            gif_fps: 0,
            cursor: false,
            system_audio: false,
            mic: false,
            tracks: false,
            apps: Vec::new(),
            seen: Vec::new(),
            app_audio,
            gif_quality: 2,
            gif_max: 4,
            video_quality: 2,
            video_max: 0,
            strip_top: [0.],
            note: None,
            dev: dev_request(),
        }
    }

    /// The inspector's choices as the recorder takes them.
    fn options(&self) -> Options {
        Options {
            gif_fps: FPS_VALUES[self.gif_fps],
            gif_quality: self.gif_quality as u32,
            gif_max_secs: leading_number(GIF_MAX[self.gif_max]),
            video_fps: FPS_VALUES[self.video_fps],
            video_format: if self.format == 1 { Output::WebM } else { Output::Mp4 },
            video_quality_percent: leading_number(VIDEO_QUALITY[self.video_quality]),
            video_max_secs: leading_number(VIDEO_MAX[self.video_max]),
            include_cursor: self.cursor,
            audio: Audio {
                system: self.system_audio,
                microphone: self.mic,
                // shortcut: the default input; Settings > Recording picks the microphone, fill it from the settings crate.
                mic_source: String::new(),
                apps: self.apps.clone(),
                separate_tracks: self.tracks,
            },
            // shortcut: the pointer highlight, the keystroke badge and the countdown are switched in Settings > Recording; fill them from the settings crate.
            ..Options::default()
        }
    }

    fn record(&mut self, kind: Kind, limit: Option<u32>, backend: Backend, window: &mut Window, cx: &mut Context<Self>) {
        let mut options = self.options();
        let output = if self.mode == 1 { Output::Gif } else { options.video_format };
        if let Some(secs) = limit {
            (options.gif_max_secs, options.video_max_secs) = (secs, secs);
        }
        self.note = None;
        let request = Request { kind, output, options, path: None, backend, area: None, screen: None };
        let page = cx.weak_entity();
        session::start(request, Some(window.window_handle()), cx, move |ended, cx| {
            let note = match ended {
                Ok(Some(done)) => {
                    eprintln!(
                        "unisic-gpui: recorded {} {}x{} {} frames {:.2} s {} bytes",
                        done.path.display(),
                        done.width,
                        done.height,
                        done.frames,
                        done.duration.as_secs_f64(),
                        done.bytes
                    );
                    let name = done.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    Some(Ok(match done.note {
                        Some(why) => format!("Saved {name} ({why})."),
                        None => format!("Saved {name}."),
                    }
                    .into()))
                }
                Ok(None) => None,
                Err(e) => {
                    eprintln!("unisic-gpui: recording: {e}");
                    Some(Err(e.into()))
                }
            };
            let _ = page.update(cx, |page, cx| {
                page.note = note;
                cx.notify();
            });
        });
    }

    fn switch_row(
        id: &'static str,
        label: &'static str,
        sub: &'static str,
        on: bool,
        field: fn(&mut Self) -> &mut bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let switch = mini_switch(id, on).aria_label(label).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            let f = field(this);
            *f = !*f;
            cx.notify();
        }));
        inspector_row(label, sub, switch)
    }
}

impl Render for RecordPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((gif, kind, limit, backend)) = self.dev.take() {
            self.mode = gif as usize;
            cx.defer_in(window, move |this, window, cx| this.record(kind, limit, backend, window, cx));
        }
        let gif = self.mode == 1;
        let status = session::status(cx);
        let idle = status.is_none();
        let (page_w, page_h) = page_size(window);
        let w = (page_w - INSPECTOR_W - 2. * 40.).max(0.);
        // Zrodla trzy w rzedzie albo jedno pod drugim, sterowanie zawsze w trzech kolumnach, jak w QML.
        let cell_w = ((w - 2. * 14.) / 3.).floor();
        let card_w = if w >= 3. * 130. + 2. * 14. { cell_w } else { w.floor() };

        let header = div()
            .flex()
            .items_start()
            .gap(px(24.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(page_title(if gif { "GIF recording" } else { "Screen recording" }))
                    .child(match &self.note {
                        Some(Err(why)) => txt(13.).text_color(rgb(DANGER)).child(why.clone()),
                        Some(Ok(saved)) => txt(13.).text_color(TEXT_SECONDARY).child(saved.clone()),
                        None => txt(13.).text_color(TEXT_SECONDARY).child(if gif {
                            "Press Screen or Region to start recording an optimized .gif."
                        } else {
                            "Press Screen, Region or Window to start recording to a video file."
                        }),
                    }),
            )
            .child(
                segmented(
                    "mode",
                    &["Video", "GIF"],
                    Some(self.mode),
                    cx.listener(|this, ix: &usize, _, cx| {
                        // The mode names what the running recording saves; it stays put until that ends.
                        if session::status(cx).is_none() {
                            this.mode = *ix;
                            cx.notify();
                        }
                    }),
                )
                .aria_label("Recording mode")
                .w(px(180.))
                .mt(px(2.)),
            );

        // Kafle stoja w miejscu; tryb zmienia tylko podpis, skrot i to, czy sa wlaczone.
        let sources = [
            (
                "screen",
                Art::FullScreen,
                SourceTile {
                    title: "Screen",
                    sub: (if gif { "Record a whole screen to a GIF" } else { "Record a whole screen to a video" }).into(),
                    hotkey: &[],
                    bindable: true,
                    sub_lines: 2,
                    enabled: idle,
                },
            ),
            (
                "region",
                Art::Region,
                SourceTile {
                    title: "Region",
                    sub: (if gif { "Record a selected region to a GIF" } else { "Record a selected region to a video" }).into(),
                    hotkey: if gif { &["Meta", "Shift", "G"] } else { &["Meta", "Shift", "R"] },
                    bindable: true,
                    sub_lines: 2,
                    enabled: idle,
                },
            ),
            (
                "window",
                Art::Window,
                SourceTile {
                    title: "Window",
                    sub: (if gif { "Unavailable: GIF has no single-window source" } else { "Record a single window to a video" })
                        .into(),
                    hotkey: &[],
                    bindable: !gif,
                    sub_lines: 2,
                    enabled: !gif && idle,
                },
            ),
        ]
        .map(|(id, art, t)| {
            let enabled = t.enabled;
            let tile = source_tile(id, t, move |_k| div().size_full().child(tile_art(art, true).size_full()), card_w, COMPACT);
            let kind = match id {
                "screen" => Kind::Screen,
                "region" => Kind::Region,
                _ => Kind::Window,
            };
            if enabled {
                tile.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.record(kind, None, Backend::Auto, window, cx)))
            } else {
                tile
            }
        });

        // Without a recording pause and stop have nothing to act on, so they are disabled.
        let phase = status.map(|s| s.phase);
        let live = matches!(phase, Some(Phase::Recording | Phase::Paused));
        let paused = phase == Some(Phase::Paused);
        let secs = status.map_or(0, |s| s.elapsed.as_secs());
        let clock = format!("{:02}:{:02}", secs / 60, secs % 60);
        let pause_sub = match phase {
            None | Some(Phase::Done) => "Not recording".to_string(),
            Some(Phase::Starting) => "Starting".into(),
            Some(Phase::Armed) => format!("Starting in {}", session::countdown(cx).max(1)),
            Some(Phase::Recording) => format!("Recording {clock}"),
            Some(Phase::Paused) => format!("Paused at {clock}"),
            Some(Phase::Encoding) => "Saving the file".into(),
        };
        let (replaying, clip_secs, replay_at) = {
            let r = replay::replay(cx);
            let r = r.read(cx);
            (r.active(), r.clip_seconds(), replay::LENGTHS.iter().position(|s| *s == r.seconds).unwrap_or(2))
        };
        let controls = [
            ("pause", if paused { "play" } else { "pause" }, rgb(ACCENT), if paused { "Resume" } else { "Pause" }, pause_sub, live),
            ("stop", "stop", rgb(DANGER), "Stop", "Save the file".to_string(), live),
            // The ring has its own recorder, so this tile is never locked by a recording.
            ("replay", "media-record", rgb(if replaying { REC_DOT } else { ACCENT }), if replaying { "Save replay" } else { "Start replay" }, format!("Last {clip_secs} s, always a video"), true),
        ]
        .map(|(id, icon, icon_color, title, sub, enabled)| {
            let t = Tile { icon, icon_color, title, sub: sub.into(), hotkey: &[], enabled };
            let tile = action_tile(id, t, cell_w, COMPACT, window);
            match id {
                "pause" if enabled => tile.on_click(cx.listener(|_, _: &ClickEvent, _, cx| session::toggle_pause(cx))),
                "stop" if enabled => tile.on_click(cx.listener(|_, _: &ClickEvent, _, cx| session::stop(cx))),
                "replay" => tile.on_click(cx.listener(move |_, _: &ClickEvent, _, cx| if replaying { replay::save(cx) } else { replay::start(cx) })),
                _ => tile,
            }
        });

        // HistoryFilterModel with one kind per mode: recordings in Video mode, GIFs in GIF mode.
        let now = unisic_history::label::Zoned::now();
        let kind = if gif { "gif" } else { "video" };
        let recent: Vec<Recent> = self.history.read(cx).iter().filter(|e| e.kind == kind).map(|e| recent_item(e, &now)).collect();
        let col = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(header)
            .child(section("Source", div().flex().flex_wrap().gap(px(14.)).children(sources)))
            .child(section("While recording", div().flex().gap(px(14.)).children(controls)))
            .child(recent_strip(
                "recordRecentGrid",
                "Recent",
                "Recent recordings",
                if gif { "Your GIFs will show up here." } else { "Your recordings will show up here." },
                &recent,
                w,
                page_h - 2. * 20. - self.strip_top[0],
                qt_line(window),
            ));
        // watch_tops mierzy dzieci podanej kolumny, wiec ta siedzi w kolumnie main_column.
        let main = main_column("record-main", [watch_tops(col, cx, [3], |p: &mut Self| &mut p.strip_top)]);

        // Tryb podmienia cale grupy wierszy, nigdy pojedyncze wiersze w grupie, ktora zostaje.
        let options = inspector_section(COMPACT, true).child(section_label(if gif { "GIF options" } else { "Video options" }));
        let options = if gif {
            options
                .child(labeled(
                    "Frame rate",
                    segmented(
                        "gif-fps",
                        &FPS,
                        Some(self.gif_fps),
                        cx.listener(|this, ix: &usize, _, cx| {
                            this.gif_fps = *ix;
                            cx.notify();
                        }),
                    )
                    .aria_label("Frame rate"),
                ))
                .child(inspector_row("Quality", "", combo_box("gif-quality", GIF_QUALITY, self.gif_quality)
                        .on_select(assign(cx, |s| &mut s.gif_quality))
                        .w(px(150.)).aria_label("Quality")))
                .child(inspector_row(
                    "Maximum duration",
                    "",
                    combo_box("gif-max", GIF_MAX, self.gif_max).on_select(assign(cx, |s| &mut s.gif_max)).w(px(104.)).aria_label("Maximum duration"),
                ))
        } else {
            options
                .child(inspector_row(
                    "Format",
                    "",
                    segmented(
                        "format",
                        &["MP4", "WebM"],
                        Some(self.format),
                        cx.listener(|this, ix: &usize, _, cx| {
                            this.format = *ix;
                            cx.notify();
                        }),
                    )
                    .aria_label("Format")
                    .w(px(140.)),
                ))
                .child(labeled(
                    "Frame rate",
                    segmented(
                        "video-fps",
                        &FPS,
                        Some(self.video_fps),
                        cx.listener(|this, ix: &usize, _, cx| {
                            this.video_fps = *ix;
                            cx.notify();
                        }),
                    )
                    .aria_label("Frame rate"),
                ))
                .child(inspector_row(
                    "Quality",
                    "Higher is sharper and bigger. 50% is the balanced default.",
                    combo_box("video-quality", VIDEO_QUALITY, self.video_quality)
                        .on_select(assign(cx, |s| &mut s.video_quality))
                        .w(px(104.)).aria_label("Quality"),
                ))
                .child(inspector_row(
                    "Maximum duration",
                    "",
                    combo_box("video-max", VIDEO_MAX, self.video_max).on_select(assign(cx, |s| &mut s.video_max)).w(px(104.)).aria_label("Maximum duration"),
                ))
        };
        let options =
            options.child(Self::switch_row("cursor", "Include mouse cursor", "", self.cursor, |s| &mut s.cursor, cx));

        let more = inspector_section(COMPACT, false).child(section_label(if gif { "Good to know" } else { "Audio & replay" }));
        let more = if gif {
            more.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(GIF_TIPS.map(|t| txt(12.).text_color(TEXT_SECONDARY).child(t))),
            )
        } else {
            // A ticked application that has not played since the page opened still needs a chip to untick.
            let quiet = self.apps.iter().filter(|id| !self.seen.iter().any(|e| &e.id == *id));
            let entries: Vec<AppEntry> =
                self.seen.iter().cloned().chain(quiet.map(|id| AppEntry { id: id.clone(), label: id.clone(), icon: String::new(), streams: 0 })).collect();
            let picker = if entries.is_empty() {
                txt(12.).text_color(TEXT_TERTIARY).child(if self.app_audio {
                    "No application is playing audio. Start playback and it appears here."
                } else {
                    "Requires the pw-dump and pw-record helpers."
                })
            } else {
                div().flex().flex_wrap().gap(px(SPACING_S)).children(entries.into_iter().map(|e| {
                    let checked = self.apps.contains(&e.id);
                    let label = if e.streams > 1 { format!("{} ({} streams)", e.label, e.streams) } else { e.label.clone() };
                    let id = e.id.clone();
                    filter_chip(SharedString::from(format!("app-{}", e.id)), label, checked)
                        .when(e.streams == 0, |d| d.opacity(0.6).aria_description("Not playing audio right now"))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            match this.apps.iter().position(|a| *a == id) {
                                Some(at) => drop(this.apps.remove(at)),
                                None => this.apps.push(id.clone()),
                            }
                            cx.notify();
                        }))
                }))
            };
            more.child(Self::switch_row("system-audio", "Record system audio", "", self.system_audio, |s| &mut s.system_audio, cx))
            .child(Self::switch_row("mic", "Record microphone", "", self.mic, |s| &mut s.mic, cx))
            .child(labeled("Application audio only", picker))
            .child(Self::switch_row(
                "tracks",
                "Separate audio tracks",
                "Keeps every source on its own named track for editing, behind a first track with the full mix. Needs two sources or more, otherwise the recording has one track anyway.",
                self.tracks,
                |s| &mut s.tracks,
                cx,
            ))
            .child(inspector_row(
                "Replay length",
                "",
                combo_box("replay", REPLAY, replay_at).on_select(cx.listener(|_, ix: &usize, _, cx| {
                    replay::replay(cx).update(cx, |r, cx| {
                        r.seconds = replay::LENGTHS[*ix];
                        cx.notify();
                    });
                    cx.notify();
                })).w(px(104.)).aria_label("Replay length"),
            ))
        };

        page(
            main,
            inspector("record-aside")
                .aria_label("Recording options")
                .child(options)
                .child(inspector_divider())
                .child(more),
        )
    }
}

/// UAppAudioPicker.merge: chips never reorder or vanish, an application that went quiet
/// stays with no streams and a new one is appended. True when the list changed.
fn merge_apps(seen: &mut Vec<AppEntry>, live: Vec<AppEntry>) -> bool {
    let before = seen.clone();
    for e in seen.iter_mut() {
        match live.iter().find(|l| l.id == e.id) {
            Some(l) => *e = l.clone(),
            None => e.streams = 0,
        }
    }
    for l in live {
        if !seen.iter().any(|e| e.id == l.id) {
            seen.push(l);
        }
    }
    *seen != before
}

/// UFilterChip of the kit, as a toggle.
fn filter_chip(id: SharedString, label: String, checked: bool) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::CheckBox)
        .aria_label(label.clone())
        .aria_toggled(if checked { gpui::Toggled::True } else { gpui::Toggled::False })
        .h(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .px(px(11.))
        .rounded(px(14.))
        .border_1()
        .text_size(px(FONT_S))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .when(checked, |d| d.bg(rgb(ACCENT)).border_color(rgb(ACCENT)).text_color(rgb(TEXT_ON_ACCENT)))
        .when(!checked, |d| d.bg(rgb(SURFACE)).border_color(DIVIDER).text_color(TEXT_SECONDARY).hover(|s| s.bg(rgb(SURFACE_HI))))
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_chips_keep_their_place() {
        let app = |id: &str, streams| AppEntry { id: id.into(), label: id.to_uppercase(), icon: String::new(), streams };
        let mut seen = Vec::new();
        assert!(merge_apps(&mut seen, vec![app("a", 1), app("b", 2)]));
        assert!(!merge_apps(&mut seen, vec![app("b", 2), app("a", 1)]));
        assert!(merge_apps(&mut seen, vec![app("c", 1), app("b", 3)]));
        assert_eq!(seen, [app("a", 0), app("b", 3), app("c", 1)]);
    }
}
