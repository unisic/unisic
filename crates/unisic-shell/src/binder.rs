// Desktop shortcut stores, after unisic/src/hotkeys/ShortcutBinder.cpp and the kit's
// ShortcutKeyMap.h: where neither KGlobalAccel nor the GlobalShortcuts portal can bind
// a key, each action becomes a custom shortcut in the desktop's own settings that runs
// `unisic --hotkey <id>`; the running instance takes it over the socket.
//
// COSMIC and Singularity (labwc) are files we rewrite, niri includes a file of ours in
// its config.kdl, GNOME, Cinnamon and Xfce go through gsettings and xfconf-query.
// Everything else gets copy-paste text.
//
// Ours are told apart by "unisic", as in the original, whose entries this app replaces.
// A debug build takes only its own: it runs beside an installed Unisic.

use unisic_i18n::{arg, tr, trc, trn};
use crate::{Action, Shell};
use gpui::{App, Div, StyledText, TextRun, div, font, prelude::*, px};
use regex::Regex;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, Instant},
};
use unisic_kit::kit::{Variant, button, icon, surface_card};
use unisic_kit::theme::*;

const MARKER: &str = " --hotkey ";
const BESIDE: bool = cfg!(all(debug_assertions, not(test)));
const OURS: &str = if BESIDE { "debug/unisic" } else { "unisic" };
/// What the ids we write start with, and an id holds that we replace.
const ID_PREFIX: &str = if BESIDE { "unisicdev-" } else { "unisic-" };

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backend {
    Cosmic,
    Gnome,
    Cinnamon,
    Xfce,
    Singularity,
    Niri,
    Manual,
}

#[cfg_attr(test, derive(Clone))]
pub struct Binding {
    /// Also the `--hotkey` argument.
    pub action_id: String,
    /// Shown as the custom shortcut's name.
    pub name: String,
    /// "Meta+Shift+S, Print"; "" is unbound.
    pub portable: String,
    pub command: String,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub ok: bool,
    pub error: String,
    /// Action names with no key this store can express.
    pub skipped: Vec<String>,
    /// Action names whose key the desktop already uses for a built-in shortcut. Written
    /// anyway, but a custom shortcut loses that fight without a word. On niri ours would
    /// win it, so there the user's bind stays and ours is left out.
    pub taken: Vec<String>,
    pub written: usize,
}

/// Runs a tool and gives its stdout when it exits with 0.
type Run<'a> = dyn FnMut(&str, &[&str]) -> Option<String> + 'a;

fn is_ours(command: &str) -> bool {
    command.contains(MARKER) && command.contains(OURS)
}

// ---------------------------------------------------------------- key mapping

#[derive(Debug, Default, PartialEq)]
pub struct Chord {
    /// Any of "Super", "Ctrl", "Alt", "Shift", in the order typed.
    pub mods: Vec<&'static str>,
    /// X keysym name ("s", "F5", "Print"); "" for a modifier alone.
    pub key: String,
    pub ok: bool,
}

fn map_modifier(token: &str) -> Option<&'static str> {
    Some(match token.trim().to_lowercase().as_str() {
        "meta" | "super" | "win" => "Super",
        "ctrl" | "control" => "Ctrl",
        "alt" => "Alt",
        "shift" => "Shift",
        _ => return None,
    })
}

/// Qt's portable key name as an X keysym name, "" for a key we cannot name.
fn map_key(token: &str) -> String {
    let t = token.trim();
    let mut chars = t.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_alphabetic() {
            return t.to_lowercase();
        }
        if c.is_ascii_digit() {
            return t.into();
        }
        return match c {
            '/' => "slash",
            '\\' => "backslash",
            ',' => "comma",
            '.' => "period",
            ';' => "semicolon",
            '\'' => "apostrophe",
            '[' => "bracketleft",
            ']' => "bracketright",
            '-' => "minus",
            '=' => "equal",
            '`' => "grave",
            _ => "",
        }
        .into();
    }
    if t.len() <= 3
        && let Some(n) = t.strip_prefix(['F', 'f']).and_then(|n| n.parse::<u32>().ok())
        && (1..=35).contains(&n)
    {
        return format!("F{n}");
    }
    match t.to_lowercase().as_str() {
        "print" => "Print",
        "return" | "enter" => "Return",
        "space" => "space",
        "esc" | "escape" => "Escape",
        "tab" => "Tab",
        "backspace" => "BackSpace",
        "del" | "delete" => "Delete",
        "ins" | "insert" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pgup" | "pageup" => "Prior",
        "pgdown" | "pagedown" => "Next",
        "left" => "Left",
        "right" => "Right",
        "up" => "Up",
        "down" => "Down",
        "menu" => "Menu",
        _ => "",
    }
    .into()
}

/// One "Meta+Shift+S". A modifier alone stays ok with an empty key: COSMIC binds a bare
/// Super, the other stores drop it.
pub fn parse_chord(chord: &str) -> Chord {
    let mut mods = Vec::new();
    let mut keys = Vec::new();
    for token in chord.trim().split('+').filter(|t| !t.is_empty()) {
        match map_modifier(token) {
            Some(m) if !mods.contains(&m) => mods.push(m),
            Some(_) => {}
            None => keys.push(token),
        }
    }
    match keys.as_slice() {
        [] if !mods.is_empty() => Chord { mods, key: String::new(), ok: true },
        [key] => {
            let key = map_key(key);
            if key.is_empty() { Chord::default() } else { Chord { mods, key, ok: true } }
        }
        _ => Chord::default(),
    }
}

pub fn parse_all(portable: &str) -> Vec<Chord> {
    portable.split(',').filter(|c| !c.is_empty()).map(parse_chord).collect()
}

fn joined(c: &Chord, names: [&str; 4]) -> String {
    if !c.ok || c.key.is_empty() {
        return String::new();
    }
    let part = |m: &&str| names[["Super", "Ctrl", "Alt", "Shift"].iter().position(|n| n == m).unwrap_or(0)];
    c.mods.iter().map(part).collect::<String>() + &c.key
}

/// "W-S-s", a labwc keybind; "" when the chord has no base key.
pub fn to_labwc_key(c: &Chord) -> String {
    joined(c, ["W-", "C-", "A-", "S-"])
}

/// "<Super><Shift>s", what gsettings and xfconf parse; "" when the chord has no base key.
pub fn to_gtk_accel(c: &Chord) -> String {
    joined(c, ["<Super>", "<Control>", "<Alt>", "<Shift>"])
}

// ---------------------------------------------------------------- files

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// The text a rewrite starts from: "" when the file is not there yet. One that cannot be
/// read is an error, never replaced by our entries alone.
fn read_existing(path: &Path) -> Result<String, Outcome> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Outcome { error: arg(tr("Could not read %1"), &[&path.display()]), ..Default::default() }),
        text => Ok(text.unwrap_or_default()),
    }
}

/// Whole file or none, like the original's QSaveFile.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("unisic.tmp");
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&tmp, text))
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|_| arg(tr("Could not write %1"), &[&path.display()]))
}

fn rewritten(path: &Path, text: &str) -> Outcome {
    match write(path, text) {
        Ok(()) => Outcome { ok: true, ..Default::default() },
        Err(error) => Outcome { error, ..Default::default() },
    }
}

// ---------------------------------------------------------------- COSMIC (RON)

fn cosmic_path(config: &Path) -> PathBuf {
    config.join("cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom")
}

fn ron_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `(modifiers: [Super, Shift], key: "s"): Spawn("…"),`
fn cosmic_entry(c: &Chord, command: &str) -> String {
    let mods = format!("modifiers: [{}]", c.mods.join(", "));
    let tuple = if c.key.is_empty() { format!("({mods})") } else { format!("({mods}, key: {})", ron_string(&c.key)) };
    format!("    {tuple}: Spawn({}),", ron_string(command))
}

/// Drops our Spawn entries, compact or in the multi-line form COSMIC's settings rewrite
/// the file into. A key tuple holds brackets, never parens, so `[^()]*` spans it.
fn cosmic_strip_ours(text: &str) -> String {
    static ENTRY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\([^()]*\)\s*:\s*Spawn\(\s*"[^"]*--hotkey[^"]*"\s*\)\s*,?"#).unwrap());
    static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n[ \t]*\n([ \t]*\n)+").unwrap());
    let kept = ENTRY.replace_all(text, |m: &regex::Captures| if is_ours(&m[0]) { String::new() } else { m[0].to_string() });
    BLANKS.replace_all(&kept, "\n\n").into_owned()
}

fn cosmic_install(bindings: &[Binding], config: &Path) -> Outcome {
    let path = cosmic_path(config);
    let text = match read_existing(&path) {
        Ok(text) => cosmic_strip_ours(&text),
        Err(outcome) => return outcome,
    };
    let mut entries = String::new();
    let (mut written, mut skipped) = (0, Vec::new());
    for b in bindings.iter().filter(|b| !b.portable.trim().is_empty()) {
        let before = written;
        for c in parse_all(&b.portable).iter().filter(|c| c.ok) {
            entries += &(cosmic_entry(c, &b.command) + "\n");
            written += 1;
        }
        if written == before {
            skipped.push(b.name.clone());
        }
    }
    let rebuilt = match text.rfind('}') {
        None => format!("{{\n{entries}}}\n"),
        Some(close) => {
            let head = text[..close].trim_end();
            format!("{}\n{entries}}}\n", if head.is_empty() { "{" } else { head })
        }
    };
    Outcome { written, skipped, ..rewritten(&path, &rebuilt) }
}

// ---------------------------------------------------------------- gsettings

fn gv_string(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn gv_string_array(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|s| gv_string(s)).collect::<Vec<_>>().join(", "))
}

