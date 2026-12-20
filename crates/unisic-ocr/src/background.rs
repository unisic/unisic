//! Background removal (BackgroundRemover.cpp): BiRefNet lite (MIT) cuts the subject out on the
//! ONNX Runtime the OCR loads. The 181 MB model, and the runtime where the system has none new
//! enough, are downloaded on request into the data folder, each checked against its pinned size
//! and SHA-256 before it is kept.
//!
//! Linux, and x86_64 Windows, where the runtime is Microsoft's release zip unpacked by the
//! system's tar and fetched by its curl (both in Windows 10 1803 and later).

use crate::runtime;
use image::{GrayImage, Luma, Rgba, RgbaImage, imageops};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{RunOptions, Session};
use ort::value::Tensor;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use unisic_i18n::{arg, tr};

/// A file pinned twice: by a release URL and by size and SHA-256, so neither can change under a user.
/// The two are statics, told apart by address.
pub struct Pin {
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Our mirror of the upstream tarball, the library byte-identical.
#[cfg(not(windows))]
pub static RUNTIME: Pin = Pin {
    url: "https://github.com/unisic/unisic-models/releases/download/onnxruntime-1.31.1/onnxruntime-linux-x64-1.31.1.tgz",
    bytes: 11153537,
    sha256: "8b5b171ec86280789101de7ad7c762b65054aa24790a057d7950b41c1d01a490",
};
/// Microsoft's own release; most of it is debug symbols, of which nothing is unpacked.
#[cfg(windows)]
pub static RUNTIME: Pin = Pin {
    url: "https://github.com/microsoft/onnxruntime/releases/download/v1.31.1/onnxruntime-win-x64-1.31.1.zip",
    bytes: 82929944,
    sha256: "5869e26bb25314375f2d5ef1877e3ea06b1543d6c710e6e4a1ec2f7177ab4b2c",
};

/// The onnx-community export with its deformable convolutions rewritten (birefnet-deformconv.py).
pub static MODEL: Pin = Pin {
    url: "https://github.com/unisic/unisic-models/releases/download/birefnet-lite-dcn-1/birefnet-lite-dcn.onnx",
    bytes: 181120537,
    sha256: "ef0bfeb72e5d83fa032433b4017accd338b74bcfb98af53f3240a751ef0ae961",
};

/// The first release with a CPU kernel for DeformConv, which the model uses. Older ones load and
/// then fail on every run, so background removal passes them over.
pub(crate) const MIN_RUNTIME: (u32, u32) = (1, 25);
#[cfg(not(windows))]
const RUNTIME_MEMBER: &str = "onnxruntime-linux-x64-1.31.1/lib/libonnxruntime.so.1.31.1";
#[cfg(not(windows))]
pub(crate) const RUNTIME_FILE: &str = "libonnxruntime.so.1.31.1";
#[cfg(not(windows))]
const RUNTIME_ARCHIVE: &str = "runtime.tgz";
#[cfg(windows)]
const RUNTIME_MEMBER: &str = "onnxruntime-win-x64-1.31.1/lib/onnxruntime.dll";
#[cfg(windows)]
pub(crate) const RUNTIME_FILE: &str = "onnxruntime.dll";
#[cfg(windows)]
const RUNTIME_ARCHIVE: &str = "runtime.zip";

// BiRefNet's contract: a 1024 x 1024 RGB tensor with ImageNet normalization in, one channel of
// logits at the same size out.
const SIDE: u32 = 1024;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
// Peak RSS of one run with the model load, measured by the original on ORT 1.31.1: 1.93 GB.
// Starting without that much free memory pushes the desktop into swap or the OOM killer.
const RUN_MIB: u64 = 2200;
// The foreground colour pass holds about this much per pixel, next to the loaded model.
const CUT_BYTES_PER_PIXEL: u64 = 50;
const MODEL_MIB: u64 = 400;
// How long a loaded model outlives its last run: ~2 s of load saved against ~390 MB held.
const IDLE: Duration = Duration::from_secs(60);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// unisic_upload::data_dir: UNISIC_GPUI_DATA, else the platform's data folder.
fn data_dir() -> Option<PathBuf> {
    unisic_log::paths::data_dir()
}

fn runtime_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("onnxruntime"))
}

