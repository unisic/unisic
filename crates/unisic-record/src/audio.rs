// The audio of a video recording, after GifRecorder::beginEncoding and PwDump.cpp: ffmpeg
// reads the system output (the monitor of every output device) and the microphone itself
// through its pulse input, and applications come through a FIFO per slot that app_tracks
// fills from pw-record. Nothing here links PipeWire; the helpers are programs found on PATH.

use serde_json::Value;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use unisic_i18n::tr;

/// Seconds of sound kept per track while ffmpeg does not read: it holds the sound back when the
/// picture stops, as it does while a game switches the display mode. Under 4 MB a track, and
/// only during the stall.
pub(crate) const STALL_SECONDS: usize = 10;

/// What to record beside the picture. All off is a silent recording.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub system: bool,
    pub microphone: bool,
    /// The microphone's node.name; empty is the system default input.
    pub mic_source: String,
    /// Applications by `AppStream::app`, resolved to live streams when the recording starts.
    pub apps: Vec<String>,
    /// Each source on its own named track, behind a first track with the full mix; with the
    /// system sound, every application that plays is a source of its own.
    pub separate_tracks: bool,
    /// Percent, up to 400; None keeps the source as captured.
    pub system_volume: Option<u32>,
    pub mic_volume: Option<u32>,
}

impl Audio {
    pub fn any(&self) -> bool {
        self.system || self.microphone || !self.apps.is_empty()
    }
}

/// One playback stream (media.class Stream/Output/Audio).
#[derive(Clone, Debug, PartialEq)]
pub struct AppStream {
    /// object.serial, what pw-record --target takes.
    pub serial: String,
    /// The key a selection is stored by: the binary survives a restart, a serial does not.
    pub app: String,
    pub label: String,
    pub icon: String,
}

/// One chip of the picker: an application, however many streams it has open.
#[derive(Clone, Debug, PartialEq)]
pub struct AppEntry {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub streams: u32,
}

#[cfg(not(windows))]
fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Whether `applications` can list anything and a recording can capture it.
pub fn app_list_available() -> bool {
    #[cfg(windows)]
    return crate::win::audio::process_loopback_supported();
    #[cfg(not(windows))]
    return cfg!(target_os = "linux") && on_path("pw-record") && on_path("pw-dump");
}

/// The picker's model: the applications with audio open now. Blocking: call it off the
/// UI thread.
pub fn playing() -> Vec<AppEntry> {
    #[cfg(windows)]
    return crate::win::audio::applications();
    #[cfg(not(windows))]
    return applications(&app_streams(&nodes()));
}

/// The microphones AVFoundation lists, as (name, name): ffmpeg's input takes the name.
#[cfg(target_os = "macos")]
pub fn microphones() -> Vec<(String, String)> {
    listing().map(|l| audio_devices(&l)).unwrap_or_default().into_iter().map(|name| (name.clone(), name)).collect()
}

/// What `ffmpeg -f avfoundation -list_devices true` prints, on stderr.
#[cfg(target_os = "macos")]
fn listing() -> Result<String, String> {
    let out = Command::new(crate::ffmpeg::find()?)
        .args(["-hide_banner", "-f", "avfoundation", "-list_devices", "true", "-i", ""])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stderr).into_owned())
}

#[cfg(any(target_os = "macos", test))]
fn audio_devices(listing: &str) -> Vec<String> {
    listing
        .lines()
        .skip_while(|line| !line.ends_with("AVFoundation audio devices:"))
        .skip(1)
        .filter_map(|line| Some(line.split_once("] [")?.1.split_once("] ")?.1.trim().to_owned()))
        .collect()
}


/// The capture endpoints of Windows, as (id, label). Blocking: call it off the UI thread.
#[cfg(windows)]
pub fn microphones() -> Vec<(String, String)> {
    crate::win::audio::input_devices()
}

/// The PipeWire graph as pw-dump prints it; empty when the helper is missing, fails or
/// takes more than 2.5 s (it is killed then). Blocking: call it off the UI thread.
pub fn nodes() -> Vec<Value> {
    let Ok(mut child) = Command::new("pw-dump").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return Vec::new();
    };
    let mut out = child.stdout.take().expect("piped above");
    let reader = thread::spawn(move || {
        let mut text = Vec::new();
        let _ = out.read_to_end(&mut text);
        text
    });
    let began = Instant::now();
    while child.try_wait().ok().flatten().is_none() {
        if began.elapsed() > Duration::from_millis(2500) {
            let _ = child.kill();
            let _ = child.wait();
            return Vec::new();
        }
        thread::sleep(Duration::from_millis(5));
    }
    let text = reader.join().unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

