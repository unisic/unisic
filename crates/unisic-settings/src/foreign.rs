//! What other capture apps keep on disk, as settings of ours: the folders, the shortcuts
//! and the options both sides have. Their files are read, never written.

use crate::Settings;
use serde_json::{Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};

/// A configuration read from another app.
#[derive(Debug, Default, PartialEq)]
pub struct Foreign {
    /// For `Settings::import_values`.
    pub values: Map<String, Value>,
    /// ShareX custom uploaders, each as its .sxcu file has it.
    pub uploaders: Vec<Value>,
    /// Which of them ShareX uploads images to.
    pub active: Option<usize>,
    /// Folders that are not on this machine and shortcuts we have no name for.
    pub missed: Vec<String>,
    /// Our shortcuts stay beside the imported ones: the desktop still has those with the
    /// other app, so on their own they could leave an action with none.
    pub beside: bool,
}

/// Where ShareX keeps its settings on this machine, when it is there.
pub fn sharex_dir() -> Option<PathBuf> {
    dirs::document_dir().map(|d| d.join("ShareX")).filter(|d| d.join("ApplicationConfig.json").is_file())
}

/// Medal's settings file on this machine, when it is there.
pub fn medal_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Medal/store/settings.json")).filter(|f| f.is_file())
}

/// Spectacle's settings file.
pub fn spectacle_file() -> Option<PathBuf> {
    config_file("spectaclerc").filter(|_| cfg!(target_os = "linux"))
}

/// Flameshot's settings file: under ~/.config on macOS too.
pub fn flameshot_file() -> Option<PathBuf> {
    let mac = || dirs::home_dir().map(|h| h.join(".config/flameshot/flameshot.ini")).filter(|f| f.is_file());
    config_file("flameshot/flameshot.ini").or_else(|| mac().filter(|_| cfg!(target_os = "macos")))
}

/// ksnip's settings: a file, or on Windows its registry key, which has no path.
pub fn ksnip_file() -> Option<PathBuf> {
    #[cfg(windows)]
    return windows_registry::CURRENT_USER.open(KSNIP_KEY).ok().map(|_| PathBuf::new());
    #[cfg(target_os = "macos")]
    return preferences("com.ksnip.ksnip");
    #[cfg(not(any(windows, target_os = "macos")))]
    config_file("ksnip/ksnip.conf")
}

/// Satty's settings file.
pub fn satty_file() -> Option<PathBuf> {
    config_file("satty/config.toml").filter(|_| cfg!(target_os = "linux"))
}

/// CleanShot X's preferences: its own build, else Setapp's.
pub fn cleanshot_file() -> Option<PathBuf> {
    preferences("pl.maketheweb.cleanshotx").or_else(|| preferences("com.getcleanshot.app-setapp"))
}

/// The preferences of the screenshot tool macOS comes with; none until one is changed.
pub fn screencapture_file() -> Option<PathBuf> {
    preferences("com.apple.screencapture")
}

fn config_file(name: &str) -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join(name)).filter(|f| f.is_file())
}

fn preferences(domain: &str) -> Option<PathBuf> {
    dirs::home_dir().filter(|_| cfg!(target_os = "macos")).map(|h| h.join(format!("Library/Preferences/{domain}.plist"))).filter(|f| f.is_file())
}

fn read_text(path: &Path) -> Option<String> {
    // ShareX with years of uploaders stays under a megabyte: a wrong file is not read whole.
    const MAX: u64 = 16 << 20;
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(MAX).read_to_string(&mut text).ok()?;
    Some(text)
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_str(read_text(path)?.trim_start_matches('\u{feff}')).ok()
}

/// "group/key" values of an INI file, Null for one that is not there.
fn read_ini(path: &Path) -> Option<Value> {
    read_text(path).map(|text| Value::Object(crate::ini::read(&text)))
}

/// The top-level values of a property list. The system's own tool reads it, since the
/// preferences of macOS are kept in a binary form.
fn read_plist(path: &Path) -> Option<Value> {
    #[cfg(target_os = "macos")]
    let text = {
        let out = std::process::Command::new("/usr/bin/plutil").args(["-convert", "xml1", "-o", "-", "--"]).arg(path).output().ok()?;
        String::from_utf8(out.stdout).ok()?
    };
    #[cfg(not(target_os = "macos"))]
    let text = read_text(path)?;
    plist(&mut text.as_str(), 0).map(|(_, v)| v).filter(Value::is_object)
}

/// The next element of an XML property list and its value: data as the text it holds. A
/// closing tag comes as "/name".
fn plist<'a>(xml: &mut &'a str, depth: u8) -> Option<(&'a str, Value)> {
    let mut tag = "?";
    while tag.starts_with(['?', '!']) {
        let (_, rest) = xml.split_once('<')?;
        (tag, *xml) = rest.split_once('>')?;
    }
    let name = tag.trim_end_matches('/').split(' ').next()?;
    if tag.starts_with('/') || depth > 32 {
        return tag.starts_with('/').then_some((tag, Value::Null));
    }
    let value = match name {
        "true" => true.into(),
        "false" => false.into(),
        _ if tag.ends_with('/') => Value::Null,
        "plist" => plist(xml, depth + 1)?.1,
        "dict" => {
            let (mut map, mut key) = (Map::new(), String::new());
            loop {
                match plist(xml, depth + 1)? {
                    ("/dict", _) => break map.into(),
                    ("key", name) => key = name.as_str().unwrap_or_default().into(),
                    (_, value) => _ = map.insert(std::mem::take(&mut key), value),
                }
            }
        }
        "array" => {
            let mut list = vec![];
            loop {
                match plist(xml, depth + 1)? {
                    ("/array", _) => break list.into(),
                    (_, value) => list.push(value),
                }
            }
        }
        _ => {
            let (text, rest) = xml.split_once('<')?;
            *xml = rest.split_once('>')?.1;
            let text = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
            match name {
                "integer" => text.parse::<i64>().map_or(Value::Null, Value::from),
                "real" => text.parse::<f64>().map_or(Value::Null, Value::from),
                "data" => String::from_utf8(base64(&text)).map_or(Value::Null, Value::from),
                _ => text.into(),
            }
        }
    };
    Some((name, value))
}

