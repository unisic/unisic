//! The palettes the `themeName` setting names, after unisic-kit's Theme.qml and
//! ThemeController: "system", "unisic", "dark", "light" and "custom:<file stem>" for
//! every `<config>/themes/*.json`, the five bundled themes among them once [`seed`]
//! has put them there.
//!
//! [`palette`] gives the colours of a theme; `unisic_kit::theme` puts them behind
//! its tokens.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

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
    ThumbTop,
    ThumbBottom,
    MediaBase,
    MediaText,
    ModalScrim,
    ReleaseNew,
    ReleaseFixed,
    ReleaseImproved,
    ReleaseChanged,
    ReleaseRemoved,
    RecBadgeBg,
    RecBadgeText,
    RecDot,
    RecordFrameContrast,
    CountdownBg,
    CountdownNumber,
    KeystrokeBg,
    KeystrokeText,
    ModeShot,
    ModeMeasure,
    ModeOcr,
    ModeGif,
    ModeVideo,
}
use Token::*;

pub const TOKENS: usize = ModeVideo as usize + 1;

// A theme file's key for each token, in Token order.
const KEYS: [&str; TOKENS] = [
    "primary", "secondary", "tertiary", "accent", "bg", "backgroundDeep", "surface", "surfaceTop",
    "surfaceBottom", "surfaceHi", "surfaceHiTop", "divider", "edgeLight", "shadow", "text", "textOnAccent",
    "success", "danger", "dangerText", "tooltipBg", "tooltipText", "thumbTop", "thumbBottom", "mediaBase",
    "mediaText", "modalScrim", "releaseNew", "releaseFixed", "releaseImproved", "releaseChanged",
    "releaseRemoved", "recBadgeBg", "recBadgeText", "recDot", "recordFrameContrast", "countdownBg",
    "countdownNumber", "keystrokeBg", "keystrokeText", "modeShot", "modeMeasure", "modeOcr", "modeGif",
    "modeVideo",
];
/// The colors a theme file must give, in the order the theme maker shows them.
pub const REQUIRED: [Token; 8] = [Primary, Secondary, Tertiary, Accent, Background, Surface, TextPrimary, TextOnAccent];

/// Theme.qml's `swatches` when a theme gives none: the editor's stroke colours, 0xRRGGBB.
pub const SWATCHES: [u32; 7] = [0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6, 0xFFFFFF, 0x17153B];

/// The colours of one theme, each 0xAARRGGBB, and its swatches, each 0xRRGGBB.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub is_dark: bool,
    pub colors: [u32; TOKENS],
    pub swatches: Vec<u32>,
}

impl Palette {
    pub fn get(&self, t: Token) -> u32 {
        self.colors[t as usize]
    }
}

/// A theme as its file gives it: the required colours and any overrides.
#[derive(Clone, Debug, PartialEq)]
pub struct Def {
    pub name: String,
    pub is_dark: bool,
    colors: [Option<u32>; TOKENS],
    // Empty when the file gives none.
    swatches: Vec<u32>,
}

impl Default for Def {
    fn default() -> Self {
        Def { name: String::new(), is_dark: false, colors: [None; TOKENS], swatches: Vec::new() }
    }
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
            ThumbTop | MediaText | RecBadgeText | KeystrokeText => 0xFFFF_FFFF,
            ThumbBottom => 0xFFDD_D6EC,
            MediaBase => OPAQUE,
            ModalScrim => with_alpha(0, 0.45),
            ReleaseNew => if dark { 0xFF3F_B950 } else { 0xFF1A_7F37 },
            ReleaseFixed => if dark { 0xFF58_A6FF } else { 0xFF09_69DA },
            ReleaseImproved => if dark { 0xFFA3_71F7 } else { 0xFF82_50DF },
            ReleaseChanged => if dark { 0xFFD2_9922 } else { 0xFF9A_6700 },
            ReleaseRemoved => if dark { 0xFFF8_5149 } else { 0xFFCF_222E },
            RecBadgeBg => with_alpha(0, 0.78),
            RecDot | ModeVideo => 0xFFFF_4D4D,
            RecordFrameContrast | CountdownBg => with_alpha(0, 0.55),
            CountdownNumber | ModeShot => base(Accent),
            KeystrokeBg => with_alpha(0, 0.69),
            ModeMeasure => 0xFF4F_C3F7,
            ModeOcr => 0xFF5A_D17A,
            ModeGif => 0xFFFF_B020,
            _ => OPAQUE,
        };
        let mut colors = [0; TOKENS];
        for (i, c) in colors.iter_mut().enumerate() {
            *c = self.colors[i].unwrap_or_else(|| derived(ALL[i]));
        }
        // The editor keeps a stroke colour as 0xRRGGBB, so a swatch's alpha is dropped.
        let swatches = if self.swatches.is_empty() { SWATCHES.to_vec() } else { self.swatches.iter().map(|c| c & 0xFF_FFFF).collect() };
        Palette { is_dark: dark, colors, swatches }
    }
}

