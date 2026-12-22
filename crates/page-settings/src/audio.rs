// What there is to record from: the microphones for "Microphone input" and the
// applications playing audio for "Application audio only". On Linux read out of pw-dump
// (unisic/src/record/PwDump.cpp), on Windows from the recorder's WASAPI lists
// (unisic/src/record/AudioCapture_win.cpp).

use unisic_i18n::tr;
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// An application with audio streams open, as the picker shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// The stable key a selection is stored by.
    pub id: String,
    pub label: String,
    pub streams: usize,
}

thread_local! {
    // The rows ask on every paint; one entry per tool named in this crate.
    static FOUND: RefCell<BTreeMap<&'static str, bool>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn on_path(tool: &'static str) -> bool {
    cfg!(target_os = "linux")
        && FOUND.with_borrow_mut(|found| {
            *found.entry(tool).or_insert_with(|| std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(tool).is_file())))
        })
}

/// The next question looks at PATH again.
pub(crate) fn forget_tools() {
    FOUND.with_borrow_mut(BTreeMap::clear);
}

/// Whether the microphones can be listed here.
pub fn input_list_available() -> bool {
    cfg!(any(windows, target_os = "macos")) || on_path("pw-dump")
}

/// Whether single applications can be listed and recorded here.
pub fn application_list_available() -> bool {
    #[cfg(windows)]
    return unisic_record::audio::app_list_available();
    #[cfg(target_os = "macos")]
    return false;
    #[cfg(not(any(windows, target_os = "macos")))]
    return on_path("pw-record") && on_path("pw-dump");
}

/// Why the applications cannot be listed here, in the picker's words.
pub fn application_list_missing() -> &'static str {
    match () {
        _ if cfg!(windows) => tr("Requires Windows 10 version 2004 or later."),
        _ if cfg!(target_os = "macos") => tr("Not available on macOS."),
        _ => tr("Requires the pw-dump and pw-record helpers."),
    }
}

/// The microphones, as (id, label). Blocks: call it off the main thread.
pub fn microphones() -> Vec<(String, String)> {
    #[cfg(any(windows, target_os = "macos"))]
    return unisic_record::audio::microphones();
    #[cfg(not(any(windows, target_os = "macos")))]
    return input_devices(&nodes());
}

/// The applications playing audio now. Blocks: call it off the main thread.
pub fn playing() -> Vec<App> {
    #[cfg(windows)]
    return unisic_record::audio::playing().into_iter().map(|e| App { id: e.id, label: e.label, streams: e.streams as usize }).collect();
    #[cfg(not(windows))]
    return applications(&nodes());
}

/// pw-dump's node list, empty when it is missing, fails or takes over 2.5 s (a cold or
/// heavy graph). Blocks: call it off the main thread.
#[cfg_attr(windows, allow(dead_code))]
pub fn nodes() -> Value {
    let Ok(mut child) = Command::new("pw-dump").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return Value::Null;
    };
    let Some(mut out) = child.stdout.take() else { return Value::Null };
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        out.read_to_end(&mut bytes).map(|_| bytes)
    });
    let started = Instant::now();
    while !reader.is_finished() {
        if started.elapsed() > Duration::from_millis(2500) {
            let _ = child.kill();
            let _ = child.wait();
            return Value::Null;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.wait();
    reader.join().ok().and_then(Result::ok).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or(Value::Null)
}

#[cfg_attr(windows, allow(dead_code))]
fn props(nodes: &Value) -> impl Iterator<Item = &Value> {
    nodes
        .as_array()
        .into_iter()
        .flatten()
        .filter(|node| node["type"] == "PipeWire:Interface:Node")
        .map(|node| &node["info"]["props"])
}

#[cfg_attr(windows, allow(dead_code))]
fn first_of<'a>(props: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().filter_map(|k| props[*k].as_str()).find(|v| !v.is_empty()).unwrap_or("")
}

/// The applications playing audio, one entry each however many streams they have open.
#[cfg_attr(windows, allow(dead_code))]
pub fn applications(nodes: &Value) -> Vec<App> {
    let mut out: Vec<App> = Vec::new();
    for p in props(nodes).filter(|p| p["media.class"] == "Stream/Output/Audio") {
        let id = first_of(p, &["application.process.binary", "application.name", "node.name"]);
        // A stream with no serial cannot be recorded from.
        let serial = &p["object.serial"];
        if id.is_empty() || serial.is_null() || serial.as_str() == Some("") {
            continue;
        }
        match out.iter_mut().find(|a| a.id == id) {
            Some(app) => app.streams += 1,
            None => out.push(App { id: id.to_owned(), label: first_of(p, &["application.name", "node.description", "node.name"]).to_owned(), streams: 1 }),
        }
    }
    out
}

/// Real microphones and virtual sources (a processed EasyEffects one), as (id, label).
/// The id is node.name: the source's pulse name, and it survives a reboot.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
pub fn input_devices(nodes: &Value) -> Vec<(String, String)> {
    props(nodes)
        .filter(|p| p["media.class"] == "Audio/Source" || p["media.class"] == "Audio/Source/Virtual")
        .filter_map(|p| {
            let id = p["node.name"].as_str().filter(|id| !id.is_empty())?;
            let label = first_of(p, &["node.description", "node.nick"]);
            Some((id.to_owned(), if label.is_empty() { id } else { label }.to_owned()))
        })
        .collect()
}

/// UAppAudioPicker.merge: the applications seen so far with the live ones folded in. One
/// that stopped playing stays, with no streams, so its chip does not jump away.
pub fn merge(seen: &mut Vec<App>, live: Vec<App>) {
    for app in seen.iter_mut() {
        match live.iter().find(|l| l.id == app.id) {
            Some(l) => *app = l.clone(),
            None => app.streams = 0,
        }
    }
    for app in live {
        if !seen.iter().any(|s| s.id == app.id) {
            seen.push(app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump() -> Value {
        serde_json::json!([
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.name": "alsa_input.usb", "node.description": "USB Mic"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source/Virtual", "node.name": "easyeffects_source", "node.nick": "Processed"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.name": "bare"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Source", "node.description": "No name"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "speakers"}}},
            {"type": "PipeWire:Interface:Port", "info": {"props": {"media.class": "Audio/Source", "node.name": "a port"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "object.serial": 71, "application.process.binary": "firefox", "application.name": "Firefox"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "object.serial": 72, "application.process.binary": "firefox", "application.name": "Firefox"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "object.serial": 80, "node.name": "mpv"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "application.name": "No serial"}}},
            {"type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Input/Audio", "object.serial": 90, "application.name": "Recorder"}}}
        ])
    }

    #[test]
    fn microphones_and_applications_come_out_of_a_dump() {
        let mics = input_devices(&dump());
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(mics, [pair("alsa_input.usb", "USB Mic"), pair("easyeffects_source", "Processed"), pair("bare", "bare")]);
        let app = |id: &str, label: &str, streams| App { id: id.into(), label: label.into(), streams };
        assert_eq!(applications(&dump()), [app("firefox", "Firefox", 2), app("mpv", "mpv", 1)]);
        assert!(input_devices(&Value::Null).is_empty() && applications(&serde_json::json!({"not": "a list"})).is_empty());

        // One that stopped keeps its place with no streams; a new one goes last.
        let mut seen = vec![app("vlc", "VLC", 1), app("firefox", "Firefox", 1)];
        merge(&mut seen, applications(&dump()));
        assert_eq!(seen, [app("vlc", "VLC", 0), app("firefox", "Firefox", 2), app("mpv", "mpv", 1)]);
    }
}