fn base64(text: &str) -> Vec<u8> {
    const CODE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut bits, mut have) = (vec![], 0u32, 0);
    for six in text.bytes().filter_map(|b| CODE.iter().position(|c| *c == b)) {
        (bits, have) = (bits << 6 | six as u32, have + 6);
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    out
}

/// A switch, whether the file has it typed or as a word; Null when it has none.
fn flag(v: &Value) -> Value {
    match v.as_str() {
        Some("true" | "1") => true.into(),
        Some("false" | "0") => false.into(),
        Some(_) => Value::Null,
        None => v.as_bool().or_else(|| v.as_i64().map(|n| n != 0)).map_or(Value::Null, Value::from),
    }
}

/// A number `times` over, rounded into `low..=high`; Null when there is none.
fn whole(v: &Value, times: f64, low: f64, high: f64) -> Value {
    let n = v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|n| n.is_finite());
    n.map_or(Value::Null, |n| ((n * times).round().clamp(low, high) as i64).into())
}

/// Text; one with commas comes from an INI file as a list.
fn text(v: &Value) -> String {
    match v {
        Value::Array(list) => list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","),
        _ => v.as_str().unwrap_or_default().into(),
    }
}

/// An image format by its name or extension; Null for one we do not write.
fn format(v: &Value) -> Value {
    match text(v).trim_start_matches('.').to_ascii_lowercase().as_str() {
        "png" => "png".into(),
        "jpg" | "jpeg" => "jpg".into(),
        "webp" => "webp".into(),
        _ => Value::Null,
    }
}

/// The path of a file:// address, any other text as it is.
fn local(path: &str) -> String {
    let Some(path) = path.strip_prefix("file://") else { return path.into() };
    let (mut out, mut rest) = (vec![], path.as_bytes());
    while let [first, tail @ ..] = rest {
        let hex = tail.get(..2).filter(|_| *first == b'%').and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(*first));
        rest = if hex.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Foreign {
    fn set(&mut self, name: &str, value: Value) {
        if !value.is_null() {
            self.values.insert(name.into(), value);
        }
    }

    fn folder(&mut self, name: &str, path: &str) {
        let home = dirs::home_dir().unwrap_or_default();
        let home = home.to_string_lossy();
        let path = local(path).replace("%USERPROFILE%", &home).replace("$HOME", &home);
        let path = if path == "~" || path.starts_with("~/") { path.replacen('~', &home, 1) } else { path };
        if path.is_empty() {
        } else if Path::new(&path).is_absolute() && Path::new(&path).is_dir() {
            self.values.insert(name.into(), path.into());
        } else {
            self.missed.push(path);
        }
    }

    /// One more chord for `name`. The first action to name a chord keeps it, and a
    /// shortcut row holds four.
    fn chord(&mut self, name: &str, chord: Option<String>, raw: &str) {
        let Some(chord) = chord else { return self.missed.push(raw.into()) };
        let taken = self.values.iter().any(|(k, v)| k.starts_with("hotkey") && v.as_str().is_some_and(|list| list.split(", ").any(|c| c == chord)));
        let list = self.values.get(name).and_then(Value::as_str).unwrap_or_default();
        if taken {
            return;
        }
        if list.split(", ").count() >= 4 {
            return self.missed.push(raw.into());
        }
        let list = if list.is_empty() { chord } else { format!("{list}, {chord}") };
        self.values.insert(name.into(), list.into());
    }

    /// Takes the imported chords from our other actions, so each still means one thing.
    pub fn settle(&mut self, ours: &Settings) {
        if self.beside {
            let names: Vec<String> = self.values.keys().filter(|k| k.starts_with("hotkey")).cloned().collect();
            for name in names {
                // Ours first: they work already, and a full row drops its last ones.
                let theirs = self.values.remove(&name).unwrap_or_default();
                for chord in [text(&ours.value(&name)), text(&theirs)].iter().flat_map(|list| list.split(", ")).filter(|c| !c.is_empty()) {
                    self.chord(&name, Some(chord.into()), chord);
                }
            }
        }
        let taken: Vec<String> = self.values.iter().filter(|(k, _)| k.starts_with("hotkey")).filter_map(|(_, v)| v.as_str()).flat_map(|list| list.split(", ").map(str::to_owned)).collect();
        for def in crate::DEFS.iter().filter(|d| d.name.starts_with("hotkey")) {
            let value = ours.value(def.name);
            let list = value.as_str().unwrap_or_default();
            let left: Vec<&str> = list.split(", ").filter(|c| !taken.contains(&c.replace("Escape", "Esc"))).collect();
            if left.len() < list.split(", ").count() && !self.values.contains_key(def.name) {
                self.values.insert(def.name.into(), left.join(", ").into());
            }
        }
    }
}

/// A key by the name .NET (ShareX), Qt or Medal gives it, as our shortcuts name it.
fn key(name: &str) -> Option<String> {
    let upper = name.to_ascii_uppercase();
    let named = match upper.as_str() {
        "ESC" | "ESCAPE" => "Esc",
        "TAB" => "Tab",
        "BACK" | "BACKSPACE" => "Backspace",
        "ENTER" | "RETURN" => "Return",
        "INSERT" | "INS" => "Ins",
        "DELETE" | "DEL" => "Del",
        "PAUSE" => "Pause",
        "PRINT" | "PRINTSCREEN" | "SNAPSHOT" => "Print",
        "HOME" => "Home",
        "END" => "End",
        "LEFT" => "Left",
        "UP" => "Up",
        "RIGHT" => "Right",
        "DOWN" => "Down",
        "PAGEUP" | "PGUP" | "PRIOR" => "PgUp",
        "PAGEDOWN" | "PGDOWN" | "NEXT" => "PgDown",
        "APPS" | "MENU" => "Menu",
        "SPACE" => "Space",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.into());
    }
    let digit = |s: &str| s.len() == 1 && s.as_bytes()[0].is_ascii_digit();
    match upper.split_at_checked(1)? {
        (_, "") if upper.as_bytes()[0].is_ascii_alphanumeric() => Some(upper),
        ("D", n) if digit(n) => Some(n.into()),
        ("F", n) if n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => Some(upper),
        _ => None,
    }
}

