//! The sheet with the server's settings: the account's own cleanup and, for an admin, what
//! the server keeps and how much of it. The rest of them is in the browser.

use crate::{Confirm, FunicPage};
use gpui::{AnyElement, Context, Div, Entity, FontWeight, div, prelude::*, px};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use unisic_i18n::{arg, tr};
use unisic_kit::{
    combo::combo_box,
    feedback::{show_toast, tip},
    input::{TextInput, text_field},
    kit::*,
    theme::*,
    tiles::sheet,
};
use unisic_upload::{
    Job,
    funic::{Fail, Options, Server, ServerOptions},
};

/// The ages the server takes, in days.
const DAYS: [u32; 6] = [0, 7, 30, 90, 180, 365];
const AGES: [&str; 6] = ["Never", "7 days", "30 days", "90 days", "180 days", "365 days"];
/// Each is 1024 of the one before.
const UNITS: [&str; 3] = ["MB", "GB", "TB"];

/// The server's name of a size, its label and what it does.
const SIZES: [(&str, &str, &str); 4] = [
    ("max_mb", "Largest file", "Uploads over this are refused."),
    ("total_mb", "Space for all files", "All accounts together, the trash included."),
    ("signup_quota_mb", "Space for new accounts", "What an account made by signing up starts with."),
    ("signup_transfer_mb", "Transfer for new accounts", "What the files of such an account may send out in a month."),
];

fn sizes(of: &ServerOptions) -> [u64; 4] {
    [of.max_mb, of.total_mb, of.signup_quota_mb, of.signup_transfer_mb]
}

/// `mb` as it is typed: a number and its place in `UNITS`. No limit is an empty field.
fn typed(mb: u64) -> (String, usize) {
    if mb == 0 {
        return (String::new(), 1);
    }
    let unit = (1..3).rev().find(|u| mb >> (10 * u) > 0 && (mb * 100).trailing_zeros() >= 10 * *u as u32).unwrap_or(0);
    ((mb as f64 / (1u64 << (10 * unit)) as f64).to_string(), unit)
}

/// The MB of a typed size, None when it is none. A unit typed with it, as in `10GB`, wins over
/// the chosen one, and what is over zero never becomes zero, which is no limit.
fn megabytes(text: &str, unit: usize) -> Option<u64> {
    let text = text.trim().to_lowercase().replace(',', ".");
    if text.is_empty() {
        return Some(0);
    }
    let number = text.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' ');
    let unit = match text[number.len()..].trim() {
        "" => unit,
        "m" | "mb" | "mib" => 0,
        "g" | "gb" | "gib" => 1,
        "t" | "tb" | "tib" => 2,
        _ => return None,
    };
    let size = number.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.)?;
    Some(((size * (1u64 << (10 * unit)) as f64).round() as u64).max(u64::from(size > 0.)))
}

/// What the server is asked to change: only what is not as it was.
fn patch(was: &ServerOptions, compress: Option<bool>, keep_originals: bool, now: [u64; 4]) -> Map<String, Value> {
    let mut patch = Map::new();
    if compress != was.compress {
        patch.insert("compress".into(), json!(compress));
    }
    if keep_originals != was.keep_originals {
        patch.insert("keep_originals".into(), json!(keep_originals));
    }
    for ((key, ..), (was, now)) in SIZES.into_iter().zip(sizes(was).into_iter().zip(now)) {
        if was != now {
            patch.insert(key.into(), json!(now));
        }
    }
    patch
}

/// What the open sheet holds. A refresh of the page leaves it alone.
pub struct Settings {
    was: Options,
    /// A place in `DAYS`.
    tidy: usize,
    compress: Option<bool>,
    keep_originals: bool,
    /// The fields of `SIZES`, each with a place in `UNITS`.
    sizes: Vec<(Entity<TextInput>, usize)>,
    /// Being asked about or saved. The answer to a sheet closed meanwhile finds another here.
    busy: Option<Arc<Job>>,
    error: Option<String>,
}

impl Settings {
    /// The cleanup chosen, when it is not the one there was.
    fn new_tidy(&self) -> Option<u32> {
        let was = self.was.tidy?;
        Some(DAYS[self.tidy]).filter(|_| self.tidy != age(was))
    }
}

fn age(days: u32) -> usize {
    DAYS.iter().position(|d| *d == days).unwrap_or(0)
}

