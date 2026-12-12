//! The palettes the `themeName` setting names, after unisic-kit's Theme.qml and
//! ThemeController: "system", "unisic", "dark", "light" and "custom:<file stem>" for
//! the five bundled themes and for every `<config>/themes/*.json`.
//!
//! [`palette`] gives the colours of a theme; `unisic_kit::theme` puts them behind
//! its tokens. shortcut: only the tokens below can be set by a theme file; the
//! original's thumb, media, release-note, recording and capture-mode overrides keep
//! their defaults. Add them to [`Token`] when a theme needs them.
use serde_json::Value;
use std::{fs, path::PathBuf};

/// A themed colour. The discriminant is the index into [`Palette::colors`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Token {
    Primary,
    Secondary,
    Tertiary,
    Accent,
    Background,
    BackgroundDeep,
    Surface,
    SurfaceTop,
    SurfaceBottom,
    SurfaceHi,
    SurfaceHiTop,
    Divider,
    EdgeLight,
    Shadow,
    TextPrimary,
    TextOnAccent,
    Success,
    Danger,
    DangerText,
    TooltipBg,
    TooltipText,
}
use Token::*;

pub const TOKENS: usize = TooltipText as usize + 1;

// A theme file's key for each token, in Token order.
const KEYS: [&str; TOKENS] = [
    "primary", "secondary", "tertiary", "accent", "bg", "backgroundDeep", "surface", "surfaceTop",
    "surfaceBottom", "surfaceHi", "surfaceHiTop", "divider", "edgeLight", "shadow", "text", "textOnAccent",
    "success", "danger", "dangerText", "tooltipBg", "tooltipText",
];
const REQUIRED: [Token; 8] = [Primary, Secondary, Tertiary, Accent, Background, Surface, TextPrimary, TextOnAccent];

/// The colours of one theme, each 0xAARRGGBB.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub is_dark: bool,
    pub colors: [u32; TOKENS],
}

impl Palette {
    pub fn get(&self, t: Token) -> u32 {
        self.colors[t as usize]
    }
}

/// A theme as its file gives it: the required colours and any overrides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Def {
    pub name: String,
    pub is_dark: bool,
    colors: [Option<u32>; TOKENS],
}

const OPAQUE: u32 = 0xFF00_0000;

fn channels(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| ((c >> s) & 0xFF) as f32 / 255.)
}

fn pack(rgb: [f32; 3]) -> u32 {
    rgb.iter().fold(0xFF, |n, x| n << 8 | (x.clamp(0., 1.) * 255.).round() as u32)
}

fn with_alpha(c: u32, a: f32) -> u32 {
    (c & 0xFF_FFFF) | ((a * 255.).round() as u32) << 24
}

/// Qt.lighter(c, f) for f above 1 and Qt.darker(c, 1 / f) below: HSV value times
/// `f`, any overflow past white taken off the saturation.
pub fn lighter(c: u32, f: f32) -> u32 {
    let [r, g, b] = channels(c);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let mut v = max * f;
    let mut s = if max > 0. { (max - min) / max } else { 0. };
    if v > 1. {
        s = (s - (v - 1.)).max(0.);
        v = 1.;
    }
    // Keep each channel's place between min and max, i.e. keep the hue.
    let ch = |x: f32| v * (1. - s * (1. - if max > min { (x - min) / (max - min) } else { 0. }));
    pack([ch(r), ch(g), ch(b)])
}

fn darker(c: u32, f: f32) -> u32 {
    lighter(c, 1. / f)
}

fn mix(a: u32, b: u32, f: f32) -> u32 {
    let (a, b) = (channels(a), channels(b));
    pack([0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f))
}

impl Def {
    fn new(name: &str, is_dark: bool, colors: &[(Token, u32)]) -> Self {
        let mut def = Def { name: name.into(), is_dark, ..Default::default() };
        for &(t, c) in colors {
            def.colors[t as usize] = Some(OPAQUE | c);
        }
        def
    }

