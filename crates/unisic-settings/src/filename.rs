//! The file name of a capture, from the template the user wrote (FilenameTemplate.h).

use crate::Settings;
use std::hash::{BuildHasher, Hasher};

/// `template` with its tokens filled in and made safe as a file name on every
/// platform: %date%, %time%, %datetime%, %unix%, %rand% and %i% (`counter`).
/// FilenameTemplate::help: each variable's token and its name on the chip.
pub const VARS: [(&str, &str); 6] = [
    ("%date%", "Date"),
    ("%time%", "Time"),
    ("%datetime%", "Date and time"),
    ("%unix%", "Unix time"),
    ("%rand%", "Random"),
    ("%i%", "Counter"),
];

/// The template cut into runs, true for a variable: what a field draws as a token.
pub fn pills(text: &str) -> Vec<(&str, bool)> {
    let mut out = vec![];
    let mut rest = text;
    while let Some((at, token)) = rest.match_indices('%').find_map(|(at, _)| VARS.iter().find(|v| rest[at..].starts_with(v.0)).map(|v| (at, v.0))) {
        if at > 0 {
            out.push((&rest[..at], false));
        }
        out.push((&rest[at..at + token.len()], true));
        rest = &rest[at + token.len()..];
    }
    if !rest.is_empty() {
        out.push((rest, false));
    }
    out
}

pub fn expand(template: &str, counter: i32, now: &jiff::Zoned) -> String {
    let t = match template.trim() {
        "" => "Unisic_%date%_%time%",
        t => t,
    };
    // Eight hex digits, new every call, as the start of a UUID is in the original.
    let rand = std::collections::hash_map::RandomState::new().build_hasher().finish() as u32;
    let t = t
        .replace("%date%", &now.strftime("%Y-%m-%d").to_string())
        .replace("%time%", &now.strftime("%H-%M-%S").to_string())
        .replace("%datetime%", &now.strftime("%Y-%m-%d_%H-%M-%S").to_string())
        .replace("%unix%", &now.timestamp().as_second().to_string())
        .replace("%rand%", &format!("{rand:08x}"))
        .replace("%i%", &counter.to_string())
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    let t = t.trim_matches(['.', ' ']);
    if t.is_empty() {
        return "Unisic".into();
    }
    // Windows keeps these names for devices, with any extension.
    let stem = t.split('.').next().unwrap_or("").to_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|d| matches!(d, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT") {
        return format!("_{t}");
    }
    t.to_owned()
}

/// The recording watermark's text (FilenameTemplate.h expandStamp): %game% and %date%
/// ("2026-05-14") filled in. With no game the separator next to %game% goes too, so
/// "%game% | clips" is "clips" and not "| clips".
pub fn expand_stamp(template: &str, game: &str, date: &str) -> String {
    const SEPARATORS: [char; 5] = ['-', '|', '·', '•', ','];
    const TOKEN: &str = "%game%";
    let mut t = template.to_owned();
    if game.is_empty() {
        // "%game% -" with a space or the end after it, and the spaces that follow.
        let after = |t: &str, from: usize| -> Option<(usize, usize)> {
            let at = from + t[from..].find(TOKEN)?;
            let rest = &t[at + TOKEN.len()..];
            let sep = rest.trim_start();
            let tail = sep.strip_prefix(SEPARATORS)?;
            (tail.is_empty() || tail.starts_with(char::is_whitespace)).then(|| (at, t.len() - tail.trim_start().len()))
        };
        // "- %game%" at the start or after spaces, which go as well.
        let before = |t: &str, from: usize| -> Option<(usize, usize)> {
            let at = from + t[from..].find(TOKEN)?;
            let head = t[..at].trim_end().strip_suffix(SEPARATORS)?;
            let start = head.trim_end().len();
            (head.is_empty() || start < head.len()).then_some((start, at + TOKEN.len()))
        };
        let all = |t: &str, find: &dyn Fn(&str, usize) -> Option<(usize, usize)>| {
            let (mut out, mut from, mut any) = (t.to_owned(), 0, false);
            while from < out.len() {
                match find(&out, from) {
                    Some((a, b)) => {
                        out.replace_range(a..b, "");
                        any = true;
                        from = a;
                    }
                    None => match out[from..].find(TOKEN) {
                        Some(i) => from += i + TOKEN.len(),
                        None => break,
                    },
                }
            }
            any.then_some(out)
        };
        if let Some(cut) = all(&t, &after).or_else(|| all(&t, &before)) {
            t = cut;
        }
    }
    let t = t.replace(TOKEN, game).replace("%date%", date);
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The extension a capture in `image_format` is saved with.
pub fn extension_for(image_format: &str) -> &'static str {
    match image_format.to_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        "gif" => "gif",
        _ => "png",
    }
}

impl Settings {
    /// The name the next capture would get now.
    pub fn next_file_name(&self) -> String {
        self.file_name(&jiff::Zoned::now())
    }

    pub fn file_name(&self, now: &jiff::Zoned) -> String {
        format!("{}.{}", expand(&self.filename_template(), self.filename_counter(), now), extension_for(&self.image_format()))
    }
}

impl Settings {
    /// Recently played games, newest first: the name, when it was last played and the
    /// picture. An entry is "<epoch seconds>\t<name>[\t<cover path>]".
    pub fn games(&self) -> Vec<(String, String, String)> {
        let tz = jiff::tz::TimeZone::system();
        self.recent_games().iter().map(|e| game(e, &tz, short_format())).collect()
    }
}

/// Qt's Locale.ShortFormat date and time in en_US, for a system with no usable locale.
const EN_US_SHORT: &str = "%-m/%-d/%y, %-I:%M %p";

