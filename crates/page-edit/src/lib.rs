// Edit: pliki, ktore juz sa, do edytora i okna przycinania. Uklad 1:1 z unisic/qml/pages/EditPage.qml.
pub mod editor;
pub mod open;

use unisic_history::{Entry, label};
use unisic_kit::{kit::*, theme::*};
use gpui::{
    App, ClickEvent, Context, Div, Entity, FontWeight, LineCap, PathBuilder, PathStyle, Rgba, Role, Stateful,
    StrokeOptions, Window, canvas, div, point, prelude::*, px, relative, rgb,
};

// App.capVideoPlayback: QtMultimedia jest w typowej kompilacji.
const CAP_VIDEO_PLAYBACK: bool = true;

// Listy combo z EditPage.qml; 22 px (domyslne) dopisane, bo UValueCombo pokazuje wartosc spoza listy.
const LAYOUTS: &[&str] = &["Panels", "Top bar", "Bottom bar", "Floating"];
const STROKE_WIDTHS: &[&str] =
    &["1 px", "2 px", "3 px", "4 px", "6 px", "8 px", "10 px", "12 px", "16 px", "20 px", "24 px", "32 px", "48 px", "64 px"];
const TEXT_SIZES: &[&str] = &[
    "8 px", "10 px", "12 px", "14 px", "16 px", "18 px", "20 px", "22 px", "24 px", "28 px", "32 px", "40 px", "48 px",
    "56 px", "64 px", "72 px", "96 px", "144 px",
];

pub struct EditPage {
    stroke_color: usize,
    reset_colors: bool,
    reset_tools: bool,
    layout: usize,
    stroke_width: usize,
    text_size: usize,
    // y RecentStrip wzgledem kolumny, z poprzedniej klatki
    strip_top: [f32; 1],
    // The capture history, newest first, shared with Capture and History.
    history: Entity<Vec<Entry>>,
}

/// The shell's page switch. Its actions live in the binary, so they go by name.
fn show(page: &'static str) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |_, window, cx| {
        if let Ok(action) = cx.build_action(&format!("unisic::Show{page}"), None) {
            window.dispatch_action(action, cx);
        }
    }
}

// The Capture page's Recent tile, which is private to that crate.
fn recent_item(e: &Entry, now: &label::Zoned) -> Recent {
    let video = e.kind != "image";
    let badge = if e.kind == "gif" { "GIF".into() } else if video { e.file.extension().unwrap_or_default().to_string_lossy().to_uppercase() } else { String::new() };
    // Dimensions only for a still: a recording's would need a demux.
    let size = if video { label::size_text(e.size) } else { format!("{}×{}", e.width, e.height) };
    Recent {
        name: e.file.file_name().unwrap_or_default().to_string_lossy().into_owned().into(),
        meta: [label::ago(e.time, now), size].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
        badge: badge.into(),
        video,
        thumb: e.thumb.as_deref().map(Into::into),
    }
}

impl EditPage {
    pub fn new(history: Entity<Vec<Entry>>, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        // editor/strokeColor = #FF4757, pierwsza probka
        Self {
            stroke_color: 0,
            reset_colors: false,
            reset_tools: false,
            layout: 0,
            stroke_width: 3,
            text_size: 7,
            strip_top: [0.],
            history,
        }
    }

    /// The column's picks as the editor takes them.
    fn defaults(&self) -> editor::Defaults {
        let px_of = |list: &[&str], at: usize| list[at].trim_end_matches(" px").parse().unwrap_or(4.);
        editor::Defaults {
            layout: editor::Layout::ALL[self.layout],
            stroke_color: SWATCHES[self.stroke_color],
            stroke_width: px_of(STROKE_WIDTHS, self.stroke_width),
            text_size: px_of(TEXT_SIZES, self.text_size),
            reset_colors: self.reset_colors,
            reset_tools: self.reset_tools,
        }
    }

