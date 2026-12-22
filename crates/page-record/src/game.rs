//! The game being played, for instant replay's "while a game is running" mode, the names
//! of clips and sessions, %game% in the watermark and "Recently played".
//! AppContext::updateGameDetector, onGameChanged, applyInstantReplayAuto and the pictures
//! of "Recently played" (fillGameCovers, gameCoverFallback, setGameCover).

use crate::{replay, session, stamp};
use gpui::{App, AppContext, Entity, Global, Task};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use unisic_kit::settings;
use unisic_record::art::{self, GameArt};
use unisic_record::game::{Detector, Game};
use unisic_shell::discord::{self, Clipping, Status};

#[derive(Default)]
pub struct Games {
    game: Option<Game>,
    /// The look every 5 s; only while the mode is "game" or a ring runs.
    looking: Option<Task<()>>,
    /// The mode and whether a game ran when the automatic start was last decided.
    decided: (String, bool),
    /// SteamGridDB and Wikipedia, with what each had no picture for.
    art: Arc<Mutex<GameArt>>,
    /// A round of fillGameCovers runs; `again` asks for one more after it.
    covering: bool,
    again: bool,
    /// The key and the Wikipedia switch the pictures were last looked for with, and the
    /// wait for a key being typed to rest.
    asked_with: Option<(String, bool)>,
    rest: Option<Task<()>>,
    /// The ring's status, kept while a recording's covers it.
    shown: Option<Clipping>,
    /// When the recording running now began, in Unix milliseconds.
    recording: Option<i64>,
    /// What Discord was last asked to show.
    sent: Option<Status>,
    /// The last game's store link and Discord icon, looked up once per game: the name and
    /// what was found.
    store: Option<(String, Looked)>,
    /// The Developer pane's "Emulate a game": it counts as detected, whatever the
    /// detector sees.
    emulated: Option<Game>,
}

struct Handle(Entity<Games>);

impl Global for Handle {}

/// Observe it to follow the game being played.
pub fn games(cx: &mut App) -> Entity<Games> {
    if let Some(handle) = cx.try_global::<Handle>() {
        return handle.0.clone();
    }
    let games = cx.new(|_| Games::default());
    cx.set_global(Handle(games.clone()));
    games
}

/// The game running now, when the detector is on and sees one.
pub fn current(cx: &mut App) -> Option<Game> {
    games(cx).read(cx).game.clone()
}

/// The name for file names and the watermark, "" for none.
pub fn name(cx: &mut App) -> String {
    current(cx).map(|g| g.name).unwrap_or_default()
}

/// A detector kept alive by a running ring answers in any mode: only "game" asks it.
pub fn auto_wanted(cx: &mut App) -> bool {
    let mode = settings::text(cx, "instantReplayAuto");
    mode == "launch" || (mode == "game" && current(cx).is_some())
}

/// Call when the mode, the ring or the game changed. Turns the detector on or off, and
/// starts or stops the ring when what decides that changed: a ring the user stopped stays
/// stopped until the mode changes or the next game starts.
pub fn update(cx: &mut App) {
    let games = games(cx);
    let mode = settings::text(cx, "instantReplayAuto");
    let need = mode == "game" || replay::replay(cx).read(cx).active();
    if need && games.read(cx).looking.is_none() {
        let looking = cx.spawn(async move |cx| {
            let detector = Arc::new(Mutex::new(Detector::default()));
            loop {
                let asked = detector.clone();
                let found = cx.background_spawn(async move { asked.lock().unwrap().look() }).await;
                cx.update(|cx| set(found, cx));
                cx.background_executor().timer(Duration::from_secs(5)).await;
            }
        });
        games.update(cx, |g, _| g.looking = Some(looking));
    } else if !need && games.read(cx).looking.is_some() {
        games.update(cx, |g, _| g.looking = None);
        set(None, cx);
    }
    presence(cx);
    let decided = decision(&mode, games.read(cx).game.is_some());
    if games.read(cx).decided == decided {
        return;
    }
    games.update(cx, |g, _| g.decided = decided);
    if auto_wanted(cx) {
        if crate::available(cx) {
            replay::start_auto(cx);
        }
    } else {
        replay::stop_auto(cx);
    }
}

