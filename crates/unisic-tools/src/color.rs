//! The custom colour popup's arithmetic and the recent colours (recentList, addRecent).

use std::sync::Mutex;
use unisic_annotate::Color;

/// Newest first, six at most. Shared by the overlay and the editor; `memory` loads it from
/// recentColors and writes it back.
static RECENT: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub fn recent() -> Vec<u32> {
    RECENT.lock().map(|r| r.clone()).unwrap_or_default()
}

pub fn set_recent(mut list: Vec<u32>) {
    list.truncate(6);
    if let Ok(mut r) = RECENT.lock() {
        *r = list;
    }
}

pub fn remember([r, g, b, _]: Color) {
    let c = u32::from_be_bytes([0, r, g, b]);
    if let Ok(mut list) = RECENT.lock() {
        list.retain(|&x| x != c);
        list.insert(0, c);
        list.truncate(6);
    }
}

/// What the popup's hex field takes: `RGB`, `RRGGBB` or `AARRGGBB`, the `#` optional.
pub fn parse_hex(s: &str) -> Option<Color> {
    let s = s.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    let [a, r, g, b] = v.to_be_bytes();
    match s.len() {
        3 => Some([(v >> 8 & 15) as u8 * 17, (v >> 4 & 15) as u8 * 17, (v & 15) as u8 * 17, 255]),
        6 => Some([r, g, b, 255]),
        8 => Some([r, g, b, a]),
        _ => None,
    }
}

/// A colour as Qt's toString writes it: `#rrggbb`, or `#aarrggbb` when it is not opaque.
pub fn to_hex([r, g, b, a]: Color) -> String {
    if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{a:02x}{r:02x}{g:02x}{b:02x}") }
}

/// The recent colours the bar shows: those that are not a palette swatch already.
pub fn shown_recent(recent: &[u32], swatches: &[u32]) -> Vec<u32> {
    recent.iter().copied().filter(|c| !swatches.contains(c)).collect()
}

/// Hue in degrees, saturation and value 0 to 1.
pub fn to_hsv([r, g, b, _]: Color) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|c| c as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        60. * ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        60. * ((b - r) / d + 2.)
    } else {
        60. * ((r - g) / d + 4.)
    };
    [h, if max == 0. { 0. } else { d / max }, max]
}

pub fn from_hsv([h, s, v]: [f32; 3]) -> Color {
    let f = |n: f32| {
        let k = (n + h / 60.).rem_euclid(6.);
        ((v - v * s * k.min(4. - k).clamp(0., 1.)) * 255.).round() as u8
    };
    [f(5.), f(3.), f(1.), 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips() {
        assert_eq!(to_hsv([255, 0, 0, 255]), [0., 1., 1.]);
        assert_eq!(from_hsv([120., 1., 1.]), [0, 255, 0, 255]);
        assert_eq!(from_hsv([0., 0., 0.5]), [128, 128, 128, 255]);
        for c in [[0xFF, 0x47, 0x57, 255], [0x1E, 0x90, 0xFF, 255], [0x17, 0x15, 0x3B, 255], [0, 0, 0, 255], [255; 4]] {
            assert_eq!(from_hsv(to_hsv(c)), c);
        }
    }

    #[test]
    fn hex_parses_the_three_forms() {
        assert_eq!(parse_hex("#f80"), Some([0xFF, 0x88, 0x00, 255]));
        assert_eq!(parse_hex("12abCD"), Some([0x12, 0xAB, 0xCD, 255]));
        assert_eq!(parse_hex(" #66C8ACD6 "), Some([0xC8, 0xAC, 0xD6, 0x66]));
        for bad in ["", "#", "#12", "#1234", "#12345", "#1234567", "#12345g", "+12345", "#123456789"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        assert_eq!(to_hex([0xC8, 0xAC, 0xD6, 0x66]), "#66c8acd6");
        assert_eq!(parse_hex(&to_hex([1, 2, 3, 255])), Some([1, 2, 3, 255]));
    }

    #[test]
    fn a_recent_colour_that_is_a_swatch_is_not_shown() {
        assert_eq!(shown_recent(&[0x123456, 0xFF4757, 0xABCDEF], &[0xFF4757, 0xFFFFFF]), [0x123456, 0xABCDEF]);
    }

    #[test]
    fn recent_colours_are_six_newest_first_without_repeats() {
        let _lists = crate::shared_lists();
        for c in [1u8, 2, 3, 4, 5, 6, 7, 3] {
            remember([0, 0, c, 255]);
        }
        assert_eq!(recent(), [3, 7, 6, 5, 4, 2]);
    }
}
