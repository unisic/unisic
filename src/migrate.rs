// The first start over an install of the original app: a one-time copy of its settings,
// upload servers, history with its thumbnails, screenshot counts, themes, sounds, tray
// icons and background-removal model into this app's folders. The original's files are
// only read, and nothing here is copied over a file this app already has.
//
// Linux only: there the original keeps unisic.conf in ~/.config/unisic and its data in
// ~/.local/share/Unisic/unisic, the folders `dirs` names. On Windows and macOS Qt's
// folders are not the ones `dirs` gives.

use serde_json::{Map, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Runs once: settings.json is written last, and its presence means done.
#[cfg(target_os = "linux")]
pub fn from_original() {
    let (Some(config), Some(data)) = (dirs::config_dir(), dirs::data_dir()) else { return };
    let Ok(new_data) = unisic_upload::data_dir() else { return };
    let (old, new) = ((config.join("unisic"), data.join("Unisic/unisic")), (unisic_settings::config_dir(), new_data));
    if new.0.join("settings.json").exists() || !old.0.join("unisic.conf").is_file() {
        return;
    }
    let Ok(store) = unisic_history::Store::default_location() else { return };
    let report = copy_all(&old, &new, store.dir());
    unisic_log::info(&format!("first start: copied from the original app: {report}"));
}

#[cfg(not(target_os = "linux"))]
pub fn from_original() {}

/// `old` and `new`: the config and the data folder of each app. `history_dir`: where the list
/// and the counts go, the release build's even for a debug one.
fn copy_all(old: &(PathBuf, PathBuf), new: &(PathBuf, PathBuf), history_dir: &Path) -> String {
    let mut done = Vec::new();
    for name in ["themes", "sounds", "tray-icons"] {
        match copy_files(&old.0.join(name), &new.0.join(name)) {
            Ok(0) => {}
            Ok(n) => done.push(format!("{n} {name}")),
            Err(e) => done.push(format!("{name} failed: {e}")),
        }
    }
    if let Err(e) = fs::create_dir_all(&new.1) {
        return format!("nothing, {}: {e}", new.1.display());
    }
    match fs::create_dir_all(history_dir).and_then(|()| history(&old.1, history_dir)) {
        Ok(Some(n)) => done.push(format!("{n} history entries")),
        Ok(None) => {}
        Err(e) => done.push(format!("history failed: {e}")),
    }
    match copy_new(&old.1.join("unisic.stats"), &history_dir.join("unisic.stats")) {
        Ok(true) => done.push("screenshot counts".into()),
        Ok(false) => {}
        Err(e) => done.push(format!("screenshot counts failed: {e}")),
    }
    // 181 MB, copied here and not on a thread: a batch flag exits right after this and
    // would cut the copy short, and the migration never runs again. fs::copy goes through
    // copy_file_range, a reflink on btrfs and XFS, an in-kernel copy elsewhere; once.
    // A partial copy never takes the model's name.
    let (model, to) = (old.1.join("models/birefnet-lite.onnx"), new.1.join("models/birefnet-lite.onnx"));
    if fs::metadata(&model).is_ok_and(|m| m.len() == unisic_ocr::background::MODEL.bytes) && !to.exists() {
        let part = to.with_extension("onnx.part");
        let copied = fs::create_dir_all(new.1.join("models")).and_then(|()| fs::copy(&model, &part)).and_then(|_| fs::rename(&part, &to));
        match copied {
            Ok(()) => done.push("the background-removal model".into()),
            Err(e) => {
                let _ = fs::remove_file(&part);
                done.push(format!("the background-removal model failed: {e}"));
            }
        }
    }
    let mut settings = unisic_settings::Settings::open(new.0.join("settings.json"));
    let text = fs::read_to_string(old.0.join("unisic.conf")).unwrap_or_default();
    let mut values = ini(&text);
    for v in values.values_mut() {
        moved(v, old, new);
    }
    // Where the original saved when its file names no folder (Settings.h defaultSaveDir),
    // as its own --export-settings writes; not this app's Unisic-gpui folders.
    for (key, dir, fallback) in [("General/saveDirectory", dirs::picture_dir(), "Pictures"), ("General/videoSaveDirectory", dirs::video_dir(), "Videos")] {
        if let Some(dir) = dir.or_else(|| dirs::home_dir().map(|h| h.join(fallback))) {
            values.entry(key).or_insert(dir.join("Unisic").to_string_lossy().into_owned().into());
        }
    }
    // The shortcuts the original wrote into the desktop's config run the original.
    values.remove("hotkeys/desktopShortcutsInstalled");
    // A debug build seeds from the original as its dev build does from the release, with
    // every key unbound (the original still holds them, each press would go there and
    // show as a conflict) and no watched folder (both would upload each new file).
    if cfg!(debug_assertions) {
        let unbound = unisic_settings::DEFS.iter().filter(|d| d.key.starts_with("hotkeys/") && matches!(d.kind, unisic_settings::Kind::Str(_)));
        for key in unbound.map(|d| d.key).chain(["upload/watchFolder"]) {
            values.insert(key.into(), "".into());
        }
    }
    let imported = settings.import_values(&values);
    done.push(format!("{} settings", imported.applied));
    if imported.action_disarmed {
        done.push("the external action switched off until checked".into());
    }
    let servers = new.1.join("destinations.json");
    if !servers.exists()
        && let Ok(Value::Array(list)) = fs::read(old.0.join("destinations.json")).map_err(|_| ()).and_then(|b| serde_json::from_slice(&b).map_err(|_| ()))
    {
        let n = list.len();
        match unisic_upload::Uploads::open(&new.1).replace_all(list, &settings.active_destination()) {
            Ok(()) => done.push(format!("{n} upload servers")),
            Err(e) => done.push(format!("upload servers failed: {e}")),
        }
    }
    if let Err(e) = settings.save() {
        done.push(format!("settings not saved: {e}"));
    }
    done.join(", ")
}

/// A path into the original's folders, as one into ours: a custom tray icon or sound.
fn moved(v: &mut Value, old: &(PathBuf, PathBuf), new: &(PathBuf, PathBuf)) {
    match v {
        Value::String(s) => {
            for (from, to) in [(&old.0, &new.0), (&old.1, &new.1)] {
                if let Ok(rest) = Path::new(s.as_str()).strip_prefix(from) {
                    *s = to.join(rest).to_string_lossy().into_owned();
                    return;
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|v| moved(v, old, new)),
        _ => {}
    }
}

/// The files of `from` that `to` lacks; folders are left out.
fn copy_files(from: &Path, to: &Path) -> io::Result<usize> {
    let Ok(list) = fs::read_dir(from) else { return Ok(0) };
    let mut n = 0;
    for file in list.flatten().filter(|f| f.file_type().is_ok_and(|t| t.is_file() || t.is_symlink())) {
        fs::create_dir_all(to)?;
        n += copy_new(&file.path(), &to.join(file.file_name()))? as usize;
    }
    Ok(n)
}

/// Copies `from` when it is there and `to` is not.
fn copy_new(from: &Path, to: &Path) -> io::Result<bool> {
    if !from.is_file() || to.exists() {
        return Ok(false);
    }
    fs::copy(from, to).map(|_| true)
}

/// history.json as it is, which unisic_history reads, with each thumbnail copied into
/// our thumbs/ and the entry pointed at the copy: removing an entry deletes its
/// thumbnail, which must not be the original's.
fn history(old: &Path, new: &Path) -> io::Result<Option<usize>> {
    let (from, to) = (old.join("history.json"), new.join("history.json"));
    if to.exists() || !from.is_file() {
        return Ok(None);
    }
    let Value::Array(mut list) = serde_json::from_slice(&fs::read(&from)?).map_err(io::Error::other)? else {
        return Err(io::Error::other("not a list"));
    };
    let (old_thumbs, new_thumbs) = (old.join("thumbs"), new.join("thumbs"));
    fs::create_dir_all(&new_thumbs)?;
    for entry in list.iter_mut().filter_map(Value::as_object_mut) {
        let thumb = entry.get("thumb").and_then(Value::as_str).map(PathBuf::from);
        let copy = thumb.as_deref().and_then(|t| Some(new_thumbs.join(t.strip_prefix(&old_thumbs).ok()?)));
        match (thumb, copy) {
            (Some(thumb), Some(copy)) if copy_new(&thumb, &copy).is_ok() && copy.is_file() => {
                entry.insert("thumb".into(), copy.to_string_lossy().into_owned().into());
            }
            _ => {
                entry.remove("thumb");
            }
        }
    }
    let tmp = new.join("history.json.migrate.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(&list).map_err(io::Error::other)?)?;
    fs::rename(&tmp, &to)?;
    Ok(Some(list.len()))
}

/// QSettings' INI file as "group/key" to a string, or to a list for a comma list.
/// [General] keys come as "General/key", which `import_values` folds to the top level.
/// Values QSettings stores as @Variant or @ByteArray are left out: no setting uses one.
fn ini(text: &str) -> Map<String, Value> {
    let mut out = Map::new();
    let mut group = String::from("General/");
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = unpercent(name) + "/";
        } else if let Some((key, value)) = line.split_once('=').filter(|_| !line.starts_with(';'))
            && let Some(value) = variant(value.trim())
        {
            out.insert(group.clone() + &unpercent(key.trim()), value);
        }
    }
    out
}

/// QSettings' key escapes: %XX for a Latin-1 character, %UXXXX for any other.
fn unpercent(key: &str) -> String {
    let mut out = String::new();
    let mut rest = key;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let wide = rest.starts_with('U');
        let digits = if wide { rest.get(1..5) } else { rest.get(..2) };
        match digits.and_then(|d| u32::from_str_radix(d, 16).ok()).and_then(char::from_u32) {
            Some(c) => {
                out.push(c);
                rest = &rest[if wide { 5 } else { 2 }..];
            }
            None => out.push('%'),
        }
    }
    out + rest
}

/// After QSettingsPrivate::iniUnescapedStringList: quotes keep commas and spaces,
/// a comma outside them makes a list, backslash escapes as in C.
fn variant(value: &str) -> Option<Value> {
    if value.starts_with("@Invalid()") {
        return Some(Value::Array(Vec::new()));
    }
    let value = match value.strip_prefix('@') {
        Some(rest) if rest.starts_with('@') => rest,
        Some(_) => return None,
        None => value,
    };
    let mut items = vec![(String::new(), false)];
    let (mut quoted, mut chars) = (false, value.chars().peekable());
    while let Some(c) = chars.next() {
        let item = items.last_mut().expect("never empty");
        match c {
            '"' => (quoted, item.1) = (!quoted, true),
            ',' if !quoted => items.push((String::new(), false)),
            '\\' => match chars.next() {
                Some('a') => item.0.push('\x07'),
                Some('b') => item.0.push('\x08'),
                Some('f') => item.0.push('\x0c'),
                Some('n') => item.0.push('\n'),
                Some('r') => item.0.push('\r'),
                Some('t') => item.0.push('\t'),
                Some('v') => item.0.push('\x0b'),
                Some('x') => {
                    let mut code = 0;
                    while let Some(d) = chars.peek().and_then(|c| c.to_digit(16)) {
                        code = code * 16 + d;
                        chars.next();
                    }
                    item.0.extend(char::from_u32(code));
                }
                Some(d @ '0'..='7') => {
                    let mut code = d.to_digit(8).unwrap_or(0);
                    while let Some(d) = chars.peek().and_then(|c| c.to_digit(8)) {
                        code = code * 8 + d;
                        chars.next();
                    }
                    item.0.extend(char::from_u32(code));
                }
                Some(other) => item.0.push(other),
                None => {}
            },
            c => item.0.push(c),
        }
    }
    let mut items: Vec<String> = items.into_iter().map(|(s, quoted)| if quoted { s } else { s.trim().to_owned() }).collect();
    Some(if items.len() == 1 { items.remove(0).into() } else { items.into_iter().map(Value::from).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_qsettings_writes() {
        let v = ini(concat!(
            "[General]\nautoSave=true\nsoundVolume=50\n",
            "[capture]\nlastRegion=\"HDMI-A-1|1022,721,398,82\"\n",
            "[audio]\nrecordAppAudioApps=@Invalid()\n",
            "[clips]\nrecentGames=1797\\tMarvel\\x2019s, 22\\tOther\n",
            "[editor]\nfontFamily=Noto Sans Mono\nhiddenTools=\n",
            "[record]\nportalRestoreTokenMonitor%40HDMI-A-1=x\nraw=@ByteArray(abc)\nat=@@home\n",
        ));
        assert_eq!(v["General/autoSave"], "true");
        assert_eq!(v["General/soundVolume"], "50");
        assert_eq!(v["capture/lastRegion"], "HDMI-A-1|1022,721,398,82");
        assert_eq!(v["audio/recordAppAudioApps"], serde_json::json!([]));
        assert_eq!(v["clips/recentGames"], serde_json::json!(["1797\tMarvel\u{2019}s", "22\tOther"]));
        assert_eq!(v["editor/fontFamily"], "Noto Sans Mono");
        assert_eq!(v["editor/hiddenTools"], "");
        assert!(v.contains_key("record/portalRestoreTokenMonitor@HDMI-A-1"));
        assert!(!v.contains_key("record/raw"));
        assert_eq!(v["record/at"], "@home");
    }

    #[test]
    fn copies_once_and_never_points_at_the_originals_files() {
        let root = std::env::temp_dir().join(format!("unisic-migrate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let old = (root.join("old/config"), root.join("old/data"));
        let new = (root.join("new/config"), root.join("new/data"));
        fs::create_dir_all(old.0.join("themes")).unwrap();
        fs::create_dir_all(old.1.join("thumbs")).unwrap();
        let icon = old.0.join("tray-icons/mine.png");
        fs::create_dir_all(icon.parent().unwrap()).unwrap();
        fs::write(&icon, b"png").unwrap();
        fs::write(old.0.join("themes/nord.json"), b"{}").unwrap();
        let conf = format!("[General]\nautoSave=false\n[ui]\ntrayIconPath={}\n[hotkeys]\nregion=Meta+R\n[upload]\nactiveDestination=b\nwatchFolder=/w\n", icon.display());
        fs::write(old.0.join("unisic.conf"), conf).unwrap();
        fs::write(old.0.join("destinations.json"), r#"[{"name":"a","type":"Custom"},{"name":"b","type":"Custom"}]"#).unwrap();
        let thumb = old.1.join("thumbs/t.png");
        fs::write(&thumb, b"t").unwrap();
        let shots = [root.join("x.png"), root.join("y.png")];
        shots.iter().for_each(|f| fs::write(f, b"x").unwrap());
        let list = serde_json::json!([
            {"file": shots[0], "thumb": thumb, "kind": "image", "ts": "2026-12-16T20:55:33", "fav": true},
            {"file": shots[1], "thumb": "/elsewhere/u.png", "kind": "image", "ts": "2026-12-16T20:55:34"},
        ]);
        fs::write(old.1.join("history.json"), list.to_string()).unwrap();
        fs::write(old.1.join("unisic.stats"), b"{}").unwrap();

        let report = copy_all(&old, &new, &new.1);
        assert!(report.contains("2 history entries") && report.contains("2 upload servers"), "{report}");
        let s = unisic_settings::Settings::open(new.0.join("settings.json"));
        assert!(!s.auto_save());
        // Tests build in debug: the dev build's seed binds no key, the defaults neither.
        assert_eq!((s.hotkey_region(), s.hotkey_full_screen(), s.watch_folder()), (String::new(), String::new(), String::new()));
        assert_eq!(Path::new(&s.tray_icon_path()), new.0.join("tray-icons/mine.png"));
        assert!(new.0.join("tray-icons/mine.png").is_file() && new.0.join("themes/nord.json").is_file());
        assert!(new.1.join("unisic.stats").is_file());
        let servers: Value = serde_json::from_slice(&fs::read(new.1.join("destinations.json")).unwrap()).unwrap();
        assert_eq!(servers[0]["name"], "b");
        let entries = unisic_history::Store::new(new.1.clone()).load().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].thumb.as_deref(), Some(new.1.join("thumbs/t.png").as_path()));
        assert!(entries[0].favorite && entries[1].thumb.is_none());
        assert!(thumb.is_file());

        // Once: a second run changes nothing this app already has.
        fs::write(old.1.join("history.json"), "[]").unwrap();
        copy_all(&old, &new, &new.1);
        assert_eq!(unisic_history::Store::new(new.1.clone()).load().unwrap().len(), 2);
        fs::remove_dir_all(&root).unwrap();
    }
}
