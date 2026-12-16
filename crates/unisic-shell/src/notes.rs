// The "What's new" dialog, after UPatchNotes.qml: this version's section of the bundled
// CHANGELOG.md, in English or Polish.

use unisic_i18n::{arg, tr};
use std::ops::Range;

use gpui::{AnyElement, Context, FontWeight, HighlightStyle, InteractiveText, MouseButton, SharedString, StyledText, Window, div, prelude::*, px};
use unisic_kit::kit::{AnimateExt, Variant, button, icon};
use unisic_kit::theme::*;

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

pub(crate) struct Notes {
    polish: bool,
}

/// AppContext::changelogVersion: a dev build runs the next release's code, so it shows
/// the newest section; the file is newest first.
pub fn version() -> &'static str {
    let newest = CHANGELOG.lines().find_map(|l| l.trim().strip_prefix("## ")).map(str::trim);
    newest.filter(|_| cfg!(debug_assertions)).unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// App.patchNotesUnseen: this version's notes were not opened yet.
pub fn unseen(s: &unisic_settings::Settings) -> bool {
    s.last_seen_version() != env!("CARGO_PKG_VERSION")
}

/// The one action of the header's version chip and the Settings version row.
pub fn open(cx: &mut gpui::App) {
    crate::dialogs::show(crate::dialogs::Dialog::Notes, cx);
    unisic_kit::settings::update(cx, |s| s.set_last_seen_version(env!("CARGO_PKG_VERSION").into()));
}

/// App.buildNumber: the CI run that built this (UNISIC_BUILD_NUMBER at build time, as the
/// original's CMake takes it), or "dev".
pub fn build_number() -> &'static str {
    option_env!("UNISIC_BUILD_NUMBER").filter(|n| !n.is_empty()).unwrap_or("dev")
}

/// App.buildDate: UNISIC_BUILD_DATE at build time, if given.
// shortcut: the original falls back to the HEAD commit's date; a build script with git
// would do the same.
pub fn build_date() -> Option<&'static str> {
    option_env!("UNISIC_BUILD_DATE").filter(|d| !d.is_empty())
}

/// The second line of the version chip's tip: "build 412 · 20250101-1200", or "dev".
pub fn build() -> String {
    let number = match build_number() {
        "dev" => "dev".into(),
        n => format!("build {n}"),
    };
    build_date().map_or(number.clone(), |date| format!("{number} · {date}"))
}

/// AppContext::changelog: the lines under "## <version>" and its "### <language>".
fn changelog(md: &str, version: &str, polish: bool) -> String {
    let (version, lang) = (format!("## {version}"), if polish { "### Polski" } else { "### English" });
    let (mut in_version, mut in_lang) = (false, false);
    let mut body = Vec::new();
    for line in md.lines() {
        let t = line.trim();
        if t.starts_with("### ") {
            in_lang = in_version && t == lang;
        } else if t.starts_with("## ") {
            if in_version {
                break;
            }
            in_version = t == version;
            in_lang = false;
        } else if in_version && in_lang {
            body.push(line);
        }
    }
    body.join("\n").trim().to_owned()
}

#[derive(Debug, PartialEq)]
struct Section {
    name: String,
    items: Vec<(String, String)>,
}

/// "**Name**" opens a section, "- **Title**: body" is an item, and a line that is
/// neither continues the item above it or, before any item, is the lead text.
fn parse(md: &str) -> (String, Vec<Section>) {
    let (mut pre, mut sections) = (Vec::new(), Vec::<Section>::new());
    let mut in_item = false;
    for line in md.lines().map(str::trim) {
        if line.is_empty() {
            in_item = false;
            continue;
        }
        let heading = line.strip_suffix(':').unwrap_or(line).strip_prefix("**").and_then(|l| l.strip_suffix("**"));
        if let Some(name) = heading.filter(|n| !n.is_empty() && !n.contains('*')) {
            sections.push(Section { name: name.to_owned(), items: Vec::new() });
            in_item = false;
            continue;
        }
        let item = line.strip_prefix(['-', '*']).filter(|rest| rest.starts_with(char::is_whitespace)).map(str::trim_start);
        if let Some(body) = item {
            // The title is at least one char long, so the search starts past it.
            let first = body.strip_prefix("**").and_then(|b| b.chars().next()).map_or(0, char::len_utf8);
            let titled = body.strip_prefix("**").and_then(|b| b[first..].find("**").map(|at| (&b[..first + at], &b[first + at + 2..])));
            let (title, body) = titled.map_or(("", body), |(t, rest)| (t, rest.strip_prefix(':').unwrap_or(rest).trim_start()));
            if sections.is_empty() {
                sections.push(Section { name: String::new(), items: Vec::new() });
            }
            sections.last_mut().expect("just filled").items.push((title.to_owned(), body.to_owned()));
            in_item = true;
        } else if let Some(item) = sections.last_mut().and_then(|s| s.items.last_mut()).filter(|_| in_item) {
            item.1 = format!("{} {line}", item.1);
        } else {
            pre.push(line);
        }
    }
    (pre.join("\n"), sections)
}

