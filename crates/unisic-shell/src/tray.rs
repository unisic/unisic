// The tray icon: a StatusNotifierItem and its com.canonical.dbusmenu menu, served
// straight over D-Bus (no GTK, no Qt). The entries are AppContext's trayEntryTable.

use crate::Action;

/// Icon, action, label, group. A separator goes between groups; group 4 (Open Unisic,
/// Quit) cannot be hidden: the menu always keeps a way into the window and a way out.
pub const MENU: &[(&str, Action, &str, u8)] = &[
    ("region", Action::CaptureRegion, "Capture region", 0),
    ("monitor", Action::CaptureFullscreen, "Capture full screen", 0),
    ("monitor", Action::CaptureScreen, "Capture screen under cursor", 0),
    ("monitor", Action::CaptureMonitor, "Capture monitor", 0),
    ("window", Action::CaptureWindow, "Capture window", 0),
    ("line-scroll", Action::CaptureScroll, "Capture scrolling region", 0),
    ("region", Action::Recapture, "Re-capture last region", 0),
    ("measure", Action::Measure, "Measure", 0),
    ("ocr", Action::OcrRegion, "Select text…", 0),
    ("media-record", Action::RecordVideo, "Record video (region)", 1),
    ("media-record", Action::RecordScreen, "Record video (full screen)", 1),
    ("media-record", Action::RecordWindow, "Record video (window)", 1),
    ("gif", Action::RecordGif, "Record GIF (region)", 1),
    ("gif", Action::GifScreen, "Record GIF (full screen)", 1),
    ("media-record", Action::ReplayToggle, "Start instant replay", 1),
    ("document-save", Action::InstantReplay, "Save instant replay", 1),
    ("stop", Action::StopRecording, "Stop recording", 1),
    ("content-copy", Action::CopyLast, "Copy last capture", 2),
    ("upload-cloud", Action::UploadFile, "Upload a file…", 2),
    ("document-send", Action::UploadClipboard, "Upload clipboard", 2),
    ("view-preview", Action::QrClipboard, "QR code of copied text", 2),
    ("monitor", Action::Show, "Open Unisic", 4),
    ("close", Action::Quit, "Quit", 4),
];
pub const LOCKED_GROUP: u8 = 4;

/// What the menu shows differently from one opening to the next (the original's
/// aboutToShow). Whoever owns the fact sets it through `crate::set_tray_state`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dynamic {
    pub recording: bool,
    /// The recording stopped and its file is being written; Stop still shows.
    pub encoding: bool,
    /// Instant replay is buffering: "Save instant replay" replaces "Start instant replay".
    pub replay: bool,
    /// A region was captured before, so it can be captured again.
    pub has_last_region: bool,
    /// Connector name and pixel size per screen, for the "Capture monitor" submenu.
    pub screens: Vec<(String, u32, u32)>,
}

impl Dynamic {
    /// applyTrayIcon: the red dot while recording, not while encoding, or while the ring runs.
    pub fn badged(&self) -> bool {
        (self.recording && !self.encoding) || self.replay
    }

    /// The dot on the icon: red as `badged` has it, else green while there is an `update`.
    fn dot(&self, update: bool) -> Option<Rgb> {
        if self.badged() { Some(RED) } else { update.then_some(GREEN) }
    }
}

type Rgb = [u8; 3];
const RED: Rgb = [0xE7, 0x4C, 0x3C];
const GREEN: Rgb = [0x2E, 0xCC, 0x71];

const TITLE: &str = "Unisic (gpui)";

/// The icon's tooltip where it is one text: the name, and under it the update entry's label.
#[cfg(any(windows, target_os = "macos", test))]
fn tip(update: Option<&str>) -> String {
    update.map_or(TITLE.into(), |label| format!("{TITLE}\n{label}"))
}

/// Submenu rows of "Capture monitor" start here; separators count up from 1000.
const SCREEN_ID: i32 = 2000;

/// One row of the menu as dbusmenu sees it: id (1-based index into MENU, 0 for a
/// separator, SCREEN_ID + n for a screen), label, enabled, the MENU icon ("" for none).
#[derive(Debug, PartialEq)]
struct Item {
    id: i32,
    label: String,
    enabled: bool,
    icon: &'static str,
    children: Vec<Item>,
}

