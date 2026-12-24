// org.gnome.Shell.Screenshot, after unisic/src/capture/GnomeScreenshot.cpp, and
// Cinnamon's org.cinnamon.Screenshot, its fork. The shell writes a PNG to a path we name,
// which we read and remove. GNOME 41+ serves it only to its own tools, so there it comes
// after the portal; niri and Cinnamon serve anyone (niri only the whole desktop: niri.rs).

use crate::{Image, Target};
use std::{
    ffi::OsString,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};
use zbus::blocking::Connection;

pub fn capture(bus: &Connection, target: &Target, cursor: bool) -> Result<Image, String> {
    let (dest, obj, iface) =
        (Some("org.gnome.Shell.Screenshot"), "/org/gnome/Shell/Screenshot", Some("org.gnome.Shell.Screenshot"));
    // (include_cursor, flash, filename) and (include_frame, include_cursor, flash, filename).
    shot("GNOME Shell", target, |file| match target {
        Target::ActiveWindow => bus.call_method(dest, obj, iface, "ScreenshotWindow", &(true, cursor, false, file)),
        _ => bus.call_method(dest, obj, iface, "Screenshot", &(cursor, false, file)),
    })
}

pub fn capture_cinnamon(bus: &Connection, target: &Target, cursor: bool) -> Result<Image, String> {
    let (dest, obj, iface) = (Some("org.cinnamon.Screenshot"), "/org/cinnamon/Screenshot", Some("org.cinnamon.Screenshot"));
    // (include_cursor, filename, copy_to_clipboard) and (include_shadow, include_cursor,
    // filename, copy_to_clipboard). The frame comes with the window, as from KWin.
    shot("Cinnamon", target, |file| match target {
        Target::ActiveWindow => bus.call_method(dest, obj, iface, "ScreenshotWindow", &(false, cursor, file, false)),
        _ => bus.call_method(dest, obj, iface, "Screenshot", &(cursor, file, false)),
    })
}

fn shot(shell: &str, target: &Target, call: impl FnOnce(&str) -> zbus::Result<zbus::Message>) -> Result<Image, String> {
    if let Target::Screen(name) = target {
        return Err(format!("cannot capture one screen ({name}), only all of them"));
    }
    let path = next_shot_path();
    let file = path.to_str().ok_or_else(|| format!("{} is not UTF-8", path.display()))?;
    let reply = call(file).and_then(|r| r.body().deserialize::<(bool, String)>()).map_err(|e| e.to_string());
    // The shell may write elsewhere and say so; that file is ours to remove too.
    let used = match &reply {
        Ok((_, used)) if !used.is_empty() => PathBuf::from(used),
        _ => path.clone(),
    };
    let image = match reply {
        Ok((true, _)) => image::open(&used).map(|i| i.to_rgba8()).map_err(|e| format!("{}: {e}", used.display())),
        Ok((false, _)) => Err(format!("{shell} reported failure")),
        Err(e) => Err(e),
    };
    let _ = fs::remove_file(&path);
    if used != path {
        let _ = fs::remove_file(&used);
    }
    image
}

pub(super) fn next_shot_path() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    shot_path(std::env::var_os("XDG_RUNTIME_DIR"), NEXT.fetch_add(1, Ordering::Relaxed))
}

// XDG_RUNTIME_DIR is 0700, so no other user can read the shot before it is removed.
fn shot_path(runtime_dir: Option<OsString>, n: u32) -> PathBuf {
    runtime_dir
        .filter(|dir| !dir.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("unisic-gpui-shot-{}-{n}.png", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shot_goes_to_the_runtime_dir_and_is_unique() {
        let a = shot_path(Some("/run/user/1000".into()), 0);
        assert!(a.starts_with("/run/user/1000"));
        assert_ne!(a, shot_path(Some("/run/user/1000".into()), 1));
        assert!(shot_path(Some("".into()), 0).starts_with(std::env::temp_dir()));
        assert!(shot_path(None, 0).starts_with(std::env::temp_dir()));
    }
}
