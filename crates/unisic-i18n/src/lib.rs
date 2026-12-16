// The interface's language: the original's catalogues (i18n/unisic_<code>.ts), read as
// Qt reads a .qm, with the English source text as the key.
//
//   set_language(resolve(&settings.ui_language(), &system_locale))    at start and on a change
//   tr("Quit")                               a source every context translates alike
//   trc("SettingsPage", "Off")               one whose translation depends on the context
//   arg(tr("Upload failed: %1"), &[&error])  QString::arg
//   trn("%n file(s)", 3)                     a plural
//
// A text with no entry, and every text before `set_language`, is the source itself. The
// catalogues sit in the binary's read-only data and are read in place: no heap, and only
// the pages of the language in use are ever touched. A lookup hashes the source and
// searches a sorted table of 2188 hashes.

mod key;

use std::{
    fmt::Display,
    sync::atomic::{AtomicUsize, Ordering},
};

/// The interface languages, in the order of resolveUiLanguage's list (AppContext.cpp:1027).
pub const LANGUAGES: [&str; 8] = ["en", "pl", "es", "it", "fr", "ru", "de", "zh_CN"];

static KEYS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/keys.bin"));
static CATALOGUES: [&[u8]; 8] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/en.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/pl.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/es.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/it.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/fr.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/ru.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/de.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/zh_CN.bin")),
];

const NONE: usize = usize::MAX;
static LANGUAGE: AtomicUsize = AtomicUsize::new(NONE);

/// Makes `code` the language of every later `tr`. A code with no catalogue leaves the
/// source texts, as a .qm that does not load does.
pub fn set_language(code: &str) {
    LANGUAGE.store(LANGUAGES.iter().position(|l| *l == code).unwrap_or(NONE), Ordering::Relaxed);
}

/// The language in use, "" before `set_language`.
pub fn language() -> &'static str {
    LANGUAGES.get(LANGUAGE.load(Ordering::Relaxed)).copied().unwrap_or_default()
}

/// resolveUiLanguage (AppContext.cpp:1023): the setting `uiLanguage` when it names a
/// language, else the system locale's (QLocale::system().name(), "pl_PL"), else English.
/// A Traditional Chinese desktop gets English, not Simplified.
pub fn resolve(pref: &str, system: &str) -> &'static str {
    let supported = |code: &str| LANGUAGES.iter().find(|l| **l == code).copied();
    if let Some(code) = supported(pref).or_else(|| supported(system)) {
        return code;
    }
    if system.starts_with("zh") {
        let traditional = ["zh_TW", "zh_HK", "zh_MO"].iter().any(|t| system.starts_with(t));
        return if traditional { "en" } else { "zh_CN" };
    }
    system.char_indices().nth(2).map_or(Some(system), |(i, _)| system.get(..i)).and_then(supported).unwrap_or("en")
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    bytes.get(at..at + 4).and_then(|b| b.try_into().ok()).map_or(0, |b| u32::from_le_bytes(b) as usize)
}

fn index(hash: u64) -> Option<usize> {
    let at = |i: usize| KEYS.get(8 * i..8 * i + 8).and_then(|b| b.try_into().ok()).map_or(0, u64::from_le_bytes);
    let (mut low, mut high) = (0, KEYS.len() / 8);
    while low < high {
        let mid = (low + high) / 2;
        match at(mid).cmp(&hash) {
            std::cmp::Ordering::Equal => return Some(mid),
            std::cmp::Ordering::Less => low = mid + 1,
            std::cmp::Ordering::Greater => high = mid,
        }
    }
    None
}

/// The entry of `source`: its own when every context translates it alike, else that of
/// the context and comment, else, as QTranslator does, that of the context with no comment.
fn entry(context: &str, comment: &str, source: &str) -> Option<usize> {
    let within = |comment| index(key::hash(key::in_context(context, comment, source)));
    index(key::hash(source.bytes()))
        .or_else(|| (!context.is_empty()).then(|| within(comment)).flatten())
        .or_else(|| (!context.is_empty() && !comment.is_empty()).then(|| within("")).flatten())
}

fn text(language: usize, entry: usize) -> Option<&'static str> {
    let blob = CATALOGUES.get(language)?;
    let data = 4 * (KEYS.len() / 8 + 1);
    let (from, to) = (data + u32_at(blob, 4 * entry), data + u32_at(blob, 4 * entry + 4));
    blob.get(from..to).and_then(|b| std::str::from_utf8(b).ok()).filter(|t| !t.is_empty())
}

fn language_index(code: &str) -> usize {
    LANGUAGES.iter().position(|l| *l == code).unwrap_or(NONE)
}

/// Whether the catalogues hold `source`, in `context` when it is one of the few whose
/// translation depends on it. The same answer for every language: they share their keys.
pub fn known(context: &str, comment: &str, source: &str) -> bool {
    entry(context, comment, source).is_some()
}

