//! Funic (github.com/unisic/funic), a self-hosted image host, without copying a key: the
//! browser opens the server's approval page for a challenge, the signed-in user approves
//! there, and [`claim`] trades the secret behind the challenge for a key of its own.
//! [`Server`] then manages what was uploaded: lists, stars, deletes and restores it.
use crate::{Destination, Job, curl};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;
use unisic_i18n::{arg, tr};

/// One connection under way: what the browser opens and what both sides show.
#[derive(Clone)]
pub struct Connect {
    pub origin: String,
    /// `AB12-CD34`: the approval page shows the same, so the user sees it is this request.
    pub code: String,
    /// The approval page.
    pub url: String,
    secret: String,
}

/// `https://img.example.com` of what was typed: https unless it says http, without a
/// path, so the address of any of the server's pages does.
pub fn origin(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let full = if typed.contains("://") { typed.to_string() } else { format!("https://{typed}") };
    let url = url::Url::parse(&full).map_err(|_| arg(tr("Not a server address: %1"), &[&typed]))?;
    match (url.scheme(), url.host_str()) {
        ("http" | "https", Some(_)) => Ok(url.origin().ascii_serialization()),
        _ => Err(arg(tr("Not a server address: %1"), &[&typed])),
    }
}

/// A new request to the server at `origin`, by this computer's name.
pub fn start(origin: &str, device: &str) -> Result<Connect, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let secret = hex(&bytes);
    let challenge = hex(&Sha256::digest(secret.as_bytes()));
    let code = format!("{}-{}", challenge[..4].to_uppercase(), challenge[4..8].to_uppercase());
    let url = format!("{origin}/app/connect?challenge={challenge}&name={}", crate::encode(device));
    Ok(Connect { origin: origin.into(), code, url, secret })
}

/// The key once the request is approved, None while it is not yet. Err when the server
/// cannot be reached or is no Funic that knows this.
pub fn claim(connect: &Connect, job: &Job) -> Result<Option<String>, String> {
    let body = json!({ "secret": connect.secret });
    let (status, answer) = send("POST", &format!("{}/api/connect/claim", connect.origin), None, Some(&body), job)?;
    let answer = String::from_utf8_lossy(&answer);
    match status {
        200 => serde_json::from_str::<Value>(&answer)
            .ok()
            .and_then(|v| v["key"].as_str().map(str::to_string))
            .map(Some)
            .ok_or_else(|| tr("The server answered without a key").to_string()),
        // "not approved yet" is a 404 with text; a server without this route answers its own 404 page.
        404 if answer.trim() == "not approved yet" => Ok(None),
        404 => Err(tr("This server has no Connect Funic: is it Funic, and up to date?").to_string()),
        other => Err(refused(other, answer.as_bytes())),
    }
}

fn refused(status: u16, answer: &[u8]) -> String {
    let said = crate::extract::head(answer, 200);
    if said.trim().is_empty() { format!("HTTP {status}") } else { format!("HTTP {status}: {said}") }
}

/// One request; the status and the body, redirects not followed. The key and the body go
/// in the config on stdin, never in argv.
fn send(method: &str, target: &str, key: Option<&str>, body: Option<&Value>, job: &Job) -> Result<(u16, Vec<u8>), String> {
    let curl_path = curl::find_curl().ok_or(curl::NO_CURL)?;
    let mut config = curl::config_line("url", target) + &curl::config_line("request", method);
    if let Some(key) = key {
        config += &curl::config_line("header", &format!("Authorization: Bearer {key}"));
    }
    if let Some(body) = body {
        config += &(curl::config_line("header", "Content-Type: application/json") + &curl::config_line("data", &body.to_string()));
    }
    let args = ["-sS", "--globoff", "--proto", "=http,https", "--max-time", "30", "-w", "\n%{http_code}", "-K", "-"].map(String::from);
    let out = curl::run(&curl_path, &args, &config, target, job, Duration::from_secs(35))?;
    if out.code != Some(0) {
        let said = crate::extract::curl_error_text(&out.stderr);
        return Err(if said.is_empty() { format!("curl ended with {:?}", out.code) } else { said });
    }
    // An answer over the limit of `run` lost its last line, so it fails here.
    let cut = out.body.iter().rposition(|b| *b == b'\n').unwrap_or(0);
    let status = std::str::from_utf8(&out.body[cut..]).ok().and_then(|s| s.trim().parse().ok()).ok_or_else(|| tr("The server's answer was cut off").to_string())?;
    let mut answer = out.body;
    answer.truncate(cut);
    Ok((status, answer))
}

