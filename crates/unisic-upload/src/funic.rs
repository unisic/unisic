//! Funic (github.com/unisic/funic), a self-hosted image host, without copying a key: the
//! browser opens the server's approval page for a challenge, the signed-in user approves
//! there, and [`claim`] trades the secret behind the challenge for a key of its own.
use crate::{Destination, Job, curl};
use serde_json::{Map, Value};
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
    let curl_path = curl::find_curl().ok_or(curl::NO_CURL)?;
    let target = format!("{}/api/connect/claim", connect.origin);
    let body = serde_json::json!({ "secret": connect.secret }).to_string();
    // The secret goes in the config on stdin, never in argv.
    let config = curl::config_line("url", &target) + &curl::config_line("header", "Content-Type: application/json") + &curl::config_line("data", &body);
    let args = ["-sS", "--proto", "=http,https", "--max-time", "15", "--max-filesize", "4096", "-w", "\n%{http_code}", "-K", "-"].map(String::from);
    let out = curl::run(&curl_path, &args, &config, &target, job, Duration::from_secs(20))?;
    if out.code != Some(0) {
        let said = crate::extract::curl_error_text(&out.stderr);
        return Err(if said.is_empty() { format!("curl ended with {:?}", out.code) } else { said });
    }
    let text = String::from_utf8_lossy(&out.body);
    let (answer, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    match status.trim() {
        "200" => serde_json::from_str::<Value>(answer)
            .ok()
            .and_then(|v| v["key"].as_str().map(str::to_string))
            .map(Some)
            .ok_or_else(|| tr("The server answered without a key").to_string()),
        // "not approved yet" is a 404 with text; a server without this route answers its own 404 page.
        "404" if answer.trim() == "not approved yet" => Ok(None),
        "404" => Err(tr("This server has no Connect Funic: is it Funic, and up to date?").to_string()),
        other => Err(if answer.trim().is_empty() { format!("HTTP {other}") } else { format!("HTTP {other}: {}", crate::extract::head(answer.as_bytes(), 200)) }),
    }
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
