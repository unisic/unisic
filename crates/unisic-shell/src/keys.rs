// Key chords in the forms the shell needs: the portable string the settings show and
// store ("Meta+Shift+1, Print", Qt's QKeySequence::PortableText), the combined Qt key
// ints KGlobalAccel speaks, the portal's trigger string and XGrabKey's keysyms. After
// unisic/src/hotkeys/ShortcutFormat.h, GlobalHotkeys.cpp and unisic-kit's ShortcutKeyMap.h.

use gpui::{Keystroke, Modifiers};

const SHIFT: i32 = 0x0200_0000;
const CTRL: i32 = 0x0400_0000;
const ALT: i32 = 0x0800_0000;
const META: i32 = 0x1000_0000;
const MODS: i32 = SHIFT | CTRL | ALT | META;

// Qt::Key values with a name of their own; printable ASCII is its own code.
const NAMED: &[(&str, i32)] = &[
    ("Esc", 0x0100_0000),
    ("Tab", 0x0100_0001),
    ("Backspace", 0x0100_0003),
    ("Return", 0x0100_0004),
    ("Enter", 0x0100_0005),
    ("Ins", 0x0100_0006),
    ("Del", 0x0100_0007),
    ("Pause", 0x0100_0008),
    ("Print", 0x0100_0009),
    ("Home", 0x0100_0010),
    ("End", 0x0100_0011),
    ("Left", 0x0100_0012),
    ("Up", 0x0100_0013),
    ("Right", 0x0100_0014),
    ("Down", 0x0100_0015),
    ("PgUp", 0x0100_0016),
    ("PgDown", 0x0100_0017),
    ("Menu", 0x0100_0055),
    ("Space", 0x20),
];
const F1: i32 = 0x0100_0030;

// The digit row and its US-position shifted symbols (ShortcutFormat::shiftedSymbolFor).
const SHIFTED: &[(char, char)] = &[
    ('1', '!'),
    ('2', '@'),
    ('3', '#'),
    ('4', '$'),
    ('5', '%'),
    ('6', '^'),
    ('7', '&'),
    ('8', '*'),
    ('9', '('),
    ('0', ')'),
    ('-', '_'),
    ('=', '+'),
];

/// The symbols with a key of their own on a US keyboard, which every backend knows the place
/// of. A layout that types one only with a modifier keeps it there.
const US_SYMBOLS: &str = "/\\,.;'[]-=`";

/// A character that names the key typing it: any but a space, a control and the private
/// ones some systems number their function keys with.
fn names_a_key(c: char) -> bool {
    c.is_ascii_graphic() || c > '\u{a0}' && !c.is_whitespace() && !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c)
}

/// Qt's case of a key: the capital, when it is one character.
pub(crate) fn capital(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

fn key_code(name: &str) -> Option<i32> {
    // QKeySequence also reads Qt's long name of Esc: the emergency stop's default
    // (UNISIC_HOTKEY_EMERGENCY_STOP) is "Ctrl+Escape".
    let name = if name.eq_ignore_ascii_case("Escape") { "Esc" } else { name };
    if let Some(&(_, code)) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(code);
    }
    if let Some(n) = name.strip_prefix(['F', 'f']).and_then(|n| n.parse::<i32>().ok())
        && (1..=35).contains(&n)
    {
        return Some(F1 + n - 1);
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if names_a_key(c) => Some(capital(c) as i32),
        _ => None,
    }
}

fn key_name(code: i32) -> Option<String> {
    if let Some(&(name, _)) = NAMED.iter().find(|(_, c)| *c == code) {
        return Some(name.into());
    }
    if (F1..F1 + 35).contains(&code) {
        return Some(format!("F{}", code - F1 + 1));
    }
    u32::try_from(code).ok().and_then(char::from_u32).filter(|c| names_a_key(*c)).map(String::from)
}

/// One chord ("Meta+Shift+1") as a combined Qt key, None when it does not parse.
fn chord(text: &str) -> Option<i32> {
    // The key itself may be "+": split the modifiers off from the left.
    let mut rest = text.trim();
    let mut mods = 0;
    loop {
        let Some((head, tail)) = rest.split_once('+').filter(|(_, tail)| !tail.is_empty()) else { break };
        mods |= match head {
            "Meta" => META,
            "Ctrl" => CTRL,
            "Alt" => ALT,
            "Shift" => SHIFT,
            _ => return None,
        };
        rest = tail;
    }
    key_code(rest).map(|key| mods | key)
}