/// Key names with their modifiers, in any order, as one chord of ours.
fn chord<'a>(names: impl Iterator<Item = &'a str>, win: bool) -> Option<String> {
    let (mut meta, mut ctrl, mut alt, mut shift, mut main) = (win, false, false, false, None);
    for name in names.map(str::trim).filter(|n| !n.is_empty()) {
        match name.to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" => ctrl = true,
            "ALT" => alt = true,
            "SHIFT" => shift = true,
            "WIN" | "META" | "SUPER" => meta = true,
            _ if main.is_some() => return None,
            _ => main = Some(key(name)?),
        }
    }
    let main = main?;
    let mods = [(meta, "Meta+"), (ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")];
    Some(mods.into_iter().filter(|(on, _)| *on).map(|(_, m)| m).chain([main.as_str()]).collect())
}

/// The ShareX settings in `dir`, or in the folder of the file it names; None when there
/// are none.
pub fn sharex(dir: &Path) -> Option<Foreign> {
    let dir = if dir.is_file() { dir.parent()? } else { dir };
    let app = read(&dir.join("ApplicationConfig.json"));
    let keys = read(&dir.join("HotkeysConfig.json"));
    // ShareX can keep the uploaders in a file per machine; the newest is the one in use.
    let uploaders = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("UploadersConfig") && n.ends_with(".json")))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .and_then(|e| read(&e.path()));
    let mut out = Foreign::default();
    // Another app may have a file of the same name.
    let app = app.filter(|a| a["DefaultTaskSettings"].is_object());
    if app.is_none() && !keys.as_ref().is_some_and(|k| k["Hotkeys"].is_array()) && !uploaders.as_ref().is_some_and(|u| u["CustomUploadersList"].is_array()) {
        return None;
    }
    let task = app.as_ref().map_or(&Value::Null, |a| &a["DefaultTaskSettings"]);
    if let Some(mut uploaders) = uploaders {
        if task["ImageDestination"] == "CustomImageUploader" {
            out.active = uploaders["CustomImageUploaderSelected"].as_u64().map(|i| i as usize);
        }
        if let Value::Array(list) = uploaders["CustomUploadersList"].take() {
            out.uploaders = list;
        }
        out.active = out.active.filter(|&i| i < out.uploaders.len());
    }
    if let Some(app) = &app
        && app["UseCustomScreenshotsPath"] == true
    {
        out.folder("saveDirectory", app["CustomScreenshotsPath"].as_str().unwrap_or_default());
    }
    let own_server = out.active.is_some();
    let mut set = |name: &str, value: Value| out.set(name, value);
    if let Some(jobs) = task["AfterCaptureJob"].as_str() {
        let has = |job| jobs.split(", ").any(|j| j == job);
        set("copyToClipboard", has("CopyImageToClipboard").into());
        set("autoSave", has("SaveImageToFile").into());
        set("openEditor", has("AnnotateImage").into());
        // On only with the server it went to: another one would get the captures otherwise.
        if own_server || !has("UploadImageToHost") {
            set("uploadAfterCapture", has("UploadImageToHost").into());
        }
    }
    if let Some(jobs) = task["AfterUploadJob"].as_str() {
        let has = |job| jobs.split(", ").any(|j| j == job);
        set("afterUploadCopyLink", has("CopyURLToClipboard").into());
        set("afterUploadOpenInBrowser", has("OpenURL").into());
        set("afterUploadShortenUrl", has("UseURLShortener").into());
    }
    let (general, image, capture) = (&task["GeneralSettings"], &task["ImageSettings"], &task["CaptureSettings"]);
    set("showCapturePopup", flag(&general["ShowToastNotificationAfterTaskCompleted"]));
    set("capturePopupDurationSec", whole(&general["ToastWindowDuration"], 1., 1., 600.));
    let place = match general["ToastWindowPlacement"].as_str().unwrap_or_default() {
        "TopLeft" => "top-left",
        "TopCenter" => "top-center",
        "TopRight" => "top-right",
        "BottomLeft" => "bottom-left",
        "BottomCenter" => "bottom-center",
        "BottomRight" => "bottom-right",
        _ => "",
    };
    if !place.is_empty() {
        set("capturePopupPosition", place.into());
    }
    set("imageFormat", format(&image["ImageFormat"]));
    set("imageQuality", whole(&image["ImageJPEGQuality"], 1., 10., 100.));
    set("includeCursor", flag(&capture["ShowCursor"]));
    set("captureDelayMs", whole(&capture["ScreenshotDelay"], 1000., 0., 10000.));
    set("videoFps", whole(&capture["ScreenRecordFPS"], 1., 1., 60.));
    set("gifFps", whole(&capture["GIFFPS"], 1., 1., 60.));
    set("recordSystemAudio", flag(&capture["ScreenRecordSystemAudio"]));
    set("recordMicrophone", flag(&capture["ScreenRecordMicrophone"]));

    for entry in keys.iter().filter_map(|k| k["Hotkeys"].as_array()).flatten() {
        let raw = entry["HotkeyInfo"]["Hotkey"].as_str().unwrap_or_default();
        let name = match entry["TaskSettings"]["Job"].as_str().unwrap_or_default() {
            "PrintScreen" => "hotkeyFullScreen",
            "ActiveWindow" => "hotkeyWindow",
            "RectangleRegion" | "RectangleTransparent" => "hotkeyRegion",
            "ScrollingCapture" => "hotkeyScroll",
            "ScreenRecorder" => "hotkeyRecord",
            "ScreenRecorderActiveWindow" => "hotkeyRecordWindow",
            "ScreenRecorderGIF" => "hotkeyGif",
            "PauseScreenRecording" => "hotkeyPauseRecording",
            "StopScreenRecording" => "hotkeyEmergencyStop",
            "Ruler" => "hotkeyMeasure",
            "OCR" => "hotkeyOcr",
            "ImageEditor" => "hotkeyEditImage",
            "VideoTrimmer" => "hotkeyTrimVideo",
            "FileUpload" => "hotkeyUploadFile",
            "ClipboardUpload" => "hotkeyUploadClipboard",
            _ => continue,
        };
        if !raw.is_empty() && raw != "None" {
            let win = entry["HotkeyInfo"]["Win"] == true;
            out.chord(name, chord(raw.split(','), win), raw);
        }
    }
    Some(out)
}

