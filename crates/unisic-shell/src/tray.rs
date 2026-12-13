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
    ("chevron-down", Action::CaptureScroll, "Capture scrolling region", 0),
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
    /// Instant replay is buffering: "Save instant replay" replaces "Start instant replay".
    pub replay: bool,
    /// A region was captured before, so it can be captured again.
    pub has_last_region: bool,
    /// Connector name and pixel size per screen, for the "Capture monitor" submenu.
    pub screens: Vec<(String, u32, u32)>,
}

/// Submenu rows of "Capture monitor" start here; separators count up from 1000.
const SCREEN_ID: i32 = 2000;

/// One row of the menu as dbusmenu sees it: id (1-based index into MENU, 0 for a
/// separator, SCREEN_ID + n for a screen), label, enabled.
#[derive(Debug, PartialEq)]
struct Item {
    id: i32,
    label: String,
    enabled: bool,
    children: Vec<Item>,
}

fn layout(hidden: &[Action], supported: &[Action], now: &Dynamic) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    let mut last_group = None;
    for (i, &(_, action, label, group)) in MENU.iter().enumerate() {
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
            items.push(Item { id: 0, label: String::new(), enabled: true, children: Vec::new() });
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
            .map(|(n, (name, w, h))| Item { id: SCREEN_ID + n as i32, label: format!("{name} ({w}x{h})"), enabled, children: Vec::new() })
            .collect();
        items.push(Item { id: i as i32 + 1, label: label.into(), enabled, children });
    }
    items
}

#[cfg(target_os = "linux")]
pub use linux::Tray;

#[cfg(not(target_os = "linux"))]
pub struct Tray;

// shortcut: no tray icon off Linux (Windows wants Shell_NotifyIcon); closing the
// window quits there.
#[cfg(not(target_os = "linux"))]
impl Tray {
    pub(crate) fn start(_hidden: &[Action], _supported: &'static [Action]) -> Option<Self> {
        None
    }
    pub(crate) fn set_hidden(&self, _hidden: &[Action]) {}
    pub(crate) fn set_dynamic(&self, _now: Dynamic) {}
    pub(crate) fn set_icon(&self, _path: &str, _dark: bool) {}
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{Dynamic, Item, MENU, SCREEN_ID, layout};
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

    type Pixmap = (i32, i32, Vec<u8>);

    struct State {
        hidden: Vec<Action>,
        supported: &'static [Action],
        now: Dynamic,
        revision: u32,
    }

    pub struct Tray {
        bus: Connection,
        state: Arc<Mutex<State>>,
        icons: Arc<Mutex<Vec<Pixmap>>>,
        /// The picture's path, the scheme and the red dot, to draw it again with a change.
        look: Mutex<(String, bool, bool)>,
    }

    struct Item_ {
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
            "Unisic (gpui)"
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
            (String::new(), Vec::new(), "Unisic (gpui)".into(), String::new())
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

    fn props(item: &Item) -> Props {
        let mut props = Props::new();
        if item.id == 0 {
            props.insert("type".into(), "separator".into());
        } else {
            props.insert("label".into(), item.label.clone().into());
            props.insert("enabled".into(), item.enabled.into());
            if !item.children.is_empty() {
                props.insert("children-display".into(), "submenu".into());
            }
        }
        props
    }

    impl Menu {
        /// Rows under the ids dbusmenu wants unique and positive: separators count up
        /// from 1000.
        fn rows(&self) -> Vec<(i32, Item)> {
            let state = self.0.lock().unwrap();
            let mut separator = 1000;
            layout(&state.hidden, state.supported, &state.now)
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
            if item.id >= SCREEN_ID {
                let name = self.0.lock().unwrap().now.screens.get((item.id - SCREEN_ID) as usize).map(|s| s.0.clone());
                if let Some(name) = name {
                    send(Event::Monitor(name));
                }
            } else {
                let action = MENU[item.id as usize - 1].1;
                if action == Action::Quit {
                    unisic_log::set_quit_reason("tray menu Quit");
                }
                send(Event::Action(action));
            }
        }
    }

