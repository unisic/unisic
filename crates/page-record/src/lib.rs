// Strona Record wg unisic/qml/pages/RecordPage.qml: zrodla po lewej, opcje w inspektorze.
// Geometria zawsze z galezi `compact` QML, jak na Capture.
const COMPACT: bool = true;

mod border;
pub mod cli;
pub mod session;

use page_capture::{Art, tile_art};
use unisic_kit::{kit::*, theme::*};
use gpui::{ClickEvent, Context, Div, Window, div, prelude::*, px, rgb};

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

// (nazwa, opis, plakietka)
const VIDEOS: [(&str, &str, &str); 5] = [
    ("Unisic_2025-06-12_14-05-12.mp4", "Just now · 1920×1080", "MP4"),
    ("Unisic_2025-06-12_13-41-30.mp4", "31 min ago · 1280×720", "MP4"),
    ("Unisic_2025-06-12_09-17-44.webm", "5 h ago · 2560×1440", "WEBM"),
    ("Unisic_2025-06-11_21-02-08.mp4", "Yesterday · 1920×1080", "MP4"),
    ("Unisic_2025-06-11_16-55-19.mp4", "Yesterday · 1366×768", "MP4"),
];

const GIFS: [(&str, &str, &str); 5] = [
    ("Unisic_2025-06-12_14-08-51.gif", "Just now · 640×360", "GIF"),
    ("Unisic_2025-06-12_12-30-02.gif", "1 h ago · 800×450", "GIF"),
    ("Unisic_2025-06-12_11-14-37.gif", "2 h ago · 480×320", "GIF"),
    ("Unisic_2025-06-11_19-48-26.gif", "Yesterday · 720×405", "GIF"),
    ("Unisic_2025-06-10_10-03-55.gif", "10/06/2025 · 600×400", "GIF"),
];

pub struct RecordPage {
    // QML trzyma tryb w App.settings.recordPageMode, bo Loader niszczy strone; tu tylko stan widoku.
    mode: usize,
    format: usize,
    video_fps: usize,
    gif_fps: usize,
    cursor: bool,
    system_audio: bool,
    mic: bool,
    tracks: bool,
    gif_quality: usize,
    gif_max: usize,
    video_quality: usize,
    video_max: usize,
    replay: usize,
    strip_top: [f32; 1],
}

impl RecordPage {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        // Domyslne wartosci z unisic/src/Settings.h: mp4, 30 i 15 FPS, wszystkie przelaczniki wylaczone.
        Self {
            mode: 0,
            format: 0,
            video_fps: 1,
            gif_fps: 0,
            cursor: false,
            system_audio: false,
            mic: false,
            tracks: false,
            gif_quality: 2,
            gif_max: 4,
            video_quality: 2,
            video_max: 0,
            replay: 2,
            strip_top: [0.],
        }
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
        let gif = self.mode == 1;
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
                    .child(txt(13.).text_color(TEXT_SECONDARY).child(if gif {
                        "Press Screen or Region to start recording an optimized .gif."
                    } else {
                        "Press Screen, Region or Window to start recording to a video file."
                    })),
            )
            .child(
                segmented(
                    "mode",
                    &["Video", "GIF"],
                    Some(self.mode),
                    cx.listener(|this, ix: &usize, _, cx| {
                        this.mode = *ix;
                        cx.notify();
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
                    enabled: true,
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
                    enabled: true,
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
                    enabled: !gif,
                },
            ),
        ]
        .map(|(id, art, t)| {
            source_tile(id, t, move |_k| div().size_full().child(tile_art(art, true).size_full()), card_w, COMPACT)
        });

        // Bez nagrywania pauza i stop nie maja czego dotyczyc, wiec sa wylaczone.
        let controls = [
            ("pause", "pause", rgb(ACCENT), "Pause", "Not recording", false),
            ("stop", "stop", rgb(DANGER), "Stop", "Save the file", false),
            ("replay", "media-record", rgb(ACCENT), "Start replay", "Last 30 s, always a video", true),
        ]
        .map(|(id, icon, icon_color, title, sub, enabled)| {
            let t = Tile { icon, icon_color, title, sub: sub.into(), hotkey: &[], enabled };
            action_tile(id, t, cell_w, COMPACT, window)
        });

        let recent = (if gif { GIFS } else { VIDEOS }).map(|(name, meta, badge)| Recent {
            name: name.into(),
            meta: meta.into(),
            badge: badge.into(),
            video: true,
            thumb: None,
        });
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
            more.child(Self::switch_row(
                "system-audio",
                "Record system audio",
                "",
                self.system_audio,
                |s| &mut s.system_audio,
                cx,
            ))
            .child(Self::switch_row("mic", "Record microphone", "", self.mic, |s| &mut s.mic, cx))
            // UAppAudioPicker bez aplikacji grajacych dzwiek: same podpowiedz, bez chipow.
            .child(labeled(
                "Application audio only",
                txt(12.)
                    .text_color(TEXT_TERTIARY)
                    .child("No application is playing audio. Start playback and it appears here."),
            ))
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
                combo_box("replay", REPLAY, self.replay).on_select(assign(cx, |s| &mut s.replay)).w(px(104.)).aria_label("Replay length"),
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
