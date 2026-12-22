//! The Developer pane's editor checks: each opens an editor of its own on a generated
//! picture, drives it through the entry points the pointer and the keys use, reads the
//! result back and closes the window again. Nothing is saved and the quick sticker row,
//! the skin tone and the layout setting are as they were afterwards.

use super::{
    Editor, Layout,
    dev::{keystroke, test_image},
    layout::{PILL_H, Rect},
    menus::MenuKind,
    review::{self, ReviewEvent},
    stickers::{self, StickerEvent, catalog},
    window::{Command, SessionCommand},
};
use gpui::{
    AnyWindowHandle, App, AsyncApp, Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, Task, Window,
    WindowHandle, point, px,
};
use std::time::Duration;
use unisic_annotate::ocr::{Glyph, sensitive_counts};
use unisic_kit::settings;
use unisic_tools::{Entry, Tool, presets, props::Action};

/// The smoke test's step names, in its order.
pub const CHECKS: [&str; 7] =
    ["editor zoom control", "editor layouts", "editor chrome", "editor shape groups", "editor shape menu", "editor sticker library", "editor auto-redact review"];

struct Probe<'a> {
    window: WindowHandle<Editor>,
    cx: &'a mut App,
    fails: Vec<String>,
}

impl Probe<'_> {
    /// Draws the window, so the frame and the tracked buttons are this state's, then runs `f`.
    fn on<R: Default>(&mut self, f: impl FnOnce(&mut Editor, &mut Window, &mut Context<Editor>) -> R) -> R {
        let any: AnyWindowHandle = self.window.into();
        let _ = any.update(self.cx, |_, window, cx| window.draw(cx).clear(cx));
        self.window
            .update(self.cx, |editor, window, cx| {
                cx.notify();
                f(editor, window, cx)
            })
            .unwrap_or_default()
    }

    fn need(&mut self, ok: bool, what: impl Into<String>) {
        if !ok {
            self.fails.push(what.into());
        }
    }

    fn entry(&mut self, entry: &str) {
        let done = self.on(|e, window, cx| e.dev_entry(entry, window, cx).err());
        if let Some(error) = done {
            self.fails.push(format!("{entry}: {error}"));
        }
    }

    fn key(&mut self, key: &str) {
        self.on(|e, window, cx| e.key(&keystroke(key), window, cx));
    }

    /// Two texts on the picture with the text tool left active; the marks there were before.
    fn two_texts(&mut self, word: &str) -> usize {
        let before = self.on(|e, _, cx| {
            e.layout = Layout::Panels;
            e.act(Action::Pick(Tool::Text), cx);
            e.marks.items().len()
        });
        self.entry(&format!("text 480,300 \"{word}\""));
        self.entry(&format!("text 1440,900 \"{word}\""));
        self.on(|e, _, cx| {
            e.commit_text();
            e.act(Action::Pick(Tool::Text), cx);
        });
        let placed = self.on(|e, _, _| e.marks.items().len()) - before;
        self.need(placed == 2, format!("{placed} of 2 texts placed"));
        before
    }

    /// Undoes down to `count` marks, at most a few steps.
    fn undo_to(&mut self, count: usize) {
        self.on(|e, _, cx| {
            e.commit_text();
            for _ in 0..12 {
                if e.marks.items().len() <= count {
                    break;
                }
                e.act(Action::Undo, cx);
            }
        });
    }
}

/// An image pixel as a window position.
fn spot(e: &Editor, p: [f32; 2]) -> Point<Pixels> {
    let placed = e.stage().place(&e.view);
    point(px(e.frame.stage.x + placed.origin.0 + p[0] * placed.scale), px(e.frame.stage.y + placed.origin.1 + p[1] * placed.scale))
}

fn middle(e: &Editor) -> Point<Pixels> {
    let s = e.frame.stage;
    point(px(s.x + s.w / 2.), px(s.y + s.h / 2.))
}

