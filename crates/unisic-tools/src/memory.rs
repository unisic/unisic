//! What a drawing remembers between runs, in the settings file (EditorWindow.qml
//! 2388-2428, OverlayWindow.qml 425-459): the tool options a new drawing starts with,
//! written back as they change unless "Always start with the defaults" pins them, and
//! the recent colours, quick stickers and style presets, which are always kept.

use crate::{Drawing, color::{parse_hex, to_hex}, draw::HighlightMode};
use gpui::App;
use unisic_annotate::DEFAULT_COLOR;
use unisic_kit::settings;
use unisic_settings::Value;

const MODES: [HighlightMode; 4] = HighlightMode::ALL;

/// Whether a key is a colour (pinned by editorResetColors) or a tool option (editorResetTools).
const COLORS: [&str; 4] = ["editorStrokeColor", "editorFillColor", "editorTextOutlineColor", "editorTextBgColor"];

/// The options as the settings hold them. An automatic stroke color goes as the original's
/// red: the highlighter's yellow is never a user pick.
fn options(d: &Drawing) -> Vec<(&'static str, Value)> {
    let t = &d.text_style;
    let mut list = vec![
        ("editorStrokeWidth", Value::from(d.width.round() as i64)),
        ("editorHighlightMode", Value::from(MODES.iter().position(|&m| m == d.highlight_mode).unwrap_or(2))),
        ("editorFontSize", Value::from(d.font_size.round() as i64)),
        ("editorStepSize", Value::from(d.step_size.round() as i64)),
        ("editorMagnifyZoom", Value::from(d.zoom.round() as i64)),
        ("editorBlurStrength", Value::from(d.blur.round() as i64)),
        ("editorCornerRadius", Value::from(d.radius.round() as i64)),
        ("editorFillColor", Value::from(to_hex(d.fill_color))),
        ("editorFillEnabled", Value::from(d.fill)),
        ("editorFontFamily", Value::from(t.family.clone())),
        ("editorFontBold", Value::from(t.bold)),
        ("editorFontItalic", Value::from(t.italic)),
        ("editorFontUnderline", Value::from(t.underline)),
        ("editorTextOutline", Value::from(t.outlined)),
        ("editorTextOutlineColor", Value::from(to_hex(t.outline_color))),
        ("editorTextBackground", Value::from(t.background)),
        ("editorTextBgColor", Value::from(to_hex(t.background_color))),
    ];
    // The opacity is a pick of its own: it is kept with the automatic color too.
    let [r, g, b, _] = d.color.unwrap_or(DEFAULT_COLOR);
    list.push(("editorStrokeColor", Value::from(to_hex([r, g, b, d.opacity]))));
    list
}

