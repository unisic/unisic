//! The overlay's tools after ToolCatalog.qml: their order, the custom-style icons, the
//! letter shortcuts, the Shapes group, and which of them draw in this port yet.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Edit,
    Pen,
    Line,
    Arrow,
    Measure,
    Rect,
    Ellipse,
    Callout,
    Text,
    Highlight,
    Blur,
    Pixelate,
    SmartErase,
    Magnify,
    Spotlight,
    Eyedropper,
    Step,
}

pub struct Spec {
    pub tool: Tool,
    /// ToolCatalog's id.
    pub id: &'static str,
    pub label: &'static str,
    pub key: Option<char>,
    pub icon: &'static str,
    /// Behind the Shapes chip.
    pub shape: bool,
}

const fn spec(tool: Tool, id: &'static str, label: &'static str, key: Option<char>, icon: &'static str, shape: bool) -> Spec {
    Spec { tool, id, label, key, icon, shape }
}

/// ToolCatalog.tools with `overlay: true`, in its order.
pub const TOOLS: [Spec; 18] = [
    spec(Tool::Select, "select", "Select", None, "select-rectangular", false),
    spec(Tool::Edit, "edit", "Edit shapes", Some('v'), "line-edit", false),
    spec(Tool::Pen, "pen", "Pen", Some('p'), "line-pen", false),
    spec(Tool::Line, "line", "Line", Some('l'), "line-line", true),
    spec(Tool::Arrow, "arrow", "Arrow", Some('a'), "line-arrow", true),
    spec(Tool::Measure, "measure", "Measure", Some('m'), "line-ruler", true),
    spec(Tool::Rect, "rect", "Rectangle", Some('r'), "line-rect", true),
    spec(Tool::Ellipse, "ellipse", "Ellipse", Some('o'), "line-ellipse", true),
    spec(Tool::Callout, "callout", "Callout", Some('d'), "line-callout", true),
    spec(Tool::Text, "text", "Text", Some('t'), "line-text", false),
    spec(Tool::Highlight, "highlight", "Highlight", Some('h'), "line-highlight", false),
    spec(Tool::Blur, "blur", "Blur", Some('b'), "line-blur", false),
    spec(Tool::Pixelate, "pixelate", "Pixelate", Some('x'), "line-pixelate", false),
    spec(Tool::SmartErase, "smarterase", "Smart eraser", Some('e'), "line-eraser", false),
    spec(Tool::Magnify, "magnify", "Magnifier", Some('z'), "line-magnify", false),
    spec(Tool::Spotlight, "spotlight", "Spotlight", Some('s'), "line-spotlight", false),
    spec(Tool::Eyedropper, "eyedropper", "Eyedropper", Some('i'), "line-eyedropper", false),
    spec(Tool::Step, "step", "Step marker", Some('n'), "line-step", false),
];

impl Tool {
    pub fn spec(self) -> &'static Spec {
        TOOLS.iter().find(|s| s.tool == self).expect("every tool is in TOOLS")
    }

    /// Whether this port draws with it; the others show, disabled.
    pub fn works(self) -> bool {
        matches!(
            self,
            Tool::Select | Tool::Pen | Tool::Line | Tool::Arrow | Tool::Rect | Tool::Ellipse | Tool::Highlight | Tool::Step
                | Tool::Blur | Tool::Pixelate | Tool::Magnify | Tool::Spotlight | Tool::Text | Tool::Callout
                | Tool::Measure | Tool::Eyedropper | Tool::SmartErase
        )
    }

    /// Whether ToolPropsBar shows it a stroke colour, and a width (ToolCatalog's props).
    pub fn has_stroke(self) -> bool {
        self.works() && !matches!(self, Tool::Select | Tool::Blur | Tool::Pixelate | Tool::Spotlight | Tool::SmartErase)
    }

    pub fn has_width(self) -> bool {
        self.works() && !matches!(self, Tool::Select | Tool::Step | Tool::Blur | Tool::Spotlight | Tool::Text | Tool::Eyedropper | Tool::SmartErase)
    }

    pub fn for_key(key: &str) -> Option<Tool> {
        let mut chars = key.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else { return None };
        TOOLS.iter().find(|s| s.key == Some(c.to_ascii_lowercase())).map(|s| s.tool)
    }
}

