// The tokens of unisic-kit qml/Theme.qml, named after the QML tokens. Every UI colour
// comes from here. A token of the palette is a number that names it, not a colour:
// `rgb`, `alpha` and `lighter` of this module give its colour in the theme in use,
// so a page takes `rgb` from here and not from gpui. (gpui's `rgb` reads a token as
// its colour in the "unisic" theme, whatever the theme.)
#![allow(dead_code)]

use gpui::{Background, Fill, Hsla, Rgba};
use std::{
    sync::{
        RwLock,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};
use unisic_settings::themes::{self, Palette, TOKENS, Token};

// Three more than the palette: the hovers below, which are lighter shades of it.
const SLOTS: usize = TOKENS + 3;

// The theme in use, 0xAARRGGBB by slot; "unisic" until `apply`. Statics and not a
// gpui global, because the tokens are read where there is no context at hand.
static COLORS: [AtomicU32; SLOTS] = [
    AtomicU32::new(0xFF17153B),
    AtomicU32::new(0xFF2E236C),
    AtomicU32::new(0xFF433D8B),
    AtomicU32::new(0xFFC8ACD6),
    AtomicU32::new(0xFF100E2C),
    AtomicU32::new(0xFF0B0921),
    AtomicU32::new(0xFF1E1B4A),
    AtomicU32::new(0xFF252158),
    AtomicU32::new(0xFF1B1845),
    AtomicU32::new(0xFF221F52),
    AtomicU32::new(0xFF2C2766),
    AtomicU32::new(0x1FF3F0FA),
    AtomicU32::new(0x12FFFFFF),
    AtomicU32::new(0x73000000),
    AtomicU32::new(0xFFF3F0FA),
    AtomicU32::new(0xFF1B1834),
    AtomicU32::new(0xFF7BD88F),
    AtomicU32::new(0xFFFF6B81),
    AtomicU32::new(0xFF2B0E14),
    AtomicU32::new(0xD9000000),
    AtomicU32::new(0xFFFFFFFF),
    AtomicU32::new(0xFFFFFFFF),
    AtomicU32::new(0xFFDDD6EC),
    AtomicU32::new(0xFF000000),
    AtomicU32::new(0xFFFFFFFF),
    AtomicU32::new(0x73000000),
    AtomicU32::new(0xFF3FB950),
    AtomicU32::new(0xFF58A6FF),
    AtomicU32::new(0xFFA371F7),
    AtomicU32::new(0xFFD29922),
    AtomicU32::new(0xFFF85149),
    AtomicU32::new(0xC7000000),
    AtomicU32::new(0xFFFFFFFF),
    AtomicU32::new(0xFFFF4D4D),
    AtomicU32::new(0x8C000000),
    AtomicU32::new(0x8C000000),
    AtomicU32::new(0xFFC8ACD6),
    AtomicU32::new(0xB0000000),
    AtomicU32::new(0xFFFFFFFF),
    AtomicU32::new(0xFFC8ACD6),
    AtomicU32::new(0xFF4FC3F7),
    AtomicU32::new(0xFF5AD17A),
    AtomicU32::new(0xFFFFB020),
    AtomicU32::new(0xFFFF4D4D),
    AtomicU32::new(0xFFE0C1F0),
    AtomicU32::new(0xFF4B449C),
    AtomicU32::new(0xFFFF8A9B),
];
static IS_DARK: AtomicBool = AtomicBool::new(true);
// The opacity of a window's ground as f32 bits: below 1 while the glass is on.
static GROUND: AtomicU32 = AtomicU32::new(0x3F80_0000);
// Whether the glass blurs what is behind it.
static BLUR: AtomicBool = AtomicBool::new(true);
// Whether the glass is Liquid Glass: see-through cards with a bright rim.
static LIQUID: AtomicBool = AtomicBool::new(false);
// The theme's swatches; empty until `apply`, which reads as the default.
static SWATCH_LIST: RwLock<Vec<u32>> = RwLock::new(Vec::new());

/// Puts `palette` behind the tokens. The caller repaints the windows.
pub fn apply(palette: &Palette) {
    for (slot, c) in COLORS.iter().zip(palette.colors) {
        slot.store(c, Relaxed);
    }
    // Qt.lighter(x, 1.12): the hover of filled, tonal and danger buttons and of Link.
    for (i, t) in [Token::Accent, Token::Tertiary, Token::Danger].into_iter().enumerate() {
        COLORS[TOKENS + i].store(themes::lighter(palette.get(t), 1.12), Relaxed);
    }
    IS_DARK.store(palette.is_dark, Relaxed);
    if let Ok(mut list) = SWATCH_LIST.write() {
        list.clone_from(&palette.swatches);
    }
}

/// Theme.swatches: the editor's stroke colours in the theme in use, 0xRRGGBB, never empty.
pub fn swatches() -> Vec<u32> {
    let list = SWATCH_LIST.read().map(|l| l.clone()).unwrap_or_default();
    if list.is_empty() { themes::SWATCHES.to_vec() } else { list }
}

/// Puts the windows behind glass, their grounds at the opacity given, blurred behind or
/// not and Liquid Glass or not, or takes them out with None. The caller repaints the windows.
pub fn set_glass(glass: Option<(f32, bool, bool)>) {
    // Liquid Glass keeps the content opaque, as macOS does: only the rail is glass.
    GROUND.store(glass.map_or(1., |(g, _, liquid)| if liquid { 1. } else { g.min(0.99) }).to_bits(), Relaxed);
    BLUR.store(glass.is_none_or(|(_, b, _)| b), Relaxed);
    LIQUID.store(glass.is_some_and(|(.., l)| l), Relaxed);
}

pub fn liquid() -> bool {
    LIQUID.load(Relaxed)
}

/// Whether Liquid Glass's rail is see-through; it is solid where nothing can blur behind it.
pub fn glass_rail() -> bool {
    liquid() && blur()
}

pub fn blur() -> bool {
    BLUR.load(Relaxed)
}

/// Whether the content is see-through. Liquid Glass's window is, its content is not.
pub fn glass() -> bool {
    f32::from_bits(GROUND.load(Relaxed)) < 1.
}

/// How much of a window's ground stays with the Frosted glass preset: COSMIC's Medium
/// strength, a soft pane text reads well on.
pub const FROSTED_GROUND: f32 = 0.76;
/// The Liquid Glass preset's, under the rail only: the content stays opaque, as in
/// macOS's own windows.
/// Windows' acrylic has a tint of its own, which hid the glass at 0.72.
pub const LIQUID_GROUND: f32 = if cfg!(windows) { 0.5 } else { 0.72 };

/// The ground of the main window: under Liquid Glass see-through for the rail, which the
/// content paints over.
pub fn root(c: u32) -> Rgba {
    if glass_rail() { alpha(c, LIQUID_GROUND) } else { ground(c) }
}

/// The token `c` as a window's ground (the root, its rails and bars): see-through with
/// the glass on, opaque otherwise. Cards take `card_fill`, controls `control_fill`.
pub fn ground(c: u32) -> Rgba {
    alpha(c, f32::from_bits(GROUND.load(Relaxed)))
}

/// The token `c` as a bar or rail on a window's ground: with the glass on, a light tint
/// over that ground, which a second `ground` would double into a dark pane.
pub fn bar(c: u32) -> Rgba {
    if glass() { alpha(c, 0.15) } else { rgb(c) }
}

// `c` letting through `share` of what the ground lets through.
fn thinned(c: Rgba, share: f32) -> Rgba {
    Rgba { a: c.a * (1. - (1. - f32::from_bits(GROUND.load(Relaxed))) * share), ..c }
}

/// A card's fill `c` on the ground: see-through a little less than the ground, so a
/// low Custom opacity does not leave solid cards on a clear window.
///
/// On Windows a dark theme's card is a lighter pane, as the system's own are: over the
/// acrylic, which evens out what is behind, a second dark layer reads as a hole.
pub fn card_fill(c: Rgba) -> Rgba {
    if cfg!(windows) && glass() && is_dark() {
        return Rgba { r: c.r + (1. - c.r) * 0.14, g: c.g + (1. - c.g) * 0.14, b: c.b + (1. - c.b) * 0.14, a: c.a * 0.45 };
    }
    thinned(c, 0.7)
}

/// A control's fill `c` (a button, a switch, a field): it takes the glass at a little
/// over half its strength, so it still stands out from a card.
pub fn control_fill(c: Rgba) -> Rgba {
    thinned(c, 0.55)
}

/// A card's border `c`, or Liquid Glass's faint light edge in its place.
pub fn rim(c: impl Into<Rgba>) -> Rgba {
    if LIQUID.load(Relaxed) { fixed(0xFFFFFF, if is_dark() { 0.08 } else { 0.6 }) } else { c.into() }
}

/// Theme.isDark: whether the theme in use is a dark one.
pub fn is_dark() -> bool {
    IS_DARK.load(Relaxed)
}

// The slot goes in the top byte, which a plain 0xRRGGBB leaves zero; the rest is
// the colour in "unisic", so the number still reads as a colour.
const fn slot(i: usize, unisic: u32) -> u32 {
    (i as u32 + 1) << 24 | unisic
}

const fn token(t: Token, unisic: u32) -> u32 {
    slot(t as usize, unisic)
}

// A token's colour in the theme in use, or `c` itself when it is a plain colour.
fn resolve(c: u32) -> Rgba {
    let c = match c >> 24 {
        0 => 0xFF00_0000 | c,
        i => COLORS[i as usize - 1].load(Relaxed),
    };
    argb(c)
}

fn argb(c: u32) -> Rgba {
    let [a, r, g, b] = c.to_be_bytes().map(|x| x as f32 / 255.);
    Rgba { r, g, b, a }
}

/// The WCAG contrast ratio of two opaque colours.
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let lum = |c: Rgba| {
        let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    };
    let (a, b) = (lum(a) + 0.05, lum(b) + 0.05);
    a.max(b) / a.min(b)
}

