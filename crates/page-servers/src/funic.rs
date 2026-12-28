//! The connected Funic servers, for whoever manages what was sent to them, and the one way
//! their files are deleted: with the links in History, and with Undo.

use gpui::{App, AppContext, Global};
use unisic_i18n::{arg, tr};
use unisic_kit::feedback::{show_toast, show_undo};
use unisic_upload::{
    Job, Uploads,
    funic::{Deleted, Fail, Server, file_of},
};

#[derive(Default)]
struct Connected(Vec<Server>);

impl Global for Connected {}

/// Takes the connected servers from the store: at startup, and after each write to it.
pub fn refresh(uploads: &Uploads, cx: &mut App) {
    let mut found: Vec<Server> = Vec::new();
    for server in uploads.destinations.iter().filter_map(Server::of) {
        if !found.contains(&server) {
            found.push(server);
        }
    }
    if found != servers(cx) {
        cx.set_global(Connected(found));
        cx.refresh_windows();
    }
}

pub fn servers(cx: &App) -> &[Server] {
    cx.try_global::<Connected>().map_or(&[], |c| &c.0)
}

/// The connected server and the file behind an upload's deletion link.
// ponytail: with two accounts on one server the first is asked, and the server says so when
// the file is the other's; keep the account in History if anyone has two.
pub fn for_link(delete_url: &str, cx: &App) -> Option<(Server, String)> {
    let (origin, name) = file_of(delete_url)?;
    Some((servers(cx).iter().find(|s| s.origin == origin)?.clone(), name.into()))
}

/// Told that files of a server were deleted or came back, by the page that lists them.
type Changed = fn(&Server, &mut App);

struct Listing(Changed);

impl Global for Listing {}

pub fn on_change(changed: Changed, cx: &mut App) {
    cx.set_global(Listing(changed));
}

fn changed(server: &Server, cx: &mut App) {
    if let Some(Listing(changed)) = cx.try_global::<Listing>() {
        changed(server, cx);
    }
}

/// Deletes the file of one upload from its server.
pub fn delete_sent(server: Server, name: String, cx: &mut App) {
    let (from, file) = (server.clone(), name.clone());
    run(server, vec![name], move |job| from.delete_sent(&file, job), cx);
}

/// Deletes files the server just listed as this account's.
pub fn delete(server: Server, names: Vec<String>, cx: &mut App) {
    let (from, files) = (server.clone(), names.clone());
    run(server, names, move |job| from.delete(&files, job).map(|()| Deleted::Trashed), cx);
}

fn run(server: Server, names: Vec<String>, delete: impl FnOnce(&Job) -> Result<Deleted, Fail> + Send + 'static, cx: &mut App) {
    let links = links(&server, &names);
    let done = cx.background_spawn(async move {
        let what = delete(&Job::default())?;
        // The file is off the server either way: a history that cannot be written keeps a dead link.
        let before = unisic_history::Store::default_location().and_then(|h| h.unlink(&links)).unwrap_or_else(|e| {
            eprintln!("unisic: capture history: {e}");
            Vec::new()
        });
        Ok::<_, Fail>((what, before))
    });
    cx.spawn(async move |cx| {
        let done = done.await;
        cx.update(|cx| {
            match done {
                Ok((Deleted::Gone, _)) => show_toast(cx, tr("The file was no longer on the server"), false),
                Ok((Deleted::Trashed, before)) => {
                    let said = match names.len() {
                        1 => arg(tr("Moved to the trash on %1"), &[&server.host()]),
                        n => arg(tr("%1 files moved to the trash on %2"), &[&n, &server.host()]),
                    };
                    let server = server.clone();
                    show_undo(cx, said, move |cx| restore(server.clone(), names.clone(), before.clone(), cx));
                }
                Err(e) => show_toast(cx, e.text(), true),
            }
            changed(&server, cx);
        });
    })
    .detach();
}

/// Brings files back from the server's trash, and `before` back to History.
pub fn restore(server: Server, names: Vec<String>, before: Vec<unisic_history::Entry>, cx: &mut App) {
    let from = server.clone();
    let done = cx.background_spawn(async move {
        from.restore(&names, &Job::default())?;
        if let Err(e) = unisic_history::Store::default_location().and_then(|h| h.relink(&before)) {
            eprintln!("unisic: capture history: {e}");
        }
        Ok::<_, Fail>(())
    });
    cx.spawn(async move |cx| {
        let done = done.await;
        cx.update(|cx| {
            match done {
                Ok(()) => show_toast(cx, tr("Restored"), false),
                Err(e) => show_toast(cx, e.text(), true),
            }
            changed(&server, cx);
        });
    })
    .detach();
}

fn links(server: &Server, names: &[String]) -> Vec<String> {
    names.iter().map(|n| format!("{}/app?delete={n}", server.origin)).collect()
}
