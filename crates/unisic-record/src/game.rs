//! Is a game running, and which one? After unisic/src/record/GameDetector*.cpp, GameMatch.h
//! and SteamLaunch.h. Nothing here asks a game to cooperate or touches the network:
//!   - Steam starts every game under "reaper SteamLaunch AppId=<id>"; the name is in the
//!     app's manifest.
//!   - Proton outside Steam (Heroic, Lutris, Bottles via umu-launcher), named after its exe.
//!   - Cloud gaming clients, and a browser app window on a known service's page.
//!   - GameMode: games registered with the daemon, named after their executable.
//!
//! On Windows: Steam through its registry key (win/steam.rs), then a process running from
//! another launcher's install folder or a cloud client by its exe name (win/installs.rs).

use std::io::Read;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

/// A running game. `name` is empty when the game has none we can tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Game {
    pub name: String,
    /// The process that gave it away: the root of the tree its window is found in.
    pub pid: u32,
    /// Steam's library art on disk, "" when there is none.
    pub cover: String,
    /// The Steam AppId, 0 for a game Steam did not start.
    pub steam_app: u32,
}

/// A process that runs games without being one. libgamemodeauto registers every process
/// it is preloaded into, so these reach GameMode's list next to the game itself.
pub fn not_a_game(name: &str) -> bool {
    const EXACT: [&str; 13] =
        ["steam", "reaper", "gamemoderun", "bwrap", "python3", "sh", "bash", "wine", "wine64", "wineserver", "wine-preloader", "wine64-preloader", "proton"];
    let n = name.to_lowercase();
    n.is_empty() || EXACT.contains(&n.as_str()) || ["steam-runtime", "pressure-vessel", "srt-"].iter().any(|p| n.starts_with(p)) || n.contains("-linux-gnu-")
}

/// A game's name from its executable: "FortniteBootstrapper.exe" gives "Fortnite",
/// "Foo-Win64-Shipping" (Unreal) gives "Foo".
pub fn game_name(exe: &str) -> String {
    let mut name = exe.rsplit(['/', '\\']).next().unwrap_or("");
    if name.len() >= 4 && name.is_char_boundary(name.len() - 4) && name[name.len() - 4..].eq_ignore_ascii_case(".exe") {
        name = &name[..name.len() - 4];
    }
    let lower = name.to_ascii_lowercase();
    for suffix in ["-win64-shipping", "-win32-shipping", "-wingdk-shipping", "bootstrapper", "launcher"] {
        // Two characters must stay: "Launcher" itself is a name.
        if lower.ends_with(suffix) && name[..name.len() - suffix.len()].chars().count() >= 2 {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    name.to_string()
}

fn args(cmdline: &[u8]) -> impl Iterator<Item = &[u8]> {
    cmdline.split(|b| *b == 0)
}

/// The AppId of a Steam launch ("reaper\0SteamLaunch\0AppId=570\0--\0<game>..."), 0 when
/// the cmdline is not one.
pub fn steam_app_id(cmdline: &[u8]) -> u32 {
    if !args(cmdline).any(|a| a == b"SteamLaunch") {
        return 0;
    }
    // The game's own arguments follow "--".
    args(cmdline)
        .take_while(|a| *a != b"--")
        .find_map(|a| a.strip_prefix(b"AppId="))
        .and_then(|id| std::str::from_utf8(id).ok()?.parse().ok())
        .unwrap_or(0)
}

/// The exe a Proton launch runs ("python3\0/x/proton\0waitforexitandrun\0/games/Foo.exe"),
/// as "Foo"; empty when it is not one.
pub fn proton_game(cmdline: &[u8]) -> String {
    let args: Vec<&[u8]> = args(cmdline).collect();
    for i in 0..args.len().saturating_sub(2) {
        if args[i].ends_with(b"/proton") || args[i] == b"proton" {
            return if args[i + 1] == b"waitforexitandrun" { game_name(&String::from_utf8_lossy(args[i + 2])) } else { String::new() };
        }
    }
    String::new()
}

/// A native cloud-gaming or game-streaming client, by process name (comm, 15 bytes at most).
pub fn cloud_client(comm: &str) -> &'static str {
    let c = comm.trim().to_lowercase();
    match c.as_str() {
        _ if c.contains("geforcenow") => "GeForce NOW",
        "steamlink" => "Steam Link",
        "moonlight" => "Moonlight",
        _ if c.contains("boosteroid") => "Boosteroid",
        // The open-source Xbox Cloud Gaming client.
        "greenlight" => "Xbox Cloud Gaming",
        _ => "",
    }
}

/// Chromium-family browsers, whose cmdline names the page of an app window (`--app=<url>`).
/// Other processes' cmdlines are never read.
pub fn is_browser(comm: &str) -> bool {
    let c = comm.trim().to_lowercase();
    ["chrome", "chromium", "msedge", "brave", "vivaldi", "opera", "thorium"].iter().any(|b| c.starts_with(b))
}

/// The service an app window shows, from the host and path of its --app= URL only.
/// shortcut: a service in an ordinary browser tab names no URL in any cmdline, and Wayland
/// lets no client read another one's window title; upgrade with a compositor window list.
pub fn cloud_page(cmdline: &[u8]) -> &'static str {
    let Some(url) = args(cmdline).map(|a| String::from_utf8_lossy(a).to_lowercase()).find_map(|a| a.strip_prefix("--app=").map(str::to_owned)) else {
        return "";
    };
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let host = authority.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("");
    let path = tail.split(['?', '#']).next().unwrap_or("");
    // "/play" or "/en-us/play", then a slash or the end.
    let xbox_play = || {
        let p = path.strip_prefix('/').unwrap_or("\0");
        let p = match p.as_bytes() {
            [a, b, b'-', c, d, b'/', ..] if [a, b, c, d].iter().all(|x| x.is_ascii_lowercase()) => &p[6..],
            _ => p,
        };
        p == "play" || p.starts_with("play/")
    };
    match host {
        "play.geforcenow.com" => "GeForce NOW",
        "www.xbox.com" | "xbox.com" if xbox_play() => "Xbox Cloud Gaming",
        _ if host.starts_with("luna.amazon.") => "Amazon Luna",
        "cloud.boosteroid.com" => "Boosteroid",
        _ => "",
    }
}