/// The server at `origin` uploading with `key`: the link, the deletion page and the preview.
pub fn destination(origin: &str, key: &str) -> Destination {
    let host = crate::host_of(origin);
    let mut headers = Map::new();
    headers.insert("Authorization".into(), Value::String(format!("Bearer {key}")));
    Destination {
        name: format!("Funic ({host})"),
        request_url: format!("{origin}/api/files?format=json"),
        method: "POST".into(),
        file_form_name: "file".into(),
        headers,
        url_path: format!("{origin}$json:url$"),
        deletion_url_path: format!("{origin}$json:delete$"),
        thumbnail_url_path: format!("{origin}$json:thumbnail$"),
        ..Default::default()
    }
}

/// Why the server did not do it.
#[derive(Clone, Debug, PartialEq)]
pub enum Fail {
    /// The key was revoked, or its account is gone.
    Key,
    Other(String),
}

impl Fail {
    pub fn text(&self) -> String {
        match self {
            Fail::Key => tr("This server no longer accepts the key. Connect Funic again on the Servers page.").into(),
            Fail::Other(e) => e.clone(),
        }
    }
}

impl From<String> for Fail {
    fn from(e: String) -> Self {
        Fail::Other(e)
    }
}

/// What a `unisic://copy/<host>/<name>` or `unisic://edit/<host>/<name>` link on a file's
/// page asks for. Any website can offer one, so nothing is read before the user agrees.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// Open the file once it is here.
    pub edit: bool,
    /// The server, with its port when it has one.
    pub host: String,
    pub name: String,
}

/// The largest file a link may bring in.
const MAX_FILE: u64 = 5 << 30;

impl Link {
    /// Reads what follows `unisic://`.
    pub fn parse(rest: &str) -> Option<Link> {
        let mut parts = rest.split('/');
        let edit = match parts.next()? {
            "copy" => false,
            "edit" => true,
            _ => return None,
        };
        let (host, name) = (parts.next()?.to_ascii_lowercase(), parts.next()?);
        if parts.next().is_some() || !valid_name(name) || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b)) {
            return None;
        }
        url::Url::parse(&format!("https://{host}")).ok()?;
        Some(Link { edit, host, name: name.into() })
    }

    pub fn video(&self) -> bool {
        [".mp4", ".webm", ".mov", ".m4v"].iter().any(|ext| self.name.ends_with(ext))
    }

    /// The file itself, not its page. Only a server on this computer is asked over http.
    fn address(&self) -> String {
        let scheme = if crate::is_local_address(&format!("http://{}", self.host)) { "http" } else { "https" };
        format!("{scheme}://{}/f/{}?raw", self.host, self.name)
    }

    /// Downloads the file to `to`. Redirects are not followed: the user agreed to this server.
    pub fn fetch(&self, to: &std::path::Path, job: &Job) -> Result<(), String> {
        let address = self.address();
        let curl_path = curl::find_curl().ok_or(curl::NO_CURL)?;
        let scheme = format!("={}", address.split(':').next().unwrap_or_default());
        let (most, to) = (MAX_FILE.to_string(), to.to_string_lossy());
        let args = [
            "-sS", "--fail", "--globoff", "--proto", &scheme, "--connect-timeout", "30", "--speed-limit", "1", "--speed-time", "60",
            "--max-filesize", &most, "-o", &to, "-w", "%{http_code} %{content_type}", "-K", "-",
        ]
        .map(String::from);
        let out = curl::run(&curl_path, &args, &curl::config_line("url", &address), &address, job, Duration::from_secs(3600))?;
        if out.code != Some(0) {
            let said = crate::extract::curl_error_text(&out.stderr);
            return Err(if said.is_empty() { format!("curl ended with {:?}", out.code) } else { said });
        }
        let kind = String::from_utf8_lossy(&out.body);
        if !["200 image/", "200 video/"].iter().any(|k| kind.starts_with(k)) {
            return Err(tr("The server did not send a picture or a video").into());
        }
        Ok(())
    }
}

