//! ToolCatalog.qml: the tools in the overlay's order with their icons, letter shortcuts and
//! options, the overlay's Shapes group, and the editor's rail and floating-bar sequences.

use unisic_i18n::trc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    /// AnnotationCanvas's None: on the overlay the pointer selects the region.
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
    /// The editor's only: drags out what Crop keeps.
    Crop,
    /// The editor's only: drags a band of columns or rows out of the picture.
    CutOut,
    /// The editor's only: stamps the pointer or an emoji.
    Sticker,
}

/// What ToolPropsBar shows for a tool (ToolCatalog's `props`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prop {
    Stroke,
    Width,
    Arrowhead,
    MeasureMode,
    Fill,
    Font,
    HighlightMode,
    SpotlightShape,
    StepSize,
    Sticker,
}

/// Where a tool is offered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Context {
    Overlay,
    Editor,
}

pub struct Spec {
    pub tool: Tool,
    /// ToolCatalog's id.
    pub id: &'static str,
    pub label: &'static str,
    pub key: Option<char>,
    /// The "custom" style's line glyph (the system one where the catalog has no glyph).
    pub icon: &'static str,
    /// The "system" style's freedesktop name.
    pub system_icon: &'static str,
    pub overlay: bool,
    pub editor: bool,
    /// Whether the hidden-tools setting may take it off the bars.
    pub hideable: bool,
    /// Behind the overlay's Shapes chip.
    pub shape: bool,
    pub props: &'static [Prop],
}

const fn spec(tool: Tool, id: &'static str, label: &'static str, key: char, icons: [&'static str; 2], shape: bool, props: &'static [Prop]) -> Spec {
    let editor_only = matches!(tool, Tool::Crop | Tool::CutOut | Tool::Sticker);
    Spec { tool, id, label, key: Some(key), icon: icons[1], system_icon: icons[0], overlay: !editor_only, editor: true, hideable: true, shape, props }
}

use Prop::*;

/// ToolCatalog.tools, in its order (the overlay toolbar's).
pub const TOOLS: [Spec; 21] = [
    Spec { tool: Tool::Select, id: "select", label: "Select", key: None, icon: "select-rectangular", system_icon: "select-rectangular", overlay: true, editor: false, hideable: false, shape: false, props: &[] },
    spec(Tool::Edit, "edit", "Edit shapes", 'v', ["hand-pointing", "line-edit"], false, &[]),
    spec(Tool::Pen, "pen", "Pen", 'p', ["draw-freehand", "line-pen"], false, &[Stroke, Width]),
    spec(Tool::Line, "line", "Line", 'l', ["draw-line", "line-line"], true, &[Stroke, Width]),
    spec(Tool::Arrow, "arrow", "Arrow", 'a', ["draw-arrow", "line-arrow"], true, &[Stroke, Width, Arrowhead]),
    spec(Tool::Measure, "measure", "Measure", 'm', ["measure", "line-ruler"], true, &[MeasureMode, Stroke, Width]),
    spec(Tool::Rect, "rect", "Rectangle", 'r', ["draw-rectangle", "line-rect"], true, &[Stroke, Width, Fill]),
    spec(Tool::Ellipse, "ellipse", "Ellipse", 'o', ["draw-ellipse", "line-ellipse"], true, &[Stroke, Width, Fill]),
    // Not "dialog-information": a system icon theme would take that name over.
    spec(Tool::Callout, "callout", "Callout", 'd', ["callout", "line-callout"], true, &[Stroke, Width, Fill]),
    spec(Tool::Text, "text", "Text", 't', ["draw-text", "line-text"], false, &[Stroke, Font]),
    spec(Tool::Highlight, "highlight", "Highlight", 'h', ["draw-highlight", "line-highlight"], false, &[HighlightMode, Stroke, Width]),
    spec(Tool::Blur, "blur", "Blur", 'b', ["blur", "line-blur"], false, &[]),
    spec(Tool::Pixelate, "pixelate", "Pixelate", 'x', ["pixelate", "line-pixelate"], false, &[Width]),
    spec(Tool::SmartErase, "smarterase", "Smart eraser", 'e', ["draw-eraser", "line-eraser"], false, &[]),
    spec(Tool::Magnify, "magnify", "Magnifier", 'z', ["magnify", "line-magnify"], false, &[Stroke, Width]),
    spec(Tool::Spotlight, "spotlight", "Spotlight", 's', ["spotlight", "line-spotlight"], false, &[SpotlightShape]),
    spec(Tool::Eyedropper, "eyedropper", "Eyedropper", 'i', ["color-picker", "line-eyedropper"], false, &[Stroke]),
    spec(Tool::Step, "step", "Step marker", 'n', ["number", "line-step"], false, &[Stroke, StepSize]),
    spec(Tool::Crop, "crop", "Crop", 'c', ["transform-crop", "line-crop"], false, &[]),
    spec(Tool::CutOut, "cutout", "Cut out", 'k', ["cut", "line-cut"], false, &[]),
    spec(Tool::Sticker, "sticker", "Sticker", 'g', ["sticker", "line-sticker"], false, &[Sticker]),
];

/// One folded chip of the editor's floating bar (editorGroups).
#[derive(Debug, PartialEq)]
pub struct Group {
    pub id: &'static str,
    pub label: &'static str,
    /// None: the chip shows its active (or first) member's icon.
    pub icon: Option<&'static str>,
    pub members: &'static [&'static str],
}

