//! KWinForceBlur: whether the Better Blur KWin effect blurs this app's windows, which
//! puts a blurred screen under the frames a capture shows over it.

use std::sync::{Mutex, OnceLock};

use gpui::App;
use unisic_settings::icons::{ini, read_up_to};

const WARNING: &str = "Better Blur blurs the screen under Unisic's capture frame, so this capture came out blurred. Exclude Unisic in Better Blur's window list (System Settings \u{203A} Desktop Effects) or turn the effect off.";

/// The kwinrc group of the fork KWin has loaded. One bus call, half a second at most.
#[cfg(target_os = "linux")]
pub(crate) fn loaded_group() -> Option<&'static str> {
    use zbus::zvariant::OwnedValue;
    let bus = zbus::blocking::connection::Builder::session().ok()?.method_timeout(std::time::Duration::from_millis(500)).build().ok()?;
    let args = ("org.kde.kwin.Effects", "loadedEffects");
    let reply = bus.call_method(Some("org.kde.KWin"), "/Effects", Some("org.freedesktop.DBus.Properties"), "Get", &args).ok()?;
    let loaded = Vec::<String>::try_from(reply.body().deserialize::<OwnedValue>().ok()?).ok()?;
    // DX has no Id in its metadata, so KWin names it after the .so.
    let has = |name: &str| loaded.iter().any(|l| l == name);
    if has("better_blur_dx") { Some("Effect-better-blur-dx") } else { has("forceblur").then_some("Effect-blurplus") }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn loaded_group() -> Option<&'static str> {
    None
}

/// KWinForceBlur::verdict over the texts of the kwinrc files, the user's first. Both
/// forks: BlurMatching=true (the default) blurs the listed classes, false every window
/// not listed; BlurDocks=false (the default) never blurs a dock. KConfig keeps the
/// newline between classes as the two characters "\n", and DX reads a /line/ as a regex.
// ponytail: a plain ini read, so a value QSettings would unquote or split at a comma is taken as written.
fn verdict(files: &[String], group: &str, names: &[String], dock: bool) -> Option<String> {
    let value = |key: &str| files.iter().find_map(|text| ini(text).get(group)?.get(key).map(|v| v.to_string()));
    // QVariant::toBool of a string.
    let on = |key: &str, fallback: bool| value(key).map_or(fallback, |v| !matches!(v.to_lowercase().as_str(), "" | "0" | "false"));
    if dock && !on("BlurDocks", false) {
        return None;
    }
    let whitelist = on("BlurMatching", true);
    let classes = value("WindowClasses").unwrap_or_default().replace("\\n", "\n");
    let listed = classes.lines().map(str::trim).filter(|l| !l.is_empty()).any(|line| {
        match line.strip_prefix('/').and_then(|l| l.strip_suffix('/')).filter(|re| !re.is_empty()) {
            Some(re) => regex::Regex::new(re).is_ok_and(|re| names.iter().any(|n| re.is_match(n))),
            None => names.iter().any(|n| n == line),
        }
    });
    let docks = if dock { " (docks included)" } else { "" };
    match (whitelist, listed) {
        (true, true) => Some(format!("Better Blur lists Unisic among the windows it blurs{docks}")),
        (false, false) => Some(format!("Better Blur blurs every window not on its list, and Unisic is not on it{docks}")),
        _ => None,
    }
}

/// KWinForceBlur::blursThisApp for the fork in `group`: why a window of ours is blurred,
/// a layer surface when `dock`. Reads each kwinrc of the config folders, 1 MB at most.
pub(crate) fn blurs(group: &str, dock: bool) -> Option<String> {
    // KWin names a layer surface after the client's executable only; a toplevel also
    // goes by its app id.
    let mut names: Vec<String> = std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_str()?.to_owned())).into_iter().collect();
    if !dock {
        names.push(crate::DESKTOP_ID.into());
    }
    let shared = std::env::var("XDG_CONFIG_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
    let dirs = dirs::config_dir().into_iter().chain(shared.split(':').filter(|d| !d.is_empty()).map(Into::into));
    let files: Vec<String> = dirs.map(|d| String::from_utf8_lossy(&read_up_to(&d.join("kwinrc"), 1 << 20)).into_owned()).collect();
    verdict(&files, group, &names, dock)
}

// The verdict the last note left, and whether its warning was shown: once a run is enough.
static NOTED: Mutex<(Option<String>, bool)> = Mutex::new((None, false));

fn keep(noted: &mut (Option<String>, bool), verdict: impl FnOnce() -> Option<String>) {
    if !noted.1 {
        noted.0 = verdict();
    }
}

