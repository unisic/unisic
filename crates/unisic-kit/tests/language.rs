//! AppContext::applyLanguage: the setting `uiLanguage` changes the language of every
//! text at once. In a process of its own, the language is one per process.
use unisic_i18n::{tr, translation_in};
use unisic_kit::settings;

#[gpui::test]
fn a_change_of_the_setting_changes_the_language_at_once(cx: &mut gpui::TestAppContext) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("language");
    let _ = std::fs::remove_dir_all(&dir);
    // Safe: the only test of this binary, nothing else reads the environment yet.
    unsafe {
        std::env::set_var("UNISIC_GPUI_CONFIG", &dir);
        std::env::set_var("UNISIC_GPUI_SET", "uiLanguage=pl");
    }
    cx.update(settings::init);
    let polish = translation_in("pl", "", "", "Quit").expect("the Polish catalogue has Quit");
    assert_ne!(polish, "Quit");
    assert_eq!((unisic_i18n::language(), tr("Quit")), ("pl", polish));

    cx.update(|cx| settings::update(cx, |s| s.set("uiLanguage", "de".into())));
    cx.run_until_parked();
    assert_eq!((unisic_i18n::language(), Some(tr("Quit"))), ("de", translation_in("de", "", "", "Quit")));

    // A language without a catalogue falls to the system locale's, as zh_TW does.
    cx.update(|cx| settings::update(cx, |s| s.set("uiLanguage", "zh_TW".into())));
    cx.run_until_parked();
    let system = unisic_i18n::resolve("", &unisic_settings::filename::system_locale());
    assert_eq!((unisic_i18n::language(), Some(tr("Quit"))), (system, translation_in(system, "", "", "Quit").or(Some("Quit"))));
}
