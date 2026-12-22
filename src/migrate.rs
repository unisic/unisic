// The original app's files and this app's. A release build keeps its files in the
// original's folders (unisic_log::paths): both apps read and write the one unisic.conf,
// history, upload servers and counts, so there is nothing to copy, apart from what a
// 0.9.0-beta build kept in folders of its own, taken in once. A debug build, or a run with
// its folders set, has folders of its own, seeded once from the original's as the
// original's dev build seeds from its release; the history comes in on every start after.
// Nothing here writes over a value or a file the target already has.

use serde_json::Value;
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};
use unisic_settings::{DEFS, ini};

pub fn from_original() {
    let (Some(original), Some(data)) = (unisic_log::paths::original(), unisic_log::paths::data_dir()) else { return };
    let ours = (unisic_settings::config_dir(), data);
    if ours == original {
        into_shared(unisic_log::paths::beta(), &ours);
        return;
    }
    // Builds up to 0.9.0-beta kept the upload servers in the data folder.
    if !ours.0.join("destinations.json").exists() && ours.1.join("destinations.json").is_file() {
        let _ = fs::create_dir_all(&ours.0).and_then(|()| fs::rename(ours.1.join("destinations.json"), ours.0.join("destinations.json")));
    }
    if !original.0.join("unisic.conf").is_file() {
        return;
    }
    if !ours.0.join("unisic.conf").exists() {
        let report = copy_all(&original, &ours).unwrap_or_else(|report| report);
        unisic_log::info(&format!("first start: copied from the original app: {report}"));
        return;
    }
    match fs::create_dir_all(&ours.1).and_then(|()| history(&original.1, &ours.1)) {
        Ok(Some(n)) => unisic_log::info(&format!("copied {n} history entries from the original app")),
        Ok(None) => {}
        Err(e) => unisic_log::info(&format!("copying the original app's history failed: {e}")),
    }
}

/// A release build in the original's folders: a beta's files come in, then the original's
/// own start-up steps run over the result. In that order: the welcome decision written
/// first would hide the beta's own, which comes in only where the file lacks a key.
fn into_shared(beta: Option<(PathBuf, PathBuf)>, ours: &(PathBuf, PathBuf)) {
    if let Some(beta) = beta.filter(|beta| beta != ours && beta.0.join("settings.json").is_file()) {
        match copy_all(&beta, ours) {
            Ok(report) => {
                // Done once: the beta's file stays, under a name that says it was taken in.
                let _ = fs::rename(beta.0.join("settings.json"), beta.0.join("settings.json.migrated"));
                unisic_log::info(&format!("took in the 0.9.0-beta files: {report}"));
            }
            Err(report) => unisic_log::info(&format!("taking in the 0.9.0-beta files failed, tried again at the next start: {report}")),
        }
    }
    unisic_settings::adopt_original(&ours.0.join("unisic.conf"));
}