fn due(noted: &mut (Option<String>, bool)) -> bool {
    noted.1 |= noted.0.is_some();
    noted.0.take().is_some()
}

/// AppContext::noteForceBlur, as a frame of ours goes up over what is captured. A toast
/// now would land in the capture, so `warn` shows it once the result is in.
pub fn note() {
    // Asked once a run, before the lock: it is a bus call and file reads on the app's thread.
    static VERDICT: OnceLock<Option<String>> = OnceLock::new();
    let why = VERDICT.get_or_init(|| blurs(loaded_group()?, crate::dialogs::capable("layer-shell")));
    let Ok(mut noted) = NOTED.lock() else { return };
    keep(&mut noted, || why.clone());
    if let Some(why) = &noted.0 {
        unisic_log::warn(&format!("Capture overlay is force-blurred: {why}"));
    }
}

/// AppContext::warnForceBlur, after a capture landed.
pub fn warn(cx: &mut App) {
    if NOTED.lock().is_ok_and(|mut noted| due(&mut noted)) {
        unisic_kit::feedback::show_toast(cx, unisic_i18n::tr(WARNING), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/KWinForceBlurTest.cpp readsTheEffectsConfig.
    #[test]
    fn reads_the_effects_config() {
        let (dx, old) = ("Effect-better-blur-dx", "Effect-blurplus");
        let layer = ["unisic".to_string()];
        let toplevel = ["unisic".to_string(), "app.unisic.Unisic".to_string()];
        let said = |files: &[&str], group, names: &[String], dock| verdict(&files.iter().map(|f| f.to_string()).collect::<Vec<_>>(), group, names, dock);

        let defaults = "[Effect-better-blur-dx]\nBlurStrength=15\nWindowClasses=class1\\nclass2\\nclass3\n";
        assert_eq!(said(&[defaults], dx, &toplevel, false), None);

        let blacklist = "[Effect-better-blur-dx]\nBlurMatching=false\nWindowClasses=konsole\\ndolphin\n";
        assert_eq!(said(&[blacklist], dx, &toplevel, false).as_deref(), Some("Better Blur blurs every window not on its list, and Unisic is not on it"));
        assert_eq!(said(&[blacklist], dx, &layer, true), None);
        let docks = "[Effect-better-blur-dx]\nBlurMatching=false\nBlurDocks=true\nWindowClasses=konsole\n";
        assert_eq!(said(&[docks], dx, &layer, true).as_deref(), Some("Better Blur blurs every window not on its list, and Unisic is not on it (docks included)"));

        assert_eq!(said(&[blacklist], old, &toplevel, false), None);
        let archived = "[Effect-blurplus]\nBlurMatching=false\nWindowClasses=konsole\n";
        assert!(said(&[archived], old, &toplevel, false).is_some());

        let excluded = "[Effect-better-blur-dx]\nBlurMatching=false\nBlurDocks=true\nWindowClasses=konsole\\nunisic\n";
        assert_eq!(said(&[excluded], dx, &toplevel, false), None);
        assert_eq!(said(&[excluded], dx, &layer, true), None);
        let regex = "[Effect-better-blur-dx]\nBlurMatching=false\nBlurDocks=true\nWindowClasses=/^uni/\n";
        assert_eq!(said(&[regex], dx, &layer, true), None);

        let excluded_id = "[Effect-better-blur-dx]\nBlurMatching=false\nBlurDocks=true\nWindowClasses=app.unisic.Unisic\n";
        assert_eq!(said(&[excluded_id], dx, &toplevel, false), None);
        assert!(said(&[excluded_id], dx, &layer, true).is_some());

        let whitelist = "[Effect-better-blur-dx]\nWindowClasses=unisic\n";
        assert_eq!(said(&[whitelist], dx, &toplevel, false).as_deref(), Some("Better Blur lists Unisic among the windows it blurs"));

        assert_eq!(said(&[excluded, blacklist], dx, &toplevel, false), None);
        assert!(said(&[blacklist, excluded], dx, &toplevel, false).is_some());

        assert_eq!(said(&["[Compositing]\nBackend=OpenGL\n"], dx, &toplevel, false), None);
        assert_eq!(said(&[], dx, &toplevel, false), None);
    }

    #[test]
    fn the_warning_is_due_once_a_run() {
        let mut noted = (None, false);
        keep(&mut noted, || None);
        assert!(!due(&mut noted));
        keep(&mut noted, || Some("blurred".into()));
        assert!(due(&mut noted) && !due(&mut noted));
        keep(&mut noted, || unreachable!("asked again after the warning"));
        assert!(!due(&mut noted));
    }
}