/// GlobalHotkeys::keysFor: every chord of a ", " list as a combined Qt key. A chord
/// that does not parse is dropped, never forwarded: the daemon persists what it is
/// handed, so a dead key would replace the user's real bindings.
pub fn parse(list: &str) -> Vec<i32> {
    list.split(", ").filter_map(chord).collect()
}

fn chord_text(key: i32) -> Option<String> {
    let mut text = String::new();
    for (bit, name) in [(META, "Meta+"), (CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
        if key & bit != 0 {
            text.push_str(name);
        }
    }
    text.push_str(&key_name(key & !MODS)?);
    Some(text)
}

fn shifted(base: i32) -> Option<i32> {
    SHIFTED.iter().find(|(b, _)| *b as i32 == base).map(|(_, s)| *s as i32)
}

fn unshifted(symbol: i32) -> Option<i32> {
    SHIFTED.iter().find(|(_, s)| *s as i32 == symbol).map(|(b, _)| *b as i32)
}

/// KWin on Wayland reports a pressed Shift+digit with the shift consumed by the symbol
/// (Meta+Shift+1 arrives as Meta+!, on some paths Meta+Shift+!), so a binding stored
/// only in digit form never fires. All three encodings go to the daemon as alternates.
pub fn expand_shift_digits(keys: &[i32]) -> Vec<i32> {
    let mut out = keys.to_vec();
    for &k in keys {
        if k & SHIFT == 0 {
            continue;
        }
        let Some(symbol) = shifted(k & !MODS) else { continue };
        for variant in [(k & MODS) | symbol, (k & MODS & !SHIFT) | symbol] {
            if !out.contains(&variant) {
                out.push(variant);
            }
        }
    }
    out
}

/// GlobalHotkeys::portableFromKeys: the daemon's keys as a ", " list, with the variants
/// of `expand_shift_digits` folded back into their digit chord.
pub fn format(keys: &[i32]) -> String {
    let derived = |k: i32| unshifted(k & !MODS).is_some_and(|base| keys.contains(&((k & MODS) | SHIFT | base)));
    let parts: Vec<String> = keys.iter().filter(|&&k| k != 0 && !derived(k)).filter_map(|&k| chord_text(k)).collect();
    parts.join(", ")
}

/// The daemon reorders alternates in its replies, so bindings compare as sets.
pub fn same(a: &[i32], b: &[i32]) -> bool {
    a.iter().all(|k| b.contains(k)) && b.iter().all(|k| a.contains(k))
}

/// "Meta+Ctrl" for the modifiers held while a recorder waits for the key.
pub fn held(m: &Modifiers) -> String {
    let names = [(m.platform, "Meta"), (m.control, "Ctrl"), (m.alt, "Alt"), (m.shift, "Shift")];
    names.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect::<Vec<_>>().join("+")
}

/// A recorded key press as a portable chord, None for a key that cannot be bound.
/// `scan_code` is the platform's code of the physical key, 0 when unknown.
pub fn from_keystroke(k: &Keystroke, scan_code: u32) -> Option<String> {
    let mut m = k.modifiers;
    let key = k.key.as_str();
    let name = match key {
        "escape" => "Esc".into(),
        "enter" => "Return".into(),
        "insert" => "Ins".into(),
        "delete" => "Del".into(),
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDown".into(),
        "space" | "tab" | "backspace" | "home" | "end" | "left" | "right" | "up" | "down" | "print" | "pause"
        | "menu" => {
            let mut name = key.to_string();
            name[..1].make_ascii_uppercase();
            name
        }
        _ => {
            let one = |text: &str| {
                let mut chars = text.chars();
                chars.next().filter(|_| chars.next().is_none())
            };
            // On Linux gpui names a key like AZERTY's "é" by its US place; what it types is
            // the key there. Latin-1 alone: an X server has those as their own keysyms. Not on a
            // letter's place, where only AltGr types one (Polish "ó").
            let letter = one(key).is_some_and(|c| c.is_ascii_alphabetic());
            let typed = k.key_char.as_deref().and_then(one).filter(|c| cfg!(target_os = "linux") && !letter && ('\u{a1}'..='\u{ff}').contains(c));
            m.shift |= typed.is_some_and(char::is_uppercase);
            match typed.or_else(|| one(key)) {
                Some(c) if names_a_key(c) => {
                    // gpui drops Shift from a shifted symbol; the daemon matches physical
                    // keys and KDE's own settings store "Meta+Shift+1", never "Meta+!".
                    // Only on the US key of that symbol though (ShortcutFormat::portable):
                    // X11 counts the digit row from 10, evdev and Windows from 2.
                    let on_us_key = |i: usize| {
                        let us = 10 + i as u32;
                        scan_code == 0 || scan_code == us || scan_code + 8 == us
                    };
                    match SHIFTED.iter().enumerate().find(|(i, (_, s))| *s == c && on_us_key(*i)) {
                        Some((_, (base, _))) => {
                            m.shift = true;
                            base.to_string()
                        }
                        None => capital(c).to_string(),
                    }
                }
                _ => key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).map(|n| format!("F{n}"))?,
            }
        }
    };
    let text = if held(&m).is_empty() { name } else { format!("{}+{name}", held(&m)) };
    // Only what round-trips through the daemon's encoding is a binding.
    chord(&text).and_then(chord_text)
}

