// The updater: UpdateChecker and StagedUpdate of the original. The feed is the GitHub
// releases of unisic/unisic, where only a release with a file of this port counts
// (feed.rs). An AppImage is replaced in place, any other install outside /usr gets the
// new version staged under this port's own data folder and started by the bootstrap
// (stage.rs), a package under /usr runs install.sh in a terminal (installer.rs).

pub mod feed;
mod fetch;
pub mod installer;
pub mod stage;
mod state;
pub mod version;

pub use fetch::get;
pub use state::*;

use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A dev tree never swaps or stages itself: a newer public release would take over
/// every local run. It also shares its data folder with a release install.
pub const DEV: bool = cfg!(debug_assertions);

/// `name` on PATH, or `name` itself when it is a path ($TERMINAL may be one).
pub(crate) fn find_program(name: &str) -> Option<PathBuf> {
    find_in(&std::env::var_os("PATH").unwrap_or_default(), name)
}

pub(crate) fn find_in(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if Path::new(name).components().count() > 1 {
        return Some(PathBuf::from(name)).filter(|p| stage::executable(p));
    }
    std::env::split_paths(path).map(|dir| dir.join(name)).find(|p| stage::executable(p))
}