/// `old` and `new`: the config and the data folder each. Settings come from old's
/// unisic.conf, or from the settings.json of a beta build. The report, as Err when a part
/// failed; run again, it copies only what is still missing.
fn copy_all(old: &(PathBuf, PathBuf), new: &(PathBuf, PathBuf)) -> Result<String, String> {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for name in ["themes", "sounds", "tray-icons"] {
        match copy_files(&old.0.join(name), &new.0.join(name)) {
            Ok(0) => {}
            Ok(n) => done.push(format!("{n} {name}")),
            Err(e) => failed.push(format!("{name} failed: {e}")),
        }
    }
    match fs::create_dir_all(&new.1).and_then(|()| history(&old.1, &new.1)) {
        Ok(Some(n)) => done.push(format!("{n} history entries")),
        Ok(None) => {}
        Err(e) => failed.push(format!("history failed: {e}")),
    }
    match unisic_history::stats::merge(&old.1.join("unisic.stats"), &new.1.join("unisic.stats")) {
        Ok(true) => done.push("screenshot counts".into()),
        Ok(false) => {}
        Err(e) => failed.push(format!("screenshot counts failed: {e}")),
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
                failed.push(format!("the background-removal model failed: {e}"));
            }
        }
    }
    let conf = new.0.join("unisic.conf");
    let mut settings = unisic_settings::Settings::open(&conf);
    let mut values = match fs::read_to_string(old.0.join("unisic.conf")) {
        Ok(text) => ini::read(&text),
        Err(_) => {
            let beta = fs::read_to_string(old.0.join("settings.json")).map_err(|e| e.to_string());
            beta.and_then(|t| unisic_settings::Settings::exported(&t).ok_or("not a settings file".into())).unwrap_or_else(|e| {
                failed.push(format!("settings not read: {e}"));
                Default::default()
            })
        }
    };
    // A value the file already has stays: the other app's, and the newer one as likely.
    let have = ini::read(&fs::read_to_string(&conf).unwrap_or_default());
    values.retain(|k, _| {
        let raw = k.strip_prefix("General/").unwrap_or(k);
        let key = DEFS.iter().find(|d| d.name == k || d.key == raw).map_or(raw, |d| d.key);
        !have.contains_key(&if key.contains('/') { key.to_owned() } else { format!("General/{key}") })
    });
    for v in values.values_mut() {
        moved(v, old, new);
    }
    // The shortcuts the other app wrote into the desktop's config run that app.
    values.retain(|k, _| !k.ends_with("desktopShortcutsInstalled"));
    // A debug build seeds from the original as its dev build does from the release, with
    // every key unbound (the original still holds them, each press would go there and
    // show as a conflict) and no watched folder (both would upload each new file).
    if cfg!(debug_assertions) {
        let unbound = DEFS.iter().filter(|d| d.key.starts_with("hotkeys/") && matches!(d.kind, unisic_settings::Kind::Str(_)));
        for key in unbound.map(|d| d.key).chain(["upload/watchFolder"]) {
            values.insert(key.into(), "".into());
        }
    }
    let imported = settings.import_values(&values);
    done.push(format!("{} settings", imported.applied));
    if imported.action_disarmed {
        done.push("the external action switched off until checked".into());
    }
    // Servers by name: one the target lacks is added, at the end.
    let servers = |dir: &Path| -> io::Result<Vec<Value>> {
        match fs::read(dir.join("destinations.json")) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    };
    let merged = (|| {
        let mut list = servers(&new.0)?;
        let names: HashSet<String> = list.iter().filter_map(|d| d["name"].as_str().map(String::from)).collect();
        let theirs = [servers(&old.0)?, servers(&old.1)?].into_iter().find(|l| !l.is_empty()).unwrap_or_default();
        let more: Vec<Value> = theirs.into_iter().filter(|d| d["name"].as_str().is_some_and(|n| !names.contains(n))).collect();
        let n = more.len();
        if n > 0 {
            list.extend(more);
            unisic_upload::Uploads::open(&new.0).replace_all(list, &settings.active_destination()).map_err(io::Error::other)?;
        }
        io::Result::Ok(n)
    })();
    match merged {
        Ok(0) => {}
        Ok(n) => done.push(format!("{n} upload servers")),
        Err(e) => failed.push(format!("upload servers failed: {e}")),
    }
    if let Err(e) = settings.save() {
        failed.push(format!("settings not saved: {e}"));
    }
    if failed.is_empty() {
        return Ok(done.join(", "));
    }
    done.append(&mut failed);
    Err(done.join(", "))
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
    // What a failed copy leaves would pass for the file the next time.
    fs::copy(from, to).map(|_| true).inspect_err(|_| drop(fs::remove_file(to)))
}

/// What tells a history entry from the others: its file, or without one (uploaded and
/// never saved, or trashed after the upload) its time, else its link. The time as the store
/// writes it, local, so it stays the same in another time zone.
fn key(entry: &Value) -> Option<String> {
    let file = entry.get("file")?.as_str()?;
    if !file.is_empty() {
        // Qt writes "C:/..." where this app writes "C:\...".
        return Some(file.replace('\\', "/"));
    }
    let entry: unisic_history::Entry = serde_json::from_value(entry.clone()).ok()?;
    if entry.id() == 0 {
        return Some(entry.url).filter(|url| !url.is_empty());
    }
    Some(format!("ts:{}", serde_json::to_value(&entry).ok()?["ts"].as_str()?))
}