/// Where the model is kept once downloaded.
pub fn model_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("models/birefnet-lite.onnx"))
}

/// The runtime the download unpacked, looked for first; none where the feature is not offered.
pub(crate) fn downloaded_runtime() -> Option<PathBuf> {
    runtime_dir().filter(|_| available()).map(|d| d.join(RUNTIME_FILE))
}

fn pin_path(pin: &Pin) -> Option<PathBuf> {
    if std::ptr::eq(pin, &RUNTIME) { runtime_dir().map(|d| d.join(RUNTIME_ARCHIVE)) } else { model_path() }
}

fn size(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// Linux, and Windows on x86_64, which the pinned zip is built for; macOS 14+ with Vision's own
/// model; elsewhere the editor and Settings leave the feature out.
pub fn available() -> bool {
    #[cfg(target_os = "macos")]
    let here = crate::vision::subject_mask_available();
    #[cfg(not(target_os = "macos"))]
    let here = cfg!(any(target_os = "linux", all(windows, target_arch = "x86_64")));
    here
}

/// The system does it (macOS): there is no runtime or model to download or show.
pub fn system() -> bool {
    cfg!(target_os = "macos")
}

/// x86_64 outside the Flatpak: a missing runtime is fetched with the model. Inside the Flatpak
/// the bundled runtime is the only one that can load.
pub fn can_download_runtime() -> bool {
    available() && std::env::consts::ARCH == "x86_64" && !Path::new("/.flatpak-info").exists()
}

pub fn model_installed() -> bool {
    model_path().is_some_and(|p| size(&p) == MODEL.bytes)
}

pub fn has_downloads() -> bool {
    model_path().is_some_and(|p| p.exists()) || downloaded_runtime().is_some_and(|p| p.exists())
}

/// A runtime new enough is loaded. Loads one on the first call, as the original's probe does.
pub fn runtime_found() -> bool {
    runtime().is_ok_and(|rt| crate::minor(&rt.version) >= MIN_RUNTIME)
}

pub fn ready() -> bool {
    if system() {
        return available();
    }
    runtime_found() && model_installed()
}

/// The loaded runtime's version, or why it cannot do this; empty when there is none.
pub fn runtime_info() -> String {
    match runtime() {
        Ok(rt) if crate::minor(&rt.version) >= MIN_RUNTIME => arg(tr("ONNX Runtime %1"), &[&rt.version]),
        Ok(rt) => {
            let old = arg(tr("ONNX Runtime %1 is too old, %2 or newer is needed"), &[&rt.version, &format!("{}.{}", MIN_RUNTIME.0, MIN_RUNTIME.1)]);
            // ort holds one runtime per process, so the newer copy waits for the next start.
            if downloaded_runtime().is_some_and(|p| p.exists()) { arg(tr("%1; the downloaded one is used after a restart"), &[&old]) } else { old }
        }
        Err(_) => String::new(),
    }
}

// A runtime is fetched with the model when none new enough loads and none was fetched already.
fn wants_runtime() -> bool {
    !runtime_found() && can_download_runtime() && !downloaded_runtime().is_some_and(|p| p.exists())
}

/// The Settings group's status lines.
pub fn status_text() -> String {
    describe(runtime_found(), &runtime_info(), can_download_runtime(), model_installed())
}

fn describe(found: bool, info: &str, can_download: bool, model: bool) -> String {
    let runtime = if found || (!can_download && !info.is_empty()) {
        info.to_owned()
    } else if can_download && !info.is_empty() {
        arg(tr("%1; a newer one is downloaded with the model"), &[&info])
    } else if can_download {
        tr("ONNX Runtime: not installed, it is downloaded with the model").to_owned()
    } else {
        tr("ONNX Runtime: not installed - install the onnxruntime package from your distribution").to_owned()
    };
    format!("{runtime}\n{}", if model { tr("Model: downloaded") } else { tr("Model: not downloaded") })
}

/// Whether there is anything to download.
pub fn wants_download() -> bool {
    !model_installed() || wants_runtime()
}

/// The download button's size: what `start_download` would fetch, QLocale's traditional MB.
pub fn download_size_text() -> String {
    let bytes = if wants_runtime() { RUNTIME.bytes } else { 0 } + if model_installed() { 0 } else { MODEL.bytes };
    format!("{} MB", (bytes as f64 / 1048576.).round())
}

/// The download in progress, or how the last one ended.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Download {
    pub running: bool,
    pub progress: f32,
    pub error: String,
}

