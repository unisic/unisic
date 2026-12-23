// AppContext's side of the updater: what a found, installed or refused update shows,
// the tray's entry, and the restart into an installed update: by itself when nothing is
// going on, else asked for once.

use unisic_i18n::{arg, tr};
use gpui::{App, Global};
use unisic_update::{Event, Updater};

struct Gate {
    /// AppContext::autoRestartBlockers, from the app: what a restart would interrupt.
    blockers: fn(&mut App) -> Vec<&'static str>,
    /// Whether a restart the user asked for may go ahead; says why when it may not.
    allowed: fn(&mut App) -> bool,
}

impl Global for Gate {}

/// Starts the updater for this install and wires it to the tray, the toasts and the
/// windows. `blockers` names what is going on that keeps the app from restarting by
/// itself, `allowed` answers for a restart the user asked for.
pub fn init(blockers: fn(&mut App) -> Vec<&'static str>, allowed: fn(&mut App) -> bool, cx: &mut App) {
    cx.set_global(Gate { blockers, allowed });
    unisic_update::init(unisic_update::stage::Install::detect(), on_event, cx);
    cx.observe_global::<Updater>(|cx| {
        crate::set_tray_update(news(cx), cx);
        // The Settings pane reads the updater's state as it draws.
        cx.refresh_windows();
    })
    .detach();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    Restart,
    Available,
}

/// The tray's update entry and the main window's button: the new version is in place
/// and one click finishes the job, or just the news.
fn entry(restart_pending: bool, available: bool, version: &str) -> Option<(Entry, String)> {
    if restart_pending {
        Some((Entry::Restart, arg(tr("Restart to update to Unisic %1"), &[&version])))
    } else if available {
        Some((Entry::Available, arg(tr("Update available - Unisic %1"), &[&version])))
    } else {
        None
    }
}

fn entry_of(up: &Updater) -> Option<(Entry, String)> {
    entry(up.restart_pending, up.available, &up.latest)
}

/// What the update entry says now, None while there is no update.
pub fn news(cx: &App) -> Option<String> {
    cx.try_global::<Updater>().and_then(entry_of).map(|e| e.1)
}

/// The restart the user asked for, in Settings, the tray or the notification.
pub fn restart(cx: &mut App) {
    let allowed = cx.try_global::<Gate>().map(|gate| gate.allowed);
    if allowed.is_none_or(|allowed| allowed(cx)) {
        unisic_update::restart_now(false, cx);
    }
}

/// A click on the tray's entry, on the main window's button, or on the question of an
/// installed update. A version not installed yet starts downloading, and Settings opens
/// at the row with its progress, or with why this copy cannot install it.
pub fn clicked(cx: &mut App) {
    match cx.try_global::<Updater>().and_then(entry_of).map(|e| e.0) {
        Some(Entry::Restart) => restart(cx),
        Some(Entry::Available) => {
            unisic_update::download_and_install(cx);
            cx.set_global(unisic_kit::kit::SettingsAt(Some(("General", "Current version".into()))));
        }
        None => {}
    }
}

