// Strona Capture wg unisic/qml/pages/CapturePage.qml: kafle po lewej, inspektor po prawej.
// Geometria zawsze z galezi `compact` QML, bo okno 1060x700 daje strone nizsza niz 760 px.
use crate::kit::icon;
use crate::theme::*;
use gpui::{
    App, BorderStyle, Bounds, Canvas, ClickEvent, Context, Div, ElementId, Font, FontWeight,
    LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, Rgba, ShapedLine, Stateful,
    StrokeOptions, TextAlign, TextRun, Window, canvas, div, fill, point, prelude::*, px, quad, rgb,
    rgba, size,
};

pub struct CapturePage {
    // Kolejnosc jak AppContext::finishCapture: zapis, schowek, upload, link, edytor.
    steps: [bool; 5],
    delay: usize,
    cursor: bool,
}

impl CapturePage {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        // Domyslne wartosci z unisic/src/Settings.h.
        Self { steps: [true, true, false, true, true], delay: 0, cursor: false }
    }
}

// (etykieta, podpis, czy to czesc kroku powyzej)
const STEPS: [(&str, &str, bool); 5] = [
    ("Save to disk automatically", "/home/user/Pictures/Unisic", false),
    ("Copy image to clipboard", "Ready to paste anywhere", false),
    ("Upload to the server", "To catbox.moe", false),
    ("Copy link to clipboard", "When the upload finishes", true),
    ("Open the editor", "Annotate and share from there", false),
];

const RECENT: [Recent; 4] = [
    Recent { name: "Unisic_2025-06-12_14-12-03.png", meta: "Just now · 1920×1080", badge: "Uploaded", video: false },
    Recent { name: "Unisic_2025-06-12_13-58-47.png", meta: "14 min ago · 1280×720", badge: "", video: false },
    Recent { name: "Unisic_2025-06-12_10-22-15.png", meta: "4 h ago · 2560×1440", badge: "", video: false },
    Recent { name: "Unisic_2025-06-11_18-30-20.png", meta: "Yesterday · 840×560", badge: "", video: false },
];

