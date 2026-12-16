// The native "Install now": install.sh, fetched and checked, run in a terminal the user
// watches (it asks for the login password). Fetching, the terminal's argument list and
// the helper script are here; nothing in this file starts a terminal but `Launch::run`.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use unisic_i18n::{arg, tr};

use crate::feed::ASSET_PREFIX;
use crate::{fetch, find_in, stage};

/// The script's only copy: no release carries it, so there is no checksum for it. TLS
/// and the two checks of `is_installer` are what it stands on.
const URL: &str = "https://unisic.app/install.sh";
/// Lets a dev build and the smoke test read a local copy.
pub const URL_ENV: &str = "UNISIC_GPUI_INSTALLER_URL";
const MARKER: &str = "Unisic universal installer";
/// install.sh is some 40 kB.
const LIMIT: u64 = 1 << 20;

/// KDE Plasma first, then the common GTK and Wayland terminals, X fallbacks last.
const TERMINALS: [&str; 15] = [
    "konsole", "gnome-terminal", "kgx", "ptyxis", "tilix", "foot", "kitty", "alacritty", "wezterm", "xfce4-terminal", "mate-terminal",
    "lxterminal", "terminator", "x-terminal-emulator", "xterm",
];

fn url() -> String {
    std::env::var(URL_ENV).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| URL.to_owned())
}

/// <cache>/unisic-gpui/installer, this port's own.
pub fn cache_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("unisic-gpui").join("installer"))
}

/// The real installer, not a proxy's login page, and one that knows this port's
/// files: a script that only installs the C++ Unisic is never run.
pub fn is_installer(body: &[u8]) -> bool {
    let has = |needle: &str| body.windows(needle.len()).any(|w| w == needle.as_bytes());
    has(MARKER) && has(ASSET_PREFIX)
}

fn write_script(path: &Path, body: &[u8]) -> std::io::Result<()> {
    let _ = fs::remove_file(path);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o700);
    let mut file = options.open(path)?;
    file.write_all(body)?;
    file.sync_all()
}

/// fetchInstallerScript: install.sh into `dir`, which is made for the user alone.
pub fn fetch(dir: &Path) -> Result<PathBuf, String> {
    stage::private_dir(dir).map_err(|_| tr("cannot create the cache folder"))?;
    let (status, body) = fetch::get(&url(), None, LIMIT)?;
    if !(200..300).contains(&status) {
        return Err(arg(tr("the server answered HTTP %1"), &[&status]));
    }
    if !is_installer(&body) {
        return Err(tr("the downloaded file is not the Unisic installer").into());
    }
    let file = dir.join("install.sh");
    write_script(&file, &body).map_err(|_| arg(tr("cannot write %1"), &[&file.display()]))?;
    Ok(file)
}

/// detectTerminal: $TERMINAL, then the list, the first one that is installed.
pub fn detect_terminal(terminal: Option<&str>, path: &OsStr) -> Option<(String, PathBuf)> {
    terminal.into_iter().chain(TERMINALS).find_map(|name| Some((name.to_owned(), find_in(path, name)?)))
}

fn terminal() -> Option<(String, PathBuf)> {
    detect_terminal(std::env::var("TERMINAL").ok().as_deref(), &std::env::var_os("PATH").unwrap_or_default())
}

/// terminalArgv: how each terminal takes the program to run. The script is one token.
pub fn terminal_argv(exe: &Path, script: &Path) -> Vec<OsString> {
    let flag: &[&str] = match exe.file_name().and_then(|n| n.to_str()).unwrap_or_default() {
        "wezterm" => &["start"],
        "gnome-terminal" | "kgx" | "ptyxis" => &["--"],
        "foot" | "kitty" => &[],
        _ => &["-e"],
    };
    flag.iter().map(OsString::from).chain([script.into()]).collect()
}

/// For a bash command line, in single quotes.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// run-update.sh: keeps the terminal open after the install, so the outcome can be
/// read, and hands every terminal one token in place of a command string.
pub fn wrapper(installer: &str, prefix: &str, beta: bool) -> String {
    let pre = if beta { " pre" } else { "" };
    format!(
        "#!/usr/bin/env bash\n\
         echo 'Updating Unisic to the latest version...'\n\
         echo 'You may be asked for your login password.'\n\
         echo\n\
         bash {} --self-update native {}{pre}\n\
         status=$?\n\
         echo\n\
         if [ \"$status\" -eq 0 ]; then echo 'Update finished. You can close this window.'; else echo \"The update did not finish (exit $status). You can close this window.\"; fi\n\
         read -rp 'Press Enter to close this window... ' _ || true\n",
        sh_quote(installer),
        sh_quote(prefix)
    )
}

