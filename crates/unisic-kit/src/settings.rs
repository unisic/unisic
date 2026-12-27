// The app's settings as a gpui global, and the theme they name behind the tokens.
//
//   settings::init(cx)                         once, before the first window
//   settings::get(cx).auto_save()              read
//   settings::update(cx, |s| s.set_auto_save(false));
//   settings::flag(cx, "autoSave"), settings::toggle(cx, "autoSave")    by name, for a control
//
// A change repaints every window, so a view shows the new value with no observer of
// its own, and is written to disk half a second after the last one and on quit.
// Code that must act on a change observes it: cx.observe_global::<Store>(..).
use crate::theme;
use gpui::{App, Global, Task, Window, WindowAppearance};
use std::{
    sync::{LazyLock, atomic::Ordering},
    time::Duration,
};
use unisic_settings::{Settings, themes};

pub struct Store {
    settings: Settings,
    // What the tokens show now, to repaint for a theme only when it changes.
    theme: String,
    system: themes::System,
    // Counts the reads of the themes folder, for a view that lists its themes.
    theme_files: usize,
    // The `uiLanguage` the interface language was last resolved from; None before `init`.
    language: Option<String>,
    save: Option<Task<()>>,
}

impl Global for Store {}

/// Settings.h m_syncTimer: one write for a run of changes, a slider's drag included.
const SAVE_DELAY: Duration = Duration::from_millis(500);

fn system(cx: &App) -> themes::System {
    themes::System::read(matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark))
}

/// Loads the settings file, gives the themes folder the bundled themes it has not
/// had yet and applies the theme.
pub fn init(cx: &mut App) {
    let mut settings = Settings::load();
    let seeded = themes::seed(&themes::themes_dir(), settings.themes_seeded_files());
    settings.set_themes_seeded_files(seeded);
    init_with(cx, settings);
    apply_language(cx);
    // UNISIC_SET="name=value;name=value" changes settings as a control would,
    // so a run can be driven without the pointer.
    if let Ok(list) = std::env::var("UNISIC_SET") {
        update(cx, |s| {
            let pairs = list.split(';').filter_map(|pair| pair.split_once('='));
            pairs.fold(false, |changed, (name, v)| s.set(name, v.into()) || changed)
        });
    }
}

/// `init` over settings the caller opened: a test's, in a folder of its own.
pub fn init_with(cx: &mut App, settings: Settings) {
    let (theme, system) = (settings.theme_name(), system(cx));
    theme::apply(&themes::palette(&theme, &system));
    theme::set_glass(glass(&settings, &system));
    cx.set_reduce_motion(settings.low_spec_mode());
    unisic_settings::IMAGE_NOTE.store(settings.image_note(), Ordering::Relaxed);
    cx.set_global(Store { settings, theme, system, theme_files: 0, language: None, save: None });
    // gpui hides the pointer on a key until it moves. A key in the selection overlay hid it
    // for good on macOS: the overlay closes, and a background app sees no move to undo it.
    cx.set_cursor_hide_mode(gpui::CursorHideMode::Never);
    // Dropping the global writes too, but gpui does not promise to drop it on quit.
    cx.on_app_quit(|cx| {
        let saved = cx.global_mut::<Store>().settings.save();
        if let Err(e) = saved {
            unisic_log::error(format_args!("settings were not saved: {e}"));
        }
        async {}
    })
    .detach();
}

/// The "system" theme follows the desktop's dark or light scheme through `window`.
pub fn follow_system(window: &mut Window) {
    window.observe_window_appearance(|_, cx| follow_desktop(cx)).detach();
}

/// Reads the desktop's colours again: its scheme flipped, or Plasma wrote a new one.
pub fn follow_desktop(cx: &mut App) {
    if cx.has_global::<Store>() {
        let system = system(cx);
        cx.global_mut::<Store>().system = system;
        retheme(cx, true, false);
    }
}

/// Reads the themes folder again: a file in it may have changed, the theme in use too.
pub fn reload_theme(cx: &mut App) {
    if cx.has_global::<Store>() {
        cx.global_mut::<Store>().theme_files += 1;
        retheme(cx, true, true);
    }
}

/// Changes each time the themes folder is read again, so a list of its themes knows
/// when to read it too.
pub fn theme_files(cx: &App) -> usize {
    cx.try_global::<Store>().map_or(0, |store| store.theme_files)
}

