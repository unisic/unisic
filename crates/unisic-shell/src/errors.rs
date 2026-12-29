// An error in the log reaches the user as a system notification that says so and that it
// can be sent to us, and "Report to us" in the activity log puts together what to send.

use crate::logview::is_error;
use gpui::{App, ClipboardItem, ClipboardKind, prelude::*};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use unisic_i18n::tr;

/// Between two notifications: a broken disk or driver fails over and over.
const GAP: Duration = Duration::from_secs(600);
/// Errors told in this run, so that each is told once.
const SEEN: usize = 64;

/// The report form takes 8000 characters: the rest is for the user's own words.
const REPORT: usize = 7000;
const PAGE: &str = "https://unisic.deandark.me/gpui/";

#[derive(Default)]
struct Told {
    last: Option<Instant>,
    seen: VecDeque<String>,
}

impl Told {
    /// Whether this error gets a notification. One held back by GAP is not marked as told:
    /// when it comes again later, it is.
    fn tell(&mut self, text: &str, now: Instant) -> bool {
        if self.seen.iter().any(|seen| seen == text) || self.last.is_some_and(|last| now.duration_since(last) < GAP) {
            return false;
        }
        if self.seen.len() == SEEN {
            self.seen.pop_front();
        }
        self.seen.push_back(text.to_owned());
        self.last = Some(now);
        true
    }
}

pub(crate) fn start(cx: &mut App) {
    // The first of a burst is enough: the notification names none, the log has them all.
    let (tx, rx) = async_channel::bounded(1);
    unisic_log::on_error(move |text| _ = tx.try_send(text.to_owned()));
    cx.spawn(async move |cx| {
        let mut told = Told::default();
        while let Ok(text) = rx.recv().await {
            if told.tell(&text, Instant::now()) {
                // The way there is spelled out: macOS notifications take no click.
                let text = tr("An error was found in the log. You can send it to us: Settings \u{203A} General \u{203A} Activity log.");
                cx.update(|cx| crate::notify::error(text.into(), cx));
            }
        }
    })
    .detach();
}

/// "Report to us": the report on the clipboard, and the form to paste it into. Nothing is
/// sent from here; the user sees what they send.
pub(crate) fn send(cx: &mut App) {
    let gather = crate::dialogs::gather_diagnostics(Some(cx));
    cx.spawn(async move |cx| {
        let text = cx
            .background_spawn(async move {
                let crash = match unisic_log::previous_run() {
                    unisic_log::PreviousRun::Crashed { report, .. } => report.as_str(),
                    _ => "",
                };
                report(&gather(), crash, &unisic_log::recent(500))
            })
            .await;
        cx.update(|cx| {
            cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(text));
            crate::toast(tr("Report copied. Paste it into the form that opened."), cx);
            // The first page is Polish and hands every other browser over to English.
            let page = if unisic_i18n::language() == "pl" { "index.html" } else { "en.html" };
            cx.open_url(&format!("{PAGE}{page}#report"));
        });
    })
    .detach();
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// At most REPORT characters: what the machine is, how the last run crashed, the errors of
/// this one, then as much of the newest log as fits.
fn report(diagnostics: &str, crash: &str, log: &str) -> String {
    let diagnostics = diagnostics.split(crate::dialogs::PREVIOUS_LOG).next().unwrap_or_default();
    let mut out = cut(diagnostics.trim_end(), 2500);
    if !crash.is_empty() {
        out += &format!("\n\n[Crash report from the previous run]\n{}", cut(crash.trim(), 1500));
    }
    // A panic's backtrace is indented and follows its message at the same level.
    let errors = newest(log.lines().filter(|l| is_error(l) && l.get(15..).is_some_and(|text| !text.starts_with(' '))).map(|l| cut(l, 300)), 1500);
    if !errors.is_empty() {
        out += &format!("\n\n[Errors]\n{errors}");
    }
    out += "\n\n[Recent log]\n";
    let room = REPORT.saturating_sub(out.chars().count());
    out + &newest(log.lines().map(|l| cut(l, 300)), room)
}

/// The last lines that fit into `max` characters, oldest first.
fn newest(lines: impl DoubleEndedIterator<Item = String>, max: usize) -> String {
    let mut left = max;
    let mut kept: Vec<String> = lines
        .rev()
        .take_while(|line| {
            let size = line.chars().count() + 1;
            let fits = size <= left;
            left = left.saturating_sub(size);
            fits
        })
        .collect();
    kept.reverse();
    kept.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_is_told_once_and_a_flood_of_them_once_in_a_while() {
        let start = Instant::now();
        let mut told = Told::default();
        assert_eq!((0..10).filter(|i| told.tell("disk full", start + GAP * *i)).count(), 1);
        let mut told = Told::default();
        assert!(told.tell("a", start));
        assert!(!told.tell("b", start + GAP / 2));
        assert!(told.tell("b", start + GAP));
        for i in 0..100u32 {
            told.tell(&i.to_string(), start + GAP * (i + 2));
        }
        assert_eq!(told.seen.len(), SEEN);
    }

    #[test]
    fn a_report_fits_the_form_and_keeps_the_error_under_a_full_log() {
        let mut log = vec!["12:00:00.000 C ffmpeg took nothing \u{17c}".to_string(), "12:00:00.000 F    3: std::panicking".into()];
        log.extend((0..498).map(|i| format!("12:00:01.000 W line {i} {}", "\u{17c}".repeat(80))));
        let diagnostics = format!("[System]\nOS: x{}old line", crate::dialogs::PREVIOUS_LOG);
        let text = report(&diagnostics, "signal: SIGSEGV\nframe", &log.join("\n"));
        let size = text.chars().count();
        assert!(size <= REPORT && size > REPORT - 400, "{size}");
        assert!(text.starts_with("[System]\nOS: x\n\n[Crash report from the previous run]\nsignal: SIGSEGV\nframe\n\n[Errors]\n12:00:00.000 C ffmpeg took nothing \u{17c}\n\n[Recent log]\n"), "{text}");
        assert!(text.contains("line 497") && !text.contains("old line") && !text.contains("std::panicking"));
        // Everything at its largest still leaves room for the newest lines.
        let errors: Vec<_> = (0..500).map(|i| format!("12:00:01.000 C {i} {}", "e".repeat(900))).collect();
        let text = report(&"d".repeat(9000), &"c".repeat(9000), &errors.join("\n"));
        assert!(text.chars().count() <= REPORT && text.matches("C 499 ").count() == 2, "{}", text.chars().count());
        assert_eq!(report("only", "", ""), "only\n\n[Recent log]\n");
    }
}
