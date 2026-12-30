// The application shell around the window: one instance per user, global hotkeys, the
// tray icon, autostart and the welcome and system check dialogs. After unisic/src/main.cpp,
// src/hotkeys and the tray half of AppContext.
//
// Every way to start something (a tile, a hotkey, the tray menu, a second launch) ends
// in `dispatch`, which hands the action to the one handler `run` was given.

// Off Linux the backends are stubs, so the shared halves (wire format, menu layout,
// desktop entry text) have no caller there; they stay compiled and tested.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

pub mod autostart;
pub mod binder;
pub mod dialogs;
pub mod discord;
mod errors;
pub mod forceblur;
pub mod gamepad;
pub mod hotkeys;
pub mod instance;
pub mod keys;
pub mod logview;
pub mod migrate;
mod mouse;
pub mod notes;
pub mod notify;
mod opening;
pub mod sound;
pub mod replace;
mod store;
pub mod tray;
pub mod update;
pub mod welcome;

use unisic_i18n::tr;
use gpui::{App, Global};
use std::{collections::HashMap, rc::Rc, sync::OnceLock};
use unisic_kit::settings;

/// Our own name everywhere the desktop sees us: socket, tray id, autostart file, data
/// folder. Never the original's `app.unisic.Unisic`; a debug build's ends in `Dev`.
pub const APP_ID: &str = DESKTOP_ID;
pub use unisic_capture::DESKTOP_ID;

/// Everything the shell can start. The ids are the original's hotkeyActions() ids and
/// its tray entry ids, so bindings and scripts read the same in both programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    CaptureFullscreen,
    CaptureRegion,
    CaptureScroll,
    CaptureWindow,
    OcrRegion,
    CopyLast,
    Measure,
    RecordVideo,
    RecordGif,
    RecordScreen,
    GifScreen,
    RecordWindow,
    PauseRecording,
    StopRecording,
    InstantReplay,
    ReplayToggle,
    /// Marks this moment in the session instant replay keeps.
    Mark,
    TrimVideo,
    /// A clip with a length of its own: slot 0 to 3, each with its setting for the length.
    Clip(u8),
    EditImage,
    UploadFile,
    UploadClipboard,
    QrClipboard,
    // Tray and command line only: no hotkey row.
    CaptureScreen,
    CaptureMonitor,
    Recapture,
    Show,
    Quit,
    /// Dev builds: F8 and `--hotkey smoke-test` run the Developer pane's smoke test.
    SmokeTest,
}

