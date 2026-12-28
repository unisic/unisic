// The header search's results, after unisic/qml/components/HeaderSearch.qml: capture
// actions, pages and Settings panes whose names hold the words, a row that hands them
// to the Settings search, then the past captures whose file name or link holds them.
use gpui::{
    AnyElement, App, Div, ObjectFit, Role, SharedString, Stateful, StyledImage, Window, div, img,
    prelude::*, px, relative,
};
use page_capture::{files, open_capture};
use std::path::PathBuf;
use unisic_history::{Entry, filter::Filter};
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{feedback::show_toast, kit, theme::*};
use unisic_shell::Action;

#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Do(Action),
    OpenImage,
    Paste,
    Page(&'static str),
    Pane(&'static str),
    Search(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub title: String,
    pub sub: &'static str,
    pub icon: &'static str,
    pub run: Run,
}

pub(crate) static EVERYTHING: [(&str, &str, &str, Run); 18] = [
    ("Full screen", "Screenshot", "monitor", Run::Do(Action::CaptureFullscreen)),
    ("Region", "Screenshot", "region", Run::Do(Action::CaptureRegion)),
    ("Window", "Screenshot", "window", Run::Do(Action::CaptureWindow)),
    ("Scrolling", "Screenshot", "view-more", Run::Do(Action::CaptureScroll)),
    ("Copy text", "OCR from a region", "line-text-scan", Run::Do(Action::OcrRegion)),
    ("Measure", "Distances and angles", "line-ruler", Run::Do(Action::Measure)),
    ("Record GIF", "Recording", "line-film", Run::Do(Action::RecordGif)),
    ("Record video", "Recording", "line-record", Run::Do(Action::RecordVideo)),
    ("Open image", "Editor", "line-image", Run::OpenImage),
    ("Paste from clipboard", "Editor", "line-clipboard", Run::Paste),
    ("Capture", "Page", "line-camera", Run::Page("Capture")),
    ("Record", "Page", "line-record", Run::Page("Record")),
    ("Clips", "Page", "line-film", Run::Page("Clips")),
    ("Edit", "Page", "line-pencil", Run::Page("Edit")),
    ("History", "Page", "line-history", Run::Page("History")),
    ("Funic", "Page", "folder-cloud", Run::Page("Funic")),
    ("Servers", "Page", "line-upload", Run::Page("Servers")),
    ("Settings", "Page", "line-sliders", Run::Page("Settings")),
];

/// At most six actions and every Settings pane whose name holds `query`, then the row
/// that searches inside the panes. `query` is trimmed; empty gives nothing. The Funic page
/// is only listed with a server connected (`funic`), as in the rail.
pub fn matches(query: &str, panes: &[(&'static str, &'static str)], funic: bool) -> Vec<Row> {
    let q = query.to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Row> = EVERYTHING
        .iter()
        .filter(|(.., run)| funic || *run != Run::Page("Funic"))
        .map(|(title, sub, icon, run)| (trc("HeaderSearch", title), trc("HeaderSearch", sub), *icon, run))
        .filter(|(title, sub, ..)| format!("{title} {sub}").to_lowercase().contains(&q))
        .take(6)
        .map(|(title, sub, icon, run)| Row { title: title.into(), sub, icon, run: run.clone() })
        .collect();
    out.extend(
        panes
            .iter()
            .map(|&(name, icon)| (trc("SettingsPage", name), name, icon))
            .filter(|(title, ..)| title.to_lowercase().contains(&q))
            .map(|(title, name, icon)| Row { title: title.into(), sub: tr("Settings"), icon, run: Run::Pane(name) }),
    );
    out.push(Row { title: arg(tr("Search settings for \"%1\""), &[&query]), sub: tr("Settings"), icon: "line-search", run: Run::Search(query.into()) });
    out
}

/// The captures listed under the matches: four at most, in the history's order.
pub fn captures(history: &[Entry], query: &str) -> Vec<Entry> {
    let filter = Filter { search: query.into(), ..Default::default() };
    history.iter().filter(|e| filter.accepts(e)).take(4).cloned().collect()
}

/// A capture's row: its file name (the link once the file is gone), its kind, its glyph.
pub fn capture_row(e: &Entry) -> (String, &'static str, &'static str) {
    let title = match e.file.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => e.url.clone(),
    };
    let sub = match e.kind.as_str() {
        "gif" => trc("HistoryPage", "GIF"),
        "video" => tr("Video"),
        _ => tr("Screenshot"),
    };
    (title, sub, if e.kind == "image" { "image" } else { "camera-video" })
}

pub fn run(run: Run, window: &mut Window, cx: &mut App) {
    match run {
        // A record row only starts, as the Capture page's tiles: the hotkey's stop is not its.
        Run::Do(action @ (Action::RecordGif | Action::RecordVideo)) => unisic_shell::start(action, cx),
        Run::Do(action) => unisic_shell::dispatch(action, cx),
        Run::OpenImage => page_edit::open::open_dialog(page_edit::open::OpenKind::Image, cx),
        Run::Paste => page_edit::open::paste(cx),
        Run::Page(page) => kit::show_page(page, window, cx),
        Run::Pane(pane) => kit::open_settings(pane, "", window, cx),
        Run::Search(words) => kit::open_settings("", &words, window, cx),
    }
}

/// A capture's row run: what a click on it opens anywhere else, and an upload whose file is gone copies its link, as History does.
pub fn open(e: &Entry, cx: &mut App) {
    if e.file.as_os_str().is_empty() {
        if !e.url.is_empty() {
            files::copy_text(e.url.clone(), cx);
            show_toast(cx, trc("CaptureNotification", "Link copied"), false);
        }
        return;
    }
    open_capture(&e.file, cx)
}

/// One 40 px result row. Not a tab stop: the caret stays in the field.
pub fn row(ix: usize, title: String, sub: &'static str, icon: &'static str, thumb: Option<PathBuf>, lit: bool) -> Stateful<Div> {
    let glyph = move || kit::icon(icon, 16.).text_color(rgb(ACCENT)).into_any_element();
    let tile: AnyElement = match thumb {
        Some(thumb) => img(thumb)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .with_loading(glyph)
            .with_fallback(glyph)
            .into_any_element(),
        None => glyph(),
    };
    div()
        .id(("result", ix))
        .role(gpui::Role::ListItem)
        .aria_label(title.clone())
        .aria_description(sub)
        .aria_selected(lit)
        .h(px(40.))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(7.))
        .cursor_pointer()
        .when(lit, |d| d.bg(rgb(SECONDARY)))
        .when(!lit, |d| d.hover(|s| s.bg(rgb(SURFACE_TOP))))
        .role(Role::ListItem)
        .aria_label(SharedString::from(arg(tr("%1, %2"), &[&title, &sub])))
        .aria_selected(lit)
        .child(
            div()
                .ml(px(6.))
                .size(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .overflow_hidden()
                .bg(rgb(SECONDARY))
                .child(tile),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .mx(px(10.))
                .truncate()
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(TEXT_PRIMARY))
                .child(title),
        )
        .child(div().flex_none().max_w(relative(0.4)).mr(px(10.)).truncate().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(sub))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANES: [(&str, &str); 3] = [("General", "line-sliders"), ("Capture", "line-camera"), ("Recording", "line-record")];

    fn titles(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn actions_then_panes_then_the_settings_search() {
        assert!(matches("", &PANES, true).is_empty());
        // "rec" is in three actions' "title sub" and in the pane "Recording".
        let rows = matches("rec", &PANES, true);
        assert_eq!(titles(&rows), ["Record GIF", "Record video", "Record", "Recording", "Search settings for \"rec\""]);
        assert_eq!(rows[3].run, Run::Pane("Recording"));
        assert_eq!(rows[4].run, Run::Search("rec".into()));
        // Any case, and the sub counts: every "Screenshot" matches.
        let shots = matches("SCREEN", &PANES, true);
        assert_eq!(titles(&shots)[..4], ["Full screen", "Region", "Window", "Scrolling"]);
        assert_eq!(shots.len(), 5);
        // Six actions at most, every pane that matches.
        let many = matches("e", &PANES, true);
        assert_eq!(many.iter().filter(|r| r.sub != "Settings").count(), 6);
        assert_eq!(many.iter().filter(|r| matches!(r.run, Run::Pane(_))).count(), 3);
    }

    #[test]
    fn four_captures_at_most_found_by_file_name_or_link() {
        let entry = |file: &str, kind: &str, url: &str| {
            let mut e = Entry::new(file.as_ref(), &image::RgbaImage::new(8, 6));
            (e.kind, e.url) = (kind.into(), url.into());
            e
        };
        // An entry makes its file absolute: compare against the same.
        let shot = |i| std::path::absolute(format!("/shots/beach-{i}.png")).unwrap();
        let mut list: Vec<Entry> = (0..6).map(|i| entry(shot(i).to_str().unwrap(), "image", "")).collect();
        list.push(entry("", "image", "https://host/beach-link"));
        list.push(entry("/beach/other.mp4", "video", ""));
        let found = captures(&list, "BEACH");
        assert_eq!(found.len(), 4);
        assert_eq!(found[0].file, shot(0));
        // The folders never match, the link does.
        assert_eq!(captures(&list, "other").len(), 1);
        assert!(captures(&list, "/beach/").is_empty());
        assert_eq!(capture_row(&captures(&list, "link")[0]), ("https://host/beach-link".into(), "Screenshot", "image"));
        assert_eq!(capture_row(&list[7]), ("other.mp4".into(), "Video", "camera-video"));
    }
}