static DOWNLOAD: Mutex<Download> = Mutex::new(Download { running: false, progress: 0., error: String::new() });
static CANCEL: AtomicBool = AtomicBool::new(false);

pub fn download_state() -> Download {
    lock(&DOWNLOAD).clone()
}

/// Fetches what is missing on a thread of its own: the runtime when it can, then the model.
/// False when one is already running or the feature is not offered here.
pub fn start_download() -> bool {
    {
        let mut d = lock(&DOWNLOAD);
        if d.running || !available() || system() {
            return false;
        }
        *d = Download { running: true, ..Download::default() };
    }
    CANCEL.store(false, Ordering::SeqCst);
    std::thread::spawn(|| {
        let result = download(|p| lock(&DOWNLOAD).progress = p, &CANCEL);
        let mut d = lock(&DOWNLOAD);
        d.running = false;
        if let Err(why) = result {
            eprintln!("unisic-gpui: background removal download: {why}");
            d.error = why;
        }
    });
    true
}

/// Stops the download or the unpack in progress; nothing half-written is kept.
pub fn cancel_download() {
    CANCEL.store(true, Ordering::SeqCst);
}

/// Removes the downloaded model and runtime. A runtime already loaded stays mapped, and OCR keeps
/// using it, until the app restarts; the files go now, except on Windows, which keeps a loaded
/// library on the disk: there a marker has the next start remove them before anything loads.
pub fn delete_downloads() {
    cancel_download();
    drop_idle();
    if let Some(model) = model_path() {
        let _ = std::fs::remove_file(model);
    }
    if let (Some(dir), Some(marker)) = (runtime_dir(), delete_marker())
        && std::fs::remove_dir_all(&dir).is_err()
        && dir.exists()
    {
        let _ = std::fs::write(marker, b"");
    }
    lock(&DOWNLOAD).error.clear();
}

fn delete_marker() -> Option<PathBuf> {
    data_dir().map(|d| d.join("onnxruntime.delete"))
}

/// Finishes a deletion a loaded runtime held back; called before a runtime is looked for.
pub(crate) fn finish_delete() {
    if let (Some(dir), Some(marker)) = (runtime_dir(), delete_marker())
        && marker.exists()
        && (std::fs::remove_dir_all(&dir).is_ok() || !dir.exists())
    {
        let _ = std::fs::remove_file(marker);
    }
}

fn download(progress: impl Fn(f32), cancel: &AtomicBool) -> Result<(), String> {
    // A new download is wanted: an old deletion must not take it at the next start.
    if let Some(marker) = delete_marker() {
        let _ = std::fs::remove_file(marker);
    }
    let mut queue = Vec::new();
    if wants_runtime() {
        queue.push(&RUNTIME);
    }
    if !model_installed() {
        queue.push(&MODEL);
    }
    let total: u64 = queue.iter().map(|p| p.bytes).sum();
    let mut done = 0;
    for pin in queue {
        let dest = pin_path(pin).ok_or(tr("Cannot write the download: there is no data folder"))?;
        if !fetch(pin, &dest, |got| progress((done + got) as f32 / total as f32), cancel)? {
            return Ok(());
        }
        done += pin.bytes;
        if std::ptr::eq(pin, &RUNTIME) {
            if !install_runtime(&dest, cancel)? {
                return Ok(());
            }
            crate::reprobe();
        }
    }
    Ok(())
}

/// curl and tar. On Windows the copies in System32, never one from PATH (an MSYS tar cannot read
/// zip), started without the console window that would flash up from the GUI app.
fn tool(name: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let mut dir = [0u16; 260];
        // SAFETY: the buffer and its length come from one slice.
        let n = unsafe { ::windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut dir)) } as usize;
        let exe = format!("{name}.exe");
        let path = if n != 0 && n < dir.len() { PathBuf::from(std::ffi::OsString::from_wide(&dir[..n])).join(exe) } else { exe.into() };
        let mut cmd = Command::new(path);
        // CREATE_NO_WINDOW, as unisic-upload's curl.
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        cmd
    }
    #[cfg(not(windows))]
    Command::new(name)
}

