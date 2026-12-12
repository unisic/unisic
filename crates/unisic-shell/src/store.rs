// shell.json next to hotkeys.json: the shell's options, what the Welcome tour set and
// the two first-run latches. The settings crate takes this over once it exists; until
// then this file is the one place they are stored.

use crate::{Action, Options, welcome::Prefs};
use serde_json::{Value, json};

pub(crate) struct Stored {
    pub options: Options,
    pub prefs: Prefs,
    /// Settings.h showWelcome and systemCheckSeen.
    pub show_welcome: bool,
    pub system_check_seen: bool,
    /// Settings.h hotkeys/desktopShortcutsInstalled.
    pub shortcuts_installed: bool,
}

fn path() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("UNISIC_GPUI_DATA").map(Into::into).or_else(|| dirs::data_dir().map(|d| d.join(crate::APP_ID)))?;
    Some(dir.join("shell.json"))
}

pub(crate) fn parse(text: &[u8]) -> Stored {
    let v: Value = serde_json::from_slice(text).unwrap_or(Value::Null);
    let d = Prefs::default();
    let flag = |key: &str, default: bool| v[key].as_bool().unwrap_or(default);
    let index = |key: &str, default: usize, len: usize| v[key].as_u64().map_or(default, |i| i as usize).min(len - 1);
    let hidden = v["tray_hidden"].as_array().into_iter().flatten();
    Stored {
        options: Options {
            close_to_tray: flag("close_to_tray", true),
            // The autostart file is the truth, not this file.
            autostart: crate::autostart::enabled(),
            tray_hidden: hidden.filter_map(|id| Action::from_id(id.as_str()?)).collect(),
        },
        prefs: Prefs {
            theme: index("theme", d.theme, crate::welcome::THEMES.len()),
            language: index("language", d.language, crate::welcome::LANGUAGES.len()),
            system_decoration: flag("system_decoration", d.system_decoration),
            auto_save: flag("auto_save", d.auto_save),
            copy_to_clipboard: flag("copy_to_clipboard", d.copy_to_clipboard),
            open_editor: flag("open_editor", d.open_editor),
            ask_where_to_save: flag("ask_where_to_save", d.ask_where_to_save),
            show_capture_popup: flag("show_capture_popup", d.show_capture_popup),
            popup_style: index("popup_style", d.popup_style, crate::welcome::POPUP_STYLES.len()),
            popup_corner: index("popup_corner", d.popup_corner, crate::welcome::POPUP_CORNERS.len()),
        },
        show_welcome: flag("show_welcome", true),
        system_check_seen: flag("system_check_seen", false),
        shortcuts_installed: flag("shortcuts_installed", false),
    }
}

pub(crate) fn text(s: &Stored) -> Vec<u8> {
    let (o, p) = (&s.options, &s.prefs);
    let v = json!({
        "close_to_tray": o.close_to_tray,
        "tray_hidden": o.tray_hidden.iter().map(|a| a.id()).collect::<Vec<_>>(),
        "theme": p.theme, "language": p.language, "system_decoration": p.system_decoration,
        "auto_save": p.auto_save, "copy_to_clipboard": p.copy_to_clipboard, "open_editor": p.open_editor,
        "ask_where_to_save": p.ask_where_to_save, "show_capture_popup": p.show_capture_popup,
        "popup_style": p.popup_style, "popup_corner": p.popup_corner,
        "show_welcome": s.show_welcome, "system_check_seen": s.system_check_seen,
        "shortcuts_installed": s.shortcuts_installed,
    });
    serde_json::to_vec_pretty(&v).unwrap_or_default()
}

pub(crate) fn load() -> Stored {
    parse(&path().and_then(|p| std::fs::read(p).ok()).unwrap_or_default())
}

pub(crate) fn save(s: &Stored) {
    let Some(path) = path() else { return };
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
        // Whole file or none: a torn write would bring the Welcome tour back.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text(s))?;
        std::fs::rename(tmp, &path)
    });
    if let Err(e) = written {
        eprintln!("unisic-gpui: {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_survives_junk() {
        let first = parse(b"not json");
        assert!(first.show_welcome && !first.system_check_seen && first.options.close_to_tray);
        assert_eq!(first.prefs, Prefs::default());
        let mut s = first;
        s.options.close_to_tray = false;
        s.options.tray_hidden = vec![Action::Measure];
        s.prefs.popup_corner = 2;
        s.show_welcome = false;
        s.shortcuts_installed = true;
        let back = parse(&text(&s));
        assert_eq!((back.options.close_to_tray, &back.options.tray_hidden, back.prefs.popup_corner), (false, &vec![Action::Measure], 2));
        assert!(!back.show_welcome && back.shortcuts_installed);
        // An index from a newer build with more choices must not panic a combo.
        assert_eq!(parse(br#"{"theme": 99}"#).prefs.theme, crate::welcome::THEMES.len() - 1);
    }
}
