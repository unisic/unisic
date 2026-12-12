//! Dev switches that drive the editor with no pointer:
//!
//! UNISIC_GPUI_EDITOR=<file> | WxH opens only an editor: on that file as the file it edits,
//! or on a generated W x H picture as a fresh capture.
//!
//! UNISIC_GPUI_EDITOR_DRAW="..." then plays entries split by semicolons, their points in
//! image pixels. An entry is either a stroke as in UNISIC_GPUI_REGION_DRAW
//! (`rect #ff0000 4 10,10 200,120`, `edit shift 30,30`, `text 5,5 "hi"`), or one of:
//! `crop x,y x,y` (drags the crop out and applies it), `turn left|right|fliph|flipv`,
//! `resize WxH`, `insert <file> [x,y]`, `zoom <factor>|fit|in|out|toggle`, `pan dx,dy`,
//! `undo`, `redo`, `layout panels|top|bottom|floating`, `save` (as Ctrl+S: a file being
//! edited then asks, and `key enter` answers), `saveas <file>`, `copy`, `paste`,
//! `colors` (opens the colour popup), `hsv h,s,v`, `key <keystroke>` (`ctrl-shift-s`,
//! `escape`, `a`), `menu save|more|arrange|shape` (opens that menu), `ocr on|off` (the text
//! selection mode's controls, with no recognition behind them), `close`, and
//! `state <file>` (writes the zoom, the picture's size, the layout, the open dialog and
//! menu, the tool, the selection, the stage's box and pads and the status as one line).
//!
//! UNISIC_GPUI_EDITOR_QUIT=<ms> quits that long after the script.

use super::{
    Editor, Layout, ops,
    menus::{Dialog, MenuKind},
    window::Command,
};
use gpui::{App, AsyncApp, Context, Keystroke, Modifiers, Window};
use image::{Rgba, RgbaImage};
use std::{path::PathBuf, time::Duration};
use unisic_tools::{Tool, props::Action, script::parse_draw};

pub const DEV_EDITOR: &str = "UNISIC_GPUI_EDITOR";
const DEV_DRAW: &str = "UNISIC_GPUI_EDITOR_DRAW";
const DEV_QUIT: &str = "UNISIC_GPUI_EDITOR_QUIT";

/// Colour ramps under a 64 px grid, like the overlay's fake screen: every pixel says where
/// it was, so a crop or a turn shows in the saved file.
pub fn test_image(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let v = |n: u32, of: u32| (40 + n * 160 / of.max(1)) as u8;
        if x % 64 == 0 || y % 64 == 0 { Rgba([235, 235, 245, 255]) } else { Rgba([v(x, w), v(y, h), 150, 255]) }
    })
}