fn press(e: &mut Editor, button: MouseButton, at: Point<Pixels>, to: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Editor>) {
    let modifiers = Modifiers::default();
    e.mouse_down(&MouseDownEvent { button, position: at, modifiers, click_count: 1, first_mouse: false }, window, cx);
    if let Some(to) = to {
        e.mouse_move(&MouseMoveEvent { position: to, pressed_button: Some(button), modifiers }, true, cx);
    }
    e.mouse_up(&MouseUpEvent { button, position: to.unwrap_or(at), modifiers, click_count: 1 }, cx);
}

fn wheel(e: &mut Editor, delta: ScrollDelta, control: bool, cx: &mut Context<Editor>) {
    let position = middle(e);
    e.scroll(&ScrollEvent { position, delta, modifiers: Modifiers { control, ..Default::default() }, touch_phase: Default::default(), source: Default::default() }, cx);
}

fn inside(r: &Rect, (w, h): (f32, f32)) -> bool {
    r.x >= -0.5 && r.y >= -0.5 && r.right() <= w + 0.5 && r.bottom() <= h + 0.5
}

fn apart(a: &Rect, b: &Rect) -> bool {
    a.right() <= b.x + 0.5 || b.right() <= a.x + 0.5 || a.bottom() <= b.y + 0.5 || b.bottom() <= a.y + 0.5
}

/// Every bar of the frame that takes room, by name.
fn bars(e: &Editor) -> Vec<(&'static str, Rect)> {
    let f = &e.frame;
    let mut out = vec![("status", f.status), ("title", f.title), ("actions", f.actions), ("whole-image pill", f.whole)];
    out.extend(f.rail.map(|r| ("rail", r)));
    out.extend(f.tools.map(|r| ("tools", r)));
    out.extend(f.inspector.map(|r| ("inspector", r)));
    // Wrapped options grow up over the picture by design (bottomMargin pans it out from
    // under them, so wrapping moves nothing); the bottom row is what always takes room.
    out.extend(f.options.map(|(r, _)| ("options", Rect { y: r.bottom() - r.h.min(PILL_H), h: r.h.min(PILL_H), ..r })));
    out.retain(|(_, r)| r.w > 0. && r.h > 0.);
    out
}

/// The picture's box in the window.
fn picture(e: &Editor) -> Rect {
    let placed = e.stage().place(&e.view);
    Rect { x: e.frame.stage.x + placed.origin.0, y: e.frame.stage.y + placed.origin.1, w: placed.size.0, h: placed.size.1 }
}

