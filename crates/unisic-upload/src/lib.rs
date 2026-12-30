//! Upload destinations and the uploads themselves, after unisic/src/upload/UploadManager:
//! `destinations.json` (a .sxcu-like list), .sxcu import, the request, and what the
//! server's answer is turned into. No UI, and every call here blocks: run it off the
//! UI thread. Nothing reaches the network unless one of the upload, test or shorten
//! functions is called.
mod curl;
mod extract;
mod redact;
mod sxcu;
pub mod activity;
pub mod funic;
pub mod watch;
#[cfg(test)]
mod tests;

pub use curl::{Job, Payload, Uploaded, die_with_parent, find_curl, get, in_flight, parse_shorten_reply, shorten, test_destination, upload_to};
pub use extract::{extract_token, extract_url, server_error_message};
pub use redact::{MARKER, redact, redact_with};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use unisic_i18n::{arg, tr, trc};
use std::{
    fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
};

// Up to 0.7 of the C++ app the Imgur builtin shipped with this in its Authorization
// header. No Client-ID is compiled in, ever: it names the application, so one shipped
// ID puts every user on one daily cap and its owner answers for strangers' uploads.
const IMGUR_PLACEHOLDER_ID: &str = "REPLACE_WITH_YOUR_IMGUR_CLIENT_ID";

fn is_false(b: &bool) -> bool {
    !b
}

/// One entry of `destinations.json`. Keys this struct does not know are kept in
/// `extra`, so a file written by the C++ app or by hand survives a save.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Destination {
    pub name: String,
    /// "http" (also when empty) or "curl": FTP, SFTP, a plain PUT, S3.
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub request_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub method: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file_form_name: String,
    #[serde(skip_serializing_if = "Map::is_empty", deserialize_with = "object_or_empty")]
    pub headers: Map<String, Value>,
    #[serde(skip_serializing_if = "Map::is_empty", deserialize_with = "object_or_empty")]
    pub arguments: Map<String, Value>,
    /// "json": `data` is the body, with $base64$, $filename$ and $mime$ filled in.
    /// Anything else is multipart/form-data with the file part.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub data: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url_path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub deletion_url_path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thumbnail_url_path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url_replace: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url_replace_with: String,
    /// curl only: `user:password`, or `access-key:secret-key` with `s3_region`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub public_url_base: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub s3_region: String,
    /// curl only: skip SFTP host-key verification.
    #[serde(skip_serializing_if = "is_false")]
    pub insecure: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub builtin: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Destination {
    pub fn is_curl(&self) -> bool {
        self.kind.eq_ignore_ascii_case("curl")
    }

    fn host(&self) -> String {
        host_of(&self.request_url)
    }

    pub fn is_imgur(&self) -> bool {
        self.host() == "api.imgur.com"
    }

    /// The Client-ID out of the Authorization header, empty when unset or still the
    /// placeholder old configs carry.
    pub fn imgur_client_id(&self) -> String {
        let auth = self.headers.get("Authorization").map(extract::leaf).unwrap_or_default();
        let auth = auth.trim();
        match auth.get(..10) {
            Some(p) if p.eq_ignore_ascii_case("Client-ID ") => Some(auth[10..].trim()).filter(|id| *id != IMGUR_PLACEHOLDER_ID),
            _ => None,
        }
        .unwrap_or_default()
        .to_string()
    }

    pub fn is_vgy_me(&self) -> bool {
        let host = self.host();
        host == "vgy.me" || host.ends_with(".vgy.me")
    }

    pub fn vgy_me_user_key(&self) -> String {
        self.arguments
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("userkey"))
            .map(|(_, v)| extract::leaf(v).trim().to_string())
            .unwrap_or_default()
    }

    /// The largest file the server takes, in bytes and as its own pages put it (December
    /// 2026). By address, so a server saved long ago has it too; None where it is not
    /// known. Read as binary units: a file that may fit is sent.
    pub(crate) fn size_limit(&self) -> Option<(u64, &'static str)> {
        match self.host().as_str() {
            "catbox.moe" => Some((200 << 20, "200 MB")),
            "litterbox.catbox.moe" => Some((1 << 30, "1 GB")),
            "tmpfiles.org" => Some((100 << 20, "100 MB")),
            _ => None,
        }
    }

    /// What the server still needs before it can take an upload: the red chip's text
    /// on the Servers page. Empty when it is ready.
    pub fn needs(&self) -> &'static str {
        if self.is_imgur() && self.imgur_client_id().is_empty() {
            "Needs a Client-ID"
        } else if self.is_vgy_me() && self.vgy_me_user_key().is_empty() {
            "Needs a user key"
        } else {
            ""
        }
    }
}