const ALL: [Token; TOKENS] = [
    Primary, Secondary, Tertiary, Accent, Background, BackgroundDeep, Surface, SurfaceTop, SurfaceBottom, SurfaceHi,
    SurfaceHiTop, Divider, EdgeLight, Shadow, TextPrimary, TextOnAccent, Success, Danger, DangerText, TooltipBg,
    TooltipText, ThumbTop, ThumbBottom, MediaBase, MediaText, ModalScrim, ReleaseNew, ReleaseFixed, ReleaseImproved,
    ReleaseChanged, ReleaseRemoved, RecBadgeBg, RecBadgeText, RecDot, RecordFrameContrast, CountdownBg,
    CountdownNumber, KeystrokeBg, KeystrokeText, ModeShot, ModeMeasure, ModeOcr, ModeGif, ModeVideo,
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

// The original's resources/themes, which `seed` puts in the themes folder as files
// the user can edit or delete.
const BUNDLED: [(&str, &str); 5] = [
    ("catppuccin-latte.json", include_str!("../../../assets/themes/catppuccin-latte.json")),
    ("catppuccin-mocha.json", include_str!("../../../assets/themes/catppuccin-mocha.json")),
    ("dracula.json", include_str!("../../../assets/themes/dracula.json")),
    ("gruvbox.json", include_str!("../../../assets/themes/gruvbox.json")),
    ("nord.json", include_str!("../../../assets/themes/nord.json")),
];

// ThemeController.cpp exampleThemeJson: the stock palette under a new name, with the
// keys a theme may set in "_comment" keys, since JSON has no comments.
const EXAMPLE: &str = r##"{
  "_comment": "Unisic custom theme. Save as <anything>.json in this folder;",
  "_comment2": "the app reloads it live. Colors are #RRGGBB or #AARRGGBB.",
  "_comment3": "Optional override keys: backgroundDeep, surfaceTop, surfaceBottom,",
  "_comment4": "surfaceHi, surfaceHiTop, divider, edgeLight, shadow, danger, success,",
  "_comment5": "dangerText, tooltipBg, tooltipText, thumbTop, thumbBottom, swatches,",
  "_comment6": "mediaBase, mediaText, modalScrim, releaseNew, releaseFixed,",
  "_comment7": "releaseImproved, releaseChanged, releaseRemoved, recBadgeBg, recBadgeText,",
  "_comment8": "recDot, recordFrameContrast, countdownBg, countdownNumber, keystrokeBg, keystrokeText.",
  "name": "My Theme",
  "isDark": true,
  "primary": "#17153B",
  "secondary": "#2E236C",
  "tertiary": "#433D8B",
  "accent": "#C8ACD6",
  "bg": "#100E2C",
  "surface": "#1E1B4A",
  "text": "#F3F0FA",
  "textOnAccent": "#1B1834"
}
"##;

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
    from_value(&root, fallback_name)
}

fn from_value(root: &Value, fallback_name: &str) -> Result<Def, String> {
    let obj = root.as_object().ok_or("top level must be a JSON object")?;
    let mut def = Def::default();
    for t in REQUIRED {
        let key = KEYS[t as usize];
        let v = obj.get(key).and_then(Value::as_str).ok_or_else(|| format!("missing required color \"{key}\""))?;
        def.colors[t as usize] = Some(color(v).ok_or_else(|| format!("\"{key}\" is not a color: \"{v}\""))?);
    }
    for (i, key) in KEYS.iter().enumerate().filter(|(i, _)| !REQUIRED.contains(&ALL[*i])) {
        if let Some(v) = obj.get(*key) {
            def.colors[i] = Some(v.as_str().and_then(color).ok_or_else(|| format!("\"{key}\" is not a color"))?);
        }
    }
    def.is_dark = obj.get("isDark").and_then(Value::as_bool).ok_or("missing required boolean \"isDark\"")?;
    if let Some(v) = obj.get("swatches") {
        let list = v.as_array().ok_or("\"swatches\" must be an array of colors")?;
        def.swatches = list.iter().map(|c| c.as_str().and_then(color).ok_or("\"swatches\" entry is not a color")).collect::<Result<_, _>>()?;
    }
    let name = obj.get("name").and_then(Value::as_str).map(str::trim).unwrap_or_default();
    def.name = if name.is_empty() { fallback_name } else { name }.into();
    Ok(def)
}

impl Def {
    /// A theme of the required colors alone, each 0xRRGGBB in [`REQUIRED`] order; the
    /// rest is derived as for a file that gives no more.
    pub fn of(name: &str, is_dark: bool, colors: [u32; 8]) -> Self {
        let mut def = Def { name: name.into(), is_dark, ..Default::default() };
        for (t, c) in REQUIRED.into_iter().zip(colors) {
            def.colors[t as usize] = Some(OPAQUE | c);
        }
        def
    }