fn zoom(p: &mut Probe) -> String {
    let scale = |p: &mut Probe| p.on(|e, _, _| e.stage().scale_of(&e.view));
    let (fit, max, fitted) = p.on(|e, window, cx| {
        e.command(Command::Pick(Tool::Select), window, cx);
        (e.stage().fit(), e.stage().max_zoom(), e.view.zoom == 0.)
    });
    p.need(fitted && fit < 1., format!("opened at zoom {fit:.2}, not fitted below 100%"));
    // The wheel of a mouse and the two fingers of a touchpad, each with Ctrl.
    let mut devices = 0;
    // A notch is 3 lines, and one step on every platform.
    let notch = ScrollDelta::Lines(point(0., 3.));
    let step = |before: f32, after: f32| (after / before - 1.2).abs() < 0.01;
    for delta in [notch, ScrollDelta::Pixels(point(px(0.), px(120.)))] {
        let before = scale(p);
        p.on(|e, _, cx| wheel(e, delta, true, cx));
        if step(before, scale(p)) {
            devices += 1;
        }
    }
    p.need(devices == 2, format!("Ctrl+wheel zoomed one step on {devices} of 2 devices"));
    let before = scale(p);
    p.on(|e, _, cx| wheel(e, notch, false, cx));
    let ok = step(before, scale(p));
    p.need(ok, "a bare wheel notch did not zoom one step");
    p.on(|e, window, cx| {
        e.command(Command::Fit, window, cx);
        e.command(Command::ToggleZoom, window, cx);
    });
    let actual = scale(p);
    p.need((actual - max.min(1.)).abs() < 0.001, format!("the percentage gave {actual:.2}, not 100%"));
    p.on(|e, window, cx| e.command(Command::ZoomIn, window, cx));
    let more = scale(p);
    p.need(more > actual + 0.001, "+ did not zoom in");
    p.on(|e, window, cx| e.command(Command::ZoomOut, window, cx));
    let ok = scale(p) < more - 0.001;
    p.need(ok, "- did not zoom out");
    p.entry(&format!("zoom {max}"));
    let origin = |p: &mut Probe| p.on(|e, _, _| (e.stage().can_pan(&e.view), e.stage().place(&e.view).origin, e.stage().scale_of(&e.view)));
    let (can, at, zoomed) = origin(p);
    p.need(can, "nothing to pan at the highest zoom");
    p.on(|e, _, cx| wheel(e, ScrollDelta::Pixels(point(px(-40.), px(-40.))), false, cx));
    let (_, scrolled, still) = origin(p);
    p.need(scrolled != at && (still - zoomed).abs() < 0.001, "a touchpad scroll did not pan, or zoomed");
    p.on(|e, window, cx| {
        let from = middle(e);
        press(e, MouseButton::Left, from, Some(from + point(px(-30.), px(-20.))), window, cx);
    });
    let (_, dragged, _) = origin(p);
    p.need(dragged != scrolled, "a left drag with no tool did not pan");
    p.on(|e, window, cx| e.command(Command::ToggleZoom, window, cx));
    let ok = p.on(|e, _, _| e.view.zoom == 0.);
    p.need(ok, "the percentage did not return to fit");
    format!("fit, Ctrl+wheel x{devices}, wheel, 100%, +, -, scroll and drag pan, fit")
}

fn layouts(p: &mut Probe) -> String {
    for layout in Layout::ALL {
        p.on(|e, window, cx| {
            e.layout = layout;
            e.command(Command::Fit, window, cx);
            e.act(Action::Pick(Tool::Text), cx);
        });
        let fails = p.on(|e, _, _| {
            let (id, size, bars, image) = (e.layout.id(), e.frame.size, bars(e), picture(e));
            let mut fails = Vec::new();
            for (name, bar) in &bars {
                if !inside(bar, size) {
                    fails.push(format!("{id}: the {name} leaves the window"));
                }
                if !apart(bar, &image) {
                    fails.push(format!("{id}: the {name} lies over the image"));
                }
            }
            if let Some((o, _)) = e.frame.options
                && e.frame.margin + 0.5 < o.h - PILL_H
            {
                fails.push(format!("{id}: the picture cannot pan out from under the wrapped options"));
            }
            let find = |name: &str| bars.iter().find(|b| b.0 == name).map(|b| b.1);
            let room = match layout {
                Layout::Floating => e.frame.options_room(),
                Layout::Top => size.0 - 24.,
                _ => 280.,
            };
            match e.options_size {
                None => fails.push(format!("{id}: no text options")),
                Some((w, _)) if w > room + 0.5 => fails.push(format!("{id}: the text options take {w:.0} of {room:.0} px")),
                Some(_) => {}
            }
            if layout == Layout::Floating {
                match (find("options"), find("status")) {
                    (Some(options), Some(zoom)) if apart(&options, &zoom) => {}
                    (None, _) => fails.push("floating: no options pill".into()),
                    _ => fails.push("floating: the options lie under the zoom".into()),
                }
            }
            if layout == Layout::Bottom
                && let Some(tools) = find("tools")
            {
                for under in ["inspector", "status"] {
                    if find(under).is_some_and(|bar| !apart(&tools, &bar)) {
                        fails.push(format!("bottom: the tools lie under the {under}"));
                    }
                }
            }
            fails
        });
        p.fails.extend(fails);
    }
    // Each tool's options, then a selected text's, in the inspector's 280 px.
    let before = p.two_texts("Ag");
    let tools: Vec<Tool> = p.on(|e, _, _| {
        e.layout = Layout::Panels;
        e.sequence()
            .into_iter()
            .flat_map(|entry| match entry {
                Entry::Tool(tool) => vec![tool],
                Entry::Group(_, members) => members,
                Entry::Sep => Vec::new(),
            })
            .collect()
    });
    let wide = |p: &mut Probe, what: String| {
        if let Some((w, _)) = p.on(|e, _, _| e.options_size)
            && w > 280.5
        {
            p.fails.push(format!("{what}: options {w:.0} px wide in the inspector's 280"));
        }
    };
    for tool in tools {
        p.on(|e, _, cx| e.act(Action::Pick(tool), cx));
        wide(p, tool.spec().id.to_owned());
    }
    p.on(|e, window, cx| {
        e.act(Action::Pick(Tool::Edit), cx);
        e.command(Command::Row(0, false), window, cx);
    });
    wide(p, "a selected text".into());
    p.undo_to(before);
    "panels, top, bottom, floating: bars inside the window, image clear, text options fit; every tool's options inside the inspector padding".into()
}

