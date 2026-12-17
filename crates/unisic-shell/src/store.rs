// The shell's options, what the Welcome tour sets and the first-run latches live in the
// settings file under the original's names. `Shell` holds a copy: `read` fills it
// whenever the settings change, `write` puts back what the shell changed.

use crate::{Action, Options, welcome::Prefs};
use serde_json::Value;
use unisic_settings::Settings;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stored {
    pub options: Options,
    pub prefs: Prefs,
    /// Settings.h showWelcome and systemCheckSeen.
    pub show_welcome: bool,
    pub system_check_seen: bool,
    /// Settings.h hotkeys/desktopShortcutsInstalled.
    pub shortcuts_installed: bool,
}

// The setting values behind the Welcome tour's pickers, in the pickers' order.
const LANGUAGES: &[&str] = &["system", "en", "pl", "es", "it", "fr", "ru", "de", "zh_CN"];
const POPUP_STYLES: &[&str] = &["casual", "compact", "small", "minimal", "thumbnail"];
const REPLAY_AUTO: &[&str] = &["off", "launch", "game"];
const POPUP_CORNERS: &[&str] = &["top-left", "top-center", "top-right", "bottom-left", "bottom-center", "bottom-right"];

pub(crate) fn read(s: &Settings) -> Stored {
    let d = Prefs::default();
    // A value the picker does not list (a community theme) shows as the picker's default.
    let at = |ids: &[&str], v: String, default: usize| ids.iter().position(|id| *id == v).unwrap_or(default);
    Stored {
        options: Options {
            close_to_tray: s.minimize_to_tray_on_close(),
            // The autostart file is the truth, or in a sandbox the portal's last answer.
            autostart: crate::autostart::enabled(s),
            tray_hidden: s.hidden_tray_items().split(',').filter_map(Action::from_id).collect(),
        },
        prefs: Prefs {
            theme: s.theme_name(),
            language: at(LANGUAGES, s.ui_language(), d.language),
            system_decoration: s.use_system_decoration(),
            auto_save: s.auto_save(),
            copy_to_clipboard: s.copy_to_clipboard(),
            open_editor: s.open_editor(),
            ask_where_to_save: s.ask_where_to_save(),
            show_capture_popup: s.show_capture_popup(),
            popup_style: at(POPUP_STYLES, s.capture_popup_style(), d.popup_style),
            popup_corner: at(POPUP_CORNERS, s.capture_popup_position(), d.popup_corner),
            replay_auto: at(REPLAY_AUTO, s.instant_replay_auto(), d.replay_auto),
            clip_microphone: s.clip_microphone(),
            gamepad: s.gamepad_enabled(),
            discord_presence: s.discord_presence(),
        },
        show_welcome: s.show_welcome(),
        system_check_seen: s.system_check_seen(),
        shortcuts_installed: s.desktop_shortcuts_installed(),
    }
}

/// Stores what differs between `now` and the settings. Only what differs: a picker that
/// cannot show the stored value (see `read`) must not replace it by being saved.
pub(crate) fn write(now: &Stored, s: &mut Settings) -> bool {
    let was = read(s);
    let (o, p, wo, wp) = (&now.options, &now.prefs, &was.options, &was.prefs);
    let hidden = o.tray_hidden.iter().map(|a| a.id()).collect::<Vec<_>>().join(",");
    let changes: [(bool, &str, Value); 19] = [
        (o.close_to_tray != wo.close_to_tray, "minimizeToTrayOnClose", o.close_to_tray.into()),
        (o.tray_hidden != wo.tray_hidden, "hiddenTrayItems", hidden.into()),
        (p.theme != wp.theme, "themeName", p.theme.as_str().into()),
        (p.language != wp.language, "uiLanguage", LANGUAGES[p.language].into()),
        (p.system_decoration != wp.system_decoration, "useSystemDecoration", p.system_decoration.into()),
        (p.auto_save != wp.auto_save, "autoSave", p.auto_save.into()),
        (p.copy_to_clipboard != wp.copy_to_clipboard, "copyToClipboard", p.copy_to_clipboard.into()),
        (p.open_editor != wp.open_editor, "openEditor", p.open_editor.into()),
        (p.ask_where_to_save != wp.ask_where_to_save, "askWhereToSave", p.ask_where_to_save.into()),
        (p.show_capture_popup != wp.show_capture_popup, "showCapturePopup", p.show_capture_popup.into()),
        (p.popup_style != wp.popup_style, "capturePopupStyle", POPUP_STYLES[p.popup_style].into()),
        (p.popup_corner != wp.popup_corner, "capturePopupPosition", POPUP_CORNERS[p.popup_corner].into()),
        (p.replay_auto != wp.replay_auto, "instantReplayAuto", REPLAY_AUTO[p.replay_auto].into()),
        (p.clip_microphone != wp.clip_microphone, "clipMicrophone", p.clip_microphone.into()),
        (p.gamepad != wp.gamepad, "gamepadEnabled", p.gamepad.into()),
        (p.discord_presence != wp.discord_presence, "discordPresence", p.discord_presence.into()),
        (now.show_welcome != was.show_welcome, "showWelcome", now.show_welcome.into()),
        (now.system_check_seen != was.system_check_seen, "systemCheckSeen", now.system_check_seen.into()),
        (now.shortcuts_installed != was.shortcuts_installed, "desktopShortcutsInstalled", now.shortcuts_installed.into()),
    ];
    changes.into_iter().fold(false, |any, (differs, name, v)| (differs && s.set(name, v)) | any)
}

