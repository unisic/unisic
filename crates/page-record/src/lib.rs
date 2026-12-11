// Strona Record wg unisic/qml/pages/RecordPage.qml: zrodla po lewej, opcje w inspektorze.
// Prymitywy wspolne z Capture siedza na dole capture.rs.
use page_capture::{
    Art, Recent, SourceTile, TEXT_SECONDARY, TEXT_TERTIARY, action_tile, aside_section, combo,
    divider, inspector, inspector_row, labeled, main_column, mini_switch, page, page_title,
    recent_strip, section, section_label, segmented, source_tile, txt,
};
use unisic_kit::theme::*;
use gpui::{ClickEvent, Context, Div, Stateful, Window, div, prelude::*, px, rgb, rgba};

// Theme.danger, paleta "unisic".
const DANGER: u32 = 0xFF6B81;

const FPS: [&str; 4] = ["15 FPS", "30 FPS", "45 FPS", "60 FPS"];

const GIF_TIPS: [&str; 4] = [
    "GIF has no audio track. For a clip with sound, switch to Video mode and record an MP4 or WebM instead.",
    "File size grows quickly with area, frame rate and duration. A small region at 15-30 FPS usually looks great and stays easy to share.",
    "Every recording is converted in two passes (a color palette first, then the frames), so colors stay crisp - the trade-off is a short encode after you stop.",
    "Instant replay always saves a video, never a GIF - its length and audio options live in Video mode.",
];

const VIDEOS: [Recent; 5] = [
    Recent { name: "Unisic_2025-06-12_14-05-12.mp4", meta: "Just now · 1920×1080", badge: "MP4", video: true },
    Recent { name: "Unisic_2025-06-12_13-41-30.mp4", meta: "31 min ago · 1280×720", badge: "MP4", video: true },
    Recent { name: "Unisic_2025-06-12_09-17-44.webm", meta: "5 h ago · 2560×1440", badge: "WEBM", video: true },
    Recent { name: "Unisic_2025-06-11_21-02-08.mp4", meta: "Yesterday · 1920×1080", badge: "MP4", video: true },
    Recent { name: "Unisic_2025-06-11_16-55-19.mp4", meta: "Yesterday · 1366×768", badge: "MP4", video: true },
];

const GIFS: [Recent; 5] = [
    Recent { name: "Unisic_2025-06-12_14-08-51.gif", meta: "Just now · 640×360", badge: "GIF", video: true },
    Recent { name: "Unisic_2025-06-12_12-30-02.gif", meta: "1 h ago · 800×450", badge: "GIF", video: true },
    Recent { name: "Unisic_2025-06-12_11-14-37.gif", meta: "2 h ago · 480×320", badge: "GIF", video: true },
    Recent { name: "Unisic_2025-06-11_19-48-26.gif", meta: "Yesterday · 720×405", badge: "GIF", video: true },
    Recent { name: "Unisic_2025-06-10_10-03-55.gif", meta: "10/06/2025 · 600×400", badge: "GIF", video: true },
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
        }
    }

    fn switch(
        id: &'static str,
        on: bool,
        field: fn(&mut Self) -> &mut bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        mini_switch(
            id,
            on,
            true,
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                let f = field(this);
                *f = !*f;
                cx.notify();
            }),
        )
    }
}

