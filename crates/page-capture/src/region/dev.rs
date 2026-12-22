//! Dev switches next to UNISIC_GPUI_REGION and UNISIC_GPUI_REGION_CANCEL (see dev_hooks):
//!
//! UNISIC_GPUI_REGION_FAKE="WxH[,ms]" puts a generated W x H image in an ordinary window in
//! place of the frozen screens, so a shot of that window holds only our own pixels. The
//! scripted confirm then waits `ms` (3000), and the overlay's cap follows it.
//!
//! UNISIC_GPUI_REGION_DRAW="rect #ff0000 4 10,10 200,120; pen 5,5 40,30; step 60,60; arrow"
//! draws after the scripted selection and before its confirm: per entry a tool id, an
//! optional colour and width, then points in the overlay's logical pixels. An entry with
//! no points only picks the tool. `step` clicks a marker at each point; `step drag` presses
//! on the first point and pulls the marker through the rest. `shift` and `alt` hold that key
//! for the entry's drag; a quoted text at the end of a `text` or `callout` entry is typed
//! into it (\n for a line break, no semicolon) and committed; and `round` makes the spotlights ellipses and `box` the measures size boxes from there on.
//!
//! UNISIC_GPUI_REGION_PLAIN=<path> also saves the confirmed crop without its drawing.

use super::{Session, scale};
use unisic_tools::{Tool, script::parse_draw};
use gpui::Context;
use unisic_capture::{CaptureError, Image, Monitor};

const DEV_FAKE: &str = "UNISIC_GPUI_REGION_FAKE";
pub(super) const DEV_DRAW: &str = "UNISIC_GPUI_REGION_DRAW";
const DEV_PLAIN: &str = "UNISIC_GPUI_REGION_PLAIN";

/// The fake screen's size and how long it stays up.
pub(super) fn fake() -> Option<((u32, u32), u64)> {
    let spec = std::env::var(DEV_FAKE).ok()?;
    let (size, ms) = spec.split_once(',').map_or((spec.as_str(), "3000"), |(s, ms)| (s, ms));
    let (w, h) = size.split_once('x')?;
    Some(((w.trim().parse().ok()?, h.trim().parse().ok()?), ms.trim().parse().ok()?))
}

/// The monitors to select on: every screen frozen, with the pointer when `cursor`, or the
/// fake one.
pub fn freeze(cursor: bool) -> Result<Vec<Monitor>, CaptureError> {
    let Some(((w, h), _)) = fake() else {
        super::ask_active_window();
        return unisic_capture::capture_monitors(cursor);
    };
    // Colour ramps under a 64 px grid: easy to tell apart from any real screen.
    let image = Image::from_fn(w, h, |x, y| {
        let line = x % 64 == 0 || y % 64 == 0;
        let v = |n: u32, of: u32| (40 + n * 160 / of.max(1)) as u8;
        if line { unisic_capture::image::Rgba([235, 235, 245, 255]) } else { unisic_capture::image::Rgba([v(x, w), v(y, h), 150, 255]) }
    });
    Ok(vec![Monitor { name: "fake".into(), geometry: [0, 0, w as i32, h as i32], image }])
}

impl Session {
    pub(super) fn dev_draw(&mut self, spec: &str, cx: &mut Context<Self>) {
        let strokes = match parse_draw(spec) {
            Ok(strokes) => strokes,
            Err(e) => return eprintln!("{DEV_DRAW}: {e}"),
        };
        let Some(index) = self.screens.iter().position(|s| s.selection.exists()) else {
            return eprintln!("{DEV_DRAW}: no selection to draw on");
        };
        let screen = &self.screens[index];
        let (sx, sy) = scale(screen.size, (screen.geometry[2] as f64, screen.geometry[3] as f64));
        for stroke in strokes {
            self.drawing.tools.pick(stroke.tool);
            self.drawing.color = stroke.color.or(self.drawing.color);
            self.drawing.width = stroke.width.unwrap_or(self.drawing.width);
            self.drawing.spot_round |= stroke.round;
            self.drawing.measure_box |= stroke.boxed;
            self.drawing.fill = stroke.fill;
            self.drawing.head = stroke.head.unwrap_or(self.drawing.head);
            self.drawing.step_size = stroke.size.unwrap_or(self.drawing.step_size);
            for key in stroke.typed.iter().flat_map(|t| t.chars()) {
                self.tool_key(&gpui::Keystroke { modifiers: Default::default(), key: key.to_string(), key_char: None }, cx);
            }
            let points: Vec<_> = stroke.points.iter().map(|&(x, y)| (x * sx, y * sy)).collect();
            // A step marker per point; any other tool drags from the first point through the rest.
            if stroke.tool == Tool::Step && !stroke.drag {
                for &p in &points {
                    self.draw_press(index, p, stroke.mods);
                    self.draw_release(p, stroke.mods);
                }
            } else if let [first, rest @ ..] = &points[..] {
                self.draw_press(index, *first, stroke.mods);
                rest.iter().for_each(|&p| _ = self.draw_move(p, true, stroke.mods));
                self.draw_release(*rest.last().unwrap_or(first), stroke.mods);
            }
            if stroke.delete {
                self.delete_selected();
            }
            if let Some(text) = &stroke.text {
                self.drawing.edit_type(text);
                self.edit_commit();
            }
        }
        cx.notify();
    }
}

/// Saves the crop as it was before the drawing went in, when asked to.
pub(super) fn save_plain(image: &Image) {
    if let Some(path) = std::env::var_os(DEV_PLAIN)
        && let Err(e) = unisic_capture::save_png(image, std::path::Path::new(&path))
    {
        eprintln!("{DEV_PLAIN}: {e}");
    }
}
