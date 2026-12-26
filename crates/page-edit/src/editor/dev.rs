//! Dev switches that drive the editor with no pointer:
//!
//! UNISIC_EDITOR=<file> | WxH opens only an editor: on that file as the file it edits,
//! or on a generated W x H picture as a fresh capture.
//!
//! UNISIC_EDITOR_DRAW="..." then plays entries split by semicolons, their points in
//! image pixels. An entry is either a stroke as in UNISIC_REGION_DRAW
//! (`rect #ff0000 4 10,10 200,120`, `edit shift 30,30`, `text 5,5 "hi"`), or one of:
//! `crop x,y x,y` (drags the crop out and applies it), `turn left|right|fliph|flipv`,
//! `resize [WxH]` (with no size its dialog), `rename` (as a click on the file's name), `insert <file> [x,y]`, `zoom <factor>|fit|in|out|toggle`, `pan dx,dy`,
//! `undo`, `redo`, `layout panels|top|bottom|floating`, `save` (as Ctrl+S: a file being
//! edited then asks, and `key enter` answers), `saveas <file>`, `format png|jpg|webp|gif` (Save as that type), `copy`, `paste`,
//! `colors [fill]` (opens the colour popup), `hsv h,s,v`, `alpha 0..1`, `key <keystroke>` (`ctrl-shift-s`,
//! `escape`, `a`), `compress <0-4>` (the compression level),
//! `menu save|more|compression|arrange|shape` (opens that menu), `close`, `back`,
//! `pastetext <words>` (as Ctrl+V with that text on the clipboard), `quick <name>` (the
//! quick row's chip, `pointer` or an emoji) and `library [pick <n>|group <n>|query <words>]`
//! (opens the sticker library, or acts in it).
//!
//! The session: `ocr on|off` (the text selection mode), `ocr all|copy|highlight|redact`,
//! `ocr line|word x,y` (a click, a double click), `ocr drag x,y x,y`, `copytext`,
//! `upload`, `redact` (the Auto-redact button), `removebg`, `review <kind> on|off`,
//! `review finding <group> on|off`, `review close`. What they start runs on: `settle`
//! waits for the recognition, the upload and the background removal to end, `wait <ms>` just waits.
//!
//! `state <file>` writes the zoom, the picture's size, the layout, the open dialog and
//! menu, the tool, the selection, the stage's box and pads, the marks, the session
//! (busy, text mode, lines, selected text, findings, glyph boxes), the open list and
//! library, the quick row, the last toast and the status as one line.
//!
//! UNISIC_EDITOR_QUIT=<ms> quits that long after the script.

use super::{
    Editor, Layout, ops,
    menus::{Dialog, MenuKind},
    review::{self, ReviewEvent},
    stickers::StickerEvent,
    window::{Command, SessionCommand},
};
use gpui::{App, AsyncApp, Context, Keystroke, Modifiers, Window};
use image::{Rgba, RgbaImage};
use std::{path::PathBuf, time::Duration};
use unisic_tools::{Tool, props::Action, script::parse_draw};

pub const DEV_EDITOR: &str = "UNISIC_EDITOR";
const DEV_DRAW: &str = "UNISIC_EDITOR_DRAW";
const DEV_QUIT: &str = "UNISIC_EDITOR_QUIT";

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
            for entry in script.split(';').map(str::trim).filter(|e| !e.is_empty()) {
                if let Some(ms) = entry.strip_prefix("wait ").and_then(|ms| ms.trim().parse().ok()) {
                    cx.background_executor().timer(Duration::from_millis(ms)).await;
                    continue;
                }
                if entry == "settle" {
                    // Recognition takes seconds; two minutes is a hung model.
                    for _ in 0..2400 {
                        cx.background_executor().timer(Duration::from_millis(50)).await;
                        if !window.update(cx, |editor, _, _| editor.session.ocr_busy || editor.session.uploading() || editor.removing || editor.saves > 0).unwrap_or(false) {
                            break;
                        }
                    }
                    continue;
                }
                let _ = window.update(cx, |editor, window, cx| {
                    if let Err(e) = editor.dev_entry(entry, window, cx) {
                        eprintln!("{DEV_DRAW}: {entry:?}: {e}");
                    }
                    cx.notify();
                });
            }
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
pub(super) fn keystroke(spec: &str) -> Keystroke {
    let mut parts: Vec<&str> = spec.split('-').collect();
    // A lone "-" is the minus key itself.
    let key = if spec.ends_with('-') { "-" } else { parts.pop().unwrap_or_default() };
    let has = |m: &str| parts.contains(&m);
    let modifiers = Modifiers { control: has("ctrl"), shift: has("shift"), alt: has("alt"), ..Default::default() };
    let key_char = (key.chars().count() == 1 && !modifiers.control).then(|| key.to_owned());
    Keystroke { modifiers, key: key.to_owned(), key_char }
}