/// What the automatic start is decided on. Only "game" follows the game: in "launch" the
/// detector goes off with a ring the user stopped, and the game it forgets would start
/// the ring again.
fn decision(mode: &str, game: bool) -> (String, bool) {
    (mode.to_owned(), mode == "game" && game)
}

/// The Developer pane's "Emulate a game": `game` runs as if detected, until the next call.
/// Returns whether it is on now.
pub fn emulate(game: Game, cx: &mut App) -> bool {
    let games = games(cx);
    let on = games.read(cx).emulated.is_none();
    games.update(cx, |g, _| g.emulated = on.then(|| game.clone()));
    set(on.then_some(game), cx);
    on
}

fn set(found: Option<Game>, cx: &mut App) {
    let games = games(cx);
    let found = games.read(cx).emulated.clone().or(found);
    let was = games.read(cx).game.clone();
    if was == found {
        return;
    }
    let (renamed, toggled) = (was.as_ref().map(|g| &g.name) != found.as_ref().map(|g| &g.name), was.is_some() != found.is_some());
    games.update(cx, |g, cx| {
        g.game = found.clone();
        cx.notify();
    });
    if renamed {
        changed(found.unwrap_or_default(), cx);
    }
    if toggled {
        update(cx);
    }
    presence(cx);
}

/// The status on the user's Discord profile: a recording's before the ring's.
fn status(recording: Option<i64>, clipping: Option<&Clipping>) -> Option<Status> {
    recording.map(|since| Status::Recording { since }).or_else(|| clipping.cloned().map(Status::Clipping))
}

fn send(cx: &mut App) {
    let status = games(cx).update(cx, |g, _| {
        let status = status(g.recording, g.shown.as_ref());
        (g.sent != status).then(|| {
            g.sent = status.clone();
            status
        })
    });
    if let Some(status) = status {
        discord::show(status, cx);
    }
}

/// Settings::discordPresence: on the user's Discord profile while they record, and while
/// the ring runs "Clipping <game>" with a game detected. The clock starts again with
/// another game. discordAnonymous leaves the ring out, and asks nobody about its game.
pub fn presence(cx: &mut App) {
    let shared = discord::available() && settings::flag(cx, "discordPresence");
    let elapsed = session::status(cx).filter(|s| shared && matches!(s.phase, unisic_record::Phase::Recording | unisic_record::Phase::Paused)).map(|s| s.elapsed);
    games(cx).update(cx, |g, _| {
        g.recording = elapsed.map(|e| g.recording.unwrap_or_else(|| jiff::Timestamp::now().as_millisecond() - e.as_millis() as i64));
    });
    clipping(shared && !settings::flag(cx, "discordAnonymous") && replay::replay(cx).read(cx).running(), cx);
    send(cx);
}

