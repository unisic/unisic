//! What the capture overlay and the editor share: the tool catalog, the strip of options
//! the active tool shows, and the pointer and key handling that turns them into marks.

pub mod draw;
pub mod props;
pub mod tools;

pub use draw::{Drawing, Layer};
pub use props::{Action, props};
pub use tools::{Chip, TOOLS, Tool, Tools, main_row, shapes};