    /// Theme.qml `_expand`: every token a file left out, derived from the ones it gave.
    pub fn expand(&self) -> Palette {
        let has = |t: Token| self.colors[t as usize];
        let base = |t: Token| has(t).unwrap_or(OPAQUE);
        let (surface, text, dark) = (base(Surface), base(TextPrimary), self.is_dark);
        let derived = |t: Token| match t {
            BackgroundDeep => darker(base(Background), 1.28),
            SurfaceTop => lighter(surface, 1.10),
            SurfaceBottom => darker(surface, 1.05),
            SurfaceHi => lighter(surface, 1.16),
            SurfaceHiTop => lighter(has(SurfaceHi).unwrap_or(surface), 1.12),
            Divider => with_alpha(text, 0.12),
            EdgeLight => with_alpha(0xFFFFFF, if dark { 0.07 } else { 0.65 }),
            Shadow => with_alpha(0, if dark { 0.45 } else { 0.16 }),
            Success => 0xFF7B_D88F,
            Danger => 0xFFFF_6B81,
            DangerText if dark => 0xFF2B_0E14,
            DangerText | TooltipText => 0xFFFF_FFFF,
            TooltipBg if dark => with_alpha(0, 0.85),
            TooltipBg => with_alpha(0x1E1B2D, 0.92),
            _ => OPAQUE,
        };
        let mut colors = [0; TOKENS];
        for (i, c) in colors.iter_mut().enumerate() {
            *c = self.colors[i].unwrap_or_else(|| derived(ALL[i]));
        }
        Palette { is_dark: dark, colors }
    }
}

const ALL: [Token; TOKENS] = [
    Primary, Secondary, Tertiary, Accent, Background, BackgroundDeep, Surface, SurfaceTop, SurfaceBottom, SurfaceHi,
    SurfaceHiTop, Divider, EdgeLight, Shadow, TextPrimary, TextOnAccent, Success, Danger, DangerText, TooltipBg,
    TooltipText,
];

/// The themes Theme.qml defines in code, by id; None for any other id.
fn core(id: &str) -> Option<Def> {
    Some(match id {
        "unisic" => Def::new(
            "Unisic",
            true,
            &[
                (Primary, 0x17153B), (Secondary, 0x2E236C), (Tertiary, 0x433D8B), (Accent, 0xC8ACD6),
                (Background, 0x100E2C), (BackgroundDeep, 0x0B0921), (Surface, 0x1E1B4A), (SurfaceTop, 0x252158),
                (SurfaceBottom, 0x1B1845), (SurfaceHi, 0x221F52), (SurfaceHiTop, 0x2C2766),
                (TextPrimary, 0xF3F0FA), (TextOnAccent, 0x1B1834),
            ],
        ),
        "dark" => Def::new(
            "Dark",
            true,
            &[
                (Primary, 0x17171C), (Secondary, 0x212127), (Tertiary, 0x2E2E36), (Accent, 0xC8ACD6),
                (Background, 0x121216), (Surface, 0x1D1D22), (TextPrimary, 0xECECEF), (TextOnAccent, 0x241C2B),
            ],
        ),
        "light" => Def::new(
            "Light",
            false,
            &[
                (Primary, 0xFFFFFF), (Secondary, 0xEEEEF2), (Tertiary, 0xE1E1E8), (Accent, 0x4C6EF5),
                (Background, 0xF4F5F7), (Surface, 0xFFFFFF), (SurfaceHi, 0xF1F2F5), (TextPrimary, 0x1B1B1F),
                (TextOnAccent, 0xFFFFFF),
            ],
        ),
        _ => return None,
    })
}

