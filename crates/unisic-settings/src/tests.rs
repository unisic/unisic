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
    let s = Settings::open(temp("defaults").join("settings.json"));
    assert_eq!(DEFS.len(), 184);
    assert!(s.auto_save() && s.copy_to_clipboard() && s.open_editor() && !s.upload_after_capture());
    assert_eq!(s.capture_delay_ms(), 200);
    assert_eq!(s.image_format(), "png");
    assert_eq!(s.filename_template(), "Unisic_%date%_%time%");
    assert_eq!(s.external_action_timeout_sec(), 120);
    assert_eq!(s.notification_action_order(), "edit,copy,link,qr,folder,upload,ocr,trim,delete");
    assert_eq!(s.theme_name(), "system");
    assert_eq!(s.record_app_audio_apps(), Vec::<String>::new());
    assert!(s.save_directory().ends_with("Unisic-gpui") || std::env::var_os("UNISIC_GPUI_PICTURES").is_some());
    assert!(s.problem().is_none() && !s.dirty());
}

#[test]
fn names_and_keys_are_unique() {
    for (i, d) in DEFS.iter().enumerate() {
        assert!(DEFS[..i].iter().all(|o| o.name != d.name && o.key != d.key), "{}", d.name);
    }
}

#[test]
fn setters_clamp_and_report_change() {
    let mut s = Settings::open(temp("clamp").join("settings.json"));
    assert!(s.set_image_quality(500));
    assert_eq!(s.image_quality(), 100);
    assert!(!s.set_image_quality(100));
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
    let path = temp("reopen").join("settings.json");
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
    let dir = temp("process");
    for child in ["tests::child_writes", "tests::child_reads"] {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", child, "--ignored"])
            .env("UNISIC_GPUI_CONFIG", &dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{child}: {}", String::from_utf8_lossy(&out.stdout));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{child} did not run");
    }
    assert!(dir.join("settings.json").exists());
}

#[test]
fn a_corrupt_file_is_kept_aside_and_reported() {
    let path = temp("corrupt").join("settings.json");
    let broken = "{ \"app\": \"unisic\", \"settings\": { \"autoSave\": fal";
    fs::write(&path, broken).unwrap();
    let mut s = Settings::open(&path);
    let backup = s.corrupt_backup().expect("reported").to_owned();
    assert_eq!(fs::read_to_string(&backup).unwrap(), broken);
    assert!(s.auto_save() && s.problem().is_none());
    s.set_auto_save(false);
    s.save().unwrap();
    assert!(!Settings::open(&path).auto_save());
}

#[cfg(unix)]
#[test]
fn an_unwritable_folder_is_reported_and_nothing_is_lost() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("readonly");
    let path = dir.join("settings.json");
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
    let mut a = Settings::open(dir.join("a/settings.json"));
    a.set_capture_delay_ms(500);
    a.set_theme_name("nord");
    let file = a.export(&dir.join("backup"), Value::Null).unwrap();
    assert_eq!(file, dir.join("backup.json"));
    let root: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(root["app"], "unisic");
    assert_eq!(root["settings"].as_object().unwrap().len(), DEFS.len());
    assert_eq!(root["settings"]["autoSave"], true);
    assert_eq!(root["settings"]["themeName"], "nord");

    let mut b = Settings::open(dir.join("b/settings.json"));
    let done = b.import(&file).unwrap();
    assert_eq!((done.applied, done.skipped.len(), done.action_disarmed), (DEFS.len(), 0, false));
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
    let mut s = Settings::open(dir.join("settings.json"));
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
fn cli_modes_run_without_the_app() {
    use std::cell::RefCell;
    impl Servers for &RefCell<(Value, String)> {
        fn list(&self) -> Value {
            self.borrow().0.clone()
        }
        fn replace(&mut self, list: Value, active: &str) -> Result<(), String> {
            *self.borrow_mut() = (list, active.into());
            Ok(())
        }
    }
    let dir = temp("cli");
    // Only this test reads the settings from config_dir.
    unsafe { std::env::set_var("UNISIC_GPUI_CONFIG", dir.join("config")) };
    let out = dir.join("out.json");
    let kept = RefCell::new((serde_json::json!([{ "name": "mine" }]), String::new()));
    let servers = || Ok::<_, String>(&kept);
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(cli(&args(&["unisic", "--version"]), servers), None);
    assert_eq!(cli(&args(&["unisic", "--export-settings"]), servers), Some(2));
    assert_eq!(cli(&args(&["unisic", "--import-settings", dir.join("nope.json").to_str().unwrap()]), servers), Some(1));
    assert_eq!(cli(&args(&["unisic", "--export-settings", out.to_str().unwrap()]), servers), Some(0));
    let root: Value = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(root["destinations"], serde_json::json!([{ "name": "mine" }]));
    // An import replaces the servers and puts the one it names on top; a file with none keeps them.
    let file = dir.join("in.json");
    fs::write(&file, r#"{"app":"unisic","settings":{"activeDestination":"theirs"},"destinations":[{"name":"theirs"}]}"#).unwrap();
    assert_eq!(cli(&args(&["unisic", "--import-settings", file.to_str().unwrap()]), servers), Some(0));
    assert_eq!(*kept.borrow(), (serde_json::json!([{ "name": "theirs" }]), "theirs".to_string()));
    fs::write(&file, r#"{"app":"unisic","settings":{}}"#).unwrap();
    kept.borrow_mut().1.clear();
    assert_eq!(cli(&args(&["unisic", "--import-settings", file.to_str().unwrap()]), servers), Some(0));
    assert_eq!(kept.borrow().1, "");
}
