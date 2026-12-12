// The privacy choke point for anything this crate's callers print or log, after
// unisic/src/diag/DiagRedact.h: destinations.json holds live tokens and logins, and a
// log ends up pasted into a public issue.
use regex::Regex;
use std::sync::LazyLock;

/// Left in place of a removed value, so a redacted line reads as redacted.
pub const MARKER: &str = "<redacted>";

// The last two are not in the C++ list: a destination's `user` is "name:password" and
// vgy.me's `userkey` is its API key, and both sit in destinations.json.
const NAMES: &str = "authorization|proxy-authorization|x-api-key|api[-_]?key|access[-_]?token|refresh[-_]?token|\
                     client[-_]?secret|client[-_]?id|token|secret|password|passwd|pwd|user[-_]?key|user";

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

/// `home` and `user` are passed in so the tests do not depend on the machine.
pub fn redact_with(line: &str, home: &str, user: &str) -> String {
    // Three spellings of a secret, each masked no further than its own value reaches.
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| re(&format!(r#"(?i)"?\b({NAMES})\b"?\s*[:=]\s*"([^"]*)""#)));
    static ASSIGNED: LazyLock<Regex> = LazyLock::new(|| re(&format!(r#"(?i)\b({NAMES})\b(\s*=\s*)([^\s,;&}}"]+)"#)));
    // A header's value is everything after the colon, scheme word and spaces included.
    // Per line: a caller may hand over several at once, unlike the C++ one.
    static HEADER: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?im)\b({NAMES})(\s*:\s*).*$")));
    static BEARER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(bearer|basic)\s+([A-Za-z0-9._~+/=-]{8,})"));
    static USERINFO: LazyLock<Regex> = LazyLock::new(|| re(r"([a-zA-Z][a-zA-Z0-9+.-]*://)[^/@\s]+@"));
    static QUERY: LazyLock<Regex> = LazyLock::new(|| re(r#"([a-zA-Z][a-zA-Z0-9+.-]*://[^\s?]+)\?[^\s"']*"#));

    let line = QUOTED.replace_all(line, format!(r#""${{1}}": "{MARKER}""#));
    let line = ASSIGNED.replace_all(&line, format!("${{1}}${{2}}{MARKER}"));
    let line = HEADER.replace_all(&line, format!("${{1}}${{2}}{MARKER}"));
    let line = BEARER.replace_all(&line, format!("${{1}} {MARKER}"));
    let line = USERINFO.replace_all(&line, format!("${{1}}{MARKER}@"));
    let mut line = QUERY.replace_all(&line, format!("${{1}}?{MARKER}")).into_owned();
    // The home path last: a token that happens to contain it must not be half rewritten.
    if !home.is_empty() {
        line = line.replace(home, "~");
    }
    if user.len() >= 3 {
        line = line.replace(&format!("/home/{user}"), "~");
    }
    line
}

/// Masks secret-shaped values, URL logins and query strings, and shortens the home path.
pub fn redact(line: &str) -> String {
    let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    redact_with(line, &home, &std::env::var("USER").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(line: &str) -> String {
        redact_with(line, "/home/tester", "tester")
    }

    // tests/DiagRedactTest.cpp
    #[test]
    fn contract() {
        assert_eq!(r("saved /home/tester/Pictures/shot.png"), "saved ~/Pictures/shot.png");

        let out = r("headers: Authorization: Client-ID abc123def");
        assert!(!out.contains("abc123def") && out.contains(MARKER) && out.contains("Authorization"), "{out}");

        let out = r(r#"{"client_secret": "s3cr3tvalue", "url": "https://x.test"}"#);
        assert!(!out.contains("s3cr3tvalue") && out.contains("https://x.test"), "{out}");

        assert!(!r("sending Bearer eyJhbGciOiJIUzI1NiJ9").contains("eyJhbGciOiJIUzI1NiJ9"));

        let out = r("ftp://bob:hunter2@files.test/upload");
        assert!(!out.contains("hunter2") && out.contains("files.test"), "{out}");
        let out = r("GET https://api.test/upload?key=abc123&t=9");
        assert!(!out.contains("abc123") && out.contains("https://api.test/upload"), "{out}");

        let plain = "portal ScreenCast: stream 42 ready 2560x1440";
        assert_eq!(r(plain), plain);

        let out = r("{\"user\": \"bob:hunter2\"}\nuserkey=k3y\nX-Api-Key: abc\nnext line");
        assert_eq!(out, format!("{{\"user\": \"{MARKER}\"}}\nuserkey={MARKER}\nX-Api-Key: {MARKER}\nnext line"));

        let once = r("Authorization: Bearer abcdefghijkl and /home/tester/x");
        assert_eq!(r(&once), once);
    }
}
