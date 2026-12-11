// Servers, after unisic/qml/pages/DestinationsPage.qml: the upload order, its
// failure-chain switch and the edit sheet. Local state only.
use unisic_kit::kit::icon;
use unisic_kit::theme::*;
use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, Div, ElementId, FontWeight, Rgba, Stateful, Window, div, point,
    prelude::*, px, relative, rgb,
};

#[derive(Clone, Copy)]
struct Server {
    name: &'static str,
    curl: bool,
    url: &'static str,
    builtin: bool,
    // The red chip's text when the server still needs setup.
    setup: &'static str,
    imgur: bool,
    form_name: &'static str,
    args: &'static str,
    url_path: &'static str,
    headers: &'static str,
    client_id: &'static str,
    user: &'static str,
    s3_region: &'static str,
    public_base: &'static str,
}

const BLANK: Server = Server {
    name: "",
    curl: false,
    url: "",
    builtin: false,
    setup: "",
    imgur: false,
    form_name: "file",
    args: "",
    url_path: "",
    headers: "",
    client_id: "",
    user: "",
    s3_region: "",
    public_base: "",
};

// What "Add custom server" opens with.
const NEW: Server = Server { url_path: "$json:url$", ..BLANK };

// Two of the shipped builtins (UploadManager::ensureBuiltins) and one custom
// SFTP folder.
const SAMPLES: [Server; 3] = [
    Server {
        name: "catbox.moe",
        url: "https://catbox.moe/user/api.php",
        builtin: true,
        form_name: "fileToUpload",
        args: r#"{"reqtype":"fileupload"}"#,
        url_path: "$text$",
        ..BLANK
    },
    Server {
        name: "Imgur (anonymous)",
        url: "https://api.imgur.com/3/image",
        builtin: true,
        setup: "Needs a Client-ID",
        imgur: true,
        form_name: "image",
        url_path: "$json:data.link$",
        ..BLANK
    },
    Server {
        name: "my-sftp",
        curl: true,
        url: "sftp://files.example.com/shots/",
        public_base: "https://files.example.com/shots/",
        ..BLANK
    },
];

pub struct ServersPage {
    failure_chain: bool,
    editing: Option<Server>,
}