fn chrome(p: &mut Probe) -> String {
    let before = p.two_texts("A");
    let (rows, marks, picked) = p.on(|e, window, cx| {
        e.act(Action::Pick(Tool::Edit), cx);
        e.command(Command::Row(0, false), window, cx);
        (e.drawing.list(&e.marks).len(), e.marks.items().len(), e.drawing.selection().len())
    });
    p.need(rows == marks, format!("the shape list has {rows} rows for {marks} shapes"));
    p.need(picked == 1, format!("a row click selected {picked}"));
    let view = |p: &mut Probe| p.on(|e, _, _| (e.view.zoom, e.stage().scale_of(&e.view), e.stage().place(&e.view).origin));
    p.on(|e, window, cx| e.command(Command::Fit, window, cx));
    let fitted = view(p);
    p.on(|e, window, cx| e.command(Command::Actual, window, cx));
    let (_, actual, _) = view(p);
    let max = p.on(|e, _, _| e.stage().max_zoom());
    p.need((actual - max.min(1.)).abs() < 0.001, format!("1:1 gave {actual:.2}"));
    p.on(|e, window, cx| e.command(Command::Fit, window, cx));
    let ok = view(p) == fitted && fitted.0 == 0.;
    p.need(ok, "Fit after 1:1 is not the fitted view");
    let left = p.on(|e, window, cx| {
        e.drawing.select(&mut e.marks, None);
        e.command(Command::DeleteRow(0), window, cx);
        e.marks.items().len()
    });
    p.need(left + 1 == marks, "a row's trash with nothing selected did not delete that shape");
    let fails = p.on(|e, _, _| {
        e.layout = Layout::Floating;
        let groups = e.sequence().iter().filter(|entry| matches!(entry, Entry::Group(..))).count();
        (groups != 3).then(|| format!("floating: {groups} tool groups, not 3"))
    });
    p.fails.extend(fails);
    // The back button sits in the title pill.
    let fails = p.on(|e, _, _| {
        let (size, f) = (e.frame.size, &e.frame);
        [("back button", f.title), ("whole-image pill", f.whole)]
            .into_iter()
            .filter(|(_, r)| r.w <= 0. || !inside(r, size))
            .map(|(name, _)| format!("floating: the {name} is not inside the window"))
            .collect::<Vec<_>>()
    });
    p.fails.extend(fails);
    p.undo_to(before);
    "shape list, a row's trash, Fit and 1:1; floating: 3 tool groups, back, whole-image pill".into()
}

