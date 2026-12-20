//! The desktop's icon theme: which file an icon name is there, and whether a glyph can
//! take the app's colour. One lookup for the tool chips (unisic-kit's IconImageProvider
//! twin) and the pictures of applications and games.

use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// At most `limit` bytes of a file, empty when it cannot be read.
pub fn read_up_to(path: &Path, limit: u64) -> Vec<u8> {
    let mut out = Vec::new();
    if let Ok(file) = fs::File::open(path) {
        let _ = file.take(limit).read_to_end(&mut out);
    }
    out
}

/// XDG_DATA_HOME, then XDG_DATA_DIRS, with the spec's defaults.
pub fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| dirs::home_dir().map(|h| h.join(".local/share")));
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter().chain(shared.split(':').filter(|d| !d.is_empty()).map(PathBuf::from)).collect()
}

/// The file of `icon` nearest `size` px in the desktop's icon theme, the themes it
/// inherits, then hicolor (QIcon::hasThemeIcon's reach). The theme's name is read once
/// a run; each call reads the index.theme files of the chain (1 MB each at most) and
/// asks for the icon in every folder they list.
pub fn find(icon: &str, size: u32) -> Option<PathBuf> {
    static THEME: OnceLock<Option<String>> = OnceLock::new();
    // A name is a file name here, never a path out of the theme.
    if icon.is_empty() || icon.contains(['/', '\\']) {
        return None;
    }
    let mut bases: Vec<PathBuf> = data_dirs().into_iter().map(|d| d.join("icons")).collect();
    bases.extend(dirs::home_dir().map(|h| h.join(".icons")));
    themed_icon(icon, THEME.get_or_init(desktop_icon_theme).as_deref(), &bases, size)
}

/// The groups of an ini text as desktop entries and index.theme write them: group, key, value.
pub fn ini(text: &str) -> HashMap<&str, HashMap<&str, &str>> {
    let mut groups: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut group = "";
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name;
        } else if let Some((key, value)) = line.split_once('=') {
            groups.entry(group).or_default().entry(key.trim()).or_insert(value.trim());
        }
    }
    groups
}

/// The desktop's icon theme as Qt's platform theme takes it: Plasma's kdeglobals
/// [Icons] Theme, GNOME's org.gnome.desktop.interface icon-theme; None elsewhere.
fn desktop_icon_theme() -> Option<String> {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let on = |name: &str| desktops.split(':').any(|d| d.eq_ignore_ascii_case(name));
    if on("KDE") {
        let text = dirs::config_dir().map(|d| String::from_utf8_lossy(&read_up_to(&d.join("kdeglobals"), 1 << 20)).into_owned()).unwrap_or_default();
        return Some(kde_icon_theme(&text));
    }
    if on("GNOME") {
        let out = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "icon-theme"]).output().ok()?;
        let theme = String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string();
        return (out.status.success() && !theme.is_empty()).then_some(theme);
    }
    None
}

/// kdeglobals' [Icons] Theme, Plasma's breeze when it has none.
fn kde_icon_theme(kdeglobals: &str) -> String {
    ini(kdeglobals).get("Icons").and_then(|g| g.get("Theme")).filter(|t| !t.is_empty()).unwrap_or(&"breeze").to_string()
}

/// The icon theme spec's FindIcon for a `size` px icon: `theme`, the themes it inherits
/// depth first, then hicolor. `bases` are the icon folders, in the order they are searched.
pub fn themed_icon(icon: &str, theme: Option<&str>, bases: &[PathBuf], size: u32) -> Option<PathBuf> {
    let mut seen = Vec::new();
    theme.and_then(|theme| in_theme_chain(icon, theme, bases, size, &mut seen)).or_else(|| in_theme_chain(icon, "hicolor", bases, size, &mut seen))
}