impl FunicPage {
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        let Some(was) = self.options.clone() else { return };
        self.sheet_scroll.set_offset(Default::default());
        let server = was.server.clone().unwrap_or_default();
        let fields = if was.server.is_some() { sizes(&server).to_vec() } else { Vec::new() };
        let sizes = fields.into_iter().zip(SIZES).map(|(mb, (id, ..))| {
            let (text, unit) = typed(mb);
            (cx.new(|cx| TextInput::new(&id.into(), &text, cx)), unit)
        });
        self.settings = Some(Settings {
            tidy: age(was.tidy.unwrap_or(0)),
            compress: server.compress,
            keep_originals: server.keep_originals,
            sizes: sizes.collect(),
            busy: None,
            error: None,
            was,
        });
        self.refocus = true;
        cx.notify();
    }

    fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        self.refocus = true;
        cx.notify();
    }

    fn set(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        if let Some(s) = &mut self.settings {
            change(s);
            s.error = None;
        }
        cx.notify();
    }

    /// `tidy:2`, `compress`, `originals` or `<size>:<text>`, for the steps of `UNISIC_FUNIC`.
    pub(crate) fn dev_set(&mut self, what: &str, cx: &mut Context<Self>) {
        let (name, value) = what.split_once(':').unwrap_or((what, ""));
        let field = SIZES.iter().position(|(id, ..)| *id == name).map(|i| (i, cx.new(|cx| TextInput::new(&name.to_string().into(), value, cx))));
        self.set(cx, |s| match (name, field) {
            ("tidy", _) => s.tidy = value.parse().unwrap_or(0).min(DAYS.len() - 1),
            ("compress", _) => s.compress = s.compress.map(|on| !on),
            ("originals", _) => s.keep_originals = !s.keep_originals,
            (_, Some((i, field))) if i < s.sizes.len() => s.sizes[i].0 = field,
            _ => {}
        });
    }

    /// What Save sends, or why it cannot.
    fn settings_patch(&self, cx: &Context<Self>) -> Option<Result<Map<String, Value>, String>> {
        let s = self.settings.as_ref()?;
        let Some(was) = &s.was.server else { return Some(Ok(Map::new())) };
        let mut now = [0; 4];
        for (i, (input, unit)) in s.sizes.iter().enumerate() {
            match megabytes(input.read(cx).text(), *unit) {
                // Only the largest file has to have a limit.
                Some(mb) if mb > 0 || i > 0 => now[i] = mb,
                _ => return Some(Err(arg(tr("%1: type a size, such as 10 GB"), &[&tr(SIZES[i].1)]))),
            }
        }
        Some(Ok(patch(was, s.compress, s.keep_originals, now)))
    }

    /// Saves, after a question when that moves files to the trash.
    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.as_ref().is_none_or(|s| s.busy.is_some()) {
            return;
        }
        let Some(patch) = self.settings_patch(cx) else { return };
        let tidy = self.settings.as_ref().and_then(Settings::new_tidy);
        match (patch, tidy) {
            (Err(e), _) => {
                self.settings.iter_mut().for_each(|s| s.error = Some(e.clone()));
                cx.notify();
            }
            (Ok(patch), None) if patch.is_empty() => self.close_settings(cx),
            (Ok(_), Some(days)) if days > 0 => self.work(cx, move |server, job| server.tidy_count(days, job), |this, files, cx| {
                if files == 0 {
                    return this.send_settings(cx);
                }
                this.confirm = Some(Confirm::Tidy(files));
                this.refocus = true;
            }),
            _ => self.send_settings(cx),
        }
    }

    pub(crate) fn send_settings(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(patch)) = self.settings_patch(cx) else { return };
        let tidy = self.settings.as_ref().and_then(Settings::new_tidy);
        self.work(
            cx,
            move |server, job| {
                if !patch.is_empty() {
                    server.set_options(patch.into(), job)?;
                }
                tidy.map_or(Ok(()), |days| server.set_tidy(days, job))
            },
            |this, (), cx| this.close_settings(cx),
        );
    }

    /// Asks the server something for the sheet; it goes through even when the sheet is closed.
    fn work<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        ask: impl FnOnce(&Server, &Job) -> Result<T, Fail> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let (Some(server), Some(s)) = (self.server.clone(), &mut self.settings) else { return };
        let job = Arc::new(Job::default());
        (s.busy, s.error) = (Some(job.clone()), None);
        let work = job.clone();
        let done = cx.background_spawn(async move { ask(&server, &work) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            cx.update(|cx| {
                let failed = done.as_ref().err().map(Fail::text);
                let shown = this.update(cx, |this, cx| {
                    cx.notify();
                    this.ask(cx);
                    let Some(s) = this.settings.as_mut().filter(|s| s.busy.as_ref().is_some_and(|b| Arc::ptr_eq(b, &job))) else { return false };
                    s.busy = None;
                    match done {
                        Ok(got) => then(this, got, cx),
                        Err(e) => s.error = Some(e.text()),
                    }
                    true
                });
                if let Some(e) = failed.filter(|_| !shown.unwrap_or(false)) {
                    show_toast(cx, e, true);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn settings_sheet(&self, page_h: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (s, server) = (self.settings.as_ref()?, self.server.as_ref()?);
        let tidy = if s.was.tidy.is_some() {
            let ages = combo_box("funic-tidy", &AGES, s.tidy).label(|_, a| tr(a)).aria_label(tr("Move old files to the trash")).w(px(FIELD + 8. + UNIT));
            row("Move old files to the trash", "Files without a star that are older than this.", ages.on_select(cx.listener(|this, ix: &usize, _, cx| this.set(cx, |s| s.tidy = *ix))))
        } else {
            row("Move old files to the trash", "Part of the paid plans.", div())
        };
        let mut body = div().flex().flex_col().gap(px(SPACING_L)).child(tidy);
        if s.was.server.is_some() {
            body = body.child(div().pt(px(SPACING_S)).child(field_label(tr("For the whole server"))));
            if let Some(on) = s.compress {
                let toggle = switch("funic-compress", on).aria_label(tr("Compress new uploads"));
                body = body.child(row(
                    "Compress new uploads",
                    "Off keeps every file exactly as it was uploaded.",
                    toggle.on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.compress = Some(!on)))),
                ));
            }
            let on = s.keep_originals;
            let toggle = switch("funic-originals", on).aria_label(tr("Preserve original files"));
            let originals = |toggle| row("Preserve original files", "Keeps the uploaded file next to the compressed one. Takes more space.", toggle);
            body = body.child(if s.compress == Some(false) {
                disabled(originals(toggle), 0.45)
            } else {
                originals(toggle.on_click(cx.listener(move |this, _, _, cx| this.set(cx, |s| s.keep_originals = !on))))
            });
        }
        for (i, ((input, unit), (id, label, help))) in s.sizes.iter().zip(SIZES).enumerate() {
            let empty = if i == 0 { "" } else { tr("No limit") };
            let field = text_field(id, "", empty, "").input(input).aria_label(tr(label)).w(px(FIELD)).on_change(cx.listener(|this, _: &str, _, cx| this.set(cx, |_| {})));
            let units = combo_box(("funic-unit", i), &UNITS, *unit).label(|_, u| u).aria_label(format!("{}: {}", tr(label), UNITS[*unit])).w(px(UNIT));
            let units = units.on_select(cx.listener(move |this, ix: &usize, _, cx| this.set(cx, |s| s.sizes[i].1 = *ix)));
            body = body.child(row(label, help, div().flex().gap(px(8.)).child(field).child(units)));
        }
        let site = format!("{}/app/{}", server.origin, if s.was.server.is_some() { "admin" } else { "settings" });
        let body = body.child(div().child(link("funic-all-settings", tr("All settings in the browser")).on_click(move |_, _, cx| cx.open_url(&site))));
        // Always as high as the buttons, so an error moves nothing.
        let error = div().id("funic-settings-error").flex_1().min_w_0().h(px(36.)).flex().items_center().children(s.error.clone().map(|e| {
            div().id("funic-error-text").line_clamp(2).text_ellipsis().text_size(px(FONT_S)).text_color(rgb(DANGER)).tooltip(tip(e.clone())).child(e)
        }));
        let busy = s.busy.is_some();
        let footer = div()
            .flex()
            .items_center()
            .gap(px(SPACING_M))
            .child(error)
            .child(button("funic-cancel", tr("Cancel"), "", Variant::Ghost, false).on_click(cx.listener(|this, _, _, cx| this.close_settings(cx))))
            .child(button("funic-save", if busy { tr("Saving…") } else { tr("Save") }, "", Variant::Filled, false).map(|b| {
                if busy { disabled(b, 0.4) } else { b.on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))) }
            }));
        let page = cx.weak_entity();
        let title = format!("{} · {}", tr("Settings"), server.host());
        Some(sheet(title, body, footer, (&self.sheet_focus, &self.sheet_scroll), page_h, move |_, cx| {
            let _ = page.update(cx, |this, cx| this.close_settings(cx));
        }))
    }
}

