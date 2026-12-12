// The app's settings as a gpui global, and the theme they name behind the tokens.
//
//   settings::init(cx)                         once, before the first window
//   settings::get(cx).auto_save()              read
//   settings::update(cx, |s| s.set_auto_save(false));
//
// A change repaints every window, so a view shows the new value with no observer of
// its own, and is written to disk half a second after the last one and on quit.
// Code that must act on a change observes it: cx.observe_global::<Store>(..).
use crate::theme;
use gpui::{App, Global, Task, Window, WindowAppearance};
use std::{sync::LazyLock, time::Duration};
use unisic_settings::{Settings, themes};

pub struct Store {
    settings: Settings,
    // What the tokens show now, to repaint for a theme only when it changes.
    theme: String,
    system: themes::System,
    save: Option<Task<()>>,
}

impl Global for Store {}

/// Settings.h m_syncTimer: one write for a run of changes, a slider's drag included.
const SAVE_DELAY: Duration = Duration::from_millis(500);

fn system(cx: &App) -> themes::System {
    themes::System::read(matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark))
}

/// Loads the settings file and applies its theme.
pub fn init(cx: &mut App) {
    init_with(cx, Settings::load());
    // UNISIC_GPUI_SET="name=value;name=value" changes settings as a control would,
    // so a run can be driven without the pointer.
    if let Ok(list) = std::env::var("UNISIC_GPUI_SET") {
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
    cx.set_global(Store { settings, theme, system, save: None });
    // Dropping the global writes too, but gpui does not promise to drop it on quit.
    cx.on_app_quit(|cx| {
        let saved = cx.global_mut::<Store>().settings.save();
        if let Err(e) = saved {
            eprintln!("unisic-gpui: settings were not saved: {e}");
        }
        async {}
    })
    .detach();
}

/// The "system" theme follows the desktop's dark or light scheme through `window`.
pub fn follow_system(window: &mut Window) {
    window
        .observe_window_appearance(|_, cx| {
            let system = system(cx);
            // shortcut: Plasma's colours are read again only when dark and light
            // swap; watch kdeglobals to follow an accent change at once.
            cx.global_mut::<Store>().system = system;
            retheme(cx, true, false);
        })
        .detach();
}

/// Reads the theme in use again: its file in the themes folder may have changed.
pub fn reload_theme(cx: &mut App) {
    if cx.has_global::<Store>() {
        retheme(cx, true, true);
    }
}

fn retheme(cx: &mut App, system_changed: bool, files_changed: bool) {
    let store = cx.global_mut::<Store>();
    let name = store.settings.theme_name();
    if name != store.theme || (system_changed && name == "system") || files_changed {
        theme::apply(&themes::palette(&name, &store.system));
        store.theme = name;
    }
    cx.refresh_windows();
}

/// The settings, to read. Before `init` (a test, a page shown on its own) they are
/// the defaults and nothing is kept.
pub fn get(cx: &App) -> &Settings {
    static DEFAULTS: LazyLock<Settings> = LazyLock::new(Settings::defaults);
    cx.try_global::<Store>().map_or(&DEFAULTS, |store| &store.settings)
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
                eprintln!("unisic-gpui: settings were not saved: {e}");
            }
            // The page shows whether settings persist.
            cx.refresh_windows();
        });
    });
    cx.global_mut::<Store>().save = Some(save);
    retheme(cx, false, false);
    true
}