fn clipping(on: bool, cx: &mut App) {
    let game = on.then(|| current(cx).filter(|g| !g.name.is_empty()).unwrap_or_default());
    let games = games(cx);
    if games.read(cx).shown.as_ref().map(|c| (&c.game, c.steam_app)) == game.as_ref().map(|g| (&g.name, g.steam_app)) {
        return;
    }
    let known = game.as_ref().and_then(|g| games.read(cx).store.clone().filter(|(n, _)| *n == g.name).map(|(_, looked)| looked));
    let lookup = game.as_ref().filter(|g| !g.name.is_empty() && known.is_none()).map(|g| (g.name.clone(), g.steam_app));
    let clipping = game.map(|g| Clipping { store: known.as_ref().and_then(|k| k.0.clone()), icon: known.as_ref().and_then(|k| k.1.clone()), game: g.name, steam_app: g.steam_app, since: jiff::Timestamp::now().as_millisecond() });
    games.update(cx, |g, _| g.shown = clipping);
    // The button and the icon come once they are known, a second or two later.
    if let Some((name, steam_app)) = lookup {
        cx.spawn(async move |cx| {
            let asked = name.clone();
            let get = |url: &str, headers: &[&str], limit| unisic_upload::get(url, headers, limit);
            let looked: Looked = cx
                .background_spawn(async move {
                    let link = art::store_link(&get, &asked, steam_app).map(|(label, url)| (label.to_string(), url));
                    (link, art::discord_icon(&get, &art_dir(), &asked))
                })
                .await;
            cx.update(|cx| {
                let games = self::games(cx);
                games.update(cx, |g, _| {
                    g.store = Some((name.clone(), looked.clone()));
                    if let Some(shown) = g.shown.as_mut().filter(|c| c.game == name) {
                        (shown.store, shown.icon) = looked;
                    }
                });
                send(cx);
            });
        })
        .detach();
    }
}

/// A game's store button (label, URL) and its icon as Discord shows it.
type Looked = (Option<(String, String)>, Option<String>);

/// An entry of Settings::recentGames is "<epoch seconds>\t<name>[\t<cover path>]".
fn remember(mut entries: Vec<String>, now: i64, game: &Game, art_dir: &Path) -> Vec<String> {
    let mut cover = game.cover.clone();
    entries.retain(|entry| {
        let mut fields = entry.split('\t').skip(1);
        if fields.next() != Some(&game.name) {
            return true;
        }
        // An older picture is kept when it ranks better than what this detector found (a
        // game seen through Steam once, by GameMode now).
        let older = fields.next().unwrap_or("");
        if art::cover_rank(older, art_dir) < art::cover_rank(&cover, art_dir) {
            cover = older.to_string();
        }
        false
    });
    let entry = format!("{now}\t{}", game.name);
    entries.insert(0, if cover.is_empty() { entry } else { format!("{entry}\t{cover}") });
    entries.truncate(12);
    entries
}

// Names the files the ring writes and the watermark's %game%, and puts the game on top
// of "Recently played".
fn changed(game: Game, cx: &mut App) {
    replay::set_game(&game.name, cx);
    stamp::set_game(&game.name);
    if game.name.is_empty() {
        return;
    }
    let entries = remember(settings::get(cx).recent_games(), jiff::Timestamp::now().as_second(), &game, &art_dir());
    settings::update(cx, |s| s.set_recent_games(entries));
    fill_covers(cx);
}

/// GameArt::dir: <app local data>/game-art.
pub fn art_dir() -> PathBuf {
    unisic_log::paths::local_data_dir().unwrap_or_default().join("game-art")
}

/// At start: the helpers taken for games up to 0.8.10-test8 leave the list, and the
/// pictures are looked for 3 s in.
pub fn init(cx: &mut App) {
    let mut entries = settings::get(cx).recent_games();
    let before = entries.len();
    entries.retain(|e| !unisic_record::game::not_a_game(e.split('\t').nth(1).unwrap_or("")));
    if entries.len() != before {
        settings::update(cx, |s| s.set_recent_games(entries));
    }
    let asked_with = (settings::text(cx, "steamGridDbKey"), settings::flag(cx, "gameArtWikipedia"));
    games(cx).update(cx, |g, _| g.asked_with = Some(asked_with));
    cx.spawn(async |cx| {
        cx.background_executor().timer(Duration::from_secs(3)).await;
        cx.update(fill_covers);
    })
    .detach();
}

