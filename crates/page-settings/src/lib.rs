// Strona ustawien wg unisic/qml/pages/SettingsPage.qml: naglowek, lista kategorii
// z grupami otwartej kategorii, po prawej przewijany panel kart. Kazdy wiersz to
// dane (Row), rysowane przez jeden pomocnik jak SettingRow w QML.
//
// A row's control shows and changes the setting its `Bind` names, through
// unisic_kit::settings, so a change is saved and survives a restart.
mod audio;
mod color;
pub mod dev;
mod leave;
pub use leave::leave_field_check;
mod help;
pub mod notif;
pub mod previews;
pub mod watermark;

use gpui::{
    AnyElement, AnchoredPositionMode, App, Bounds, ClickEvent, Context, DispatchPhase, Div, Entity, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, FontWeight, RenderImage, Rgba, ScrollHandle, SharedString, Stateful, Task, Transformation, Window, Global,
    anchored, canvas, deferred, div, linear_color_stop, linear_gradient, img, point, prelude::*, px, radians, relative,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    f32::consts::FRAC_PI_2,
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};
use unisic_i18n::{arg, tr, trc};
use unisic_kit::{
    input::TextInput,
    kit::*,
    low_spec,
    settings::{self, COMPRESSION, nearest, number, set, word_at},
    theme::*,
};
use unisic_ocr::background;
use unisic_settings::{DEFS, Kind, Settings, filename, themes};
use unisic_shell::welcome::{COUNTDOWNS, FRAME_RATES, REPLAY_AUTO, REPLAY_LENGTHS};
use unisic_shell::binder::keys_shown;
use unisic_shell::{Action, Shell, autostart, binder, dialogs, hotkeys, migrate, tray};
use unisic_update::{Updater, stage::{Install, Kind as InstallKind}};

/// The panes' names and glyphs. The last one, Developer, only exists in a dev build: see `tabs`.
pub const TABS: [(&str, &str); 10] = [
    ("General", "line-sliders"),
    ("Capture", "line-camera"),
    ("Recording", "line-record"),
    ("Clips", "line-film"),
    ("Editor", "line-pencil"),
    ("After capture", "line-send"),
    ("Notifications", "line-bell"),
    ("Appearance", "line-palette"),
    ("Hotkeys", "line-keyboard"),
    ("Developer", "line-terminal"),
];

const PANES: [&[Group]; 10] = [GENERAL, CAPTURE, RECORDING, CLIPS, EDITOR, AFTER_CAPTURE, NOTIFICATIONS, APPEARANCE, HOTKEYS, DEVELOPER];

/// How many of TABS and PANES this build shows.
pub const fn tabs() -> usize {
    if dev::BUILD { TABS.len() } else { TABS.len() - 1 }
}

#[derive(Clone, Copy)]
enum Ctl {
    None,
    Switch(bool),
    // Lista, wybrana pozycja, szerokosc (UComboBox: 220 domyslnie).
    Combo(&'static [&'static str], usize, f32),
    // The Developer pane: a mark for what dev::capable says, the smoke test's buttons
    // and log, and the buttons of "Run a single action".
    Cap(&'static str),
    Smoke,
    DevActions,
    // App.backgroundRemover: the runtime and model lines, the last error, and the
    // download, cancel and delete buttons.
    Background,
    // App.updater under "Check now": its status line, and for a found version its line,
    // the buttons this install can use and the note on who updates it.
    Updates,
    // The version and build, a button that opens the release notes.
    Version,
    // UButton compact: tekst, ikona, wariant, najmniejsza szerokosc.
    Button(&'static str, &'static str, Variant, f32),
    // Rzad UIconButton 34x34.
    Icons(&'static [&'static str]),
    // USlider: polozenie 0..1, szerokosc.
    Slider(f32, f32),
    // UTextField: tekst, podpowiedz, szerokosc.
    Field(&'static str, &'static str, f32),
    // Dwie kontrolki obok siebie, odstep 6 px.
    Pair(&'static Ctl, &'static Ctl),
    // Bez karty: baner wsparcia (przycisk, ikona).
    Banner(&'static str, &'static str),
    // Bez karty: pole sciezki na cala szerokosc i przycisk 110 px (tekst, podpowiedz, przycisk).
    PathRow(&'static str, &'static str, &'static str),
    // Bez karty: etykieta i combo w jednym rzedzie.
    Labeled(&'static [&'static str], usize, f32),
    // Bez karty: objasnienie albo podpis pola (tekst w label, kolor).
    Note(Tint),
    // Pod karta: UShortcutList z HotkeyRow; skroty akcji trzyma unisic_shell. A bound row
    // is a clip hotkey, with the combo of its clip's length. A game controller's buttons for
    // the same action (unisic_shell::gamepad) are in the same list.
    Keys(Action),
    // A game controller is plugged in and this account cannot read it: not there otherwise.
    Pad,
    // Przelacznik opcji powloki (unisic_shell::Options), nie lokalny.
    Shell(ShellOpt),
    // Naglowek skrotow (opis, przycisk, uwaga) i karta skrotow pulpitu: rysuje je powloka.
    HotkeyHead,
    Binder,
    // Bez karty: ikona 18, etykieta i kontrolka w rzedzie 40 px, albo sama kontrolka.
    Bare(&'static Ctl),
    // WatermarkPreview: the stamp on a sample capture.
    Watermark,
    // A watermark's logo file (the setting of the row's Bind::Text): a button that asks for it.
    PickImage,
    // UAppAudioPicker: a chip for each application playing audio, under the row's text.
    AppAudio,
    // The editor's tools as chips under the row's text, each toggling its id in hiddenTools.
    Tools,
    // A hotkey's task preset (the row's Bind::Ids) and, beside it, the destination it
    // uploads to (this setting), which waits for a preset that uploads.
    Task(&'static str),
    // Like Note, in the danger colour.
    Warn,
    // ThemeController.customThemeErrors: the theme files that are not themes, each with
    // its reason, in the danger colour; nothing while there are none.
    Rejected,
    // UOverlayPreview: the capture overlay on a mock screen, in the mode the combo of
    // the next row picked (which saves nothing).
    OverlayPreview,
    // UNotifPreview: the capture card, whose buttons are hidden by a click and moved by a drag.
    NotifPreview,
    // ClipOsdPreview: the clip indicator and the status dot as the settings have them.
    ClipOsd,
    // Rzad ColorDot 26 px; zaznaczony indeks.
    Dots(&'static [u32], usize),
    // Bez karty: wiersze w kolumnie z podanym odstepem.
    Stack(&'static [Row], f32),
    // Bez karty: kafle ikon zasobnika 62 px (Default zaznaczony, potem TRAY_ICONS) i kafel "+".
    Tiles,
    // Bez karty: podglad menu zasobnika z TRAY_MENU.
    TrayMenu,
}

// What a row's control shows and changes: a setting, by the original's property name.
#[derive(Clone, Copy)]
enum Bind {
    // Nothing is kept: the control only remembers itself while the page lives.
    None,
    // Switch: a bool.
    Flag(&'static str),
    // Combo: the word stored for each option.
    Ids(&'static str, &'static [&'static str]),
    // Combo: the number each option starts with ("200 ms"); the nearest one is shown.
    Num(&'static str),
    // UValueCombo: the same presets, the value itself in the field, and a Custom entry.
    Value(&'static str),
    // Combo: the option's index.
    Index(&'static str),
    // Combo: the theme list, read from the themes folder.
    Theme,
    // Combo: "Use active destination" and the upload destinations, by name.
    Dest(&'static str),
    // Combo: "Default input" and the microphones pw-dump lists (microphoneSource).
    Mic,
    // Combo: "Default font" and the installed families; the default is stored empty.
    Font(&'static str),
    // Combo: "Off" clears the switch (first), any other option sets it and stores its word
    // (one of the ids, after "Off") in the second.
    Gated(&'static str, &'static str, &'static [&'static str]),
    // Switch: on while any of the flags is, and sets them all.
    Both(&'static [&'static str]),
    // Combo: the sound cues, the user's own files after the bundled ones; a file's name is its id.
    Sound(&'static str),
    // Slider over the setting's range; the number in the row's label follows it.
    Level(&'static str),
    // Field or path row: the text.
    Text(&'static str),
    // Colour dots: "#RRGGBB".
    Color(&'static str),
}

impl Bind {
    fn setting(self) -> Option<&'static str> {
        match self {
            Bind::None => None,
            Bind::Theme => Some("themeName"),
            Bind::Mic => Some("microphoneSource"),
            Bind::Dest(n) | Bind::Font(n) | Bind::Gated(_, n, _) => Some(n),
            Bind::Both(ns) => ns.first().copied(),
            Bind::Flag(n) | Bind::Ids(n, _) | Bind::Num(n) | Bind::Value(n) | Bind::Index(n) | Bind::Sound(n) => Some(n),
            Bind::Level(n) | Bind::Text(n) | Bind::Color(n) => Some(n),
        }
    }
}

// The color settings with a button for any other color after their dots.
fn more_colors(bind: Bind) -> Option<&'static str> {
    match bind {
        Bind::Color(n @ ("cursorHighlightColor" | "watermarkColor" | "clipStatusColor")) => Some(n),
        _ => None,
    }
}

fn flag(s: &Settings, name: &str) -> bool {
    s.get(name).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn int(s: &Settings, name: &str) -> i32 {
    s.get(name).and_then(|v| v.as_i64()).unwrap_or(0) as i32
}

fn text(s: &Settings, name: &str) -> String {
    s.get(name).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

// The range a slider runs over: the one the setting's setter clamps to.
fn range(name: &str) -> (i32, i32) {
    match DEFS.iter().find(|d| d.name == name).map(|d| &d.kind) {
        Some(&Kind::Int(_, lo, hi)) => (lo, hi),
        _ => (0, 100),
    }
}

// qsTr inside SettingsPage.qml, for a text the tables hold: they keep the source, which
// names rows and settings, and it is translated where it is drawn.
fn t(source: &'static str) -> &'static str {
    trc("SettingsPage", source)
}

// The source the original has for a label with a number: "Opacity: 75%" is "Opacity: %1%".
// `source` translated where the original's text has `theirs` for the port's `ours`: a
// command the original passes as %1.
fn moved(translate: impl Fn(&'static str) -> &'static str, source: &'static str, ours: &str, theirs: &str) -> std::borrow::Cow<'static, str> {
    if !source.contains(ours) {
        return translate(source).into();
    }
    match unisic_i18n::translation("SettingsPage", "", &source.replace(ours, theirs)) {
        Some(text) => text.replace(theirs, ours).into(),
        None => source.into(),
    }
}

fn numbered(label: &str) -> Option<String> {
    let at = label.find(|c: char| c.is_ascii_digit())?;
    Some(format!("{}%1{}", &label[..at], label[at..].trim_start_matches(|c: char| c.is_ascii_digit())))
}

// `label` with its number replaced by `v`: "Opacity: 75%" shows the slider's value.
fn with_value(label: &str, v: i32) -> String {
    let Some(source) = numbered(label) else { return label.to_owned() };
    arg(unisic_i18n::translation("SettingsPage", "", &source).unwrap_or(&source), &[&v])
}

// A comma list with `id` taken out, or put in when it was not there.
fn toggled(list: &str, id: &str) -> String {
    let mut ids: Vec<&str> = list.split(',').filter(|s| !s.is_empty()).collect();
    match ids.iter().position(|i| *i == id) {
        Some(at) => drop(ids.remove(at)),
        None => ids.push(id),
    }
    ids.join(",")
}

fn listed(list: &str, id: &str) -> bool {
    list.split(',').any(|i| i == id)
}

// Whether a row applies, as its `available:` in QML: conditions joined by commas,
// each a setting that must be on (a bool) or filled in (a text), "!name" for the
// opposite, "name=word" for a text that must be that word ("name!=word": must not), "a|b" for either.
fn holds(cond: &str, s: &Settings) -> bool {
    cond.split(',').filter(|c| !c.is_empty()).all(|c| {
        if c.contains('|') {
            return c.split('|').any(|c| holds(c, s));
        }
        if let Some((name, word)) = c.split_once("!=") {
            return text(s, name) != word;
        }
        if let Some((name, word)) = c.split_once('=') {
            return text(s, name) == word;
        }
        let name = c.trim_start_matches('!');
        let on = match name.strip_prefix('?') {
            Some(what) => probe(what, s),
            None => flag(s, name) || !text(s, name).trim().is_empty(),
        };
        on != c.starts_with('!')
    })
}

// Whether a greyed row shows its hint: one that needs a capability and a setting tells
// only why the capability is missing.
fn warns(needs: &str, hint: &str, s: &Settings) -> bool {
    let cap_off = needs.split(',').any(|c| c.contains('?') && !holds(c, s));
    !hint.is_empty() && (cap_off || !needs.contains('?'))
}

thread_local! {
    // The last watch folder looked at: a hung network share must not block every frame.
    static WATCHED: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
}

fn is_folder(path: &str) -> bool {
    WATCHED.with_borrow_mut(|seen| match seen {
        Some((was, is)) if was == path => *is,
        _ => seen.insert((path.to_owned(), Path::new(path).is_dir())).1,
    })
}

// What the computer can do, for a condition word that starts with "?". Asked once:
// the answers do not change while the app runs, and two of them open devices or the bus.
// The watch folder is asked again when the setting changes or the page opens.
fn probe(what: &str, s: &Settings) -> bool {
    static INPUT: OnceLock<bool> = OnceLock::new();
    static PACKS: OnceLock<bool> = OnceLock::new();
    static TESSERACT: OnceLock<bool> = OnceLock::new();
    static WINDOWS: OnceLock<bool> = OnceLock::new();
    static CONTROLS: OnceLock<bool> = OnceLock::new();
    static CURSOR: OnceLock<bool> = OnceLock::new();
    #[cfg(target_os = "linux")]
    static CURSOR_DATA: OnceLock<bool> = OnceLock::new();
    match what {
        // App.watchFolderActive, as far as the row tells: no folder asked for, or a real one.
        "watch-folder" => s.watch_folder().trim().is_empty() || is_folder(s.watch_folder().trim()),
        "ocr-tesseract" => ocr_engine(s) == "tesseract",
        // A test sees the page as on a computer that can do everything.
        _ if cfg!(test) => true,
        "input" => *INPUT.get_or_init(dialogs::input_readable),
        "tesseract" => *TESSERACT.get_or_init(unisic_ocr::tesseract::installed),
        "tesseract-packs" => *PACKS.get_or_init(|| !unisic_ocr::tesseract::detected_languages().is_empty()),
        "mic-monitor" => cfg!(windows) || audio::on_path("ffmpeg"),
        "window-source" => cfg!(any(windows, target_os = "macos")) || *WINDOWS.get_or_init(dialogs::screencast_portal),
        "glass" => unisic_kit::chrome::glass_supported(),
        "recording" => cfg!(any(windows, target_os = "macos")) || dialogs::x11_session() || *WINDOWS.get_or_init(dialogs::screencast_portal),
        // App.capScreenshotCursor; a dev build keeps the switch on anyway.
        "cursor" => *CURSOR.get_or_init(|| unisic_capture::next_backend().1),
        // App.capCursorMetadata, asked once as the original's CONSTANT property.
        #[cfg(target_os = "linux")]
        "cursor-metadata" => *CURSOR_DATA.get_or_init(unisic_record::portal::cursor_metadata),
        // The Windows grabber takes the pointer apart from the picture, as the X11 one does.
        #[cfg(windows)]
        "cursor-metadata" => true,
        "dev" => dev::BUILD,
        // App.buildNumber !== "dev", and !App.updater.updatesManagedExternally.
        "release" => !install().dev,
        "own-updates" => !install().external(),
        // App.capCustomNotification: Unisic can draw the card itself.
        "custom-card" => dev::capable("custom-card"),
        // App.capNativeNotification || App.capCustomNotification.
        "notifier" => dev::capable("notifications") || probe("custom-card", s),
        // App.capDoNotDisturb (NotificationInhibitor::supportedDesktop).
        "dnd" => unisic_shell::notify::can_hold(),
        // GNOME Wayland (Mutter) hides window geometry from apps without a Shell extension.
        "window-detect" => !gnome_wayland(),
        // Inner window controls: EnumChildWindows on Windows, AT-SPI2 on Linux when enabled.
        "controls-detect" => *CONTROLS.get_or_init(unisic_capture::controls_available),
        // A build whose UNISIC_DISCORD_CLIENT_ID was not "".
        "discord" => unisic_shell::discord::available(),
        // A Linux compositor and Windows draw a title bar on request; macOS windows have
        // the app's header under the system's window buttons whatever the setting says.
        "decorations" => cfg!(any(target_os = "linux", windows)),
        "macos" => cfg!(target_os = "macos"),
        _ => false,
    }
}

// GNOME Wayland (Mutter) hides window geometry from apps without a GNOME Shell extension.
fn gnome_wayland() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_lowercase().contains("gnome"))
}

// What this copy is and who updates it; it does not change while the app runs.
fn install() -> &'static Install {
    static INSTALL: OnceLock<Install> = OnceLock::new();
    INSTALL.get_or_init(Install::detect)
}

const STORE_HINT: &str = "Microsoft Store installs are updated by the Store - Unisic does not check on its own.";
const CONTROLS_ATSPI_HINT: &str = "Accessibility (AT-SPI2) is off. Enable it in System Settings → Accessibility or run: gsettings set org.gnome.desktop.interface toolkit-accessibility true, then restart apps. Note: this lets other apps in your session read UI text and may slightly slow down browsers/Electron apps.";
const CONTROLS_MACOS_HINT: &str = "Detecting controls inside windows is not yet supported on macOS.";
const DETECT_CONTROLS: &[&str] = &["Off", "Automatic", "System", "Visual"];
const DETECT_CONTROLS_IDS: &[&str] = &["off", "auto", "system", "visual"];

// A greyed row's reason. SettingsPage.qml's externalUpdateHint goes before the row's own
// on every row an outside updater turns off.
fn hint(r: &Row, install: &Install) -> &'static str {
    if !r.needs.contains("?own-updates") || !install.external() {
        r.hint
    } else if install.kind == InstallKind::Aur {
        "This copy came from the AUR - your AUR helper updates it, so Unisic does not check on its own."
    } else if install.kind == InstallKind::Store {
        STORE_HINT
    } else {
        "Flatpak installs are updated by Flatpak - Unisic does not check on its own."
    }
}

// Under a found version: who updates this install, where it cannot replace itself.
fn update_note(install: &Install) -> &'static str {
    if install.can_self_update() {
        ""
    } else if install.dev {
        tr("Self-update is disabled in dev builds.")
    } else {
        match install.kind {
            InstallKind::Flatpak => tr("Flatpak keeps this install up to date - run \"flatpak update\" or let your software center do it."),
            InstallKind::Aur => tr("Your AUR helper keeps this install up to date - run \"paru -Syu\", \"yay -Syu\" or whichever helper you use."),
            InstallKind::Store => tr(STORE_HINT),
            InstallKind::AppImage => tr("The AppImage location is read-only - it can't update itself from here."),
            InstallKind::System => tr("This copy's folder is read-only - it can't update itself from here."),
        }
    }
}

// The buttons under a found version, by their text, each with whether it can be pressed.
fn update_buttons(up: &Updater) -> Vec<(String, bool)> {
    if up.restart_pending {
        return vec![("Restart now".into(), true)];
    }
    let mut out = vec![];
    if up.install.can_self_update() {
        let text = if up.downloading { arg(tr("Downloading… %1%"), &[&(up.progress * 100.).round()]) } else { "Update now".into() };
        out.push((text, !up.busy()));
    }
    out
}

// OcrEngine::detectedLanguages is not empty: a language pack in one of the tessdata
// folders, where osd and equ are not languages.
// App.ocrEffectiveEngine: what the OCR rows show and steer, not just what was picked.
fn ocr_engine(s: &Settings) -> &'static str {
    unisic_ocr::effective_engine(&s.ocr_engine())
}

// AudioCapture::monitorArgs: the microphone to the default output, with small buffers
// on both sides to keep the echo short.
#[cfg(not(windows))]
fn monitor_args(device: &str, volume: i32) -> Vec<String> {
    let device = if device.trim().is_empty() { "default" } else { device.trim() };
    let gain = format!("volume={:.2}", f64::from(volume) / 100.);
    ["-hide_banner", "-nostdin", "-loglevel", "error", "-fflags", "nobuffer", "-f", "pulse", "-fragment_size", "1920", "-name", "Unisic", "-i", device, "-af", &gain, "-f", "pulse", "-buffer_duration", "40", "-name", "Unisic", "Microphone monitor"]
        .map(str::to_owned)
        .to_vec()
}

// OcrEngines::available, the default first.
// One engine hides the choice: Windows and the Flatpak ship PaddleOCR, macOS has Vision (effective_engine).
pub const OCR_ENGINES: &[&str] = if cfg!(any(windows, target_os = "macos")) { &["paddle"] } else { &["paddle", "tesseract"] };
const PADDLE_MISSING: &str = "PaddleOCR cannot run: ONNX Runtime or its model is missing. Tesseract reads the text instead.";
const INPUT_GROUP: &str = "sudo usermod -aG input $USER";
const CLICKS_BLOCKED: &str = "Reading mouse clicks needs access to input devices. Run “sudo usermod -aG input $USER”, then log out and back in.";
pub const KEYS_BLOCKED: &str = "Reading key presses needs access to input devices. Run “sudo usermod -aG input $USER”, then log out and back in.";
pub use unisic_shell::gamepad::INPUT_FIX;
const OCR_GROUP: &str = "Text recognition (OCR)";
// Texts that differ by system, [elsewhere, Windows]; the test reads both.
const DND_OFF: [&str; 2] = ["This desktop does not let apps pause its notifications.", "Unavailable: this Windows does not expose the Focus Assist setting it needs."];
const WINDOW_VIDEO: [&str; 2] = ["Hotkey: start or stop a video of the window you pick.", "Hotkey: start or stop a video of the window in front."];

const fn os(texts: [&'static str; 2]) -> &'static str {
    if cfg!(windows) { texts[1] } else { texts[0] }
}

// The input devices row's line: which cannot be read, and what opens them.
fn pad_blocked(cx: &gpui::App) -> Option<String> {
    let names = cx.try_global::<Shell>()?.gamepad.blocked()?;
    Some(arg(trc("SettingsPage", "Cannot read %1: this account has no access to input devices. Run “%2”, then log out and back in."), &[&names, &INPUT_FIX]))
}

#[derive(Clone, Copy)]
enum ShellOpt {
    CloseToTray,
    Autostart,
}

#[derive(Clone, Copy)]
struct Row {
    icon: &'static str,
    label: &'static str,
    help: &'static str,
    // Jest helpDetail: plakietka "?" przy etykiecie.
    more: bool,
    // available: false, wyszarzone etykieta i kontrolka.
    dim: bool,
    // Powod niedostepnosci, czerwony zamiast help.
    hint: &'static str,
    // Stopka karty pod etykieta i kontrolka (tekst objasnienia).
    ctl: Ctl,
    bind: Bind,
    // The row applies only while this holds (see `holds`); otherwise it is dimmed.
    needs: &'static str,
    // The control reacts only while this holds; it is drawn the same either way.
    live: &'static str,
    // `visible:` in QML: the row is not there at all unless this holds.
    shown: &'static str,
    // Under the pane's closed "Advanced" section, as an HTML <details>, until it is opened.
    adv: bool,
}

struct Group {
    title: &'static str,
    rows: &'static [Row],
}

const fn row(icon: &'static str, label: &'static str, help: &'static str, ctl: Ctl) -> Row {
    Row { icon, label, help, more: false, dim: false, hint: "", ctl, bind: Bind::None, needs: "", live: "", shown: "", adv: false }
}

// A hotkey row, under the name the action has everywhere.
const fn chord(icon: &'static str, action: Action, help: &'static str) -> Row {
    row(icon, action.name(), help, Ctl::Keys(action))
}

const fn note(text: &'static str) -> Row {
    row("", text, "", Ctl::Note(TEXT_TERTIARY))
}

// A line in the danger colour, there only while something is wrong.
const fn warning(text: &'static str, shown: &'static str) -> Row {
    row("", text, "", Ctl::Warn).shown(shown)
}

impl Row {
    const fn more(mut self) -> Self {
        self.more = true;
        self
    }
    // Why the row does not apply, shown in red while it does not.
    const fn hint(mut self, hint: &'static str) -> Self {
        self.hint = hint;
        self
    }
    const fn set(mut self, bind: Bind) -> Self {
        self.bind = bind;
        self
    }
    const fn needs(mut self, cond: &'static str) -> Self {
        self.needs = cond;
        self
    }
    const fn shown(mut self, cond: &'static str) -> Self {
        self.shown = cond;
        self
    }
    const fn live(mut self, cond: &'static str) -> Self {
        self.live = cond;
        self
    }
    const fn adv(mut self) -> Self {
        self.adv = true;
        self
    }
}

/// Instant replay is buffering (App.instantReplayActive). page-record depends on this
/// crate, so it keeps this up to date instead of being asked.
pub struct ReplayActive(pub bool);

impl Global for ReplayActive {}

fn replay_active(cx: &App) -> bool {
    cx.try_global::<ReplayActive>().is_some_and(|r| r.0)
}

/// A screenshot was counted into unisic.stats: an open Settings page reads it again, as
/// the original's group does when the history grows.
pub fn stats_changed(cx: &mut App) {
    cx.set_global(StatsChanged);
}

struct StatsChanged;

impl Global for StatsChanged {}

// The Statistics row's help.
fn stats_text(c: &unisic_history::stats::Counts) -> String {
    match c.readable {
        true => arg(tr("%1 today, %2 this month, %3 this year, %4 in all."), &[&c.today, &c.month, &c.year, &c.total]),
        false => tr("The statistics file could not be read. The next screenshot starts a new count and keeps the old file beside it.").into(),
    }
}

pub struct SettingsPage {
    tab: usize,
    // Kazdy panel trzyma swoje przewiniecie, jak Loader trzymany przy zyciu w QML.
    scroll: [ScrollHandle; 10],
    smoke_scroll: ScrollHandle,
    // Grupa kliknieta w liscie, dopoki panel stoi tam, gdzie ja przewinal.
    pick: Option<(usize, f32)>,
    // Przelaczniki odwrocone wzgledem domyslnych (te bez ustawienia).
    flipped: HashSet<usize>,
    // Pozycje combo wybrane zamiast domyslnych (te bez ustawienia).
    picked: HashMap<usize, usize>,
    // The theme list: ids, and the names as the combo wants them.
    themes: (Vec<String>, &'static [&'static str]),
    // The theme files that are not themes, and the read of the folder both are from.
    rejected: Vec<String>,
    theme_files: usize,
    query: String,
    // Counts the searches done: a new search field, so an empty one, after each jump.
    searches: usize,
    // The row a search result led to; its frame and label are tinted for a moment.
    found: Option<usize>,
    // Set by a jump: the found row scrolls the pane to itself when it is next laid out.
    reveal: Cell<bool>,
    // What the last import or export did.
    notice: Option<(String, bool)>,
    // The file name template's text, kept here so the variable bar can type into it.
    template: Entity<TextInput>,
    notif_preview: Entity<notif::NotifPreview>,
    // UColorPopup, while it is open.
    picker: Option<Picker>,
    // The theme maker, while it is open.
    maker: Option<Maker>,
    // The theme a unisic://theme link asks to install, until Install or Cancel.
    link: Option<Link>,
    // helpDialog: the title and the text of the row whose "?" was pressed.
    help: Option<(SharedString, SharedString)>,
    // The open help dialog's keyboard: Escape closes it, Tab stays in it.
    help_focus: gpui::FocusHandle,
    // bgDeleteConfirm is open.
    bg_delete: bool,
    // A redraw is due while the background removal download runs.
    bg_tick: std::cell::Cell<bool>,
    // UNISIC_HOTKEY_RECORD waits for the first frame.
    dev_record: bool,
    // The watermark preview as last painted, with the settings it was painted from.
    stamp: RefCell<Option<(String, Arc<RenderImage>)>>,
    // The logo that preview stamps, decoded.
    logo: RefCell<watermark::LogoCache>,
    // The picture picked as the tray icon, while it loads; the next pick drops it.
    tray_pick: Task<()>,
    // Per pane: its "Advanced" section is open.
    advanced: [bool; 10],
    // The microphones: ids ("" is the default input), and the labels as the combo wants them.
    mics: (Vec<String>, &'static [&'static str]),
    // The upload destinations: names ("" is the active one), and the labels for the combo.
    dests: (Vec<String>, &'static [&'static str]),
    // Imports so far: the text fields are made again after each.
    imports: usize,
    // The sound cues: ids ("off", the bundled ones, the user's files), and the combo's labels.
    sounds: (Vec<String>, &'static [&'static str]),
    // MicMonitor: the microphone playing back, with the tab, the device and the volume
    // it was started for.
    monitor: Option<(Playback, usize, String, i32)>,
    // The watch over it; dropped with the next one's start.
    monitor_watch: Task<()>,
    // Why the last playback ended, when it did on its own.
    monitor_error: String,
    // The applications seen playing audio while the Recording pane is open.
    apps: Vec<audio::App>,
    // Asks for them (watch_apps); kept only while the pane is open.
    apps_poll: Option<gpui::Task<()>>,
    // App.vaapiAvailable and App.nvencAvailable, off until the probe answers.
    /// The encoders of ENCODER that encode here.
    encoders: [bool; ENCODER_IDS.len()],
    // App.captureStats: the Statistics row's text and the file it is from, once read.
    stats: Option<(SharedString, std::path::PathBuf)>,
}

// The folder an empty path field stands for, named in its placeholder.
fn path_placeholder(bind: Bind, fixed: &'static str, s: &Settings) -> SharedString {
    let clips = || if s.clip_save_directory().trim().is_empty() { s.video_save_directory() } else { s.clip_save_directory() };
    match bind.setting() {
        Some("clipSaveDirectory") => arg(tr("Same as recordings: %1"), &[&s.video_save_directory()]).into(),
        Some("clipSessionDirectory") => arg(tr("Same as clips: %1"), &[&clips()]).into(),
        _ => t(fixed).into(),
    }
}

// ~/.config/unisic/tray-icons: what the user drops here shows up among the tiles.
fn tray_icons_dir() -> std::path::PathBuf {
    unisic_settings::config_dir().join("tray-icons")
}

// The pictures in the icons folder, by name.
// shortcut: read on every paint of the Appearance pane instead of watched; a folder of
// thousands of files would want the original's file watcher.
fn tray_icon_presets() -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(tray_icons_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| TRAY_ICON_TYPES.contains(&e.to_lowercase().as_str())))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    out.sort_by_key(|p| p.to_lowercase());
    out
}

// SettingsPage.iconLabel: the file's name without its extension.
fn icon_label(path: &str) -> String {
    let name = path.rsplit(std::path::is_separator).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if TRAY_ICON_TYPES.contains(&ext.to_lowercase().as_str()) => stem.to_owned(),
        _ => name.to_owned(),
    }
}

// The picture at `path` put into `dir` under a name that overwrites nothing: where it
// is now, and whether it was copied (one already in `dir` is not).
fn added_tray_icon(path: &Path, dir: &Path) -> Result<(String, bool), String> {
    if watermark::load_logo(path).is_none() {
        return Err(tr("Could not load that image as an icon").into());
    }
    let failed = || arg(tr("Could not copy the icon into %1"), &[&dir.display()]);
    std::fs::create_dir_all(dir).map_err(|_| failed())?;
    let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
    if path.parent().is_some_and(|p| same(p, dir)) {
        return Ok((path.to_string_lossy().into_owned(), false));
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut dest = dir.join(format!("{stem}{ext}"));
    let mut n = 1;
    while dest.exists() {
        dest = dir.join(format!("{stem}-{n}{ext}"));
        n += 1;
    }
    std::fs::copy(path, &dest).map_err(|_| failed())?;
    Ok((dest.to_string_lossy().into_owned(), true))
}

// App.uploads.destinations, by name. A test keeps off the user's servers file, which
// opening the list may write its built-in servers into.
fn destination_names() -> Vec<String> {
    if cfg!(test) {
        return vec!["Imgur".into()];
    }
    unisic_upload::Uploads::open_default().map(|u| u.names()).unwrap_or_default()
}

// The microphones, and the stored one when it is not among them: the recorder still
// opens it, so the combo must not read "Default input". `mark` ends its label.
fn mic_list(mut mics: Vec<(String, String)>, stored: &str, mark: &str) -> (Vec<String>, &'static [&'static str]) {
    if !matches!(stored.trim(), "" | "default") && !mics.iter().any(|(id, _)| id == stored) {
        mics.push((stored.to_owned(), format!("{stored}{mark}")));
    }
    name_list("Default input", mics)
}

// " (unavailable)" in the interface's language, cut from an encoder's row: NVIDIA is the
// same word in every one.
fn unavailable_mark() -> &'static str {
    t("NVIDIA (unavailable)").strip_prefix("NVIDIA").unwrap_or_default()
}

// A notification cue is seconds long; a file past this is a mistake and is refused.
const MAX_CUE_BYTES: u64 = 20 * 1024 * 1024;

fn add_cue(path: &Path) -> Result<String, String> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_CUE_BYTES) {
        return Err(tr("Could not copy the sound file").into());
    }
    unisic_shell::sound::add(path)
}

fn dest_list() -> (Vec<String>, &'static [&'static str]) {
    name_list("Use active destination", destination_names().into_iter().map(|n| (n.clone(), n)))
}

// SettingsPage's labelFor: a bundled cue by its name, the user's by the file's.
fn sound_list() -> (Vec<String>, &'static [&'static str]) {
    let ids = unisic_shell::sound::ids();
    // shortcut: leaked on every read, as name_list does: once per page and per sound added.
    let own = ids.iter().skip(SOUND.len()).map(|id| &*id.clone().leak());
    let labels = SOUND.iter().copied().chain(own).collect::<Vec<_>>().leak();
    (ids, labels)
}

