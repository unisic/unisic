//! The file name of a capture, from the template the user wrote (FilenameTemplate.h).

use crate::Settings;
use std::hash::{BuildHasher, Hasher};

/// `template` with its tokens filled in and made safe as a file name on every
/// platform: %date%, %time%, %datetime%, %unix%, %rand% and %i% (`counter`);
/// %window% and %process% only as `with_app` fills them, `expand` drops them.
/// FilenameTemplate::help: each variable's token and its name on the chip.
pub const VARS: [(&str, &str); 8] = [
    ("%date%", "Date"),
    ("%time%", "Time"),
    ("%datetime%", "Date and time"),
    ("%unix%", "Unix time"),
    ("%rand%", "Random"),
    ("%i%", "Counter"),
    ("%window%", "Window"),
    ("%process%", "Program"),
];

/// `template` with %window% (the title) and %process% (the program) of the window in
/// front filled in. An empty one goes with one separator beside it, so
/// "Unisic_%date%_%window%" without a title is "Unisic_%date%" and not "Unisic_%date%_".
pub fn with_app(template: &str, window: &str, process: &str) -> String {
    let mut t = template.to_owned();
    for (token, value) in [("%window%", window), ("%process%", process)] {
        // A title can hold anything; a name stays one line and short enough for a path.
        // Whoever owns the window picks it, and an after-capture command such as
        // `sh -c "cp $input $output"` reads the name as code, so shell characters go too.
        // The curly quotes are quotes to PowerShell.
        const SHELL: &str = "$`();&'!{}[]~#%^=\u{2018}\u{2019}\u{201a}\u{201b}\u{201c}\u{201d}\u{201e}";
        let value: String = value.chars().map(|c| if c.is_control() { ' ' } else if SHELL.contains(c) { '_' } else { c }).collect();
        let mut value: String = value.trim().chars().take(80).collect();
        // A name that starts with "-" would read as an option, and `expand` trims the
        // dots and spaces before it.
        let first = value.len() - value.trim_start_matches(['.', ' ']).len();
        if value[first..].starts_with('-') {
            value.replace_range(first..=first, "_");
        }
        let value = value.trim_end();
        if !value.is_empty() {
            t = t.replace(token, value);
            continue;
        }
        let separator = |c: Option<char>| c.is_some_and(|c| "_- .".contains(c));
        while let Some(at) = t.find(token) {
            let end = at + token.len();
            let range = if separator(t[..at].chars().next_back()) {
                at - 1..end
            } else if separator(t[end..].chars().next()) {
                at..end + 1
            } else {
                at..end
            };
            t.replace_range(range, "");
        }
    }
    t
}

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
    let t = &with_app(t, "", "");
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
    // A file name takes 255 bytes; the rest is for a clash number, "-action" and the extension.
    let t = t[..t.floor_char_boundary(200)].trim_matches(['.', ' ']);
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
        let locale = locale_name();
        self.recent_games().iter().map(|e| game(e, &tz, &locale)).collect()
    }
}

/// QLocale's short date and time patterns by locale name, with the AM and PM texts of a
/// 12 hour pattern and the zero digit; a territory has a row only where it differs from
/// its language. Read from Qt 6.11.2: QLocale(name).dateFormat(ShortFormat),
/// timeFormat(ShortFormat), amText(), pmText(), zeroDigit(). 15 KB in the binary.
const SHORT_FORMATS: &str = include_str!("short_formats.tsv");

fn game(entry: &str, tz: &jiff::tz::TimeZone, locale: &str) -> (String, String, String) {
    let mut f = entry.split('\t');
    let when = f.next().and_then(|s| s.parse().ok()).and_then(|s| jiff::Timestamp::from_second(s).ok());
    let when = when.map(|t| short_date_time(&t.to_zoned(tz.clone()), locale));
    (f.next().unwrap_or("").to_owned(), when.unwrap_or_default(), f.next().unwrap_or("").to_owned())
}

/// The locale Qt takes dates from (LC_ALL, LC_TIME, LANG) without its codeset and
/// modifier. With none set that is C on Linux; elsewhere Qt asks the system, which this
/// port does not, and en_US stands in.
fn locale_name() -> String {
    category("LC_TIME").unwrap_or_else(|| if cfg!(target_os = "linux") { "C" } else { "en_US" }.into())
}

// What the environment says for one locale category, without codeset and modifier.
fn category(name: &str) -> Option<String> {
    let set = ["LC_ALL", name, "LANG"].into_iter().find_map(|v| std::env::var(v).ok().filter(|l| !l.is_empty()))?;
    Some(set.split(['.', '@']).next().unwrap_or_default().to_owned())
}