/// The lists every drawing shares, as the settings hold them.
fn lists() -> [(&'static str, String); 3] {
    let colors: Vec<String> = crate::color::recent().into_iter().map(|c| format!("#{c:06x}")).collect();
    [("recentColors", colors.join(",")), ("recentStickers", crate::presets::own_stickers().join(",")), ("editorStylePresets", crate::presets::presets())]
}

/// Follows one drawing: `open` starts it from the settings, `follow` writes back what changed.
#[derive(Default)]
pub struct Memory {
    last: Vec<(&'static str, Value)>,
}

impl Memory {
    /// Component.onCompleted: the drawing takes the saved options, and the shared lists
    /// what the settings hold.
    pub fn open(d: &mut Drawing, cx: &App) -> Memory {
        let s = settings::get(cx);
        let text = |name: &str| s.get(name).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        let int = |name: &str| s.get(name).and_then(|v| v.as_i64()).unwrap_or(0);
        let flag = |name: &str| s.get(name).and_then(|v| v.as_bool()).unwrap_or(false);
        let color = |name: &str, or| parse_hex(&text(name)).unwrap_or(or);
        // The original's red stays unset, so the highlighter brings its yellow.
        let [r, g, b, opacity] = color("editorStrokeColor", DEFAULT_COLOR);
        (d.color, d.opacity) = (Some([r, g, b, 255]).filter(|c| *c != DEFAULT_COLOR), opacity);
        d.width = int("editorStrokeWidth").clamp(1, 64) as f32;
        d.highlight_mode = MODES[int("editorHighlightMode").clamp(0, 3) as usize];
        d.font_size = int("editorFontSize").clamp(8, 144) as f32;
        d.step_size = int("editorStepSize").max(1) as f32;
        d.zoom = int("editorMagnifyZoom").clamp(2, 10) as f32;
        d.blur = int("editorBlurStrength").clamp(10, 100) as f32;
        d.radius = int("editorCornerRadius").clamp(0, 200) as f32;
        d.fill_color = color("editorFillColor", d.fill_color);
        d.fill = flag("editorFillEnabled");
        let t = &mut d.text_style;
        t.family = text("editorFontFamily");
        (t.bold, t.italic, t.underline) = (flag("editorFontBold"), flag("editorFontItalic"), flag("editorFontUnderline"));
        t.outlined = flag("editorTextOutline");
        t.outline_color = color("editorTextOutlineColor", t.outline_color);
        t.background = flag("editorTextBackground");
        t.background_color = color("editorTextBgColor", t.background_color);
        let colors = text("recentColors");
        crate::color::set_recent(colors.split(',').filter_map(parse_hex).map(|[r, g, b, _]| u32::from_be_bytes([0, r, g, b])).collect());
        crate::presets::set_quick_stickers(text("recentStickers").split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect());
        crate::presets::set_presets(&text("editorStylePresets"));
        Memory { last: options(d) }
    }

    /// After a change: the options the user changed with nothing selected go to the
    /// settings (persistColors, persistTools), and so do the shared lists.
    pub fn follow(&mut self, d: &Drawing, cx: &mut App) {
        let now = options(d);
        if d.selection().is_empty() {
            let (pin_colors, pin_tools) = (settings::flag(cx, "editorResetColors"), settings::flag(cx, "editorResetTools"));
            for (name, v) in &now {
                let pinned = if COLORS.contains(name) { pin_colors } else { pin_tools };
                if !pinned && !self.last.contains(&(name, v.clone())) {
                    settings::set(cx, name, v.clone());
                }
            }
        }
        self.last = now;
        for (name, v) in lists() {
            if settings::text(cx, name) != v {
                settings::set(cx, name, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Set;
    use unisic_annotate::Annotations;

    fn app(cx: &mut gpui::TestAppContext) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-tools-memory-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = unisic_settings::Settings::open(dir.join("unisic.conf"));
        cx.update(|cx| settings::init_with(cx, store));
        dir
    }

    #[gpui::test]
    fn options_come_from_the_settings_and_go_back_unless_pinned(cx: &mut gpui::TestAppContext) {
        let _lists = crate::shared_lists();
        let dir = app(cx);
        cx.update(|cx| {
            settings::set(cx, "editorStrokeWidth", 9);
            settings::set(cx, "editorFillColor", "#80112233");
            settings::set(cx, "editorFontBold", false);
            settings::set(cx, "recentColors", "#123456,#abcdef");
            settings::set(cx, "editorStylePresets", r#"[{"width":2},{"width":5}]"#);
            let mut d = Drawing::default();
            let mut memory = Memory::open(&mut d, cx);
            assert_eq!((d.color, d.width, d.fill_color, d.text_style.bold, d.highlight_mode), (None, 9., [0x11, 0x22, 0x33, 0x80], false, HighlightMode::Text));
            assert_eq!(crate::color::recent(), [0x123456, 0xABCDEF]);
            assert_eq!(crate::presets::list().len(), 2);
            let mut marks = <Annotations>::default();
            d.set(&mut marks, Set::Width(12.));
            d.set(&mut marks, Set::Color([1, 2, 3, 255]));
            memory.follow(&d, cx);
            assert_eq!((settings::int(cx, "editorStrokeWidth"), settings::text(cx, "editorStrokeColor").as_str()), (12, "#010203"));
            d.set(&mut marks, Set::Opacity(128));
            memory.follow(&d, cx);
            assert_eq!(settings::text(cx, "editorStrokeColor"), "#80010203");
            let mut again = Drawing::default();
            Memory::open(&mut again, cx);
            assert_eq!((again.color, again.opacity), (Some([1, 2, 3, 255]), 128));
            d.set(&mut marks, Set::Opacity(255));
            memory.follow(&d, cx);
            // Pinned colours stay put while the tools still follow.
            settings::set(cx, "editorResetColors", true);
            d.set(&mut marks, Set::Color([4, 5, 6, 255]));
            d.set(&mut marks, Set::Width(20.));
            memory.follow(&d, cx);
            assert_eq!((settings::int(cx, "editorStrokeWidth"), settings::text(cx, "editorStrokeColor").as_str()), (20, "#010203"));
            settings::set(cx, "editorResetTools", true);
            d.set(&mut marks, Set::Width(30.));
            memory.follow(&d, cx);
            assert_eq!(settings::int(cx, "editorStrokeWidth"), 20);
            // A recent colour is kept whatever the switches say.
            crate::color::remember([9, 9, 9, 255]);
            memory.follow(&d, cx);
            assert_eq!(settings::text(cx, "recentColors"), "#090909,#123456,#abcdef");
            crate::presets::remove(0);
            memory.follow(&d, cx);
            assert_eq!(settings::text(cx, "editorStylePresets"), r#"[{"width":5}]"#);
        });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[gpui::test]
    fn a_selected_marks_style_is_not_saved(cx: &mut gpui::TestAppContext) {
        let _lists = crate::shared_lists();
        let dir = app(cx);
        cx.update(|cx| {
            let mut d = Drawing::default();
            let mut memory = Memory::open(&mut d, cx);
            let mut marks = <Annotations>::default();
            marks.add(unisic_annotate::Item::new(unisic_annotate::Shape::Rect([0., 0.], [50., 50.]), [9, 8, 7, 255], 30.));
            d.select(&mut marks, Some(0));
            memory.follow(&d, cx);
            d.set(&mut marks, Set::Width(40.));
            memory.follow(&d, cx);
            assert_eq!(settings::int(cx, "editorStrokeWidth"), 4);
        });
        let _ = std::fs::remove_dir_all(dir);
    }
}
