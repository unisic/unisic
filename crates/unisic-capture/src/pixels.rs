// Raw 32-bit pixel rows, as KWin, wl_shm and GDI hand them over, to straight RGBA.

use crate::Image;

/// Rows of `stride` bytes, four bytes a pixel, to packed straight RGBA, in place.
/// `bgr`: blue comes first in memory. `alpha`: the fourth byte is alpha, not filler.
pub(crate) fn pack(
    mut raw: Vec<u8>,
    width: u32,
    height: u32,
    stride: usize,
    bgr: bool,
    alpha: bool,
    premultiplied: bool,
) -> Result<Image, String> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || stride < w * 4 || raw.len() < stride * h {
        return Err(format!("bad image metadata {width}x{height}, stride {stride}"));
    }
    for y in 0..h {
        for x in 0..w {
            // The write index never passes the read index, so packing in place is safe.
            let (i, o) = (y * stride + x * 4, (y * w + x) * 4);
            let [c0, g, c2, a] = [raw[i], raw[i + 1], raw[i + 2], raw[i + 3]];
            let (r, b) = if bgr { (c2, c0) } else { (c0, c2) };
            let a = if alpha { a } else { 255 };
            let un = |c: u8| {
                if premultiplied && a > 0 { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 } else { c }
            };
            raw[o..o + 4].copy_from_slice(&[un(r), un(g), un(b), a]);
        }
    }
    raw.truncate(w * h * 4);
    Ok(Image::from_raw(width, height, raw).expect("buffer is exactly width * height * 4"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplied_bgra_with_padded_rows() {
        // 2x2, stride 12: two BGRA pixels and 4 bytes of padding per row.
        let raw = vec![
            0, 0, 255, 255, /**/ 0, 64, 0, 128, /**/ 9, 9, 9, 9, //
            255, 0, 0, 255, /**/ 0, 0, 0, 0, /*  */ 9, 9, 9, 9,
        ];
        let image = pack(raw, 2, 2, 12, true, true, true).unwrap();
        assert_eq!(image.as_raw(), &[255, 0, 0, 255, 0, 128, 0, 128, 0, 0, 255, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn filler_byte_becomes_opaque() {
        // RGBX, and BGRX as GDI and wl_shm XRGB8888 give it, whose filler is often 0.
        assert_eq!(pack(vec![1, 2, 3, 0], 1, 1, 4, false, false, false).unwrap().as_raw(), &[1, 2, 3, 255]);
        assert_eq!(pack(vec![1, 2, 3, 0], 1, 1, 4, true, false, false).unwrap().as_raw(), &[3, 2, 1, 255]);
    }

    #[test]
    fn rejects_short_stride_and_short_buffer() {
        assert!(pack(vec![0; 8], 2, 1, 4, true, false, false).is_err());
        assert!(pack(vec![0; 7], 2, 1, 8, true, false, false).is_err());
    }
}