/// The clip folder, the clip shortcuts and their lengths from Medal's settings file, None
/// when it is not one.
pub fn medal(file: &Path) -> Option<Foreign> {
    let root = read(file)?;
    let mut out = Foreign::default();
    let recorder = &root["recorder"];
    let folder = [&recorder["clipFolder"], &recorder["ClipFolder"], &root["clipFolder"]].into_iter().find_map(Value::as_str);
    let mut found = vec![];
    actions(&root, &mut found);
    if folder.is_none() && found.is_empty() {
        return None;
    }
    out.folder("clipSaveDirectory", folder.unwrap_or_default());
    // The length of each of our four clip shortcuts, as they are given out.
    let mut lengths: Vec<i64> = vec![];
    for (action, inputs) in found {
        let mut parts = action.split(';');
        if parts.next() != Some("clip") {
            continue;
        }
        let length = parts.find_map(|p| p.trim().strip_prefix("length=")?.parse::<f64>().ok()).map_or(30, |n| (n.round() as i64).clamp(10, 3600));
        let chord = chord(inputs.split('+'), false);
        let slot = lengths.iter().position(|&l| l == length).unwrap_or(lengths.len());
        if chord.is_none() || slot == 4 {
            out.missed.push(inputs.into());
            continue;
        }
        if slot == lengths.len() {
            lengths.push(length);
            out.values.insert(format!("clipLength{}", slot + 1), length.into());
        }
        out.chord(&format!("hotkeyClip{}", slot + 1), chord, inputs);
    }
    Some(out)
}

/// Every shortcut of the tree: an object with an action and the keyboard keys for it.
fn actions<'a>(value: &'a Value, found: &mut Vec<(&'a str, &'a str)>) {
    match value {
        Value::Object(map) => {
            let text = |key: &str| map.get(key).and_then(Value::as_str);
            if let (Some(action), Some(inputs)) = (text("action"), text("inputs"))
                && text("device").is_none_or(|d| d == "keyboard")
                && !inputs.is_empty()
            {
                found.push((action, inputs));
            }
            map.values().for_each(|v| actions(v, found));
        }
        Value::Array(list) => list.iter().for_each(|v| actions(v, found)),
        _ => {}
    }
}

/// Spectacle's options from its spectaclerc and its shortcuts from the desktop's file beside
/// it, which has only the ones changed from Spectacle's own.
pub fn spectacle(file: &Path) -> Option<Foreign> {
    // The group and keys of kglobalshortcutsrc, with the X-KDE-Shortcuts of Spectacle 6.
    const KEYS: &[(&str, &str, &str)] = &[
        ("_launch", "hotkeyRegion", "Print\tMeta+Shift+S"),
        ("RectangularRegionScreenShot", "hotkeyRegion", "Meta+Shift+Print"),
        ("FullScreenScreenShot", "hotkeyFullScreen", "Shift+Print"),
        ("ActiveWindowScreenShot", "hotkeyWindow", "Meta+Print"),
        ("WindowUnderCursorScreenShot", "hotkeyWindow", "Meta+Ctrl+Print"),
        ("RecordRegion", "hotkeyRecord", "Meta+Shift+R\tMeta+R"),
        ("RecordScreen", "hotkeyRecordScreen", "Meta+Alt+R"),
        ("RecordWindow", "hotkeyRecordWindow", "Meta+Ctrl+R"),
    ];
    let rc = read_ini(file)?;
    if !["General", "GuiConfig", "ImageSave", "VideoSave", "Annotations"].iter().any(|group| has_group(&rc, group)) {
        return None;
    }
    let mut out = Foreign { beside: true, ..Foreign::default() };
    // KConfig marks a value with a variable in it, $HOME here, on its key.
    let place = |key: &str| text(rc.get(format!("{key}[$e]")).unwrap_or(&rc[key]));
    out.folder("saveDirectory", &place("ImageSave/imageSaveLocation"));
    out.folder("videoSaveDirectory", &place("VideoSave/videoSaveLocation"));
    out.set("autoSave", flag(&rc["General/autoSaveImage"]));
    if let Some(after) = rc["General/clipboardGroup"].as_str() {
        out.set("copyToClipboard", (after == "PostScreenshotCopyImage").into());
    }
    match rc["General/showMagnifier"].as_str() {
        Some("ShowMagnifierNever") => out.set("pixelLoupe", false.into()),
        Some("ShowMagnifierAlways") => out.set("pixelLoupe", true.into()),
        _ => {}
    }
    out.set("includeCursor", flag(&rc["GuiConfig/includePointer"]));
    out.set("captureDelayMs", whole(&rc["GuiConfig/captureDelay"], 1000., 0., 10000.));
    out.set("recordSystemAudio", flag(&rc["GuiConfig/videoRecordSystemAudio"]));
    out.set("recordMicrophone", flag(&rc["GuiConfig/videoRecordMicrophone"]));
    out.set("imageFormat", format(&rc["ImageSave/preferredImageFormat"]));
    out.set("imageQuality", whole(&rc["ImageSave/imageCompressionQuality"], 1., 10., 100.));

    let kept = read_ini(&file.with_file_name("kglobalshortcutsrc")).unwrap_or_default();
    for (key, name, own) in KEYS {
        let name = match (*key, rc["General/launchAction"].as_str()) {
            ("_launch", Some("DoNotTakeScreenshot")) => continue,
            ("_launch", Some("TakeFullscreenScreenshot")) => "hotkeyFullScreen",
            _ => name,
        };
        let list = kept.get(format!("services][org.kde.spectacle.desktop/{key}")).map_or((*own).into(), text);
        for raw in list.split('\t').filter(|raw| !raw.is_empty() && *raw != "none") {
            out.chord(name, chord(raw.split('+'), false), raw);
        }
    }
    Some(out)
}

