// The "unisic" palette and tokens of unisic-kit qml/Theme.qml, named after the QML
// tokens. Every UI colour comes from here.
#![allow(dead_code)]

use gpui::Rgba;
use std::time::Duration;

pub const PRIMARY: u32 = 0x17153B;
pub const SECONDARY: u32 = 0x2E236C;
pub const TERTIARY: u32 = 0x433D8B;
pub const ACCENT: u32 = 0xC8ACD6;
pub const BACKGROUND: u32 = 0x100E2C;
pub const BACKGROUND_DEEP: u32 = 0x0B0921;
pub const SURFACE: u32 = 0x1E1B4A;
pub const SURFACE_TOP: u32 = 0x252158;
pub const SURFACE_BOTTOM: u32 = 0x1B1845;
pub const SURFACE_HI: u32 = 0x221F52;
pub const SURFACE_HI_TOP: u32 = 0x2C2766;
pub const TEXT_PRIMARY: u32 = 0xF3F0FA;
pub const TEXT_ON_ACCENT: u32 = 0x1B1834;
pub const SUCCESS: u32 = 0x7BD88F;
pub const DANGER: u32 = 0xFF6B81;
pub const DANGER_TEXT: u32 = 0x2B0E14;
pub const THUMB_TOP: u32 = 0xFFFFFF;
pub const THUMB_BOTTOM: u32 = 0xDDD6EC;
pub const MEDIA_BASE: u32 = 0x000000;
pub const MEDIA_TEXT: u32 = 0xFFFFFF;
pub const REC_BADGE_TEXT: u32 = 0xFFFFFF;
pub const REC_DOT: u32 = 0xFF4D4D;
pub const MODE_SHOT: u32 = ACCENT;
pub const MODE_MEASURE: u32 = 0x4FC3F7;
pub const MODE_OCR: u32 = 0x5AD17A;
pub const MODE_GIF: u32 = 0xFFB020;
pub const MODE_VIDEO: u32 = 0xFF4D4D;
pub const SWATCHES: [u32; 7] = [0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6, 0xFFFFFF, 0x17153B];
// Not Theme.qml: AppContext::trayContrastColor, the bundled tray icons' tint on a dark or light desktop.
pub const TRAY_ON_DARK: u32 = 0xECECEC;
pub const TRAY_ON_LIGHT: u32 = 0x2B2B2B;
// Name the skeleton used before the port.
pub const TEXT: u32 = TEXT_PRIMARY;

/// Theme.alpha(c, a): the colour `c` at opacity `a`.
pub const fn alpha(c: u32, a: f32) -> Rgba {
    Rgba {
        r: ((c >> 16) & 0xFF) as f32 / 255.,
        g: ((c >> 8) & 0xFF) as f32 / 255.,
        b: (c & 0xFF) as f32 / 255.,
        a,
    }
}