impl ServersPage {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self { failure_chain: true, editing: None }
    }

    fn server_row(&self, ix: usize, s: Server, cx: &mut Context<Self>) -> Div {
        // The top server is the one every upload starts on.
        let default = ix == 0;
        div()
            .h(px(56.))
            .flex()
            .items_center()
            .pl(px(5.))
            .pr(px(8.))
            .rounded(px(10.))
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(alpha(ACCENT, if default { 0.55 } else { 0.10 }))
            // Drag-to-reorder needs a drag gesture this skeleton does not have yet.
            .child(div().w(px(24.)).h(px(40.)).flex().items_center().justify_center().cursor_grab().child(icon("drag-handle", 16.)))
            .child(
                div()
                    .ml(px(4.))
                    .size(px(34.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(rgb(SECONDARY))
                    .child(icon(if s.curl { "lock" } else { "globe" }, 18.)),
            )
            .child(
                div()
                    .mx(px(12.))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child(s.name),
                            )
                            .when(default, |d| d.child(chip("Default", ACCENT)))
                            .when(!s.setup.is_empty(), |d| d.child(chip(s.setup, DANGER))),
                    )
                    .child(
                        div()
                            .text_size(px(FONT_S))
                            .text_color(TEXT_SECONDARY)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis_middle()
                            .child(s.url),
                    ),
            )
            // Sized for both buttons on every row, so Edit keeps one column at
            // the edge whether or not the row can be deleted.
            .child(
                div()
                    .w(px(2. * 38. + 2.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap(px(2.))
                    // Deleting a server is the backend's job.
                    .when(!s.builtin, |d| d.child(icon_button(("delete", ix), "line-trash")))
                    .child(icon_button(("edit", ix), "line-pencil").on_click(cx.listener(move |this, _, _, cx| {
                        this.editing = Some(s);
                        cx.notify();
                    }))),
            )
    }

    fn edit_sheet(&self, s: Server, page_h: f32, cx: &mut Context<Self>) -> AnyElement {
        fn close(this: &mut ServersPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<ServersPage>) {
            this.editing = None;
            cx.notify();
        }
        let http = !s.curl;
        let field = |text: &'static str, placeholder: &'static str| text_field(text, placeholder, false);
        let fields = div()
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .child(labeled("Name", "", field(s.name, "e.g. my-server")))
            // The list stays closed: picking a type is a backend round-trip in QML too.
            .child(labeled(
                "Type",
                "http for web APIs and public hosts, curl for FTP/SFTP and S3.",
                combo("type", if s.curl { "curl" } else { "http" }),
            ))
            .child(labeled(
                "Request URL",
                if s.curl {
                    "%file% is replaced by the file name. Without it the name is added at the end, which is what FTP and SFTP folders want."
                } else {
                    "%file% is replaced by the file name. Without it the address is sent exactly as typed."
                },
                text_field(
                    s.url,
                    if s.curl {
                        "sftp://host/path/  or  https://host/upload/%file%"
                    } else {
                        "https://host/api/upload  or  https://host/put/%file%"
                    },
                    false,
                ),
            ))
            .when(http, |d| {
                d.child(labeled("Request body", "", combo("body", "Multipart form-data (upload the file)")))
                    .child(labeled("File form field name", "", field(s.form_name, "file")))
                    .child(labeled("Extra form fields (JSON)", "", field(s.args, r#"e.g. {"reqtype":"fileupload"}"#)))
            })
            .child(labeled(
                "URL extractor",
                if s.curl {
                    "Reads the link out of what the server answers. Leave it empty for a plain file server that answers nothing, and fill in the public URL base below instead."
                } else {
                    ""
                },
                text_field(s.url_path, "$text$, $json:files[0].url$ or $regex:…$", true),
            ))
            .when(http && s.imgur, |d| {
                d.child(labeled("Imgur Client-ID", "", field(s.client_id, "e.g. 1a2b3c4d5e6f7g8"))).child(
                    div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(
                        "Unisic ships no Client-ID: it identifies the application, so a shared one would put every user on one daily cap. Register a free application at https://api.imgur.com/oauth2/addclient - pick “Anonymous usage without user authorization” - and paste its Client-ID here. Uploads stay anonymous; they never appear in your Imgur gallery.",
                    ),
                )
            })
            .when(!s.imgur, |d| {
                d.child(labeled("Headers (JSON)", "", field(s.headers, r#"e.g. {"Authorization":"Bearer x"}"#)))
            })
            .when(s.curl, |d| {
                d.child(labeled("Credentials", "", field(s.user, "user:password (curl -u)")))
                    .child(labeled(
                        "S3 region (optional)",
                        "Set for Amazon S3 or an S3-compatible store (Cloudflare R2: auto, MinIO: us-east-1): the upload is then signed with Credentials as access-key:secret-key, the request URL is the bucket address ending in /%file%, and the link is the object's address unless a public URL base is set. A public object needs the store's own policy or an x-amz-acl header.",
                        field(s.s3_region, "e.g. eu-central-1"),
                    ))
                    .child(labeled(
                        "Public URL base (optional)",
                        "Where the uploaded file is reachable from. With neither this nor a URL extractor, a curl upload succeeds but no link can be copied.",
                        field(s.public_base, "https://host/dir/"),
                    ))
            });

        let complete = !s.url.is_empty();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("sheet-scrim")
                    .absolute()
                    .inset_0()
                    .bg(alpha(MEDIA_BASE, 0.55))
                    .occlude()
                    .on_click(cx.listener(close)),
            )
            .child(
                div()
                    .id("sheet")
                    .occlude()
                    .w(px(520.))
                    // Grows with the content but never past the page; only the fields scroll.
                    .max_h(px((page_h - 2. * SPACING_L).max(0.)))
                    .flex()
                    .flex_col()
                    .py(px(SPACING_XL - 1.))
                    .rounded(px(RADIUS_XL))
                    .bg(rgb(SURFACE_HI))
                    .border_1()
                    .border_color(DIVIDER)
                    .child(
                        div()
                            .flex_none()
                            .px(px(SPACING_XL - 1.))
                            .truncate()
                            .text_size(px(FONT_XL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(if s.name.is_empty() { "New server" } else { "Edit server" }),
                    )
                    .child(
                        div()
                            .id("sheet-body")
                            .my(px(SPACING_M))
                            .px(px(SPACING_XL - 1.))
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(fields),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(SPACING_XL - 1.))
                            .flex()
                            .flex_col()
                            .gap(px(SPACING_S))
                            .when(s.curl, |d| {
                                d.child(div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(
                                    "A test upload really writes unisic-test.png to this server. Unisic cannot remove it again.",
                                ))
                            })
                            // Test upload and Save need the backend; Cancel only closes.
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(button("test", Variant::Tonal, Some("upload-cloud"), "Test upload", complete))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(SPACING_M))
                                            .child(button("cancel", Variant::Ghost, None, "Cancel", true).on_click(cx.listener(close)))
                                            .child(button("save", Variant::Filled, None, "Save", complete && !s.name.is_empty())),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ServersPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // shortcut: the page's height is the window minus main.rs's 44 px header;
        // measure the view instead if the shell grows other chrome.
        let page_h = f32::from(window.viewport_size().height) - 44.;
        let compact = page_h < 760.;
        let top = if compact { 20. } else { 28. };

        let header = div()
            .w_full()
            .max_w(px(1120.))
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
                    .child(page_title("Servers"))
                    // afterUploadCopyLink is on by default, so the longer text.
                    .child(div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(
                        "Modular uploaders: custom HTTP APIs plus FTP/SFTP via curl. When an upload returns a link, it is copied to your clipboard.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(header_button("add", "line-plus", "Add custom server").on_click(cx.listener(|this, _, _, cx| {
                        this.editing = Some(NEW);
                        cx.notify();
                    })))
                    // Opens the system file dialog and imports through the backend.
                    .child(header_button("import", "folder-open", "Import .sxcu")),
            );

        fn toggle_chain(this: &mut ServersPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<ServersPage>) {
            this.failure_chain ^= true;
            cx.notify();
        }
        let rows = SAMPLES.iter().enumerate().map(|(i, &s)| self.server_row(i, s, cx)).collect::<Vec<_>>();
        let list = div()
            .w_full()
            .max_w(px(1120.))
            .pt(px(4.))
            .pb(px(top))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_label("Upload order"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .id("chain-caption")
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .cursor_pointer()
                                    .child("Failure Chain")
                                    .on_click(cx.listener(toggle_chain)),
                            )
                            .child(mini_switch("chain", self.failure_chain).on_click(cx.listener(toggle_chain))),
                    ),
            )
            .child(
                div()
                    .text_size(px(FONT_S))
                    .text_color(TEXT_SECONDARY)
                    .when(compact, |d| d.line_clamp(2).text_ellipsis())
                    .child("Drag a server to the top to make it the default. When the default fails, the next server down the list gets the capture; servers that still need setup are skipped. A server picked by hand (right-click Upload on the capture card) is never swapped for another."),
            )
            .child(div().h(px(4.)))
            .child(div().flex().flex_col().gap(px(8.)).children(rows));

        let sheet = self.editing.map(|s| self.edit_sheet(s, page_h, cx));

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            // Close to Qt's text heights, which follow the font's own metrics.
            .line_height(relative(1.36))
            .text_color(rgb(TEXT_PRIMARY))
            .child(div().flex_none().px(px(40.)).pt(px(top)).child(header))
            .child(
                div()
                    .id("servers-list")
                    .flex_1()
                    .min_h_0()
                    .mt(px(if compact { 18. } else { 24. }))
                    .px(px(40.))
                    .overflow_y_scroll()
                    .child(list),
            )
            .children(sheet)
    }
}

// Runs of (text, is_variable) in a URL extractor value: the spans UTextField
// pills for the pattern \$(?:text|json:[^$]+|regex:[^$]+)\$.
fn var_runs(s: &str) -> Vec<(&str, bool)> {
    let mut runs = Vec::new();
    let (mut from, mut plain) = (0, 0);
    while let Some(a) = s[from..].find('$').map(|i| from + i) {
        let Some(e) = s[a + 1..].find('$').map(|i| a + 1 + i) else { break };
        let body = &s[a + 1..e];
        let var = body == "text" || ["json:", "regex:"].iter().any(|p| body.len() > p.len() && body.starts_with(p));
        if !var {
            from = a + 1;
            continue;
        }
        if plain < a {
            runs.push((&s[plain..a], false));
        }
        runs.push((&s[a..=e], true));
        (from, plain) = (e + 1, e + 1);
    }
    if plain < s.len() {
        runs.push((&s[plain..], false));
    }
    runs
}

#[cfg(test)]
mod tests {
    #[test]
    fn var_runs_pills_only_variables() {
        assert_eq!(
            super::var_runs("https://x/$json:data.link$?a"),
            [("https://x/", false), ("$json:data.link$", true), ("?a", false)]
        );
        assert_eq!(super::var_runs("$5 $text$"), [("$5 ", false), ("$text$", true)]);
        assert_eq!(super::var_runs("$json:$"), [("$json:$", false)]);
    }
}

// ---- Theme.qml tokens theme.rs does not carry yet (default "unisic" palette) ----

const SURFACE: u32 = 0x1E1B4A;
const SURFACE_TOP: u32 = 0x252158;
const SURFACE_HI: u32 = 0x221F52;
const TEXT_PRIMARY: u32 = 0xF3F0FA;
const TEXT_ON_ACCENT: u32 = 0x1B1834;
const MEDIA_BASE: u32 = 0x000000;
const DANGER: u32 = 0xFF6B81;
const TEXT_SECONDARY: Rgba = alpha(TEXT_PRIMARY, 0.62);
const TEXT_TERTIARY: Rgba = alpha(TEXT_PRIMARY, 0.40);
const DIVIDER: Rgba = alpha(TEXT_PRIMARY, 0.12);
// Qt.lighter(c, 1.12), UButton's hover.
const ACCENT_LIGHTER: u32 = 0xE0C1F0;
const TERTIARY_LIGHTER: u32 = 0x4B449C;
const RADIUS_S: f32 = 8.;
const RADIUS_M: f32 = 12.;
const RADIUS_XL: f32 = 26.;
const SPACING_XS: f32 = 3.;
const SPACING_S: f32 = 6.;
const SPACING_M: f32 = 12.;
const SPACING_L: f32 = 20.;
const SPACING_XL: f32 = 32.;
const FONT_S: f32 = 12.;
const FONT_M: f32 = 14.;
const FONT_XL: f32 = 22.;

// Theme.alpha(): the colour at opacity `a`.
const fn alpha(c: u32, a: f32) -> Rgba {
    Rgba {
        r: ((c >> 16) & 0xFF) as f32 / 255.,
        g: ((c >> 8) & 0xFF) as f32 / 255.,
        b: (c & 0xFF) as f32 / 255.,
        a,
    }
}

// ---- unisic-kit primitives this page needs that kit.rs does not have yet ----
// gpui borders take layout space and QML's do not, so paddings below are the
// QML inset minus the 1 px border.

// PageTitle.
fn page_title(text: &'static str) -> Div {
    div().truncate().text_size(px(26.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).child(text)
}

// SectionLabel.
fn section_label(text: &'static str) -> Div {
    div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(TEXT_SECONDARY).child(text.to_uppercase())
}

// HeaderButton, enabled.
fn header_button(id: &'static str, icon_name: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(36.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(13.))
        .rounded(px(8.))
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(alpha(ACCENT, 0.14))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(TEXT_PRIMARY))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(SURFACE_TOP)).border_color(alpha(ACCENT, 0.32)))
        .child(icon(icon_name, 16.))
        .child(label)
}

// UIconButton at its default 38 px, 16 px glyph.
fn icon_button(id: impl Into<ElementId>, icon_name: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(38.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_M))
        .cursor_pointer()
        .hover(|s| s.bg(alpha(ACCENT, 0.16)))
        .child(icon(icon_name, 16.))
}