fn has_group(ini: &Value, group: &str) -> bool {
    ini.as_object().is_some_and(|map| map.keys().any(|k| k.strip_prefix(group).is_some_and(|rest| rest.starts_with('/'))))
}

/// Flameshot's options, and the capture shortcut it registers on Windows and macOS. On
/// Linux the desktop holds that one, under a name of the user's own.
pub fn flameshot(file: &Path) -> Option<Foreign> {
    let ini = read_ini(file)?;
    let has = |key: &str| !ini[format!("General/{key}")].is_null();
    if !has_group(&ini, "Shortcuts") && !["savePath", "drawColor", "drawThickness", "contrastOpacity", "uiColor", "buttons", "showHelp", "showStartupLaunchMessage", "startupLaunch", "disabledTrayIcon"].into_iter().any(has) {
        return None;
    }
    let mut out = Foreign::default();
    out.folder("saveDirectory", &text(&ini["General/savePath"]));
    out.set("imageFormat", format(&ini["General/saveAsFileExtension"]));
    out.set("imageQuality", whole(&ini["General/jpegQuality"], 1., 10., 100.));
    out.set("pixelLoupe", flag(&ini["General/showMagnifier"]));
    out.set("autoSave", flag(&ini["General/saveAfterCopy"]));
    out.set("afterUploadCopyLink", flag(&ini["General/copyURLAfterUpload"]));
    let color = text(&ini["General/drawColor"]);
    if color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        out.set("editorStrokeColor", color.to_ascii_uppercase().into());
    }
    out.set("editorStrokeWidth", whole(&ini["General/drawThickness"], 1., 1., 64.));
    let raw = text(&ini["Shortcuts/TAKE_SCREENSHOT"]);
    if cfg!(any(windows, target_os = "macos")) && !raw.is_empty() {
        out.chord("hotkeyRegion", chord(raw.split('+'), false).map(|c| qt_chord(&c, cfg!(target_os = "macos"))), &raw);
    }
    Some(out)
}

/// A chord as Qt writes it: on macOS its Ctrl is Command, our Meta, and its Meta is Ctrl.
fn qt_chord(chord: &str, mac: bool) -> String {
    if !mac {
        return chord.into();
    }
    let mut parts: Vec<&str> = chord.split('+').map(|part| match part { "Ctrl" => "Meta", "Meta" => "Ctrl", other => other }).collect();
    parts.sort_by_key(|part| ["Meta", "Ctrl", "Alt", "Shift"].iter().position(|m| m == part).unwrap_or(4));
    parts.join("+")
}

#[cfg(windows)]
const KSNIP_KEY: &str = r"Software\ksnip\ksnip";

/// What QSettings keeps ksnip's options in on Windows, as its INI file has them.
#[cfg(windows)]
fn read_ksnip(_: &Path) -> Option<Value> {
    let root = windows_registry::CURRENT_USER.open(KSNIP_KEY).ok()?;
    let mut out = Map::new();
    for group in ["Application", "Save", "ImageGrabber", "HotKeys"] {
        for (name, value) in root.open(group).ok().iter().filter_map(|key| key.values().ok()).flatten() {
            let value = String::try_from(value.clone()).map(Value::from).or_else(|_| u32::try_from(value).map(Value::from));
            out.extend(value.ok().map(|v| (format!("{group}/{name}"), v)));
        }
    }
    Some(out.into())
}

/// QSettings on macOS writes the group and the key with a dot between them.
#[cfg(target_os = "macos")]
fn read_ksnip(file: &Path) -> Option<Value> {
    let Value::Object(map) = read_plist(file)? else { return None };
    Some(map.into_iter().map(|(k, v)| (k.replacen('.', "/", 1), v)).collect::<Map<_, _>>().into())
}

#[cfg(not(any(windows, target_os = "macos")))]
use read_ini as read_ksnip;

