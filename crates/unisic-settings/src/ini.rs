//! QSettings' INI format (QSettings::IniFormat), that of the original's unisic.conf: read
//! whole into "group/key" values, written a key at a time over the file's own lines, so
//! the keys this app does not know (the original's own, its @ByteArray and @Variant
//! values) stay byte for byte.

use serde_json::{Map, Value};
use std::fmt::Write;

/// "group/key" to a string, or to a list for a comma list. [General] keys come as
/// "General/key". Values QSettings stores as @Variant or @ByteArray are left out: no
/// setting uses one.
pub fn read(text: &str) -> Map<String, Value> {
    let mut out = Map::new();
    let mut group = String::from("General");
    for line in text.lines().map(str::trim) {
        if let Some(name) = header(line) {
            group = name;
        } else if let Some((key, value)) = entry(line)
            && let Some(value) = variant(value)
        {
            out.insert(format!("{group}/{key}"), value);
        }
    }
    out
}

/// `text` with `key` ("group/key", or a bare key for [General]) set to `value`, a line
/// already written by [`value`]: in place when the key is there, else at the end of its
/// group, else in a new group at the end.
pub fn set(text: &str, key: &str, value: &str) -> String {
    let (group, name) = key.split_once('/').unwrap_or(("General", key));
    let line = format!("{}={value}", name.replace('/', "\\"));
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let (mut inside, mut end, mut at) = (group == "General", None, None);
    for (i, l) in lines.iter().map(|l| l.trim()).enumerate() {
        if let Some(name) = header(l) {
            inside = name == group;
        } else if inside && entry(l).is_some_and(|(k, _)| k == name) {
            at = Some(i);
            break;
        }
        if inside && !l.is_empty() {
            end = Some(i + 1);
        }
    }
    match (at, end) {
        (Some(i), _) => lines[i] = line,
        (None, Some(i)) => lines.insert(i, line),
        (None, None) => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{group}]"));
            lines.push(line);
        }
    }
    lines.join(eol) + eol
}