    fn aside(&self, cx: &Context<Self>, compact: bool) -> Stateful<Div> {
        let dots = SWATCHES[..5].iter().enumerate().map(|(i, &c)| {
            color_dot(("swatch", i), c, i == self.stroke_color).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.stroke_color = i;
                    cx.notify();
                },
            ))
        });

        let combo_row = |id: &'static str, label: &'static str, options: &'static [&'static str], at: usize, field, w: f32| {
            let combo = combo_box(id, options, at).on_select(assign(cx, field));
            inspector_row(label, "", combo.w(px(w)).aria_label(format!("{label}: {}", options[at])))
        };
        let switch = |id: &'static str, label: &'static str, about: &'static str, on: bool, flip: fn(&mut Self)| {
            inspector_row(
                label,
                "",
                mini_switch(id, on).aria_label(label).aria_description(about).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        flip(this);
                        cx.notify();
                    },
                )),
            )
        };

        inspector("editAside")
            .aria_label("Editor defaults")
            .child(
                inspector_section(compact, true)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                section_label("Editor defaults")
                                    .id("defaultsHeading")
                                    .role(Role::Heading)
                                    .flex_1()
                                    .min_w_0(),
                            )
                            // shortcut: lands on Settings as it stands, not on its Editor tab: the
                            // shell's ShowSettings takes no tab. Pass 4 once it does.
                            .child(link("manage", "Manage").aria_description("Open Settings at Editor").on_click(show("Settings"))),
                    )
                    .child(combo_row("layout", "Layout", LAYOUTS, self.layout, |s| &mut s.layout, 150.))
                    .child(inspector_row(
                        "Stroke color",
                        "",
                        div()
                            .id("strokeColors")
                            .role(Role::Group)
                            .aria_label("Stroke color")
                            .flex()
                            .gap(px(6.))
                            .children(dots),
                    ))
                    .child(combo_row("strokeWidth", "Stroke width", STROKE_WIDTHS, self.stroke_width, |s| &mut s.stroke_width, 104.))
                    .child(combo_row("textSize", "Text size", TEXT_SIZES, self.text_size, |s| &mut s.text_size, 104.))
                    .child(switch(
                        "resetColors",
                        "Always start with the default colors",
                        "Color picks made while annotating last for that session only.",
                        self.reset_colors,
                        |p| p.reset_colors = !p.reset_colors,
                    ))
                    .child(switch(
                        "resetTools",
                        "Always start with the default tool options",
                        "Stroke width, text style and fill toggles last for that session only.",
                        self.reset_tools,
                        |p| p.reset_tools = !p.reset_tools,
                    )),
            )
            .child(inspector_divider())
            .child(
                inspector_section(compact, false)
                    .child(section_label("Good to know"))
                    .child(div().text_size(px(12.)).text_color(TEXT_SECONDARY).child(
                        "Editing an image never touches the original: the editor saves where your captures go, under a new name, unless you overwrite it yourself. Trimming always writes a new file next to the source.",
                    ))
                    .when(!CAP_VIDEO_PLAYBACK, |d| {
                        d.child(div().text_size(px(12.)).text_color(TEXT_TERTIARY).child(
                            "Install qt6-qtmultimedia for a video preview while trimming; without it the trim window falls back to a slider-only range picker.",
                        ))
                    }),
            )
    }
}

