// KWin's org.kde.KWin.ScreenShot2, after unisic/src/capture/KWinScreenShot2.cpp:
// the reply carries the metadata, the pixels arrive raw on a pipe we pass in.

use crate::{DESKTOP_ID, DISPLAY_NAME, Image, Show, Target};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    collections::HashMap,
    fs,
    io::{self, PipeReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};
use zbus::{
    blocking::Connection,
    zvariant::{Fd, OwnedValue, Value},
};

/// The menu entry of the builds up to 0.9.0-beta.
const BETA_ENTRY: &str = "app.unisic.UnisicGpui.desktop";

type Options<'a> = HashMap<&'static str, Value<'a>>;

pub fn capture(bus: &Connection, target: &Target, show: Show) -> Result<Image, String> {
    // Asked for from our own window, it is the one under it unless ours may be in the shot.
    let other = match target {
        Target::ActiveWindow if !show.own => window_to_capture().inspect_err(|e| eprintln!("unisic: KWin script: {e}")).ok().flatten(),
        _ => None,
    };
    shoot(show, |options, fd| match (target, &other) {
        (Target::FullScreen, _) => bus.call_method(DEST, PATH, IFACE, "CaptureWorkspace", &(options, fd)),
        (Target::ActiveWindow, Some(id)) => bus.call_method(DEST, PATH, IFACE, "CaptureWindow", &(id, options, fd)),
        (Target::ActiveWindow, None) => bus.call_method(DEST, PATH, IFACE, "CaptureActiveWindow", &(options, fd)),
        (Target::ActiveScreen, _) => bus.call_method(DEST, PATH, IFACE, "CaptureActiveScreen", &(options, fd)),
        (Target::Screen(name), _) => bus.call_method(DEST, PATH, IFACE, "CaptureScreen", &(name, options, fd)),
    })
}

/// The output KWin puts a new window on: the one under the pointer unless the user made
/// the active screen follow the focus.
pub fn active_output() -> Option<String> {
    let bus = Connection::session().ok()?;
    bus.call_method(DEST, "/KWin", Some("org.kde.KWin"), "activeOutputName", &()).ok()?.body().deserialize().ok()
}

/// KWin's id of the topmost window of another process, when the active window is ours
/// (the Window tile was just clicked); None when the active one is the one to take.
fn window_to_capture() -> Result<Option<String>, String> {
    let pid = std::process::id();
    // It always answers, with "" when the active window is fine or nothing else is up.
    let id = ask_script("window", |answer| {
        format!(
            r#"var id = "";
try {{
    var active = workspace.activeWindow;
    if (active && active.pid == {pid}) {{
        var order = workspace.stackingOrder;
        for (var i = order.length - 1; i >= 0; --i) {{
            var w = order[i];
            var here = w.onAllDesktops || w.desktops.indexOf(workspace.currentDesktop) >= 0;
            if (w.pid != {pid} && (w.normalWindow || w.dialog) && !w.minimized && here) {{
                id = w.internalId.toString();
                break;
            }}
        }}
    }}
}} catch (e) {{}}
{answer}(id);
"#
        )
    })?;
    Ok((!id.is_empty()).then_some(id))
}

/// KWinWindowGeometry::queryActiveWindow: the active window's frame, x, y, width and
/// height in logical desktop pixels; None when there is none.
pub fn active_window() -> Result<Option<[i32; 4]>, String> {
    let rect = ask_script("active", |answer| {
        format!(
            r#"var g = "";
try {{
    var w = workspace.activeWindow || workspace.activeClient;
    if (w) {{
        var f = w.frameGeometry;
        g = [f.x, f.y, f.width, f.height].map(Math.round).join(",");
    }}
}} catch (e) {{}}
{answer}(g);
"#
        )
    })?;
    Ok(parse_rect(&rect))
}

