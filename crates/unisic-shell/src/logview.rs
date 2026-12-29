// The Activity log dialog, after ULogViewer.qml: the lines of unisic_log, a filter, and
// a tail that follows new lines until the user scrolls up.

use unisic_i18n::{arg, tr, trc, trn};
use gpui::{ClipboardItem, ClipboardKind, Context, FontWeight, MouseButton, ScrollHandle, SharedString, Task, Window, div, prelude::*, px};
use unisic_kit::input::text_field;
use unisic_kit::kit::{AnimateExt, Variant, button, disabled};
use unisic_kit::theme::*;

pub(crate) struct LogView {
    lines: Vec<SharedString>,
    // None makes the next reload read whatever the log holds.
    revision: Option<u64>,
    query: String,
    problems_only: bool,
    following: bool,
    // The view was scrolled: the next frame decides whether it still follows.
    moved: bool,
    scroll: ScrollHandle,
    _poll: Task<()>,
}

/// Warning, critical or fatal: the level is the char after "HH:MM:SS.mmm ".
fn is_problem(line: &str) -> bool {
    is_error(line) || line.as_bytes().get(13) == Some(&b'W')
}

/// Critical or fatal, what a notification went out for.
pub(crate) fn is_error(line: &str) -> bool {
    matches!(line.as_bytes().get(13), Some(b'C' | b'F'))
}

fn shown<'a>(lines: &'a [SharedString], query: &str, problems_only: bool) -> Vec<&'a SharedString> {
    let q = query.to_lowercase();
    lines.iter().filter(|l| (!problems_only || is_problem(l)) && (q.is_empty() || l.to_lowercase().contains(&q))).collect()
}

/// What "Copy with log" puts on the clipboard (AppContext::diagnosticsWithLog): the
/// diagnostics `out`, then the last crash and the recent log.
pub(crate) fn with_log(mut out: String) -> String {
    if let unisic_log::PreviousRun::Crashed { report, .. } = unisic_log::previous_run() {
        out += &format!("\n\n[Crash report from the previous run]\n{report}");
    }
    format!("{out}\n\n[Recent log]\n{}", unisic_log::recent(500))
}

/// AppContext::showLogInFileManager.
pub fn show_log_file(cx: &mut gpui::App) {
    match unisic_log::file_path() {
        Some(path) => cx.reveal_path(&path),
        None => crate::toast(tr("No log file was opened for this run"), cx),
    }
}

