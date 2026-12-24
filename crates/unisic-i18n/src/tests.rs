use super::*;

#[test]
fn every_catalogue_parses_and_keeps_its_placeholders() {
    for code in LANGUAGES {
        let line = REPORT.lines().find(|l| l.starts_with(&format!("catalogue {code} "))).unwrap_or_default();
        let forms = match code {
            "pl" | "ru" => 3,
            "zh_CN" => 1,
            _ => 2,
        };
        // 2532 finished entries each, 7 of them plurals; lrelease drops the vanished ones.
        // The port's own 278 (277 in the context UnisicGpui) stand in every file but the English one.
        let finished = if code == "en" { 2532 } else { 2810 };
        let dropped = if code == "zh_CN" { 122 } else { 221 };
        assert_eq!(line, format!("catalogue {code} finished={finished} unfinished=0 dropped={dropped} plural=7 forms={forms}"));
    }
    // A translation names the %1, %2 and %n of its source, no more and no fewer.
    assert_eq!(REPORT.lines().filter(|l| l.starts_with("placeholders ")).collect::<Vec<_>>(), Vec::<&str>::new());
    assert!(REPORT.lines().any(|l| l == "keys 2595 ambiguous 33"), "{REPORT}");
    assert_eq!(KEYS.len(), 8 * 2595);
}

#[test]
fn a_source_is_translated_by_its_text_and_where_needed_its_context() {
    let t = |code, context, source| translation_in(code, context, "", source);
    assert_eq!(t("pl", "", "Quit"), Some("Zakończ"));
    assert_eq!(t("de", "", "Quit"), Some("Beenden"));
    // English has a catalogue too. Its finished entries all equal their source, which is
    // then not stored; only its plurals differ.
    assert_eq!((t("en", "", "Quit"), t("en", "", "%n shape(s)")), (None, Some("%n shape\0%n shapes")));
    // "Off" is one of the 36 sources whose translation depends on the context.
    assert!(needs_context("Off") && !needs_context("Quit"));
    assert_eq!((t("pl", "", "Off"), t("pl", "CapturePage", "Off"), t("pl", "SettingsPage", "Off")), (None, Some("Brak"), Some("Wyłączone")));
    // A context is no obstacle to a source that needs none.
    assert_eq!(t("pl", "SettingsPage", "Quit"), Some("Zakończ"));
    // qsTr's comment tells two entries of one context apart; without one of its own a
    // comment falls back to the plain entry.
    let d = |comment| translation_in("es", "HeaderSearch", comment, "Capture");
    assert_eq!((d(""), d("Settings category"), d("no such comment")), (Some("Capturar"), Some("Captura"), Some("Capturar")));
    // No entry, no language: the source.
    assert_eq!((t("pl", "", "A text of the port"), t("xx", "", "Quit")), (None, None));
    assert!(known("", "", "Quit") && known("SettingsPage", "", "Off") && !known("", "", "Off") && !known("", "", "A text of the port"));
}

#[test]
fn a_plural_takes_the_form_of_its_language() {
    let counts = [0, 1, 2, 4, 5, 11, 12, 21, 22, 25, 101, 112];
    let forms = |code: &str| counts.map(|n| plural_form(language_index(code), n));
    assert_eq!(forms("en"), [1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
    assert_eq!(forms("de"), forms("en"));
    assert_eq!(forms("fr"), [0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
    assert_eq!(forms("pl"), [2, 0, 1, 1, 2, 2, 2, 2, 1, 2, 2, 2]);
    assert_eq!(forms("ru"), [2, 0, 1, 1, 2, 2, 2, 0, 1, 2, 0, 2]);
    assert_eq!(forms("zh_CN"), [0; 12]);

    let source = "%n shape(s)";
    assert_eq!([1, 3, 5, 22].map(|n| trn_in("pl", source, n)), ["1 kształt", "3 kształty", "5 kształtów", "22 kształty"]);
    assert_eq!([1, 2].map(|n| trn_in("en", source, n)), ["1 shape", "2 shapes"]);
    // With no catalogue Qt fills the number into the source.
    assert_eq!(trn_in("", source, 2), "2 shape(s)");
    assert_eq!(arg(&trn_in("pl", "Added %n shortcut(s) to %1", 2), &[&"KDE"]), "Dodano 2 skróty do KDE");
}

#[test]
fn arguments_fill_the_placeholders_lowest_first() {
    assert_eq!(arg("Upload failed: %1", &[&"timeout"]), "Upload failed: timeout");
    // A translation may turn the order around.
    assert_eq!(arg("%2 von %1", &[&3, &"zehn"]), "zehn von 3");
    assert_eq!(arg("%1 and %1, %3", &[&"a", &"b"]), "a and a, b");
    // An argument's own text is not read again; a placeholder with no argument stays.
    assert_eq!(arg("%1 %2 %3", &[&"%2", &"x"]), "%2 x %3");
    assert_eq!(arg("100% of %10 and %1 %L2", &[&"a", &"b", &"c"]), "100% of c and a b");
    assert_eq!(arg("ends in %", &[&1]), "ends in %");
}

#[test]
fn the_language_is_the_setting_or_the_system_locale() {
    for (pref, system, code) in [
        ("pl", "de_DE", "pl"),
        ("zh_CN", "pl_PL", "zh_CN"),
        ("system", "pl_PL", "pl"),
        ("system", "zh_CN", "zh_CN"),
        ("system", "zh_SG", "zh_CN"),
        ("system", "zh", "zh_CN"),
        ("system", "zh_TW", "en"),
        ("system", "zh_HK", "en"),
        ("system", "zh_MO", "en"),
        ("system", "de_AT", "de"),
        ("system", "ru", "ru"),
        ("system", "pt_BR", "en"),
        ("system", "C", "en"),
        ("system", "", "en"),
        // A stored value that is no language is "system".
        ("xx", "fr_CA", "fr"),
        ("", "es_MX", "es"),
    ] {
        assert_eq!(resolve(pref, system), code, "{pref} {system}");
    }
}

#[test]
fn every_language_translates_quit() {
    assert_eq!(
        language_check(),
        "PASS (Quit → pl: 'Zakończ', es: 'Salir', it: 'Esci', fr: 'Quitter', ru: 'Выход', de: 'Beenden', zh_CN: '退出')"
    );
}

// The only test of this crate that sets the language: the others name theirs.
#[test]
fn a_change_of_language_acts_on_the_next_lookup() {
    assert_eq!((language(), tr("Quit"), trn("%n shape(s)", 1)), ("", "Quit", "1 shape(s)".to_owned()));
    set_language("pl");
    assert_eq!((language(), tr("Quit"), trc("CapturePage", "Off"), tr("A text of the port")), ("pl", "Zakończ", "Brak", "A text of the port"));
    assert_eq!(trn("%n shape(s)", 5), "5 kształtów");
    set_language("es");
    assert_eq!(trd("HeaderSearch", "Settings category", "Capture"), "Captura");
    set_language("ru");
    assert_eq!(tr("Quit"), "Выход");
    set_language("en");
    assert_eq!((language(), tr("Quit")), ("en", "Quit"));
    set_language("tlh");
    assert_eq!((language(), tr("Quit")), ("", "Quit"));
}