// MiniSwitch. Flex places the knob, so the 1 px border of the off state
// shifts nothing.
fn mini_switch(id: &'static str, checked: bool) -> Stateful<Div> {
    let knob = if checked { 16. } else { 14. };
    div()
        .id(id)
        .w(px(36.))
        .h(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(10.))
        .cursor_pointer()
        .when(checked, |d| d.bg(rgb(ACCENT)))
        .when(!checked, |d| d.bg(rgb(SECONDARY)).border_1().border_color(alpha(ACCENT, 0.24)))
        .child(
            div()
                .ml(px(if checked { 18. } else { 2. }))
                .size(px(knob))
                .rounded_full()
                .when(checked, |d| d.bg(rgb(PRIMARY)))
                .when(!checked, |d| d.bg(TEXT_SECONDARY)),
        )
}

// The "Default" and "Needs …" chips on a server row.
fn chip(text: &'static str, color: u32) -> Div {
    div()
        .h(px(18.))
        .flex_none()
        .flex()
        .items_center()
        .px(px(5.))
        .rounded(px(9.))
        .bg(alpha(color, 0.18))
        .border_1()
        .border_color(alpha(color, 0.5))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color))
        .child(text)
}

// The edit sheet's Labeled: caption, control, optional hint.
fn labeled(label: &'static str, hint: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(SPACING_XS))
        .child(div().text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).text_color(TEXT_SECONDARY).child(label))
        .child(control)
        .when(!hint.is_empty(), |d| d.child(div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(hint)))
}