/// The quoted strings of a gsettings array print ("['a', 'b']" or "@as []").
fn parse_gsettings_array(text: &str) -> Vec<String> {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"'((?:[^'\\]|\\.)*)'").unwrap());
    QUOTED.captures_iter(text).map(|c| c[1].replace("\\'", "'").replace("\\\\", "\\")).collect()
}

/// One comparable form of a GTK accelerator: modifiers lowercased, aliases folded and
/// sorted, so "<Shift><Super>1" and "<Super><Shift>1" are the same chord.
fn normalize_accel(accel: &str) -> String {
    static MOD: LazyLock<Regex> = LazyLock::new(|| Regex::new("<([A-Za-z_]+)>").unwrap());
    let mut mods: Vec<String> = Vec::new();
    let mut end = 0;
    for m in MOD.captures_iter(accel) {
        let name = match m[1].to_lowercase().as_str() {
            "primary" | "ctrl" => "control".to_string(),
            "mod4" | "meta" => "super".to_string(),
            other => other.to_string(),
        };
        if !mods.contains(&name) {
            mods.push(name);
        }
        end = m.get(0).map_or(end, |m| m.end());
    }
    mods.sort();
    format!("{}|{}", mods.join("+"), accel[end..].to_lowercase())
}

struct Profile {
    list_schema: &'static str,
    list_key: &'static str,
    /// The list holds full dconf paths (GNOME) or bare names (Cinnamon).
    list_stores_paths: bool,
    reloc_schema: &'static str,
    path_base: &'static str,
    /// Cinnamon's binding is `as`, GNOME's is `s`.
    binding_is_array: bool,
    /// Schemas with the desktop's own shortcuts, read for the clash report only.
    reserved: &'static [&'static str],
    /// gnome-shell answers <Super><Shift>N from its <Super>N app keys, a half that is
    /// in no schema; the original's defaults are exactly those.
    app_switch_shift: bool,
}

const GNOME: Profile = Profile {
    list_schema: "org.gnome.settings-daemon.plugins.media-keys",
    list_key: "custom-keybindings",
    list_stores_paths: true,
    reloc_schema: "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding",
    path_base: "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/",
    binding_is_array: false,
    reserved: &[
        "org.gnome.shell.keybindings",
        "org.gnome.desktop.wm.keybindings",
        "org.gnome.mutter.keybindings",
        "org.gnome.mutter.wayland.keybindings",
        "org.gnome.settings-daemon.plugins.media-keys",
        "org.gnome.shell.extensions.dash-to-dock",
    ],
    app_switch_shift: true,
};

const CINNAMON: Profile = Profile {
    list_schema: "org.cinnamon.desktop.keybindings",
    list_key: "custom-list",
    list_stores_paths: false,
    reloc_schema: "org.cinnamon.desktop.keybindings.custom-keybinding",
    path_base: "/org/cinnamon/desktop/keybindings/custom-keybindings/",
    binding_is_array: true,
    reserved: &[
        "org.cinnamon.desktop.keybindings.wm",
        "org.cinnamon.desktop.keybindings.media-keys",
        "org.cinnamon.settings-daemon.plugins.media-keys",
        "org.cinnamon.muffin.keybindings",
    ],
    app_switch_shift: false,
};

/// Every accelerator the desktop's own schemas hold. A schema this install lacks makes
/// gsettings fail and is skipped.
fn reserved_accels(p: &Profile, run: &mut Run) -> Vec<String> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\S+\s+(\S+)\s+(.*)$").unwrap());
    let mut out = Vec::new();
    for schema in p.reserved {
        let Some(text) = run("gsettings", &["list-recursively", schema]) else { continue };
        for line in text.lines() {
            let Some(m) = LINE.captures(line) else { continue };
            // These schemas also hold dconf paths and display names; an accelerator
            // has neither a slash nor a space.
            for value in parse_gsettings_array(&m[2]).iter().filter(|v| !v.is_empty() && !v.contains(['/', ' '])) {
                out.push(normalize_accel(value));
                if p.app_switch_shift && (m[1].starts_with("switch-to-application-") || m[1].starts_with("app-hotkey-")) {
                    out.push(normalize_accel(&format!("<Shift>{value}")));
                }
            }
        }
    }
    out
}

/// The relocatable schema at a list item's path.
fn gsettings_target(p: &Profile, item: &str) -> String {
    if p.list_stores_paths { format!("{}:{item}", p.reloc_schema) } else { format!("{}:{}{item}/", p.reloc_schema, p.path_base) }
}

/// Resets our entries in the list and gives back the user's.
fn gsettings_kept(p: &Profile, run: &mut Run) -> Result<Vec<String>, String> {
    let failed = || format!("gsettings get {} {} failed", p.list_schema, p.list_key);
    let list = run("gsettings", &["get", p.list_schema, p.list_key]).ok_or_else(failed)?;
    let mut kept = Vec::new();
    for item in parse_gsettings_array(&list) {
        if item.contains(ID_PREFIX) {
            run("gsettings", &["reset-recursively", &gsettings_target(p, &item)]);
        } else {
            kept.push(item);
        }
    }
    Ok(kept)
}

fn gsettings_set_list(p: &Profile, list: &[String], run: &mut Run) -> Result<(), String> {
    run("gsettings", &["set", p.list_schema, p.list_key, &gv_string_array(list)])
        .map(|_| ())
        .ok_or_else(|| format!("gsettings set {} {} failed", p.list_schema, p.list_key))
}

fn gsettings_install(p: &Profile, bindings: &[Binding], run: &mut Run) -> Outcome {
    let mut r = Outcome::default();
    let mut list = match gsettings_kept(p, run) {
        Ok(kept) => kept,
        Err(error) => return Outcome { error, ..r },
    };
    let reserved = reserved_accels(p, run);
    for b in bindings.iter().filter(|b| !b.portable.trim().is_empty()) {
        let accels: Vec<String> = parse_all(&b.portable).iter().map(to_gtk_accel).filter(|a| !a.is_empty()).collect();
        if accels.is_empty() {
            r.skipped.push(b.name.clone());
            continue;
        }
        // Written even when taken: the built-in may have been rebound since.
        if accels.iter().any(|a| reserved.contains(&normalize_accel(a))) {
            r.taken.push(b.name.clone());
        }
        // Cinnamon: one entry per action with every accelerator. GNOME's binding is a
        // single string, so one entry per accelerator.
        let entries: Vec<(String, String)> = if p.binding_is_array {
            vec![(format!("{ID_PREFIX}{}", b.action_id), gv_string_array(&accels))]
        } else {
            accels.iter().enumerate().map(|(i, a)| (format!("{ID_PREFIX}{}-{i}", b.action_id), gv_string(a))).collect()
        };
        let mut any = false;
        for (segment, binding) in entries {
            let path = format!("{}{segment}/", p.path_base);
            let target = format!("{}:{path}", p.reloc_schema);
            let name = gv_string(&format!("Unisic: {}", b.name));
            let sets = [("name", name.as_str()), ("command", &gv_string(&b.command)), ("binding", &binding)];
            // All three, even after a failure, like the original.
            let ok = sets.iter().fold(true, |ok, (key, value)| run("gsettings", &["set", &target, key, value]).is_some() && ok);
            if ok {
                list.push(if p.list_stores_paths { path } else { segment });
                r.written += 1;
                any = true;
            }
        }
        if !any && p.binding_is_array {
            r.skipped.push(b.name.clone());
        }
    }
    match gsettings_set_list(p, &list, run) {
        Ok(()) => Outcome { ok: true, ..r },
        Err(error) => Outcome { error, ..r },
    }
}

fn gsettings_remove(p: &Profile, run: &mut Run) -> Outcome {
    match gsettings_kept(p, run).and_then(|kept| gsettings_set_list(p, &kept, run)) {
        Ok(()) => Outcome { ok: true, ..Default::default() },
        Err(error) => Outcome { error, ..Default::default() },
    }
}

// ---------------------------------------------------------------- Xfce (xfconf)

const XFCE_CHANNEL: &str = "xfce4-keyboard-shortcuts";

fn xfce_remove(run: &mut Run) -> Outcome {
    static GAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").unwrap());
    // No listing means no properties yet, which is not an error.
    let listing = run("xfconf-query", &["-c", XFCE_CHANNEL, "-l", "-v"]).unwrap_or_default();
    for row in listing.lines() {
        let Some(gap) = GAP.find(row) else { continue };
        let (prop, value) = (&row[..gap.start()], row[gap.start()..].trim());
        if prop.starts_with("/commands/custom/") && is_ours(value) {
            run("xfconf-query", &["-c", XFCE_CHANNEL, "-p", prop, "-r"]);
        }
    }
    Outcome { ok: true, ..Default::default() }
}

fn xfce_install(bindings: &[Binding], run: &mut Run) -> Outcome {
    let mut r = xfce_remove(run);
    for b in bindings.iter().filter(|b| !b.portable.trim().is_empty()) {
        let before = r.written;
        for accel in parse_all(&b.portable).iter().map(to_gtk_accel).filter(|a| !a.is_empty()) {
            let prop = format!("/commands/custom/{accel}");
            // -n creates and fails on a taken accelerator: skip rather than clobber.
            if run("xfconf-query", &["-c", XFCE_CHANNEL, "-p", &prop, "-n", "-t", "string", "-s", &b.command]).is_some() {
                r.written += 1;
            }
        }
        if r.written == before {
            r.skipped.push(b.name.clone());
        }
    }
    r
}

// ---------------------------------------------------------------- Singularity (labwc)