/// How wide a size's number and its unit are.
const FIELD: f32 = 104.;
const UNIT: f32 = 84.;

fn row(label: &'static str, help: &'static str, control: impl IntoElement) -> Div {
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(px(FONT_M)).font_weight(FontWeight::MEDIUM).child(tr(label)))
        .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(tr(help)));
    div().flex().items_center().gap(px(SPACING_L)).child(text).child(div().flex_none().child(control))
}

#[cfg(test)]
#[test]
fn a_size_reads_back_as_it_was_and_only_changes_are_sent() {
    for (mb, text, unit) in [(0, "", 1), (500, "500", 0), (1000, "1000", 0), (4096, "4", 1), (1536, "1.5", 1), (1 << 20, "1", 2), (10 << 10, "10", 1)] {
        assert_eq!(typed(mb), (text.to_string(), unit));
        assert_eq!(megabytes(text, unit), Some(mb));
    }
    for (text, mb) in [("10GB", Some(10240)), (" 1,5 tb ", Some(1_572_864)), ("20", Some(20)), ("0.1 MB", Some(1)), ("0", Some(0)), ("ten", None), ("-5", None), ("5 kb", None), ("inf", None), ("ż", None)] {
        assert_eq!(megabytes(text, 0), mb, "{text}");
    }
    let was = ServerOptions { compress: Some(true), max_mb: 4096, ..Default::default() };
    assert!(patch(&was, Some(true), false, [4096, 0, 0, 0]).is_empty());
    assert_eq!(Value::Object(patch(&was, Some(false), false, [500, 0, 0, 0])), json!({ "compress": false, "max_mb": 500 }));
}
