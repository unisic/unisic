// The transport. Every transfer is one `curl` child: the destination's secrets go to
// it through a config on stdin, never through argv, which any local user can read in
// /proc/<pid>/cmdline for as long as the transfer runs.
use crate::{
    Destination, curl_target_url, encode,
    extract::{curl_error_text, extract_url, head, leaf, percent_across, s3_error, server_error_message},
    host_of, is_loopback, request_url_with_file_name, sanitize_file_name,
};
use base64::Engine;
use unisic_i18n::{arg, tr};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

// The two squares of the test image: the palette's Secondary and Accent, so the file
// is recognisably Unisic in a server's listing. Mirrored from unisic-kit's theme by
// hand, because this crate has no UI dependency.
const TEST_TILE_SECONDARY: [u8; 4] = [0x2E, 0x23, 0x6C, 0xFF];
const TEST_TILE_ACCENT: [u8; 4] = [0xC8, 0xAC, 0xD6, 0xFF];

// Ceilings on a whole transfer, on top of curl's own stall check: some builds do not
// apply --speed-time while stuck in a handshake. A test moves a few hundred bytes
// with someone watching "Testing…", so it gives up sooner.
pub(crate) const CAPTURE_CEILING: Duration = Duration::from_secs(30 * 60);
const TEST_CEILING: Duration = Duration::from_secs(60);

// An answer is a link or a short JSON document; more than this is not read.
const MAX_ANSWER: u64 = 1 << 20;

const CANCELED: &str = "Upload canceled";

/// What is uploaded: a file on disk, read by curl itself and never loaded whole, or
/// bytes in memory.
#[derive(Clone, Debug)]
pub enum Payload {
    File(PathBuf),
    Data { bytes: Vec<u8>, name: String, mime: String },
}

/// One upload as seen from outside: its progress, and the way to stop it. Share it
/// (an `Arc`) between the thread that uploads and the one that watches.
#[derive(Default)]
pub struct Job {
    canceled: AtomicBool,
    // Per mille plus one; 0 is "not known yet". IN_FLIGHT holds it while `upload_to` runs.
    progress: Arc<AtomicU32>,
    pid: AtomicU32,
    // Where in the whole the running transfer starts and how much of it that is, for a
    // file that goes in parts.
    share: Mutex<Option<(f32, f32)>>,
}

// The capture uploads under way, by their jobs' progress. A server test is not one.
static IN_FLIGHT: Mutex<Vec<Arc<AtomicU32>>> = Mutex::new(Vec::new());

/// UploadManager's busy and progress: None while no capture upload runs, else how far
/// the running ones are, Some(None) while none of them knows.
pub fn in_flight() -> Option<Option<f32>> {
    summed(&IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner()))
}

// shortcut: the mean of the transfers' fractions, where the original weighs them by bytes;
// curl's bar gives no byte counts. Parse -w or --progress-meter output if it ever matters.
pub(crate) fn summed(running: &[Arc<AtomicU32>]) -> Option<Option<f32>> {
    let known: Vec<f32> = running.iter().filter_map(|p| p.load(Ordering::Relaxed).checked_sub(1)).map(|p| p as f32 / 1000.).collect();
    (!running.is_empty()).then(|| (!known.is_empty()).then(|| known.iter().sum::<f32>() / known.len() as f32))
}

/// Counts a chain in IN_FLIGHT until it is dropped.
struct Counted(Arc<AtomicU32>);

impl Counted {
    fn new(job: &Job) -> Self {
        IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner()).push(job.progress.clone());
        crate::activity::begin();
        Counted(job.progress.clone())
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        let mut running = IN_FLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = running.iter().position(|p| Arc::ptr_eq(p, &self.0)) {
            running.remove(i);
        }
    }
}

