//! The scripted drawing behind UNISIC_REGION_DRAW and UNISIC_EDITOR_DRAW: entries
//! split by semicolons, each a tool id, optional words and points. The overlay and the
//! editor each document their own switch.

use crate::draw::{HighlightMode, Set};
use crate::{Drawing, TOOLS, Tool};
use unisic_annotate::{Annotations, Arrange, Color, Head, Mods, Point};

/// A word that is not a drag: an option set before it, or what happens to the selection after.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// `mode=freehand|rect|text`: the highlighter's mode.
    Mode(HighlightMode),
    /// `font=N`, `bold`, `italic`, `underline`, `outline`, `plate`, `fillcolor=#rrggbb`.
    Set(Set),
    /// `dbl`: a double click on the first point instead of a drag.
    DoubleClick,
    /// `all`: Ctrl+A.
    All,
    /// `dup`.
    Duplicate,
    /// `front`, `forward`, `backward`, `back`.
    Arrange(Arrange),
    /// `nudge=dx,dy`.
    Nudge(Point),
    /// `rotate=deg`.
    Rotate(f32),
}

#[derive(Debug, PartialEq)]
pub struct Stroke {
    pub tool: Tool,
    pub color: Option<[u8; 4]>,
    pub width: Option<f32>,
    pub points: Vec<(f64, f64)>,
    /// `drag`: one drag through the points, for a tool that otherwise clicks each.
    pub drag: bool,
    pub mods: Mods,
    pub round: bool,
    pub boxed: bool,
    /// `delete`: the Delete key after the drag.
    pub delete: bool,
    pub fill: bool,
    pub head: Option<Head>,
    /// `size=N`: the step marker size.
    pub size: Option<f32>,
    /// `type=13`: these keys pressed once the tool is picked, to type a width.
    pub typed: Option<String>,
    pub text: Option<String>,
    pub ops: Vec<Op>,
}

pub fn parse_draw(spec: &str) -> Result<Vec<Stroke>, String> {
    spec.split(';').filter(|e| !e.trim().is_empty()).map(parse_stroke).collect()
}

fn parse_stroke(entry: &str) -> Result<Stroke, String> {
    let (entry, text) = match entry.split_once('"') {
        Some((head, rest)) => (head, Some(rest.rsplit_once('"').ok_or("unclosed text")?.0.replace("\\n", "\n"))),
        None => (entry, None),
    };
    let mut words = entry.split_whitespace();
    let id = words.next().unwrap_or_default();
    let tool = TOOLS
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.tool)
        .ok_or_else(|| format!("no tool {id:?}"))?;
    let mut stroke = Stroke { tool, color: None, width: None, points: Vec::new(), drag: false, mods: Mods::default(), round: false, boxed: false, delete: false, fill: false, head: None, size: None, typed: None, text, ops: Vec::new() };
    for w in words {
        if w == "drag" {
            stroke.drag = true;
        } else if w == "round" {
            stroke.round = true;
        } else if w == "box" {
            stroke.boxed = true;
        } else if w == "delete" {
            stroke.delete = true;
        } else if w == "fill" {
            stroke.fill = true;
        } else if w == "open" {
            stroke.head = Some(Head::Open);
        } else if w == "both" {
            stroke.head = Some(Head::Both);
        } else if w == "both-open" {
            stroke.head = Some(Head::BothOpen);
        } else if let Some(v) = w.strip_prefix("size=") {
            stroke.size = Some(v.parse().map_err(|_| format!("bad size {w:?}"))?);
        } else if let Some(v) = w.strip_prefix("type=") {
            stroke.typed = Some(v.to_owned());
        } else if w == "shift" {
            stroke.mods.shift = true;
        } else if w == "alt" {
            stroke.mods.alt = true;
        } else if w == "ctrl" {
            stroke.mods.ctrl = true;
        } else if let Some(op) = parse_op(w)? {
            stroke.ops.push(op);
        } else if let Some(hex) = w.strip_prefix('#') {
            let v = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6).ok_or_else(|| format!("bad colour {w:?}"))?;
            stroke.color = Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]);
        } else if let Some((x, y)) = w.split_once(',') {
            let p = (x.parse(), y.parse());
            let (Ok(x), Ok(y)) = p else { return Err(format!("bad point {w:?}")) };
            stroke.points.push((x, y));
        } else {
            stroke.width = Some(w.parse().map_err(|_| format!("bad width {w:?}"))?);
        }
    }
    Ok(stroke)
}