/// ksnip's options and global shortcuts, those left as ksnip has them included.
pub fn ksnip(file: &Path) -> Option<Foreign> {
    let ini = read_ksnip(file)?;
    if !["Application", "ImageGrabber", "HotKeys"].iter().any(|group| has_group(&ini, group)) {
        return None;
    }
    let mut out = Foreign::default();
    out.folder("saveDirectory", &text(&ini["Application/SaveDirectory"]));
    out.set("imageFormat", format(&ini["Application/SaveFormat"]));
    out.set("autoSave", flag(&ini["Application/AutoSaveNewCaptures"]));
    out.set("copyToClipboard", flag(&ini["Application/AutoCopyToClipboardNewCaptures"]));
    // The factor counts only when it was chosen over the format's own quality.
    if flag(&ini["Save/SaveQualityMode"]) == true {
        out.set("imageQuality", whole(&ini["Save/SaveQualityFactor"], 1., 10., 100.));
    }
    out.set("includeCursor", flag(&ini["ImageGrabber/CaptureCursor"]));
    out.set("pixelLoupe", flag(&ini["ImageGrabber/SnippingAreaMagnifyingGlassEnabled"]));
    out.set("captureDelayMs", whole(&ini["ImageGrabber/CaptureDelay"], 1., 0., 10000.));
    if flag(&ini["HotKeys/GlobalHotKeysEnabled"]) != false {
        for (key, name, own) in [
            ("RectAreaHotKey", "hotkeyRegion", "Alt+Shift+R"),
            ("FullScreenHotKey", "hotkeyFullScreen", "Alt+Shift+F"),
            ("ActiveWindowHotKey", "hotkeyWindow", "Alt+Shift+A"),
            ("WindowUnderCursorHotKey", "hotkeyWindow", "Alt+Shift+U"),
        ] {
            let raw = ini.get(format!("HotKeys/{key}")).map_or(own.into(), text);
            if !raw.is_empty() {
                out.chord(name, chord(raw.split('+'), false).map(|c| qt_chord(&c, cfg!(target_os = "macos"))), &raw);
            }
        }
    }
    Some(out)
}

/// Satty's folder and its save option. It has no shortcut of its own.
pub fn satty(file: &Path) -> Option<Foreign> {
    // Its TOML has these two on lines of their own, which reads as INI.
    let toml = read_ini(file)?;
    if !["general", "font", "color-palette"].iter().any(|group| has_group(&toml, group)) {
        return None;
    }
    let mut out = Foreign::default();
    let name = text(&toml["general/output-filename"]);
    // A folder with a date in it is another one every day.
    if let Some((dir, _)) = name.trim_matches('\'').rsplit_once('/').filter(|(dir, _)| !dir.contains('%') && !Path::new(dir).starts_with("/tmp")) {
        out.folder("saveDirectory", dir);
    }
    out.set("autoSave", flag(&toml["general/save-after-copy"]));
    Some(out)
}

/// CleanShot X's options and shortcuts. It keeps a shortcut as a key code and modifiers of
/// macOS, which `named` puts as a chord of ours. The keys are the ones seen in people's
/// published preferences: its maker documents none.
pub fn cleanshot(file: &Path, named: fn(u32, u32) -> Option<String>) -> Option<Foreign> {
    let prefs = read_plist(file)?;
    let mut out = Foreign::default();
    out.folder("saveDirectory", &text(&prefs["exportPath"]));
    out.set("videoFps", whole(&prefs["videoFPS"], 1., 1., 60.));
    if let Some(after) = prefs["afterScreenshotActions"].as_array() {
        out.set("copyToClipboard", after.contains(&1.into()).into());
        out.set("autoSave", after.contains(&2.into()).into());
    }
    for (key, name) in [
        ("LAVAtakeArea", "hotkeyRegion"),
        ("LAVAtakeFullscreen", "hotkeyFullScreen"),
        ("LAVAtakeWindow", "hotkeyWindow"),
        ("LAVAtakeOCR", "hotkeyOcr"),
        ("LAVArecordVideo", "hotkeyRecord"),
    ] {
        let kept: Value = prefs[key].as_str().and_then(|json| serde_json::from_str(json).ok()).unwrap_or_default();
        let code = |part: &str| kept[part].as_u64().and_then(|n| u32::try_from(n).ok());
        if let (Some(code), Some(mods)) = (code("carbonKey"), code("carbonModifiers")) {
            out.chord(name, named(code, mods), &format!("{} ({code})", &key[4..]));
        }
    }
    (out != Foreign::default()).then_some(out)
}

