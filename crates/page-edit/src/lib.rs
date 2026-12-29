// Edit: pliki, ktore juz sa, do edytora i okna przycinania. Uklad 1:1 z unisic/qml/pages/EditPage.qml.
pub mod editor;
pub mod open;
pub mod print;

use unisic_history::{Entry, label};
use unisic_i18n::{tr, trc};
use unisic_kit::{kit::*, settings, theme::*};
use gpui::{
    ClickEvent, Context, Div, Entity, FontWeight, LineCap, PathBuilder, PathStyle, Rgba, Role, Stateful,
    StrokeOptions, Window, canvas, div, point, prelude::*, px, relative,
};

// App.capVideoPlayback: QtMultimedia jest w typowej kompilacji.
const CAP_VIDEO_PLAYBACK: bool = true;

// Listy combo z EditPage.qml.
const LAYOUTS: &[&str] = &["Panels", "Top bar", "Bottom bar", "Floating"];
const LAYOUT_IDS: &[&str] = &["panels", "top", "bottom", "floating"];
const STROKE_WIDTHS: &[&str] =
    &["1 px", "2 px", "3 px", "4 px", "6 px", "8 px", "10 px", "12 px", "16 px", "20 px", "24 px", "32 px", "48 px", "64 px"];
const TEXT_SIZES: &[&str] = &[
    "8 px", "10 px", "12 px", "14 px", "16 px", "18 px", "20 px", "24 px", "28 px", "32 px", "40 px", "48 px",
    "56 px", "64 px", "72 px", "96 px", "144 px",
];

pub struct EditPage {
    // y RecentStrip wzgledem kolumny, z poprzedniej klatki
    strip_top: [f32; 1],
    // The capture history, newest first, shared with Capture and History.
    history: Entity<Vec<Entry>>,
    // page_capture::recent_act, handed in: that crate builds on this one.
    act: RecentAct,
}

/// RecentStrip's delegate texts for one history entry. An upload that kept no file opens nothing.
pub fn recent_item(e: &Entry, now: &label::Zoned, act: &RecentAct) -> Recent {
    let video = e.kind != "image";
    let badge = match () {
        _ if video => e.file.extension().unwrap_or_default().to_string_lossy().to_uppercase(),
        _ if !e.url.is_empty() => trc("CapturePage", "Uploaded").into(),
        _ => String::new(),
    };
    // Dimensions only for a still: a recording's would need a demux.
    let size = if video { label::size_text(e.size) } else { format!("{}×{}", e.width, e.height) };
    let saved = !e.file.as_os_str().is_empty();
    let name = match e.file.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None if !e.url.is_empty() => e.url.clone(),
        None => tr("(not saved)").into(),
    };
    Recent {
        file: saved.then(|| e.file.as_path().into()),
        name: name.into(),
        meta: [label::ago(e.time, now), size].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
        badge: badge.into(),
        video,
        thumb: e.thumb.as_deref().map(Into::into),
        starred: e.favorite,
        link: e.url.clone().into(),
        act: act.clone(),
    }
}

impl EditPage {
    pub fn new(history: Entity<Vec<Entry>>, act: RecentAct, cx: &mut Context<Self>) -> Self {
        cx.observe(&history, |_, _, cx| cx.notify()).detach();
        Self { strip_top: [0.], history, act }
    }

