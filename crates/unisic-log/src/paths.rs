//! The folders the app keeps its files in. A release build shares the original Qt app's,
//! as Qt names them for organization "Unisic" and application "unisic": the config in
//! GenericConfigLocation/unisic, the data in AppDataLocation, the cache in CacheLocation.
//! A debug build has folders of its own, as the original's dev build does.
//! UNISIC_GPUI_CONFIG and UNISIC_GPUI_DATA (for dev runs) take the place of both.

use std::path::PathBuf;

const RELEASE: bool = !cfg!(debug_assertions);

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// Whether UNISIC_GPUI_CONFIG or UNISIC_GPUI_DATA moves this run's folders.
pub fn overridden() -> bool {
    env_dir("UNISIC_GPUI_CONFIG").is_some() || env_dir("UNISIC_GPUI_DATA").is_some()
}

/// Qt's GenericConfigLocation: ~/.config, %LOCALAPPDATA% on Windows, ~/Library/Preferences
/// on macOS.
fn generic_config() -> Option<PathBuf> {
    if cfg!(windows) {
        dirs::data_local_dir()
    } else if cfg!(target_os = "macos") {
        dirs::preference_dir()
    } else {
        dirs::config_dir()
    }
}

/// The original app's config and data folders, whatever this build is.
pub fn original() -> Option<(PathBuf, PathBuf)> {
    Some((generic_config()?.join("unisic"), dirs::data_dir()?.join("Unisic").join("unisic")))
}

/// unisic.conf, destinations.json, themes, sounds and tray icons. A run with only its
/// data moved keeps them there too, or a test would write into the user's own.
pub fn config_dir() -> PathBuf {
    match env_dir("UNISIC_GPUI_CONFIG").or_else(|| Some(env_dir("UNISIC_GPUI_DATA")?.join("config"))) {
        Some(dir) => dir,
        None if RELEASE => original().map(|o| o.0).unwrap_or_default(),
        None => dirs::config_dir().unwrap_or_default().join("unisic-gpui-dev"),
    }
}

/// The history with its thumbnails, the screenshot counts, logs and models.
pub fn data_dir() -> Option<PathBuf> {
    match env_dir("UNISIC_GPUI_DATA") {
        Some(dir) => Some(dir),
        None if RELEASE => original().map(|o| o.1),
        None => Some(dirs::data_dir()?.join("app.unisic.UnisicGpuiDev")),
    }
}

/// Qt's AppLocalDataLocation: the data folder, but out of the roaming profile on Windows
/// (%LOCALAPPDATA%). Elsewhere the two are one folder.
pub fn local_data_dir() -> Option<PathBuf> {
    match env_dir("UNISIC_GPUI_DATA") {
        None if RELEASE && cfg!(windows) => Some(dirs::data_local_dir()?.join("Unisic").join("unisic")),
        _ => data_dir(),
    }
}

/// Files that can go at any time. Qt's CacheLocation is <cache>/Unisic/unisic, with a
/// "cache" folder under it on Windows, where <cache> is %LOCALAPPDATA%.
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(data) = env_dir("UNISIC_GPUI_DATA") {
        return Some(data.join("cache"));
    }
    let cache = dirs::cache_dir()?;
    Some(match () {
        _ if !RELEASE => cache.join("unisic-gpui-dev"),
        _ if cfg!(windows) => cache.join("Unisic").join("unisic").join("cache"),
        _ => cache.join("Unisic").join("unisic"),
    })
}

/// Where builds up to 0.9.0-beta kept the config and the data: folders of their own. The
/// same as now for a debug build or a run with its folders set.
pub fn beta() -> Option<(PathBuf, PathBuf)> {
    if !RELEASE || overridden() {
        return Some((config_dir(), data_dir()?));
    }
    Some((dirs::config_dir()?.join("unisic-gpui"), dirs::data_dir()?.join("app.unisic.UnisicGpui")))
}
