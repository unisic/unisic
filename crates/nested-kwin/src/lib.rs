//! A throwaway `kwin_wayland --virtual --xwayland` in its own D-Bus session, for tests
//! that need a real X server. Test support only: no crate depends on it outside
//! `[dev-dependencies]`.

#![cfg(target_os = "linux")]

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// Killed with its whole process group, and its config directory removed, when dropped.
pub struct NestedKwin {
    kwin: Child,
    /// The X display Xwayland serves, such as `:1`.
    pub display: String,
    dir: PathBuf,
}

impl NestedKwin {
    /// `outputs` virtual outputs of 640x480 side by side, with no lock screen: KWin would
    /// lock with the login session and swallow the input. None where kwin_wayland or
    /// dbus-run-session is missing, or Xwayland gives no display within 15 s.
    pub fn start(name: &str, outputs: u32) -> Option<Self> {
        Command::new("kwin_wayland").arg("--version").output().ok()?;
        let id = format!("unisic-test-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(&id);
        std::fs::create_dir_all(&dir).ok()?;
        // XTEST from an X client goes through KWin's EIS, which asks the user first, and
        // a lone lock key reaches Xwayland without a focused X window only when it
        // eavesdrops on every key.
        std::fs::write(dir.join("kwinrc"), "[Xwayland]\nXwaylandEisNoPrompt=true\nXwaylandEavesdrops=All\n").ok()?;
        let file = dir.join("display");
        let session = format!("sh -c 'echo $DISPLAY > {}; exec sleep 60'", file.display());
        // Its lock screen can start locked, and a locked server drops what XTEST sends.
        let kwin = Command::new("dbus-run-session")
            .args(["--", "kwin_wayland", "--no-lockscreen", "--virtual", "--xwayland", "--width", "640", "--height", "480"])
            .args(["--output-count", &outputs.to_string(), "--socket", &id, "--exit-with-session", &session])
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .env("XDG_CONFIG_HOME", &dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .ok()?;
        let mut nested = Self { kwin, display: String::new(), dir };
        for _ in 0..150 {
            if let Ok(display) = std::fs::read_to_string(&file).map(|d| d.trim().to_owned())
                && !display.is_empty()
            {
                nested.display = display;
                return Some(nested);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }
}

impl Drop for NestedKwin {
    fn drop(&mut self) {
        // SAFETY: a plain kill(2) of the process group this test started.
        unsafe { libc::kill(-(self.kwin.id() as i32), libc::SIGTERM) };
        let _ = self.kwin.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