/// `v` as QSettings writes it: a list joined with ", ", an empty one as @Invalid().
pub fn value(v: &Value) -> String {
    match v {
        Value::String(s) if s.starts_with('@') => escaped(&format!("@{s}")),
        Value::String(s) => escaped(s),
        Value::Array(list) if list.is_empty() => "@Invalid()".into(),
        Value::Array(list) => list.iter().map(|s| escaped(s.as_str().unwrap_or_default())).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

// QSettingsPrivate::iniEscapedString: C escapes, \x for other control characters (and
// for a hex digit right after one), quotes around a value with , ; = or an edge space.
fn escaped(s: &str) -> String {
    let (mut out, mut quote, mut hex_next) = (String::new(), false, false);
    for c in s.chars() {
        quote |= matches!(c, ';' | ',' | '=');
        if hex_next && c.is_ascii_hexdigit() {
            let _ = write!(out, "\\x{:x}", c as u32);
            continue;
        }
        hex_next = false;
        match c {
            '\0' => {
                out.push_str("\\0");
                hex_next = true;
            }
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\x{:x}", c as u32);
                hex_next = true;
            }
            c => out.push(c),
        }
    }
    if quote || out.starts_with(' ') || out.ends_with(' ') { format!("\"{out}\"") } else { out }
}

// "[name]" as its group; [General] and an empty name are the top level.
fn header(line: &str) -> Option<String> {
    line.strip_prefix('[').and_then(|l| l.strip_suffix(']')).map(|name| unpercent(name).replace('\\', "/"))
}

// "key=value", the key unescaped; '\' in a key is the '/' of a subgroup.
fn entry(line: &str) -> Option<(String, &str)> {
    let (key, value) = line.split_once('=').filter(|_| !line.starts_with(';') && !line.starts_with('#'))?;
    Some((unpercent(key.trim()).replace('\\', "/"), value.trim()))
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
    // Each item, and the unquoted spaces seen last in it: kept only when more follows.
    let mut items = vec![(String::new(), String::new())];
    let (mut quoted, mut chars) = (false, value.chars().peekable());
    while let Some(c) = chars.next() {
        let (item, spaces) = items.last_mut().expect("never empty");
        let c = match c {
            '"' => {
                quoted = !quoted;
                continue;
            }
            ',' if !quoted => {
                items.push(Default::default());
                continue;
            }
            c if c.is_whitespace() && !quoted => {
                spaces.push(c);
                continue;
            }
            '\\' => match chars.next() {
                Some('a') => '\x07',
                Some('b') => '\x08',
                Some('f') => '\x0c',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('v') => '\x0b',
                Some('x') => {
                    let mut code = 0u32;
                    while let Some(d) = chars.peek().and_then(|c| c.to_digit(16)) {
                        // Saturated, a damaged run of digits is no char and is dropped.
                        code = code.saturating_mul(16).saturating_add(d);
                        chars.next();
                    }
                    let Some(c) = char::from_u32(code) else { continue };
                    c
                }
                Some(d @ '0'..='7') => {
                    let mut code = d.to_digit(8).unwrap_or(0);
                    while let Some(d) = chars.peek().and_then(|c| c.to_digit(8)) {
                        code = code.saturating_mul(8).saturating_add(d);
                        chars.next();
                    }
                    let Some(c) = char::from_u32(code) else { continue };
                    c
                }
                Some(other) => other,
                None => continue,
            },
            c => c,
        };
        if !item.is_empty() {
            item.push_str(spaces);
        }
        spaces.clear();
        item.push(c);
    }
    let mut items: Vec<String> = items.into_iter().map(|(item, _)| item).collect();
    Some(if items.len() == 1 { items.remove(0).into() } else { items.into_iter().map(Value::from).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_what_qsettings_writes() {
        let v = read(concat!(
            "[General]\nautoSave=true\nsoundVolume=50\n",
            "[capture]\nlastRegion=\"HDMI-A-1|1022,721,398,82\"\n",
            "[audio]\nrecordAppAudioApps=@Invalid()\n",
            "[clips]\nrecentGames=1797\\tMarvel\\x2019s, 22\\tOther\n",
            "[editor]\nfontFamily=Noto Sans Mono\nhiddenTools=\n",
            "[record]\nportalRestoreTokenMonitor%40HDMI-A-1=x\nraw=@ByteArray(abc)\nat=@@home\nsub\\key=1\n",
        ));
        assert_eq!(v["General/autoSave"], "true");
        assert_eq!(v["General/soundVolume"], "50");
        assert_eq!(v["capture/lastRegion"], "HDMI-A-1|1022,721,398,82");
        assert_eq!(v["audio/recordAppAudioApps"], json!([]));
        assert_eq!(v["clips/recentGames"], json!(["1797\tMarvel\u{2019}s", "22\tOther"]));
        assert_eq!(v["editor/fontFamily"], "Noto Sans Mono");
        assert_eq!(v["editor/hiddenTools"], "");
        assert!(v.contains_key("record/portalRestoreTokenMonitor@HDMI-A-1"));
        assert!(!v.contains_key("record/raw"));
        assert_eq!(v["record/at"], "@home");
        assert_eq!(v["record/sub/key"], "1");
    }

    #[test]
    fn an_escape_too_long_for_a_char_is_dropped() {
        let v = read("a=x\\x1234567890y\nb=x\\7777777777777y\nc=\\x0000000041\n");
        assert_eq!((&v["General/a"], &v["General/b"], &v["General/c"]), (&json!("xy"), &json!("xy"), &json!("A")));
    }

    #[test]
    fn values_read_back_as_written() {
        for v in [json!("a, b"), json!(" edge "), json!("q\"\\\n\t\u{1}5;="), json!("@x"), json!("zażółć ’"), json!([]), json!(["one", "two, three"]), json!(true), json!(42)] {
            let text = set("", "g/k", &value(&v));
            let back = &read(&text)["g/k"];
            let want = match &v {
                Value::Bool(_) | Value::Number(_) => v.to_string().into(),
                _ => v.clone(),
            };
            assert_eq!(back, &want, "{text}");
        }
    }

    #[test]
    fn a_set_touches_only_its_line() {
        let text = "[General]\r\nautoSave=true\r\nx=@ByteArray(\\0\\x1)\r\n\r\n[record]\r\nportalRestoreTokenMonitor%40HDMI-A-1=tok\r\n";
        let text = set(text, "autoSave", "false");
        let text = set(&text, "record/fps", "60");
        let text = set(&text, "editor/font", "Mono");
        let text = set(&text, "newTop", "1");
        assert_eq!(
            text,
            "[General]\r\nautoSave=false\r\nx=@ByteArray(\\0\\x1)\r\nnewTop=1\r\n\r\n[record]\r\nportalRestoreTokenMonitor%40HDMI-A-1=tok\r\nfps=60\r\n\r\n[editor]\r\nfont=Mono\r\n"
        );
        // A file with no [General] gets one.
        assert_eq!(set("[a]\nk=1\n", "top", "2"), "[a]\nk=1\n\n[General]\ntop=2\n");
    }
}
