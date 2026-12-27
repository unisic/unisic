use super::*;
use std::process::Command;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("unisic-settings-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn defaults_are_the_originals() {
    let s = Settings::open(temp("defaults").join("unisic.conf"));
    assert_eq!(DEFS.len(), 242);
    assert!(s.auto_save() && s.copy_to_clipboard() && s.open_editor() && !s.upload_after_capture());
    assert_eq!(s.capture_delay_ms(), 0);
    assert_eq!(s.image_format(), "png");
    assert_eq!(s.filename_template(), "Unisic_%date%_%time%");
    assert_eq!(s.external_action_timeout_sec(), 120);
    assert_eq!(s.notification_action_order(), "edit,copy,link,qr,folder,upload,ocr,trim,delete");
    assert_eq!(s.theme_name(), "unisic");
    assert_eq!(s.record_app_audio_apps(), Vec::<String>::new());
    assert!(s.discord_presence() && !s.discord_anonymous());
    assert!(s.save_directory().ends_with("Unisic") || std::env::var_os("UNISIC_PICTURES").is_some());
    assert!(s.problem().is_none() && !s.dirty());
}

#[cfg(not(windows))]
#[test]
fn hotkeys_default_to_the_originals_and_an_unbound_one_stays_unbound() {
    let path = temp("hotkeys").join("unisic.conf");
    let mut s = Settings::open(&path);
    let defaults = [s.hotkey_full_screen(), s.hotkey_region(), s.hotkey_window(), s.hotkey_record(), s.hotkey_ocr(), s.hotkey_copy_last()];
    assert_eq!(defaults, ["Meta+Shift+1", "Meta+Shift+2", "Meta+Shift+3", "Meta+Shift+R", "Meta+Shift+T", "Meta+Shift+C"]);
    assert_eq!((s.hotkey_gif().as_str(), s.hotkey_instant_replay().as_str(), s.hotkey_scroll().as_str()), ("Meta+Shift+G", "Meta+Shift+I", ""));
    assert_eq!(s.hotkey_emergency_stop(), "Ctrl+Escape");
    assert!(s.set_hotkey_region("") && s.set_hotkey_emergency_stop(""));
    s.save().unwrap();
    let saved = ini::read(&fs::read_to_string(&path).unwrap());
    assert_eq!((&saved["hotkeys/region"], &saved["hotkeys/emergencyStop"]), (&"".into(), &"".into()));
    let s = Settings::open(&path);
    assert_eq!((s.hotkey_region().as_str(), s.hotkey_emergency_stop().as_str()), ("", ""));
}

#[test]
fn names_and_keys_are_unique() {
    for (i, d) in DEFS.iter().enumerate() {
        assert!(DEFS[..i].iter().all(|o| o.name != d.name && o.key != d.key), "{}", d.name);
    }
}

#[test]
fn setters_clamp_and_report_change() {
    let mut s = Settings::open(temp("clamp").join("unisic.conf"));
    assert!(s.set_image_quality(500));
    assert_eq!(s.image_quality(), 100);
    assert!(!s.set_image_quality(100));
    assert!(s.set_image_quality(0));
    assert_eq!(s.image_quality(), 1);
    assert!(s.set_external_action_timeout_sec(1));
    assert_eq!(s.external_action_timeout_sec(), EXTERNAL_ACTION_TIMEOUT_MIN_SEC);
    assert!(!s.set("noSuchSetting", true.into()));
    assert!(!s.set("autoSave", "maybe".into()));
    assert!(s.set("autoSave", "false".into()) && !s.auto_save());
    assert!(s.set_recent_games(vec!["a".into(), "b".into()]));
    assert_eq!(s.recent_games(), ["a", "b"]);
}

