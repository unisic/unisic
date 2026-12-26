//! Its own process, so PATH can lose ffmpeg without the other tests noticing.

use image::{Rgba, RgbaImage};
use page_edit::editor::ops;

#[test]
fn a_gif_is_ffmpegs_and_refused_without_it() {
    let dir = std::env::temp_dir().join(format!("unisic-editor-gif-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let image = RgbaImage::from_fn(16, 8, |x, _| Rgba([x as u8 * 16, 100, 200, 255]));
    if unisic_after::save::ffmpeg_available() {
        ops::save(&image, &dir.join("a.gif"), None).unwrap();
        assert!(
            std::fs::read(dir.join("a.gif"))
                .unwrap()
                .starts_with(b"GIF8")
        );
    }
    // SAFETY: the only test in this binary.
    unsafe { std::env::set_var("PATH", "") };
    let err = ops::save(&image, &dir.join("b.gif"), None).unwrap_err();
    assert_eq!(
        (err.kind(), err.to_string().as_str()),
        (std::io::ErrorKind::Unsupported, "GIF needs ffmpeg")
    );
    assert!(!dir.join("b.gif").exists());
    // Other formats need no program.
    ops::save(&image, &dir.join("b.png"), None).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
