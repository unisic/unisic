// Start at login, after AppContext::setAutostart: an XDG autostart entry under our own
// name that starts us in the tray. The Background portal is left alone: it asks the
// user, and the file is what desktops read anyway.

use std::{io, path::PathBuf};

fn path() -> io::Result<PathBuf> {
    // Never app.unisic.Unisic.desktop: that one is the original's.
    let dir = dirs::config_dir().ok_or_else(|| io::Error::other("no config folder"))?;
    Ok(dir.join("autostart").join(format!("{}.desktop", crate::APP_ID)))
}

fn entry(exe: &str) -> String {
    // Quoted per the Desktop Entry spec: a bare path with a space breaks Exec.
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "[Desktop Entry]\nType=Application\nName=Unisic GPUI\nExec=\"{exe}\" --tray-only\n\
         Icon=unisic\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    )
}

pub fn enabled() -> bool {
    cfg!(target_os = "linux") && path().is_ok_and(|p| p.exists())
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
    std::fs::write(path, entry(&std::env::current_exe()?.to_string_lossy()))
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
        let text = super::entry("/home/a b/unisic \"x\"");
        assert!(text.contains("Exec=\"/home/a b/unisic \\\"x\\\"\" --tray-only\n"), "{text}");
        assert!(text.starts_with("[Desktop Entry]\nType=Application\n"));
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
}