impl Action {
    /// The setting that holds this action's chords (Settings.h hotkey*), None for an
    /// action without a hotkey row.
    pub fn setting(self) -> Option<&'static str> {
        Some(match self {
            Action::CaptureFullscreen => "hotkeyFullScreen",
            Action::CaptureRegion => "hotkeyRegion",
            Action::CaptureScroll => "hotkeyScroll",
            Action::CaptureWindow => "hotkeyWindow",
            Action::OcrRegion => "hotkeyOcr",
            Action::CopyLast => "hotkeyCopyLast",
            Action::Measure => "hotkeyMeasure",
            Action::RecordVideo => "hotkeyRecord",
            Action::RecordGif => "hotkeyGif",
            Action::RecordScreen => "hotkeyRecordScreen",
            Action::GifScreen => "hotkeyGifScreen",
            Action::RecordWindow => "hotkeyRecordWindow",
            Action::PauseRecording => "hotkeyPauseRecording",
            Action::InstantReplay => "hotkeyInstantReplay",
            Action::ReplayToggle => "hotkeyReplayToggle",
            Action::Mark => "hotkeyMark",
            Action::TrimVideo => "hotkeyTrimVideo",
            Action::Clip(n) => ["hotkeyClip1", "hotkeyClip2", "hotkeyClip3", "hotkeyClip4"][n as usize],
            Action::EditImage => "hotkeyEditImage",
            Action::UploadFile => "hotkeyUploadFile",
            Action::UploadClipboard => "hotkeyUploadClipboard",
            Action::QrClipboard => "hotkeyQrClipboard",
            _ => return None,
        })
    }

    /// The bindable actions, in the order of the Hotkeys pane. StopRecording is the
    /// fixed emergency stop: it has no row, the backends bind the hidden `hotkeyEmergencyStop`.
    pub const HOTKEYS: [Action; 25] = [
        Action::CaptureFullscreen,
        Action::CaptureRegion,
        Action::CaptureScroll,
        Action::CaptureWindow,
        Action::OcrRegion,
        Action::CopyLast,
        Action::Measure,
        Action::RecordVideo,
        Action::RecordGif,
        Action::RecordScreen,
        Action::GifScreen,
        Action::RecordWindow,
        Action::PauseRecording,
        Action::InstantReplay,
        Action::ReplayToggle,
        Action::Mark,
        Action::TrimVideo,
        Action::Clip(0),
        Action::Clip(1),
        Action::Clip(2),
        Action::Clip(3),
        Action::EditImage,
        Action::UploadFile,
        Action::UploadClipboard,
        Action::QrClipboard,
    ];

    const ALL: [Action; 32] = {
        let mut all = [Action::Show; 32];
        let mut i = 0;
        while i < 25 {
            all[i] = Action::HOTKEYS[i];
            i += 1;
        }
        all[25] = Action::StopRecording;
        all[26] = Action::CaptureScreen;
        all[27] = Action::CaptureMonitor;
        all[28] = Action::Recapture;
        all[29] = Action::Show;
        all[30] = Action::Quit;
        all[31] = Action::SmokeTest;
        all
    };

    pub fn id(self) -> &'static str {
        match self {
            Action::CaptureFullscreen => "capture-fullscreen",
            Action::CaptureRegion => "capture-region",
            Action::CaptureScroll => "capture-scroll",
            Action::CaptureWindow => "capture-window",
            Action::OcrRegion => "ocr-region",
            Action::CopyLast => "copy-last",
            Action::Measure => "measure",
            Action::RecordVideo => "record-video",
            Action::RecordGif => "record-gif",
            Action::RecordScreen => "record-screen",
            Action::GifScreen => "gif-screen",
            Action::RecordWindow => "record-window",
            Action::PauseRecording => "pause-recording",
            Action::StopRecording => "stop-recording",
            Action::InstantReplay => "instant-replay",
            Action::ReplayToggle => "replay-toggle",
            Action::Mark => "mark",
            Action::TrimVideo => "trim-video",
            Action::Clip(n) => ["clip-1", "clip-2", "clip-3", "clip-4"][n as usize],
            Action::EditImage => "edit-image",
            Action::UploadFile => "upload-file",
            Action::UploadClipboard => "upload-clipboard",
            Action::QrClipboard => "qr-clipboard",
            Action::CaptureScreen => "capture-screen",
            Action::CaptureMonitor => "capture-monitor",
            Action::Recapture => "recapture",
            Action::Show => "show",
            Action::Quit => "quit",
            Action::SmokeTest => "smoke-test",
        }
    }

    pub fn from_id(id: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.id() == id)
    }

    /// What the action does, in English: the one name its Settings row, the tray, the welcome
    /// tour and the desktop's own shortcut settings show.
    pub const fn name(self) -> &'static str {
        match self {
            Action::CaptureFullscreen => "Screenshot the full screen",
            Action::CaptureRegion => "Screenshot a selected area",
            Action::CaptureScroll => "Screenshot a long page by scrolling",
            Action::CaptureWindow => "Screenshot the active window",
            Action::OcrRegion => "Copy text from the screen (OCR)",
            Action::CopyLast => "Copy the last screenshot again",
            Action::Measure => "Measure distances on the screen",
            Action::RecordVideo => "Record a video of a selected area",
            Action::RecordGif => "Record a GIF of a selected area",
            Action::RecordScreen => "Record a video of the monitor with the mouse",
            Action::GifScreen => "Record a GIF of the monitor with the mouse",
            Action::RecordWindow => "Record a video of a window",
            Action::PauseRecording => "Pause or resume recording",
            Action::StopRecording => "Stop recording",
            Action::InstantReplay => "Save the last moments as a clip",
            Action::ReplayToggle => "Turn instant replay on or off",
            Action::Mark => "Mark this moment of the session",
            Action::TrimVideo => "Open a recording in the clip editor",
            Action::Clip(0) => "Save a clip of its own length (1)",
            Action::Clip(1) => "Save a clip of its own length (2)",
            Action::Clip(2) => "Save a clip of its own length (3)",
            Action::Clip(_) => "Save a clip of its own length (4)",
            Action::EditImage => "Open an image in the editor",
            Action::UploadFile => "Upload a file to the server",
            Action::UploadClipboard => "Upload what you copied to the server",
            Action::QrClipboard => "Show copied text as a QR code",
            Action::CaptureScreen => "Screenshot the monitor with the mouse",
            Action::CaptureMonitor => "Screenshot a chosen monitor",
            Action::Recapture => "Screenshot the last area again",
            Action::Show => "Open Unisic",
            Action::Quit => "Quit",
            Action::SmokeTest => "Developer smoke test",
        }
    }

    /// `name` in the interface language.
    pub fn label(self) -> &'static str {
        tr(self.name())
    }
}