/// The host of an address, lower case, without the brackets of an IPv6 literal.
pub(crate) fn host_of(address: &str) -> String {
    url::Url::parse(address.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase()))
        .unwrap_or_default()
}

/// Whether `address` points at this machine's own loopback, which a plain-http S3
/// store (MinIO) may use.
pub fn is_local_address(address: &str) -> bool {
    is_loopback(&host_of(address))
}

pub(crate) fn is_loopback(host: &str) -> bool {
    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Quotes and control characters would break multipart headers, a JSON body and
/// curl's config; path separators would let the name climb out of the target folder.
pub(crate) fn sanitize_file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| *c != '"' && !c.is_control())
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .collect();
    let name = name.trim();
    if name.is_empty() { "upload.bin".into() } else { name.into() }
}

// QUrl::toPercentEncoding: everything but the unreserved characters.
const NAME_SET: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

pub(crate) fn encode(text: &str) -> String {
    utf8_percent_encode(text, NAME_SET).to_string()
}

/// `%file%` in a request URL replaced by the percent-encoded file name. Without the
/// token the address is returned as typed: an API endpoint is posted to as it stands.
pub fn request_url_with_file_name(request_url: &str, file_name: &str) -> String {
    request_url.replace("%file%", &encode(&sanitize_file_name(file_name)))
}

/// Where a curl destination puts the file: `%file%` replaced, or the name appended,
/// which is what an FTP or SFTP folder wants.
pub fn curl_target_url(request_url: &str, file_name: &str) -> String {
    if request_url.contains("%file%") {
        return request_url_with_file_name(request_url, file_name);
    }
    format!("{}/{}", request_url.trim_end_matches('/'), encode(&sanitize_file_name(file_name)))
}

/// The servers a chained upload tries, in order. `order` is the list as shown (its top
/// is the default), `ready` the servers that need no setup. The first goes in even
/// when it is not ready, so its own error is the one the user reads.
pub fn upload_chain(primary: &str, order: &[String], ready: &[String], chain: bool) -> Vec<String> {
    let Some(first) = order.iter().find(|n| *n == primary).or(order.first()) else { return Vec::new() };
    let mut names = vec![first.clone()];
    if chain {
        for n in order {
            if ready.contains(n) && !names.contains(n) {
                names.push(n.clone());
            }
        }
    }
    names
}

/// The upload settings (`upload/...` in the C++ app). `Options::of` is the one place
/// they are read from the settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// When the default server fails, the next one down the list gets the upload.
    pub failure_chain: bool,
    /// Put the link on the clipboard after an upload. Read by whoever owns one.
    pub copy_link: bool,
    /// Shorten the link through `shortener`, a third party. Off unless the user asks.
    pub shorten_url: bool,
    /// "tinyurl", anything else is is.gd.
    pub shortener: String,
    /// Open the link in the browser after an upload. Read by whoever owns a window.
    pub open_in_browser: bool,
    /// Every new file landing in this folder is uploaded. Empty is off.
    pub watch_folder: String,
}

impl Default for Options {
    fn default() -> Self {
        Self { failure_chain: true, copy_link: true, shorten_url: false, shortener: "isgd".into(), open_in_browser: false, watch_folder: String::new() }
    }
}

impl Options {
    pub fn of(settings: &unisic_settings::Settings) -> Self {
        Self {
            failure_chain: settings.upload_failure_chain(),
            copy_link: settings.after_upload_copy_link(),
            shorten_url: settings.after_upload_shorten_url(),
            shortener: settings.link_shortener(),
            open_in_browser: settings.after_upload_open_in_browser(),
            watch_folder: settings.watch_folder().trim().into(),
        }
    }
}

/// The name the user knows a shortener by.
pub fn shortener_name(service: &str) -> &'static str {
    if service == "tinyurl" { "TinyURL" } else { "is.gd" }
}