// UTextField, unfocused: gpui has no text input yet, so it shows its value
// (or placeholder) and takes no typing. `pills` draws the template-variable
// pills a VarField carries.
fn text_field(text: &'static str, placeholder: &'static str, pills: bool) -> Div {
    let base = div()
        .h(px(40.))
        .flex()
        .items_center()
        .px(px(13.))
        .rounded(px(RADIUS_M))
        .bg(rgb(SURFACE_HI))
        .border_1()
        .border_color(DIVIDER)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(px(FONT_M));
    if text.is_empty() {
        return base.child(div().flex_1().min_w_0().truncate().text_color(TEXT_TERTIARY).child(placeholder));
    }
    let runs = if pills { var_runs(text) } else { vec![(text, false)] };
    base.text_color(rgb(TEXT_PRIMARY)).children(runs.into_iter().map(|(t, var)| {
        // The pill reaches 3 px past the glyphs on each side without moving them.
        div()
            .flex_none()
            .when(var, |d| {
                d.mx(px(-3.))
                    .px(px(2.))
                    .rounded(px(RADIUS_S))
                    .bg(alpha(ACCENT, 0.18))
                    .border_1()
                    .border_color(alpha(ACCENT, 0.5))
            })
            .child(t)
    }))
}

// UComboBox with its list closed.
fn combo(id: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(40.))
        .flex()
        .items_center()
        .pl(px(13.))
        .pr(px(9.))
        .rounded(px(RADIUS_M))
        .bg(rgb(SURFACE_HI))
        .border_1()
        .border_color(DIVIDER)
        .cursor_pointer()
        .hover(|s| s.bg(rgb(TERTIARY)))
        .child(div().flex_1().min_w_0().truncate().text_size(px(FONT_M)).text_color(rgb(TEXT_PRIMARY)).child(text))
        .child(icon("chevron-down", 16.))
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Filled,
    Tonal,
    Ghost,
}