fn groups(p: &mut Probe) -> String {
    let before = p.two_texts("A");
    p.key("ctrl-a");
    let (selected, all) = p.on(|e, _, _| (e.drawing.selection().len(), e.marks.items().len()));
    p.need(selected == all && all == before + 2, format!("Ctrl+A selected {selected} of {all}"));
    let shown = p.on(|e, window, cx| {
        let shown = !e.session.ocr_mode && !e.drawing.selection().is_empty();
        e.command(Command::Menu(MenuKind::Arrange), window, cx);
        let rows = e.menu.map_or(0, |m| e.menu_items(m.kind).len());
        e.menu = None;
        shown && rows == 4
    });
    p.need(shown, "Duplicate and Arrange are not offered for the selection");
    p.key("ctrl-d");
    let (selected, now) = p.on(|e, _, _| (e.drawing.selection().len(), e.marks.items().len()));
    p.need(now == all + 2 && selected == 2, format!("Ctrl+D left {now} shapes with {selected} selected"));
    p.key("ctrl-shift-[");
    let ok = p.on(|e, _, _| e.drawing.selection().len()) == 2;
    p.need(ok, "Ctrl+Shift+[ lost the selection");
    p.key("ctrl-z");
    let ok = p.on(|e, _, _| e.marks.items().len()) == now;
    p.need(ok, "Ctrl+Shift+[ is not its own undo step");
    p.key("ctrl-z");
    let ok = p.on(|e, _, _| e.marks.items().len()) == all;
    p.need(ok, "the second Ctrl+Z did not take the copies back");
    p.undo_to(before);
    "Ctrl+A, Duplicate and Arrange shown, Ctrl+D, Ctrl+Shift+[, undo".into()
}

fn menu(p: &mut Probe) -> String {
    let before = p.two_texts("MMMM");
    let right = |p: &mut Probe| {
        p.on(|e, window, cx| {
            // Inside the first text, whose corner is where it was placed.
            let at = spot(e, [492., 312.]);
            press(e, MouseButton::Right, at, None, window, cx);
            let size = e.frame.size;
            let whole = e.menu.is_some_and(|m| m.kind == MenuKind::Shape && m.at.is_some_and(|(x, y)| x >= 0. && y >= 0. && x <= size.0 && y <= size.1));
            (whole, e.drawing.selection().len())
        })
    };
    let (open, selected) = right(p);
    p.need(open && selected == 1, format!("a right press on a shape: menu {open}, {selected} selected"));
    p.key("escape");
    let ok = p.on(|e, _, _| e.menu.is_none());
    p.need(ok, "Escape left the menu open");
    p.key("ctrl-a");
    let (open, selected) = right(p);
    p.need(open && selected == 2, format!("a right press on a member of a group: menu {open}, {selected} selected"));
    let now = p.on(|e, window, cx| {
        let duplicate = e.menu_items(MenuKind::Shape).into_iter().find(|item| item.command == Command::Duplicate);
        e.menu = None;
        if let Some(item) = duplicate {
            e.command(item.command, window, cx);
        }
        e.marks.items().len()
    });
    p.need(now == before + 4, format!("the menu's Duplicate left {} shapes, not 4", now - before.min(now)));
    p.undo_to(before);
    "right click opens the whole menu on a shape, keeps a group, Duplicate".into()
}