// The original's resources/themes/*.json, which it copies into the user's themes
// folder on first run; here they are built in under the ids those copies get.
const BUNDLED: [(&str, &str); 5] = [
    ("custom:catppuccin-latte", r##"{"name":"Catppuccin Latte","isDark":false,"primary":"#EFF1F5","secondary":"#E6E9EF","tertiary":"#CCD0DA","accent":"#8839EF","bg":"#EFF1F5","surface":"#FFFFFF","surfaceHi":"#E6E9EF","text":"#4C4F69","textOnAccent":"#FFFFFF","danger":"#D20F39","success":"#40A02B"}"##),
    ("custom:catppuccin-mocha", r##"{"name":"Catppuccin Mocha","isDark":true,"primary":"#1E1E2E","secondary":"#181825","tertiary":"#45475A","accent":"#CBA6F7","bg":"#1E1E2E","backgroundDeep":"#11111B","surface":"#313244","surfaceHi":"#45475A","text":"#CDD6F4","textOnAccent":"#1E1E2E","danger":"#F38BA8","success":"#A6E3A1"}"##),
    ("custom:dracula", r##"{"name":"Dracula","isDark":true,"primary":"#282A36","secondary":"#343746","tertiary":"#44475A","accent":"#BD93F9","bg":"#282A36","backgroundDeep":"#1E202A","surface":"#343746","surfaceHi":"#44475A","text":"#F8F8F2","textOnAccent":"#282A36","danger":"#FF5555","success":"#50FA7B"}"##),
    ("custom:gruvbox", r##"{"name":"Gruvbox","isDark":true,"primary":"#282828","secondary":"#3C3836","tertiary":"#504945","accent":"#FABD2F","bg":"#282828","backgroundDeep":"#1D2021","surface":"#3C3836","surfaceHi":"#504945","text":"#EBDBB2","textOnAccent":"#282828","danger":"#FB4934","success":"#B8BB26"}"##),
    ("custom:nord", r##"{"name":"Nord","isDark":true,"primary":"#2E3440","secondary":"#3B4252","tertiary":"#434C5E","accent":"#88C0D0","bg":"#2E3440","backgroundDeep":"#272C36","surface":"#3B4252","surfaceHi":"#434C5E","text":"#ECEFF4","textOnAccent":"#2E3440","danger":"#BF616A","success":"#A3BE8C"}"##),
];

// "#RGB", "#RRGGBB" or "#AARRGGBB", as QColor reads them.
// shortcut: no SVG colour names, which QColor also takes; add a table if a theme uses one.
fn color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        3 => Some(OPAQUE | [8, 4, 0].iter().fold(0, |c, s| c << 8 | ((n >> s) & 0xF) * 0x11)),
        6 => Some(OPAQUE | n),
        8 => Some(n),
        _ => None,
    }
}

/// ThemeJson::parse: one theme file, or a one-line reason it is not a theme.
/// Keys it does not know are ignored.
pub fn parse(text: &str, fallback_name: &str) -> Result<Def, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let obj = root.as_object().ok_or("top level must be a JSON object")?;
    let is_dark = obj.get("isDark").and_then(Value::as_bool).ok_or("\"isDark\" must be true or false")?;
    let name = obj.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or(fallback_name);
    let mut def = Def { name: name.into(), is_dark, ..Default::default() };
    for (i, key) in KEYS.iter().enumerate() {
        match obj.get(*key) {
            None if REQUIRED.contains(&ALL[i]) => return Err(format!("missing required color \"{key}\"")),
            None => {}
            Some(v) => {
                def.colors[i] =
                    Some(v.as_str().and_then(color).ok_or_else(|| format!("\"{key}\" is not a valid color"))?)
            }
        }
    }
    Ok(def)
}

/// `<config>/themes`, where a user drops theme files.
pub fn themes_dir() -> PathBuf {
    crate::config_dir().join("themes")
}

/// The community themes: the bundled five, then the readable files of
/// [`themes_dir`] by id, a file replacing a bundled theme of its stem. A file that
/// is not a theme is reported on stderr and left out.
pub fn custom() -> Vec<(String, Def)> {
    let mut all: Vec<(String, Def)> =
        BUNDLED.iter().filter_map(|(id, json)| Some((id.to_string(), parse(json, id).ok()?))).collect();
    let mut files: Vec<PathBuf> = fs::read_dir(themes_dir())
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")))
        .collect();
    files.sort();
    for file in files {
        let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // shortcut: a theme file is small; a huge one is read whole. Cap the size if that bites.
        match fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|text| parse(&text, &stem)) {
            Ok(def) => {
                let id = format!("custom:{stem}");
                all.retain(|(other, _)| *other != id);
                all.push((id, def));
            }
            Err(why) => eprintln!("theme {}: {why}", file.display()),
        }
    }
    all
}

/// Every theme id with the name to show, in the order of the Settings list.
pub fn list() -> Vec<(String, String)> {
    let core = [("system", "System Theme"), ("unisic", "Unisic"), ("dark", "Dark"), ("light", "Light")];
    let core = core.iter().map(|(id, name)| (id.to_string(), name.to_string()));
    core.chain(custom().into_iter().map(|(id, def)| (id, def.name))).collect()
}

/// The desktop's colours, which "system" follows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct System {
    /// Whether the desktop asks for a dark scheme.
    pub dark: bool,
    /// The text of KDE's kdeglobals, where Plasma keeps the colour scheme; None
    /// off KDE, where "system" is the stock dark or light theme.
    pub kdeglobals: Option<String>,
}