impl Job {
    /// Stops the transfer under way (its curl is killed) and starts no further server.
    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::SeqCst);
    }

    pub fn canceled(&self) -> bool {
        self.canceled.load(Ordering::SeqCst)
    }

    /// 0..1 of the transfer under way, None while nothing is known.
    pub fn progress(&self) -> Option<f32> {
        self.progress.load(Ordering::Relaxed).checked_sub(1).map(|p| p as f32 / 1000.)
    }

    /// Counts the transfers from here on as this much of the whole, from `start` on.
    pub(crate) fn part(&self, share: Option<(f32, f32)>) {
        *self.share.lock().unwrap_or_else(|e| e.into_inner()) = share;
    }

    fn moved(&self, percent: f32) {
        let (start, len) = self.share.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or((0., 1.));
        self.progress.store(((start + percent.clamp(0., 100.) / 100. * len) * 1000.) as u32 + 1, Ordering::Relaxed);
    }

    /// The curl process of the last transfer, 0 before the first one.
    pub fn pid(&self) -> u32 {
        self.pid.load(Ordering::Relaxed)
    }
}

/// A finished upload.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uploaded {
    /// Empty for a file server with neither an extractor nor a public URL base.
    pub url: String,
    pub delete_url: String,
    pub thumbnail_url: String,
    /// The server that took it.
    pub server: String,
    /// "name: error" of each server of the chain that failed before this one.
    pub failed: Vec<String>,
}

/// The curl program on PATH; None when it is not installed. Uploads then fail with a
/// message saying so, and the Servers page shows it before anyone tries.
pub fn find_curl() -> Option<PathBuf> {
    find_in(&std::env::var_os("PATH")?, "curl")
}

pub(crate) fn find_in(path: &std::ffi::OsStr, program: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|dir| dir.join(program).with_extension(std::env::consts::EXE_EXTENSION))
        .find(|p| p.is_file())
}

pub(crate) const NO_CURL: &str = "The curl program was not found. Install curl: Unisic uploads through it.";

/// One line of a curl -K config. curl reads it line by line, so a newline inside a
/// value would inject options ("output = ..."); quotes and backslashes must survive.
pub(crate) fn config_line(option: &str, value: &str) -> String {
    let value = value.replace(['\r', '\n'], "").replace('\\', "\\\\").replace('"', "\\\"");
    format!("{option} = \"{value}\"\n")
}

/// A file that lives as long as the transfer that reads it. Owner-only.
pub(crate) struct Staged(pub(crate) PathBuf);

