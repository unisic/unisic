//! The system's file dialogs in the original's words: QFileDialog's title, start folder
//! and name filters.

use std::path::{Path, PathBuf};

use gpui::{App, AsyncApp, PathPromptFilter, PathPromptOptions};
use unisic_i18n::{arg, tr};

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
        starting_directory: (!start.as_os_str().is_empty()).then_some(start),
        ..Default::default()
    }
}

/// QFileDialog::getExistingDirectory: one folder, under `title`, starting in `start` or,
/// until something is saved there, in the nearest folder above it that exists.
pub fn open_folder(title: &str, start: impl AsRef<Path>) -> PathPromptOptions {
    PathPromptOptions {
        directories: true,
        title: Some(title.to_owned().into()),
        starting_directory: start.as_ref().ancestors().find(|d| d.is_dir()).map(Into::into),
        ..Default::default()
    }
}

/// What the user picked in a dialog of `prompt_for_paths` or `prompt_for_new_path_with`:
/// `None` when they closed it, and also when it could not open, which a toast then says.
pub async fn answer<T, E: std::fmt::Display, C>(asked: impl Future<Output = Result<Result<Option<T>, E>, C>>, cx: &mut AsyncApp) -> Option<T> {
    match asked.await.ok()? {
        Ok(picked) => picked,
        Err(why) => {
            cx.update(|cx| crate::feedback::show_toast(cx, arg(tr("The file dialog could not be opened: %1"), &[&why]), true));
            None
        }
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
        assert!(options.files && !options.multiple && !options.directories && options.starting_directory.is_none() && options.prompt.is_none());
        assert_eq!(open_file("t", "/tmp", "").starting_directory, Some("/tmp".into()));
    }

    #[test]
    fn a_folder_dialog_starts_in_the_nearest_folder_that_exists() {
        let here = std::env::temp_dir();
        let options = open_folder("Clips folder", here.join("unisic-no-such-folder/clips"));
        assert_eq!((options.title.as_deref(), options.starting_directory), (Some("Clips folder"), here.ancestors().next().map(Into::into)));
        assert!(options.directories && !options.files && !options.multiple);
        assert_eq!(open_folder("t", "").starting_directory, None);
    }

    #[gpui::test]
    async fn a_dialog_that_cannot_open_says_so_and_a_closed_one_does_not(cx: &mut gpui::TestAppContext) {
        let cx = &mut cx.to_async();
        let gone = async |picked: Result<Option<u8>, &str>, cx: &mut AsyncApp| answer(std::future::ready(Ok::<_, ()>(picked)), cx).await;
        assert_eq!(gone(Ok(Some(7)), cx).await, Some(7));
        assert_eq!(gone(Ok(None), cx).await, None);
        assert_eq!(cx.update(|cx| crate::feedback::toast_text(cx)), None);
        assert_eq!(gone(Err("no portal"), cx).await, None);
        assert_eq!(cx.update(|cx| crate::feedback::toast_text(cx)).as_deref(), Some("The file dialog could not be opened: no portal"));
    }
}