/// Waits for `child`, ticking every 100 ms; kills it on a cancel (None) or an error from `tick`.
fn wait(child: &mut Child, cancel: &AtomicBool, mut tick: impl FnMut() -> Result<(), String>) -> Result<Option<ExitStatus>, String> {
    loop {
        let stop = if cancel.load(Ordering::SeqCst) { Ok(None) } else { tick().map(|()| Some(())) };
        if !matches!(stop, Ok(Some(()))) {
            let _ = child.kill();
            let _ = child.wait();
            return stop.map(|_| None);
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn stderr_of(child: &mut Child) -> String {
    let mut out = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut out);
    }
    out.trim().to_owned()
}

const TOO_LARGE: &str = "The download is larger than expected, so it was not kept";

/// One pinned file into `dest` through curl: streamed into a side file, checked, then renamed
/// into place. Ok(false) for a cancel. The side file is curl's stdout, opened here, so no path
/// passes through the argument list Windows' curl may read in the ANSI code page.
fn fetch(pin: &Pin, dest: &Path, progress: impl Fn(u64), cancel: &AtomicBool) -> Result<bool, String> {
    let cannot_write = |e: std::io::Error| arg(tr("Cannot write %1: %2"), &[&dest.display(), &e]);
    std::fs::create_dir_all(dest.parent().unwrap_or(Path::new("/"))).map_err(cannot_write)?;
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let file = std::fs::File::create(&part).map_err(cannot_write)?;
    let watch = file.try_clone().map_err(cannot_write)?;
    let agent = concat!("Unisic/", env!("CARGO_PKG_VERSION"), " (screenshot tool)");
    let spawned = tool("curl")
        // HTTPS only, redirects included; without a byte for a minute it gives up, not for the whole file.
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--speed-limit", "1", "--speed-time", "60", "--max-filesize", &pin.bytes.to_string(), "--user-agent", agent])
        .arg(pin.url)
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(Stdio::piped())
        .spawn();
    let mut curl = match spawned {
        Ok(curl) => curl,
        Err(e) => {
            drop(watch);
            let _ = std::fs::remove_file(&part);
            return Err(arg(tr("Download failed: %1"), &[&if e.kind() == std::io::ErrorKind::NotFound { tr("the curl program was not found").into() } else { e.to_string() }]));
        }
    };
    let status = wait(&mut curl, cancel, || {
        let got = watch.metadata().map_or(0, |m| m.len());
        progress(got.min(pin.bytes));
        if got > pin.bytes { Err(tr(TOO_LARGE).into()) } else { Ok(()) }
    });
    // Windows renames and removes no file a handle of ours still holds.
    drop(watch);
    let checked = match status {
        Ok(None) => {
            let _ = std::fs::remove_file(&part);
            return Ok(false);
        }
        Ok(Some(status)) if status.success() => verify(&part, pin),
        Ok(Some(status)) => Err(curl_error(status.code(), &stderr_of(&mut curl))),
        Err(why) => Err(why),
    };
    match checked.and_then(|()| std::fs::rename(&part, dest).map_err(cannot_write)) {
        Ok(()) => Ok(true),
        Err(why) => {
            let _ = std::fs::remove_file(&part);
            Err(why)
        }
    }
}

fn curl_error(code: Option<i32>, stderr: &str) -> String {
    match code {
        Some(63) => tr(TOO_LARGE).into(),
        Some(28) => tr("Download stopped: nothing arrived for a minute").into(),
        _ => arg(tr("Download failed: %1"), &[&stderr.strip_prefix("curl: ").unwrap_or(stderr)]),
    }
}

/// The file has the pin's size and SHA-256.
fn verify(file: &Path, pin: &Pin) -> Result<(), String> {
    let bad = || tr("The download does not match the expected file, so it was not kept").to_owned();
    if size(file) != pin.bytes {
        return Err(bad());
    }
    let cannot = |e: std::io::Error| arg(tr("Cannot check the download: %1"), &[&e]);
    let mut input = std::fs::File::open(file).map_err(cannot)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = input.read(&mut buf).map_err(cannot)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum == pin.sha256 { Ok(()) } else { Err(bad()) }
}

/// Unpacks the one library from the verified archive by name into a staging folder and renames
/// it into place only once tar succeeded and nobody cancelled, so a failed, killed or cancelled
/// unpack never leaves a half-written library where the probe looks first. tar runs in the
/// archive's folder with relative names: Windows' tar reads its arguments in the ANSI code page,
/// which a user name outside it would not survive.
fn install_runtime(archive: &Path, cancel: &AtomicBool) -> Result<bool, String> {
    let dir = archive.parent().unwrap_or(Path::new("/")).to_path_buf();
    let staging = dir.join(".unpack");
    let _ = std::fs::remove_dir_all(&staging);
    let unpacked = std::fs::create_dir_all(&staging).map_err(|e| e.to_string()).and_then(|()| {
        // bsdtar, Windows' tar, finds the format itself; -z would ask it to compress.
        let mut tar = tool("tar")
            .current_dir(&dir)
            .arg(if cfg!(windows) { "-xf" } else { "-xzf" })
            .arg(archive.file_name().unwrap_or_default())
            .args(["-C", ".unpack", "--strip-components=2", RUNTIME_MEMBER])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        match wait(&mut tar, cancel, || Ok(()))? {
            None => Ok(false),
            Some(status) if status.success() && staging.join(RUNTIME_FILE).exists() => {
                // rename(2) replaces an older copy in one step.
                std::fs::rename(staging.join(RUNTIME_FILE), dir.join(RUNTIME_FILE)).map(|()| true).map_err(|e| e.to_string())
            }
            // tar can fail without a word; that is still a failure.
            Some(status) => Err(Some(stderr_of(&mut tar)).filter(|o| !o.is_empty()).unwrap_or_else(|| arg(tr("tar exited with code %1"), &[&status.code().unwrap_or(-1)]))),
        }
    });
    let _ = std::fs::remove_file(archive);
    let _ = std::fs::remove_dir_all(&staging);
    unpacked.map_err(|why| arg(tr("Cannot unpack ONNX Runtime: %1"), &[&why]))
}

static BUSY: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static RUNNING: Mutex<Option<Arc<RunOptions>>> = Mutex::new(None);
// The session of the last run, kept for the next one; a run takes it out and puts it back.
static IDLE_SESSION: Mutex<Option<Session>> = Mutex::new(None);
static RUNS: AtomicU64 = AtomicU64::new(0);

/// A removal is running somewhere in the app; one at a time.
pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// Stops the run in flight, as closing the editor that started it does.
pub fn stop() {
    STOP.store(true, Ordering::SeqCst);
    if let Some(run) = lock(&RUNNING).as_ref() {
        let _ = run.terminate();
    }
}

fn drop_idle() {
    let idle = lock(&IDLE_SESSION).take();
    drop(idle);
}

/// MemAvailable from /proc/meminfo in MiB; None where there is no such file.
#[cfg(not(windows))]
fn available_mib() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?;
    line.split_whitespace().next()?.parse::<u64>().ok().map(|kib| kib / 1024)
}