/// Qt.lighter(c, f): HSV value times `f`, any overflow past white taken off the saturation.
pub fn lighter(c: u32, f: f32) -> Rgba {
    let Rgba { r, g, b, .. } = alpha(c, 1.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let mut v = max * f;
    let mut s = if max > 0. { (max - min) / max } else { 0. };
    if v > 1. {
        s = (s - (v - 1.)).max(0.);
        v = 1.;
    }
    // Keep each channel's place between min and max, i.e. keep the hue.
    let ch = |x: f32| {
        let t = if max > min { (x - min) / (max - min) } else { 0. };
        v * (1. - s * (1. - t))
    };
    Rgba { r: ch(r), g: ch(g), b: ch(b), a: 1. }
}

pub const DIVIDER: Rgba = alpha(TEXT_PRIMARY, 0.12);
pub const EDGE_LIGHT: Rgba = alpha(0xFFFFFF, 0.07);
pub const SHADOW: Rgba = alpha(0x000000, 0.45);
pub const TOOLTIP_BG: Rgba = alpha(0x000000, 0.85);
pub const TOOLTIP_TEXT: u32 = 0xFFFFFF;
pub const TEXT_SECONDARY: Rgba = alpha(TEXT_PRIMARY, 0.62);
pub const TEXT_TERTIARY: Rgba = alpha(TEXT_PRIMARY, 0.40);
pub const MODAL_SCRIM: Rgba = alpha(0x000000, 0.45);
pub const REC_BADGE_BG: Rgba = alpha(0x000000, 0.78);
pub const RECORD_FRAME_CONTRAST: Rgba = alpha(0x000000, 0.55);
pub const COUNTDOWN_BG: Rgba = alpha(0x000000, 0.55);
pub const COUNTDOWN_NUMBER: u32 = ACCENT;
pub const KEYSTROKE_BG: Rgba = alpha(0x000000, 0.69);
pub const KEYSTROKE_TEXT: u32 = 0xFFFFFF;

// Qt.lighter(x, 1.12): the hover of filled, tonal and danger buttons and of Link.
pub const ACCENT_LIGHTER: u32 = 0xE0C1F0;
pub const TERTIARY_LIGHTER: u32 = 0x4B449C;
pub const DANGER_LIGHTER: u32 = 0xFF8A9B;

// Tints the Settings page names by their alpha.
pub const ACCENT_10: Rgba = alpha(ACCENT, 0.10);
pub const ACCENT_12: Rgba = alpha(ACCENT, 0.12);
pub const ACCENT_14: Rgba = alpha(ACCENT, 0.14);
pub const ACCENT_16: Rgba = alpha(ACCENT, 0.16);
pub const ACCENT_18: Rgba = alpha(ACCENT, 0.18);
pub const ACCENT_32: Rgba = alpha(ACCENT, 0.32);
pub const ACCENT_45: Rgba = alpha(ACCENT, 0.45);
pub const ACCENT_55: Rgba = alpha(ACCENT, 0.55);
pub const ACCENT_FULL: Rgba = alpha(ACCENT, 1.);
pub const TEXT_25: Rgba = alpha(TEXT_PRIMARY, 0.25);
pub const TEXT_65: Rgba = alpha(TEXT_PRIMARY, 0.65);

pub const RADIUS_S: f32 = 8.;
pub const RADIUS_M: f32 = 12.;
pub const RADIUS_L: f32 = 18.;
pub const RADIUS_XL: f32 = 26.;

pub const SPACING_XS: f32 = 3.;
pub const SPACING_S: f32 = 6.;
pub const SPACING_M: f32 = 12.;
pub const SPACING_L: f32 = 20.;
pub const SPACING_XL: f32 = 32.;

pub const FONT_S: f32 = 12.;
pub const FONT_M: f32 = 14.;
pub const FONT_L: f32 = 17.;
pub const FONT_XL: f32 = 22.;
pub const FONT_TITLE: f32 = 28.;

// Qt draws with the desktop font through fontconfig; gpui's own Linux default
// (IBM Plex Sans) is not installed here, so name the KDE default directly.
pub const FONT_FAMILY: &str = "Noto Sans";
pub const FONT_MONO: &str = "Noto Sans Mono";
// Qt's line box is the font's ascent + descent (1.362 em for Noto Sans);
// gpui's default of 1.618 would make every text row taller than the QML one.
pub const LINE_HEIGHT: f32 = 1.362;

// Theme.animFast and Theme.animMed.
pub const ANIM_FAST: Duration = Duration::from_millis(130);
pub const ANIM_MED: Duration = Duration::from_millis(220);
// UTextField's caret: Qt's cursorFlashTime of 1000 ms, half on and half off.
pub const CARET_BLINK: Duration = Duration::from_millis(500);

/// An easing curve over 0..1, as QML's easing.type.
pub type Ease = fn(f32) -> f32;
/// Easing.Linear, the default of a NumberAnimation and a ColorAnimation.
pub const LINEAR: Ease = linear;
/// Easing.OutCubic: MiniSwitch's knob.
pub const OUT_CUBIC: Ease = out_cubic;
/// Easing.OutBack with overshoot 1.2: USwitch's knob.
pub const SWITCH_EASE: Ease = out_back_12;
/// Easing.OutBack with Qt's default overshoot.
pub const OUT_BACK: Ease = out_back_qt;

fn linear(t: f32) -> f32 {
    t
}

fn out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// Qt's easeOutBack: overshoots the end by an amount set by `s`, then settles.
pub fn out_back(t: f32, s: f32) -> f32 {
    let t = t - 1.;
    t * t * ((s + 1.) * t + s) + 1.
}

fn out_back_12(t: f32) -> f32 {
    out_back(t, 1.2)
}

fn out_back_qt(t: f32) -> f32 {
    out_back(t, 1.70158)
}

pub const CHROME_TOP: f32 = 44.;
pub const RAIL_WIDTH: f32 = 76.;
pub const INSPECTOR_W: f32 = 300.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighter_matches_qt() {
        let hex = |c: Rgba| [c.r, c.g, c.b].iter().fold(0, |n, x| n << 8 | (x * 255.).round() as u32);
        assert_eq!(hex(lighter(0x808080, 1.5)), 0xC0C0C0);
        assert_eq!(hex(lighter(0xFFFFFF, 1.12)), 0xFFFFFF);
        // Qt.lighter("#433D8B", 1.12), the tonal button hover.
        assert_eq!(hex(lighter(TERTIARY, 1.12)), TERTIARY_LIGHTER);
        assert_eq!(hex(lighter(ACCENT, 1.12)), ACCENT_LIGHTER);
        assert_eq!(hex(lighter(DANGER, 1.12)), DANGER_LIGHTER);
    }

    #[test]
    fn easings_start_at_zero_and_end_at_one() {
        for ease in [LINEAR, OUT_CUBIC, SWITCH_EASE] {
            assert!(ease(0.).abs() < 1e-6);
            assert!((ease(1.) - 1.).abs() < 1e-6);
        }
        assert!((OUT_CUBIC(0.5) - 0.875).abs() < 1e-6);
        // OutBack passes the end before it settles; that is the knob's bounce.
        let peak = (1..100).map(|i| SWITCH_EASE(i as f32 / 100.)).fold(0f32, f32::max);
        assert!(peak > 1.01 && peak < 1.1, "{peak}");
    }
}
