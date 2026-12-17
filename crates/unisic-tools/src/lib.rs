//! What the capture overlay and the editor share: the tool catalog, the strip of options
//! the active tool shows with its colour popup, and the pointer and key handling that turns
//! them into marks.

pub mod color;
pub mod draw;
pub mod memory;
pub mod presets;
pub mod props;
pub mod script;
pub mod tools;

pub use draw::{Chrome, Drawing, Layer, Live, Over};

/// Held by the tests that touch the shared lists (recent colours, presets, stickers).
#[cfg(test)]
pub(crate) fn shared_lists() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}
pub use props::{Action, Bar, Variant, props};
pub use tools::{Chip, Context, Entry, Prop, TOOLS, Tool, Tools, editor_sequence, main_row, shapes};
