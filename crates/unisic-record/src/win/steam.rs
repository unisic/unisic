//! The game Steam runs, after GameDetectorSteam_win.cpp: Steam writes its AppId to the
//! registry, 0 when none, and keeps each installed app's name under Apps\<id>.
//! Other launchers and cloud clients: installs.rs.

use crate::game::{self, Game};
use std::collections::HashMap;
use windows::{
    Win32::{
        Foundation::CloseHandle,
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
            Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
        },
    },
    core::{HSTRING, PWSTR},
};

const KEY: &str = "Software\\Valve\\Steam";

fn number(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: the value and its size are valid for the call; a DWORD is 4 bytes.
    let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
    rc.is_ok().then_some(value)
}

/// A text value; "" when missing or longer than 1023 characters.
fn text(key: &str, name: &str) -> String {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: `size` is the buffer's size in bytes; the answer is NUL-terminated within it.
    let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
    if rc.is_err() {
        return String::new();
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// The client's own folder, "" without Steam.
pub fn root() -> String {
    text(KEY, "SteamPath")
}

/// One Toolhelp snapshot of every process: pid and parent.
pub fn processes() -> Vec<(u32, u32)> {
    snapshot().into_iter().map(|(pid, parent, _)| (pid, parent)).collect()
}

/// Every process as pid, parent and exe file name. About 1 ms for a few hundred.
pub(super) fn snapshot() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    // SAFETY: the snapshot is closed below; the entry carries its own size.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            out.push((entry.th32ProcessID, entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// The executable of `pid`; "" for an elevated or protected process, not ours to look at.
pub(super) fn image_path(pid: u32) -> String {
    // SAFETY: the handle is closed below; `len` is the buffer's length in characters.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        if found { String::from_utf16_lossy(&buf[..len as usize]) } else { String::new() }
    }
}

/// What is kept between two looks.
#[derive(Default)]
pub struct Steam {
    /// AppId to its folder under steamapps/common, "" when no library holds it.
    /// shortcut: grows by one entry per game played this session.
    dirs: HashMap<u32, String>,
    /// The folder last asked about and the process found running from it.
    root: (String, u32),
}

impl Steam {
    fn install_dir(&mut self, steam: &str, app_id: u32) -> String {
        if let Some(dir) = self.dirs.get(&app_id) {
            return dir.clone();
        }
        let read = |path: String| {
            use std::io::Read;
            let mut out = Vec::new();
            if let Ok(file) = std::fs::File::open(path) {
                let _ = file.take(64 * 1024).read_to_end(&mut out);
            }
            String::from_utf8_lossy(&out).into_owned()
        };
        let mut roots = vec![steam.to_string()];
        roots.extend(game::library_paths(&read(format!("{steam}/steamapps/libraryfolders.vdf"))));
        let dir = roots
            .iter()
            .find_map(|root| Some(game::manifest_install_dir(&read(format!("{root}/steamapps/appmanifest_{app_id}.acf")))).filter(|d| !d.is_empty()).map(|d| format!("{root}/steamapps/common/{d}")))
            .unwrap_or_default();
        self.dirs.insert(app_id, dir.clone());
        dir
    }

    /// The topmost process running from the game's folder, 0 when none does yet: a
    /// launcher still starting, or a game installed elsewhere, which gets the window in
    /// front. One OpenProcess per process until the game is found, then one a look.
    fn game_root(&mut self, dir: String) -> u32 {
        if dir.is_empty() {
            return 0;
        }
        if self.root.1 != 0 && self.root.0 == dir && game::inside_dir(&image_path(self.root.1), &dir) {
            return self.root.1;
        }
        let all = processes();
        let inside: Vec<u32> = all.iter().map(|p| p.0).filter(|pid| *pid != 0 && game::inside_dir(&image_path(*pid), &dir)).collect();
        self.root = (dir, game::tree_root(&all, &inside));
        self.root.1
    }

    pub fn look(&mut self) -> Option<Game> {
        let app_id = number(KEY, "RunningAppID").filter(|id| *id > 0 && *id <= i32::MAX as u32)?;
        let steam = root();
        let dir = self.install_dir(&steam, app_id);
        Some(Game { name: text(&format!("{KEY}\\Apps\\{app_id}"), "Name"), pid: self.game_root(dir), cover: game::steam_cover(&steam, app_id), steam_app: app_id })
    }
}