impl Group {
    /// The label in the interface's language.
    pub fn name(&self) -> &'static str {
        trc("ToolCatalog", self.label)
    }
}

pub const EDITOR_GROUPS: [Group; 3] = [
    Group { id: "shapes", label: "Shapes", icon: None, members: &["rect", "ellipse", "line", "callout"] },
    Group { id: "hide", label: "Hide", icon: None, members: &["blur", "pixelate", "smarterase"] },
    Group { id: "more", label: "More tools", icon: Some("line-more-tools"), members: &["magnify", "spotlight", "measure", "eyedropper", "cutout", "sticker"] },
];

/// The overlay's one group chip (ToolCatalog.groups).
pub const SHAPES_GROUP: (&str, &str, &str) = ("shapes", "shapes", "Shapes");

/// "|" starts a section, "@id" is a folded group.
const EDITOR_RAIL: &[&str] = &[
    "edit", "|", "pen", "line", "arrow", "rect", "ellipse", "callout", "|", "text", "step", "highlight", "|", "blur", "pixelate", "smarterase", "|",
    "magnify", "spotlight", "measure", "eyedropper", "|", "crop", "cutout", "sticker",
];
const EDITOR_BAR: &[&str] = &["edit", "|", "pen", "arrow", "@shapes", "text", "step", "highlight", "@hide", "|", "crop", "@more"];

/// One chip, folded group or divider of an editor layout.
#[derive(Debug, PartialEq)]
pub enum Entry {
    Tool(Tool),
    Group(&'static Group, Vec<Tool>),
    Sep,
}

/// isHidden: whether `id` is in the comma-separated hidden-tools setting.
pub fn is_hidden(id: &str, hidden: &str) -> bool {
    hidden.split(',').any(|h| h == id)
}

/// visibleFor: the tools `ctx` offers, without the hideable ones the setting hides.
pub fn visible_for(ctx: Context, hidden: &str) -> impl Iterator<Item = &'static Spec> {
    TOOLS.iter().filter(move |s| s.in_context(ctx) && !(s.hideable && is_hidden(s.id, hidden)))
}

/// editorSequence: the panels rail (every tool) or the floating bar (groups folded). Hidden
/// tools and emptied groups drop out, a group of one is a plain chip, dividers never lead,
/// trail or double, and a tool neither list names still gets a chip at the end.
pub fn editor_sequence(floating: bool, hidden: &str) -> Vec<Entry> {
    let shown: Vec<&Spec> = visible_for(Context::Editor, hidden).collect();
    let find = |id: &str| shown.iter().find(|s| s.id == id).map(|s| s.tool);
    let (mut out, mut placed, mut sep) = (Vec::new(), Vec::new(), false);
    let push = |out: &mut Vec<Entry>, sep: &mut bool, e: Entry| {
        if std::mem::take(sep) && !out.is_empty() {
            out.push(Entry::Sep);
        }
        out.push(e);
    };
    for &e in if floating { EDITOR_BAR } else { EDITOR_RAIL } {
        if e == "|" {
            sep = true;
        } else if let Some(group) = e.strip_prefix('@').and_then(|id| EDITOR_GROUPS.iter().find(|g| g.id == id)) {
            placed.extend(group.members);
            let mut members: Vec<Tool> = group.members.iter().filter_map(|m| find(m)).collect();
            match members.len() {
                0 => {}
                1 => push(&mut out, &mut sep, Entry::Tool(members.remove(0))),
                _ => push(&mut out, &mut sep, Entry::Group(group, members)),
            }
        } else {
            placed.push(e);
            if let Some(tool) = find(e) {
                push(&mut out, &mut sep, Entry::Tool(tool));
            }
        }
    }
    for s in shown.iter().filter(|s| !placed.contains(&s.id)) {
        push(&mut out, &mut sep, Entry::Tool(s.tool));
    }
    out
}