fn parse_op(w: &str) -> Result<Option<Op>, String> {
    let bad = || format!("bad value {w:?}");
    let (name, value) = w.split_once('=').unwrap_or((w, ""));
    Ok(Some(match name {
        "dbl" => Op::DoubleClick,
        "all" => Op::All,
        "dup" => Op::Duplicate,
        "front" => Op::Arrange(Arrange::ToFront),
        "forward" => Op::Arrange(Arrange::Forward),
        "backward" => Op::Arrange(Arrange::Backward),
        "back" => Op::Arrange(Arrange::ToBack),
        "bold" => Op::Set(Set::Bold(true)),
        "italic" => Op::Set(Set::Italic(true)),
        "underline" => Op::Set(Set::Underline(true)),
        "outline" => Op::Set(Set::Outline(true)),
        "plate" => Op::Set(Set::TextBg(true)),
        "font" => Op::Set(Set::FontSize(value.parse().map_err(|_| bad())?)),
        "radius" => Op::Set(Set::Radius(value.parse().map_err(|_| bad())?)),
        "rotate" => Op::Rotate(value.parse().map_err(|_| bad())?),
        "mode" => Op::Mode(match value {
            "freehand" => HighlightMode::Freehand,
            "rect" => HighlightMode::Rect,
            "text" => HighlightMode::Text,
            "underline" => HighlightMode::Underline,
            _ => return Err(bad()),
        }),
        "fillcolor" => {
            let hex = value.strip_prefix('#').filter(|h| h.len() == 6).ok_or_else(bad)?;
            let v = u32::from_str_radix(hex, 16).map_err(|_| bad())?;
            Op::Set(Set::FillColor([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]))
        }
        "nudge" => {
            let (x, y) = value.split_once(',').ok_or_else(bad)?;
            Op::Nudge([x.parse().map_err(|_| bad())?, y.parse().map_err(|_| bad())?])
        }
        _ => return Ok(None),
    }))
}