    fn aside(&self, cx: &Context<Self>, compact: bool) -> Stateful<Div> {
        // Qt.colorEqual: "#ff4757" and "#FF4757" are one colour.
        let stroke = settings::text(cx, "editorStrokeColor").to_lowercase();
        let dots = swatches().into_iter().take(5).enumerate().map(|(i, c)| {
            let hex = format!("#{c:06x}");
            color_dot(("swatch", i), c, stroke == hex)
                .on_click(move |_: &ClickEvent, _, cx| settings::set(cx, "editorStrokeColor", hex.to_uppercase()))
        });
        let layout = settings::word_at(LAYOUT_IDS, &settings::text(cx, "editorLayout"));
        let value_row = |id: &'static str, label: &'static str, options: &'static [&'static str], name: &'static str| {
            inspector_row(label, "", settings::value_combo(id, cx, name, options).w(px(104.)).aria_label(label))
        };
        let switch = |id: &'static str, label: &'static str, about: &'static str, name: &'static str| {
            inspector_row(
                label,
                "",
                mini_switch(id, settings::flag(cx, name))
                    .aria_label(label)
                    .aria_description(about)
                    .on_click(|_: &ClickEvent, _, cx| settings::toggle(cx, name)),
            )
        };

        inspector("editAside")
            .aria_label(tr("Editor defaults"))
            .child(
                inspector_section(compact, true)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                section_label(tr("Editor defaults"))
                                    .id("defaultsHeading")
                                    .role(Role::Heading)
                                    .aria_label(tr("Editor defaults"))
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(
                                link("manage", tr("Manage"))
                                    .aria_description(tr("Open Settings at Editor"))
                                    .on_click(|_, window, cx| open_settings("Editor", "", window, cx)),
                            ),
                    )
                    .child(inspector_row(
                        tr("Layout"),
                        "",
                        combo_box("layout", LAYOUTS, layout)
                            .label(|_, name| tr(name))
                            .on_select(|&ix: &usize, _, cx| settings::set(cx, "editorLayout", LAYOUT_IDS[ix]))
                            .w(px(150.))
                            .aria_label(tr("Layout")),
                    ))
                    .child(inspector_row(
                        tr("Line color"),
                        "",
                        div()
                            .id("strokeColors")
                            .role(Role::Group)
                            .aria_label(tr("Line color"))
                            .flex()
                            .gap(px(6.))
                            .children(dots),
                    ))
                    .child(value_row("strokeWidth", tr("Line thickness"), STROKE_WIDTHS, "editorStrokeWidth"))
                    .child(value_row("textSize", tr("Text size"), TEXT_SIZES, "editorFontSize"))
                    .child(switch(
                        "resetColors",
                        tr("Always start with the default colors"),
                        tr("Color picks made while annotating last for that session only."),
                        "editorResetColors",
                    ))
                    .child(switch(
                        "resetTools",
                        tr("Always start with the default tool options"),
                        tr("Line thickness, text style and fill toggles last for that session only."),
                        "editorResetTools",
                    )),
            )
            .child(inspector_divider())
            .child(
                inspector_section(compact, false)
                    .child(section_label(tr("Good to know")))
                    .child(div().text_size(px(12.)).text_color(TEXT_SECONDARY).child(
                        tr("Editing an image never touches the original: the editor saves where your captures go, under a new name, unless you overwrite it yourself. Trimming always writes a new file next to the source."),
                    ))
                    .when(!CAP_VIDEO_PLAYBACK, |d| {
                        d.child(div().text_size(px(12.)).text_color(TEXT_TERTIARY).child(
                            tr("Install qt6-qtmultimedia for a video preview while trimming; without it the trim window falls back to a slider-only range picker."),
                        ))
                    }),
            )
    }
}