impl Render for CapturePage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                    .child(txt(13.).text_color(rgba(TEXT_SECONDARY)).child(
                        "Screenshots open in the editor, where you annotate, then save, copy or upload.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(head_button("Open image", "line-image", None))
                    .child(head_button("Paste", "line-clipboard", Some("Ctrl V"))),
            );

        let shots = [
            (Art::FullScreen, "Full screen", "Every monitor at once", "Meta+Shift+1"),
            (Art::Region, "Region", "Select, then annotate live", "Meta+Shift+2"),
            (Art::Window, "Window", "The active window, frame included", "Meta+Shift+3"),
            (Art::Scroll, "Scrolling", "A long page, stitched as it scrolls", ""),
        ]
        .map(|(art, title, sub, hotkey)| {
            source_tile(SourceTile { art, rec: false, title, sub, hotkey, bindable: true, enabled: true })
        });

        let more = [
            ("line-text-scan", "Copy text", "OCR from a region"),
            ("line-ruler", "Measure", "Distances and angles"),
            ("line-film", "Record GIF", "Region, up to 30 s"),
            ("line-record", "Record video", "Region, MP4"),
        ]
        .map(|(name, title, sub)| action_tile(name, rgb(ACCENT), title, sub, true));

        let main = main_column(
            "capture-main",
            [
                header,
                section("Screenshot", div().flex().gap(px(12.)).children(shots)),
                section("More ways to capture", div().flex().gap(px(12.)).children(more)),
                recent_strip(&RECENT),
            ],
        );

        let mut number = 0;
        let steps = self.steps;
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
            let sub_text = txt(12.).text_color(rgba(TEXT_SECONDARY)).overflow_hidden().whitespace_nowrap();
            // Folder zapisu zachowuje oba konce sciezki.
            let sub_text = if i == 0 { sub_text.text_ellipsis_middle() } else { sub_text.text_ellipsis() };
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .py(px(6.))
                .when(!enabled, |d| d.opacity(0.5))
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
                .child(mini_switch(
                    ("step", i),
                    on,
                    enabled,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.steps[i] = !this.steps[i];
                        cx.notify();
                    }),
                ))
        });

        let after = aside_section(14., 12.)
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
                            .text_color(rgba(TEXT_SECONDARY))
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

        let capture = aside_section(12., 10.)
            .child(section_label("Capture"))
            .child(labeled(
                "Delay",
                segmented("delay", &["Off", "3 s", "5 s", "10 s"], self.delay, cx, |this: &mut Self, i| {
                    this.delay = i
                }),
            ))
            .child(inspector_row(
                "Include mouse cursor",
                None,
                mini_switch(
                    "cursor",
                    self.cursor,
                    true,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.cursor = !this.cursor;
                        cx.notify();
                    }),
                ),
            ))
            // Wylaczone, dopoki nie ma zapamietanego regionu (domyslnie pusty).
            .child(
                div()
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
                    .opacity(0.5)
                    .child(icon("line-repeat", 16.).text_color(rgb(ACCENT)))
                    .child(field_label("Repeat last region").min_w_0().truncate()),
            );

        let upload = aside_section(12., 10.)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_label("Upload to"))
                    .child(link("manage", "Manage")),
            )
            .child(
                div()
                    .id("destination")
                    .group("destination")
                    .h(px(48.))
                    .rounded(px(8.))
                    .bg(rgb(SURFACE_HI))
                    .border_1()
                    .border_color(alpha(ACCENT, 0.12))
                    .hover(|d| d.bg(rgb(TERTIARY)))
                    .cursor_pointer()
                    // Lico narysowane na combo, jak w QML: kolor okna, nie karty.
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .pl(px(11.))
                            .pr(px(11.))
                            .rounded(px(7.))
                            .bg(rgb(PRIMARY))
                            .group_hover("destination", |s| s.bg(rgb(SURFACE_TOP)))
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
                                    .child(field_label("catbox.moe").truncate())
                                    .child(txt(12.).text_color(rgba(TEXT_SECONDARY)).truncate().child("HTTP upload")),
                            )
                            .child(icon("line-chevron-down", 16.).text_color(rgba(TEXT_SECONDARY))),
                    ),
            );

        let status = div()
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
                            .font_family(MONO)
                            .text_color(rgba(TEXT_SECONDARY))
                            .truncate()
                            .child("KWin ScreenShot2 · PipeWire"),
                    ),
            );

        page(
            main,
            inspector(
                "capture-aside",
                [
                    after,
                    divider(),
                    capture,
                    divider(),
                    upload,
                    // Spycha linie statusu na dol wysokiej kolumny.
                    div().flex_1(),
                    status,
                ],
            ),
        )
    }
}

fn head_button(label: &'static str, icon_name: &'static str, key: Option<&'static str>) -> Stateful<Div> {
    div()
        .id(label)
        .h(px(36.))
        .flex()
        .items_center()
        .gap(px(if key.is_some() { 10. } else { 8. }))
        .pl(px(13.))
        .pr(px(if key.is_some() { 7. } else { 13. }))
        .rounded(px(8.))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(alpha(ACCENT, 0.14))
        .hover(|d| d.bg(rgb(SURFACE_TOP)).border_color(alpha(ACCENT, 0.32)))
        .cursor_pointer()
        .child(icon(icon_name, 16.).text_color(rgb(TEXT_PRIMARY)))
        .child(field_label(label))
        .when_some(key, |d, k| d.child(kbd(k)))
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
                    .font_family(MONO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on { rgb(TEXT_ON_ACCENT) } else { rgba(TEXT_SECONDARY) })
                    .child(n.to_string()),
            )
        })
}

// ---------------------------------------------------------------------------------------------
// Prymitywy i tokeny, ktorych brak w kit.rs i theme.rs. Wspolne z record.rs; do kit.rs przy scalaniu.