// AppContext::applyLanguage: the setting `uiLanguage` or the system's language, in force
// for every text drawn from now on. Only a process that called `init` has a language;
// one that did not (a test) keeps the source texts.
fn apply_language(cx: &mut App) {
    let store = cx.global_mut::<Store>();
    let wanted = store.settings.ui_language();
    if store.language.as_deref() != Some(wanted.as_str()) {
        unisic_i18n::set_language(unisic_i18n::resolve(&wanted, &unisic_settings::filename::system_locale()));
        store.language = Some(wanted);
    }
}

fn retheme(cx: &mut App, system_changed: bool, files_changed: bool) {
    if cx.global::<Store>().language.is_some() {
        apply_language(cx);
    }
    let store = cx.global_mut::<Store>();
    let name = store.settings.theme_name();
    if name != store.theme || (system_changed && name == "system") || files_changed {
        theme::apply(&themes::palette(&name, &store.system));
        store.theme = name;
    }
    theme::set_glass(glass(&store.settings, &store.system));
    unisic_settings::IMAGE_NOTE.store(store.settings.image_note(), Ordering::Relaxed);
    let still = store.settings.low_spec_mode();
    cx.set_reduce_motion(still);
    cx.refresh_windows();
}

// windowGlass in its style, or COSMIC's Frosted glass at its own opacity, where the
// system can blur behind a window. The Frosted preset takes COSMIC's strength too. Liquid
// Glass keeps its controls where nothing blurs (Windows 10, X11), on a solid window. None
// in the mode for weaker computers.
fn glass(settings: &Settings, system: &themes::System) -> Option<(f32, bool, bool)> {
    if settings.low_spec_mode() {
        return None;
    }
    let blurs = crate::chrome::glass_supported();
    let glass = match settings.window_glass().then(|| settings.glass_style()).as_deref() {
        None => (system.frost?, true, false),
        Some("liquid") => return Some((theme::LIQUID_GROUND, blurs, true)),
        Some("custom") => (settings.glass_opacity() as f32 / 100., settings.glass_blur(), false),
        Some(_) => (system.frost.unwrap_or(theme::FROSTED_GROUND), true, false),
    };
    blurs.then_some(glass)
}

/// The settings, to read. Before `init` (a test, a page shown on its own) they are
/// the defaults and nothing is kept.
pub fn get(cx: &App) -> &Settings {
    static DEFAULTS: LazyLock<Settings> = LazyLock::new(Settings::defaults);
    cx.try_global::<Store>().map_or(&DEFAULTS, |store| &store.settings)
}

/// Calls `f` after every change of the settings.
pub fn observe(cx: &mut App, f: impl FnMut(&mut App) + 'static) -> gpui::Subscription {
    cx.observe_global::<Store>(f)
}

/// Changes settings: `f` returns whether it changed anything, as the setters do.
pub fn update(cx: &mut App, f: impl FnOnce(&mut Settings) -> bool) -> bool {
    if !cx.has_global::<Store>() || !f(&mut cx.global_mut::<Store>().settings) {
        return false;
    }
    let save = cx.spawn(async |cx| {
        cx.background_executor().timer(SAVE_DELAY).await;
        cx.update(|cx| {
            // shortcut: the write is on the UI thread, a few kB once per run of
            // changes; move it to the background executor if the file grows.
            if let Err(e) = cx.global_mut::<Store>().settings.save() {
                unisic_log::error(format_args!("settings were not saved: {e}"));
            }
            // The page shows whether settings persist.
            cx.refresh_windows();
        });
    });
    cx.global_mut::<Store>().save = Some(save);
    retheme(cx, false, false);
    true
}

// By the original's property name, for a control that shows one setting.

pub fn flag(cx: &App, name: &str) -> bool {
    get(cx).get(name).and_then(|v| v.as_bool()).unwrap_or(false)
}

pub fn int(cx: &App, name: &str) -> i32 {
    get(cx).get(name).and_then(|v| v.as_i64()).unwrap_or(0) as i32
}