// UPatchNotes.sectionKind and kindColor: English and Polish names of a category.
fn tint(name: &str) -> gpui::Rgba {
    let n = name.to_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| n.starts_with(p));
    if n == "new" || starts(&["now"]) {
        rgb(RELEASE_NEW)
    } else if n == "fixed" || starts(&["napraw", "popraw"]) {
        rgb(RELEASE_FIXED)
    } else if n == "improved" || starts(&["ulepsz"]) {
        rgb(RELEASE_IMPROVED)
    } else if n == "changed" || starts(&["zmien", "zmian"]) {
        rgb(RELEASE_CHANGED)
    } else if n == "removed" || starts(&["usun"]) {
        rgb(RELEASE_REMOVED)
    } else {
        TEXT_SECONDARY.rgba()
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Mark {
    Bold,
    Code,
    Link,
}

/// The inline Markdown the release notes use: **bold**, `code`, <kbd>key</kbd> and
/// [text](url). Returns the text without the marks, the marked ranges, and the links.
fn inline(md: &str) -> (String, Vec<(Range<usize>, Mark)>, Vec<(Range<usize>, String)>) {
    let (mut out, mut marks, mut links) = (String::new(), Vec::new(), Vec::new());
    let mut rest = md;
    'next: while !rest.is_empty() {
        for (open, close, mark) in [("**", "**", Mark::Bold), ("`", "`", Mark::Code), ("<kbd>", "</kbd>", Mark::Code)] {
            if let Some((inner, after)) = rest.strip_prefix(open).and_then(|r| r.split_once(close)).filter(|(inner, _)| !inner.is_empty()) {
                marks.push((out.len()..out.len() + inner.len(), mark));
                out.push_str(inner);
                rest = after;
                continue 'next;
            }
        }
        let link = rest.strip_prefix('[').and_then(|r| r.split_once("](")).and_then(|(text, r)| Some((text, r.split_once(')')?)));
        if let Some((text, (url, after))) = link.filter(|(text, (url, _))| !text.contains(['[', ']']) && !url.contains(char::is_whitespace)) {
            let range = out.len()..out.len() + text.len();
            marks.push((range.clone(), Mark::Link));
            links.push((range, url.to_owned()));
            out.push_str(text);
            rest = after;
            continue;
        }
        let c = rest.chars().next().expect("not empty");
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    (out, marks, links)
}

// shortcut: code and keys are drawn in the primary colour, not in a monospace font
// (a text run here takes a colour and a weight, no family); split the text into
// elements if release notes start to lean on code spans.
fn markdown(id: (&'static str, usize), md: &str) -> AnyElement {
    let (text, marks, links) = inline(md);
    let styles = marks.into_iter().map(|(range, mark)| {
        let style = match mark {
            Mark::Bold => HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() },
            Mark::Code => HighlightStyle { color: Some(rgb(TEXT_PRIMARY).into()), ..Default::default() },
            Mark::Link => HighlightStyle { color: Some(rgb(ACCENT).into()), ..Default::default() },
        };
        (range, style)
    });
    let styled = StyledText::new(text).with_highlights(styles);
    if links.is_empty() {
        return styled.into_any_element();
    }
    let (ranges, urls): (Vec<_>, Vec<_>) = links.into_iter().unzip();
    InteractiveText::new(id, styled).on_click(ranges, move |i, _, cx| cx.open_url(&urls[i])).into_any_element()
}

impl Notes {
    /// Starts in Polish when the interface language is Polish.
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let language = unisic_kit::settings::get(cx).ui_language();
        let system = || ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty())).unwrap_or_default();
        Self { polish: language == "pl" || (language == "system" && system().starts_with("pl")) }
    }
}