/// The physical memory Windows can hand out without paging, standby included, in MiB.
#[cfg(windows)]
fn available_mib() -> Option<u64> {
    use ::windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: a valid MEMORYSTATUSEX with dwLength set, as the call requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullAvailPhys / (1024 * 1024))
}

/// The picture with everything but the subject made transparent. Blocks for seconds; one run
/// at a time. The loaded model stays in memory for a minute after a run, so the next skips the
/// load. Errors are the user's message.
pub fn remove(image: &RgbaImage) -> Result<RgbaImage, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err(tr("Background removal is already running").into());
    }
    let result = remove_now(image);
    BUSY.store(false, Ordering::SeqCst);
    result
}

fn remove_now(image: &RgbaImage) -> Result<RgbaImage, String> {
    #[cfg(target_os = "macos")]
    return crate::vision::remove(image).map_err(|why| {
        eprintln!("unisic-gpui: background removal: Vision: {why}");
        arg(tr("Background removal failed: %1"), &[&why])
    });
    #[allow(unreachable_code)]
    if !ready() {
        return Err(tr("Background removal needs ONNX Runtime and its model - see Settings > Editor").into());
    }
    let need = RUN_MIB.max(MODEL_MIB + image.width() as u64 * image.height() as u64 * CUT_BYTES_PER_PIXEL / (1024 * 1024));
    if let Some(free) = available_mib().filter(|&free| free < need) {
        return Err(arg(
            tr("Background removal needs about %1 GB of free memory and %2 GB is free - close something and try again"),
            &[&format!("{:.1}", need as f64 / 1024.), &format!("{:.1}", free as f64 / 1024.)],
        ));
    }
    STOP.store(false, Ordering::SeqCst);
    let cut = runtime().and_then(|rt| cut_out(&rt.env, image));
    let run = RUNS.fetch_add(1, Ordering::SeqCst) + 1;
    if model_installed() {
        std::thread::spawn(move || {
            std::thread::sleep(IDLE);
            if RUNS.load(Ordering::SeqCst) == run && !busy() {
                drop_idle();
            }
        });
    } else {
        drop_idle();
    }
    cut.map_err(|why| {
        eprintln!("unisic-gpui: background removal: {why}");
        arg(tr("Background removal failed: %1"), &[&why])
    })
}