/// Whether the microphone `source` (empty: the default input) sends nothing but zeros for
/// half a second. A working microphone always carries some noise, so pure digital silence
/// is an input that is unplugged, switched off on the device or muted in the mixer, and a
/// recording would keep the voice track silent without a word. None when it cannot be read.
/// Blocking for about 0.5 s (killed after 3 s): call it off the UI thread.
pub fn mic_silent(source: &str) -> Option<bool> {
    // On Windows the WASAPI capture feeds ffmpeg through a pipe; it lives until ffmpeg is done.
    #[cfg(windows)]
    let capture = crate::win::audio::Capture::open(crate::win::Sound::Microphone, source).ok()?;
    #[cfg(windows)]
    let input = capture.ffmpeg_input().to_vec();
    #[cfg(not(windows))]
    let input = mic_input(Some(source.trim()).filter(|s| !s.is_empty()).unwrap_or("default"));
    let stats = ["-t", "0.5", "-af", "astats=measure_perchannel=none:measure_overall=Peak_level", "-f", "null", "-"];
    let mut command = Command::new(crate::ffmpeg::find().ok()?);
    command.args(["-hide_banner", "-nostats"]).args(crate::ffmpeg::supported(&input)).args(stats).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command.spawn().ok()?;
    let mut err = child.stderr.take()?;
    let reader = thread::spawn(move || {
        let mut text = String::new();
        let _ = err.read_to_string(&mut text);
        text
    });
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if began.elapsed() > Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let text = reader.join().ok()?;
    status.success().then(|| silent_peak(&text))?
}

/// ffmpeg's input options of microphone `source`: PulseAudio's name of it on Linux, an
/// AVFoundation audio device on macOS (its name, index or "default").
fn mic_input(source: &str) -> Vec<String> {
    let (format, device) = if cfg!(target_os = "macos") { ("avfoundation", format!(":{source}")) } else { ("pulse", source.to_string()) };
    ["-f", format, "-thread_queue_size", "1024", "-i", &device].map(String::from).to_vec()
}

/// astats' overall peak, out of ffmpeg's log: None when it is missing.
fn silent_peak(log: &str) -> Option<bool> {
    log.lines().rev().find_map(|l| l.split_once("Peak level dB:")).map(|(_, db)| db.trim() == "-inf")
}

fn props(node: &Value) -> Option<&Value> {
    (node.get("type")?.as_str()? == "PipeWire:Interface:Node").then(|| node.get("info")?.get("props")).flatten()
}

fn first_of(props: &Value, keys: &[&str]) -> String {
    keys.iter().filter_map(|k| props.get(k)?.as_str()).find(|v| !v.is_empty()).unwrap_or_default().to_string()
}

pub fn app_streams(nodes: &[Value]) -> Vec<AppStream> {
    nodes
        .iter()
        .filter_map(props)
        .filter(|p| p.get("media.class").and_then(Value::as_str) == Some("Stream/Output/Audio"))
        .filter_map(|p| {
            let serial = match p.get("object.serial")? {
                Value::String(s) => s.clone(),
                other => other.as_u64()?.to_string(),
            };
            let app = first_of(p, &["application.process.binary", "application.name", "node.name"]);
            (!serial.is_empty() && !app.is_empty()).then(|| AppStream {
                serial,
                app,
                label: first_of(p, &["application.name", "node.description", "node.name"]),
                icon: first_of(p, &["application.icon-name", "application.process.binary"]),
            })
        })
        .collect()
}

pub fn applications(streams: &[AppStream]) -> Vec<AppEntry> {
    let mut out: Vec<AppEntry> = Vec::new();
    for s in streams {
        match out.iter_mut().find(|e| e.id == s.app) {
            Some(entry) => entry.streams += 1,
            None => out.push(AppEntry { id: s.app.clone(), label: s.label.clone(), icon: s.icon.clone(), streams: 1 }),
        }
    }
    out
}

/// Capture inputs as (id, label); the id is node.name, which ffmpeg's pulse input takes.
pub fn input_devices(nodes: &[Value]) -> Vec<(String, String)> {
    nodes
        .iter()
        .filter_map(props)
        .filter(|p| matches!(p.get("media.class").and_then(Value::as_str), Some("Audio/Source" | "Audio/Source/Virtual")))
        .filter_map(|p| {
            let id = first_of(p, &["node.name"]);
            let label = first_of(p, &["node.description", "node.nick"]);
            (!id.is_empty()).then(|| (id.clone(), if label.is_empty() { id } else { label }))
        })
        .collect()
}

/// The name each application slot got, in slot order; empty while no application took it.
pub(crate) type Labels = Arc<Mutex<Vec<String>>>;