/// Whether `source` needs `trc`: its translation differs between contexts.
pub fn needs_context(source: &str) -> bool {
    index(key::hash(source.bytes())).is_none()
}

/// The translation of `source` in the language `code`, None where the source stands.
/// The plural forms of a `%n` source come joined by NUL.
pub fn translation_in(code: &str, context: &str, comment: &str, source: &str) -> Option<&'static str> {
    text(language_index(code), entry(context, comment, source)?)
}

/// `translation_in` for the language in use.
pub fn translation(context: &str, comment: &str, source: &str) -> Option<&'static str> {
    let language = LANGUAGE.load(Ordering::Relaxed);
    if language == NONE {
        return None;
    }
    text(language, entry(context, comment, source)?)
}

/// qsTr(source) for a source every context translates alike.
pub fn tr(source: &'static str) -> &'static str {
    translation("", "", source).unwrap_or(source)
}

/// qsTr(source) inside `context`: the original's QML file or class name.
pub fn trc(context: &str, source: &'static str) -> &'static str {
    translation(context, "", source).unwrap_or(source)
}

/// qsTr(source, comment) inside `context`.
pub fn trd(context: &str, comment: &str, source: &'static str) -> &'static str {
    translation(context, comment, source).unwrap_or(source)
}

/// The plural form Qt picks for `n` (its numerus rules of each language).
fn plural_form(language: usize, n: u64) -> usize {
    let (ones, tens) = (n % 10, n % 100);
    let few = (2..=4).contains(&ones) && !(12..=14).contains(&tens);
    match LANGUAGES.get(language).copied().unwrap_or_default() {
        "zh_CN" => 0,
        "fr" => usize::from(n > 1),
        "pl" if n == 1 => 0,
        "ru" if ones == 1 && tens != 11 => 0,
        "pl" | "ru" => 2 - usize::from(few),
        _ => usize::from(n != 1),
    }
}

fn plural_in(language: usize, source: &str, n: i64) -> String {
    let forms = entry("", "", source).and_then(|e| text(language, e));
    let form = forms.and_then(|f| {
        let mut forms = f.split('\0');
        let wanted = forms.clone().nth(plural_form(language, n.unsigned_abs()));
        // A catalogue with fewer forms than its language's rule: the first, as Qt.
        wanted.or_else(|| forms.next())
    });
    let number = n.to_string();
    form.unwrap_or(source).replace("%Ln", &number).replace("%n", &number)
}

/// qsTr(source, "", n): the plural form of the language for `n`, with `%n` filled in.
pub fn trn(source: &str, n: i64) -> String {
    plural_in(LANGUAGE.load(Ordering::Relaxed), source, n)
}

/// `trn` in the language `code`.
pub fn trn_in(code: &str, source: &str, n: i64) -> String {
    plural_in(language_index(code), source, n)
}

/// QString::arg, once per argument: the lowest `%1`..`%99` in `text` takes the first
/// argument, the next lowest the second. Unlike a chain of arg() calls, a `%2` inside
/// an argument's own text is left alone.
pub fn arg(text: &str, args: &[&dyn Display]) -> String {
    // (start, end, number) of every placeholder; `%L1` is `%1`, the port prints no
    // localized digits.
    let bytes = text.as_bytes();
    let mut places: Vec<(usize, usize, u8)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let digits_at = i + 1 + usize::from(bytes.get(i + 1) == Some(&b'L'));
            let digits = bytes[digits_at.min(bytes.len())..].iter().take(2).take_while(|b| b.is_ascii_digit()).count();
            if let Some(number) = text.get(digits_at..digits_at + digits).and_then(|d| d.parse().ok()).filter(|n| *n > 0) {
                places.push((i, digits_at + digits, number));
                i = digits_at + digits;
                continue;
            }
        }
        i += 1;
    }
    let mut numbers: Vec<u8> = places.iter().map(|p| p.2).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let (mut out, mut done) = (String::with_capacity(text.len() + 16 * args.len()), 0);
    for (start, end, number) in places {
        let Some(value) = numbers.iter().position(|n| *n == number).and_then(|rank| args.get(rank)) else { continue };
        out.push_str(&text[done..start]);
        out.push_str(&value.to_string());
        done = end;
    }
    out.push_str(&text[done..]);
    out
}

/// The smoke check "language" (SmokeTests.cpp:2875): every language but English
/// translates AppContext's "Quit".
pub fn language_check() -> String {
    let mut parts = Vec::new();
    for code in &LANGUAGES[1..] {
        match translation_in(code, "AppContext", "", "Quit") {
            Some(quit) if quit != "Quit" => parts.push(format!("{code}: '{quit}'")),
            _ => return format!("FAIL ('Quit' not translated in {code})"),
        }
    }
    format!("PASS (Quit → {})", parts.join(", "))
}

/// What the build script counted and found in the catalogues, a line each.
pub const REPORT: &str = include_str!(concat!(env!("OUT_DIR"), "/report.txt"));

#[cfg(test)]
mod tests;
