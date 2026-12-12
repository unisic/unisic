//! The game being played, for instant replay's "while a game is running" mode, the names
//! of clips and sessions, %game% in the watermark and "Recently played".
//! AppContext::updateGameDetector, onGameChanged and applyInstantReplayAuto.
//!
//! shortcut: a game's picture is Steam's own art on disk only. The original also looks in
//! Heroic and Lutris, renders the desktop entry's icon, and (with the user's key or switch)
//! asks SteamGridDB and Wikipedia; add those with the card that shows the picture.

use crate::{replay, stamp};
use gpui::{App, AppContext, Entity, Global, Task};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use unisic_kit::settings;
use unisic_record::game::{Detector, Game};

#[derive(Default)]
pub struct Games {
    game: Option<Game>,
    /// The look every 5 s; only while the mode is "game" or a ring runs.
    looking: Option<Task<()>>,
    /// The mode and whether a game ran when the automatic start was last decided.
    decided: (String, bool),
}

struct Handle(Entity<Games>);

impl Global for Handle {}

fn games(cx: &mut App) -> Entity<Games> {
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
    let decided = (mode, games.read(cx).game.is_some());
    if games.read(cx).decided == decided {
        return;
    }
    games.update(cx, |g, _| g.decided = decided);
    if auto_wanted(cx) {
        replay::start_auto(cx);
    } else {
        replay::stop_auto(cx);
    }
}

fn set(found: Option<Game>, cx: &mut App) {
    let games = games(cx);
    let was = games.read(cx).game.clone();
    if was == found {
        return;
    }
    let (renamed, toggled) = (was.as_ref().map(|g| &g.name) != found.as_ref().map(|g| &g.name), was.is_some() != found.is_some());
    games.update(cx, |g, _| g.game = found.clone());
    if renamed {
        changed(found.unwrap_or_default(), cx);
    }
    if toggled {
        update(cx);
    }
}

/// An entry of Settings::recentGames is "<epoch seconds>\t<name>[\t<cover path>]".
fn remember(mut entries: Vec<String>, now: i64, game: &Game) -> Vec<String> {
    let mut cover = game.cover.clone();
    entries.retain(|entry| {
        let mut fields = entry.split('\t').skip(1);
        if fields.next() != Some(&game.name) {
            return true;
        }
        // An older picture is kept when this detector found none (a game seen through
        // Steam once, by GameMode now).
        if cover.is_empty() {
            cover = fields.next().unwrap_or("").to_string();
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
    let entries = remember(settings::get(cx).recent_games(), jiff::Timestamp::now().as_second(), &game);
    settings::update(cx, |s| s.set_recent_games(entries));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_goes_on_top_once_and_keeps_its_picture() {
        let game = |name: &str, cover: &str| Game { name: name.into(), pid: 1, cover: cover.into() };
        let list = remember(vec!["5\tB".into(), "4\tA\t/a.jpg".into()], 9, &game("A", ""));
        assert_eq!(list, ["9\tA\t/a.jpg", "5\tB"]);
        let list = remember(list, 10, &game("B", "/b.jpg"));
        assert_eq!(list, ["10\tB\t/b.jpg", "9\tA\t/a.jpg"]);
        let many = (0..20).map(|i| format!("1\tG{i}")).collect();
        assert_eq!(remember(many, 2, &game("New", "")).len(), 12);
    }
}
