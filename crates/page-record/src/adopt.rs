// Recordings copied into Unisic's folders by hand: looked for at start, when Clips or
// History opens and when a folder setting changes. The history file is written, and the
// pages follow it by themselves.

use crate::{replay, session};
use gpui::{App, AppContext, Global};
use std::{collections::HashSet, path::PathBuf, time::{Duration, Instant}};
use unisic_history::{Store, adopt};
use unisic_i18n::{arg, tr};

/// Pages are switched often; the disk is asked no more than this often.
const PAUSE: Duration = Duration::from_secs(30);
/// Posters per write of the list: pictures of at most 960 px wait in memory until then.
const BATCH: usize = 16;

#[derive(Default)]
struct Look {
    running: bool,
    again: bool,
    last: Option<(Instant, Vec<(PathBuf, bool)>)>,
    /// Asked for a poster once in this run, so a broken file is not tried at every look.
    tried: HashSet<PathBuf>,
}

impl Global for Look {}

/// Where recordings go; true for a folder that holds clips alone.
fn folders(cx: &App) -> Vec<(PathBuf, bool)> {
    let videos = [replay::first_folder(&["videoSaveDirectory"], cx), replay::first_folder(&["saveDirectory"], cx)];
    let videos: Vec<PathBuf> = videos.into_iter().flatten().collect();
    // The clips' folder first: a clip inside the videos' folder is still a clip.
    let clips = replay::clip_folder(cx).filter(|dir| !videos.iter().any(|v| v.starts_with(dir)));
    clips.map(|dir| (dir, true)).into_iter().chain(videos.into_iter().chain(replay::session_folder(cx)).map(|dir| (dir, false))).collect()
}

/// A changed folder is looked through at once; any other setting costs a comparison.
pub(crate) fn folders_changed(cx: &mut App) {
    if cx.try_global::<Look>().and_then(|l| l.last.as_ref()).is_some_and(|(_, seen)| *seen != folders(cx)) {
        look(cx);
    }
}

pub fn look(cx: &mut App) {
    let folders = folders(cx);
    let state = cx.default_global::<Look>();
    if state.running {
        state.again |= state.last.as_ref().is_some_and(|(_, seen)| *seen != folders);
        return;
    }
    if state.last.as_ref().is_some_and(|(at, seen)| at.elapsed() < PAUSE && *seen == folders) {
        return;
    }
    (state.running, state.last) = (true, Some((Instant::now(), folders.clone())));
    cx.spawn(async move |cx| {
        let found = cx
            .background_spawn(async move { Store::default_location()?.adopt(adopt::find(&folders, &adopt::shared_folders())) })
            .await;
        match found {
            Ok((new, taken)) if taken > 0 => cx.update(|cx| {
                let text = if new == taken {
                    arg(tr("Recordings found in your folders and added to History: %1"), &[&taken])
                } else {
                    arg(tr("History is full. Recordings added from your folders: %1 of %2"), &[&taken, &new])
                };
                unisic_kit::feedback::show_toast(cx, text, false);
            }),
            Ok(_) => {}
            Err(e) => eprintln!("unisic-gpui: capture history: {e}"),
        }
        // One ffmpeg at a time, a frame each.
        let mut tried = cx.update(|cx| std::mem::take(&mut cx.default_global::<Look>().tried));
        if tried.len() > unisic_history::LIMIT {
            tried.clear();
        }
        loop {
            let waiting = cx.background_spawn(async { Store::default_location()?.without_poster() }).await.unwrap_or_default();
            let batch: Vec<PathBuf> = waiting.into_iter().filter(|f| !tried.contains(f)).take(BATCH).collect();
            if batch.is_empty() {
                break;
            }
            let mut posters = Vec::new();
            for file in batch {
                // A recording or the ring needs the processor more.
                let busy = cx.update(|cx| session::status(cx).is_some() || replay::replay(cx).read(cx).active());
                if busy {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                }
                tried.insert(file.clone());
                let poster = cx.background_spawn({
                    let file = file.clone();
                    async move { unisic_record::poster(&file, 0.) }
                });
                posters.extend(poster.await.map(|p| (file, p)));
            }
            if let Err(e) = cx.background_spawn(async move { Store::default_location()?.set_posters(&posters) }).await {
                eprintln!("unisic-gpui: capture history: {e}");
                break;
            }
        }
        cx.update(|cx| {
            let state = cx.default_global::<Look>();
            (state.running, state.tried) = (false, tried);
            if std::mem::take(&mut state.again) {
                look(cx);
            }
        });
    })
    .detach();
}