impl Render for EditPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The one place the editor's defaults are wired: a settings store would feed this.
        cx.set_global(self.defaults());
        let lh = qt_line(window);
        let (page_w, page_h) = page_size(window);
        let w = (page_w - INSPECTOR_W - 2. * 40.).max(0.);
        let compact = page_h < 760. || w < 2. * 200. + 14.;
        let col_y = if compact { 20. } else { 28. };
        let spacing = if compact { 18. } else { 30. };

        let flow_sp = if compact { 12. } else { 14. };
        let min_card = if compact { 130. } else { 200. };
        let per_row: f32 = if w >= 2. * min_card + flow_sp { 2. } else { 1. };
        let card_w = ((w - (per_row - 1.) * flow_sp) / per_row).floor();
        // Tylko liczba kolumn, ktora dzieli trzy kafelki.
        let cols: f32 = if w >= 3. * min_card + 2. * flow_sp { 3. } else { 1. };
        let cell_w = ((w - (cols - 1.) * flow_sp) / cols).floor();
        let share = [
            ("uploadFile", "line-upload", "Upload a file", "Any file, to your server"),
            ("uploadClipboard", "line-send", "Upload clipboard", "A copied image, file or text"),
            ("qrClipboard", "line-qr", "QR code", "Of the text you copied"),
        ]
        .map(|(id, icon, title, sub)| {
            // Uploading a file or the clipboard and the QR code are not ported: the tiles
            // stay, switched off, until the app has those actions.
            let tile = Tile { icon, icon_color: rgb(ACCENT), title, sub: sub.into(), hotkey: &[], enabled: false };
            action_tile(id, tile, cell_w, compact, window)
        });
        let open = |id: &'static str, art: fn(f32) -> Div, title, sub: &'static str| {
            let t = SourceTile { title, sub: sub.into(), hotkey: &[], bindable: true, sub_lines: 1, enabled: true };
            source_tile(id, t, art, card_w, compact)
        };

        let now = label::Zoned::now();
        let history = self.history.read(cx);
        let recent: Vec<Recent> = history.iter().map(|e| recent_item(e, &now)).collect();
        let files: Vec<_> = history.iter().map(|e| e.file.clone()).collect();

        let col = div()
            .flex()
            .flex_col()
            .px(px(40.))
            .pt(px(col_y))
            .pb(px(col_y))
            .gap(px(spacing))
            .child(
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
                            .child(page_title("Edit"))
                            .child(div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(
                                "Open a picture or a video you already have - the same editor and trim window your captures use.",
                            )),
                    )
                    .child(
                        header_button("paste", "Paste", "line-clipboard", "Ctrl V")
                            .aria_description("Open the image on the clipboard in the editor, Ctrl+V")
                            .on_click(|_, _, cx| open::paste(cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section_label("Open"))
                    .child(
                        div()
                            .id("editOpenFlow")
                            .flex()
                            .flex_wrap()
                            .gap(px(flow_sp))
                            .child(open("editImage", edit_image_art, "Edit an image", "Annotate, crop, blur").on_click(|_, _, cx| open::open_dialog(cx)))
                            // The same dialog: the original only lists recordings first in it.
                            .child(open("trimVideo", trim_video_art, "Trim a video", "Cut a start and an end").on_click(|_, _, cx| open::open_dialog(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section_label("Share"))
                    .child(div().id("editShareGrid").flex().flex_wrap().gap(px(flow_sp)).children(share)),
            )
            .child(recent_strip_on(
                "editRecentGrid",
                "Recent",
                "Recent captures",
                "Your captures will show up here.",
                &recent,
                w,
                page_h - 2. * col_y - self.strip_top[0],
                lh,
                // A still lands in the editor, a recording where the router sends it.
                move |item, window, cx| match item {
                    Some(i) => open::open_path(files[i].clone(), cx),
                    None => show("History")(&ClickEvent::default(), window, cx),
                },
            ));

        div()
            .size_full()
            .flex()
            .line_height(relative(lh))
            .child(
                div()
                    .id("editPageFlick")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(watch_tops(col, cx, [3], |p: &mut Self| &mut p.strip_top)),
            )
            .child(self.aside(cx, compact))
    }
}

// TileArt.qml: Box, Framed, Stroke i podpis w skali k. Framed rosnie o pol obrysu jak w SVG.
fn bx(k: f32, x: f32, y: f32, w: f32, h: f32, r: f32, color: Rgba) -> Div {
    div()
        .absolute()
        .left(px(x * k))
        .top(px(y * k))
        .w(px(w * k))
        .h(px(h * k))
        .rounded(px(r * k))
        .bg(color)
}

fn framed(k: f32, x: f32, y: f32, w: f32, h: f32, rx: f32, stroke: f32) -> Div {
    div()
        .absolute()
        .left(px((x - stroke / 2.) * k))
        .top(px((y - stroke / 2.) * k))
        .w(px((w + stroke) * k))
        .h(px((h + stroke) * k))
        .rounded(px((rx + stroke / 2.) * k))
        .border(px(stroke * k))
        .border_color(rgb(ACCENT))
}

fn strokes(k: f32, lines: &'static [[f32; 4]]) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            for &[x1, y1, x2, y2] in lines {
                let mut p = PathBuilder::fill().with_style(PathStyle::Stroke(StrokeOptions {
                    line_width: 2. * k,
                    line_cap: LineCap::Round,
                    ..Default::default()
                }));
                p.move_to(b.origin + point(px(x1 * k), px(y1 * k)));
                p.line_to(b.origin + point(px(x2 * k), px(y2 * k)));
                if let Ok(path) = p.build() {
                    window.paint_path(path, rgb(ACCENT));
                }
            }
        },
    )
    .absolute()
    .size_full()
}