fn layout(hidden: &[Action], supported: &[Action], now: &Dynamic) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    let mut last_group = None;
    for (i, &(icon, action, label, group)) in MENU.iter().enumerate() {
        let shown = match action {
            Action::ReplayToggle => !now.replay,
            Action::InstantReplay => now.replay,
            // One screen: "Capture full screen" already is that screen.
            Action::CaptureMonitor => now.screens.len() > 1,
            _ => true,
        };
        if !shown || (group != LOCKED_GROUP && hidden.contains(&action)) {
            continue;
        }
        if last_group.is_some_and(|g| g != group) {
            items.push(Item { id: 0, label: String::new(), enabled: true, icon: "", children: Vec::new() });
        }
        last_group = Some(group);
        // What the program cannot do yet stays in the menu, disabled.
        let can = group == LOCKED_GROUP || supported.contains(&action);
        let enabled = can
            && match action {
                Action::StopRecording => now.recording || now.replay,
                Action::Recapture => now.has_last_region,
                _ => true,
            };
        let screens = now.screens.iter().enumerate().filter(|_| action == Action::CaptureMonitor);
        let children = screens
            .map(|(n, (name, w, h))| Item { id: SCREEN_ID + n as i32, label: format!("{} ({w}x{h})", name.trim_start_matches(r"\\.\")), enabled, icon: "", children: Vec::new() })
            .collect();
        items.push(Item { id: i as i32 + 1, label: label.into(), enabled, icon, children });
    }
    items
}

/// A row's label in the interface language. Rows are laid out in English: the update
/// entry arrives translated and a screen's name is the desktop's, so both pass as they are.
fn shown(label: &str) -> &str {
    unisic_i18n::translation("AppContext", "", label).unwrap_or(label)
}

/// The update entry's row. It is not in MENU, so the hide list cannot reach it: an
/// update is news, not a shortcut.
const UPDATE_ID: i32 = 3000;
/// The arrow of the main window's update button, green in the menu too.
const UPDATE_ICON: &str = "line-save";

/// kTrayUpdateGroup: the entry gets a group of its own, above Open Unisic.
fn with_update(mut items: Vec<Item>, update: Option<&str>) -> Vec<Item> {
    let Some(label) = update else { return items };
    let open = MENU.iter().position(|e| e.1 == Action::Show).map_or(0, |i| i as i32 + 1);
    let at = items.iter().position(|item| item.id == open).unwrap_or(items.len());
    let row = |id, label: &str, icon| Item { id, label: label.into(), enabled: true, icon, children: Vec::new() };
    items.splice(at..at, [row(UPDATE_ID, label, UPDATE_ICON), row(0, "", "")]);
    items
}

/// AppContext::trayMenuCheck: with Capture region, Select text, Open and Quit hidden,
/// the first two leave the menu and the locked pair stays, no separator leads, trails
/// or doubles, every entry has its glyph, and "Capture monitor" lists the `screens`,
/// shown only when there is more than one.
pub fn menu_check(screens: usize) -> String {
    let all: Vec<Action> = MENU.iter().map(|e| e.1).collect();
    let now = Dynamic { screens: (0..screens).map(|n| (format!("screen {n}"), 1, 1)).collect(), ..Default::default() };
    let rows = layout(&[Action::CaptureRegion, Action::OcrRegion, Action::Show, Action::Quit], &all, &now);
    let labels: Vec<&str> = rows.iter().filter(|r| r.id != 0).map(|r| r.label.as_str()).collect();
    let separator = |r: Option<&Item>| r.is_some_and(|r| r.id == 0);
    let stray = separator(rows.first()) || separator(rows.last()) || rows.windows(2).any(|w| w[0].id == 0 && w[1].id == 0);
    let monitor = rows.iter().find(|r| r.label == "Capture monitor");
    let (entries, shown) = (monitor.map_or(0, |m| m.children.len()), monitor.is_some());
    let monitors = shown == (screens > 1) && (!shown || entries == screens);
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    let no_glyph: Vec<&str> = MENU.iter().map(|e| e.0).filter(|name| draw::menu_svg(name).is_empty()).collect();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    let no_glyph: Vec<&str> = Vec::new();
    let hidden = !labels.contains(&"Capture region") && !labels.contains(&"Select text…");
    let kept = ["Capture full screen", "Open Unisic", "Quit"].iter().all(|l| labels.contains(l));
    if !hidden || !kept || stray || !no_glyph.is_empty() || !monitors {
        return format!(
            "FAIL (hidden gone={hidden}, others + Open/Quit kept={kept}, stray separator={stray}, no glyph: {}, monitor submenu {entries} entries for {screens} screens, shown={shown})",
            no_glyph.join(" ")
        );
    }
    format!("PASS ({} entries listed with glyphs; hide list honoured, Open/Quit locked; monitor submenu lists {screens} screens)", MENU.len())
}

#[cfg(target_os = "linux")]
pub use linux::Tray;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Tray;

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub struct Tray;

// shortcut: no tray icon off Linux, Windows and macOS; closing the window quits there.
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
impl Tray {
    pub(crate) fn start(_hidden: &[Action], _supported: &'static [Action]) -> Option<Self> {
        None
    }
    pub(crate) fn set_hidden(&self, _hidden: &[Action]) {}
    pub(crate) fn set_dynamic(&self, _now: Dynamic) {}
    pub(crate) fn set_update(&self, _label: Option<String>) {}
    pub(crate) fn relabel(&self) {}
    pub(crate) fn set_icon(&self, _path: &str, _dark: bool) {}
}

/// macOS: the icon in the menu bar (an NSStatusItem). Its menu comes from `dock`.
#[cfg(target_os = "macos")]
type Object = objc2::rc::Retained<objc2::runtime::AnyObject>;

#[cfg(target_os = "macos")]
pub struct Tray {
    item: Object,
    now: std::cell::RefCell<Dynamic>,
    /// The update entry's label, while there is one.
    update: std::cell::RefCell<Option<String>>,
    /// The bar's menu and the Dock's, where the update entry goes in each, and its rows
    /// (the entry and a separator), out of the menu while there is no update.
    news: std::cell::RefCell<Vec<(Object, usize, Vec<Object>)>>,
    dot: std::cell::RefCell<Option<Object>>,
    /// The system's look, for the update entry's green.
    dark: std::cell::Cell<bool>,
}

#[cfg(target_os = "macos")]
impl Tray {
    pub(crate) fn start(_hidden: &[Action], _supported: &'static [Action]) -> Option<Self> {
        objc2::MainThreadMarker::new()?;
        // SAFETY: on the main thread; the bar keeps the item while it is retained here.
        unsafe {
            let bar: *mut objc2::runtime::AnyObject = objc2::msg_send![objc2::class!(NSStatusBar), systemStatusBar];
            // NSVariableStatusItemLength
            let item: Option<Object> = objc2::msg_send![bar, statusItemWithLength: -1.0f64];
            item.map(|item| Tray { item, now: Default::default(), update: Default::default(), news: Default::default(), dot: Default::default(), dark: Default::default() })
        }
    }
    pub(crate) fn set_hidden(&self, _hidden: &[Action]) {}
    pub(crate) fn relabel(&self) {}

    pub(crate) fn set_dynamic(&self, now: Dynamic) {
        *self.now.borrow_mut() = now;
        self.mark();
    }

    /// Nothing to do for the same label: the updater's state also moves with every step
    /// of a download.
    pub(crate) fn set_update(&self, label: Option<String>) {
        if *self.update.borrow() != label {
            *self.update.borrow_mut() = label;
            self.place();
            self.mark();
        }
    }

    /// Takes the update entry's `rows` out of a menu gpui built, to put back with an update.
    fn keep(&self, menu: *mut objc2::runtime::AnyObject, rows: std::ops::Range<usize>) {
        // SAFETY: a live NSMenu with at least `rows.end` rows, on the main thread.
        unsafe {
            let Some(menu) = objc2::rc::Retained::retain(menu) else { return };
            let at = rows.start;
            let taken = rows.filter_map(|_| {
                let row: Option<Object> = objc2::msg_send![&*menu, itemAtIndex: at as isize];
                if let Some(row) = &row {
                    let _: () = objc2::msg_send![&*menu, removeItem: &**row];
                }
                row
            });
            let taken = taken.collect();
            self.news.borrow_mut().push((menu, at, taken));
        }
        self.place();
    }

    /// The update entry into both menus, or out of them. Hiding it would leave it to the
    /// Dock, which draws its menu itself, whether it shows.
    fn place(&self) {
        let label = self.update.borrow();
        for (menu, at, rows) in self.news.borrow().iter() {
            for (n, row) in rows.iter().enumerate() {
                // SAFETY: live menus and rows, on the main thread; a row is in one menu or none.
                unsafe {
                    let there: isize = objc2::msg_send![&**menu, indexOfItem: &**row];
                    let separator: bool = objc2::msg_send![&**row, isSeparatorItem];
                    if let Some(label) = label.as_ref().filter(|_| !separator) {
                        let _: () = objc2::msg_send![&**row, setTitle: &*objc2_foundation::NSString::from_str(label)];
                        let _: () = objc2::msg_send![&**row, setImage: menu_image(UPDATE_ICON, self.dark.get()).as_deref()];
                    }
                    if label.is_some() && there < 0 {
                        let _: () = objc2::msg_send![&**menu, insertItem: &**row, atIndex: (at + n) as isize];
                    } else if label.is_none() && there >= 0 {
                        let _: () = objc2::msg_send![&**menu, removeItem: &**row];
                    }
                }
            }
        }
    }

    /// The dot over the picture and the tooltip. A layer, as a template image has no color.
    fn mark(&self) {
        use objc2::{class, msg_send, runtime::AnyObject};
        use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
        #[repr(C)]
        struct CGColor {
            _opaque: [u8; 0],
        }
        // SAFETY: the type encoding CGColorRef has.
        unsafe impl objc2::RefEncode for CGColor {
            const ENCODING_REF: objc2::Encoding = objc2::Encoding::Pointer(&objc2::Encoding::Struct("CGColor", &[]));
        }
        let dot = self.now.borrow().dot(self.update.borrow().is_some());
        // SAFETY: on the main thread, with a live item; what may be null is checked.
        unsafe {
            let button: *mut AnyObject = msg_send![&*self.item, button];
            if button.is_null() {
                return;
            }
            let _: () = msg_send![button, setToolTip: &*NSString::from_str(&tip(self.update.borrow().as_deref()))];
            if let Some(old) = self.dot.take() {
                let _: () = msg_send![&*old, removeFromSuperlayer];
            }
            let Some(dot) = dot else { return };
            let _: () = msg_send![button, setWantsLayer: true];
            let host: *mut AnyObject = msg_send![button, layer];
            let image: *mut AnyObject = msg_send![button, image];
            if host.is_null() || image.is_null() {
                return;
            }
            let (size, bounds): (NSSize, NSRect) = (msg_send![image, size], msg_send![button, bounds]);
            // `badge`'s measures for the picture's height, the ring on the outside.
            let (d, margin, ring) = ((size.height * 0.44).round(), size.height * 0.04, size.height * 2.0 / 64.0);
            let side = d + 2.0 * ring;
            let (right, low) = (bounds.size.width / 2.0 + size.width / 2.0 - margin + ring, size.height / 2.0 - margin + ring);
            let down: bool = msg_send![host, contentsAreFlipped];
            let middle = bounds.size.height / 2.0;
            let at = NSPoint::new(right - side, if down { middle + low - side } else { middle - low });
            let layer: Object = msg_send![class!(CALayer), layer];
            let _: () = msg_send![&*layer, setFrame: NSRect::new(at, NSSize::new(side, side))];
            let _: () = msg_send![&*layer, setCornerRadius: side / 2.0];
            let _: () = msg_send![&*layer, setBorderWidth: ring];
            let color = |[r, g, b]: Rgb| -> Object {
                let of = |c: u8| f64::from(c) / 255.0;
                msg_send![class!(NSColor), colorWithSRGBRed: of(r), green: of(g), blue: of(b), alpha: 1.0f64]
            };
            let (fill, edge) = (color(dot), color([0x17, 0x15, 0x3B]));
            let (fill, edge): (*const CGColor, *const CGColor) = (msg_send![&*fill, CGColor], msg_send![&*edge, CGColor]);
            let _: () = msg_send![&*layer, setBackgroundColor: fill];
            let _: () = msg_send![&*layer, setBorderColor: edge];
            let _: () = msg_send![host, addSublayer: &*layer];
            *self.dot.borrow_mut() = Some(layer);
        }
    }

    /// The trayIconPath picture, 18 points high as the bar's others. The app's monochrome
    /// ones go in as a template, so the bar inks them for its light or dark look.
    pub(crate) fn set_icon(&self, path: &str, dark: bool) {
        use objc2::AllocAnyThread as _;
        use objc2_app_kit::NSImage;
        if self.dark.replace(dark) != dark {
            self.place();
        }
        let own = bundled(path);
        let file = (own.is_none() && !path.is_empty() && !path.starts_with(":/")).then(|| std::fs::read(path).ok()).flatten();
        let load = |bytes: &[u8]| NSImage::initWithData(NSImage::alloc(), &objc2_foundation::NSData::with_bytes(bytes));
        // An SVG needs macOS 14; before it, or for a file that does not load, the PNG logo.
        let image = own
            .map(|own| own.0.as_bytes())
            .or(file.as_deref())
            .and_then(load)
            .or_else(|| load(include_bytes!("../../../assets/unisic.svg")))
            .or_else(|| load(include_bytes!("../../../resources/unisic.png")));
        let Some(image) = image else { return };
        let size = image.size();
        let high = 18.0;
        image.setSize(objc2_foundation::NSSize::new(if size.height > 0.0 { size.width * high / size.height } else { high }, high));
        image.setTemplate(own.is_some_and(|own| own.1));
        // SAFETY: on the main thread (start checked it), with a live item and image.
        unsafe {
            let button: *mut objc2::runtime::AnyObject = objc2::msg_send![&*self.item, button];
            if !button.is_null() {
                let _: () = objc2::msg_send![button, setImage: &*image];
            }
        }
        self.mark();
    }

    /// The menu `dock` built, which the item keeps from here on.
    fn set_menu(&self, menu: *mut objc2::runtime::AnyObject) {
        // SAFETY: a live NSMenu, on the main thread.
        unsafe {
            let _: () = objc2::msg_send![&*self.item, setMenu: menu];
        }
    }
}

/// One entry's icon, 16 points at two pixels each. The menu inks a template for its look,
/// a disabled or a picked row; the update entry's keeps its green.
#[cfg(target_os = "macos")]
fn menu_image(name: &str, dark: bool) -> Option<objc2::rc::Retained<objc2_app_kit::NSImage>> {
    use objc2::AllocAnyThread as _;
    use objc2_app_kit::NSImage;
    let png = draw::png(name, if dark { [0xFF; 3] } else { [0; 3] }, 32)?;
    let image = NSImage::initWithData(NSImage::alloc(), &objc2_foundation::NSData::with_bytes(&png))?;
    image.setSize(objc2_foundation::NSSize::new(16.0, 16.0));
    image.setTemplate(name != UPDATE_ICON);
    Some(image)
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn every_menu_entry_has_an_image_and_only_the_updates_has_a_color() {
    for name in MENU.iter().map(|entry| entry.0).chain([UPDATE_ICON]) {
        let image = menu_image(name, true).expect(name);
        assert_eq!((image.size().width, image.isTemplate()), (16.0, name != UPDATE_ICON), "{name}");
    }
}

/// macOS: the Dock icon's menu and the menu bar icon's take the tray's rows, a click on
/// the Dock icon brings the window back, and the app stays when its last window closes.
// ponytail: the rows are fixed at start, a hide list changed later shows next launch.
#[cfg(target_os = "macos")]
pub(crate) fn dock(hidden: &[Action], supported: &[Action], cx: &mut gpui::App) {
    #[derive(Clone, PartialEq, Debug, gpui::Action)]
    #[action(namespace = unisic, no_json, no_register)]
    struct DockRow(usize);
    // The Dock has its own Open and Quit, the menu bar does not; Capture monitor would
    // need the screens. Also where the update entry is, in a group of its own above Open.
    let rows = |bar: bool| {
        let update = || ("", gpui::MenuItem::action("", DockRow(MENU.len())));
        let separator = || ("", gpui::MenuItem::separator());
        let mut rows = Vec::new();
        let mut news = 0..0;
        let mut group = None;
        for (i, &(icon, action, label, g)) in MENU.iter().enumerate() {
            let visible = if g == LOCKED_GROUP { bar } else { !hidden.contains(&action) && supported.contains(&action) };
            if !visible || action == Action::CaptureMonitor {
                continue;
            }
            if group.is_some_and(|last| last != g) {
                rows.push(separator());
            }
            group = Some(g);
            if g == LOCKED_GROUP && news.is_empty() {
                news = rows.len()..rows.len() + 2;
                rows.extend([update(), separator()]);
            }
            rows.push((icon, gpui::MenuItem::action(shown(label).to_owned(), DockRow(i))));
        }
        if !bar {
            let from = rows.len();
            if from > 0 {
                rows.push(separator());
            }
            rows.push(update());
            news = from..rows.len();
        }
        (rows, news)
    };
    // Each picture once: both menus and the entries that share one hold the same.
    let mut images = std::collections::HashMap::new();
    let mut build = |rows: Vec<(&'static str, gpui::MenuItem)>, cx: &mut gpui::App| -> *mut objc2::runtime::AnyObject {
        let (icons, rows): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        cx.set_dock_menu(rows);
        // SAFETY: on the main thread, asking gpui's own delegate for the menu it just made,
        // which has one item per row.
        unsafe {
            let app: *mut objc2::runtime::AnyObject = objc2::msg_send![objc2::class!(NSApplication), sharedApplication];
            let delegate: *mut objc2::runtime::AnyObject = objc2::msg_send![app, delegate];
            let menu: *mut objc2::runtime::AnyObject = objc2::msg_send![delegate, applicationDockMenu: app];
            for (at, icon) in icons.into_iter().enumerate().filter(|(_, icon)| !menu.is_null() && !icon.is_empty()) {
                let image = images.entry(icon).or_insert_with(|| menu_image(icon, false));
                let row: Option<Object> = objc2::msg_send![menu, itemAtIndex: at as isize];
                if let Some(row) = row {
                    let _: () = objc2::msg_send![&*row, setImage: image.as_deref()];
                }
            }
            menu
        }
    };
    // gpui builds one NSMenu, the Dock's: the menu bar item keeps the first one built.
    if cx.global::<crate::Shell>().tray.is_some() {
        let (rows, news) = rows(true);
        let menu = build(rows, cx);
        if let Some(tray) = cx.global::<crate::Shell>().tray.as_ref()
            && !menu.is_null()
        {
            tray.set_menu(menu);
            tray.keep(menu, news);
        }
    }
    let (rows, news) = rows(false);
    let menu = build(rows, cx);
    if let Some(tray) = cx.global::<crate::Shell>().tray.as_ref() {
        tray.keep(menu, news);
    }
    cx.on_action(|row: &DockRow, cx| {
        let Some(&(_, action, ..)) = MENU.get(row.0) else { return crate::update::clicked(cx) };
        if action == Action::Quit {
            unisic_log::set_quit_reason("tray menu Quit");
        }
        crate::start(action, cx)
    });
    crate::send(crate::Event::Tray(true));
}

/// The Dock icon while the app runs. A binary started outside an app bundle has the
/// Terminal's blank one and gets the PNG logo; Unisic.app has its own (Assets.car),
/// which stays unless `minimal` (dockIconMinimal) puts the aperture alone in its place.
#[cfg(target_os = "macos")]
pub(crate) fn dock_icon(minimal: bool) {
    use objc2::AllocAnyThread as _;
    use objc2_app_kit::{NSApplication, NSImage};
    thread_local!(static SHOWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) });
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    if SHOWN.replace(Some(minimal)) == Some(minimal) {
        return;
    }
    let bundled = std::env::current_exe().is_ok_and(|exe| exe.parent().is_some_and(|dir| dir.ends_with("Contents/MacOS")));
    let bytes: Option<&[u8]> = match (minimal, bundled) {
        (true, _) => Some(include_bytes!("../../../assets/unisic-mark.svg")),
        (false, true) => None,
        (false, false) => Some(include_bytes!("../../../resources/unisic.png")),
    };
    // An SVG needs macOS 14; before it the bundle's icon stays.
    let icon = bytes.and_then(|bytes| NSImage::initWithData(NSImage::alloc(), &objc2_foundation::NSData::with_bytes(bytes)));
    // SAFETY: on the main thread (mtm); None gives the bundle's icon back.
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(icon.as_deref()) };
}

/// The app's own picture a trayIconPath names, as SVG, and whether it is one of the
/// monochrome ones the panel tints; the logo in another color keeps its own.
fn bundled(path: &str) -> Option<(&'static str, bool)> {
    if let Some(name) = path.strip_prefix(":/resources/icons/tray/") {
        let svg = match name {
            "logo-lens.svg" => include_str!("../../../assets/icons/tray/logo-lens.svg"),
            "logo-mark.svg" => include_str!("../../../assets/icons/tray/logo-mark.svg"),
            "recording-screen.svg" => include_str!("../../../assets/icons/tray/recording-screen.svg"),
            "recording.svg" => include_str!("../../../assets/icons/tray/recording.svg"),
            _ => return None,
        };
        return Some((svg, true));
    }
    let svg = match path.strip_prefix(":/resources/icons/logo/")? {
        "logo-blue.svg" => include_str!("../../../assets/logo/logo-blue.svg"),
        "logo-teal.svg" => include_str!("../../../assets/logo/logo-teal.svg"),
        "logo-green.svg" => include_str!("../../../assets/logo/logo-green.svg"),
        "logo-amber.svg" => include_str!("../../../assets/logo/logo-amber.svg"),
        "logo-rose.svg" => include_str!("../../../assets/logo/logo-rose.svg"),
        "logo-graphite.svg" => include_str!("../../../assets/logo/logo-graphite.svg"),
        _ => return None,
    };
    Some((svg, false))
}

/// The enabled row a native menu reports by `id`, a submenu's rows included; 0 is no choice.
#[cfg(any(windows, test))]
fn picked(rows: &[Item], id: i32) -> Option<&Item> {
    rows.iter().flat_map(|row| std::iter::once(row).chain(&row.children)).find(|row| row.id == id && id != 0 && row.enabled)
}

/// What a click on `item` starts; `screens` are the ones its menu listed.
#[cfg(any(target_os = "linux", windows))]
fn chosen(item: &Item, screens: &[(String, u32, u32)]) {
    use crate::{Event, send};
    if item.id == UPDATE_ID {
        send(Event::Update);
    } else if item.id >= SCREEN_ID {
        if let Some(screen) = screens.get((item.id - SCREEN_ID) as usize) {
            send(Event::Monitor(screen.0.clone()));
        }
    } else {
        let action = MENU[item.id as usize - 1].1;
        if action == Action::Quit {
            unisic_log::set_quit_reason("tray menu Quit");
        }
        send(Event::Menu(action));
    }
}

// What the trays draw: the menu glyphs, and off macOS the icon.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
mod draw {
    #[cfg(not(target_os = "macos"))]
    pub(super) type Pixmap = (i32, i32, Vec<u8>);

    /// The tray picture at `path` (the trayIconPath setting) at each of `sides`, as
    /// StatusNotifierItem's ARGB32 in network byte order. Empty is the app logo, and so
    /// is a file that does not load. One of the app's own monochrome icons is tinted to
    /// stand out on the panel; a file of the user's is shown as it is. `gray` (a dev
    /// build) drops the logo's color, so it is told apart from the release beside it;
    /// a picture the user chose keeps its own, and so does the `dot`.
    #[cfg(not(target_os = "macos"))]
    pub(super) fn icons(path: &str, dark: bool, dot: Option<super::Rgb>, gray: bool, sides: &[u32]) -> Vec<Pixmap> {
        use resvg::{tiny_skia as sk, usvg};
        let vector = |svg: &[u8]| usvg::Tree::from_data(svg, &Default::default()).ok();
        let is_svg = path.to_lowercase().ends_with(".svg") || path.to_lowercase().ends_with(".svgz");
        let file = || (!path.is_empty() && !path.starts_with(":/")).then(|| std::fs::read(path).ok()).flatten();
        let own = super::bundled(path);
        let tree = match own {
            Some((svg, _)) => vector(svg.as_bytes()),
            None if is_svg => file().and_then(|bytes| vector(&bytes)),
            None => None,
        };
        let raster = (tree.is_none() && !is_svg).then(file).flatten().and_then(|bytes| image::load_from_memory(&bytes).ok());
        let logo = tree.is_none() && raster.is_none();
        let tree = if logo { vector(include_bytes!("../../../assets/unisic.svg")) } else { tree };
        // Near-white on a dark panel, near-black on a light one.
        let tint: Option<[u8; 3]> = own.filter(|own| own.1).map(|_| if dark { [0xEC; 3] } else { [0x2B; 3] });
        sides
            .iter()
            .filter_map(|&side| {
                let argb: Vec<u8> = if let Some(tree) = &tree {
                    let mut pixmap = sk::Pixmap::new(side, side)?;
                    // Fitted inside the square and centred, whatever the picture's shape.
                    let (w, h) = (tree.size().width(), tree.size().height());
                    let scale = side as f32 / w.max(h);
                    let at = sk::Transform::from_scale(scale, scale).post_translate((side as f32 - w * scale) / 2., (side as f32 - h * scale) / 2.);
                    resvg::render(tree, at, &mut pixmap.as_mut());
                    pixmap
                        .pixels()
                        .iter()
                        .flat_map(|p| {
                            let c = p.demultiply();
                            let [r, g, b] = tint.unwrap_or([c.red(), c.green(), c.blue()]);
                            [c.alpha(), r, g, b]
                        })
                        .collect()
                } else {
                    let fitted = raster.as_ref()?.resize(side, side, image::imageops::FilterType::Triangle).into_rgba8();
                    let (left, top) = ((side - fitted.width()) / 2, (side - fitted.height()) / 2);
                    let mut argb = vec![0u8; (side * side * 4) as usize];
                    for (x, y, p) in fitted.enumerate_pixels() {
                        let at = (((y + top) * side + x + left) * 4) as usize;
                        argb[at..at + 4].copy_from_slice(&[p.0[3], p.0[0], p.0[1], p.0[2]]);
                    }
                    argb
                };
                let mut argb = argb;
                if gray && logo {
                    for p in argb.chunks_exact_mut(4) {
                        // qGray's weights, as the original's dev tray icon.
                        let g = ((p[1] as u32 * 11 + p[2] as u32 * 16 + p[3] as u32 * 5) / 32) as u8;
                        p[1..].fill(g);
                    }
                }
                if let Some(color) = dot {
                    badge(side, color, &mut argb);
                }
                Some((side as i32, side as i32, argb))
            })
            .collect()
    }

    pub(super) fn menu_svg(name: &str) -> &'static str {
        match name {
            "region" => include_str!("../../../assets/icons/region.svg"),
            "monitor" => include_str!("../../../assets/icons/monitor.svg"),
            "window" => include_str!("../../../assets/icons/window.svg"),
            "line-scroll" => include_str!("../../../assets/icons/line-scroll.svg"),
            "measure" => include_str!("../../../assets/icons/measure.svg"),
            "ocr" => include_str!("../../../assets/icons/ocr.svg"),
            "media-record" => include_str!("../../../assets/icons/media-record.svg"),
            "gif" => include_str!("../../../assets/icons/gif.svg"),
            "document-save" => include_str!("../../../assets/icons/document-save.svg"),
            "stop" => include_str!("../../../assets/icons/stop.svg"),
            "content-copy" => include_str!("../../../assets/icons/content-copy.svg"),
            "upload-cloud" => include_str!("../../../assets/icons/upload-cloud.svg"),
            "document-send" => include_str!("../../../assets/icons/document-send.svg"),
            "view-preview" => include_str!("../../../assets/icons/view-preview.svg"),
            "close" => include_str!("../../../assets/icons/close.svg"),
            super::UPDATE_ICON => include_str!("../../../assets/icons/line-save.svg"),
            _ => "",
        }
    }

    /// trayMenuIcon: one entry's monochrome icon in `ink`, straight RGBA, `side` px square.
    /// The update entry's is green, a darker one where dark text says the menu is light.
    pub(super) fn glyph(name: &str, ink: [u8; 3], side: u32) -> Option<Vec<u8>> {
        use resvg::{tiny_skia as sk, usvg};
        let ink = match name {
            super::UPDATE_ICON if ink[1] < 0x80 => [0x1F, 0x9D, 0x55],
            super::UPDATE_ICON => super::GREEN,
            _ => ink,
        };
        let tree = usvg::Tree::from_str(menu_svg(name), &Default::default()).ok()?;
        let mut pixmap = sk::Pixmap::new(side, side)?;
        let scale = side as f32 / tree.size().width().max(tree.size().height());
        resvg::render(&tree, sk::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        Some(pixmap.pixels().iter().flat_map(|p| [ink[0], ink[1], ink[2], p.demultiply().alpha()]).collect())
    }

    /// The same as a PNG file, which D-Bus and AppKit take.
    #[cfg(not(windows))]
    pub(super) fn png(name: &str, ink: [u8; 3], side: u32) -> Option<Vec<u8>> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_raw(side, side, glyph(name, ink, side)?)?.write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(png.into_inner())
    }

    /// CreateIcon's colour bits from StatusNotifierItem's: blue first, alpha straight.
    #[cfg(any(windows, test))]
    pub(super) fn bgra(argb: &[u8]) -> Vec<u8> {
        argb.chunks_exact(4).flat_map(|p| [p[3], p[2], p[1], p[0]]).collect()
    }

    /// A menu bitmap's bits from straight RGBA: blue first, colour scaled by alpha.
    #[cfg(any(windows, test))]
    pub(super) fn premultiplied(rgba: &[u8]) -> Vec<u8> {
        let scaled = |c: u8, a: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
        rgba.chunks_exact(4).flat_map(|p| [scaled(p[2], p[3]), scaled(p[1], p[3]), scaled(p[0], p[3]), p[3]]).collect()
    }

    /// trayIconBadged: a dot in the bottom right corner, 44% of the side, in a dark ring.
    #[cfg(not(target_os = "macos"))]
    fn badge(side: u32, color: super::Rgb, argb: &mut [u8]) {
        use resvg::tiny_skia as sk;
        let Some(mut dot) = sk::Pixmap::new(side, side) else { return };
        let s = side as f32;
        let (d, m) = ((s * 0.44).round(), (s * 0.04).round());
        let (centre, ring) = (s - m - d / 2., 2. * s / 64.);
        for (r, [red, green, blue]) in [(d / 2. + ring, [0x17, 0x15, 0x3B]), (d / 2., color)] {
            let mut paint = sk::Paint::default();
            paint.set_color_rgba8(red, green, blue, 255);
            if let Some(circle) = sk::PathBuilder::from_circle(centre, centre, r) {
                dot.fill_path(&circle, &paint, sk::FillRule::Winding, sk::Transform::identity(), None);
            }
        }
        // Source over the straight-alpha ARGB under it.
        for (p, src) in argb.chunks_exact_mut(4).zip(dot.pixels()) {
            let sa = src.alpha() as f32 / 255.;
            let da = p[0] as f32 / 255. * (1. - sa);
            let a = sa + da;
            if a > 0. {
                let mix = |s: u8, d: u8| ((s as f32 + d as f32 * da) / a).round().min(255.) as u8;
                let out = [(a * 255.).round() as u8, mix(src.red(), p[1]), mix(src.green(), p[2]), mix(src.blue(), p[3])];
                p.copy_from_slice(&out);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::draw::{self, Pixmap};
    use super::{Dynamic, Item, MENU, Rgb, TITLE, chosen, layout, with_update};
    use crate::{APP_ID, Action, Event, send};
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    use zbus::{
        MatchRule,
        blocking::{Connection, MessageIterator, connection},
        interface,
        message::Type,
        zvariant::{ObjectPath, OwnedValue, Structure, Value},
    };

    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    const WATCHER_PATH: &str = "/StatusNotifierWatcher";
    const MENU_PATH: &str = "/MenuBar";

    /// The sizes panels ask for. Plasma scales the nearest pixmap to its panel's icon
    /// size, which blurs the logo's thin rings, so every common size is drawn exactly.
    /// About 70 KB in all, redrawn only when the picture or the badge changes.
    const SIDES: [u32; 11] = [16, 20, 22, 24, 28, 32, 36, 40, 48, 64, 96];

    fn icons(path: &str, dark: bool, dot: Option<Rgb>) -> Vec<Pixmap> {
        draw::icons(path, dark, dot, cfg!(debug_assertions), &SIDES)
    }

    struct State {
        hidden: Vec<Action>,
        supported: &'static [Action],
        now: Dynamic,
        /// The update entry's label, while there is one.
        update: Option<String>,
        revision: u32,
        /// The language the desktop last read the labels in.
        language: &'static str,
        /// The menu's icons as PNG, drawn on the first menu request after a scheme change.
        pngs: Option<Arc<Pngs>>,
        dark: bool,
    }

    type Pngs = HashMap<&'static str, Vec<u8>>;

    pub struct Tray {
        bus: Connection,
        state: Arc<Mutex<State>>,
        icons: Arc<Mutex<Vec<Pixmap>>>,
        /// The picture's path, the scheme and the dot, to draw it again with a change.
        look: Mutex<(String, bool, Option<Rgb>)>,
    }

    struct Item_ {
        state: Arc<Mutex<State>>,
        icons: Arc<Mutex<Vec<Pixmap>>>,
    }

    #[interface(name = "org.kde.StatusNotifierItem")]
    impl Item_ {
        #[zbus(property)]
        fn category(&self) -> &str {
            "ApplicationStatus"
        }
        #[zbus(property)]
        fn id(&self) -> &str {
            APP_ID
        }
        #[zbus(property)]
        fn title(&self) -> &str {
            if cfg!(debug_assertions) { "Unisic (gpui dev)" } else { "Unisic (gpui)" }
        }
        #[zbus(property)]
        fn status(&self) -> &str {
            "Active"
        }
        #[zbus(property)]
        fn window_id(&self) -> u32 {
            0
        }
        #[zbus(property)]
        fn icon_name(&self) -> &str {
            ""
        }
        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<Pixmap> {
            self.icons.lock().unwrap().clone()
        }
        #[zbus(property)]
        fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
            (String::new(), Vec::new(), TITLE.into(), self.state.lock().unwrap().update.clone().unwrap_or_default())
        }
        #[zbus(property)]
        fn item_is_menu(&self) -> bool {
            false
        }
        #[zbus(property)]
        fn menu(&self) -> ObjectPath<'_> {
            ObjectPath::from_static_str_unchecked(MENU_PATH)
        }
        fn activate(&self, _x: i32, _y: i32) {
            send(Event::Action(Action::Show));
        }
        fn secondary_activate(&self, _x: i32, _y: i32) {}
        fn context_menu(&self, _x: i32, _y: i32) {}
        fn scroll(&self, _delta: i32, _orientation: &str) {}
    }

    struct Menu(Arc<Mutex<State>>);

    type Props = HashMap<String, Value<'static>>;

    fn props(item: &Item, pngs: &Pngs) -> Props {
        let mut props = Props::new();
        if item.id == 0 {
            props.insert("type".into(), "separator".into());
        } else {
            props.insert("label".into(), super::shown(&item.label).to_string().into());
            props.insert("enabled".into(), item.enabled.into());
            // QDBusMenu sends a QIcon with no theme name as icon-data.
            if let Some(png) = pngs.get(item.icon) {
                props.insert("icon-data".into(), Value::from(png.clone()));
            }
            if !item.children.is_empty() {
                props.insert("children-display".into(), "submenu".into());
            }
        }
        props
    }

    impl Menu {
        fn pngs(&self) -> Arc<Pngs> {
            let (dark, cached) = {
                let state = self.0.lock().unwrap();
                (state.dark, state.pngs.clone())
            };
            if let Some(pngs) = cached {
                return pngs;
            }
            let rendered = Arc::new(menu_icons(menu_ink(dark)));
            let mut state = self.0.lock().unwrap();
            // The look changed meanwhile: these are in the old ink, the next call draws anew.
            if state.dark != dark {
                return rendered;
            }
            state.pngs.get_or_insert(rendered).clone()
        }

        /// Rows under the ids dbusmenu wants unique and positive: separators count up
        /// from 1000.
        fn rows(&self) -> Vec<(i32, Item)> {
            let state = self.0.lock().unwrap();
            let mut separator = 1000;
            with_update(layout(&state.hidden, state.supported, &state.now), state.update.as_deref())
                .into_iter()
                .map(|item| {
                    let id = if item.id == 0 {
                        separator += 1;
                        separator
                    } else {
                        item.id
                    };
                    (id, item)
                })
                .collect()
        }

        /// Every row with its submenu rows after it, for lookups by id.
        fn flat(&self) -> Vec<(i32, Item)> {
            let mut flat = Vec::new();
            for (id, mut item) in self.rows() {
                let children = std::mem::take(&mut item.children);
                flat.push((id, item));
                flat.extend(children.into_iter().map(|child| (child.id, child)));
            }
            flat
        }

        fn clicked(&self, id: i32) {
            let Some((_, item)) = self.flat().into_iter().find(|(row, item)| *row == id && item.id != 0 && item.enabled) else { return };
            let screens = self.0.lock().unwrap().now.screens.clone();
            chosen(&item, &screens);
        }
    }

    fn node(id: i32, item: &Item, pngs: &Pngs) -> Value<'static> {
        let children: Vec<Value> = item.children.iter().map(|child| node(child.id, child, pngs)).collect();
        Value::from(Structure::from((id, props(item, pngs), children)))
    }

    #[interface(name = "com.canonical.dbusmenu")]
    impl Menu {
        #[zbus(property)]
        fn version(&self) -> u32 {
            3
        }
        #[zbus(property)]
        fn text_direction(&self) -> &str {
            "ltr"
        }
        #[zbus(property)]
        fn status(&self) -> &str {
            "normal"
        }
        #[zbus(property)]
        fn icon_theme_path(&self) -> Vec<String> {
            Vec::new()
        }

        fn get_layout(&self, parent: i32, _depth: i32, _names: Vec<String>) -> (u32, (i32, Props, Vec<Value<'static>>)) {
            let revision = self.0.lock().unwrap().revision;
            let (rows, pngs) = (self.rows(), self.pngs());
            let children: Vec<Value> = match rows.iter().find(|(id, _)| *id == parent) {
                _ if parent == 0 => rows.iter().map(|(id, item)| node(*id, item, &pngs)).collect(),
                Some((_, item)) => item.children.iter().map(|child| node(child.id, child, &pngs)).collect(),
                None => Vec::new(),
            };
            let root = Props::from([("children-display".to_string(), Value::from("submenu"))]);
            (revision, (parent, if parent == 0 { root } else { Props::new() }, children))
        }

        fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Props)> {
            let (rows, pngs) = (self.flat(), self.pngs());
            rows.iter().filter(|(id, _)| ids.is_empty() || ids.contains(id)).map(|(id, item)| (*id, props(item, &pngs))).collect()
        }

        fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<OwnedValue> {
            let (rows, pngs) = (self.flat(), self.pngs());
            let value = rows.iter().find(|(row, _)| *row == id).and_then(|(_, item)| props(item, &pngs).remove(name));
            value.and_then(|v| OwnedValue::try_from(v).ok()).ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("no {name} on {id}")))
        }

        fn event(&self, id: i32, event: &str, _data: Value<'_>, _timestamp: u32) {
            if event == "clicked" {
                self.clicked(id);
            }
        }

        fn event_group(&self, events: Vec<(i32, String, Value<'_>, u32)>) -> Vec<i32> {
            for (id, event, _, _) in events {
                if event == "clicked" {
                    self.clicked(id);
                }
            }
            Vec::new()
        }

        fn about_to_show(&self, _id: i32) -> bool {
            false
        }

        fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
            (Vec::new(), Vec::new())
        }
    }

    /// The palette's window text, which Qt takes from kdeglobals on Plasma.
    fn menu_ink(dark: bool) -> [u8; 3] {
        use unisic_settings::themes::{System, Token};
        let text = System::read(dark).def().expand().get(Token::TextPrimary);
        [(text >> 16) as u8, (text >> 8) as u8, text as u8]
    }

    /// trayMenuIcon: each entry's monochrome icon in the menu text's colour.
    // shortcut: 16 px as QIcon::pixmap(16) at scale 1; a HiDPI panel scales it up.
    fn menu_icons(ink: [u8; 3]) -> Pngs {
        let mut pngs = Pngs::new();
        for name in MENU.iter().map(|entry| entry.0).chain([super::UPDATE_ICON]) {
            if pngs.contains_key(name) {
                continue;
            }
            if let Some(png) = draw::png(name, ink, 16) {
                pngs.insert(name, png);
            }
        }
        pngs
    }

    #[test]
    fn the_dot_sits_in_the_bottom_right_corner_in_its_color() {
        let plain = draw::icons("", true, None, false, &[64]);
        let dotted = draw::icons("", true, Some(super::RED), false, &[64]);
        let grayed = draw::icons("", true, Some(super::GREEN), true, &[64]);
        let px = |icons: &[Pixmap], x: usize, y: usize| icons[0].2[(y * 64 + x) * 4..][..4].to_vec();
        // The dot's centre at 64 px: 64 - 3 - 14.
        assert_eq!(px(&dotted, 47, 47), [255, 0xE7, 0x4C, 0x3C]);
        assert_eq!(px(&dotted, 47, 32), [255, 0x17, 0x15, 0x3B]);
        // A dev build's gray takes the logo's color and leaves the dot's.
        let (gray, tile) = (px(&grayed, 32, 8), px(&plain, 32, 8));
        assert!(gray[1] == gray[2] && gray[2] == gray[3] && gray[0] == tile[0] && tile[1] != tile[3], "{gray:?}");
        assert_eq!(px(&grayed, 47, 47), [255, 0x2E, 0xCC, 0x71]);
    }

    /// Text in an icon needs the system's fonts, and reading them all for one label took
    /// 80 ms and 31 MB: the icons are shapes alone.
    #[test]
    fn no_menu_icon_has_text() {
        assert!(MENU.iter().all(|&(name, ..)| !draw::menu_svg(name).contains("<text")));
    }

    #[test]
    fn every_menu_entry_has_its_icon_in_the_scheme_ink() {
        let (dark, light) = (menu_icons([0xEC; 3]), menu_icons([0x2B; 3]));
        let pixels = |png: &[u8]| image::load_from_memory(png).unwrap().to_rgba8().pixels().filter(|p| p[3] > 0).map(|p| p[0]).collect::<Vec<_>>();
        for &(name, ..) in MENU {
            let (d, l) = (pixels(&dark[name]), pixels(&light[name]));
            assert!(!d.is_empty() && d.iter().all(|r| *r == 0xEC) && l.iter().all(|r| *r == 0x2B), "{name}");
        }
        // The update entry's arrow is green in both: 0x2E and 0x1F are the greens' red.
        let (d, l) = (pixels(&dark[super::UPDATE_ICON]), pixels(&light[super::UPDATE_ICON]));
        assert!(!d.is_empty() && d.iter().all(|r| *r == 0x2E) && l.iter().all(|r| *r == 0x1F));
    }

    #[test]
    fn the_tray_picture_follows_the_path_and_the_scheme() {
        let logo = icons("", true, None);
        assert_eq!(logo.iter().map(|p| (p.0 as u32, p.2.len())).collect::<Vec<_>>(), SIDES.map(|s| (s, (s * s * 4) as usize)));
        let icons = |path: &str, dark: bool| draw::icons(path, dark, None, false, &[64]);
        // A file that is not there, or not a picture, leaves the logo.
        assert_eq!(icons("/nowhere/at/all.png", true), icons("", true));
        let own = ":/resources/icons/tray/logo-lens.svg";
        let inked = |icons: &[Pixmap]| icons[0].2.chunks(4).filter(|p| p[0] > 0).map(|p| p[1]).collect::<Vec<_>>();
        let (dark, light) = (inked(&icons(own, true)), inked(&icons(own, false)));
        assert!(!dark.is_empty() && dark.iter().all(|r| *r == 0xEC) && light.iter().all(|r| *r == 0x2B));
        // The logo in another color keeps it, untinted and not grayed in a dev build.
        let blue = ":/resources/icons/logo/logo-blue.svg";
        assert_ne!(icons(blue, true), icons("", true));
        assert_eq!(draw::icons(blue, true, None, true, &[64]), icons(blue, false));

        let file = std::env::temp_dir().join(format!("unisic-tray-{}.svg", std::process::id()));
        std::fs::write(&file, r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#ff0000"/></svg>"##).unwrap();
        let wide = icons(&file.to_string_lossy(), true);
        // A dev build grays only the logo: the user's picture keeps its color.
        assert_eq!(draw::icons(&file.to_string_lossy(), true, None, true, &[64]), wide);
        let _ = std::fs::remove_file(&file);
        // Its own colour, fitted and centred: the top rows of the square stay clear.
        let px = |x: usize, y: usize| wide[0].2[(y * 64 + x) * 4..][..4].to_vec();
        assert_eq!((px(32, 32), px(32, 4)), (vec![255, 255, 0, 0], vec![0, 0, 0, 0]));
    }

    fn listen(bus: &Connection, rule: zbus::Result<MatchRule<'static>>, mut on: impl FnMut(zbus::Message) + Send + 'static) {
        match rule.and_then(|rule| MessageIterator::for_match_rule(rule, bus, Some(8))) {
            Ok(signals) => {
                std::thread::spawn(move || signals.flatten().for_each(&mut on));
            }
            Err(e) => eprintln!("unisic-gpui: tray: {e}"),
        }
    }

    /// Hands our item to the watcher and reports whether a host is there to show it.
    fn register(bus: &Connection) {
        let name = bus.unique_name().map(|n| n.to_string()).unwrap_or_default();
        let registered = bus.call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierItem", &name.as_str());
        let hosted = registered.is_ok()
            && bus
                .call_method(Some(WATCHER), WATCHER_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(WATCHER, "IsStatusNotifierHostRegistered"))
                .ok()
                .and_then(|r| r.body().deserialize::<OwnedValue>().ok())
                .and_then(|v| bool::try_from(v).ok())
                .unwrap_or(false);
        send(Event::Tray(hosted));
    }

    impl Tray {
        /// None when there is no session bus.
        pub(crate) fn start(hidden: &[Action], supported: &'static [Action]) -> Option<Self> {
            let shown = Arc::new(Mutex::new(icons("", true, None)));
            let state = Arc::new(Mutex::new(State { hidden: hidden.to_vec(), supported, now: Dynamic::default(), update: None, revision: 1, language: unisic_i18n::language(), pngs: None, dark: true }));
            let bus = connection::Builder::session()
                .and_then(|b| b.serve_at("/StatusNotifierItem", Item_ { state: state.clone(), icons: shown.clone() }))
                .and_then(|b| b.serve_at(MENU_PATH, Menu(state.clone())))
                .and_then(|b| b.build());
            let bus = match bus {
                Ok(bus) => bus,
                Err(e) => {
                    eprintln!("unisic-gpui: tray: {e}");
                    return None;
                }
            };
            // The watcher may start after us (a cold login), or restart with the panel:
            // register whenever it takes its name, and again when a host shows up.
            let owner = MatchRule::builder()
                .msg_type(Type::Signal)
                .sender("org.freedesktop.DBus")
                .and_then(|b| b.member("NameOwnerChanged"))
                .and_then(|b| b.arg(0, WATCHER))
                .map(|b| b.build());
            let again = bus.clone();
            listen(&bus, owner, move |message| {
                let gone = message.body().deserialize::<(String, String, String)>().is_ok_and(|(_, _, new)| new.is_empty());
                if gone { send(Event::Tray(false)) } else { register(&again) }
            });
            let host = MatchRule::builder().msg_type(Type::Signal).interface(WATCHER).map(|b| b.build());
            let again = bus.clone();
            listen(&bus, host, move |message| {
                if message.header().member().is_some_and(|m| m.as_str().starts_with("StatusNotifierHost")) {
                    register(&again);
                }
            });
            // colorSchemeChanged: gpui hears the portal's switch only through an open window.
            let scheme = MatchRule::builder()
                .msg_type(Type::Signal)
                .interface("org.freedesktop.portal.Settings")
                .and_then(|b| b.member("SettingChanged"))
                .and_then(|b| b.arg(0, "org.freedesktop.appearance"))
                .and_then(|b| b.arg(1, "color-scheme"))
                .map(|b| b.build());
            listen(&bus, scheme, |message| {
                if let Ok((_, _, scheme)) = message.body().deserialize::<(String, String, OwnedValue)>() {
                    // As gpui reads it: 1 prefers dark, no preference is light.
                    send(Event::Scheme(u32::try_from(scheme).is_ok_and(|s| s == 1)));
                }
            });
            let first = bus.clone();
            std::thread::spawn(move || register(&first));
            Some(Self { bus, state, icons: shown, look: Mutex::new((String::new(), true, None)) })
        }

        pub(crate) fn set_hidden(&self, hidden: &[Action]) {
            self.update(|state| state.hidden = hidden.to_vec());
        }

        pub(crate) fn set_dynamic(&self, now: Dynamic) {
            self.update(|state| state.now = now);
            self.set_dot();
        }

        /// The interface language changed: the desktop reads the menu again.
        pub(crate) fn relabel(&self) {
            let language = unisic_i18n::language();
            if self.state.lock().unwrap().language != language {
                self.update(|state| state.language = language);
            }
        }

        /// Rebuilt only when the entry changes: the updater's state also moves with
        /// every step of a download.
        pub(crate) fn set_update(&self, label: Option<String>) {
            if self.state.lock().unwrap().update == label {
                return;
            }
            self.update(|state| state.update = label);
            self.set_dot();
            self.signal("NewToolTip");
        }

        // Drawn only when the dot changes: a picture is eleven sizes.
        fn set_dot(&self) {
            let dot = {
                let state = self.state.lock().unwrap();
                state.now.dot(state.update.is_some())
            };
            let (path, dark, last) = self.look.lock().unwrap().clone();
            if dot != last {
                self.set_look(path, dark, dot);
            }
        }

        fn signal(&self, name: &str) {
            let _ = self.bus.emit_signal(None::<&str>, "/StatusNotifierItem", "org.kde.StatusNotifierItem", name, &());
        }

        /// Shows the picture the trayIconPath setting names; `dark` is the system's scheme.
        pub(crate) fn set_icon(&self, path: &str, dark: bool) {
            let dot = self.look.lock().unwrap().2;
            self.set_look(path.into(), dark, dot);
        }

        fn set_look(&self, path: String, dark: bool, dot: Option<Rgb>) {
            if self.state.lock().unwrap().dark != dark {
                self.update(|state| (state.dark, state.pngs) = (dark, None));
            }
            let now = icons(&path, dark, dot);
            *self.look.lock().unwrap() = (path, dark, dot);
            let mut shown = self.icons.lock().unwrap();
            if *shown != now {
                *shown = now;
                drop(shown);
                self.signal("NewIcon");
            }
        }

        fn update(&self, change: impl FnOnce(&mut State)) {
            let revision = {
                let mut state = self.state.lock().unwrap();
                change(&mut state);
                state.revision += 1;
                state.revision
            };
            let _ = self.bus.emit_signal(None::<&str>, MENU_PATH, "com.canonical.dbusmenu", "LayoutUpdated", &(revision, 0i32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_layout_hides_disables_and_separates() {
        let now = Dynamic::default();
        let all = layout(&[], &[Action::CaptureRegion], &now);
        // Without a second screen or a running replay, two entries are out; a
        // separator sits between each of the four groups.
        assert_eq!(all.len(), MENU.len() - 2 + 3);
        assert_eq!((all[0].id, all[0].label.as_str(), all[0].enabled), (1, "Capture region", true));
        assert!(!all[1].enabled);
        let quit = all.last().unwrap();
        assert_eq!((quit.label.as_str(), quit.enabled), ("Quit", true));

        // A hidden group takes its separator along; the locked entries cannot be hidden.
        let hidden: Vec<Action> = MENU.iter().filter(|e| e.3 != 2).map(|e| e.1).collect();
        let rows = layout(&hidden, &[], &now);
        let labels: Vec<&str> = rows.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Copy last capture", "Upload a file…", "Upload clipboard", "QR code of copied text", "", "Open Unisic", "Quit"]);
    }

    #[test]
    fn the_update_entry_has_a_group_of_its_own_above_open_and_cannot_be_hidden() {
        let (now, all): (_, Vec<Action>) = (Dynamic::default(), MENU.iter().map(|e| e.1).collect());
        let labels = |hidden: &[Action], update| -> Vec<String> { with_update(layout(hidden, &all, &now), update).into_iter().map(|i| i.label).collect() };
        assert_eq!(labels(&[], None).len(), layout(&[], &all, &now).len());
        let shown = labels(&[], Some("Restart to update to Unisic 0.2.0"));
        assert_eq!(shown[shown.len() - 6..], ["QR code of copied text", "", "Restart to update to Unisic 0.2.0", "", "Open Unisic", "Quit"]);
        // Everything hidden: the entry stays, with the locked pair.
        assert_eq!(labels(&all, Some("Update available - Unisic 0.2.0")), ["Update available - Unisic 0.2.0", "", "Open Unisic", "Quit"]);
        let row = with_update(layout(&all, &all, &now), Some("x")).remove(0);
        assert_eq!((row.id, row.enabled, row.icon), (UPDATE_ID, true, UPDATE_ICON));
    }

    #[test]
    fn the_menu_check_passes_for_one_screen_and_for_three() {
        assert!(menu_check(1).starts_with("PASS"), "{}", menu_check(1));
        assert!(menu_check(3).ends_with("monitor submenu lists 3 screens)"), "{}", menu_check(3));
    }

    #[test]
    fn menu_follows_the_recording_and_the_screens() {
        let all: Vec<Action> = MENU.iter().map(|e| e.1).collect();
        let row = |now: &Dynamic, action: Action| {
            let at = MENU.iter().position(|e| e.1 == action).unwrap() as i32 + 1;
            layout(&[], &all, now).into_iter().find(|i| i.id == at)
        };
        let idle = Dynamic::default();
        assert!(row(&idle, Action::ReplayToggle).is_some() && row(&idle, Action::InstantReplay).is_none());
        assert!(!row(&idle, Action::StopRecording).unwrap().enabled && !row(&idle, Action::Recapture).unwrap().enabled);
        assert!(row(&idle, Action::CaptureMonitor).is_none());

        let screens = vec![("DP-1".to_string(), 2560, 1440), ("HDMI-A-1".to_string(), 1920, 1080)];
        let busy = Dynamic { recording: false, encoding: false, replay: true, has_last_region: true, screens };
        assert!(row(&busy, Action::ReplayToggle).is_none() && row(&busy, Action::InstantReplay).is_some());
        assert!(row(&busy, Action::StopRecording).unwrap().enabled && row(&busy, Action::Recapture).unwrap().enabled);
        let monitor = row(&busy, Action::CaptureMonitor).unwrap();
        let labels: Vec<(i32, &str)> = monitor.children.iter().map(|c| (c.id, c.label.as_str())).collect();
        assert_eq!(labels, [(SCREEN_ID, "DP-1 (2560x1440)"), (SCREEN_ID + 1, "HDMI-A-1 (1920x1080)")]);
    }

    #[test]
    fn the_red_dot_goes_when_the_file_starts_encoding_and_stop_stays() {
        let all: Vec<Action> = MENU.iter().map(|e| e.1).collect();
        let stop = |now: &Dynamic| layout(&[], &all, now).into_iter().any(|i| i.label == "Stop recording" && i.enabled);
        let recording = Dynamic { recording: true, ..Default::default() };
        let encoding = Dynamic { encoding: true, ..recording.clone() };
        assert!(recording.badged() && stop(&recording));
        assert!(!encoding.badged() && stop(&encoding));
        assert!(Dynamic { replay: true, ..encoding.clone() }.badged());
        // An update's green dot gives way to the red one.
        assert_eq!((recording.dot(true), encoding.dot(true), encoding.dot(false)), (Some(RED), Some(GREEN), None));
        assert_eq!((tip(None).as_str(), tip(Some("news")).as_str()), ("Unisic (gpui)", "Unisic (gpui)\nnews"));
    }

    #[test]
    fn a_native_menu_id_finds_its_enabled_row() {
        let all: Vec<Action> = MENU.iter().map(|e| e.1).collect();
        let now = Dynamic { screens: vec![("DP-1".into(), 1920, 1080), ("DP-2".into(), 1280, 720)], ..Default::default() };
        let rows = layout(&[], &all, &now);
        assert_eq!(picked(&rows, 1).map(|r| r.label.as_str()), Some("Capture region"));
        assert_eq!(picked(&rows, SCREEN_ID + 1).map(|r| r.label.as_str()), Some("DP-2 (1280x720)"));
        // Nothing chosen, a separator, a greyed row (no recording to stop), an id of no row.
        let stop = MENU.iter().position(|e| e.1 == Action::StopRecording).unwrap() as i32 + 1;
        assert!([0, stop, SCREEN_ID + 2, 999].iter().all(|id| picked(&rows, *id).is_none()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn windows_pixels_are_blue_first() {
        assert_eq!(draw::bgra(&[0x80, 1, 2, 3]), [3, 2, 1, 0x80]);
        assert_eq!(draw::premultiplied(&[255, 100, 0, 0x80, 9, 9, 9, 0]), [0, 50, 128, 0x80, 0, 0, 0, 0]);
    }
}