/// The destinations file and the options. The top of the list is the active server.
#[derive(Clone, Debug)]
pub struct Uploads {
    dir: PathBuf,
    pub destinations: Vec<Destination>,
    pub options: Options,
    /// Something the user must hear about from loading: a damaged file that was set
    /// aside, or a file that could not be written.
    pub problem: Option<String>,
}

/// The data folder shared with the original app (unisic_log::paths::data_dir).
pub fn data_dir() -> io::Result<PathBuf> {
    unisic_log::paths::data_dir().ok_or_else(|| io::Error::other("no data folder"))
}

/// Atomic, and owner-only from the first byte: the file holds logins and API keys.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // A link (a dotfiles checkout) is written through, as QSaveFile does: renaming over
    // it would put a plain file where the link was.
    let resolved = fs::canonicalize(path);
    let path = resolved.as_deref().unwrap_or(path);
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// The C++ app reads a header or argument list that is not an object (null, [], a
/// string) as empty, the rest of the server still in use.
fn object_or_empty<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Map<String, Value>, D::Error> {
    Ok(match Value::deserialize(de)? {
        Value::Object(map) => map,
        _ => Map::new(),
    })
}

/// A file left group- or world-readable by an older build or a copy is tightened.
fn lock_to_owner(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o777 != 0o600) {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
    }
    let _ = path;
}

fn builtin(name: &str, kind: &str, request_url: &str, form: &str, url_path: &str) -> Destination {
    let post = if kind == "http" { "POST" } else { "" };
    Destination {
        name: name.into(),
        kind: kind.into(),
        request_url: request_url.into(),
        method: post.into(),
        file_form_name: form.into(),
        url_path: url_path.into(),
        builtin: true,
        ..Default::default()
    }
}

fn args(pairs: &[(&str, &str)]) -> Map<String, Value> {
    pairs.iter().map(|(k, v)| (k.to_string(), Value::from(*v))).collect()
}

/// Public hosts that take a file with no account and no key.
fn builtins() -> Vec<Destination> {
    vec![
        Destination {
            arguments: args(&[("reqtype", "fileupload")]),
            ..builtin("catbox.moe", "http", "https://catbox.moe/user/api.php", "fileToUpload", "$text$")
        },
        Destination {
            // The API answers with a viewer page; this is the direct download.
            url_replace: "tmpfiles.org/".into(),
            url_replace_with: "tmpfiles.org/dl/".into(),
            ..builtin("tmpfiles.org (1h)", "http", "https://tmpfiles.org/api/v1/upload", "file", "$json:data.url$")
        },
        // An anonymous PUT whose address ends in the file name; the answer holds the id.
        builtin("buzzheavier.com", "curl", "https://w.buzzheavier.com/%file%", "", "https://buzzheavier.com/$json:data.id$"),
    ]
}

/// Built-in servers up to December 2026, by name, address and arguments: uguu.se lost its
/// domain, Litterbox answers with errors, Imgur gives out no new Client-ID and vgy.me takes
/// nothing without an account.
const RETIRED: [(&str, &str, &[(&str, &str)]); 4] = [
    ("Imgur (anonymous)", "https://api.imgur.com/3/image", &[]),
    ("uguu.se (48h)", "https://uguu.se/upload", &[]),
    ("litterbox (72h)", "https://litterbox.catbox.moe/resources/internals/api.php", &[("reqtype", "fileupload"), ("time", "72h")]),
    ("vgy.me", "https://vgy.me/upload", &[]),
];

