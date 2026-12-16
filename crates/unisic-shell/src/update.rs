// AppContext's side of the updater: what a found, installed or refused update shows,
// the tray's entry, and the restart into an installed update once nothing is going on.

use unisic_i18n::{arg, tr};
use std::time::Duration;

use gpui::{App, Global, Task};
use unisic_update::{Event, Updater};

use crate::{Action, dialogs};

const RETRY: Duration = Duration::from_secs(60);

struct Gate {
    /// AppContext::autoRestartBlockers, from the app: what a restart would interrupt.
    blockers: fn(&mut App) -> Vec<&'static str>,
    retry: Option<Task<()>>,
}

impl Global for Gate {}

/// Starts the updater for this install and wires it to the tray, the toasts and the
/// windows. `blockers` names what is going on that a restart must wait for.
pub fn init(blockers: fn(&mut App) -> Vec<&'static str>, cx: &mut App) {
    cx.set_global(Gate { blockers, retry: None });
    unisic_update::init(unisic_update::stage::Install::detect(), on_event, cx);
    cx.observe_global::<Updater>(|cx| {
        let label = entry_of(cx.global::<Updater>()).map(|e| e.1);
        crate::set_tray_update(label, cx);
        // The Settings pane reads the updater's state as it draws.
        cx.refresh_windows();
    })
    .detach();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    Restart,
    Install,
    Available,
}

/// The tray's update entry: the new version is in place and one click finishes the
/// job, or a native package one click installs in a terminal, or just the news.
fn entry(restart_pending: bool, available: bool, via_script: bool, version: &str) -> Option<(Entry, String)> {
    if restart_pending {
        Some((Entry::Restart, arg(tr("Restart to update to Unisic %1"), &[&version])))
    } else if available && via_script {
        Some((Entry::Install, arg(tr("Install update to Unisic %1"), &[&version])))
    } else if available {
        Some((Entry::Available, arg(tr("Update available - Unisic %1"), &[&version])))
    } else {
        None
    }
}

fn entry_of(up: &Updater) -> Option<(Entry, String)> {
    entry(up.restart_pending, up.available, up.install.can_install_via_script(), &up.latest)
}

/// A click on the tray's entry.
pub(crate) fn clicked(cx: &mut App) {
    match cx.try_global::<Updater>().and_then(entry_of).map(|e| e.0) {
        Some(Entry::Restart) => unisic_update::restart_now(false, cx),
        Some(Entry::Install) => unisic_update::install_via_script(cx),
        Some(Entry::Available) => crate::dispatch(Action::Show, cx),
        None => {}
    }
}

fn on_event(event: &Event, cx: &mut App) {
    match event {
        Event::Found(version) => {
            let install = &cx.global::<Updater>().install;
            let (own, script) = (install.can_self_update(), install.can_install_via_script());
            // Also a system notification: the toast needs the window open, and the app
            // spends its day in the tray.
            let body = if own {
                tr("It installs itself in the background. Click to open Unisic.")
            } else if script {
                tr("Click to open Unisic and install it.")
            } else {
                tr("Update it the way you installed Unisic. Click to open it.")
            };
            crate::notify::news(arg(tr("Unisic %1 is available"), &[&version]), body.into(), cx);
            // A native package has no silent path, but install.sh can run in a
            // terminal: ask instead of a toast.
            if script {
                return dialogs::show(dialogs::Dialog::Update, cx);
            }
            let text = if own { tr("Unisic %1 is available - updating automatically") } else { tr("Unisic %1 is available") };
            crate::toast(arg(text, &[&version]), cx);
        }
        Event::Installer(Ok(_)) => crate::toast(tr("Opened a terminal to install the update."), cx),
        Event::Installer(Err(detail)) => unisic_kit::feedback::show_toast(cx, &arg(tr("Couldn't start the update: %1"), &[&detail]), true),
        Event::Installed(version) => {
            if try_restart(cx) {
                return;
            }
            // Busy right now: say it is ready and ask again each minute until the app
            // is idle (recording over, editors closed, window back in the tray).
            crate::toast(arg(tr("Unisic %1 installed - it will start on the next launch"), &[&version]), cx);
            if cx.global::<Gate>().retry.is_some() {
                return;
            }
            let retry = cx.spawn(async move |cx| {
                loop {
                    cx.background_executor().timer(RETRY).await;
                    if cx.update(try_restart) {
                        break;
                    }
                }
                cx.update(|cx| cx.global_mut::<Gate>().retry.take().map(Task::detach));
            });
            cx.global_mut::<Gate>().retry = Some(retry);
        }
    }
}

