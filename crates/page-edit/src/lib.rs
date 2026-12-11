// Edit: pliki, ktore juz sa, do edytora i okna przycinania. Uklad 1:1 z unisic/qml/pages/EditPage.qml.
use page_clips::{
    BACKGROUND, BACKGROUND_DEEP, INSPECTOR_W, MONO, SURFACE, SURFACE_TOP, SWATCHES, TEXT_ON_ACCENT,
    TEXT_PRIMARY, TEXT_SECONDARY, TEXT_TERTIARY, Tile, action_tile, alpha, combo, inspector,
    inspector_divider, inspector_row, inspector_section, kbd, link, mini_switch, page_size,
    page_title, qt_line, recent_strip, section_label, watch_tops,
};
use unisic_kit::kit::icon;
use unisic_kit::theme::*;
use gpui::{
    ClickEvent, Context, Div, FontWeight, LineCap, PathBuilder, PathStyle, Rgba, Role, Stateful,
    StrokeOptions, Toggled, Window, canvas, div, point, prelude::*, px, relative, rgb, rgba,
};

// App.capVideoPlayback: QtMultimedia jest w typowej kompilacji.
const CAP_VIDEO_PLAYBACK: bool = true;

pub struct EditPage {
    stroke_color: usize,
    reset_colors: bool,
    reset_tools: bool,
    // y RecentStrip wzgledem kolumny, z poprzedniej klatki
    strip_top: [f32; 1],
}

impl EditPage {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        // editor/strokeColor = #FF4757, pierwsza probka
        Self { stroke_color: 0, reset_colors: false, reset_tools: false, strip_top: [0.] }
    }

    fn aside(&self, cx: &Context<Self>, compact: bool) -> Stateful<Div> {
        let dots = SWATCHES[..5].iter().enumerate().map(|(i, &c)| {
            color_dot(i, c, i == self.stroke_color).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.stroke_color = i;
                    cx.notify();
                },
            ))
        });

        inspector("editAside", "Editor defaults")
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
                            .child(link("manage", "Manage").aria_description("Open Settings at Editor")),
                    )
                    .child(inspector_row("Layout", true, combo("layout", "Layout", "Panels", Some(150.), true)))
                    .child(inspector_row(
                        "Stroke color",
                        true,
                        div()
                            .id("strokeColors")
                            .role(Role::Group)
                            .aria_label("Stroke color")
                            .flex()
                            .gap(px(6.))
                            .children(dots),
                    ))
                    .child(inspector_row(
                        "Stroke width",
                        true,
                        combo("strokeWidth", "Stroke width", "4 px", Some(104.), true),
                    ))
                    .child(inspector_row(
                        "Text size",
                        true,
                        combo("textSize", "Text size", "22 px", Some(104.), true),
                    ))
                    .child(inspector_row(
                        "Always start with the default colors",
                        true,
                        mini_switch("resetColors", "Always start with the default colors", self.reset_colors)
                            .aria_description("Color picks made while annotating last for that session only.")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.reset_colors = !this.reset_colors;
                                cx.notify();
                            })),
                    ))
                    .child(inspector_row(
                        "Always start with the default tool options",
                        true,
                        mini_switch("resetTools", "Always start with the default tool options", self.reset_tools)
                            .aria_description("Stroke width, text style and fill toggles last for that session only.")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.reset_tools = !this.reset_tools;
                                cx.notify();
                            })),
                    )),
            )
            .child(inspector_divider())
            .child(
                inspector_section(compact, false)
                    .child(section_label("Good to know"))
                    .child(div().text_size(px(12.)).text_color(rgba(TEXT_SECONDARY)).child(
                        "Editing an image never touches the original: the editor saves where your captures go, under a new name, unless you overwrite it yourself. Trimming always writes a new file next to the source.",
                    ))
                    .when(!CAP_VIDEO_PLAYBACK, |d| {
                        d.child(div().text_size(px(12.)).text_color(rgba(TEXT_TERTIARY)).child(
                            "Install qt6-qtmultimedia for a video preview while trimming; without it the trim window falls back to a slider-only range picker.",
                        ))
                    }),
            )
    }
}