impl Editor {
    pub(super) fn dev_entry(&mut self, entry: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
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
            ("rename", []) => self.start_rename(window, cx),
            ("resize", []) => self.command(Command::Resize, window, cx),
            ("resize", [size]) => {
                let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).ok_or("WxH")?;
                if !ops::resize(&mut self.marks, w, h) {
                    return Err("past the limits".into());
                }
            }
            ("insert", [file]) => self.insert_file(file.as_ref(), cx),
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
            ("format", [ext]) => {
                let ext = ["png", "jpg", "webp", "gif"].into_iter().find(|e| e == ext).ok_or("png, jpg, webp or gif")?;
                self.command(Command::SaveFormat(ext), window, cx)
            }
            ("compress", [level]) => self.command(Command::Compress(level.parse().ok().filter(|l| *l < unisic_kit::settings::COMPRESSION.len()).ok_or("0 to 4")?), window, cx),
            ("copy", []) => self.command(Command::Copy, window, cx),
            ("paste", []) => self.command(Command::Paste, window, cx),
            ("colors", []) => self.act(Action::MoreColors, cx),
            ("colors", ["fill"]) => self.act(Action::Colors(unisic_tools::draw::Target::Fill), cx),
            ("alpha", [a]) => self.act(Action::Alpha(a.parse().map_err(|_| "0 to 1")?), cx),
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
                    "compression" => MenuKind::Compression,
                    "arrange" => MenuKind::Arrange,
                    "shape" => MenuKind::Shape,
                    _ => return Err("save, more, compression, arrange or shape".into()),
                };
                self.command(Command::Menu(kind), window, cx);
            }
            ("ocr", [what]) => {
                let what = match *what {
                    "on" => SessionCommand::StartOcrPick,
                    "off" => SessionCommand::ClearOcrMode,
                    "all" => SessionCommand::OcrSelectAll,
                    "copy" => SessionCommand::CopyOcrSelection,
                    "highlight" => SessionCommand::HighlightOcrSelection,
                    "redact" => SessionCommand::RedactOcrSelection,
                    _ => return Err("on, off, all, copy, highlight or redact".into()),
                };
                self.session(what, window, cx);
            }
            ("ocr", ["line", at]) => {
                let p = point(at)?;
                self.session.ocr.press(p);
                self.session.ocr.release(p);
            }
            ("ocr", ["word", at]) => self.session.ocr.double_click(point(at)?),
            ("ocr", ["drag", a, b]) => {
                self.session.ocr.press(point(a)?);
                self.session.ocr.drag_to(point(b)?, 5.);
                self.session.ocr.release(point(b)?);
            }
            ("copytext", []) => self.session(SessionCommand::OcrCopyText, window, cx),
            ("upload", []) => self.session(SessionCommand::Upload, window, cx),
            ("removebg", []) => self.session(SessionCommand::RemoveBackground, window, cx),
            ("redact", []) => {
                let from = if self.layout.floating() { "editorWholeRedact" } else { "editorPanelRedact" };
                self.session(SessionCommand::AutoRedact(from), window, cx);
            }
            ("review", ["close"]) => self.review_event(ReviewEvent::Close, cx),
            ("review", ["finding", group, on]) => self.review_event(ReviewEvent::Finding(group.parse().map_err(|_| "a group number")?, *on == "on"), cx),
            ("review", [kind, on]) => {
                let kind = review::KINDS.into_iter().find(|k| k == kind).ok_or("not a kind")?;
                self.review_event(ReviewEvent::Kind(kind, *on == "on"), cx);
            }
            ("pastetext", _) => self.paste_text(rest.to_owned()),
            ("quick", [name]) => {
                let row = unisic_tools::presets::quick_stickers();
                let i = unisic_tools::props::sticker_choices(&row).position(|s| s == *name).ok_or("not in the quick row")?;
                self.act(Action::Pick(Tool::Sticker), cx);
                self.act(Action::Sticker(i), cx);
            }
            ("library", []) => self.act(Action::AllStickers, cx),
            ("library", ["pick", n]) => self.sticker_event(StickerEvent::Pick(Some(n.parse().map_err(|_| "a cell number")?)), cx),
            ("library", ["group", n]) => self.sticker_event(StickerEvent::Group(n.parse().map_err(|_| "a group number")?), cx),
            ("library", ["query", ..]) => self.sticker_event(StickerEvent::Query(rest["query".len()..].trim().to_owned()), cx),
            ("back", []) => self.command(Command::Back, window, cx),
            ("close", []) => self.command(Command::Close, window, cx),
            ("state", [file]) => {
                let (w, h) = ops::size(&self.marks);
                let dialog = self.dialog.as_ref().map_or("none", Dialog::id);
                let menu = self.menu.map_or("none".into(), |m| format!("{:?}:{}", m.kind, self.menu_items(m.kind).len()).to_lowercase());
                let f = &self.frame;
                let placed = stage.place(&self.view);
                let counts = unisic_annotate::ocr::sensitive_counts(&self.session.findings);
                let found = counts.iter().map(|(kind, n)| format!("{kind}:{n}")).collect::<Vec<_>>().join(",");
                let covered = self.marks.redactions().iter().map(|r| format!("{}:{}:{}", r.kind, r.group, r.covered)).collect::<Vec<_>>().join(",");
                let line = format!(
                    "zoom={:.4} max={:.4} min={:.4} origin={:.1},{:.1} size={w}x{h} layout={} edited={} dialog={dialog} menu={menu} tool={} selected={} ocr={} busy={} uploading={} lines={} glyphs={} review={} library={} stage={:.0},{:.0},{:.0},{:.0} pad={:.0},{:.0},{:.0} options={} marks={} kinds={} found={found} covered={covered} quick={} sticker={:?} text={:?} toast={:?} status={}\n",
                    stage.scale_of(&self.view),
                    stage.max_zoom(),
                    stage.min_zoom(),
                    placed.origin.0,
                    placed.origin.1,
                    self.layout.id(),
                    self.edited(),
                    self.drawing.tools.active.spec().id,
                    self.drawing.selection().len(),
                    self.session.ocr_mode,
                    self.session.ocr_busy,
                    self.session.uploading(),
                    self.session.ocr.segments().len(),
                    self.drawing.glyphs.as_ref().map_or(-1, |g| g.len() as i64),
                    self.review.is_some(),
                    self.library.is_some(),
                    f.stage.x,
                    f.stage.y,
                    f.stage.w,
                    f.stage.h,
                    f.pad.0,
                    f.pad.1,
                    f.pad.2,
                    f.options.map_or("none".into(), |(o, _)| format!("{:.0},{:.0},{:.0},{:.0}", o.x, o.y, o.w, o.h)),
                    self.marks.items().len(),
                    self.marks.items().iter().map(|i| format!("{:?}", i.shape).split(['(', ' ', '{']).next().unwrap_or_default().to_owned()).collect::<Vec<_>>().join(","),
                    unisic_tools::presets::quick_stickers().concat(),
                    self.drawing.sticker_name,
                    self.session.ocr.selected_text(),
                    self.toast,
                    self.session.status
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
