// What happens to a capture once it exists, after AppContext::finishCapture in
// unisic/src/AppContext.cpp: the file name, the save, the clipboard. No UI here; the
// pipeline that calls these and the notification card live in page-capture.

pub mod options;
pub mod template;

pub use options::Options;