/// What the helper threads (socket, signals, hotkey and tray connections) send to the
/// app thread.
#[derive(Debug)]
pub enum Event {
    Action(Action),
    /// A second launch's action, with its `--screen`, `--delay` and `--hotkey`.
    Run(instance::Run),
    /// A row of the tray menu: a start there never stops what runs, see `from_tray`.
    Menu(Action),
    Hotkeys(hotkeys::Update),
    Pad(gamepad::Update),
    /// A tray host took the icon, or the last one went away.
    Tray(bool),
    /// A screen picked in the tray's "Capture monitor" submenu, by connector name.
    Monitor(String),
    /// The desktop switched to dark (true) or light.
    Scheme(bool),
    /// The tray's update entry.
    Update,
    /// A click on a message of the tray icon.
    #[cfg_attr(not(windows), allow(dead_code))]
    Message(notify::Click),
    /// A unisic://theme/<id> link: the Settings page asks whether to install it.
    Theme(String),
    /// A link on the page of a Funic file: the main window asks whether to download it.
    File(unisic_upload::funic::Link),
    /// A link in the panel of a Funic server: the main window asks whether to connect to it.
    Connect(String),
}

/// The file link the main window asks about.
pub struct FileLink(pub Option<unisic_upload::funic::Link>);

impl gpui::Global for FileLink {}

/// The Funic server a link offers and the main window asks about.
pub struct ConnectLink(pub Option<String>);

impl gpui::Global for ConnectLink {}

fn events() -> &'static (async_channel::Sender<Event>, async_channel::Receiver<Event>) {
    static EVENTS: OnceLock<(async_channel::Sender<Event>, async_channel::Receiver<Event>)> = OnceLock::new();
    EVENTS.get_or_init(async_channel::unbounded)
}

/// Whether this run touches the desktop with `part`: "instance" (the socket), "hotkeys"
/// (the registrations), "tray" (the icon) or "autostart" (a stale entry rewritten). A dev
/// run (UNISIC_DATA or UNISIC_PAGE set) does not, so test runs neither reach the
/// instance the user has open nor leave rows in the desktop's shortcut settings. UNISIC_SHELL decides it
/// outright: on, off, or the parts to turn on ("instance,tray").
pub fn desktop_enabled(part: &str) -> bool {
    match std::env::var("UNISIC_SHELL").as_deref() {
        Ok("on") => true,
        Ok(parts) => parts.split(',').any(|p| p == part),
        Err(_) => ["UNISIC_DATA", "UNISIC_PAGE"].iter().all(|name| std::env::var_os(name).is_none()),
    }
}

/// From any thread; handled on the app thread once `run` is up, queued until then.
pub fn send(event: Event) {
    let _ = events().0.try_send(event);
}

/// The shell's own options, a copy of the settings: `set_options` applies and stores them.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Closing the window keeps the program in the tray (while a tray host has our icon).
    pub close_to_tray: bool,
    /// Start at login, minimized to tray.
    pub autostart: bool,
    /// The tray entries the user switched off; Open Unisic and Quit always stay.
    pub tray_hidden: Vec<Action>,
}

