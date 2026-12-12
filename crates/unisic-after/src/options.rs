// The settings the after-capture pipeline reads, with the defaults of unisic/src/Settings.h.
// A stand-in until unisic-settings exists: page-capture keeps one of these in its
// CaptureOptions global, and that global is the one place to wire real settings in.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// autoSave
    pub save: bool,
    /// copyToClipboard
    pub copy: bool,
    /// uploadAfterCapture
    pub upload: bool,
    /// copyUrlAfterUpload
    pub copy_link: bool,
    /// openEditor
    pub open_editor: bool,
    /// saveDirectory; None is the default folder (unisic_capture::default_folder).
    pub folder: Option<PathBuf>,
    /// image/dateSubfolders: a yyyy-MM folder per month under `folder`.
    pub date_subfolders: bool,
    /// image/filenameTemplate
    pub template: String,
    /// image/filenameCounter, the %i% token; goes up by one with each saved capture.
    pub counter: i32,
    /// image/format: png, jpg or webp.
    pub format: String,
    /// image/quality, 1 to 100; JPEG only here.
    pub quality: u8,
    /// captureDelayMs, in whole seconds.
    pub delay_secs: u32,
    /// includeCursor
    pub cursor: bool,
    /// capture/hideWindowOnCapture
    pub hide_window: bool,
    /// showCapturePopup
    pub popup: bool,
    /// capturePopupPosition: top-left, top-right, bottom-left or bottom-right.
    pub popup_position: String,
    /// capturePopupDurationSec; 0 keeps the card until it is closed.
    pub popup_secs: u32,
    /// capturePopupMargin
    pub popup_margin: u32,
    /// capture/lastRegion: x, y, width, height in the desktop's logical layout.
    pub last_region: Option<[i32; 4]>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            save: true,
            copy: true,
            upload: false,
            copy_link: true,
            open_editor: true,
            folder: None,
            date_subfolders: false,
            template: "Unisic_%date%_%time%".into(),
            counter: 1,
            format: "png".into(),
            quality: 90,
            delay_secs: 0,
            cursor: false,
            hide_window: true,
            popup: true,
            popup_position: "bottom-right".into(),
            popup_secs: 8,
            popup_margin: 8,
            last_region: None,
        }
    }
}