fn library(p: &mut Probe) -> String {
    let (own, tone) = (presets::own_stickers(), settings::int(p.cx, "stickerTone"));
    let (tool, sticker) = p.on(|e, _, _| (Some(e.drawing.tools.active), e.drawing.sticker_name.clone()));
    presets::set_quick_stickers(Vec::new());
    let defaults = presets::quick_stickers();
    p.need(defaults.iter().all(|s| catalog().index_of(s).is_some()), "a quick default is not in the catalogue");
    let open = |p: &mut Probe| {
        p.on(|e, _, cx| {
            e.act(Action::Pick(Tool::Sticker), cx);
            e.act(Action::AllStickers, cx);
        })
    };
    let pick = |p: &mut Probe, events: Vec<StickerEvent>| {
        p.on(|e, _, cx| {
            for event in events {
                e.sticker_event(event, cx);
            }
            (e.library.is_none(), e.drawing.sticker_name.clone())
        })
    };
    open(p);
    let (ready, shown) = p.on(|e, _, _| e.library.as_ref().map_or((false, Vec::new()), |l| (!l.grid && l.current < l.shown().len(), l.shown())));
    p.need(ready, "the library did not open on the search field with a current cell");
    // A cell the quick row does not hold yet.
    let fresh = shown.iter().position(|&i| !defaults.contains(&catalog().emoji[i])).unwrap_or(0);
    let (closed, name) = pick(p, vec![StickerEvent::Tone(0), StickerEvent::Pick(Some(fresh))]);
    let row = presets::quick_stickers();
    p.need(closed && shown.get(fresh).is_some_and(|&i| catalog().emoji[i] == name) && row.first() == Some(&name), "a click on a cell did not pick it, close and lead the quick row");
    p.need(row.iter().all(|s| stickers::picture(s).is_some()), "a quick chip has no art");
    open(p);
    let at = p.on(|e, _, _| e.library.as_ref().map_or(0, |l| l.current));
    let (closed, name) = pick(p, vec![StickerEvent::Grid(true), StickerEvent::Move(1), StickerEvent::Pick(None)]);
    p.need(closed && shown.get(at + 1).is_some_and(|&i| catalog().emoji[i] == name), "Down, Right, Space did not pick the next cell");
    open(p);
    let none = p.on(|e, _, cx| {
        e.sticker_event(StickerEvent::Query("zqxjv qzxw".into()), cx);
        e.library.as_ref().is_some_and(|l| l.shown().is_empty())
    });
    p.need(none, "a nonsense search lists something");
    let cat = catalog().index_of("🐱");
    let query = cat.map(|i| catalog().names[i].clone()).unwrap_or_default();
    let (closed, name) = pick(p, vec![StickerEvent::Query(query.clone()), StickerEvent::Pick(None)]);
    let first = catalog().shown(&query, 0).first().map(|&i| catalog().emoji[i].clone());
    p.need(closed && cat.is_some() && catalog().shown(&query, 0).contains(&cat.unwrap_or_default()) && first == Some(name), "the cat's name and Return did not pick the first match");
    // The medium tone on the thumbs up.
    let thumb = catalog().index_of("👍").unwrap_or_default();
    let toned = catalog().sticker_at(thumb, 3).to_owned();
    open(p);
    let cell = p.on(|e, _, cx| {
        e.sticker_event(StickerEvent::Group(catalog().group[thumb]), cx);
        e.library.as_ref().and_then(|l| l.shown().iter().position(|&i| i == thumb))
    });
    let (closed, name) = pick(p, vec![StickerEvent::Tone(3), StickerEvent::Pick(cell)]);
    p.need(closed && name == toned && toned != "👍" && settings::int(p.cx, "stickerTone") == 3, "the medium tone did not give the toned thumbs up");
    open(p);
    let again = p.on(|e, _, _| e.library.as_ref().map(|l| (l.shown().get(l.current).copied(), l.tone)));
    p.need(again == Some((Some(thumb), 3)), "the library did not reopen on the toned sticker's cell");
    let row = presets::quick_stickers();
    let held = row.get(2).cloned().unwrap_or_default();
    let cell = p.on(|e, _, cx| {
        let at = catalog().index_of(&held).unwrap_or_default();
        e.sticker_event(StickerEvent::Group(catalog().group[at]), cx);
        e.library.as_ref().and_then(|l| l.shown().iter().position(|&i| i == at))
    });
    let tone_of = catalog().index_of(&held).and_then(|i| catalog().tones[i].iter().position(|t| *t == held)).map_or(0, |t| t + 1);
    let (closed, _) = pick(p, vec![StickerEvent::Tone(tone_of), StickerEvent::Pick(cell)]);
    p.need(closed && presets::quick_stickers() == row, "a pick already in the quick row moved it");
    // Back to the user's row and tone; one more frame lets the editor's memory store them.
    presets::set_quick_stickers(own);
    settings::set(p.cx, "stickerTone", tone as i64);
    p.on(|e, _, cx| {
        e.library = None;
        e.drawing.sticker_name = sticker;
        e.drawing.sticker = None;
        e.act(Action::Pick(tool.unwrap_or(Tool::Select)), cx);
    });
    p.on(|_, _, _| ());
    format!("{} stickers; click, Down+Right+Space, search and Return, skin tone, quick row art and order", catalog().emoji.len())
}