/// What [`Link::parse`] reads.
impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}/{}/{}", if self.edit { "edit" } else { "copy" }, self.host, self.name)
    }
}

/// How much the account's files take up, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Space {
    pub used: u64,
    /// What still fits, None when the server does not tell.
    pub left: Option<u64>,
}

impl Space {
    /// How full it is, 0 to 1, None when the server does not tell. Under a twentieth left is low,
    /// as on Funic's own page.
    pub fn full(&self) -> Option<f32> {
        let all = self.used.saturating_add(self.left?).max(1);
        Some((self.used as f64 / all as f64) as f32)
    }
}

/// The settings of the server that a key can change.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Days after which the account's files go to the trash, 0 for never. None when its plan
    /// has no such cleanup.
    pub tidy: Option<u32>,
    /// None for an account that is no admin.
    pub server: Option<ServerOptions>,
}

/// What an admin sets for every account.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ServerOptions {
    /// None when it cannot be turned off.
    pub compress: Option<bool>,
    pub keep_originals: bool,
    pub max_mb: u64,
    /// This and the next ones: 0 is no limit.
    pub total_mb: u64,
    pub signup_quota_mb: u64,
    pub signup_transfer_mb: u64,
}

/// A file on the server. Times are seconds since 1970.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Item {
    /// The stored name: the file is `/f/<name>`.
    pub name: String,
    /// What the file was called when it was uploaded.
    pub original: String,
    pub size: u64,
    pub video: bool,
    /// Still being compressed.
    pub pending: bool,
    pub tags: Vec<String>,
    pub created: i64,
    pub expires: Option<i64>,
    /// When it went to the trash, in the trash's list only.
    pub deleted: Option<i64>,
    pub starred: bool,
    /// The whole link on the account's own domain, while its links use one.
    pub link: Option<String>,
}

/// The link an upload to a connected Funic gave on the account's own domain, if it has one.
pub(crate) fn own_link(dest: &Destination, answer: &[u8]) -> Option<String> {
    Server::of(dest)?;
    let answer: Value = serde_json::from_slice(answer).ok()?;
    answer.get("link")?.as_str().filter(|l| l.starts_with("https://")).map(str::to_string)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub files: i64,
}

/// Which files [`Server::files`] lists, newest first unless `sort` says otherwise.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub text: String,
    pub tag: String,
    pub collection: Option<i64>,
    /// `new`, `old`, `name` or `size`; empty is `new`.
    pub sort: &'static str,
}

/// What became of a file [`Server::delete_sent`] was asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deleted {
    /// In the server's trash, so it can be restored.
    Trashed,
    /// The server did not have it anymore.
    Gone,
}

/// A connected server. Every call blocks until curl is done.
#[derive(Clone, PartialEq)]
pub struct Server {
    pub origin: String,
    key: String,
}

impl Server {
    /// The server an upload destination talks to, None when it is not a Funic.
    pub fn of(dest: &Destination) -> Option<Server> {
        let origin = dest.request_url.strip_suffix("/api/files?format=json")?;
        let key = dest.headers.get("Authorization")?.as_str()?.strip_prefix("Bearer ")?;
        (dest.deletion_url_path == format!("{origin}$json:delete$") && self::origin(origin).as_deref() == Ok(origin)).then(|| Server { origin: origin.into(), key: key.into() })
    }

