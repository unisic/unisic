// macOS: stills through the system's screencapture tool, the displays and windows
// through Core Graphics. Every rect is in points, the global space gpui and Core Graphics
// share (origin at the main display's top left); images come at the displays' pixels.
// Screen Recording permission is asked for by `screen_access` before each capture.

use crate::{CaptureError, Image, Monitor, Show, Target};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CFType, CGPoint, CGRect};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGEvent, CGGetActiveDisplayList,
    CGPreflightScreenCaptureAccess, CGRectMakeWithDictionaryRepresentation, CGRequestScreenCaptureAccess,
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowName, kCGWindowOwnerName,
    kCGWindowOwnerPID,
};
use std::{
    io,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
};

const BACKEND: &str = "screencapture";

/// Only KWin needs a desktop file.
pub fn ensure_desktop_file(_launcher: &std::path::Path, _replace: bool) -> io::Result<Option<PathBuf>> {
    Ok(None)
}

/// A scrolling capture's frames: one screencapture run each, about a fifth of a second.
pub struct Area;

impl Area {
    pub fn open() -> Result<Self, String> {
        Ok(Area)
    }

    pub fn grab(&self, rect: [i32; 4]) -> Result<Image, String> {
        shoot(&[region(rect)], false).and_then(one)
    }

    pub fn grab_with_cursor(&self, rect: [i32; 4]) -> Result<Image, String> {
        shoot(&[region(rect)], true).and_then(one)
    }
}

pub fn next_backend() -> (String, bool) {
    (BACKEND.into(), true)
}

pub fn capture(target: &Target, Show { cursor, own }: Show) -> Result<Image, CaptureError> {
    let fail = |why| CaptureError { tried: vec![(BACKEND, why)] };
    let displays = displays();
    match target {
        Target::FullScreen => {
            let monitors = grab_displays(&displays, cursor).map_err(fail)?;
            Ok(compose(&monitors))
        }
        Target::Screen(name) => {
            let at = displays.iter().position(|(id, _)| id.to_string() == *name).ok_or_else(|| fail(format!("no display named {name}")))?;
            shoot(&[display_arg(at)], cursor).and_then(one).map_err(fail)
        }
        Target::ActiveScreen => {
            let at = pointer_at(&displays).unwrap_or(0);
            shoot(&[display_arg(at)], cursor).and_then(one).map_err(fail)
        }
        Target::ActiveWindow => {
            let (rect, _) = front_window(own).ok_or_else(|| fail("no active window".into()))?;
            shoot(&[region(rect)], cursor).and_then(one).map_err(fail)
        }
    }
}

pub fn capture_monitors(Show { cursor, .. }: Show) -> Result<Vec<Monitor>, CaptureError> {
    grab_displays(&displays(), cursor).map_err(|why| CaptureError { tried: vec![(BACKEND, why)] })
}

/// The front window's frame; ours counts only with `own`.
pub fn active_window(own: bool) -> Option<[i32; 4]> {
    front_window(own).map(|(rect, _)| rect)
}

/// The frames of the other apps' windows on the screen, the front one first.
pub fn windows() -> Vec<[i32; 4]> {
    listed(false).into_iter().map(|(rect, _)| rect).collect()
}

/// The front window's title (empty without Screen Recording permission) and its
/// application's name.
pub fn focused_app(own: bool) -> Option<crate::Focused> {
    front_window(own).map(|(_, focused)| focused)
}

pub fn screen_layout() -> Vec<(String, [i32; 4], f32)> {
    displays().into_iter().map(|(id, rect)| (id.to_string(), rect, scale(id))).collect()
}

pub fn pointer_screen() -> Option<(String, [i32; 4], f32)> {
    let displays = displays();
    let (id, rect) = displays[pointer_at(&displays)?];
    Some((id.to_string(), rect, scale(id)))
}