// A value of every setting that differs from its default and survives its clamp.
fn other(d: &Def) -> Value {
    match d.kind {
        Kind::Bool(b) => (!b).into(),
        Kind::Int(n, lo, hi) => (if n < hi { hi.min(n.saturating_add(7)) } else { lo }).into(),
        Kind::Str(f) => format!("{} zażółć \"x\"", f()).into(),
        Kind::List => vec!["one", "two, three"].into(),
    }
}

#[test]
fn every_setting_survives_a_reopen() {
    let path = temp("reopen").join("unisic.conf");
    let mut s = Settings::open(&path);
    for d in DEFS {
        assert!(s.set(d.name, other(d)), "{}", d.name);
    }
    s.save().unwrap();
    let s = Settings::open(&path);
    for d in DEFS {
        assert_eq!(s.get(d.name), Some(other(d)), "{}", d.name);
    }
}

// The two halves of the fresh-process round trip, run by the test below in
// processes of their own.
#[test]
#[ignore]
fn child_writes() {
    let mut s = Settings::load();
    for d in DEFS {
        s.set(d.name, other(d));
    }
    // No save: dropping the settings is what a quitting app does.
}

#[test]
#[ignore]
fn child_reads() {
    let s = Settings::load();
    assert!(s.problem().is_none());
    for d in DEFS {
        assert_eq!(s.get(d.name), Some(other(d)), "{}", d.name);
    }
}

#[test]
fn a_fresh_process_reads_what_another_wrote() {
    // With only the data moved the config goes along, never to the user's own.
    for (name, place) in [("UNISIC_CONFIG", ""), ("UNISIC_DATA", "config")] {
        let dir = temp(&format!("process-{name}"));
        for child in ["tests::child_writes", "tests::child_reads"] {
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", child, "--ignored"])
                .env_remove("UNISIC_CONFIG")
                .env(name, &dir)
                .output()
                .unwrap();
            assert!(out.status.success(), "{child}: {}", String::from_utf8_lossy(&out.stdout));
            assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{child} did not run");
        }
        assert!(dir.join(place).join("unisic.conf").exists());
    }
}

#[test]
fn a_save_keeps_what_another_process_wrote_since() {
    let path = temp("merge").join("unisic.conf");
    let mut running = Settings::open(&path);
    running.set_capture_delay_ms(1000);
    running.save().unwrap();
    // --import-settings beside the running app.
    let mut import = Settings::open(&path);
    import.set_auto_save(!import.auto_save());
    import.set_capture_delay_ms(2000);
    let auto_save = import.auto_save();
    import.save().unwrap();
    // The running app's save at quit, with nothing changed since its last one.
    running.save().unwrap();
    assert_eq!((Settings::open(&path).auto_save(), Settings::open(&path).capture_delay_ms()), (auto_save, 2000));
    // What it sets after the import is its own to write, and only that.
    running.set_capture_delay_ms(3000);
    running.save().unwrap();
    assert_eq!((Settings::open(&path).auto_save(), Settings::open(&path).capture_delay_ms()), (auto_save, 3000));
}

#[test]
fn reads_the_originals_file_and_keeps_what_it_does_not_know() {
    let path = temp("original").join("unisic.conf");
    let conf = concat!(
        "[General]\nautoSave=false\nsaveDirectory=/shots\nthemeName=nord\n\n",
        "[audio]\nrecordSystemAudio=true\n\n[clips]\nsystemAudio=false\n\n",
        "[record]\nportalRestoreTokenMonitor%40HDMI-A-1=tok\nblob=@ByteArray(\\0\\x1)\n\n",
        "[ui]\ntheme=nord\nthemesSeededFiles=a.json, b.json\n",
    );
    fs::write(&path, conf).unwrap();
    let mut s = Settings::open(&path);
    assert!(!s.auto_save() && s.record_system_audio() && !s.clip_system_audio() && !s.dirty());
    let shots = if cfg!(windows) { "\\shots" } else { "/shots" };
    assert_eq!((s.save_directory().as_str(), s.theme_name().as_str()), (shots, "nord"));
    s.set_auto_save(true);
    s.set_record_system_audio(false);
    s.save().unwrap();
    let text = fs::read_to_string(&path).unwrap();
    let want = conf.replace("autoSave=false", "autoSave=true").replace("recordSystemAudio=true", "recordSystemAudio=false");
    assert_eq!(text, want);
    assert!(!Settings::open(&path).record_system_audio());
}

