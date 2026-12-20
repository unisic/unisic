//! EditorWindow.qml's geometry: where the header, the rail, the stage, the inspector, the
//! status bar and the floating pills sit in each of the four layouts, as plain numbers.

use unisic_kit::theme::{SPACING_L, SPACING_M, SPACING_XL};

/// Settings > Editor > Layout.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Layout {
    /// The tools in a rail on the left, the active tool's options in a column on the right.
    #[default]
    Panels,
    /// The rail, with the options in a bar across the top.
    Top,
    /// The options in the column, with the tools in a pill over the bottom of the picture.
    Bottom,
    /// The picture fills the window and the controls float over it in pills.
    Floating,
}

impl Layout {
    pub const ALL: [Layout; 4] = [Layout::Panels, Layout::Top, Layout::Bottom, Layout::Floating];

    pub fn id(self) -> &'static str {
        ["panels", "top", "bottom", "floating"][self as usize]
    }

    pub fn label(self) -> &'static str {
        ["Panels", "Top bar", "Bottom bar", "Floating"][self as usize]
    }

    pub fn floating(self) -> bool {
        self == Layout::Floating
    }

    /// The tools as a pill of 44 px chips instead of the rail.
    pub fn tool_pill(self) -> bool {
        matches!(self, Layout::Bottom | Layout::Floating)
    }

    pub fn fit_pad(self) -> f32 {
        if self.floating() { SPACING_M } else { SPACING_XL }
    }

    /// belowHeader: where the rail, the stage and the inspector start.
    pub fn below_header(self) -> f32 {
        HEADER_H + if self == Layout::Top { OPTIONS_H } else { 0. }
    }
}

pub const MIN_W: f32 = 820.;
pub const HEADER_H: f32 = 44.;
pub const OPTIONS_H: f32 = 52.;
pub const STATUS_H: f32 = 40.;
pub const INSPECTOR_W: f32 = 320.;
pub const RAIL_W: f32 = 56.;
pub const RAIL_CHIP: (f32, f32) = (38., 34.);
pub const RAIL_PAD: f32 = 9.;
/// chipSize: a chip in a pill.
pub const CHIP: f32 = 44.;
pub const PILL_PAD: f32 = 6.;
pub const PILL_H: f32 = 56.;
pub const PILL_GAP: f32 = SPACING_M;
pub const PILL_EDGE: f32 = SPACING_L;
/// A Sep across its line: 9 px in a row, 13 px in the rail.
pub const SEP_ROW: f32 = 9.;
pub const SEP_RAIL: f32 = 13.;
const FLOW_GAP: f32 = 2.;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// flowWrap: a Flow of `items` (their extent along the line) that breaks at `limit`: its
/// longest line and how many lines.
pub fn flow_wrap(items: &[f32], spacing: f32, limit: f32) -> (f32, usize) {
    let (mut widest, mut line, mut lines) = (0f32, 0f32, 0);
    for (n, &w) in items.iter().enumerate() {
        if n > 0 && line + spacing + w > limit {
            widest = widest.max(line);
            line = w;
            lines += 1;
        } else {
            line = if n > 0 { line + spacing + w } else { w };
            lines = lines.max(1);
        }
    }
    (widest.max(line), lines)
}

/// What the content measures before it is placed. `seps[i]` says entry `i` of the tool
/// sequence is a divider.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Parts {
    pub seps: Vec<bool>,
    /// titlePill's text: the wider of the file title and the sub line.
    pub title: f32,
    /// rightCluster's row.
    pub cluster: f32,
    /// wholePill's row with its labels, and icon only.
    pub whole: (f32, f32),
    /// zoomRow.
    pub zoom: f32,
    /// ctxFlow's size as it wraps in `Frame::options_room`; None while the options are not shown.
    pub options: Option<(f32, f32)>,
}

/// Every part's place in a window of `size`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Frame {
    pub layout: Layout,
    pub size: (f32, f32),
    pub rail: Option<Rect>,
    /// A rail chip's height: 34, less in a short window, never under 28.
    pub chip_h: f32,
    /// The tools as a pill (bottom, floating).
    pub tools: Option<Rect>,
    pub inspector: Option<Rect>,
    pub stage: Rect,
    pub status: Rect,
    pub title: Rect,
    pub actions: Rect,
    pub whole: Rect,
    pub whole_labelled: bool,
    /// The floating options pill, and whether its flow wraps.
    pub options: Option<(Rect, bool)>,
    /// canvasFlick's padSide, padTop, padBottom and bottomMargin.
    pub pad: (f32, f32, f32),
    pub margin: f32,
}