// Tokeny Theme.qml, paleta "unisic".
pub(super) const BACKGROUND: u32 = 0x100E2C;
const BACKGROUND_DEEP: u32 = 0x0B0921;
pub(super) const SURFACE: u32 = 0x1E1B4A;
pub(super) const SURFACE_TOP: u32 = 0x252158;
const SURFACE_HI: u32 = 0x221F52;
pub(super) const TEXT_PRIMARY: u32 = 0xF3F0FA;
const TEXT_ON_ACCENT: u32 = 0x1B1834;
const SUCCESS: u32 = 0x7BD88F;
const REC_DOT: u32 = 0xFF4D4D;
const REC_BADGE_TEXT: u32 = 0xFFFFFF;
const MEDIA_BASE: u32 = 0x000000;
const MEDIA_TEXT: u32 = 0xFFFFFF;
// Polprzezroczyste, 0xRRGGBBAA dla rgba().
pub(super) const TEXT_SECONDARY: u32 = 0xF3F0FA9E;
pub(super) const TEXT_TERTIARY: u32 = 0xF3F0FA66;
const DIVIDER: u32 = 0xF3F0FA1F;
const REC_BADGE_BG: u32 = 0x000000C7;

// Qt rozwiazuje te nazwy przez fontconfig; gpui nie zna "monospace", a domyslnie bierze Adwaita Sans.
// shortcut: rodziny z fc-match na tej maszynie, przeniesc do powloki aplikacji przy scalaniu.
const SANS: &str = "Noto Sans";
const MONO: &str = "Noto Sans Mono";

/// Theme.alpha(c, a).
pub(super) fn alpha(c: u32, a: f32) -> Rgba {
    Rgba { a, ..rgb(c) }
}

// Qt.lighter mnozy jasnosc HSV; dopoki zaden kanal nie dojdzie do 1, to to samo co mnozenie RGB.
fn lighter(c: u32, f: f32) -> Rgba {
    let c = rgb(c);
    Rgba { r: (c.r * f).min(1.), g: (c.g * f).min(1.), b: (c.b * f).min(1.), a: c.a }
}

/// Tekst o wysokosci linii jak Text w Qt dla Noto Sans: ceil(ascent + descent).
pub(super) fn txt(size: f32) -> Div {
    div().text_size(px(size)).line_height(px((size * 1.362).ceil()))
}

pub(super) fn page(main: impl IntoElement, aside: impl IntoElement) -> Div {
    // Absolutnie: kontener strony w main.rs nie ma min_w_0, wiec nazwy plikow bez zawijania
    // rozpychalyby go poza okno. Usunac, gdy powloka dostanie min_w_0 i min_h_0.
    div()
        .size_full()
        .relative()
        .child(div().absolute().inset_0().flex().font_family(SANS).child(main).child(aside))
}

/// Flickable z kolumna strony: marginesy 40 i 20, odstep 18.
pub(super) fn main_column(id: &'static str, children: impl IntoIterator<Item = Div>) -> Stateful<Div> {
    div().id(id).flex_1().min_w_0().h_full().overflow_y_scroll().child(
        div().px(px(40.)).py(px(20.)).flex().flex_col().gap(px(18.)).children(children),
    )
}

pub(super) fn section(label: &'static str, body: impl IntoElement) -> Div {
    div().flex().flex_col().gap(px(12.)).child(section_label(label)).child(body)
}

/// PageTitle.qml. Bez letter-spacing -0.52: gpui go nie obsluguje.
pub(super) fn page_title(text: &'static str) -> Div {
    txt(26.).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).truncate().child(text)
}

/// SectionLabel.qml. Bez letter-spacing 0.88: gpui go nie obsluguje.
pub(super) fn section_label(text: &'static str) -> Div {
    txt(11.).font_weight(FontWeight::SEMIBOLD).text_color(rgba(TEXT_SECONDARY)).child(text.to_uppercase())
}

