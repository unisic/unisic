//! A game another launcher installed, found by a process running from its folder, and a
//! cloud client found by its exe name, as game.rs finds them on Linux. The folders come
//! from what each launcher keeps on disk for itself:
//!   - Epic Games: one JSON manifest per install, %ProgramData%\Epic\EpicGamesLauncher\
//!     Data\Manifests\*.item (DisplayName, InstallLocation).
//!   - GOG: HKLM\SOFTWARE\GOG.com\Games\<id> (gameName, path; dependsOn names the game a
//!     DLC belongs to), written by Galaxy and the offline installers.
//!   - Ubisoft Connect: HKLM\SOFTWARE\Ubisoft\Launcher\Installs\<id> (InstallDir); there is
//!     no name, so the folder's is taken, as Playnite does.
//!
//! Not looked for: the EA app keeps its list encrypted with a key made from the machine's
//! hardware, and Battle.net in a protobuf database; neither has a plain list to read. The
//! Xbox app streams cloud games in the same process that shows its library, and the page a
//! browser tab shows is known only by its title, which any page sets: neither tells a game
//! is being played.

use super::steam::{image_path, snapshot};
use crate::game::{self, Game};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use windows_registry::LOCAL_MACHINE;

/// A game installed while we run is seen after this long.
const REREAD: Duration = Duration::from_secs(300);

/// Name and install folder of every game the Epic Games launcher lists.
pub fn epic() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let program_data = std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into());
    if let Ok(dir) = std::fs::read_dir(format!("{program_data}\\Epic\\EpicGamesLauncher\\Data\\Manifests")) {
        for file in dir.flatten().filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("item"))) {
            // A manifest is a few KB; a bigger file is not one.
            if file.metadata().is_ok_and(|m| m.len() < 1 << 20)
                && let Some(game) = std::fs::read_to_string(file.path()).ok().and_then(|json| game::epic_item(&json))
            {
                out.push(game);
            }
        }
    }
    out
}

/// Name and install folder (as game::path_key) of every game the launchers list.
fn installed() -> Vec<(String, String)> {
    let mut out = epic();
    // A 64-bit process reads the 32-bit launchers' keys under WOW6432Node.
    for root in ["SOFTWARE\\WOW6432Node", "SOFTWARE"] {
        if let Ok(games) = LOCAL_MACHINE.open(format!("{root}\\GOG.com\\Games")) {
            for id in games.keys().into_iter().flatten() {
                let Ok(key) = games.open(&id) else { continue };
                if key.get_string("dependsOn").unwrap_or_default().trim().is_empty() {
                    out.push((key.get_string("gameName").unwrap_or_default(), key.get_string("path").unwrap_or_default()));
                }
            }
        }
        if let Ok(games) = LOCAL_MACHINE.open(format!("{root}\\Ubisoft\\Launcher\\Installs")) {
            for id in games.keys().into_iter().flatten() {
                let dir = games.open(&id).and_then(|key| key.get_string("InstallDir")).unwrap_or_default();
                let name = dir.split(['\\', '/']).rfind(|part| !part.is_empty()).unwrap_or("").to_string();
                out.push((name, dir));
            }
        }
    }
    // A drive's root (a bad entry) would hold every process.
    out.into_iter()
        .filter(|(name, dir)| !name.trim().is_empty() && game::path_key(dir).matches('/').count() >= 2)
        .map(|(name, dir)| (name.trim().to_string(), game::path_key(&dir)))
        .collect()
}

/// What is kept between two looks.
#[derive(Default)]
pub struct Installs {
    games: Vec<(String, String)>,
    read: Option<Instant>,
    /// Each process's exe as game::path_key, by pid and exe name (a pid reused by
    /// another exe is asked again). Only the processes of the last snapshot stay.
    paths: HashMap<(u32, String), String>,
}

impl Installs {
    /// One process snapshot; the install lists every REREAD; an OpenProcess only for a
    /// process not seen at the last look, and none while no launcher lists a game.
    pub fn look(&mut self) -> Option<Game> {
        if self.read.is_none_or(|at| at.elapsed() >= REREAD) {
            self.games = installed();
            self.read = Some(Instant::now());
        }
        let all = snapshot();
        let mut cloud = None;
        for (pid, _, exe) in &all {
            let name = game::cloud_client(exe.to_lowercase().trim_end_matches(".exe"));
            if !name.is_empty() {
                cloud = Some(Game { name: name.into(), pid: *pid, ..Game::default() });
                break;
            }
        }
        if self.games.is_empty() {
            self.paths.clear();
            return cloud;
        }
        let alive: HashSet<(u32, &str)> = all.iter().map(|(pid, _, exe)| (*pid, exe.as_str())).collect();
        self.paths.retain(|(pid, exe), _| alive.contains(&(*pid, exe.as_str())));
        let mut found: Option<(usize, Vec<u32>)> = None;
        for (pid, _, exe) in all.iter().filter(|p| p.0 > 4) {
            let path = self.paths.entry((*pid, exe.clone())).or_insert_with(|| {
                let path = image_path(*pid);
                if path.is_empty() { String::new() } else { game::path_key(&path) }
            });
            let Some(at) = self.games.iter().position(|(_, dir)| !path.is_empty() && path.starts_with(dir.as_str())) else { continue };
            match &mut found {
                Some((game, pids)) if *game == at => pids.push(*pid),
                Some(_) => {}
                None => found = Some((at, vec![*pid])),
            }
        }
        let Some((at, inside)) = found else { return cloud };
        let pairs: Vec<(u32, u32)> = all.iter().map(|(pid, parent, _)| (*pid, *parent)).collect();
        Some(Game { name: self.games[at].0.clone(), pid: game::tree_root(&pairs, &inside), ..Game::default() })
    }
}