/// A terminal and its arguments, ready to start.
#[derive(Debug, PartialEq)]
pub struct Launch {
    pub exe: PathBuf,
    pub argv: Vec<OsString>,
}

/// What a failed launch says: the status line, and the detail for the toast.
pub type Refused = (String, String);

impl Launch {
    /// launchInstallerTerminal up to the start: finds the terminal and writes the
    /// helper script beside the fetched installer.
    pub fn plan(installer: &Path, found: Option<(String, PathBuf)>, home: &Path, beta: bool) -> Result<Self, Refused> {
        let Some((_, exe)) = found else { return Err((tr("No terminal program was found to run the installer.").into(), tr("no terminal found").into())) };
        let script = installer.with_file_name("run-update.sh");
        let body = installer.to_str().zip(home.join(".local").to_str().map(str::to_owned)).map(|(installer, prefix)| wrapper(installer, &prefix, beta));
        if body.and_then(|body| write_script(&script, body.as_bytes()).ok()).is_none() {
            return Err((arg(tr("Update failed: cannot write %1"), &[&script.display()]), tr("cannot write the helper script").into()));
        }
        Ok(Self { argv: terminal_argv(&exe, &script), exe })
    }

    /// Starts the terminal, detached. The terminal's name on success.
    pub fn run(&self) -> Result<String, Refused> {
        let mut cmd = Command::new(&self.exe);
        cmd.args(&self.argv).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        match cmd.spawn() {
            Ok(_) => Ok(self.exe.file_name().unwrap_or_default().to_string_lossy().into_owned()),
            Err(_) => Err((tr("Could not open a terminal to run the installer.").into(), tr("the terminal failed to start").into())),
        }
    }
}

/// installViaScript after its gate: fetch, plan, start the terminal.
pub fn install(beta: bool) -> Result<String, Refused> {
    let fetched = cache_dir().ok_or(tr("cannot create the cache folder").to_owned()).and_then(|dir| fetch(&dir));
    let installer = fetched.map_err(|why| (arg(tr("Update failed: %1"), &[&why]), why));
    let home = dirs::home_dir().unwrap_or_default();
    Launch::plan(&installer?, terminal(), &home, beta)?.run()
}