/// Builds before the settings file kept the bindings in hotkeys.json and the shell's own
/// state in shell.json, next to the history. Both are taken over once and renamed, so a
/// later change in the settings is not undone by the old file.
pub(crate) fn migrate(s: &mut Settings) -> bool {
    let Some(dir) = std::env::var_os("UNISIC_GPUI_DATA").map(std::path::PathBuf::from).or_else(|| dirs::data_dir().map(|d| d.join(crate::APP_ID))) else {
        return false;
    };
    migrate_from(&dir, s)
}

fn migrate_from(dir: &std::path::Path, s: &mut Settings) -> bool {
    let mut changed = false;
    let mut take = |file: &str, f: &mut dyn FnMut(&Value, &mut Settings) -> bool| {
        let path = dir.join(file);
        let Ok(bytes) = std::fs::read(&path) else { return };
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            changed |= f(&v, s);
        }
        if let Err(e) = std::fs::rename(&path, path.with_extension("json.migrated")) {
            eprintln!("unisic-gpui: {}: {e}", path.display());
        }
    };
    take("hotkeys.json", &mut |v, s| {
        let bound = v.as_object().into_iter().flatten();
        let named = bound.filter_map(|(id, keys)| Some((Action::from_id(id)?.setting()?, keys.clone())));
        named.fold(false, |any, (name, keys)| s.set(name, keys) | any)
    });
    // The Welcome tour's picks in that file never reached anything; the settings hold the real ones.
    take("shell.json", &mut |v, s| {
        let hidden = v["tray_hidden"].as_array().map(|ids| ids.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","));
        let keys = [("close_to_tray", "minimizeToTrayOnClose"), ("show_welcome", "showWelcome"), ("system_check_seen", "systemCheckSeen"), ("shortcuts_installed", "desktopShortcutsInstalled")];
        let flags = keys.into_iter().filter(|(old, _)| v[*old].is_boolean()).fold(false, |any, (old, name)| s.set(name, v[old].clone()) | any);
        hidden.is_some_and(|h| s.set("hiddenTrayItems", h.into())) | flags
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_settings_hold_what_the_shell_changes() {
        let dir = dir("store");
        let mut s = Settings::open(dir.join("settings.json"));
        let first = read(&s);
        assert!(first.show_welcome && !first.system_check_seen && first.options.close_to_tray);
        let mut now = first.clone();
        now.options.close_to_tray = false;
        now.options.tray_hidden = vec![Action::Measure, Action::OcrRegion];
        now.prefs.popup_corner = 2;
        now.prefs.language = 2;
        now.prefs.replay_auto = 2;
        now.prefs.discord_presence = false;
        now.show_welcome = false;
        now.shortcuts_installed = true;
        assert!(write(&now, &mut s));
        assert!(!write(&now, &mut s));
        assert_eq!((s.hidden_tray_items().as_str(), s.capture_popup_position().as_str(), s.ui_language().as_str()), ("measure,ocr-region", "top-right", "pl"));
        assert_eq!((s.instant_replay_auto().as_str(), s.discord_presence()), ("game", false));
        s.save().unwrap();
        assert_eq!(read(&Settings::open(dir.join("settings.json"))), now);

        // A theme the tour's picker does not list survives a save of something else.
        s.set_theme_name("custom:nord");
        let mut now = read(&s);
        now.prefs.auto_save = false;
        write(&now, &mut s);
        assert_eq!((s.theme_name().as_str(), s.auto_save()), ("custom:nord", false));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_old_files_are_taken_over_once() {
        let dir = dir("migrate");
        std::fs::write(dir.join("hotkeys.json"), br#"{"capture-region": "Meta+Shift+F9, F8", "nonsense": "F1"}"#).unwrap();
        std::fs::write(dir.join("shell.json"), br#"{"close_to_tray": false, "tray_hidden": ["measure"], "show_welcome": false, "theme": 3}"#).unwrap();
        let mut s = Settings::open(dir.join("settings.json"));
        assert!(migrate_from(&dir, &mut s));
        assert_eq!((s.hotkey_region().as_str(), s.hidden_tray_items().as_str()), ("Meta+Shift+F9, F8", "measure"));
        assert!(!s.minimize_to_tray_on_close() && !s.show_welcome() && !s.system_check_seen());
        assert_eq!(s.theme_name(), Settings::defaults().theme_name());
        assert!(dir.join("hotkeys.json.migrated").exists() && !dir.join("hotkeys.json").exists() && !dir.join("shell.json").exists());
        // The second run finds nothing to take.
        s.set_hotkey_region("");
        assert!(!migrate_from(&dir, &mut s));
        assert_eq!(s.hotkey_region(), "");
        let _ = std::fs::remove_dir_all(dir);
    }
}
