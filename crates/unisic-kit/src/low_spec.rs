//! The mode for weaker computers (`lowSpecMode`): whether this computer needs it, and what
//! it holds a setting to while it is on. The stored settings stay as the user left them.
use crate::settings;
use gpui::App;
use std::{sync::OnceLock, thread::available_parallelism};
use unisic_i18n::{arg, tr, trc};

/// The row of its switch, in the settings and in the welcome tour.
pub const LABEL: &str = "Mode for weaker computers";
pub const HELP: &str = "Uses less of the processor and the disk: lighter recording, no glass and no animations.";

/// Four threads are two cores with two each, or a small laptop's four. A computer sold with
/// 8 GB shows a little less, and one with 6 GB or 8 GB shared with the graphics falls under 7.
fn weak(threads: usize, memory_mib: Option<u64>) -> bool {
    threads <= 4 || memory_mib.is_some_and(|mib| mib < 7 * 1024)
}

/// Processor threads and memory in MiB; they do not change while the app runs.
fn computer() -> (usize, Option<u64>) {
    static COMPUTER: OnceLock<(usize, Option<u64>)> = OnceLock::new();
    // Threads the system will not name count as plenty: the mode is not pushed on a guess.
    *COMPUTER.get_or_init(|| (available_parallelism().map_or(usize::MAX, |n| n.get()), memory_mib()))
}

#[cfg(target_os = "linux")]
fn memory_mib() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    line.split_whitespace().next()?.parse::<u64>().ok().map(|kib| kib / 1024)
}

#[cfg(windows)]
fn memory_mib() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: a valid MEMORYSTATUSEX with dwLength set, as the call requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys / (1024 * 1024))
}

#[cfg(target_os = "macos")]
fn memory_mib() -> Option<u64> {
    use objc2::{class, msg_send, runtime::AnyObject};
    // SAFETY: processInfo is a shared object that is never freed, and physicalMemory an
    // unsigned long long.
    let bytes: u64 = unsafe {
        let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
        msg_send![info, physicalMemory]
    };
    Some(bytes / (1024 * 1024))
}

/// Whether the mode is worth turning on here, and by what, for the row of its switch.
pub fn verdict() -> String {
    let (threads, memory) = computer();
    let text = if weak(threads, memory) {
        tr("Recommended for this computer (processor threads: %1, memory: %2 GB).")
    } else {
        tr("Not needed on this computer (processor threads: %1, memory: %2 GB).")
    };
    let known = |n: Option<u64>| n.map_or("?".into(), |n| n.to_string());
    arg(text, &[&known((threads < usize::MAX).then_some(threads as u64)), &known(memory.map(|mib| (mib + 512) / 1024))])
}

/// The number setting `name` as the work uses it: held down while the mode is on.
pub fn effective(cx: &App, name: &str) -> i32 {
    let v = settings::int(cx, name);
    match name {
        _ if !settings::flag(cx, "lowSpecMode") => v,
        "videoFps" | "gifFps" => v.min(30),
        "gifQuality" => v.min(1),
        _ => v,
    }
}

/// The line under a control whose setting the mode holds lower than the user chose.
pub fn limited(cx: &App, name: &str) -> Option<String> {
    let v = effective(cx, name);
    let shown = if name == "gifQuality" { trc("RecordPage", "Balanced").into() } else { format!("{v} FPS") };
    (v != settings::int(cx, name)).then(|| arg(tr("Limited to %1 by the mode for weaker computers."), &[&shown]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_threads_or_little_memory_is_a_weak_computer() {
        assert!(weak(4, Some(32 * 1024)) && !weak(5, Some(32 * 1024)));
        assert!(weak(16, Some(7 * 1024 - 1)) && !weak(16, Some(7 * 1024)));
        // Unknown memory decides nothing.
        assert!(!weak(16, None) && weak(2, None));
    }

    #[test]
    fn this_computer_has_threads_and_memory() {
        let (threads, memory) = computer();
        assert!(threads > 0 && memory.is_some_and(|mib| mib > 256), "{threads} {memory:?}");
        assert!(!verdict().contains('%') && !verdict().contains('?'), "{}", verdict());
    }

    #[gpui::test]
    fn the_mode_holds_settings_down_and_gives_them_back(cx: &mut gpui::TestAppContext) {
        let file = std::env::temp_dir().join(format!("unisic-low-spec-{}.conf", std::process::id()));
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(&file));
            settings::update(cx, |s| s.set_video_fps(60) | s.set_gif_fps(50) | s.set_gif_quality(2));
            assert_eq!((effective(cx, "videoFps"), effective(cx, "gifQuality"), limited(cx, "videoFps")), (60, 2, None));
            settings::set(cx, "lowSpecMode", true);
            assert_eq!((effective(cx, "videoFps"), effective(cx, "gifFps"), effective(cx, "gifQuality")), (30, 30, 1));
            assert_eq!(limited(cx, "videoFps").unwrap(), "Limited to 30 FPS by the mode for weaker computers.");
            assert!(cx.reduce_motion());
            // Lower than the limit is the user's own choice.
            settings::set(cx, "videoFps", 15);
            assert_eq!((effective(cx, "videoFps"), limited(cx, "videoFps")), (15, None));
            settings::set(cx, "lowSpecMode", false);
            assert_eq!(effective(cx, "gifQuality"), 2);
            assert!(!cx.reduce_motion());
        });
        let _ = std::fs::remove_file(file);
    }
}