    pub fn host(&self) -> String {
        crate::host_of(&self.origin)
    }

    /// The link of a file, as an upload gives it.
    pub fn link(&self, item: &Item) -> String {
        item.link.clone().filter(|l| l.starts_with("https://")).unwrap_or_else(|| format!("{}/f/{}", self.origin, item.name))
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>, job: &Job) -> Result<Vec<u8>, Fail> {
        match send(method, &format!("{}{path}", self.origin), Some(&self.key), body.as_ref(), job)? {
            (200..=299, answer) => Ok(answer),
            (401, _) => Err(Fail::Key),
            (status, answer) => Err(Fail::Other(refused(status, &answer))),
        }
    }

    fn read<T: DeserializeOwned>(&self, path: &str, job: &Job) -> Result<T, Fail> {
        serde_json::from_slice(&self.call("GET", path, None, job)?).map_err(|_| Fail::Other(tr("The server gave an answer Unisic does not understand").into()))
    }

    fn items(&self, path: &str, job: &Job) -> Result<Vec<Item>, Fail> {
        let mut items: Vec<Item> = self.read(path, job)?;
        // A name ends up in addresses and in the cache's file names.
        items.retain(|i| valid_name(&i.name));
        Ok(items)
    }

    /// `limit` files after the first `offset`.
    pub fn files(&self, query: &Query, offset: usize, limit: usize, job: &Job) -> Result<Vec<Item>, Fail> {
        let collection = query.collection.map(|c| c.to_string()).unwrap_or_default();
        let mut path = format!("/api/files?limit={limit}&offset={offset}");
        for (key, value) in [("q", query.text.trim()), ("tag", &query.tag), ("collection", &collection), ("sort", query.sort)] {
            if !value.is_empty() {
                path += &format!("&{key}={}", crate::encode(value));
            }
        }
        self.items(&path, job)
    }

    /// The trash, last deleted first.
    pub fn trash(&self, job: &Job) -> Result<Vec<Item>, Fail> {
        self.items("/api/trash", job)
    }

    pub fn collections(&self, job: &Job) -> Result<Vec<Collection>, Fail> {
        self.read("/api/collections", job)
    }

    pub fn tags(&self, job: &Job) -> Result<Vec<String>, Fail> {
        self.read("/api/tags", job)
    }

    /// An error also from a server too old to tell.
    pub fn space(&self, job: &Job) -> Result<Space, Fail> {
        self.read("/api/space", job)
    }

    /// A number that is another one after every change to the account's files and collections.
    /// The server answers once it isn't `since`, or with the same after 25 s. None from a
    /// server too old to tell.
    pub fn changes(&self, since: u64, job: &Job) -> Result<Option<u64>, Fail> {
        match send("GET", &format!("{}/api/changes?since={since}", self.origin), Some(&self.key), None, job)? {
            (200, answer) => Ok(std::str::from_utf8(&answer).ok().and_then(|n| n.trim().parse().ok())),
            (404, _) => Ok(None),
            (401, _) => Err(Fail::Key),
            (status, answer) => Err(Fail::Other(refused(status, &answer))),
        }
    }

    /// None from a server too old to have them.
    pub fn options(&self, job: &Job) -> Result<Option<Options>, Fail> {
        match send("GET", &format!("{}/api/options", self.origin), Some(&self.key), None, job)? {
            (200, answer) => serde_json::from_slice(&answer).map(Some).map_err(|_| Fail::Other(tr("The server gave an answer Unisic does not understand").into())),
            (404, _) => Ok(None),
            (401, _) => Err(Fail::Key),
            (status, answer) => Err(Fail::Other(refused(status, &answer))),
        }
    }