pub fn text(cx: &App, name: &str) -> String {
    get(cx).get(name).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// The glyph over a capture's thumbnail: what a click on it opens (clickOpens).
pub fn click_glyph(cx: &App) -> &'static str {
    match text(cx, "clickOpens").as_str() {
        "preview" => "fullscreen",
        "system" => "document-open",
        _ => "edit",
    }
}

pub fn set(cx: &mut App, name: &str, v: impl Into<unisic_settings::Value>) {
    let v = v.into();
    update(cx, |s| s.set(name, v));
}

pub fn toggle(cx: &mut App, name: &str) {
    let on = flag(cx, name);
    set(cx, name, !on);
}

/// The number an option starts with: 200 for "200 ms", 0 for "As recorded".
pub fn number(option: &str) -> i32 {
    option.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// The option whose number is nearest to `v` (nearestFps in QML): a combo of
/// "15 FPS", "30 FPS" shows a stored 24 as the closest one it offers.
pub fn nearest(options: &[&str], v: i32) -> usize {
    (0..options.len()).min_by_key(|&i| (number(options[i]) - v).abs()).unwrap_or(0)
}

/// Where `word` is in `ids`, the first when it is not there.
pub fn word_at(ids: &[&str], word: &str) -> usize {
    ids.iter().position(|id| *id == word).unwrap_or(0)
}

/// The keys of a hotkey setting as a tile shows them (Hotkeys.js keysOf): the first
/// binding of a list only, and a trailing "+" is the plus key, not a separator.
pub fn keys(cx: &App, name: &str) -> Vec<String> {
    keys_of(&text(cx, name))
}

pub fn keys_of(hotkey: &str) -> Vec<String> {
    let first = hotkey.split(", ").next().unwrap_or("");
    let (body, plus) = match first.strip_suffix('+') {
        Some(body) if !first.is_empty() => (body, true),
        _ => (first, false),
    };
    body.split('+').filter(|k| !k.is_empty()).map(str::to_owned).chain(plus.then(|| "+".to_owned())).collect()
}

/// How much smaller a saved cut or picture gets, in the trimmer and the editor.
/// Shown through `trc("Compression", ..)`.
pub const COMPRESSION: &[&str] = &["None", "Low", "Medium", "High", "Highest"];

/// The presets of videoQualityPercent.
pub const VIDEO_QUALITY: &[&str] = &["5%", "15%", "25%", "40%", "50%", "60%", "75%", "90%", "100%"];

/// A UValueCombo over the whole-number setting `name`: the presets (as "30 s", the
/// last one names the suffix; a first one without a number, as "No limit", is 0), the value itself in the field, and Custom for the rest.
pub fn value_combo(id: impl Into<gpui::ElementId>, cx: &App, name: &'static str, presets: &'static [&'static str]) -> crate::combo::ComboBox {
    let v = int(cx, name);
    let suffix = presets.last().map_or("", |p| p.trim_start_matches(|c: char| c.is_ascii_digit()));
    let shown = match presets.first() {
        Some(zero) if v == 0 && number(zero) == 0 => unisic_i18n::trc("SettingsPage", zero).to_owned(),
        _ => format!("{v}{suffix}"),
    };
    crate::combo::combo_box(id, presets, nearest(presets, v))
        .label(|_, option| unisic_i18n::trc("SettingsPage", option))
        .value(shown, move |v, _, cx| set(cx, name, v))
        .on_select(move |&ix: &usize, _, cx| set(cx, name, number(presets[ix])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_shows_the_first_binding_key_by_key() {
        assert_eq!(keys_of("Meta+Shift+Print"), ["Meta", "Shift", "Print"]);
        assert_eq!(keys_of("Print, Ctrl+Print"), ["Print"]);
        assert_eq!(keys_of("Ctrl++"), ["Ctrl", "+"]);
        assert_eq!(keys_of("+"), ["+"]);
        assert!(keys_of("").is_empty());
    }

    #[test]
    fn options_are_read_by_their_number_and_their_word() {
        let fps = ["15 FPS", "30 FPS", "45 FPS", "60 FPS"];
        assert_eq!((number("200 ms"), number("As recorded")), (200, 0));
        assert_eq!((nearest(&fps, 24), nearest(&fps, 60), nearest(&fps, 500)), (1, 3, 3));
        assert_eq!((word_at(&["mp4", "webm"], "webm"), word_at(&["mp4", "webm"], "avi")), (1, 0));
    }
}