fn labwc_path(config: &Path) -> PathBuf {
    config.join("labwc/rc.xml")
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn labwc_entry(key: &str, command: &str) -> String {
    format!("    <keybind key=\"{}\"><action name=\"Execute\"><command>{}</command></action></keybind>", xml_escape(key), xml_escape(command))
}

/// Drops every keybind whose command is ours: the one-line form we write, a
/// pretty-printed one, and a self-closing element is never read past.
fn labwc_strip_ours(text: &str) -> String {
    const OPEN: &str = "<keybind";
    const CLOSE: &str = "</keybind>";
    let blank = |c: char| c == ' ' || c == '\t';
    let mut out = String::new();
    let mut pos = 0;
    let mut from = 0;
    while let Some(at) = text[from..].find(OPEN).map(|i| i + from) {
        let after = at + OPEN.len();
        from = after;
        if text[after..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let tag_end = text[after..].find(['<', '>']).map(|i| i + after);
        let self_closing = tag_end.is_some_and(|e| text[e..].starts_with('>') && text[..e].ends_with('/'));
        let end = match (self_closing, tag_end, text[after..].find(CLOSE)) {
            (true, Some(e), _) => e + 1,
            (false, _, Some(i)) => after + i + CLOSE.len(),
            _ => continue,
        };
        let start = pos + text[pos..at].trim_end_matches(blank).len();
        let rest = text[end..].trim_start_matches(blank);
        let end = text.len() - rest.len() + usize::from(rest.starts_with('\n'));
        out += &text[pos..start];
        if !is_ours(&text[start..end]) {
            out += &text[start..end];
        }
        pos = end;
        from = end;
    }
    out + &text[pos..]
}

fn singularity_install(bindings: &[Binding], config: &Path) -> Outcome {
    let path = labwc_path(config);
    let text = match read_existing(&path) {
        Ok(text) => labwc_strip_ours(&text),
        Err(outcome) => return outcome,
    };
    let mut entries = String::new();
    let (mut written, mut skipped) = (0, Vec::new());
    for b in bindings.iter().filter(|b| !b.portable.trim().is_empty()) {
        let before = written;
        for key in parse_all(&b.portable).iter().map(to_labwc_key).filter(|k| !k.is_empty()) {
            entries += &(labwc_entry(&key, &b.command) + "\n");
            written += 1;
        }
        if written == before {
            skipped.push(b.name.clone());
        }
    }
    // Ours go last inside <keyboard>: on a duplicate key labwc keeps the later bind.
    let rebuilt = match (text.rfind("</keyboard>"), text.rfind("</labwc_config>")) {
        (Some(at), _) => format!("{}{entries}{}", &text[..at], &text[at..]),
        (None, Some(at)) => format!("{}  <keyboard>\n{entries}  </keyboard>\n{}", &text[..at], &text[at..]),
        (None, None) => format!("<labwc_config>\n  <keyboard>\n{entries}  </keyboard>\n</labwc_config>\n"),
    };
    Outcome { written, skipped, ..rewritten(&path, &rebuilt) }
}

// ---------------------------------------------------------------- niri (KDL)

const NIRI_FILE: &str = "unisic.kdl";

/// The config niri reads; NIRI_CONFIG is niri's own variable.
fn niri_path(config: &Path) -> PathBuf {
    let named = std::env::var_os("NIRI_CONFIG").filter(|p| !p.is_empty() && !cfg!(test));
    named.map_or_else(|| config.join("niri/config.kdl"), PathBuf::from)
}

/// One comparable form of a niri bind, whatever the order and the spelling of its parts.
/// `Mod` is Super on a real session.
fn niri_chord(bind: &str) -> String {
    let mut mods: Vec<String> = bind
        .to_lowercase()
        .split('+')
        .map(|part| match part {
            "mod" | "win" => "super",
            "control" => "ctrl",
            "page_up" => "prior",
            "page_down" => "next",
            other => other,
        }.to_string())
        .collect();
    let key = mods.pop().unwrap_or_default();
    mods.sort();
    format!("{}|{key}", mods.join("+"))
}

/// What each line of the user's config binds. A bind in a file it includes is not seen:
/// ours comes later there, and niri takes the later one.
fn niri_bound(text: &str) -> Vec<String> {
    static BIND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^[ \t]*([A-Za-z0-9_+]+)(?:[ \t]+[a-z-]+=[^{\n]*)?[ \t]*\{").unwrap());
    BIND.captures_iter(text).map(|m| niri_chord(&m[1])).collect()
}

/// The config without the line that includes our file.
fn niri_strip_ours(text: &str) -> String {
    static LINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\n[ \t]*include\b[^\n]*"unisic\.kdl"[^\n]*\z|(?m:^)[ \t]*include\b[^\n]*"unisic\.kdl"[^\n]*(?:\n|\z)"#).unwrap());
    LINE.replace_all(text, "").into_owned()
}

/// Asks niri itself. The text is tried from a file beside the config, where its
/// relative includes resolve.
fn niri_accepts(path: &Path, text: &str, run: &mut Run) -> bool {
    let trial = path.with_file_name(".unisic-check.kdl");
    let ok = write(&trial, text).is_ok() && run("niri", &["validate", "-c", &trial.to_string_lossy()]).is_some();
    let _ = std::fs::remove_file(trial);
    ok
}

/// A dotfiles symlink stays one: its target is what gets rewritten.
fn niri_write(path: &Path, text: &str) -> Result<(), String> {
    write(&std::fs::canonicalize(path).unwrap_or_else(|_| path.into()), text)
}

/// Our binds go to a file of their own, included last. niri reloads by itself, and a
/// config it cannot read would take every bind away, so each text is checked first.
fn niri_install(bindings: &[Binding], config: &Path, run: &mut Run) -> Outcome {
    let failed = |error| Outcome { error, ..Default::default() };
    let path = niri_path(config);
    // A missing one is not ours to create: niri writes its own at the first start.
    let Ok(text) = std::fs::read_to_string(&path) else { return failed(arg(tr("Could not read %1"), &[&path.display()])) };
    let bound = niri_bound(&text);
    let mut r = Outcome { ok: true, ..Default::default() };
    let mut used = Vec::new();
    let mut ours = String::from("// Written by Unisic: Settings, Hotkeys.\nbinds {\n");
    for b in bindings.iter().filter(|b| !b.portable.trim().is_empty()) {
        let (before, mut taken) = (r.written, false);
        for c in parse_all(&b.portable).iter().filter(|c| c.ok && !c.key.is_empty()) {
            let keys = joined(c, ["Super+", "Ctrl+", "Alt+", "Shift+"]);
            let chord = niri_chord(&keys);
            if bound.contains(&chord) || used.contains(&chord) {
                taken = true;
                continue;
            }
            // niri writes KDL strings as COSMIC writes RON's.
            let title = ron_string(&format!("Unisic: {}", b.name));
            ours += &format!("    {keys} repeat=false hotkey-overlay-title={title} {{ spawn-sh {}; }}\n", ron_string(&b.command));
            used.push(chord);
            r.written += 1;
        }
        if taken {
            r.taken.push(b.name.clone());
        } else if r.written == before {
            r.skipped.push(b.name.clone());
        }
    }
    ours += "}\n";
    let refused = || failed(arg(tr("niri does not accept %1, so nothing was changed"), &[&path.display()]));
    if !niri_accepts(&path, &ours, run) {
        return refused();
    }
    let file = path.with_file_name(NIRI_FILE);
    let old = std::fs::read_to_string(&file).ok();
    if let Err(error) = niri_write(&file, &ours) {
        return failed(error);
    }
    if niri_strip_ours(&text) != text {
        return r;
    }
    // `optional` is niri 26.04: with it, a deleted unisic.kdl does not cost the whole config.
    let with = |include: &str| if text.is_empty() || text.ends_with('\n') { format!("{text}{include}\n") } else { format!("{text}\n{include}") };
    let new = ["include optional=true \"unisic.kdl\"", "include \"unisic.kdl\""].map(with).into_iter().find(|new| niri_accepts(&path, new, run));
    let error = match new.map(|new| niri_write(&path, &new)) {
        Some(Ok(())) => return r,
        Some(Err(error)) => failed(error),
        None => refused(),
    };
    let _ = old.map_or_else(|| std::fs::remove_file(&file), |old| std::fs::write(&file, old));
    error
}

fn niri_remove(config: &Path) -> Outcome {
    let path = niri_path(config);
    if std::fs::read_to_string(&path).is_ok_and(|text| niri_strip_ours(&text) == text) {
        // No include: only the file may be left.
        let _ = std::fs::remove_file(path.with_file_name(NIRI_FILE));
        return Outcome { ok: true, ..Default::default() };
    }
    let r = strip_file(&std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone()), niri_strip_ours);
    if r.ok {
        let _ = std::fs::remove_file(path.with_file_name(NIRI_FILE));
    }
    r
}

fn strip_file(path: &Path, strip: fn(&str) -> String) -> Outcome {
    if !path.exists() {
        return Outcome { ok: true, ..Default::default() };
    }
    match std::fs::read_to_string(path) {
        Ok(text) => rewritten(path, &strip(&text)),
        Err(_) => Outcome { error: arg(tr("Could not read %1"), &[&path.display()]), ..Default::default() },
    }
}

// ---------------------------------------------------------------- the store API

pub fn detect(desktop: &str, have_tool: impl Fn(&str) -> bool) -> Backend {
    let d = desktop.to_lowercase();
    let with = |tool: &str, backend| if have_tool(tool) { backend } else { Backend::Manual };
    if d.contains("cosmic") {
        Backend::Cosmic
    } else if d.contains("niri") {
        with("niri", Backend::Niri)
    } else if d.contains("cinnamon") {
        with("gsettings", Backend::Cinnamon)
    } else if d.contains("xfce") {
        with("xfconf-query", Backend::Xfce)
    } else if ["gnome", "budgie", "unity", "pop"].iter().any(|n| d.contains(n)) {
        with("gsettings", Backend::Gnome)
    } else if d.contains("singularity") {
        Backend::Singularity
    } else {
        Backend::Manual
    }
}

impl Backend {
    pub fn auto_installable(self) -> bool {
        self != Backend::Manual
    }

    pub fn desktop_name(self) -> &'static str {
        match self {
            Backend::Cosmic => "COSMIC",
            Backend::Gnome => "GNOME",
            Backend::Cinnamon => "Cinnamon",
            Backend::Xfce => "Xfce",
            Backend::Singularity => "Singularity",
            Backend::Niri => "niri",
            Backend::Manual => "",
        }
    }
}

/// Replaces our own entries with `bindings`; the user's other shortcuts stay.
fn install_in(b: Backend, bindings: &[Binding], config: &Path, run: &mut Run) -> Outcome {
    match b {
        Backend::Cosmic => cosmic_install(bindings, config),
        Backend::Gnome => gsettings_install(&GNOME, bindings, run),
        Backend::Cinnamon => gsettings_install(&CINNAMON, bindings, run),
        Backend::Xfce => xfce_install(bindings, run),
        Backend::Singularity => singularity_install(bindings, config),
        Backend::Niri => niri_install(bindings, config, run),
        Backend::Manual => Outcome { error: "No auto-install backend".into(), ..Default::default() },
    }
}

fn remove_in(b: Backend, config: &Path, run: &mut Run) -> Outcome {
    match b {
        Backend::Cosmic => strip_file(&cosmic_path(config), cosmic_strip_ours),
        Backend::Gnome => gsettings_remove(&GNOME, run),
        Backend::Cinnamon => gsettings_remove(&CINNAMON, run),
        Backend::Xfce => xfce_remove(run),
        Backend::Singularity => strip_file(&labwc_path(config), labwc_strip_ours),
        Backend::Niri => niri_remove(config),
        Backend::Manual => Outcome { ok: true, ..Default::default() },
    }
}

/// Our entries are in the store right now. Only Singularity's store is rewritten by
/// the desktop itself, so only there is the question asked.
fn present_in(b: Backend, config: &Path) -> bool {
    b == Backend::Singularity && is_ours(&read(&labwc_path(config)))
}

/// The store runs a program other than `exe` for us: an older version's entries, or ours
/// from before this program moved.
fn foreign_in(b: Backend, exe: &str, config: &Path, run: &mut Run) -> bool {
    let command = hotkey_command(exe, "");
    let other = |text: &str| text.lines().any(|line| is_ours(line) && !line.contains(&command));
    // ron_string undone.
    let unquoted = |path: &Path| read(path).replace("\\\"", "\"").replace("\\\\", "\\");
    let listed = |p: &Profile, run: &mut Run| {
        let list = run("gsettings", &["get", p.list_schema, p.list_key]).unwrap_or_default();
        // Written all at once, so one of them speaks for the rest.
        parse_gsettings_array(&list).iter().find(|item| item.contains(ID_PREFIX)).is_some_and(|item| {
            let runs = run("gsettings", &["get", &gsettings_target(p, item), "command"]).unwrap_or_default();
            !runs.contains(gv_string(&command).trim_matches('\''))
        })
    };
    match b {
        Backend::Cosmic => other(&unquoted(&cosmic_path(config))),
        Backend::Niri => other(&unquoted(&niri_path(config).with_file_name(NIRI_FILE))),
        Backend::Singularity => other(&read(&labwc_path(config)).replace("&quot;", "\"").replace("&gt;", ">").replace("&lt;", "<").replace("&amp;", "&")),
        Backend::Gnome => listed(&GNOME, run),
        Backend::Cinnamon => listed(&CINNAMON, run),
        Backend::Xfce => other(&run("xfconf-query", &["-c", XFCE_CHANNEL, "-l", "-v"]).unwrap_or_default()),
        Backend::Manual => false,
    }
}

fn manual_where(b: Backend) -> String {
    let text = match b {
        Backend::Singularity => {
            return format!(
                "{}\n\n```\n<keybind key=\"W-S-s\"><action name=\"Execute\"><command>unisic --hotkey capture-region</command></action></keybind>\n```\n\n{}",
                tr("Singularity: add each command as a <keybind> inside <keyboard> in ~/.config/labwc/rc.xml, e.g."),
                tr("then run `labwc --reconfigure`. Note: Singularity rewrites this file when you edit its own shortcuts, so prefer the automatic setup above."),
            );
        }
        Backend::Cosmic => tr("COSMIC: Settings → Keyboard → Custom shortcuts → Add shortcut, one per command."),
        Backend::Gnome => tr("GNOME: Settings → Keyboard → View and Customize Shortcuts → Custom Shortcuts, one per command."),
        Backend::Cinnamon => tr("Cinnamon: System Settings → Keyboard → Shortcuts → Custom Shortcuts → Add custom shortcut, one per command."),
        Backend::Xfce => tr("Xfce: Settings → Keyboard → Application Shortcuts → Add, one per command."),
        Backend::Niri => "niri (config.kdl):\n\n```\nbinds {\n    Mod+Shift+S { spawn \"unisic\" \"--hotkey\" \"capture-region\"; }\n}\n```",
        Backend::Manual => {
            "Hyprland (hyprland.conf): `bind = SUPER SHIFT, S, exec, unisic --hotkey capture-region`\n\
             sway (config): `bindsym $mod+Shift+s exec unisic --hotkey capture-region`"
        }
    };
    text.to_owned()
}

/// The commands and where this desktop wants them, as the original's Markdown.
pub fn manual_text(b: Backend, bindings: &[Binding]) -> String {
    let mut out = String::from("```\n");
    for bind in bindings {
        let key = if bind.portable.trim().is_empty() { tr("(unset)") } else { &bind.portable };
        out += &format!("{}    # {} - {key}\n", bind.command, bind.name);
    }
    out + "```\n\n" + &manual_where(b)
}

// ---------------------------------------------------------------- this desktop

fn have_tool(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).is_file()))
}