/// QLocale::system().name() as the interface language reads it: LC_ALL, LC_MESSAGES,
/// LANG, and over a locale that is not C the first entry of LANGUAGE ("pl_PL", "de").
/// On Windows the user's locale; on macOS the first of the preferred languages, which a
/// GUI app gets no LANG for ("pl_PL", "zh_TW" for any Traditional Chinese); "C" where
/// nothing says.
pub fn system_locale() -> String {
    #[cfg(target_os = "macos")]
    if let Some(first) = objc2_foundation::NSLocale::preferredLanguages().firstObject() {
        let first = first.to_string();
        return if first.starts_with("zh-Hant") { "zh_TW".into() } else { first.replace('-', "_") };
    }
    #[cfg(windows)]
    {
        let mut name = [0u16; 85];
        // SAFETY: the buffer is LOCALE_NAME_MAX_LENGTH wide and its length is passed.
        let len = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
        String::from_utf16_lossy(&name[..(len.max(1) - 1) as usize]).replace('-', "_")
    }
    #[cfg(not(windows))]
    messages_locale(category("LC_MESSAGES"), std::env::var("LANGUAGE").ok())
}

#[cfg(any(not(windows), test))]
fn messages_locale(locale: Option<String>, language: Option<String>) -> String {
    let locale = locale.filter(|l| l != "POSIX").unwrap_or_else(|| "C".into());
    let first = language.as_deref().and_then(|l| l.split(':').next()).filter(|l| !l.is_empty() && locale != "C");
    first.map_or(locale.clone(), |l| l.split(['.', '@']).next().unwrap_or_default().to_owned())
}

/// QLocale(locale).toString(when, QLocale::ShortFormat): the short date, a space, the
/// short time. A locale Qt does not know is C, as there. One pass over the table a call.
fn short_date_time(when: &jiff::Zoned, locale: &str) -> String {
    let row = |name: &str| SHORT_FORMATS.lines().find(|l| l.split('\t').next() == Some(name));
    let language = locale.split('_').next().unwrap_or_default();
    let mut f = row(locale).or_else(|| row(language)).or_else(|| row("C")).unwrap_or_default().split('\t').skip(1);
    let mut field = || f.next().unwrap_or_default();
    let (date, time, am, pm, zero) = (field(), field(), field(), field(), field().chars().next().unwrap_or('0'));
    let text = format!("{} {}", qt_format(date, when, am, pm), qt_format(time, when, am, pm));
    // The locale's own digits, counted up from its zero.
    text.chars().map(|c| c.to_digit(10).and_then(|d| char::from_u32(zero as u32 + d)).unwrap_or(c)).collect()
}