/// Etykieta pola 13 px Medium, jak w InspectorRow.qml.
pub(super) fn field_label(text: &'static str) -> Div {
    txt(13.).font_weight(FontWeight::MEDIUM).text_color(rgb(TEXT_PRIMARY)).child(text)
}

pub(super) fn labeled(label: &'static str, body: impl IntoElement) -> Div {
    div().flex().flex_col().gap(px(8.)).child(field_label(label)).child(body)
}

/// Kbd.qml. Tlo to `inset`: PRIMARY, bo w tej palecie rozni sie od SURFACE.
fn kbd(text: &'static str) -> Div {
    div()
        .h(px(22.))
        .min_w(px(22.))
        .px(px(5.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .bg(rgb(PRIMARY))
        .border_1()
        .border_color(alpha(ACCENT, 0.18))
        .child(
            txt(11.)
                .font_family(MONO)
                .font_weight(FontWeight::MEDIUM)
                .text_color(alpha(TEXT_PRIMARY, 0.85))
                .child(text),
        )
}

/// Link.qml.
pub(super) fn link(id: impl Into<ElementId>, text: &'static str) -> Stateful<Div> {
    txt(12.)
        .id(id)
        .flex_none()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(ACCENT))
        .hover(|d| d.text_color(lighter(ACCENT, 1.12)))
        .cursor_pointer()
        .child(text)
}

/// MiniSwitch.qml.
pub(super) fn mini_switch(
    id: impl Into<ElementId>,
    on: bool,
    enabled: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let knob = if on { 16. } else { 14. };
    div()
        .id(id)
        .w(px(36.))
        .h(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(10.))
        // Wylaczony ma 1 px ramki w ukladzie, stad 2 zamiast 3 z QML.
        .map(|d| {
            if on {
                d.pl(px(18.)).bg(rgb(ACCENT))
            } else {
                d.pl(px(2.)).bg(rgb(SECONDARY)).border_1().border_color(alpha(ACCENT, 0.24))
            }
        })
        .when(enabled, |d| d.cursor_pointer().on_click(toggle))
        .child(div().size(px(knob)).rounded_full().bg(if on { rgb(PRIMARY) } else { rgba(TEXT_SECONDARY) }))
}

/// SegmentedControl.qml.
pub(super) fn segmented<V: 'static>(
    id: &'static str,
    labels: &[&'static str],
    current: usize,
    cx: &Context<V>,
    pick: fn(&mut V, usize),
) -> Div {
    div()
        .h(px(36.))
        .flex()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(9.))
        .bg(rgb(PRIMARY))
        .border_1()
        .border_color(alpha(ACCENT, 0.10))
        .children(labels.iter().enumerate().map(|(i, &label)| {
            let on = i == current;
            div()
                .id((id, i))
                .flex_1()
                .min_w_0()
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .px(px(4.))
                .rounded(px(6.))
                .map(|d| if on { d.bg(rgb(SECONDARY)) } else { d.hover(|d| d.bg(rgb(SURFACE_TOP))) })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    pick(this, i);
                    cx.notify();
                }))
                .child(
                    txt(12.)
                        .truncate()
                        .map(|d| {
                            if on {
                                d.font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY))
                            } else {
                                d.text_color(rgba(TEXT_SECONDARY))
                            }
                        })
                        .child(label),
                )
        }))
}

/// Lico UComboBox / UValueCombo z kitu; lista sie nie otwiera.
pub(super) fn combo(id: &'static str, width: f32, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(width))
        .h(px(40.))
        .flex_none()
        .flex()
        .items_center()
        .pl(px(13.))
        .pr(px(9.))
        .rounded(px(12.))
        .bg(rgb(SURFACE_HI))
        .border_1()
        .border_color(rgba(DIVIDER))
        .hover(|d| d.bg(rgb(TERTIARY)))
        .cursor_pointer()
        .child(txt(14.).flex_1().min_w_0().truncate().text_color(rgb(TEXT_PRIMARY)).child(text))
        .child(icon("chevron-down", 16.).text_color(rgba(TEXT_SECONDARY)))
}