/// Every `"key"  "value"` of a Steam text file (.acf, .vdf, .cfg).
pub(crate) fn vdf_values(text: &str, key: &str) -> Vec<String> {
    let quoted = format!("\"{key}\"");
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(&quoted) {
        rest = &rest[at + quoted.len()..];
        let value = rest.trim_start();
        if value.len() < rest.len()
            && let Some(value) = value.strip_prefix('"')
            && let Some(end) = value.find('"')
        {
            out.push(value[..end].to_string());
        }
    }
    out
}

/// The "name" of a Steam appmanifest_<id>.acf.
pub fn manifest_name(acf: &str) -> String {
    vdf_values(acf, "name").into_iter().next().unwrap_or_default()
}

/// The folder under steamapps/common that a game's appmanifest installs to.
pub fn manifest_install_dir(acf: &str) -> String {
    vdf_values(acf, "installdir").into_iter().next().unwrap_or_default()
}

/// A Windows path compared as text: either separator, any case, ending in "/", so that
/// "C:\Games\Foo" is no prefix of "C:\Games\Foobar\x.exe".
pub fn path_key(path: &str) -> String {
    path.split(['\\', '/']).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("/").to_lowercase() + "/"
}

/// Is the exe at `exe` inside `dir`?
pub fn inside_dir(exe: &str, dir: &str) -> bool {
    !exe.is_empty() && !dir.is_empty() && path_key(exe).starts_with(&path_key(dir))
}

/// The name and install folder of an Epic Games Launcher manifest (one JSON object per
/// Manifests\*.item), None for an install still running, a DLC or an app the launcher
/// files under no "games" category (the Unreal Engine).
pub fn epic_item(json: &str) -> Option<(String, String)> {
    let item: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = |key: &str| item[key].as_str().unwrap_or("").trim().to_string();
    let main = text("MainGameAppName");
    let not_a_game = item["AppCategories"].as_array().is_some_and(|c| !c.iter().any(|c| c == "games"));
    if item["bIsIncompleteInstall"] == true || (!main.is_empty() && main != text("AppName")) || not_a_game {
        return None;
    }
    let (name, dir) = (text("DisplayName"), text("InstallLocation"));
    (!name.is_empty() && !dir.is_empty()).then_some((name, dir))
}