pub fn backend() -> Backend {
    detect(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(), have_tool)
}

/// Blocking, 5 s at most: these tools answer well under a second.
pub(crate) fn run_tool(program: &str, args: &[&str]) -> Option<String> {
    use std::{io::Read, process::Stdio};
    let mut child = std::process::Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        stdout.read_to_string(&mut text).map(|_| text).ok()
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let text = reader.join().ok()??;
    status.success().then_some(text)
}

fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_default()
}

/// Not waited for: the re-assert below runs on the app thread, and labwc rereads
/// rc.xml on the next login anyway.
fn labwc_reconfigure() {
    let _ = std::process::Command::new("labwc").arg("--reconfigure").spawn();
}

pub fn install(b: Backend, bindings: &[Binding]) -> Outcome {
    let r = install_in(b, bindings, &config_dir(), &mut run_tool);
    if r.ok && b == Backend::Singularity {
        labwc_reconfigure();
    }
    r
}

pub fn remove(b: Backend) -> Outcome {
    let r = remove_in(b, &config_dir(), &mut run_tool);
    if r.ok && b == Backend::Singularity && labwc_path(&config_dir()).exists() {
        labwc_reconfigure();
    }
    r
}

/// hotkeyActions() in the original's order, which is the order of the pasted commands,
/// then the port's own.
const ORDER: [Action; 25] = [
    Action::CaptureFullscreen,
    Action::CaptureRegion,
    Action::CaptureScroll,
    Action::CaptureWindow,
    Action::RecordGif,
    Action::RecordVideo,
    Action::OcrRegion,
    Action::CopyLast,
    Action::InstantReplay,
    Action::RecordScreen,
    Action::GifScreen,
    Action::RecordWindow,
    Action::PauseRecording,
    Action::Measure,
    Action::EditImage,
    Action::TrimVideo,
    Action::UploadFile,
    Action::UploadClipboard,
    Action::QrClipboard,
    Action::ReplayToggle,
    Action::Clip(0),
    Action::Clip(1),
    Action::Clip(2),
    Action::Clip(3),
    Action::Mark,
];

/// Our binary and `--hotkey <id>`. COSMIC and the gsettings and xfconf command fields
/// split the string like a shell, so a path with anything special is quoted.
fn hotkey_command(exe: &str, id: &str) -> String {
    let plain = exe.chars().all(|c| c.is_ascii_alphanumeric() || "_./:-".contains(c));
    let exe = if plain { exe.to_string() } else { format!("'{}'", exe.replace('\'', "'\\''")) };
    format!("{exe}{MARKER}{id}")
}

fn bindings(cx: &App) -> Vec<Binding> {
    let exe = unisic_update::stage::launcher().to_string_lossy().into_owned();
    let keys = &cx.global::<Shell>().hotkeys;
    let binding = |a: Action| Binding { action_id: a.id().into(), name: a.label().into(), portable: keys.binding(a).into(), command: hotkey_command(&exe, a.id()) };
    ORDER.into_iter().map(binding).collect()
}

fn available(cx: &App) -> bool {
    cx.try_global::<Shell>().is_some_and(|s| s.hotkeys.backend != crate::hotkeys::Backend::None)
}

/// No hotkey backend here, but a store we can write: the rows record keys and
/// "Add shortcuts to <desktop>" binds them.
pub fn auto(cx: &App) -> bool {
    cx.has_global::<Shell>() && !available(cx) && backend().auto_installable()
}

/// AppContext::desktopShortcutsCheck: installs our entries and removes them again, so
/// the user's other shortcuts stay as they were; ours come back if they were added.
pub fn check(cx: &App) -> String {
    if available(cx) {
        return "SKIP (native hotkey backend active)".into();
    }
    if !auto(cx) {
        return "SKIP (no writable store here; copy-paste only)".into();
    }
    let b = backend();
    let ins = install(b, &bindings(cx));
    let rem = remove(b);
    if cx.global::<Shell>().shortcuts_installed {
        install(b, &bindings(cx));
    }
    let yn = |ok: bool| if ok { "y" } else { "n" };
    if ins.ok && ins.written > 0 && rem.ok {
        format!("PASS ({} install+remove round-trip, {} entries)", b.desktop_name(), ins.written)
    } else {
        format!("FAIL ({}: install ok={} n={}, remove ok={})", b.desktop_name(), yn(ins.ok), ins.written, yn(rem.ok))
    }
}