/// Inspector.qml: kolumna 300 px z wlasnym przewijaniem.
pub(super) fn inspector(id: &'static str, children: impl IntoIterator<Item = Div>) -> Div {
    div()
        .w(px(300.))
        .h_full()
        .flex_none()
        .bg(rgb(SURFACE))
        .border_l_1()
        .border_color(alpha(ACCENT, 0.10))
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .child(div().min_h_full().flex().flex_col().children(children)),
        )
}

pub(super) fn aside_section(top: f32, gap: f32) -> Div {
    div().px(px(20.)).pt(px(top)).pb(px(12.)).flex().flex_col().gap(px(gap))
}

pub(super) fn divider() -> Div {
    div().h(px(1.)).flex_none().bg(alpha(ACCENT, 0.10))
}

/// InspectorRow.qml bez trybu `stacked` (zadna strona nie ustawia controlWidth).
pub(super) fn inspector_row(label: &'static str, sub: Option<&'static str>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div().flex_1().min_w_0().flex().flex_col().gap(px(1.)).child(field_label(label)).when_some(sub, |d, s| {
                d.child(txt(12.).text_color(rgba(TEXT_SECONDARY)).line_clamp(2).text_ellipsis().child(s))
            }),
        )
        .child(div().flex_none().child(control))
}

fn interactive(d: Stateful<Div>, enabled: bool) -> Stateful<Div> {
    if enabled {
        d.cursor_pointer().hover(|d| d.bg(rgb(SURFACE_TOP)).border_color(alpha(ACCENT, 0.32)))
    } else {
        d.opacity(0.5)
    }
}

pub(super) struct SourceTile {
    pub art: Art,
    pub rec: bool,
    pub title: &'static str,
    pub sub: &'static str,
    pub hotkey: &'static str,
    pub bindable: bool,
    pub enabled: bool,
}

/// SourceTile.qml w wariancie compact (podpis w dwoch liniach).
pub(super) fn source_tile(t: SourceTile) -> Stateful<Div> {
    let keys = keys_of(t.hotkey);
    let hotkey_row = div().h(px(22.)).px(px(4.)).flex().items_center().gap(px(4.));
    let hotkey_row = if !keys.is_empty() {
        hotkey_row.children(keys.into_iter().map(kbd))
    } else if t.bindable {
        hotkey_row
            .child(txt(12.).min_w_0().truncate().text_color(rgba(TEXT_SECONDARY)).child("No hotkey yet,"))
            .child(link("set-hotkey", "set one"))
    } else {
        hotkey_row
    };
    div()
        .id(t.title)
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(9.))
        .pb(px(13.))
        .rounded(px(12.))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(alpha(ACCENT, 0.10))
        .map(|d| interactive(d, t.enabled))
        .child(
            div()
                .w_full()
                .aspect_ratio(220. / 132.)
                .max_h(px(132.))
                .rounded(px(8.))
                .bg(rgb(BACKGROUND))
                .overflow_hidden()
                .child(tile_art(t.art, t.rec).size_full()),
        )
        .child(
            div()
                .px(px(4.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    txt(14.)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .truncate()
                        .child(t.title),
                )
                .child(
                    txt(13.)
                        .h(px(36.))
                        .text_color(rgba(TEXT_SECONDARY))
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(t.sub),
                ),
        )
        .child(hotkey_row)
}