impl Render for EditPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The one place the editor's defaults are wired: a settings store would feed this.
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
        use unisic_shell::Action;
        let share = [
            ("uploadFile", "line-upload", tr("Upload a file"), tr("Any file, to your server"), Action::UploadFile),
            ("uploadClipboard", "line-send", tr("Upload clipboard"), tr("A copied image, file or text"), Action::UploadClipboard),
            ("qrClipboard", "line-qr", tr("QR code"), tr("Of the text you copied"), Action::QrClipboard),
        ]
        .map(|(id, icon, title, sub, action)| {
            let tile = Tile { icon, icon_color: rgb(ACCENT), title, sub: sub.into(), hotkey: settings::keys(cx, action.setting().unwrap_or_default()), enabled: true };
            action_tile(id, tile, cell_w, compact, window).on_click(move |_: &ClickEvent, _, cx| unisic_shell::dispatch(action, cx))
        });
        // `search`: the Settings row "set one" looks for.
        let open = |id: &'static str, art: fn(f32) -> Div, title, sub: &'static str, hotkey: &str, search| {
            let t = SourceTile { title, sub: sub.into(), hotkey: settings::keys(cx, hotkey), bindable: true, hotkey_search: search, sub_lines: 1, enabled: true };
            source_tile(id, t, art, card_w, compact, window)
        };

        let now = label::Zoned::now();
        let history = self.history.read(cx);
        let recent: Vec<Recent> = history.iter().map(|e| recent_item(e, &now, &self.act)).collect();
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
                            .child(page_title(tr("Edit")))
                            .child(div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(
                                tr("Open a picture or a video you already have - the same editor and trim window your captures use."),
                            )),
                    )
                    .child(
                        header_button("paste", tr("Paste"), "line-clipboard", format!("{} V", unisic_kit::kit::CMD))
                            .aria_description(tr("Open the image on the clipboard in the editor, Ctrl+V"))
                            .on_click(|_, _, cx| open::paste(cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section_label(trc("EditPage", "Open")))
                    .child(
                        div()
                            .id("editOpenFlow")
                            .flex()
                            .flex_wrap()
                            .gap(px(flow_sp))
                            .child(open("editImage", edit_image_art, tr("Edit an image"), tr("Annotate, crop, blur"), "hotkeyEditImage", unisic_shell::Action::EditImage.label()).on_click(|_, _, cx| open::open_dialog(open::OpenKind::Image, cx)))
                            // The same dialog: the original only lists recordings first in it.
                            .child(open("trimVideo", trim_video_art, tr("Trim a video"), tr("Cut a start and an end"), "hotkeyTrimVideo", unisic_shell::Action::TrimVideo.label()).on_click(|_, _, cx| open::open_dialog(open::OpenKind::Video, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section_label(tr("Share")))
                    .child(div().id("editShareGrid").flex().flex_wrap().gap(px(flow_sp)).children(share)),
            )
            .child(recent_strip_on(
                "editRecentGrid",
                tr("Recent"),
                tr("Recent captures"),
                tr("Your captures will show up here."),
                &recent,
                w,
                page_h - 2. * col_y - self.strip_top[0],
                lh,
                // A still lands in the editor, a recording where the router sends it.
                move |item, window, cx| match item {
                    Some(i) if !files[i].as_os_str().is_empty() => open::open_path(files[i].clone(), cx),
                    Some(_) => {}
                    None => show_page("History", window, cx),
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
    let tertiary = card_fill(rgb(TERTIARY));
    art_canvas(k)
        .child(bx(k, 28., 14., 164., 104., 5., card_fill(rgb(SECONDARY))))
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
    let tertiary = card_fill(rgb(TERTIARY));
    let accent = rgb(ACCENT);
    let mut dim = card_fill(rgb(BACKGROUND_DEEP));
    dim.a *= 0.62;
    art_canvas(k)
        .child(bx(k, 14., 18., 192., 62., 4., card_fill(rgb(SECONDARY))))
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

/// UNISIC_DATA is one variable for the whole test process: a test that points the
/// capture history at a folder of its own holds this while it does.
#[cfg(test)]
pub(crate) static TEST_DATA: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layouts_are_named_in_every_language() {
        assert!(LAYOUTS.iter().all(|name| unisic_i18n::known("", "", name)));
    }

    #[test]
    fn an_upload_is_badged_and_one_that_kept_no_file_opens_nothing() {
        let now = label::Zoned::now();
        let e = |file: &str, kind: &str, url: &str| Entry {
            file: file.into(),
            thumb: None,
            kind: kind.into(),
            time: now.timestamp(),
            width: 8,
            height: 6,
            size: 0,
            favorite: false,
            url: url.into(),
            origin: String::new(),
            delete_url: String::new(),
        };
        let item = |file, kind, url| {
            let act: RecentAct = std::rc::Rc::new(|_, _, _| {});
            let r = recent_item(&e(file, kind, url), &now, &act);
            (r.file.is_some(), r.name.to_string(), r.badge.to_string())
        };
        assert_eq!(item("/p/a.png", "image", ""), (true, "a.png".into(), "".into()));
        assert_eq!(item("/p/a.png", "image", "https://x/a"), (true, "a.png".into(), "Uploaded".into()));
        assert_eq!(item("/p/a.mp4", "video", "https://x/a"), (true, "a.mp4".into(), "MP4".into()));
        assert_eq!(item("/p/a.gif", "gif", ""), (true, "a.gif".into(), "GIF".into()));
        assert_eq!(item("", "image", "https://x/a"), (false, "https://x/a".into(), "Uploaded".into()));
        assert_eq!(item("", "image", ""), (false, "(not saved)".into(), "".into()));
    }
}