/// The first of `inside` whose parent is not among them, 0 when there is none: the root
/// of the game's own processes. `all` is every process as (pid, parent).
pub fn tree_root(all: &[(u32, u32)], inside: &[u32]) -> u32 {
    all.iter().find(|(pid, parent)| inside.contains(pid) && !inside.contains(parent)).map_or(0, |p| p.0)
}

/// `root` and every process under it in `all`, at most 256.
/// shortcut: a pid reused after its process exited joins the tree if its new parent is in
/// it; harmless here, the window search only ranks by size.
pub fn descendants(all: &[(u32, u32)], root: u32) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() && out.len() < 256 {
        let under: Vec<u32> = all.iter().filter(|(pid, parent)| *parent == out[i] && *pid != out[i] && !out.contains(pid)).map(|p| p.0).collect();
        out.extend(under);
        i += 1;
    }
    out.truncate(256);
    out
}

/// Where a Steam client may keep its files, there or not.
pub(crate) fn steam_roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    return Some(crate::win::steam::root()).filter(|root| !root.is_empty()).map(PathBuf::from).into_iter().collect();
    #[cfg(not(windows))]
    {
        let places: &[&str] = if cfg!(target_os = "macos") {
            &["Library/Application Support/Steam"]
        } else {
            &[".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"]
        };
        dirs::home_dir().map(|home| places.iter().map(|place| home.join(place)).collect()).unwrap_or_default()
    }
}

/// Every library "path" in Steam's libraryfolders.vdf (backslashes doubled).
pub fn library_paths(vdf: &str) -> Vec<String> {
    vdf_values(vdf, "path").into_iter().map(|p| p.replace("\\\\", "\\")).collect()
}

/// A Steam game's art in the client's own cache, "" when it has none. Wide pictures
/// first: the header, the library header (newer clients keep it in a hashed subfolder),
/// the hero, the portrait cover; the old flat layout last.
pub fn steam_cover(steam_root: &str, app_id: u32) -> String {
    let cache = format!("{steam_root}/appcache/librarycache/");
    let dir = format!("{cache}{app_id}");
    let first = |names: &[&str]| names.iter().map(|n| format!("{dir}/{n}")).find(|p| Path::new(p).exists());
    let hashed = || {
        let mut subs: Vec<_> = fs::read_dir(&dir).ok()?.flatten().map(|e| e.path().join("library_header.jpg")).filter(|p| p.exists()).collect();
        subs.sort();
        Some(subs.first()?.to_string_lossy().into_owned())
    };
    first(&["header.jpg", "library_header.jpg"])
        .or_else(hashed)
        .or_else(|| first(&["library_hero.jpg", "library_600x900.jpg"]))
        .or_else(|| ["header", "library_600x900"].iter().map(|kind| format!("{cache}{app_id}_{kind}.jpg")).find(|p| Path::new(p).exists()))
        .unwrap_or_default()
}

/// The game GeForce NOW's native client streams after the lines of `chunk`, starting
/// from `current`: "CShadowPlayApi::NotifyGameStart <name> PID: ..." starts one,
/// "NotifyGameEnd with PID" ends it. The client running is not a game: its library is not.
pub fn gfn_game(chunk: &str, mut current: String) -> String {
    const START: &str = "CShadowPlayApi::NotifyGameStart ";
    for line in chunk.lines() {
        if line.contains("NotifyGameEnd with PID") {
            current.clear();
        } else if let Some(at) = line.find(START)
            && let Some(end) = line[at + START.len()..].find(" PID: ").filter(|end| *end > 0)
        {
            let name = &line[at + START.len()..][..end];
            current = name.replace(['\u{AE}', '\u{2122}', '\u{A9}'], "").trim().to_string();
        }
    }
    current
}

