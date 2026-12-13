// Start at login, after AppContext::setAutostart: an XDG autostart entry under our own
// name that starts us in the tray. In a Flatpak the config folder is the sandbox's, which
// the host never reads, so there the Background portal writes the entry instead.

use std::{io, path::PathBuf};
use unisic_settings::Settings;

fn path() -> io::Result<PathBuf> {
    // Never app.unisic.Unisic.desktop: that one is the original's.
    let dir = dirs::config_dir().ok_or_else(|| io::Error::other("no config folder"))?;
    Ok(dir.join("autostart").join(format!("{}.desktop", crate::APP_ID)))
}

// autostartExecLine: quoted per the Desktop Entry spec, as a bare path with a space
// breaks Exec, and % doubled, as it starts a field code.
fn exec_line(exe: &str) -> String {
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    format!("Exec=\"{exe}\" --tray-only\n")
}

fn entry(exe: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Unisic GPUI\n\
         Comment=Screenshots, annotations, uploads and GIF recording\n{}Icon=unisic\nTerminal=false\n\
         Categories=Utility;Graphics;\nX-GNOME-Autostart-enabled=true\n",
        exec_line(exe)
    )
}

// An AppImage runs from a mount that is gone next time: Exec names the outer file.
#[cfg(target_os = "linux")]
fn exe() -> io::Result<String> {
    match std::env::var("APPIMAGE") {
        Ok(image) if !image.is_empty() => Ok(image),
        _ => Ok(std::env::current_exe()?.to_string_lossy().into_owned()),
    }
}

pub fn sandboxed() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("FLATPAK_ID").is_some()
}

/// The portal has no getter: in a sandbox its last answer is the state.
pub fn enabled(s: &Settings) -> bool {
    if sandboxed() {
        return s.portal_autostart_granted();
    }
    cfg!(target_os = "linux") && path().is_ok_and(|p| p.exists())
}

/// requestPortalAutostart: the Response code (0 answered, 1 cancelled by the user) and
/// whether autostart was granted.
#[cfg(target_os = "linux")]
pub fn request_portal(on: bool) -> Result<(u32, bool), String> {
    use crate::hotkeys::{PORTAL, PORTAL_PATH, request};
    use std::sync::atomic::{AtomicU32, Ordering};
    use zbus::zvariant::Value;
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    let bus = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    let token = format!("unisic_gpui_background_{}_{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed));
    let options = std::collections::HashMap::from([
        ("handle_token", Value::from(token.as_str())),
        ("autostart", Value::from(on)),
        // Without it the portal grants background running but writes no entry.
        ("commandline", Value::from(vec!["unisic-gpui", "--tray-only"])),
        ("reason", Value::from("Unisic starts hidden in the tray so its capture shortcuts work right after you log in.")),
    ]);
    let background = Some("org.freedesktop.portal.Background");
    let (code, results) = request(&bus, &token, || bus.call_method(PORTAL, PORTAL_PATH, background, "RequestBackground", &("", options)))?;
    Ok((code, granted(&results)))
}

#[cfg(target_os = "linux")]
fn granted(results: &std::collections::HashMap<String, zbus::zvariant::OwnedValue>) -> bool {
    results.get("autostart").and_then(|v| v.downcast_ref::<bool>().ok()).unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub fn set(on: bool) -> io::Result<()> {
    set_at(path()?, on)
}

#[cfg(target_os = "linux")]
fn set_at(path: PathBuf, on: bool) -> io::Result<()> {
    if !on {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, entry(&exe()?))
}

/// refreshAutostartIfStale: an entry whose Exec no longer names this binary (rebuilt
/// elsewhere, an AppImage moved) is written again, or login would start nothing while
/// the switch reads on.
#[cfg(target_os = "linux")]
pub fn refresh_if_stale() -> io::Result<()> {
    // The sandbox's entry is the portal's, and the path inside /app never moves.
    if sandboxed() {
        return Ok(());
    }
    refresh_at(&path()?, &exe()?)
}

#[cfg(target_os = "linux")]
fn refresh_at(path: &std::path::Path, exe: &str) -> io::Result<()> {
    match std::fs::read(path) {
        Ok(text) if !String::from_utf8_lossy(&text).contains(&exec_line(exe)) => std::fs::write(path, entry(exe)),
        _ => Ok(()),
    }
}

// shortcut: no autostart off Linux (Windows wants a Run registry value); the switch
// is disabled there.
#[cfg(not(target_os = "linux"))]
pub fn set(_on: bool) -> io::Result<()> {
    Err(io::Error::other("start at login is not ported to this system"))
}

/// False where `set` cannot work: the Settings switch stays, disabled.
pub const SUPPORTED: bool = cfg!(target_os = "linux");

#[cfg(test)]
mod tests {
    #[test]
    fn entry_quotes_the_path_and_starts_in_the_tray() {
        let text = super::entry("/home/a b/unisic \"x\" 100%");
        assert!(text.contains("Exec=\"/home/a b/unisic \\\"x\\\" 100%%\" --tray-only\n"), "{text}");
        assert!(text.starts_with("[Desktop Entry]\nType=Application\n"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_granted_autostart_in_the_portals_answer_counts() {
        use zbus::zvariant::{OwnedValue, Value};
        let answer = |v: Value| std::collections::HashMap::from([("autostart".to_string(), OwnedValue::try_from(v).unwrap())]);
        assert!(super::granted(&answer(Value::from(true))));
        assert!(!super::granted(&answer(Value::from(false))));
        assert!(!super::granted(&answer(Value::from("yes"))));
        assert!(!super::granted(&Default::default()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn set_writes_and_removes_the_file() {
        let path = std::env::temp_dir().join(format!("unisic-autostart-{}", std::process::id())).join("a.desktop");
        super::set_at(path.clone(), true).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains(" --tray-only\n"));
        super::set_at(path.clone(), false).unwrap();
        assert!(!path.exists());
        super::set_at(path.clone(), false).unwrap(); // already off is not an error
        let _ = std::fs::remove_dir(path.parent().unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stale_exec_is_written_again_and_an_off_switch_stays_off() {
        let dir = std::env::temp_dir().join(format!("unisic-autostart-stale-{}", std::process::id()));
        let path = dir.join("a.desktop");
        super::refresh_at(&path, "/new/unisic-gpui").unwrap();
        assert!(!path.exists());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, super::entry("/old/unisic-gpui")).unwrap();
        super::refresh_at(&path, "/new/unisic-gpui").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), super::entry("/new/unisic-gpui"));
        // A current entry the user edited otherwise is left as it is.
        let edited = super::entry("/new/unisic-gpui") + "Hidden=false\n";
        std::fs::write(&path, &edited).unwrap();
        super::refresh_at(&path, "/new/unisic-gpui").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
        let _ = std::fs::remove_dir_all(dir);
    }
}
