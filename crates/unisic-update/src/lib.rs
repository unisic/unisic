// The updater: UpdateChecker and StagedUpdate of the original. The feed is the GitHub
// releases of unisic/unisic, where only a release with a file of this port counts, or
// on the test channel the signed list of test builds (feed.rs). An AppImage is replaced
// in place and a macOS bundle swapped for the new one; any other install, a package
// under /usr too, gets the new version staged under this port's own data folder and
// started by the installed binary (stage.rs), with no root asked.

pub mod feed;
mod fetch;
pub mod stage;
mod state;
pub mod version;

pub use fetch::get;
pub use state::*;

use std::path::PathBuf;

/// What this copy compares a feed with; a test build's carries its stamp.
pub use unisic_log::{DATED, VERSION};

/// A dev tree never swaps or stages itself: a newer public release would take over
/// every local run. It also shares its data folder with a release install.
pub const DEV: bool = cfg!(debug_assertions);

/// `name` on PATH.
pub(crate) fn find_program(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|dir| dir.join(name)).find(|p| stage::executable(p))
}