fn load(env: &ort::environment::Environment) -> Result<Session, String> {
    let path = model_path().ok_or("no data folder")?;
    // No arena: its blocks would stay with the process after the run.
    Session::builder(env)
        .map_err(|e| e.to_string())?
        .with_optimization_level(GraphOptimizationLevel::All)
        .map_err(|e| e.to_string())?
        .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])
        .map_err(|e| e.to_string())?
        .commit_from_file(&path)
        .map_err(|e| e.to_string())
}

/// The 1024 x 1024 alpha mask. Everything ORT allocates is released before it returns, so only
/// the small mask survives into the full-size compositing.
fn mask(env: &ort::environment::Environment, src: &RgbaImage) -> Result<GrayImage, String> {
    let rgb = imageops::resize(src, SIDE, SIDE, imageops::FilterType::Triangle);
    let plane = (SIDE * SIDE) as usize;
    let mut input = vec![0f32; 3 * plane];
    for (i, p) in rgb.pixels().enumerate() {
        for c in 0..3 {
            input[c * plane + i] = (p[c] as f32 / 255. - MEAN[c]) / STD[c];
        }
    }
    drop(rgb);
    let idle = lock(&IDLE_SESSION).take();
    let mut session = match idle {
        Some(s) => s,
        None => load(env)?,
    };
    let run = Arc::new(RunOptions::new().map_err(|e| e.to_string())?);
    {
        let mut running = lock(&RUNNING);
        if STOP.load(Ordering::SeqCst) {
            return Err("stopped".into());
        }
        *running = Some(run.clone());
    }
    let side = SIDE as i64;
    let tensor = Tensor::from_array(([1i64, 3, side, side], input)).map_err(|e| e.to_string());
    let ran = tensor.and_then(|t| session.run_with_options(ort::inputs!["input_image" => t], &*run).map_err(|e| e.to_string()));
    *lock(&RUNNING) = None;
    let mask = ran.and_then(|out| {
        let out = out.get("output_image").ok_or("unexpected model output")?;
        let (shape, logits) = out.try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        if shape[..] != [1, 1, side, side] {
            return Err("unexpected model output".to_owned());
        }
        Ok(GrayImage::from_fn(SIDE, SIDE, |x, y| Luma([(255. / (1. + (-logits[(y * SIDE + x) as usize]).exp()) + 0.5) as u8])))
    });
    if mask.is_ok() {
        let mut idle = lock(&IDLE_SESSION);
        if !STOP.load(Ordering::SeqCst) && idle.is_none() {
            *idle = Some(session);
        }
    }
    mask
}

fn cut_out(env: &ort::environment::Environment, src: &RgbaImage) -> Result<RgbaImage, String> {
    let (w, h) = src.dimensions();
    if w == 0 || h == 0 {
        return Err("empty picture".into());
    }
    let small = mask(env, src)?;
    let mask = imageops::resize(&small, w, h, imageops::FilterType::Triangle);
    let colour: Vec<[f32; 3]> = src.pixels().map(|p| [p[0] as f32 / 255., p[1] as f32 / 255., p[2] as f32 / 255.]).collect();
    let alpha: Vec<f32> = mask.pixels().map(|m| m[0] as f32 / 255.).collect();
    let fg = estimate_foreground(w as usize, h as usize, &colour, &alpha);
    let byte = |v: f32| (v * 255. + 0.5) as u8;
    Ok(RgbaImage::from_fn(w, h, |x, y| {
        let f = fg[(y * w + x) as usize];
        let a = (src.get_pixel(x, y)[3] as u32 * mask.get_pixel(x, y)[0] as u32 + 127) / 255;
        Rgba([byte(f[0]), byte(f[1]), byte(f[2]), a as u8])
    }))
}

