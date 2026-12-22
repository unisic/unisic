// Transfers, through the curl program: the tree has no HTTP client. Every one is https,
// bounded in size and in time, and curl gets an argument list, never a shell string.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use sha2::Digest;
use unisic_i18n::tr;

const USER_AGENT: &str = concat!("Unisic/", env!("CARGO_PKG_VERSION"), " (screenshot tool)");
/// The original's transfer timeout for the feed.
const SMALL_SECS: u64 = 30;
/// A download ends after an hour whatever its speed, and after a minute without a byte.
const DOWNLOAD_SECS: u64 = 3600;
const STALL_SECS: u64 = 60;

/// What curl may speak for `url`: https, to the end of every redirect. A dev build,
/// which can install nothing, may also read a test server on loopback. None: refused.
pub fn protocols(url: &str) -> Option<&'static str> {
    if url.starts_with("https://") {
        return Some("=https");
    }
    // Digits up to the first slash: "127.0.0.1:1@host" would be another machine.
    let port = url.strip_prefix("http://127.0.0.1:")?.split('/').next()?;
    (cfg!(debug_assertions) && !port.is_empty() && port.chars().all(|c| c.is_ascii_digit())).then_some("=http")
}

fn curl(url: &str, secs: u64, limit: u64) -> Result<Command, String> {
    let proto = protocols(url).ok_or(tr("only https addresses are read"))?;
    let program = unisic_upload::find_curl().ok_or(tr("the curl program was not found"))?;
    let mut cmd = Command::new(program);
    unisic_upload::die_with_parent(&mut cmd);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    // -q first: no ~/.curlrc. --globoff: brackets in a release's address are not a range.
    cmd.args(["-q", "-sS", "-L", "--globoff", "--proto", proto, "--proto-redir", proto, "-A", USER_AGENT]);
    cmd.args(["--max-time", &secs.to_string(), "--max-filesize", &limit.to_string()]);
    cmd.stdin(Stdio::null()).stderr(Stdio::piped());
    Ok(cmd)
}

/// curl's own words for a failed transfer, without its "curl: (28) " start.
fn said(stderr: Option<std::process::ChildStderr>, code: Option<i32>) -> String {
    let mut text = String::new();
    if let Some(err) = stderr {
        let _ = err.take(4096).read_to_string(&mut text);
    }
    let line = text.lines().last().unwrap_or_default().trim();
    let line = line.strip_prefix("curl: ").and_then(|l| l.split_once(") ")).map_or(line, |(_, rest)| rest);
    if line.is_empty() { format!("curl ended with {code:?}") } else { line.to_owned() }
}