fn in_theme_chain(icon: &str, theme: &str, bases: &[PathBuf], size: u32, seen: &mut Vec<String>) -> Option<PathBuf> {
    // An Inherits loop, or a chain past any real one, ends the walk.
    if seen.iter().any(|s| s == theme) || seen.len() >= 32 {
        return None;
    }
    seen.push(theme.to_string());
    let roots: Vec<PathBuf> = bases.iter().map(|b| b.join(theme)).filter(|r| r.is_dir()).collect();
    let text = roots.iter().map(|r| r.join("index.theme")).find(|i| i.is_file()).map(|i| String::from_utf8_lossy(&read_up_to(&i, 1 << 20)).into_owned())?;
    let index = ini(&text);
    let group = |name: &str| index.get(name).cloned().unwrap_or_default();
    let head = group("Icon Theme");
    // LookupIcon: of the folders that hold the icon, the one nearest the size.
    let found = head.get("Directories").unwrap_or(&"").split(',').map(str::trim).filter(|d| !d.is_empty()).filter_map(|dir| {
        let file = roots.iter().flat_map(|r| ["png", "svg"].map(|ext| r.join(dir).join(format!("{icon}.{ext}")))).find(|f| f.is_file())?;
        Some((size_distance(&group(dir), size), file))
    });
    found.min_by_key(|(distance, _)| *distance).map(|(_, file)| file).or_else(|| {
        let parents = head.get("Inherits").unwrap_or(&"").split(',').map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect::<Vec<_>>();
        parents.iter().find_map(|parent| in_theme_chain(icon, parent, bases, size, seen))
    })
}

/// DirectorySizeDistance of an index.theme folder group for an icon of `size` px at scale 1.
fn size_distance(dir: &HashMap<&str, &str>, size: u32) -> u32 {
    let int = |key| dir.get(key).and_then(|v| v.parse::<u32>().ok());
    let Some(nominal) = int("Size") else { return u32::MAX };
    let scale = int("Scale").unwrap_or(1).max(1);
    let within = |min: u32, max: u32| if size < min { min - size } else { size.saturating_sub(max) };
    match dir.get("Type").copied().unwrap_or("Threshold") {
        "Fixed" => (nominal * scale).abs_diff(size),
        "Scalable" => within(int("MinSize").unwrap_or(nominal) * scale, int("MaxSize").unwrap_or(nominal) * scale),
        _ => {
            let threshold = int("Threshold").unwrap_or(2);
            within(nominal.saturating_sub(threshold) * scale, (nominal + threshold) * scale)
        }
    }
}

/// IconImageProvider's tintable, on RGBA bytes: a line glyph covers little of its canvas
/// and survives being flattened to one colour; a filled body (over 55% of the pixels
/// above alpha 100) would turn into a blob.
pub fn tintable(rgba: &[u8]) -> bool {
    let total = rgba.len() / 4;
    let opaque = rgba.chunks_exact(4).filter(|p| p[3] > 100).count();
    total > 0 && (opaque as f64) < total as f64 * 0.55
}