impl Uploads {
    /// Loads `dir/destinations.json` with the default options, adds the built-in servers
    /// that are missing and writes the file when that changed it. Never fails: what
    /// went wrong is in `problem`.
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        let mut this = Self { dir: dir.into(), destinations: Vec::new(), options: Options::default(), problem: None };
        this.load();
        if this.ensure_builtins()
            && let Err(e) = this.persist()
        {
            this.problem = Some(arg(tr("Couldn't save the upload servers: %1"), &[&e]));
        }
        this
    }

    /// The store of this app, with the options of the settings file. Inside the app
    /// set `options` from the settings in memory: they are ahead of the file.
    pub fn open_default() -> io::Result<Self> {
        let mut this = Self::open(unisic_settings::config_dir());
        let settings = unisic_settings::Settings::load();
        this.options = Options::of(&settings);
        if this.drop_retired(&settings.active_destination())
            && let Err(e) = this.persist()
        {
            this.problem = Some(arg(tr("Couldn't save the upload servers: %1"), &[&e]));
        }
        Ok(this)
    }

    pub fn file(&self) -> PathBuf {
        self.dir.join("destinations.json")
    }

    fn load(&mut self) {
        let path = self.file();
        lock_to_owner(&path);
        let Ok(raw) = fs::read(&path) else { return };
        if raw.trim_ascii().is_empty() {
            return;
        }
        let secs = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        match serde_json::from_slice::<Vec<Value>>(&raw) {
            Ok(list) => {
                let total = list.len();
                self.destinations = list.into_iter().filter_map(|d| serde_json::from_value(d).ok()).collect();
                if self.destinations.len() < total {
                    // The ones read stay in use; the next save drops the rest, so the
                    // file as it was is kept, as private as the original.
                    let aside = self.dir.join(format!("destinations.json.broken-{}", secs()));
                    let _ = write_private(&aside, &raw);
                    // Written back at once, or every start would keep another copy.
                    let _ = self.persist();
                    self.problem = Some(arg(
                        tr("Some upload servers could not be read and were left out. The file was kept as %1."),
                        &[&aside.display()],
                    ));
                }
            }
            Err(_) => {
                // Set aside, or the next save would replace every custom server and
                // its stored login with the built-ins alone. The reason is not shown:
                // serde quotes the offending value, which may be a key.
                let aside = self.dir.join(format!("destinations.json.broken-{}", secs()));
                let _ = fs::rename(&path, &aside);
                self.problem = Some(arg(
                    tr("The upload servers file was damaged. It was kept as %1 and only the built-in servers were loaded."),
                    &[&aside.display()],
                ));
            }
        }
    }

    fn persist(&self) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let json = serde_json::to_vec_pretty(&self.destinations).map_err(io::Error::other)?;
        write_private(&self.file(), &json)
    }

    fn ensure_builtins(&mut self) -> bool {
        let mut changed = false;
        for b in builtins() {
            if self.find(&b.name).is_none() {
                self.destinations.push(b);
                changed = true;
            }
        }
        // 0x0.st was a builtin of the C++ app up to 0.7.1b and only ever failed.
        let before = self.destinations.len();
        self.destinations.retain(|d| !(d.builtin && d.name == "0x0.st"));
        changed |= before != self.destinations.len();
        // A config from 0.7 or older carries the placeholder Client-ID.
        for d in self.destinations.iter_mut().filter(|d| d.builtin && d.is_imgur()) {
            if d.headers.get("Authorization").is_some_and(|v| extract::leaf(v).contains(IMGUR_PLACEHOLDER_ID)) {
                d.headers.remove("Authorization");
                changed = true;
            }
        }
        changed
    }

    /// Takes the retired built-in servers off the list. The one in use (`active`, or the
    /// top) and one the user changed, a key typed in for example, stay as the user's own.
    fn drop_retired(&mut self, active: &str) -> bool {
        let top = self.active().map(|d| d.name.clone()).unwrap_or_default();
        let mut changed = false;
        self.destinations.retain_mut(|d| {
            let Some((name, url, arguments)) = RETIRED.iter().find(|(name, ..)| d.builtin && d.name == *name) else { return true };
            changed = true;
            d.builtin = false;
            let untouched = d.request_url == *url && d.headers.is_empty() && d.arguments == args(arguments);
            !untouched || *name == active || *name == top
        });
        changed
    }

    pub fn names(&self) -> Vec<String> {
        self.destinations.iter().map(|d| d.name.clone()).collect()
    }

    pub fn find(&self, name: &str) -> Option<&Destination> {
        self.destinations.iter().find(|d| d.name == name)
    }

    /// Adds `dest`, or replaces the server called `replacing` (its name before an edit
    /// renamed it; empty for `dest.name`) in place, so it keeps its rank.
    pub fn save_destination(&mut self, dest: Destination, replacing: &str) -> io::Result<()> {
        if dest.name.is_empty() {
            return Err(io::Error::other("a server needs a name"));
        }
        let target = if replacing.is_empty() { dest.name.as_str() } else { replacing };
        match self.destinations.iter().position(|d| d.name == target) {
            Some(at) => self.destinations[at] = dest,
            None => self.destinations.push(dest),
        }
        self.persist()
    }

    /// Reorders the list. Moving a server to index 0 makes it the active one.
    pub fn move_destination(&mut self, from: usize, to: usize) -> io::Result<()> {
        if from == to || from >= self.destinations.len() || to >= self.destinations.len() {
            return Ok(());
        }
        let dest = self.destinations.remove(from);
        self.destinations.insert(to, dest);
        self.persist()
    }

    /// The active server by name: it moves to the top.
    pub fn set_active(&mut self, name: &str) -> io::Result<()> {
        match self.destinations.iter().position(|d| d.name == name) {
            Some(at) => self.move_destination(at, 0),
            None => Ok(()),
        }
    }

    /// The list as a settings export carries it.
    pub fn json(&self) -> Value {
        serde_json::to_value(&self.destinations).unwrap_or_default()
    }

    /// UploadManager::replaceAllDestinations: a settings file's servers take the place
    /// of these. `active`, the server the file names, goes to the top (an older export
    /// did not keep it there), and a missing built-in server comes back.
    pub fn replace_all(&mut self, list: Vec<Value>, active: &str) -> io::Result<()> {
        self.destinations = list.into_iter().filter_map(|d| serde_json::from_value(d).ok()).collect();
        if let Some(at) = self.destinations.iter().position(|d| d.name == active) {
            let dest = self.destinations.remove(at);
            self.destinations.insert(0, dest);
        }
        self.ensure_builtins();
        self.drop_retired(active);
        self.persist()
    }

    pub fn active(&self) -> Option<&Destination> {
        self.destinations.first()
    }

    pub fn remove_destination(&mut self, name: &str) -> io::Result<()> {
        let before = self.destinations.len();
        self.destinations.retain(|d| d.name != name);
        if before == self.destinations.len() { Ok(()) } else { self.persist() }
    }

    /// Imports a ShareX custom uploader and makes it the active server. Returns its
    /// name (numbered when a server has it already), or why the file cannot be used.
    pub fn import_sxcu(&mut self, path: &Path) -> Result<String, String> {
        // An .sxcu is a few lines: a larger file picked by mistake is not read into memory.
        const MAX_SXCU: u64 = 1 << 20;
        let mut raw = Vec::new();
        let read = fs::File::open(path).and_then(|file| file.take(MAX_SXCU + 1).read_to_end(&mut raw));
        if read.is_err() || raw.len() as u64 > MAX_SXCU {
            return Err(arg(tr("Cannot open %1"), &[&path.display()]));
        }
        let fallback = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let name = self.add_new(sxcu::to_destination(&raw, &fallback)?)?;
        self.set_active(&name).map(|()| name).map_err(|e| arg(tr("Couldn't save the upload servers: %1"), &[&e]))
    }

    /// The custom uploaders of a ShareX configuration, `active` the one it uploads to. One
    /// that is here already is not added again. Returns how many are new, the names of
    /// those that cannot be used, and whether uploads go to the active one now.
    pub fn import_sharex(&mut self, uploaders: &[Value], active: Option<usize>) -> Result<(usize, Vec<String>, bool), String> {
        let (mut added, mut failed, mut switched) = (0, vec![], false);
        for (i, item) in uploaders.iter().enumerate() {
            let Ok(dest) = sxcu::to_destination(item.to_string().as_bytes(), "ShareX") else {
                failed.push(item["Name"].as_str().filter(|n| !n.is_empty()).unwrap_or("ShareX").to_owned());
                continue;
            };
            let known = self.destinations.iter().find(|d| Destination { name: dest.name.clone(), ..(*d).clone() } == dest).map(|d| d.name.clone());
            let name = match known {
                Some(name) => name,
                None => {
                    added += 1;
                    self.add_new(dest)?
                }
            };
            if active == Some(i) {
                self.set_active(&name).map_err(|e| arg(tr("Couldn't save the upload servers: %1"), &[&e]))?;
                switched = true;
            }
        }
        Ok((added, failed, switched))
    }

    /// A Funic a link offered: a new key for one that is here already, or one more at the end of
    /// the list. Never the top one because of the link, so uploads go where they went.
    pub fn add_offered(&mut self, mut dest: Destination) -> Result<String, String> {
        let origin = funic::Server::of(&dest).map(|s| s.origin);
        let known = self.destinations.iter().find(|d| origin.is_some() && funic::Server::of(d).map(|s| s.origin) == origin);
        let Some(name) = known.map(|d| d.name.clone()) else { return self.add_new(dest) };
        dest.name.clone_from(&name);
        self.save_destination(dest, &name).map(|()| name).map_err(|e| arg(tr("Couldn't save the upload servers: %1"), &[&e]))
    }

    fn add_new(&mut self, mut dest: Destination) -> Result<String, String> {
        // Never onto another server: its config and credentials would be lost.
        let mut name = dest.name.clone();
        let mut n = 1;
        while self.find(&name).is_some() {
            n += 1;
            name = format!("{} {n}", dest.name);
        }
        dest.name.clone_from(&name);
        self.save_destination(dest, "").map(|()| name).map_err(|e| arg(tr("Couldn't save the upload servers: %1"), &[&e]))
    }

    /// What an upload tries: `primary` (a server picked for this upload; "" for the
    /// active one), then, with the failure chain on, every other server that needs
    /// no setup.
    pub fn chain_for(&self, primary: &str) -> Vec<String> {
        let ready: Vec<String> = self.destinations.iter().filter(|d| d.needs().is_empty()).map(|d| d.name.clone()).collect();
        upload_chain(primary, &self.names(), &ready, self.options.failure_chain)
    }
}