    /// The theme as a file [`parse`] reads back: its name, isDark, every color it gives
    /// and its swatches, in the keys the original's files use.
    pub fn to_json(&self) -> String {
        let hex = |c: u32| if c >> 24 == 0xFF { format!("\"#{:06X}\"", c & 0xFF_FFFF) } else { format!("\"#{c:08X}\"") };
        let mut lines = vec![format!("  \"name\": {}", Value::from(self.name.as_str())), format!("  \"isDark\": {}", self.is_dark)];
        lines.extend(self.colors.iter().zip(KEYS).filter_map(|(c, key)| Some(format!("  \"{key}\": {}", hex((*c)?)))));
        if !self.swatches.is_empty() {
            lines.push(format!("  \"swatches\": [{}]", self.swatches.iter().map(|&c| hex(c)).collect::<Vec<_>>().join(", ")));
        }
        format!("{{\n{}\n}}\n", lines.join(",\n"))
    }
}

/// Writes `def` to a new file of `dir` named after the theme, never over a file there
/// (a bundled theme the user kept is theirs): "my-theme.json", else "my-theme-2.json"
/// and so on. Returns the theme's id.
pub fn save_new(dir: &Path, def: &Def) -> std::io::Result<String> {
    let mut stem = String::new();
    for c in def.name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            stem.push(c);
        } else if !stem.is_empty() && !stem.ends_with('-') {
            stem.push('-');
        }
    }
    let stem = match stem.trim_end_matches('-') {
        "" => "theme",
        s => s,
    };
    for n in 1..100 {
        let name = if n == 1 { stem.to_owned() } else { format!("{stem}-{n}") };
        match write_new(dir, &name, def) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            r => return r,
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// Writes `def` to `dir/<name>.json` unless that file is there. Returns the theme's id.
pub fn write_new(dir: &Path, name: &str, def: &Def) -> std::io::Result<String> {
    use std::io::Write;
    fs::create_dir_all(dir)?;
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(dir.join(format!("{name}.json")))?;
    file.write_all(def.to_json().as_bytes()).map(|()| format!("custom:{name}"))
}

/// Puts a gallery theme in `dir` as `<id>.json` and returns its theme id. The same theme
/// installed before is taken again; a different file of that name, the user's own, is
/// kept and the theme goes beside it under a free name.
pub fn install(dir: &Path, theme: &Shared) -> std::io::Result<String> {
    match write_new(dir, &theme.id, &theme.def) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let old = fs::read_to_string(dir.join(format!("{}.json", theme.id))).ok().and_then(|text| parse(&text, &theme.id).ok());
            if old.as_ref() == Some(&theme.def) { Ok(format!("custom:{}", theme.id)) } else { save_new(dir, &theme.def) }
        }
        r => r,
    }
}

/// A theme of the community gallery on unisic.app: its id there, who made it, the theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared {
    pub id: String,
    pub author: String,
    pub def: Def,
}

/// Most gallery themes read; the index is capped by size too, when it is fetched.
pub const SHARED_MAX: usize = 500;

/// An id the gallery gives a theme: also its file name here, so nothing but
/// lowercase letters, digits and dashes.
pub fn shared_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The gallery's index.json: an array of theme files, each with its "id" and "author".
/// An entry that is not a theme, or has a bad id, is left out.
pub fn parse_shared(text: &str) -> Result<Vec<Shared>, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let list = root.as_array().ok_or("the index must be a JSON array")?;
    Ok(list
        .iter()
        .filter_map(|v| {
            let id = v.get("id")?.as_str().filter(|id| shared_id(id))?;
            let author = v.get("author").and_then(Value::as_str).unwrap_or_default().trim().chars().take(64).collect();
            Some(Shared { id: id.into(), author, def: from_value(v, id).ok()? })
        })
        .take(SHARED_MAX)
        .collect())
}

/// `<config>/themes`, where a user drops theme files.
pub fn themes_dir() -> PathBuf {
    crate::config_dir().join("themes")
}

// The *.json files of `dir` by name.
fn theme_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) && p.is_file())
        .collect();
    files.sort();
    files
}

/// ThemeController::seedThemesFolder: puts each bundled theme in `dir` once. `seeded`
/// names the files given before, so one the user deleted stays gone; a folder that is
/// gone gets them all again, the way back to the bundled set. A file already there is
/// never replaced. Returns the files given, to keep for the next start.
pub fn seed(dir: &Path, seeded: Vec<String>) -> Vec<String> {
    let mut seeded = if dir.is_dir() { seeded } else { Vec::new() };
    let made = fs::create_dir_all(dir);
    for (name, text) in BUNDLED {
        if seeded.iter().any(|s| s == name) {
            continue;
        }
        seeded.push(name.into());
        let dest = dir.join(name);
        if made.is_ok() && !dest.exists() {
            if let Err(e) = fs::write(&dest, text) {
                eprintln!("unisic-gpui: {}: {e}", dest.display());
            }
        }
    }
    seeded
}

