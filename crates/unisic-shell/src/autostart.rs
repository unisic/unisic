// Start at login, after AppContext::setAutostart: an XDG autostart entry under our own
// name that starts us in the tray. In a Flatpak the config folder is the sandbox's, which
// the host never reads, so there the Background portal writes the entry instead.
// On Windows (DesktopShell_win.cpp) it is a value under the user's Run key, in a Microsoft
// Store install the package's startup task.

use std::{io, path::PathBuf};
use unisic_i18n::{arg, tr};
use unisic_settings::Settings;

/// The program that login starts: never an AppImage's mount or a staged version, which
/// are gone next time.
fn launcher() -> String {
    unisic_update::stage::launcher().to_string_lossy().into_owned()
}

/// The error is the toast's text; the cause goes to the log.
fn failed(on: bool, place: &dyn std::fmt::Display, cause: impl std::fmt::Display) -> io::Error {
    eprintln!("unisic: autostart: {place}: {cause}");
    let text = if on { tr("Could not enable autostart: cannot write %1") } else { tr("Could not disable autostart: cannot remove %1") };
    io::Error::other(arg(text, &[place]))
}

#[cfg(not(target_os = "macos"))]
fn path() -> io::Result<PathBuf> {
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
        "[Desktop Entry]\nType=Application\nName={}\n\
         Comment=Screenshots, annotations, uploads and GIF recording\n{}Icon=unisic\nTerminal=false\n\
         Categories=Utility;Graphics;\nX-GNOME-Autostart-enabled=true\n",
        unisic_capture::DISPLAY_NAME,
        exec_line(exe)
    )
}


pub fn sandboxed() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("FLATPAK_ID").is_some()
}

/// The portal has no getter: in a sandbox its last answer is the state.
pub fn enabled(s: &Settings) -> bool {
    if sandboxed() {
        return s.portal_autostart_granted();
    }
    #[cfg(windows)]
    return windows::enabled();
    #[cfg(not(windows))]
    return SUPPORTED && path().is_ok_and(|p| p.exists());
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
    let token = format!("unisic_background_{}_{}", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed));
    let options = std::collections::HashMap::from([
        ("handle_token", Value::from(token.as_str())),
        ("autostart", Value::from(on)),
        // Without it the portal grants background running but writes no entry.
        ("commandline", Value::from(vec!["unisic", "--tray-only"])),
        ("reason", Value::from(tr("Unisic starts hidden in the tray so its capture shortcuts work right after you log in."))),
    ]);
    let background = Some("org.freedesktop.portal.Background");
    let (code, results) = request(&bus, &token, || bus.call_method(PORTAL, PORTAL_PATH, background, "RequestBackground", &("", options)))?;
    Ok((code, granted(&results)))
}

#[cfg(target_os = "linux")]
fn granted(results: &std::collections::HashMap<String, zbus::zvariant::OwnedValue>) -> bool {
    results.get("autostart").and_then(|v| v.downcast_ref::<bool>().ok()).unwrap_or(false)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn set(on: bool) -> io::Result<()> {
    set_at(path()?, on)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn set_at(path: PathBuf, on: bool) -> io::Result<()> {
    let done = if on {
        path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, login_file(&launcher()).0))
    } else {
        std::fs::remove_file(&path).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
    };
    done.map_err(|e| failed(on, &path.display(), e))
}

/// What login reads to start `exe`, and the part of it that names `exe`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn login_file(exe: &str) -> (String, String) {
    if cfg!(target_os = "macos") { (plist(crate::APP_ID, exe), plist_string(exe)) } else { (entry(exe), exec_line(exe)) }
}

/// refreshAutostartIfStale: an entry that no longer names this binary (rebuilt
/// elsewhere, an AppImage moved) is written again, or login would start nothing while
/// the switch reads on.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn refresh_if_stale() -> io::Result<()> {
    // The sandbox's entry is the portal's, and the path inside /app never moves.
    // macOS runs a quarantined download from a random folder that is gone at login.
    let exe = launcher();
    if sandboxed() || exe.contains("/AppTranslocation/") {
        return Ok(());
    }
    refresh_at(&path()?, &exe)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn refresh_at(path: &std::path::Path, exe: &str) -> io::Result<()> {
    let (text, named) = login_file(exe);
    match std::fs::read(path) {
        Ok(old) if !String::from_utf8_lossy(&old).contains(&named) => {
            // One the desktop's settings switched off inside is off, not to be turned on here.
            if crate::replace::switched_off(&String::from_utf8_lossy(&old)) { std::fs::remove_file(path) } else { std::fs::write(path, text) }
        }
        _ => Ok(()),
    }
}

/// The beta's LaunchAgent becomes ours. On Linux `replace` does that.
#[cfg(target_os = "macos")]
pub fn adopt_beta() -> io::Result<()> {
    let theirs = path()?.with_file_name(format!("{}.plist", unisic_capture::BETA_ID));
    if theirs.exists() {
        set(true)?;
        std::fs::remove_file(theirs)?;
    }
    Ok(())
}