    fn node(id: i32, item: &Item) -> Value<'static> {
        let children: Vec<Value> = item.children.iter().map(|child| node(child.id, child)).collect();
        Value::from(Structure::from((id, props(item), children)))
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
            let rows = self.rows();
            let children: Vec<Value> = match rows.iter().find(|(id, _)| *id == parent) {
                _ if parent == 0 => rows.iter().map(|(id, item)| node(*id, item)).collect(),
                Some((_, item)) => item.children.iter().map(|child| node(child.id, child)).collect(),
                None => Vec::new(),
            };
            let root = Props::from([("children-display".to_string(), Value::from("submenu"))]);
            (revision, (parent, if parent == 0 { root } else { Props::new() }, children))
        }

        fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Props)> {
            let rows = self.flat();
            rows.iter().filter(|(id, _)| ids.is_empty() || ids.contains(id)).map(|(id, item)| (*id, props(item))).collect()
        }

        fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<OwnedValue> {
            let rows = self.flat();
            let value = rows.iter().find(|(row, _)| *row == id).and_then(|(_, item)| props(item).remove(name));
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

    /// The tray picture at `path` (the trayIconPath setting) at the sizes panels ask for,
    /// as StatusNotifierItem's ARGB32 in network byte order. Empty is the app logo, and so
    /// is a file that does not load. One of the app's own monochrome icons is tinted to
    /// stand out on the panel; a file of the user's is shown as it is.
    fn icons(path: &str, dark: bool, badged: bool) -> Vec<Pixmap> {
        use resvg::{tiny_skia as sk, usvg};
        let bundled = match path.strip_prefix(":/resources/icons/tray/") {
            Some("logo-lens.svg") => Some(include_str!("../../../assets/icons/tray/logo-lens.svg")),
            Some("logo-mark.svg") => Some(include_str!("../../../assets/icons/tray/logo-mark.svg")),
            Some("recording-screen.svg") => Some(include_str!("../../../assets/icons/tray/recording-screen.svg")),
            Some("recording.svg") => Some(include_str!("../../../assets/icons/tray/recording.svg")),
            _ => None,
        };
        let vector = |svg: &[u8]| usvg::Tree::from_data(svg, &Default::default()).ok();
        let is_svg = path.to_lowercase().ends_with(".svg") || path.to_lowercase().ends_with(".svgz");
        let file = || (!path.is_empty() && bundled.is_none()).then(|| std::fs::read(path).ok()).flatten();
        let tree = match bundled {
            Some(svg) => vector(svg.as_bytes()),
            None if is_svg => file().and_then(|bytes| vector(&bytes)),
            None => None,
        };
        let raster = (tree.is_none() && !is_svg).then(file).flatten().and_then(|bytes| image::load_from_memory(&bytes).ok());
        let tree = match (&tree, &raster) {
            (None, None) => vector(include_bytes!("../../../assets/unisic.svg")),
            _ => tree,
        };
        // Near-white on a dark panel, near-black on a light one.
        let tint: Option<[u8; 3]> = bundled.map(|_| if dark { [0xEC; 3] } else { [0x2B; 3] });
        [22u32, 32, 48, 64]
            .into_iter()
            .filter_map(|side| {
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
                if badged {
                    badge(side, &mut argb);
                }
                Some((side as i32, side as i32, argb))
            })
            .collect()
    }

    /// trayIconBadged: a red dot in the bottom right corner, 44% of the side, in a dark ring.
    fn badge(side: u32, argb: &mut [u8]) {
        use resvg::tiny_skia as sk;
        let Some(mut dot) = sk::Pixmap::new(side, side) else { return };
        let s = side as f32;
        let (d, m) = ((s * 0.44).round(), (s * 0.04).round());
        let (centre, ring) = (s - m - d / 2., 2. * s / 64.);
        for (r, [red, green, blue]) in [(d / 2. + ring, [0x17, 0x15, 0x3B]), (d / 2., [0xE7, 0x4C, 0x3C])] {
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

    #[test]
    fn the_recording_dot_sits_in_the_bottom_right_corner() {
        let plain = icons("", true, false);
        let dotted = icons("", true, true);
        let px = |icons: &[Pixmap], x: usize, y: usize| icons[3].2[(y * 64 + x) * 4..][..4].to_vec();
        // The dot's centre at 64 px: 64 - 3 - 14.
        assert_eq!(px(&dotted, 47, 47), [255, 0xE7, 0x4C, 0x3C]);
        assert_eq!(px(&dotted, 4, 4), px(&plain, 4, 4));
    }

    #[test]
    fn the_tray_picture_follows_the_path_and_the_scheme() {
        let logo = icons("", true, false);
        assert_eq!(logo.iter().map(|p| (p.0, p.2.len())).collect::<Vec<_>>(), [(22, 22 * 22 * 4), (32, 32 * 32 * 4), (48, 48 * 48 * 4), (64, 64 * 64 * 4)]);
        // A file that is not there, or not a picture, leaves the logo.
        assert_eq!(icons("/nowhere/at/all.png", true, false), logo);
        let own = ":/resources/icons/tray/logo-lens.svg";
        let inked = |icons: &[Pixmap]| icons[3].2.chunks(4).filter(|p| p[0] > 0).map(|p| p[1]).collect::<Vec<_>>();
        let (dark, light) = (inked(&icons(own, true, false)), inked(&icons(own, false, false)));
        assert!(!dark.is_empty() && dark.iter().all(|r| *r == 0xEC) && light.iter().all(|r| *r == 0x2B));

        let file = std::env::temp_dir().join(format!("unisic-tray-{}.svg", std::process::id()));
        std::fs::write(&file, r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#ff0000"/></svg>"##).unwrap();
        let wide = icons(&file.to_string_lossy(), true, false);
        let _ = std::fs::remove_file(&file);
        // Its own colour, fitted and centred: the top rows of the square stay clear.
        let px = |x: usize, y: usize| wide[3].2[(y * 64 + x) * 4..][..4].to_vec();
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
            let shown = Arc::new(Mutex::new(icons("", true, false)));
            let state = Arc::new(Mutex::new(State { hidden: hidden.to_vec(), supported, now: Dynamic::default(), revision: 1 }));
            let bus = connection::Builder::session()
                .and_then(|b| b.serve_at("/StatusNotifierItem", Item_ { icons: shown.clone() }))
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
            let first = bus.clone();
            std::thread::spawn(move || register(&first));
            Some(Self { bus, state, icons: shown, look: Mutex::new((String::new(), true, false)) })
        }

        pub(crate) fn set_hidden(&self, hidden: &[Action]) {
            self.update(|state| state.hidden = hidden.to_vec());
        }

        pub(crate) fn set_dynamic(&self, now: Dynamic) {
            // applyTrayIcon: the red dot while recording or while the replay ring runs.
            let badged = now.recording || now.replay;
            self.update(|state| state.now = now);
            let (path, dark, _) = self.look.lock().unwrap().clone();
            self.set_look(path, dark, badged);
        }

        /// Shows the picture the trayIconPath setting names; `dark` is the system's scheme.
        pub(crate) fn set_icon(&self, path: &str, dark: bool) {
            let badged = self.look.lock().unwrap().2;
            self.set_look(path.into(), dark, badged);
        }

        fn set_look(&self, path: String, dark: bool, badged: bool) {
            let now = icons(&path, dark, badged);
            *self.look.lock().unwrap() = (path, dark, badged);
            let mut shown = self.icons.lock().unwrap();
            if *shown != now {
                *shown = now;
                drop(shown);
                let _ = self.bus.emit_signal(None::<&str>, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "NewIcon", &());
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
        let busy = Dynamic { recording: false, replay: true, has_last_region: true, screens };
        assert!(row(&busy, Action::ReplayToggle).is_none() && row(&busy, Action::InstantReplay).is_some());
        assert!(row(&busy, Action::StopRecording).unwrap().enabled && row(&busy, Action::Recapture).unwrap().enabled);
        let monitor = row(&busy, Action::CaptureMonitor).unwrap();
        let labels: Vec<(i32, &str)> = monitor.children.iter().map(|c| (c.id, c.label.as_str())).collect();
        assert_eq!(labels, [(SCREEN_ID, "DP-1 (2560x1440)"), (SCREEN_ID + 1, "HDMI-A-1 (1920x1080)")]);
    }
}