/// The names of a recording's tracks, as its final encode writes them.
#[derive(Clone, Debug, Default)]
pub struct Tracks {
    /// One per track, in stream order; empty when the sources were mixed into one.
    pub titles: Vec<String>,
    /// The track of the first application slot, when the slots are tracks of their own.
    pub first_slot: Option<usize>,
    pub labels: Labels,
}

impl Tracks {
    /// The titles `final_args` takes: a slot no application ever took is dropped.
    pub fn finals(&self) -> Vec<Option<String>> {
        let labels = self.labels.lock().unwrap();
        let slot = |i: usize| self.first_slot.filter(|first| i >= *first).map(|first| labels.get(i - first).cloned().unwrap_or_default());
        self.titles
            .iter()
            .enumerate()
            .map(|(i, title)| match slot(i) {
                Some(label) => (!label.is_empty()).then_some(label),
                None => Some(title.clone()),
            })
            .collect()
    }
}

/// The audio part of the recording encoder's command line.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// Input options, after the video on input 0.
    pub inputs: Vec<String>,
    pub filters: Vec<String>,
    /// The -map, title, codec and -shortest options, after the video's.
    pub output: Vec<String>,
    pub tracks: Tracks,
    /// A FIFO per application slot, which app_tracks fills.
    pub slots: Vec<PathBuf>,
}

impl Plan {
    pub fn has_audio(&self) -> bool {
        !self.output.is_empty()
    }
}

/// Application slots of a recording: a game, a voice chat, a browser and a few more.
const MAX_APP_SLOTS: usize = 8;
/// Output devices whose sound is recorded: speakers, headphones, a monitor's HDMI.
const MAX_OUTPUTS: usize = 4;

/// The monitors of the output devices as (pulse source, label). Hardware only: a virtual
/// sink (EasyEffects, a null sink) ends on one of them, and recording both would double it.
pub fn output_monitors(nodes: &[Value]) -> Vec<(String, String)> {
    nodes
        .iter()
        .filter_map(props)
        .filter(|p| p.get("media.class").and_then(Value::as_str) == Some("Audio/Sink") && p.get("device.api").is_some())
        .filter_map(|p| {
            let name = first_of(p, &["node.name"]);
            (!name.is_empty()).then(|| (format!("{name}.monitor"), first_of(p, &["node.description", "node.nick", "node.name"])))
        })
        .take(MAX_OUTPUTS)
        .collect()
}

/// The application slots of a recording, and whether they go to whichever application plays.
/// Ticked applications have a slot each; otherwise, with the system sound on separate tracks,
/// every application that plays gets one. The system sound already holds every application:
/// beside it a slot is a track of its own and never part of the mix, so one track needs none.
fn app_slots(audio: &Audio, supported: bool) -> (usize, bool) {
    match () {
        _ if !supported || audio.system && !audio.separate_tracks => (0, false),
        _ if !audio.apps.is_empty() => (audio.apps.len().min(MAX_APP_SLOTS), false),
        _ if audio.system => (MAX_APP_SLOTS, true),
        _ => (0, false),
    }
}

/// The ffmpeg input options of the system sound and the microphone alone, as a
/// recording opens them.
pub fn capture_input(audio: &Audio) -> Vec<String> {
    plan(audio, &[], false, Path::new(""), false).inputs
}

