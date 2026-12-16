// Turns the original's catalogues, i18n/unisic_<code>.ts, into what lrelease would have
// put in a .qm, in a form the crate reads in place: one sorted table of key hashes shared
// by every language, and per language the offsets and text of each key's translation.
//
// As lrelease does without options: vanished and obsolete entries are dropped, an
// unfinished entry is kept when it has text, an empty translation is dropped.

use std::{collections::BTreeMap, env, fmt::Write as _, fs, path::Path};

#[path = "src/key.rs"]
mod key;

/// The order of resolveUiLanguage's list (AppContext.cpp:1027).
const LANGUAGES: [&str; 8] = ["en", "pl", "es", "it", "fr", "ru", "de", "zh_CN"];

type Place = (String, String);

fn placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let bytes = text.as_bytes();
    for (i, _) in text.match_indices('%') {
        let rest = &bytes[i + 1..];
        let digits = rest.iter().take(2).take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 {
            found.push(text[i..i + 1 + digits].to_owned());
        } else if rest.first() == Some(&b'n') {
            found.push("%n".to_owned());
        }
    }
    found.sort();
    found.dedup();
    found
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn text_of(n: Option<roxmltree::Node>) -> String {
    n.and_then(|n| n.text()).unwrap_or_default().to_owned()
}

fn main() {
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("cargo sets it")).join("../../i18n");
    let out = env::var("OUT_DIR").expect("cargo sets it");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rerun-if-changed=src/key.rs");

    // source -> (context, comment) -> one translation per language; "" is none.
    let mut all: BTreeMap<String, BTreeMap<Place, [String; 8]>> = BTreeMap::new();
    let mut report = String::new();
    for (l, code) in LANGUAGES.iter().enumerate() {
        let path = dir.join(format!("unisic_{code}.ts"));
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let doc = roxmltree::Document::parse_with_options(&text, options).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let (mut finished, mut unfinished, mut dropped, mut plural, mut forms) = (0, 0, 0, 0, 0);
        for context in doc.root_element().children().filter(|n| n.has_tag_name("context")) {
            let name = text_of(child(context, "name"));
            for message in context.children().filter(|n| n.has_tag_name("message")) {
                let Some(translation) = child(message, "translation") else { continue };
                let kind = translation.attribute("type").unwrap_or_default();
                if kind == "vanished" || kind == "obsolete" {
                    dropped += 1;
                    continue;
                }
                let source = text_of(child(message, "source"));
                let value = if message.attribute("numerus") == Some("yes") {
                    let texts: Vec<String> = translation.children().filter(|n| n.has_tag_name("numerusform")).map(|n| text_of(Some(n))).collect();
                    plural += 1;
                    forms = forms.max(texts.len());
                    texts.join("\0")
                } else {
                    text_of(Some(translation))
                };
                if value.is_empty() {
                    dropped += 1;
                    continue;
                }
                if kind == "unfinished" {
                    unfinished += 1;
                } else {
                    finished += 1;
                }
                for form in value.split('\0') {
                    if placeholders(form) != placeholders(&source) {
                        writeln!(report, "placeholders {code} {name}: {source:?} -> {form:?}").expect("a String takes it");
                    }
                }
                let place = (name.clone(), text_of(child(message, "comment")));
                all.entry(source).or_default().entry(place).or_default()[l] = value;
            }
        }
        writeln!(report, "catalogue {code} finished={finished} unfinished={unfinished} dropped={dropped} plural={plural} forms={forms}").expect("a String takes it");
    }

    // A source every context translates alike is one key, the source; the others get a
    // key per context and comment.
    let mut keys: BTreeMap<u64, (String, [String; 8])> = BTreeMap::new();
    let mut put = |hash: u64, source: &String, texts: &[String; 8]| {
        if let Some((other, _)) = keys.insert(hash, (source.clone(), texts.clone())) {
            panic!("two keys share a hash: {other:?} and {source:?}");
        }
    };
    let mut ambiguous = 0;
    for (source, places) in &all {
        let mut texts = places.values();
        let first = texts.next().expect("a source has a place");
        if texts.all(|t| t == first) {
            put(key::hash(source.bytes()), source, first);
        } else {
            ambiguous += 1;
            writeln!(report, "ambiguous {source:?}").expect("a String takes it");
            for ((context, comment), texts) in places {
                put(key::hash(key::in_context(context, comment, source)), source, texts);
            }
        }
    }
    writeln!(report, "keys {} ambiguous {ambiguous}", keys.len()).expect("a String takes it");

    let table: Vec<u8> = keys.keys().flat_map(|h| h.to_le_bytes()).collect();
    fs::write(format!("{out}/keys.bin"), table).expect("OUT_DIR takes a file");
    for (l, code) in LANGUAGES.iter().enumerate() {
        let (mut offsets, mut data) = (Vec::with_capacity(4 * keys.len() + 4), Vec::<u8>::new());
        for (source, texts) in keys.values() {
            offsets.extend((data.len() as u32).to_le_bytes());
            // The text a miss gives anyway is not stored: nearly all of English.
            if &texts[l] != source {
                data.extend(texts[l].as_bytes());
            }
        }
        offsets.extend((data.len() as u32).to_le_bytes());
        offsets.extend(data);
        fs::write(format!("{out}/{code}.bin"), offsets).expect("OUT_DIR takes a file");
    }
    fs::write(format!("{out}/report.txt"), report).expect("OUT_DIR takes a file");
}
