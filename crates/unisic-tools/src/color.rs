//! The custom colour popup's arithmetic and the recent colours (recentList, addRecent).

use std::sync::Mutex;
use unisic_annotate::Color;

/// Newest first, six at most.
// shortcut: kept for this run only, shared by the overlay and the editor; the original
// saves them as editor/recentColors, which needs the settings store this port lacks.
static RECENT: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub fn recent() -> Vec<u32> {
    RECENT.lock().map(|r| r.clone()).unwrap_or_default()
}

pub fn remember([r, g, b, _]: Color) {
    let c = u32::from_be_bytes([0, r, g, b]);
    if let Ok(mut list) = RECENT.lock() {
        list.retain(|&x| x != c);
        list.insert(0, c);
        list.truncate(6);
    }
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
    fn recent_colours_are_six_newest_first_without_repeats() {
        for c in [1u8, 2, 3, 4, 5, 6, 7, 3] {
            remember([0, 0, c, 255]);
        }
        assert_eq!(recent(), [3, 7, 6, 5, 4, 2]);
    }
}