/// editorGroupOf: the floating bar's group that folds `tool`.
pub fn editor_group_of(tool: Tool) -> Option<&'static Group> {
    EDITOR_GROUPS.iter().find(|g| g.members.contains(&tool.spec().id))
}

/// toolForShortcut: hidden tools stay reachable by their letter.
pub fn tool_for_shortcut(key: &str, ctx: Context) -> Option<Tool> {
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    TOOLS.iter().find(|s| s.in_context(ctx) && s.key == Some(c.to_ascii_lowercase())).map(|s| s.tool)
}

/// contextProps: a selected mark shows its own tool's options under any active tool; with
/// none selected the Edit tool shows nothing and any other tool its own.
pub fn context_props(tool: Tool, selected: Option<Tool>) -> &'static [Prop] {
    match (selected, tool) {
        (Some(s), _) => s.spec().props,
        (None, Tool::Edit) => &[],
        (None, t) => t.spec().props,
    }
}

/// The editor's chips in the catalog's order (visibleFor "editor", nothing hidden).
pub fn editor_tools() -> impl Iterator<Item = &'static Spec> {
    visible_for(Context::Editor, "")
}

impl Spec {
    pub fn in_context(&self, ctx: Context) -> bool {
        match ctx {
            Context::Overlay => self.overlay,
            Context::Editor => self.editor,
        }
    }

    /// toolIconName: with the system style a non-empty override wins, then the system name;
    /// the custom style always shows the bundled glyph.
    pub fn icon_for<'a>(&'a self, system: bool, overridden: Option<&'a str>) -> &'a str {
        match (system, overridden) {
            (true, Some(name)) if !name.is_empty() => name,
            (true, _) => self.system_icon,
            (false, _) => self.icon,
        }
    }

    /// The label in the interface's language.
    pub fn name(&self) -> &'static str {
        trc("ToolCatalog", self.label)
    }

    /// labelWithShortcut: the hover tip.
    pub fn label_with_shortcut(&self) -> String {
        self.key.map_or(self.name().to_owned(), |k| format!("{} ({})", self.name(), k.to_ascii_uppercase()))
    }
}

/// The chips' icon set: editorIconStyle, and editorToolIcons (tool id to icon name) for the
/// system style. Read once a frame by whoever draws chips.
#[derive(Default)]
pub struct Icons {
    system: bool,
    overrides: serde_json::Map<String, serde_json::Value>,
    assets: Option<std::sync::Arc<dyn gpui::AssetSource>>,
}

impl Icons {
    pub fn new(style: &str, overrides: &str) -> Icons {
        Icons { system: style == "system", overrides: serde_json::from_str(overrides).unwrap_or_default(), assets: None }
    }

    pub fn read(cx: &gpui::App) -> Icons {
        let s = unisic_kit::settings::get(cx);
        Icons { assets: Some(cx.asset_source().clone()), ..Icons::new(&s.editor_icon_style(), &s.editor_tool_icons()) }
    }

    /// `t`'s ToolChip with an `icon` px glyph: the system style asks the desktop's icon
    /// theme first (UIcon's iconStyle), the custom style draws the bundled glyph.
    pub fn chip(&self, t: Tool, icon: f32, label: impl Into<gpui::SharedString>, active: bool, enabled: bool) -> unisic_kit::anim::Animated<gpui::Stateful<gpui::Div>> {
        let name = self.of(t);
        if !self.system {
            return unisic_kit::kit::tool_chip(name, icon, label, active, enabled);
        }
        let bundled = || self.assets.as_ref().is_some_and(|a| matches!(a.load(&format!("icons/{name}.svg")), Ok(Some(_))));
        unisic_kit::kit::system_tool_chip(name.clone(), icon, label, active, enabled, bundled)
    }

    /// toolIconName for `t`.
    pub fn of(&self, t: Tool) -> gpui::SharedString {
        let s = t.spec();
        s.icon_for(self.system, self.overrides.get(s.id).and_then(|v| v.as_str())).to_owned().into()
    }
}