/// GET of a small text: the HTTP status and at most `limit` bytes of body.
pub fn get(url: &str, accept: Option<&str>, limit: u64) -> Result<(u16, Vec<u8>), String> {
    let mut cmd = curl(url, SMALL_SECS, limit)?;
    if let Some(accept) = accept {
        cmd.args(["-H", &format!("Accept: {accept}")]);
    }
    cmd.args(["-w", "\n%{http_code}", "--url", url]).stdout(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    // An older curl's --max-filesize sees only a declared length: the read itself
    // stops a longer answer. A newer one counts the bytes and ends with 63.
    let read = child.stdout.take().map(|pipe| pipe.take(limit + 16).read_to_end(&mut out));
    if out.len() as u64 >= limit + 16 {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if out.len() as u64 >= limit + 16 || status.code() == Some(63) {
        return Err(tr("the answer is too large").into());
    }
    if !status.success() || !matches!(read, Some(Ok(_))) {
        return Err(said(child.stderr.take(), status.code()));
    }
    let cut = out.iter().rposition(|b| *b == b'\n').ok_or("no HTTP status")?;
    let code = std::str::from_utf8(&out[cut + 1..]).ok().and_then(|s| s.trim().parse().ok()).ok_or("no HTTP status")?;
    out.truncate(cut);
    Ok((code, out))
}

/// Streams `url` into `file`, which the caller created: curl gets the open file, not a
/// path. `progress` holds the done part as f32 bits. Ends curl when the file passes
/// `size`, when the time is up, and curl ends itself after a minute without a byte.
pub fn download(url: &str, file: File, size: u64, progress: &AtomicU32) -> Result<(), String> {
    let watch = file.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = curl(url, DOWNLOAD_SECS, size)?;
    cmd.args(["-f", "--speed-limit", "1", "--speed-time", &STALL_SECS.to_string(), "--url", url]).stdout(Stdio::from(file));
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let end = Instant::now() + Duration::from_secs(DOWNLOAD_SECS + 5);
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(said(child.stderr.take(), status.code())),
            None => {}
        }
        let got = watch.metadata().map_or(0, |m| m.len());
        progress.store((got as f32 / size.max(1) as f32).min(1.0).to_bits(), Ordering::Relaxed);
        if got > size || Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if got > size { tr("the download is larger than the release says") } else { tr("the download took too long") }.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// sha256 of a file as lowercase hex, read in 64 kB pieces, then flushed to the disk:
/// what was checked is what a rename puts in place.
pub fn sha256(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    let mut hash = sha2::Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    file.sync_all()?;
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// Answers every request on a loopback port with `status` and `body`, for as long
    /// as the test binary lives; `declare` is the Content-Length it claims.
    pub fn serve(status: &'static str, body: Vec<u8>, declare: Option<usize>) -> String {
        serve_each(declare, move |_| (status, body.clone()))
    }

    /// The same with an answer for each path asked for.
    pub fn serve_each(declare: Option<usize>, answer: impl Fn(&str) -> (&'static str, Vec<u8>) + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0u8; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]);
                let (status, body) = answer(request.split(' ').nth(1).unwrap_or_default());
                let length = declare.map(|n| format!("Content-Length: {n}\r\n")).unwrap_or_default();
                let _ = stream.write_all(format!("HTTP/1.1 {status}\r\n{length}Connection: close\r\n\r\n").as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}/file")
    }

    #[test]
    fn only_https_is_read_and_a_dev_build_may_read_loopback() {
        assert_eq!(protocols("https://api.github.com/repos/unisic/unisic/releases"), Some("=https"));
        for refused in ["http://example.com/x", "file:///etc/passwd", "ftp://127.0.0.1:21/x", "http://127.0.0.1:80@example.com/x", "http://127.0.0.1/x", "http://localhost:80/x", ""] {
            assert_eq!(protocols(refused), None, "{refused}");
            assert_eq!(get(refused, None, 10).unwrap_err(), "only https addresses are read");
        }
        assert_eq!(protocols("http://127.0.0.1:8080/x"), cfg!(debug_assertions).then_some("=http"));
    }

    #[test]
    fn a_get_gives_the_status_and_the_body_and_stops_at_its_limit() {
        let url = serve("200 OK", b"line one\nline two".to_vec(), None);
        assert_eq!(get(&url, Some("text/plain"), 100), Ok((200, b"line one\nline two".to_vec())));
        assert_eq!(get(&serve("404 Not Found", b"{}".to_vec(), Some(2)), None, 100), Ok((404, b"{}".to_vec())));
        // Declared too large: curl refuses. Undeclared: curl or the read stops it.
        assert_eq!(get(&serve("200 OK", vec![b'a'; 500], Some(500)), None, 100).unwrap_err(), "the answer is too large");
        assert_eq!(get(&serve("200 OK", vec![b'a'; 5000], None), None, 100).unwrap_err(), "the answer is too large");
    }

    #[test]
    fn a_download_lands_in_the_open_file_and_never_grows_past_the_size() {
        let dir = crate::stage::tests::scratch("fetch");
        let body: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let part = dir.join("a.part");
        let progress = AtomicU32::new(0);
        download(&serve("200 OK", body.clone(), Some(body.len())), File::create(&part).unwrap(), body.len() as u64, &progress).unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), body);
        let expected: String = sha2::Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(sha256(&part).unwrap(), expected);

        // More bytes than the release says, declared or not: an error, and the file
        // holds no more than a pipe's worth past the size.
        for declare in [Some(body.len()), None] {
            let file = File::create(&part).unwrap();
            assert!(download(&serve("200 OK", body.clone(), declare), file, 1000, &progress).is_err());
        }
        assert!(download(&serve("404 Not Found", b"no".to_vec(), Some(2)), File::create(&part).unwrap(), 2, &progress).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