/// `monitors`: what `output_monitors` found; none records the default output's.
/// `app_tracks`: application slots can be filled here (pw-dump and pw-record are there).
/// `dir`: where the FIFOs go (they are only named here). `shortest_buf`: this ffmpeg
/// knows -shortest_buf_duration.
pub(crate) fn plan(audio: &Audio, monitors: &[(String, String)], app_tracks: bool, dir: &Path, shortest_buf: bool) -> Plan {
    let mut plan = Plan::default();
    let push = |to: &mut Vec<String>, args: &[&str]| to.extend(args.iter().map(|a| a.to_string()));
    let mut inputs: Vec<Input> = Vec::new();
    let (slots, by_app) = app_slots(audio, app_tracks);
    // macOS: the system sound is one slot, which ScreenCaptureKit fills (lib.rs).
    let system_slot = audio.system && cfg!(target_os = "macos");
    let slots = slots + usize::from(system_slot);
    if audio.system && !system_slot {
        let default = [("@DEFAULT_MONITOR@".to_string(), String::new())];
        let monitors = if monitors.is_empty() { &default[..] } else { monitors };
        for (source, label) in monitors {
            push(&mut plan.inputs, &["-f", "pulse", "-thread_queue_size", "1024", "-i", source]);
            let title = if monitors.len() == 1 { tr("System audio").to_string() } else { format!("{} ({label})", tr("System audio")) };
            inputs.push(Input { index: inputs.len() + 1, title, fifo: false, gain: gain(audio.system_volume), mix: true, stem: !by_app });
        }
    }
    if audio.microphone {
        // A stale name (an unplugged microphone) makes ffmpeg fail with a visible error rather than record nothing.
        let mic = audio.mic_source.trim();
        plan.inputs.extend(mic_input(if mic.is_empty() { "default" } else { mic }));
        inputs.push(Input { index: inputs.len() + 1, title: tr("Microphone").into(), fifo: false, gain: gain(audio.mic_volume), mix: true, stem: true });
    }
    for i in 0..slots {
        let fifo = dir.join(format!("audio-{i}.fifo"));
        push(&mut plan.inputs, &["-thread_queue_size", "1024", "-f", "s16le", "-ar", "48000", "-ac", "2", "-i", &fifo.to_string_lossy()]);
        plan.slots.push(fifo);
        let input = if system_slot && i == 0 {
            Input { index: inputs.len() + 1, title: tr("System audio").into(), fifo: true, gain: gain(audio.system_volume), mix: true, stem: true }
        } else {
            let gain = if by_app { gain(audio.system_volume) } else { None };
            Input { index: inputs.len() + 1, title: String::new(), fifo: true, gain, mix: !audio.system, stem: true }
        };
        inputs.push(input);
    }
    let mut labels = vec![String::new(); slots];
    if system_slot {
        labels[0] = tr("System audio").into();
    }
    plan.tracks.labels = Arc::new(Mutex::new(labels));
    let first_slot = inputs.iter().position(|i| i.fifo);
    let plan = lay(plan, inputs, audio.separate_tracks, shortest_buf);
    // The slots are tracks of their own when the tracks are separate: the mix comes first, so
    // the first slot is one track after its input's place among the stems.
    Plan { tracks: Tracks { first_slot: first_slot.filter(|_| !plan.tracks.titles.is_empty()).map(|_| plan.tracks.titles.len() - slots), ..plan.tracks }, ..plan }
}

/// The sources of a Windows recording, opened now, the plan that reads them, and what
/// fills the application slots while it runs. A system output or a microphone that does
/// not open fails the recording.
#[cfg(windows)]
pub(crate) fn open_plan(audio: &Audio, shortest_buf: bool, problems: &Arc<Mutex<Vec<String>>>) -> Result<(Plan, Vec<crate::win::audio::Capture>, Option<crate::win::audio::AppSlots>), String> {
    use crate::win::{Sound, audio::Capture};
    let (mut plan, mut inputs, mut captures) = (Plan::default(), Vec::<Input>::new(), Vec::new());
    let mut add = |capture: Capture, title: String, gain: Option<f64>, mix: bool, stem: bool| {
        plan.inputs.extend_from_slice(capture.ffmpeg_input());
        inputs.push(Input { index: inputs.len() + 1, title, fifo: false, gain, mix, stem });
        captures.push(capture);
    };
    // The system sound keeps a track of its own beside the slots: a slot nothing was heard
    // on is dropped, and a game whose stream process loopback misses would be in the mix
    // only. The slots never end before the recording does, so they are plain inputs, not FIFOs.
    let (slots, by_app) = app_slots(audio, crate::win::audio::process_loopback_supported());
    if audio.system {
        add(Capture::open(Sound::System, "")?, tr("System audio").into(), gain(audio.system_volume), true, true);
        // An application can play to another output than the default one.
        for (id, label) in crate::win::audio::other_outputs() {
            // One that does not open costs its own sound, not the recording.
            match Capture::open(Sound::System, &id) {
                Ok(capture) => add(capture, format!("{} ({label})", tr("System audio")), gain(audio.system_volume), true, !by_app),
                Err(e) => unisic_log::error(format_args!("the sound of {label} is not recorded: {e}")),
            }
        }
    }
    if audio.microphone {
        add(Capture::open(Sound::Microphone, &audio.mic_source)?, tr("Microphone").into(), gain(audio.mic_volume), true, true);
    }
    for _ in 0..slots {
        add(Capture::open(Sound::Application, "")?, String::new(), if by_app { gain(audio.system_volume) } else { None }, !audio.system, true);
    }
    plan.tracks.labels = Arc::new(Mutex::new(vec![String::new(); slots]));
    let plan = lay(plan, inputs, audio.separate_tracks, shortest_buf);
    let first_slot = (slots > 0 && !plan.tracks.titles.is_empty()).then(|| plan.tracks.titles.len() - slots);
    let filler = (slots > 0).then(|| crate::win::audio::AppSlots::start(&captures[captures.len() - slots..], audio.apps.clone(), plan.tracks.labels.clone(), problems.clone()));
    Ok((Plan { tracks: Tracks { first_slot, ..plan.tracks }, ..plan }, captures, filler))
}