/// Every active display, the main one first, as Core Graphics and screencapture's -D
/// count them.
fn displays() -> Vec<(CGDirectDisplayID, [i32; 4])> {
    let mut ids = [0 as CGDirectDisplayID; 16];
    let mut count = 0u32;
    // SAFETY: both out-pointers are locals sized as passed.
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) }.0 != 0 {
        return Vec::new();
    }
    ids[..count as usize].iter().map(|&id| (id, rect_of(CGDisplayBounds(id)))).collect()
}

fn rect_of(r: CGRect) -> [i32; 4] {
    [r.origin.x, r.origin.y, r.size.width, r.size.height].map(|v| v.round() as i32)
}

/// Pixels per point: the display mode's pixel width over its width in points.
fn scale(id: CGDirectDisplayID) -> f32 {
    let Some(mode) = CGDisplayCopyDisplayMode(id) else { return 1. };
    let (pixels, points) = (CGDisplayMode::pixel_width(Some(&mode)), CGDisplayMode::width(Some(&mode)));
    if points > 0 && pixels > 0 { pixels as f32 / points as f32 } else { 1. }
}

fn pointer_at(displays: &[(CGDirectDisplayID, [i32; 4])]) -> Option<usize> {
    let at: CGPoint = CGEvent::location(CGEvent::new(None).as_deref());
    let (x, y) = (at.x.floor() as i32, at.y.floor() as i32);
    displays.iter().position(|(_, r)| (r[0]..r[0] + r[2]).contains(&x) && (r[1]..r[1] + r[3]).contains(&y))
}

fn display_arg(at: usize) -> String {
    format!("-D{}", at + 1)
}

fn region([x, y, w, h]: [i32; 4]) -> String {
    format!("-R{x},{y},{w},{h}")
}

/// Each display in its own image, in the order `displays` gives them.
fn grab_displays(displays: &[(CGDirectDisplayID, [i32; 4])], cursor: bool) -> Result<Vec<Monitor>, String> {
    if displays.is_empty() {
        return Err("no display".into());
    }
    // One run writes one file per display when given as many names.
    let images = shoot_files(displays.len(), &[], cursor)?;
    Ok(displays.iter().zip(images).map(|(&(id, geometry), image)| Monitor { name: id.to_string(), geometry, image }).collect())
}

/// The whole desktop at the largest display scale, each display in its place.
fn compose(monitors: &[Monitor]) -> Image {
    let scale = monitors.iter().map(|m| m.image.width() as f32 / m.geometry[2].max(1) as f32).fold(1f32, f32::max);
    let left = monitors.iter().map(|m| m.geometry[0]).min().unwrap_or(0);
    let top = monitors.iter().map(|m| m.geometry[1]).min().unwrap_or(0);
    let right = monitors.iter().map(|m| m.geometry[0] + m.geometry[2]).max().unwrap_or(0);
    let bottom = monitors.iter().map(|m| m.geometry[1] + m.geometry[3]).max().unwrap_or(0);
    let px = |v: i32| (v as f32 * scale).round() as u32;
    let mut canvas = Image::new(px(right - left).max(1), px(bottom - top).max(1));
    for m in monitors {
        let (w, h) = (px(m.geometry[2]), px(m.geometry[3]));
        let (x, y) = (px(m.geometry[0] - left) as i64, px(m.geometry[1] - top) as i64);
        if m.image.dimensions() == (w, h) {
            image::imageops::replace(&mut canvas, &m.image, x, y);
        } else {
            let sized = image::imageops::resize(&m.image, w.max(1), h.max(1), image::imageops::FilterType::Triangle);
            image::imageops::replace(&mut canvas, &sized, x, y);
        }
    }
    canvas
}

fn one(mut images: Vec<Image>) -> Result<Image, String> {
    images.pop().ok_or_else(|| "screencapture wrote nothing".into())
}

/// Screen Recording granted, or the system's prompt shown (the first time) and an error
/// saying where to allow it. screencapture and ffmpeg fail without the grant, and macOS
/// asks only for an app that calls this itself.
pub fn screen_access() -> Result<(), String> {
    if CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() {
        Ok(())
    } else {
        Err(unisic_i18n::tr("Unisic may not record the screen: allow it under System Settings > Privacy & Security > Screen Recording").into())
    }
}

