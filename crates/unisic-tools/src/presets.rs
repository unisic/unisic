//! ToolPropsBar's style presets (savePreset, applyPreset, removePreset, presetMatchesCanvas)
//! and the quick stickers. A preset is a JSON object with the original's keys, the list a
//! JSON array string, so a settings store can keep `editor/stylePresets` as it is.

use crate::{
    Drawing,
    color::{parse_hex, to_hex},
    draw::{HighlightMode, Set},
};
use serde_json::{Map, Value, json};
use std::sync::Mutex;
use unisic_annotate::{Annotations, Head};

pub type Preset = Map<String, Value>;

pub const MAX_PRESETS: usize = 6;
/// StickerPopup.quickDefaults.
const QUICK_STICKERS: [&str; 12] = ["👉", "👆", "👇", "👈", "✅", "❌", "⚠️", "❓", "💡", "⭐", "👍", "😀"];
/// The sticker every drawing starts with, and the first chip.
pub const POINTER: &str = "pointer";

// Shared by the overlay and the editor; `memory` loads them from editorStylePresets and
// recentStickers and writes them back.
static PRESETS: Mutex<String> = Mutex::new(String::new());
static STICKERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The presets as the JSON array the original stores ("" when there are none).
pub fn presets() -> String {
    PRESETS.lock().map(|p| p.clone()).unwrap_or_default()
}

pub fn set_presets(json: &str) {
    if let Ok(mut p) = PRESETS.lock() {
        *p = json.to_owned();
    }
}

/// _loadPresets: six at most; anything that is not an array of objects is no presets.
pub fn parse(json: &str) -> Vec<Preset> {
    if json.trim().is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<Vec<Preset>>(json) {
        Ok(mut list) => {
            list.truncate(MAX_PRESETS);
            list
        }
        Err(e) => {
            eprintln!("style presets: unreadable, ignored ({e})");
            Vec::new()
        }
    }
}

pub fn list() -> Vec<Preset> {
    parse(&presets())
}

fn store(list: &[Preset]) {
    set_presets(&serde_json::to_string(list).unwrap_or_default());
}

/// savePreset: appended, the first six kept.
pub fn save(preset: Preset) {
    let mut all = list();
    all.push(preset);
    all.truncate(MAX_PRESETS);
    store(&all);
}

pub fn remove(index: usize) {
    let mut all = list();
    if index < all.len() {
        all.remove(index);
        store(&all);
    }
}

/// The quick row: the stickers picked from the library, or the defaults.
pub fn quick_stickers() -> Vec<String> {
    let own = own_stickers();
    if own.is_empty() { QUICK_STICKERS.map(String::from).to_vec() } else { own }
}

/// The library's picks only, empty until there is one (what recentStickers holds).
pub fn own_stickers() -> Vec<String> {
    STICKERS.lock().map(|s| s.clone()).unwrap_or_default()
}

pub fn set_quick_stickers(list: Vec<String>) {
    if let Ok(mut s) = STICKERS.lock() {
        *s = list;
    }
}

/// A library pick joins the front of the row unless it is in it; the row keeps twelve.
pub fn use_sticker(sticker: &str) {
    let mut row = quick_stickers();
    if !row.iter().any(|s| s == sticker) {
        row.insert(0, sticker.to_owned());
        row.truncate(QUICK_STICKERS.len());
        set_quick_stickers(row);
    }
}

/// A whole number as JSON.stringify writes it (4, not 4.0).
fn num(v: f32) -> Value {
    if v.fract() == 0. { json!(v as i64) } else { json!(v) }
}

const HEADS: [Head; 4] = [Head::Filled, Head::Open, Head::Both, Head::BothOpen];
const MODES: [HighlightMode; 4] = HighlightMode::ALL;

impl Drawing {
    /// The sixteen options a preset holds, as they stand.
    pub fn preset(&self) -> Preset {
        let t = &self.text_style;
        let Value::Object(map) = json!({
            "stroke": to_hex(self.color()),
            "width": num(self.width),
            "fill": to_hex(self.fill_color),
            "fillOn": self.fill,
            "cornerRadius": num(self.radius),
            "arrowHead": HEADS.iter().position(|&h| h == self.head),
            "hlMode": MODES.iter().position(|&m| m == self.highlight_mode),
            "stepSize": num(self.step_size),
            "fontSize": num(self.font_size),
            "fontFamily": t.family,
            "fontBold": t.bold,
            "fontItalic": t.italic,
            "fontUnderline": t.underline,
            "textOutline": t.outlined,
            "textOutlineColor": to_hex(t.outline_color),
            "textBg": t.background,
            "textBgColor": to_hex(t.background_color),
        }) else {
            unreachable!("json! of braces is an object")
        };
        map
    }