fn resize_nearest<T: Copy>(v: &[T], (sw, sh): (usize, usize), (w, h): (usize, usize)) -> Vec<T> {
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let sy = (sh - 1).min(y * sh / h);
        out.extend((0..w).map(|x| v[sy * sw + (sw - 1).min(x * sw / w)]));
    }
    out
}

/// The colour of the subject alone under every pixel the mask leaves partly transparent; keeping
/// the source colour there drags the old background along as a halo round hair and soft edges.
/// Germer et al. 2020, "Fast Multi-Level Foreground Estimation": solves I = aF + (1 - a)B for F
/// and B, smooth where the alpha is, coarse to fine.
fn estimate_foreground(w0: usize, h0: usize, img: &[[f32; 3]], alpha: &[f32]) -> Vec<[f32; 3]> {
    const REG: f32 = 1e-5;
    let levels = ((w0.max(h0) as f64).log2().ceil() as i32).max(1);
    let mut mean = [0f32; 3];
    for p in img {
        for c in 0..3 {
            mean[c] += p[c];
        }
    }
    let mean = mean.map(|m| m / (w0 * h0) as f32);
    let (mut f, mut b, mut at) = (vec![mean], vec![mean], (1, 1));
    for level in 0..=levels {
        let scale = |side: usize| (side as f64).powf(level as f64 / levels as f64).round() as usize;
        let (w, h) = (scale(w0), scale(h0));
        let full = (w, h) == (w0, h0);
        let (small_img, small_alpha);
        let (i, a): (&[[f32; 3]], &[f32]) = if full {
            (img, alpha)
        } else {
            (small_img, small_alpha) = (resize_nearest(img, (w0, h0), (w, h)), resize_nearest(alpha, (w0, h0), (w, h)));
            (&small_img, &small_alpha)
        };
        (f, b) = (resize_nearest(&f, at, (w, h)), resize_nearest(&b, at, (w, h)));
        at = (w, h);
        let iterations = if w <= 32 && h <= 32 { 10 } else { 2 };
        for _ in 0..iterations {
            for y in 0..h {
                for x in 0..w {
                    let a0 = a[y * w + x];
                    let a1 = 1. - a0;
                    let (mut a00, mut a11, a01) = (a0 * a0, a1 * a1, a0 * a1);
                    let (mut b0, mut b1) = ([0f32; 3], [0f32; 3]);
                    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                        let x2 = (x as i64 + dx).clamp(0, w as i64 - 1) as usize;
                        let y2 = (y as i64 + dy).clamp(0, h as i64 - 1) as usize;
                        let da = REG + (a0 - a[y2 * w + x2]).abs();
                        a00 += da;
                        a11 += da;
                        for c in 0..3 {
                            b0[c] += da * f[y2 * w + x2][c];
                            b1[c] += da * b[y2 * w + x2][c];
                        }
                    }
                    let p = i[y * w + x];
                    let inv = 1. / (a00 * a11 - a01 * a01);
                    for c in 0..3 {
                        let (u, v) = (b0[c] + a0 * p[c], b1[c] + a1 * p[c]);
                        f[y * w + x][c] = (inv * (a11 * u - a01 * v)).clamp(0., 1.);
                        b[y * w + x][c] = (inv * (a00 * v - a01 * u)).clamp(0., 1.);
                    }
                }
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_foreground_under_a_soft_edge_loses_the_old_background() {
        // Red subject, blue background, and a seam where the picture is half of each.
        let (red, blue) = ([1., 0., 0.], [0., 0., 1.]);
        let alpha: Vec<f32> = (0..24).map(|x| if x < 10 { 1. } else if x < 14 { 0.5 } else { 0. }).collect();
        let img: Vec<[f32; 3]> = alpha.iter().map(|&a| [a * red[0] + (1. - a) * blue[0], 0., a * red[2] + (1. - a) * blue[2]]).collect();
        let fg = estimate_foreground(24, 1, &img, &alpha);
        for x in 10..14 {
            assert!(fg[x][0] > 0.9 && fg[x][2] < 0.1, "x {x}: {:?}", fg[x]);
        }
        // Where the subject is opaque it keeps its own colour.
        assert!(fg[3][0] > 0.99 && fg[3][2] < 0.01);
    }

    #[test]
    fn the_status_lines_say_what_is_there_and_what_comes_with_the_download() {
        assert_eq!(describe(true, "ONNX Runtime 1.26.0", true, true), "ONNX Runtime 1.26.0\nModel: downloaded");
        assert_eq!(describe(false, "", true, false), "ONNX Runtime: not installed, it is downloaded with the model\nModel: not downloaded");
        let old = "ONNX Runtime 1.22.0 is too old, 1.25 or newer is needed";
        assert_eq!(describe(false, old, true, false), format!("{old}; a newer one is downloaded with the model\nModel: not downloaded"));
        assert_eq!(describe(false, old, false, true), format!("{old}\nModel: downloaded"));
        assert_eq!(describe(false, "", false, false), "ONNX Runtime: not installed - install the onnxruntime package from your distribution\nModel: not downloaded");
    }

    #[test]
    fn a_download_is_kept_only_with_the_pinned_size_and_hash() {
        let file = std::env::temp_dir().join(format!("unisic-pin-test-{}", std::process::id()));
        std::fs::write(&file, b"abc").unwrap();
        let sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(verify(&file, &Pin { url: "", bytes: 3, sha256 }), Ok(()));
        assert!(verify(&file, &Pin { url: "", bytes: 4, sha256 }).is_err());
        assert!(verify(&file, &Pin { url: "", bytes: 3, sha256: &MODEL.sha256 }).is_err());
        let _ = std::fs::remove_file(&file);
        assert_eq!(curl_error(Some(63), ""), TOO_LARGE);
        assert!(unisic_i18n::known("", "", TOO_LARGE));
        assert_eq!(curl_error(Some(28), ""), "Download stopped: nothing arrived for a minute");
        assert_eq!(curl_error(Some(22), "curl: (22) The requested URL returned error: 404"), "Download failed: (22) The requested URL returned error: 404");
    }

    // Downloads 181 MB and needs 2.2 GB free: run by hand with UNISIC_GPUI_DATA set to a scratch
    // folder and UNISIC_BG_SAMPLE naming a picture.
    #[test]
    #[ignore]
    fn the_real_model_cuts_out_a_subject() {
        assert!(std::env::var_os("UNISIC_GPUI_DATA").is_some(), "set UNISIC_GPUI_DATA to a scratch folder");
        assert!(start_download());
        while download_state().running {
            std::thread::sleep(Duration::from_millis(500));
        }
        assert_eq!(download_state().error, "");
        assert!(ready(), "{}", status_text());
        let sample = image::open(std::env::var("UNISIC_BG_SAMPLE").expect("UNISIC_BG_SAMPLE")).unwrap().to_rgba8();
        let cut = remove(&sample).unwrap();
        assert_eq!(cut.dimensions(), sample.dimensions());
        let clear = cut.pixels().filter(|p| p[3] == 0).count();
        assert!(clear > 0 && clear < cut.pixels().len(), "{clear} transparent pixels");
        cut.save(std::env::temp_dir().join("unisic-bg-cut.png")).unwrap();
        // The runtime this machine may not need: fetched, unpacked and loadable all the same.
        // Windows cannot replace a library this process loaded, and a fetched one ran above.
        if cfg!(windows) && downloaded_runtime().is_some_and(|p| p.exists()) {
            return;
        }
        let archive = pin_path(&RUNTIME).unwrap();
        assert_eq!(fetch(&RUNTIME, &archive, |_| {}, &AtomicBool::new(false)), Ok(true));
        assert_eq!(install_runtime(&archive, &AtomicBool::new(false)), Ok(true));
        assert!(!archive.exists());
        let (_, version) = crate::version_of(&downloaded_runtime().unwrap()).unwrap();
        assert_eq!(version, "1.31.1");
    }
}