// A combo's list that starts with `first`, which stands for no choice (an empty id).
fn name_list(first: &'static str, rest: impl IntoIterator<Item = (String, String)>) -> (Vec<String>, &'static [&'static str]) {
    let (mut ids, mut names) = (vec![String::new()], vec![first]);
    for (id, label) in rest {
        ids.push(id);
        // shortcut: leaked on every Refresh, since the kit's combo wants static labels;
        // give the combo owned labels if a list is ever refreshed without a click.
        names.push(&*label.leak());
    }
    (ids, names.leak())
}

// shortcut: the names are leaked, a few hundred bytes per call; it runs once per page
// and once per change in the themes folder. Give the combo owned options if that ever adds up.
fn theme_list() -> (Vec<String>, &'static [&'static str]) {
    let (ids, names): (Vec<String>, Vec<&'static str>) =
        themes::list().into_iter().map(|(id, name)| (id, &*name.leak())).unzip();
    (ids, names.leak())
}

// Every row a search can find: tab, group, row key and label. A row or group not drawn
// is not listed either, so no result jumps to nothing (SettingsPage.qml's collectRows).
fn search(query: &str, cx: &gpui::App) -> Vec<(usize, usize, usize, &'static str)> {
    let q = query.to_lowercase();
    let s = settings::get(cx);
    let mut out = vec![];
    for (t, pane) in PANES.iter().enumerate().take(tabs()) {
        for (g, grp) in pane.iter().enumerate().filter(|(_, grp)| shown(grp, cx)) {
            for (i, r) in group_rows(grp, keys_shown(cx), pad_blocked(cx).is_some()).filter(|(_, r)| holds(r.shown, s)) {
                let card = !matches!(
                    r.ctl,
                    Ctl::Note(_) | Ctl::Banner(..) | Ctl::NotifPreview | Ctl::ClipOsd | Ctl::Watermark | Ctl::Labeled(..) | Ctl::Stack(..)
                );
                let label = crate::t(r.label);
                if card && !label.is_empty() && label.to_lowercase().contains(&q) {
                    out.push((t, g, key(t, g, i), label));
                }
            }
        }
    }
    out
}

/// The Current version row's text: a click, or Tab then Space or Enter, shows the release
/// notes and marks them seen.
fn version_button(key: usize) -> unisic_kit::anim::Animated<Stateful<Div>> {
    div()
        .id(("value", key))
        .h(px(44.))
        .flex()
        .items_center()
        .text_size(px(FONT_M))
        .text_color(TEXT_SECONDARY)
        .role(gpui::Role::Button)
        .aria_label(tr("Open the release notes"))
        .hover_fade(|d| d.text_color(rgb(ACCENT)))
        .tab_stop(0., RADIUS_S)
        .cursor_pointer()
        .on_click(|_, _, cx| unisic_shell::notes::open(cx))
        .child(format!("v{} · {}", env!("CARGO_PKG_VERSION"), unisic_shell::notes::build()))
}

/// Where the last frame put the controls a check named; set only while that check runs.
#[derive(Clone, Default)]
struct Spots(std::rc::Rc<RefCell<HashMap<String, Bounds<Pixels>>>>);

impl gpui::Global for Spots {}

// Tags a control for the tests, which find it by name to press it, and in a dev build
// for the Developer pane's checks, which ask where it is through `Spots`.
fn mark(d: Div, name: String) -> Div {
    #[cfg(test)]
    let d = {
        let name = name.clone();
        d.debug_selector(move || name)
    };
    if !dev::BUILD {
        return d;
    }
    d.on_children_prepainted(move |bounds, _, cx| {
        let Some(spots) = cx.try_global::<Spots>() else { return };
        if let (Some(spot), Some(first)) = (spots.0.borrow_mut().get_mut(&name), bounds.first()) {
            *spot = bounds[1..].iter().fold(*first, |all, b| all.union(b));
        }
    })
}

impl SettingsPage {
    /// A row's help is up, so the window's drop and Ctrl+V stand down (SettingsPage.qml's modalOpen).
    pub fn modal_open(&self) -> bool {
        self.help.is_some()
    }

    /// The pane shown and the words in the search.
    pub fn at(&self) -> (&'static str, &str) {
        (TABS[self.tab].0, &self.query)
    }

    pub fn new(cx: &mut Context<Self>) -> Self {
        // UNISIC_PANE=general|capture|..|after-capture|..|hotkeys picks the first pane;
        // "hotkeys:end" opens it scrolled to its end and "capture:7" at its eighth card,
        // for a screenshot of what is down there.
        let pane = std::env::var("UNISIC_PANE").unwrap_or_default();
        let (name, end) = pane.strip_suffix(":end").map_or((pane.as_str(), false), |name| (name, true));
        let tab = TABS[..tabs()].iter().position(|(label, _)| label.to_lowercase().replace(' ', "-") == name).unwrap_or(0);
        let scroll: [ScrollHandle; 10] = Default::default();
        if end {
            scroll[tab].scroll_to_bottom();
        }
        let (name, card) = name.split_once(':').map_or((name, None), |(name, card)| (name, card.parse().ok()));
        let tab = if card.is_some() { TABS[..tabs()].iter().position(|(label, _)| label.to_lowercase().replace(' ', "-") == name).unwrap_or(0) } else { tab };
        if let Some(card) = card {
            scroll[tab].scroll_to_top_of_item(card);
        }
        // A folder made or a tool installed since the page was last open is seen.
        WATCHED.take();
        audio::forget_tools();
        let mut page = Self {
            tab,
            scroll,
            smoke_scroll: ScrollHandle::new(),
            pick: None,
            flipped: HashSet::new(),
            picked: HashMap::new(),
            themes: theme_list(),
            rejected: themes::rejected(),
            theme_files: settings::theme_files(cx),
            query: String::new(),
            searches: 0,
            found: None,
            reveal: Cell::new(false),
            notice: None,
            help: None,
            help_focus: cx.focus_handle(),
            bg_delete: false,
            bg_tick: Default::default(),
            picker: None,
            maker: None,
            link: None,
            template: cx.new(|cx| TextInput::new(&"filename-template".into(), &settings::get(cx).filename_template(), cx)),
            notif_preview: cx.new(|_| notif::NotifPreview::new(previews::CARD)),
            dev_record: true,
            stamp: Default::default(),
            logo: Default::default(),
            tray_pick: Task::ready(()),
            advanced: [false; 10],
            // Unmarked until the microphones have been listed.
            mics: mic_list(vec![], &settings::get(cx).microphone_source(), ""),
            sounds: sound_list(),
            dests: dest_list(),
            imports: 0,
            apps: vec![],
            apps_poll: None,
            monitor: None,
            monitor_watch: Task::ready(()),
            monitor_error: String::new(),
            encoders: std::array::from_fn(|ix| ix < 2),
            stats: None,
        };
        page.read_stats(cx);
        cx.observe_global::<StatsChanged>(Self::read_stats).detach();
        // The page going with the maker open: the preview must not outlive it.
        cx.on_release(|this: &mut Self, cx| {
            if this.maker.is_some() {
                settings::reload_theme(cx);
            }
        })
        .detach();
        cx.observe_global::<ReplayActive>(|_, cx| cx.notify()).detach();
        // Loaded once on open, so the combo is ready before its pane is visited.
        page.refresh_mics(cx);
        page.probe_encoders(cx);
        page.open_at(cx);
        cx.observe_global::<SettingsAt>(Self::open_at).detach();
        page.open_link(cx);
        cx.observe_global::<ThemeLink>(Self::open_link).detach();
        page
    }

    // One small file (under 100 KB after ten years), read off the UI thread.
    fn read_stats(&mut self, cx: &mut Context<Self>) {
        // A test stays off the user's own file.
        if cfg!(test) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_spawn(async {
                    let path = unisic_history::stats::file_path().ok()?;
                    Some((stats_text(&unisic_history::stats::read(&path, jiff::Zoned::now().date())).into(), path))
                })
                .await;
            _ = this.update(cx, |this, cx| {
                this.stats = read;
                cx.notify();
            });
        })
        .detach();
    }

    // Main.qml openSettingsAt, from a "set one" or a Manage link: a pane, one row of it, or
    // a search.
    fn open_at(&mut self, cx: &mut Context<Self>) {
        let Some((tab, query)) = cx.try_global::<SettingsAt>().and_then(|at| at.0.clone()) else { return };
        cx.set_global(SettingsAt(None));
        self.query = query.to_string();
        if let Some(tab) = TABS[..tabs()].iter().position(|(label, _)| *label == tab) {
            let row = |grp: &Group| grp.rows.iter().position(|r| !r.label.is_empty() && r.label == query.as_ref());
            if let Some(key) = PANES[tab].iter().enumerate().find_map(|(g, grp)| row(grp).map(|i| key(tab, g, i))) {
                return self.jump(tab, key, cx);
            }
            self.tab = tab;
            self.query.clear();
        }
        self.pick = None;
        self.searches += 1;
        cx.notify();
    }

    // App.requestAudioInputDevices: pw-dump can stall, so it runs off the main thread.
    fn refresh_mics(&mut self, cx: &mut Context<Self>) {
        if !audio::input_list_available() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let mics = cx.background_spawn(async { audio::microphones() }).await;
            this.update(cx, |this, cx| {
                this.mics = mic_list(mics, &settings::get(cx).microphone_source(), unavailable_mark());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // AppContext's encoder probe, off the main thread: each hardware encoder encodes three
    // frames once per run, and ffmpeg can take seconds to start on a cold disk.
    fn probe_encoders(&mut self, cx: &mut Context<Self>) {
        // A test sees the page as on a computer that can do everything.
        if cfg!(test) {
            self.encoders = [true; ENCODER_IDS.len()];
            return;
        }
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async { std::array::from_fn(|ix| ix < 2 || unisic_record::ffmpeg::hw_works(ENCODER_IDS[ix])) }).await;
            this.update(cx, |this, cx| {
                this.encoders = found;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // MicMonitor::start, and the watch over it: the playback stops when the pane is left
    // or a search starts, starts again for another microphone or volume, and says why
    // when ffmpeg ends on its own.
    fn monitor_start(&mut self, cx: &mut Context<Self>) {
        let s = settings::get(cx);
        let (device, volume) = (s.microphone_source(), s.clip_microphone_volume());
        self.monitor_error.clear();
        match playback_start(&device, volume) {
            Ok(playback) => self.monitor = Some((playback, self.tab, device, volume)),
            Err(e) => self.monitor_error = e,
        }
        cx.notify();
        // Replacing the handle cancels the watch before it, which a quick Stop and Listen
        // would otherwise leave running beside this one.
        self.monitor_watch = cx.spawn(async move |this, cx| {
            loop {
                // MicMonitor's restart timer: a dragged volume slider starts ffmpeg once.
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let go_on = this.update(cx, |this, cx| {
                    let s = settings::get(cx);
                    let now = (s.microphone_source(), s.clip_microphone_volume());
                    let Some((playback, tab, device, volume)) = &mut this.monitor else { return false };
                    if *tab != this.tab || !this.query.is_empty() {
                        this.monitor_stop(cx);
                    } else if (&now.0, now.1) != (&*device, *volume) {
                        this.monitor_stop(cx);
                        this.monitor_start(cx);
                    } else if let Some(said) = playback_ended(playback) {
                        this.monitor_error = monitor_failure(&said);
                        this.monitor = None;
                        cx.notify();
                    } else {
                        return true;
                    }
                    false
                });
                if !go_on.unwrap_or(false) {
                    return;
                }
            }
        });
    }

    fn monitor_stop(&mut self, cx: &mut Context<Self>) {
        if let Some((playback, ..)) = self.monitor.take() {
            playback_stop(playback);
            cx.notify();
        }
    }

    // UAppAudioPicker's timer: every three seconds while the Recording pane is the open
    // one, at once when it opens, and the list forgotten when it is left. The pane's render
    // starts and ends it, so no other pane wakes for it.
    fn watch_apps(&mut self, window: &Window, cx: &mut Context<Self>) {
        let open = TABS[self.tab].0 == "Recording" && audio::application_list_available();
        if !open {
            if self.apps_poll.take().is_some() {
                self.apps.clear();
            }
        } else if self.apps_poll.is_none() {
            self.apps_poll = Some(poll_while_visible(Duration::from_secs(3), window, cx, async |this, cx| {
                let live = cx.background_spawn(async { audio::playing() }).await;
                this.update(cx, |this, cx| {
                    let before = this.apps.clone();
                    audio::merge(&mut this.apps, live);
                    if this.apps != before {
                        cx.notify();
                    }
                })
                .is_ok()
            }));
        }
    }

    // The chips of "Application audio only": the applications seen, then the ticked
    // ones that are not running, so a remembered choice can still be unticked.
    fn app_audio(&self, key: usize, cx: &mut Context<Self>) -> Div {
        let can = audio::application_list_available();
        let selected = settings::get(cx).record_app_audio_apps();
        let mut entries = self.apps.clone();
        for id in &selected {
            if !entries.iter().any(|e| e.id == *id) {
                entries.push(audio::App { id: id.clone(), label: id.clone(), streams: 0 });
            }
        }
        if entries.is_empty() {
            return small_text(
                if can { tr("No application is playing audio. Start playback and it appears here.") } else { audio::application_list_missing() },
                TEXT_TERTIARY.rgba(),
            );
        }
        div().w_full().flex().flex_wrap().gap(px(SPACING_S)).children(entries.into_iter().enumerate().map(|(i, app)| {
            let checked = selected.contains(&app.id);
            let text = if app.streams > 1 { arg(tr("%1 (%2 streams)"), &[&app.label, &app.streams]) } else { app.label.clone() };
            // Not playing audio right now.
            let chip = chip(("app-audio", key * 1000 + i), text, checked).when(app.streams == 0, |d| d.opacity(0.6));
            if !can {
                return disabled(chip, 0.5).into_any_element();
            }
            let id = app.id;
            chip.on_click(move |_, _, cx| {
                    settings::update(cx, |s| {
                        let mut apps = s.record_app_audio_apps();
                        match apps.iter().position(|a| *a == id) {
                            Some(at) => drop(apps.remove(at)),
                            None => apps.push(id.clone()),
                        }
                        s.set_record_app_audio_apps(apps)
                    });
                })
                .into_any_element()
        }))
    }



    // App.exportSettingsDialog: ask where, then write.
    // The Editor tools row: a tile per tool, five to a line, lit while the tool is shown.
    fn tools(&self, cx: &mut Context<Self>) -> Div {
        let hidden = settings::get(cx).hidden_tools();
        // The cells' own padding is the gap.
        div().w_full().flex().flex_wrap().children(TOOLS.iter().enumerate().map(|(i, &(label, id))| {
            let shown = !listed(&hidden, id);
            let glyph = unisic_tools::TOOLS.iter().find(|s| s.id == id).map_or("", |s| s.icon);
            let fg = if shown { rgb(TEXT_PRIMARY) } else { TEXT_SECONDARY.rgba() };
            let tile = div()
                .id(("tool", i))
                .role(gpui::Role::CheckBox)
                .aria_label(t(label))
                .aria_toggled(if shown { gpui::Toggled::True } else { gpui::Toggled::False })
                .h(px(64.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .px(px(SPACING_S))
                .rounded(px(RADIUS_M))
                .border_1()
                .cursor_pointer()
                .map(|d| if shown { d.bg(ACCENT_12).border_color(ACCENT_32) } else { d.border_color(DIVIDER) })
                .child(div().when(!shown, |d| d.opacity(0.45)).child(icon(glyph, 20.).text_color(if shown { rgb(ACCENT) } else { fg })))
                .child(div().max_w_full().truncate().text_size(px(FONT_S)).font_weight(FontWeight::MEDIUM).text_color(fg).when(!shown, |d| d.opacity(0.6)).child(t(label)))
                .hover_fade(move |d| d.bg(if shown { ACCENT_18 } else { ACCENT_10 }))
                .pressed(0.03)
                .on_click(move |_, _, cx| {
                    let hidden = toggled(&settings::get(cx).hidden_tools(), id);
                    set(cx, "hiddenTools", hidden);
                });
            mark(div().w(relative(0.2)).p(px(3.)).child(tile), format!("hiddenTools.{id}"))
        }))
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_new_path_with(
            &std::env::home_dir().unwrap_or_default(),
            Some("unisic-settings.json"),
            Some(tr("Export Unisic settings")),
            &unisic_kit::dialog::name_filters(tr("Unisic settings (*.json)")),
        );
        cx.spawn(async move |this, cx| {
            let Some(path) = unisic_kit::dialog::answer(asked, cx).await else { return };
            let servers = cx.background_spawn(async { unisic_upload::Uploads::open_default().map_or(unisic_settings::Value::Null, |u| u.json()) }).await;
            this.update(cx, |this, cx| {
                this.notice = Some(match settings::get(cx).export(&path, servers) {
                    Ok(_) => (tr("Settings exported").into(), false),
                    Err(why) => (why, true),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // App.addCustomSound: the file goes into the sounds folder and becomes the row's cue.
    fn add_sound(&mut self, name: &'static str, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(unisic_kit::dialog::open_file(
            tr("Add capture sound"),
            std::env::home_dir().unwrap_or_default(),
            if unisic_shell::sound::takes_ogg() { tr("Sounds (*.wav *.ogg *.oga)") } else { tr("Sounds (*.wav)") },
        ));
        cx.spawn(async move |this, cx| {
            let Some(paths) = unisic_kit::dialog::answer(asked, cx).await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let added = cx.background_spawn(async move { add_cue(&path) }).await;
            this.update(cx, |this, cx| {
                match added {
                    Ok(id) => {
                        set(cx, name, id.clone());
                        this.sounds = sound_list();
                        unisic_kit::feedback::show_toast(cx, arg(tr("Added capture sound \"%1\""), &[&id]), false);
                    }
                    Err(why) => unisic_kit::feedback::show_toast(cx, why, true),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // App.pickWatermarkImage: ask for the file and keep it only if it loads.
    fn pick_image(&mut self, name: &'static str, cx: &mut Context<Self>) {
        // Beside the image chosen before, else the pictures folder.
        let current = std::path::PathBuf::from(settings::text(cx, name));
        let start = current.parent().filter(|_| current.is_absolute()).map_or_else(unisic_kit::dialog::pictures, Into::into);
        let asked = cx.prompt_for_paths(unisic_kit::dialog::open_file(tr("Choose watermark image"), start, tr("Images (*.png *.svg *.svgz *.jpg *.jpeg *.webp)")));
        cx.spawn(async move |this, cx| {
            let Some(paths) = unisic_kit::dialog::answer(asked, cx).await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let (loaded, path) = cx.background_spawn(async move { (watermark::load_logo(&path).is_some(), path) }).await;
            this.update(cx, |this, cx| {
                if loaded {
                    set(cx, name, path.to_string_lossy().into_owned());
                    this.notice = None;
                } else {
                    this.notice = Some((tr("Could not load the watermark image").into(), true));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // WatermarkPreview: the sample capture with the stamp the settings give, painted
    // again only when one of them changed.
    fn watermark_preview(&self, caption: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let s = settings::get(cx);
        let scale = window.scale_factor();
        let w = previews::card_width(window);
        let h = (w * 0.56).round();
        let size = ((((w - 2.) * scale).round() as u32).max(1), (((h - 2.) * scale).round() as u32).max(1));
        // Recordings stamp once, so with screenshots off the pattern is theirs.
        let pattern = if s.watermark_enabled() { s.watermark_pattern() } else { "single".to_owned() };
        let (kind, path, opacity, position, level, words) = (s.watermark_type(), s.watermark_image_path(), s.watermark_opacity(), s.watermark_position(), s.watermark_scale(), s.watermark_text());
        let (color, font) = (s.watermark_color(), s.watermark_font());
        let key = format!("{kind}\n{path}\n{opacity}\n{position}\n{pattern}\n{level}\n{words}\n{color}\n{font}\n{size:?}");
        let mut slot = self.stamp.borrow_mut();
        if slot.as_ref().is_none_or(|(was, _)| *was != key) {
            let mut cache = self.logo.borrow_mut();
            let logo = (kind == "image").then(|| watermark::cached_logo(&mut cache, Path::new(&path))).flatten();
            let mark = watermark::Mark { text: &words, logo, color: &color, font: &font, opacity, position: &position, pattern: &pattern, scale: level };
            let painted = watermark::preview(size, &mark).map(|picture| {
                let (w, h) = (picture.width(), picture.height());
                // The picture is opaque, so premultiplied is straight; BGRA for gpui.
                let mut bytes = picture.take();
                bytes.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::from_raw(w, h, bytes).unwrap_or_default())]))
            });
            if let Some((_, old)) = slot.take() {
                let _ = window.drop_image(old);
            }
            *slot = painted.map(|image| (key, image));
        }
        let picture = slot.as_ref().map(|(_, image)| img(image.clone()).size_full());
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING_XS))
            .child(
                div()
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(RADIUS_M))
                    .overflow_hidden()
                    .bg(card_fill(rgb(SURFACE)))
                    .border_1()
                    .border_color(DIVIDER)
                    .children(picture),
            )
            .child(small_text(caption, TEXT_TERTIARY.rgba()))
    }

    // App.importSettingsDialog: ask for the file, then read it.
    fn import(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(unisic_kit::dialog::open_file(tr("Import Unisic settings"), std::env::home_dir().unwrap_or_default(), tr("Unisic settings (*.json)")));
        cx.spawn(async move |this, cx| {
            let Some(paths) = unisic_kit::dialog::answer(asked, cx).await else { return };
            let Some(path) = paths.first() else { return };
            this.update(cx, |this, cx| this.import_from(path, cx)).ok();
        })
        .detach();
    }

    /// The settings of another app, one of `migrate::APPS`: from where it keeps them, or from the file
    /// the user picks when it is not on this machine.
    fn import_foreign(&mut self, app: &'static str, cx: &mut Context<Self>) {
        let done = migrate::import(app, cx);
        cx.spawn(async move |this, cx| {
            let Some(done) = done.await else { return };
            this.update(cx, |this, cx| {
                this.notice = Some(done);
                this.imported(cx);
            })
            .ok();
        })
        .detach();
    }

    fn import_from(&mut self, path: &Path, cx: &mut Context<Self>) {
        let mut done = None;
        let mut active = String::new();
        settings::update(cx, |s| {
            done = Some(s.import(path));
            active = s.active_destination();
            matches!(done, Some(Ok(_)))
        });
        if let Some(Ok(unisic_settings::Imported { destinations: Some(list), .. })) = &mut done {
            let replaced = unisic_upload::Uploads::open_default().and_then(|mut u| {
                u.replace_all(std::mem::take(list), &active)?;
                page_servers::funic::refresh(&u, cx);
                Ok(())
            });
            if let Err(e) = replaced {
                done = Some(Err(arg(tr("Couldn't save the upload servers: %1"), &[&e])));
            }
        }
        self.notice = Some(match done {
            Some(Ok(i)) if i.action_disarmed => {
                (tr("Settings imported. The external action is off: check its command, then switch it on").into(), false)
            }
            Some(Ok(_)) => (tr("Settings imported").into(), false),
            Some(Err(why)) => (why, true),
            None => (tr("Settings are not loaded").into(), true),
        });
        self.imported(cx);
    }

    // After an import every list and field is made again from the new settings.
    fn imported(&mut self, cx: &mut Context<Self>) {
        self.themes = theme_list();
        self.dests = dest_list();
        self.mics = mic_list(vec![], &settings::get(cx).microphone_source(), "");
        self.refresh_mics(cx);
        // A text field keeps the text it was made with: each is made again under a new id.
        self.imports += 1;
        self.template = cx.new(|cx| TextInput::new(&"filename-template".into(), &settings::get(cx).filename_template(), cx));
        self.picker = None;
        cx.notify();
    }

    // A search result: open its pane at its group and tint its label for a moment.
    fn jump(&mut self, tab: usize, key: usize, cx: &mut Context<Self>) {
        self.tab = tab;
        let grp = PANES[tab].get(key / 1000 % 1000);
        self.advanced[tab] |= grp.and_then(|g| g.rows.get(key % 1000)).is_some_and(|r| r.adv);
        self.pick = None;
        self.query.clear();
        self.searches += 1;
        self.found = Some(key);
        self.reveal.set(true);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            this.update(cx, |this, cx| {
                if this.found == Some(key) {
                    this.found = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let title = div()
            .flex_1()
            .min_w(px(0.))
            .mr(px(24.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .truncate()
                    .text_size(px(26.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_PRIMARY))
                    .child(tr("Settings")),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(TEXT_SECONDARY)
                    .child(tr("Browse by category, or search every option at once.")),
            );
        let search = text_field(("settings-search", self.searches), self.query.clone(), tr("Search settings…"), "magnify")
            .w(px(240.))
            .h(px(36.))
            .flex_none()
            .on_change(cx.listener(|this, query: &str, _, cx| {
                this.query = query.trim().to_owned();
                cx.notify();
            }));
        div()
            .flex()
            .items_end()
            .child(title)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(mark(div().flex_none().child(search), "settings-search".into()))
                    .child(
                        header_button("import", tr("Import"), "folder-open", "")
                            .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
                    )
                    .child(
                        header_button("export", tr("Export"), "document-save", "")
                            .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
                    ),
            )
    }

    fn nav_item(&self, tab: usize, cx: &mut Context<Self>) -> unisic_kit::anim::Animated<Stateful<Div>> {
        let (label, icon_name) = TABS[tab];
        let label = t(label);
        let active = self.tab == tab;
        div()
            .id(("nav", tab))
            .role(gpui::Role::ListItem)
            .aria_label(label)
            .aria_selected(active)
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(12.))
            .rounded(px(RADIUS_S))
            .when(active, |d| d.bg(control_fill(rgb(SECONDARY))))
            // The kit SidebarItem's hover, not the original's surfaceTop: on the light theme
            // that one is the white this window already has.
            .hover_fade(move |d| if active { d } else { d.bg(alpha(TERTIARY, 0.45)) })
            .cursor_pointer()
            .child(icon(icon_name, 16.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .mr(px(10.))
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(if active { rgb(TEXT_PRIMARY) } else { TEXT_SECONDARY.rgba() })
                    .child(label),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tab = tab;
                this.pick = None;
                this.found = None;
                cx.notify();
            }))
            .tab_stop(1., RADIUS_S - 1.)
    }

    fn nav_section(&self, ix: usize, title: &'static str, active: bool, cx: &mut Context<Self>) -> unisic_kit::anim::Animated<Stateful<Div>> {
        div()
            .id(("section", ix))
            .role(gpui::Role::ListItem)
            .aria_label(title)
            .aria_selected(active)
            .relative()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(38.))
            .rounded(px(RADIUS_S))
            .hover_fade(|d| d.bg(alpha(TERTIARY, 0.45)))
            .cursor_pointer()
            .when(active, |d| {
                d.child(div().absolute().left(px(28.)).top(px(6.)).w(px(2.)).h(px(18.)).rounded(px(1.)).bg(rgb(ACCENT)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .mr(px(10.))
                    .truncate()
                    .text_size(px(FONT_S))
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(if active { rgb(ACCENT) } else { TEXT_SECONDARY.rgba() })
                    .child(title),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let s = &this.scroll[this.tab];
                let (Some(item), max) = (s.bounds_for_item(ix), s.max_offset().y) else { return };
                let y = (item.top() - s.bounds().top() - px(SPACING_S)).clamp(px(0.), max);
                s.set_offset(gpui::point(px(0.), -y));
                this.pick = Some((ix, f32::from(y)));
                cx.notify();
            }))
            .tab_stop(1., RADIUS_S - 1.)
    }

    // SettingsPage.currentSection: ostatnia grupa, ktorej tytul minal gorna tercje.
    fn current_section(&self, sections: &[(usize, &'static str)]) -> usize {
        let s = &self.scroll[self.tab];
        let y = -s.offset().y;
        if let Some((ix, at)) = self.pick
            && (f32::from(y) - at).abs() < 1.
        {
            return ix;
        }
        let first = sections.first().map_or(0, |s| s.0);
        if y > px(0.) && y >= s.max_offset().y - px(1.) {
            return sections.last().map_or(0, |s| s.0);
        }
        let top = s.bounds().top();
        let third = s.bounds().size.height / 3.;
        sections
            .iter()
            .map(|s| s.0)
            .take_while(|&c| s.bounds_for_item(c).is_some_and(|b| b.top() - top <= y + third))
            .last()
            .unwrap_or(first)
    }

    fn rail(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        // (child index in the pane, title): the untitled banner group is a pane child too.
        let titles: Vec<(usize, &'static str)> =
            self.groups(self.tab, false, cx).into_iter().enumerate().filter(|(_, (_, g))| !g.title.is_empty()).map(|(c, (_, g))| (c, t(g.title))).collect();
        // Jedna grupa to nie lista: nie ma miedzy czym skakac.
        let sections = if titles.len() > 1 { titles } else { vec![] };
        let current = self.current_section(&sections);
        let mut col = div()
            .id("settings-rail")
            .w(px(200.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        for tab in 0..tabs() {
            col = col.child(self.nav_item(tab, cx));
            if tab == self.tab {
                for &(c, t) in &sections {
                    col = col.child(self.nav_section(c, t, c == current, cx));
                }
            }
        }
        col
    }

    // The pane's groups with a row outside (or, `adv`, inside) its "Advanced" section, with
    // their index in the pane.
    fn groups(&self, tab: usize, adv: bool, cx: &gpui::App) -> Vec<(usize, &'static Group)> {
        let s = settings::get(cx);
        PANES[tab].iter().enumerate().filter(|(_, g)| shown(g, cx) && g.rows.iter().any(|r| r.adv == adv && holds(r.shown, s))).collect()
    }

    // <details>: the summary line opens the rows under it, in place.
    fn details(&self, id: impl Into<gpui::ElementId>, label: &'static str, open: bool, flag: impl Fn(&mut Self) -> &mut bool + 'static, cx: &mut Context<Self>) -> Div {
        let summary = div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            .h(px(32.))
            .flex()
            .items_center()
            .gap(px(SPACING_S))
            .px(px(SPACING_S))
            .rounded(px(RADIUS_S))
            .hover_fade(|d| d.bg(alpha(TERTIARY, 0.45)))
            .cursor_pointer()
            .child(icon("chevron-down", 16.).text_color(TEXT_SECONDARY).with_transformation(Transformation::rotate(radians(if open { 0. } else { -FRAC_PI_2 }))))
            .child(div().text_size(px(FONT_M)).font_weight(FontWeight::MEDIUM).text_color(TEXT_SECONDARY).child(label))
            .on_click(cx.listener(move |this, _, _, cx| {
                let open = flag(this);
                *open = !*open;
                cx.notify();
            }))
            .tab_stop(1., RADIUS_S - 1.);
        div().child(summary)
    }

    fn pane(&self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let tab = self.tab;
        let groups = self.groups(tab, false, cx);
        let advanced = self.groups(tab, true, cx);
        let open = self.advanced[tab];
        div()
            .id(("pane", tab))
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .ml(px(24.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll[tab])
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .flex()
            .flex_col()
            .gap(px(SPACING_L))
            .pb(px(SPACING_XL))
            .children(groups.into_iter().map(|(g, grp)| self.group(tab, g, grp, false, window, cx)))
            .when(!advanced.is_empty(), |d| {
                let summary = self.details(("advanced", tab), tr("Advanced"), open, move |this| &mut this.advanced[tab], cx);
                d.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(px(SPACING_L))
                        .child(mark(summary, "advanced".into()))
                        .when(open, |d| d.children(advanced.into_iter().map(|(g, grp)| self.group(tab, g, grp, true, window, cx)))),
                )
            })
    }

    fn group(&self, tab: usize, g: usize, grp: &'static Group, adv: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let s = settings::get(cx);
        let quiet = !cx.try_global::<Updater>().is_some_and(|up| !up.status.is_empty() || up.available);
        let shown = |r: &Row| r.adv == adv && holds(r.shown, s) && !(matches!(r.ctl, Ctl::Rejected) && self.rejected.is_empty()) && !(matches!(r.ctl, Ctl::Updates) && quiet);
        let rows: Vec<_> = group_rows(grp, keys_shown(cx), pad_blocked(cx).is_some()).filter(|(_, r)| shown(r)).collect();
        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(SPACING_S))
            .when(!grp.title.is_empty(), |d| d.child(section_label(t(grp.title)).pb(px(12. - SPACING_S))))
            .children(rows.into_iter().map(|(i, r)| self.row(key(tab, g, i), r, window, cx)))
    }

    // SettingRow: karta z kafelkiem ikony, etykieta, opisem i kontrolka po prawej.
    fn row(&self, key: usize, r: &'static Row, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match r.ctl {
            Ctl::Watermark => return self.watermark_preview(t(r.label), window, cx).into_any_element(),
            Ctl::OverlayPreview => {
                let s = settings::get(cx);
                let look = previews::Overlay {
                    // The combo is the next row of the card.
                    mode: self.picked.get(&(key + 1)).copied().unwrap_or(0),
                    badge: true,
                    style: "badge".into(),
                    guides: false,
                    loupe: s.pixel_loupe(),
                    toolbar: s.overlay_toolbar_position(),
                    // unisic_tools::props::OVERLAY_ICON.
                    icon_size: 24,
                    custom_icons: s.editor_icon_style() == "custom",
                };
                return previews::overlay(&look, window).into_any_element();
            }
            Ctl::NotifPreview => {
                self.notif_preview.update(cx, |p, _| p.width = previews::card_width(window));
                return self.notif_preview.clone().into_any_element();
            }
            Ctl::ClipOsd => {
                let s = settings::get(cx);
                let look = if s.clip_indicator() { s.clip_indicator_style() } else { String::new() };
                let corner = if s.clip_status_dot() { s.clip_status_corner() } else { String::new() };
                return previews::clip_osd(&look, &corner, previews::dot_color(&s.clip_status_color()), settings::int(cx, "instantReplaySeconds"), window).into_any_element();
            }
            Ctl::Banner(text, icon_name) => return banner(key, r, text, icon_name).into_any_element(),
            Ctl::Note(color) => return small_text(t(r.label), color.rgba()).into_any_element(),
            Ctl::Smoke => return smoke_test(key, &self.smoke_scroll).into_any_element(),
            Ctl::Background => return mark(self.background_removal(cx), "backgroundRemoval".to_owned()).into_any_element(),
            Ctl::DevActions => {
                return div()
                    .flex()
                    .flex_wrap()
                    .gap(px(SPACING_S))
                    .children(dev::ACTIONS.iter().enumerate().map(|(i, &(label, run))| {
                        let variant = if label == "Stop recording" { Variant::Danger } else { Variant::Tonal };
                        let b = button(("dev-action", i), t(label), "", variant, true);
                        if dev::enabled(run, cx) { b.on_click(move |_, _, cx| dev::run(run, cx)).into_any_element() } else { disabled(b, 0.4).into_any_element() }
                    }))
                    .into_any_element();
            }
            Ctl::Warn => return small_text(t(r.label), rgb(DANGER)).into_any_element(),
            Ctl::Updates => return mark(self.updates(cx), "updates".into()).into_any_element(),
            Ctl::Rejected => return mark(small_text(self.rejected.join("\n"), rgb(DANGER)), "theme-errors".into()).into_any_element(),
            Ctl::Bare(c) => {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when(!r.label.is_empty(), |d| d.h(px(40.)))
                    .when(!r.icon.is_empty(), |d| d.child(icon(r.icon, 18.)))
                    .when(!r.label.is_empty(), |d| {
                        d.child(div().flex_1().text_size(px(FONT_M)).text_color(rgb(TEXT_PRIMARY)).child(t(r.label)))
                    })
                    // Without a label the control has the row, as the template field's width: parent.width.
                    .children(self.control(key, *c, r.bind, true, t(r.label), window, cx).map(|c| {
                        mark(div().when(r.label.is_empty(), |d| d.flex_1()).child(c), r.bind.setting().unwrap_or(r.label).to_owned())
                    }))
                    .into_any_element();
            }
            Ctl::Stack(rows, gap) => {
                return div()
                    .flex()
                    .flex_col()
                    .gap(px(gap))
                    .children({
                        let s = settings::get(cx);
                        let rows: Vec<_> = rows.iter().enumerate().filter(|(_, r)| holds(r.shown, s)).collect();
                        rows.into_iter().map(|(i, r)| self.row(key * 8 + i, r, window, cx)).collect::<Vec<_>>()
                    })
                    .into_any_element();
            }
            Ctl::Tiles => return self.tray_tiles(key, cx).into_any_element(),
            Ctl::TrayMenu => return self.tray_menu(key, cx).into_any_element(),
            Ctl::HotkeyHead => return binder::head(cx).into_any_element(),
            Ctl::Binder => return binder::card(cx).into_any_element(),
            Ctl::Labeled(options, at, w) => {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(SPACING_S))
                    .child(div().text_size(px(FONT_M)).text_color(TEXT_SECONDARY).child(t(r.label)))
                    .child(self.combo(key, options, at, r.bind, cx).w(px(w)).aria_label(t(r.label)))
                    .into_any_element();
            }
            _ => {}
        }
        let s = settings::get(cx);
        let on = !r.dim && holds(r.needs, s);
        let live = on && holds(r.live, s) && !(matches!(r.bind, Bind::Mic) && !audio::input_list_available());
        let hint = hint(r, install());
        let warn = !on && warns(r.needs, hint, s);
        let name: SharedString = match r.bind {
            Bind::Level(n) => with_value(r.label, int(s, n)).into(),
            _ => t(r.label).into(),
        };
        let found = self.found == Some(key);
        let more = t(help::detail(r.label));
        let hint_text = moved(t, hint, INPUT_GROUP, "%1");
        let summary: SharedString = match (r.label, &self.stats) {
            ("Screenshots taken", Some((counts, _))) => counts.clone(),
            _ => t(r.help).into(),
        };
        // showHelp: the summary, the explanation, and why the row is grayed out.
        let help_text: SharedString = [summary.as_ref(), more]
            .into_iter()
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .chain(warn.then(|| format!("⚠ {}{}", tr("Grayed out: "), hint_text)))
            .collect::<Vec<_>>()
            .join("\n\n")
            .into();
        let help_title = name.clone();
        let detail: SharedString = match (r.ctl, r.bind) {
            // The chosen file, once there is one.
            (Ctl::PickImage, Bind::Text(n)) if !warn && !text(s, n).is_empty() => text(s, n).into(),
            (Ctl::Pad, _) => pad_blocked(cx).unwrap_or_default().into(),
            (_, Bind::Mic) if !audio::input_list_available() => tr("Requires the pw-dump helper to list input devices.").into(),
            (Ctl::AppAudio, _) if !audio::application_list_available() => audio::application_list_missing().into(),
            _ if warn => hint_text.clone().into(),
            (_, Bind::Text("filenameTemplate")) => arg(tr("Preview: %1"), &[&s.next_file_name()]).into(),
            _ if r.label == low_spec::LABEL => format!("{summary} {}", low_spec::verdict()).into(),
            (_, Bind::Num(n) | Bind::Index(n)) if let Some(text) = low_spec::limited(cx, n) => text.into(),
            _ if r.label == "See-through windows" && s.low_spec_mode() => tr("The mode for weaker computers turns glass off.").into(),
            _ if r.label == "See-through windows" && themes::on_desktop("COSMIC") => {
                tr("Makes window backgrounds see-through. Frosted glass takes the strength set in COSMIC's Appearance settings, where turning it on turns it on here too. Liquid Glass is a clear pane, Custom sets both below.").into()
            }
            _ if r.label == "Include mouse cursor" && !probe("cursor", s) => tr("The plain Screenshot portal cannot include the cursor on this desktop.").into(),
            _ if r.label == "Highlight the cursor" && !cfg!(target_os = "linux") && !probe("cursor-metadata", s) => tr("Not available on this system.").into(),
            _ if r.label == "Highlight the cursor" && !probe("cursor-metadata", s) => {
                tr("This desktop's screen-cast portal cannot deliver the cursor separately, which this needs.").into()
            }
            (_, Bind::Ids("ocrEngine", _)) if s.ocr_engine() == "paddle" && ocr_engine(s) != "paddle" => t(PADDLE_MISSING).into(),
            (_, Bind::Ids("detectControls", _))
                if !warn
                    && matches!(text(s, "detectControls").as_str(), "system" | "auto")
                    && !probe("controls-detect", s) =>
            {
                t(if cfg!(target_os = "macos") { CONTROLS_MACOS_HINT } else { CONTROLS_ATSPI_HINT }).into()
            }
            _ if r.label == "Instant replay status" && replay_active(cx) => tr("Running: the last moments are kept, ready to save as a clip.").into(),
            _ if r.label == "Test the microphone" && !self.monitor_error.is_empty() => arg(tr("Could not play the microphone: %1"), &[&self.monitor_error]).into(),
            _ => summary,
        };
        let label = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if found { ACCENT } else { TEXT_PRIMARY }))
                            .when(!on, |d| d.opacity(0.5))
                            .child(name),
                    )
                    .when(!more.is_empty() || warn, |d| {
                        let badge = help_badge(("help", key)).aria_label(arg(tr("More about %1"), &[&help_title])).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.help = Some((help_title.clone(), help_text.clone()));
                                cx.notify();
                            },
                        ));
                        d.child(mark(div().flex_none().child(badge), format!("help.{}", r.label)))
                    }),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(FONT_S))
                        .text_color(if warn && r.needs.contains('?') { rgb(DANGER) } else { TEXT_SECONDARY.rgba() })
                        .child(detail),
                )
            });
        let tile = (!r.icon.is_empty()).then(|| {
            div()
                .size(px(32.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_S))
                .bg(ACCENT_14)
                .when(!on, |d| d.opacity(0.5))
                .child(icon(r.icon, 18.))
        });
        let ctl = self.control(key, r.ctl, r.bind, live, t(r.label), window, cx).map(|c| {
            let d = mark(div().flex_none().child(c), r.bind.setting().unwrap_or(r.label).to_owned());
            if !on {
                disabled(d, 0.5)
            } else if !live {
                disabled(d, 1.)
            } else {
                d
            }
        });
        // Kontrolka szersza niz pol glowy schodzi pod etykiete, do prawej krawedzi.
        let stacked = ctl_width(r.ctl) > STACK_AT;
        let head = if stacked {
            div()
                .flex()
                .flex_col()
                .gap(px(SPACING_S))
                .child(div().flex().items_start().gap(px(SPACING_M)).children(tile).child(label))
                .child(div().flex().justify_end().children(ctl))
        } else {
            div()
                .min_h(px(44.))
                .flex()
                .items_center()
                .gap(px(SPACING_M))
                .children(tile)
                .child(label)
                .children(ctl)
        };
        // A hotkey another owner holds: danger frame and tint until it is resolved.
        let problem = match r.ctl {
            Ctl::Keys(action) => cx.try_global::<Shell>().is_some_and(|s| s.hotkeys.conflicts.contains_key(&action)),
            _ => false,
        };
        div()
            .w_full()
            .p(px(SPACING_M))
            .flex()
            .flex_col()
            .gap(px(SPACING_S))
            .rounded(px(RADIUS_M))
            .border_1()
            .child(head)
            // InputFixFooter: the command that lets the account read input devices.
            .when(warn && (r.hint == CLICKS_BLOCKED || r.hint == KEYS_BLOCKED) || matches!(r.ctl, Ctl::Pad), |d| {
                d.child(div().flex().child(button(("fix", key), tr("Copy the command"), "edit-copy", Variant::Tonal, true).on_click(|_, _, cx| {
                    cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(INPUT_FIX.into()));
                    unisic_shell::toast(arg(tr("Copied “%1”. Run it in a terminal, then log out and back in."), &[&INPUT_FIX]), cx);
                })))
            })
            .when(matches!(r.ctl, Ctl::AppAudio), |d| d.child(self.app_audio(key, cx)))
            .when(matches!(r.ctl, Ctl::Tools), |d| d.child(self.tools(cx)))
            .when(matches!(r.ctl, Ctl::Pair(Ctl::Button("Create theme", ..), _)), |d| d.children(self.maker.as_ref().map(|m| self.theme_maker(m, cx))))
            .when(matches!(r.ctl, Ctl::Pair(_, Ctl::Button("Browse themes", ..))), |d| d.children(self.link.as_ref().map(|link| self.asked(link, cx))))
            .when_some(
                match r.ctl {
                    Ctl::Keys(action) => Some(action),
                    _ => None,
                },
                |d, action| {
                    let keys = cx.try_global::<Shell>().map(|s| &s.hotkeys);
                    let conflict = keys.and_then(|k| k.conflicts.get(&action)).cloned();
                    // The list's chips and recorder carry the conflict line as their description.
                    let name = conflict.as_ref().map_or(t(r.label).into(), |text| format!("{}. {text}", t(r.label)));
                    let list = hotkeys::shortcuts(("keys", key), action, name, cx);
                    d.child(div().child(list).when(!on, |d| disabled(d, 0.45)))
                        // Kto trzyma klawisz: w wierszu, nie w powiadomieniu przy starcie.
                        .when_some(conflict, |d, text| d.child(small_text(text, rgb(DANGER))))
                },
            )
            // jumpTo: the row a result led to sits a little under the pane's top edge.
            .when(found && self.reveal.take(), |d| {
                let s = self.scroll[self.tab].clone();
                d.child(
                    canvas(
                        move |row, window, _| {
                            let y = (row.top() - s.bounds().top() - s.offset().y - px(SPACING_XL)).clamp(px(0.), s.max_offset().y);
                            s.set_offset(point(px(0.), -y));
                            window.request_animation_frame();
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
            })
            // searchHit: an accent frame on a lighter card, over a problem's danger frame.
            .ease_to(("row-found", key), f32::from(u8::from(found)), ANIM_MED, LINEAR, move |d, t| {
                let (bg, border): (Rgba, Rgba) = if problem { (alpha(DANGER, 0.08).into(), rgb(DANGER)) } else { (card_fill(rgb(SURFACE)), rim(ACCENT_10)) };
                if t > 0. { d.bg(unisic_kit::anim::mix(bg, rgb(SURFACE_HI), t)).border_color(unisic_kit::anim::mix(border, rgb(ACCENT), t)) } else { d }
            })
            .ease_to(("row-problem", key), f32::from(u8::from(problem)), ANIM_MED, LINEAR, |d, t| {
                d.bg(unisic_kit::anim::mix(card_fill(rgb(SURFACE)), alpha(DANGER, 0.08), t)).border_color(unisic_kit::anim::mix(rim(ACCENT_10), rgb(DANGER), t))
            })
            .into_any_element()
    }

    // haloColorPopup.open(): the popup starts from the colour it last showed, white the first time.
    fn open_picker(&mut self, setting: &'static str, cx: &mut Context<Self>) {
        self.picker = Some(Picker { target: PickFor::Setting(setting), hsv: [0., 0., 1.], drag: None, moved: 0 });
        cx.notify();
    }

    // A unisic://theme link: Appearance, with the theme it names and Install standing for
    // the user's yes. A newer link takes the place of one still loading.
    fn open_link(&mut self, cx: &mut Context<Self>) {
        let Some(id) = cx.try_global::<ThemeLink>().and_then(|link| link.0.clone()) else { return };
        cx.set_global(ThemeLink(None));
        self.tab = TABS.iter().position(|(label, _)| *label == "Appearance").unwrap_or(self.tab);
        self.query.clear();
        // A test stays off the network.
        let _task = if cfg!(test) {
            Task::ready(())
        } else {
            cx.spawn(async move |this, cx| {
                let read = cx.background_spawn(async move { fetch_theme(&id) }).await;
                _ = this.update(cx, |this, cx| {
                    this.link = Some(read.map_or_else(Link::Failed, Link::Asks));
                    cx.notify();
                });
            })
        };
        self.link = Some(Link::Loading { _task });
        cx.notify();
    }

    // Writes the theme to the themes folder and uses it.
    fn install(&mut self, theme: &themes::Shared, cx: &mut Context<Self>) {
        match themes::install(&themes::themes_dir(), theme) {
            Ok(id) => {
                self.link = None;
                settings::update(cx, |s| s.set_theme_name(&id));
                settings::reload_theme(cx);
                unisic_shell::toast(arg(t("Theme “%1” installed"), &[&theme.def.name]), cx);
            }
            Err(e) => unisic_shell::toast(arg(t("The theme was not saved: %1"), &[&e.to_string()]), cx),
        }
        cx.notify();
    }

    // Moves the file of the list's theme `ix` to the trash. If it is in use, the default takes over.
    fn remove_theme(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (Some(id), Some(&name)) = (self.themes.0.get(ix).cloned(), self.themes.1.get(ix)) else { return };
        let Some(file) = themes::file(&themes::themes_dir(), &id) else { return settings::reload_theme(cx) };
        cx.spawn(async move |_, cx| {
            let path = file.clone();
            let done = cx.background_spawn(async move { unisic_history::trash(&path) }).await;
            cx.update(|cx| {
                if let Err(e) = done {
                    eprintln!("unisic: {}: not moved to the trash: {e}", file.display());
                    return unisic_shell::toast(arg(t("Could not move %1 to trash; the file is still on disk"), &[&file.display()]), cx);
                }
                if settings::get(cx).theme_name() == id {
                    settings::update(cx, |s| s.set_theme_name("unisic"));
                }
                settings::reload_theme(cx);
                unisic_shell::toast(arg(t("Theme “%1” moved to the trash"), &[&name]), cx);
            });
        })
        .detach();
    }

    // What a link from the website asks for: the theme, Cancel and Install.
    fn asked(&self, link: &Link, cx: &mut Context<Self>) -> Div {
        let body = div().flex().flex_col().gap(px(SPACING_S)).pt(px(SPACING_S));
        let (body, theme) = match link {
            Link::Loading { .. } => return body.child(small_text(t("Loading the gallery…"), TEXT_SECONDARY.rgba())),
            Link::Failed(why) => (body.child(small_text(why.clone(), rgb(DANGER))), None),
            Link::Asks(theme) => {
                let by = if theme.author.is_empty() { String::new() } else { arg(t("by %1"), &[&theme.author]) };
                let ask = small_text(t("A link asks to install this theme. Install it?"), TEXT_SECONDARY.rgba());
                (body.child(ask).child(mark(theme_line(&theme.def, &by), format!("link.{}", theme.id))), Some(theme.clone()))
            }
        };
        let cancel = button("link-cancel", t("Cancel"), "", Variant::Tonal, true).on_click(cx.listener(|this, _, _, cx| {
            this.link = None;
            cx.notify();
        }));
        body.child(div().flex().justify_end().gap(px(SPACING_S)).child(mark(div().child(cancel), "link.cancel".into())).children(theme.map(|theme| {
            button("link-install", t("Install"), "", Variant::Filled, true).on_click(cx.listener(move |this, _, _, cx| this.install(&theme, cx)))
        })))
    }

    // The theme maker opens on the colors of the theme in use.
    fn open_maker(&mut self, cx: &mut Context<Self>) {
        let colors = [PRIMARY, SECONDARY, TERTIARY, ACCENT, BACKGROUND, SURFACE, TEXT_PRIMARY, TEXT_ON_ACCENT].map(rgb24);
        self.maker = Some(Maker { name: String::new(), dark: is_dark(), colors });
        cx.notify();
    }

    // The theme being made, on every window. A change of the themes folder meanwhile
    // puts the saved theme back until the next pick.
    fn preview_theme(&self, cx: &mut App) {
        if let Some(m) = &self.maker {
            unisic_kit::theme::apply(&m.def().expand());
            cx.refresh_windows();
        }
    }

    // Closes the maker and puts the theme in use back.
    fn close_maker(&mut self, cx: &mut Context<Self>) {
        if self.maker.take().is_some() {
            self.picker = None;
            settings::reload_theme(cx);
            cx.notify();
        }
    }

    // Writes the theme to a new file of the themes folder and takes it into use.
    fn save_maker(&mut self, cx: &mut Context<Self>) {
        let Some(def) = self.maker.as_ref().map(Maker::def) else { return };
        match themes::save_new(&themes::themes_dir(), &def) {
            Ok(id) => {
                self.maker = None;
                self.picker = None;
                settings::update(cx, |s| s.set_theme_name(&id));
                settings::reload_theme(cx);
                unisic_shell::toast(arg(t("Theme “%1” saved"), &[&def.name]), cx);
            }
            Err(e) => unisic_shell::toast(arg(t("The theme was not saved: %1"), &[&e.to_string()]), cx),
        }
        cx.notify();
    }

    // The maker under its row: name, dark or light, the eight colors, Cancel and Save.
    fn theme_maker(&self, m: &Maker, cx: &mut Context<Self>) -> Div {
        let colors = div().grid().grid_cols(2).gap(px(SPACING_S)).children(m.colors.iter().zip(Maker::LABELS).enumerate().map(|(i, (&c, label))| {
            let swatch = div()
                .id(("maker-color", i))
                .size(px(28.))
                .flex_none()
                .rounded(px(RADIUS_S))
                .bg(rgb(c))
                .border_1()
                .border_color(DIVIDER)
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(t(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let hsv = color::hsv_of(c, 0.);
                    this.picker = Some(Picker { target: PickFor::Theme(i), hsv, drag: None, moved: 0 });
                    cx.notify();
                }));
            mark(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACING_S))
                    .child(swatch)
                    .child(div().flex_1().text_size(px(FONT_M)).text_color(rgb(TEXT_PRIMARY)).child(t(label)))
                    .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY.rgba()).child(format!("#{c:06X}"))),
                format!("maker.color.{i}"),
            )
        }));
        let name = text_field("maker-name", m.name.clone(), t("My theme"), "").aria_label(t("Name")).w(px(260.)).h(px(34.)).on_change({
            let page = cx.entity().downgrade();
            move |text, _, cx| {
                page.update(cx, |this, _| {
                    if let Some(m) = &mut this.maker {
                        m.name = text.to_owned();
                    }
                })
                .ok();
            }
        });
        let mode = segmented("maker-dark", &[t("Dark"), t("Light")], Some(usize::from(!m.dark)), {
            let page = cx.entity().downgrade();
            move |&ix, _, cx| {
                page.update(cx, |this, cx| {
                    if let Some(m) = &mut this.maker {
                        m.dark = ix == 0;
                    }
                    this.preview_theme(cx);
                    cx.notify();
                })
                .ok();
            }
        })
        .w(px(180.))
        .h(px(34.));
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING_M))
            .pt(px(SPACING_S))
            .child(div().flex().items_center().gap(px(SPACING_S)).child(mark(div().child(name), "maker.name".into())).child(mark(div().child(mode), "maker.dark".into())))
            .child(colors)
            .child(small_text(t("The whole app shows the colors as you pick them. Cancel puts your theme back."), TEXT_SECONDARY.rgba()))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(SPACING_S))
                    .child(mark(div().child(button("maker-cancel", t("Cancel"), "", Variant::Tonal, true).on_click(cx.listener(|this, _, _, cx| this.close_maker(cx)))), "maker.cancel".into()))
                    .child(mark(div().child(button("maker-save", t("Save theme"), "", Variant::Filled, true).on_click(cx.listener(|this, _, _, cx| this.save_maker(cx)))), "maker.save".into())),
            )
    }

    // onColChanged: every change is written at once; Done only closes.
    fn pick(&mut self, hsv: [f32; 3], typed: bool, cx: &mut Context<Self>) {
        let Some(p) = &mut self.picker else { return };
        p.hsv = hsv;
        if !typed {
            p.moved += 1;
        }
        let (target, col) = (p.target, color::rgb_of(hsv));
        match target {
            PickFor::Setting(setting) => set(cx, setting, format!("#{col:06X}")),
            PickFor::Theme(i) => {
                if let Some(m) = &mut self.maker {
                    m.colors[i] = col;
                }
                self.preview_theme(cx);
            }
        }
        cx.notify();
    }

    // The square (saturation across, value up) or the hue strip: a press inside starts
    // a drag that goes on outside it, as a MouseArea keeps its grab.
    fn picker_area(&self, hue: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                let at = move |p: gpui::Point<Pixels>| {
                    let x = (f32::from(p.x - bounds.origin.x) / f32::from(bounds.size.width)).clamp(0., 1.);
                    let y = (f32::from(p.y - bounds.origin.y) / f32::from(bounds.size.height)).clamp(0., 1.);
                    (x, y)
                };
                let moved = move |this: &mut SettingsPage, p, cx: &mut Context<SettingsPage>| {
                    let Some(picker) = &this.picker else { return };
                    let ((x, y), [h, s, v]) = (at(p), picker.hsv);
                    this.pick(if hue { [x, s, v] } else { [h, x, 1. - y] }, false, cx);
                };
                let down = page.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && bounds.contains(&e.position) {
                        cx.stop_propagation();
                        down.update(cx, |this, cx| {
                            if let Some(p) = &mut this.picker {
                                p.drag = Some(hue);
                            }
                            moved(this, e.position, cx);
                        })
                        .ok();
                    }
                });
                let drag = page.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && e.pressed_button == Some(MouseButton::Left) {
                        drag.update(cx, |this, cx| {
                            if this.picker.as_ref().is_some_and(|p| p.drag == Some(hue)) {
                                moved(this, e.position, cx);
                            }
                        })
                        .ok();
                    }
                });
                let up = page.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        up.update(cx, |this, _| {
                            if let Some(p) = &mut this.picker {
                                p.drag = None;
                            }
                        })
                        .ok();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    // UColorPopup: the square, the hue strip, the theme's swatches, the colour as hex,
    // Done. shortcut: the arrow keys do not nudge the square and the strip, the page has
    // no focus order; add them with it. The hex field applies while typed, not on Enter.
    fn color_popup(&self, p: &Picker, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let vp = window.viewport_size();
        let [h, s, v] = p.hsv;
        let col = color::rgb_of(p.hsv);
        fn close(this: &mut SettingsPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<SettingsPage>) {
            this.picker = None;
            cx.notify();
        }
        let ring = |d: Div| d.absolute().border_2().border_color(rgb(MEDIA_TEXT));
        let stops = [0xFF0000, 0xFFFF00, 0x00FF00, 0x00FFFF, 0x0000FF, 0xFF00FF, 0xFF0000].map(rgb);
        let runs = stops.windows(2).map(|w| div().flex_1().h_full().bg(linear_gradient(90., linear_color_stop(w[0], 0.), linear_color_stop(w[1], 1.)))).collect::<Vec<_>>();
        let square = div()
            .relative()
            .w(px(PICKER_W))
            .h(px(150.))
            .child(
                div()
                    .size_full()
                    .rounded(px(RADIUS_S))
                    .overflow_hidden()
                    .bg(linear_gradient(90., linear_color_stop(rgb(0xFFFFFF), 0.), linear_color_stop(rgb(color::rgb_of([h, 1., 1.])), 1.)))
                    .child(div().size_full().bg(linear_gradient(180., linear_color_stop(gpui::transparent_black(), 0.), linear_color_stop(rgb(0x000000), 1.)))),
            )
            .child(
                ring(div())
                    .left(px(s * PICKER_W - 7.))
                    .top(px((1. - v) * 150. - 7.))
                    .size(px(14.))
                    .rounded_full()
                    .child(div().size_full().rounded_full().border_1().border_color(gpui::Rgba { a: 0.5, ..rgb(MEDIA_BASE) })),
            )
            .child(self.picker_area(false, cx));
        let strip = div()
            .relative()
            .w(px(PICKER_W))
            .h(px(18.))
            .child(div().size_full().rounded(px(9.)).overflow_hidden().flex().children(runs))
            .child(ring(div()).left(px(h * PICKER_W - 3.)).top(px(-2.)).w(px(6.)).h(px(22.)).rounded(px(3.)))
            .child(self.picker_area(true, cx));
        let swatches = div().flex().gap(px(6.)).children(swatches().into_iter().enumerate().map(|(i, c)| {
            let on = c == col;
            mark(
                div().child(
                    div()
                        .id(("picker-swatch", i))
                        .role(gpui::Role::Button)
                        .aria_label(format!("#{c:06X}"))
                        .size(px(22.))
                        .rounded(px(RADIUS_S))
                        .bg(rgb(c))
                        .map(|d| if on { d.border_2().border_color(rgb(ACCENT)) } else { d.border_1().border_color(DIVIDER) })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let hue = this.picker.as_ref().map_or(0., |p| p.hsv[0]);
                            this.pick(color::hsv_of(c, hue), false, cx);
                        })),
                ),
                format!("picker.swatch.{i}"),
            )
        }));
        let hex = text_field(("picker-hex", p.moved), format!("#{col:06X}"), "#RRGGBB", "")
            .w(px(PICKER_W - 34. * 2. - SPACING_S * 2.))
            .h(px(34.))
            .on_change({
                let page = cx.entity().downgrade();
                move |t, _, cx| {
                    if let Some(rgb) = color::parse(t) {
                        page.update(cx, |this, cx| {
                            let hue = this.picker.as_ref().map_or(0., |p| p.hsv[0]);
                            this.pick(color::hsv_of(rgb, hue), true, cx);
                        })
                        .ok();
                    }
                }
            });
        let hex_row = div()
            .flex()
            .items_center()
            .gap(px(SPACING_S))
            // requestScreenPick has no listener on this page: the button only closes.
            .child(icon_button("picker-screen", "color-picker", 16., false).size(px(34.)).aria_label(tr("Pick a color from the screen")).on_click(cx.listener(close)))
            .child(div().size(px(34.)).flex_none().rounded(px(RADIUS_S)).bg(rgb(col)).border_1().border_color(DIVIDER))
            .child(mark(div().child(hex), "picker.hex".to_owned()));
        deferred(
            anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.), px(0.))).child(
                div()
                    .id("picker-scrim")
                    .w(vp.width)
                    .h(vp.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::Rgba { a: 0.25, ..rgb(MEDIA_BASE) })
                    .occlude()
                    .on_click(cx.listener(close))
                    .child(
                        div()
                            .id("picker")
                            .occlude()
                            // A press on the popup is not a press beside it.
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .p(px(SPACING_L - 1.))
                            .flex()
                            .flex_col()
                            .gap(px(SPACING_M))
                            .rounded(px(RADIUS_L))
                            .bg(rgb(SURFACE))
                            .border_1()
                            .border_color(DIVIDER)
                            .child(square)
                            .child(strip)
                            .child(swatches)
                            .child(hex_row)
                            .child(div().flex().justify_end().child(mark(
                                div().child(button("picker-done", tr("Done"), "", Variant::Filled, true).on_click(cx.listener(close))),
                                "picker.done".to_owned(),
                            ))),
                    ),
            ),
        )
        .into_any_element()
    }

    // UConfirmDialog: with showCancel off the "?" of a row, closed by its button or a press
    // beside it; `delete` makes it bgDeleteConfirm, Cancel and a destructive Delete.
    // Modal as a Popup: it takes the keyboard, Escape closes it and Tab goes round its buttons.
    fn help_dialog(&self, title: SharedString, text: SharedString, delete: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let vp = window.viewport_size();
        if !self.help_focus.contains_focused(window, cx) {
            window.focus(&self.help_focus, cx);
        }
        fn close(this: &mut SettingsPage, _: &ClickEvent, _: &mut Window, cx: &mut Context<SettingsPage>) {
            (this.help, this.bg_delete) = (None, false);
            cx.notify();
        }
        let confirm = if delete {
            button("help-close", tr("Delete"), "", Variant::Danger, true).on_click(cx.listener(|this, e, w, cx| {
                close(this, e, w, cx);
                background::delete_downloads();
            }))
        } else {
            button("help-close", tr("Close"), "", Variant::Filled, true).on_click(cx.listener(close))
        };
        // A Popup on the window overlay in QML, so it dims the header and rail too.
        deferred(
            anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.), px(0.))).child(unisic_kit::kit::appear(
                div()
                    .id("help-scrim")
                    .w(vp.width)
                    .h(vp.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(MODAL_SCRIM)
                    .line_height(relative(1.36))
                    .occlude()
                    .track_focus(&self.help_focus)
                    .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                        let m = e.keystroke.modifiers;
                        match e.keystroke.key.as_str() {
                            "escape" => {
                                (this.help, this.bg_delete) = (None, false);
                                cx.notify();
                            }
                            "tab" if !m.control && !m.alt => unisic_kit::kit::tab_within(&this.help_focus, m.shift, window, cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .on_click(cx.listener(close))
                    .child(
                        div()
                            .id("help")
                            .occlude()
                            .w(px(440f32.min(f32::from(vp.width) - 2. * SPACING_XL)))
                            .max_h(vp.height - px(2. * SPACING_XL))
                            .p(px(SPACING_XL - 1.))
                            .flex()
                            .flex_col()
                            .rounded(px(RADIUS_L))
                            .bg(rgb(SURFACE))
                            .border_1()
                            .border_color(DIVIDER)
                            .child(
                                div()
                                    .id("help-body")
                                    .min_h(px(0.))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap(px(SPACING_M))
                                    .child(div().text_size(px(FONT_L)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).child(title))
                                    .child(div().text_size(px(FONT_M)).text_color(TEXT_SECONDARY).child(text)),
                            )
                            .child(
                                div()
                                    // Column spacing, the 6 px footer gap, column spacing.
                                    .mt(px(SPACING_M + SPACING_S + SPACING_M))
                                    .flex()
                                    .flex_none()
                                    .justify_end()
                                    .gap(px(SPACING_S))
                                    .when(delete, |d| d.child(mark(div().child(button("help-cancel", tr("Cancel"), "", Variant::Ghost, true).on_click(cx.listener(close))), "help.cancel".to_owned())))
                                    .child(mark(div().child(confirm), "help.close".to_owned())),
                            ),
                    ), "help-scrim", unisic_kit::theme::ANIM_MED, cx),
),
        )
        .into_any_element()
    }

    fn tray_menu(&self, key: usize, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .max_w(px(360.))
            .p(px(SPACING_S))
            .rounded(px(RADIUS_M))
            .bg(rgb(SURFACE_HI))
            .border_1()
            .border_color(DIVIDER)
            .children(tray::MENU.iter().enumerate().map(|(i, &(icon_name, action, label, group))| {
                let id = key * 32 + i;
                let locked = group == tray::LOCKED_GROUP;
                let hidden = cx.try_global::<Shell>().is_some_and(|s| s.options.tray_hidden.contains(&action));
                let shown = locked || !hidden;
                let starts = i > 0 && tray::MENU[i - 1].3 != group;
                div()
                    .when(starts, |d| d.child(div().mx(px(SPACING_S)).my(px(SPACING_S)).h(px(1.)).bg(DIVIDER)))
                    .child(
                        div()
                            .id(("tray", id))
                            .role(gpui::Role::CheckBox)
                            .aria_label(trc("AppContext", label))
                            .aria_toggled(if shown { gpui::Toggled::True } else { gpui::Toggled::False })
                            .aria_disabled(locked)
                            .h(px(34.))
                            .px(px(SPACING_M))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .rounded(px(RADIUS_S))
                            .child(div().when(!shown, |d| d.opacity(0.35)).child(icon(icon_name, 18.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(FONT_M))
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .when(!shown, |d| d.line_through().opacity(0.4))
                                    .child(trc("AppContext", label)),
                            )
                            .when(shown, |d| d.child(icon(if locked { "lock" } else { "checkmark" }, 16.)))
                            .hover_fade(move |d| if locked { d } else { d.bg(ACCENT_18) })
                            .when(!locked, |d| {
                                d.cursor_pointer().on_click(move |_, _, cx| {
                                    let Some(shell) = cx.try_global::<Shell>() else { return };
                                    let mut options = shell.options.clone();
                                    if hidden {
                                        options.tray_hidden.retain(|a| *a != action);
                                    } else {
                                        options.tray_hidden.push(action);
                                    }
                                    unisic_shell::set_options(options, cx);
                                })
                                .tab_stop(1., RADIUS_S - 1.)
                            }),
                    )
            }))
    }

    // The tiles of "System tray icon": the logo, the app's own, the files in the icons
    // folder (each with a remove button on hover), a file chosen from elsewhere, and "+",
    // with the logo's colors as dots below while the logo is chosen. 38 px pictures; the chosen one has the
    // accent ground and a 2 px frame.
    fn tray_tiles(&self, key: usize, cx: &mut Context<Self>) -> Div {
        let chosen = settings::get(cx).tray_icon_path();
        let presets = tray_icon_presets();
        let tile = |i: usize, sel: bool, tip: SharedString| {
            div()
                .id(("tile", key * 4096 + i))
                .relative()
                .size(px(62.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_M))
                .bg(if sel { ACCENT_18.rgba() } else { control_fill(rgb(SURFACE_HI)) })
                .border(px(if sel { 2. } else { 1. }))
                .border_color(if sel { rgb(ACCENT) } else { DIVIDER.rgba() })
                .cursor_pointer()
                .fade(("tile-tip", key * 4096 + i), 0., ANIM_FAST, move |d, _, h| d.when(h > 0. && !tip.is_empty(), |d| d.child(hover_tip(tip, h))))
        };
        // App.selectTrayIcon: a file is taken only if it loads as a picture.
        let choose = |path: String| {
            cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                let path = path.clone();
                if path.is_empty() || path.starts_with(":/") {
                    this.tray_pick = Task::ready(());
                    settings::update(cx, |s| s.set_tray_icon_path(&path));
                    return;
                }
                this.tray_pick = cx.spawn(async move |this, cx| {
                    let (loads, path) = cx.background_spawn(async move { (watermark::load_logo(Path::new(&path)).is_some(), path) }).await;
                    this.update(cx, |this, cx| {
                        if loads {
                            settings::update(cx, |s| s.set_tray_icon_path(&path));
                        } else {
                            this.notice = Some((tr("Could not load that image as an icon").into(), true));
                        }
                        cx.notify();
                    })
                    .ok();
                });
            })
        };
        let file_tile = |i: usize, path: &str| {
            tile(i, chosen == path, icon_label(path).into())
                .child(img(std::path::PathBuf::from(path)).size(px(38.)).object_fit(gpui::ObjectFit::Contain))
                .on_click(choose(path.to_owned()))
        };
        let group: SharedString = format!("tray-tile-{key}").into();
        let removable = |i: usize, path: &str| {
            let doomed = path.to_owned();
            file_tile(i, path).group(group.clone()).child(
                div()
                    .id(("tile-remove", key * 4096 + i))
                    .absolute()
                    .top(px(3.))
                    .right(px(3.))
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(SURFACE))
                    .border_1()
                    .border_color(DIVIDER.rgba())
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .cursor_pointer()
                    .aria_label(tr("Remove this icon"))
                    .child(icon("close", 10.).text_color(rgb(TEXT_PRIMARY)))
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.remove_tray_icon(doomed.clone(), cx);
                    })),
            )
        };
        let own = 1 + TRAY_ICONS.len();
        let logo = LOGO_COLORS.iter().position(|(name, _)| logo_path(name) == chosen);
        // A file picked from elsewhere still gets a tile, so the choice is always in view.
        let outside = (!chosen.is_empty() && !chosen.starts_with(":/") && !presets.contains(&chosen)).then(|| file_tile(own + presets.len(), &chosen));
        // The logo tile in the chosen color; the default one while another icon is chosen.
        let shown = logo.unwrap_or(0);
        let logo_img = match LOGO_COLORS[shown].0 {
            "" => img("unisic.svg").grayscale(cfg!(debug_assertions)),
            name => img(SharedString::from(format!("logo/{name}.svg"))),
        };
        let tiles = div()
            .flex()
            .flex_wrap()
            .gap(px(SPACING_S))
            .child(tile(0, logo.is_some(), "".into()).child(logo_img.size(px(38.))).on_click(choose(logo_path(LOGO_COLORS[shown].0))))
            .children(TRAY_ICONS.iter().enumerate().map(|(i, name)| {
                // The path the original stores for a bundled icon, so an export reads the same there.
                let path = format!(":/resources/icons/{name}.svg");
                tile(i + 1, chosen == path, icon_label(&path).into())
                    .child(icon(name, 38.).text_color(tray_ink()))
                    .on_click(choose(path))
            }))
            .children(presets.iter().enumerate().map(|(i, path)| removable(own + i, path)))
            .children(outside)
            .child(
                tile(own + presets.len() + 1, false, tr("Add an icon (copies it here)").into())
                    .text_size(px(30.))
                    .text_color(TEXT_SECONDARY)
                    .child("+")
                    .on_click(cx.listener(|this, _, _, cx| this.add_tray_icon(cx))),
            );
        div().flex().flex_col().gap(px(SPACING_S)).child(tiles).when(logo.is_some(), |d| {
            // The chosen dot swells past its box: room for it before the pane's clipped edge.
            d.child(div().px(px(2.)).flex().gap(px(SPACING_S)).children(LOGO_COLORS.iter().enumerate().map(|(i, (name, color))| {
                color_dot_sized(("logo-color", key * 16 + i), *color, logo == Some(i), 20.).on_click(choose(logo_path(name)))
            })))
        })
    }

    // A picture of the icons folder deleted; the tray goes back to the logo if it was the chosen one.
    fn remove_tray_icon(&mut self, path: String, cx: &mut Context<Self>) {
        let gone = cx.background_spawn({
            let path = path.clone();
            async move { std::fs::remove_file(path) }
        });
        cx.spawn(async move |this, cx| {
            let done = gone.await;
            this.update(cx, |this, cx| {
                this.notice = Some(match done {
                    Ok(()) => {
                        if settings::get(cx).tray_icon_path() == path {
                            settings::update(cx, |s| s.set_tray_icon_path(""));
                        }
                        (tr("Icon removed").into(), false)
                    }
                    Err(_) => (arg(tr("Could not remove %1"), &[&path]), true),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // App.addTrayIcon: ask for a picture, copy it into the icons folder and choose it.
    fn add_tray_icon(&mut self, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(unisic_kit::dialog::open_file(tr("Add a tray icon"), unisic_kit::dialog::pictures(), tr("Images (*.png *.svg *.svgz *.xpm *.ico *.jpg *.jpeg *.webp)")));
        cx.spawn(async move |this, cx| {
            let Some(paths) = unisic_kit::dialog::answer(asked, cx).await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let added = cx.background_spawn(async move { added_tray_icon(&path, &tray_icons_dir()) }).await;
            this.update(cx, |this, cx| {
                this.notice = Some(match added {
                    Ok((kept, copied)) => {
                        settings::update(cx, |s| s.set_tray_icon_path(&kept));
                        // One that already lives in the folder is only chosen.
                        if copied { (tr("Icon added to your tray icons").into(), false) } else { (String::new(), false) }
                    }
                    Err(why) => (why, true),
                })
                .filter(|n| !n.0.is_empty());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn combo(&self, key: usize, options: &'static [&'static str], at: usize, bind: Bind, cx: &Context<Self>) -> ComboBox {
        if let Bind::Value(n) = bind {
            return settings::value_combo(("combo", key), cx, n, options);
        }
        let s = settings::get(cx);
        let options = match bind {
            Bind::Theme => self.themes.1,
            Bind::Mic => self.mics.1,
            Bind::Dest(_) => self.dests.1,
            Bind::Font(_) => unisic_tools::props::fonts(cx),
            Bind::Sound(_) => self.sounds.1,
            _ => options,
        };
        let at = match bind {
            Bind::Ids("ocrEngine", ids) => word_at(ids, ocr_engine(s)),
            Bind::Ids(n, ids) => word_at(ids, &text(s, n)),
            Bind::Num(n) => nearest(options, int(s, n)),
            Bind::Index(n) => (int(s, n).max(0) as usize).min(options.len().saturating_sub(1)),
            Bind::Theme => self.themes.0.iter().position(|id| *id == s.theme_name()).unwrap_or(0),
            Bind::Mic => self.mics.0.iter().position(|id| *id == s.microphone_source()).unwrap_or(0),
            Bind::Font(n) => match text(s, n) {
                font if font.is_empty() => 0,
                font => options.iter().skip(1).position(|f| *f == font).map_or(0, |i| i + 1),
            },
            Bind::Dest(n) => self.dests.0.iter().position(|id| *id == text(s, n)).unwrap_or(0),
            Bind::Sound(n) => self.sounds.0.iter().position(|id| *id == text(s, n)).unwrap_or(0),
            Bind::Gated(f, w, ids) => if flag(s, f) { word_at(ids, &text(s, w)) + 1 } else { 0 },
            _ => self.picked.get(&key).copied().unwrap_or(at),
        };
        // Names a user or a device gave are not text of the interface.
        let ours = move |ix: usize| match bind {
            Bind::Mic | Bind::Dest(_) | Bind::Font(_) | Bind::Ids("uiLanguage", _) => ix == 0,
            Bind::Theme => ix < 4,
            Bind::Sound(_) => ix < SOUND.len(),
            _ => true,
        };
        let encoders = matches!(bind, Bind::Ids("videoEncoder", _)).then_some(self.encoders);
        let label = move |ix: usize, option| match encoders {
            Some(works) if !works[ix] => t(ENCODER_OFF[ix]),
            _ if options == COMPRESSION => trc("Compression", option),
            _ if ours(ix) => t(option),
            _ => option,
        };
        let combo = combo_box(("combo", key), options, at).label(label);
        let combo = if options == migrate::APPS { combo.picture(migrate::logo) } else { combo };
        // A theme of the themes folder goes from the list it is picked in.
        let combo = if matches!(bind, Bind::Theme) { combo.removable(4, cx.listener(|this, &ix, _, cx| this.remove_theme(ix, cx))) } else { combo };
        combo.on_select(cx.listener(move |this, &ix: &usize, _, cx| {
            match bind {
                // The original ignores a pick of a hardware encoder that cannot be used.
                Bind::Ids("videoEncoder", _) if !this.encoders[ix] => {}
                Bind::Ids(n, ids) => set(cx, n, ids.get(ix).copied().unwrap_or_default()),
                Bind::Num(n) => set(cx, n, number(options[ix])),
                Bind::Index(n) => set(cx, n, ix as i32),
                Bind::Font(n) => set(cx, n, if ix == 0 { "" } else { options[ix] }),
                Bind::Dest(n) => set(cx, n, this.dests.0.get(ix).cloned().unwrap_or_default()),
                Bind::Sound(n) => set(cx, n, this.sounds.0.get(ix).cloned().unwrap_or_default()),
                Bind::Gated(f, _, _) if ix == 0 => set(cx, f, false),
                Bind::Gated(f, w, ids) => drop(settings::update(cx, |s| s.set(f, true.into()) | s.set(w, ids.get(ix - 1).copied().unwrap_or_default().into()))),
                Bind::Mic => {
                    let id = this.mics.0.get(ix).cloned().unwrap_or_default();
                    settings::update(cx, |s| s.set_microphone_source(&id));
                }
                Bind::Theme => {
                    let id = this.themes.0.get(ix).cloned().unwrap_or_default();
                    settings::update(cx, |s| s.set_theme_name(&id));
                }
                _ => drop(this.picked.insert(key, ix)),
            }
            cx.notify();
        }))
    }

    fn field(
        &self,
        id: (&'static str, usize),
        shown: &'static str,
        placeholder: impl Into<SharedString>,
        bind: Bind,
        cx: &Context<Self>,
    ) -> TextField {
        let Bind::Text(n) = bind else { return text_field(id, shown, placeholder, "") };
        let id = (id.0, id.1 + self.imports * IMPORT_IDS);
        if n == "filenameTemplate" {
            return token_field(id, text(settings::get(cx), n), filename::pills, placeholder, "").over(&self.template).on_change(move |t, _, cx| set(cx, n, t));
        }
        text_field(id, text(settings::get(cx), n), placeholder, "").on_change(move |t, _, cx| set(cx, n, t))
    }

    // UVarBar: the template's variables as chips, floating under the field while it has
    // the keyboard, so nothing below moves. A chip types its token at the caret.
    // shortcut: always under the field, not pulled back into the pane when the field is at its bottom edge; clamp it if the field ever moves to the end of a pane.
    fn var_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.template.read(cx).focused(window) {
            return None;
        }
        let chips = filename::VARS.iter().enumerate().map(|(i, (token, label))| {
            let input = self.template.clone();
            mark(
                div().child(
                    div()
                        .id(("var-chip", i))
                        .role(gpui::Role::Button)
                        .aria_label(trc("FilenameTemplate", label))
                        .h(px(28.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(DIVIDER)
                        .bg(control_fill(rgb(SURFACE)))
                        .hover_fade(|d| d.bg(control_fill(rgb(SURFACE_HI))))
                        .text_size(px(FONT_S))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(TEXT_SECONDARY)
                        .cursor_pointer()
                        .child(trc("FilenameTemplate", label))
                        .on_click(move |_, window, cx| input.update(cx, |i, cx| i.insert_token(token, 0, window, cx))),
                ),
                format!("var.{token}"),
            )
        });
        Some(deferred(
            div()
                .absolute()
                .top(px(40. + SPACING_XS))
                .left_0()
                .w_full()
                .p(px(SPACING_S))
                .flex()
                .flex_wrap()
                .gap(px(SPACING_XS))
                .rounded(px(RADIUS_M))
                .bg(rgb(SURFACE))
                .border_1()
                .border_color(DIVIDER)
                .occlude()
                .children(chips),
        ))
    }

    fn updates(&self, cx: &App) -> Div {
        let Some(up) = cx.try_global::<Updater>() else { return div() };
        let buttons = update_buttons(up).into_iter().enumerate().map(|(i, (text, on))| {
            let run: fn(&mut App) = match text.as_str() {
                "Restart now" => unisic_shell::update::restart,
                _ => unisic_update::download_and_install,
            };
            // The fixed texts are sources; the download's progress is translated already.
            let text = unisic_i18n::translation("SettingsPage", "", &text).map_or(text, str::to_owned);
            let b = button(("update", i), text, "", Variant::Filled, false);
            if on { b.on_click(move |_, _, cx| run(cx)).into_any_element() } else { disabled(b, 0.4).into_any_element() }
        });
        let note = update_note(&up.install);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(SPACING_S))
            .when(!up.status.is_empty(), |d| d.child(small_text(up.status.clone(), TEXT_TERTIARY.rgba())))
            .when(up.available, |d| {
                d.child(div().w_full().text_size(px(FONT_M)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(ACCENT)).child(arg(tr("Version %1 is available"), &[&up.latest])))
                    .child(div().flex().gap(px(SPACING_M)).children(buttons))
                    .when(!note.is_empty(), |d| d.child(small_text(note, TEXT_TERTIARY.rgba())))
            })
    }

    // `name` is the row's label: what a screen reader calls a control without words of its own.
    #[allow(clippy::too_many_arguments)]
    fn control(&self, key: usize, ctl: Ctl, bind: Bind, live: bool, name: &'static str, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = settings::get(cx);
        Some(match ctl {
            Ctl::None | Ctl::Watermark | Ctl::AppAudio | Ctl::Tools | Ctl::Pad => return None,
            Ctl::PickImage => {
                let Bind::Text(name) = bind else { return None };
                let label = if text(s, name).is_empty() { tr("Choose image…") } else { tr("Change image…") };
                button(("button", key), label, "", Variant::Tonal, true)
                    .when(live, |b| b.on_click(cx.listener(move |this, _, _, cx| this.pick_image(name, cx))))
                    .into_any_element()
            }
            Ctl::Shell(opt) => {
                let options = cx.try_global::<Shell>().map(|s| s.options.clone());
                let checked = options.as_ref().is_some_and(|o| match opt {
                    ShellOpt::CloseToTray => o.close_to_tray,
                    ShellOpt::Autostart => o.autostart,
                });
                // Nie na tym systemie: przelacznik zostaje, wylaczony.
                let can = options.is_some() && (matches!(opt, ShellOpt::CloseToTray) || autostart::SUPPORTED);
                let sw = switch(("switch", key), checked).aria_label(name).aria_disabled(!(live && can)).when(live && can, |d| {
                    d.on_click(move |_, _, cx| {
                        let mut options = cx.global::<Shell>().options.clone();
                        match opt {
                            ShellOpt::CloseToTray => options.close_to_tray = !checked,
                            ShellOpt::Autostart => options.autostart = !checked,
                        }
                        unisic_shell::set_options(options, cx);
                    })
                });
                if can { sw.into_any_element() } else { disabled(div().child(sw), 0.5).into_any_element() }
            }
            Ctl::Switch(default) => {
                let checked = match bind {
                    Bind::Flag(n) => flag(s, n),
                    Bind::Both(ns) => ns.iter().any(|n| flag(s, n)),
                    _ => default != self.flipped.contains(&key),
                };
                switch(("switch", key), checked)
                    .aria_label(name)
                    .aria_disabled(!live)
                    .when(live, |d| {
                        d.on_click(cx.listener(move |this, _, _, cx| {
                            match bind {
                                Bind::Flag(n) => set(cx, n, !checked),
                                Bind::Both(ns) => drop(settings::update(cx, |s| ns.iter().fold(false, |c, n| s.set(n, (!checked).into()) | c))),
                                _ => {
                                    if !this.flipped.remove(&key) {
                                        this.flipped.insert(key);
                                    }
                                }
                            }
                            cx.notify();
                        }))
                    })
                    .into_any_element()
            }
            Ctl::Combo(options, at, w) => self.combo(key, options, at, bind, cx).inert(!live).w(px(w)).aria_label(name).into_any_element(),
            Ctl::Cap(what) => {
                let has = dev::capable(what);
                div().text_size(px(FONT_L)).text_color(if has { rgb(ACCENT) } else { TEXT_TERTIARY.rgba() }).child(if has { "✓" } else { "-" }).into_any_element()
            }
            Ctl::Version => version_button(key).into_any_element(),
            // Nothing to reset while the default icon is the chosen one.
            Ctl::Button("Reset", ..) if s.tray_icon_path().is_empty() => return None,
            // App.instantReplayActive, kept by page-record; the clicks run its hotkey actions.
            Ctl::Button("Start", ..) => {
                let text = if replay_active(cx) { trc("SettingsPage", "Stop") } else { trc("SettingsPage", "Start") };
                let b = button(("button", key), text, "", Variant::Tonal, true)
                    .min_w(px(110.))
                    .when(live, |b| b.on_click(|_, _, cx| unisic_shell::dispatch(Action::ReplayToggle, cx)));
                mark(div().child(b), format!("replay-{text}")).into_any_element()
            }
            Ctl::Button("Save clip", ..) if live && replay_active(cx) => {
                let b = button(("button", key), tr("Save clip"), "", Variant::Filled, true)
                    .min_w(px(110.))
                    .on_click(|_, _, cx| unisic_shell::dispatch(Action::InstantReplay, cx));
                mark(div().child(b), "replay-save".into()).into_any_element()
            }
            Ctl::Button("Create theme", ..) => {
                let b = button(("button", key), t("Create theme"), "", Variant::Tonal, true);
                if self.maker.is_some() { disabled(b, 0.4).into_any_element() } else { b.on_click(cx.listener(|this, _, _, cx| this.open_maker(cx))).into_any_element() }
            }
            Ctl::Button("Save clip", ..) => disabled(button(("button", key), tr("Save clip"), "", Variant::Filled, true).min_w(px(110.)), 0.4).into_any_element(),
            Ctl::Button("Check now", ..) => {
                let up = cx.try_global::<Updater>();
                let text = if up.is_some_and(|up| up.busy() && !up.downloading) { tr("Checking…") } else { tr("Check now") };
                let b = button(("button", key), text, "", Variant::Tonal, true);
                if live && up.is_some_and(|up| !up.busy()) { b.on_click(|_, _, cx| unisic_update::check(true, |_, _| {}, cx)).into_any_element() } else { disabled(b, 0.4).into_any_element() }
            }
            Ctl::Button("Listen", ..) => {
                let running = self.monitor.is_some();
                let (text, icon_name, variant) = if running { (trc("SettingsPage", "Stop"), "stop", Variant::Filled) } else { (tr("Listen"), "play", Variant::Tonal) };
                button(("button", key), text, icon_name, variant, true)
                    .on_click(cx.listener(move |this, _, _, cx| if running { this.monitor_stop(cx) } else { this.monitor_start(cx) }))
                    .into_any_element()
            }
            Ctl::Button(text, icon_name, variant, w) => button(("button", key), t(text), icon_name, variant, true)
                .min_w(px(w))
                // The two buttons of "Themes folder"; the others wait for their subsystems.
                .when(text == "Refresh", |b| b.on_click(cx.listener(|this, _, _, cx| {
                    audio::forget_tools();
                    this.refresh_mics(cx)
                })))
                .when(text == "Reload", |b| b.on_click(|_, _, cx| settings::reload_theme(cx)))
                // The app is the one picked in the combo of the same pair.
                .when(text == "Import", |b| {
                    let app = migrate::APPS[key.checked_sub(PAIR_SECOND).and_then(|combo| self.picked.get(&combo)).copied().unwrap_or(0)];
                    b.aria_label(arg(tr("Import from %1"), &[&app])).on_click(cx.listener(move |this, _, _, cx| this.import_foreign(app, cx)))
                })
                .when(text == "Browse themes", |b| b.on_click(|_, _, cx| cx.open_url("https://unisic.app/themes/")))
                .when(text == "Open folder with icons", |b| {
                    b.on_click(|_, _, cx| {
                        let dir = tray_icons_dir();
                        match std::fs::create_dir_all(&dir) {
                            Ok(()) => cx.open_with_system(&dir),
                            Err(why) => eprintln!("unisic: {}: {why}", dir.display()),
                        }
                    })
                })
                // App.clearTrayIcon.
                .when(text == "Reset", |b| b.on_click(|_, _, cx| {
                    settings::update(cx, |s| s.set_tray_icon_path(""));
                }))
                .when(text == "Open themes folder", |b| {
                    b.on_click(|_, _, cx| {
                        let dir = themes::themes_dir();
                        match themes::make_folder(&dir) {
                            Ok(()) => {
                                settings::reload_theme(cx);
                                cx.open_with_system(&dir);
                            }
                            Err(why) => eprintln!("unisic: {}: {why}", dir.display()),
                        }
                    })
                })
                // Jedyne przyciski z dzialaniem: te, ktore obsluguje powloka.
                .when(text == "Copy diagnostics", |b| {
                    b.on_click(|_, _, cx| dialogs::copy_diagnostics(false, cx))
                })
                .when(text == "Run system check", |b| b.on_click(|_, _, cx| dialogs::show(dialogs::Dialog::SystemCheck, cx)))
                .when(text == "Show welcome screen", |b| b.on_click(|_, _, cx| dialogs::show(dialogs::Dialog::Welcome, cx)))
                .into_any_element(),
            // The activity log's three: view, copy with the diagnostics, show the file.
            Ctl::Icons(names @ ["magnify", ..]) => div()
                .flex()
                .gap(px(SPACING_S))
                .children(names.iter().zip([tr("View log"), tr("Copy with log"), tr("Show log file")]).enumerate().map(|(i, (n, tip))| {
                    let button = icon_button(("icon-button", key * 10 + i), n, 15., false).size(px(34.)).aria_label(tip).on_click(move |_, _, cx| match i {
                        0 => dialogs::show(dialogs::Dialog::Log, cx),
                        1 => dialogs::copy_diagnostics(true, cx),
                        _ => unisic_shell::logview::show_log_file(cx),
                    });
                    tipped(button, tip, key * 10 + i)
                }))
                .into_any_element(),
            // The statistics' two: show unisic.stats, open the page that charts it.
            Ctl::Icons(names @ ["folder-open", "globe"]) => {
                let file = self.stats.as_ref().map(|s| s.1.clone());
                div()
                    .flex()
                    .gap(px(SPACING_S))
                    .children(names.iter().zip([tr("Show statistics file"), tr("Open unisic.app/stats")]).enumerate().map(|(i, (n, tip))| {
                        let file = file.clone();
                        let button = icon_button(("icon-button", key * 10 + i), n, 15., false).size(px(34.)).aria_label(tip).on_click(move |_, _, cx| match (i, &file) {
                            (0, Some(file)) => cx.reveal_path(file),
                            (0, None) => {}
                            _ => cx.open_url("https://unisic.app/stats/"),
                        });
                        tipped(button, tip, key * 10 + i)
                    }))
                    .into_any_element()
            }
            // A sound row's Preview, off while its cue is, and Add custom sound.
            Ctl::Icons(names @ ["play", "list-add"]) => {
                let Bind::Sound(n) = bind else { return None };
                let off = text(s, n) == "off";
                div()
                    .flex()
                    .gap(px(SPACING_S))
                    .children(names.iter().zip([tr("Preview"), tr("Add custom sound")]).enumerate().map(|(i, (icon, tip))| {
                        let id = ("icon-button", key * 10 + i);
                        if i == 0 && off {
                            return icon_button_inert(id, icon, 15.).size(px(34.)).aria_label(tip).into_any_element();
                        }
                        let button = icon_button(id, icon, 15., false).size(px(34.)).aria_label(tip).on_click(cx.listener(move |this, _, _, cx| match i {
                            0 => unisic_shell::sound::preview(n, cx),
                            _ => this.add_sound(n, cx),
                        }));
                        tipped(button, tip, key * 10 + i)
                    }))
                    .into_any_element()
            }
            Ctl::Icons(names) => div()
                .flex()
                .gap(px(SPACING_S))
                .children(names.iter().enumerate().map(|(i, n)| disabled(icon_button(("icon-button", key * 10 + i), n, 15., false).size(px(34.)), 0.4)))
                .into_any_element(),
            Ctl::Slider(ratio, w) => {
                let Bind::Level(n) = bind else { return Some(slider(("slider", key), ratio).w(px(w)).named(name, (0., 100.), 1.).inert(!live).into_any_element()) };
                let (lo, hi) = range(n);
                slider(("slider", key), (int(s, n) - lo) as f32 / (hi - lo) as f32)
                    .w(px(w))
                    .named(name, (lo as f32, hi as f32), 1.)
                    .inert(!live)
                    .on_change(move |r, _, cx| set(cx, n, lo + (r * (hi - lo) as f32).round() as i32))
                    .into_any_element()
            }
            Ctl::PathRow(shown, placeholder, label) => div()
                .w(px(ctl_width(ctl)))
                .flex()
                .items_center()
                .gap(px(SPACING_M))
                .child(
                    self.field(("path", key), shown, path_placeholder(bind, placeholder, s), bind, cx)
                        .masked(bind.setting() == Some("steamGridDbKey"))
                        .aria_label(name)
                        .w_full()
                        .flex_1(),
                )
                .child(button(("button", key), t(label), "", Variant::Tonal, false).w(px(110.)).on_click(move |_, _, cx| {
                    let s = settings::get(cx);
                    let or = |a: String, b: String| if a.trim().is_empty() { b } else { a };
                    // App.openDirectory: the folder a save would go to, made if nothing was saved yet.
                    let dir = match bind.setting() {
                        Some("steamGridDbKey") => return cx.open_url("https://www.steamgriddb.com/profile/preferences/api"),
                        Some("videoSaveDirectory") => s.video_save_directory(),
                        Some("clipSaveDirectory") => or(s.clip_save_directory(), s.video_save_directory()),
                        Some("clipSessionDirectory") => or(s.clip_session_directory(), or(s.clip_save_directory(), s.video_save_directory())),
                        _ => s.save_directory(),
                    };
                    match std::fs::create_dir_all(&dir) {
                        Ok(()) => cx.open_with_system(Path::new(&dir)),
                        Err(why) => eprintln!("unisic: {dir}: {why}"),
                    }
                }))
                .into_any_element(),
            Ctl::Field(shown, placeholder, w) => {
                let field = self.field(("field", key), shown, t(placeholder), bind, cx).inert(!live).when(!name.is_empty(), |d| d.aria_label(name)).map(|d| if w > 0. { d.w(px(w)) } else { d.w_full() });
                if !matches!(bind, Bind::Text("filenameTemplate")) {
                    return Some(field.into_any_element());
                }
                div().relative().w_full().child(field).children(self.var_bar(window, cx)).into_any_element()
            }
            Ctl::Keys(_) if bind.setting().is_some() => return self.control(key, Ctl::Combo(REPLAY_LENGTHS, 0, 130.), bind, live, name, window, cx),
            // The setting belongs to the first of the two; a sound row's buttons act on it.
            Ctl::Pair(a, b) => div()
                .flex()
                .items_center()
                .gap(px(SPACING_S))
                .children(self.control(key, *a, bind, live, name, window, cx))
                .children(self.control(key + PAIR_SECOND, *b, if matches!(bind, Bind::Sound(_)) { bind } else { Bind::None }, live, name, window, cx))
                .into_any_element(),
            Ctl::Task(dest) => {
                // taskPresetCard.usesUpload.
                let task = bind.setting().map(|n| text(s, n)).unwrap_or_default();
                let uploads = task == "default" || task == "all" || task.contains("upload");
                let to = mark(div().child(self.combo(key + PAIR_SECOND, TASK_DEST, 0, Bind::Dest(dest), cx).inert(!(uploads && live)).w(px(150.)).aria_label(name)), dest.to_owned());
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACING_S))
                    .child(self.combo(key, TASK, 0, bind, cx).inert(!live).w(px(150.)).aria_label(name))
                    .child(if uploads && live { to } else { disabled(to, 0.5) })
                    .into_any_element()
            }
            Ctl::Dots(colors, active) => {
                let chosen = match bind {
                    Bind::Color(n) => text(s, n),
                    _ => format!("#{:06X}", colors.get(active).copied().unwrap_or(0)),
                };
                div()
                    .flex()
                    .gap(px(6.))
                    .children(colors.iter().enumerate().map(|(i, &c)| {
                        let hex = format!("#{c:06X}");
                        color_dot(("dot", key * 8 + i), c, hex.eq_ignore_ascii_case(&chosen)).when_some(
                            match bind {
                                Bind::Color(n) => Some(n),
                                _ => None,
                            },
                            |d, n| d.on_click(move |_, _, cx| set(cx, n, hex.clone())),
                        )
                    }))
                    // Any color, not just the dots: the recording halo, which must contrast
                    // with whatever is recorded, and the watermark, which may be a brand's.
                    .when_some(more_colors(bind), |d, n| {
                        let more = icon_button(("more-colors", key), "color-picker", 16., false)
                            .size(px(30.))
                            .aria_label(tr("More colors"))
                            .on_click(cx.listener(|this, _, _, cx| this.open_picker(n, cx)));
                        d.items_center().child(mark(div().child(more), "moreColors".to_owned()))
                    })
                    .into_any_element()
            }
            _ => return None,
        })
    }

    // The rows a search found, in place of the panes.
    fn results(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let found = search(&self.query, cx);
        div()
            .id("results")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .ml(px(24.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(SPACING_S))
            .pb(px(SPACING_XL))
            .when(found.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(FONT_M))
                        .text_color(TEXT_TERTIARY)
                        .child(arg(tr("No settings match “%1”"), &[&self.query])),
                )
            })
            .children(found.into_iter().map(|(tab, _, key, label)| {
                let (place, icon_name) = TABS[tab];
                let place = t(place);
                mark(div(), format!("result-{label}")).child(
                    div()
                        .id(("result", key))
                        .role(gpui::Role::ListItem)
                        .aria_label(label)
                        .aria_description(place)
                        .h(px(46.))
                        .flex_none()
                        .px(px(SPACING_M))
                        .flex()
                        .items_center()
                        .gap(px(SPACING_M))
                        .rounded(px(RADIUS_M))
                        .bg(card_fill(rgb(SURFACE)))
                        .border_1()
                        .border_color(rim(ACCENT_10))
                        .hover_fade(|d| d.bg(card_fill(rgb(SURFACE_TOP))))
                        .cursor_pointer()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(TEXT_PRIMARY))
                                .child(label),
                        )
                        .child(icon(icon_name, 14.).text_color(TEXT_SECONDARY))
                        .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(place))
                        .on_click(cx.listener(move |this, _, _, cx| this.jump(tab, key, cx)))
                        .tab_stop(0., RADIUS_M - 1.),
                )
            }))
    }

    // Why settings will not persist, and what the last import or export did.
    fn notices(&self, cx: &Context<Self>) -> Vec<(String, bool)> {
        let s = settings::get(cx);
        let mut out = vec![];
        // Under the banner, which says what to do: what exactly went wrong.
        if let Some(why) = s.problem() {
            out.push((why.to_owned(), true));
        }
        out.extend(self.notice.clone());
        out
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.watch_apps(window, cx);
        if self.theme_files != settings::theme_files(cx) {
            self.theme_files = settings::theme_files(cx);
            (self.themes, self.rejected) = (theme_list(), themes::rejected());
        }
        if self.maker.is_some() && (TABS[self.tab].0 != "Appearance" || !self.query.is_empty()) {
            self.close_maker(cx);
        }
        if std::mem::take(&mut self.dev_record) {
            window.defer(cx, hotkeys::dev_record);
        }
        let compact = page_size(window).1 < 760.;
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(px(if compact { 20. } else { 28. }))
            .px(px(40.))
            .pb(px(SPACING_L))
            .line_height(relative(1.3))
            // Enter leaves a text field, and so does a press anywhere but on it: a press on
            // the field focuses it again, and the variable bar occludes the page.
            .on_key_down(|e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "enter" {
                    unisic_kit::input::leave_text_field(window, cx);
                }
            })
            .capture_any_mouse_down(|_, window, cx| unisic_kit::input::leave_text_field(window, cx))
            .child(self.header(cx))
            // persistWarn: nothing sticks across launches, and where to fix it.
            .when(settings::get(cx).problem().is_some(), |d| {
                let dir = unisic_settings::config_dir();
                d.child(
                    div()
                        .mt(px(if compact { 18. } else { 24. }))
                        .p(px(SPACING_M))
                        .rounded(px(RADIUS_M))
                        .bg(gpui::Rgba { a: 0.15, ..rgb(DANGER) })
                        .border_1()
                        .border_color(rgb(DANGER))
                        .text_size(px(FONT_S + 1.))
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(arg(tr("⚠ Settings can't be saved. Your config file is not writable, so changes reset every launch. Fix its permissions:\n    sudo chown -R $USER %1"), &[&dir.display()])),
                )
            })
            .children(self.notices(cx).into_iter().map(|(text, bad)| {
                div()
                    .mt(px(SPACING_S))
                    .text_size(px(FONT_S))
                    .text_color(if bad { rgb(DANGER) } else { TEXT_SECONDARY.rgba() })
                    .child(text)
            }))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .mt(px(if compact { 18. } else { 24. }))
                    .flex()
                    .child(self.rail(cx))
                    .map(|d| if self.query.is_empty() { d.child(self.pane(window, cx)) } else { d.child(self.results(cx)) }),
            )
            .children(self.help.clone().map(|(title, text)| self.help_dialog(title, text, false, window, cx)))
            .when(self.bg_delete, |d| {
                let text = tr("The model and any ONNX Runtime that Unisic downloaded are removed. Remove background needs them downloaded again.");
                d.child(self.help_dialog(tr("Delete the background removal files?").into(), text.into(), true, window, cx))
            })
            .children(self.picker.as_ref().map(|p| self.color_popup(p, window, cx)))
    }
}

// UColorPopup's state: the setting it writes, hue, saturation and value from 0 to 1,
// the part a held press is moving (the hue strip, or the square), and a count of the
// changes that did not come from the hex field, which then shows the new colour.
struct Picker {
    target: PickFor,
    hsv: [f32; 3],
    drag: Option<bool>,
    moved: usize,
}

// What the color popup sets: a setting, or one color of the theme being made.
#[derive(Clone, Copy)]
enum PickFor {
    Setting(&'static str),
    Theme(usize),
}

// The theme maker while it is open: what the theme will be, shown on the whole app.
// ponytail: only the eight colors a theme file must give; the ~36 overrides stay for
// hand edits of the file, add rows for them if people ask.
struct Maker {
    name: String,
    dark: bool,
    colors: [u32; 8],
}

impl Maker {
    // The labels of themes::REQUIRED, in its order.
    const LABELS: [&str; 8] = ["Primary", "Secondary", "Tertiary", "Accent", "Background", "Cards", "Text", "Text on accent"];

    fn def(&self) -> themes::Def {
        let name = self.name.trim();
        themes::Def::of(if name.is_empty() { t("My theme") } else { name }, self.dark, self.colors)
    }
}

// A theme link of the website: its theme being looked up, why that failed, or the theme.
enum Link {
    Loading { _task: Task<()> },
    Failed(String),
    Asks(themes::Shared),
}

// The theme a link asks for: its colors, its name, who made it, dark or light.
fn theme_line(def: &themes::Def, by: &str) -> Div {
    let colors = def.expand();
    let strip = div().flex().flex_none().rounded(px(RADIUS_S)).overflow_hidden().border_1().border_color(DIVIDER).children(
        [themes::Token::Background, themes::Token::Surface, themes::Token::Primary, themes::Token::Accent]
            .map(|token| div().size(px(18.)).bg(rgb(colors.get(token) & 0xFF_FFFF))),
    );
    let mode = if def.is_dark { t("Dark") } else { t("Light") };
    div()
        .flex()
        .items_center()
        .gap(px(SPACING_M))
        .child(strip)
        .child(div().flex_1().min_w_0().truncate().text_size(px(FONT_M)).text_color(rgb(TEXT_PRIMARY)).child(def.name.clone()))
        .child(div().flex_none().text_size(px(FONT_S)).text_color(TEXT_SECONDARY.rgba()).child(format!("{by}  {mode}")))
}

// The gallery's index, from the unisic-themes repository every Unisic app reads.
const GALLERY_URL: &str = "https://raw.githubusercontent.com/unisic/unisic-themes/main/index.json";
// Another index, such as a local one while a gallery change is tried out.
const GALLERY_ENV: &str = "UNISIC_THEMES_URL";
// Some 600 bytes a theme: room for the 500 the page reads.
const GALLERY_LIMIT: u64 = 1 << 20;

// The gallery's theme `id`, or a sentence on why there is none.
fn fetch_theme(id: &str) -> Result<themes::Shared, String> {
    let list = fetch_gallery().map_err(|e| arg(tr("The gallery could not be loaded: %1"), &[&e]))?;
    list.into_iter().find(|theme| theme.id == id).ok_or_else(|| arg(tr("The theme “%1” is not in the gallery."), &[&id]))
}

fn fetch_gallery() -> Result<Vec<themes::Shared>, String> {
    let url = std::env::var(GALLERY_ENV).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| GALLERY_URL.to_owned());
    let (status, body) = unisic_update::get(&url, Some("application/json"), GALLERY_LIMIT)?;
    if !(200..300).contains(&status) {
        return Err(arg(tr("the server answered HTTP %1"), &[&status]));
    }
    themes::parse_shared(&String::from_utf8_lossy(&body))
}

const PICKER_W: f32 = 240.;

// What plays the microphone back: ffmpeg from pulse to pulse, or on Windows, whose ffmpeg
// has no audio output, a WASAPI thread.
#[cfg(not(windows))]
type Playback = std::process::Child;
#[cfg(windows)]
type Playback = unisic_record::win::audio::Monitor;

#[cfg(not(windows))]
fn playback_start(device: &str, volume: i32) -> Result<Playback, String> {
    std::process::Command::new("ffmpeg")
        .args(monitor_args(device, volume))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| tr("ffmpeg could not be started").into())
}

#[cfg(windows)]
fn playback_start(device: &str, volume: i32) -> Result<Playback, String> {
    Playback::start(device, volume)
}

// What the playback said when it ended on its own; None while it plays.
#[cfg(not(windows))]
fn playback_ended(child: &mut Playback) -> Option<String> {
    child.try_wait().ok().flatten()?;
    let mut said = String::new();
    if let Some(mut err) = child.stderr.take() {
        std::io::Read::read_to_string(&mut err, &mut said).ok();
    }
    Some(said)
}

#[cfg(windows)]
fn playback_ended(playback: &mut Playback) -> Option<String> {
    playback.ended()
}

#[cfg(not(windows))]
fn playback_stop(mut child: Playback) {
    child.kill().ok();
    child.wait().ok();
}

// Dropping it stops the thread and joins it.
#[cfg(windows)]
fn playback_stop(_: Playback) {}

// What ffmpeg said last: its first line without the "[pulse @ 0x..]" head, 200 characters at most.
fn monitor_failure(stderr: &str) -> String {
    let first = stderr.trim().lines().next().unwrap_or("");
    let first = match first.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((_, said)) => said.trim_start(),
        None => first,
    };
    if first.is_empty() { tr("The microphone stopped").into() } else { first.chars().take(200).collect() }
}