/// The "Global hotkeys unavailable on this desktop" group is shown.
pub fn unavailable(cx: &App) -> bool {
    cx.has_global::<Shell>() && !available(cx)
}

/// HotkeyRow's visible: App.hotkeysAvailable || App.desktopShortcutsAuto.
pub fn keys_shown(cx: &App) -> bool {
    !unavailable(cx) || auto(cx)
}

fn install_message(desktop: &str, r: &Outcome) -> String {
    let mut msg = arg(&trn("Added %n shortcut(s) to %1", r.written as i64), &[&desktop]);
    if !r.skipped.is_empty() {
        msg += &format!(" {}", arg(tr("(skipped, no mappable key: %1)"), &[&r.skipped.join(", ")]));
    }
    if !r.taken.is_empty() {
        msg += &format!(". {}", arg(tr("%1 already uses these keys - change them in Hotkeys: %2"), &[&desktop, &r.taken.join(", ")]));
    }
    msg
}

fn install_now(cx: &mut App) {
    let b = backend();
    if !b.auto_installable() {
        return crate::toast(tr("This desktop can't be set up automatically - use the commands below."), cx);
    }
    let r = install(b, &bindings(cx));
    if !r.ok {
        return crate::toast(arg(tr("Could not add shortcuts: %1"), &[&r.error]), cx);
    }
    let shell = cx.global_mut::<Shell>();
    shell.shortcuts_installed = true;
    // The toast goes away; the row of a key that is taken keeps saying so.
    let taken = ORDER.into_iter().filter(|a| r.taken.iter().any(|name| name == a.label()));
    shell.hotkeys.conflicts = taken.map(|a| (a, crate::hotkeys::taken_elsewhere(a, shell.hotkeys.binding(a)))).collect();
    crate::save(cx);
    crate::toast(install_message(b.desktop_name(), &r), cx);
}

fn remove_now(cx: &mut App) {
    let b = backend();
    let r = remove(b);
    if !r.ok {
        return crate::toast(arg(tr("Could not remove shortcuts: %1"), &[&r.error]), cx);
    }
    let shell = cx.global_mut::<Shell>();
    shell.shortcuts_installed = false;
    shell.hotkeys.conflicts.clear();
    crate::save(cx);
    crate::toast(arg(tr("Removed Unisic shortcuts from %1"), &[&b.desktop_name()]), cx);
}

/// The shortcuts the user gave an older version in this desktop's settings run this app
/// from now on. Asked at every start, as that one can put its own back.
pub(crate) fn adopt(cx: &mut App) {
    let b = backend();
    if !crate::replace::wanted() || !crate::desktop_enabled("hotkeys") || !b.auto_installable() {
        return;
    }
    let bindings = bindings(cx);
    let exe = unisic_update::stage::launcher().to_string_lossy().into_owned();
    let done = cx.background_spawn(async move { foreign_in(b, &exe, &config_dir(), &mut run_tool).then(|| install(b, &bindings)) });
    cx.spawn(async move |cx| match done.await {
        Some(r) if r.ok => cx.update(|cx| {
            cx.global_mut::<Shell>().shortcuts_installed = true;
            crate::save(cx);
        }),
        Some(r) => eprintln!("unisic: the old version's shortcuts in {}: {}", b.desktop_name(), r.error),
        None => {}
    })
    .detach();
}

/// The overwrites in a row before this one: a restore that held for `held` ended the row
/// when that is longer than a desktop answering our write takes.
fn in_a_row(misses: u32, held: Duration) -> u32 {
    if held < Duration::from_secs(10) { misses } else { 0 }
}

/// Singularity regenerates rc.xml from its template on login and on any shortcut edit,
/// dropping our keybinds; once the user has added them, put them back.
// shortcut: the file is looked at once a second instead of watched (a watcher would be
// a new dependency); the original's 1 s debounce gives the same delay.
pub(crate) fn arm_reassert(cx: &mut App) {
    let b = backend();
    if b != Backend::Singularity || !crate::desktop_enabled("hotkeys") {
        return;
    }
    cx.spawn(async move |cx| {
        let path = labwc_path(&config_dir());
        let stamp = || std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let mut seen = None;
        let (mut misses, mut told, mut restored) = (0, false, Instant::now());
        loop {
            let now = stamp();
            if seen.replace(now) != Some(now) {
                let go = cx.update(|cx| cx.global::<Shell>().shortcuts_installed && !available(cx) && !present_in(b, &config_dir()));
                misses = if go { in_a_row(misses, restored.elapsed()) } else { 0 };
                if go && misses == 5 {
                    // A desktop that rewrites the file in answer to ours would make
                    // this a rewrite war; stop until the next launch.
                    return eprintln!("unisic: {} wiped our shortcuts 5 times in a row, giving up", b.desktop_name());
                } else if go {
                    misses += 1;
                    let r = cx.update(|cx| install(b, &bindings(cx)));
                    if r.ok {
                        restored = Instant::now();
                        eprintln!("unisic: re-asserted {} shortcuts in {}", r.written, b.desktop_name());
                    } else if !std::mem::replace(&mut told, true) {
                        cx.update(|cx| crate::toast(arg(tr("Couldn't restore the Unisic shortcuts in %1: %2"), &[&b.desktop_name(), &r.error]), cx));
                    }
                    seen = Some(stamp());
                }
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }
    })
    .detach();
}

// ---------------------------------------------------------------- the Hotkeys pane

fn small(text: impl Into<gpui::SharedString>, color: impl Into<gpui::Hsla>) -> Div {
    div().w_full().text_size(px(FONT_S)).text_color(color.into()).child(text.into())
}

/// The "Global shortcuts" group: how keys are bound here, the button, what an edit does.
pub fn head(cx: &App) -> Div {
    use crate::hotkeys::Backend as Keys;
    let backend = cx.try_global::<Shell>().map_or(Keys::None, |s| s.hotkeys.backend);
    let desktop = self::backend().desktop_name();
    let (how, label, after) = match backend {
        Keys::None => (
            arg(tr("Record the key you want for each action, then use “Add shortcuts to %1” below - Unisic binds each one as a command in %1's keyboard settings."), &[&desktop]),
            arg(tr("Add shortcuts to %1"), &[&desktop]),
            arg(tr("Changing a key here updates the stored shortcut; press “Add shortcuts to %1” to write it into the desktop."), &[&desktop]),
        ),
        Keys::Portal => (
            tr("Registered through the system GlobalShortcuts portal. Your desktop may show a one-time confirmation dialog; the binding it decides on is final (on Hyprland bind the ids in hyprland.conf).").into(),
            tr("Apply hotkeys").into(),
            tr("Keys recorded here are suggestions passed to the portal; the system dialog confirms or adjusts them.").into(),
        ),
        Keys::X11 => (
            trc("SettingsPage", "Registered directly with the X server (XGrabKey) for this X11 session. Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.").into(),
            tr("Apply hotkeys").into(),
            tr("Shortcuts apply immediately on this X11 session (grabbed straight from the X server).").into(),
        ),
        Keys::Win32 => (
            trc("SettingsPage", "Registered directly with Windows (RegisterHotKey). Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.").into(),
            tr("Apply hotkeys").into(),
            tr("Shortcuts apply immediately. A key another app already registered is reported as taken.").into(),
        ),
        Keys::Carbon => (
            trc("SettingsPage", "Registered directly with macOS (RegisterEventHotKey). Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.").into(),
            tr("Apply hotkeys").into(),
            tr("Shortcuts apply immediately. A key another app already registered is reported as taken.").into(),
        ),
        Keys::KGlobalAccel => (
            trc("SettingsPage", "Registered through KDE global shortcuts (KGlobalAccel). Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.").into(),
            tr("Apply hotkeys").into(),
            tr("Shortcuts apply immediately and stay in sync with KDE System Settings; an edit made there shows up here too.").into(),
        ),
    };
    let apply = button("hotkeys-apply", label, "", Variant::Filled, true).on_click(move |_, _, cx| {
        if backend == Keys::None {
            install_now(cx);
        } else {
            cx.global::<Shell>().hotkeys.apply_all();
            crate::toast(tr("Hotkeys re-registered"), cx);
        }
    });
    // The emergency stop has no row of its own to mark.
    let stop = cx.try_global::<Shell>().and_then(|s| s.hotkeys.conflicts.get(&crate::Action::StopRecording)).cloned();
    // One card like the action rows under it: what binds the keys and what an edit does
    // on the left, the button beside them rather than floating between the two.
    let tile = div().size(px(32.)).flex_none().flex().items_center().justify_center().rounded(px(RADIUS_S)).bg(ACCENT_14).child(icon("line-keyboard", 18.));
    let text = div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).child(small(how, TEXT_SECONDARY)).child(small(after, TEXT_TERTIARY)).when(crate::gamepad::SUPPORTED, |d| {
        d.child(small(tr("A game controller works too: add a shortcut and press one of its buttons, or hold several together."), TEXT_TERTIARY))
    })
    .child(small(tr("The wheel click and the side buttons of a mouse work too, alone or with Ctrl, Alt, Shift or Meta. The app under the pointer still gets the click."), TEXT_TERTIARY));
    div()
        .w_full()
        .p(px(SPACING_M))
        .flex()
        .flex_col()
        .gap(px(SPACING_S))
        .rounded(px(RADIUS_M))
        .border_1()
        .border_color(ACCENT_10)
        .bg(card_fill(rgb(SURFACE)))
        .child(div().flex().items_center().gap(px(SPACING_M)).child(tile).child(text).child(div().flex_none().child(apply)))
        .when_some(stop, |d, text| d.child(small(text, rgb(DANGER))))
}