/// The options of the macOS screenshot tool. Its shortcuts belong to the system.
pub fn screencapture(file: &Path) -> Option<Foreign> {
    let prefs = read_plist(file)?;
    let mut out = Foreign::default();
    out.folder("saveDirectory", &text(&prefs["location"]));
    out.set("imageFormat", format(&prefs["type"]));
    out.set("includeCursor", flag(&prefs["showsCursor"]));
    out.set("captureDelayMs", whole(&prefs["captureDelay"], 1000., 0., 10000.));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-foreign-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sharex_settings_become_ours() {
        let dir = scratch("sharex");
        assert_eq!(sharex(&dir), None);
        let put = |name: &str, v: Value| std::fs::write(dir.join(name), format!("\u{feff}{v}")).unwrap();
        put("ApplicationConfig.json", json!({
            "UseCustomScreenshotsPath": true, "CustomScreenshotsPath": dir.to_str().unwrap(),
            "DefaultTaskSettings": {
                "ImageDestination": "CustomImageUploader",
                "AfterCaptureJob": "CopyImageToClipboard, UploadImageToHost",
                "AfterUploadJob": "CopyURLToClipboard",
                "GeneralSettings": { "ToastWindowDuration": 3.0, "ToastWindowPlacement": "TopRight" },
                "ImageSettings": { "ImageFormat": "JPEG", "ImageJPEGQuality": 85 },
                "CaptureSettings": { "ShowCursor": false, "ScreenshotDelay": 0.5, "ScreenRecordFPS": 144 }
            }
        }));
        let hotkey = |keys: &str, win: bool, job: &str| json!({ "HotkeyInfo": { "Hotkey": keys, "Win": win }, "TaskSettings": { "Job": job } });
        put("HotkeysConfig.json", json!({ "Hotkeys": [
            hotkey("PrintScreen, Control", false, "RectangleRegion"),
            hotkey("D4, Shift", true, "RectangleRegion"),
            hotkey("PrintScreen", false, "PrintScreen"),
            hotkey("PrintScreen", false, "ActiveWindow"),
            hotkey("NumPad1, Control", false, "OCR"),
            hotkey("None", false, "Ruler"),
            hotkey("F5", false, "HashCheck"),
        ] }));
        put("UploadersConfig-PC.json", json!({ "CustomImageUploaderSelected": 1, "CustomUploadersList": [{ "Name": "a" }, { "Name": "b" }] }));

        let mut got = sharex(&dir).unwrap();
        for (name, value) in [
            ("saveDirectory", json!(dir.to_str().unwrap())),
            ("copyToClipboard", json!(true)),
            ("autoSave", json!(false)),
            ("uploadAfterCapture", json!(true)),
            ("capturePopupPosition", json!("top-right")),
            ("imageFormat", json!("jpg")),
            ("imageQuality", json!(85)),
            ("includeCursor", json!(false)),
            ("captureDelayMs", json!(500)),
            ("videoFps", json!(60)),
            ("hotkeyRegion", json!("Ctrl+Print, Meta+Shift+4")),
            ("hotkeyFullScreen", json!("Print")),
        ] {
            assert_eq!(got.values.get(name), Some(&value), "{name}");
        }
        assert!(!got.values.contains_key("hotkeyWindow") && !got.values.contains_key("hotkeyMeasure"));
        assert_eq!((got.active, got.uploaders.len()), (Some(1), 2));
        assert_eq!(got.missed, ["NumPad1, Control"]);

        // A shortcut of ours that is not in ShareX gives the imported chord up.
        let mut ours = Settings::open(&dir.join("ours.json"));
        ours.set_hotkey_ocr("Meta+T, Print");
        got.settle(&ours);
        assert_eq!(got.values["hotkeyOcr"], "Meta+T");
        // Every name and value is one the settings take.
        assert_eq!(ours.import_values(&got.values).skipped, Vec::<String>::new());
        drop(ours);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn medal_gives_its_folder_and_clip_shortcuts() {
        let dir = scratch("medal");
        let file = dir.join("settings.json");
        let clip = |action: &str, device: &str, inputs: &str| json!({ "action": action, "device": device, "type": "short_press", "inputs": inputs });
        let write = |v: Value| std::fs::write(&file, v.to_string()).unwrap();
        write(json!({ "theme": "dark" }));
        assert_eq!(medal(&file), None);
        write(json!({
            "recorder": { "clipFolder": "/not/on/this/machine" },
            "hotkeys": [
                clip("clip;length=30", "keyboard", "ALT + F7"),
                clip("clip;length=120", "keyboard", "CTRL + SHIFT + PAGEUP"),
                clip("clip;length=30", "keyboard", "F8"),
                clip("clip;length=60", "keyboard", "MOUSE4"),
                clip("clip;length=60", "gamepad", "A"),
                clip("screenshot", "keyboard", "F9")
            ]
        }));
        let got = medal(&file).unwrap();
        assert_eq!(Value::Object(got.values), json!({ "clipLength1": 30, "hotkeyClip1": "Alt+F7, F8", "clipLength2": 120, "hotkeyClip2": "Ctrl+Shift+PgUp" }));
        assert_eq!(got.missed, ["/not/on/this/machine", "MOUSE4"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // What `got` has, checked by the settings: each name and value is one they take.
    fn taken(dir: &Path, got: &Foreign) -> Value {
        let mut ours = Settings::open(&dir.join("ours.json"));
        assert_eq!(ours.import_values(&got.values).skipped, Vec::<String>::new());
        Value::Object(got.values.clone())
    }

    #[test]
    fn spectacle_gives_its_options_and_the_desktops_shortcuts() {
        let dir = scratch("spectacle");
        let file = dir.join("spectaclerc");
        assert_eq!(spectacle(&file), None);
        std::fs::write(&file, "[Other]\na=1\n").unwrap();
        assert_eq!(spectacle(&file), None);
        let shots = dir.join("My shots, 2026");
        std::fs::create_dir_all(&shots).unwrap();
        std::fs::write(&file, format!("[General]\nautoSaveImage=true\nclipboardGroup=PostScreenshotCopyImage\nshowMagnifier=ShowMagnifierNever\n[GuiConfig]\ncaptureDelay=1.5\nincludePointer=true\n[ImageSave]\nimageSaveLocation[$e]=file://{}\npreferredImageFormat=JPEG\n", shots.to_str().unwrap().replace(' ', "%20").replace(',', "%2C"))).unwrap();
        std::fs::write(dir.join("kglobalshortcutsrc"), "[services][org.kde.spectacle.desktop]\n_launch=Ctrl+Print\\tMeta+Shift+S\nRecordRegion=none\nRecordScreen=Meta+Launch (1)\n").unwrap();
        let mut got = spectacle(&file).unwrap();
        assert_eq!(taken(&dir, &got), json!({
            "autoSave": true, "copyToClipboard": true, "pixelLoupe": false, "captureDelayMs": 1500, "includeCursor": true,
            "saveDirectory": shots.to_str().unwrap(), "imageFormat": "jpg",
            "hotkeyRegion": "Ctrl+Print, Meta+Shift+S, Meta+Shift+Print", "hotkeyFullScreen": "Shift+Print",
            "hotkeyWindow": "Meta+Print, Meta+Ctrl+Print", "hotkeyRecordWindow": "Meta+Ctrl+R",
        }));
        assert_eq!(got.missed, ["Meta+Launch (1)"]);
        // The desktop still gives these to Spectacle, so our own stay with them.
        let mut ours = Settings::open(&dir.join("mine.json"));
        ours.set_hotkey_region("Meta+Shift+1, F6");
        ours.set_hotkey_full_screen("Meta+Shift+2");
        got.settle(&ours);
        assert_eq!((&got.values["hotkeyRegion"], &got.values["hotkeyFullScreen"]), (&json!("Meta+Shift+1, F6, Ctrl+Print, Meta+Shift+S"), &json!("Meta+Shift+2, Shift+Print")));
        assert_eq!(got.missed, ["Meta+Launch (1)", "Meta+Shift+Print"]);
        // Launching it takes no picture: its key is not the region's.
        std::fs::write(&file, "[General]\nlaunchAction=DoNotTakeScreenshot\n").unwrap();
        assert_eq!(spectacle(&file).unwrap().values["hotkeyRegion"], "Meta+Shift+Print");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flameshot_and_satty_give_their_options() {
        let dir = scratch("flameshot");
        let file = dir.join("flameshot.ini");
        std::fs::write(&file, "[General]\nother=1\n").unwrap();
        assert_eq!(flameshot(&file), None);
        std::fs::write(&file, format!("[General]\nsavePath={}\nsaveAsFileExtension=.jpg\njpegQuality=75\ndrawColor=#ff0055\ndrawThickness=90\nshowMagnifier=false\ncopyURLAfterUpload=true\n", dir.display())).unwrap();
        let got = flameshot(&file).unwrap();
        assert_eq!(taken(&dir, &got), json!({ "saveDirectory": dir.to_str().unwrap(), "imageFormat": "jpg", "imageQuality": 75, "editorStrokeColor": "#FF0055", "editorStrokeWidth": 64, "pixelLoupe": false, "afterUploadCopyLink": true }));
        assert_eq!((qt_chord("Ctrl+Shift+X", true), qt_chord("Meta+Ctrl+X", false)), ("Meta+Shift+X".into(), "Meta+Ctrl+X".into()));

        let file = dir.join("config.toml");
        let write = |name: &str| std::fs::write(&file, format!("[general]\n# where to\noutput-filename = \"{name}\"\nsave-after-copy = true\n")).unwrap();
        write(&format!("{}/shot-%Y.png", dir.display()));
        let in_tmp = dir.starts_with("/tmp");
        let got = satty(&file).unwrap();
        assert_eq!(got.values.get("saveDirectory"), (!in_tmp).then(|| json!(dir.to_str().unwrap())).as_ref());
        write("~/%Y/shot.png");
        assert_eq!(taken(&dir, &satty(&file).unwrap()), json!({ "autoSave": true }));
        write("~/shot.png");
        assert_eq!(satty(&file).unwrap().values["saveDirectory"], json!(dirs::home_dir().unwrap().to_str().unwrap()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn ksnip_gives_its_options_and_shortcuts() {
        let dir = scratch("ksnip");
        let file = dir.join("ksnip.conf");
        std::fs::write(&file, "[Application]\nSaveFormat=png\nAutoSaveNewCaptures=true\n[Save]\nSaveQualityFactor=50\n[ImageGrabber]\nCaptureDelay=3000\nCaptureCursor=false\n[HotKeys]\nRectAreaHotKey=Ctrl+Shift+Print\nFullScreenHotKey=\n").unwrap();
        assert_eq!(taken(&dir, &ksnip(&file).unwrap()), json!({ "imageFormat": "png", "autoSave": true, "captureDelayMs": 3000, "includeCursor": false, "hotkeyRegion": "Ctrl+Shift+Print", "hotkeyWindow": "Alt+Shift+A, Alt+Shift+U" }));
        std::fs::write(&file, "[Save]\nSaveQualityMode=1\nSaveQualityFactor=50\n[HotKeys]\nGlobalHotKeysEnabled=false\n").unwrap();
        assert_eq!(taken(&dir, &ksnip(&file).unwrap()), json!({ "imageQuality": 50 }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_mac_tools_give_their_preferences() {
        let dir = scratch("plist");
        let file = dir.join("a.plist");
        let write = |body: &str| std::fs::write(&file, format!("<?xml version=\"1.0\"?>\n<!DOCTYPE plist PUBLIC \"x\" \"y\">\n<plist version=\"1.0\">\n<dict>{body}</dict>\n</plist>\n")).unwrap();
        // {"carbonKey":21,"carbonModifiers":768} and a cleared one.
        write(&format!("<key>exportPath</key><string>{}</string><key>videoFPS</key><integer>120</integer><key>afterScreenshotActions</key><array><integer>0</integer><integer>1</integer></array><key>old</key><dict><key>videoFPS</key><real>3.5</real><key>none</key><string/></dict><key>LAVAtakeArea</key><data>\n\teyJjYXJib25LZXkiOjIxLCJjYXJib25N\n\tb2RpZmllcnMiOjc2OH0=\n\t</data><key>LAVAtakeOCR</key><true/>", dir.display()));
        let got = cleanshot(&file, |code, mods| (code == 21 && mods == 768).then(|| "Meta+Shift+4".into())).unwrap();
        assert_eq!(taken(&dir, &got), json!({ "saveDirectory": dir.to_str().unwrap(), "videoFps": 60, "copyToClipboard": true, "autoSave": false, "hotkeyRegion": "Meta+Shift+4" }));
        write("<key>type</key><string>jpg</string><key>showsCursor</key><true/><key>location</key><string>~/a &amp; b not here</string>");
        assert_eq!(cleanshot(&file, |_, _| None), None);
        let got = screencapture(&file).unwrap();
        assert_eq!(taken(&dir, &got), json!({ "imageFormat": "jpg", "includeCursor": true }));
        assert!(got.missed[0].ends_with("/a & b not here") && !got.missed[0].starts_with('~'));
        // Cut short and nested without end: no answer, no crash.
        std::fs::write(&file, "<plist><dict><key>a").unwrap();
        assert_eq!(screencapture(&file), None);
        std::fs::write(&file, "<array>".repeat(100_000)).unwrap();
        assert_eq!(screencapture(&file), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