impl System {
    /// Reads kdeglobals of this session.
    pub fn read(dark: bool) -> Self {
        let kdeglobals = dirs::config_dir().and_then(|dir| fs::read_to_string(dir.join("kdeglobals")).ok());
        System { dark, kdeglobals }
    }

    // "r,g,b" under [group] key.
    fn kde(&self, group: &str, key: &str) -> Option<u32> {
        let mut lines = self.kdeglobals.as_deref()?.lines().map(str::trim);
        lines.find(|l| l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) == Some(group))?;
        let value = lines.take_while(|l| !l.starts_with('[')).find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then_some(v)
        })?;
        let mut parts = value.split(',').map(|p| p.trim().parse::<u8>());
        let mut next = || parts.next()?.ok().map(u32::from);
        Some(OPAQUE | next()? << 16 | next()? << 8 | next()?)
    }

    /// Theme.qml `_system`: the desktop's scheme mapped by role, so the window looks
    /// native on Plasma.
    pub fn def(&self) -> Def {
        let stock = || core(if self.dark { "dark" } else { "light" }).unwrap_or_default();
        let normal = |group: &str, key: &str| self.kde(group, key);
        let (Some(win), Some(btn), Some(txt), Some(acc)) = (
            normal("Colors:Window", "BackgroundNormal"),
            normal("Colors:Button", "BackgroundNormal"),
            normal("Colors:Window", "ForegroundNormal"),
            normal("Colors:Selection", "BackgroundNormal"),
        ) else {
            return stock();
        };
        // The desktop asks for dark but the scheme on disk is light, or the other
        // way round: its colours would contradict the request.
        let [r, g, b] = channels(win);
        if self.dark != ((r.max(g).max(b) + r.min(g).min(b)) / 2. < 0.5) {
            return stock();
        }
        let hover = normal("Colors:Button", "DecorationHover").unwrap_or(acc);
        let mut def = Def { name: "System".into(), is_dark: self.dark, ..Default::default() };
        let mut set = |t: Token, c: Option<u32>| def.colors[t as usize] = c.or(def.colors[t as usize]);
        set(Primary, Some(win));
        set(Secondary, Some(btn));
        set(Tertiary, Some(mix(win, hover, 0.32)));
        set(Accent, Some(acc));
        set(Background, Some(win));
        set(BackgroundDeep, Some(darker(win, 1.12)));
        set(Surface, Some(btn));
        set(SurfaceHi, Some(if self.dark { lighter(btn, 1.18) } else { darker(btn, 1.045) }));
        set(TextPrimary, Some(txt));
        set(TextOnAccent, normal("Colors:Selection", "ForegroundNormal").or(Some(0xFFFF_FFFF)));
        set(Divider, Some(with_alpha(txt, 0.14)));
        set(Success, normal("Colors:View", "ForegroundPositive"));
        set(Danger, normal("Colors:View", "ForegroundNegative"));
        set(TooltipBg, normal("Colors:Tooltip", "BackgroundNormal").map(|c| with_alpha(c, 0.95)));
        set(TooltipText, normal("Colors:Tooltip", "ForegroundNormal"));
        def
    }
}