struct Input {
    /// ffmpeg's input index.
    index: usize,
    title: String,
    fifo: bool,
    /// When not 1.
    gain: Option<f64>,
    /// Separate tracks only: whether it goes into the mix, and whether it is a track of its own.
    mix: bool,
    stem: bool,
}

fn gain(volume: Option<u32>) -> Option<f64> {
    volume.filter(|v| *v != 100).map(|v| f64::from(v.min(400)) / 100.)
}

/// The filters and the output options over `inputs`, whose input options `plan` holds.
fn lay(mut plan: Plan, inputs: Vec<Input>, separate_tracks: bool, shortest_buf: bool) -> Plan {
    let push = |to: &mut Vec<String>, args: &[&str]| to.extend(args.iter().map(|a| a.to_string()));
    let volume = |input: usize, gain: f64| format!("[{input}:a]volume={gain:.2}");
    if inputs.is_empty() {
        return plan;
    }

    let separate = separate_tracks && inputs.len() >= 2;
    if separate {
        // Players play only the first track, so the stems follow a full mix.
        let (mut mix, mut mixed, mut maps) = (String::new(), 0, vec!["[mix]".to_string()]);
        plan.tracks.titles = vec![tr("Mix").to_string()];
        for Input { index: input, title, fifo, gain, mix: in_mix, stem } in &inputs {
            // A FIFO can end early (the application closed its stream); as its own stream under
            // -shortest that would cut the whole file there, so it is padded with silence.
            let source = match (fifo, gain) {
                (true, Some(gain)) => format!("{},apad", volume(*input, *gain)),
                (true, None) => format!("[{input}:a]apad"),
                (false, Some(gain)) => volume(*input, *gain),
                (false, None) => String::new(),
            };
            match (source.is_empty(), *in_mix, *stem) {
                // A filter's output feeds one consumer: split for the mix and the stem.
                (false, true, true) => {
                    plan.filters.push(format!("{source},asplit=2[m{input}][s{input}]"));
                    mix += &format!("[m{input}]");
                    maps.push(format!("[s{input}]"));
                }
                (false, true, false) => {
                    plan.filters.push(format!("{source}[m{input}]"));
                    mix += &format!("[m{input}]");
                }
                (false, false, _) => {
                    plan.filters.push(format!("{source}[s{input}]"));
                    maps.push(format!("[s{input}]"));
                }
                (true, in_mix, stem) => {
                    if in_mix {
                        mix += &format!("[{input}:a]");
                    }
                    if stem {
                        maps.push(format!("{input}:a"));
                    }
                }
            }
            mixed += usize::from(*in_mix);
            if *stem {
                plan.tracks.titles.push(title.clone());
            }
        }
        plan.filters.push(format!("{mix}amix=inputs={mixed}:duration=longest:normalize=0[mix]"));
        for (i, map) in maps.iter().enumerate() {
            push(&mut plan.output, &["-map", map]);
            // A slot is named once an application takes it, in the final encode.
            if !plan.tracks.titles[i].is_empty() {
                push(&mut plan.output, &[&format!("-metadata:s:a:{i}"), &format!("title={}", plan.tracks.titles[i])]);
            }
        }
    } else if let [Input { index: input, title, gain, .. }] = &inputs[..] {
        let map = match gain {
            Some(gain) => {
                plan.filters.push(format!("{}[aout]", volume(*input, *gain)));
                "[aout]".to_string()
            }
            None => format!("{input}:a"),
        };
        push(&mut plan.output, &["-map", &map]);
        if !title.is_empty() {
            push(&mut plan.output, &["-metadata:s:a:0", &format!("title={title}")]);
        }
        plan.tracks.titles = vec![title.clone()];
    } else {
        let mut labels = String::new();
        for Input { index: input, gain, .. } in &inputs {
            if let Some(gain) = gain {
                plan.filters.push(format!("{}[g{input}]", volume(*input, *gain)));
                labels += &format!("[g{input}]");
            } else {
                labels += &format!("[{input}:a]");
            }
        }
        plan.filters.push(format!("{labels}amix=inputs={}:duration=longest:normalize=0[aout]", inputs.len()));
        push(&mut plan.output, &["-map", "[aout]"]);
    }
    // Lossless in the intermediate; the final encode makes AAC or Opus of it.
    push(&mut plan.output, &["-c:a", "flac"]);
    // -shortest ends a pulse input, which never ends by itself, with the video. Not when
    // the FIFOs are the only audio: one ending early would cut the file, and they end
    // anyway when pw-record is stopped. Padded FIFOs (separate tracks) never end, so
    // they need it again.
    if separate || inputs.iter().any(|i| !i.fifo) {
        push(&mut plan.output, &["-shortest"]);
        if shortest_buf {
            // How long raw frames wait for sound that is late: 10 s by default, gigabytes at
            // 1440p. A FLAC frame is 0.096 s, so less than this would let the picture run ahead.
            push(&mut plan.output, &["-shortest_buf_duration", "0.1"]);
        }
    }
    plan
}

