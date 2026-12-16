// File names for saved captures, after unisic/src/FilenameTemplate.h.

use jiff::Zoned;
use std::hash::{BuildHasher, Hasher, RandomState};

pub const DEFAULT: &str = "Unisic_%date%_%time%";

/// The tokens `expand` replaces, with the label and description the settings field shows.
pub const TOKENS: [(&str, &str, &str); 6] = [
    ("%date%", "Date", "The day of the capture, as 2026-08-03."),
    ("%time%", "Time", "The time of the capture, as 18-53-37."),
    ("%datetime%", "Date and time", "Both at once, as 2026-08-03_18-53-37."),
    ("%unix%", "Unix time", "Seconds since 1970, as one number."),
    ("%rand%", "Random", "Eight random characters, new every capture."),
    ("%i%", "Counter", "A number that goes up by one with each saved capture."),
];

/// The length of the token `text` starts with, if it starts with one.
pub fn token_at(text: &str) -> Option<usize> {
    TOKENS.iter().map(|t| t.0).find(|t| text.starts_with(t)).map(str::len)
}

/// The file name without its extension. `counter` is only read: the caller raises it
/// once per saved capture, so a preview and the save agree on the number.
pub fn expand(template: &str, counter: i32, now: &Zoned) -> String {
    let t = template.trim();
    let t = if t.is_empty() { DEFAULT } else { t };
    let t = t
        .replace("%date%", &now.strftime("%Y-%m-%d").to_string())
        .replace("%time%", &now.strftime("%H-%M-%S").to_string())
        .replace("%datetime%", &now.strftime("%Y-%m-%d_%H-%M-%S").to_string())
        .replace("%unix%", &now.timestamp().as_second().to_string());
    let t = if t.contains("%rand%") { t.replace("%rand%", &random8()) } else { t };
    let t = t.replace("%i%", &counter.to_string()).replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    // A leading dot hides the file; trailing dots and spaces break FAT and Samba shares.
    let t = t.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']);
    if t.is_empty() {
        return "Unisic".into();
    }
    // "nul.png" is the null device on Windows, whatever the extension.
    if reserved(t) { format!("_{t}") } else { t.into() }
}

// std seeds every RandomState from the OS, which is all a file name needs.
fn random8() -> String {
    format!("{:08x}", RandomState::new().build_hasher().finish() as u32)
}

fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_uppercase();
    let numbered = |prefix: &str| {
        let mut rest = stem.strip_prefix(prefix).unwrap_or("").chars();
        matches!((rest.next(), rest.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
}

/// The instant replay watermark: %game% and %date%. With no game the one separator
/// beside it goes too, so the mark never shows dangling punctuation.
pub fn expand_stamp(template: &str, game: &str, date: jiff::civil::Date) -> String {
    let mut t = template.to_string();
    if game.is_empty() {
        let separator = |c: char| "-|·•,".contains(c);
        let found = t.find("%game%").map(|at| (at, at + "%game%".len()));
        if let Some((start, end)) = found {
            let after = t[end..].trim_start();
            let mut chars = after.chars();
            let takes_after = chars.next().is_some_and(separator) && chars.next().is_none_or(char::is_whitespace);
            let before = t[..start].trim_end();
            let head = before.trim_end_matches(separator);
            let takes_before = before.len() - head.len() == before.chars().next_back().map_or(0, char::len_utf8)
                && before.len() != head.len()
                && (head.is_empty() || head.ends_with(char::is_whitespace));
            if takes_after {
                let rest = after[after.chars().next().map_or(0, char::len_utf8)..].trim_start();
                t = format!("{}{rest}", &t[..start]);
            } else if takes_before {
                t = format!("{}{}", head.trim_end(), &t[end..]);
            }
        }
    }
    let t = t.replace("%game%", game).replace("%date%", &date.strftime("%Y-%m-%d").to_string());
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The image format setting as a file extension; what the encoder cannot write is png.
pub fn extension_for(format: &str) -> &'static str {
    match format.to_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        "gif" => "gif",
        _ => "png",
    }
}

/// AppContext::uploadImageFormat: the upload format setting as an extension; None for
/// "" and "same", which send the save format.
pub fn upload_format(setting: &str) -> Option<&'static str> {
    let format = setting.trim().to_lowercase();
    (!format.is_empty() && format != "same").then(|| extension_for(&format))
}

/// A file name (never a path) pointed at another extension, added when it has none.
pub fn with_extension(name: &str, ext: &str) -> String {
    let base = match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    };
    format!("{base}.{ext}")
}

/// Whether a file with the suffix `have` is already in the format `want`. `have` is
/// taken as it stands: through `extension_for` a .bmp would count as PNG.
pub fn same_format(have: &str, want: &str) -> bool {
    let (have, want) = (have.to_lowercase(), extension_for(want));
    have == want || (want == "jpg" && have == "jpeg")
}

/// The mime type of an extension `extension_for` gives.
pub fn mime_for(ext: &str) -> &'static str {
    match ext {
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "image/png",
    }
}

/// The extension the bytes earned, from the mime type the encoder reported.
pub fn extension_for_mime(mime: &str) -> &'static str {
    extension_for(mime.rsplit('/').next().unwrap_or(mime))
}