impl Drop for SettingsPage {
    fn drop(&mut self) {
        if let Some((playback, ..)) = self.monitor.take() {
            playback_stop(playback);
        }
    }
}

// A group holds fewer rows than this, so the second control of a Pair takes a key no row has.
const PAIR_SECOND: usize = 500;

// A 34 px icon button with its tooltip on hover.
fn tipped(button: impl IntoElement, tip: &'static str, key: usize) -> AnyElement {
    // The tip is made for a 40 px anchor; this box centres one on the 34 px button.
    let anchor = div().absolute().top(px(-3.)).left(px(-3.)).size(px(40.));
    div()
        .relative()
        .child(button)
        .fade(("icon-tip", key), 0., ANIM_FAST, move |d, _, h| d.when(h > 0., |d| d.child(anchor.child(hover_tip(tip.into(), h)))))
        .into_any_element()
}

// Grupy panelu Hotkeys (SettingsPage.qml visible:): klawisze tam, gdzie jest backend albo
// magazyn skrotow pulpitu, presety tylko z backendem, ostatnia grupa tylko bez backendu.
fn shown(g: &Group, cx: &gpui::App) -> bool {
    let has = |f: fn(&Ctl) -> bool| g.rows.iter().any(|r| f(&r.ctl));
    if g.title == NO_HOTKEYS {
        binder::unavailable(cx)
    } else if g.title == OCR_GROUP {
        OCR_ENGINES.len() > 1 && !unisic_ocr::paddle_only()
    } else if g.title == BG_REMOVAL {
        // macOS: Vision does it, so there is nothing to download or set.
        background::available() && !background::system()
    } else if has(|c| matches!(c, Ctl::Task(_))) {
        !binder::unavailable(cx)
    } else if g.rows.iter().all(hotkey) {
        group_rows(g, keys_shown(cx), pad_blocked(cx).is_some()).next().is_some()
    } else {
        true
    }
}