/// PortalGlobalShortcuts::toPortalTrigger: the first chord in the XDG shortcuts syntax
/// ("CTRL+SHIFT+a"), empty when there is none.
pub fn portal_trigger(list: &str) -> String {
    let Some(&key) = parse(list).first() else { return String::new() };
    // ponytail: the portal wants keysym names, and no key past ASCII has one here.
    let Some(name) = key_name(key & !MODS).filter(|name| name.is_ascii()) else { return String::new() };
    let name = match name.as_str() {
        "Esc" => "Escape",
        "PgUp" => "Prior",
        "PgDown" => "Next",
        "Del" => "Delete",
        "Ins" => "Insert",
        "Space" => "space",
        "," => "comma",
        "." => "period",
        ";" => "semicolon",
        "'" => "apostrophe",
        "/" => "slash",
        "\\" => "backslash",
        "[" => "bracketleft",
        "]" => "bracketright",
        "-" => "minus",
        "=" => "equal",
        "`" => "grave",
        other => other,
    };
    // Letter keysyms are lowercase in the spec.
    let name = if name.len() == 1 { name.to_ascii_lowercase() } else { name.to_string() };
    let mut parts: Vec<&str> = Vec::new();
    for (bit, text) in [(CTRL, "CTRL"), (ALT, "ALT"), (SHIFT, "SHIFT"), (META, "LOGO")] {
        if key & bit != 0 {
            parts.push(text);
        }
    }
    parts.push(&name);
    parts.join("+")
}

/// ShortcutKeyMap::parseAll for XGrabKey: each chord of a ", " list as an X keysym and
/// its modifier mask (Shift 0x1, Control 0x4, Mod1 0x8, Mod4 0x40). A key with no keysym
/// here is skipped. Which key types a symbol, and whether with Shift, is the layout's: see
/// `layout_symbol`.
pub fn x11(list: &str) -> Vec<(u32, u16)> {
    let keysym = |key: i32| -> Option<u32> {
        let named = match key {
            0x0100_0009 => 0xff61,
            0x0100_0008 => 0xff13,
            0x0100_0004 | 0x0100_0005 => 0xff0d,
            0x20 => 0x20,
            0x0100_0000 => 0xff1b,
            0x0100_0001 => 0xff09,
            0x0100_0003 => 0xff08,
            0x0100_0007 => 0xffff,
            0x0100_0006 => 0xff63,
            0x0100_0010 => 0xff50,
            0x0100_0011 => 0xff57,
            0x0100_0016 => 0xff55,
            0x0100_0017 => 0xff56,
            0x0100_0012 => 0xff51,
            0x0100_0014 => 0xff53,
            0x0100_0013 => 0xff52,
            0x0100_0015 => 0xff54,
            0x0100_0055 => 0xff67,
            // XK_F1 is 0xffbe and the rest follow it up to F35.
            k if (F1..F1 + 35).contains(&k) => (0xffbe + k - F1) as u32,
            _ => 0,
        };
        if named != 0 {
            return Some(named);
        }
        // Latin-1 characters are their own keysyms, letters lowercase.
        // ponytail: no keysyms past Latin-1; their names are a table of their own.
        let c = u8::try_from(key).ok()? as char;
        c.to_lowercase().next().map(u32::from)
    };
    parse(list)
        .into_iter()
        .filter_map(|k| {
            let mods = [(SHIFT, 0x1), (CTRL, 0x4), (ALT, 0x8), (META, 0x40)].iter().filter(|(bit, _)| k & bit != 0).fold(0, |m, (_, x)| m | x);
            Some((keysym(k & !MODS)?, mods))
        })
        .collect()
}