/// `--export-settings PATH` and `--import-settings PATH`, as the original's batch
/// modes: the exit code when `args` asked for one of them, None when the app should
/// start. No window is involved.
/// Here, not in unisic-settings, because the file carries the upload servers too.
pub fn settings_cli(args: &[String]) -> Option<i32> {
    let at = args.iter().position(|a| a == "--export-settings" || a == "--import-settings")?;
    let Some(path) = args.get(at + 1) else {
        eprintln!("{} needs a file", args[at]);
        return Some(2);
    };
    let mut s = unisic_settings::Settings::load();
    let done = if args[at] == "--export-settings" {
        let servers = Uploads::open_default().map_or(Value::Null, |u| u.json());
        s.export(Path::new(path), servers).map(|p| println!("Settings exported to {}", p.display()))
    } else {
        s.import(Path::new(path)).and_then(|done| {
            s.save().map_err(|e| format!("Settings were not saved: {e}"))?;
            if let Some(list) = done.destinations {
                Uploads::open_default()
                    .and_then(|mut u| u.replace_all(list, &s.active_destination()))
                    .map_err(|e| arg(tr("Couldn't save the upload servers: %1"), &[&e]))?;
            }
            println!("Settings imported: {} applied, {} skipped", done.applied, done.skipped.len());
            println!("Restart a running Unisic to apply them");
            if done.action_disarmed {
                println!("The external action is off: check its command, then switch it on");
            }
            Ok(())
        })
    };
    Some(match done {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    })
}