impl Tool {
    pub fn spec(self) -> &'static Spec {
        TOOLS.iter().find(|s| s.tool == self).expect("every tool is in TOOLS")
    }

    pub fn has(self, prop: Prop) -> bool {
        self.spec().props.contains(&prop)
    }

    pub fn has_stroke(self) -> bool {
        self.has(Prop::Stroke)
    }

    pub fn has_width(self) -> bool {
        self.has(Prop::Width)
    }

    pub fn has_fill(self) -> bool {
        self.has(Prop::Fill)
    }

    /// The overlay's letters.
    pub fn for_key(key: &str) -> Option<Tool> {
        tool_for_shortcut(key, Context::Overlay)
    }

    pub fn editor_key(key: &str) -> Option<Tool> {
        tool_for_shortcut(key, Context::Editor)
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

/// Tools `hidden` names drop out, and so does the Shapes chip once all its members have.
pub fn main_row(hidden: &str) -> impl Iterator<Item = Chip> {
    let mut shapes_placed = false;
    visible_for(Context::Overlay, hidden).filter_map(move |s| match s.shape {
        false => Some(Chip::Tool(s.tool)),
        true => (!std::mem::replace(&mut shapes_placed, true)).then_some(Chip::Shapes),
    })
}

/// The Shapes group's members `hidden` leaves on the overlay.
pub fn shapes(hidden: &str) -> impl Iterator<Item = Tool> {
    visible_for(Context::Overlay, hidden).filter(|s| s.shape).map(|s| s.tool)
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
    fn every_label_is_translated() {
        let labels = TOOLS.iter().map(|s| s.label).chain(EDITOR_GROUPS.iter().map(|g| g.label));
        for label in labels {
            assert!(unisic_i18n::known("ToolCatalog", "", label), "{label}");
        }
    }

    #[test]
    fn shapes_collapse_into_one_chip() {
        let row: Vec<Chip> = main_row("").collect();
        assert_eq!(row.len(), 13);
        assert_eq!(row[..4], [Chip::Tool(Tool::Select), Chip::Tool(Tool::Edit), Chip::Tool(Tool::Pen), Chip::Shapes]);
        assert_eq!(row[12], Chip::Tool(Tool::Step));
        assert_eq!(shapes("").count(), 6);
    }

    #[test]
    fn hidden_tools_leave_the_overlay_bar_but_select_stays() {
        let row: Vec<Chip> = main_row("select,pen,blur").collect();
        assert_eq!(row[..3], [Chip::Tool(Tool::Select), Chip::Tool(Tool::Edit), Chip::Shapes]);
        assert!(!row.contains(&Chip::Tool(Tool::Blur)));
        let shapes_ids: Vec<&str> = shapes("").map(|t| t.spec().id).collect();
        let all = shapes_ids.join(",");
        assert!(!main_row(&all).any(|c| c == Chip::Shapes), "no members, no group chip");
        assert_eq!(shapes("line,arrow").count(), 4);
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
    }

    #[test]
    fn props_follow_the_catalog() {
        assert!(Tool::Pen.has_width() && Tool::Highlight.has_width() && Tool::Ellipse.has_width());
        assert!(Tool::Step.has_stroke() && !Tool::Step.has_width());
        assert!(!Tool::Select.has_stroke() && !Tool::Blur.has_stroke() && !Tool::Blur.has_width());
        assert!(Tool::Pixelate.has_width() && !Tool::Pixelate.has_stroke() && Tool::Magnify.has_stroke());
    }

    #[test]
    fn the_catalog_knows_each_context_and_its_options() {
        let ids = |ctx| visible_for(ctx, "").map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(Context::Overlay).len(), 18);
        assert!(ids(Context::Overlay).starts_with(&["select", "edit", "pen", "line", "arrow", "measure", "rect", "ellipse", "callout", "text"]));
        assert_eq!(ids(Context::Editor)[17..], ["crop", "cutout", "sticker"]);
        assert!(!ids(Context::Editor).contains(&"select"));
        // Select cannot be hidden; a hidden tool keeps its letter.
        assert_eq!(visible_for(Context::Overlay, "select,pen").map(|s| s.id).take(3).collect::<Vec<_>>(), ["select", "edit", "line"]);
        assert!(is_hidden("pen", "blur,pen") && !is_hidden("pen", "pencil") && !is_hidden("pen", ""));
        assert_eq!((Tool::for_key("c"), Tool::editor_key("C"), Tool::editor_key("k"), Tool::editor_key("g")), (None, Some(Tool::Crop), Some(Tool::CutOut), Some(Tool::Sticker)));
        assert_eq!(Tool::Arrow.spec().props, [Prop::Stroke, Prop::Width, Prop::Arrowhead]);
        assert_eq!(Tool::Highlight.spec().props, [Prop::HighlightMode, Prop::Stroke, Prop::Width]);
        assert!([Tool::Blur, Tool::SmartErase, Tool::Crop, Tool::CutOut, Tool::Edit, Tool::Select].iter().all(|t| t.spec().props.is_empty()));
        assert!(Tool::Pixelate.has_width() && !Tool::Pixelate.has_stroke() && Tool::Callout.has_fill() && !Tool::Step.has_width());
        assert_eq!(context_props(Tool::Edit, None), []);
        assert_eq!(context_props(Tool::Pen, Some(Tool::Text)), [Prop::Stroke, Prop::Font]);
        assert_eq!(context_props(Tool::Edit, Some(Tool::Step)), [Prop::Stroke, Prop::StepSize]);
        let pen = Tool::Pen.spec();
        assert_eq!((pen.icon_for(false, Some("x")), pen.icon_for(true, Some("x")), pen.icon_for(true, Some("")), pen.icon_for(true, None)), ("line-pen", "x", "draw-freehand", "draw-freehand"));
        let icons = Icons::new("system", r#"{"pen":"x","arrow":""}"#);
        assert_eq!([Tool::Pen, Tool::Arrow, Tool::Pen].map(|t| icons.of(t)), ["x", Tool::Arrow.spec().system_icon, "x"]);
        assert_eq!((Icons::new("custom", r#"{"pen":"x"}"#).of(Tool::Pen), Icons::new("system", "not json").of(Tool::Pen)), ("line-pen".into(), "draw-freehand".into()));
        assert_eq!((pen.label_with_shortcut().as_str(), Tool::Select.spec().label_with_shortcut().as_str()), ("Pen (P)", "Select"));
        assert_eq!((editor_group_of(Tool::Line).map(|g| g.id), editor_group_of(Tool::Pen)), (Some("shapes"), None));
    }

    #[test]
    fn editor_sequences_fold_groups_and_never_double_a_divider() {
        use Entry::{Sep, Tool as T};
        let rail = editor_sequence(false, "");
        assert_eq!(rail.len(), 20 + 5);
        assert_eq!(rail[..4], [T(Tool::Edit), Sep, T(Tool::Pen), T(Tool::Line)]);
        assert_eq!(rail[22..], [T(Tool::Crop), T(Tool::CutOut), T(Tool::Sticker)]);
        let group = |id: &str| EDITOR_GROUPS.iter().find(|g| g.id == id).unwrap();
        let bar = editor_sequence(true, "");
        assert_eq!(
            bar,
            [
                T(Tool::Edit),
                Sep,
                T(Tool::Pen),
                T(Tool::Arrow),
                Entry::Group(group("shapes"), vec![Tool::Rect, Tool::Ellipse, Tool::Line, Tool::Callout]),
                T(Tool::Text),
                T(Tool::Step),
                T(Tool::Highlight),
                Entry::Group(group("hide"), vec![Tool::Blur, Tool::Pixelate, Tool::SmartErase]),
                Sep,
                T(Tool::Crop),
                Entry::Group(group("more"), vec![Tool::Magnify, Tool::Spotlight, Tool::Measure, Tool::Eyedropper, Tool::CutOut, Tool::Sticker]),
            ]
        );
        // A group of one is a plain chip, an empty one and its section go, no divider leads or trails.
        let bar = editor_sequence(true, "edit,blur,pixelate,crop,magnify,spotlight,measure,eyedropper,cutout,sticker,rect,ellipse,line");
        assert_eq!(bar, [T(Tool::Pen), T(Tool::Arrow), T(Tool::Callout), T(Tool::Text), T(Tool::Step), T(Tool::Highlight), T(Tool::SmartErase)]);
        let rail = editor_sequence(false, "text,step,highlight,crop,cutout,sticker");
        assert!(rail.last() == Some(&T(Tool::Eyedropper)) && !rail.windows(2).any(|w| w == [Sep, Sep]));
    }
}
