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
    /// captureDelayMs
    pub delay_ms: u32,
    /// includeCursor
    pub cursor: bool,
    /// capture/hideWindowOnCapture
    pub hide_window: bool,
    /// capture/fullscreenScope: workspace (every monitor) or screen (the one under the pointer).
    pub fullscreen_scope: String,
    /// showCapturePopup
    pub popup: bool,
    /// capturePopupPosition: top-left, top-right, bottom-left or bottom-right.
    pub popup_position: String,
    /// capturePopupScreen: the card goes to the primary screen, not the pointer's.
    pub popup_on_primary: bool,
    /// capturePopupDurationSec; 0 keeps the card until it is closed.
    pub popup_secs: u32,
    /// capturePopupMargin
    pub popup_margin: u32,
    /// capturePopupOverDock: macOS, the card measured from the screen's edge, not the Dock's.
    pub popup_over_dock: bool,
    /// capturePopupStyle: casual, compact, small, minimal or thumbnail.
    pub popup_style: String,
    /// hiddenNotifActions: ids of the card's actions that are switched off, comma separated.
    pub popup_hidden_actions: String,
    /// notificationActionOrder: ids of the card's actions, first to last; the rest follow.
    pub popup_action_order: String,
    /// capture/lastRegion: the screen's name, then x, y, width, height in that
    /// screen's logical pixels.
    pub last_region: Option<(String, [i32; 4])>,
    /// A hotkey task's upload server, tried before the failure chain; None is the active one.
    pub server: Option<String>,
    /// askWhereToSave: the save dialog picks each capture's file.
    pub ask_where: bool,
    /// openAfterSave
    pub open_after_save: bool,
}