impl Render for EditPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            let tile = Tile { icon, icon_color: rgb(ACCENT), title, sub: sub.into(), hotkey: &[], enabled: true };
            action_tile(id, tile, cell_w, compact, window)
        });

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
                            .child(div().text_size(px(13.)).text_color(rgba(TEXT_SECONDARY)).child(
                                "Open a picture or a video you already have - the same editor and trim window your captures use.",
                            )),
                    )
                    .child(header_button(
                        "paste",
                        "line-clipboard",
                        "Paste",
                        "Ctrl V",
                        "Open the image on the clipboard in the editor, Ctrl+V",
                    )),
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
                            .child(source_tile("editImage", edit_image_art, "Edit an image", "Annotate, crop, blur", &[], card_w, compact))
                            .child(source_tile("trimVideo", trim_video_art, "Trim a video", "Cut a start and an end", &[], card_w, compact)),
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
            .child(recent_strip(
                "editRecentGrid",
                "Recent",
                "Recent captures",
                "Your captures will show up here.",
                w,
                page_h - 2. * col_y - self.strip_top[0],
                lh,
            ));

        // Slot strony w main.rs nie ma min_w_0, wiec niezawiniety tekst poszerzalby strone poza okno.
        div()
            .w(px(page_w))
            .h(px(page_h))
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

// HeaderButton.qml z klawiszem: lewy margines 14, prawy 8 (minus ramka 1 px).
fn header_button(
    id: &'static str,
    icon_name: &'static str,
    text: &'static str,
    key: &'static str,
    description: &'static str,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(36.))
        .flex()
        .items_center()
        .gap(px(10.))
        .pl(px(13.))
        .pr(px(7.))
        .rounded(px(8.))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(alpha(ACCENT, 0.14))
        .hover(|s| s.bg(rgb(SURFACE_TOP)).border_color(alpha(ACCENT, 0.32)))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(text)
        .aria_description(description)
        .child(icon(icon_name, 16.).text_color(rgb(TEXT_PRIMARY)))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(TEXT_PRIMARY))
                .child(text),
        )
        .child(kbd(key))
}

// SourceTile.qml z subLines 1. Rysunek 220x132 skaluje sie w dol (k <= 1), jak Loader w QML.
fn source_tile(
    id: &'static str,
    art: fn(f32) -> Div,
    title: &'static str,
    sub: &'static str,
    hotkey: &'static [&'static str],
    width: f32,
    compact: bool,
) -> Stateful<Div> {
    let art_w = width - 20.;
    let art_h = if compact { (art_w * 132. / 220.).round().min(132.) } else { 132. };
    let k = (art_w / 220.).min(art_h / 132.).min(1.);
    let name = if hotkey.is_empty() {
        format!("{title}, {sub}")
    } else {
        format!("{title}, {sub}, shortcut {}", hotkey.join("+"))
    };
    div()
        .id(id)
        .flex_none()
        .w(px(width))
        .flex()
        .flex_col()
        .gap(px(if compact { 10. } else { 14. }))
        .px(px(9.))
        .pt(px(9.))
        .pb(px(13.))
        .rounded(px(12.))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(alpha(ACCENT, 0.10))
        .hover(|s| s.bg(rgb(SURFACE_TOP)).border_color(alpha(ACCENT, 0.32)))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(name)
        .child(
            div()
                .h(px(art_h))
                .rounded(px(8.))
                .bg(rgb(BACKGROUND))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .child(art(k)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(4.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(rgba(TEXT_SECONDARY))
                        .child(sub),
                ),
        )
        .child(
            div()
                .h(px(22.))
                .px(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .when(!hotkey.is_empty(), |d| d.children(hotkey.iter().map(|&k| kbd(k))))
                .when(hotkey.is_empty(), |d| {
                    d.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgba(TEXT_SECONDARY))
                            .child("No hotkey yet,"),
                    )
                    .child(link("setHotkey", "set one").aria_description("Open Settings at Hotkeys"))
                }),
        )
}

// ColorDot.qml. Wybrana probka rosnie do 1.12 wokol srodka (stan, nie hover).
fn color_dot(ix: usize, color: u32, active: bool) -> Stateful<Div> {
    let (inset, size, border) = if active { (-1.56, 29.12, 3.36) } else { (0., 26., 1.) };
    div()
        .id(("swatch", ix))
        .relative()
        .flex_none()
        .size(px(26.))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(format!("#{color:06x}"))
        .aria_toggled(if active { Toggled::True } else { Toggled::False })
        .child(
            div()
                .absolute()
                .left(px(inset))
                .top(px(inset))
                .size(px(size))
                .rounded_full()
                .bg(rgb(color))
                .border(px(border))
                .border_color(if active { rgb(ACCENT) } else { alpha(TEXT_PRIMARY, 0.25) })
                .when(!active, |d| d.hover(|s| s.border_color(alpha(TEXT_PRIMARY, 0.65)))),
        )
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
        .font_family(MONO)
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