/// autostartCommand: the quoted native path, started hidden in the tray.
#[cfg(any(windows, test))]
fn run_command(exe: &str) -> String {
    format!("\"{}\" --tray-only", exe.replace('/', "\\"))
}

/// startupSwitchedOff: Task Manager and Settings leave the Run value alone and file their
/// "off" as a binary value whose first byte is odd (03, 07; 02 and 06 are on).
#[cfg(any(windows, test))]
fn switched_off(approved: &[u8]) -> bool {
    approved.first().is_some_and(|first| first & 1 == 1)
}

#[cfg(windows)]
pub use windows::{adopt_beta, refresh_if_stale, set};

#[cfg(windows)]
mod windows {
    use super::{failed, launcher, run_command, switched_off};
    use crate::APP_ID;
    use std::io;
    use unisic_capture::BETA_ID;
    use windows_registry::{CURRENT_USER, Type};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    /// A Run value Task Manager switched off does not start: the switch says so.
    pub fn enabled() -> bool {
        if unisic_update::stage::from_store() {
            return store::enabled();
        }
        let has = CURRENT_USER.open(RUN).is_ok_and(|run| run.get_type(APP_ID).is_ok());
        has && !off(APP_ID)
    }

    fn off(name: &str) -> bool {
        CURRENT_USER.open(APPROVED).and_then(|key| key.get_value(name)).is_ok_and(|v| v.ty() == Type::Bytes && v.len() <= 16 && switched_off(&v))
    }

    fn write() -> io::Result<()> {
        CURRENT_USER.create(RUN).and_then(|run| run.set_string(APP_ID, run_command(&launcher()))).map_err(io::Error::other)
    }

    /// The keys are closed when they go out of scope.
    pub fn set(on: bool) -> io::Result<()> {
        if unisic_update::stage::from_store() {
            return store::set(on);
        }
        // Our own switch is the one that counts: a Task Manager "off" left over from
        // earlier would keep a fresh Run value from ever starting.
        if let Ok(approved) = CURRENT_USER.options().write().open(APPROVED) {
            let _ = approved.remove_value(APP_ID);
        }
        let place = format!(r"HKEY_CURRENT_USER\{RUN}\{APP_ID}");
        if on {
            return write().map_err(|e| failed(on, &place, e));
        }
        // Already gone is not a failure, as with QSettings::remove.
        let run = CURRENT_USER.options().read().write().open(RUN);
        let removed = run.and_then(|run| if run.get_type(APP_ID).is_ok() { run.remove_value(APP_ID) } else { Ok(()) });
        removed.map_err(|e| failed(on, &place, e))
    }

    /// refreshAutostartIfStale: a command that no longer names this program (the portable
    /// folder moved, a reinstall elsewhere) is written again.
    pub fn refresh_if_stale() -> io::Result<()> {
        if unisic_update::stage::from_store() {
            return Ok(()); // the task names the package, not a path
        }
        let stored = CURRENT_USER.open(RUN).and_then(|run| run.get_string(APP_ID));
        match stored {
            Ok(stored) if stored != run_command(&launcher()) => write(),
            _ => Ok(()),
        }
    }

    /// The beta's Run value becomes ours, unless Task Manager switched it off. The
    /// installer leaves it to this: NSIS cannot read that switch.
    pub fn adopt_beta() -> io::Result<()> {
        let Ok(run) = CURRENT_USER.options().read().write().open(RUN) else { return Ok(()) };
        if unisic_update::stage::from_store() || run.get_type(BETA_ID).is_err() {
            return Ok(());
        }
        if !off(BETA_ID) {
            set(true)?;
        }
        run.remove_value(BETA_ID).map_err(io::Error::other)
    }

    /// StoreStartup_win.cpp: a package has a private copy of HKCU, which login never reads,
    /// so there the manifest's startup task is switched instead.
    mod store {
        use super::failed;
        use std::{io, sync::mpsc, time::Duration};
        use unisic_i18n::tr;
        use windows::{ApplicationModel::{StartupTask, StartupTaskState}, core::{Result, h}};

        /// `want` None only reads. Its own thread: the calls block, which a single-threaded
        /// apartment such as the window's must not; one that never answers is given up.
        fn task(want: Option<bool>) -> io::Result<StartupTaskState> {
            let (tx, rx) = mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let _ = tx.send(ask(want));
            });
            rx.recv_timeout(Duration::from_secs(3)).map_err(io::Error::other)?.map_err(io::Error::other)
        }

        fn ask(want: Option<bool>) -> Result<StartupTaskState> {
            // TaskId in packaging/windows/AppxManifest.xml.in.
            let task = StartupTask::GetAsync(h!("UnisicStartup"))?.join()?;
            match want {
                Some(true) => return task.RequestEnableAsync()?.join(),
                Some(false) => task.Disable()?,
                None => {}
            }
            task.State()
        }

        fn is_on(state: StartupTaskState) -> bool {
            matches!(state, StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy)
        }

        pub fn enabled() -> bool {
            task(None).is_ok_and(is_on)
        }

        pub fn set(on: bool) -> io::Result<()> {
            let place = "StartupTask UnisicStartup";
            match task(Some(on)).map_err(|e| failed(on, &place, e))? {
                state if is_on(state) == on => Ok(()),
                // The user's "off" there wins over the app, by Windows' own rule.
                StartupTaskState::DisabledByUser => {
                    Err(io::Error::other(tr("Start at login was turned off in Task Manager. Turn Unisic back on under Startup apps there.")))
                }
                state => Err(failed(on, &place, format!("{state:?}"))),
            }
        }
    }
}

