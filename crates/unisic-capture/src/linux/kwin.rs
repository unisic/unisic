// KWin's org.kde.KWin.ScreenShot2, after unisic/src/capture/KWinScreenShot2.cpp:
// the reply carries the metadata, the pixels arrive raw on a pipe we pass in.

use crate::{DESKTOP_ID, Image, Target};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    collections::HashMap,
    fs,
    io::{self, PipeReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};
use zbus::{
    blocking::Connection,
    zvariant::{Fd, OwnedValue, Value},
};

type Options<'a> = HashMap<&'static str, Value<'a>>;

pub fn capture(bus: &Connection, target: &Target, cursor: bool) -> Result<Image, String> {
    // The window asked for from our own window is the one under it, not ours.
    let other = match target {
        Target::ActiveWindow => window_to_capture().inspect_err(|e| eprintln!("unisic-gpui: KWin script: {e}")).ok().flatten(),
        _ => None,
    };
    shoot(cursor, |options, fd| match (target, &other) {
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

/// The caption, program pid and window class of the active window, or where that is
/// KWin's own or ours, of the topmost normal window under it; None when there is none.
pub fn focused_window() -> Result<Option<(String, Option<u32>, String)>, String> {
    let own = std::process::id();
    let text = ask_script("focused", |answer| {
        format!(
            r#"var t = "";
try {{
    var theirs = function (w) {{ return w && w.normalWindow && !w.minimized && w.pid != {own} && w.resourceClass != "kwin_wayland"; }};
    var w = workspace.activeWindow || workspace.activeClient;
    var s = workspace.stackingOrder;
    for (var i = s.length - 1; !theirs(w) && i >= 0; i--) w = s[i];
    if (theirs(w)) t = [w.pid, w.resourceClass, w.caption].join("\n");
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
    let plugin = format!("unisic-gpui-{kind}-{pid}-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let path = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(format!("{plugin}.js"));
    let answer = format!(r#"function (a) {{ callDBus("{me}", "/unisic", "app.unisic.UnisicGpui", "Answer", a); }}"#);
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
    let run = || -> zbus::Result<()> {
        let id: i32 = bus.call_method(DEST, "/Scripting", SCRIPTING, "loadScript", &(path.to_string_lossy(), &plugin))?.body().deserialize()?;
        bus.call_method(DEST, format!("/Scripting/Script{id}"), Some("org.kde.kwin.Script"), "run", &())?;
        Ok(())
    };
    let ran = run().map_err(|e| e.to_string());
    let said = ran.and_then(|()| heard.recv_timeout(limit).map_err(|_| "no answer from the script".to_string()));
    let _ = bus.call_method(DEST, "/Scripting", SCRIPTING, "unloadScript", &(&plugin,));
    let _ = fs::remove_file(&path);
    // Closing the private connection unblocks the iterator when KWin never called back.
    let _ = bus.close();
    let _ = listener.join();
    said
}

/// One rectangle of the desktop in logical coordinates, at native resolution.
pub fn capture_area(bus: &Connection, [x, y, w, h]: [i32; 4], cursor: bool) -> Result<Image, String> {
    shoot(cursor, |options, fd| bus.call_method(DEST, PATH, IFACE, "CaptureArea", &(x, y, w as u32, h as u32, options, fd)))
}

const DEST: Option<&str> = Some("org.kde.KWin");
const PATH: &str = "/org/kde/KWin/ScreenShot2";
const IFACE: Option<&str> = Some("org.kde.KWin.ScreenShot2");

fn shoot(cursor: bool, request: impl FnOnce(Options, Fd) -> zbus::Result<zbus::Message>) -> Result<Image, String> {
    let (mut reader, writer) = io::pipe().map_err(|e| format!("pipe: {e}"))?;
    let options = HashMap::from([
        ("include-cursor", Value::from(cursor)),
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
/// looked up in KDE's service cache. So this writes our own entry (app.unisic.UnisicGpui,
/// never the C++ app's, UnisicGpuiDev for a debug build) and rebuilds the cache. The
/// entry's icon is installed beside it, else the taskbar shows a generic one for windows
/// of our app id. Returns the path when it wrote the entry.
pub fn ensure_desktop_file() -> io::Result<Option<PathBuf>> {
    if !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE")) {
        return Ok(None);
    }
    let data = dirs::data_dir().ok_or_else(|| io::Error::other("no XDG data directory"))?;
    let icons = data.join("icons/hicolor/scalable/apps");
    let icon = icons.join(format!("{DESKTOP_ID}.svg"));
    let logo = icon_svg(cfg!(debug_assertions));
    if !fs::read_to_string(&icon).is_ok_and(|old| old == logo) {
        fs::create_dir_all(&icons)?;
        fs::write(&icon, logo)?;
    }
    let dir = data.join("applications");
    let path = dir.join(format!("{DESKTOP_ID}.desktop"));
    let text = desktop_file_text(&std::env::current_exe()?.to_string_lossy(), &icon.to_string_lossy());
    if fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(None);
    }
    fs::create_dir_all(&dir)?;
    fs::write(&path, text)?;
    // Without the rebuild KWin would not see the entry until the next login.
    let status = Command::new("kbuildsycoca6").stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("kbuildsycoca6 {status}")));
    }
    Ok(Some(path))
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
fn desktop_file_text(exe: &str, icon: &str) -> String {
    // Quoted per the Desktop Entry spec: a bare path with a space breaks the entry and KWin's check.
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"");
    let name = if cfg!(debug_assertions) { "Unisic GPUI (dev)" } else { "Unisic GPUI" };
    // unisic://theme/<id> links of the theme gallery; a dev build never takes them from
    // the installed app.
    let links = if cfg!(debug_assertions) { "" } else { " %u\nMimeType=x-scheme-handler/unisic;" };
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\n\
         Comment=Screenshots, annotations, uploads and GIF recording\nExec=\"{exe}\"{links}\n\
         Icon={icon}\nTerminal=false\nCategories=Utility;Graphics;\n\
         X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n"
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
        let text = desktop_file_text("/home/a b/un\"isic", "/i/u.svg");
        // A release build takes the theme gallery's links, a dev build none.
        let links = if cfg!(debug_assertions) { "" } else { " %u\nMimeType=x-scheme-handler/unisic;" };
        assert!(text.contains(&format!("\nExec=\"/home/a b/un\\\"isic\"{links}\n")), "{text}");
        assert!(text.contains("\nX-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n"));
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("\nIcon=/i/u.svg\n"));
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
}

/// Keeps our windows titled `caption` above the others, or lets them go. Only KWin can
/// be asked: a Wayland client has no say in its own stacking.
pub fn keep_above(caption: &str, on: bool) -> Result<(), String> {
    const SCRIPTING: Option<&str> = Some("org.kde.kwin.Scripting");
    let bus = Connection::session().map_err(|e| e.to_string())?;
    let pid = std::process::id();
    let plugin = format!("unisic-gpui-above-{pid}");
    let path = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(format!("{plugin}.js"));
    let script = format!(
        r#"var all = workspace.windowList();
for (var i = 0; i < all.length; ++i)
    if (all[i].pid == {pid} && all[i].caption == {caption:?})
        all[i].keepAbove = {on};
"#
    );
    fs::write(&path, script).map_err(|e| format!("{}: {e}", path.display()))?;
    let run = || -> zbus::Result<()> {
        let id: i32 = bus.call_method(DEST, "/Scripting", SCRIPTING, "loadScript", &(path.to_string_lossy(), &plugin))?.body().deserialize()?;
        bus.call_method(DEST, format!("/Scripting/Script{id}"), Some("org.kde.kwin.Script"), "run", &())?;
        Ok(())
    };
    let ran = run().map_err(|e| e.to_string());
    let _ = bus.call_method(DEST, "/Scripting", SCRIPTING, "unloadScript", &(&plugin,));
    let _ = fs::remove_file(&path);
    ran
}