pub struct Shell {
    pub options: Options,
    pub hotkeys: hotkeys::Hotkeys,
    pub gamepad: gamepad::Gamepad,
    /// A tray host shows our icon; without one, closing the window must quit.
    pub tray_shown: bool,
    /// What the Welcome tour edits that belongs to the settings crate.
    pub welcome: welcome::Prefs,
    /// The tour's theme list: the read of the themes folder it is from, the ids, and
    /// the names as the combo wants them.
    themes: (Option<usize>, Vec<String>, &'static [&'static str]),
    dialog: Option<dialogs::Dialog>,
    /// The System check's rows, as PATH was when it opened.
    system_rows: Vec<(&'static str, bool, String)>,
    /// The open activity log and release notes: what they filter and show.
    log: Option<gpui::Entity<logview::LogView>>,
    notes: Option<gpui::Entity<notes::Notes>>,
    /// The first-run dialogs latch themselves on close; one opened from Settings does not.
    mark_seen: bool,
    show_welcome: bool,
    system_check_seen: bool,
    /// The ScreenCast portal answers, asked when the Welcome tour opens.
    recording_available: bool,
    step: usize,
    /// The tour's opening, while it plays.
    opening: Option<opening::Opening>,
    /// What the tour's import from another app came to, and whether it went wrong.
    imported: Option<welcome::Imported>,
    /// One of the tour's imports is under way.
    importing: bool,
    /// The other apps whose settings are on this computer, for the tour's first step.
    importable: Vec<&'static str>,
    dialog_focus: gpui::FocusHandle,
    /// The screen the last `Action::CaptureMonitor` is for; the handler takes it.
    pub picked_monitor: Option<String>,
    /// A `--delay` for the next capture only (setNextCaptureDelayMs); the capture takes it.
    pub next_delay_ms: Option<u32>,
    /// The capture a hotkey started, whose task preset the next capture takes.
    pub next_task: Option<Action>,
    /// Settings.h desktopShortcutsInstalled: the user pressed "Add shortcuts" and has
    /// not removed them since.
    shortcuts_installed: bool,
    /// The commands under the shortcut card are unfolded.
    manual_open: bool,
    toast: Option<Rc<dyn Fn(String, &mut App)>>,
    tray: Option<tray::Tray>,
    /// The desktop's scheme from the portal's last change; until one, gpui's.
    dark: Option<bool>,
    handler: Rc<dyn Fn(Action, &mut App)>,
    supported: &'static [Action],
    from_tray: bool,
}

impl Global for Shell {}

impl Shell {
    fn new(
        stored: store::Stored,
        hotkeys: hotkeys::Hotkeys,
        tray: Option<tray::Tray>,
        (dialog, step): (Option<dialogs::Dialog>, usize),
        supported: &'static [Action],
        handler: Rc<dyn Fn(Action, &mut App)>,
        cx: &mut App,
    ) -> Self {
        let store::Stored { options, prefs: welcome, show_welcome, system_check_seen, shortcuts_installed } = stored;
        Shell {
            options,
            hotkeys,
            gamepad: gamepad::Gamepad::default(),
            tray_shown: false,
            welcome,
            themes: (None, vec![], &[]),
            dialog,
            // UNISIC_DIALOG=system-check opens it without `open`.
            system_rows: if dialog == Some(dialogs::Dialog::SystemCheck) { dialogs::path_report() } else { Vec::new() },
            log: None,
            notes: None,
            mark_seen: false,
            show_welcome,
            system_check_seen,
            recording_available: true,
            step,
            opening: None,
            imported: None,
            importing: false,
            importable: if dialog == Some(dialogs::Dialog::Welcome) { migrate::found() } else { Vec::new() },
            dialog_focus: cx.focus_handle(),
            picked_monitor: None,
            next_delay_ms: None,
            next_task: None,
            shortcuts_installed,
            manual_open: false,
            toast: None,
            tray,
            dark: None,
            handler,
            supported,
            from_tray: false,
        }
    }

    /// A shell with no desktop behind it, over the settings file at `config`.
    #[cfg(test)]
    pub(crate) fn install_for_test(config: &std::path::Path, cx: &mut App) {
        settings::init_with(cx, unisic_settings::Settings::open(config));
        let stored = store::read(settings::get(cx));
        let hotkeys = hotkeys::Hotkeys::start(false, cx);
        let shell = Shell::new(stored, hotkeys, None, (None, 0), &[], Rc::new(|_, _| {}), cx);
        cx.set_global(shell);
    }
}

/// Puts what the shell changed in itself into the settings.
pub(crate) fn save(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let now = store::Stored {
        options: shell.options.clone(),
        prefs: shell.welcome.clone(),
        show_welcome: shell.show_welcome,
        system_check_seen: shell.system_check_seen,
        shortcuts_installed: shell.shortcuts_installed,
    };
    settings::update(cx, |s| store::write(&now, s));
}