/// Whether `x11`'s keysym is a character with no place on a US keyboard of its own: it is
/// on whichever key the layout has it, and with Shift when it has it there.
pub fn layout_symbol(sym: u32) -> bool {
    u8::try_from(sym).is_ok_and(|c| c > b' ' && !c.is_ascii_alphanumeric() && !US_SYMBOLS.contains(c as char))
}

/// The key a Windows or macOS layout has for the character `c`: its code and whether it
/// takes Shift. `known` is the US place, which holds when the layout types `c` only with a
/// modifier, since those chords are stored as the digit or symbol of the US key.
fn on_layout(c: char, known: Option<u32>, layout: &impl Fn(char) -> Option<(u32, bool)>) -> Option<(u32, bool)> {
    layout(c).filter(|(_, shift)| known.is_none() || !shift).or(known.map(|code| (code, false)))
}

pub const VK_SNAPSHOT: u32 = 0x2C;

/// X11Hotkeys_win.cpp's vkFor and modsFor for RegisterHotKey: each chord of a ", " list
/// as a virtual-key code and its modifiers (MOD_ALT 1, MOD_CONTROL 2, MOD_SHIFT 4,
/// MOD_WIN 8). `layout` is the key that types a character and whether it takes Shift, see
/// `on_layout`. A key Windows cannot register is skipped.
pub fn win32(list: &str, layout: impl Fn(char) -> Option<(u32, bool)>) -> Vec<(u32, u32)> {
    let vk = |key: i32| -> Option<(u32, bool)> {
        let named = match key {
            0x0100_0009 => VK_SNAPSHOT,
            0x0100_0008 => 0x13,
            0x0100_0004 | 0x0100_0005 => 0x0D,
            0x20 => 0x20,
            0x0100_0000 => 0x1B,
            0x0100_0001 => 0x09,
            0x0100_0003 => 0x08,
            0x0100_0007 => 0x2E,
            0x0100_0006 => 0x2D,
            0x0100_0010 => 0x24,
            0x0100_0011 => 0x23,
            0x0100_0016 => 0x21,
            0x0100_0017 => 0x22,
            0x0100_0012 => 0x25,
            0x0100_0013 => 0x26,
            0x0100_0014 => 0x27,
            0x0100_0015 => 0x28,
            0x0100_0055 => 0x5D,
            // VK_F1 is 0x70 and Windows has them up to F24.
            k if (F1..F1 + 24).contains(&k) => (0x70 + k - F1) as u32,
            _ => 0,
        };
        if named != 0 {
            return Some((named, false));
        }
        let c = char::from_u32(key as u32)?;
        if c.is_ascii_alphanumeric() {
            return Some((c as u32, false));
        }
        // VK_OEM_2, 5, COMMA, PERIOD, 1, 7, 4, 6, MINUS, PLUS and 3.
        const US: &[(char, u32)] =
            &[('/', 0xBF), ('\\', 0xDC), (',', 0xBC), ('.', 0xBE), (';', 0xBA), ('\'', 0xDE), ('[', 0xDB), (']', 0xDD), ('-', 0xBD), ('=', 0xBB), ('`', 0xC0)];
        on_layout(c, US.iter().find(|(ch, _)| *ch == c).map(|(_, us)| *us), &layout)
    };
    parse(list)
        .into_iter()
        .filter_map(|k| {
            let mods = [(ALT, 0x1), (CTRL, 0x2), (SHIFT, 0x4), (META, 0x8)].iter().filter(|(bit, _)| k & bit != 0).fold(0, |m, (_, w)| m | w);
            // Ctrl+Pause is Break: the keyboard sends VK_CANCEL for it.
            let (vk, shift) = if k & !(MODS & !CTRL) == CTRL | 0x0100_0008 { (0x03, false) } else { vk(k & !MODS)? };
            Some((vk, if shift { mods | 0x4 } else { mods }))
        })
        .collect()
}