/// Markdown as far as manual_text uses it: fenced blocks and inline code.
fn markdown(text: &str) -> Div {
    let mut col = div().flex().flex_col().gap(px(SPACING_S)).text_size(px(FONT_S)).text_color(TEXT_SECONDARY);
    for (i, part) in text.split("```").enumerate() {
        let part = part.trim_matches('\n');
        if part.is_empty() {
            continue;
        }
        if i % 2 == 1 {
            let code = div().p(px(SPACING_S)).rounded(px(RADIUS_S)).bg(card_fill(rgb(PRIMARY))).font_family(FONT_MONO).overflow_hidden().child(part.to_string());
            col = col.child(code);
            continue;
        }
        let mut plain = String::new();
        let mut runs = Vec::new();
        for (j, piece) in part.split('`').enumerate().filter(|(_, p)| !p.is_empty()) {
            plain += piece;
            let family = if j % 2 == 1 { FONT_MONO } else { FONT_FAMILY };
            runs.push(TextRun { len: piece.len(), font: font(family), color: TEXT_SECONDARY.into(), background_color: None, underline: None, strikethrough: None });
        }
        col = col.child(StyledText::new(plain).with_runs(runs));
    }
    col
}

/// The "Global hotkeys unavailable on this desktop" card: the one-click writer where
/// the desktop has a store, the commands to paste where it has none.
pub fn card(cx: &App) -> Div {
    let b = backend();
    let auto = auto(cx);
    let desktop = b.desktop_name();
    let open = cx.try_global::<Shell>().is_some_and(|s| s.manual_open);
    let manual = if cx.has_global::<Shell>() { manual_text(b, &bindings(cx)) } else { String::new() };
    let mut col = div().flex().flex_col().gap(px(SPACING_M)).child(
        div().w_full().text_size(px(FONT_S + 1.)).text_color(TEXT_SECONDARY).child(
            tr("This desktop offers neither KGlobalAccel nor a working GlobalShortcuts portal, so Unisic cannot register global shortcuts itself. Instead each capture action can be bound to a command in your desktop's own shortcut settings; a running Unisic instance then picks it up."),
        ),
    );
    if auto {
        let add = button("shortcuts-add", arg(tr("Add shortcuts to %1"), &[&desktop]), "", Variant::Filled, false).on_click(|_, _, cx| install_now(cx));
        let remove = button("shortcuts-remove", tr("Remove"), "", Variant::Ghost, true).on_click(|_, _, cx| remove_now(cx));
        let toggle = button("shortcuts-commands", if open { tr("Hide commands") } else { tr("Show commands") }, "", Variant::Ghost, true).on_click(|_, _, cx| {
            let shell = cx.global_mut::<Shell>();
            shell.manual_open = !shell.manual_open;
            cx.refresh_windows();
        });
        col = col
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACING_S))
                    .child(small(arg(tr("Unisic can add these to %1 for you, using the keys above - they stay editable in %1's own keyboard settings."), &[&desktop]), TEXT_TERTIARY))
                    .child(div().flex().items_center().gap(px(SPACING_S)).child(add).child(remove)),
            )
            .child(div().w_full().h(px(1.)).bg(DIVIDER))
            .child(div().flex().child(toggle));
    }
    if !auto || open {
        let lead = if auto { String::new() } else { format!("{}\n\n", trc("SettingsPage", "Bind these commands in your desktop:")) };
        col = col.child(markdown(&format!("{lead}{manual}")));
    }
    surface_card().child(col)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: [(&str, Backend); 6] =
        [("niri", Backend::Niri), ("COSMIC", Backend::Cosmic), ("ubuntu:GNOME", Backend::Gnome), ("X-Cinnamon", Backend::Cinnamon), ("XFCE", Backend::Xfce), ("Singularity", Backend::Singularity)];

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-binder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn bind(id: &str, name: &str, keys: &str) -> Binding {
        Binding { action_id: id.into(), name: name.into(), portable: keys.into(), command: format!("/usr/bin/unisic --hotkey {id}") }
    }

    fn sample() -> Vec<Binding> {
        vec![bind("capture-region", "Region", "Meta+Shift+S"), bind("capture-fullscreen", "Full screen", "Print")]
    }

    fn no_tools(program: &str, _: &[&str]) -> Option<String> {
        panic!("a file store must not run {program}")
    }

    fn seed(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    // The original's tests/ShortcutBinderTest.cpp, case by case, with our binary's name.

    #[test]
    fn maps_keys() {
        let c = parse_chord("Meta+Shift+S");
        assert!(c.ok);
        assert_eq!((c.key.as_str(), &c.mods), ("s", &vec!["Super", "Shift"]));
        assert_eq!(to_gtk_accel(&c), "<Super><Shift>s");
        assert_eq!(parse_chord("Print").key, "Print");
        assert_eq!(parse_chord("F5").key, "F5");
        assert_eq!(parse_chord("Ctrl+PgUp").key, "Prior");
        assert_eq!(to_gtk_accel(&parse_chord("Ctrl+Alt+G")), "<Control><Alt>g");
        // A modifier alone: COSMIC can bind it, gsettings and Xfce cannot.
        let meta = parse_chord("Meta");
        assert!(meta.ok && meta.key.is_empty() && to_gtk_accel(&meta).is_empty());
        assert!(!parse_chord("Meta+@").ok && !parse_chord("").ok);
        let all = parse_all("Meta+Shift+S, Print");
        assert!(all.len() == 2 && all[0].ok && all[1].ok);
    }

    #[test]
    fn labwc_key_form() {
        assert_eq!(to_labwc_key(&parse_chord("Meta+Shift+S")), "W-S-s");
        assert_eq!(to_labwc_key(&parse_chord("Ctrl+Alt+G")), "C-A-g");
        assert_eq!(to_labwc_key(&parse_chord("Print")), "Print");
        assert!(to_labwc_key(&parse_chord("Meta")).is_empty());
    }

    #[test]
    fn cosmic_writes_spawn_entries() {
        let config = temp("cosmic-write");
        let r = install_in(Backend::Cosmic, &sample(), &config, &mut no_tools);
        assert!(r.ok && r.written == 2);
        let text = read(&cosmic_path(&config));
        assert!(text.contains("Spawn(\"/usr/bin/unisic --hotkey capture-region\")"));
        assert!(text.contains("key: \"s\"") && text.contains("key: \"Print\""));
        assert!(text.trim().starts_with('{') && text.trim().ends_with('}'));
    }

    #[test]
    fn cosmic_keeps_the_users_entries_and_is_idempotent() {
        let config = temp("cosmic-keep");
        let path = cosmic_path(&config);
        seed(&path, "{\n    (\n        modifiers: [\n            Super,\n        ],\n        key: \"t\",\n    ): System(Terminal),\n}\n");
        assert!(install_in(Backend::Cosmic, &sample(), &config, &mut no_tools).ok);
        assert!(install_in(Backend::Cosmic, &sample(), &config, &mut no_tools).ok);
        let text = read(&path);
        assert!(text.contains("System(Terminal)"));
        assert_eq!(text.matches("--hotkey capture-region").count(), 1);
        assert_eq!(text.matches("--hotkey capture-fullscreen").count(), 1);
    }

    #[test]
    fn an_unreadable_store_is_left_alone() {
        // Another test in this binary may set the system's language first: pin one.
        unisic_i18n::set_language("en");
        let config = temp("unreadable");
        for (backend, path) in [(Backend::Cosmic, cosmic_path(&config)), (Backend::Singularity, labwc_path(&config))] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"\xff\xfe not text").unwrap();
            let r = install_in(backend, &sample(), &config, &mut no_tools);
            assert!(!r.ok && r.error.starts_with("Could not read"), "{backend:?}: {}", r.error);
            assert_eq!(std::fs::read(&path).unwrap(), b"\xff\xfe not text");
        }
    }

    #[test]
    fn cosmic_strips_our_multiline_entry_on_reinstall() {
        let config = temp("cosmic-multi");
        let path = cosmic_path(&config);
        seed(
            &path,
            "{\n    (\n        modifiers: [\n            Super,\n            Shift,\n        ],\n        key: \"s\",\n    ): Spawn(\"/usr/bin/unisic --hotkey capture-region\"),\n}\n",
        );
        assert!(install_in(Backend::Cosmic, &sample(), &config, &mut no_tools).ok);
        assert_eq!(read(&path).matches("--hotkey capture-region").count(), 1);
    }

    #[test]
    fn cosmic_remove_clears_ours_and_keeps_the_rest() {
        let config = temp("cosmic-remove");
        let path = cosmic_path(&config);
        // The user's own shortcut stays, the original Unisic's is replaced.
        seed(&path, "{\n    (modifiers: [Super], key: \"t\"): System(Terminal),\n    (modifiers: [Super], key: \"u\"): Spawn(\"/usr/bin/unisic --hotkey capture-region\"),\n}\n");
        assert!(install_in(Backend::Cosmic, &sample(), &config, &mut no_tools).ok);
        assert!(remove_in(Backend::Cosmic, &config, &mut no_tools).ok);
        let text = read(&path);
        assert!(text.contains("System(Terminal)") && !text.contains(OURS));
    }

    #[test]
    fn cosmic_skips_the_unmappable_and_writes_the_rest() {
        let config = temp("cosmic-skip");
        let r = install_in(Backend::Cosmic, &[bind("x", "Bad", "Meta+@"), bind("capture-region", "Region", "Print")], &config, &mut no_tools);
        assert!(r.ok && r.written == 1);
        assert_eq!(r.skipped, ["Bad"]);
    }

    const LABWC_SEED: &str = "<labwc_config>\n  <keyboard>\n    <keybind key=\"A-F4\"><action name=\"Close\" /></keybind>\n    <keybind key=\"Print\"><action name=\"Execute\"><command>gdbus call --session --dest dev.sinty.desktop --method dev.sinty.desktop.Shortcuts.ExecuteAction screenshot_tool</command></action></keybind>\n  </keyboard>\n</labwc_config>\n";

    #[test]
    fn labwc_inserts_inside_keyboard() {
        let config = temp("labwc-insert");
        let path = labwc_path(&config);
        seed(&path, LABWC_SEED);
        let r = install_in(Backend::Singularity, &sample(), &config, &mut no_tools);
        assert!(r.ok && r.written == 2);
        let text = read(&path);
        assert!(text.contains("<keybind key=\"W-S-s\"><action name=\"Execute\"><command>/usr/bin/unisic --hotkey capture-region</command></action></keybind>"));
        // Inside <keyboard>, after the desktop's binds: the last bind wins in labwc.
        let ours = text.find("--hotkey capture-region").unwrap();
        assert!(ours > text.find("screenshot_tool").unwrap() && ours < text.find("</keyboard>").unwrap());
        assert!(present_in(Backend::Singularity, &config));
    }

    #[test]
    fn labwc_keeps_the_desktops_entries_and_is_idempotent() {
        let config = temp("labwc-keep");
        let path = labwc_path(&config);
        seed(&path, LABWC_SEED);
        assert!(install_in(Backend::Singularity, &sample(), &config, &mut no_tools).ok);
        assert!(install_in(Backend::Singularity, &sample(), &config, &mut no_tools).ok);
        let text = read(&path);
        assert!(text.contains("screenshot_tool") && text.contains("A-F4"));
        assert_eq!(text.matches("--hotkey capture-region").count(), 1);
        assert_eq!(text.matches("--hotkey capture-fullscreen").count(), 1);
    }

    #[test]
    fn labwc_remove_clears_ours_and_keeps_the_rest() {
        let config = temp("labwc-remove");
        let path = labwc_path(&config);
        seed(&path, LABWC_SEED);
        assert!(install_in(Backend::Singularity, &sample(), &config, &mut no_tools).ok);
        assert!(remove_in(Backend::Singularity, &config, &mut no_tools).ok);
        let text = read(&path);
        assert!(text.contains("screenshot_tool") && !text.contains("--hotkey"));
        assert!(!present_in(Backend::Singularity, &config));
    }

    #[test]
    fn labwc_strips_our_pretty_printed_entry() {
        let config = temp("labwc-pretty");
        let path = labwc_path(&config);
        seed(
            &path,
            "<labwc_config>\n  <keyboard>\n    <keybind key=\"W-S-s\">\n      <action name=\"Execute\">\n        <command>/usr/bin/unisic --hotkey capture-region</command>\n      </action>\n    </keybind>\n  </keyboard>\n</labwc_config>\n",
        );
        assert!(install_in(Backend::Singularity, &sample(), &config, &mut no_tools).ok);
        assert_eq!(read(&path).matches("--hotkey capture-region").count(), 1);
    }

    #[test]
    fn labwc_strip_stops_at_a_self_closing_keybind() {
        // The self-closing bind must not be read as the start of ours.
        let text = "  <keybind key=\"A-1\" />\n  <keybind key=\"W-s\"><action name=\"Execute\"><command>unisic --hotkey x</command></action></keybind>\n  <keybindx/>\n";
        assert_eq!(labwc_strip_ours(text), "  <keybind key=\"A-1\" />\n  <keybindx/>\n");
        // The original's entry is replaced as well.
        assert_eq!(labwc_strip_ours("<keybind key=\"W-s\"><action name=\"Execute\"><command>unisic --hotkey x</command></action></keybind>\n"), "");
    }

    #[test]
    fn labwc_creates_a_missing_file_and_keyboard() {
        let config = temp("labwc-create");
        let path = labwc_path(&config);
        assert!(install_in(Backend::Singularity, &sample(), &config, &mut no_tools).ok);
        let text = read(&path);
        assert!(text.contains("<labwc_config>") && text.find("--hotkey") < text.find("</keyboard>"));
        seed(&path, "<labwc_config>\n  <theme></theme>\n</labwc_config>\n");
        assert!(install_in(Backend::Singularity, &sample(), &config, &mut no_tools).ok);
        let text = read(&path);
        assert!(text.contains("<theme></theme>"));
        assert!(text.find("<keyboard>") < text.find("--hotkey") && text.find("</keyboard>") < text.find("</labwc_config>"));
    }

    #[test]
    fn labwc_escapes_the_command() {
        let config = temp("labwc-escape");
        let odd = Binding { command: hotkey_command("/opt/we\"ird/unisic", "capture-region"), ..bind("capture-region", "Region", "Print") };
        assert_eq!(odd.command, "'/opt/we\"ird/unisic' --hotkey capture-region");
        assert!(install_in(Backend::Singularity, &[odd], &config, &mut no_tools).ok);
        let text = read(&labwc_path(&config));
        assert!(text.contains("we&quot;ird") && !text.contains("we\"ird"));
    }

    // The tool stores: the original leaves them untested because they would change the
    // tester's shortcuts. Here the tool is a recorder, so the arguments are pinned.

    /// Answers `gsettings get` and `list-recursively` from `answers`, records the rest.
    fn recorder<'a>(calls: &'a mut Vec<String>, answers: &'a [(&'a str, &'a str)]) -> impl FnMut(&str, &[&str]) -> Option<String> + 'a {
        move |program, args| {
            let line = format!("{program} {}", args.join(" "));
            let answer = answers.iter().find(|(prefix, _)| line.starts_with(prefix)).map(|(_, text)| text.to_string());
            calls.push(line);
            // A schema with no answer is not installed: gsettings fails.
            if args[0] == "list-recursively" || args[0] == "get" || args.contains(&"-l") { answer } else { Some(String::new()) }
        }
    }

    #[test]
    fn gnome_writes_one_entry_per_accelerator_and_reports_a_taken_key() {
        let base = GNOME.path_base;
        let answers = [
            ("gsettings get", "['/org/gnome/custom/user0/', '/org/gnome/custom/unisic-old-0/', '/org/gnome/custom/unisic-capture-region-0/']"),
            ("gsettings list-recursively org.gnome.shell.keybindings", "org.gnome.shell.keybindings switch-to-application-1 ['<Super>1']\norg.gnome.shell.keybindings toggle-overview ['<Super>s']\n"),
        ];
        let mut calls = Vec::new();
        let binds = [bind("capture-region", "Region", "Meta+Shift+1, Print"), bind("measure", "Measure", "Meta"), bind("copy-last", "Copy", "")];
        let r = install_in(Backend::Gnome, &binds, Path::new("/nonexistent"), &mut recorder(&mut calls, &answers));
        assert!(r.ok && r.written == 2);
        // Super+Shift+1 is the Shift half of gnome-shell's app key; a bare modifier
        // cannot be bound; an unbound action is passed over in silence.
        assert_eq!((r.taken, r.skipped), (vec!["Region".to_string()], vec!["Measure".to_string()]));
        let reloc = GNOME.reloc_schema;
        let expected = [
            "gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings".to_string(),
            // Our leftover and the original Unisic's entry are reset, the user's stays.
            format!("gsettings reset-recursively {reloc}:/org/gnome/custom/unisic-old-0/"),
            format!("gsettings reset-recursively {reloc}:/org/gnome/custom/unisic-capture-region-0/"),
            format!("gsettings set {reloc}:{base}unisic-capture-region-0/ name 'Unisic: Region'"),
            format!("gsettings set {reloc}:{base}unisic-capture-region-0/ command '/usr/bin/unisic --hotkey capture-region'"),
            format!("gsettings set {reloc}:{base}unisic-capture-region-0/ binding '<Super><Shift>1'"),
            format!("gsettings set {reloc}:{base}unisic-capture-region-1/ name 'Unisic: Region'"),
            format!("gsettings set {reloc}:{base}unisic-capture-region-1/ command '/usr/bin/unisic --hotkey capture-region'"),
            format!("gsettings set {reloc}:{base}unisic-capture-region-1/ binding 'Print'"),
            format!(
                "gsettings set org.gnome.settings-daemon.plugins.media-keys custom-keybindings ['/org/gnome/custom/user0/', '{base}unisic-capture-region-0/', '{base}unisic-capture-region-1/']"
            ),
        ];
        let writes: Vec<&String> = calls.iter().filter(|c| !c.contains("list-recursively")).collect();
        assert_eq!(writes, expected.iter().collect::<Vec<_>>());
        assert_eq!(calls.iter().filter(|c| c.contains("list-recursively")).count(), GNOME.reserved.len());
    }

    #[test]
    fn cinnamon_writes_one_entry_per_action_with_bare_names() {
        let answers = [("gsettings get", "['custom0', 'unisic-measure']")];
        let mut calls = Vec::new();
        let r = install_in(Backend::Cinnamon, &[bind("capture-region", "It's", "Meta+Shift+S, Print")], Path::new("/nonexistent"), &mut recorder(&mut calls, &answers));
        assert!(r.ok && r.written == 1 && r.taken.is_empty());
        let (reloc, base) = (CINNAMON.reloc_schema, CINNAMON.path_base);
        let writes: Vec<&String> = calls.iter().filter(|c| !c.contains("list-recursively")).collect();
        let expected = [
            "gsettings get org.cinnamon.desktop.keybindings custom-list".to_string(),
            format!("gsettings reset-recursively {reloc}:{base}unisic-measure/"),
            // The apostrophe is escaped for GVariant, not for a shell: argv, no shell.
            format!("gsettings set {reloc}:{base}unisic-capture-region/ name 'Unisic: It\\'s'"),
            format!("gsettings set {reloc}:{base}unisic-capture-region/ command '/usr/bin/unisic --hotkey capture-region'"),
            format!("gsettings set {reloc}:{base}unisic-capture-region/ binding ['<Super><Shift>s', 'Print']"),
            "gsettings set org.cinnamon.desktop.keybindings custom-list ['custom0', 'unisic-capture-region']".to_string(),
        ];
        assert_eq!(writes, expected.iter().collect::<Vec<_>>());

        let mut calls = Vec::new();
        assert!(remove_in(Backend::Cinnamon, Path::new("/nonexistent"), &mut recorder(&mut calls, &answers)).ok);
        assert_eq!(calls[1..], [format!("gsettings reset-recursively {reloc}:{base}unisic-measure/"), "gsettings set org.cinnamon.desktop.keybindings custom-list ['custom0']".to_string()]);
    }

    #[test]
    fn gsettings_failure_is_reported_and_writes_nothing() {
        let mut calls = Vec::new();
        let r = install_in(Backend::Gnome, &sample(), Path::new("/nonexistent"), &mut recorder(&mut calls, &[]));
        assert!(!r.ok);
        assert_eq!(r.error, "gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings failed");
        assert_eq!(calls.len(), 1);
    }

    #[test]
    fn xfce_resets_ours_and_creates_one_property_per_accelerator() {
        let listing = "/commands/custom/<Super>t      xfce4-terminal\n/commands/custom/<Super>u      /usr/bin/unisic --hotkey capture-region\n/commands/custom/Print      /old/unisic --hotkey capture-fullscreen\n/xfwm4/custom/<Alt>F4      close_window_key\n";
        let answers = [("xfconf-query -c xfce4-keyboard-shortcuts -l", listing)];
        let mut calls = Vec::new();
        let r = install_in(Backend::Xfce, &[bind("capture-region", "Region", "Meta+Shift+S"), bind("measure", "Measure", "Meta")], Path::new("/nonexistent"), &mut recorder(&mut calls, &answers));
        assert!(r.ok && r.written == 1);
        assert_eq!(r.skipped, ["Measure"]);
        assert_eq!(
            calls,
            [
                "xfconf-query -c xfce4-keyboard-shortcuts -l -v",
                "xfconf-query -c xfce4-keyboard-shortcuts -p /commands/custom/<Super>u -r",
                "xfconf-query -c xfce4-keyboard-shortcuts -p /commands/custom/Print -r",
                "xfconf-query -c xfce4-keyboard-shortcuts -p /commands/custom/<Super><Shift>s -n -t string -s /usr/bin/unisic --hotkey capture-region",
            ]
        );
    }

    #[test]
    fn niri_includes_our_binds_and_gets_its_config_back() {
        let config = temp("niri");
        let path = niri_path(&config);
        let file = path.with_file_name(NIRI_FILE);
        let mut accept = |program: &str, args: &[&str]| {
            assert_eq!((program, args[0], args[1]), ("niri", "validate", "-c"));
            Some(String::new())
        };
        assert!(!install_in(Backend::Niri, &sample(), &config, &mut no_tools).ok && !path.exists(), "a missing config was created");
        for user in ["input {\n}\nbinds {\n    // Mod+Shift+S { quit; }\n    Print cooldown-ms=5 { screenshot; }\n}\n", "prefer-no-csd", ""] {
            seed(&path, user);
            let binds = [&sample()[..], &[bind("measure", "Measure", "Meta"), bind("copy-last", "Copy", "Shift+Meta+S, Ctrl+PgUp")]].concat();
            let r = install_in(Backend::Niri, &binds, &config, &mut accept);
            let print = user.contains("Print");
            assert!(r.ok && r.written == if print { 2 } else { 3 }, "{r:?}");
            assert_eq!(r.taken, if print { vec!["Full screen", "Copy"] } else { vec!["Copy"] });
            assert_eq!(r.skipped, ["Measure"]);
            let ours = read(&file);
            assert!(ours.contains("    Super+Shift+s repeat=false hotkey-overlay-title=\"Unisic: Region\" { spawn-sh \"/usr/bin/unisic --hotkey capture-region\"; }\n"));
            assert!(ours.contains("    Ctrl+Prior ") && ours.contains("Print") != print);
            let with = read(&path);
            assert!(with.starts_with(user) && with.matches("include optional=true \"unisic.kdl\"").count() == 1);
            assert!(install_in(Backend::Niri, &sample(), &config, &mut accept).ok);
            assert_eq!(read(&path), with, "a second install changed the config");
            assert!(remove_in(Backend::Niri, &config, &mut no_tools).ok);
            assert_eq!((read(&path).as_str(), file.exists()), (user, false));
        }
    }

    #[test]
    fn a_config_niri_refuses_is_left_alone() {
        let config = temp("niri-refused");
        let path = niri_path(&config);
        let names = || std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        seed(&path, "prefer-no-csd\n");
        // Refused at once, then only with the include, which a niri before 25.11 does not know.
        for refuse_from in [1, 2] {
            let mut asked = 0;
            let r = install_in(Backend::Niri, &sample(), &config, &mut |_, _| {
                asked += 1;
                (asked < refuse_from).then(String::new)
            });
            assert!(!r.ok && !r.error.is_empty());
            assert_eq!((read(&path).as_str(), names()), ("prefer-no-csd\n", 1));
        }
        // 25.11 takes the plain include only.
        let mut asked = 0;
        assert!(install_in(Backend::Niri, &sample(), &config, &mut |_, _| { asked += 1; (asked != 2).then(String::new) }).ok);
        assert_eq!(read(&path), "prefer-no-csd\ninclude \"unisic.kdl\"\n");
    }

    #[test]
    fn only_another_programs_entries_are_taken_over() {
        let config = temp("foreign");
        let (theirs, ours) = ("/usr/bin/unisic", "/opt/my apps/unisic_test.appimage");
        let own = |id: &str| Binding { command: hotkey_command(ours, id), ..bind(id, id, "Print") };
        let old = |id: &str| Binding { command: hotkey_command(theirs, id), ..bind(id, id, "Print") };
        for b in [Backend::Cosmic, Backend::Singularity] {
            assert!(!foreign_in(b, ours, &config, &mut no_tools), "{b:?}: no file");
            assert!(install_in(b, &[old("measure")], &config, &mut no_tools).ok);
            assert!(foreign_in(b, ours, &config, &mut no_tools), "{b:?}");
            assert!(install_in(b, &[own("measure")], &config, &mut no_tools).ok);
            assert!(!foreign_in(b, ours, &config, &mut no_tools), "{b:?}: taken over");
        }
        seed(&niri_path(&config), "");
        for (binding, foreign) in [(old("measure"), true), (own("measure"), false)] {
            assert!(install_in(Backend::Niri, &[binding], &config, &mut |_, _| Some(String::new())).ok);
            assert_eq!(foreign_in(Backend::Niri, ours, &config, &mut no_tools), foreign);
        }
        for (b, list) in [(Backend::Gnome, "['/x/custom0/', '/x/unisic-measure-0/']"), (Backend::Cinnamon, "['custom0', 'unisic-measure']")] {
            let runs = |exe: &str, list: &str| {
                let command = gv_string(&hotkey_command(exe, "measure"));
                foreign_in(b, ours, &config, &mut |_, args| Some(if args[2] == "command" { command.clone() } else { list.into() }))
            };
            assert!(runs(theirs, list) && !runs(ours, list) && !runs(theirs, "@as []"), "{b:?}");
        }
        let xfce = |exe: &str| foreign_in(Backend::Xfce, ours, &config, &mut |_, _| Some(format!("/commands/custom/Print      {}\n", hotkey_command(exe, "measure"))));
        assert!(xfce(theirs) && !xfce(ours));
    }

    #[test]
    fn only_quick_overwrites_are_in_a_row() {
        assert_eq!(in_a_row(4, Duration::from_secs(1)), 4);
        assert_eq!(in_a_row(4, Duration::from_secs(3600)), 0);
    }

    #[test]
    fn accelerators_compare_whatever_the_modifier_spelling() {
        assert_eq!(normalize_accel("<Shift><Super>1"), normalize_accel("<Super><Shift>1"));
        assert_eq!(normalize_accel("<Primary>Print"), normalize_accel("<Control>print"));
        assert_eq!(parse_gsettings_array("['a\\'b', 'c']"), ["a'b", "c"]);
        assert!(parse_gsettings_array("@as []").is_empty());
    }

    #[test]
    fn desktops_are_detected_and_manual_text_lists_every_command() {
        for (name, backend) in DESKTOP {
            assert_eq!(detect(name, |_| true), backend);
        }
        // Without its tool a gsettings or xfconf desktop is paste only; the file stores need none.
        assert_eq!(detect("GNOME", |_| false), Backend::Manual);
        assert_eq!(detect("XFCE", |_| false), Backend::Manual);
        assert_eq!(detect("COSMIC", |_| false), Backend::Cosmic);
        assert_eq!(detect("KDE", |_| true), Backend::Manual);
        // Another test in this binary may set the system's language first: pin one.
        unisic_i18n::set_language("en");
        let text = manual_text(Backend::Manual, &[bind("capture-region", "Region", "Meta+Shift+S"), bind("measure", "Measure", " ")]);
        assert!(text.starts_with("```\n/usr/bin/unisic --hotkey capture-region    # Region - Meta+Shift+S\n/usr/bin/unisic --hotkey measure    # Measure - (unset)\n```\n\nHyprland"));
        assert!(manual_text(Backend::Niri, &[]).contains("Mod+Shift+S { spawn"));
        assert_eq!(install_message("GNOME", &Outcome { written: 1, skipped: vec!["A".into()], taken: vec!["B".into()], ..Default::default() }), "Added 1 shortcut to GNOME (skipped, no mappable key: A). GNOME already uses these keys - change them in Hotkeys: B");
    }
}