/// ThemeController::openThemesFolder before it opens `dir`: makes it, with the
/// commented example theme in it when it holds no theme file at all.
pub fn make_folder(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    if theme_files(dir).is_empty() {
        fs::write(dir.join("my-theme.json"), EXAMPLE)?;
    }
    Ok(())
}

/// ThemeController::reloadCustomThemes: the themes of `dir` by id in name order, and
/// "file: reason" for each file that is not a theme.
pub fn scan(dir: &Path) -> (Vec<(String, Def)>, Vec<String>) {
    let (mut themes, mut rejected) = (Vec::new(), Vec::new());
    for file in theme_files(dir) {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        // shortcut: a theme file is small; a huge one is read whole. Cap the size if that bites.
        match fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|text| parse(&text, &stem)) {
            Ok(def) => themes.push((format!("custom:{stem}"), def)),
            Err(why) => rejected.push(format!("{name}: {why}")),
        }
    }
    // shortcut: lower case stands in for localeAwareCompare; enough for Latin names.
    themes.sort_by_cached_key(|(_, def)| def.name.to_lowercase());
    (themes, rejected)
}

/// The themes of the themes folder, as [`scan`] gives them.
pub fn custom() -> Vec<(String, Def)> {
    scan(&themes_dir()).0
}

/// The files of the themes folder that are not themes, each with its reason.
pub fn rejected() -> Vec<String> {
    scan(&themes_dir()).1
}

/// The file in `dir` of the theme `id`, as [`scan`] names it.
pub fn file(dir: &Path, id: &str) -> Option<PathBuf> {
    let stem = id.strip_prefix("custom:")?;
    theme_files(dir).into_iter().find(|file| file.file_stem().is_some_and(|s| s.to_string_lossy() == stem))
}

/// What a [`Watch`] saw change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    /// A file of the themes folder, or the folder itself.
    pub files: bool,
    /// The desktop's colours or glass: Plasma's scheme and accent, COSMIC's frosted glass.
    pub desktop: bool,
}

/// Tells when a theme file is written, added or removed, and when Plasma writes its
/// colour scheme: QFileSystemWatcher in ThemeController, and the palette change Qt
/// sees after Plasma rewrites kdeglobals. Sleeps in the kernel between changes.
pub struct Watch {
    #[cfg(target_os = "linux")]
    fd: std::os::fd::OwnedFd,
    #[cfg(target_os = "linux")]
    themes: PathBuf,
    // The watch descriptors of the themes folder (-1 while it is gone) and its parent.
    #[cfg(target_os = "linux")]
    wds: [i32; 2],
    // Each desktop file with the descriptor of its folder.
    #[cfg(target_os = "linux")]
    desktop: Vec<(i32, std::ffi::OsString)>,
    #[cfg(windows)]
    themes: PathBuf,
    // The change handle on the themes folder, or on its parent while the folder is gone.
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(target_os = "linux")]
impl Watch {
    /// Watches `themes`, its parent for the folder coming back after a delete, and
    /// the `desktop` files (see [`desktop_files`]) whose folder is there.
    pub fn new(themes: &Path, desktop: &[PathBuf]) -> std::io::Result<Self> {
        use libc::*;
        use std::os::fd::FromRawFd;
        let fd = unsafe { inotify_init1(IN_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
        let mut w = Watch { fd, themes: themes.into(), wds: [-1; 2], desktop: Vec::new() };
        if let Some(parent) = themes.parent() {
            w.wds[1] = w.add(parent, IN_CREATE | IN_MOVED_TO | IN_MOVED_FROM | IN_DELETE)?;
        }
        for file in desktop {
            // A COSMIC field nobody has set yet has no folder: the defaults stay.
            if let (Some(dir), Some(name)) = (file.parent(), file.file_name())
                && let Ok(wd) = w.add(dir, IN_CLOSE_WRITE | IN_MOVED_TO)
            {
                w.desktop.push((wd, name.to_owned()));
            }
        }
        w.arm();
        Ok(w)
    }

    fn add(&self, dir: &Path, mask: u32) -> std::io::Result<i32> {
        use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
        // MASK_ADD: two of the folders may be one.
        let mask = mask | libc::IN_MASK_ADD | libc::IN_ONLYDIR;
        match unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), path.as_ptr(), mask) } {
            wd if wd < 0 => Err(std::io::Error::last_os_error()),
            wd => Ok(wd),
        }
    }

    // The themes folder, when it is there.
    fn arm(&mut self) {
        use libc::*;
        let mask = IN_CLOSE_WRITE | IN_MOVED_TO | IN_MOVED_FROM | IN_DELETE | IN_DELETE_SELF | IN_MOVE_SELF;
        self.wds[0] = self.add(&self.themes.clone(), mask).unwrap_or(-1);
    }

    /// Blocks until a theme file or a desktop file changed.
    pub fn wait(&mut self) -> std::io::Result<Change> {
        use libc::*;
        use std::os::fd::AsRawFd;
        let mut events = [0u8; 4096];
        loop {
            let n = unsafe { read(self.fd.as_raw_fd(), events.as_mut_ptr().cast(), events.len()) };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            let (mut change, mut at) = (Change::default(), 0);
            while at + 16 <= n as usize {
                let field = |i: usize| u32::from_ne_bytes(events[at + i..at + i + 4].try_into().unwrap());
                let (wd, mask, len) = (field(0) as i32, field(4), field(12) as usize);
                let name = events.get(at + 16..at + 16 + len).unwrap_or_default();
                let name = name.split(|&b| b == 0).next().unwrap_or_default();
                at += 16 + len;
                let json = name.len() > 5 && name[name.len() - 5..].eq_ignore_ascii_case(b".json");
                if mask & IN_Q_OVERFLOW != 0 {
                    change = Change { files: true, desktop: !self.desktop.is_empty() };
                } else if wd == self.wds[0] && mask & (IN_DELETE_SELF | IN_MOVE_SELF | IN_IGNORED) != 0 {
                    self.wds[0] = -1;
                    change.files = true;
                } else if wd == self.wds[0] && json {
                    change.files = true;
                }
                if wd == self.wds[1] && Some(name) == self.themes.file_name().map(|n| n.as_encoded_bytes()) {
                    self.arm();
                    change.files = true;
                }
                if mask & (IN_CLOSE_WRITE | IN_MOVED_TO) != 0 && self.desktop.iter().any(|(w, n)| *w == wd && n.as_encoded_bytes() == name) {
                    change.desktop = true;
                }
            }
            if change != Change::default() {
                return Ok(change);
            }
        }
    }
}