/// What an upload gave back, for the history entry and the clipboard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Links {
    /// The link as the server gave it. Empty for a file server with no public address.
    pub url: String,
    pub delete_url: String,
    pub thumbnail_url: String,
    /// The shortened link, when shortening is on and worked.
    pub short_url: String,
    /// The server that took the upload.
    pub server: String,
    /// The options said to copy `link()`. This crate has no clipboard.
    pub copy: bool,
    /// The server the upload was meant for, when it failed and another took it, and
    /// what it answered. Empty when the first server took it.
    pub fell_back_from: String,
    pub fell_back_why: String,
    /// Why the shortener gave no short link, when it was asked and did not.
    pub shorten_error: String,
    /// What the user should be told besides success: the servers that failed before
    /// this one, a shortener that did not answer. Empty when there is nothing.
    pub note: String,
}

impl Links {
    /// The link to hand out: the short one when there is one.
    pub fn link(&self) -> &str {
        if self.short_url.is_empty() { &self.url } else { &self.short_url }
    }

    /// The toast of a finished upload, in AppContext::afterUploadActions' words.
    /// `copied` is whether the link went to the clipboard.
    pub fn toast(&self, copied: bool) -> String {
        if !self.shorten_error.is_empty() {
            return self.shorten_error.clone();
        }
        let (from, to, why, link) = (&self.fell_back_from, &self.server, &self.fell_back_why, self.link());
        match (link.is_empty(), copied, from.is_empty()) {
            (true, _, true) => trc("AppContext", "Uploaded").into(),
            (true, _, false) => arg(tr("%1 failed, uploaded to %2. %3"), &[from, to, why]),
            (false, true, true) => tr("Uploaded, link copied").into(),
            (false, true, false) => arg(tr("%1 failed, uploaded to %2, link copied. %3"), &[from, to, why]),
            (false, false, true) => arg(tr("Uploaded: %1"), &[&link]),
            (false, false, false) => arg(tr("%1 failed, uploaded to %2: %3. %4"), &[from, to, &link, why]),
        }
    }