#[test]
fn a_resource_keeps_its_slashes_where_a_file_of_the_user_gets_the_systems() {
    let path = temp("resource").join("unisic.conf");
    let icon = ":/resources/icons/tray/unisic-tray-light.svg";
    fs::write(&path, format!("[General]\nsaveDirectory=C:/shots\n\n[ui]\ntrayIconPath={icon}\n")).unwrap();
    let s = Settings::open(&path);
    assert_eq!(s.tray_icon_path(), icon);
    assert_eq!(s.save_directory(), if cfg!(windows) { "C:\\shots" } else { "C:/shots" });
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_is_never_written() {
    let path = temp("unreadable").join("unisic.conf");
    fs::write(&path, b"[General]\nautoSave=\xff\n").unwrap();
    let mut s = Settings::open(&path);
    assert!(s.problem().is_some());
    s.set_auto_save(false);
    assert!(s.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), b"[General]\nautoSave=\xff\n");
}

#[cfg(unix)]
#[test]
fn an_unwritable_folder_is_reported_and_nothing_is_lost() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("readonly");
    let path = dir.join("unisic.conf");
    let mut s = Settings::open(&path);
    s.set_image_format("webp");
    s.save().unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    // Root writes anywhere, so there is nothing to see.
    if fs::write(dir.join("x"), "").is_ok() {
        return;
    }
    let mut s = Settings::open(&path);
    assert!(s.problem().unwrap().contains("cannot write"), "{:?}", s.problem());
    assert_eq!(s.image_format(), "webp");
    s.set_image_format("jpg");
    assert!(s.save().is_err() && s.dirty());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(Settings::open(&path).image_format(), "webp");
    s.save().unwrap();
    assert!(s.problem().is_none());
    assert_eq!(Settings::open(&path).image_format(), "jpg");
}

#[test]
fn export_carries_defaults_and_import_takes_them_back() {
    let dir = temp("export");
    let mut a = Settings::open(dir.join("a/unisic.conf"));
    a.set_capture_delay_ms(500);
    a.set_theme_name("nord");
    let servers = serde_json::json!([{ "name": "mine", "requestURL": "https://x" }, { "name": "catbox.moe" }]);
    let file = a.export(&dir.join("backup"), servers.clone()).unwrap();
    assert_eq!(file, dir.join("backup.json"));
    let root: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(root["app"], "unisic");
    assert_eq!(root["settings"].as_object().unwrap().len(), DEFS.len());
    assert_eq!(root["settings"]["autoSave"], true);
    assert_eq!(root["settings"]["themeName"], "nord");
    // The file names the server on top as the active one, as the original keeps them.
    assert_eq!((&root["destinations"], &root["settings"]["activeDestination"]), (&servers, &"mine".into()));

    let mut b = Settings::open(dir.join("b/unisic.conf"));
    let done = b.import(&file).unwrap();
    assert_eq!((done.applied, done.skipped.len(), done.action_disarmed), (DEFS.len(), 0, false));
    assert_eq!(done.destinations.as_deref(), servers.as_array().map(Vec::as_slice));
    assert_eq!((b.capture_delay_ms(), b.theme_name().as_str()), (500, "nord"));
    assert!(b.import(&dir.join("missing.json")).is_err());
    fs::write(dir.join("other.json"), "{\"app\": \"else\"}").unwrap();
    assert_eq!(b.import(&dir.join("other.json")), Err("Not a Unisic settings file".into()));
}