fn hotkey(r: &Row) -> bool {
    matches!(r.ctl, Ctl::Keys(_) | Ctl::HotkeyHead | Ctl::Pad)
}

/// A group's rows without the head of the key bindings where no keys can be bound, and
/// with the devices' warning only while there is one. The hotkey rows always stay: mouse
/// buttons are bound in them on every system.
fn group_rows(g: &Group, keys: bool, pad_blocked: bool) -> impl Iterator<Item = (usize, &'static Row)> + use<> {
    g.rows.iter().enumerate().filter(move |(_, r)| match r.ctl {
        Ctl::Pad => pad_blocked,
        Ctl::HotkeyHead => keys,
        _ => true,
    })
}

const BG_REMOVAL: &str = "Background removal";

const NO_HOTKEYS: &str = "Global hotkeys unavailable on this desktop";

fn key(tab: usize, g: usize, i: usize) -> usize {
    tab * 1_000_000 + g * 1_000 + i
}

// Baner "Support Unisic" na gorze panelu General.
fn banner(key: usize, r: &'static Row, text: &'static str, icon_name: &'static str) -> Div {
    div()
        .w_full()
        .p(px(SPACING_L))
        .flex()
        .items_center()
        .gap(px(SPACING_L))
        .rounded(px(RADIUS_M))
        .bg(ACCENT_12)
        .border_1()
        .border_color(ACCENT_45)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).child(t(r.label)))
                .child(div().text_size(px(FONT_S)).text_color(TEXT_SECONDARY).child(t(r.help))),
        )
        .child(button(("button", key), t(text), icon_name, Variant::Filled, false).on_click(|_, _, cx| cx.open_url("https://github.com/sponsors/D3anDark")))
}