/// A settings change: a new key or the Wikipedia switch looks again, once the key being
/// typed rests 1.5 s.
pub fn art_settings_changed(cx: &mut App) {
    let now = (settings::text(cx, "steamGridDbKey"), settings::flag(cx, "gameArtWikipedia"));
    let games = games(cx);
    if games.read(cx).asked_with.as_ref().is_none_or(|was| *was == now) {
        return;
    }
    let rest = cx.spawn(async |cx| {
        cx.background_executor().timer(Duration::from_millis(1500)).await;
        cx.update(fill_covers);
    });
    games.update(cx, |g, _| (g.asked_with, g.rest) = (Some(now), Some(rest)));
}

/// fillGameCovers: pictures for the entries that could get a better one. The launchers'
/// files and the desktop entries are read off the UI thread, then each game walks the
/// chain one at a time: SteamGridDB first when the user entered a key, then the
/// launcher's art, Wikipedia when switched on, the game's icon.
pub fn fill_covers(cx: &mut App) {
    let games = games(cx);
    if games.read(cx).covering {
        games.update(cx, |g, _| g.again = true);
        return;
    }
    let (dir, key, wiki) = (art_dir(), settings::text(cx, "steamGridDbKey"), settings::flag(cx, "gameArtWikipedia"));
    let floor = if key.trim().is_empty() { 1 } else { 0 };
    let wanted: Vec<(String, String)> = settings::get(cx)
        .recent_games()
        .iter()
        .map(|e| {
            let mut f = e.split('\t').skip(1);
            (f.next().unwrap_or("").to_string(), f.next().unwrap_or("").to_string())
        })
        .filter(|(_, cover)| art::cover_rank(cover, &dir) > floor)
        .collect();
    if wanted.is_empty() {
        return;
    }
    let found = games.update(cx, |g, _| {
        g.covering = true;
        g.art.clone()
    });
    cx.spawn(async move |cx| {
        let names: Vec<String> = wanted.iter().map(|(n, _)| n.clone()).collect();
        let local = cx
            .background_spawn(async move {
                let apps = art::app_dirs();
                names.iter().map(|n| (art::launcher_cover(n), art::desktop_icon(n, &apps))).collect::<Vec<_>>()
            })
            .await;
        for ((name, current), (launcher, icon)) in wanted.into_iter().zip(local) {
            let (found, dir, key, asked) = (found.clone(), dir.clone(), key.clone(), name.clone());
            let picture = cx.background_spawn(async move { cover_for(&mut found.lock().unwrap(), &dir, &key, wiki, &asked, &current, &launcher, &icon) }).await;
            if let Some(picture) = picture {
                cx.update(|cx| set_cover(&name, &picture, cx));
            }
        }
        cx.update(|cx| {
            let again = games.update(cx, |g, _| {
                g.covering = false;
                std::mem::take(&mut g.again)
            });
            if again {
                fill_covers(cx);
            }
        });
    })
    .detach();
}

/// One game's walk down the chain; None leaves its picture as it is.
#[allow(clippy::too_many_arguments)]
fn cover_for(found: &mut GameArt, dir: &Path, key: &str, wiki: bool, name: &str, current: &str, launcher: &str, icon: &str) -> Option<PathBuf> {
    let get = |url: &str, headers: &[&str], limit| unisic_upload::get(url, headers, limit);
    match found.fetch(&get, dir, key, name) {
        Ok(Some(path)) => return Some(path),
        Ok(None) => {}
        Err(e) => eprintln!("unisic-gpui: SteamGridDB picture for {name} failed: {e}"),
    }
    if art::cover_rank(current, dir) <= 1 {
        return None;
    }
    if !launcher.is_empty() {
        return Some(launcher.into());
    }
    if wiki {
        match found.fetch_wikipedia(&get, dir, name) {
            Ok(Some(path)) => return Some(path),
            Ok(None) => {}
            Err(e) => eprintln!("unisic-gpui: Wikipedia picture for {name} failed: {e}"),
        }
    }
    if icon.is_empty() {
        return None;
    }
    if let Some(path) = art::cached(dir, name, "-icon") {
        return Some(path);
    }
    let path = dir.join(format!("{}-icon.png", art::name_key(name)));
    let png = art::icon_png(icon)?;
    std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, png)).ok()?;
    Some(path)
}

