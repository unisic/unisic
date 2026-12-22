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
        // Its own runtime and data dirs too: on the user's XDG_RUNTIME_DIR its D-Bus session
        // started a second document portal, which unmounted the user's /run/user/$UID/doc.
        let run = dir.join("run");
        std::fs::create_dir_all(&run).ok()?;
        std::fs::set_permissions(&run, std::os::unix::fs::PermissionsExt::from_mode(0o700)).ok()?;
        // XTEST from an X client goes through KWin's EIS, which asks the user first, and
        // a lone lock key reaches Xwayland without a focused X window only when it
        // eavesdrops on every key.
        std::fs::write(dir.join("kwinrc"), "[Xwayland]\nXwaylandEisNoPrompt=true\nXwaylandEavesdrops=All\n").ok()?;
        let file = dir.join("display");
        let session = format!("sh -c 'echo $DISPLAY > {}; exec sleep 60'", file.display());
        // Its lock screen can start locked, and a locked server drops what XTEST sends.
        // Services its bus activates inherit this environment, not KWin's: with no display
        // xdg-desktop-portal-kde aborted, and each abort became a crash notification on the
        // user's desktop. A core limit of 1 keeps any other crash in here from the handler.
        let kwin = Command::new("prlimit")
            .args(["--core=1:1", "dbus-run-session", "--", "kwin_wayland", "--no-lockscreen", "--virtual", "--xwayland", "--width", "640", "--height", "480"])
            .args(["--output-count", &outputs.to_string(), "--socket", &id, "--exit-with-session", &session])
            .env("WAYLAND_DISPLAY", &id)
            .env_remove("DISPLAY")
            .env("XDG_CONFIG_HOME", &dir)
            .env("XDG_RUNTIME_DIR", &run)
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("XDG_STATE_HOME", dir.join("state"))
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
        let group = -(self.kwin.id() as i32);
        unsafe { libc::kill(group, libc::SIGTERM) };
        let _ = self.kwin.wait();
        // The rest of the group still writes its state on the way out; the directory goes
        // once the group is empty, or after 3 s.
        for _ in 0..30 {
            // SAFETY: signal 0 only asks whether the group has a member left.
            if unsafe { libc::kill(group, 0) } != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
