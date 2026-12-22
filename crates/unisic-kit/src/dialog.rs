//! The system's file dialogs in the original's words: QFileDialog's title, start folder
//! and name filters.

use std::path::{Path, PathBuf};

use gpui::{App, PathPromptFilter, PathPromptOptions};

/// Qt's name filters ("Images (*.png *.jpg);;All files (*)") as the dialog's file types.
/// The name is the text before the patterns, as Qt hands it to the portal.
pub fn name_filters(qt: &str) -> Vec<PathPromptFilter> {
    qt.split(";;")
        .filter_map(|filter| {
            let (name, patterns) = filter.strip_suffix(')')?.rsplit_once('(')?;
            let patterns: Vec<_> = patterns.split_whitespace().map(|p| p.to_owned().into()).collect();
            (!patterns.is_empty()).then(|| PathPromptFilter { name: name.trim().to_owned().into(), patterns })
        })
        .collect()
}

/// QFileDialog::getOpenFileName: one file, under `title`, starting in `start` (the
/// system's choice when empty), offering Qt's `filters`.
pub fn open_file(title: &str, start: impl Into<PathBuf>, filters: &str) -> PathPromptOptions {
    let start = start.into();
    PathPromptOptions {
        files: true,
        title: Some(title.to_owned().into()),
        filters: name_filters(filters),
        directory: (!start.as_os_str().is_empty()).then_some(start),
        ..Default::default()
    }
}

/// QFileDialog::getExistingDirectory: one folder, under `title`, starting in `start` or,
/// until something is saved there, in the nearest folder above it that exists.
pub fn open_folder(title: &str, start: impl AsRef<Path>) -> PathPromptOptions {
    PathPromptOptions {
        directories: true,
        title: Some(title.to_owned().into()),
        directory: start.as_ref().ancestors().find(|d| d.is_dir()).map(Into::into),
        ..Default::default()
    }
}

/// QStandardPaths::PicturesLocation, the home folder where there is none.
pub fn pictures() -> PathBuf {
    unisic_settings::pictures_dir()
}

/// saveDirectory, the pictures folder when the setting is empty.
pub fn save_folder(cx: &App) -> PathBuf {
    Some(crate::settings::text(cx, "saveDirectory")).filter(|d| !d.is_empty()).map_or_else(pictures, Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qt_name_filters_become_named_pattern_lists() {
        let filters = name_filters("Images (*.png *.jpg);;ShareX custom uploader (*.sxcu *.json);;All files (*)");
        let flat: Vec<(&str, Vec<&str>)> = filters.iter().map(|f| (f.name.as_ref(), f.patterns.iter().map(|p| p.as_ref()).collect())).collect();
        assert_eq!(flat, [("Images", vec!["*.png", "*.jpg"]), ("ShareX custom uploader", vec!["*.sxcu", "*.json"]), ("All files", vec!["*"])]);
        assert!(name_filters("").is_empty());
        assert!(name_filters("no patterns").is_empty());
    }

    #[test]
    fn an_open_dialog_carries_the_title_and_skips_an_empty_start_folder() {
        let options = open_file("Upload a file", "", "All files (*)");
        assert_eq!(options.title.as_deref(), Some("Upload a file"));
        assert!(options.files && !options.multiple && !options.directories && options.directory.is_none() && options.prompt.is_none());
        assert_eq!(open_file("t", "/tmp", "").directory, Some("/tmp".into()));
    }

    #[test]
    fn a_folder_dialog_starts_in_the_nearest_folder_that_exists() {
        let here = std::env::temp_dir();
        let options = open_folder("Clips folder", here.join("unisic-no-such-folder/clips"));
        assert_eq!((options.title.as_deref(), options.directory), (Some("Clips folder"), here.ancestors().next().map(Into::into)));
        assert!(options.directories && !options.files && !options.multiple);
        assert_eq!(open_folder("t", "").directory, None);
    }
}