/// The settings changed, here or on a page: the shell's copy, the tray menu and the
/// registered keys follow.
fn follow_settings(cx: &mut App) {
    let now = store::read(settings::get(cx));
    let shell = cx.global_mut::<Shell>();
    shell.welcome = now.prefs;
    shell.show_welcome = now.show_welcome;
    shell.system_check_seen = now.system_check_seen;
    shell.shortcuts_installed = now.shortcuts_installed;
    if shell.options != now.options {
        set_options(now.options, cx);
    }
    hotkeys::sync(cx);
    gamepad::sync(cx);
    show_tray_icon(cx);
    if let Some(tray) = cx.global::<Shell>().tray.as_ref() {
        tray.relabel();
    }
    // Its label is in the interface language too.
    set_tray_update(update::news(cx), cx);
}

// The tray shows the picture Settings chose, tinted for the system's scheme.
fn show_tray_icon(cx: &App) {
    #[cfg(target_os = "macos")]
    tray::dock_icon(settings::get(cx).dock_icon_minimal());
    let Some(shell) = cx.try_global::<Shell>() else { return };
    let dark = shell.dark.unwrap_or_else(|| matches!(cx.window_appearance(), gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark));
    if let Some(tray) = shell.tray.as_ref() {
        tray.set_icon(&settings::get(cx).tray_icon_path(), dark);
    }
}

// ThemeController's watcher: a theme file saved shows at once, on Plasma a new colour
// scheme or accent reaches the System theme with no dark/light flip, and on COSMIC its
// Frosted glass takes the windows in or out.
fn follow_theme_files(cx: &mut App) {
    let (changed, changes) = async_channel::unbounded();
    let desktop = unisic_settings::themes::desktop_files();
    std::thread::spawn(move || {
        let mut watch = match unisic_settings::themes::Watch::new(&unisic_settings::themes::themes_dir(), &desktop) {
            Ok(watch) => watch,
            Err(e) => return eprintln!("unisic: themes folder not watched: {e}"),
        };
        while let Ok(change) = watch.wait() {
            if changed.send_blocking(change).is_err() {
                return;
            }
        }
    });
    cx.spawn(async move |cx| {
        while let Ok(first) = changes.recv().await {
            // Editors write in bursts (truncate, write, rename): one read for all of it.
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            let (mut files, mut desktop) = (first.files, first.desktop);
            while let Ok(change) = changes.try_recv() {
                (files, desktop) = (files || change.files, desktop || change.desktop);
            }
            cx.update(|cx| {
                if desktop {
                    settings::follow_desktop(cx);
                }
                if files {
                    settings::reload_theme(cx);
                }
            });
        }
    })
    .detach();
}