/// A QLocale date or time pattern filled in: d dd M MM yy yyyy h hh H HH m mm, AP for
/// the day half as the locale writes it, 'quoted' text and everything else as it is.
/// These are all the fields the short patterns use.
fn qt_format(pattern: &str, t: &jiff::Zoned, am: &str, pm: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let half = |c: &char| matches!(c, 'A' | 'a');
    let twelve = chars.windows(2).any(|w| half(&w[0]) && matches!(w[1], 'P' | 'p'));
    let hour = if twelve { (i32::from(t.hour()) + 11) % 12 + 1 } else { i32::from(t.hour()) };
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        let c = chars[i];
        let run = chars[i..].iter().take_while(|&&x| x == c).count();
        let number = |v: i32| if run > 1 { format!("{v:02}") } else { v.to_string() };
        i += run;
        match c {
            '\'' => {
                let text = chars[i..].iter().take_while(|&&x| x != '\'').count();
                // '' is a quote; an opening quote takes the text up to its closing one.
                if run % 2 == 0 {
                    out.extend(std::iter::repeat_n('\'', run / 2));
                } else {
                    out.extend(&chars[i..i + text]);
                    i = (i + text + 1).min(chars.len());
                }
            }
            'd' => out += &number(t.day().into()),
            'M' => out += &number(t.month().into()),
            'y' if run == 2 => out += &format!("{:02}", t.year() % 100),
            'y' => out += &t.year().to_string(),
            'h' => out += &number(hour),
            'H' => out += &number(t.hour().into()),
            'm' => out += &number(t.minute().into()),
            _ if half(&c) && run == 1 && matches!(chars.get(i), Some('P' | 'p')) => {
                out += if t.hour() < 12 { am } else { pm };
                i += 1;
            }
            _ => out.extend(std::iter::repeat_n(c, run)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_interface_locale_is_messages_then_the_first_of_language() {
        let of = |locale: Option<&str>, language: Option<&str>| super::messages_locale(locale.map(Into::into), language.map(Into::into));
        assert_eq!(of(Some("pl_PL"), None), "pl_PL");
        assert_eq!(of(Some("pl_PL"), Some("de:en")), "de");
        assert_eq!(of(Some("pl_PL"), Some("")), "pl_PL");
        // Qt leaves LANGUAGE alone under C, and POSIX is C.
        assert_eq!(of(Some("C"), Some("de")), "C");
        assert_eq!(of(Some("POSIX"), Some("de")), "C");
        assert_eq!(of(None, Some("de")), "C");
    }

    use super::*;

    #[test]
    fn an_unknown_window_goes_with_one_separator() {
        assert_eq!(with_app("Unisic_%date%_%window%", "", ""), "Unisic_%date%");
        assert_eq!(with_app("%process% %date%", "", ""), "%date%");
        assert_eq!(with_app("%process%-%window%_%i%", "", ""), "%i%");
        assert_eq!(with_app("a%window%b", "", ""), "ab");
        assert_eq!(with_app("%process%_%window%", " Unisic\tissues\n ", "firefox"), "firefox_Unisic issues");
        assert_eq!(with_app("%window%", &"x".repeat(200), "").len(), 80);
        let now = jiff::Zoned::now();
        assert_eq!(expand("%window%_%i%", 3, &now), "3");
        assert_eq!(expand(&with_app("%process%_%window%", "a/b: c", "kate"), 3, &now), "kate_a_b_ c");
        assert_eq!(expand(&with_app("%window%", "...-rf", ""), 3, &now), "_rf");
    }

    #[test]
    fn a_long_name_is_cut_in_bytes_at_a_char() {
        let now = jiff::Zoned::now();
        let title = "\u{6f22}".repeat(80);
        assert_eq!(expand(&with_app("%window%", &title, ""), 0, &now), "\u{6f22}".repeat(66));
    }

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
        assert_eq!(game("1795902120\tHades II\t/c.jpg", &utc, "en_US"), ("Hades II".into(), "11/28/26 9:42\u{202f}PM".into(), "/c.jpg".into()));
        assert_eq!(game("x", &utc, "en_US"), Default::default());
    }

    #[test]
    fn a_date_reads_as_qt_writes_it_in_the_locale() {
        let utc = jiff::tz::TimeZone::UTC;
        let evening = jiff::civil::date(2026, 11, 28).at(21, 42, 5, 0).to_zoned(utc.clone()).unwrap();
        let night = jiff::civil::date(2026, 3, 5).at(0, 7, 0, 0).to_zoned(utc).unwrap();
        // What QLocale(name).toString(dateTime, QLocale::ShortFormat) of Qt 6.11.2 answers.
        for (locale, late, early) in [
            ("en_US", "11/28/26 9:42\u{202f}PM", "3/5/26 12:07\u{202f}AM"),
            ("pl_PL", "28.11.2026 21:42", "5.03.2026 00:07"),
            ("bg_BG", "28.11.26\u{202f}\u{433}. 21:42", "5.03.26\u{202f}\u{433}. 0:07"),
            ("fr_CA", "2026-11-28 21 h 42", "2026-03-05 00 h 07"),
            ("en_GB", "28/11/2026 21:42", "05/03/2026 00:07"),
            ("ja_JP", "2026/11/28 21:42", "2026/03/05 0:07"),
            ("hi_IN", "28/11/26 9:42 pm", "5/3/26 12:07 am"),
            ("ar_EG", "\u{662}\u{668}\u{200f}/\u{661}\u{661}\u{200f}/\u{662}\u{660}\u{662}\u{666} \u{669}:\u{664}\u{662} \u{645}", "\u{665}\u{200f}/\u{663}\u{200f}/\u{662}\u{660}\u{662}\u{666} \u{661}\u{662}:\u{660}\u{667} \u{635}"),
            ("C", "28 11 2026 21:42", "5 03 2026 00:07"),
            // A locale Qt does not know is C.
            ("xx_YY", "28 11 2026 21:42", "5 03 2026 00:07"),
        ] {
            assert_eq!((short_date_time(&evening, locale), short_date_time(&night, locale)), (late.into(), early.into()), "{locale}");
        }
        assert_eq!(qt_format("d''M 'hh mm' hh a", &evening, "AM", "PM"), "28'11 hh mm 21 a");
        // Every row has its five fields and only the fields the formatter knows.
        for row in SHORT_FORMATS.lines() {
            let f: Vec<&str> = row.split('\t').collect();
            assert_eq!(f.len(), 6, "{row}");
            let unquoted: String = format!("{} {}", f[1], f[2]).split('\'').step_by(2).collect();
            assert!(unquoted.chars().filter(char::is_ascii_alphabetic).all(|c| "dMyhHmAp".contains(c)), "{row}");
        }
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