// A change handle wakes on any write in the folder, with no name: every wake is a
// files change, and the handle is made again for the folder that is there now.
#[cfg(windows)]
impl Watch {
    pub fn new(themes: &Path, _: &[PathBuf]) -> std::io::Result<Self> {
        let mut w = Watch { themes: themes.into(), handle: std::ptr::null_mut() };
        w.arm()?;
        Ok(w)
    }

    fn arm(&mut self) -> std::io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, Storage::FileSystem::*};
        self.close();
        let (dir, filter) = match self.themes.is_dir() {
            true => (self.themes.as_path(), FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE),
            false => (self.themes.parent().unwrap_or(&self.themes), FILE_NOTIFY_CHANGE_DIR_NAME),
        };
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let handle = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 0, filter) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        self.handle = handle;
        Ok(())
    }

    fn close(&mut self) {
        if !self.handle.is_null() {
            unsafe { windows_sys::Win32::Storage::FileSystem::FindCloseChangeNotification(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }

    /// Blocks until something in the themes folder changed, or the folder came or went.
    pub fn wait(&mut self) -> std::io::Result<Change> {
        use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::{INFINITE, WaitForSingleObject}};
        if unsafe { WaitForSingleObject(self.handle, INFINITE) } != WAIT_OBJECT_0 {
            return Err(std::io::Error::last_os_error());
        }
        // Armed again before the caller reads the folder: a write during that read wakes the next wait.
        self.arm()?;
        Ok(Change { files: true, desktop: false })
    }
}

#[cfg(windows)]
impl Drop for Watch {
    fn drop(&mut self) {
        self.close();
    }
}

// shortcut: off Linux and Windows nothing watches; the Reload button reads the folder again.
#[cfg(not(any(target_os = "linux", windows)))]
impl Watch {
    pub fn new(_: &Path, _: &[PathBuf]) -> std::io::Result<Self> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    pub fn wait(&mut self) -> std::io::Result<Change> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Every theme id with the name to show, in the order of the Settings list.
pub fn list() -> Vec<(String, String)> {
    let core = [("system", "System Theme"), ("unisic", "Unisic"), ("dark", "Dark"), ("light", "Light")];
    let core = core.iter().map(|(id, name)| (id.to_string(), name.to_string()));
    core.chain(custom().into_iter().map(|(id, def)| (id, def.name))).collect()
}

/// Where Plasma keeps its colour scheme, when the session is Plasma's.
pub fn kdeglobals() -> Option<PathBuf> {
    on_desktop("KDE").then(|| dirs::config_dir().map(|d| d.join("kdeglobals")))?
}

// One of the desktops XDG_CURRENT_DESKTOP names is `name`.
pub fn on_desktop(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':').any(|d| d.eq_ignore_ascii_case(name))
}

// cosmic-config keeps one RON file per field: <config>/cosmic/<id>/v1/<field>.
fn cosmic_dir(id: &str) -> Option<PathBuf> {
    on_desktop("COSMIC").then(|| dirs::config_dir().map(|d| d.join("cosmic").join(id).join("v1")))?
}

const COSMIC_THEMES: [&str; 2] = ["com.system76.CosmicTheme.Dark", "com.system76.CosmicTheme.Light"];
const COSMIC_FROST: [&str; 3] = ["frosted_windows", "frosted", "alpha_map"];

/// The files of this session's desktop that hold its colours or its glass, for a
/// [`Watch`]: kdeglobals on Plasma, the theme fields of COSMIC.
pub fn desktop_files() -> Vec<PathBuf> {
    let cosmic = COSMIC_THEMES.iter().flat_map(|id| COSMIC_FROST.iter().filter_map(move |f| Some(cosmic_dir(id)?.join(f))));
    let mode = cosmic_dir("com.system76.CosmicTheme.Mode").map(|d| d.join("is_dark"));
    kdeglobals().into_iter().chain(mode).chain(cosmic).collect()
}

// libcosmic's BlurStrength, weakest first, and AlphaMap's field and default for each.
const BLUR_STRENGTHS: [(&str, &str, f32); 14] = [
    ("ExtremelyLow", "extremely_low", 0.9),
    ("ExtremelyLow2", "extremely_low_2", 0.87692),
    ("VeryLow", "very_low", 0.85385),
    ("VeryLow2", "very_low_2", 0.83076),
    ("Low", "low", 0.80769),
    ("Low2", "low_2", 0.78461),
    ("Medium", "medium", 0.76154),
    ("Medium2", "medium_2", 0.73846),
    ("High", "high", 0.71538),
    ("High2", "high_2", 0.69231),
    ("VeryHigh", "very_high", 0.66023),
    ("VeryHigh2", "very_high_2", 0.64615),
    ("ExtremelyHigh", "extremely_high", 0.62308),
    ("ExtremelyHigh2", "extremely_high_2", 0.6),
];

/// COSMIC's Frosted glass for windows, as the ground's opacity libcosmic gives its
/// own windows: `frosted_windows` of the theme in use, `alpha_map` at `frosted`.
/// The three fields are what `cosmic_dir` holds; a missing one is libcosmic's default.
fn cosmic_frost(dir: &Path) -> Option<f32> {
    let field = |name: &str| fs::read_to_string(dir.join(name)).unwrap_or_default();
    if field("frosted_windows").trim() != "true" {
        return None;
    }
    let strength = field("frosted");
    let (_, key, default) = BLUR_STRENGTHS.iter().find(|(name, ..)| *name == strength.trim()).unwrap_or(&BLUR_STRENGTHS[6]);
    // alpha_map is a RON struct, "(extremely_low: 0.9, ...)".
    let map = field("alpha_map");
    let alpha = map.trim().trim_start_matches('(').trim_end_matches(')').split(',').find_map(|pair| {
        let (k, v) = pair.split_once(':')?;
        (k.trim() == *key).then(|| v.trim().parse::<f32>().ok())?
    });
    Some(alpha.unwrap_or(*default).clamp(0., 1.))
}

/// The desktop's colours, which "system" follows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct System {
    /// Whether the desktop asks for a dark scheme.
    pub dark: bool,
    /// The text of KDE's kdeglobals, where Plasma keeps the colour scheme; None
    /// off KDE, where "system" is the stock dark or light theme.
    pub kdeglobals: Option<String>,
    /// COSMIC's Frosted glass for windows, when on: the opacity of a window's ground.
    pub frost: Option<f32>,
}