/// Starts the shell inside the running gpui app: hotkeys, tray, and the loop that
/// brings every action to `handler` on the app thread.
/// `supported` is what `handler` can really do: the tray menu disables the rest.
pub fn run(cx: &mut App, supported: &'static [Action], handler: impl Fn(Action, &mut App) + 'static) {
    cx.on_app_quit(|_| async { unisic_log::mark_clean_exit() }).detach();
    // Explorer keeps the icon of a process that went without taking it back.
    #[cfg(windows)]
    cx.on_app_quit(|cx| {
        let tray = cx.try_global::<Shell>().is_some().then(|| cx.global_mut::<Shell>().tray.take()).flatten();
        async move { drop(tray) }
    })
    .detach();
    settings::update(cx, store::migrate);
    let stored = store::read(settings::get(cx));
    // A run on another settings file is not the one login starts.
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    if desktop_enabled("autostart")
        && std::env::var_os("UNISIC_CONFIG").is_none()
        && let Err(e) = {
            #[cfg(all(any(windows, target_os = "macos"), not(debug_assertions)))]
            let adopted = autostart::adopt_beta();
            #[cfg(not(all(any(windows, target_os = "macos"), not(debug_assertions))))]
            let adopted = Ok(());
            adopted.and_then(|()| autostart::refresh_if_stale())
        }
    {
        eprintln!("unisic: autostart: {e}");
    }
    let tray = desktop_enabled("tray").then(|| tray::Tray::start(&stored.options.tray_hidden, supported)).flatten();
    let hotkeys = hotkeys::Hotkeys::start(desktop_enabled("hotkeys"), cx);
    let (dialog, step) = dialogs::from_env();
    let shell = Shell::new(stored, hotkeys, tray, (dialog, step), supported, Rc::new(handler), cx);
    cx.set_global(shell);
    cx.observe_global::<settings::Store>(follow_settings).detach();
    show_tray_icon(cx);
    #[cfg(target_os = "macos")]
    if desktop_enabled("tray") {
        tray::dock(&cx.global::<Shell>().options.tray_hidden.clone(), supported, cx);
    }
    notify::start(cx);
    errors::start(cx);
    follow_theme_files(cx);
    dialogs::first_run(cx);
    binder::adopt(cx);
    binder::arm_reassert(cx);
    match replace::found() {
        Some(replace::Found::Replaced) => notify::news(tr("This Unisic replaced the old one").into(), tr("Your settings and history are still here. You can uninstall the old version.").into(), cx),
        Some(replace::Found::Busy) => notify::news(tr("The old Unisic is still running").into(), tr("It is recording, uploading or has instant replay on. Quit it from its tray icon, then start this one again.").into(), cx),
        None => {}
    }
    hotkeys::observe_recording(cx);
    gamepad::sync(cx);
    cx.spawn(async move |cx| {
        while let Ok(event) = events().1.recv().await {
            cx.update(|cx| match event {
                // A press while a recorder listens is that recorder's chord, not a command;
                // the emergency stop still stops (dispatchHotkey).
                Event::Action(action)
                    if !matches!(action, Action::Quit | Action::StopRecording) && cx.global::<Shell>().hotkeys.recording.is_some() => {}
                Event::Action(action) => dispatch(action, cx),
                // dispatchHotkey's guard: only `--hotkey` goes through it, the emergency stop excepted.
                Event::Run(run) if run.hotkey && run.action != Action::StopRecording && cx.global::<Shell>().hotkeys.recording.is_some() => {}
                Event::Run(run) => launch(run, cx),
                Event::Menu(action) => start(action, cx),
                Event::Hotkeys(update) => {
                    hotkeys::applied(update, cx);
                    cx.refresh_windows();
                }
                Event::Pad(update) => {
                    gamepad::applied(update, cx);
                    cx.refresh_windows();
                }
                Event::Tray(shown) => cx.global_mut::<Shell>().tray_shown = shown,
                Event::Monitor(name) => {
                    cx.global_mut::<Shell>().picked_monitor = Some(name);
                    dispatch(Action::CaptureMonitor, cx);
                }
                Event::Update => update::clicked(cx),
                Event::Message(click) => notify::clicked(click, cx),
                Event::Theme(id) => cx.set_global(unisic_kit::kit::ThemeLink(Some(id))),
                Event::File(link) => cx.set_global(FileLink(Some(link))),
                Event::Connect(host) => cx.set_global(ConnectLink(Some(host))),
                Event::Scheme(dark) => {
                    cx.global_mut::<Shell>().dark = Some(dark);
                    show_tray_icon(cx);
                }
            });
        }
    })
    .detach();
}

/// The one way anything starts: Capture tiles, hotkeys, the tray menu, a second launch.
pub fn dispatch(action: Action, cx: &mut App) {
    let Some(shell) = cx.try_global::<Shell>() else { return };
    let handler = shell.handler.clone();
    // Deferred: a tile's click arrives inside its window's update, where the handler
    // could not reach that window.
    cx.defer(move |cx| handler(action, cx));
}

/// `dispatch` for a start that never stops what runs: a row of the tray menu, a record
/// tile of the Capture page (the original's start functions return while one records).
pub fn start(action: Action, cx: &mut App) {
    let Some(shell) = cx.try_global::<Shell>() else { return };
    let handler = shell.handler.clone();
    cx.defer(move |cx| {
        cx.global_mut::<Shell>().from_tray = true;
        handler(action, cx);
        cx.global_mut::<Shell>().from_tray = false;
    });
}

/// A launch's action, this process's own or a second launch's.
pub fn launch(run: instance::Run, cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    shell.next_delay_ms = run.delay_ms;
    shell.next_task = run.hotkey.then_some(run.action);
    if run.screen.is_some() {
        shell.picked_monitor = run.screen;
    }
    dispatch(run.action, cx);
}

/// The action being handled came from the tray menu (AppContext's m_trayTrigger).
pub fn from_tray(cx: &App) -> bool {
    cx.try_global::<Shell>().is_some_and(|s| s.from_tray)
}

/// Whether the handler given to `run` can do `action`.
pub fn supports(action: Action, cx: &App) -> bool {
    cx.try_global::<Shell>().is_some_and(|s| s.supported.contains(&action))
}