impl Staged {
    pub(crate) fn new(bytes: &[u8]) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "unisic-upload-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = std::fs::OpenOptions::new();
        // create_new: a name someone else put there (a link, in a shared /tmp) is refused.
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // A short write would upload a truncated file and still report a link.
        let mut file = options.open(&path).map_err(|e| format!("{}: {e}", tr("Cannot create temp file")))?;
        let staged = Self(path);
        file.write_all(bytes).and_then(|()| file.flush()).map_err(|e| format!("{}: {e}", tr("Cannot write temp file")))?;
        Ok(staged)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn mime_for(name: &str) -> &'static str {
    match Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "txt" | "log" => "text/plain",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

pub(crate) struct Request {
    /// Fixed flags only: nothing of the destination is in here.
    pub args: Vec<String>,
    /// The -K config fed on stdin: address, login, headers, the file.
    pub config: String,
    /// Where the request goes, for the loopback checks.
    pub target: String,
    pub s3: bool,
    pub _body: Option<Staged>,
}

/// The curl invocation for one destination and one file. Refuses what cannot be sent
/// before anything is read or staged.
pub(crate) fn build(dest: &Destination, file: &Path, name: &str, mime: &str, test: bool) -> Result<Request, String> {
    let curl_kind = dest.is_curl();
    let target = if curl_kind {
        curl_target_url(dest.request_url.trim(), name)
    } else {
        request_url_with_file_name(dest.request_url.trim(), name)
    };
    let s3_region = dest.s3_region.trim();
    let s3 = curl_kind && !s3_region.is_empty();
    let host = host_of(&target);
    let loopback = is_loopback(&host);
    // A signed PUT over plain http shows the access key id and the file to anyone on
    // the path. Checked here too: an imported file never passes through the form.
    if s3 && !loopback && !target.to_ascii_lowercase().starts_with("https://") {
        return Err(tr("An S3 address must start with https://").into());
    }
    // --proto: the address is user-editable and importable, and curl would otherwise
    // "upload" to file:///. -g: a '[' or '{' in the address is not a glob.
    // --speed-*: a server that accepts the connection and then goes quiet ends the
    // transfer; one that keeps moving bytes, however slowly, does not.
    let stall = if test || curl_kind { "60" } else { "120" };
    let mut args: Vec<String> =
        ["-S", "-#", "--fail-with-body", "-g", "--connect-timeout", "30", "--speed-limit", "1", "--speed-time", stall]
            .map(String::from)
            .into();
    args.extend(["--proto".into(), if curl_kind { "=ftp,ftps,sftp,http,https" } else { "=http,https" }.into()]);
    if !curl_kind {
        // An https server is not followed down to http: its headers would go out in clear.
        let redir = if target.starts_with("https://") { "=https" } else { "=http,https" };
        args.extend(["--location".into(), "--proto-redir".into(), redir.into()]);
    }
    // Only on the destination's own opt-in: skipping host-key verification lets
    // anyone in between take the file.
    if dest.insecure && target.starts_with("sftp://") {
        args.push("--insecure".into());
    }
    args.extend(["-K".into(), "-".into()]);

    let mut config = config_line("url", &target);
    let mut has_content_type = false;
    for (key, value) in &dest.headers {
        config += &config_line("header", &format!("{key}: {}", leaf(value)));
        has_content_type |= key.eq_ignore_ascii_case("Content-Type");
    }
    // A proxy from the environment cannot reach this machine's loopback.
    if loopback {
        config += &config_line("noproxy", &host);
    }
    let path = file.to_string_lossy();
    let mut body = None;
    if curl_kind {
        if !dest.user.is_empty() {
            config += &config_line("user", &dest.user);
        }
        if s3 {
            config += &config_line("aws-sigv4", &format!("aws:amz:{s3_region}:s3"));
            // Without it the object is binary/octet-stream and a browser downloads
            // the link instead of showing the picture.
            if !has_content_type && !mime.is_empty() {
                config += &config_line("header", &format!("Content-Type: {mime}"));
            }
        }
        config += &config_line("upload-file", &path);
    } else {
        // The verb comes from an imported file and would go raw into the request line.
        let method = dest.method.to_ascii_uppercase();
        let valid = (1..=16).contains(&method.len()) && method.bytes().all(|b| b.is_ascii_uppercase());
        if valid && method != "POST" {
            config += &config_line("request", &method);
        }
        if dest.body.eq_ignore_ascii_case("json") {
            // $base64$ needs the bytes in memory, also for a file: the file, its base64
            // and the payload are about 3.7 times its size, so a large one is refused.
            if std::fs::metadata(file).is_ok_and(|m| m.len() > 64 * 1024 * 1024) {
                return Err(arg(tr("%1 is too large for a JSON-body server"), &[&name]));
            }
            let bytes = std::fs::read(file).map_err(|_| arg(tr("Cannot read %1"), &[&name]))?;
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            let payload = dest
                .data
                .split("$base64$")
                .map(|part| part.replace("$filename$", &sanitize_file_name(name)).replace("$mime$", mime))
                .collect::<Vec<_>>()
                .join(&b64);
            let staged = Staged::new(payload.as_bytes())?;
            if !has_content_type {
                config += &config_line("header", "Content-Type: application/json");
            }
            config += &config_line("data-binary", &format!("@{}", staged.0.to_string_lossy()));
            body = Some(staged);
        } else {
            // curl builds the multipart body and streams the file part from disk.
            // shortcut: a form field name cannot hold '=', curl splits name from value
            // at the first one; upgrade to a hand-built body if a host ever needs it.
            let field = |name: &str| sanitize_file_name(name).replace('=', "");
            for (key, value) in &dest.arguments {
                let key = if dest.is_vgy_me() && key.eq_ignore_ascii_case("userkey") { "userkey" } else { key };
                config += &config_line("form-string", &format!("{}={}", field(key), leaf(value)));
            }
            let form_name = if dest.file_form_name.is_empty() { "file" } else { &dest.file_form_name };
            let quoted = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let mime: String = mime.chars().filter(|c| c.is_ascii_alphanumeric() || "/+.-".contains(*c)).collect();
            config += &config_line(
                "form",
                &format!(
                    r#"{}=@"{}";filename="{}";type={mime}"#,
                    field(form_name),
                    quoted(&path),
                    quoted(&sanitize_file_name(name))
                ),
            );
        }
    }
    Ok(Request { args, config, target, s3, _body: body })
}

/// The app may quit mid-transfer, where no destructor runs: the kernel then stops the
/// child (it watches the spawning thread, which must wait for it). Linux only:
/// elsewhere such a curl runs on to its own timeouts.
pub fn die_with_parent(command: &mut Command) {
    #[cfg(target_os = "linux")]
    unsafe {
        // SAFETY: prctl is async-signal-safe and touches nothing of the parent's.
        std::os::unix::process::CommandExt::pre_exec(command, || {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = command;
}

// Kills and reaps the child on every way out of `run`, a panic included.
struct Reap(Child);

impl Drop for Reap {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) struct Output {
    pub code: Option<i32>,
    pub body: Vec<u8>,
    pub stderr: String,
}

/// UNISIC_UPLOAD_LOCAL=1 (and every test of this crate): refuse any address that
/// is not this machine's loopback, so a dev run can never put a file on a real host.
fn local_only() -> bool {
    cfg!(test) || std::env::var_os("UNISIC_UPLOAD_LOCAL").is_some()
}

/// Runs curl to its end, or kills it: on `job.cancel()`, and at `ceiling`.
pub(crate) fn run(
    program: &Path,
    args: &[String],
    config: &str,
    target: &str,
    job: &Job,
    ceiling: Duration,
) -> Result<Output, String> {
    if local_only() && !is_loopback(&host_of(target)) {
        return Err("Refused: only local addresses are allowed in this run (UNISIC_UPLOAD_LOCAL)".into());
    }
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Without it a console window flashes up for each upload of the GUI app.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    die_with_parent(&mut command);
    let child = command.spawn().map_err(|e| arg(tr("Could not run curl (%1). Is it installed?"), &[&e]))?;
    job.pid.store(child.id(), Ordering::Relaxed);
    if job.share.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        job.progress.store(0, Ordering::Relaxed);
    }
    let mut child = Reap(child);
    let (stdin, stdout, mut stderr) = (child.0.stdin.take(), child.0.stdout.take(), child.0.stderr.take());
    // curl reads the whole config before it writes anything, so this cannot deadlock;
    // dropping the pipe is its end of file. A curl that died already is told below.
    if let Some(mut stdin) = stdin {
        let _ = stdin.write_all(config.as_bytes());
    }
    let started = Instant::now();
    std::thread::scope(|scope| {
        let body = scope.spawn(move || {
            let mut body = Vec::new();
            if let Some(mut out) = stdout {
                let _ = (&mut out).take(MAX_ANSWER).read_to_end(&mut body);
                let _ = std::io::copy(&mut out, &mut std::io::sink());
            }
            body
        });
        let errors = scope.spawn(move || {
            let (mut text, mut chunk, mut cut) = (Vec::new(), [0u8; 4096], Vec::new());
            while let Some(n) = stderr.as_mut().and_then(|e| e.read(&mut chunk).ok()).filter(|n| *n > 0) {
                // The -# bar: the percentages are the progress, the rest the error.
                if let Some(p) = percent_across(&mut cut, &chunk[..n]) {
                    job.moved(p);
                }
                if text.len() < MAX_ANSWER as usize {
                    text.extend_from_slice(&chunk[..n]);
                }
            }
            String::from_utf8_lossy(&text).into_owned()
        });
        let ended = loop {
            match child.0.try_wait() {
                Ok(Some(status)) => break Ok(status.code()),
                Ok(None) if job.canceled() => break Err(tr(CANCELED).to_string()),
                Ok(None) if started.elapsed() > ceiling => {
                    break Err(arg(tr("The server did not finish within %1 s; the upload was stopped"), &[&ceiling.as_secs()]));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(e) => break Err(arg(tr("Lost track of curl: %1"), &[&e])),
            }
        };
        // Killed and reaped before the readers are joined: their pipes close with it.
        drop(child);
        let (body, stderr) = (body.join().unwrap_or_default(), errors.join().unwrap_or_default());
        ended.map(|code| Output { code, body, stderr })
    })
}

/// Why `dest` would certainly be refused, said before the upload is spent on it.
fn refusal(dest: &Destination, payload: &Payload, test: bool) -> Option<String> {
    if dest.request_url.trim().is_empty() {
        return Some(tr("Enter a request URL first.").into());
    }
    let size = match payload {
        Payload::File(path) => std::fs::metadata(path).map_or(0, |m| m.len()),
        Payload::Data { bytes, .. } => bytes.len() as u64,
    };
    if let Some((_, most)) = dest.size_limit().filter(|(limit, _)| size > *limit) {
        let size = format!("{:.0} MB", size as f64 / 1e6);
        return Some(arg(tr("The file is %1, %2 takes at most %3"), &[&size, &dest.name, &most]));
    }
    let imgur = dest.is_imgur() && dest.imgur_client_id().is_empty();
    let vgy = dest.is_vgy_me() && dest.vgy_me_user_key().is_empty();
    Some(match (imgur, vgy, test) {
        (true, _, true) => tr("Imgur needs your own Client-ID. Paste it into the field above, then test again.").into(),
        (true, _, false) => arg(tr("Imgur needs your own Client-ID. Register a free application at https://api.imgur.com/oauth2/addclient \
             (\"Anonymous usage without user authorization\"), then paste the Client-ID into Servers → %1 → Edit."), &[&dest.name]),
        (_, true, true) => tr("vgy.me requires a user key. Paste it into the field above, then test again.").into(),
        (_, true, false) => arg(
            tr("vgy.me requires a user key. Log in to https://vgy.me/account/details#userkeys to find your key, \
                then paste it into Destinations → %1 → Edit."),
            &[&dest.name],
        ),
        _ => return None,
    })
}

fn send(dest: &Destination, payload: &Payload, job: &Job, test: bool) -> Result<Uploaded, String> {
    if let Some(why) = refusal(dest, payload, test) {
        return Err(why);
    }
    let curl = find_curl().ok_or(NO_CURL)?;
    let (staged, name, mime);
    let file = match payload {
        Payload::File(path) => {
            // Regular files only, and no link: what is sent is the file that was named.
            if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
                return Err(arg(tr("Cannot read %1"), &[&path.display()]));
            }
            name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            mime = mime_for(&name).to_string();
            // Absolute: curl takes "-" and "." as stdin.
            std::path::absolute(path).map_err(|_| arg(tr("Cannot read %1"), &[&path.display()]))?
        }
        Payload::Data { bytes, name: n, mime: m } => {
            (name, mime) = (n.clone(), m.clone());
            staged = Staged::new(bytes)?;
            staged.0.clone()
        }
    };
    // Cloudflare ends a request at 100 MB, and a Funic behind it takes the file in parts.
    if let Some(funic) = crate::funic::Server::of(dest)
        && std::fs::metadata(&file).is_ok_and(|m| m.len() > crate::funic::LARGE)
    {
        let sent = funic.send_parts(&file, &sanitize_file_name(&name), &mime, job);
        job.part(None);
        if let Some((request, out)) = sent? {
            return answer(dest, &request, &name, out);
        }
    }
    let request = build(dest, &file, &name, &mime, test)?;
    let ceiling = if test { TEST_CEILING } else { CAPTURE_CEILING };
    let out = run(&curl, &request.args, &request.config, &request.target, job, ceiling)?;
    answer(dest, &request, &name, out)
}

/// The links out of a finished transfer, or an error that says what the server said.
fn answer(dest: &Destination, request: &Request, name: &str, out: Output) -> Result<Uploaded, String> {
    let Output { code, body, stderr } = out;
    if code != Some(0) {
        let mut err = curl_error_text(&stderr);
        if err.is_empty() {
            err = code.map_or("curl was stopped".to_string(), |c| format!("curl exited with code {c}"));
        }
        let said = if request.s3 { s3_error(&body) } else { server_error_message(&body) };
        let said = match said {
            said if !said.is_empty() => said,
            // A page made for a browser, as a proxy answers with: its markup says nothing here.
            _ if body.trim_ascii_start().starts_with(b"<") => String::new(),
            _ => head(&body, 300),
        };
        if said.is_empty() && err.trim_end().ends_with("413") {
            return Err(tr("The file is too large for this server or the proxy in front of it").into());
        }
        return Err(if said.is_empty() { err } else { format!("{err}: {said}") });
    }
    let extract = |spec: &str| {
        let url = extract_url(spec, &body);
        if dest.url_replace.is_empty() { url } else { url.replace(&dest.url_replace, &dest.url_replace_with) }
    };
    let links = |url: String| Uploaded {
        url,
        delete_url: extract_url(&dest.deletion_url_path, &body),
        thumbnail_url: extract_url(&dest.thumbnail_url_path, &body),
        ..Default::default()
    };
    // An extractor wins: it is the one the user typed. An http server always has
    // one to answer to; a file server may have none.
    if !dest.is_curl() || !dest.url_path.is_empty() {
        let url = crate::funic::own_link(dest, &body).unwrap_or_else(|| extract(&dest.url_path));
        // A plain-text server says why it refused in the place of the link.
        if url.split("://").next().is_some_and(|start| start.contains(char::is_whitespace)) {
            return Err(arg(tr("Server reported error: %1"), &[&head(url.as_bytes(), 300)]));
        }
        if !url.is_empty() {
            return Ok(links(url));
        }
        let flagged = serde_json::from_slice::<serde_json::Value>(&body)
            .is_ok_and(|v| v.get("error").and_then(|e| e.as_bool()) == Some(true));
        let said = server_error_message(&body);
        return Err(if flagged && !said.is_empty() {
            arg(tr("Server reported error: %1"), &[&said])
        } else {
            arg(tr("Upload succeeded but no URL found in response: %1"), &[&head(&body, 300)])
        });
    }
    Ok(links(if !dest.public_url_base.is_empty() {
        format!("{}/{}", dest.public_url_base.trim_end_matches('/'), encode(&sanitize_file_name(name)))
    } else if request.s3 {
        // The object's own address: the link, for a bucket that is public.
        request.target.clone()
    } else {
        String::new()
    }))
}

/// Uploads to exactly `names`, in this order, each tried only after the one before it
/// failed. Reads no option: a server picked by hand (`[name]`) is never swapped for
/// another. A name that is not in `destinations` fails its turn.
pub fn upload_to(
    destinations: &[Destination],
    names: &[String],
    payload: &Payload,
    job: &Job,
) -> Result<Uploaded, String> {
    if names.is_empty() {
        return Err(tr("No upload server configured").into());
    }
    // Said once, not by every server of the chain in turn.
    if let Payload::File(path) = payload
        && !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
    {
        return Err(arg(tr("Cannot read %1"), &[&path.display()]));
    }
    let _counted = Counted::new(job);
    let mut failed = Vec::new();
    for name in names {
        if job.canceled() {
            return Err(tr(CANCELED).into());
        }
        let sent = match destinations.iter().find(|d| d.name == *name) {
            Some(dest) => send(dest, payload, job, false),
            None => Err(arg(tr("Upload server \"%1\" no longer exists"), &[&name])),
        };
        match sent {
            Ok(done) => return Ok(Uploaded { server: name.clone(), failed, ..done }),
            Err(_) if job.canceled() => return Err(tr(CANCELED).into()),
            // A lone server's error reaches the caller untouched.
            Err(e) if names.len() == 1 => return Err(e),
            Err(e) => failed.push(arg(tr("%1: %2"), &[&name, &e])),
        }
    }
    Err(failed.join("; "))
}

/// Tries a destination that need not be saved: a generated 64 px checkerboard PNG goes
/// through the same path a capture takes, and the link comes back (empty for a file
/// server with no public address). Nothing is written to the store. A curl
/// destination really gets `unisic-test.png`, and nothing here can delete it again.
pub fn test_destination(dest: &Destination, job: &Job) -> Result<String, String> {
    let tile = image::RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba(if (x / 16 + y / 16) % 2 == 1 { TEST_TILE_SECONDARY } else { TEST_TILE_ACCENT })
    });
    let mut png = Vec::new();
    tile.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    let payload = Payload::Data { bytes: png, name: "unisic-test.png".into(), mime: "image/png".into() };
    send(dest, &payload, job, true).map(|done| done.url)
}

/// The service's plain-text answer as the short link: one https address on the
/// service's own host, from a request that succeeded. Otherwise the reason, which is
/// is.gd's "Error: " text or empty (TinyURL says only "Error").
pub fn parse_shorten_reply(service: &str, ok: bool, body: &[u8]) -> Result<String, String> {
    let text = head(body, 512);
    let host = if service == "tinyurl" { "tinyurl.com" } else { "is.gd" };
    // No whitespace: several lines or a page of HTML can never pass for a link.
    let link = Some(&text).filter(|t| !t.contains(char::is_whitespace)).and_then(|t| url::Url::parse(t).ok());
    if ok && link.is_some_and(|l| l.scheme() == "https" && l.host_str() == Some(host) && l.path().len() > 1) {
        return Ok(text);
    }
    Err(text.strip_prefix("Error: ").map(|e| e.chars().take(200).collect()).unwrap_or_default())
}

/// Shortens `url` through `service`: "tinyurl" for TinyURL, anything else is.gd. Only
/// on request: the service, a third party, sees every address it shortens.
pub fn shorten(service: &str, url: &str) -> Result<String, String> {
    // TinyURL's keyless form is not in its documented API, which needs an account.
    let api = if service == "tinyurl" {
        "https://tinyurl.com/api-create.php?"
    } else {
        "https://is.gd/create.php?format=simple&"
    };
    shorten_at(api, service, url)
}

pub(crate) fn shorten_at(api: &str, service: &str, url: &str) -> Result<String, String> {
    let curl = find_curl().ok_or(NO_CURL)?;
    let target = format!("{api}url={}", encode(url));
    // A short link is a nicety: 15 s is the most it may delay the full one. Both
    // services answer with one line; anything much larger is not that answer.
    let args = ["-sS", "--fail-with-body", "--proto", "=http,https", "--max-time", "15", "--max-filesize", "4096", "-K", "-"]
        .map(String::from);
    let out = run(&curl, &args, &config_line("url", &target), &target, &Job::default(), Duration::from_secs(20))?;
    parse_shorten_reply(service, out.code == Some(0), &out.body).map_err(|said| {
        let curl_said = curl_error_text(&out.stderr);
        if !said.is_empty() {
            said
        } else if !curl_said.is_empty() {
            curl_said
        } else {
            "no usable answer".into()
        }
    })
}

/// One https GET, redirects followed: the HTTP status and at most `limit` bytes of the
/// body. Err only when no answer came. The headers go through the config on stdin, so
/// an API key never shows in argv; curl drops an Authorization header on a redirect to
/// another host.
pub fn get(url: &str, headers: &[&str], limit: u64) -> Result<(u16, Vec<u8>), String> {
    let curl = find_curl().ok_or(NO_CURL)?;
    let body = Staged::new(&[])?;
    // The test server is plain http on loopback, which run() alone lets a test reach.
    let proto = if cfg!(test) { "=http,https" } else { "=https" };
    let mut args = ["-sS", "-L", "--proto", proto, "--proto-redir", proto, "--max-time", "15", "-w", "%{http_code}", "-K", "-"].map(String::from).to_vec();
    args.extend(["--max-filesize".into(), limit.to_string(), "-o".into(), body.0.to_string_lossy().into_owned()]);
    let mut config = config_line("url", url);
    for header in headers {
        config += &config_line("header", header);
    }
    let out = run(&curl, &args, &config, url, &Job::default(), Duration::from_secs(20))?;
    if out.code != Some(0) {
        let said = curl_error_text(&out.stderr);
        return Err(if said.is_empty() { format!("curl ended with {:?}", out.code) } else { said });
    }
    let status = String::from_utf8_lossy(&out.body).trim().parse().map_err(|_| "no HTTP status".to_string())?;
    let mut bytes = Vec::new();
    std::fs::File::open(&body.0).and_then(|f| f.take(limit).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
    Ok((status, bytes))
}