/// history.json as it is, which unisic_history reads, with each thumbnail copied into
/// our thumbs/ and the entry pointed at the copy: removing an entry deletes its
/// thumbnail, which must not be the original's.
fn history(old: &Path, new: &Path) -> io::Result<Option<usize>> {
    let (from, to, taken) = (old.join("history.json"), new.join("history.json"), new.join("history.original.json"));
    if !from.is_file() {
        return Ok(None);
    }
    let read = |file: &Path| match serde_json::from_slice(&fs::read(file)?).map_err(io::Error::other)? {
        Value::Array(list) => Ok(list),
        _ => Err(io::Error::other("not a list")),
    };
    let mut list = read(&from)?;
    let ours = if to.exists() { read(&to)? } else { Vec::new() };
    // The original's files copied before: one removed from this app's list since stays out.
    let mut seen: std::collections::HashSet<String> = fs::read(&taken).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let have: std::collections::HashSet<String> = ours.iter().filter_map(key).collect();
    list.retain(|entry| key(entry).is_some_and(|k| !have.contains(&k) && !seen.contains(&k)));
    if list.is_empty() {
        return Ok(None);
    }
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
    let added = list.len();
    seen.extend(list.iter().filter_map(key));
    // Newest first, as the store keeps it; an entry whose time does not read goes last.
    let mut all: Vec<Value> = ours.into_iter().chain(list).collect();
    all.sort_by_cached_key(|entry| std::cmp::Reverse(serde_json::from_value::<unisic_history::Entry>(entry.clone()).ok().map(|e| e.time)));
    let tmp = new.join("history.json.migrate.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(&all).map_err(io::Error::other)?)?;
    fs::rename(&tmp, &to)?;
    fs::write(&taken, serde_json::to_vec(&seen).map_err(io::Error::other)?)?;
    Ok(Some(added))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Escaped as QSettings writes it: a Windows path's backslashes are doubled.
        let conf = format!("[General]\nautoSave=false\n[ui]\ntrayIconPath={}\n[hotkeys]\nregion=Meta+R\n[upload]\nactiveDestination=b\nwatchFolder=/w\n", icon.display().to_string().replace('\\', "\\\\"));
        fs::write(old.0.join("unisic.conf"), conf).unwrap();
        fs::write(old.0.join("destinations.json"), r#"[{"name":"a","type":"Custom"},{"name":"b","type":"Custom"}]"#).unwrap();
        let thumb = old.1.join("thumbs/t.png");
        fs::write(&thumb, b"t").unwrap();
        let shots = [root.join("x.png"), root.join("y.png")];
        shots.iter().for_each(|f| fs::write(f, b"x").unwrap());
        let list = serde_json::json!([
            {"file": shots[0], "thumb": thumb, "kind": "image", "ts": "2026-12-16T20:55:34", "fav": true},
            {"file": shots[1], "thumb": "/elsewhere/u.png", "kind": "image", "ts": "2026-12-16T20:55:33"},
        ]);
        fs::write(old.1.join("history.json"), list.to_string()).unwrap();
        unisic_history::stats::record(&old.1.join("unisic.stats"), "2026-03-01".parse().unwrap()).unwrap();

        let report = copy_all(&old, &new).unwrap();
        assert!(report.contains("2 history entries") && report.contains("2 upload servers"), "{report}");
        let s = unisic_settings::Settings::open(new.0.join("unisic.conf"));
        assert!(!s.auto_save());
        // Tests build in debug: the dev build's seed binds no key, the defaults neither.
        assert_eq!((s.hotkey_region(), s.hotkey_full_screen(), s.watch_folder()), (String::new(), String::new(), String::new()));
        assert_eq!(Path::new(&s.tray_icon_path()), new.0.join("tray-icons/mine.png"));
        assert!(new.0.join("tray-icons/mine.png").is_file() && new.0.join("themes/nord.json").is_file());
        assert!(new.1.join("unisic.stats").is_file());
        let servers: Value = serde_json::from_slice(&fs::read(new.0.join("destinations.json")).unwrap()).unwrap();
        assert_eq!(servers[0]["name"], "b");
        let entries = unisic_history::Store::new(new.1.clone()).load().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].thumb.as_deref(), Some(new.1.join("thumbs/t.png").as_path()));
        assert!(entries[0].favorite && entries[1].thumb.is_none());
        assert!(thumb.is_file());

        // Once: a second run changes nothing this app already has.
        fs::write(old.1.join("history.json"), "[]").unwrap();
        copy_all(&old, &new).unwrap();
        assert_eq!(unisic_history::Store::new(new.1.clone()).load().unwrap().len(), 2);

        // The history on every start: a newer capture of the original comes in, in time
        // order; one removed here since does not come back.
        let mut kept = fs::read_to_string(new.1.join("history.json")).unwrap();
        let ours: Vec<Value> = serde_json::from_str(&kept).unwrap();
        kept = serde_json::to_string(&ours[..1]).unwrap();
        fs::write(new.1.join("history.json"), kept).unwrap();
        let later = root.join("z.png");
        fs::write(&later, b"z").unwrap();
        let list = serde_json::json!([
            {"file": later, "kind": "image", "ts": "2026-12-17T10:00:00"},
            {"file": shots[1], "kind": "image", "ts": "2026-12-16T20:55:33"},
        ]);
        fs::write(old.1.join("history.json"), list.to_string()).unwrap();
        assert_eq!(history(&old.1, &new.1).unwrap(), Some(1));
        let entries = unisic_history::Store::new(new.1.clone()).load().unwrap();
        assert_eq!(entries.iter().map(|e| e.file.clone()).collect::<Vec<_>>(), [later.clone(), shots[0].clone()]);
        assert_eq!(history(&old.1, &new.1).unwrap(), None);
        fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn a_beta_fills_in_what_the_shared_files_lack() {
        let root = std::env::temp_dir().join(format!("unisic-migrate-beta-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let beta = (root.join("beta/config"), root.join("beta/data"));
        let shared = (root.join("shared/config"), root.join("shared/data"));
        fs::create_dir_all(&beta.0).unwrap();
        fs::create_dir_all(&beta.1).unwrap();
        fs::create_dir_all(&shared.0).unwrap();
        let settings = r#"{"app":"unisic","version":1,"settings":{"autoSave":true,"themeName":"nord","desktopShortcutsInstalled":true}}"#;
        fs::write(beta.0.join("settings.json"), settings).unwrap();
        fs::write(shared.0.join("unisic.conf"), "[General]\nautoSave=false\n\n[record]\nkeep=@ByteArray(x)\n").unwrap();
        fs::write(beta.1.join("destinations.json"), r#"[{"name":"a","type":"Custom"},{"name":"mine","type":"Custom"}]"#).unwrap();
        fs::write(shared.0.join("destinations.json"), r#"[{"name":"a","type":"Custom","requestURL":"https://shared"}]"#).unwrap();
        for (dir, day) in [(&beta.1, 1), (&shared.1, 2)] {
            unisic_history::stats::record(&dir.join("unisic.stats"), format!("2026-03-0{day}").parse().unwrap()).unwrap();
        }

        let report = copy_all(&beta, &shared).unwrap();
        assert!(report.contains("1 upload servers") && report.contains("screenshot counts"), "{report}");
        let s = unisic_settings::Settings::open(shared.0.join("unisic.conf"));
        assert!(!s.auto_save() && !s.desktop_shortcuts_installed());
        assert_eq!(s.theme_name(), "nord");
        assert!(fs::read_to_string(shared.0.join("unisic.conf")).unwrap().contains("keep=@ByteArray(x)\n"));
        let servers: Vec<Value> = serde_json::from_slice(&fs::read(shared.0.join("destinations.json")).unwrap()).unwrap();
        let names: Vec<_> = servers.iter().filter_map(|d| d["name"].as_str()).collect();
        assert!(names.contains(&"mine") && servers.iter().any(|d| d["requestURL"] == "https://shared"), "{names:?}");
        assert_eq!(unisic_history::stats::read(&shared.1.join("unisic.stats"), "2026-03-02".parse().unwrap()).total, 2);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_failed_import_is_tried_again_and_doubles_nothing() {
        let root = std::env::temp_dir().join(format!("unisic-migrate-retry-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let beta = (root.join("beta/config"), root.join("beta/data"));
        let shared = (root.join("shared/config"), root.join("shared/data"));
        for dir in [&beta.0, &beta.1, &shared.0, &shared.1] {
            fs::create_dir_all(dir).unwrap();
        }
        let shot = root.join("x.png");
        fs::write(&shot, b"x").unwrap();
        fs::write(beta.0.join("settings.json"), r#"{"app":"unisic","settings":{"autoSave":false}}"#).unwrap();
        fs::write(beta.0.join("destinations.json"), r#"[{"name":"mine","type":"Custom"}]"#).unwrap();
        fs::write(beta.1.join("history.json"), serde_json::json!([{"file": shot, "ts": "2026-12-16T20:55:34"}]).to_string()).unwrap();
        fs::write(shared.1.join("history.json"), "{}").unwrap();
        into_shared(Some(beta.clone()), &shared);
        assert!(beta.0.join("settings.json").is_file());
        assert!(!unisic_settings::Settings::open(shared.0.join("unisic.conf")).auto_save());

        // Servers that cannot be read are a failure too, not an empty list.
        fs::write(shared.1.join("history.json"), "[]").unwrap();
        let servers = fs::read(beta.0.join("destinations.json")).unwrap();
        fs::write(beta.0.join("destinations.json"), "[").unwrap();
        into_shared(Some(beta.clone()), &shared);
        assert!(beta.0.join("settings.json").is_file());

        fs::write(beta.0.join("destinations.json"), servers).unwrap();
        into_shared(Some(beta.clone()), &shared);
        assert!(!beta.0.join("settings.json").exists() && beta.0.join("settings.json.migrated").is_file());
        // The marker gone, as when it could not be renamed: nothing comes in twice.
        copy_all(&beta, &shared).unwrap_err();
        assert_eq!(unisic_history::Store::new(shared.1.clone()).load().unwrap().len(), 1);
        let servers: Vec<Value> = serde_json::from_slice(&fs::read(shared.0.join("destinations.json")).unwrap()).unwrap();
        assert_eq!(servers.iter().filter(|d| d["name"] == "mine").count(), 1);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn entries_without_a_file_are_told_apart_by_time() {
        let root = std::env::temp_dir().join(format!("unisic-migrate-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (old, new) = (root.join("old"), root.join("new"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        let link = |ts: &str, url: &str| serde_json::json!({"file": "", "ts": ts, "url": url});
        let (a, b, c) = (link("2026-12-16T20:55:34", "https://a"), link("2026-12-16T20:55:35", ""), link("", "https://c"));
        // Its link changed here since: still the same entry.
        fs::write(new.join("history.json"), serde_json::json!([link("2026-12-16T20:55:34.000", "https://a2")]).to_string()).unwrap();
        // "" is what builds before this one noted for every one of them.
        fs::write(new.join("history.original.json"), r#"[""]"#).unwrap();
        fs::write(old.join("history.json"), serde_json::json!([a, b, c]).to_string()).unwrap();
        assert_eq!(history(&old, &new).unwrap(), Some(2));
        fs::write(new.join("history.json"), "[]").unwrap();
        assert_eq!(history(&old, &new).unwrap(), Some(1), "only the one that was here before");
        assert_eq!(history(&old, &new).unwrap(), None);
        fs::remove_dir_all(&root).unwrap();
    }

    // A beta user who finished the welcome flow is not shown it again by the move.
    #[test]
    fn a_beta_users_welcome_choice_survives_the_move() {
        let root = std::env::temp_dir().join(format!("unisic-migrate-welcome-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let beta = (root.join("beta/config"), root.join("beta/data"));
        let shared = (root.join("shared/config"), root.join("shared/data"));
        fs::create_dir_all(&beta.0).unwrap();
        fs::write(beta.0.join("settings.json"), r#"{"app": "unisic", "settings": {"autoSave": false}}"#).unwrap();
        into_shared(Some(beta), &shared);
        let s = unisic_settings::Settings::open(shared.0.join("unisic.conf"));
        let conf = fs::read_to_string(shared.0.join("unisic.conf")).unwrap_or_default();
        fs::remove_dir_all(&root).unwrap();
        assert!(!s.auto_save() && !s.show_welcome(), "{conf}");
    }
}