impl System {
    /// Reads kdeglobals of this session, on Plasma only: one left behind elsewhere
    /// must not win. On COSMIC, its glass from the theme of its own mode.
    pub fn read(dark: bool) -> Self {
        let kdeglobals = kdeglobals().and_then(|path| fs::read_to_string(path).ok());
        let mode = cosmic_dir("com.system76.CosmicTheme.Mode").and_then(|d| fs::read_to_string(d.join("is_dark")).ok());
        let cosmic_dark = mode.map_or(dark, |m| m.trim() == "true");
        let frost = cosmic_dir(COSMIC_THEMES[usize::from(!cosmic_dark)]).and_then(|d| cosmic_frost(&d));
        System { dark, kdeglobals, frost }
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

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-themes-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn bundled_themes_are_seeded_once_and_each_expands() {
        let dir = temp("seed").join("themes");
        let all = seed(&dir, vec![]);
        assert_eq!(all.len(), 5);
        let (found, rejected) = scan(&dir);
        let names: Vec<&str> = found.iter().map(|(_, def)| def.name.as_str()).collect();
        assert_eq!(names, ["Catppuccin Latte", "Catppuccin Mocha", "Dracula", "Gruvbox", "Nord"]);
        assert!(rejected.is_empty(), "{rejected:?}");
        for (_, def) in &found {
            assert!(def.expand().colors.iter().all(|c| c >> 24 != 0), "{}: a token is transparent", def.name);
        }
        // A deleted one stays gone and an edited one is kept; a new folder gets them all.
        fs::remove_file(dir.join("nord.json")).unwrap();
        fs::write(dir.join("dracula.json"), "{}").unwrap();
        assert_eq!(seed(&dir, all.clone()), all);
        assert!(!dir.join("nord.json").exists());
        assert_eq!(seed(&dir, vec![]).len(), 5);
        assert_eq!(fs::read_to_string(dir.join("dracula.json")).unwrap(), "{}");
        assert_eq!(scan(&dir).1, ["dracula.json: missing required color \"primary\""]);
        fs::remove_dir_all(&dir).unwrap();
        seed(&dir, all);
        assert!(dir.join("nord.json").exists());
        assert_eq!(palette("custom:gone", &System::default()), palette("unisic", &System::default()));
    }

    #[test]
    fn a_made_theme_reads_back_and_never_replaces_a_file() {
        for (name, text) in BUNDLED {
            let def = parse(text, name).unwrap();
            assert_eq!(parse(&def.to_json(), "").unwrap(), def, "{name}");
        }
        let dir = temp("save");
        let def = Def::of("  Moje Tło!  ", false, [0x112233, 0x223344, 0x334455, 0x445566, 0x556677, 0x667788, 0x778899, 0x8899AA]);
        assert_eq!(save_new(&dir, &def).unwrap(), "custom:moje-t-o");
        assert_eq!(save_new(&dir, &def).unwrap(), "custom:moje-t-o-2");
        let (found, rejected) = scan(&dir);
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].1, Def { name: "Moje Tło!".into(), ..def.clone() });
        assert_eq!(found[0].1.expand().get(Accent), 0xFF445566);
        assert_eq!(save_new(&dir, &Def::of("***", true, [0; 8])).unwrap(), "custom:theme");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_gallery_index_keeps_only_themes_with_a_good_id() {
        let theme = r##""name": "Dusk", "primary": "#111111", "secondary": "#222222", "tertiary": "#333333", "accent": "#444444", "bg": "#555555", "surface": "#666666", "text": "#777777", "textOnAccent": "#888888", "isDark": true"##;
        let text = format!(
            r#"[{{"id": "dusk", "author": " Ann ", {theme}}}, {{"id": "../evil", {theme}}}, {{"id": "Dusk", {theme}}}, {{"id": "half", "isDark": true}}, {{"id": "no-author", {theme}}}]"#
        );
        let list = parse_shared(&text).unwrap();
        assert_eq!(list.iter().map(|s| (s.id.as_str(), s.author.as_str())).collect::<Vec<_>>(), [("dusk", "Ann"), ("no-author", "")]);
        assert_eq!(list[0].def.name, "Dusk");
        assert_eq!(list[0].def.expand().get(Accent), 0xFF444444);
        assert!(parse_shared("{}").is_err());
        assert!(!shared_id("") && !shared_id(&"a".repeat(65)) && !shared_id("a b") && shared_id("nord-2"));
        let dir = temp("shared");
        assert_eq!(install(&dir, &list[0]).unwrap(), "custom:dusk");
        assert_eq!(install(&dir, &list[0]).unwrap(), "custom:dusk", "installed again");
        let mut other = list[0].clone();
        other.def.name = "Mine".into();
        assert_eq!(install(&dir, &other).unwrap(), "custom:mine", "a different dusk.json is kept");
        assert_eq!(parse(&fs::read_to_string(dir.join("dusk.json")).unwrap(), "").unwrap(), list[0].def);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_theme_may_give_its_own_swatches() {
        let base = r##""primary": "#111111", "secondary": "#222222", "tertiary": "#333333", "accent": "#444444", "bg": "#555555", "surface": "#666666", "text": "#777777", "textOnAccent": "#888888", "isDark": true"##;
        let theme = |swatches: &str| parse(&format!("{{{base}{swatches}}}"), "t").map(|def| def.expand().swatches);
        assert_eq!(theme(""), Ok(SWATCHES.to_vec()));
        assert_eq!(theme(r##", "swatches": []"##), Ok(SWATCHES.to_vec()), "an empty list is the default");
        assert_eq!(theme(r##", "swatches": ["#F00", "#80123456"]"##), Ok(vec![0xFF0000, 0x123456]));
        assert_eq!(theme(r##", "swatches": "#F00""##), Err("\"swatches\" must be an array of colors".into()));
        assert_eq!(theme(r##", "swatches": ["#F00", 5]"##), Err("\"swatches\" entry is not a color".into()));
    }

    #[test]
    fn the_folder_opens_with_an_example_only_when_it_has_no_theme() {
        let dir = temp("example").join("themes");
        make_folder(&dir).unwrap();
        let (found, rejected) = scan(&dir);
        assert_eq!((found[0].0.as_str(), found[0].1.name.as_str(), rejected.len()), ("custom:my-theme", "My Theme", 0));
        assert_eq!(found[0].1.expand().get(Accent), 0xFFC8ACD6);
        assert_eq!(file(&dir, "custom:my-theme"), Some(dir.join("my-theme.json")));
        assert_eq!((file(&dir, "light"), file(&dir, "custom:../my-theme")), (None, None));
        fs::remove_file(dir.join("my-theme.json")).unwrap();
        fs::write(dir.join("mine.json"), "not json").unwrap();
        make_folder(&dir).unwrap();
        assert!(!dir.join("my-theme.json").exists());
        assert!(scan(&dir).1[0].starts_with("mine.json: not valid JSON"));
    }

    #[test]
    fn cosmic_frost_reads_the_alpha_of_the_strength_in_use() {
        let dir = &temp("frost");
        fs::create_dir_all(dir).unwrap();
        assert_eq!(cosmic_frost(dir), None);
        fs::write(dir.join("frosted_windows"), "true").unwrap();
        assert_eq!(cosmic_frost(dir), Some(0.76154));
        fs::write(dir.join("frosted"), "High").unwrap();
        fs::write(dir.join("alpha_map"), "(\n    low: 0.1,\n    high: 0.5,\n    very_high: 0.2,\n)").unwrap();
        assert_eq!(cosmic_frost(dir), Some(0.5));
        fs::write(dir.join("frosted_windows"), "false").unwrap();
        assert_eq!(cosmic_frost(dir), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_watch_wakes_for_theme_files_the_folder_and_kdeglobals() {
        let root = temp("watch");
        let (dir, kde) = (root.join("themes"), root.join("kde"));
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&kde).unwrap();
        let mut watch = Watch::new(&dir, &[kde.join("kdeglobals")]).unwrap();
        fs::write(dir.join("notes.txt"), "x").unwrap();
        fs::write(dir.join("a.JSON"), "{}").unwrap();
        assert_eq!(watch.wait().unwrap(), Change { files: true, desktop: false });
        // Plasma writes a new file and renames it over the old one.
        fs::write(kde.join("kdeglobals.new"), "x").unwrap();
        fs::rename(kde.join("kdeglobals.new"), kde.join("kdeglobals")).unwrap();
        assert!(watch.wait().unwrap().desktop);
        fs::remove_dir_all(&dir).unwrap();
        assert!(watch.wait().unwrap().files);
        fs::create_dir_all(&dir).unwrap();
        assert!(watch.wait().unwrap().files);
        fs::write(dir.join("b.json"), "{}").unwrap();
        assert!(watch.wait().unwrap().files);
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
        assert_eq!(parse(BUNDLED[4].1, "nord").unwrap().expand().get(Danger), 0xFFBF616A);
        // The colours over captures keep fixed hues unless a theme sets them.
        assert_eq!((dark.get(ReleaseNew), light.get(ReleaseNew)), (0xFF3FB950, 0xFF1A7F37));
        assert_eq!((light.get(ModeShot), light.get(CountdownNumber)), (0xFF4C6EF5, 0xFF4C6EF5));
        assert_eq!((light.get(RecBadgeBg), light.get(MediaBase), light.get(ModeGif)), (0xC7000000, 0xFF000000, 0xFFFFB020));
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
        assert_eq!(parse(&ok.replace("#123", "red-ish"), "x").unwrap_err(), "\"primary\" is not a color: \"red-ish\"");
        assert_eq!(parse(&ok.replace("true", "1"), "x").unwrap_err(), "missing required boolean \"isDark\"");
        assert_eq!(parse(&ok.replace("_comment", "danger"), "x").unwrap_err(), "\"danger\" is not a color");
        let modes = ok.replace("\"_comment\":\"x\"", "\"modeGif\":\"#010203\",\"recBadgeBg\":\"#20FFFFFF\",\"releaseRemoved\":\"#ABC\"");
        let p = parse(&modes, "x").unwrap().expand();
        assert_eq!((p.get(ModeGif), p.get(RecBadgeBg), p.get(ReleaseRemoved)), (0xFF010203, 0x20FFFFFF, 0xFFAABBCC));
    }

    const BREEZE_DARK: &str = "[Colors:Button]\nBackgroundNormal=49,54,59\nDecorationHover=61,174,233\n\n\
        [Colors:Selection]\nBackgroundNormal=61,174,233\nForegroundNormal=252,252,252\n\n\
        [Colors:Tooltip]\nBackgroundNormal=49,54,59\nForegroundNormal=252,252,252\n\n\
        [Colors:View]\nForegroundNegative=218,68,83\nForegroundPositive=39,174,96\n\n\
        [Colors:Window]\nBackgroundNormal=42,46,50\nForegroundNormal=252,252,252\n";

    #[test]
    fn system_follows_the_desktop_scheme() {
        let kde = System { dark: true, kdeglobals: Some(BREEZE_DARK.into()), frost: None };
        let p = palette("system", &kde);
        assert_eq!((p.get(Background), p.get(Surface), p.get(Accent)), (0xFF2A2E32, 0xFF31363B, 0xFF3DAEE9));
        assert_eq!((p.get(Success), p.get(Danger), p.get(TextPrimary)), (0xFF27AE60, 0xFFDA4453, 0xFFFCFCFC));
        assert_eq!(p.get(Divider), 0x24FCFCFC);
        // Off KDE, and when the scheme on disk contradicts the desktop: the stock theme.
        assert_eq!(palette("system", &System { dark: true, kdeglobals: None, frost: None }), palette("dark", &kde));
        let light = System { dark: false, kdeglobals: Some(BREEZE_DARK.into()), frost: None };
        assert_eq!(palette("system", &light), palette("light", &kde));
    }
}