fn shoot(args: &[String], cursor: bool) -> Result<Vec<Image>, String> {
    shoot_files(1, args, cursor)
}

/// Runs `screencapture -x` (no shutter sound) into `files` new TIFFs in the temp folder and
/// reads them back, removing them either way. TIFF, as it is not compressed: a 2560x1440
/// screen takes 70 ms to write and 3 ms to read, PNG 260 ms and 40 ms.
fn shoot_files(files: usize, args: &[String], cursor: bool) -> Result<Vec<Image>, String> {
    static RUN: AtomicU32 = AtomicU32::new(0);
    screen_access()?;
    let run = RUN.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let paths: Vec<PathBuf> = (0..files).map(|i| dir.join(format!("unisic-{}-{run}-{i}.tiff", std::process::id()))).collect();
    let mut command = Command::new("/usr/sbin/screencapture");
    command.args(["-x", "-ttiff"]).args(args);
    if cursor {
        command.arg("-C");
    }
    let status = command.args(&paths).status();
    let images: Result<Vec<Image>, String> = paths
        .iter()
        .map(|path| image::open(path).map(|i| i.into_rgba8()).map_err(|e| format!("{}: {e}", path.display())))
        .collect();
    for path in &paths {
        let _ = std::fs::remove_file(path);
    }
    match status {
        Ok(s) if s.success() => images.map_err(|e| {
            // No file and a clean exit is what a denied Screen Recording permission looks like.
            format!("{e}; is Unisic allowed under System Settings > Privacy & Security > Screen Recording?")
        }),
        Ok(s) => Err(format!("screencapture exited with {s}")),
        Err(e) => Err(format!("screencapture: {e}")),
    }
}

/// The frontmost normal window (layer 0), ours only with `own`, as its frame and names.
/// Core Graphics lists on-screen windows front to back.
fn front_window(own: bool) -> Option<([i32; 4], crate::Focused)> {
    listed(own).into_iter().next()
}

/// The windows on the screen, the front one first, with their titles; ours only with `own`.
fn listed(own: bool) -> Vec<([i32; 4], crate::Focused)> {
    let mut found = Vec::new();
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements, kCGNullWindowID) else {
        return found;
    };
    // SAFETY: the list holds one dictionary of CFString keys per window.
    let list: &CFArray<CFDictionary<CFString, CFType>> = unsafe { list.cast_unchecked() };
    let ours = std::process::id() as i64;
    let number = |window: &CFDictionary<CFString, CFType>, key: &CFString| {
        window.get(key).and_then(|v| v.downcast::<CFNumber>().ok()).and_then(|n| n.as_i64())
    };
    let text = |window: &CFDictionary<CFString, CFType>, key: &CFString| {
        window.get(key).and_then(|v| v.downcast::<CFString>().ok()).map(|s| s.to_string()).unwrap_or_default()
    };
    for window in list.iter() {
        // SAFETY: the keys are Core Graphics' own constants.
        let (layer, pid, bounds, name, owner) = unsafe { (kCGWindowLayer, kCGWindowOwnerPID, kCGWindowBounds, kCGWindowName, kCGWindowOwnerName) };
        if number(&window, layer) != Some(0) || (!own && number(&window, pid) == Some(ours)) {
            continue;
        }
        let Some(frame) = window.get(bounds).and_then(|v| v.downcast::<CFDictionary>().ok()) else { continue };
        let mut rect = CGRect::default();
        // SAFETY: a bounds entry is a CGRect dictionary; rect is a local.
        if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(&frame), &mut rect) } || rect.size.width < 2. || rect.size.height < 2. {
            continue;
        }
        found.push((rect_of(rect), crate::Focused { title: text(&window, name), process: text(&window, owner) }));
    }
    found
}