/// The colours of the theme `id`. An id that names no theme (its file is gone)
/// gives "unisic", as the original does.
pub fn palette(id: &str, system: &System) -> Palette {
    if id == "system" {
        return system.def().expand();
    }
    let custom = || custom().into_iter().find(|(other, _)| other == id).map(|(_, def)| def);
    core(id).or_else(custom).or_else(|| core("unisic")).unwrap_or_default().expand()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_follow_the_token_order() {
        for (i, t) in ALL.iter().enumerate() {
            assert_eq!(*t as usize, i);
        }
        assert_eq!(KEYS[TextPrimary as usize], "text");
        assert_eq!(KEYS[TooltipText as usize], "tooltipText");
    }

    #[test]
    fn nine_themes_and_each_expands() {
        let ids: Vec<String> = list().into_iter().map(|(id, _)| id).collect();
        // More when the user keeps theme files of their own.
        assert!(ids.len() >= 9, "{ids:?}");
        for id in &ids {
            let p = palette(id, &System::default());
            assert!(p.colors.iter().all(|c| c >> 24 != 0), "{id}: a token is transparent");
        }
        assert_eq!(palette("custom:gone", &System::default()), palette("unisic", &System::default()));
    }

    #[test]
    fn expand_derives_what_a_theme_leaves_out() {
        let dark = palette("dark", &System::default());
        // Qt.darker("#121216", 1.28), Qt.lighter("#1D1D22", 1.10) and its 1.16.
        assert_eq!(dark.get(BackgroundDeep), 0xFF0E0E11);
        assert_eq!(dark.get(SurfaceTop), 0xFF202025);
        assert_eq!(dark.get(SurfaceHi), 0xFF222227);
        assert_eq!(dark.get(Divider), 0x1FECECEF);
        assert_eq!(dark.get(Shadow), 0x73000000);
        let light = palette("light", &System::default());
        assert!(!light.is_dark);
        assert_eq!((light.get(Shadow), light.get(DangerText)), (0x29000000, 0xFFFFFFFF));
        assert_eq!(light.get(SurfaceHiTop), 0xFFFFFFFF);
        assert_eq!(palette("custom:nord", &System::default()).get(Danger), 0xFFBF616A);
    }

    #[test]
    fn theme_files_are_validated() {
        let ok = r##"{"isDark":true,"primary":"#123","secondary":"#000000","tertiary":"#000000","accent":"#80FF0000",
            "bg":"#000000","surface":"#000000","text":"#FFFFFF","textOnAccent":"#000000","_comment":"x"}"##;
        let def = parse(ok, "mine").unwrap();
        assert_eq!(def.name, "mine");
        assert_eq!((def.expand().get(Primary), def.expand().get(Accent)), (0xFF112233, 0x80FF0000));
        assert!(parse("[]", "x").unwrap_err().contains("object"));
        assert!(parse(&ok.replace("\"bg\"", "\"gb\""), "x").unwrap_err().contains("\"bg\""));
        assert!(parse(&ok.replace("#123", "red-ish"), "x").unwrap_err().contains("\"primary\""));
        assert!(parse(&ok.replace("true", "1"), "x").is_err());
    }

    const BREEZE_DARK: &str = "[Colors:Button]\nBackgroundNormal=49,54,59\nDecorationHover=61,174,233\n\n\
        [Colors:Selection]\nBackgroundNormal=61,174,233\nForegroundNormal=252,252,252\n\n\
        [Colors:Tooltip]\nBackgroundNormal=49,54,59\nForegroundNormal=252,252,252\n\n\
        [Colors:View]\nForegroundNegative=218,68,83\nForegroundPositive=39,174,96\n\n\
        [Colors:Window]\nBackgroundNormal=42,46,50\nForegroundNormal=252,252,252\n";

    #[test]
    fn system_follows_the_desktop_scheme() {
        let kde = System { dark: true, kdeglobals: Some(BREEZE_DARK.into()) };
        let p = palette("system", &kde);
        assert_eq!((p.get(Background), p.get(Surface), p.get(Accent)), (0xFF2A2E32, 0xFF31363B, 0xFF3DAEE9));
        assert_eq!((p.get(Success), p.get(Danger), p.get(TextPrimary)), (0xFF27AE60, 0xFFDA4453, 0xFFFCFCFC));
        assert_eq!(p.get(Divider), 0x24FCFCFC);
        // Off KDE, and when the scheme on disk contradicts the desktop: the stock theme.
        assert_eq!(palette("system", &System { dark: true, kdeglobals: None }), palette("dark", &kde));
        let light = System { dark: false, kdeglobals: Some(BREEZE_DARK.into()) };
        assert_eq!(palette("system", &light), palette("light", &kde));
    }
}