    /// Changes the server for everyone: `patch` holds any field of [`ServerOptions`].
    pub fn set_options(&self, patch: Value, job: &Job) -> Result<(), Fail> {
        self.call("PATCH", "/api/options", Some(patch), job).map(drop)
    }

    /// How many files would go to the trash with [`Server::set_tidy`] of `days`.
    pub fn tidy_count(&self, days: u32, job: &Job) -> Result<u64, Fail> {
        self.read(&format!("/api/auth/tidy?days={days}"), job)
    }

    pub fn set_tidy(&self, days: u32, job: &Job) -> Result<(), Fail> {
        self.call("PUT", "/api/auth/tidy", Some(json!({ "days": days })), job).map(drop)
    }

    /// Changes files: `patch` holds any of `starred`, `collection`, `add_tags`, `remove_tags`, `expires`.
    pub fn change(&self, names: &[String], mut patch: Value, job: &Job) -> Result<(), Fail> {
        patch["names"] = json!(names);
        self.call("PATCH", "/api/files", Some(patch), job).map(drop)
    }

    /// Moves files to the server's trash.
    pub fn delete(&self, names: &[String], job: &Job) -> Result<(), Fail> {
        self.call("DELETE", "/api/files", Some(json!({ "names": names })), job).map(drop)
    }

    pub fn restore(&self, names: &[String], job: &Job) -> Result<(), Fail> {
        self.call("POST", "/api/trash", Some(json!({ "names": names })), job).map(drop)
    }

    /// Deletes files in the trash for good, all of them with None.
    pub fn purge(&self, names: Option<&[String]>, job: &Job) -> Result<(), Fail> {
        let body = names.map_or_else(|| json!({ "all": true }), |n| json!({ "names": n }));
        self.call("DELETE", "/api/trash", Some(body), job).map(drop)
    }

    /// Deletes one file and makes sure of it: the server answers the same for a file of
    /// another account, which it leaves alone.
    pub fn delete_sent(&self, name: &str, job: &Job) -> Result<Deleted, Fail> {
        self.delete(&[name.to_string()], job)?;
        if self.trash(job)?.iter().any(|i| i.name == name) {
            return Ok(Deleted::Trashed);
        }
        match send("GET", &format!("{}/t/{name}", self.origin), None, None, job)? {
            (404, _) => Ok(Deleted::Gone),
            _ => Err(Fail::Other(tr("The file is still on the server: it belongs to another account").into())),
        }
    }

    /// The small WebP picture of a file, None when the server has none for it.
    pub fn preview(&self, name: &str, trashed: bool, job: &Job) -> Result<Option<Vec<u8>>, Fail> {
        let (path, key) = if trashed { ("api/trash", Some(self.key.as_str())) } else { ("t", None) };
        let (status, bytes) = send("GET", &format!("{}/{path}/{name}", self.origin), key, None, job)?;
        Ok((status == 200 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")).then_some(bytes))
    }
}

/// `https://host` and the stored name of a deletion link, `https://host/app?delete=<name>`.
pub fn file_of(delete_url: &str) -> Option<(&str, &str)> {
    let (origin, name) = delete_url.split_once("/app?delete=")?;
    (valid_name(name) && origin.starts_with("http")).then_some((origin, name))
}

/// Funic's own rule for a stored name: letters and digits, then a known extension.
fn valid_name(name: &str) -> bool {
    name.split_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && name.len() <= 64
            && stem.bytes().all(|b| b.is_ascii_alphanumeric())
            && ["jpg", "jpeg", "png", "gif", "webp", "avif", "mp4", "webm", "mov", "m4v"].contains(&ext)
    })
}

/// This computer's name for the key Funic makes, so it can be told apart and revoked.
pub fn device_name() -> String {
    let name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .unwrap_or_default();
    name.trim().chars().filter(|c| !c.is_control()).take(40).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