/// The sound encoder of a finished file. AAC keeps its default coder: `fast` takes half the
/// CPU, but clips a lone tone above half of full scale (a beep, a bass note).
pub(crate) fn encoder_args(webm: bool) -> &'static [&'static str] {
    if webm { &["-c:a", "libopus", "-b:a", "128k"] } else { &["-c:a", "aac", "-b:a", "192k"] }
}

/// The audio options of the shareable encode: every track, re-encoded, and its name
/// written again in the two forms MP4 needs. `titles` has one per track of the input; None
/// drops the track (an application slot nothing played into).
pub fn final_args(webm: bool, titles: &[Option<String>]) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    if titles.iter().all(Option::is_some) {
        // '?' keeps the map a no-op on a recording made without sound.
        args.extend(["-map".into(), "0:a?".into()]);
    } else {
        for (i, _) in titles.iter().enumerate().filter(|(_, t)| t.is_some()) {
            args.extend(["-map".into(), format!("0:a:{i}")]);
        }
    }
    args.extend(encoder_args(webm).iter().map(|a| a.to_string()));
    for (i, title) in titles.iter().flatten().enumerate().filter(|(_, t)| !t.is_empty()) {
        args.extend([format!("-metadata:s:a:{i}"), format!("title={title}"), format!("-metadata:s:a:{i}"), format!("handler_name={title}")]);
    }
    args
}