impl Stroke {
    /// Plays the entry on `marks`, its points in image pixels, the way the pointer and the
    /// keys would. `letters` is the caller's tool shortcuts, for `type=`.
    pub fn run<B: Clone>(&self, d: &mut Drawing, marks: &mut Annotations<B>, bounds: [f32; 4], letters: fn(&str) -> Option<Tool>, pixel: impl Fn(Point) -> Option<Color> + Copy) {
        d.pick(marks, self.tool);
        d.color = self.color.or(d.color);
        d.width = self.width.unwrap_or(d.width);
        d.spot_round |= self.round;
        d.measure_box |= self.boxed;
        d.fill = self.fill;
        d.head = self.head.unwrap_or(d.head);
        d.step_size = self.size.unwrap_or(d.step_size);
        for key in self.typed.iter().flat_map(|t| t.chars()) {
            d.key(&gpui::Keystroke { modifiers: Default::default(), key: key.to_string(), key_char: None }, letters, marks, bounds);
        }
        for op in &self.ops {
            match op {
                Op::Mode(mode) => d.highlight_mode = *mode,
                Op::Set(set) => d.set(marks, set.clone()),
                _ => {}
            }
        }
        let points: Vec<Point> = self.points.iter().map(|&(x, y)| [x as f32, y as f32]).collect();
        // A step marker per point; any other tool drags from the first point through the rest.
        if self.ops.contains(&Op::DoubleClick) {
            points.first().map(|&p| d.double_click(marks, bounds, p));
        } else if self.tool == Tool::Step && !self.drag {
            for &p in &points {
                d.press(marks, bounds, p, self.mods, pixel);
                d.release(marks, bounds, p, self.mods);
            }
        } else if let [first, rest @ ..] = &points[..] {
            d.press(marks, bounds, *first, self.mods, pixel);
            rest.iter().for_each(|&p| _ = d.move_to(marks, bounds, p, true, self.mods));
            d.release(marks, bounds, *rest.last().unwrap_or(first), self.mods);
        }
        for op in &self.ops {
            match *op {
                Op::All => d.select_all(marks),
                Op::Duplicate => _ = d.duplicate_selected(marks),
                Op::Arrange(to) => _ = d.arrange_selected(marks, to),
                Op::Nudge(by) => _ = d.nudge(marks, by),
                Op::Rotate(deg) => _ = d.rotate_selected(marks, deg),
                Op::Mode(_) | Op::Set(_) | Op::DoubleClick => {}
            }
        }
        if self.delete {
            d.delete_selected(marks);
        }
        if let Some(text) = &self.text {
            d.edit_type(text);
            d.edit_commit(marks, bounds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_spec() {
        let s = parse_draw("rect #ff0000 4 10,10 200,120; step 60.5,60 ; arrow").unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(s[0], Stroke { tool: Tool::Rect, color: Some([255, 0, 0, 255]), width: Some(4.), points: vec![(10., 10.), (200., 120.)], drag: false, mods: Mods::default(), round: false, boxed: false, delete: false, fill: false, head: None, size: None, typed: None, text: None, ops: Vec::new() });
        assert_eq!(s[1].points, [(60.5, 60.)]);
        assert_eq!(s[2].tool, Tool::Arrow);
        assert!(parse_draw("step drag 5,5 60,40").unwrap()[0].drag);
        assert_eq!(parse_draw("rect shift alt 5,5 60,40").unwrap()[0].mods, Mods { shift: true, alt: true, ctrl: false });
        assert_eq!(parse_draw(r#"text 5,5 "a b\nc" ; pen"#).unwrap()[0].text.as_deref(), Some("a b\nc"));
        assert!(parse_draw(r#"text 5,5 "a"#).is_err());
        assert!(parse_draw("blob 1,1").is_err());
        assert!(parse_draw("pen #ff00 1,1").is_err());
        assert!(parse_draw("pen 1,x").is_err());
        let ops = parse_draw("edit ctrl 5,5 dup back nudge=3,-4 rotate=15 font=30 mode=rect fillcolor=#102030").unwrap().remove(0);
        assert!(ops.mods.ctrl);
        assert_eq!(ops.ops, [Op::Duplicate, Op::Arrange(Arrange::ToBack), Op::Nudge([3., -4.]), Op::Rotate(15.), Op::Set(Set::FontSize(30.)), Op::Mode(HighlightMode::Rect), Op::Set(Set::FillColor([16, 32, 48, 255]))]);
        assert!(parse_draw("edit nudge=3").is_err() && parse_draw("highlight mode=wavy").is_err());
    }

    #[test]
    fn a_script_edits_what_it_drew() {
        let (mut d, mut marks, b) = (Drawing::default(), <Annotations>::default(), [0., 0., 300., 300.]);
        let script = r#"rect 10,10 110,60; edit 60,10 60,10 dup nudge=5,0 back; text font=30 bold 200,200 "hi"; edit dbl 205,210 "!""#;
        for s in parse_draw(script).unwrap() {
            s.run(&mut d, &mut marks, b, Tool::for_key, |_| None);
        }
        let items = marks.items();
        // The copy went 16 px down and right, 5 more to the right, then under the original.
        assert_eq!(items.iter().map(|i| i.bounds()[0]).collect::<Vec<_>>(), [31., 10., 200.]);
        // Reopened, the words were selected and what was typed took their place.
        assert_eq!(items[2].shape, unisic_annotate::Shape::Text { at: [200., 200.], text: "!".into() });
        assert!(items[2].size == 30. && items[2].style.bold);
    }
}