/// Every visible top-level window on the current desktop, front-most first, in logical
/// desktop pixels, excluding our own windows and KWin's own surfaces.
pub fn visible_windows() -> Result<Vec<[i32; 4]>, String> {
    let pid = std::process::id();
    let list = ask_script("windows", |answer| {
        format!(
            r#"var out = [];
try {{
    var order = workspace.stackingOrder;
    for (var i = order.length - 1; i >= 0; --i) {{
        var w = order[i];
        var here = w.onAllDesktops || w.desktops.indexOf(workspace.currentDesktop) >= 0;
        if (w.pid != {pid} && (w.normalWindow || w.dialog) && !w.minimized && here && w.resourceClass != "kwin_wayland") {{
            var f = w.frameGeometry;
            out.push([f.x, f.y, f.width, f.height].map(Math.round).join(","));
        }}
    }}
}} catch (e) {{}}
{answer}(out.join("\n"));
"#
        )
    })?;
    Ok(parse_rects(&list))
}

/// The caption, program pid and window class of the active window, or where that is
/// KWin's own, or ours without `own`, of the topmost normal window under it; None when there is none.
pub fn focused_window(own: bool) -> Result<Option<(String, Option<u32>, String)>, String> {
    // No window has pid 0.
    let skip = if own { 0 } else { std::process::id() };
    let text = ask_script("focused", |answer| {
        format!(
            r#"var t = "";
try {{
    var fits = function (w) {{ return w && w.normalWindow && !w.minimized && w.pid != {skip} && w.resourceClass != "kwin_wayland"; }};
    var w = workspace.activeWindow || workspace.activeClient;
    var s = workspace.stackingOrder;
    for (var i = s.length - 1; !fits(w) && i >= 0; i--) w = s[i];
    if (fits(w)) t = [w.pid, w.resourceClass, w.caption].join("\n");
}} catch (e) {{}}
{answer}(t);
"#
        )
    })?;
    Ok(parse_focused(&text))
}

fn parse_focused(text: &str) -> Option<(String, Option<u32>, String)> {
    let mut lines = text.splitn(3, '\n');
    let (pid, class, caption) = (lines.next()?, lines.next()?, lines.next()?);
    Some((caption.to_owned(), pid.parse().ok().filter(|p| *p > 0), class.to_owned()))
}

fn parse_rect(text: &str) -> Option<[i32; 4]> {
    let v: Vec<i32> = text.split(',').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
    let [x, y, w, h] = v[..] else { return None };
    (w > 0 && h > 0).then_some([x, y, w, h])
}

fn parse_rects(text: &str) -> Vec<[i32; 4]> {
    text.lines().filter_map(parse_rect).collect()
}

/// Runs a script in KWin and returns the string it hands to the function named in the
/// call `script` makes of its argument. Only a KWin script sees the stacking order and
/// the active window, and it answers by calling a method on this connection: nothing
/// serves it, the call is read off the wire.
fn ask_script(kind: &str, script: impl FnOnce(&str) -> String) -> Result<String, String> {
    // A connection of its own: the stream below would also swallow the capture's replies.
    let bus = Connection::session().map_err(|e| e.to_string())?;
    ask_script_on(bus, kind, script, std::time::Duration::from_secs(2))
}