fn blockers(cx: &mut App) -> Vec<&'static str> {
    let asked = cx.try_global::<Gate>().map(|gate| gate.blockers);
    asked.map_or_else(Vec::new, |blockers| blockers(cx))
}

/// The gate as the Developer pane and the smoke test read it: "idle", or "deferred"
/// with what a restart waits for.
pub fn gate(cx: &mut App) -> String {
    let waits = blockers(cx);
    if waits.is_empty() { "idle".into() } else { format!("deferred ({})", waits.join(", ")) }
}

/// tryUpdateRestart: true when nothing is pending any more, which also ends the retries.
fn try_restart(cx: &mut App) -> bool {
    if !cx.try_global::<Updater>().is_some_and(|up| up.restart_pending) {
        return true;
    }
    let waits = blockers(cx);
    if !waits.is_empty() {
        unisic_log::info(&format!("Update restart deferred: {}", waits.join(", ")));
        return false;
    }
    unisic_log::info("Idle - restarting into the updated version");
    // Idle means the window is hidden in the tray: come back the same way.
    unisic_update::restart_now(true, cx);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use unisic_update::stage::{Install, Kind};

    #[test]
    fn the_tray_entry_follows_what_one_click_can_do() {
        assert_eq!(entry(false, false, true, "0.2.0"), None);
        assert_eq!(entry(true, true, true, "0.2.0"), Some((Entry::Restart, "Restart to update to Unisic 0.2.0".into())));
        assert_eq!(entry(false, true, true, "0.2.0"), Some((Entry::Install, "Install update to Unisic 0.2.0".into())));
        assert_eq!(entry(false, true, false, "0.2.0"), Some((Entry::Available, "Update available - Unisic 0.2.0".into())));
    }

    // A dev install: it checks nothing by itself and its restart starts nothing.
    fn start(blockers: fn(&mut App) -> Vec<&'static str>, cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            unisic_kit::settings::init(cx);
            cx.set_global(Gate { blockers, retry: None });
            let install = Install { kind: Kind::System, exe: "/nowhere/unisic-gpui".into(), appimage: None, dev: true, staging: "/nowhere/updates".into() };
            unisic_update::init(install, on_event, cx);
        });
    }

    #[gpui::test]
    fn an_installed_update_waits_for_the_app_to_be_idle_and_asks_again_each_minute(cx: &mut gpui::TestAppContext) {
        start(|cx| if cx.has_global::<Idle>() { vec![] } else { vec!["recording", "main window visible"] }, cx);
        struct Idle;
        impl Global for Idle {}
        assert_eq!(cx.update(gate), "deferred (recording, main window visible)");
        // Nothing pending: nothing to wait for.
        assert!(cx.update(try_restart));

        cx.update(|cx| {
            cx.global_mut::<Updater>().restart_pending = true;
            on_event(&Event::Installed("0.2.0".into()), cx);
            on_event(&Event::Installed("0.2.0".into()), cx);
        });
        assert!(cx.update(|cx| cx.global::<Gate>().retry.is_some()));
        cx.executor().advance_clock(RETRY * 3);
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.global::<Gate>().retry.is_some()));

        cx.update(|cx| cx.set_global(Idle));
        assert_eq!(cx.update(gate), "idle");
        cx.executor().advance_clock(RETRY);
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.global::<Gate>().retry.is_none()));
    }
}