impl Options {
    /// Sets one option from text, for the command line and the dev switch
    /// UNISIC_GPUI_OPTIONS ("delay=3000;format=jpg;popup=0").
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let bad = || format!("{key}: cannot be {value:?}");
        let flag = || match value {
            "1" | "true" | "on" => Ok(true),
            "0" | "false" | "off" => Ok(false),
            _ => Err(bad()),
        };
        let one_of = |all: &[&str]| if all.contains(&value) { Ok(value.to_string()) } else { Err(bad()) };
        match key {
            "save" => self.save = flag()?,
            "copy" => self.copy = flag()?,
            "upload" => self.upload = flag()?,
            "copy_link" => self.copy_link = flag()?,
            "editor" => self.open_editor = flag()?,
            "folder" => self.folder = Some(value.into()),
            "date_subfolders" => self.date_subfolders = flag()?,
            "template" => self.template = value.into(),
            "counter" => self.counter = value.parse().map_err(|_| bad())?,
            "format" => self.format = one_of(&["png", "jpg", "jpeg", "webp"])?,
            "quality" => self.quality = value.parse().ok().filter(|q| (1..=100).contains(q)).ok_or_else(bad)?,
            "delay" => self.delay_ms = value.parse().map_err(|_| bad())?,
            "cursor" => self.cursor = flag()?,
            "hide" => self.hide_window = flag()?,
            "fullscreen_scope" => self.fullscreen_scope = one_of(&["workspace", "screen"])?,
            "popup" => self.popup = flag()?,
            "popup_position" => self.popup_position = one_of(&["top-left", "top-right", "bottom-left", "bottom-right"])?,
            "popup_screen" => self.popup_on_primary = one_of(&["pointer", "primary"])? == "primary",
            "popup_secs" => self.popup_secs = value.parse().map_err(|_| bad())?,
            "popup_margin" => self.popup_margin = value.parse().map_err(|_| bad())?,
            "popup_style" => self.popup_style = one_of(&["casual", "compact", "small", "minimal", "thumbnail"])?,
            "popup_hidden_actions" => self.popup_hidden_actions = value.into(),
            "popup_action_order" => self.popup_action_order = value.into(),
            // "<screen>|x,y,w,h", as the original keeps it.
            "last_region" => {
                let (screen, rect) = value.split_once('|').ok_or_else(bad)?;
                let n: Vec<i32> = rect.split(',').map(|n| n.trim().parse()).collect::<Result<_, _>>().map_err(|_| bad())?;
                let rect: [i32; 4] = n.try_into().map_err(|_| bad())?;
                if screen.is_empty() || rect[2] < 2 || rect[3] < 2 {
                    return Err(bad());
                }
                self.last_region = Some((screen.into(), rect));
            }
            _ => return Err(format!("no option {key:?}")),
        }
        Ok(())
    }

    /// taskFromId: a hotkey's preset takes the place of the four step switches; "default"
    /// and an unknown id leave them. Its server goes first whatever the preset.
    pub fn apply_task(&mut self, id: &str, server: &str) {
        self.server = Some(server.to_string()).filter(|s| !s.is_empty());
        (self.save, self.copy, self.open_editor, self.upload) = match id {
            "copy" => (false, true, false, false),
            "edit" => (false, false, true, false),
            "save" => (true, false, false, false),
            "upload" => (false, false, false, true),
            "copy-save" => (true, true, false, false),
            "copy-edit" => (false, true, true, false),
            "copy-upload" => (false, true, false, true),
            "save-upload" => (true, false, false, true),
            "copy-save-upload" => (true, true, false, true),
            "all" => (true, true, true, true),
            _ => return,
        };
    }

    /// `set` for each "key=value" of a ';' separated list; the first error stops it.
    pub fn set_all(&mut self, list: &str) -> Result<(), String> {
        list.split(';').filter(|p| !p.trim().is_empty()).try_for_each(|pair| {
            let (key, value) = pair.split_once('=').ok_or_else(|| format!("{pair:?}: want key=value"))?;
            self.set(key.trim(), value.trim())
        })
    }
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
            delay_ms: 0,
            cursor: false,
            hide_window: true,
            fullscreen_scope: "workspace".into(),
            popup: true,
            popup_position: "bottom-right".into(),
            popup_on_primary: false,
            popup_secs: 8,
            popup_margin: 8,
            popup_over_dock: false,
            popup_style: "casual".into(),
            popup_hidden_actions: String::new(),
            popup_action_order: String::new(),
            last_region: None,
            server: None,
            ask_where: false,
            open_after_save: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_from_text() {
        let mut o = Options::default();
        o.set_all("delay=1500; cursor=1;format=jpg;quality=70;popup=off;last_region=DP-1|10,20,300,200;template=a=b").unwrap();
        assert_eq!((o.delay_ms, o.cursor, o.format.as_str(), o.quality, o.popup), (1500, true, "jpg", 70, false));
        assert_eq!(o.last_region, Some(("DP-1".into(), [10, 20, 300, 200])));
        assert_eq!(o.template, "a=b");
        assert!(!o.popup_on_primary);
        for (screen, primary) in [("primary", true), ("pointer", false)] {
            o.set_all(&format!("popup_screen={screen}")).unwrap();
            assert_eq!(o.popup_on_primary, primary, "{screen}");
        }
        for bad in ["format=gif", "quality=0", "cursor=maybe", "last_region=10,20,300,200", "last_region=DP-1|1,1,1,1", "popup_screen=left", "nope=1", "delay"] {
            assert!(o.clone().set_all(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_hotkey_task_replaces_the_four_switches() {
        let steps = |o: &Options| (o.save, o.copy, o.open_editor, o.upload, o.server.clone());
        let mut o = Options::default();
        o.apply_task("default", "");
        assert_eq!(steps(&o), (true, true, true, false, None));
        o.apply_task("copy-upload", "Imgur");
        assert_eq!(steps(&o), (false, true, false, true, Some("Imgur".into())));
        o.apply_task("save", "");
        assert_eq!(steps(&o), (true, false, false, false, None));
        o.apply_task("all", "");
        assert_eq!(steps(&o), (true, true, true, true, None));
        // The server goes first even when the switches are the global ones.
        let mut o = Options::default();
        o.apply_task("nonsense", "my-sftp");
        assert_eq!(steps(&o), (true, true, true, false, Some("my-sftp".into())));
    }
}