fn ask_script_on(bus: Connection, kind: &str, script: impl FnOnce(&str) -> String, limit: std::time::Duration) -> Result<String, String> {
    const SCRIPTING: Option<&str> = Some("org.kde.kwin.Scripting");
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let me = bus.unique_name().ok_or("no unique bus name")?.to_string();
    let pid = std::process::id();
    let plugin = format!("unisic-{kind}-{pid}-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let path = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(format!("{plugin}.js"));
    let answer = format!(r#"function (a) {{ callDBus("{me}", "/unisic", "app.unisic.Unisic", "Answer", a); }}"#);
    fs::write(&path, script(&format!("({answer})"))).map_err(|e| format!("{}: {e}", path.display()))?;
    let (answer, heard) = std::sync::mpsc::channel();
    let calls = zbus::blocking::MessageIterator::from(&bus);
    let listener = std::thread::spawn(move || {
        for message in calls {
            let Ok(message) = message else { break };
            if message.header().member().is_some_and(|m| m.as_str() == "Answer") {
                let _ = answer.send(message.body().deserialize::<String>().unwrap_or_default());
                break;
            }
        }
    });
    let ran = run_script(&bus, &path, &plugin).map_err(|e| e.to_string());
    let said = ran.and_then(|()| heard.recv_timeout(limit).map_err(|_| "no answer from the script".to_string()));
    let _ = bus.call_method(DEST, "/Scripting", SCRIPTING, "unloadScript", &(&plugin,));
    let _ = fs::remove_file(&path);
    // Closing the private connection unblocks the iterator when KWin never called back.
    let _ = bus.close();
    let _ = listener.join();
    said
}

/// Loads a script into KWin and starts it, not waiting for it to run. Not through the
/// script's own `run`: KWin numbers a script by how many there are, so once an earlier one
/// is unloaded a new one can share its number, and its D-Bus path, with one still there.
pub fn run_script(bus: &Connection, path: &Path, plugin: &str) -> zbus::Result<()> {
    const SCRIPTING: Option<&str> = Some("org.kde.kwin.Scripting");
    let id: i32 = bus.call_method(DEST, "/Scripting", SCRIPTING, "loadScript", &(path.to_string_lossy(), plugin))?.body().deserialize()?;
    if id < 0 {
        return Err(zbus::Error::Failure(format!("KWin did not load {plugin}")));
    }
    bus.call_method(DEST, "/Scripting", SCRIPTING, "start", &()).map(drop)
}

/// Loads the script behind `keep_window_place`. It lives in KWin until unloaded: one of an
/// earlier run goes first, and ours can stay behind after a crash, where it matches no
/// window, as it only looks at this process's.
pub fn keep_place(caption: &str) -> Result<(), String> {
    const SCRIPTING: Option<&str> = Some("org.kde.kwin.Scripting");
    if !super::on_kwin() {
        return Ok(());
    }
    let bus = Connection::session().map_err(|e| e.to_string())?;
    let plugin = if cfg!(debug_assertions) { "unisic-place-dev" } else { "unisic-place" };
    let path = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(format!("{plugin}.js"));
    fs::write(&path, place_script(std::process::id(), caption)).map_err(|e| format!("{}: {e}", path.display()))?;
    let _ = bus.call_method(DEST, "/Scripting", SCRIPTING, "unloadScript", &(plugin,));
    let ran = run_script(&bus, &path, plugin).map_err(|e| e.to_string());
    let _ = fs::remove_file(&path);
    ran
}

/// The window's place is noted as it goes and set as it comes back, when a screen still has
/// its middle. A maximized or full-screen one covers its screen either way: left to KWin.
fn place_script(pid: u32, caption: &str) -> String {
    format!(
        r#"var seen = null;
function ours(w) {{ return w && w.normalWindow && w.pid == {pid} && w.caption == {caption:?}; }}
function covers(f, a) {{ return f.width >= a.width && f.height >= a.height; }}
workspace.windowRemoved.connect(function (w) {{
    if (!ours(w)) return;
    var f = w.frameGeometry;
    seen = w.fullScreen || covers(f, workspace.clientArea(KWin.MaximizeArea, w)) ? null : {{ x: f.x, y: f.y, width: f.width, height: f.height }};
}});
workspace.windowAdded.connect(function (w) {{
    if (!ours(w) || !seen) return;
    var x = seen.x + seen.width / 2, y = seen.y + seen.height / 2;
    var on = workspace.screens.some(function (s) {{
        var g = s.geometry;
        return x >= g.x && x < g.x + g.width && y >= g.y && y < g.y + g.height;
    }});
    if (on) w.frameGeometry = seen;
}});
"#
    )
}

/// One rectangle of the desktop in logical coordinates, at native resolution.
pub fn capture_area(bus: &Connection, [x, y, w, h]: [i32; 4], cursor: bool) -> Result<Image, String> {
    shoot(Show { cursor, own: false }, |options, fd| bus.call_method(DEST, PATH, IFACE, "CaptureArea", &(x, y, w as u32, h as u32, options, fd)))
}

const DEST: Option<&str> = Some("org.kde.KWin");
const PATH: &str = "/org/kde/KWin/ScreenShot2";
const IFACE: Option<&str> = Some("org.kde.KWin.ScreenShot2");

fn shoot(show: Show, request: impl FnOnce(Options, Fd) -> zbus::Result<zbus::Message>) -> Result<Image, String> {
    let (mut reader, writer) = io::pipe().map_err(|e| format!("pipe: {e}"))?;
    let options = HashMap::from([
        ("include-cursor", Value::from(show.cursor)),
        // KWin leaves the caller's windows out unless told not to.
        ("hide-caller-windows", Value::from(!show.own)),
        ("include-decoration", Value::from(true)),
        ("include-shadow", Value::from(false)),
        ("native-resolution", Value::from(true)),
    ]);
    let reply = request(options, Fd::from(&writer));
    // KWin has its own copy now; ours would keep a stalled KWin from reading as EOF.
    drop(writer);
    let meta: HashMap<String, OwnedValue> =
        reply.and_then(|r| r.body().deserialize()).map_err(|e| e.to_string())?;
    let num = |key: &str| {
        meta.get(key).and_then(|v| u32::try_from(v).ok()).ok_or_else(|| format!("reply has no {key}"))
    };
    let (width, height, stride, format) = (num("width")?, num("height")?, num("stride")? as usize, num("format")?);
    let len = stride.checked_mul(height as usize).ok_or("image size overflows")?;
    let mut raw = vec![0; len];
    read_full(&mut reader, &mut raw)?;
    raw_to_image(raw, width, height, stride, format)
}

fn read_full(pipe: &mut PipeReader, buf: &mut [u8]) -> Result<(), String> {
    let mut got = 0;
    while got < buf.len() {
        // A KWin that stalls without closing its end would otherwise hang this thread for good.
        match poll(&mut [PollFd::new(&*pipe, PollFlags::IN)], Some(&Timespec { tv_sec: 30, tv_nsec: 0 })) {
            Ok(0) => return Err("timed out reading the image from KWin".into()),
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(format!("poll: {e}")),
        }
        match pipe.read(&mut buf[got..]) {
            Ok(0) => return Err(format!("KWin closed the pipe after {got} of {} bytes", buf.len())),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("reading the pipe: {e}")),
        }
    }
    Ok(())
}

/// Rows of `stride` bytes in a QImage format (KWin sends its enum value) to packed
/// straight RGBA, in place.
fn raw_to_image(raw: Vec<u8>, width: u32, height: u32, stride: usize, format: u32) -> Result<Image, String> {
    // (blue first in memory, alpha kept, alpha premultiplied); ARGB32 is BGRA on little-endian.
    let (bgr, alpha, premultiplied) = match format {
        4 => (true, false, false),   // RGB32
        5 => (true, true, false),    // ARGB32
        6 => (true, true, true),     // ARGB32_Premultiplied
        16 => (false, false, false), // RGBX8888
        17 => (false, true, false),  // RGBA8888
        18 => (false, true, true),   // RGBA8888_Premultiplied
        _ => return Err(format!("unsupported pixel format {format}")),
    };
    crate::pixels::pack(raw, width, height, stride, bgr, alpha, premultiplied)
}

/// KWin serves ScreenShot2 only to a process whose /proc/<pid>/exe is the Exec of an
/// installed .desktop file that lists the interface in X-KDE-DBUS-Restricted-Interfaces,
/// looked up in KDE's service cache, and its screencast by X-KDE-Wayland-Interfaces. So
/// this writes our own entry (UnisicDev for a debug build) and rebuilds the cache. The
/// entry's icon is installed beside it, else the taskbar shows a generic one for windows
/// of our app id. Every other desktop gets it too, for that icon and the theme gallery's
/// links. `launcher` is the program that outlives this process: an AppImage, not its mount.
/// Returns the path when it wrote the entry.
pub fn ensure_desktop_file(launcher: &Path, replace: bool) -> io::Result<Option<PathBuf>> {
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"));
    let data = dirs::data_dir().ok_or_else(|| io::Error::other("no XDG data directory"))?;
    let icons = data.join("icons/hicolor/scalable/apps");
    let icon = icons.join(format!("{DESKTOP_ID}.svg"));
    let logo = icon_svg(cfg!(debug_assertions));
    if !fs::read_to_string(&icon).is_ok_and(|old| old == logo) {
        fs::create_dir_all(&icons)?;
        write_anew(&icon, &logo)?;
    }
    let dir = data.join("applications");
    let path = dir.join(format!("{DESKTOP_ID}.desktop"));
    let installed = || dir.join(BETA_ENTRY).exists() || system_data_dirs().iter().any(|data| data.join("applications").join(BETA_ENTRY).exists());
    let running = std::env::current_exe()?;
    if replace {
        let _ = fs::remove_file(dir.join("app.unisic.UnisicGpui.KWin.desktop"));
    }
    let mut entries: Vec<_> = menu_entries(launcher, kde.then_some(&*running), replace && installed())
        .into_iter()
        .map(|(name, exe, shown)| (dir.join(name), desktop_file_text(&exe.to_string_lossy(), &icon.to_string_lossy(), shown)))
        .collect();
    entries.retain(|(path, text)| !fs::read_to_string(path).is_ok_and(|old| old == *text));
    if entries.is_empty() {
        return Ok(None);
    }
    fs::create_dir_all(&dir)?;
    for (path, text) in entries {
        fs::write(path, text)?;
    }
    // Without the rebuild KWin would not see the entry until the next login, and GNOME and
    // the others would never offer it for a link.
    let mut rebuild = if kde { Command::new("kbuildsycoca6") } else { Command::new("update-desktop-database") };
    if !kde {
        rebuild.arg(&dir);
    }
    let status = rebuild.stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("{} {status}", rebuild.get_program().display())));
    }
    Ok(Some(path))
}

