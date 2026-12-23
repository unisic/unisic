// The recording watermark (GifRecorder::stampReplayWatermark and buildReplayStamp): drawn
// once into a frame-sized canvas by the code behind the Settings preview, cropped to
// what it covers, and blended by the recorder into every frame of every output.

use gpui::App;
use page_settings::watermark::{self, Mark};
use resvg::tiny_skia::Pixmap;
use std::{
    path::Path,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};
use unisic_kit::settings;
use unisic_record::{Stamp, overlay::Sprite};

#[derive(Clone, Default, PartialEq)]
struct Config {
    enabled: bool,
    text: String,
    logo: Option<String>,
    color: String,
    font: String,
    opacity: i32,
    position: String,
    scale: i32,
    /// The game being played, for %game%.
    game: String,
}

static CONFIG: Mutex<Option<Config>> = Mutex::new(None);
static VERSION: LazyLock<Arc<AtomicU64>> = LazyLock::new(Default::default);

fn store(change: impl FnOnce(&mut Config)) {
    let mut config = CONFIG.lock().unwrap();
    let mut next = config.clone().unwrap_or_default();
    change(&mut next);
    if config.as_ref() != Some(&next) {
        *config = Some(next);
        VERSION.fetch_add(1, Relaxed);
    }
}

/// Takes the shared watermark settings (replayWatermarkEnabled turns it on for recordings);
/// a running recording draws its mark again when they changed.
pub fn refresh(cx: &App) {
    let game = CONFIG.lock().unwrap().as_ref().map(|c| c.game.clone()).unwrap_or_default();
    let next = Config {
        enabled: settings::flag(cx, "replayWatermarkEnabled"),
        text: settings::text(cx, "watermarkText"),
        logo: (settings::text(cx, "watermarkType") == "image").then(|| settings::text(cx, "watermarkImagePath")),
        color: settings::text(cx, "watermarkColor"),
        font: settings::text(cx, "watermarkFont"),
        opacity: settings::int(cx, "watermarkOpacity").clamp(10, 100),
        position: settings::text(cx, "watermarkPosition"),
        scale: settings::int(cx, "watermarkScale").clamp(10, 400),
        game,
    };
    store(|config| *config = next);
}

/// GifRecorder::setReplayGame: with a manual start the game is only found after the first frames.
pub fn set_game(name: &str) {
    store(|config| config.game = name.to_string());
}

pub fn stamp() -> Stamp {
    Stamp { build: Arc::new(build), version: VERSION.clone() }
}

fn build(width: u32, height: u32) -> Option<(Sprite, [i32; 2])> {
    let config = CONFIG.lock().unwrap().clone().filter(|c| c.enabled)?;
    let mut canvas = Pixmap::new(width, height)?;
    // A logo is decoded here, not kept; one that cannot be read falls back to the text.
    let logo = config.logo.as_ref().and_then(|path| watermark::load_logo(Path::new(path)));
    // %date% is the day the stamp is drawn.
    let text = unisic_after::template::expand_stamp(&config.text, &config.game, jiff::Zoned::now().date());
    watermark::stamp(&mut canvas, &Mark { text: &text, logo: logo.as_ref(), color: &config.color, font: &config.font, opacity: config.opacity, position: &config.position, pattern: "single", scale: config.scale });
    let (w, h) = (width as usize, height as usize);
    let data = canvas.data();
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if data[(y * w + x) * 4 + 3] != 0 {
                (left, right, top, bottom) = (left.min(x), right.max(x + 1), top.min(y), y + 1);
            }
        }
    }
    if right <= left {
        return None;
    }
    let mut cropped = Vec::with_capacity((right - left) * (bottom - top) * 4);
    for y in top..bottom {
        cropped.extend_from_slice(&data[(y * w + left) * 4..(y * w + right) * 4]);
    }
    Some((Sprite { width: (right - left) as u32, height: (bottom - top) as u32, data: cropped }, [left as i32, top as i32]))
}

/// The mark is one for the whole process: tests that set it take turns.
#[cfg(test)]
pub static TURN: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_cropped_to_its_corner_and_follows_its_version() {
        let _turn = TURN.lock().unwrap();
        *CONFIG.lock().unwrap() = None;
        assert!(build(640, 360).is_none(), "off by default");
        let before = VERSION.load(Relaxed);
        store(|c| *c = Config { enabled: true, text: "Unisic %game%".into(), logo: Some("/nonexistent.png".into()), color: "#1E90FF".into(), font: String::new(), opacity: 80, position: "bottom-right".into(), scale: 100, game: String::new() });
        set_game("Celeste");
        set_game("Celeste");
        assert_eq!(VERSION.load(Relaxed), before + 2, "an unchanged game draws nothing again");
        // The unreadable logo fell back to the text.
        let (sprite, at) = build(640, 360).expect("a mark");
        assert_eq!(sprite.data.len(), (sprite.width * sprite.height * 4) as usize);
        assert!(at[0] > 320 && at[1] > 180 && sprite.width < 320 && sprite.height < 60, "{at:?} {}x{}", sprite.width, sprite.height);
        assert!(at[0] as u32 + sprite.width <= 640 - 12 && at[1] as u32 + sprite.height <= 360 - 12);
        // In the color set: more blue than red wherever it is not the shadow.
        assert!(sprite.data.chunks(4).any(|p| p[2] > 150 && p[0] < 60));
        // Its opacity is in the pixels: nothing is fully opaque at 80%.
        assert!(sprite.data.chunks(4).all(|p| p[3] <= 205) && sprite.data.chunks(4).any(|p| p[3] > 150));
    }
}