/// Opens the editor `spec` asks for and plays the script; the app then holds only it.
pub fn run(spec: &str, cx: &mut App) -> Result<(), String> {
    let size = spec.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    let (image, path) = match size {
        Some((w, h)) => (test_image(w, h), None),
        None => (ops::load(spec.as_ref())?, Some(PathBuf::from(spec))),
    };
    let opened = super::open(image, path, cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let window = match opened.await {
            Ok(window) => window,
            Err(e) => {
                eprintln!("{DEV_EDITOR}: {e}");
                return cx.update(|cx| cx.quit());
            }
        };
        // After the first frames, so the stage has its size for the zoom entries.
        cx.background_executor().timer(Duration::from_millis(300)).await;
        if let Ok(script) = std::env::var(DEV_DRAW) {
            let _ = window.update(cx, |editor, window, cx| {
                for entry in script.split(';').map(str::trim).filter(|e| !e.is_empty()) {
                    if let Err(e) = editor.dev_entry(entry, window, cx) {
                        eprintln!("{DEV_DRAW}: {entry:?}: {e}");
                    }
                }
                cx.notify();
            });
        }
        if let Some(ms) = std::env::var(DEV_QUIT).ok().and_then(|ms| ms.parse().ok()) {
            cx.background_executor().timer(Duration::from_millis(ms)).await;
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    Ok(())
}

fn point(word: &str) -> Result<[f32; 2], String> {
    let (x, y) = word.split_once(',').ok_or_else(|| format!("bad point {word:?}"))?;
    Ok([x.parse().map_err(|_| format!("bad point {word:?}"))?, y.parse().map_err(|_| format!("bad point {word:?}"))?])
}

/// `ctrl-shift-s` as the key event it stands for.
fn keystroke(spec: &str) -> Keystroke {
    let mut parts: Vec<&str> = spec.split('-').collect();
    // A lone "-" is the minus key itself.
    let key = if spec.ends_with('-') { "-" } else { parts.pop().unwrap_or_default() };
    let has = |m: &str| parts.contains(&m);
    let modifiers = Modifiers { control: has("ctrl"), shift: has("shift"), alt: has("alt"), ..Default::default() };
    let key_char = (key.chars().count() == 1 && !modifiers.control).then(|| key.to_owned());
    Keystroke { modifiers, key: key.to_owned(), key_char }
}

impl Editor {
    fn dev_entry(&mut self, entry: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let (verb, rest) = entry.split_once(char::is_whitespace).map_or((entry, ""), |(v, r)| (v, r.trim()));
        let words: Vec<&str> = rest.split_whitespace().collect();
        let stage = self.stage();
        match (verb, &words[..]) {
            ("crop", [a, b]) => {
                self.act(Action::Pick(Tool::Crop), cx);
                self.crop = Some((point(a)?, point(b)?));
                self.apply_crop();
            }
            ("turn", [way]) => {
                let turn = match *way {
                    "left" => ops::Turn::Left,
                    "right" => ops::Turn::Right,
                    "fliph" => ops::Turn::FlipH,
                    "flipv" => ops::Turn::FlipV,
                    _ => return Err("left, right, fliph or flipv".into()),
                };
                self.command(Command::Turn(turn), window, cx);
            }
            ("resize", [size]) => {
                let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).ok_or("WxH")?;
                if !ops::resize(&mut self.marks, w, h) {
                    return Err("past the limits".into());
                }
            }
            ("insert", [file, at @ ..]) => {
                let at = at.first().map(|p| point(p)).transpose()?;
                self.insert(ops::load(file.as_ref())?, at);
            }
            ("zoom", [how]) => match *how {
                "fit" => self.command(Command::Fit, window, cx),
                "in" => self.command(Command::ZoomIn, window, cx),
                "out" => self.command(Command::ZoomOut, window, cx),
                "toggle" => self.command(Command::ToggleZoom, window, cx),
                z => stage.zoom_to(&mut self.view, z.parse().map_err(|_| "a factor")?, None),
            },
            ("pan", [d]) => {
                let d = point(d)?;
                stage.pan_by(&mut self.view, (d[0], d[1]));
            }
            ("undo", []) => self.act(Action::Undo, cx),
            ("redo", []) => self.act(Action::Redo, cx),
            ("layout", [id]) => self.layout = Layout::ALL.into_iter().find(|l| l.id() == *id).ok_or("no such layout")?,
            ("save", []) => self.command(Command::Save, window, cx),
            ("saveas", [file]) => self.save_to(file.into(), cx),
            ("copy", []) => self.command(Command::Copy, window, cx),
            ("paste", []) => self.command(Command::Paste, window, cx),
            ("colors", []) => self.act(Action::MoreColors, cx),
            ("hsv", [hsv]) => {
                let v: Vec<f32> = hsv.split(',').filter_map(|v| v.parse().ok()).collect();
                let [h, s, v] = v[..] else { return Err("h,s,v".into()) };
                self.act(Action::Hsv(h, s, v), cx);
            }
            ("key", [key]) => self.key(&keystroke(key), window, cx),
            ("menu", [kind]) => {
                let kind = match *kind {
                    "save" => MenuKind::Save,
                    "more" => MenuKind::More,
                    "arrange" => MenuKind::Arrange,
                    "shape" => MenuKind::Shape,
                    _ => return Err("save, more, arrange or shape".into()),
                };
                self.command(Command::Menu(kind), window, cx);
            }
            // The session's text selection mode, for looking at its controls.
            ("ocr", [on]) => {
                self.ocr_mode = *on == "on";
                self.ocr_selection = *on == "on";
            }
            ("close", []) => self.command(Command::Close, window, cx),
            ("state", [file]) => {
                let (w, h) = ops::size(&self.marks);
                let dialog = self.dialog.as_ref().map_or("none", Dialog::id);
                let menu = self.menu.map_or("none".into(), |m| format!("{:?}:{}", m.kind, self.menu_items(m.kind).len()).to_lowercase());
                let f = &self.frame;
                let placed = stage.place(&self.view);
                let line = format!(
                    "zoom={:.4} max={:.4} min={:.4} origin={:.1},{:.1} size={w}x{h} layout={} edited={} dialog={dialog} menu={menu} tool={} selected={} ocr={} stage={:.0},{:.0},{:.0},{:.0} pad={:.0},{:.0},{:.0} marks={} status={}\n",
                    stage.scale_of(&self.view),
                    stage.max_zoom(),
                    stage.min_zoom(),
                    placed.origin.0,
                    placed.origin.1,
                    self.layout.id(),
                    self.edited(),
                    self.drawing.tools.active.spec().id,
                    self.drawing.selection().len(),
                    self.ocr_mode,
                    f.stage.x,
                    f.stage.y,
                    f.stage.w,
                    f.stage.h,
                    f.pad.0,
                    f.pad.1,
                    f.pad.2,
                    self.marks.items().len(),
                    self.status
                );
                std::fs::write(file, line).map_err(|e| e.to_string())?;
            }
            _ => {
                let bounds = ops::bounds(&self.marks);
                let base = self.marks.base().clone();
                for stroke in parse_draw(entry)? {
                    stroke.run(&mut self.drawing, &mut self.marks, bounds, Tool::editor_key, |p| {
                        (p[0] >= 0. && p[1] >= 0.).then(|| base.get_pixel_checked(p[0] as u32, p[1] as u32).map(|p| p.0)).flatten()
                    });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keystrokes() {
        let k = keystroke("ctrl-shift-s");
        assert!(k.modifiers.control && k.modifiers.shift && k.key == "s" && k.key_char.is_none());
        assert_eq!((keystroke("a").key_char.as_deref(), keystroke("enter").key_char), (Some("a"), None));
        let minus = keystroke("ctrl--");
        assert!(minus.modifiers.control && minus.key == "-");
        assert_eq!(point("3,4.5"), Ok([3., 4.5]));
        assert!(point("3").is_err());
    }
}
