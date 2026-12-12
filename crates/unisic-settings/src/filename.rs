//! The file name of a capture, from the template the user wrote (FilenameTemplate.h).

use crate::Settings;
use std::hash::{BuildHasher, Hasher};

/// `template` with its tokens filled in and made safe as a file name on every
/// platform: %date%, %time%, %datetime%, %unix%, %rand% and %i% (`counter`).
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
    /// Recently played games, newest first: the name and when it was last played.
    /// An entry is "<epoch seconds>\t<name>[\t<cover path>]".
    pub fn games(&self) -> Vec<(String, String)> {
        self.recent_games().iter().map(|e| game(e, &jiff::tz::TimeZone::system())).collect()
    }
}

fn game(entry: &str, tz: &jiff::tz::TimeZone) -> (String, String) {
    let mut f = entry.split('\t');
    let when = f.next().and_then(|s| s.parse().ok()).and_then(|s| jiff::Timestamp::from_second(s).ok());
    // shortcut: en_US short date for every locale, upgrade when the app is translated.
    let when = when.map(|t| t.to_zoned(tz.clone()).strftime("%-m/%-d/%y, %-I:%M %p").to_string());
    (f.next().unwrap_or("").to_owned(), when.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recent_game_is_split_into_name_and_time() {
        let utc = jiff::tz::TimeZone::UTC;
        assert_eq!(game("1795902120\tHades II\t/c.jpg", &utc), ("Hades II".into(), "11/28/26, 9:42 PM".into()));
        assert_eq!(game("x", &utc), (String::new(), String::new()));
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