/// verifyInstallerReady: the real fetch and the terminal detection. Starts nothing
/// and needs no native install.
pub fn verify() -> Result<String, String> {
    let found = terminal();
    fetch(&cache_dir().ok_or(tr("cannot create the cache folder"))?)?;
    let (name, _) = found.ok_or("no terminal emulator found")?;
    Ok(format!("installer OK, terminal: {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::tests::scratch;

    #[test]
    fn a_script_that_does_not_know_the_ports_files_is_not_the_installer() {
        assert!(is_installer(b"#!/bin/sh\n# Unisic universal installer\nasset=unisic-gpui-$v-x86_64.AppImage\n"));
        // Today's install.sh: it installs the C++ Unisic.
        assert!(!is_installer(b"#!/bin/sh\n# Unisic universal installer\nasset=Unisic-$v-x86_64.AppImage\n"));
        assert!(!is_installer(b"<html>Sign in to continue unisic-gpui-</html>"));
        assert!(!is_installer(b""));
    }

    #[test]
    fn the_first_installed_terminal_wins_and_each_takes_the_script_its_own_way() {
        let dir = scratch("terminals");
        for name in ["kitty", "xterm", "myterm"] {
            fs::write(dir.join(name), "").unwrap();
            #[cfg(unix)]
            fs::set_permissions(dir.join(name), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        if cfg!(unix) {
            let path = dir.as_os_str();
            assert_eq!(detect_terminal(None, path), Some(("kitty".into(), dir.join("kitty"))));
            assert_eq!(detect_terminal(Some("myterm"), path), Some(("myterm".into(), dir.join("myterm"))));
            let absolute = dir.join("xterm").to_str().unwrap().to_owned();
            assert_eq!(detect_terminal(Some(&absolute), path), Some((absolute.clone(), dir.join("xterm"))));
            assert_eq!(detect_terminal(Some("not-installed"), path), Some(("kitty".into(), dir.join("kitty"))));
            assert_eq!(detect_terminal(Some(""), OsStr::new("/nonexistent")), None);
        }
        let argv = |exe: &str| terminal_argv(Path::new(exe), Path::new("/c/run-update.sh")).into_iter().map(|a| a.into_string().unwrap()).collect::<Vec<_>>().join(" ");
        assert_eq!(argv("/usr/bin/wezterm"), "start /c/run-update.sh");
        for dash_dash in ["gnome-terminal", "/usr/bin/kgx", "ptyxis"] {
            assert_eq!(argv(dash_dash), "-- /c/run-update.sh");
        }
        assert_eq!((argv("foot"), argv("/usr/bin/kitty")), ("/c/run-update.sh".into(), "/c/run-update.sh".into()));
        for dash_e in ["konsole", "xterm", "alacritty", "tilix", "xfce4-terminal", "mate-terminal", "lxterminal", "terminator", "x-terminal-emulator", "/opt/myterm"] {
            assert_eq!(argv(dash_e), "-e /c/run-update.sh");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_helper_script_quotes_its_paths_and_the_plan_starts_nothing() {
        let expected = "#!/usr/bin/env bash\n\
            echo 'Updating Unisic to the latest version...'\n\
            echo 'You may be asked for your login password.'\n\
            echo\n\
            bash '/c/it'\\''s/install.sh' --self-update native '/home/a b/.local' pre\n\
            status=$?\n\
            echo\n\
            if [ \"$status\" -eq 0 ]; then echo 'Update finished. You can close this window.'; else echo \"The update did not finish (exit $status). You can close this window.\"; fi\n\
            read -rp 'Press Enter to close this window... ' _ || true\n";
        assert_eq!(wrapper("/c/it's/install.sh", "/home/a b/.local", true), expected);
        assert!(wrapper("/c/install.sh", "/home/u/.local", false).contains("bash '/c/install.sh' --self-update native '/home/u/.local'\n"));

        let dir = scratch("plan");
        let installer = dir.join("install.sh");
        let launch = Launch::plan(&installer, Some(("konsole".into(), "/usr/bin/konsole".into())), Path::new("/home/u"), false).unwrap();
        let script = dir.join("run-update.sh");
        assert_eq!(launch, Launch { exe: "/usr/bin/konsole".into(), argv: vec!["-e".into(), script.clone().into()] });
        assert_eq!(fs::read_to_string(&script).unwrap(), wrapper(installer.to_str().unwrap(), "/home/u/.local", false));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&script).unwrap().permissions()) & 0o777, 0o700);
        assert_eq!(Launch::plan(&installer, None, Path::new("/home/u"), false).unwrap_err().1, "no terminal found");
        assert_eq!(Launch::plan(&dir.join("gone/install.sh"), Some(("xterm".into(), "/usr/bin/xterm".into())), Path::new("/home/u"), false).unwrap_err().1, "cannot write the helper script");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fetched_script_is_kept_only_when_it_is_the_ports_installer() {
        let dir = scratch("installer").join("cache");
        let serve = |body: &str| crate::fetch::tests::serve("200 OK", body.as_bytes().to_vec(), Some(body.len()));
        let good = "#!/bin/sh\n# Unisic universal installer\n# unisic-gpui-\n";
        // One test for the three: they share the process's environment.
        unsafe { std::env::set_var(URL_ENV, serve(good)) };
        assert_eq!(fetch(&dir), Ok(dir.join("install.sh")));
        assert_eq!(fs::read_to_string(dir.join("install.sh")).unwrap(), good);
        unsafe { std::env::set_var(URL_ENV, serve("#!/bin/sh\n# Unisic universal installer\n")) };
        assert_eq!(fetch(&dir).unwrap_err(), "the downloaded file is not the Unisic installer");
        unsafe { std::env::set_var(URL_ENV, crate::fetch::tests::serve("404 Not Found", b"no".to_vec(), Some(2))) };
        assert_eq!(fetch(&dir).unwrap_err(), "the server answered HTTP 404");
        unsafe { std::env::set_var(URL_ENV, "http://example.com/install.sh") };
        assert_eq!(fetch(&dir).unwrap_err(), "only https addresses are read");
        unsafe { std::env::remove_var(URL_ENV) };
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }
}