#[test]
fn import_reads_the_originals_file_and_its_old_keys() {
    let dir = temp("import");
    // The shape of the C++ app's --export-settings, with keys of an older release.
    fs::write(
        dir.join("old.json"),
        r#"{"app":"unisic","version":1,"destinations":[{"name":"x"}],"settings":{
            "autoSave":false,"imageQuality":"55","general/captureDelayMs":1000,"video/quality":20,
            "ocr/languages":"pol+eng","hotkeyRegion":"Print","madeUp":1,"gifFps":[1],
            "externalActionEnabled":true,"externalActionCommand":"rm -rf $input"}}"#,
    )
    .unwrap();
    let mut s = Settings::open(dir.join("unisic.conf"));
    let mut done = s.import(&dir.join("old.json")).unwrap();
    // The order is the file's or the alphabet's, by a serde_json feature the workspace may switch on.
    done.skipped.sort();
    assert_eq!(done.skipped, ["gifFps", "madeUp"]);
    assert!(done.action_disarmed && !s.external_action_enabled());
    assert_eq!(s.external_action_command(), "rm -rf $input");
    assert!(!s.auto_save() && !s.ocr_auto_language());
    assert_eq!((s.image_quality(), s.capture_delay_ms(), s.video_quality_percent()), (55, 1000, 50));
    assert_eq!((s.ocr_languages().as_str(), s.hotkey_region().as_str()), ("pol+eng", "Print"));
}


#[test]
fn recordings_and_clips_keep_their_own_system_sound_switch() {
    let mut s = Settings::open(temp("own-sound").join("unisic.conf"));
    assert!(s.record_system_audio() && s.clip_system_audio());
    let file: Map<String, Value> = serde_json::from_str(r#"{"audio/recordSystemAudio": false}"#).unwrap();
    assert_eq!(s.import_values(&file).applied, 1);
    assert!(!s.record_system_audio() && s.clip_system_audio());
}

// A dotfiles setup links unisic.conf: a save writes the file behind the link and keeps the link.
#[cfg(unix)]
#[test]
fn a_linked_file_stays_linked() {
    let dir = temp("linked");
    let (real, link) = (dir.join("dotfiles.conf"), dir.join("unisic.conf"));
    fs::write(&real, "[ocr]\nlanguages=pol\n").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut s = Settings::open(&link);
    assert!(s.set("ocrLanguages", "deu".into()));
    s.save().unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert!(fs::read_to_string(&real).unwrap().contains("languages=deu"));
}

// The original's start-up over an old setup: the old folder's file comes over, and
// someone who used the app is not shown the welcome flow again.
#[cfg(target_os = "linux")]
#[test]
fn an_old_setup_is_adopted_as_the_original_does() {
    let dir = temp("adopt");
    let conf = dir.join("unisic").join("unisic.conf");
    fs::create_dir_all(dir.join("Unisic")).unwrap();
    fs::write(dir.join("Unisic").join("unisic.conf"), "[General]\nautoSave=false\n").unwrap();
    adopt_original(&conf);
    let s = Settings::open(&conf);
    assert!(!s.auto_save() && !s.show_welcome());

    fs::write(&conf, "[General]\nwelcomeSeen=false\n").unwrap();
    adopt_original(&conf);
    assert!(Settings::open(&conf).show_welcome());

    fs::write(&conf, "").unwrap();
    fs::remove_file(dir.join("Unisic").join("unisic.conf")).unwrap();
    adopt_original(&conf);
    assert_eq!(fs::read_to_string(&conf).unwrap(), "[General]\nshowWelcome=true\n");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_pinned_setting_is_in_the_file_even_at_its_default() {
    let path = temp("pin").join("unisic.conf");
    let mut s = Settings::open(&path);
    let channel = s.update_channel();
    assert!(!s.set_update_channel(&channel) && s.pin("updateChannel") && !s.pin("updateChannel") && !s.pin("nothing"));
    s.save().unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains(&format!("channel={channel}")));
}