fn redact(p: &mut Probe) -> String {
    // "a@b.co z c@d.eu" as the recogniser would hand it over.
    let glyphs: Vec<Glyph> = "a@b.cozc@d.eu"
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let x = 10. + i as f32 * 12.;
            Glyph { rect: [x, 20., x + 10., 38.], text: c.to_string(), line: 0, space_before: i == 6 || i == 7 }
        })
        .collect();
    let mut kinds = 0;
    for (layout, button, tool, name) in
        [(Layout::Panels, "editorPanelRedact", Tool::Select, "panels"), (Layout::Floating, "editorWholeRedact", Tool::Select, "floating"), (Layout::Panels, "editorToolRedact", Tool::Blur, "Blur options")]
    {
        let glyphs = glyphs.clone();
        p.on(|e, _, cx| {
            e.layout = layout;
            e.act(Action::Pick(tool), cx);
            let base = e.marks.base().clone();
            e.session.seed(&base, glyphs);
        });
        let state = |p: &mut Probe| {
            p.on(|e, _, _| {
                let (counts, redactions) = (sensitive_counts(&e.session.findings), e.marks.redactions());
                (e.review.is_some(), redactions.len(), redactions.iter().filter(|r| r.covered).count(), review::rows(&counts, &redactions).len())
            })
        };
        let has_button = p.on(|e, window, cx| {
            let has = e.redact_at.iter().any(|(id, _)| *id == button);
            e.session(SessionCommand::AutoRedact(button), window, cx);
            has
        });
        p.need(has_button, format!("{name}: no Auto-redact button"));
        let (open, bars, _, rows) = state(p);
        p.need(open && bars == 0 && rows == review::KINDS.len(), format!("{name}: the list opened {open} with {bars} bars and {rows} rows"));
        kinds = rows;
        let placed = p.on(|e, _, _| {
            let (size, at) = (e.frame.size, e.review.as_ref().map(|(r, _)| r.anchor).unwrap_or_default());
            let anchor = [at.origin.x, at.origin.y, at.size.width, at.size.height].map(f32::from);
            let placed = review::place(anchor, size, 400., layout.floating(), None);
            anchor[2] > 0. && placed.x >= 0. && placed.x + placed.width <= size.0 && placed.max_height >= 80.
        });
        p.need(placed, format!("{name}: the list does not fit the window off its button"));
        p.on(|e, _, cx| e.review_event(ReviewEvent::Kind("email", true), cx));
        let (_, bars, covered, rows) = state(p);
        p.need(bars == 2 && covered == 2 && rows == kinds + 2, format!("{name}: e-mail on gave {bars} bars, {rows} rows"));
        let drew = p.on(|e, window, cx| {
            let (count, at, to) = (e.marks.items().len(), spot(e, [1200., 750.]), spot(e, [1400., 900.]));
            press(e, MouseButton::Left, at, Some(to), window, cx);
            e.key(&keystroke("ctrl-a"), window, cx);
            let pen = Tool::Pen.spec().key.map(|k| k.to_string()).unwrap_or_default();
            e.key(&keystroke(&pen), window, cx);
            e.marks.items().len() != count || e.drawing.tools.active != tool
        });
        let ok = state(p).0;
        p.need(ok, format!("{name}: a press on the picture or Ctrl+A closed the list"));
        p.need(!drew, format!("{name}: a drag on the picture drew, or a tool key switched the tool, under the list"));
        p.on(|e, _, cx| {
            if let Some(group) = e.marks.redactions().first().map(|r| r.group) {
                e.review_event(ReviewEvent::Finding(group, false), cx);
            }
        });
        let ok = state(p).2 == 1;
        p.need(ok, format!("{name}: a finding's switch did not uncover it"));
        p.on(|e, _, cx| e.review_event(ReviewEvent::Kind("email", false), cx));
        let (_, bars, _, rows) = state(p);
        p.need(bars == 0 && rows == kinds, format!("{name}: e-mail off left {bars} bars, {rows} rows"));
        p.on(|e, window, cx| {
            e.drawing.select(&mut e.marks, None);
            e.key(&keystroke("escape"), window, cx);
        });
        let closed = p.on(|e, _, _| {
            let closed = e.review.is_none() && !e.session.ocr_mode;
            e.review = None;
            e.session.leave_ocr_mode();
            closed
        });
        p.need(closed, format!("{name}: Escape did not close the list, or left the text mode on"));
    }
    format!("panels, floating, Blur options: {kinds} kinds, nothing covered on open; e-mail on covers and lists 2, a press on the picture and Ctrl+A keep it open, a finding uncovers, off removes, Escape closes")
}