impl LogView {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                if this.update(cx, |this, cx| if this.following { this.reload(cx) }).is_err() {
                    break;
                }
            }
        });
        let mut view =
            Self { lines: Vec::new(), revision: None, query: String::new(), problems_only: false, following: true, moved: false, scroll: ScrollHandle::new(), _poll: poll };
        view.reload(cx);
        view
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let revision = unisic_log::revision();
        if self.revision == Some(revision) {
            return;
        }
        self.revision = Some(revision);
        self.lines = unisic_log::recent(500).lines().map(|l| SharedString::from(l.to_owned())).collect();
        cx.notify();
    }

    /// End follows the tail again, Home leaves it; true when the key was one of them.
    pub(crate) fn key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            "end" => {
                self.following = true;
                self.reload(cx);
            }
            "home" => {
                self.following = false;
                self.scroll.set_offset(gpui::point(px(0.), px(0.)));
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Render for LogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.moved) {
            let at_end = self.scroll.offset().y <= -self.scroll.max_offset().y + px(1.);
            if at_end && !self.following {
                self.following = true;
                self.reload(cx);
            } else {
                self.following = at_end;
            }
        }
        if self.following {
            self.scroll.scroll_to_bottom();
        }
        let lines = shown(&self.lines, &self.query, self.problems_only);
        let count = lines.len();
        let copy: String = lines.iter().map(|l| l.as_ref()).collect::<Vec<_>>().join("\n");
        let empty = if self.lines.is_empty() { tr("Nothing logged yet.") } else { tr("No line matches the filter.") };
        let me = cx.entity().downgrade();
        let on = self.problems_only;

        let filter = div()
            .flex()
            .items_center()
            .gap(px(SPACING_S))
            .child(text_field("log-filter", self.query.clone(), tr("Filter lines"), "magnify").flex_1().min_w_0().on_change(move |t, _, cx| {
                let _ = me.update(cx, |this, cx| {
                    this.query = t.to_owned();
                    cx.notify();
                });
            }))
            // UFilterChip.
            .child(
                div()
                    .id("log-problems")
                    .role(gpui::Role::Button)
                    .aria_label(tr("Warnings and errors"))
                    .aria_toggled(if on { gpui::Toggled::True } else { gpui::Toggled::False })
                    .h(px(28.))
                    .px(px(12.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(px(14.))
                    .border_1()
                    .border_color(if on { rgb(ACCENT) } else { DIVIDER.rgba() })
                    .bg(rgb(if on { ACCENT } else { SURFACE }))
                    .hover_fade(move |d| if on { d } else { d.bg(rgb(SURFACE_HI)) })
                    .text_size(px(FONT_S))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on { rgb(TEXT_ON_ACCENT) } else { TEXT_SECONDARY.rgba() })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.problems_only = !this.problems_only;
                        cx.notify();
                    }))
                    .tab_stop(1., 13.)
                    .child(tr("Warnings and errors")),
            )
            // As wide as "500 of 500", so the field does not move while the count changes.
            .child(div().w(px(64.)).flex_none().flex().justify_end().text_size(px(FONT_S)).text_color(TEXT_TERTIARY).child(arg(tr("%1 of %2"), &[&count, &self.lines.len()])));

        let list = div()
            .id("log-lines")
            .size_full()
            .p(px(SPACING_S))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|this, _, _, cx| {
                this.moved = true;
                cx.notify();
            }))
            .font_family(FONT_MONO)
            .text_size(px(FONT_S))
            .children(lines.into_iter().map(|l| div().w_full().text_color(rgb(if is_problem(l) { DANGER } else { TEXT_PRIMARY })).child(l.clone())));

        let foot = div()
            .flex()
            .items_center()
            .gap(px(SPACING_M))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(FONT_S))
                    .text_color(TEXT_TERTIARY)
                    .child(if self.following { tr("Live") } else { tr("Paused while scrolled up. Press End to follow.") }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(SPACING_S))
                    .child(button("log-report", tr("Report to us"), "document-send", Variant::Ghost, true).on_click(|_, _, cx| crate::errors::send(cx)))
                    .child(button("log-show-file", tr("Show log file"), "folder-open", Variant::Ghost, true).on_click(|_, _, cx| show_log_file(cx)))
                    .child({
                        let b = button("log-copy", tr("Copy shown lines"), "edit-copy", Variant::Tonal, true);
                        if count == 0 {
                            disabled(b, 0.4).into_any_element()
                        } else {
                            b.on_click(move |_, _, cx| {
                                cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(copy.clone()));
                                crate::toast(trn("%n log line(s) copied", count as i64), cx);
                            })
                            .into_any_element()
                        }
                    })
                    .child(button("log-close", tr("Close"), "", Variant::Filled, true).on_click(|_, _, cx| crate::dialogs::close(cx))),
            );

        let card = div()
            .id("log-viewer")
            .w(px(860.))
            .max_w_full()
            .h(px(640.))
            .max_h_full()
            .p(px(SPACING_XL))
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .rounded(px(RADIUS_L))
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(DIVIDER)
            // A press on the card must not reach the scrim, which closes.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().text_size(px(FONT_L)).font_weight(FontWeight::SEMIBOLD).child(trc("SettingsPage", "Activity log")))
            .child(div().text_color(TEXT_SECONDARY).child(
                tr("The last few hundred lines from this run, with passwords, tokens and your home folder already removed. Nothing here is sent anywhere."),
            ))
            .child(filter)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(RADIUS_M))
                    .bg(rgb(SURFACE_HI))
                    .border_1()
                    .border_color(DIVIDER)
                    .overflow_hidden()
                    .child(list)
                    .when(count == 0, |d| d.child(div().absolute().inset_0().flex().items_center().justify_center().text_color(TEXT_TERTIARY).child(empty))),
            )
            .child(foot);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(SPACING_XL))
            // Clear of the window buttons, which stay on top.
            .py(px(CHROME_TOP))
            .bg(MODAL_SCRIM)
            .on_mouse_down(MouseButton::Left, |_, _, cx| crate::dialogs::close(cx))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_keeps_matching_lines_and_problems() {
        let lines: Vec<SharedString> =
            ["12:00:00.000 I Saved shot.png", "12:00:00.001 W upload failed", "12:00:00.002 C no portal", "12:00:00.003 . (previous line repeated 2 more times)", "W"]
                .map(SharedString::from)
                .to_vec();
        assert_eq!(shown(&lines, "", false).len(), 5);
        assert_eq!(shown(&lines, "", true), [&lines[1], &lines[2]]);
        assert_eq!(shown(&lines, "UPLOAD", false), [&lines[1]]);
        assert_eq!(shown(&lines, "saved", true), Vec::<&SharedString>::new());
    }
}