/// The arguments of the pw-record that writes the stream `serial` into `fifo`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn pw_record_args(serial: &str, fifo: &Path) -> Vec<String> {
    // node.dont-fallback: a target that went away between pw-dump and here must fail,
    // not link to the default source, which is the microphone.
    ["--target", serial, "-P", "{ node.dont-fallback = true }", "--rate", "48000", "--channels", "2", "--format", "s16", "--raw"]
        .iter()
        .map(|a| a.to_string())
        .chain([fifo.to_string_lossy().into_owned()])
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_microphones_follow_the_video_devices() {
        let listing = "[AVFoundation indev @ 0x1] AVFoundation video devices:\n[AVFoundation indev @ 0x1] [0] FaceTime HD Camera\n[AVFoundation indev @ 0x1] [1] Capture screen 0\n[AVFoundation indev @ 0x1] AVFoundation audio devices:\n[AVFoundation indev @ 0x1] [0] MacBook Pro Microphone";
        assert_eq!(super::audio_devices(listing), ["MacBook Pro Microphone"]);
    }

    use super::*;

    fn dump() -> Vec<Value> {
        serde_json::from_str(
            r#"[
            {"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Stream/Output/Audio","object.serial":71,"application.process.binary":"firefox","application.name":"Firefox","application.icon-name":"firefox"}}},
            {"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Stream/Output/Audio","object.serial":"72","application.process.binary":"firefox","application.name":"Firefox"}}},
            {"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Stream/Output/Audio","object.serial":80,"node.name":"mpv"}}},
            {"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Source","node.name":"alsa_input.usb","node.description":"USB Mic"}}},
            {"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"speakers","node.description":"Speakers","device.api":"alsa"}}},
            {"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"easyeffects_sink","node.virtual":true}}},
            {"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Audio/Sink","node.name":"bluez_output.headset","node.description":"Headset","device.api":"bluez5"}}},
            {"type":"PipeWire:Interface:Link","info":{"props":{"media.class":"Stream/Output/Audio","object.serial":1,"node.name":"x"}}}
        ]"#,
        )
        .unwrap()
    }

    #[test]
    fn a_microphone_is_silent_only_when_its_peak_is_minus_infinity() {
        assert_eq!(silent_peak("[Parsed_astats_0 @ 0x1] Overall\n[Parsed_astats_0 @ 0x1] Peak level dB: -inf\n"), Some(true));
        assert_eq!(silent_peak("[Parsed_astats_0 @ 0x1] Peak level dB: -78.312345\n"), Some(false));
        assert_eq!(silent_peak("Error opening input"), None);
    }

    #[test]
    fn reads_the_graph_like_pwdump() {
        let streams = app_streams(&dump());
        assert_eq!(streams.iter().map(|s| (s.serial.as_str(), s.app.as_str())).collect::<Vec<_>>(), [("71", "firefox"), ("72", "firefox"), ("80", "mpv")]);
        let apps = applications(&streams);
        assert_eq!(apps.iter().map(|a| (a.id.as_str(), a.label.as_str(), a.streams)).collect::<Vec<_>>(), [("firefox", "Firefox", 2), ("mpv", "mpv", 1)]);
        assert_eq!(input_devices(&dump()), [("alsa_input.usb".to_string(), "USB Mic".to_string())]);
        // Hardware outputs only: the EasyEffects sink ends on one of them.
        assert_eq!(
            output_monitors(&dump()),
            [("speakers.monitor".to_string(), "Speakers".to_string()), ("bluez_output.headset".to_string() + ".monitor", "Headset".to_string())]
        );
    }

    fn two_outputs() -> Vec<(String, String)> {
        output_monitors(&dump())
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "macOS records no system audio; this is the PulseAudio plan")]
    fn plans_the_tracks() {
        let dir = Path::new("/c");
        let empty = plan(&Audio::default(), &[], true, dir, true);
        assert!(!empty.has_audio() && empty.inputs.is_empty() && empty.slots.is_empty());

        // One output: its monitor; none known: the default output's.
        let system = plan(&Audio { system: true, ..Default::default() }, &two_outputs()[..1], true, dir, true);
        assert_eq!(system.inputs.join(" "), "-f pulse -thread_queue_size 1024 -i speakers.monitor");
        assert_eq!(system.output.join(" "), "-map 1:a -metadata:s:a:0 title=System audio -c:a flac -shortest -shortest_buf_duration 0.1");
        assert_eq!((system.filters.len(), system.tracks.titles.as_slice()), (0, &["System audio".to_string()][..]));
        assert!(plan(&Audio { system: true, ..Default::default() }, &[], true, dir, true).inputs.join(" ").ends_with("-i @DEFAULT_MONITOR@"));

        // Speakers and headphones together, mixed with the microphone into one track; an old
        // ffmpeg gets no buffer option.
        let mixed = plan(&Audio { system: true, microphone: true, mic_source: " usb ".into(), ..Default::default() }, &two_outputs(), true, dir, false);
        assert!(mixed.inputs.join(" ").contains("-i speakers.monitor -f pulse -thread_queue_size 1024 -i bluez_output.headset.monitor"));
        assert!(mixed.inputs.join(" ").ends_with("-i usb"));
        assert_eq!(mixed.filters, ["[1:a][2:a][3:a]amix=inputs=3:duration=longest:normalize=0[aout]"]);
        assert_eq!((mixed.output.join(" ").as_str(), mixed.tracks.titles.len()), ("-map [aout] -c:a flac -shortest", 0));

        // Ticked applications: a slot each, no -shortest when they are all there is.
        let apps = plan(&Audio { apps: vec!["firefox".into(), "mpv".into()], ..Default::default() }, &[], true, dir, true);
        assert_eq!(apps.slots, [PathBuf::from("/c/audio-0.fifo"), PathBuf::from("/c/audio-1.fifo")]);
        assert!(!apps.output.contains(&"-shortest".to_string()));
        assert!(plan(&Audio { apps: vec!["mpv".into()], ..Default::default() }, &[], false, dir, true).slots.is_empty());

        // The system sound holds a ticked application already: one track takes it from there.
        let once = plan(&Audio { system: true, apps: vec!["mpv".into()], ..Default::default() }, &two_outputs()[..1], true, dir, true);
        assert_eq!((once.inputs, once.output, once.slots.len()), (system.inputs, system.output, 0));

        // Separate tracks with ticked applications: the mix first, of the system sound alone,
        // the slots padded and named in the final encode.
        let stems = plan(&Audio { system: true, apps: vec!["mpv".into()], separate_tracks: true, ..Default::default() }, &two_outputs()[..1], true, dir, true);
        assert_eq!(stems.tracks.titles, ["Mix", "System audio", ""]);
        assert_eq!(stems.tracks.first_slot, Some(2));
        assert_eq!(stems.filters, ["[2:a]apad[s2]", "[1:a]amix=inputs=1:duration=longest:normalize=0[mix]"]);
        assert_eq!(stems.output.join(" "), "-map [mix] -metadata:s:a:0 title=Mix -map 1:a -metadata:s:a:1 title=System audio -map [s2] -c:a flac -shortest -shortest_buf_duration 0.1");
    }

    // Witcher on the speakers, the voice chat on the headphones: the mix hears both devices,
    // and every application that plays has a track of its own beside the microphone.
    #[test]
    #[cfg_attr(target_os = "macos", ignore = "macOS records no system audio; this is the PulseAudio plan")]
    fn every_application_gets_a_track_beside_the_mix_of_every_output() {
        let audio = Audio { system: true, microphone: true, separate_tracks: true, system_volume: Some(150), ..Default::default() };
        let p = plan(&audio, &two_outputs(), true, Path::new("/c"), true);
        assert_eq!(p.slots.len(), MAX_APP_SLOTS);
        // Inputs 1-2 the outputs, 3 the microphone, 4.. the slots.
        assert_eq!(p.filters[..3], ["[1:a]volume=1.50[m1]", "[2:a]volume=1.50[m2]", "[4:a]volume=1.50,apad[s4]"]);
        assert_eq!(p.filters.last().unwrap(), "[m1][m2][3:a]amix=inputs=3:duration=longest:normalize=0[mix]");
        let mut titles = vec!["Mix".to_string(), "Microphone".to_string()];
        titles.extend(std::iter::repeat_n(String::new(), MAX_APP_SLOTS));
        assert_eq!((&p.tracks.titles, p.tracks.first_slot), (&titles, Some(2)));
        assert!(p.output.join(" ").starts_with("-map [mix] -metadata:s:a:0 title=Mix -map 3:a -metadata:s:a:1 title=Microphone -map [s4] -map [s5]"));

        // The final encode names the slots applications took and drops the rest.
        p.tracks.labels.lock().unwrap()[0] = "The Witcher 3".into();
        p.tracks.labels.lock().unwrap()[1] = "Discord".into();
        let finals = p.tracks.finals();
        assert_eq!(finals[..4], [Some("Mix".into()), Some("Microphone".into()), Some("The Witcher 3".into()), Some("Discord".into())]);
        assert!(finals[4..].iter().all(Option::is_none));
        assert_eq!(
            final_args(false, &finals).join(" "),
            "-map 0:a:0 -map 0:a:1 -map 0:a:2 -map 0:a:3 -c:a aac -b:a 192k -metadata:s:a:0 title=Mix -metadata:s:a:0 handler_name=Mix \
             -metadata:s:a:1 title=Microphone -metadata:s:a:1 handler_name=Microphone -metadata:s:a:2 title=The Witcher 3 -metadata:s:a:2 handler_name=The Witcher 3 \
             -metadata:s:a:3 title=Discord -metadata:s:a:3 handler_name=Discord"
        );

        // Without pw-dump and pw-record: the outputs and the microphone, as before.
        let bare = plan(&audio, &two_outputs(), false, Path::new("/c"), true);
        assert_eq!(bare.tracks.titles, ["Mix", "System audio (Speakers)", "System audio (Headset)", "Microphone"]);
    }

    // GifRecorder's volumeFilter: a clip's volumes as ffmpeg gains, 100 % left alone.
    #[test]
    #[cfg_attr(target_os = "macos", ignore = "macOS records no system audio; this is the PulseAudio plan")]
    fn volumes_become_gains_on_their_source() {
        let (dir, one_output) = (Path::new("/c"), &two_outputs()[..1]);
        let louder = |audio: Audio| plan(&Audio { system: true, system_volume: Some(150), ..audio }, one_output, false, dir, true);
        let one = louder(Audio::default());
        assert_eq!(one.filters, ["[1:a]volume=1.50[aout]"]);
        assert!(one.output.join(" ").starts_with("-map [aout] -metadata:s:a:0 title=System audio"));
        let mixed = louder(Audio { microphone: true, mic_volume: Some(100), ..Default::default() });
        assert_eq!(mixed.filters, ["[1:a]volume=1.50[g1]", "[g1][2:a]amix=inputs=2:duration=longest:normalize=0[aout]"]);
        let stems = louder(Audio { microphone: true, mic_volume: Some(500), separate_tracks: true, ..Default::default() });
        assert_eq!(stems.filters, ["[1:a]volume=1.50,asplit=2[m1][s1]", "[2:a]volume=4.00,asplit=2[m2][s2]", "[m1][m2]amix=inputs=2:duration=longest:normalize=0[mix]"]);
        assert!(stems.output.join(" ").contains("-map [s1] -metadata:s:a:1 title=System audio -map [s2]"));
    }

    #[test]
    fn final_tracks_keep_their_names() {
        assert_eq!(final_args(true, &[]).join(" "), "-map 0:a? -c:a libopus -b:a 128k");
        assert_eq!(
            final_args(false, &[Some("Mix".into()), Some(String::new()), Some("Mic".into())]).join(" "),
            "-map 0:a? -c:a aac -b:a 192k -metadata:s:a:0 title=Mix -metadata:s:a:0 handler_name=Mix -metadata:s:a:2 title=Mic -metadata:s:a:2 handler_name=Mic"
        );
    }
}