fn art_label(k: f32, size: f32, weight: FontWeight, text: &'static str) -> Div {
    div()
        .text_size(px(size * k))
        .font_weight(weight)
        .font_family(FONT_MONO)
        .text_color(rgb(TEXT_ON_ACCENT))
        .child(text)
}

fn art_canvas(k: f32) -> Div {
    div().relative().flex_none().w(px(220. * k)).h(px(132. * k))
}

// Zrzut z naniesionymi znakami edytora: pikseloza, ramka z numerem kroku, strzalka.
fn edit_image_art(k: f32) -> Div {
    let tertiary = rgb(TERTIARY);
    art_canvas(k)
        .child(bx(k, 28., 14., 164., 104., 5., rgb(SECONDARY)))
        .child(bx(k, 40., 26., 52., 5., 2.5, tertiary))
        .child(bx(k, 40., 38., 76., 44., 3., tertiary))
        .child(bx(k, 124., 38., 56., 5., 2.5, tertiary))
        .child(bx(k, 124., 50., 44., 5., 2.5, tertiary))
        .child(bx(k, 40., 96., 64., 5., 2.5, tertiary))
        .children((0..24).map(|i| {
            let a = [0.18, 0.34, 0.5][(i * 7 + i / 8) % 3];
            let (cx, cy) = ((i % 8) as f32, (i / 8) as f32);
            bx(k, 124. + cx * 7., 64. + cy * 7., 7., 7., 0., alpha(ACCENT, a))
        }))
        .child(framed(k, 36., 34., 84., 52., 3., 2.))
        .child(
            bx(k, 111., 25., 18., 18., 9., rgb(ACCENT))
                .flex()
                .items_center()
                .justify_center()
                .child(art_label(k, 10., FontWeight::BOLD, "1")),
        )
        .child(strokes(
            k,
            &[[172., 109., 124., 89.], [124., 89., 130.5, 97.9], [124., 89., 134.8, 87.05]],
        ))
}

// Tasma filmu z ramka zachowanego zakresu nad osia czasu z dwoma uchwytami.
fn trim_video_art(k: f32) -> Div {
    let tertiary = rgb(TERTIARY);
    let accent = rgb(ACCENT);
    let dim = alpha(BACKGROUND_DEEP, 0.62);
    art_canvas(k)
        .child(bx(k, 14., 18., 192., 62., 4., rgb(SECONDARY)))
        .children((0..12).flat_map(|i| {
            let x = 19. + i as f32 * 16.;
            let hole = alpha(BACKGROUND_DEEP, 0.5);
            [bx(k, x, 22., 8., 4., 1., hole), bx(k, x, 72., 8., 4., 1., hole)]
        }))
        .children((0..5).map(|i| bx(k, 18. + i as f32 * 38., 30., 32., 38., 2., tertiary)))
        .child(bx(k, 14., 18., 39., 62., 4., dim))
        .child(bx(k, 167., 18., 39., 62., 4., dim))
        .child(framed(k, 53., 18., 114., 62., 3., 2.))
        .child(bx(k, 14., 96., 192., 4., 2., tertiary))
        .child(bx(k, 53., 96., 114., 4., 0., accent))
        .children([49., 163.].map(|x| {
            bx(k, x, 88., 8., 20., 3., accent)
                .child(bx(k, 2.75, 6., 2.5, 8., 1.25, alpha(TEXT_ON_ACCENT, 0.6)))
        }))
        .child(
            bx(k, 86., 110., 48., 16., 4., accent)
                .flex()
                .items_center()
                .justify_center()
                .child(art_label(k, 9., FontWeight::SEMIBOLD, "00:07")),
        )
}