/// setGameCover: the entry named `name` takes `cover` when it beats the one it has.
fn with_cover(mut entries: Vec<String>, name: &str, cover: &str, art_dir: &Path) -> Option<Vec<String>> {
    let entry = entries.iter_mut().find(|e| e.split('\t').nth(1) == Some(name))?;
    if art::cover_rank(cover, art_dir) >= art::cover_rank(entry.split('\t').nth(2).unwrap_or(""), art_dir) {
        return None;
    }
    *entry = format!("{}\t{cover}", entry.split('\t').take(2).collect::<Vec<_>>().join("\t"));
    Some(entries)
}

fn set_cover(name: &str, cover: &Path, cx: &mut App) {
    if let Some(entries) = with_cover(settings::get(cx).recent_games(), name, &cover.to_string_lossy(), &art_dir()) {
        settings::update(cx, |s| s.set_recent_games(entries));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_that_comes_or_goes_decides_again_only_in_game_mode() {
        assert_eq!(decision("launch", true), decision("launch", false), "a stopped ring stays stopped");
        assert_ne!(decision("game", true), decision("game", false));
        assert_ne!(decision("launch", false), decision("game", false));
    }

    #[test]
    fn a_recording_covers_the_rings_status_and_gives_it_back() {
        let ring = Clipping { game: "Hades II".into(), steam_app: 1145350, icon: None, since: 1, store: None };
        assert_eq!(status(Some(5), Some(&ring)), Some(Status::Recording { since: 5 }));
        assert_eq!(status(Some(5), None), Some(Status::Recording { since: 5 }));
        assert_eq!(status(None, Some(&ring)), Some(Status::Clipping(ring)), "its clock goes on");
        assert_eq!(status(None, None), None);
    }

    #[test]
    fn a_game_goes_on_top_once_and_keeps_its_picture() {
        let dir = Path::new("/art");
        let game = |name: &str, cover: &str| Game { name: name.into(), pid: 1, cover: cover.into(), steam_app: 0 };
        let list = remember(vec!["5\tB".into(), "4\tA\t/a.jpg".into()], 9, &game("A", ""), dir);
        assert_eq!(list, ["9\tA\t/a.jpg", "5\tB"]);
        let list = remember(list, 10, &game("B", "/b.jpg"), dir);
        assert_eq!(list, ["10\tB\t/b.jpg", "9\tA\t/a.jpg"]);
        let many = (0..20).map(|i| format!("1\tG{i}")).collect();
        assert_eq!(remember(many, 2, &game("New", ""), dir).len(), 12);
        // gameCoverRank: SteamGridDB's picture beats Steam's art, Steam's beats an icon.
        let list = remember(vec!["4\tA\t/art/a.jpg".into(), "3\tC\t/art/c-icon.png".into()], 9, &game("A", "/steam/a.jpg"), dir);
        assert_eq!(list[0], "9\tA\t/art/a.jpg");
        assert_eq!(remember(list, 10, &game("C", "/steam/c.jpg"), dir)[0], "10\tC\t/steam/c.jpg");
    }

    #[test]
    fn a_picture_replaces_a_worse_one_only() {
        let dir = Path::new("/art");
        let list = vec!["5\tB\t/art/b-wiki.jpg".to_string(), "4\tA".into()];
        assert_eq!(with_cover(list.clone(), "B", "/art/b-icon.png", dir), None);
        assert_eq!(with_cover(list.clone(), "B", "/heroic/b", dir).unwrap()[0], "5\tB\t/heroic/b");
        assert_eq!(with_cover(list.clone(), "A", "/art/a-icon.png", dir).unwrap()[1], "4\tA\t/art/a-icon.png");
        assert_eq!(with_cover(list, "Z", "/art/z.jpg", dir), None);
    }
}
