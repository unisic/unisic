//! The scripted drawing behind UNISIC_GPUI_REGION_DRAW and UNISIC_GPUI_EDITOR_DRAW: entries
//! split by semicolons, each a tool id, optional words and points. The overlay and the
//! editor each document their own switch.

use crate::{Drawing, TOOLS, Tool, tools::CROP};
use unisic_annotate::{Annotations, Color, Head, Mods, Point};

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
        .chain([&CROP])
        .find(|s| s.id == id)
        .map(|s| s.tool)
        .ok_or_else(|| format!("no tool {id:?}"))?;
    let mut stroke = Stroke { tool, color: None, width: None, points: Vec::new(), drag: false, mods: Mods::default(), round: false, boxed: false, delete: false, fill: false, head: None, size: None, typed: None, text };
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
        } else if let Some(v) = w.strip_prefix("size=") {
            stroke.size = Some(v.parse().map_err(|_| format!("bad size {w:?}"))?);
        } else if let Some(v) = w.strip_prefix("type=") {
            stroke.typed = Some(v.to_owned());
        } else if w == "shift" {
            stroke.mods.shift = true;
        } else if w == "alt" {
            stroke.mods.alt = true;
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

impl Stroke {
    /// Plays the entry on `marks`, its points in image pixels, the way the pointer and the
    /// keys would. `letters` is the caller's tool shortcuts, for `type=`.
    pub fn run<B: Clone>(&self, d: &mut Drawing, marks: &mut Annotations<B>, bounds: [f32; 4], letters: fn(&str) -> Option<Tool>, pixel: impl Fn(Point) -> Option<Color> + Copy) {
        d.tools.pick(self.tool);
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
        let points: Vec<Point> = self.points.iter().map(|&(x, y)| [x as f32, y as f32]).collect();
        // A step marker per point; any other tool drags from the first point through the rest.
        if self.tool == Tool::Step && !self.drag {
            for &p in &points {
                d.press(marks, bounds, p, self.mods, pixel);
                d.release(marks, bounds, p, self.mods);
            }
        } else if let [first, rest @ ..] = &points[..] {
            d.press(marks, bounds, *first, self.mods, pixel);
            rest.iter().for_each(|&p| _ = d.move_to(marks, bounds, p, true, self.mods));
            d.release(marks, bounds, *rest.last().unwrap_or(first), self.mods);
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
        assert_eq!(s[0], Stroke { tool: Tool::Rect, color: Some([255, 0, 0, 255]), width: Some(4.), points: vec![(10., 10.), (200., 120.)], drag: false, mods: Mods::default(), round: false, boxed: false, delete: false, fill: false, head: None, size: None, typed: None, text: None });
        assert_eq!(s[1].points, [(60.5, 60.)]);
        assert_eq!(s[2].tool, Tool::Arrow);
        assert!(parse_draw("step drag 5,5 60,40").unwrap()[0].drag);
        assert_eq!(parse_draw("rect shift alt 5,5 60,40").unwrap()[0].mods, Mods { shift: true, alt: true });
        assert_eq!(parse_draw(r#"text 5,5 "a b\nc" ; pen"#).unwrap()[0].text.as_deref(), Some("a b\nc"));
        assert!(parse_draw(r#"text 5,5 "a"#).is_err());
        assert!(parse_draw("blob 1,1").is_err());
        assert!(parse_draw("pen #ff00 1,1").is_err());
        assert!(parse_draw("pen 1,x").is_err());
    }
}