/// fixedH and oneColumn: what the rail's dividers, gaps and padding take, and the least
/// height that still holds every chip in one column.
pub fn rail_heights(seps: &[bool]) -> (f32, f32) {
    let n = seps.iter().filter(|s| **s).count() as f32;
    let fixed = n * SEP_RAIL + (seps.len() as f32 - 1.).max(0.) * FLOW_GAP + 16.;
    (fixed, fixed + (seps.len() as f32 - n) * 28.)
}

impl Frame {
    pub fn new(layout: Layout, size: (f32, f32), parts: &Parts) -> Frame {
        let (w, h) = size;
        let below = layout.below_header();
        let pad = layout.fit_pad();
        let chips = parts.seps.iter().filter(|s| !**s).count() as f32;
        let row: Vec<f32> = parts.seps.iter().map(|&s| if s { SEP_ROW } else { CHIP }).collect();
        let natural = flow_wrap(&row, FLOW_GAP, f32::MAX).0 + 2. * PILL_PAD;
        // The pill as wide as `limit` lets it, its rows counted.
        let pill = |limit: f32| {
            let width = natural.min(limit);
            let rows = flow_wrap(&row, FLOW_GAP, width - 2. * PILL_PAD).1.max(1) as f32;
            (width, rows * CHIP + (rows - 1.) * FLOW_GAP + 2. * PILL_PAD)
        };
        if layout.floating() {
            let actions = rect(w - parts.cluster - 2. * PILL_PAD - PILL_EDGE, PILL_EDGE, parts.cluster + 2. * PILL_PAD, PILL_H);
            let text = parts.title.min(260.).ceil();
            // macOS: the window buttons stay in the corner, the title pill starts past them.
            let x = unisic_kit::chrome::title_left(PILL_EDGE);
            let title_w = PILL_H.max((PILL_PAD + CHIP + 12. + text + 18.).min(actions.x - PILL_GAP - x));
            let title = rect(x, PILL_EDGE, title_w, PILL_H);
            let (tw, th) = pill(w - 2. * PILL_EDGE);
            let (left, right) = (title.right() + PILL_GAP, actions.x - PILL_GAP);
            let tools = if right - left >= natural {
                rect((left + (right - left - tw) / 2.).round(), PILL_EDGE, tw, th)
            } else {
                rect(((w - tw) / 2.).round(), PILL_EDGE + PILL_H + PILL_GAP, tw, th)
            };
            let status = rect(w - parts.zoom - 2. * PILL_PAD - PILL_EDGE, h - PILL_H - PILL_EDGE, parts.zoom + 2. * PILL_PAD, PILL_H);
            let whole_labelled = w - 2. * PILL_EDGE - 2. * PILL_GAP - status.w - (parts.whole.0 + 2. * PILL_PAD) >= 800.;
            let whole_w = if whole_labelled { parts.whole.0 } else { parts.whole.1 } + 2. * PILL_PAD;
            let whole = rect(PILL_EDGE, h - PILL_EDGE - PILL_H, whole_w, PILL_H);
            let (min_x, max_x) = (whole.right() + PILL_GAP, status.x - PILL_GAP);
            let options = parts.options.map(|(flow_w, flow_h)| {
                let (ow, oh) = (flow_w + 2. * PILL_PAD, PILL_H.max(flow_h + 2. * PILL_PAD));
                (rect(min_x.max(((w - ow) / 2.).round().min(max_x - ow)), h - PILL_EDGE - oh, ow, oh), oh > PILL_H)
            });
            return Frame {
                layout,
                size,
                rail: None,
                chip_h: CHIP,
                tools: Some(tools),
                inspector: None,
                stage: rect(0., 0., w, h),
                status,
                title,
                actions,
                whole,
                whole_labelled,
                options,
                pad: (pad, tools.bottom() + PILL_GAP, PILL_EDGE + PILL_H + PILL_GAP),
                margin: options.map_or(0., |(o, _)| (o.h - PILL_H).max(0.)),
            };
        }
        let inspector = rect(w - INSPECTOR_W, below, INSPECTOR_W, h - below);
        let (rail, chip_h) = if layout == Layout::Bottom {
            (None, CHIP)
        } else {
            let rail_h = h - below;
            let (fixed, _) = rail_heights(&parts.seps);
            let chip_h = ((rail_h - fixed) / chips.max(1.)).floor().clamp(28., RAIL_CHIP.1);
            let column: Vec<f32> = parts.seps.iter().map(|&s| if s { SEP_RAIL } else { chip_h }).collect();
            let columns = flow_wrap(&column, FLOW_GAP, rail_h - 16.).1.max(1) as f32;
            (Some(rect(0., below, RAIL_W.max(columns * RAIL_CHIP.0 + (columns - 1.) * FLOW_GAP + 2. * RAIL_PAD), rail_h)), chip_h)
        };
        let x = rail.map_or(0., |r| r.w);
        let status = rect(x, h - STATUS_H, inspector.x - x, STATUS_H);
        let stage = rect(x, below, inspector.x - x, status.y - below);
        let tools = (layout == Layout::Bottom).then(|| {
            let (tw, th) = pill(inspector.x - 2. * PILL_EDGE);
            rect(((inspector.x - tw) / 2.).round(), status.y - PILL_EDGE - th, tw, th)
        });
        Frame {
            layout,
            size,
            rail,
            chip_h,
            tools,
            inspector: Some(inspector),
            stage,
            status,
            pad: (pad, pad, tools.map_or(pad, |t| PILL_EDGE + t.h + PILL_GAP)),
            ..Frame::default()
        }
    }
}