/// tintPixmap (SourceIn): every pixel takes `rgb` and keeps its alpha.
pub fn tint(rgba: &mut [u8], rgb: u32) {
    for p in rgba.chunks_exact_mut(4) {
        p[..3].copy_from_slice(&rgb.to_be_bytes()[1..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_name_is_found_in_the_desktop_theme_and_what_it_inherits() {
        let scratch = |tag: &str| {
            let dir = std::env::temp_dir().join(format!("unisic-icons-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            dir
        };
        let (user, system) = (scratch("user"), scratch("system"));
        let theme = |base: &Path, name: &str, index: &str, icons: &[&str]| {
            fs::create_dir_all(base.join(name)).unwrap();
            fs::write(base.join(name).join("index.theme"), index).unwrap();
            for icon in icons {
                fs::create_dir_all(base.join(name).join(icon).parent().unwrap()).unwrap();
                fs::write(base.join(name).join(icon), "").unwrap();
            }
        };
        theme(&user, "Mine", "[Icon Theme]\nInherits=Parent\nDirectories=48x48/apps\n[48x48/apps]\nSize=48\n", &["48x48/apps/own.png"]);
        theme(&system, "Parent", "[Icon Theme]\nInherits=Mine,hicolor\nDirectories=apps/32,apps/256\n[apps/32]\nSize=32\nType=Fixed\n[apps/256]\nSize=128\nScale=2\nType=Fixed\n", &["apps/32/game.png", "apps/256/game.svg", "apps/32/small.png"]);
        theme(&system, "hicolor", "[Icon Theme]\nDirectories=scalable/apps,48x48/apps\n[scalable/apps]\nSize=128\nMinSize=16\nMaxSize=512\nType=Scalable\n[48x48/apps]\nSize=48\n", &["scalable/apps/game.svg", "48x48/apps/own.png", "48x48/apps/plain.png"]);
        let bases = [user.clone(), system.clone()];
        let at = |icon, theme, size| themed_icon(icon, theme, &bases, size).map(|p| p.strip_prefix(&system).or_else(|_| p.strip_prefix(&user)).unwrap().to_string_lossy().replace('\\', "/"));
        let found = |icon, theme| at(icon, theme, 256);

        assert_eq!(found("own", Some("Mine")).as_deref(), Some("Mine/48x48/apps/own.png"));
        assert_eq!(found("game", Some("Mine")).as_deref(), Some("Parent/apps/256/game.svg"));
        // A chip's glyph asks for its own size and gets the folder nearest it.
        assert_eq!(at("game", Some("Mine"), 36).as_deref(), Some("Parent/apps/32/game.png"));
        assert_eq!(found("small", Some("Mine")).as_deref(), Some("Parent/apps/32/small.png"));
        assert_eq!(found("plain", Some("Mine")).as_deref(), Some("hicolor/48x48/apps/plain.png"));
        assert_eq!(found("game", None).as_deref(), Some("hicolor/scalable/apps/game.svg"));
        assert_eq!(found("game", Some("Missing")).as_deref(), Some("hicolor/scalable/apps/game.svg"));
        assert_eq!(found("absent", Some("Mine")), None);

        let dir = |pairs: &[(&'static str, &'static str)]| pairs.iter().copied().collect::<HashMap<_, _>>();
        assert_eq!(size_distance(&dir(&[("Size", "48"), ("Threshold", "300")]), 256), 0);
        assert_eq!(size_distance(&dir(&[("Size", "48")]), 256), 206);
        assert_eq!(size_distance(&dir(&[("Size", "16"), ("Type", "Scalable"), ("MaxSize", "64"), ("Scale", "2")]), 256), 128);
        assert_eq!(size_distance(&dir(&[]), 256), u32::MAX);

        assert_eq!(kde_icon_theme("[General]\nTheme=x\n[Icons]\n# Theme=old\nTheme=Papirus-Dark\n"), "Papirus-Dark");
        assert_eq!(kde_icon_theme("[General]\nName=Breeze\n"), "breeze");
        assert_eq!(find("../../etc/passwd", 16), None);
        let _ = (fs::remove_dir_all(user), fs::remove_dir_all(system));
    }

    #[test]
    fn a_line_glyph_takes_the_colour_and_a_filled_body_does_not() {
        // 4 pixels: one opaque, one faint (alpha 100 does not count), two clear.
        let mut line = vec![9, 9, 9, 255, 9, 9, 9, 100, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(tintable(&line));
        tint(&mut line, 0x102030);
        assert_eq!(line, [0x10, 0x20, 0x30, 255, 0x10, 0x20, 0x30, 100, 0x10, 0x20, 0x30, 0, 0x10, 0x20, 0x30, 0]);
        // 3 of 4 above alpha 100 is a filled body; 2 of 4 is still a glyph.
        assert!(!tintable(&[0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 101, 0, 0, 0, 0]));
        assert!(tintable(&[0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!tintable(&[]));
    }
}
