//! The previews of the server's files, kept on disk so a page opened again asks for none.

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
};
use unisic_upload::{Job, funic::Server};

/// Previews kept between runs, a few dozen KB each.
const KEPT: usize = 500;

fn dir() -> Option<PathBuf> {
    Some(unisic_log::paths::cache_dir()?.join("funic"))
}

pub fn hash(of: &str) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

/// `name` is one `Server` listed, so it is letters, digits and one dot.
fn path(server: &Server, name: &str) -> Option<PathBuf> {
    Some(dir()?.join(format!("{:016x}-{name}.webp", hash(&server.origin))))
}

/// The preview's file, asked from the server when it is not here yet. None when there is none.
pub fn get(server: &Server, name: &str, trashed: bool) -> Option<Arc<Path>> {
    let path = path(server, name)?;
    if !path.exists() {
        let bytes = server.preview(name, trashed, &Job::default()).ok()??;
        // Whole or not at all: the grid may read it the moment it is there.
        let part = path.with_extension("part");
        let written = fs::create_dir_all(path.parent()?).and_then(|()| fs::write(&part, bytes)).and_then(|()| fs::rename(&part, &path));
        if let Err(e) = written {
            eprintln!("unisic: preview of {name}: {e}");
            return None;
        }
    }
    Some(path.into())
}

pub fn forget(server: &Server, names: &[String]) {
    for path in names.iter().filter_map(|n| path(server, n)) {
        let _ = fs::remove_file(path);
    }
}

/// Drops the oldest previews over `KEPT`.
pub fn prune() {
    let Some(files) = dir().and_then(|d| fs::read_dir(d).ok()) else { return };
    let mut files: Vec<_> = files.flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    files.sort();
    for (_, path) in files.iter().rev().skip(KEPT) {
        let _ = fs::remove_file(path);
    }
}