// shortcut: prog liczony dla domyslnego okna 1060 px (panel 679 px, glowa 655 px); mierzyc slot, gdy okno sie zmienia.
const STACK_AT: f32 = (655. - SPACING_M) / 2.;

// Nominalna szerokosc kontrolki; przyciski szacowane po 7 px na znak.
fn ctl_width(ctl: Ctl) -> f32 {
    match ctl {
        Ctl::Switch(_) | Ctl::Shell(_) => 50.,
        Ctl::Combo(_, _, w) | Ctl::Slider(_, w) | Ctl::Field(_, _, w) => w,
        Ctl::PathRow(..) => 420.,
        Ctl::Button(t, i, _, w) => (t.len() as f32 * 7. + 28. + if i.is_empty() { 0. } else { 23. }).max(w),
        Ctl::Icons(n) => n.len() as f32 * (34. + SPACING_S) - SPACING_S,
        // The halo's row has "More colors" after the dots; the width is only compared with half a card.
        Ctl::Dots(c, _) => c.len() as f32 * 32. - 6. + 36.,
        Ctl::Pair(a, b) => ctl_width(*a) + SPACING_S + ctl_width(*b),
        Ctl::Task(_) => 150. + SPACING_S + 150.,
        _ => 0.,
    }
}

// Ikony z resources/icons/tray w kolejnosci QDir (po nazwie); App.trayIconThumb barwi je jednym kolorem.
// shortcut: .xpm and .ico are listed as in the original but do not decode here, so
// such a tile is empty and choosing it is refused; add decoders if anyone uses them.
const TRAY_ICON_TYPES: [&str; 8] = ["png", "svg", "svgz", "xpm", "ico", "jpg", "jpeg", "webp"];
const TRAY_ICONS: [&str; 4] = ["tray/logo-lens", "tray/logo-mark", "tray/recording-screen", "tray/recording"];
// The logo and its other colors (assets/logo), with the color of a blade for its dot.
const LOGO_COLORS: [(&str, u32); 7] = [
    ("", 0xA487C0),
    ("logo-blue", 0x87A2C0),
    ("logo-teal", 0x87C0C0),
    ("logo-green", 0x8ABD9B),
    ("logo-amber", 0xC0A987),
    ("logo-rose", 0xC08794),
    ("logo-graphite", 0xA4A1A6),
];

// The trayIconPath of the logo in a color of LOGO_COLORS; the default logo is empty.
fn logo_path(name: &str) -> String {
    if name.is_empty() { String::new() } else { format!(":/resources/icons/logo/{name}.svg") }
}

fn small_text(text: impl Into<SharedString>, color: Rgba) -> Div {
    div().w_full().text_size(px(FONT_S)).text_color(color).child(text.into())
}