/// The C++ version leaves its icon read-only (QFile::copy out of its resources), which a
/// plain write cannot replace.
fn write_anew(path: &Path, text: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => fs::write(path, text),
    }
}

/// The entries to write: file name, the program it starts, whether menus show it. Ours
/// starts `launcher`. KWin asks for the `running` binary, which for an AppImage sits in a
/// mount that goes with the process: nothing that menus and pins start may name it, so it
/// gets a hidden entry. With `replace` the beta's entry starts this app too, for the pins it
/// left, and hides the system's behind the user's folder.
fn menu_entries<'a>(launcher: &'a Path, running: Option<&'a Path>, replace: bool) -> Vec<(String, &'a Path, bool)> {
    let mut entries = vec![(format!("{DESKTOP_ID}.desktop"), launcher, true)];
    if replace {
        entries.push((BETA_ENTRY.into(), launcher, false));
    }
    if let Some(running) = running.filter(|running| *running != launcher) {
        entries.push((format!("{DESKTOP_ID}.KWin.desktop"), running, false));
    }
    entries
}

/// $XDG_DATA_DIRS, or the default the specification gives.
fn system_data_dirs() -> Vec<PathBuf> {
    let dirs = std::env::var_os("XDG_DATA_DIRS").filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    std::env::split_paths(&dirs).collect()
}