    /// Whether `link()` may be opened in a browser on its own. The link comes out of
    /// the server's answer, so only a web address: never file://, smb:// or a scheme
    /// some local handler takes.
    pub fn opens_in_browser(&self) -> bool {
        let link = self.link().to_ascii_lowercase();
        link.starts_with("http://") || link.starts_with("https://")
    }
}

/// Uploads `path` the way a capture is uploaded: to the active server of the default
/// store, down the failure chain when that is on, the link shortened when that is on.
/// This is the upload hook of the after-capture pipeline and of the history.
/// `job` reports progress and cancels; `&Job::default()` when neither is needed.
pub fn upload_file(path: &Path, job: &Job) -> Result<Links, String> {
    let uploads = Uploads::open_default().map_err(|e| e.to_string())?;
    upload_file_with(&uploads, path, job)
}

/// `upload_file` over a store the caller already holds.
pub fn upload_file_with(uploads: &Uploads, path: &Path, job: &Job) -> Result<Links, String> {
    upload_payload_with(uploads, &Payload::File(path.into()), job)
}

/// `upload_file_with` for anything that can be sent: bytes in memory too (a copied
/// image, a copied text).
pub fn upload_payload_with(uploads: &Uploads, payload: &Payload, job: &Job) -> Result<Links, String> {
    upload_payload_to(uploads, "", payload, job)
}

/// `upload_payload_with` that tries `primary` first (a hotkey task's server; "" is the
/// active one), then the failure chain.
pub fn upload_payload_to(uploads: &Uploads, primary: &str, payload: &Payload, job: &Job) -> Result<Links, String> {
    let done = upload_to(&uploads.destinations, &uploads.chain_for(primary), payload, job)?;
    let mut links = Links {
        url: done.url,
        delete_url: done.delete_url,
        thumbnail_url: done.thumbnail_url,
        server: done.server,
        ..Default::default()
    };
    if let Some(first) = done.failed.first() {
        // Why the server the user picked failed: the link lives on another host.
        let names = uploads.chain_for(primary);
        let names = names[..done.failed.len().min(names.len())].join(", ");
        links.note = format!("{names} failed, uploaded to {}. {first}", links.server);
        links.fell_back_from = uploads.chain_for(primary).first().cloned().unwrap_or_default();
        // Each failure reads "server: what it said".
        links.fell_back_why = first.strip_prefix(&format!("{}: ", links.fell_back_from)).unwrap_or(first).into();
    }
    // An empty link is copied nowhere: it would only wipe the clipboard.
    links.copy = uploads.options.copy_link && !links.url.is_empty();
    let web = ["http://", "https://"].iter().any(|s| links.url.to_ascii_lowercase().starts_with(s));
    if uploads.options.shorten_url && web {
        let service = &uploads.options.shortener;
        match shorten(service, &links.url) {
            Ok(short) => links.short_url = short,
            // Costs only the short form: the full link goes on.
            Err(e) => {
                links.shorten_error =
                    arg(tr("Uploaded, but %1 could not shorten the link (%2). The full link is used."), &[&shortener_name(service), &e]);
                let sep = if links.note.is_empty() { "" } else { " " };
                links.note += &format!("{sep}{} could not shorten the link ({e}). The full link is used.", shortener_name(service));
            }
        }
    }
    Ok(links)
}