const CAPTURE: &[Group] = &[
    Group {
        title: "Taking a screenshot",
        rows: &[
            row("line-timer", "Capture delay", "Waits this long before taking the capture.", Ctl::Combo(DELAY, 0, 130.)).more().set(Bind::Value("captureDelayMs")),
            row(
                "line-eye-off",
                "Hide Unisic while capturing",
                "Keeps the Unisic window out of screenshots and recordings.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("hideWindowOnCapture")),
            row("line-cursor", "Include mouse cursor", "Draws the mouse pointer into the capture.", Ctl::Switch(false)).more().set(Bind::Flag("includeCursor")).live("?cursor|?dev"),
            row(
                "line-monitor",
                "What a full screen screenshot includes",
                "What the full-screen capture takes: every monitor, or the one under the cursor.",
                Ctl::Combo(MONITORS, 0, 200.),
            )
            .more().set(Bind::Ids("fullscreenScope", &["workspace", "screen"])),
            row(
                "line-click",
                "Take the screenshot when the mouse button is released",
                "Let go of the mouse button and the screenshot is taken at once, with no Enter or double-click.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("captureOnRelease")),
            row(
                "window",
                "Auto-detect windows",
                "Hover a window in the selection overlay to highlight it, and click to capture it.",
                Ctl::Switch(true),
            )
            .set(Bind::Flag("detectWindows")).needs("?window-detect").hint("GNOME Wayland hides window geometry from apps. Supporting this on GNOME requires a GNOME Shell extension — contributions welcome."),
            row(
                "select-rectangular",
                "Auto-detect window areas",
                "Also highlight panels, toolbars and controls inside windows.",
                Ctl::Combo(DETECT_CONTROLS, 1, 130.),
            )
            .more().set(Bind::Ids("detectControls", DETECT_CONTROLS_IDS)).needs("detectWindows,?window-detect").hint("GNOME Wayland hides window geometry from apps. Supporting this on GNOME requires a GNOME Shell extension — contributions welcome."),
            row(
                "line-rect",
                "Remember the last selected area",
                "The selection overlay opens with your last region already selected.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("rememberRegion")),
            row(
                "line-moon",
                "Do not disturb while capturing",
                "Temporarily pauses desktop notifications during captures and recordings.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("doNotDisturbWhileCapturing")).needs("?dnd|?dev").hint(os(DND_OFF)).adv(),
        ],
    },
    Group {
        title: "Capture overlay",
        rows: &[
            row("", "", "", Ctl::OverlayPreview),
            row("", "What the preview shows", "", Ctl::Labeled(PREVIEW_MODES, 0, 200.)),
            row(
                "line-magnify",
                "Show a magnifier while selecting",
                "A magnifier by the cursor shows the exact pixel you are on.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("pixelLoupe")),
            row(
                "line-layout",
                "Toolbar position",
                "Where the annotation toolbar sits on the selection overlay.",
                Ctl::Combo(TOOLBAR_POS, 0, 200.),
            )
            .more().set(Bind::Ids("overlayToolbarPosition", TOOLBAR_POS_IDS)).adv(),
        ],
    },
    Group {
        title: "Watermark",
        rows: &[
            row(
                "line-stamp",
                "Add a watermark to screenshots",
                "Puts the stamp on every new screenshot before it is saved, copied or uploaded.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("watermarkEnabled")),
            row(
                "line-stamp",
                "Add a watermark to recordings",
                "Puts the same stamp on every recording, GIF and instant replay clip.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("replayWatermarkEnabled")),
            row("", "A sample capture, stamped by the same code your screenshots go through.", "", Ctl::Watermark).shown("watermarkEnabled|replayWatermarkEnabled"),
            row("line-sliders", "Watermark type", "Words of your own, or a picture such as a logo.", Ctl::Combo(STAMP, 0, 180.)).set(Bind::Ids("watermarkType", STAMP_IDS)).shown("watermarkEnabled|replayWatermarkEnabled"),
            row("line-text", "Watermark text", "The label stamped onto the capture. In recordings %game% and %date% become the game and the day.", Ctl::Field("Unisic", "", 260.)).set(Bind::Text("watermarkText")).shown("watermarkEnabled|replayWatermarkEnabled,watermarkType!=image"),
            row("line-palette", "Watermark text color", "Color of the watermark's letters. A thin shadow keeps them readable on any background.", Ctl::Dots(&[0xFFFFFF, 0x000000, 0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6], 0))
                .set(Bind::Color("watermarkColor")).shown("watermarkEnabled|replayWatermarkEnabled,watermarkType!=image"),
            row("line-text", "Watermark text font", "Any font installed on this computer.", Ctl::Combo(&["Default font"], 0, 220.))
                .set(Bind::Font("watermarkFont")).shown("watermarkEnabled|replayWatermarkEnabled,watermarkType!=image"),
            row("line-image", "Logo image", "Choose a PNG, SVG, JPEG or WebP image.", Ctl::PickImage).set(Bind::Text("watermarkImagePath")).shown("watermarkEnabled|replayWatermarkEnabled,watermarkType=image"),
            row(
                "line-pencil",
                "Watermark arrangement",
                "One watermark in one place, or several spread over the whole screenshot.",
                Ctl::Combo(PATTERN, 0, 180.),
            )
            .more().set(Bind::Ids("watermarkPattern", &["single", "tile", "diagonal", "corners", "band"])).shown("watermarkEnabled"),
            row(
                "line-position",
                "Watermark position",
                "Corner, center edge, or middle of the image for the watermark.",
                Ctl::Combo(WATERMARK_POS, 5, 180.),
            ).set(Bind::Ids("watermarkPosition", WATERMARK_POS_IDS)).shown("watermarkEnabled|replayWatermarkEnabled,watermarkPattern=single|replayWatermarkEnabled"),
            row(
                "line-resize",
                "Watermark size",
                "How big the watermark is. 100% is the usual size for the chosen pattern.",
                Ctl::Combo(STAMP_SIZE, 3, 120.),
            )
            .more().set(Bind::Value("watermarkScale")).shown("watermarkEnabled|replayWatermarkEnabled"),
            row(
                "line-opacity",
                "Watermark opacity: 75%",
                "How strongly the watermark appears over the capture.",
                Ctl::Slider((75. - 10.) / 90., 200.),
            ).set(Bind::Level("watermarkOpacity")).shown("watermarkEnabled|replayWatermarkEnabled"),
        ],
    },
    Group {
        title: OCR_GROUP,
        rows: &[
            row(
                "line-text-scan",
                "OCR engine",
                "Which recognizer reads the text in your captures.",
                Ctl::Combo(OCR, 0, 180.),
            )
            .more().set(Bind::Ids("ocrEngine", OCR_ENGINES)).adv(),
            row(
                "line-globe",
                "Detect languages automatically",
                "Finds out which alphabet the text is in (Latin, Arabic, Chinese) and reads it with the language packs you have for it.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("ocrAutoLanguage")).needs("?ocr-tesseract").adv(),
            row(
                "line-text",
                "OCR languages",
                "Languages to look for in the picture, as Tesseract codes: “eng”, or “pol+eng” for two.",
                Ctl::Field("eng", "eng", 150.),
            )
            .more().set(Bind::Text("ocrLanguages")).needs("?ocr-tesseract,!ocrAutoLanguage").adv(),
            warning(unisic_ocr::tesseract::NOT_INSTALLED, "?ocr-tesseract,!?tesseract").adv(),
            warning("No Tesseract language pack is installed, so OCR can't recognize anything yet. Install one, e.g. “tesseract-langpack-eng”.", "?ocr-tesseract,?tesseract,!?tesseract-packs").adv(),
        ],
    },
];

const GENERAL: &[Group] = &[
    Group {
        title: "",
        rows: &[
            row(
            "",
            "Support Unisic",
            "Unisic is free and open source. Your support helps fund its development.",
            Ctl::Banner("Support on GitHub Sponsors", "heart"),
        ),
        ],
    },
    Group {
        title: "App",
        rows: &[
            row("line-globe", "Language", "Language of the Unisic interface.", Ctl::Combo(LANGUAGE, 0, 180.)).more().set(Bind::Ids("uiLanguage", &["system", "en", "pl", "es", "it", "fr", "ru", "de", "zh_CN"])),
            row(
                "line-power",
                "Start at login (minimized to tray)",
                "Starts Unisic hidden in the tray when you log in, so hotkeys work right away.",
                Ctl::Shell(ShellOpt::Autostart),
            ),
            row(
                "line-tray",
                "Closing the window minimizes to tray",
                "Close button hides to the tray instead of quitting.",
                Ctl::Shell(ShellOpt::CloseToTray),
            )
            .more().set(Bind::Flag("minimizeToTrayOnClose")),
            row(
                "line-image",
                "Clicking a capture opens",
                "On the card, in History and among the recent captures. The editor of a recording is the trim window, and the floating preview plays it.",
                Ctl::Combo(CLICK_OPENS, 0, 180.),
            )
            .set(Bind::Ids("clickOpens", &["editor", "system", "preview"])),
            row("line-cpu", low_spec::LABEL, low_spec::HELP, Ctl::Switch(false)).more().set(Bind::Flag("lowSpecMode")),
            row(
                "line-copy",
                "Import from another app",
                "Brings over shortcuts, folders and options, from ShareX the upload servers too. The shortcuts in Unisic change; the other app stays as it is.",
                Ctl::Pair(&Ctl::Combo(migrate::APPS, 0, 170.), &Ctl::Button("Import", "", Variant::Tonal, 0.)),
            ),
        ],
    },
    Group {
        title: "Updates",
        rows: &[
            row(
                "line-tag",
                "Current version",
                "The Unisic version you are running. Click it to see what's new.",
                Ctl::Version,
            ),
            row(
                "line-refresh",
                "Automatic updates",
                "Checks for a new release shortly after startup and once a day, then installs it in the background.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("autoCheckUpdates")).needs("?release,?own-updates").hint("Automatic checks are disabled in dev builds."),
            row(
                "line-search",
                "Check now",
                "Look for a newer version immediately.",
                Ctl::Button("Check now", "", Variant::Tonal, 0.),
            )
            .needs("?own-updates"),
            row("", "", "", Ctl::Updates),
            row(
                "line-branch",
                "Update channel",
                "Which versions to offer: stable releases only, the newest including pre-releases, or test builds.",
                Ctl::Combo(CHANNEL, if unisic_log::BUILD.is_empty() { 0 } else { 2 }, 160.),
            )
            .more().set(Bind::Ids("updateChannel", &["stable", "beta", "test"])).needs("?release,?own-updates").adv(),
        ],
    },
    Group {
        title: "Discord",
        rows: &[
            row(
                "line-globe",
                "Show recording and clipping in Discord",
                "While you record the screen or instant replay runs, your Discord profile shows it, with the game you are clipping and for how long. Anyone who can see your profile sees this. Needs the Discord app on this computer.",
                Ctl::Switch(true),
            )
            .set(Bind::Flag("discordPresence")).shown("?discord"),
            row(
                "line-eye-off",
                "Anonymous mode in Discord",
                "Your profile does not show that you are clipping, nor the game. A screen recording still shows.",
                Ctl::Switch(false),
            )
            .set(Bind::Flag("discordAnonymous")).shown("discordPresence,?discord"),
        ],
    },
    Group {
        title: "Statistics",
        rows: &[
            row("line-chart", "Screenshots taken", "", Ctl::Icons(&["folder-open", "globe"])).more().adv(),
        ],
    },
    Group {
        title: "Troubleshooting",
        rows: &[
            row(
                "line-check-circle",
                "System check",
                "Checks that the helper programs Unisic needs are there and names the missing ones.",
                Ctl::Button("Run system check", "", Variant::Tonal, 0.),
            )
            .more().adv(),
            row(
                "line-pulse",
                "Copy a report for a bug",
                "Copy a text summary of your setup for a bug report.",
                Ctl::Button("Copy diagnostics", "edit-copy", Variant::Tonal, 0.),
            )
            .more().adv(),
            row(
                "line-file-text",
                "Activity log",
                "See, filter or copy what Unisic has been doing this run.",
                Ctl::Icons(&["magnify", "edit-copy", "folder-open"]),
            )
            .more().adv(),
            row(
                "line-sparkle",
                "Welcome screen",
                "Reopen the short setup card shown on the first launch.",
                Ctl::Button("Show welcome screen", "", Variant::Tonal, 0.),
            )
            .more().adv(),
        ],
    },
];

const RECORDING: &[Group] = &[
    Group {
        title: "Video and GIF",
        rows: &[
            row(
            "line-timer",
            "Countdown before recording",
            "Waits this many seconds before recording starts, showing a 3-2-1 cue.",
            Ctl::Combo(COUNTDOWNS, 0, 120.),
        )
        .more().set(Bind::Value("recordCountdownSec")),
            row("line-film", "Video frame rate", "How smooth recorded video is. More frames per second look smoother and make a bigger file.", Ctl::Combo(FRAME_RATES, 1, 130.)).more().set(Bind::Num("videoFps")),
            row("line-film", "GIF frame rate", "How smooth a GIF is. More frames per second look smoother and make a much bigger file.", Ctl::Combo(FRAME_RATES, 0, 130.)).more().set(Bind::Num("gifFps")),
            row(
                "line-timer",
                "GIF max duration",
                "Auto-stops GIF recording after this many seconds.",
                Ctl::Combo(GIF_MAX, 4, 120.),
            )
            .more().set(Bind::Value("gifMaxDurationSec")),
            row(
                "line-info",
                "WebM is slow to save",
                "VP9 (WebM) has no hardware encoder here and takes several times longer than MP4. Switch the format to MP4 on the Record page for fast, hardware-accelerated saves.",
                Ctl::None,
            )
            .shown("videoFormat=webm"),
            row(
                "line-gauge",
                "Video quality",
                "Higher keeps small text sharper and makes a bigger file. 50% suits most recordings, 5% makes the smallest files.",
                Ctl::Combo(unisic_kit::settings::VIDEO_QUALITY, 4, 120.),
            )
            .more().set(Bind::Value("videoQualityPercent")).adv(),
            row(
                "transform-scale",
                "Automatic compression",
                "Makes every new recording, clip and GIF a smaller file, with a worse picture and sound. A lower Video quality still counts.",
                Ctl::Combo(COMPRESSION, 0, 180.),
            )
            .more().set(Bind::Index("videoCompression")),
            row(
                "line-cpu",
                "MP4 encoder",
                "What compresses the video: the graphics card (faster) or the processor. Automatic picks what works on this computer.",
                Ctl::Combo(ENCODER, 0, 240.),
            )
            .more().set(Bind::Ids("videoEncoder", ENCODER_IDS)).adv(),
            row("line-gauge", "GIF quality", "How close the colors of a GIF are to the screen. Better takes longer and makes a bigger file.", Ctl::Combo(GIF_QUALITY, 2, 180.)).more().set(Bind::Index("gifQuality")).adv(),
        ],
    },
    Group {
        title: "Sound",
        rows: &[
            row(
                "line-volume",
                "Record system audio",
                "Records the sound the computer plays, such as games, music and calls.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("recordSystemAudio")),
            row(
                "line-volume",
                "System audio volume: 100 %",
                "How loud the system sound is in recordings and clips.",
                Ctl::Slider(0.5, 200.),
            ).set(Bind::Level("clipSystemVolume")).shown("clipSystemAudio|recordSystemAudio"),
            row(
                "line-mic",
                "Record microphone",
                "Captures your microphone into video recordings.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("recordMicrophone")),
            row(
                "line-mic",
                "Microphone input",
                "Which input device the microphone track records from.",
                Ctl::Pair(&Ctl::Combo(MIC, 0, 170.), &Ctl::Button("Refresh", "", Variant::Tonal, 0.)),
            )
            .more().set(Bind::Mic).shown("recordMicrophone|clipMicrophone"),
            row(
                "line-mic",
                "Microphone volume: 100 %",
                "How loud your voice is in recordings and clips, up to 400 %.",
                Ctl::Slider(0.25, 200.),
            )
            .set(Bind::Level("clipMicrophoneVolume")).shown("recordMicrophone|clipMicrophone"),
            row(
                "line-mic",
                "Test the microphone",
                "Plays your microphone back at the volume above, so you hear what a clip will record. Use headphones.",
                Ctl::Button("Listen", "play", Variant::Tonal, 0.),
            )
            .more().needs("?mic-monitor").hint("Not available on this system.").shown("recordMicrophone|clipMicrophone"),
            row(
                "line-window",
                "Record chosen apps",
                "Adds the sound of the apps you tick. To record only them, turn Record system audio off.",
                Ctl::AppAudio,
            )
            .more(),
            note("The volumes, the microphone input and the chosen apps count for clips too."),
            row(
                "line-layers",
                "Separate audio tracks",
                "Keeps the microphone and the other sounds on tracks of their own, so you can change each one's volume later.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("separateAudioTracks")).adv(),
        ],
    },
    Group {
        title: "Shown in recordings",
        rows: &[
            row(
                "line-cursor",
                "Highlight the cursor",
                "Unisic draws the pointer itself, so it can be styled, enlarged and highlighted.",
                Ctl::Switch(false),
            )
            // (metadata and includeCursor) or a dev build, in the form the conditions join.
            .more().set(Bind::Flag("cursorHighlight")).live("?cursor-metadata|?dev,includeCursor|?dev"),
            row("line-spotlight", "Glow around the cursor", "The glow drawn under the pointer. Turn it off to keep only the pointer and clicks.", Ctl::Switch(true))
                .set(Bind::Flag("cursorHighlightHalo")).shown("cursorHighlight"),
            row("line-palette", "Glow color", "Color of the glow drawn under the pointer.", Ctl::Dots(&[0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6], 1))
                .set(Bind::Color("cursorHighlightColor")).shown("cursorHighlight,cursorHighlightHalo"),
            row("line-click", "Show a ripple on click", "Draws an expanding ring wherever you click.", Ctl::Switch(true))
                .set(Bind::Flag("cursorClickRipple")).shown("cursorHighlight").needs("?input").hint(CLICKS_BLOCKED),
            row(
                "line-keyboard",
                "Show pressed keys",
                "Draws a badge with each key press (“Ctrl+Shift+T”) into recordings.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("recordKeystrokes")).needs("?input").hint(KEYS_BLOCKED),
        ],
    },
];

const CLIPS: &[Group] = &[
    Group {
        title: "Instant replay",
        rows: &[
            row(
                "line-record",
                "Instant replay status",
                "Off: nothing is being kept.",
                Ctl::Pair(&Ctl::Button("Start", "", Variant::Tonal, 110.), &Ctl::Button("Save clip", "", Variant::Filled, 110.)),
            )
            .needs("?recording"),
            row(
                "line-bolt",
                "Start instant replay automatically",
                "Keeps recording the screen in the background, ready to save the last moments.",
                Ctl::Combo(REPLAY_AUTO, 0, 220.),
            )
            .more().set(Bind::Ids("instantReplayAuto", &["off", "launch", "game"])),
            row("line-timer", "Clip length", "How far back Save clip reaches.", Ctl::Combo(REPLAY_LENGTHS, 2, 130.)).more().set(Bind::Value("instantReplaySeconds")),
            row(
                "line-monitor",
                "What to record",
                "Whole screen: everything on the monitor where the mouse is. Game window: only the game, if your system allows it.",
                Ctl::Combo(SOURCE, 0, 220.),
            )
            .more().set(Bind::Ids("clipSource", &["screen", "window"])),
            row("line-resize", "Replay resolution", "A smaller picture is less work for the computer and takes less disk space.", Ctl::Combo(REPLAY_SIZE, 0, 220.)).more().set(Bind::Num("replayShortSide")),
            chord("line-power", Action::ReplayToggle, "Hotkey: start instant replay, or stop it."),
            chord("line-save", Action::InstantReplay, "Hotkey: a clip of what just happened, as long as Clip length. Starts instant replay when it is off."),
            chord("line-tag", Action::Mark, "Hotkey: marks what just happened in the session being kept. Needs Keep the whole session."),
        ],
    },
    Group {
        title: "What clips include",
        rows: &[
            row("line-volume", "System audio in clips", "The game's sound, and everything else you hear.", Ctl::Switch(true)).set(Bind::Flag("clipSystemAudio")),
            row("line-mic", "Microphone in clips", "Your voice. The microphone and its volume are set in Recording.", Ctl::Switch(false)).set(Bind::Flag("clipMicrophone")),
            row(
                "line-keyboard",
                "Pressed keys in clips",
                "Shows the keys you press at the bottom of the clip.",
                Ctl::Switch(false),
            ).set(Bind::Flag("clipKeystrokes")).needs("?input").hint(KEYS_BLOCKED),
        ],
    },
    Group {
        title: "Saving",
        rows: &[
            row("line-folder", "Clips folder", "Where saved clips go. Left empty, they go to the recordings folder.", Ctl::PathRow("", "", "Open")).set(Bind::Text("clipSaveDirectory")),
            row(
                "line-upload",
                "Upload clips right away",
                "Sends every saved clip to your upload server, even when uploading after capture is off.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("clipUpload")).needs("!uploadAfterCapture").hint("Already on: Upload to the server in After capture uploads clips too."),
            row(
                "line-cut",
                "Open saved replays in the clip editor",
                "A saved instant replay opens in the trim window, ready to cut and share.",
                Ctl::Switch(false),
            ).set(Bind::Flag("clipOpenReplay")),
            row(
                "line-history",
                "Keep the whole session",
                "Stopping instant replay saves everything it recorded as one session recording, to cut clips from later on the Clips page.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("clipKeepSession")).adv(),
            row(
                "line-folder",
                "Session recordings folder",
                "The session is written here while it runs, so pick a big drive rather than the system disk. Left empty, it goes to the clips folder.",
                Ctl::PathRow("", "", "Open"),
            )
            .set(Bind::Text("clipSessionDirectory")).shown("clipKeepSession").adv(),
            row(
                "line-tag",
                "Cut a clip around every mark",
                "When the session ends, each moment you marked becomes a clip with the 15 seconds before and after it.",
                Ctl::Switch(true),
            )
            .set(Bind::Flag("clipMarkClips")).shown("clipKeepSession").adv(),
            row(
                "line-gamepad",
                "Mark kills, deaths, goals and rounds by itself",
                "Counter-Strike 2, Dota 2, League of Legends, Rocket League and War Thunder report them to Unisic on this computer. Restart the game after turning this on. Dota 2 also needs -gamestateintegration in its launch options in Steam.",
                Ctl::Switch(false),
            )
            .set(Bind::Flag("clipAutoMarks")).shown("clipKeepSession").adv(),
            row(
                "line-text",
                "Your name in War Thunder",
                "As a battle shows it, without the clan tag. War Thunder reports what everyone does, so without the name nothing is marked.",
                Ctl::Field("", "", 260.),
            )
            .set(Bind::Text("clipWarThunderName")).needs("clipAutoMarks").shown("clipKeepSession").adv(),
            row(
                "line-cut",
                "Cut clips around kills and goals too",
                "Kills within the same 30 seconds share one clip.",
                Ctl::Switch(false),
            )
            .set(Bind::Flag("clipKillClips")).needs("clipAutoMarks").shown("clipKeepSession").adv(),
        ],
    },
    Group {
        title: "On screen",
        rows: &[
            row(
                "line-bell",
                "Instant replay messages",
                "A small sign at the top of the screen when instant replay starts or stops, and when a clip is saving or saved.",
                Ctl::Combo(INDICATOR, 1, 220.),
            )
            .more().set(Bind::Gated("clipIndicator", "clipIndicatorStyle", &["pill", "compact", "dot", "tinted", "card", "edge"])),
            row(
                "line-record",
                "Dot while instant replay runs",
                "A small dot stays in a corner of the screen for as long as instant replay records.",
                Ctl::Combo(CORNER, 0, 220.),
            )
            .more().set(Bind::Gated("clipStatusDot", "clipStatusCorner", &["top-left", "top-right", "bottom-left", "bottom-right"])),
            row("line-palette", "Color of messages and dot", "Colors the messages about instant replay and clips, and the dot in the corner. An error message stays red.", Ctl::Dots(&[0xFF4D4D, 0xFFB020, 0xFFD84D, 0x5AD17A, 0x4FC3F7, 0xC8ACD6, 0xFFFFFF], 0))
                .set(Bind::Color("clipStatusColor")).shown("clipIndicator|clipStatusDot"),
            row("", "", "", Ctl::ClipOsd).shown("clipIndicator|clipStatusDot"),
        ],
    },
    Group {
        title: "Clip editor",
        rows: &[
            row(
                "line-crop",
                "Default aspect ratio",
                "The frame the trim window starts with. Vertical fits TikTok, Shorts and Reels.",
                Ctl::Combo(FRAME, 0, 200.),
            ).set(Bind::Ids("clipAspect", &["original", "16:9", "9:16", "1:1"])).adv(),
            row(
                "line-resize",
                "Default clip size",
                "Scales a saved clip so its shorter side has this many pixels. Never enlarges.",
                Ctl::Combo(CLIP_SIZE, 0, 200.),
            ).set(Bind::Num("clipShortSide")).adv(),
        ],
    },
    Group {
        title: "Game pictures",
        rows: &[
            row(
                "line-image",
                "SteamGridDB API key",
                "With your own free key, games take their pictures from steamgriddb.com first, which gets each game's name. Left empty, nothing is sent and pictures come from the game launchers on this computer.",
                Ctl::PathRow("", "API key", "Get a key"),
            )
            .set(Bind::Text("steamGridDbKey")).adv(),
            row(
                "line-image",
                "Game pictures from Wikipedia",
                "When no other source has a picture of a game, uses the one from its Wikipedia article. Sends the game's name to en.wikipedia.org.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("gameArtWikipedia")).adv(),
        ],
    },
];

const EDITOR: &[Group] = &[
    Group {
        title: "Editor defaults",
        rows: &[
            row("line-layout", "Layout", "How the editor arranges its tools around the image.", Ctl::Combo(LAYOUT, 0, 220.)).more().set(Bind::Ids("editorLayout", &["panels", "top", "bottom", "floating"])),
            row(
                "line-palette",
                "Line color",
                "Default color for new annotations.",
                Ctl::Dots(&[0xFF4757, 0xFFD84D, 0x2ED573, 0x1E90FF, 0xC8ACD6], 0),
            )
            .more().set(Bind::Color("editorStrokeColor")),
            row("line-pen", "Line thickness", "Default line thickness for annotations.", Ctl::Combo(STROKE, 3, 110.)).more().set(Bind::Value("editorStrokeWidth")),
            row("line-text", "Text size", "Default font size for the text tool.", Ctl::Combo(TEXT_SIZE, 7, 110.)).more().set(Bind::Value("editorFontSize")),
            row(
                "line-repeat",
                "Always start with the defaults",
                "Colors, line width, text style and fill you change while drawing are forgotten when you finish. Next time you start from these settings.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Both(&["editorResetColors", "editorResetTools"])),
        ],
    },
    Group {
        title: "Editor tools",
        rows: &[
            row("line-pen", "Shown tools", "Click a tool to hide it from the editor and the capture overlay.", Ctl::Tools),
            row("line-pencil", "Icon style", "Whether the drawing tools use Unisic's own icons or the ones from your system.", Ctl::Combo(ICON_STYLE, 0, 220.)).more().set(Bind::Ids("editorIconStyle", &["custom", "system"])).adv(),
        ],
    },
    Group {
        title: BG_REMOVAL,
        rows: &[
            note("\"Remove background\" in the editor's More menu cuts the subject out with the BiRefNet lite model. It runs on this computer and nothing is uploaded. One run takes a few seconds and about 2 GB of memory."),
            row("", "", "", Ctl::Background),
        ],
    },
];

const AFTER_CAPTURE: &[Group] = &[
    Group {
        title: "Each capture",
        rows: &[
            row(
                "line-save",
                "Save to disk automatically",
                "Saves every capture into the folder set below.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("autoSave")),
            row(
                "line-folder",
                "Ask where to save",
                "Prompts for a location for each capture instead of saving straight to the folder.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("askWhereToSave")).needs("autoSave").hint("Turn on Save to disk automatically first."),
            row(
                "line-clipboard",
                "Copy image to clipboard",
                "Puts every capture on the clipboard automatically.",
                Ctl::Switch(true),
            )
            .set(Bind::Flag("copyToClipboard")),
            row(
                "line-upload",
                "Upload to the server",
                "Uploads every capture immediately after taking it.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("uploadAfterCapture")),
            row("line-pencil", "Open the editor", "Opens every capture in the annotation editor.", Ctl::Switch(true)).more().set(Bind::Flag("openEditor")),
        ],
    },
    Group {
        title: "After upload",
        rows: &[
            row(
                "line-link",
                "Copy link to clipboard",
                "Copies the upload URL once the upload finishes.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("afterUploadCopyLink")),
            row(
                "line-globe",
                "Open link in browser",
                "Opens the uploaded file's URL in your browser.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("afterUploadOpenInBrowser")),
            row(
                "line-cut",
                "Shorten the link",
                "Swaps the link for a short one before it is copied or opened.",
                Ctl::Combo(SHORTENER, 0, 200.),
            )
            .more().set(Bind::Gated("afterUploadShortenUrl", "linkShortener", &["isgd", "tinyurl"])),
            row(
                "line-trash",
                "Move the file to the trash",
                "After a capture or recording uploads on its own, its local file goes to the trash.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("afterUploadTrashFile")).adv(),
        ],
    },
    Group {
        title: "Files and folders",
        rows: &[
            row("line-folder", "Screenshots folder", "Where screenshots are saved.", Ctl::PathRow("~/Pictures/Unisic", "", "Open")).set(Bind::Text("saveDirectory")),
            row("line-film", "Recordings folder", "Where videos and GIFs are saved.", Ctl::PathRow("~/Videos/Unisic", "", "Open")).set(Bind::Text("videoSaveDirectory")),
            row(
                "line-image",
                "Image format",
                "File format for saved captures: PNG, JPEG, WebP or GIF.",
                Ctl::Combo(FORMAT_NAMES, 0, 180.),
            )
            .more().set(Bind::Ids("imageFormat", FORMAT)),
            row(
                "line-gauge",
                "Quality (JPEG/WebP/GIF): 90",
                "Lower makes smaller files with a worse picture. PNG keeps full quality, except with 256 colors.",
                Ctl::Slider((90. - 1.) / 99., 200.),
            )
            .more().set(Bind::Level("imageQuality")).shown("imageFormat!=png|uploadFormat=jpg|uploadFormat=webp|uploadFormat=gif"),
            row(
                "transform-scale",
                "Automatic compression",
                "Makes every new screenshot a smaller file, with a worse picture. A PNG gets fewer colors, which needs ffmpeg. What you copy keeps full quality.",
                Ctl::Combo(COMPRESSION, 0, 180.),
            )
            .more().set(Bind::Index("imageCompression")),
            row("line-text", "File name", "", Ctl::Field("Unisic_%date%_%time%", "", 420.)).more().set(Bind::Text("filenameTemplate")).adv(),
            row(
                "line-calendar",
                "Date subfolders",
                "Organizes saved screenshots and recordings into per-month subfolders (yyyy-MM).",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("dateSubfolders")).adv(),
            row(
                "line-folder",
                "Open file after saving",
                "Opens each capture in your image viewer after saving.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("openAfterSave")).adv(),
            row(
                "line-shield",
                "Unisic note in saved files",
                "Adds one hidden line for anyone who looks for metadata: “Searching for metadata? No chance thanks to unisic.app”.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("imageNote")).adv(),
        ],
    },
    Group {
        title: "Uploading",
        rows: &[
            row(
                "line-upload",
                "Upload format",
                "Pictures are converted to this format when uploaded. The file on your disk stays as it is.",
                Ctl::Combo(UPLOAD_FORMAT, 0, 180.),
            )
            .more().set(Bind::Ids("uploadFormat", &["", "png", "jpg", "webp", "gif"])).adv(),
            row(
            "line-folder",
            "Upload new files from this folder",
            "Uploads every new file that lands in this folder. Empty is off.",
            Ctl::Field("", "No folder", 420.),
        )
        .more().set(Bind::Text("watchFolder")).adv(),
            warning("This is not a folder, so nothing is watched.", "watchFolder,!?watch-folder").adv(),
        ],
    },
    Group {
        title: "Run a program",
        rows: &[
            row(
                "line-terminal",
                "Program to run after a capture",
                "Runs after each capture, without a shell, and is stopped after two minutes. $input is the capture file, $output an optional result file.",
                Ctl::Field("", "program $input $output", 420.),
            )
            .more().set(Bind::Text("externalActionCommand")).adv(),
            row("line-bolt", "Run this program", "Runs the program above after every capture.", Ctl::Switch(false)).set(Bind::Flag("externalActionEnabled")).live("externalActionCommand").adv(),
        ],
    },
];

const NOTIFICATIONS: &[Group] = &[
    Group {
        title: "On screen",
        rows: &[
            row("line-bell", "Show notifications", "Master switch for all app notifications.", Ctl::Switch(true))
            .more().set(Bind::Flag("showNotifications")).needs("?notifier").hint("This desktop has no notification service and does not let Unisic draw its own card, so no notification can be shown."),
            row(
                "line-card",
                "Show a card with buttons after a capture",
                "Off, an ordinary system notification appears instead.",
                Ctl::Switch(true),
            )
            .more().set(Bind::Flag("showCapturePopup")).needs("showNotifications,?custom-card").hint("This desktop does not let Unisic draw its own card, so the system's notifications are used instead."),
            row("", "", "", Ctl::NotifPreview).shown("showNotifications,showCapturePopup,?custom-card"),
            note("Click a button on the preview to hide it from the card.").shown("showNotifications,showCapturePopup,?custom-card"),
            row(
                "line-palette",
                "Notification style",
                "How the capture card looks, from full card to tiny pill.",
                Ctl::Combo(CARD, 0, 180.),
            )
            .more().set(Bind::Ids("capturePopupStyle", &["casual", "compact", "small", "minimal", "thumbnail"])).shown("showNotifications,showCapturePopup").needs("?custom-card").hint("Only Unisic's own card has styles; the system draws its notifications itself."),
            row(
                "line-position",
                "Notification position",
                "Screen corner where the capture card appears.",
                Ctl::Combo(POPUP_POS, 5, 180.),
            )
            .more().set(Bind::Ids("capturePopupPosition", &["top-left", "top-center", "top-right", "bottom-left", "bottom-center", "bottom-right"])).shown("showNotifications,showCapturePopup").needs("?custom-card").hint("The system places its notifications itself."),
            row(
                "line-timer",
                "Hide after",
                "How long the capture card stays on screen.",
                Ctl::Combo(HIDE_AFTER, 3, 120.),
            )
            .more().set(Bind::Value("capturePopupDurationSec")).shown("showNotifications,showCapturePopup"),
            row(
                "line-moon",
                "Hide during fullscreen and Do Not Disturb",
                "No card appears after a capture while an app fills the screen or Do Not Disturb is on.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("muteOnFullscreen")).shown("showNotifications,showCapturePopup"),
            row(
                "line-monitor",
                "Notification screen",
                "The screen the capture card appears on.",
                Ctl::Combo(POPUP_SCREEN, 0, 180.),
            )
            .set(Bind::Ids("capturePopupScreen", &["pointer", "primary"])).shown("showNotifications,showCapturePopup").needs("?custom-card").hint("The system places its notifications itself.").adv(),
            row(
                "line-ruler",
                "Distance from the screen edge",
                "Gap between the capture card and the edge of the screen.",
                Ctl::Combo(EDGE, 1, 120.),
            )
            .more().set(Bind::Value("capturePopupMargin")).shown("showNotifications,showCapturePopup").adv(),
            row(
                "line-position",
                "Ignore the Dock",
                "Measures the distance from the bottom of the screen instead of the top of the Dock, so the card may cover the Dock.",
                Ctl::Switch(false),
            )
            .set(Bind::Flag("capturePopupOverDock")).shown("showNotifications,showCapturePopup,?macos").adv(),
        ],
    },
    Group {
        title: "Sounds",
        rows: &[
            row(
                "line-music",
                "Screenshot sound",
                "Plays a short sound when a screenshot is taken.",
                Ctl::Pair(&Ctl::Combo(SOUND, 1, 160.), SOUND_BUTTONS),
            )
            .more().set(Bind::Sound("captureSound")),
            row(
                "line-music",
                "Recording start sound",
                "Plays a short sound the moment recording begins (after the countdown).",
                Ctl::Pair(&Ctl::Combo(SOUND, 3, 160.), SOUND_BUTTONS),
            )
            .more().set(Bind::Sound("recordStartSound")),
            row(
                "line-music",
                "Recording finished sound",
                "Plays a short sound when a recording or GIF is finished.",
                Ctl::Pair(&Ctl::Combo(SOUND, 4, 160.), SOUND_BUTTONS),
            )
            .more().set(Bind::Sound("recordingSound")),
            row(
                "line-volume",
                "Sound volume: 75 %",
                "Volume of the capture and recording sounds. 0 mutes them.",
                Ctl::Slider(0.75, 200.),
            )
            .set(Bind::Level("soundVolume")).needs("captureSound!=off|recordingSound!=off|recordStartSound!=off"),
        ],
    },
];


const APPEARANCE: &[Group] = &[
    Group {
        title: "Theme",
        rows: &[
            row("line-palette", "Theme", "Colors of the whole app. System follows your desktop's light or dark mode and accent color.", Ctl::Combo(THEME, 0, 220.)).more().set(Bind::Theme),
            row(
                "line-eyedropper",
                "More themes",
                "Make your own and watch the app change as you pick colors, or get one other people made on unisic.app.",
                Ctl::Pair(&Ctl::Button("Create theme", "", Variant::Tonal, 0.), &Ctl::Button("Browse themes", "", Variant::Tonal, 0.)),
            ),
            row("", "", "", Ctl::Rejected),
            row(
                "line-folder",
                "Themes folder",
                "Put .json theme files in it. They show up in the Theme list and reload while you edit them.",
                Ctl::Pair(
                    &Ctl::Button("Open themes folder", "", Variant::Tonal, 0.),
                    &Ctl::Button("Reload", "", Variant::Tonal, 0.),
                ),
            )
            .more().adv(),
        ],
    },
    Group {
        title: "App windows",
        rows: &[
            row(
                "line-window",
                "See-through windows",
                "What is behind a window shows through it. Frosted glass is a soft pane, Liquid Glass a clear one, Custom sets both below.",
                Ctl::Combo(GLASS, 0, 200.),
            )
            .more().set(Bind::Gated("windowGlass", "glassStyle", &["frosted", "liquid", "custom"])).needs("!lowSpecMode").shown("?glass"),
            row(
                "line-window",
                "Glass buttons",
                "Liquid Glass gives buttons, switches and menus a glossy look. The window stays solid, because this system cannot blur what is behind it.",
                Ctl::Combo(GLASS_SOLID, 0, 200.),
            )
            .set(Bind::Gated("windowGlass", "glassStyle", &["liquid"])).needs("!lowSpecMode").shown("!?glass"),
            row(
                "line-opacity",
                "Glass opacity: 62%",
                "How much of the window's color stays over what shows through.",
                Ctl::Slider((62. - 20.) / 75., 200.),
            )
            .set(Bind::Level("glassOpacity")).needs("!lowSpecMode").shown("?glass,windowGlass,glassStyle=custom"),
            row("line-blur", "Blur behind", "Blurs what shows through the glass. Off, it stays sharp.", Ctl::Switch(true))
                .set(Bind::Flag("glassBlur")).needs("!lowSpecMode").shown("?glass,windowGlass,glassStyle=custom"),
            row(
                "line-window",
                "Use system window decoration",
                "On: the desktop's own title bar and borders. Off: Unisic draws its own title bar in the app's colors.",
                Ctl::Switch(false),
            )
            .more().set(Bind::Flag("useSystemDecoration")).shown("?decorations").adv(),
        ],
    },
    Group {
        title: "System tray icon",
        rows: &[
            row(
            "",
            "",
            "",
            Ctl::Stack(
                &[
                    note("Click an icon to use it in the tray. Your own .png and .svg files in the icons folder show up here too."),
                    row("", "", "", Ctl::Tiles),
                    row("", "", "", Ctl::Bare(&Ctl::Pair(&Ctl::Button("Open folder with icons", "folder-open", Variant::Tonal, 0.), &Ctl::Button("Reset", "", Variant::Ghost, 0.)))),
                ],
                SPACING_M,
            ),
        ),
            row("line-square", "Minimal Dock icon", "The Dock shows only the round symbol of the icon, without the square behind it.", Ctl::Switch(false))
            .set(Bind::Flag("dockIconMinimal")).shown("?macos"),
        ],
    },
    Group {
        title: "System tray menu",
        rows: &[
            note("Choose which entries the tray menu shows. Open Unisic and Quit always stay.").adv(),
            row("", "", "", Ctl::TrayMenu).adv(),
        ],
    },
];

const DEVELOPER: &[Group] = &[
    Group {
        title: "Developer",
        rows: &[
            note("Dev build. Compositor capabilities detected on this system. F8 (or the button) runs the full smoke test."),
            row("", "Native notifications", "Whether a desktop notification server is available.", Ctl::Cap("notifications")),
            row("", "Custom card (layer-shell)", "Whether the compositor supports wlr-layer-shell surfaces.", Ctl::Cap("custom-card")),
            row("", "Recording border", "Whether a border can be drawn around the recorded region.", Ctl::Cap("record-border")),
            row("", "KWin native recording", "Whether recordings can start without the portal share dialog.", Ctl::Cap("kwin-record")),
            row("", "ScreenCast portal", "Whether this desktop has a ScreenCast portal backend.", Ctl::Cap("screencast-portal")),
            row(
                "",
                "Direct screen capture",
                "Whether recording can grab frames straight from the screen, without the ScreenCast portal.",
                Ctl::Cap("x11-capture"),
            ),
            row("", "Video preview", "Whether the trim editor can show a live video preview.", Ctl::Cap("video-preview")),
            row("", "", "", Ctl::Smoke),
        ],
    },
    Group {
        title: "Run a single action",
        rows: &[
            note("Trigger each path on its own to verify it by hand. Every new feature must add its trigger here and to the smoke test."),
            row("", "", "", Ctl::DevActions),
        ],
    },
];

// The smoke test's button, "Copy log" once there is one, and the log itself.
impl SettingsPage {
    fn background_removal(&self, cx: &mut Context<Self>) -> Div {
        let state = background::download_state();
        // The download runs on a thread of its own: look again while it lasts and the page is drawn.
        if state.running && !self.bg_tick.replace(true) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                let _ = this.update(cx, |this, cx| {
                    this.bg_tick.set(false);
                    cx.notify();
                });
            })
            .detach();
        }
        let download = if state.running {
            disabled(button("bg-download", arg(tr("Downloading… %1%"), &[&(state.progress * 100.).round()]), "folder-cloud", Variant::Tonal, true), 0.4).into_any_element()
        } else {
            let label = arg(tr("Download (%1)"), &[&background::download_size_text()]);
            button("bg-download", label, "folder-cloud", Variant::Tonal, true)
                .on_click(cx.listener(|_, _, _, cx| {
                    background::start_download();
                    cx.notify();
                }))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING_S))
            .child(small_text(background::status_text(), TEXT_SECONDARY.rgba()))
            .when(!state.error.is_empty(), |d| d.child(small_text(state.error.clone(), rgb(DANGER))))
            .child(
                div()
                    .flex()
                    .gap(px(SPACING_M))
                    .when(state.running || background::wants_download(), |d| d.child(download))
                    .when(state.running, |d| {
                        d.child(button("bg-cancel", tr("Cancel"), "", Variant::Tonal, true).on_click(|_, _, _| background::cancel_download()))
                    })
                    .when(background::has_downloads() && !state.running, |d| {
                        d.child(button("bg-delete", tr("Delete downloaded files"), "edit-delete", Variant::Tonal, true).on_click(cx.listener(|this, _, _, cx| {
                            this.bg_delete = true;
                            cx.notify();
                        })))
                    }),
            )
    }
}

fn smoke_test(key: usize, scroll: &ScrollHandle) -> Div {
    let log = dev::smoke_log();
    let copy = log.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(SPACING_S))
        .child(
            div()
                .flex()
                .gap(px(SPACING_S))
                .child(button(("smoke-run", key), tr("Run full smoke test (F8)"), "", Variant::Tonal, true).on_click(|_, _, cx| dev::run_smoke_test(cx)))
                .when(!log.is_empty(), |d| {
                    d.child(button(("smoke-copy", key), tr("Copy log"), "", Variant::Tonal, true).on_click(move |_, _, cx| {
                        cx.write_clipboard(gpui::ClipboardKind::Standard, gpui::ClipboardItem::new_string(copy.clone()));
                        unisic_shell::toast(tr("Smoke test log copied"), cx);
                    }))
                }),
        )
        .when(!log.is_empty(), |d| {
            d.child(
                div()
                    .id(("smoke-log", key))
                    .debug_selector(|| "smoke-log-box".into())
                    .h(px(200.))
                    .track_scroll(scroll)
                    .p(px(8.))
                    .rounded(px(RADIUS_M))
                    .bg(card_fill(rgb(PRIMARY)))
                    .border_1()
                    .border_color(DIVIDER)
                    .overflow_y_scroll()
                    .font_family(FONT_MONO)
                    .text_size(px(FONT_S))
                    .text_color(TEXT_SECONDARY)
                    .children(log.lines().map(|l| div().w_full().child(SharedString::from(l.to_owned())))),
            )
        })
}

// The clip hotkeys, each with the length of the clips it saves.
const CLIP_SLOTS: Group = Group {
    title: "Clips of other lengths",
    rows: &[
        slot(0, "clipLength1"),
        slot(1, "clipLength2"),
        slot(2, "clipLength3"),
        slot(3, "clipLength4"),
    ],
};

const fn slot(n: u8, length: &'static str) -> Row {
    chord("line-save", Action::Clip(n), "Hotkey: save a clip of the length picked here. Instant replay keeps enough footage for the longest one.").set(Bind::Value(length)).adv()
}

const HOTKEYS: &[Group] = &[
    Group {
        title: "Hotkeys that work in every app",
        rows: &[
            row("", "", "", Ctl::HotkeyHead),
            row("line-gamepad", "Input devices", "", Ctl::Pad),
        ],
    },
    Group {
        title: "Screenshots",
        rows: &[
            chord("line-monitor", Action::CaptureFullscreen, "Hotkey: all monitors in one picture. “What a full screen screenshot includes” in Capture can change it to only the monitor with the mouse.").more(),
            chord("line-rect", Action::CaptureRegion, "Hotkey: draw a rectangle on the screen, and that part becomes a picture.").more(),
            chord("line-scroll", Action::CaptureScroll, "Hotkey: select an area and scroll. Everything you scroll past becomes one long picture.")
            .more(),
            chord("line-window", Action::CaptureWindow, "Hotkey: only the window you are using, without the rest of the desktop."),
            chord("line-text-scan", Action::OcrRegion, "Hotkey: select a region, its text lands in the clipboard.")
            .more(),
            chord("line-copy", Action::CopyLast, "Hotkey: puts the most recent screenshot back on the clipboard."),
            chord("line-ruler", Action::Measure, "Hotkey: select a region and measure distances and angles in it."),
        ],
    },
    Group {
        title: "Recording",
        rows: &[
            chord("line-record", Action::RecordVideo, "Hotkey: select an area and it is recorded. Press again to stop.").more(),
            chord("line-film", Action::RecordGif, "Hotkey: select an area and it is recorded as a GIF. Press again to stop.").more(),
            chord("line-monitor", Action::RecordScreen, "Hotkey: start or stop a video of the monitor with the mouse."),
            chord("line-monitor", Action::GifScreen, "Hotkey: start or stop a GIF of the monitor with the mouse."),
            chord("line-window", Action::RecordWindow, os(WINDOW_VIDEO))
            .needs("?window-source").hint("Recording one window needs the desktop's window picker, which this session does not have."),
            chord("line-pause", Action::PauseRecording, "Hotkey: pause the running recording, or resume it."),
        ],
    },
    Group {
        title: "Clips",
        rows: &[
            chord("line-save", Action::InstantReplay, "Hotkey: a clip of what just happened, as long as Clip length. Starts instant replay when it is off.")
            .more(),
            chord("line-power", Action::ReplayToggle, "Hotkey: start instant replay, or stop it."),
            chord("line-tag", Action::Mark, "Hotkey: marks what just happened in the session being kept. Needs Keep the whole session."),
            chord("line-cut", Action::TrimVideo, "Hotkey: pick a recording and cut it in the clip editor."),
        ],
    },
    CLIP_SLOTS,
    Group {
        title: "Files and sharing",
        rows: &[
            chord("line-pencil", Action::EditImage, "Hotkey: pick an image file and open it in the editor."),
            chord("line-upload", Action::UploadFile, "Hotkey: pick any file and upload it."),
            chord("line-clipboard", Action::UploadClipboard, "Hotkey: upload the copied file, image or text."),
            chord("line-qr", Action::QrClipboard, "Hotkey: show the copied text as a QR code."),
        ],
    },
    Group {
        title: "After a screenshot taken with a hotkey",
        rows: &[
            note(
                "Each screenshot hotkey can do something else with its picture, for example only copy it. The switches on the After capture page stay as they are.",
            )
            .adv(),
            row("line-monitor", "After a full screen screenshot", TASK_HELP, Ctl::Task("fullScreenTaskDestination")).set(Bind::Ids("fullScreenTask", TASK_IDS)).adv(),
            row("line-rect", "After a screenshot of a selected area", TASK_HELP, Ctl::Task("regionTaskDestination")).set(Bind::Ids("regionTask", TASK_IDS)).adv(),
            row("line-window", "After a screenshot of a window", TASK_HELP, Ctl::Task("windowTaskDestination")).set(Bind::Ids("windowTask", TASK_IDS)).adv(),
        ],
    },
    Group { title: NO_HOTKEYS, rows: &[row("", "", "", Ctl::Binder)] },
];

// Listy combo z SettingsPage.qml (UComboBox model, UValueCombo values z suffix).
const DELAY: &[&str] = &["Off", "50 ms", "100 ms", "200 ms", "300 ms", "500 ms", "1000 ms", "2000 ms", "3000 ms", "5000 ms", "10000 ms"];
const MONITORS: &[&str] = &["All monitors", "Screen under cursor"];
const PREVIEW_MODES: &[&str] = &["Screenshot", "Measure", "Read text", "Record GIF", "Record video"];
const TOOLBAR_POS: &[&str] = &["Follow selection", "Top left", "Top center", "Top right", "Middle left", "Middle center", "Middle right", "Bottom left", "Bottom center", "Bottom right"];
const STAMP: &[&str] = &["Text", "Logo image"];
const PATTERN: &[&str] = &["One stamp", "Tiled", "Diagonal tiled", "Four corners", "Diagonal band"];
const WATERMARK_POS: &[&str] = &["Top left", "Top center", "Top right", "Bottom left", "Bottom center", "Bottom right", "Center"];
const STAMP_SIZE: &[&str] = &["25%", "50%", "75%", "100%", "125%", "150%", "200%", "250%", "300%", "400%"];
const OCR: &[&str] = if cfg!(any(windows, target_os = "macos")) { &["PaddleOCR"] } else { &["PaddleOCR", "Tesseract"] };
const LANGUAGE: &[&str] = &["System", "English", "Polski", "Español", "Italiano", "Français", "Русский", "Deutsch", "简体中文"];
const CHANNEL: &[&str] = &["Stable", "Beta", "Test builds"];
// Above every row key, so a field's id after an import is no other field's.
const IMPORT_IDS: usize = 1_000_000_000;
// The MP4 encoders. AMD's and Intel's go through VAAPI on Linux and by their own names on
// Windows, which has no VAAPI. macOS has none of the hardware ones.
const ENCODER_IDS: &[&str] = if cfg!(windows) {
    &["auto", "software", "nvenc", "amf", "qsv"]
} else if cfg!(target_os = "macos") {
    &["auto", "software"]
} else {
    &["auto", "software", "vaapi", "nvenc"]
};
const ENCODER: &[&str] = if cfg!(windows) {
    &["Automatic (recommended)", "Processor (works everywhere)", "NVIDIA", "AMD", "Intel"]
} else if cfg!(target_os = "macos") {
    &["Automatic (recommended)", "Processor (works everywhere)"]
} else {
    &["Automatic (recommended)", "Processor (works everywhere)", "AMD or Intel", "NVIDIA"]
};
// The same rows where the encoder does not encode.
const ENCODER_OFF: &[&str] = if cfg!(windows) {
    &["", "", "NVIDIA (unavailable)", "AMD (unavailable)", "Intel (unavailable)"]
} else if cfg!(target_os = "macos") {
    &["", ""]
} else {
    &["", "", "AMD or Intel (unavailable)", "NVIDIA (unavailable)"]
};
const GIF_MAX: &[&str] = &["No limit", "5 s", "10 s", "15 s", "30 s", "60 s", "120 s", "300 s", "600 s"];
const GIF_QUALITY: &[&str] = &["Fast / small", "Balanced", "Best"];
const MIC: &[&str] = &["Default input"];
const SOURCE: &[&str] = &["Whole screen", "Game window"];
const CORNER: &[&str] = &["Off", "Top left", "Top right", "Bottom left", "Bottom right"];
const INDICATOR: &[&str] = &["Off", "Pill", "Compact", "Dot", "Colored", "Card", "At the top edge"];
const FRAME: &[&str] = &["As recorded", "Landscape 16:9", "Vertical 9:16", "Square 1:1"];
const REPLAY_SIZE: &[&str] = &["Original size", "1080p", "720p"];
const CLIP_SIZE: &[&str] = &["As recorded", "1080p", "720p", "480p"];
const LAYOUT: &[&str] = &["Panels", "Top bar", "Bottom bar", "Floating"];
const GLASS: &[&str] = &["Off", "Frosted glass", "Liquid Glass", "Custom"];
const GLASS_SOLID: &[&str] = &["Off", "Liquid Glass"];
const STROKE: &[&str] = &["1 px", "2 px", "3 px", "4 px", "6 px", "8 px", "10 px", "12 px", "16 px", "20 px", "24 px", "32 px", "48 px", "64 px"];
const TEXT_SIZE: &[&str] = &["8 px", "10 px", "12 px", "14 px", "16 px", "18 px", "20 px", "22 px", "24 px", "28 px", "32 px", "40 px", "48 px", "56 px", "64 px", "72 px", "96 px", "144 px"];
const ICON_STYLE: &[&str] = &["Unisic", "System (desktop theme)"];
const SHORTENER: &[&str] = &["Off", "is.gd", "TinyURL"];
// The editor's tools as the Shown tools row lists them: label, id in hiddenTools.
const TOOLS: &[(&str, &str)] = &[
    ("Edit shapes", "edit"),
    ("Pen", "pen"),
    ("Line", "line"),
    ("Arrow", "arrow"),
    ("Measure", "measure"),
    ("Rectangle", "rect"),
    ("Ellipse", "ellipse"),
    ("Callout", "callout"),
    ("Text", "text"),
    ("Highlight", "highlight"),
    ("Blur", "blur"),
    ("Pixelate", "pixelate"),
    ("Smart eraser", "smarterase"),
    ("Magnifier", "magnify"),
    ("Spotlight", "spotlight"),
    ("Eyedropper", "eyedropper"),
    ("Step marker", "step"),
    ("Crop", "crop"),
    ("Cut out", "cutout"),
    ("Sticker", "sticker"),
];
const SOUND_BUTTONS: &Ctl = &Ctl::Icons(&["play", "list-add"]);
const FORMAT: &[&str] = &["png", "png8", "jpg", "webp", "gif"];
const FORMAT_NAMES: &[&str] = &["PNG", "PNG, 256 colors", "JPEG", "WebP", "GIF"];
const UPLOAD_FORMAT: &[&str] = &["Same as the saved file", "PNG", "JPEG", "WebP", "GIF"];
const CARD: &[&str] = &["Casual", "Compact", "Small", "Minimal", "Thumbnail"];
const CLICK_OPENS: &[&str] = &["Editor", "System app", "Floating preview"];
const POPUP_POS: &[&str] = &["Top left", "Top center", "Top right", "Bottom left", "Bottom center", "Bottom right"];
const POPUP_SCREEN: &[&str] = &["Screen under cursor", "Primary screen"];
const EDGE: &[&str] = &["0 px", "8 px", "16 px", "24 px", "48 px", "64 px", "96 px"];
const HIDE_AFTER: &[&str] = &["Never", "3 s", "5 s", "8 s", "10 s", "15 s", "30 s", "60 s"];
// In the order of sound::ids().
const SOUND: &[&str] = &["Off", "Shutter", "Click", "Beep", "Ding", "Pop", "Chime", "Blip", "Snap", "Knock"];
// The Theme combo's list comes from themes::list(); this only gives the row its control.
const THEME: &[&str] = &[];
const TASK: &[&str] = &["Use global actions", "Copy only", "Edit only", "Save only", "Upload only", "Copy + save", "Copy + edit", "Copy + upload", "Save + upload", "Copy + save + upload", "All actions"];
const TASK_HELP: &str = "What happens to a screenshot taken with this hotkey, and where it is uploaded.";
const TASK_DEST: &[&str] = &["Use active destination"];
// What each option of a bound combo stores (the ids of the QML lists).
const TOOLBAR_POS_IDS: &[&str] = &[
    "follow", "top-left", "top-center", "top-right", "middle-left", "middle-center", "middle-right", "bottom-left",
    "bottom-center", "bottom-right",
];
const WATERMARK_POS_IDS: &[&str] = &["top-left", "top-center", "top-right", "bottom-left", "bottom-center", "bottom-right", "center"];
const STAMP_IDS: &[&str] = &["text", "image"];
const TASK_IDS: &[&str] = &[
    "default", "copy", "edit", "save", "upload", "copy-save", "copy-edit", "copy-upload", "save-upload", "copy-save-upload",
    "all",
];

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point};

    fn ctl_texts(c: &Ctl, out: &mut Vec<&'static str>) {
        match *c {
            Ctl::Combo(o, ..) | Ctl::Labeled(o, ..) => out.extend(o),
            Ctl::Button(text, ..) | Ctl::Banner(text, _) => out.push(text),
            Ctl::Field(_, placeholder, _) => out.push(placeholder),
            Ctl::PathRow(_, placeholder, button) => out.extend([placeholder, button]),
            Ctl::Pair(a, b) => {
                ctl_texts(a, out);
                ctl_texts(b, out);
            }
            Ctl::Bare(c) => ctl_texts(c, out),
            Ctl::Task(_) => out.extend(TASK.iter().chain(TASK_DEST)),
            Ctl::Tools => out.extend(TOOLS.iter().map(|t| t.0)),
            _ => {}
        }
    }

    // The texts of the tables are translated where they are painted, so nothing but
    // this checks that the catalogues have them.
    #[test]
    fn the_catalogues_have_the_texts_of_the_tables() {
        let mut texts: Vec<&'static str> = TABS.iter().map(|t| t.0).collect();
        texts.extend(PANES.iter().flat_map(|pane| pane.iter()).map(|grp| grp.title));
        texts.extend(DND_OFF.iter().chain(&WINDOW_VIDEO));
        texts.extend([CONTROLS_ATSPI_HINT, CONTROLS_MACOS_HINT]);
        let mut missing = vec![];
        let mut same = |text: &str, ours: &str, theirs: &str| {
            let source = text.replace(ours, theirs);
            if !text.is_empty() && !unisic_i18n::known("SettingsPage", "", &source) {
                missing.push(source);
            }
        };
        for (_, text, windows) in help::DETAILS {
            same(text, "", "");
            same(windows, "", "");
        }
        for r in rows() {
            texts.push(r.help);
            same(r.hint, INPUT_GROUP, "%1");
            match (r.bind, r.ctl) {
                (Bind::Level(_), _) => same(&numbered(r.label).unwrap(), "", ""),
                // Sizes and rates stand as they are; the word some of them start with does not.
                (Bind::Value(_) | Bind::Num(_), _) => {
                    texts.push(r.label);
                    let mut options = vec![];
                    ctl_texts(&r.ctl, &mut options);
                    texts.extend(options.into_iter().filter(|t| !t.contains(|c: char| c.is_ascii_digit())));
                }
                (_, Ctl::Combo(COMPRESSION, ..)) => {
                    texts.push(r.label);
                    assert!(COMPRESSION.iter().all(|t| unisic_i18n::known("Compression", "", t)));
                }
                _ => {
                    texts.push(r.label);
                    ctl_texts(&r.ctl, &mut texts);
                }
            }
        }
        // What the original writes with no qsTr: names, formats, a language code.
        let names = ["ShareX", "Medal", "Spectacle", "Flameshot", "ksnip", "Satty", "CleanShot X", "macOS Screenshot", "AMD", "Intel", "NVIDIA", "Discord", "Unisic", "Deutsch", "Español", "Français", "Italiano", "Polski", "Русский", "简体中文", "JPEG", "PNG", "WebP", "PaddleOCR", "Tesseract", "TinyURL", "is.gd", "eng", "gif", "jpg", "png", "webp"];
        missing.extend(texts.into_iter().filter(|t| !t.is_empty() && !names.contains(t) && !unisic_i18n::known("SettingsPage", "", t)).map(str::to_owned));
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "{}: {missing:#?}", missing.len());
    }

    fn rows() -> Vec<&'static Row> {
        let mut all = vec![];
        for r in PANES.iter().flat_map(|pane| pane.iter()).flat_map(|grp| grp.rows) {
            match r.ctl {
                Ctl::Stack(inner, _) => all.extend(inner),
                _ => all.push(r),
            }
        }
        all
    }

    #[test]
    fn every_bound_row_names_a_setting_its_control_can_hold() {
        let mut bound = 0;
        for r in rows() {
            let kind = |n: &str| &DEFS.iter().find(|d| d.name == n).unwrap_or_else(|| panic!("{}: no setting {n}", r.label)).kind;
            let combo = match r.ctl {
                Ctl::Combo(o, ..) | Ctl::Labeled(o, ..) | Ctl::Pair(&Ctl::Combo(o, ..), _) => Some(o),
                Ctl::Keys(_) => Some(REPLAY_LENGTHS),
                Ctl::Task(dest) => {
                    assert!(matches!(kind(dest), Kind::Str(_)));
                    Some(TASK)
                }
                _ => None,
            };
            let ok = match r.bind {
                Bind::None => continue,
                Bind::Flag(n) => matches!(kind(n), Kind::Bool(_)),
                Bind::Num(n) | Bind::Value(n) => matches!(kind(n), Kind::Int(..)) && combo.is_some(),
                Bind::Index(n) => matches!(kind(n), &Kind::Int(_, 0, hi) if hi as usize + 1 == combo.unwrap().len()),
                Bind::Level(n) => matches!(kind(n), &Kind::Int(_, lo, hi) if lo < hi) && matches!(r.ctl, Ctl::Slider(..)),
                Bind::Ids(n, ids) => matches!(kind(n), Kind::Str(_)) && combo.is_some_and(|o| o.len() == ids.len()),
                Bind::Gated(f, w, ids) => matches!(kind(f), Kind::Bool(_)) && matches!(kind(w), Kind::Str(_)) && combo.is_some_and(|o| o.len() == ids.len() + 1),
                Bind::Both(ns) => ns.iter().all(|n| matches!(kind(n), Kind::Bool(_))),
                Bind::Sound(n) => matches!(kind(n), Kind::Str(_)) && combo == Some(SOUND),
                Bind::Text(n) | Bind::Color(n) => matches!(kind(n), Kind::Str(_)),
                Bind::Theme | Bind::Mic | Bind::Dest(_) | Bind::Font(_) => true,
            };
            assert!(ok, "{}", r.label);
            bound += 1;
            // The static mock showed the defaults; a bound control must agree with them.
            let s = Settings::defaults();
            match (r.bind, r.ctl) {
                (Bind::Flag(n), Ctl::Switch(shown)) => assert_eq!(flag(&s, n), shown, "{}", r.label),
                (Bind::Num(n) | Bind::Value(n), Ctl::Combo(o, at, _)) => assert_eq!(number(o[at]), int(&s, n), "{}", r.label),
                (Bind::Value(n), Ctl::Keys(_)) => assert!(REPLAY_LENGTHS.iter().any(|o| number(o) == int(&s, n)), "{}", r.label),
                (Bind::Ids(n, ids), Ctl::Combo(_, at, _)) => assert_eq!(ids[at], text(&s, n), "{}", r.label),
                (Bind::Gated(f, w, ids), Ctl::Combo(_, at, _)) => assert_eq!(if flag(&s, f) { word_at(ids, &text(&s, w)) + 1 } else { 0 }, at, "{}", r.label),
                (Bind::Both(ns), Ctl::Switch(shown)) => assert!(ns.iter().all(|n| flag(&s, n) == shown), "{}", r.label),
                (Bind::Sound(n), Ctl::Pair(Ctl::Combo(_, at, _), _)) => assert_eq!(unisic_shell::sound::ids()[*at], text(&s, n), "{}", r.label),
                (Bind::Level(n), Ctl::Slider(..)) => assert_eq!(with_value(r.label, int(&s, n)), r.label),
                _ => {}
            }
        }
        assert!(bound > 100, "{bound}");
        for r in rows() {
            for c in r.needs.split([',', '|']).chain(r.live.split([',', '|'])).filter(|c| !c.is_empty() && !c.contains('?')) {
                let name = c.trim_start_matches('!').split(['=', '!']).next().unwrap();
                assert!(DEFS.iter().any(|d| d.name == name), "{}: {c}", r.label);
            }
        }
    }

    fn copy(kind: InstallKind, exe: &str, dev: bool) -> Install {
        Install { kind, exe: exe.into(), appimage: None, bundle: None, dev, staging: Default::default() }
    }

    #[test]
    fn an_update_row_says_who_updates_this_copy() {
        let auto = rows().into_iter().find(|r| r.label == "Automatic updates").unwrap();
        let channel = rows().into_iter().find(|r| r.label == "Update channel").unwrap();
        let theme = rows().into_iter().find(|r| r.needs.is_empty()).unwrap();
        let (own, aur, flatpak) = (copy(InstallKind::System, "/usr/bin/unisic", true), copy(InstallKind::Aur, "/usr/bin/unisic", false), copy(InstallKind::Flatpak, "/app/bin/unisic", false));
        assert_eq!(hint(auto, &own), "Automatic checks are disabled in dev builds.");
        assert_eq!(hint(channel, &own), "");
        assert!(hint(auto, &aur).starts_with("This copy came from the AUR") && hint(channel, &aur) == hint(auto, &aur));
        assert!(hint(channel, &flatpak).starts_with("Flatpak installs are updated by Flatpak"));
        let store = copy(InstallKind::Store, r"C:\Program Files\WindowsApps\Unisic\unisic.exe", false);
        assert!(hint(auto, &store).starts_with("Microsoft Store installs") && update_note(&store).contains("Microsoft Store"));
        assert_eq!(hint(theme, &aur), theme.hint);

        assert_eq!(update_note(&own), "Self-update is disabled in dev builds.");
        assert!(update_note(&aur).contains("paru -Syu") && update_note(&flatpak).contains("flatpak update"));
        assert!(update_note(&copy(InstallKind::AppImage, "/tmp/x", false)).starts_with("The AppImage location is read-only"));
        // Any copy outside a bundle stages its own update, the package under /usr too;
        // macOS updates only by swapping its bundle.
        for exe in ["/usr/bin/unisic", "/opt/unisic/unisic"] {
            let note = update_note(&copy(InstallKind::System, exe, false));
            assert_eq!(note, if cfg!(target_os = "macos") { "This copy's folder is read-only - it can't update itself from here." } else { "" });
        }
    }

    #[gpui::test]
    fn the_updates_group_shows_a_found_version_with_the_buttons_this_copy_can_use(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("updates", cx);
        cx.update(|_, cx| unisic_update::init(copy(InstallKind::System, "/usr/bin/unisic", true), |_, _| {}, cx));
        let buttons = |cx: &mut VisualTestContext| cx.update(|_, cx| update_buttons(cx.global::<Updater>()));
        let set = |change: fn(&mut Updater), view: &gpui::Entity<SettingsPage>, cx: &mut VisualTestContext| {
            cx.update(|_, cx| cx.update_global::<Updater, _>(|up, _| change(up)));
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked_with_frame();
        };
        show(&view, "General", cx);
        assert!(cx.debug_bounds("Check now").is_some() && cx.debug_bounds("updates").is_none());

        cx.update(|_, cx| unisic_update::simulate_available("99.0", cx));
        set(|_| {}, &view, cx);
        assert!(cx.debug_bounds("updates").is_some());
        // A dev build can do nothing about it.
        assert_eq!(buttons(cx), []);

        // macOS needs a bundle it may swap: the temporary folder stands in.
        set(|up| (up.install.dev, up.install.bundle) = (false, cfg!(target_os = "macos").then(std::env::temp_dir)), &view, cx);
        assert_eq!(buttons(cx), [("Update now".to_owned(), true)]);
        set(|up| (up.downloading, up.progress) = (true, 0.416), &view, cx);
        assert_eq!(buttons(cx), [("Downloading… 42%".to_owned(), false)]);
        set(|up| (up.downloading, up.restart_pending) = (false, true), &view, cx);
        assert_eq!(buttons(cx), [("Restart now".to_owned(), true)]);

        set(|up| (up.available, up.status) = (false, String::new()), &view, cx);
        assert!(cx.debug_bounds("updates").is_none());
    }

    #[test]
    fn helpers() {
        assert_eq!(number("200 ms"), 200);
        assert_eq!(number("As recorded"), 0);
        assert_eq!(number("1080p"), 1080);
        assert_eq!(with_value("Opacity: 75%", 40), "Opacity: 40%");
        assert_eq!(with_value("Quality (JPEG/WebP/GIF): 90", 100), "Quality (JPEG/WebP/GIF): 100");
        assert_eq!(toggled("", "pen"), "pen");
        assert_eq!(toggled("pen,blur", "pen"), "blur");
        assert_eq!(toggled("pen", "blur"), "pen,blur");
        assert!(listed("pen,blur", "blur") && !listed("pen,blur", "pe"));
        let mut s = Settings::defaults();
        assert!(!holds("watermarkEnabled", &s) && holds("!watermarkEnabled", &s) && holds("", &s));
        assert!(!holds("ocrEngine=tesseract,!ocrAutoLanguage", &s) && !holds("externalActionCommand", &s));
        s.set_ocr_engine("tesseract");
        s.set_ocr_auto_language(false);
        s.set_external_action_command(" oxipng $input ");
        assert!(holds("ocrEngine=tesseract,!ocrAutoLanguage", &s) && holds("externalActionCommand", &s));
    }

    // The theme tokens are one table for the process: init_with in a parallel test
    // would repaint them while the theme test compares them.
    static THEME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    // The page in gpui's headless window, over a settings file of the test's own.
    fn page(name: &str, cx: &mut TestAppContext) -> (gpui::Entity<SettingsPage>, VisualTestContext, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("unisic-page-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("unisic.conf");
        cx.update(|cx| {
            bind_text_keys(cx);
            let _theme = THEME.lock().unwrap_or_else(|e| e.into_inner());
            settings::init_with(cx, Settings::open(&file));
        });
        let (view, cx) = cx.add_window_view(|_, cx| SettingsPage::new(cx));
        cx.simulate_resize(gpui::size(px(1060.), px(3800.)));
        cx.run_until_parked_with_frame();
        (view, cx, file)
    }

    fn show(view: &gpui::Entity<SettingsPage>, tab: &str, cx: &mut VisualTestContext) {
        let tab = TABS.iter().position(|t| t.0 == tab).unwrap();
        view.update(cx, |v, cx| {
            v.tab = tab;
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        // The applications playing on this machine arrive after the pane is drawn and move what is below.
        cx.run_until_parked_with_frame();
    }

    fn at(name: &'static str, cx: &mut VisualTestContext) -> gpui::Bounds<gpui::Pixels> {
        cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on the page"))
    }

    fn click(name: &'static str, cx: &mut VisualTestContext) {
        let b = at(name, cx);
        cx.simulate_click(b.center(), Modifiers::default());
        cx.run_until_parked_with_frame();
    }

    fn saved(file: &std::path::Path, cx: &mut VisualTestContext) -> Settings {
        // Past the save delay: what a second process would read.
        cx.advance_clock(Duration::from_secs(1));
        cx.run_until_parked_with_frame();
        Settings::open(file)
    }

    #[gpui::test]
    fn the_wheel_scrolls_the_smoke_log_alone(cx: &mut TestAppContext) {
        *dev::LOG.lock().unwrap_or_else(|e| e.into_inner()) = (0..60).map(|i| format!("line {i}\n")).collect();
        let (view, ref mut cx, _) = page("smoke-wheel", cx);
        // Short enough for the page to scroll, tall enough to show the log.
        cx.simulate_resize(gpui::size(px(1060.), px(1200.)));
        show(&view, "Developer", cx);
        let offsets = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| (v.scroll[v.tab].offset().y, v.smoke_scroll.offset().y));
        let wheel = |cx: &mut VisualTestContext| {
            let at = at("smoke-log-box", cx).center();
            cx.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(point(0., -3.)), ..Default::default() });
            // The notch glides in over 200 ms of the test clock.
            for _ in 0..15 {
                cx.advance_clock(std::time::Duration::from_millis(16));
                cx.update(|window, cx| window.run_next_frame_callbacks(cx));
                cx.run_until_parked_with_frame();
            }
        };
        wheel(cx);
        let (page_y, log_y) = offsets(cx);
        assert!(page_y == px(0.) && log_y < px(0.), "page {page_y:?}, log {log_y:?}");
        // At the log's end the wheel still stays with it, as in the original: the page
        // moves only from outside the log.
        for _ in 0..20 {
            wheel(cx);
        }
        let (page_y, log_y) = offsets(cx);
        let end = view.read_with(cx, |v, _| v.smoke_scroll.max_offset().y);
        assert!(page_y == px(0.) && log_y == -end, "page {page_y:?}, log {log_y:?}, end {end:?}");
        dev::LOG.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    // The window hidden to the tray is closed, not hidden: the page, its application-audio
    // poll and its microphone test must end with it, or they run on for nobody.
    #[cfg(not(windows))]
    #[gpui::test]
    fn closing_the_window_ends_the_page_and_its_microphone_test(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("closed", cx);
        let test = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let pid = test.id();
        view.update(cx, |v, _| v.monitor = Some((test, v.tab, String::new(), 100)));
        let page = view.downgrade();
        drop(view);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked_with_frame();
        assert!(page.upgrade().is_none(), "the settings page outlived its window");
        assert!(!Path::new(&format!("/proc/{pid}")).exists(), "the microphone test outlived its window");
    }

    #[gpui::test]
    fn the_application_list_is_watched_only_while_the_recording_pane_is_open(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("apps-watched", cx);
        let watched = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.apps_poll.is_some());
        show(&view, "Capture", cx);
        assert!(!watched(cx), "another pane polls for application audio");
        show(&view, "Recording", cx);
        assert_eq!(watched(cx), audio::application_list_available());
        show(&view, "Capture", cx);
        assert!(!watched(cx), "the poll outlived its pane");
    }

    #[test]
    fn a_tray_icon_is_copied_under_a_free_name_and_listed_by_its_stem() {
        let dir = std::env::temp_dir().join(format!("unisic-tray-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (from, icons) = (dir.join("from"), dir.join("tray-icons"));
        std::fs::create_dir_all(&from).unwrap();
        let logo = from.join("logo.svg");
        std::fs::write(&logo, r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#).unwrap();
        let name = |p: &str| Path::new(p).file_name().unwrap().to_string_lossy().into_owned();

        let (first, copied) = added_tray_icon(&logo, &icons).unwrap();
        assert!(copied && name(&first) == "logo.svg");
        // The same name again: the first one is not written over.
        let (second, _) = added_tray_icon(&logo, &icons).unwrap();
        assert_eq!(name(&second), "logo-1.svg");
        // One that already lives in the folder is only chosen.
        assert_eq!(added_tray_icon(Path::new(&first), &icons), Ok((first.clone(), false)));
        std::fs::write(from.join("not.png"), "text").unwrap();
        assert_eq!(added_tray_icon(&from.join("not.png"), &icons), Err("Could not load that image as an icon".into()));
        assert_eq!(std::fs::read_dir(&icons).unwrap().count(), 2);

        assert_eq!(icon_label(&second), "logo-1");
        assert_eq!(icon_label(":/resources/icons/tray/logo-lens.svg"), "logo-lens");
        assert_eq!(icon_label("/a/b/my.icon.PNG"), "my.icon");
        assert_eq!(icon_label("/a/b/readme.txt"), "readme.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn a_switch_a_slider_and_a_dependent_row_change_the_file(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("controls", cx);
        show(&view, "Capture", cx);
        click("includeCursor", cx);
        assert!(saved(&file, cx).include_cursor());
        click("includeCursor", cx);
        assert!(!saved(&file, cx).include_cursor());

        // The watermark's rows come with "Add a watermark to screenshots".
        let none = Modifiers::default();
        assert!(cx.debug_bounds("watermarkOpacity").is_none());
        click("watermarkEnabled", cx);
        let b = at("watermarkOpacity", cx);
        // The slider's track is 10 px in from each end; drag from 10% to 100% and past.
        cx.simulate_mouse_down(point(b.left() + px(10.), b.center().y), MouseButton::Left, none);
        assert_eq!(cx.update(|_, cx| settings::get(cx).watermark_opacity()), 10);
        cx.simulate_mouse_move(point(b.center().x, b.center().y), Some(MouseButton::Left), none);
        assert_eq!(cx.update(|_, cx| settings::get(cx).watermark_opacity()), 55);
        cx.simulate_mouse_move(point(b.right() + px(300.), b.center().y), Some(MouseButton::Left), none);
        cx.simulate_mouse_up(point(b.right() + px(300.), b.center().y), MouseButton::Left, none);
        let s = saved(&file, cx);
        assert!(s.watermark_enabled());
        assert_eq!(s.watermark_opacity(), 100);
    }

    struct Version;

    impl Render for Version {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(version_button(0))
        }
    }

    // SettingsPage.qml's settingsVersion: activeFocusOnTab, Space and Enter open the notes.
    #[gpui::test]
    fn tab_then_enter_or_space_on_the_version_marks_the_notes_seen(cx: &mut TestAppContext) {
        let file = std::env::temp_dir().join(format!("unisic-page-settings-version-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        cx.update(|cx| settings::init_with(cx, Settings::open(&file)));
        let (_, ref mut cx) = cx.add_window_view(|_, _| Version);
        cx.update(|window, cx| window.focus_next(cx));
        for key in ["enter", "space"] {
            cx.update(|_, cx| settings::update(cx, |s| s.set_last_seen_version("")));
            cx.simulate_keystrokes(key);
            cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
            assert_eq!(cx.update(|_, cx| settings::get(cx).last_seen_version().to_owned()), env!("CARGO_PKG_VERSION"), "{key}");
        }
        let _ = std::fs::remove_file(&file);
    }

    #[gpui::test]
    fn the_statistics_row_says_the_counts_or_that_the_file_is_unreadable(cx: &mut TestAppContext) {
        use unisic_history::stats::Counts;
        let counts = Counts { today: 2, month: 14, year: 310, total: 1204, readable: true };
        assert_eq!(stats_text(&counts), "2 today, 14 this month, 310 this year, 1204 in all.");
        assert!(stats_text(&Counts { readable: false, ..counts }).starts_with("The statistics file could not be read."));

        let (view, ref mut cx, _) = page("stats", cx);
        view.update(cx, |v, _| v.advanced = [true; 10]);
        show(&view, "General", cx);
        view.update(cx, |page, cx| {
            page.stats = Some((stats_text(&counts).into(), "/nowhere/unisic.stats".into()));
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("Screenshots taken").is_some());
        // A count joins the list: the page is told, and reads the file again outside a test.
        cx.update(|_, cx| stats_changed(cx));
        cx.run_until_parked_with_frame();
        assert!(view.read_with(cx, |page, _| page.stats.is_some()));
    }

    // HotkeyRow's visible hides the Save clip row, not the replay status above it.
    #[test]
    fn without_a_hotkey_backend_the_rows_stay_for_the_mouse() {
        let replay = CLIPS.iter().find(|g| g.title == "Instant replay").unwrap();
        let labels = |keys| group_rows(replay, keys, false).map(|(_, r)| r.label).collect::<Vec<_>>();
        assert!(labels(true).contains(&Action::InstantReplay.name()) && labels(true).contains(&Action::ReplayToggle.name()));
        assert_eq!(labels(false).len(), replay.rows.len());
        let head = |blocked| group_rows(&HOTKEYS[0], false, blocked).count();
        assert_eq!((head(false), head(true)), (0, 1), "only a device that cannot be read has a row of its own");
    }

    #[gpui::test]
    fn the_replay_buttons_follow_the_ring(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("replay", cx);
        show(&view, "Clips", cx);
        assert!(cx.debug_bounds("replay-Start").is_some() && cx.debug_bounds("replay-save").is_none());
        cx.update(|_, cx| cx.set_global(ReplayActive(true)));
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("replay-Stop").is_some() && cx.debug_bounds("replay-save").is_some());
    }

    #[gpui::test]
    fn tools_and_colours_change_the_file(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("editor", cx);
        show(&view, "Editor", cx);
        click("hiddenTools.sticker", cx);
        assert_eq!(saved(&file, cx).hidden_tools(), "sticker");
        click("hiddenTools.sticker", cx);
        assert_eq!(saved(&file, cx).hidden_tools(), "");
        let dots = at("editorStrokeColor", cx);
        // Five 26 px dots, 6 px apart: the third.
        cx.simulate_click(point(dots.left() + px(77.), dots.center().y), Modifiers::default());
        assert_eq!(saved(&file, cx).editor_stroke_color(), "#2ED573");
    }

    #[gpui::test]
    fn the_theme_setting_repaints_the_tokens_at_once(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("theme", cx);
        let _theme = THEME.lock().unwrap_or_else(|e| e.into_inner());
        let (before, name) = (rgb(BACKGROUND), cx.update(|_, cx| settings::get(cx).theme_name()));
        assert!(view.read_with(cx, |v, _| v.themes.0.iter().any(|id| id == "light")));
        // The tokens are one table for the whole process, so the other tests' theme is put back.
        cx.update(|_, cx| settings::update(cx, |s| s.set_theme_name("light")));
        assert_ne!(rgb(BACKGROUND), before);
        assert_eq!(saved(&file, cx).theme_name(), "light");
        cx.update(|_, cx| settings::update(cx, |s| s.set_theme_name(&name)));
        assert_eq!(rgb(BACKGROUND), before);
    }

    // The maker paints the whole app as colors are picked and Cancel puts the theme
    // in use back. Saving is themes::save_new's test: the page writes the real folder.
    #[gpui::test]
    fn the_theme_maker_previews_a_pick_and_cancel_puts_the_theme_back(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("maker", cx);
        let _theme = THEME.lock().unwrap_or_else(|e| e.into_inner());
        show(&view, "Appearance", cx);
        let before = rgb24(ACCENT);
        view.update(cx, |v, cx| v.open_maker(cx));
        cx.run_until_parked_with_frame();
        assert_eq!(view.read_with(cx, |v, _| v.maker.as_ref().map(|m| m.colors[3])), Some(before));
        // The 28 px swatch at the row's start.
        let row = at("maker.color.3", cx);
        cx.simulate_click(point(row.left() + px(14.), row.center().y), Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(view.read_with(cx, |v, _| v.picker.is_some()), "the swatch opened no picker");
        let pure = if before == 0xFF0000 { [1. / 3., 1., 1.] } else { [0., 1., 1.] };
        view.update(cx, |v, cx| v.pick(pure, true, cx));
        let picked = rgb24(ACCENT);
        assert_ne!(picked, before);
        assert_eq!(view.read_with(cx, |v, _| v.maker.as_ref().map(|m| m.colors[3])), Some(picked));
        // The first press outside the color popup only closes the popup.
        click("maker.cancel", cx);
        assert!(view.read_with(cx, |v, _| v.picker.is_none()));
        click("maker.cancel", cx);
        assert!(view.read_with(cx, |v, _| v.maker.is_none()));
        assert_eq!(rgb24(ACCENT), before);
    }

    // A unisic://theme link opens Appearance on that theme, Install standing for the yes,
    // and Cancel takes it away. Install itself is themes::write_new's test: the page
    // writes the real folder.
    #[gpui::test]
    fn a_theme_link_shows_its_theme_until_canceled(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("gallery", cx);
        cx.update(|_, cx| cx.set_global(ThemeLink(Some("dusk".into()))));
        cx.run_until_parked_with_frame();
        let appearance = TABS.iter().position(|t| t.0 == "Appearance").unwrap();
        assert!(view.read_with(cx, |v, _| v.tab == appearance && matches!(v.link, Some(Link::Loading { .. }))));
        assert!(cx.update(|_, cx| cx.global::<ThemeLink>().0.is_none()));
        view.update(cx, |v, cx| {
            v.link = Some(Link::Asks(themes::Shared { id: "dusk".into(), author: "Ann".into(), def: themes::Def::of("Dusk", true, [0x202020; 8]) }));
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("link.dusk").is_some());
        click("link.cancel", cx);
        assert!(view.read_with(cx, |v, _| v.link.is_none()));
        assert!(cx.debug_bounds("link.dusk").is_none());
    }

    #[gpui::test]
    fn rejected_theme_files_are_listed_and_a_new_read_of_the_folder_reaches_the_page(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("rejected", cx);
        let set = |rejected: Vec<String>, view: &gpui::Entity<SettingsPage>, cx: &mut VisualTestContext| {
            view.update(cx, |v, cx| {
                (v.rejected, v.themes.0) = (rejected, vec![]);
                cx.notify();
            });
            cx.run_until_parked_with_frame();
        };
        set(vec![], &view, cx);
        show(&view, "Appearance", cx);
        assert!(cx.debug_bounds("theme-errors").is_none());
        set(vec!["mine.json: missing required color \"primary\"".into()], &view, cx);
        assert!(cx.debug_bounds("theme-errors").is_some());
        // What the watcher and Reload do: the page reads the folder again. Not through
        // reload_theme, which repaints the token table the theme test is checking.
        view.update(cx, |v, cx| {
            v.theme_files = usize::MAX;
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert!(view.read_with(cx, |v, _| v.themes.0.iter().any(|id| id == "light")));
    }

    #[gpui::test]
    fn search_lists_rows_and_a_result_opens_its_pane(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("search", cx);
        view.update(cx, |v, cx| {
            v.query = "magnifier while".into();
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        click("result-Show a magnifier while selecting", cx);
        view.read_with(cx, |v, _| {
            assert_eq!(TABS[v.tab].0, "Capture");
            assert!(v.query.is_empty() && v.found.is_some() && v.searches == 1);
        });
        // The pane is back, and the tint goes after its four seconds.
        at("pixelLoupe", cx);
        cx.advance_clock(Duration::from_secs(5));
        cx.run_until_parked_with_frame();
        assert!(view.read_with(cx, |v, _| v.found.is_none()));
    }

    #[gpui::test]
    fn a_result_below_the_fold_scrolls_its_row_into_view(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("reveal", cx);
        cx.update(|_, cx| settings::update(cx, |s| s.set_watermark_enabled(true)));
        cx.simulate_resize(gpui::size(px(1060.), px(500.)));
        // A result among the advanced rows opens them.
        let (tab, _, key, _) = cx.update(|_, cx| search("After a screenshot of a selected area", cx))[0];
        view.update(cx, |v, cx| v.jump(tab, key, cx));
        assert!(view.read_with(cx, |v, _| v.advanced == std::array::from_fn(|i| i == tab)));
        // Open, Capture's "Advanced" section leaves room to scroll the watermark group to the top.
        view.update(cx, |v, _| v.advanced = [true; 10]);
        show(&view, "Capture", cx);
        let pane = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.scroll[v.tab].bounds());
        assert!(at("watermarkOpacity", cx).top() > pane(cx).bottom(), "below the fold before the jump");
        // The last row of a group taller than the pane: the group's top would leave it out of sight.
        let (tab, _, key, _) = cx.update(|_, cx| search("Watermark opacity: 75%", cx))[0];
        view.update(cx, |v, cx| v.jump(tab, key, cx));
        cx.run_until_parked_with_frame();
        // The row asks for the frame that shows the new offset; the test window draws one only when told.
        cx.update(|window, _| window.refresh());
        cx.run_until_parked_with_frame();
        let (row, pane) = (at("watermarkOpacity", cx), pane(cx));
        assert!(row.top() > pane.top() + px(SPACING_XL) && row.top() < pane.top() + px(SPACING_XL + SPACING_M + 20.), "{row:?} in {pane:?}");
    }

    #[gpui::test]
    fn the_advanced_section_opens_in_place_in_its_own_pane(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("details", cx);
        cx.update(|_, cx| settings::update(cx, |s| s.set_watermark_enabled(true)));
        show(&view, "Capture", cx);
        // One OCR engine hides its group (Windows, macOS): the overlay's toolbar row stands in.
        let probe = if OCR_ENGINES.len() == 1 { "overlayToolbarPosition" } else { "ocrEngine" };
        assert!(cx.debug_bounds(probe).is_none(), "closed at first");
        let watermark = at("watermarkOpacity", cx);
        let summary = at("advanced", cx).center();
        cx.simulate_click(summary, Modifiers::default());
        cx.run_until_parked_with_frame();
        // Under the summary, and nothing above it moves.
        assert!(at(probe, cx).top() > at("advanced", cx).bottom());
        assert_eq!(at("watermarkOpacity", cx), watermark);
        let capture = TABS.iter().position(|t| t.0 == "Capture").unwrap();
        assert!(view.read_with(cx, |v, _| v.advanced == std::array::from_fn(|i| i == capture)));
        let summary = at("advanced", cx).center();
        cx.simulate_click(summary, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds(probe).is_none(), "closed again");
    }

    #[gpui::test]
    fn the_other_clip_lengths_wait_under_advanced_in_hotkeys(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("clip-slots", cx);
        show(&view, "Hotkeys", cx);
        assert!(cx.debug_bounds("clipLength1").is_none(), "closed at first");
        // A search result among the rows opens them.
        let hotkeys = TABS.iter().position(|t| t.0 == "Hotkeys").unwrap();
        let (tab, _, key, _) = cx.update(|_, cx| search("its own length (3)", cx)).into_iter().find(|r| r.0 == hotkeys).expect("found on Hotkeys");
        view.update(cx, |v, cx| v.jump(tab, key, cx));
        cx.run_until_parked_with_frame();
        at("clipLength1", cx);
        // The key that starts the replay comes before the one that saves from it.
        let replay = CLIPS.iter().find(|g| g.title == "Instant replay").unwrap();
        let row = |label| replay.rows.iter().position(|r| r.label == label).unwrap();
        assert!(row(Action::ReplayToggle.name()) < row(Action::InstantReplay.name()));
    }

    #[gpui::test]
    fn a_task_destination_waits_for_a_preset_that_uploads(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("tasks", cx);
        view.update(cx, |v, _| v.advanced = [true; 10]);
        show(&view, "Hotkeys", cx);
        // "Use global actions" may upload, so the destination can be picked: the list
        // opens under the combo and its second entry is the one server of the test.
        let pick = |cx: &mut VisualTestContext| {
            let b = at("regionTaskDestination", cx);
            cx.simulate_click(b.center(), Modifiers::default());
            cx.run_until_parked_with_frame();
            cx.simulate_click(point(b.center().x, b.bottom() + px(60.)), Modifiers::default());
            cx.run_until_parked_with_frame();
        };
        pick(cx);
        assert_eq!(saved(&file, cx).region_task_destination(), "Imgur");
        cx.update(|_, cx| {
            settings::update(cx, |s| s.set_region_task_destination("") | s.set_region_task("copy"));
        });
        cx.run_until_parked_with_frame();
        pick(cx);
        assert_eq!(saved(&file, cx).region_task_destination(), "");
    }

    #[test]
    fn the_rows_with_a_question_mark_are_the_ones_the_original_explains() {
        let labels: Vec<&str> = rows().iter().filter(|r| r.more).map(|r| r.label).collect();
        for l in &labels {
            assert!(!help::detail(l).is_empty(), "no explanation for {l}");
        }
        let unused: Vec<&str> = help::DETAILS.iter().map(|d| d.0).filter(|l| !rows().iter().any(|r| !help::detail(r.label).is_empty() && r.label.starts_with(l))).collect();
        assert_eq!(unused, [""; 0]);
        assert!(help::DETAILS.iter().all(|d| !d.1.contains('\u{2014}') && !d.2.contains('\u{2014}')));
    }

    #[gpui::test]
    fn the_question_mark_opens_the_explanation_and_close_shuts_it(cx: &mut TestAppContext) {
        let (view, ref mut cx, _file) = page("help", cx);
        show(&view, "Recording", cx);
        click("help.Record microphone", cx);
        let (title, text) = view.read_with(cx, |v, _| v.help.clone()).unwrap();
        assert_eq!(title.as_ref(), "Record microphone");
        assert!(text.contains("\n\n") && text.ends_with(help::detail("Record microphone")), "{text}");
        click("help.close", cx);
        assert!(view.read_with(cx, |v, _| v.help.is_none()));
    }

    // UConfirmDialog is a modal Popup: Escape closes it, Tab stays on its buttons.
    #[gpui::test]
    fn escape_closes_the_explanation_and_tab_stays_in_it(cx: &mut TestAppContext) {
        let (view, ref mut cx, _file) = page("help-keys", cx);
        show(&view, "Recording", cx);
        click("help.Record microphone", cx);
        for _ in 0..3 {
            cx.simulate_keystrokes("tab");
            assert!(view.read_with(cx, |v, _| v.help.is_some()));
            assert!(cx.update(|window, cx| view.read(cx).help_focus.contains_focused(window, cx)));
        }
        cx.simulate_keystrokes("escape");
        cx.run_until_parked_with_frame();
        assert!(view.read_with(cx, |v, _| v.help.is_none()));
    }

    #[gpui::test]
    fn background_removal_shows_on_linux_and_its_delete_asks_first(cx: &mut TestAppContext) {
        let (view, ref mut cx, _file) = page("background", cx);
        show(&view, "Editor", cx);
        assert_eq!(cx.debug_bounds("backgroundRemoval").is_some(), background::available() && !background::system());
        view.update(cx, |v, cx| {
            v.bg_delete = true;
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        // Cancel only closes: the files the user downloaded stay.
        click("help.cancel", cx);
        assert!(!view.read_with(cx, |v, _| v.bg_delete));
    }

    #[test]
    fn the_ocr_rows_follow_the_engine_that_runs() {
        let mut s = Settings::defaults();
        // Windows has PaddleOCR only: every id runs it and no Tesseract row shows.
        if cfg!(windows) {
            s.set_ocr_engine("easyocr");
            assert_eq!(ocr_engine(&s), "paddle");
            assert!(!holds("?ocr-tesseract", &s));
            return;
        }
        // macOS reads with Vision whatever the setting says.
        if cfg!(target_os = "macos") {
            s.set_ocr_engine("tesseract");
            assert_eq!(ocr_engine(&s), "vision");
            assert!(!holds("?ocr-tesseract", &s));
            return;
        }
        let paddle = unisic_ocr::paddle_usable().is_ok();
        assert_eq!(ocr_engine(&s), if paddle { "paddle" } else { "tesseract" });
        assert_eq!(holds("?ocr-tesseract", &s), !paddle);
        s.set_ocr_engine("tesseract");
        assert!(holds("?ocr-tesseract", &s) && !holds("?ocr-tesseract,!ocrAutoLanguage", &s));
        s.set_ocr_auto_language(false);
        assert!(holds("?ocr-tesseract,!ocrAutoLanguage", &s));
        // Settings from another computer: an engine this build has not reads as Tesseract.
        s.set_ocr_engine("easyocr");
        assert_eq!(ocr_engine(&s), "tesseract");
    }

    #[test]
    fn the_probes_and_the_monitor_follow_the_original() {
        let mut s = Settings::defaults();
        assert!(holds("?watch-folder", &s) && !holds("watchFolder,!?watch-folder", &s));
        s.set_watch_folder("/no/such/folder");
        assert!(holds("watchFolder,!?watch-folder", &s));
        s.set_watch_folder(&std::env::temp_dir().to_string_lossy());
        assert!(holds("?watch-folder", &s));
        #[cfg(not(windows))]
        {
            let args = monitor_args(" ", 150).join(" ");
            assert!(args.contains("-i default -af volume=1.50 -f pulse -buffer_duration 40") && args.ends_with("Microphone monitor"), "{args}");
            assert!(monitor_args("alsa_input.usb", 100).contains(&"alsa_input.usb".to_owned()));
        }
        assert_eq!(monitor_failure("[pulse @ 0x55] No such device\nmore"), "No such device");
        assert_eq!(monitor_failure("  \n"), "The microphone stopped");
    }

    #[test]
    fn every_hardware_encoder_has_its_row_and_its_unavailable_name() {
        assert!(ENCODER.len() == ENCODER_IDS.len() && ENCODER_OFF.len() == ENCODER_IDS.len());
        for ix in 2..ENCODER_IDS.len() {
            assert!(unisic_record::ffmpeg::HARDWARE.contains(&ENCODER_IDS[ix]));
            assert_eq!(ENCODER_OFF[ix], format!("{} (unavailable)", ENCODER[ix]));
            assert!(unisic_i18n::known("SettingsPage", "", ENCODER_OFF[ix]), "{}", ENCODER_OFF[ix]);
        }
    }

    #[test]
    fn either_of_two_conditions_joined_to_a_third_is_both_or_the_third() {
        let mut s = Settings::defaults();
        for bits in 0..8 {
            let [a, b, d] = [1, 2, 4].map(|bit| bits & bit != 0);
            for (name, on) in [("includeCursor", a), ("cursorHighlight", b), ("autoSave", d)] {
                s.set(name, on.into());
                assert_eq!(flag(&s, name), on, "{name}");
            }
            assert_eq!(holds("includeCursor|autoSave,cursorHighlight|autoSave", &s), (a && b) || d, "{bits}");
        }
    }

    #[test]
    fn a_greyed_row_names_a_missing_capability_not_a_switched_off_setting() {
        let mut s = Settings::defaults();
        s.set_show_notifications(false);
        assert!(!warns("showNotifications,?watch-folder", "no card", &s));
        assert!(warns("clipSystemAudio", "Turn on Record system audio first.", &s) && !warns("clipSystemAudio", "", &s));
        s.set_watch_folder("/no/such/folder");
        assert!(warns("showNotifications,?watch-folder", "no card", &s));
    }

    #[gpui::test]
    fn more_colors_picks_any_colour_for_the_halo(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("picker", cx);
        cx.update(|_, cx| {
            settings::update(cx, |s| s.set_include_cursor(true) | s.set_cursor_highlight(true));
        });
        show(&view, "Recording", cx);
        click("moreColors", cx);
        assert!(view.read_with(cx, |v, _| v.picker.is_some()));
        click("picker.swatch.6", cx);
        assert_eq!(saved(&file, cx).cursor_highlight_color(), "#17153B");
        // A press in the middle of the hue strip turns the hue to cyan and keeps the rest.
        let before = view.read_with(cx, |v, _| v.picker.as_ref().unwrap().hsv);
        let swatch = at("picker.swatch.0", cx);
        cx.simulate_click(point(swatch.left() + px(PICKER_W / 2.), swatch.top() - px(SPACING_M + 9.)), Modifiers::default());
        cx.run_until_parked_with_frame();
        let after = view.read_with(cx, |v, _| v.picker.as_ref().unwrap().hsv);
        assert!((after[0] - 0.5).abs() < 0.01 && after[1..] == before[1..], "{after:?}");
        click("picker.hex", cx);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("#2ED573");
        cx.run_until_parked_with_frame();
        assert_eq!(saved(&file, cx).cursor_highlight_color(), "#2ED573");
        click("picker.done", cx);
        assert!(view.read_with(cx, |v, _| v.picker.is_none()));
    }

    #[gpui::test]
    fn a_preview_button_says_its_name_on_hover_and_not_during_a_drag(cx: &mut TestAppContext) {
        let (view, ref mut cx, _file) = page("notif-tip", cx);
        show(&view, "Notifications", cx);
        let wait = |cx: &mut VisualTestContext| {
            cx.advance_clock(unisic_kit::feedback::TIP_DELAY + std::time::Duration::from_millis(1));
            cx.run_until_parked_with_frame();
        };
        let (from, to) = (at("notif.edit", cx).center(), at("notif.link", cx).center());
        cx.simulate_mouse_move(from, None, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("tip").is_none(), "up before its delay");
        wait(cx);
        assert!(cx.debug_bounds("tip").is_some());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
        wait(cx);
        assert!(cx.debug_bounds("tip").is_none(), "over the button being dragged");
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    }

    #[gpui::test]
    fn the_card_preview_hides_a_button_on_a_click_and_moves_it_on_a_drag(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("notif", cx);
        show(&view, "Notifications", cx);
        click("notif.qr", cx);
        assert_eq!(saved(&file, cx).hidden_notif_actions(), "qr");
        click("notif.qr", cx);
        assert_eq!(saved(&file, cx).hidden_notif_actions(), "");
        // Edit, dragged two buttons to the right, lands after "link".
        let (from, to) = (at("notif.edit", cx).center(), at("notif.link", cx).center());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
        cx.run_until_parked_with_frame();
        assert_eq!(at("notif.edit", cx).center().x, to.x, "it follows the pointer before the release");
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked_with_frame();
        let s = saved(&file, cx);
        assert_eq!(s.notification_action_order(), "copy,link,edit,qr,folder,upload,ocr,trim,delete");
        assert_eq!(s.hidden_notif_actions(), "", "a drag is not a click");
    }

    #[gpui::test]
    fn the_welcome_tour_holds_the_same_card_preview_at_its_own_width(cx: &mut TestAppContext) {
        let (_, ref mut cx, file) = page("notif-welcome", cx);
        let (_, ref mut cx) = cx.add_window_view(|_, _| notif::NotifPreview::new(520.));
        cx.run_until_parked_with_frame();
        // Bottom right: the last button ends inside the 520 px column.
        assert!(at("notif.delete", cx).right() <= px(520.));
        click("notif.qr", cx);
        assert_eq!(saved(&file, cx).hidden_notif_actions(), "qr");
    }

    #[gpui::test]
    fn the_leave_field_check_passes_and_leaves_the_page_as_it_was(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("leave-field", cx);
        // The default window: the template, an advanced row, is a pane's height past the switch.
        cx.simulate_resize(gpui::size(px(1060.), px(700.)));
        show(&view, "Hotkeys", cx);
        let on = saved(&file, cx).open_after_save();
        // A window that is not the active one cannot give the field the keyboard.
        assert_eq!(cx.update(|window, cx| leave_field_check(&view, window, cx)), "SKIP (window inactive, the field cannot take focus)");
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked_with_frame();
        let result = cx.update(|window, cx| leave_field_check(&view, window, cx));
        assert_eq!(result, "PASS (Escape, Enter, click beside, press on a switch, switch still clicks)");
        assert_eq!(view.read_with(cx, |v, _| v.at().0), "Hotkeys");
        assert_eq!(saved(&file, cx).open_after_save(), on);
        assert!(cx.update(|_, cx| cx.try_global::<Spots>().is_none()));
    }

    #[gpui::test]
    fn the_variable_bar_types_a_token_into_the_focused_template(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("varbar", cx);
        view.update(cx, |v, _| v.advanced = [true; 10]);
        show(&view, "After capture", cx);
        assert!(cx.debug_bounds("var.%rand%").is_none(), "no bar until the field has the keyboard");
        view.update_in(cx, |p, window, cx| {
            window.activate_window();
            p.template.update(cx, |i, cx| i.focus_all(window, cx))
        });
        cx.run_until_parked_with_frame();
        assert!(at("filenameTemplate", cx).size.width > px(400.), "the field fills its card");
        // The whole text is selected, so the first token replaces it and the second follows.
        click("var.%date%", cx);
        click("var.%i%", cx);
        assert_eq!(saved(&file, cx).filename_template(), "%date%%i%");
    }

    #[gpui::test]
    fn a_link_from_another_page_opens_a_pane_or_a_search(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("open-at", cx);
        let state = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| (TABS[v.tab].0, v.query.clone()));
        cx.update(|_, cx| cx.set_global(SettingsAt(Some(("Hotkeys", "".into())))));
        cx.run_until_parked_with_frame();
        assert_eq!(state(cx), ("Hotkeys", String::new()));
        cx.update(|_, cx| cx.set_global(SettingsAt(Some(("", Action::TrimVideo.name().into())))));
        cx.run_until_parked_with_frame();
        assert_eq!(state(cx).1, Action::TrimVideo.name());
        at("result-Open a recording in the clip editor", cx);
        // Taken once, and a page made while one waits opens at it.
        assert!(cx.update(|_, cx| cx.global::<SettingsAt>().0.is_none()));
        // One row of a pane, as a click on an update asks for it.
        cx.update(|_, cx| cx.set_global(SettingsAt(Some(("General", "Current version".into())))));
        cx.run_until_parked_with_frame();
        view.read_with(cx, |v, _| {
            let key = v.found.unwrap();
            assert_eq!((TABS[v.tab].0, PANES[v.tab][key / 1000 % 1000].title, v.query.as_str()), ("General", "Updates", ""));
        });
        let fresh = cx.update(|_, cx| {
            cx.set_global(SettingsAt(Some(("Editor", "".into()))));
            cx.new(SettingsPage::new)
        });
        assert_eq!(fresh.read_with(cx, |v, _| (TABS[v.tab].0, v.query.is_empty())), ("Editor", true));
    }

    #[gpui::test]
    fn typing_in_the_search_field_filters(cx: &mut TestAppContext) {
        let (view, ref mut cx, _) = page("typing", cx);
        click("settings-search", cx);
        cx.simulate_input("magnifier");
        cx.run_until_parked_with_frame();
        assert_eq!(view.read_with(cx, |v, _| v.query.clone()), "magnifier");
        at("result-Show a magnifier while selecting", cx);
        cx.update(|_, cx| {
            assert_eq!(search("SHOW A MAGNIFIER", cx).len(), 1);
            assert!(search("no such row", cx).is_empty());
            // The logo rows are drawn only with an image watermark, the screenshot's or the replay's.
            settings::update(cx, |s| s.set_watermark_enabled(true));
            assert!(search("logo image", cx).is_empty());
            settings::update(cx, |s| s.set_watermark_type("image"));
            assert_eq!(search("logo image", cx).len(), 1);
        });
    }

    #[gpui::test]
    fn enter_or_a_press_elsewhere_leaves_a_text_field(cx: &mut TestAppContext) {
        let (_, ref mut cx, _) = page("leave", cx);
        let typing = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx).is_some());
        click("settings-search", cx);
        assert!(typing(cx));
        cx.simulate_keystrokes("enter");
        assert!(!typing(cx), "Enter leaves the field");
        click("settings-search", cx);
        click("settings-search", cx);
        assert!(typing(cx), "a press on the field keeps it");
        cx.simulate_click(gpui::point(px(10.), px(10.)), Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(!typing(cx), "a press on a blank spot leaves it");
    }

    #[gpui::test]
    fn import_and_export_round_trip_and_report(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("import", cx);
        let out = file.with_file_name("exported.json");
        cx.update(|_, cx| {
            settings::update(cx, |s| s.set_capture_delay_ms(500));
            settings::get(cx).export(&out, unisic_settings::Value::Null).unwrap();
            settings::update(cx, |s| s.set_capture_delay_ms(0));
        });
        view.update(cx, |v, cx| v.import_from(&out, cx));
        assert_eq!(saved(&file, cx).capture_delay_ms(), 500);
        assert_eq!(view.read_with(cx, |v, _| v.notice.clone()), Some(("Settings imported".into(), false)));
        view.update(cx, |v, cx| v.import_from(std::path::Path::new("/nonexistent/x.json"), cx));
        assert!(view.read_with(cx, |v, _| v.notice.clone().unwrap().1));
    }


    #[gpui::test]
    fn an_import_remakes_what_was_built_from_the_old_settings(cx: &mut TestAppContext) {
        let (view, ref mut cx, file) = page("import-cache", cx);
        let out = file.with_file_name("exported.json");
        cx.update(|_, cx| {
            settings::update(cx, |s| s.set_filename_template("imported"));
            settings::get(cx).export(&out, unisic_settings::Value::Null).unwrap();
            settings::update(cx, |s| s.set_filename_template("before"));
        });
        view.update(cx, |v, cx| {
            v.template = cx.new(|cx| TextInput::new(&"filename-template".into(), "before", cx));
            v.dests = name_list("stale", []);
            v.import_from(&out, cx);
            assert_eq!(v.template.read(cx).text(), "imported");
            assert_eq!((v.dests.1[0], v.imports), ("Use active destination", 1));
        });
    }

    #[test]
    fn a_stored_microphone_that_is_not_listed_keeps_its_own_entry() {
        let usb = || vec![("usb".to_owned(), "USB Mic".to_owned())];
        let (ids, names) = mic_list(usb(), "gone", unavailable_mark());
        assert_eq!((ids.as_slice(), names), (["".to_owned(), "usb".to_owned(), "gone".to_owned()].as_slice(), ["Default input", "USB Mic", "gone (unavailable)"].as_slice()));
        for stored in ["", "default", "usb"] {
            assert_eq!(mic_list(usb(), stored, "").0.len(), 2, "{stored}");
        }
        for code in ["de", "es", "fr", "it", "pl", "ru", "zh_CN"] {
            let row = unisic_i18n::translation_in(code, "", "", "NVIDIA (unavailable)");
            assert!(row.is_some_and(|r| r.starts_with("NVIDIA")), "{code}: {row:?}");
        }
    }

    #[test]
    fn the_watch_folder_is_looked_at_again_only_when_the_setting_changes() {
        let dir = std::env::temp_dir().join(format!("unisic-page-settings-watched-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_string_lossy().into_owned();
        assert!(is_folder(&path));
        std::fs::remove_dir(&dir).unwrap();
        assert!(is_folder(&path), "asked the disk again");
        assert!(!is_folder(&format!("{path}-other")));
        assert!(!is_folder(&path));
    }

    #[test]
    fn a_sound_too_long_for_a_cue_is_not_copied() {
        let file = std::env::temp_dir().join(format!("unisic-page-settings-cue-{}.wav", std::process::id()));
        std::fs::File::create(&file).unwrap().set_len(MAX_CUE_BYTES + 1).unwrap();
        assert_eq!(add_cue(&file), Err("Could not copy the sound file".into()));
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn every_control_key_is_unique() {
        let mut keys = HashSet::new();
        for (t, pane) in PANES.iter().enumerate() {
            for (g, grp) in pane.iter().enumerate() {
                for (i, r) in grp.rows.iter().enumerate() {
                    assert!(keys.insert(key(t, g, i)), "{}", r.label);
                    if let Ctl::Pair(..) = r.ctl {
                        assert!(keys.insert(key(t, g, i) + PAIR_SECOND), "{}", r.label);
                    }
                }
            }
        }
    }
}