/// Where the shell's own messages go: the window's toast.
pub fn set_toast(show: impl Fn(String, &mut App) + 'static, cx: &mut App) {
    cx.global_mut::<Shell>().toast = Some(Rc::new(show));
}

/// The Developer pane's capture card buttons, which only the capture crate can run
/// (page_capture::card::dev); the app sets it.
pub struct DevCard(pub Rc<dyn Fn(&str, &mut App)>);

impl Global for DevCard {}

pub fn toast(text: impl Into<String>, cx: &mut App) {
    let text = text.into();
    match cx.try_global::<Shell>().and_then(|s| s.toast.clone()) {
        Some(show) => show(text, cx),
        None => eprintln!("unisic: {text}"),
    }
}

/// Applies changed options: writes or removes the autostart file, rebuilds the tray menu.
pub fn set_options(options: Options, cx: &mut App) {
    if options.autostart != cx.global::<Shell>().options.autostart {
        set_autostart(options.autostart, cx);
    }
    let shell = cx.global_mut::<Shell>();
    if let Some(tray) = &shell.tray {
        tray.set_hidden(&options.tray_hidden);
    }
    shell.options = options;
    save(cx);
    cx.refresh_windows();
}

fn set_autostart(on: bool, cx: &mut App) {
    #[cfg(target_os = "linux")]
    if autostart::sandboxed() {
        let ask = cx.background_executor().spawn(async move { autostart::request_portal(on) });
        cx.spawn(async move |cx| {
            let answer = ask.await;
            cx.update(|cx| portal_answered(on, answer, cx))
        })
        .detach();
        return;
    }
    if let Err(e) = autostart::set(on) {
        // setAutostartEnabled: the toast names the place, and the switch reads the state
        // again, once set_options has stored what was asked for.
        toast(e.to_string(), cx);
        cx.defer(|cx| {
            let on = autostart::enabled(settings::get(cx));
            cx.global_mut::<Shell>().options.autostart = on;
            cx.refresh_windows();
        });
    }
}

// The answer is the state, never the request: a refusal or a cancel snaps the switch back.
#[cfg(target_os = "linux")]
fn portal_answered(on: bool, answer: Result<(u32, bool), String>, cx: &mut App) {
    let granted = match answer {
        Ok((0, granted)) => {
            if on && !granted {
                toast(tr("Autostart was not granted"), cx);
            }
            granted
        }
        Ok((1, _)) => settings::get(cx).portal_autostart_granted(),
        other => {
            eprintln!("unisic: autostart: portal answered {other:?}");
            toast(tr("The desktop refused the autostart request"), cx);
            settings::get(cx).portal_autostart_granted()
        }
    };
    // Before the settings change, so following them asks the portal nothing more.
    cx.global_mut::<Shell>().options.autostart = granted;
    settings::update(cx, |s| {
        let changed = s.portal_autostart_granted() != granted;
        s.set_portal_autostart_granted(granted);
        changed
    });
    cx.refresh_windows();
}

/// What the tray menu shows differently right now: recording, instant replay, the last
/// region, the screens. Called by whoever owns those facts whenever they change.
pub fn set_tray_state(now: tray::Dynamic, cx: &mut App) {
    // endCaptureIsolation comes with the converting signal, as the dot goes.
    notify::set_busy(&now, cx);
    if let Some(tray) = cx.try_global::<Shell>().and_then(|s| s.tray.as_ref()) {
        tray.set_dynamic(now);
    }
    show_tray_icon(cx);
}

/// The tray's update entry, None for no entry.
pub(crate) fn set_tray_update(label: Option<String>, cx: &mut App) {
    if let Some(tray) = cx.try_global::<Shell>().and_then(|s| s.tray.as_ref()) {
        tray.set_update(label);
    }
}

/// Bindings by action, for callers that only show them.
pub fn bindings(cx: &App) -> HashMap<Action, String> {
    cx.try_global::<Shell>().map(|s| s.hotkeys.bindings.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_ids_round_trip() {
        for a in Action::ALL {
            assert_eq!(Action::from_id(a.id()), Some(a));
        }
        // Each action once: a copy-paste slip in ALL would shadow one.
        let ids: std::collections::HashSet<_> = Action::ALL.iter().map(|a| a.id()).collect();
        assert_eq!(ids.len(), Action::ALL.len());
        assert_eq!(Action::from_id("bogus"), None);
    }
}
