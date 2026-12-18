//! A dev page for scrolling capture. UNISIC_GPUI_SCROLL_PAGE="<px/s>:x,y,w,h[@screen]"
//! opens a window that big at that place on the screen, showing a generated page that
//! starts to scroll itself after START, holds at the bottom for HOLD and quits.
//! UNISIC_GPUI_SCROLL_PAGE_REF=<path> saves the whole page there to compare with.

use gpui::{
    App, AppContext, Bounds, Context, Render, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions, canvas,
    div, fill, point, prelude::*, px, size,
};
use std::time::{Duration, Instant};
use unisic_capture::{Image, image::Rgba};
use unisic_kit::theme::*;

pub const HEIGHT: u32 = 3000;
const LINE: u32 = 22;
/// Time to start a capture and pick the region (the dev hook confirms after 0.4 s) before
/// the page moves; 1.5 s was too short for a debug build.
const START: Duration = Duration::from_millis(3000);
const HOLD: Duration = Duration::from_millis(1500);

/// The rectangles of line `line` of a page `width` wide: the words of a text, now and
/// then a block, drawn from a hash of the line so no two stretches of the page agree.
fn items(line: u32, width: u32) -> Vec<([u32; 4], u32)> {
    let mut seed = line.wrapping_mul(0x9E37_79B9) ^ 0x5BD1_E995;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let y = line * LINE;
    if line % 9 == 4 {
        let w = 40 + next() % 120;
        return vec![([16, y + 3, w, LINE - 6], ACCENT), ([24 + w, y + 6, (30 + next() % 200).min(width.saturating_sub(40 + w)), LINE - 12], DANGER)];
    }
    let mut out = Vec::new();
    let mut x = 16 + next() % 24;
    while x + 80 < width {
        let w = 8 + next() % 64;
        out.push(([x, y + 5 + next() % 4, w, 6 + next() % 7], PRIMARY));
        x += w + 6;
        if next() % 9 == 0 {
            break;
        }
    }
    out
}

/// The whole page, as the window draws it.
pub fn render(width: u32) -> Image {
    let rgba = |c: u32| Rgba([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
    let mut page = Image::from_pixel(width, HEIGHT, rgba(TEXT_PRIMARY));
    for line in 0..HEIGHT / LINE {
        for ([x, y, w, h], c) in items(line, width) {
            for yy in y..y + h {
                for xx in x..x + w {
                    page.put_pixel(xx, yy, rgba(c));
                }
            }
        }
    }
    page
}

struct Page {
    speed: f32,
    shown: Instant,
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = window.viewport_size();
        let (w, h) = (f32::from(view.width) as u32, f32::from(view.height) as u32);
        let moving = self.shown.elapsed().saturating_sub(START).as_secs_f32();
        // Whole pixels, so every frame is the page itself and not a resampling of it.
        let off = ((self.speed * moving).round() as u32).min(HEIGHT.saturating_sub(h));
        if moving < HEIGHT.saturating_sub(h) as f32 / self.speed + HOLD.as_secs_f32() {
            window.request_animation_frame();
        } else {
            cx.quit();
        }
        div().size_full().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    window.paint_quad(fill(bounds, rgb(TEXT_PRIMARY)));
                    let lines = off / LINE..((off + h) / LINE + 1).min(HEIGHT / LINE);
                    for ([x, y, iw, ih], c) in lines.flat_map(|line| items(line, w)) {
                        let at = bounds.origin + point(px(x as f32), px(y as f32 - off as f32));
                        window.paint_quad(fill(Bounds::new(at, size(px(iw as f32), px(ih as f32))), rgb(c)));
                    }
                },
            )
            .size_full(),
        )
    }
}

/// "<px/s>:x,y,w,h[@screen]".
fn parse(spec: &str) -> Option<(f32, [f32; 4], &str)> {
    let (speed, rest) = spec.split_once(':')?;
    let (rect, name) = rest.split_once('@').unwrap_or((rest, ""));
    let v: Vec<f32> = rect.split(',').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
    let [x, y, w, h] = v[..] else { return None };
    Some((speed.trim().parse().ok().filter(|s: &f32| *s > 0.)?, [x, y, w, h], name))
}

pub fn open(spec: &str, cx: &mut App) -> Result<(), String> {
    let (speed, [x, y, w, h], name) = parse(spec).ok_or(format!("want <px/s>:x,y,w,h[@screen], got {spec:?}"))?;
    if let Some(path) = std::env::var_os("UNISIC_GPUI_SCROLL_PAGE_REF") {
        unisic_capture::save_png(&render(w as u32), path.as_ref()).map_err(|e| e.to_string())?;
    }
    // X11: an override-redirect window, placed where asked like the layer.
    #[cfg(target_os = "linux")]
    let kind = if cx.compositor_name() == "X11" {
        gpui::WindowKind::PopUp
    } else {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        gpui::WindowKind::LayerShell(LayerShellOptions {
            namespace: "unisic-dev-page".into(),
            layer: Layer::Top,
            anchor: Anchor::TOP | Anchor::LEFT,
            // -1: placed from the output's corner, whatever panels reserve.
            exclusive_zone: Some(px(-1.)),
            margin: Some((px(y), px(0.), px(0.), px(x))),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        })
    };
    #[cfg(not(target_os = "linux"))]
    let kind = gpui::WindowKind::PopUp;
    let display = crate::region::display_for(name, [0; 4], &cx.displays());
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))),
        kind,
        display_id: display.map(|d| d.id()),
        focus: false,
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some(unisic_shell::DESKTOP_ID.into()),
        titlebar: None,
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        // Clicks go through: the page is up while the user works.
        window.set_input_region(Some(&[]));
        #[cfg(windows)]
        crate::through::no_frame(window);
        cx.new(|_| Page { speed, shown: Instant::now() })
    });
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            eprintln!("unisic-gpui: scroll dev page: {e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec() {
        assert_eq!(parse("600:10,20,300,400@DP-2"), Some((600., [10., 20., 300., 400.], "DP-2")));
        assert_eq!(parse("90.5:0,0,64,48"), Some((90.5, [0., 0., 64., 48.], "")));
        assert_eq!(parse("0:0,0,64,48"), None);
        assert_eq!(parse("0,0,64,48"), None);
    }

    #[test]
    fn page_rows_differ() {
        let page = render(400);
        let paper = page.get_pixel(0, 0);
        let inked = (0..HEIGHT).filter(|&y| (0..400).any(|x| page.get_pixel(x, y) != paper)).count();
        assert!(inked > HEIGHT as usize / 2, "{inked} rows with ink");
        // No two lines draw the same: a window of the page has one place only.
        let lines: Vec<_> = (0..HEIGHT / LINE).map(|l| items(l, 400)).collect();
        for (i, a) in lines.iter().enumerate() {
            let shape = |v: &Vec<([u32; 4], u32)>| v.iter().map(|([x, y, w, h], c)| (*x, y % LINE, *w, *h, *c)).collect::<Vec<_>>();
            assert!(lines[i + 1..].iter().all(|b| shape(a) != shape(b)), "line {i} repeats");
        }
    }
}