/// The active tool, and the shape the Shapes chip goes back to (rect at first).
pub struct Tools {
    pub active: Tool,
    pub shape: Tool,
}

impl Default for Tools {
    fn default() -> Self {
        Tools { active: Tool::Select, shape: Tool::Rect }
    }
}

impl Tools {
    pub fn pick(&mut self, tool: Tool) {
        if !tool.works() {
            return;
        }
        self.active = tool;
        if tool.spec().shape {
            self.shape = tool;
        }
    }

    pub fn shapes_active(&self) -> bool {
        self.active.spec().shape
    }

    /// The Shapes chip: off goes back to Select, on picks the last shape.
    pub fn toggle_shapes(&mut self) {
        self.active = if self.shapes_active() { Tool::Select } else { self.shape };
    }
}

/// The main row: each tool in order, the Shapes group as one chip where its first
/// member stands (mainRowModel).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Chip {
    Tool(Tool),
    Shapes,
}

pub fn main_row() -> impl Iterator<Item = Chip> {
    let first_shape = TOOLS.iter().position(|s| s.shape);
    TOOLS.iter().enumerate().filter_map(move |(i, s)| match s.shape {
        false => Some(Chip::Tool(s.tool)),
        true => (Some(i) == first_shape).then_some(Chip::Shapes),
    })
}

pub fn shapes() -> impl Iterator<Item = Tool> {
    TOOLS.iter().filter(|s| s.shape).map(|s| s.tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_unique_letters() {
        let keys: Vec<char> = TOOLS.iter().filter_map(|s| s.key).collect();
        for (i, k) in keys.iter().enumerate() {
            assert!(k.is_ascii_lowercase() && !keys[i + 1..].contains(k), "{k}");
        }
        assert_eq!(Tool::for_key("r"), Some(Tool::Rect));
        assert_eq!(Tool::for_key("N"), Some(Tool::Step));
        assert_eq!(Tool::for_key("w"), None);
        assert_eq!(Tool::for_key("space"), None);
    }

    #[test]
    fn shapes_collapse_into_one_chip() {
        let row: Vec<Chip> = main_row().collect();
        assert_eq!(row.len(), 13);
        assert_eq!(row[..4], [Chip::Tool(Tool::Select), Chip::Tool(Tool::Edit), Chip::Tool(Tool::Pen), Chip::Shapes]);
        assert_eq!(row[12], Chip::Tool(Tool::Step));
        assert_eq!(shapes().count(), 6);
    }

    #[test]
    fn shapes_chip_remembers_the_last_shape() {
        let mut t = Tools::default();
        t.toggle_shapes();
        assert_eq!(t.active, Tool::Rect);
        t.pick(Tool::Arrow);
        t.toggle_shapes();
        assert_eq!(t.active, Tool::Select);
        t.pick(Tool::Pen);
        t.toggle_shapes();
        assert_eq!(t.active, Tool::Arrow);
        t.pick(Tool::Edit);
        assert_eq!(t.active, Tool::Arrow, "a tool this port lacks stays unpicked");
    }

    #[test]
    fn props_follow_the_catalog() {
        assert!(Tool::Pen.has_width() && Tool::Highlight.has_width() && Tool::Ellipse.has_width());
        assert!(Tool::Step.has_stroke() && !Tool::Step.has_width());
        assert!(!Tool::Select.has_stroke() && !Tool::Blur.has_stroke() && !Tool::Blur.has_width());
        assert!(Tool::Pixelate.has_width() && !Tool::Pixelate.has_stroke() && Tool::Magnify.has_stroke());
    }
}