/// ActionTile.qml w wariancie compact. Bez klawisza: QML chowa go, gdy scisnalby tytul,
/// a przy 1060x700 sciska go w kazdym kaflu.
pub(super) fn action_tile(
    icon_name: &'static str,
    icon_color: Rgba,
    title: &'static str,
    sub: &'static str,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(title)
        .flex_1()
        .min_w_0()
        .h(px(56.))
        .flex()
        .items_center()
        .gap(px(8.))
        .pl(px(7.))
        .pr(px(9.))
        .rounded(px(10.))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(alpha(ACCENT, 0.10))
        .map(|d| interactive(d, enabled))
        .child(
            div()
                .size(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(rgb(SECONDARY))
                .child(icon(icon_name, 18.).text_color(icon_color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    txt(13.)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .truncate()
                        .child(title),
                )
                .child(txt(12.).text_color(rgba(TEXT_SECONDARY)).truncate().child(sub)),
        )
}

/// Hotkeys.js keysOf: klawisze pierwszego skrotu z listy "A+B, C".
fn keys_of(hotkey: &str) -> Vec<&str> {
    let first = hotkey.split(", ").next().unwrap_or("");
    let mut keys: Vec<&str> = first.split('+').filter(|k| !k.is_empty()).collect();
    if first.ends_with('+') {
        keys.push("+");
    }
    keys
}

pub(super) struct Recent {
    pub name: &'static str,
    pub meta: &'static str,
    pub badge: &'static str,
    pub video: bool,
}

/// RecentStrip.qml. Miniatury jeszcze sie nie laduja, wiec kazda pokazuje ikone zastepcza.
// shortcut: jeden rzad po kaflu na element; QML liczy kafle i rzedy z wolnej wysokosci
// (przy 1060x700: 4 na Capture, 5 na Record). Liczyc tak samo, gdy strona dostanie rozmiar okna.
pub(super) fn recent_strip(items: &[Recent]) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_label("Recent"))
                .child(link("open-history", "Open History")),
        )
        .child(div().flex().gap(px(14.)).children(items.iter().enumerate().map(|(i, it)| {
            div()
                .id(("recent", i))
                .group("recent")
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .cursor_pointer()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .aspect_ratio(16. / 10.)
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .bg(rgb(BACKGROUND))
                        .border_1()
                        .border_color(alpha(ACCENT, 0.12))
                        .group_hover("recent", |s| s.border_color(alpha(ACCENT, 0.45)))
                        .child(icon(if it.video { "camera-video" } else { "image" }, 24.).text_color(rgba(TEXT_TERTIARY)))
                        .when(!it.badge.is_empty(), |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left(px(5.))
                                    .top(px(5.))
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(alpha(MEDIA_BASE, 0.72))
                                    .child(
                                        txt(10.)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(MEDIA_TEXT))
                                            .child(it.badge.to_uppercase()),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .h(px(48.))
                        .pt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(txt(11.).font_family(MONO).text_color(rgb(TEXT_PRIMARY)).truncate().child(it.name))
                        .child(txt(12.).text_color(rgba(TEXT_SECONDARY)).truncate().child(it.meta)),
                )
        })))
}

#[derive(Clone, Copy)]
pub(super) enum Art {
    FullScreen,
    Region,
    Window,
    Scroll,
}

/// Scena 220x132 z TileArt.qml, pomniejszona i wysrodkowana jak Loader w SourceTile.qml.
/// Przycina ja overflow_hidden rodzica, prostokatnie jak clip w QML.
fn tile_art(art: Art, rec: bool) -> Canvas<()> {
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
        let font = Font { weight: FontWeight::SEMIBOLD, ..gpui::font(MONO) };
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
        self.rect(window, [x, y, 6. + 4. + w + 12., 16.], 8., rgba(REC_BADGE_BG));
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
    fn keys_split_like_hotkeys_js() {
        assert_eq!(keys_of("Meta+Shift+1, Print"), ["Meta", "Shift", "1"]);
        assert_eq!(keys_of("Ctrl++"), ["Ctrl", "+"]);
        assert!(keys_of("").is_empty());
    }

    #[test]
    fn dashes_run_on_through_corners() {
        let d = region_dashes();
        assert_eq!(d[0], [58., 29.25, 5., 1.5]);
        // Kreska zaczeta 1 px przed prawym dolnym naroznikiem konczy sie na dolnej krawedzi.
        assert!(d.contains(&[165.25, 93., 1.5, 1.]) && d.contains(&[162., 93.25, 4., 1.5]));
    }
}