/// RegisterEventHotKey's virtual key codes (Events.h kVK_*) and Carbon modifiers (cmdKey
/// 0x100, shiftKey 0x200, optionKey 0x800, controlKey 0x1000) for each chord of a ", "
/// list. Meta is Command, as gpui reports it. Print and Pause are F13 and F15, the keys
/// a PC keyboard's Print Screen and Pause send on a Mac. `layout` as `win32`'s. A key with
/// no code is skipped.
pub fn mac(list: &str, layout: impl Fn(char) -> Option<(u32, bool)>) -> Vec<(u32, u32)> {
    const LETTERS: [u32; 26] = [0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D, 0x1F, 0x23, 0x0C, 0x0F, 0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06];
    const DIGITS: [u32; 10] = [0x1D, 0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19];
    const FKEYS: [u32; 20] = [0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A];
    const PUNCT: &[(char, u32)] = &[('=', 0x18), ('-', 0x1B), (']', 0x1E), ('[', 0x21), ('\'', 0x27), (';', 0x29), ('\\', 0x2A), (',', 0x2B), ('/', 0x2C), ('.', 0x2F), ('`', 0x32)];
    let code = |key: i32| -> Option<(u32, bool)> {
        let named = match key {
            0x0100_0009 => 0x69,
            0x0100_0008 => 0x71,
            0x0100_0004 => 0x24,
            0x0100_0005 => 0x4C,
            0x20 => 0x31,
            0x0100_0000 => 0x35,
            0x0100_0001 => 0x30,
            0x0100_0003 => 0x33,
            0x0100_0007 => 0x75,
            0x0100_0006 => 0x72,
            0x0100_0010 => 0x73,
            0x0100_0011 => 0x77,
            0x0100_0016 => 0x74,
            0x0100_0017 => 0x79,
            0x0100_0012 => 0x7B,
            0x0100_0013 => 0x7E,
            0x0100_0014 => 0x7C,
            0x0100_0015 => 0x7D,
            k if (F1..F1 + 20).contains(&k) => FKEYS[(k - F1) as usize],
            _ => u32::MAX,
        };
        if named != u32::MAX {
            return Some((named, false));
        }
        let c = char::from_u32(key as u32)?;
        let ansi = match c {
            'A'..='Z' => Some(LETTERS[c as usize - 'A' as usize]),
            '0'..='9' => Some(DIGITS[c as usize - '0' as usize]),
            _ => PUNCT.iter().find(|(p, _)| *p == c).map(|(_, code)| *code),
        };
        on_layout(c, ansi, &layout)
    };
    parse(list)
        .into_iter()
        .filter_map(|k| {
            let mods = [(META, 0x100), (SHIFT, 0x200), (ALT, 0x800), (CTRL, 0x1000)].iter().filter(|(bit, _)| k & bit != 0).fold(0, |m, (_, c)| m | c);
            let (code, shift) = code(k & !MODS)?;
            Some((code, if shift { mods | 0x200 } else { mods }))
        })
        .collect()
}

/// The chord of one of `mac`'s key codes and Carbon modifiers, None for a key it has not.
pub fn from_mac(code: u32, mods: u32, layout: impl Fn(char) -> Option<(u32, bool)>) -> Option<String> {
    let held = [(0x100, "Meta+"), (0x1000, "Ctrl+"), (0x800, "Alt+"), (0x200, "Shift+")].iter().filter(|(bit, _)| mods & bit != 0).map(|(_, name)| *name).collect::<String>();
    let keys = NAMED.iter().map(|(name, _)| name.to_string()).chain((1..=20).map(|n| format!("F{n}"))).chain(('!'..='ÿ').filter(|c| names_a_key(*c)).map(String::from));
    keys.into_iter().map(|key| held.clone() + &key).find(|chord| mac(chord, &layout).first() == Some(&(code, mods)))
}