    /// applyPreset: every key the preset has; a missing or misshapen one is skipped.
    pub fn apply_preset<B: Clone>(&mut self, marks: &mut Annotations<B>, preset: &Preset) {
        for (key, v) in preset {
            let color = || v.as_str().and_then(parse_hex);
            let n = || v.as_f64().map(|n| n as f32);
            let index = || v.as_u64().map(|i| i as usize);
            let set = match key.as_str() {
                "stroke" => color().map(|c| {
                    self.set(marks, Set::Opacity(c[3]));
                    Set::Color(c)
                }),
                "width" => n().map(Set::Width),
                "fill" => color().map(Set::FillColor),
                "fillOn" => v.as_bool().map(Set::Fill),
                "cornerRadius" => n().map(Set::Radius),
                "arrowHead" => index().map(|i| Set::Head(HEADS[i.min(HEADS.len() - 1)])),
                "hlMode" => {
                    if let Some(i) = index() {
                        self.highlight_mode = MODES[i.min(MODES.len() - 1)];
                    }
                    None
                }
                "stepSize" => n().map(Set::StepSize),
                "fontSize" => n().map(Set::FontSize),
                "fontFamily" => v.as_str().map(|f| Set::Family(f.to_owned())),
                "fontBold" => v.as_bool().map(Set::Bold),
                "fontItalic" => v.as_bool().map(Set::Italic),
                "fontUnderline" => v.as_bool().map(Set::Underline),
                "textOutline" => v.as_bool().map(Set::Outline),
                "textOutlineColor" => color().map(Set::OutlineColor),
                "textBg" => v.as_bool().map(Set::TextBg),
                "textBgColor" => color().map(Set::TextBgColor),
                _ => None,
            };
            if let Some(set) = set {
                self.set(marks, set);
            }
        }
    }

    /// presetMatchesCanvas: every key the preset has equals the option (colours as colours).
    pub fn matches_preset(&self, preset: &Preset) -> bool {
        let now = self.preset();
        preset.iter().all(|(key, v)| match (now.get(key), v.as_str().and_then(parse_hex)) {
            (Some(mine), Some(c)) => mine.as_str().and_then(parse_hex) == Some(c),
            (Some(mine), None) => mine == v || mine.as_f64().zip(v.as_f64()).is_some_and(|(a, b)| a == b),
            (None, _) => true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_has_the_seventeen_keys_and_round_trips_as_json() {
        let d = Drawing::default();
        let p = d.preset();
        let keys = ["stroke", "width", "fill", "fillOn", "cornerRadius", "arrowHead", "hlMode", "stepSize", "fontSize", "fontFamily", "fontBold", "fontItalic", "fontUnderline", "textOutline", "textOutlineColor", "textBg", "textBgColor"];
        assert_eq!(p.len(), 17);
        assert!(keys.iter().all(|k| p.contains_key(*k)));
        assert_eq!((&p["stroke"], &p["width"], &p["fill"], &p["textBgColor"], &p["hlMode"]), (&json!("#ff4757"), &json!(4), &json!("#3cff4757"), &json!("#b3000000"), &json!(2)));
        let text = serde_json::to_string(&[p.clone()]).unwrap();
        assert!(text.contains(r#""width":4,"#), "{text}");
        assert_eq!(parse(&text), [p]);
    }

    #[test]
    fn a_preset_applies_what_it_has_and_matches_only_then() {
        let mut marks = <Annotations>::default();
        let mut d = Drawing::default();
        d.set(&mut marks, Set::Color([1, 2, 3, 255]));
        d.set(&mut marks, Set::Opacity(128));
        d.set(&mut marks, Set::Width(12.));
        d.set(&mut marks, Set::Bold(false));
        d.highlight_mode = HighlightMode::Rect;
        let p = d.preset();
        let mut other = Drawing::default();
        assert!(!other.matches_preset(&p));
        other.apply_preset(&mut marks, &p);
        assert!(other.matches_preset(&p));
        assert_eq!((other.color(), other.width, other.text_style.bold, other.highlight_mode), ([1, 2, 3, 128], 12., false, HighlightMode::Rect));
        // Only the keys present count: a hand-written preset with two of them.
        let partial = parse(r##"[{"stroke":"#FF4757","width":4.0,"later":true}]"##).remove(0);
        let mut d = Drawing::default();
        assert!(d.matches_preset(&partial), "colours compare as colours, numbers as numbers");
        d.set(&mut marks, Set::Width(5.));
        assert!(!d.matches_preset(&partial));
        d.apply_preset(&mut marks, &partial);
        assert_eq!(d.width, 4.);
    }

    #[test]
    fn the_list_keeps_six_and_drops_what_it_cannot_read() {
        assert!(parse("not json").is_empty());
        assert!(parse(r##"{"stroke":"#fff"}"##).is_empty(), "an object is not a list");
        assert!(parse("[1,2]").is_empty());
        let eight = format!("[{}]", vec![r#"{"width":2}"#; 8].join(","));
        assert_eq!(parse(&eight).len(), MAX_PRESETS);
        let _lists = crate::shared_lists();
        set_presets("");
        for w in 1..=8 {
            let mut p = Preset::new();
            p.insert("width".into(), json!(w));
            save(p);
        }
        assert_eq!(list().iter().map(|p| p["width"].as_i64().unwrap()).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6], "the first six stay");
        remove(1);
        remove(9);
        assert_eq!(list().iter().map(|p| p["width"].as_i64().unwrap()).collect::<Vec<_>>(), [1, 3, 4, 5, 6]);
        set_presets("");
        assert!(list().is_empty());
    }

    #[test]
    fn a_library_sticker_joins_the_front_of_the_twelve() {
        let _lists = crate::shared_lists();
        assert_eq!(quick_stickers().len(), 12);
        use_sticker("🎉");
        use_sticker("🎉");
        let row = quick_stickers();
        assert_eq!((row.len(), row[0].as_str(), row[1].as_str()), (12, "🎉", "👉"));
        set_quick_stickers(Vec::new());
    }
}