/// Runs the check called `name` (one of `CHECKS`) in an editor window of its own.
pub fn check(name: &'static str, cx: &mut App) -> Task<String> {
    let pointer = cx.background_executor().spawn(async { unisic_capture::pointer_screen() });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let pointer = pointer.await;
        let scale = pointer.as_ref().map_or(1., |p| p.2.clamp(1., 3.));
        cx.update(|cx| on_screen(name, pointer, scale, cx)).await
    })
}

// The picture is wider and taller than any screen's window at `scale`, so the fitted
// view is under 100%: 14 MB of pixels at scale 1, freed with the window.
fn on_screen(name: &'static str, pointer: Option<(String, [i32; 4], f32)>, scale: f32, cx: &mut App) -> Task<String> {
    let opened = super::open_on(test_image((2400. * scale) as u32, (1500. * scale) as u32).into(), None, pointer, cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(window) = opened.await else { return "FAIL (no editor window)".to_owned() };
        // After the first frames, so the stage has its size.
        cx.background_executor().timer(Duration::from_millis(300)).await;
        cx.update(|cx| {
            let layout = window.update(cx, |e, _, _| e.layout).unwrap_or_default();
            let mut p = Probe { window, cx, fails: Vec::new() };
            let done = match name {
                "editor zoom control" => zoom(&mut p),
                "editor layouts" => layouts(&mut p),
                "editor chrome" => chrome(&mut p),
                "editor shape groups" => groups(&mut p),
                "editor shape menu" => menu(&mut p),
                "editor sticker library" => library(&mut p),
                "editor auto-redact review" => redact(&mut p),
                _ => return format!("FAIL (no check called {name})"),
            };
            p.on(|e, _, _| e.layout = layout);
            let fails = p.fails;
            let _ = window.update(cx, |_, window, _| window.remove_window());
            if fails.is_empty() { format!("PASS ({done})") } else { format!("FAIL ({})", fails.join("; ")) }
        })
    })
}

#[cfg(test)]
mod tests {
    #[gpui::test]
    async fn every_check_passes_in_an_editor_of_its_own(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("unisic-edit-checks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        cx.update(|cx| unisic_kit::settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf"))));
        for name in super::CHECKS {
            // No screen asked of the desktop; the test window draws at scale 2.
            let before = cx.update(|cx| cx.leak_detector_snapshot());
            let task = cx.update(|cx| super::on_screen(name, None, 2., cx));
            cx.executor().advance_clock(std::time::Duration::from_millis(400));
            cx.run_until_parked();
            let result = task.await;
            assert!(result.starts_with("PASS"), "{name}: {result}");
            assert!(cx.windows().is_empty(), "{name} left a window open");
            // Checked only when built with GPUI_LEAK_DETECTION set: a closed editor kept
            // alive by a cycle holds its image and stage, 29 MB each time.
            cx.executor().advance_clock(std::time::Duration::from_secs(60));
            cx.run_until_parked();
            cx.update(|cx| cx.assert_no_new_leaks(&before));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