fn game(entry: &str, tz: &jiff::tz::TimeZone, format: &str) -> (String, String, String) {
    use jiff::fmt::strtime;
    let mut f = entry.split('\t');
    let when = f.next().and_then(|s| s.parse().ok()).and_then(|s| jiff::Timestamp::from_second(s).ok());
    let when = when.map(|t| {
        let t = t.to_zoned(tz.clone());
        strtime::format(format, &t).or_else(|_| strtime::format(EN_US_SHORT, &t)).unwrap_or_default()
    });
    (f.next().unwrap_or("").to_owned(), when.unwrap_or_default(), f.next().unwrap_or("").to_owned())
}

/// Locale.ShortFormat of the system locale (LC_ALL, LC_TIME, LANG) as a strftime format:
/// glibc's date, then its time without seconds. Qt reads CLDR instead, so a pattern may
/// differ (en_US: glibc 11/28/2026 09:42 PM, Qt 11/28/26 9:42 PM).
fn short_format() -> &'static str {
    static FORMAT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| system_short_format().unwrap_or_else(|| EN_US_SHORT.into()));
    &FORMAT
}

#[cfg(target_os = "linux")]
fn system_short_format() -> Option<String> {
    use std::ffi::CStr;
    // SAFETY: the locale object is this function's own, and its strings are copied before it is freed.
    unsafe {
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if locale.is_null() {
            return None;
        }
        let item = |i| CStr::from_ptr(libc::nl_langinfo_l(i, locale)).to_string_lossy().into_owned();
        let (date, time) = (item(libc::D_FMT), item(libc::T_FMT));
        libc::freelocale(locale);
        (!date.is_empty()).then(|| format!("{date} {}", short_time(&time)))
    }
}

#[cfg(not(target_os = "linux"))]
fn system_short_format() -> Option<String> {
    None
}

/// A strftime time without its seconds, as Locale.ShortFormat shows it.
#[cfg(any(target_os = "linux", test))]
fn short_time(time: &str) -> String {
    time.replace("%r", "%I:%M %p").replace("%T", "%H:%M").replace(":%S", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_is_cut_at_its_variables() {
        assert_eq!(pills("Unisic_%date%_%time%.x"), [("Unisic_", false), ("%date%", true), ("_", false), ("%time%", true), (".x", false)]);
        assert_eq!(pills("%datetime%%i%"), [("%datetime%", true), ("%i%", true)]);
        assert_eq!(pills("100% of %dat%"), [("100% of %dat%", false)]);
        assert!(pills("").is_empty());
    }

    #[test]
    fn a_stamp_without_a_game_loses_the_separator_too() {
        let d = "2026-05-14";
        assert_eq!(expand_stamp("%game% | %date%", "Hades II", d), "Hades II | 2026-05-14");
        assert_eq!(expand_stamp("%game% | %date%", "", d), "2026-05-14");
        assert_eq!(expand_stamp("clips - %game%", "", d), "clips");
        assert_eq!(expand_stamp("- %game%", "", d), "");
        assert_eq!(expand_stamp("%game%, %game% · x", "", d), "x");
        // No space after the separator: it is part of a word and stays.
        assert_eq!(expand_stamp("%game%-x", "", d), "-x");
        assert_eq!(expand_stamp("a-%game%", "", d), "a-");
        assert_eq!(expand_stamp("  My   clips  ", "", d), "My clips");
    }

    #[test]
    fn a_recent_game_is_split_into_name_and_time() {
        let utc = jiff::tz::TimeZone::UTC;
        assert_eq!(game("1795902120\tHades II\t/c.jpg", &utc, EN_US_SHORT), ("Hades II".into(), "11/28/26, 9:42 PM".into(), "/c.jpg".into()));
        assert_eq!(game("x", &utc, EN_US_SHORT), Default::default());
        // pl_PL's glibc formats; a format jiff cannot write falls back to en_US.
        let pl = format!("%d.%m.%Y {}", short_time("%T"));
        assert_eq!(game("1795902120\tHades II", &utc, &pl).1, "28.11.2026 21:42");
        assert_eq!(game("1795902120\tHades II", &utc, "%").1, "11/28/26, 9:42 PM");
        assert_eq!(short_time("%r"), "%I:%M %p");
        assert_eq!(short_time("%H:%M:%S"), "%H:%M");
    }

    #[test]
    fn a_template_becomes_a_safe_file_name() {
        let now = jiff::civil::date(2025, 6, 2).at(8, 5, 9, 0).to_zoned(jiff::tz::TimeZone::UTC).unwrap();
        assert_eq!(expand("", 0, &now), "Unisic_2025-06-02_08-05-09");
        assert_eq!(expand(" shot %i% %datetime% %unix% ", 7, &now), "shot 7 2025-06-02_08-05-09 1748851509");
        assert_eq!(expand("a/b:c?.", 0, &now), "a_b_c_");
        assert_eq!(expand(" . ", 0, &now), "Unisic");
        assert_eq!(expand("con.txt", 0, &now), "_con.txt");
        assert_eq!(expand("COM1", 0, &now), "_COM1");
        assert_eq!(expand("COM10", 0, &now), "COM10");
        let r = expand("%rand%", 0, &now);
        assert!(r.len() == 8 && r.chars().all(|c| c.is_ascii_hexdigit()), "{r}");
        assert_eq!((extension_for("JPEG"), extension_for("webp"), extension_for("bmp")), ("jpg", "webp", "png"));

        let mut s = Settings::defaults();
        s.set_filename_template("x_%i%");
        s.set_image_format("jpg");
        assert_eq!(s.file_name(&now), format!("x_{}.jpg", s.filename_counter()));
    }
}