#[cfg(test)]
mod tests {
    // unisic/tests/FilenameTemplateTest.cpp.
    use super::*;

    fn now() -> Zoned {
        jiff::civil::date(2026, 7, 18).at(9, 5, 3, 0).to_zoned(jiff::tz::TimeZone::UTC).unwrap()
    }

    fn ex(t: &str, counter: i32) -> String {
        expand(t, counter, &now())
    }

    #[test]
    fn empty_falls_back_to_default() {
        assert_eq!(ex("", 1), "Unisic_2026-07-18_09-05-03");
        assert_eq!(ex("   ", 1), "Unisic_2026-07-18_09-05-03");
    }

    #[test]
    fn replay_stamp_expands() {
        let d = jiff::civil::date(2026, 7, 18);
        assert_eq!(expand_stamp("Unisic · %game% · %date%", "Hades II", d), "Unisic · Hades II · 2026-07-18");
        assert_eq!(expand_stamp("%date% - %game%", "", d), "2026-07-18");
        assert_eq!(expand_stamp("Unisic · %game% · %date%", "", d), "Unisic · 2026-07-18");
        assert_eq!(expand_stamp("%game%", "", d), "");
        assert_eq!(expand_stamp("Unisic", "", d), "Unisic");
        assert_eq!(expand_stamp("https://twitch.tv/me - %game%", "", d), "https://twitch.tv/me");
        // Only the separator beside the missing game goes, not the text's own.
        assert_eq!(expand_stamp("--LIVE-- %game% - %date%", "", d), "--LIVE-- 2026-07-18");
    }

    #[test]
    fn tokens_expand() {
        assert_eq!(ex("%date%", 1), "2026-07-18");
        assert_eq!(ex("%time%", 1), "09-05-03");
        assert_eq!(ex("%datetime%", 1), "2026-07-18_09-05-03");
        assert_eq!(ex("%unix%", 1), now().timestamp().as_second().to_string());
        assert_eq!(ex("shot_%i%", 42), "shot_42");
        assert_eq!(ex("x", -7), "x");
    }

    #[test]
    fn rand_token() {
        let a = ex("%rand%", 1);
        assert_eq!(a.len(), 8);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(a, ex("%rand%", 1));
    }

    #[test]
    fn illegal_chars_replaced() {
        assert_eq!(ex("a/b\\c:d*e?f\"g<h>i|j", 1), "a_b_c_d_e_f_g_h_i_j");
    }

    #[test]
    fn hidden_and_trailing_names_rejected() {
        assert_eq!(ex(".shot", 1), "shot");
        assert_eq!(ex("...shot", 1), "shot");
        assert_eq!(ex("shot.", 1), "shot");
        assert_eq!(ex(". %date%", 1), "2026-07-18");
        assert_eq!(ex("v1.2 shot", 1), "v1.2 shot");
        assert_eq!(ex("...", 1), "Unisic");
        assert_eq!(ex("/", 1), "_");
    }

    #[test]
    fn windows_device_names_escaped() {
        assert_eq!(ex("nul", 1), "_nul");
        assert_eq!(ex("COM1.x", 1), "_COM1.x");
        assert_eq!(ex("Lpt¹", 1), "_Lpt¹");
        assert_eq!(ex("console", 1), "console");
        assert_eq!(ex("COM10", 1), "COM10");
        assert_eq!(ex("aux_%i%", 3), "aux_3");
    }

    #[test]
    fn unknown_tokens_pass_through() {
        assert_eq!(ex("%width%_%height%", 1), "%width%_%height%");
    }

    #[test]
    fn the_tokens_are_described_in_every_language() {
        assert!(TOKENS.iter().all(|(_, label, about)| [label, about].iter().all(|text| unisic_i18n::known("", "", text))));
    }

    #[test]
    fn offered_tokens_expand() {
        for (token, label, _) in TOKENS {
            assert!(!label.is_empty(), "{token} has no label");
            assert_eq!(token_at(token), Some(token.len()), "token_at misses {token}");
            assert!(!ex(&format!("shot_{token}"), 7).contains(token), "{token} is offered but not substituted");
        }
    }

    #[test]
    fn non_tokens_rejected() {
        for s in ["%dat", "%width%", "date", "%%"] {
            assert_eq!(token_at(s), None, "{s} matched as a token");
        }
    }

    #[test]
    fn extension_mapping() {
        for (format, ext) in
            [("png", "png"), ("PNG", "png"), ("jpeg", "jpg"), ("JPEG", "jpg"), ("jpg", "jpg"), ("webp", "webp"), ("bmp", "png"), ("", "png")]
        {
            assert_eq!(extension_for(format), ext);
        }
        assert_eq!(with_extension("a.b.jpg", "png"), "a.b.png");
        assert_eq!(with_extension("shot", "png"), "shot.png");
        assert_eq!(with_extension(".shot", "png"), ".shot.png");
        assert!(same_format("JPEG", "jpg") && same_format("png", "PNG") && !same_format("bmp", "png"));
        assert_eq!(extension_for_mime("image/jpeg"), "jpg");
        assert_eq!(extension_for_mime(""), "png");
        assert_eq!([upload_format(""), upload_format(" Same "), upload_format("JPEG"), upload_format("gif")], [None, None, Some("jpg"), Some("gif")]);
    }
}