fn legible_of(ink: Rgba, text: Rgba, ground: Rgba, tint: f32) -> Rgba {
    let over = |i: f32, g: f32| g + (i - g) * tint;
    let ground = Rgba { r: over(ink.r, ground.r), g: over(ink.g, ground.g), b: over(ink.b, ground.b), a: 1. };
    if contrast(ink, ground) >= 4.5 { ink } else { text }
}

/// `ink` for small text on `ground` tinted with it at `tint`; TEXT_PRIMARY in a theme
/// whose `ink` would not read there (a chip in `danger` on a light or a muted theme).
pub fn legible(ink: u32, ground: u32, tint: f32) -> Rgba {
    legible_of(rgb(ink), rgb(TEXT_PRIMARY), rgb(ground), tint)
}

const fn tray_ink_on(dark: bool) -> u32 {
    if dark { TRAY_ON_DARK } else { TRAY_ON_LIGHT }
}

/// The bundled tray icons' tint on a Settings tile: by the theme in use, since the tile is
/// drawn in it, not by the desktop's scheme as the tray itself is.
pub fn tray_ink() -> Rgba {
    rgb(tray_ink_on(is_dark()))
}

pub const PRIMARY: u32 = token(Token::Primary, 0x17153B);
pub const SECONDARY: u32 = token(Token::Secondary, 0x2E236C);
pub const TERTIARY: u32 = token(Token::Tertiary, 0x433D8B);
pub const ACCENT: u32 = token(Token::Accent, 0xC8ACD6);
pub const BACKGROUND: u32 = token(Token::Background, 0x100E2C);
pub const BACKGROUND_DEEP: u32 = token(Token::BackgroundDeep, 0x0B0921);
pub const SURFACE: u32 = token(Token::Surface, 0x1E1B4A);
pub const SURFACE_TOP: u32 = token(Token::SurfaceTop, 0x252158);
pub const SURFACE_BOTTOM: u32 = token(Token::SurfaceBottom, 0x1B1845);
pub const SURFACE_HI: u32 = token(Token::SurfaceHi, 0x221F52);
pub const SURFACE_HI_TOP: u32 = token(Token::SurfaceHiTop, 0x2C2766);
pub const TEXT_PRIMARY: u32 = token(Token::TextPrimary, 0xF3F0FA);
pub const TEXT_ON_ACCENT: u32 = token(Token::TextOnAccent, 0x1B1834);
pub const SUCCESS: u32 = token(Token::Success, 0x7BD88F);
pub const DANGER: u32 = token(Token::Danger, 0xFF6B81);
pub const DANGER_TEXT: u32 = token(Token::DangerText, 0x2B0E14);
pub const THUMB_TOP: u32 = token(Token::ThumbTop, 0xFFFFFF);
pub const THUMB_BOTTOM: u32 = token(Token::ThumbBottom, 0xDDD6EC);
pub const MEDIA_BASE: u32 = token(Token::MediaBase, 0x000000);
pub const MEDIA_TEXT: u32 = token(Token::MediaText, 0xFFFFFF);
pub const REC_BADGE_TEXT: u32 = token(Token::RecBadgeText, 0xFFFFFF);
pub const REC_DOT: u32 = token(Token::RecDot, 0xFF4D4D);
pub const MODE_SHOT: u32 = token(Token::ModeShot, 0xC8ACD6);
pub const MODE_MEASURE: u32 = token(Token::ModeMeasure, 0x4FC3F7);
pub const MODE_OCR: u32 = token(Token::ModeOcr, 0x5AD17A);
pub const MODE_GIF: u32 = token(Token::ModeGif, 0xFFB020);
pub const MODE_VIDEO: u32 = token(Token::ModeVideo, 0xFF4D4D);
// Not Theme.qml: AppContext::trayContrastColor, the bundled tray icons' tint on a dark or light desktop.
pub const TRAY_ON_DARK: u32 = 0xECECEC;
pub const TRAY_ON_LIGHT: u32 = 0x2B2B2B;
// Name the skeleton used before the port.
pub const TEXT: u32 = TEXT_PRIMARY;