impl Frame {
    /// ctxPanel.maxW in the floating layout: what the whole-picture pill and the zoom leave.
    pub fn options_room(&self) -> f32 {
        (self.status.x - self.whole.right() - 2. * PILL_GAP - 2. * PILL_PAD).max(CHIP)
    }
}

/// minimumHeight: the pills need 480, the rail every chip in one column at its least height.
pub fn min_height(layout: Layout, seps: &[bool], screen_h: f32) -> f32 {
    let wanted = if layout.tool_pill() { 480. } else { layout.below_header() + rail_heights(seps).1 };
    wanted.min((screen_h * 0.9).floor())
}

/// How large the window opens for a picture of `image` pixels: the picture at 1:1 plus the
/// chrome, at least the minimum, at most 90% of the screen.
pub fn window_size(image: (u32, u32), dpr: f32, screen: (f32, f32), layout: Layout, seps: &[bool]) -> (f32, f32) {
    let pad = layout.fit_pad();
    let chrome = match layout {
        Layout::Floating => (2. * pad, 2. * PILL_EDGE + 3. * PILL_H + 3. * PILL_GAP),
        _ => {
            // One row of chips: the pill the window opens with before it has a width to wrap in.
            let pad_bottom = if layout == Layout::Bottom { PILL_EDGE + CHIP + 2. * PILL_PAD + PILL_GAP } else { pad };
            (2. * pad + if layout == Layout::Bottom { 0. } else { RAIL_W } + INSPECTOR_W + 1., pad + pad_bottom + layout.below_header() + STATUS_H)
        }
    };
    let fit = |image: u32, chrome: f32, min: f32, screen: f32| (image as f32 / dpr + chrome).max(min).min(screen * 0.9).round();
    (fit(image.0, chrome.0, MIN_W, screen.0), fit(image.1, chrome.1, min_height(layout, seps, screen.1), screen.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unisic_tools::{Entry, editor_sequence};

    fn seps(floating: bool) -> Vec<bool> {
        editor_sequence(floating, "").iter().map(|e| *e == Entry::Sep).collect()
    }

    fn parts(floating: bool) -> Parts {
        Parts { seps: seps(floating), title: 120., cluster: 420., whole: (240., 90.), zoom: 142., options: None }
    }

    #[test]
    fn a_flow_breaks_where_the_next_item_would_cross() {
        assert_eq!(flow_wrap(&[10., 10., 10.], 2., 22.), (22., 2));
        assert_eq!(flow_wrap(&[10., 10., 10.], 2., 100.), (34., 1));
        assert_eq!(flow_wrap(&[50.], 2., 10.), (50., 1), "alone on its line it stays");
        assert_eq!(flow_wrap(&[], 2., 10.), (0., 0));
    }

    #[test]
    fn panels_top_and_bottom_put_the_bars_where_the_original_has_them() {
        let f = Frame::new(Layout::Panels, (1500., 900.), &parts(false));
        assert_eq!(f.rail, Some(rect(0., 44., 56., 856.)));
        assert_eq!((f.chip_h, f.inspector), (34., Some(rect(1180., 44., 320., 856.))));
        assert_eq!((f.stage, f.status), (rect(56., 44., 1124., 816.), rect(56., 860., 1124., 40.)));
        assert_eq!((f.pad, f.margin, f.tools), ((32., 32., 32.), 0., None));

        let f = Frame::new(Layout::Top, (1500., 900.), &parts(false));
        assert_eq!((f.rail.map(|r| r.y), f.stage.y, f.inspector.map(|i| i.y)), (Some(96.), 96., Some(96.)));

        let f = Frame::new(Layout::Bottom, (1500., 900.), &parts(false));
        let t = f.tools.expect("the tools are a pill");
        // 20 chips and 5 dividers on one row: 20*44 + 5*9 + 24*2 + 12.
        assert_eq!((t.w, t.h, t.y, t.x), (985., 56., 860. - 20. - 56., ((1180f32 - 985.) / 2.).round()));
        assert_eq!((f.rail, f.stage.x, f.status.w, f.pad), (None, 0., 1180., (32., 32., 20. + 56. + 12.)));
        // Too narrow for one row: the pill keeps 20 px to each side and takes a second row.
        let f = Frame::new(Layout::Bottom, (1100., 700.), &parts(false));
        let t = f.tools.expect("the tools are a pill");
        assert_eq!((t.w, t.h, f.pad.2), (780. - 40., 102., 20. + 102. + 12.));
    }

    #[test]
    fn a_short_rail_shrinks_its_chips_then_takes_a_second_column() {
        let s = seps(false);
        let (fixed, one) = rail_heights(&s);
        assert_eq!((fixed, one), (5. * 13. + 24. * 2. + 16., 129. + 20. * 28.));
        let f = Frame::new(Layout::Panels, (1100., 44. + 129. + 20. * 30.), &parts(false));
        assert_eq!((f.chip_h, f.rail.map(|r| r.w)), (30., Some(56.)));
        let f = Frame::new(Layout::Panels, (1100., 500.), &parts(false));
        assert_eq!((f.chip_h, f.rail.map(|r| r.w), f.stage.x), (28., Some(38. * 2. + 2. + 18.), 96.));
        assert_eq!(min_height(Layout::Panels, &s, 1080.), 44. + one);
        assert_eq!((min_height(Layout::Top, &s, 1080.), min_height(Layout::Bottom, &s, 1080.)), (96. + one, 480.));
        assert_eq!(min_height(Layout::Panels, &s, 600.), 540., "never past 90% of the screen");
    }

    #[test]
    fn floating_hangs_the_pills_20_px_from_the_edges() {
        let p = parts(true);
        let f = Frame::new(Layout::Floating, (1600., 900.), &p);
        assert_eq!(f.actions, rect(1600. - 432. - 20., 20., 432., 56.));
        // macOS: the title pill starts past the window buttons.
        let x = unisic_kit::chrome::title_left(20.);
        assert_eq!(f.title, rect(x, 20., 6. + 44. + 12. + 120. + 18., 56.));
        assert_eq!(f.status, rect(1600. - 154. - 20., 900. - 76., 154., 56.));
        // 10 chips and 2 dividers: 10*44 + 2*9 + 11*2 + 12, centred between the two pills.
        let t = f.tools.expect("the tools are a pill");
        assert_eq!((t.w, t.h, t.y), (492., 56., 20.));
        let after = f.title.right() + PILL_GAP;
        assert_eq!(t.x, (after + (1136. - after - 492.) / 2f32).round());
        assert_eq!((f.stage, f.pad, f.whole_labelled), (rect(0., 0., 1600., 900.), (12., 88., 88.), true));
        assert_eq!(f.whole, rect(20., 900. - 76., 252., 56.));

        // No room between the pills: the tools drop to a row of their own, the whole-image
        // pill to its icons.
        let f = Frame::new(Layout::Floating, (1100., 760.), &p);
        let t = f.tools.expect("the tools are a pill");
        assert_eq!((t.x, t.y, f.pad.1, f.whole_labelled, f.whole.w), (304., 88., 88. + 56. + 12., false, 102.));

        // The options sit in the middle while they fit there, and lift the bottom when they wrap.
        let f = Frame::new(Layout::Floating, (1600., 900.), &Parts { options: Some((300., 44.)), ..p.clone() });
        assert_eq!(f.options, Some((rect(644., 900. - 76., 312., 56.), false)));
        assert_eq!(f.margin, 0.);
        assert_eq!(f.options_room(), 1600. - 20. - 154. - 12. - (240. + 12. + 20.) - 12. - 12.);
        // 900 wide on one line; the window wraps it into two of 768.
        let f = Frame::new(Layout::Floating, (1100., 760.), &Parts { options: Some((768., 94.)), ..p });
        let (o, wrapped) = f.options.expect("shown");
        assert_eq!((o.x, o.w, o.h, wrapped, f.margin), (134., 780., 106., true, 50.));
    }

    #[test]
    fn the_window_follows_the_picture_between_its_minimum_and_the_screen() {
        let screen = (2560., 1440.);
        let (rail, bar) = (seps(false), seps(true));
        assert_eq!(window_size((100, 100), 1., screen, Layout::Floating, &bar), (820., 480.));
        assert_eq!(window_size((1000, 300), 1., screen, Layout::Floating, &bar), (1024., 544.));
        assert_eq!(window_size((1000, 800), 1., screen, Layout::Panels, &rail), (1000. + 64. + 56. + 320. + 1., 800. + 64. + 44. + 40.));
        assert_eq!(window_size((1000, 100), 1., screen, Layout::Top, &rail).1, 96. + 689.);
        assert_eq!(window_size((8000, 8000), 1., screen, Layout::Top, &rail), (2304., 1296.));
        assert_eq!(window_size((2000, 1000), 2., screen, Layout::Bottom, &rail), (1000. + 64. + 321., 500. + 32. + 88. + 44. + 40.));
    }
}