/// The logo, every color turned to its gray (qGray's weights) when `gray`. Done on the
/// text, as Qt's SVG renderer has no filters.
fn icon_svg(gray: bool) -> String {
    let logo = include_str!("../../../../assets/unisic.svg");
    if !gray {
        return logo.to_string();
    }
    let mut out = String::with_capacity(logo.len());
    let mut rest = logo;
    while let Some(at) = rest.find('#') {
        let (head, tail) = rest.split_at(at);
        out += head;
        let hex = tail.get(1..7).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()) && !tail[7..].starts_with(|c: char| c.is_ascii_alphanumeric()));
        match hex.map(|h| u32::from_str_radix(h, 16).unwrap_or(0)) {
            Some(c) => {
                let g = ((c >> 16 & 0xFF) * 11 + (c >> 8 & 0xFF) * 16 + (c & 0xFF) * 5) / 32;
                out += &format!("#{g:02X}{g:02X}{g:02X}");
                rest = &tail[7..];
            }
            None => {
                out.push('#');
                rest = &tail[1..];
            }
        }
    }
    out + rest
}

/// `icon` is a path, not a theme name: Plasma's task manager kept a freshly written
/// themed icon blank behind its stale icon caches, while KWin's switcher found it.
/// An entry that is not `shown` in menus still counts for KWin and for pins.
fn desktop_file_text(exe: &str, icon: &str, shown: bool) -> String {
    // Quoted per the Desktop Entry spec: a bare path with a space breaks the entry and KWin's check.
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"");
    // unisic://theme/<id> links of the theme gallery; a dev build never takes them from
    // the installed app.
    let links = match (cfg!(debug_assertions), shown) {
        (true, _) => "",
        (false, true) => " %u\nMimeType=x-scheme-handler/unisic;",
        (false, false) => " %u\nNoDisplay=true",
    };
    format!(
        "[Desktop Entry]\nType=Application\nName={DISPLAY_NAME}\n\
         Comment=Screenshots, annotations, uploads and GIF recording\nExec=\"{exe}\"{links}\n\
         Icon={icon}\nTerminal=false\nCategories=Utility;Graphics;\n\
         X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n\
         X-KDE-Wayland-Interfaces=zkde_screencast_unstable_v1\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qimage_formats_map_to_channel_order() {
        assert_eq!(raw_to_image(vec![1, 2, 3, 0], 1, 1, 4, 4).unwrap().as_raw(), &[3, 2, 1, 255]);
        assert_eq!(raw_to_image(vec![1, 2, 3, 0], 1, 1, 4, 16).unwrap().as_raw(), &[1, 2, 3, 255]);
        assert!(raw_to_image(vec![0; 4], 1, 1, 4, 13).is_err());
    }

    #[test]
    fn a_read_only_icon_is_replaced() {
        let path = std::env::temp_dir().join(format!("unisic-icon-{}.svg", std::process::id()));
        write_anew(&path, "old").unwrap();
        let mut mode = fs::metadata(&path).unwrap().permissions();
        mode.set_readonly(true);
        fs::set_permissions(&path, mode).unwrap();
        let replaced = write_anew(&path, "new").and_then(|()| fs::read_to_string(&path));
        let _ = fs::remove_file(&path);
        assert_eq!(replaced.unwrap(), "new");
    }

    #[test]
    fn the_place_script_knows_only_this_programs_window() {
        let script = place_script(42, "Uni\"sic");
        assert!(script.contains(r#"w.pid == 42 && w.caption == "Uni\"sic""#), "{script}");
        assert_eq!(script.matches('{').count(), script.matches('}').count());
        assert!(!script.contains("{{"));
    }

    #[test]
    fn the_focused_window_is_pid_class_and_caption() {
        let firefox = ("Docs\nnotes - Firefox".to_owned(), Some(42), "firefox".to_owned());
        assert_eq!(parse_focused("42\nfirefox\nDocs\nnotes - Firefox"), Some(firefox));
        assert_eq!(parse_focused("0\n\nDesktop"), Some(("Desktop".to_owned(), None, String::new())));
        assert_eq!(parse_focused(""), None);
    }

    // Runs a read-only script in the live KWin: cargo test -p unisic-capture -- --ignored live_window
    #[test]
    #[ignore]
    fn live_window_script_answers() {
        let picked = window_to_capture().unwrap();
        println!("picked: {}", picked.map_or("the active window".into(), |id| format!("another window, id of {} chars", id.len())));
    }

    #[test]
    fn the_active_window_answer_is_a_rectangle_or_nothing() {
        assert_eq!(parse_rect("10,-20,800,600"), Some([10, -20, 800, 600]));
        assert_eq!(parse_rect(""), None);
        assert_eq!(parse_rect("1,2,0,5"), None);
        assert_eq!(parse_rect("1,2,3"), None);
    }

    #[test]
    fn desktop_file_quotes_exec() {
        let text = desktop_file_text("/home/a b/un\"isic", "/i/u.svg", true);
        // A release build takes the theme gallery's links, a dev build none.
        let links = if cfg!(debug_assertions) { "" } else { " %u\nMimeType=x-scheme-handler/unisic;" };
        assert!(text.contains(&format!("\nExec=\"/home/a b/un\\\"isic\"{links}\n")), "{text}");
        assert!(text.contains("\nX-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\nX-KDE-Wayland-Interfaces=zkde_screencast_unstable_v1\n"));
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("\nIcon=/i/u.svg\n"));
    }

    #[test]
    fn only_the_hidden_kwin_entry_names_the_mount() {
        let (image, mount) = (Path::new("/a/u.AppImage"), Path::new("/tmp/.mount_u/usr/bin/u"));
        let kwin = (format!("{DESKTOP_ID}.KWin.desktop"), mount, false);
        let ours = (format!("{DESKTOP_ID}.desktop"), image, true);
        assert_eq!(menu_entries(image, Some(mount), true), [ours.clone(), (BETA_ENTRY.into(), image, false), kwin]);
        assert_eq!(menu_entries(image, Some(image), false), [ours.clone()]);
        assert_eq!(menu_entries(image, None, false), [ours]);
    }

    #[test]
    fn the_dev_icon_is_the_logo_in_gray() {
        let (logo, gray) = (icon_svg(false), icon_svg(true));
        assert!(logo.contains("#2E236C") && logo.contains("url(#tile)"));
        // 0x2E * 11 + 0x23 * 16 + 0x6C * 5 = 1606, / 32 = 50.
        assert!(gray.contains("stop-color=\"#323232\"") && gray.contains("url(#tile)") && !gray.contains("#2E236C"));
        assert_eq!(gray.len(), logo.len());
    }

    #[test]
    fn failed_script_closes_bus_and_joins_listener() {
        use std::io::{BufRead, BufReader};
        let Ok(mut daemon) = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return eprintln!("skipped: no dbus-daemon");
        };
        let mut address = String::new();
        let read = BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address);
        let bus = read.ok().and_then(|_| zbus::blocking::connection::Builder::address(address.trim()).and_then(|b| b.build()).ok());
        if let Some(bus) = bus {
            let began = std::time::Instant::now();
            // No org.kde.KWin on this private bus: loadScript fails, and returning proves listener.join() completed.
            assert!(ask_script_on(bus, "test", |_| String::new(), std::time::Duration::from_millis(200)).is_err());
            assert!(began.elapsed() < std::time::Duration::from_secs(5));
        }
        let _ = daemon.kill();
        let _ = daemon.wait();
    }

    #[test]
    fn parse_rects_reads_stacking_lines_and_skips_empty_or_degenerate() {
        let raw = "10,20,800,600\n\n0,0,0,100\n-1920,0,1920,1080\nbad\n";
        assert_eq!(parse_rects(raw), vec![[10, 20, 800, 600], [-1920, 0, 1920, 1080]]);
    }
}

/// Keeps our windows titled `caption` above the others, or lets them go. Only KWin can
/// be asked: a Wayland client has no say in its own stacking.
pub fn keep_above(caption: &str, on: bool) -> Result<(), String> {
    let pid = std::process::id();
    ask_script("above", |answer| {
        format!(
            r#"var all = workspace.windowList();
for (var i = 0; i < all.length; ++i)
    if (all[i].pid == {pid} && all[i].caption == {caption:?})
        all[i].keepAbove = {on};
{answer}("");
"#
        )
    })
    .map(drop)
}
