//! Every text the converted crates hand to `tr`, `trc`, `trd` or `trn` is in the
//! catalogues, or in i18n/port-only.txt: the texts the original does not have.

use std::{collections::BTreeSet, fs, path::Path};

// The sources translated so far, from the workspace root.
const CONVERTED: &[&str] = &["crates/unisic-kit/src", "crates/page-settings/src", "crates/page-history/src", "crates/page-clips/src", "crates/page-servers/src", "crates/unisic-history/src", "crates/unisic-upload/src", "crates/unisic-shell/src", "crates/unisic-settings/src", "crates/page-record/src", "crates/unisic-record/src", "crates/unisic-ocr/src", "crates/unisic-update/src", "crates/page-capture/src", "crates/page-edit/src", "crates/unisic-tools/src", "crates/unisic-annotate/src", "crates/unisic-after/src", "src"];
// Not converted yet, though inside a converted crate.
const LEFT: &[&str] = &["smoke.rs"];

fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") && !LEFT.iter().any(|l| path.ends_with(l)) {
            out.push(path);
        }
    }
}

// The string literal `text` starts with, unescaped, and what follows it.
fn literal(text: &str) -> Option<(String, &str)> {
    let mut chars = text.strip_prefix('"')?.char_indices();
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &text[i + 2..])),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().map(|(_, c)| c).skip(1).take_while(|c| *c != '}').collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                // A line continuation: the break and the indent after it are not text.
                '\n' => {
                    while chars.clone().next().is_some_and(|(_, c)| c.is_whitespace()) {
                        chars.next();
                    }
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

// The calls in `code`: the context ("" for `tr` and `trn`), the comment and the source.
fn calls(code: &str) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for (name, args) in [("tr(", 1), ("trn(", 1), ("trc(", 2), ("trd(", 3)] {
        for (at, _) in code.match_indices(name) {
            if code[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let mut rest = &code[at + name.len()..];
            let mut parts = Vec::new();
            while parts.len() < args {
                let Some((part, after)) = literal(rest.trim_start()) else { break };
                parts.push(part);
                rest = after.trim_start().strip_prefix(',').unwrap_or(after);
            }
            if parts.len() == args {
                let source = parts.pop().unwrap();
                let comment = if args == 3 { parts.pop().unwrap() } else { String::new() };
                found.push((parts.pop().unwrap_or_default(), comment, source));
            }
        }
    }
    found
}

#[test]
fn the_scanner_reads_the_calls() {
    let code = r#"x(tr("A \"b\"\n"), str("no"), trc("Ctx", "C…"), trd("Ctx", "why", "D"), unisic_i18n::trn("%n file(s)", n), tr(name), tr("E \
        f"))"#;
    let s = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
    assert_eq!(calls(code), [s("", "", "A \"b\"\n"), s("", "", "E f"), s("", "", "%n file(s)"), s("Ctx", "", "C…"), s("Ctx", "why", "D")]);
}

#[test]
fn every_translated_text_is_in_the_catalogues_or_listed_as_the_port_s_own() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let listed = fs::read_to_string(root.join("i18n/port-only.txt")).unwrap();
    let listed: BTreeSet<String> = listed.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| l.replace("\\n", "\n")).collect();
    let (mut missing, mut loose, mut used) = (BTreeSet::new(), BTreeSet::new(), 0);
    for dir in CONVERTED {
        let mut all = Vec::new();
        files(&root.join(dir), &mut all);
        for file in all {
            for (context, comment, source) in calls(&fs::read_to_string(&file).unwrap()) {
                if unisic_i18n::known(&context, &comment, &source) {
                    // `tr` on a text two contexts translate apart would pick neither.
                    if context.is_empty() && unisic_i18n::needs_context(&source) {
                        loose.insert(format!("{}: {source:?}", file.display()));
                    }
                } else if listed.contains(&source) {
                    used += 1;
                } else {
                    missing.insert(format!("{}: {source:?}", file.display()));
                }
            }
        }
    }
    assert!(used + missing.len() < 400 && !CONVERTED.is_empty());
    assert!(missing.is_empty(), "neither in the catalogues nor in i18n/port-only.txt:\n{}", missing.into_iter().collect::<Vec<_>>().join("\n"));
    assert!(loose.is_empty(), "needs trc, the contexts translate it apart:\n{}", loose.into_iter().collect::<Vec<_>>().join("\n"));
    let stale: Vec<_> = listed.iter().filter(|l| unisic_i18n::known("", "", l)).collect();
    assert!(stale.is_empty(), "listed in i18n/port-only.txt, yet the catalogues have it: {stale:?}");
}