impl Render for RecordPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gif = self.mode == 1;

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
                    .child(txt(13.).text_color(rgba(TEXT_SECONDARY)).child(if gif {
                        "Press Screen or Region to start recording an optimized .gif."
                    } else {
                        "Press Screen, Region or Window to start recording to a video file."
                    })),
            )
            .child(
                segmented("mode", &["Video", "GIF"], self.mode, cx, |this: &mut Self, i| this.mode = i)
                    .w(px(180.))
                    .flex_none()
                    .mt(px(2.)),
            );

        // Kafle stoja w miejscu; tryb zmienia tylko podpis, skrot i to, czy sa wlaczone.
        let sources = [
            SourceTile {
                art: Art::FullScreen,
                rec: true,
                title: "Screen",
                sub: if gif { "Record a whole screen to a GIF" } else { "Record a whole screen to a video" },
                hotkey: "",
                bindable: true,
                enabled: true,
            },
            SourceTile {
                art: Art::Region,
                rec: true,
                title: "Region",
                sub: if gif { "Record a selected region to a GIF" } else { "Record a selected region to a video" },
                hotkey: if gif { "Meta+Shift+G" } else { "Meta+Shift+R" },
                bindable: true,
                enabled: true,
            },
            SourceTile {
                art: Art::Window,
                rec: true,
                title: "Window",
                sub: if gif { "Unavailable: GIF has no single-window source" } else { "Record a single window to a video" },
                hotkey: "",
                bindable: !gif,
                enabled: !gif,
            },
        ]
        .map(source_tile);

        // Bez nagrywania pauza i stop nie maja czego dotyczyc, wiec sa wylaczone.
        let controls = [
            action_tile("pause", rgb(ACCENT), "Pause", "Not recording", false),
            action_tile("stop", rgb(DANGER), "Stop", "Save the file", false),
            action_tile("media-record", rgb(ACCENT), "Start replay", "Last 30 s, always a video", true),
        ];

        let main = main_column(
            "record-main",
            [
                header,
                section("Source", div().flex().gap(px(14.)).children(sources)),
                section("While recording", div().flex().gap(px(14.)).children(controls)),
                recent_strip(if gif { &GIFS } else { &VIDEOS }),
            ],
        );

        // Tryb podmienia cale grupy wierszy, nigdy pojedyncze wiersze w grupie, ktora zostaje.
        let options = aside_section(14., 10.).child(section_label(if gif { "GIF options" } else { "Video options" }));
        let options = if gif {
            options
                .child(labeled(
                    "Frame rate",
                    segmented("gif-fps", &FPS, self.gif_fps, cx, |this: &mut Self, i| this.gif_fps = i),
                ))
                .child(inspector_row("Quality", None, combo("gif-quality", 150., "Best")))
                .child(inspector_row("Maximum duration", None, combo("gif-max", 104., "30 s")))
        } else {
            options
                .child(inspector_row(
                    "Format",
                    None,
                    segmented("format", &["MP4", "WebM"], self.format, cx, |this: &mut Self, i| this.format = i)
                        .w(px(140.)),
                ))
                .child(labeled(
                    "Frame rate",
                    segmented("video-fps", &FPS, self.video_fps, cx, |this: &mut Self, i| this.video_fps = i),
                ))
                .child(inspector_row(
                    "Quality",
                    Some("Higher is sharper and bigger. 50% is the balanced default."),
                    combo("video-quality", 104., "50%"),
                ))
                .child(inspector_row("Maximum duration", None, combo("video-max", 104., "0 s")))
        };
        let options = options.child(inspector_row(
            "Include mouse cursor",
            None,
            Self::switch("cursor", self.cursor, |s| &mut s.cursor, cx),
        ));

        let more = aside_section(12., 10.).child(section_label(if gif { "Good to know" } else { "Audio & replay" }));
        let more = if gif {
            more.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(GIF_TIPS.map(|t| txt(12.).text_color(rgba(TEXT_SECONDARY)).child(t))),
            )
        } else {
            more.child(inspector_row(
                "Record system audio",
                None,
                Self::switch("system-audio", self.system_audio, |s| &mut s.system_audio, cx),
            ))
            .child(inspector_row("Record microphone", None, Self::switch("mic", self.mic, |s| &mut s.mic, cx)))
            // UAppAudioPicker bez aplikacji grajacych dzwiek: same podpowiedz, bez chipow.
            .child(labeled(
                "Application audio only",
                txt(12.)
                    .text_color(rgba(TEXT_TERTIARY))
                    .child("No application is playing audio. Start playback and it appears here."),
            ))
            .child(inspector_row(
                "Separate audio tracks",
                Some(
                    "Keeps every source on its own named track for editing, behind a first track with the full mix. Needs two sources or more, otherwise the recording has one track anyway.",
                ),
                Self::switch("tracks", self.tracks, |s| &mut s.tracks, cx),
            ))
            .child(inspector_row("Replay length", None, combo("replay", 104., "30 s")))
        };

        page(main, inspector("record-aside", [options, divider(), more]))
    }
}
