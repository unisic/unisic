// Servers, after unisic/qml/pages/DestinationsPage.qml: the upload order, its
// failure-chain switch and the edit sheet, over unisic-upload's store.
mod draft;

use draft::Draft;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FontWeight, PathPromptOptions, SharedString, WeakEntity, Window, div,
    prelude::*, px, relative, rgb,
};
use std::{io, path::Path, sync::Arc};
use unisic_kit::{kit::*, theme::*};
use unisic_upload::{Destination, Job, Options, Uploads};

const BODY: &[&str] = &["Multipart form-data (upload the file)", "Custom JSON body"];

enum Test {
    Idle,
    Running(Arc<Job>),
    Done(Result<String, String>),
}

pub struct ServersPage {
    uploads: Uploads,
    editing: Option<Draft>,
    // Counts the sheets opened. Its fields are keyed by it, so each sheet starts from
    // the server it was opened for and not from what the last one held.
    sheet: usize,
    test: Test,
    // Why the last Save did not go through; shown in the sheet, which stays open.
    save_error: Option<SharedString>,
    // What last happened outside the sheet (an import, a failed write), and
    // whether it is an error.
    status: Option<(SharedString, bool)>,
}

impl ServersPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // One small file, read where the page is built: the list is there on the first frame.
        let uploads = Uploads::open_default().unwrap_or_else(|e| {
            let mut uploads = Uploads::open(std::env::temp_dir().join("unisic-gpui"));
            uploads.problem = Some(format!("No data folder ({e}). Servers are kept in the temporary folder for now."));
            uploads
        });
        let problem = uploads.problem.clone().or_else(|| {
            unisic_upload::find_curl()
                .is_none()
                .then(|| "The curl program was not found. Install curl: Unisic uploads through it.".to_string())
        });
        let mut this = Self {
            uploads,
            editing: None,
            sheet: 0,
            test: Test::Idle,
            save_error: None,
            status: problem.map(|p| (p.into(), true)),
        };
        this.dev(cx);
        this
    }

    /// The dev switches: what a click would do, done once when the page opens.
    fn dev(&mut self, cx: &mut Context<Self>) {
        // UNISIC_GPUI_SERVERS_EDIT=<server name, or + for a new one> opens the edit sheet.
        if let Ok(name) = std::env::var("UNISIC_GPUI_SERVERS_EDIT") {
            let draft = if name == "+" { Some(Draft::new_server()) } else { self.uploads.find(&name).map(Draft::of) };
            if let Some(draft) = draft {
                self.open_sheet(draft, cx);
            }
        }
        // UNISIC_GPUI_SERVERS_DO=test|cancel|save|chain|delete:<name>|default:<name>|import:<path>
        let Ok(action) = std::env::var("UNISIC_GPUI_SERVERS_DO") else { return };
        match action.split_once(':').unwrap_or((&action, "")) {
            ("test", _) => self.start_test(cx),
            // A test, and a second later what Cancel does while it runs.
            ("cancel", _) => {
                self.start_test(cx);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                    let _ = this.update(cx, |this, cx| this.close_sheet(cx));
                })
                .detach();
            }
            ("save", _) => self.save(cx),
            ("chain", _) => self.toggle_chain(cx),
            ("delete", name) => self.remove(name, cx),
            ("default", name) => self.make_default(name, cx),
            ("import", path) => self.import(Path::new(path), cx),
            _ => {}
        }
    }

    fn open_sheet(&mut self, draft: Draft, cx: &mut Context<Self>) {
        self.cancel_test();
        self.editing = Some(draft);
        self.sheet += 1;
        self.save_error = None;
        cx.notify();
    }

    fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.cancel_test();
        self.editing = None;
        cx.notify();
    }

    /// A test under way is stopped, its curl with it; its result is no longer wanted.
    fn cancel_test(&mut self) {
        if let Test::Running(job) = std::mem::replace(&mut self.test, Test::Idle) {
            job.cancel();
        }
    }

    /// A write to the store: a failure is shown, success shows in the list itself.
    fn stored(&mut self, result: io::Result<()>, cx: &mut Context<Self>) {
        if let Err(e) = result {
            self.status = Some((format!("Couldn't save the upload servers: {e}").into(), true));
        }
        cx.notify();
    }

    fn toggle_chain(&mut self, cx: &mut Context<Self>) {
        let options = Options { failure_chain: !self.uploads.options.failure_chain, ..self.uploads.options.clone() };
        let result = self.uploads.set_options(options);
        self.stored(result, cx);
    }

    fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        // A built-in stays: its delete button is dimmed, and this is the same rule.
        if self.uploads.find(name).is_none_or(|d| d.builtin) {
            return;
        }
        let result = self.uploads.remove_destination(name);
        self.stored(result, cx);
    }

    fn make_default(&mut self, name: &str, cx: &mut Context<Self>) {
        let result = self.uploads.set_active(name);
        self.stored(result, cx);
    }

    fn import(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.status = Some(match self.uploads.import_sxcu(path) {
            Ok(name) => (format!("Imported “{name}”").into(), false),
            Err(e) => (e.into(), true),
        });
        cx.notify();
    }

    /// The system's file dialog (on Linux the portal's FileChooser), then the import.
    /// shortcut: gpui's dialog takes no title or file filter, so it lists every
    /// file; a file that is not an uploader is refused by the import itself.
    fn pick_sxcu(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        this.import(path, cx);
                    }
                }
                Ok(Err(e)) => {
                    this.status = Some((format!("The file dialog could not be opened: {e}").into(), true));
                    cx.notify();
                }
                // Closed without a file.
                Ok(Ok(None)) | Err(_) => {}
            });
        })
        .detach();
    }

    fn start_test(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(dest)) = self.editing.as_ref().map(Draft::build) else { return };
        self.cancel_test();
        let job = Arc::new(Job::default());
        self.test = Test::Running(job.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let worker = job.clone();
            let result = cx.background_spawn(async move { unisic_upload::test_destination(&dest, &worker) }).await;
            let _ = this.update(cx, |this, cx| {
                // Only while it is still this sheet's test: closing the sheet dropped it.
                if matches!(&this.test, Test::Running(running) if Arc::ptr_eq(running, &job)) {
                    this.test = Test::Done(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.editing else { return };
        let Ok(dest) = draft.build_for_save(&self.uploads.names()) else { return };
        let original = draft.original().to_string();
        // In place: a renamed server keeps its rank.
        match self.uploads.save_destination(dest, &original) {
            Ok(()) => self.close_sheet(cx),
            Err(e) => {
                self.save_error = Some(format!("Couldn't save the upload servers: {e}").into());
                cx.notify();
            }
        }
    }

    fn server_row(&self, ix: usize, s: &Destination, cx: &mut Context<Self>) -> Div {
        // The top server is the one every upload starts on.
        let default = ix == 0;
        let name = SharedString::from(s.name.clone());
        let (for_default, for_delete, draft) = (name.clone(), name.clone(), Draft::of(s));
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
            // shortcut: no drag-to-reorder, the star button moves a server to the top;
            // upgrade when the kit has a drag gesture.
            .child(div().w(px(24.)).h(px(40.)).flex().items_center().justify_center().child(icon("drag-handle", 16.)))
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
                    .child(icon(if s.is_curl() { "lock" } else { "globe" }, 18.)),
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
                                    .child(name.clone()),
                            )
                            .when(default, |d| d.child(chip("Default", ACCENT)))
                            .when(!s.needs().is_empty(), |d| d.child(chip(s.needs(), DANGER))),
                    )
                    .child(
                        div()
                            .text_size(px(FONT_S))
                            .text_color(TEXT_SECONDARY)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis_middle()
                            // The address may carry a login or a key in its query.
                            .child(unisic_upload::redact(&s.request_url)),
                    ),
            )
            // Every row has all three, so each keeps its column: one that does not
            // apply (the default's star, a built-in's delete) is dimmed, not gone.
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap(px(2.))
                    .child(if s.builtin {
                        icon_button_inert(("delete", ix), "line-trash", 16.).into_any_element()
                    } else {
                        icon_button(("delete", ix), "line-trash", 16., false)
                            .aria_label(format!("Delete {name}"))
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(&for_delete, cx)))
                            .into_any_element()
                    })
                    .child(if default {
                        icon_button_inert(("default", ix), "star-filled", 16.).into_any_element()
                    } else {
                        icon_button(("default", ix), "star", 16., false)
                            .aria_label(format!("Make {name} the default"))
                            .on_click(cx.listener(move |this, _, _, cx| this.make_default(&for_default, cx)))
                            .into_any_element()
                    })
                    .child(
                        icon_button(("edit", ix), "line-pencil", 16., false)
                            .aria_label(format!("Edit {name}"))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_sheet(draft.clone(), cx))),
                    ),
            )
    }

    // The result of a test upload, on top of the sheet's fields.
    fn test_banner(&self) -> Option<Div> {
        let (color, title, detail, link) = match &self.test {
            Test::Idle => return None,
            Test::Running(_) => (TEXT_SECONDARY, "Testing the upload…", "", ""),
            Test::Done(Ok(url)) if url.is_empty() => (
                rgb(SUCCESS),
                "Upload worked, but no link came back. Set a public URL base so the copied link points at the uploaded file.",
                "",
                "",
            ),
            Test::Done(Ok(url)) => (rgb(SUCCESS), "Upload worked. The server answered with:", "", url.as_str()),
            Test::Done(Err(e)) => (rgb(DANGER), "Upload failed", e.as_str(), ""),
        };
        let running = matches!(self.test, Test::Running(_));
        Some(
            div()
                .p(px(SPACING_M - 1.))
                .rounded(px(RADIUS_M))
                .bg(rgb(SURFACE))
                .border_1()
                .border_color(if running { DIVIDER } else { color })
                .flex()
                .flex_col()
                .gap(px(SPACING_XS))
                .child(div().text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).text_color(color).child(title))
                .when(!link.is_empty(), |d| d.child(div().text_size(px(FONT_M)).text_color(rgb(ACCENT)).child(link.to_string())))
                .when(!detail.is_empty(), |d| {
                    d.child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(detail.to_string()))
                }),
        )
    }

    fn edit_sheet(&self, s: &Draft, page_h: f32, cx: &mut Context<Self>) -> AnyElement {
        fn close(this: &mut ServersPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<ServersPage>) {
            this.close_sheet(cx);
        }
        let http = !s.curl;
        let (imgur, vgy_me, multipart) = (s.imgur(), s.vgy_me(), http && s.body == 0);
        let (page, sheet) = (cx.weak_entity(), self.sheet);
        let field = |id: &'static str, text: &str, placeholder: &'static str, set: fn(&mut Draft) -> &mut String| {
            text_field((id, sheet), text.to_string(), placeholder, "").w_full().on_change(typed(&page, set))
        };
        let note = |text: &'static str| div().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(text);
        let pick = |set: fn(&mut Draft, usize)| {
            cx.listener(move |this, &ix: &usize, _, cx| {
                if let Some(draft) = &mut this.editing {
                    set(draft, ix);
                }
                this.save_error = None;
                cx.notify();
            })
        };
        let fields = div()
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .children(self.test_banner())
            .child(labeled("Name", "", field("name", &s.name, "e.g. my-server", |d| &mut d.name)))
            .child(labeled(
                "Type",
                "http for web APIs and public hosts, curl for FTP/SFTP and S3.",
                combo_box("type", &["http", "curl"], s.curl as usize).on_select(pick(|d, ix| d.curl = ix == 1)).w_full(),
            ))
            .child(labeled(
                "Request URL",
                if s.curl {
                    "%file% is replaced by the file name. Without it the name is added at the end, which is what FTP and SFTP folders want."
                } else {
                    "%file% is replaced by the file name. Without it the address is sent exactly as typed."
                },
                field(
                    "url",
                    &s.url,
                    if s.curl {
                        "sftp://host/path/  or  https://host/upload/%file%"
                    } else {
                        "https://host/api/upload  or  https://host/put/%file%"
                    },
                    |d| &mut d.url,
                ),
            ))
            .when(http, |d| {
                d.child(labeled("Request body", "", combo_box("body", BODY, s.body).on_select(pick(|d, ix| d.body = ix)).w_full()))
            })
            .when(multipart, |d| {
                d.child(labeled("File form field name", "", field("form-name", &s.form_name, "file", |d| &mut d.form_name)))
            })
            .when(http && s.body == 1, |d| {
                d.child(labeled(
                    "JSON body",
                    "$base64$ is the file itself, $filename$ its name, $mime$ its type.",
                    field("data", &s.data, r#"e.g. {"image":"$base64$","name":"$filename$"}"#, |d| &mut d.data),
                ))
            })
            .when(multipart && !vgy_me, |d| {
                d.child(labeled(
                    "Extra form fields (JSON)",
                    "",
                    field("args", &s.args, r#"e.g. {"reqtype":"fileupload"}"#, |d| &mut d.args),
                ))
            })
            .when(multipart && vgy_me, |d| {
                d.child(labeled("vgy.me user key", "", field("user-key", &s.user_key, "e.g. your-user-key", |d| &mut d.user_key)))
                    .child(note(
                        "User key from https://vgy.me/account/details#userkeys. Required because vgy.me does not allow anonymous uploads.",
                    ))
            })
            .child(labeled(
                "URL extractor",
                if s.curl {
                    "Reads the link out of what the server answers. Leave it empty for a plain file server that answers nothing, and fill in the public URL base below instead."
                } else {
                    ""
                },
                token_field(("url-path", sheet), s.url_path.clone(), var_runs, "$text$, $json:files[0].url$ or $regex:…$", "")
                    .w_full()
                    .on_change(typed(&page, |d| &mut d.url_path)),
            ))
            .when(imgur, |d| {
                d.child(labeled("Imgur Client-ID", "", field("client-id", &s.client_id, "e.g. 1a2b3c4d5e6f7g8", |d| &mut d.client_id)))
                    .child(note(
                        "Unisic ships no Client-ID: it identifies the application, so a shared one would put every user on one daily cap. Register a free application at https://api.imgur.com/oauth2/addclient - pick “Anonymous usage without user authorization” - and paste its Client-ID here. Uploads stay anonymous; they never appear in your Imgur gallery.",
                    ))
            })
            .when(!imgur, |d| {
                d.child(labeled(
                    "Headers (JSON)",
                    "",
                    field("headers", &s.headers, r#"e.g. {"Authorization":"Bearer x"}"#, |d| &mut d.headers),
                ))
            })
            .when(s.curl, |d| {
                d.child(labeled("Credentials", "", field("user", &s.user, "user:password (curl -u)", |d| &mut d.user)))
                    .child(labeled(
                        "S3 region (optional)",
                        "Set for Amazon S3 or an S3-compatible store (Cloudflare R2: auto, MinIO: us-east-1): the upload is then signed with Credentials as access-key:secret-key, the request URL is the bucket address ending in /%file%, and the link is the object's address unless a public URL base is set. A public object needs the store's own policy or an x-amz-acl header.",
                        field("s3-region", &s.s3_region, "e.g. eu-central-1", |d| &mut d.s3_region),
                    ))
                    .child(labeled(
                        "Public URL base (optional)",
                        "Where the uploaded file is reachable from. With neither this nor a URL extractor, a curl upload succeeds but no link can be copied.",
                        field("public-base", &s.public_base, "https://host/dir/", |d| &mut d.public_base),
                    ))
            });

        // Save and Test are always there. What is missing dims them and is said in
        // the line above, which keeps its height so the buttons do not move.
        let testing = matches!(self.test, Test::Running(_));
        let test_problem = s.build().err();
        let save_problem = s.build_for_save(&self.uploads.names()).err();
        let said = self.save_error.clone().or_else(|| save_problem.clone().map(Into::into)).unwrap_or_default();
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
                            .child(if s.original().is_empty() { "New server" } else { "Edit server" }),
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
                                d.child(note(
                                    "A test upload really writes unisic-test.png to this server. Unisic cannot remove it again.",
                                ))
                            })
                            .child(div().h(px(17.)).truncate().text_size(px(FONT_S)).text_color(rgb(DANGER)).child(said))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        button(
                                            "test",
                                            if testing { "Testing…" } else { "Test upload" },
                                            "upload-cloud",
                                            Variant::Tonal,
                                            false,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| this.start_test(cx)))
                                        .when(testing || test_problem.is_some(), |b| disabled(b, 0.4)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(SPACING_M))
                                            .child(button("cancel", "Cancel", "", Variant::Ghost, false).on_click(cx.listener(close)))
                                            .child(
                                                button("save", "Save", "", Variant::Filled, false)
                                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                                                    .when(save_problem.is_some(), |b| disabled(b, 0.4)),
                                            ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

// A page that goes away takes its test upload with it.
impl Drop for ServersPage {
    fn drop(&mut self) {
        self.cancel_test();
    }
}

/// A field's `on_change`: the text goes into the draft, and the page redraws, since
/// what is typed decides which fields apply and whether Save and Test do.
fn typed(
    page: &WeakEntity<ServersPage>,
    set: fn(&mut Draft) -> &mut String,
) -> impl Fn(&str, &mut Window, &mut App) + 'static {
    let page = page.clone();
    move |text, _, cx| {
        let _ = page.update(cx, |this, cx| {
            if let Some(draft) = &mut this.editing {
                *set(draft) = text.into();
                this.save_error = None;
                cx.notify();
            }
        });
    }
}

impl Render for ServersPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, page_h) = page_size(window);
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
                    .child(div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(if self.uploads.options.copy_link {
                        "Modular uploaders: custom HTTP APIs plus FTP/SFTP via curl. When an upload returns a link, it is copied to your clipboard."
                    } else {
                        "Modular uploaders: custom HTTP APIs plus FTP/SFTP via curl."
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(header_button("add", "Add custom server", "line-plus", "").on_click(cx.listener(|this, _, _, cx| {
                        this.open_sheet(Draft::new_server(), cx);
                    })))
                    .child(
                        header_button("import", "Import .sxcu", "folder-open", "")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_sxcu(cx))),
                    ),
            );

        fn toggle_chain(this: &mut ServersPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<ServersPage>) {
            this.toggle_chain(cx);
        }
        let rows = self.uploads.destinations.iter().enumerate().map(|(i, s)| self.server_row(i, s, cx)).collect::<Vec<_>>();
        let list = div()
            .w_full()
            .max_w(px(1120.))
            .pt(px(4.))
            .pb(px(top))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(self.status.clone().map(|(text, error)| {
                div().text_size(px(13.)).text_color(rgb(if error { DANGER } else { SUCCESS })).child(text)
            }))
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
                            .child(
                                mini_switch("chain", self.uploads.options.failure_chain)
                                    .aria_label("Failure Chain")
                                    .on_click(cx.listener(toggle_chain)),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(FONT_S))
                    .text_color(TEXT_SECONDARY)
                    .when(compact, |d| d.line_clamp(2).text_ellipsis())
                    .child("The server on top is the default; the star moves a server there. When the default fails, the next server down the list gets the capture; servers that still need setup are skipped. A server picked by hand (right-click Upload on the capture card) is never swapped for another."),
            )
            .child(div().h(px(4.)))
            .when(rows.is_empty(), |d| {
                d.child(div().text_size(px(13.)).text_color(TEXT_SECONDARY).child(
                    "No upload destinations yet. Add one to send captures straight to your own server or a public host.",
                ))
            })
            .child(div().flex().flex_col().gap(px(8.)).children(rows));

        let sheet = self.editing.clone().map(|s| self.edit_sheet(&s, page_h, cx));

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

// ---- unisic-kit primitives this page needs that kit.rs does not have yet ----
// gpui borders take layout space and QML's do not, so paddings below are the
// QML inset minus the 1 px border.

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