// UButton at its full 42 px, in the variants this page uses.
fn button(
    id: &'static str,
    variant: Variant,
    icon_name: Option<&'static str>,
    label: &'static str,
    enabled: bool,
) -> Stateful<Div> {
    let (bg, hover, fg) = match variant {
        Variant::Filled => (rgb(ACCENT), rgb(ACCENT_LIGHTER), rgb(TEXT_ON_ACCENT)),
        Variant::Tonal => (rgb(TERTIARY), rgb(TERTIARY_LIGHTER), rgb(TEXT_PRIMARY)),
        Variant::Ghost => (alpha(0, 0.), alpha(ACCENT, 0.14), rgb(TEXT_PRIMARY)),
    };
    let filled = variant == Variant::Filled;
    div()
        .id(id)
        .h(px(42.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .px(px(if filled { 20. } else { 19. }))
        .rounded_full()
        .bg(bg)
        .when(!filled, |d| d.border_1().border_color(DIVIDER))
        // Approximates the MultiEffect accent glow under the filled variant.
        .when(filled, |d| {
            d.shadow(vec![BoxShadow {
                color: alpha(ACCENT, 0.45 * 0.5).into(),
                offset: point(px(0.), px(3.)),
                blur_radius: px(14.),
                spread_radius: px(0.),
                inset: false,
            }])
        })
        .text_size(px(FONT_M))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(hover)))
        .when(!enabled, |d| d.opacity(0.4))
        .when_some(icon_name, |d, n| d.child(icon(n, 18.)))
        .child(label)
}