/// Print Screen with the modifiers held at its release, as the recorder stores a chord.
pub fn print_chord(shift: bool, ctrl: bool, alt: bool, meta: bool) -> String {
    let mods = [(shift, SHIFT), (ctrl, CTRL), (alt, ALT), (meta, META)].iter().filter(|(held, _)| *held).fold(0, |m, (_, bit)| m | bit);
    chord_text(mods | 0x0100_0009).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_codes_follow_the_ansi_keyboard() {
        assert_eq!(mac("Meta+Shift+4", |_| None), vec![(0x15, 0x300)]);
        for chord in ["Meta+Shift+4", "Meta+Ctrl+Alt+A", "Alt+F7", "Shift+Space", "Ctrl+,"] {
            let (code, mods) = mac(chord, |_| None)[0];
            assert_eq!(from_mac(code, mods, |_| None).as_deref(), Some(chord));
        }
        assert_eq!(from_mac(0xFF, 0, |_| None), None);
        assert_eq!(mac("Ctrl+Alt+A, Print, F12", |_| None), vec![(0x00, 0x1800), (0x69, 0), (0x6F, 0)]);
        assert_eq!(mac("Meta+/", |_| None), vec![(0x2C, 0x100)]);
        assert!(mac("Menu", |_| None).is_empty());
        assert_eq!(mac("Ctrl+Escape", |_| None), vec![(0x35, 0x1000)]);
    }

    #[test]
    fn windows_virtual_keys_follow_the_originals_map() {
        let us = |_| None;
        // HotkeyDefaults.h on Windows.
        assert_eq!(win32("Print, Ctrl+Print", us), [(0x2C, 0), (0x2C, 0x2)]);
        assert_eq!(win32("Ctrl+Shift+Print, Alt+Print, Shift+Print", us), [(0x2C, 0x6), (0x2C, 0x1), (0x2C, 0x4)]);
        assert_eq!(win32("Meta+Shift+O, Meta+Shift+L, Ctrl+Alt+Esc", us), [(0x4F, 0xC), (0x4C, 0xC), (0x1B, 0x3)]);
        assert_eq!(win32("Ctrl+Alt+Escape", us), [(0x1B, 0x3)]);
        assert_eq!(win32("Meta+1, F1, F24, Space, Enter, Ctrl+Alt+PgDown, Menu", us), [(0x31, 0x8), (0x70, 0), (0x87, 0), (0x20, 0), (0x0D, 0), (0x22, 0x3), (0x5D, 0)]);
        // Past F24, a shifted symbol, a key with no code: skipped, the rest kept.
        assert_eq!(win32("F25, Meta+!, Ctrl+:, F9", us), [(0x78, 0)]);
        assert_eq!(win32("Pause, Alt+Pause, Ctrl+Pause, Ctrl+Shift+Pause", us), [(0x13, 0), (0x13, 0x1), (0x03, 0x2), (0x03, 0x6)]);
        // Punctuation is the key that types it here, the US position when it needs a modifier.
        assert_eq!(win32("Ctrl+/, Ctrl+`", us), [(0xBF, 0x2), (0xC0, 0x2)]);
        assert_eq!(win32("Ctrl+/, Ctrl+-", |c| (c == '/').then_some((0xBD, false))), [(0xBD, 0x2), (0xBD, 0x2)]);
    }

    #[test]
    fn the_keys_of_a_french_keyboard_bind() {
        // What MapVirtualKeyExW and VkKeyScanW answer for AZERTY: "^" is a dead key there.
        let azerty = |c| {
            [('^', 0xDD, false), ('$', 0xBA, false), ('Ù', 0xC0, false), ('É', 0x32, false), ('&', 0x31, false), ('!', 0xDF, false), ('/', 0xBF, true), ('?', 0xBC, true)]
                .into_iter()
                .find_map(|(ch, vk, shift)| (ch == c).then_some((vk, shift)))
        };
        assert_eq!(win32("^, Alt+^, Ctrl+$, Alt+ù, Ctrl+É, Ctrl+Shift+&, !", azerty), [(0xDD, 0), (0xDD, 0x1), (0xBA, 0x2), (0xC0, 0x1), (0x32, 0x2), (0x31, 0x6), (0xDF, 0)]);
        // A symbol on no key of its own takes the Shift it needs; one of the US keys stays there.
        assert_eq!(win32("Ctrl+?, Ctrl+/, Ctrl+~", azerty), [(0xBC, 0x6), (0xBF, 0x2)]);
        // A letter is the key that types it, a digit typed with Shift keeps its US place.
        let mac_azerty = |c| [('A', 0x0C, false), ('Q', 0x00, false), ('4', 0x15, true), ('^', 0x21, false)].into_iter().find_map(|(ch, code, shift)| (ch == c).then_some((code, shift)));
        assert_eq!(mac("Meta+A, Meta+Shift+4, Alt+^", mac_azerty), [(0x0C, 0x100), (0x15, 0x300), (0x21, 0x800)]);
        assert_eq!(from_mac(0x0C, 0x100, mac_azerty).as_deref(), Some("Meta+A"));
        // Recorded as the key and read back.
        let press = |key: &str, scan| from_keystroke(&Keystroke { modifiers: Modifiers { alt: true, ..Default::default() }, key: key.into(), key_char: None }, scan);
        for (key, scan, chord) in [("^", 0x1A, "Alt+^"), ("é", 0x03, "Alt+É"), ("&", 0x02, "Alt+&"), ("$", 0x1B, "Alt+$")] {
            assert_eq!(press(key, scan).as_deref(), Some(chord));
            assert_eq!(format(&parse(chord)), chord);
        }
        assert_eq!(press("\u{f704}", 0), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_records_the_character_a_key_types() {
        let press = |key: &str, typed: &str| from_keystroke(&Keystroke { modifiers: Modifiers::default(), key: key.into(), key_char: Some(typed.into()) }, 11);
        assert_eq!(press("2", "é").as_deref(), Some("É"));
        assert_eq!(press("'", "Ä").as_deref(), Some("Shift+Ä"));
        assert_eq!(press("o", "ó").as_deref(), Some("O"));
    }

    #[test]
    fn a_print_screen_release_is_a_chord() {
        assert_eq!(print_chord(false, false, false, false), "Print");
        assert_eq!(print_chord(true, true, false, false), "Ctrl+Shift+Print");
        assert_eq!(print_chord(false, false, true, true), "Meta+Alt+Print");
        assert_eq!(parse(&print_chord(true, true, true, true)), [0x1E00_0000 | 0x0100_0009]);
    }

    #[test]
    fn the_chords_people_give_clips_bind_on_every_system() {
        // Ctrl+Shift+1 to 4, recorded as the digit whatever symbol Shift makes of it.
        for (n, (digit, mac_code)) in [('1', 0x12), ('2', 0x13), ('3', 0x14), ('4', 0x15)].into_iter().enumerate() {
            let list = format!("Ctrl+Shift+{digit}");
            let symbol = Keystroke { modifiers: Modifiers { control: true, ..Default::default() }, key: ["!", "@", "#", "$"][n].into(), key_char: None };
            assert_eq!(from_keystroke(&symbol, 0).as_deref(), Some(list.as_str()));
            assert_eq!(parse(&list), [CTRL | SHIFT | digit as i32]);
            assert_eq!(x11(&list), [(digit as u32, 0x5)]);
            assert_eq!(win32(&list, |_| None), [(digit as u32, 0x6)]);
            assert_eq!(mac(&list, |_| None), [(mac_code, 0x1200)]);
            assert_eq!(portal_trigger(&list), format!("CTRL+SHIFT+{digit}"));
        }
    }

    #[test]
    fn x11_keysyms_follow_the_originals_map() {
        assert_eq!(x11("Meta+Shift+S, Print"), [(0x73, 0x41), (0xff61, 0)]);
        assert_eq!(x11("Ctrl+Esc, Alt+F35, Ctrl+Alt+PgDown"), [(0xff1b, 0x4), (0xffe0, 0x8), (0xff56, 0xc)]);
        assert_eq!(x11("Ctrl+Escape"), [(0xff1b, 0x4)]);
        assert_eq!(x11("Meta+1, Ctrl+/, Space, Return, Enter"), [(0x31, 0x40), (0x2f, 0x4), (0x20, 0), (0xff0d, 0), (0xff0d, 0)]);
        // A symbol is its own keysym; the key and its Shift are the layout's.
        assert_eq!(x11("Meta+!, Ctrl+É, Ctrl+Ě, Pause, F9"), [(0x21, 0x40), (0xe9, 0x4), (0xff13, 0), (0xffc6, 0)]);
        assert!(layout_symbol(0x21) && layout_symbol(0xe9) && !layout_symbol(0x31) && !layout_symbol(0x2f) && !layout_symbol(0xff13));
    }

    #[test]
    fn portable_strings_round_trip_through_qt_keys() {
        // Values from Qt: Meta 0x10000000, Shift 0x02000000, Key_1 0x31, Key_Print 0x01000009.
        assert_eq!(parse("Meta+Shift+1, Print"), [0x1200_0031, 0x0100_0009]);
        assert_eq!(parse("Ctrl+Esc"), [0x0400_0000 | 0x0100_0000]);
        assert_eq!(parse("Meta+Ctrl+Alt+Shift+F11"), [0x1E00_0000 | 0x0100_003A]);
        assert_eq!(parse("Ctrl++"), [0x0400_0000 | 0x2B]);
        assert_eq!(parse(""), [] as [i32; 0]);
        assert_eq!(parse("Meta+Bogus, F9"), [0x0100_0038]);
        for list in ["Meta+Shift+1, Print", "Ctrl+Alt+Del", "Meta+Ctrl+Alt+Shift+F11", "Ctrl++", "Alt+Space", "F9"] {
            assert_eq!(format(&parse(list)), list);
        }
    }

    #[test]
    fn shift_digit_variants_expand_and_fold_back() {
        let keys = expand_shift_digits(&parse("Meta+Shift+1, F9"));
        assert_eq!(keys, [0x1200_0031, 0x0100_0038, 0x1200_0021, 0x1000_0021]);
        assert_eq!(format(&keys), "Meta+Shift+1, F9");
        // A symbol bound on its own is a binding, not a variant.
        assert_eq!(format(&parse("Meta+!")), "Meta+!");
        assert!(same(&[1, 2], &[2, 1]));
        assert!(!same(&[1], &[1, 2]));
    }

    #[test]
    fn recorded_keys_become_portable_chords() {
        let on = |s: &'static str, scan| from_keystroke(&Keystroke::parse(s).unwrap(), scan);
        let rec = |s| on(s, 0);
        assert_eq!(rec("super-shift-s").as_deref(), Some("Meta+Shift+S"));
        // gpui reports Shift+1 as "!" with the shift dropped.
        assert_eq!(rec("super-!").as_deref(), Some("Meta+Shift+1"));
        // The X11 keycode of the US key, and the evdev or Windows code of the same key.
        assert_eq!(on("super-*", 17).as_deref(), Some("Meta+Shift+8"));
        assert_eq!(on("super-*", 9).as_deref(), Some("Meta+Shift+8"));
        // A layout whose `*` and `!` sit on other keys keeps the symbol.
        assert_eq!(on("super-*", 35).as_deref(), Some("Meta+*"));
        assert_eq!(on("super-!", 61).as_deref(), Some("Meta+!"));
        assert_eq!(rec("ctrl-alt-delete").as_deref(), Some("Ctrl+Alt+Del"));
        assert_eq!(rec("f9").as_deref(), Some("F9"));
        assert_eq!(rec("ctrl-space").as_deref(), Some("Ctrl+Space"));
        assert_eq!(rec("print").as_deref(), Some("Print"));
        assert_eq!(rec("ctrl-xf86audioplay"), None);
    }

    #[test]
    fn portal_triggers() {
        assert_eq!(portal_trigger("Meta+Shift+S, Print"), "SHIFT+LOGO+s");
        assert_eq!(portal_trigger("Ctrl+Esc"), "CTRL+Escape");
        assert_eq!(portal_trigger("Ctrl+Alt+PgUp"), "CTRL+ALT+Prior");
        assert_eq!(portal_trigger(""), "");
    }
}