impl Render for Notes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notes = changelog(CHANGELOG, version(), self.polish);
        let (pre, sections) = parse(&notes);

        let lang = |code: &'static str, polish: bool, selected: bool| {
            div()
                .id(code)
                .w(px(40.))
                .h(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(11.))
                .when(selected, |d| d.bg(rgb(ACCENT)))
                .text_size(px(FONT_S))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if selected { rgb(TEXT_ON_ACCENT) } else { TEXT_SECONDARY.rgba() })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.polish = polish;
                    cx.notify();
                }))
                .child(code)
        };
        let header = div()
            .h(px(40.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(SPACING_M))
            .child(div().size(px(36.)).flex().flex_none().items_center().justify_center().rounded(px(RADIUS_M)).bg(alpha(ACCENT, 0.16)).child(icon("star-filled", 20.).text_color(rgb(ACCENT))))
            .child(div().text_size(px(FONT_L)).font_weight(FontWeight::SEMIBOLD).child(tr("What's new")))
            .child(
                div()
                    .h(px(22.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(px(11.))
                    .bg(alpha(ACCENT, 0.14))
                    .border_1()
                    .border_color(alpha(ACCENT, 0.35))
                    .text_size(px(FONT_S))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(ACCENT))
                    .child(arg(tr("v%1"), &[&version()])),
            )
            .child(div().flex_1())
            .child(
                div()
                    .h(px(28.))
                    .px(px(2.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(px(14.))
                    .bg(rgb(SURFACE_HI))
                    .border_1()
                    .border_color(DIVIDER)
                    .child(lang(tr("EN"), false, !self.polish))
                    .child(lang(tr("PL"), true, self.polish)),
            );

        let body = if notes.is_empty() {
            div()
                .py(px(SPACING_L))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(SPACING_S))
                .child(icon("star", 28.).text_color(TEXT_TERTIARY))
                .child(div().text_color(TEXT_TERTIARY).child(tr("No release notes for this version.")))
                .into_any_element()
        } else {
            let mut key = 0;
            let mut next = || {
                key += 1;
                ("notes-text", key)
            };
            let plain = |id, text: &str| div().w_full().text_color(TEXT_SECONDARY).child(markdown(id, text));
            div()
                .id("notes-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(SPACING_L))
                .when(!pre.is_empty(), |d| d.child(plain(next(), &pre)))
                .children(sections.iter().map(|section| {
                    let tint = tint(&section.name);
                    let chip = div()
                        .h(px(24.))
                        .px(px(10.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(12.))
                        .bg(gpui::Rgba { a: 0.13, ..tint })
                        .child(div().size(px(7.)).rounded_full().bg(tint))
                        .child(div().text_size(px(FONT_S)).font_weight(FontWeight::SEMIBOLD).text_color(tint).child(SharedString::from(section.name.clone())));
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACING_S))
                        .when(!section.name.is_empty(), |d| d.child(div().flex().child(chip)))
                        .children(section.items.iter().map(|(title, text)| {
                            div()
                                .relative()
                                .w_full()
                                .py(px(SPACING_M))
                                .pl(px(SPACING_M + 4.))
                                .pr(px(SPACING_M))
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .rounded(px(RADIUS_M))
                                .bg(rgb(SURFACE_HI))
                                .border_1()
                                .border_color(DIVIDER)
                                .child(div().absolute().left_0().top(px(7.)).bottom(px(7.)).w(px(3.)).rounded(px(1.5)).bg(gpui::Rgba { a: 0.65, ..tint }))
                                .when(!title.is_empty(), |d| d.child(div().font_weight(FontWeight::SEMIBOLD).child(SharedString::from(title.clone()))))
                                .when(!text.is_empty(), |d| d.child(div().text_color(TEXT_SECONDARY).child(markdown(next(), text))))
                        }))
                }))
                // Notes with no "- " items at all are shown as they are.
                .when(sections.is_empty() && pre.is_empty(), |d| d.child(plain(("notes-text", 0), &notes)))
                .into_any_element()
        };

        let footer = div()
            .h(px(32.))
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("notes-history")
                    .text_size(px(FONT_S))
                    .text_color(rgb(ACCENT))
                    .cursor_pointer()
                    .hover_fade(|d| d.text_color(rgb(ACCENT_LIGHTER)))
                    .on_click(|_, _, cx| cx.open_url("https://github.com/unisic/unisic/releases"))
                    .child(tr("Full release history →")),
            )
            .child(button("notes-close", tr("Got it"), "", Variant::Filled, true).on_click(|_, _, cx| crate::dialogs::close(cx)));

        let rule = || div().w_full().h(px(1.)).flex_none().bg(DIVIDER);
        let card = div()
            .id("patch-notes")
            .w(px(560.))
            .max_w_full()
            .max_h_full()
            .px(px(SPACING_XL))
            .pt(px(SPACING_L))
            .pb(px(SPACING_XL))
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .rounded(px(RADIUS_L))
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(DIVIDER)
            // A press on the card must not reach the scrim, which closes.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(rule())
            .child(body)
            .child(rule())
            .child(footer);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(SPACING_XL))
            .bg(MODAL_SCRIM)
            .on_mouse_down(MouseButton::Left, |_, _, cx| crate::dialogs::close(cx))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MD: &str = "# Notes\n\n## 0.9.0\n\n### English\nLead text.\n\n**New**\n- **Title**: body\n  goes on\n- plain item\n\n**Fixed**:\n* **A** B\n\n### Polski\n**Nowe**\n- **Tytuł**: treść\n\n## 0.8.0\n\n### English\n- old\n";

    #[test]
    fn the_notes_stay_unseen_until_this_version_is_marked() {
        let mut s = unisic_settings::Settings::defaults();
        assert!(unseen(&s));
        s.set_last_seen_version("0.0.1".into());
        assert!(unseen(&s));
        s.set_last_seen_version(env!("CARGO_PKG_VERSION").into());
        assert!(!unseen(&s));
        assert!(build().starts_with("dev") || build().starts_with("build "));
    }

    #[test]
    fn the_changelog_gives_one_version_in_one_language() {
        assert_eq!(changelog(MD, "0.9.0", true), "**Nowe**\n- **Tytuł**: treść");
        assert_eq!(changelog(MD, "0.8.0", false), "- old");
        assert_eq!(changelog(MD, "0.8.0", true), "");
        assert_eq!(changelog(MD, "0.7.0", false), "");
        // The bundled file has notes in both languages for the version it shows.
        assert!(!changelog(CHANGELOG, version(), false).is_empty() && !changelog(CHANGELOG, version(), true).is_empty());
    }

    #[test]
    fn notes_parse_into_sections_and_items() {
        let (pre, sections) = parse(&changelog(MD, "0.9.0", false));
        assert_eq!(pre, "Lead text.");
        let item = |t: &str, b: &str| (t.to_owned(), b.to_owned());
        assert_eq!(
            sections,
            [
                Section { name: "New".into(), items: vec![item("Title", "body goes on"), item("", "plain item")] },
                Section { name: "Fixed".into(), items: vec![item("A", "B")] },
            ]
        );
        // Items before any heading get a nameless section; a line after a blank one is lead text.
        let (pre, sections) = parse("- one\n\nafter");
        assert_eq!((pre.as_str(), sections), ("after", vec![Section { name: String::new(), items: vec![item("", "one")] }]));
        assert_eq!(tint("Nowości"), rgb(RELEASE_NEW));
        assert_eq!(tint("Poprawione"), rgb(RELEASE_FIXED));
        assert_eq!(tint("Added"), TEXT_SECONDARY.rgba());
    }

    #[test]
    fn inline_marks_are_taken_out_of_the_text() {
        let (text, marks, links) = inline("Press <kbd>K</kbd> or `#RRGGBB`, **żółw** see [the page](https://ko-fi.com/unisic). 2 * 3 [x]");
        assert_eq!(text, "Press K or #RRGGBB, żółw see the page. 2 * 3 [x]");
        let at = |s: &str| text.find(s).map(|i| i..i + s.len()).unwrap();
        assert_eq!(marks, [(at("K"), Mark::Code), (at("#RRGGBB"), Mark::Code), (at("żółw"), Mark::Bold), (at("the page"), Mark::Link)]);
        assert_eq!(links, [(at("the page"), "https://ko-fi.com/unisic".to_owned())]);
    }
}
