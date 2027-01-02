// Settings of another app taken into Unisic: the row in Settings > General and the
// Welcome tour's first step share it.

use gpui::{AnyElement, App, AppContext, Task, img, prelude::*, px};
use std::path::{Path, PathBuf};
use unisic_i18n::{arg, tr};
use unisic_kit::{kit::icon, settings, theme::*};
use unisic_settings::foreign::{self, Foreign};

/// The apps to import from, this system's own first. ShareX and Medal are on Windows, but
/// their files can come from an old computer.
pub const APPS: &[&str] = if cfg!(target_os = "macos") {
    &["macOS Screenshot", "CleanShot X", "Flameshot", "ksnip", "ShareX", "Medal"]
} else if cfg!(windows) {
    &["ShareX", "Medal", "Flameshot", "ksnip"]
} else {
    &["Spectacle", "Flameshot", "ksnip", "Satty", "ShareX", "Medal"]
};

type Find = fn() -> Option<PathBuf>;
type Read = fn(&Path) -> Option<Foreign>;

/// Where an app keeps its settings, how to read them, and the file to ask for when they
/// are not there; "" when no file has them.
fn app(name: &str) -> (Find, Read, &'static str) {
    match name {
        "Medal" => (foreign::medal_file, foreign::medal, "Medal (*.json)"),
        "Spectacle" => (foreign::spectacle_file, foreign::spectacle, "Spectacle (*rc)"),
        "Flameshot" => (foreign::flameshot_file, foreign::flameshot, "Flameshot (*.ini)"),
        "ksnip" if cfg!(windows) => (foreign::ksnip_file, foreign::ksnip, ""),
        "ksnip" if cfg!(target_os = "macos") => (foreign::ksnip_file, foreign::ksnip, "ksnip (*.plist)"),
        "ksnip" => (foreign::ksnip_file, foreign::ksnip, "ksnip (*.conf)"),
        "Satty" => (foreign::satty_file, foreign::satty, "Satty (*.toml)"),
        "CleanShot X" => (foreign::cleanshot_file, |at| foreign::cleanshot(at, crate::hotkeys::mac_chord), "CleanShot X (*.plist)"),
        "macOS Screenshot" => (foreign::screencapture_file, foreign::screencapture, ""),
        _ => (foreign::sharex_dir, foreign::sharex, "ShareX (*.json)"),
    }
}

/// The app's own logo (assets/apps), `size` px square. macOS has none to show.
pub fn logo(app: &str, size: f32) -> AnyElement {
    let file = match app {
        "Medal" => "apps/medal.png",
        "Spectacle" => "apps/spectacle.svg",
        "Flameshot" => "apps/flameshot.svg",
        "ksnip" => "apps/ksnip.svg",
        "Satty" => "apps/satty.svg",
        "CleanShot X" => "apps/cleanshot.png",
        "ShareX" => "apps/sharex.png",
        _ => return icon("line-camera", size).flex_none().text_color(TEXT_SECONDARY).into_any_element(),
    };
    img(file).flex_none().size(px(size)).into_any_element()
}

/// The apps whose settings are where they keep them.
pub fn found() -> Vec<&'static str> {
    APPS.iter().copied().filter(|name| app(name).0().is_some()).collect()
}

/// Imports from one of `APPS`, asking for the file where the app does not keep it. What to
/// tell the user and whether it went wrong; None: the file dialog was canceled.
pub fn import(name: &'static str, cx: &mut App) -> Task<Option<(String, bool)>> {
    let (find, reader, filter) = app(name);
    cx.spawn(async move |cx| {
        let path = match cx.background_spawn(async move { find() }).await {
            Some(path) => path,
            None if filter.is_empty() => return Some((arg(tr("No settings of %1 found there."), &[&name]), true)),
            None => {
                let title = arg(tr("Import from %1"), &[&name]);
                let asked = cx.update(|cx| cx.prompt_for_paths(unisic_kit::dialog::open_file(&title, std::env::home_dir().unwrap_or_default(), filter)));
                let Some(paths) = unisic_kit::dialog::answer(asked, cx).await else { return None };
                paths.into_iter().next()?
            }
        };
        let read = cx.background_spawn(async move { read(&path, reader) }).await;
        Some(cx.update(|cx| take(name, read, cx)))
    })
}

fn take(app: &str, read: Result<Option<(Foreign, usize)>, String>, cx: &mut App) -> (String, bool) {
    let (mut got, servers) = match read {
        Err(why) => return (why, true),
        Ok(None) => return (arg(tr("No settings of %1 found there."), &[&app]), true),
        Ok(Some(got)) => got,
    };
    // Only KDE goes on giving Spectacle its shortcuts.
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_lowercase().contains("kde"));
    got.beside &= kde && got.values.keys().any(|name| name.starts_with("hotkey"));
    let mut applied = 0;
    settings::update(cx, |s| {
        got.settle(s);
        applied = s.import_values(&got.values).applied;
        true
    });
    let mut text = arg(tr("Imported from %1. Settings: %2."), &[&app, &applied]);
    if servers > 0 {
        text = format!("{text} {}", arg(tr("Upload servers: %1."), &[&servers]));
    }
    if !got.missed.is_empty() {
        text = format!("{text} {}", arg(tr("Not imported: %1"), &[&got.missed.join("; ")]));
    }
    if got.beside {
        text = format!("{text} {}", tr("KDE still gives the shortcuts to Spectacle. Clear them on the Shortcuts page of System Settings; until then the ones you had here keep working."));
    }
    (text, false)
}

/// What the app has at `path`, its upload servers added to ours, with how many of
/// those are new.
fn read(path: &Path, reader: Read) -> Result<Option<(Foreign, usize)>, String> {
    let Some(mut got) = reader(path) else { return Ok(None) };
    if got.uploaders.is_empty() {
        return Ok(Some((got, 0)));
    }
    let failed = |e: std::io::Error| arg(tr("Couldn't save the upload servers: %1"), &[&e]);
    let mut uploads = unisic_upload::Uploads::open_default().map_err(failed)?;
    let (added, unusable, switched) = uploads.import_sharex(&got.uploaders, got.active)?;
    got.missed.extend(unusable);
    if let Some(top) = uploads.active().filter(|_| switched) {
        got.values.insert("activeDestination".into(), top.name.clone().into());
    } else if got.values.get("uploadAfterCapture").is_some_and(|on| on == true) {
        got.values.remove("uploadAfterCapture");
    }
    Ok(Some((got, added)))
}