/// The colour `c`, a token or a plain 0xRRGGBB, opaque.
pub fn rgb(c: u32) -> Rgba {
    Rgba { a: 1., ..resolve(c) }
}

/// The colour `c` of the theme in use as a plain 0xRRGGBB, for pixels drawn by hand.
pub fn rgb24(c: u32) -> u32 {
    let c = resolve(c);
    let byte = |v: f32| (v * 255.).round() as u32;
    byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b)
}

/// Theme.alpha(c, a): the colour `c` at opacity `a`.
pub fn alpha(c: u32, a: f32) -> Rgba {
    Rgba { a, ..resolve(c) }
}

// `alpha` for the colours no theme changes, which can be constants.
const fn fixed(c: u32, a: f32) -> Rgba {
    Rgba {
        r: ((c >> 16) & 0xFF) as f32 / 255.,
        g: ((c >> 8) & 0xFF) as f32 / 255.,
        b: (c & 0xFF) as f32 / 255.,
        a,
    }
}

/// Qt.lighter(c, f): HSV value times `f`, any overflow past white taken off the saturation.
pub fn lighter(c: u32, f: f32) -> Rgba {
    let Rgba { r, g, b, .. } = resolve(c);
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

/// A token at a share of its opacity: a themed colour that is not opaque. Goes
/// wherever gpui takes a colour; `.rgba()` where an `Rgba` is asked for by name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint(u32, f32);

impl Tint {
    pub fn rgba(self) -> Rgba {
        let c = resolve(self.0);
        Rgba { a: c.a * self.1, ..c }
    }
}

impl From<Tint> for Rgba {
    fn from(t: Tint) -> Self {
        t.rgba()
    }
}

impl From<Tint> for Hsla {
    fn from(t: Tint) -> Self {
        t.rgba().into()
    }
}

impl From<Tint> for Fill {
    fn from(t: Tint) -> Self {
        t.rgba().into()
    }
}

impl From<Tint> for Background {
    fn from(t: Tint) -> Self {
        t.rgba().into()
    }
}

pub const DIVIDER: Tint = Tint(token(Token::Divider, 0xF3F0FA), 1.);
pub const EDGE_LIGHT: Tint = Tint(token(Token::EdgeLight, 0xFFFFFF), 1.);
pub const SHADOW: Tint = Tint(token(Token::Shadow, 0x000000), 1.);
pub const TOOLTIP_BG: Tint = Tint(token(Token::TooltipBg, 0x000000), 1.);
pub const TOOLTIP_TEXT: u32 = token(Token::TooltipText, 0xFFFFFF);
pub const TEXT_SECONDARY: Tint = Tint(TEXT_PRIMARY, 0.62);
pub const TEXT_TERTIARY: Tint = Tint(TEXT_PRIMARY, 0.40);
pub const MODAL_SCRIM: Tint = Tint(token(Token::ModalScrim, 0x000000), 1.);
pub const REC_BADGE_BG: Tint = Tint(token(Token::RecBadgeBg, 0x000000), 1.);
pub const RECORD_FRAME_CONTRAST: Tint = Tint(token(Token::RecordFrameContrast, 0x000000), 1.);
pub const COUNTDOWN_BG: Tint = Tint(token(Token::CountdownBg, 0x000000), 1.);
pub const COUNTDOWN_NUMBER: u32 = token(Token::CountdownNumber, 0xC8ACD6);
pub const KEYSTROKE_BG: Tint = Tint(token(Token::KeystrokeBg, 0x000000), 1.);
pub const KEYSTROKE_TEXT: Tint = Tint(token(Token::KeystrokeText, 0xFFFFFF), 1.);

// Qt.lighter(x, 1.12): the hover of filled, tonal and danger buttons and of Link.
pub const ACCENT_LIGHTER: u32 = slot(TOKENS, 0xE0C1F0);
pub const TERTIARY_LIGHTER: u32 = slot(TOKENS + 1, 0x4B449C);
pub const DANGER_LIGHTER: u32 = slot(TOKENS + 2, 0xFF8A9B);

// Theme.releaseNew and the rest, the release note categories.
pub const RELEASE_NEW: u32 = token(Token::ReleaseNew, 0x3FB950);
pub const RELEASE_FIXED: u32 = token(Token::ReleaseFixed, 0x58A6FF);
pub const RELEASE_IMPROVED: u32 = token(Token::ReleaseImproved, 0xA371F7);
pub const RELEASE_CHANGED: u32 = token(Token::ReleaseChanged, 0xD29922);
pub const RELEASE_REMOVED: u32 = token(Token::ReleaseRemoved, 0xF85149);

// Tints the Settings page names by their alpha.
pub const ACCENT_10: Tint = Tint(ACCENT, 0.10);
pub const ACCENT_12: Tint = Tint(ACCENT, 0.12);
pub const ACCENT_14: Tint = Tint(ACCENT, 0.14);
pub const ACCENT_16: Tint = Tint(ACCENT, 0.16);
pub const ACCENT_18: Tint = Tint(ACCENT, 0.18);
pub const ACCENT_32: Tint = Tint(ACCENT, 0.32);
pub const ACCENT_45: Tint = Tint(ACCENT, 0.45);
pub const ACCENT_55: Tint = Tint(ACCENT, 0.55);
pub const ACCENT_FULL: Tint = Tint(ACCENT, 1.);
pub const TEXT_25: Tint = Tint(TEXT_PRIMARY, 0.25);
pub const TEXT_65: Tint = Tint(TEXT_PRIMARY, 0.65);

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
// (IBM Plex Sans) is not installed here, so name the KDE default directly. macOS has
// no Noto Sans: there it is the system font, as Qt's.
#[cfg(not(target_os = "macos"))]
pub const FONT_FAMILY: &str = "Noto Sans";
#[cfg(not(target_os = "macos"))]
pub const FONT_MONO: &str = "Noto Sans Mono";
#[cfg(target_os = "macos")]
pub const FONT_FAMILY: &str = ".SystemUIFont";
#[cfg(target_os = "macos")]
pub const FONT_MONO: &str = "Menlo";
// Qt's line box is the font's ascent + descent (1.362 em for Noto Sans);
// gpui's default of 1.618 would make every text row taller than the QML one.
pub const LINE_HEIGHT: f32 = 1.362;

// Theme.animFast and Theme.animMed.
pub const ANIM_FAST: Duration = Duration::from_millis(130);
pub const ANIM_MED: Duration = Duration::from_millis(220);
// Arc's smooth spring (motion's bounce 0, visualDuration 0.3 s) has come to rest by then.
pub const ANIM_SPRING: Duration = Duration::from_millis(500);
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

/// Arc's smooth spring over ANIM_SPRING: critically damped, ω = 2π / (0.3 s × 1.2),
/// scaled so it lands on 1 exactly.
pub const SPRING_SMOOTH: Ease = spring_smooth;

fn spring_smooth(t: f32) -> f32 {
    let w = 2. * std::f32::consts::PI / (0.3 * 1.2) * ANIM_SPRING.as_secs_f32();
    let at = |t: f32| 1. - (1. + w * t) * (-w * t).exp();
    at(t) / at(1.)
}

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

    // Arc's smooth spring: from 0 to exactly 1, never past it, most of the way by mid-run.
    #[test]
    fn the_smooth_spring_lands_without_overshoot() {
        assert_eq!(SPRING_SMOOTH(0.), 0.);
        assert!((SPRING_SMOOTH(1.) - 1.).abs() < 1e-6);
        let steps: Vec<f32> = (0..=50).map(|i| SPRING_SMOOTH(i as f32 / 50.)).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0] && w[1] <= 1. + 1e-6));
        assert!(SPRING_SMOOTH(0.5) > 0.9);
    }

    // 0xAARRGGBB, since two ways to the same colour differ in the last float bit.
    fn hex(c: Rgba) -> u32 {
        [c.a, c.r, c.g, c.b].iter().fold(0, |n, x| n << 8 | (x * 255.).round() as u32)
    }

    // One test for everything that reads a token, since the theme in use is shared
    // by the whole process and tests run side by side.
    #[test]
    fn tokens_follow_the_theme_in_use() {
        assert_eq!(hex(lighter(0x808080, 1.5)), 0xFFC0C0C0);
        assert_eq!(hex(lighter(0xFFFFFF, 1.12)), 0xFFFFFFFF);
        let system = themes::System::default();
        let unisic = themes::palette("unisic", &system);
        // The table the tokens start from is the "unisic" theme.
        for (slot, c) in COLORS.iter().zip(unisic.colors) {
            assert_eq!(slot.load(Relaxed), c);
        }
        // Qt.lighter(x, 1.12) of the tonal, filled and danger buttons.
        assert_eq!(hex(lighter(TERTIARY, 1.12)), 0xFF4B449C);
        assert_eq!(hex(lighter(ACCENT, 1.12)), hex(rgb(ACCENT_LIGHTER)));
        assert_eq!(hex(lighter(DANGER, 1.12)), hex(rgb(DANGER_LIGHTER)));
        // A token reads as its "unisic" colour to gpui's rgb, and a plain colour stays itself.
        assert_eq!(gpui::rgb(ACCENT), rgb(ACCENT));
        assert_eq!(rgb(0xC8ACD6), gpui::rgb(0xC8ACD6));
        assert_eq!(hex(DIVIDER.rgba()), 0x1FF3F0FA);

        apply(&themes::palette("light", &system));
        assert!(!is_dark());
        assert_eq!(hex(rgb(ACCENT)), 0xFF4C6EF5);
        assert_eq!(hex(rgb(swatches()[4])), 0xFFC8ACD6);
        assert_eq!(hex(alpha(TEXT_PRIMARY, 0.5)), 0x801B1B1F);
        assert_eq!(hex(TEXT_SECONDARY.rgba()), 0x9E1B1B1F);
        assert_eq!(hex(SHADOW.rgba()), 0x29000000);
        assert_eq!(hex(rgb(ACCENT_LIGHTER)), hex(lighter(ACCENT, 1.12)));
        assert_eq!((hex(rgb(RELEASE_NEW)), hex(rgb(MODE_SHOT)), hex(REC_BADGE_BG.rgba())), (0xFF1A7F37, 0xFF4C6EF5, 0xC7000000));
        apply(&themes::Palette { swatches: vec![0x123456], ..unisic.clone() });
        assert_eq!(swatches(), [0x123456]);
        apply(&unisic);
        assert!(is_dark());
        assert_eq!(hex(rgb(ACCENT_LIGHTER)), 0xFFE0C1F0);
        assert_eq!(swatches(), themes::SWATCHES);
    }

    #[test]
    fn chips_and_tray_tiles_read_in_every_theme() {
        use Token::*;
        let system = themes::System::default();
        for (id, _) in themes::list() {
            let p = themes::palette(&id, &system);
            let c = |t: Token| Rgba { a: 1., ..argb(p.get(t)) };
            let ground = c(Surface);
            let ink = legible_of(c(Danger), c(TextPrimary), ground, 0.18);
            let tinted = legible_of(ink, ink, ground, 0.18);
            let over = |i: f32, g: f32| g + (i - g) * 0.18;
            let d = c(Danger);
            let chip = Rgba { r: over(d.r, ground.r), g: over(d.g, ground.g), b: over(d.b, ground.b), a: 1. };
            assert_eq!(tinted, ink);
            assert!(contrast(ink, chip) >= 4.5, "{id}: chip text {}", contrast(ink, chip));
            let tile = contrast(rgb(tray_ink_on(p.is_dark)), c(SurfaceHi));
            assert!(tile >= 4.5, "{id}: tray tile {tile}");
        }
    }

    // Hover is a change of colour, nothing else.
    #[test]
    fn no_hover_underlines() {
        fn walk(dir: &std::path::Path, bad: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, bad);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let s = std::fs::read_to_string(&p).unwrap();
                    if s.lines().any(|l| l.contains("hover") && l.contains(concat!(".under", "line()"))) {
                        bad.push(p.display().to_string());
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut bad = Vec::new();
        walk(&root.join("crates"), &mut bad);
        walk(&root.join("src"), &mut bad);
        assert!(bad.is_empty(), "{bad:?}");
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

    // gpui's `rgb` imported by name shadows this module's, and every token then paints
    // in "unisic" whatever the theme: it came back through a merge once.
    #[test]
    fn no_file_imports_gpuis_rgb() {
        fn walk(dir: &std::path::Path, bad: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, bad);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let s = std::fs::read_to_string(&p).unwrap();
                    let imports = s.split("use gpui::{").skip(1).filter_map(|b| b.split('}').next());
                    if imports.flat_map(|b| b.split(',')).any(|name| name.trim() == "rgb") {
                        bad.push(p.display().to_string());
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut bad = Vec::new();
        walk(&root.join("crates"), &mut bad);
        walk(&root.join("src"), &mut bad);
        assert!(bad.is_empty(), "use unisic_kit::theme::rgb instead: {bad:?}");
    }
}