// shortcut: no autostart off Linux, Windows and macOS; the switch is disabled there.
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub fn set(_on: bool) -> io::Result<()> {
    Err(io::Error::other("start at login is not ported to this system"))
}

/// False where `set` cannot work: the Settings switch stays, disabled.
pub const SUPPORTED: bool = cfg!(any(target_os = "linux", windows, target_os = "macos"));

/// macOS: a LaunchAgent of the user's that launchd runs at login, the way an app outside
/// the App Store starts there without SMAppService and a signed helper.
#[cfg(target_os = "macos")]
fn path() -> io::Result<PathBuf> {
    let home = dirs::home_dir().ok_or_else(|| io::Error::other("no home folder"))?;
    Ok(home.join("Library").join("LaunchAgents").join(format!("{}.plist", crate::APP_ID)))
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn plist_string(s: &str) -> String {
    format!("<string>{}</string>", s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"))
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn plist(label: &str, exe: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>Label</key>\n\t{}\n\
         \t<key>ProgramArguments</key>\n\t<array>\n\t\t{}\n\t\t<string>--tray-only</string>\n\t</array>\n\
         \t<key>RunAtLoad</key>\n\t<true/>\n\
         \t<key>ProcessType</key>\n\t<string>Interactive</string>\n\
         </dict>\n</plist>\n",
        plist_string(label),
        plist_string(exe)
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_launch_agent_escapes_the_path() {
        let text = super::plist("app.x", "/Apps/A&B <1>.app/Contents/MacOS/unisic");
        assert!(text.contains("<string>/Apps/A&amp;B &lt;1&gt;.app/Contents/MacOS/unisic</string>\n\t\t<string>--tray-only</string>"));
        assert!(text.contains("<key>RunAtLoad</key>\n\t<true/>"));
        // What a refresh looks for: found while the path is the same, not once it moved.
        assert!(text.contains(&super::plist_string("/Apps/A&B <1>.app/Contents/MacOS/unisic")));
        assert!(!text.contains(&super::plist_string("/Applications/Unisic.app/Contents/MacOS/unisic")));
    }

    #[test]
    fn entry_quotes_the_path_and_starts_in_the_tray() {
        let text = super::entry("/home/a b/unisic \"x\" 100%");
        assert!(text.contains("Exec=\"/home/a b/unisic \\\"x\\\" 100%%\" --tray-only\n"), "{text}");
        assert!(text.starts_with("[Desktop Entry]\nType=Application\n"));
    }

    #[test]
    fn the_run_value_quotes_the_native_path_and_an_odd_first_byte_is_off() {
        assert_eq!(super::run_command("C:/Program Files/Unisic/unisic.exe"), "\"C:\\Program Files\\Unisic\\unisic.exe\" --tray-only");
        assert!(super::switched_off(&[3, 0, 0, 0]) && super::switched_off(&[7]));
        assert!(!super::switched_off(&[2, 0, 0, 0]) && !super::switched_off(&[6]) && !super::switched_off(&[]));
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

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_failed_write_names_the_file() {
        // A file where the folder should be.
        let path = std::env::current_exe().unwrap().join("a.desktop");
        let error = super::set_at(path.clone(), true).unwrap_err().to_string();
        assert!(error.contains(&path.display().to_string()), "{error}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stale_exec_is_written_again_and_an_off_switch_stays_off() {
        let dir = std::env::temp_dir().join(format!("unisic-autostart-stale-{}", std::process::id()));
        let path = dir.join("a.desktop");
        super::refresh_at(&path, "/new/unisic").unwrap();
        assert!(!path.exists());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, super::entry("/old/unisic")).unwrap();
        super::refresh_at(&path, "/new/unisic").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), super::entry("/new/unisic"));
        // The C++ version's, switched off inside: gone, not on.
        std::fs::write(&path, super::entry("/old/unisic") + "Hidden=true\n").unwrap();
        super::refresh_at(&path, "/new/unisic").unwrap();
        assert!(!path.exists());
        // A current entry the user edited otherwise is left as it is.
        let edited = super::entry("/new/unisic") + "Hidden=false\n";
        std::fs::write(&path, &edited).unwrap();
        super::refresh_at(&path, "/new/unisic").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
        let _ = std::fs::remove_dir_all(dir);
    }
}