pub(crate) fn read_small(path: impl AsRef<Path>) -> Vec<u8> {
    let mut out = Vec::new();
    if let Ok(file) = fs::File::open(path) {
        let _ = file.take(64 * 1024).read_to_end(&mut out);
    }
    out
}

#[cfg(target_os = "linux")]
fn pids() -> Vec<u32> {
    let Ok(dir) = fs::read_dir("/proc") else { return Vec::new() };
    dir.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect()
}

/// `root` and every process under it, from the ppid in each /proc/<pid>/stat (field 4,
/// after the parenthesised comm, which may itself hold spaces).
#[cfg(target_os = "linux")]
pub fn with_descendants(root: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for pid in pids() {
        let stat = String::from_utf8_lossy(&read_small(format!("/proc/{pid}/stat"))).into_owned();
        let parent = stat.rfind(')').and_then(|at| stat.get(at + 2..)?.split(' ').nth(1)?.parse().ok());
        if let Some(parent) = parent {
            children.entry(parent).or_default().push(pid);
        }
    }
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() && out.len() < 4096 {
        out.extend(children.remove(&out[i]).unwrap_or_default());
        i += 1;
    }
    out
}

#[cfg(windows)]
pub fn with_descendants(root: u32) -> Vec<u32> {
    descendants(&crate::win::steam::processes(), root)
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn with_descendants(root: u32) -> Vec<u32> {
    vec![root]
}

/// What the GeForce NOW log said so far; only what was appended is read on each look.
#[derive(Default)]
struct GfnLog {
    path: String,
    /// The first line: a new client run starts a new log.
    head: Vec<u8>,
    offset: u64,
    game: String,
}

/// Looks for a game when asked; keeps what it learnt between two looks.
#[derive(Default)]
pub struct Detector {
    /// shortcut: grows by one entry per game played this session.
    steam: HashMap<u32, (String, String)>,
    gfn: GfnLog,
    #[cfg(target_os = "linux")]
    bus: Option<zbus::blocking::Connection>,
    #[cfg(windows)]
    registry: crate::win::steam::Steam,
    #[cfg(windows)]
    installs: crate::win::installs::Installs,
}

#[cfg(not(target_os = "linux"))]
impl Detector {
    pub fn look(&mut self) -> Option<Game> {
        let _ = (&self.steam, &self.gfn.path, &self.gfn.head, self.gfn.offset, &self.gfn.game);
        #[cfg(windows)]
        return self.registry.look().or_else(|| self.installs.look());
        #[cfg(not(windows))]
        None
    }
}

#[cfg(target_os = "linux")]
impl Detector {
    /// The game running now. About 1 ms for 500 processes: a comm read each, a cmdline
    /// read only for the few candidates. The original looks every 5 s.
    pub fn look(&mut self) -> Option<Game> {
        self.probe().or_else(|| self.game_mode())
    }

    // A Steam AppId's name from its appmanifest, in whichever library holds it, and its
    // art from the client's cache.
    fn steam_app(&mut self, app_id: u32) -> (String, String) {
        if let Some(app) = self.steam.get(&app_id) {
            return app.clone();
        }
        let clients: Vec<String> = steam_roots().iter().map(|root| root.to_string_lossy().into_owned()).collect();
        let text = |path: String| String::from_utf8_lossy(&read_small(path)).into_owned();
        let mut roots = clients.clone();
        for root in &clients {
            roots.extend(library_paths(&text(format!("{root}/steamapps/libraryfolders.vdf"))));
        }
        let name = roots.iter().map(|root| manifest_name(&text(format!("{root}/steamapps/appmanifest_{app_id}.acf")))).find(|n| !n.is_empty()).unwrap_or_default();
        let cover = clients.iter().map(|root| steam_cover(root, app_id)).find(|c| !c.is_empty()).unwrap_or_default();
        self.steam.insert(app_id, (name.clone(), cover.clone()));
        (name, cover)
    }

    // None when there is no log to ask (another install, a client that stopped writing
    // it); the client then counts as the game.
    fn gfn_streaming(&mut self) -> Option<String> {
        use std::io::{Seek, SeekFrom};
        let home = dirs::home_dir()?;
        let path = [".var/app/com.nvidia.geforcenow/.local/state/NVIDIA/GeForceNOW/CxNative_GeForceNOW.log", ".local/state/NVIDIA/GeForceNOW/CxNative_GeForceNOW.log"]
            .iter()
            .map(|p| home.join(p))
            .find(|p| p.exists())?;
        let mut log = fs::File::open(&path).ok()?;
        let size = log.metadata().ok()?.len();
        let mut head = Vec::new();
        (&log).take(64).read_to_end(&mut head).ok()?;
        let name = path.to_string_lossy().into_owned();
        if name != self.gfn.path || head != self.gfn.head || size < self.gfn.offset {
            self.gfn = GfnLog { path: name, head, offset: 0, game: String::new() };
        }
        // At most 4 MB per look: a huge log is caught up over a few of them.
        log.seek(SeekFrom::Start(self.gfn.offset)).ok()?;
        let mut chunk = Vec::new();
        log.take(4 << 20).read_to_end(&mut chunk).ok()?;
        // A half-written last line waits for the next look.
        if let Some(end) = chunk.iter().rposition(|b| *b == b'\n') {
            chunk.truncate(end + 1);
            self.gfn.offset += end as u64 + 1;
            self.gfn.game = gfn_game(&String::from_utf8_lossy(&chunk), std::mem::take(&mut self.gfn.game));
        }
        Some(self.gfn.game.clone())
    }

    fn probe(&mut self) -> Option<Game> {
        let mut proton: Option<Game> = None;
        let mut cloud: Option<Game> = None;
        // What the GeForce NOW log says streams, read once per scan.
        let mut gfn: Option<String> = None;
        for pid in pids() {
            let comm = String::from_utf8_lossy(&read_small(format!("/proc/{pid}/comm"))).trim().to_string();
            let cmdline = || read_small(format!("/proc/{pid}/cmdline"));
            if comm == "reaper" {
                let app_id = steam_app_id(&cmdline());
                if app_id > 0 {
                    // Steam knows best: stop here.
                    let (name, cover) = self.steam_app(app_id);
                    return Some(Game { name, pid, cover, steam_app: app_id });
                }
            } else if comm.starts_with("python") && proton.is_none() {
                let name = proton_game(&cmdline());
                if !name.is_empty() {
                    proton = Some(Game { name, pid, ..Game::default() });
                }
            } else if cloud.is_none() {
                let mut name = cloud_client(&comm).to_string();
                // Only the native client writes the log, and an idle client must not hide
                // a streaming one: "" while it only shows its library or the queue.
                if name == "GeForce NOW" {
                    name = gfn.get_or_insert_with(|| self.gfn_streaming().unwrap_or(name)).clone();
                } else if name.is_empty() && is_browser(&comm) {
                    name = cloud_page(&cmdline()).to_string();
                }
                if !name.is_empty() {
                    cloud = Some(Game { name, pid, ..Game::default() });
                }
            }
        }
        proton.or(cloud)
    }

    // shortcut: asked on every look, where the original listens for ClientCount changes;
    // a GameMode game is noticed up to one look late. A daemon that is not running is
    // not started: the name's owner is asked for first.
    fn game_mode(&mut self) -> Option<Game> {
        const NAME: &str = "com.feralinteractive.GameMode";
        const PATH: &str = "/com/feralinteractive/GameMode";
        if self.bus.is_none() {
            self.bus = zbus::blocking::Connection::session().ok();
        }
        let bus = self.bus.as_ref()?;
        let dbus = Some("org.freedesktop.DBus");
        let owned: bool = bus.call_method(dbus, "/org/freedesktop/DBus", dbus, "NameHasOwner", &(NAME,)).ok()?.body().deserialize().ok()?;
        if !owned {
            return None;
        }
        let count = bus.call_method(Some(NAME), PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(NAME, "ClientCount")).ok()?;
        let count: zbus::zvariant::OwnedValue = count.body().deserialize().ok()?;
        if i32::try_from(count).ok()? <= 0 {
            return None;
        }
        // Running, with no pid to find its window by, when the list does not answer.
        let listed = bus.call_method(Some(NAME), PATH, Some(NAME), "ListGames", &()).ok();
        let games: Vec<(i32, zbus::zvariant::OwnedObjectPath)> = listed.and_then(|reply| reply.body().deserialize().ok()).unwrap_or_default();
        let mut game = Game::default();
        for (pid, _) in games {
            // argv[0], not comm: comm stops at 15 bytes ("steam-runtime-l").
            let cmdline = read_small(format!("/proc/{pid}/cmdline"));
            let name = game_name(&String::from_utf8_lossy(args(&cmdline).next().unwrap_or_default()));
            // A helper alone still roots the process tree the window is found in.
            if !not_a_game(&name) {
                return Some(Game { name, pid: pid as u32, ..Game::default() });
            } else if game.pid == 0 {
                game.pid = pid as u32;
            }
        }
        Some(game)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_executables() {
        assert_eq!(game_name("C:\\Games\\FortniteBootstrapper.exe"), "Fortnite");
        assert_eq!(game_name("/games/Foo/Foo-Win64-Shipping.EXE"), "Foo");
        assert_eq!(game_name("Launcher.exe"), "Launcher");
        assert_eq!(game_name("XLauncher"), "XLauncher");
        assert_eq!(game_name("celeste"), "celeste");
        assert!(not_a_game("") && not_a_game("Wine64-preloader") && not_a_game("steam-runtime-launcher-service") && not_a_game("x86_64-linux-gnu-capsule-capture-libs"));
        assert!(!not_a_game("Celeste"));
    }

    #[test]
    fn launches_are_told_from_their_cmdline() {
        assert_eq!(steam_app_id(b"reaper\0SteamLaunch\0AppId=570\0--\0/game\0AppId=1"), 570);
        assert_eq!(steam_app_id(b"reaper\0SteamLaunch\0--\0/game\0AppId=1"), 0);
        assert_eq!(steam_app_id(b"game\0AppId=570"), 0);
        assert_eq!(proton_game(b"python3\0/x/Proton 9.0/proton\0waitforexitandrun\0/games/Foo/Foo.exe\0"), "Foo");
        assert_eq!(proton_game(b"python3\0/x/proton\0run\0/games/Foo/Foo.exe\0"), "");
        assert_eq!(proton_game(b"python3\0script.py\0"), "");
    }

    #[test]
    fn cloud_services_are_named_by_client_or_page() {
        assert_eq!(cloud_client("GeForceNOW\n"), "GeForce NOW");
        assert_eq!(cloud_client("moonlight"), "Moonlight");
        assert_eq!(cloud_client("moonlight-qt"), "");
        assert!(is_browser("chrome") && is_browser("Brave-browser") && !is_browser("firefox"));
        assert_eq!(cloud_page(b"chrome\0--app=https://play.geforcenow.com/mall/\0"), "GeForce NOW");
        assert_eq!(cloud_page(b"chrome\0--app=https://www.xbox.com/en-US/play/games\0"), "Xbox Cloud Gaming");
        assert_eq!(cloud_page(b"chrome\0--app=https://xbox.com/play\0"), "Xbox Cloud Gaming");
        assert_eq!(cloud_page(b"chrome\0--app=https://www.xbox.com/en-US/playground\0"), "");
        assert_eq!(cloud_page(b"chrome\0--app=https://www.xbox.com/en-US/games\0"), "");
        assert_eq!(cloud_page(b"chrome\0--app=https://luna.amazon.de/\0"), "Amazon Luna");
        // A service named in the query, or in another argument, is not that service.
        assert_eq!(cloud_page(b"chrome\0--app=https://example.com/?u=play.geforcenow.com\0"), "");
        assert_eq!(cloud_page(b"chrome\0https://play.geforcenow.com/\0"), "");
    }

    #[test]
    fn steam_files_and_the_geforce_log_are_read() {
        let acf = "\"AppState\"\n{\n\t\"appid\"\t\t\"504230\"\n\t\"name\"\t\t\"Celeste\"\n\t\"installdir\"\t\t\"Celeste\"\n}";
        assert_eq!(manifest_name(acf), "Celeste");
        assert_eq!(manifest_name("\"name\"\"x\""), "");
        assert_eq!(manifest_install_dir(acf), "Celeste");
        assert_eq!(library_paths("\"0\" { \"path\"  \"/a\" } \"1\" { \"path\" \"D:\\\\Steam\" }"), ["/a", "D:\\Steam"]);
        let log = "x CShadowPlayApi::NotifyGameStart Assassin's Creed\u{AE} II PID: 12\n";
        assert_eq!(gfn_game(log, String::new()), "Assassin's Creed II");
        assert_eq!(gfn_game("NotifyGameEnd with PID = 12\n", "A".into()), "");
        assert_eq!(gfn_game("nothing\n", "A".into()), "A");
    }

    #[test]
    fn epic_manifests_name_their_games() {
        let item = r#"{"FormatVersion": 0, "bIsIncompleteInstall": false, "AppName": "Fortnite", "DisplayName": "Fortnite",
            "InstallLocation": "C:\\Program Files\\Epic Games\\Fortnite", "LaunchExecutable": "FortniteGame/Binaries/Win64/FortniteLauncher.exe",
            "MainGameAppName": "Fortnite", "AppCategories": ["public", "games", "applications"]}"#;
        assert_eq!(epic_item(item), Some(("Fortnite".into(), "C:\\Program Files\\Epic Games\\Fortnite".into())));
        assert_eq!(epic_item(&item.replace("\"bIsIncompleteInstall\": false", "\"bIsIncompleteInstall\": true")), None);
        assert_eq!(epic_item(&item.replace("\"MainGameAppName\": \"Fortnite\"", "\"MainGameAppName\": \"Other\"")), None);
        assert_eq!(epic_item(&item.replace("\"games\", ", "")), None);
        // An older manifest with neither field is still a game.
        assert_eq!(epic_item(r#"{"DisplayName": "Celeste", "InstallLocation": "D:\\Celeste"}"#), Some(("Celeste".into(), "D:\\Celeste".into())));
        assert_eq!(epic_item(r#"{"DisplayName": "Celeste"}"#), None);
        assert_eq!(epic_item(""), None);
        assert_eq!(path_key("C:\\Games\\Foo\\"), "c:/games/foo/");
    }

    #[test]
    fn a_game_is_found_by_its_folder_and_its_process_tree() {
        let dir = "c:/program files (x86)/steam/steamapps/common/Celeste";
        assert!(inside_dir("C:\\Program Files (x86)\\Steam\\steamapps\\common\\Celeste\\bin\\Celeste.exe", dir));
        assert!(inside_dir("c:/program files (x86)/steam/steamapps/common/celeste//Celeste.exe", &format!("{dir}/")));
        assert!(!inside_dir("C:\\Program Files (x86)\\Steam\\steamapps\\common\\Celeste2\\Celeste.exe", dir));
        assert!(!inside_dir("", dir) && !inside_dir("C:\\x.exe", ""));
        // steam 10 starts the launcher 20, which starts the game 30 and its helper 31.
        let all = [(4, 0), (10, 4), (20, 10), (30, 20), (31, 30), (40, 4)];
        assert_eq!((tree_root(&all, &[31, 30, 20]), tree_root(&all, &[31]), tree_root(&all, &[])), (20, 31, 0));
        assert_eq!(descendants(&all, 20), [20, 30, 31]);
        assert_eq!(descendants(&all, 99), [99]);
        // A process that is its own parent, and a tree past the limit.
        assert_eq!(descendants(&[(7, 7), (8, 7)], 7), [7, 8]);
        let wide: Vec<(u32, u32)> = (2..600).map(|pid| (pid, 1)).collect();
        assert_eq!(descendants(&wide, 1).len(), 256);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn our_own_process_tree_starts_with_us() {
        let me = std::process::id();
        let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        let tree = with_descendants(me);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(tree[0], me);
        assert!(tree.contains(&child.id()), "{tree:?}");
    }
}
