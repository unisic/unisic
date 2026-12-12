//! The numbers behind the colour popup (UColorPopup): hue, saturation and value, each
//! from 0 to 1 as Qt has them, and the hex text beside them.

/// The colour of `hsv` as 0xRRGGBB.
pub fn rgb_of([h, s, v]: [f32; 3]) -> u32 {
    let part = |n: f32| {
        let k = (n + h * 6.).rem_euclid(6.);
        ((v - v * s * k.min(4. - k).clamp(0., 1.)) * 255.).round() as u32
    };
    part(5.) << 16 | part(3.) << 8 | part(1.)
}

/// Hue, saturation and value of 0xRRGGBB. A grey has no hue: it keeps `hue`, as
/// setColor keeps the popup's.
pub fn hsv_of(rgb: u32, hue: f32) -> [f32; 3] {
    let [r, g, b] = [rgb >> 16, rgb >> 8, rgb].map(|c| (c & 0xFF) as f32 / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d == 0. {
        return [hue, 0., max];
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [h / 6., d / max, max]
}

/// applyHex: "#RGB" or "#RRGGBB", the "#" optional. Anything else is no colour.
pub fn parse(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches('#');
    if !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match t.len() {
        6 => u32::from_str_radix(t, 16).ok(),
        3 => {
            let n = u32::from_str_radix(t, 16).ok()?;
            let (r, g, b) = (n >> 8 & 0xF, n >> 4 & 0xF, n & 0xF);
            Some((r * 17) << 16 | (g * 17) << 8 | b * 17)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_round_trip_and_hex_is_read_as_qt_reads_it() {
        for rgb in [0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6, 0x17153B, 0x000000] {
            assert_eq!(rgb_of(hsv_of(rgb, 0.)), rgb, "{rgb:06X}");
        }
        assert_eq!(hsv_of(0xFFFFFF, 0.4), [0.4, 0., 1.], "white keeps the hue shown");
        assert_eq!(rgb_of([0., 1., 1.]), 0xFF0000);
        assert_eq!(rgb_of([1. / 3., 1., 1.]), 0x00FF00);
        assert_eq!(parse(" 1e90ff "), Some(0x1E90FF));
        assert_eq!(parse("#F0a"), Some(0xFF00AA));
        assert_eq!((parse("#12"), parse("#GGGGGG"), parse("")), (None, None, None));
    }
}