fn on_event(event: &Event, cx: &mut App) {
    match event {
        Event::Found(version) => {
            let own = cx.global::<Updater>().install.can_self_update();
            // Also a system notification: the toast needs the window open, and the app
            // spends its day in the tray.
            let body = if own {
                tr("It installs itself in the background. Click to open Unisic.")
            } else {
                tr("Update it the way you installed Unisic. Click to open it.")
            };
            crate::notify::news(arg(tr("Unisic %1 is available"), &[&version]), body.into(), cx);
            let text = if own { tr("Unisic %1 is available - updating automatically") } else { tr("Unisic %1 is available") };
            crate::toast(arg(text, &[&version]), cx);
        }
        Event::Installed(version) => {
            if try_restart(cx) {
                return;
            }
            // In use right now: asked once. Left alone, the new version comes with the
            // next launch; the tray and Settings keep offering the restart.
            let text = arg(tr("Unisic %1 installed - it will start on the next launch"), &[&version]);
            // osascript's notifications take no click (notify::send).
            let how = if cfg!(target_os = "macos") { tr("To restart now, use the Unisic icon in the menu bar.") } else { tr("Click to restart now.") };
            crate::notify::ask_restart(format!("{text}\n{how}"), cx);
            crate::toast(text, cx);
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

/// tryUpdateRestart: false when the app is in use.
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
        assert_eq!(entry(false, false, "0.2.0"), None);
        assert_eq!(entry(true, true, "0.2.0"), Some((Entry::Restart, "Restart to update to Unisic 0.2.0".into())));
        assert_eq!(entry(false, true, "0.2.0"), Some((Entry::Available, "Update available - Unisic 0.2.0".into())));
    }

    // A dev install: it checks nothing by itself and its restart starts nothing.
    fn start(blockers: fn(&mut App) -> Vec<&'static str>, allowed: fn(&mut App) -> bool, cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let config = std::env::temp_dir().join(format!("unisic-update-gate-{}", std::process::id())).join("unisic.conf");
            unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(config));
            cx.set_global(Gate { blockers, allowed });
            let install = Install { kind: Kind::System, exe: "/nowhere/unisic-gpui".into(), appimage: None, bundle: None, dev: true, staging: "/nowhere/updates".into() };
            unisic_update::init(install, on_event, cx);
        });
    }

    #[gpui::test]
    fn an_installed_update_asks_once_while_the_app_is_in_use(cx: &mut gpui::TestAppContext) {
        #[derive(Default)]
        struct Asked(usize);
        impl Global for Asked {}
        struct Idle;
        impl Global for Idle {}
        let blockers = |cx: &mut App| {
            cx.default_global::<Asked>().0 += 1;
            if cx.has_global::<Idle>() { vec![] } else { vec!["recording", "main window visible"] }
        };
        start(blockers, |_| true, cx);
        assert_eq!(cx.update(gate), "deferred (recording, main window visible)");
        // Nothing pending: nothing in the way.
        assert!(cx.update(try_restart));

        cx.update(|cx| {
            cx.set_global(Asked(0));
            cx.global_mut::<Updater>().restart_pending = true;
            on_event(&Event::Installed("0.2.0".into()), cx);
        });
        assert!(cx.update(|cx| crate::notify::question(cx)).unwrap().contains("Unisic 0.2.0 installed"));
        // Hours later, and idle by then: the app was never looked at again.
        cx.update(|cx| cx.set_global(Idle));
        cx.executor().advance_clock(std::time::Duration::from_secs(6 * 3600));
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.global::<Asked>().0), 1);
        assert_eq!(cx.update(gate), "idle");
    }

    #[gpui::test]
    fn a_restart_asked_for_goes_through_the_apps_guard(cx: &mut gpui::TestAppContext) {
        struct Guarded;
        impl Global for Guarded {}
        start(
            |_| vec![],
            |cx| {
                cx.set_global(Guarded);
                false
            },
            cx,
        );
        cx.update(clicked);
        assert!(!cx.update(|cx| cx.has_global::<Guarded>()), "nothing pending, nothing to ask");
        // A version that is only out goes to Settings, and restarts nothing.
        let settings = |cx: &mut App| cx.try_global::<unisic_kit::kit::SettingsAt>().and_then(|at| at.0.clone());
        assert_eq!(cx.update(settings), None);
        cx.update(|cx| cx.global_mut::<Updater>().available = true);
        cx.update(clicked);
        assert_eq!(cx.update(settings), Some(("General", "Current version".into())));
        assert!(!cx.update(|cx| cx.has_global::<Guarded>()));
        cx.update(|cx| cx.global_mut::<Updater>().restart_pending = true);
        cx.update(clicked);
        assert!(cx.update(|cx| cx.has_global::<Guarded>()));
    }
}
