// What a server's answer is turned into: the link, the deletion link, the error text.
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

/// A JSON leaf as text: ids and flags count too, not just strings.
pub(crate) fn leaf(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// One `$text$`, `$json:a.b[0].c$` or `$regex:...$` token against the answer. Anything
/// else comes back as it is.
pub fn extract_token(token: &str, response: &[u8]) -> String {
    let text = String::from_utf8_lossy(response);
    if token == "$text$" {
        return text.trim().to_string();
    }
    let inner = |prefix: &str| token.strip_prefix(prefix).and_then(|t| t.strip_suffix('$')).filter(|t| !t.is_empty());
    if let Some(path) = inner("$json:") {
        static STEP: LazyLock<Regex> = LazyLock::new(|| re(r"([^.\[\]]+)|\[(\d+)\]"));
        let mut cur = serde_json::from_slice::<Value>(response).unwrap_or(Value::Null);
        for step in STEP.captures_iter(path) {
            cur = match (step.get(1), step.get(2)) {
                (Some(key), _) => cur.get(key.as_str()),
                (_, Some(ix)) => ix.as_str().parse::<usize>().ok().and_then(|i| cur.get(i)),
                _ => None,
            }
            .cloned()
            .unwrap_or(Value::Null);
        }
        return leaf(&cur);
    }
    if let Some(pattern) = inner("$regex:") {
        // No match, or a pattern that does not compile, is no link: never the raw spec.
        // fancy-regex for the look-around and back-references of the C++ app's PCRE.
        let Some(m) = fancy_regex::Regex::new(pattern).ok().and_then(|re| re.captures(&text).ok().flatten()) else {
            return String::new();
        };
        // QRegularExpressionMatch::lastCapturedIndex: group 1 once any group took part.
        let group = if (1..m.len()).any(|i| m.get(i).is_some()) { 1 } else { 0 };
        return m.get(group).map_or("", |g| g.as_str()).to_string();
    }
    token.to_string()
}

/// `spec` (a destination's urlPath, deletionUrlPath or thumbnailUrlPath) resolved
/// against the answer: one whole token, or a template with tokens inline.
pub fn extract_url(spec: &str, response: &[u8]) -> String {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| re(r"\$(?:text|json:[^$]+|regex:[^$]+)\$"));
    // A whole-spec token may hold '$' itself (a regex); two complete inline tokens
    // mean a template, which the greedy whole match would swallow.
    static WHOLE: LazyLock<Regex> = LazyLock::new(|| re(r"^\$(?:text|json:.+|regex:.+)\$$"));
    if spec.is_empty() {
        return String::new();
    }
    if WHOLE.is_match(spec) && TOKEN.find_iter(spec).take(2).count() < 2 {
        return extract_token(spec, response);
    }
    TOKEN.replace_all(spec, |m: &regex::Captures| extract_token(&m[0], response)).into_owned()
}

/// The readable part of a JSON error body: vgy.me's "messages" (an object or one
/// string), else "message" or "error". Empty when the body names none of them.
pub fn server_error_message(response: &[u8]) -> String {
    let body = serde_json::from_slice::<Value>(response).unwrap_or(Value::Null);
    match body.get("messages") {
        Some(Value::Object(messages)) => {
            return messages
                .iter()
                .map(|(k, v)| if v.is_string() { leaf(v) } else { format!("{k}: {}", leaf(v)) })
                .collect::<Vec<_>>()
                .join(", ");
        }
        Some(Value::String(s)) => return s.clone(),
        _ => {}
    }
    let text = |key: &str| body.get(key).and_then(Value::as_str).map(str::to_string);
    text("message").or_else(|| text("error")).unwrap_or_default()
}

/// S3 refuses with `<Error><Code>..</Code><Message>..</Message>`; "403" alone cannot
/// tell a wrong secret from a wrong bucket or region.
pub(crate) fn s3_error(body: &[u8]) -> String {
    static CODE: LazyLock<Regex> = LazyLock::new(|| re("<Code>([^<]*)</Code>"));
    static MESSAGE: LazyLock<Regex> = LazyLock::new(|| re("<Message>([^<]*)</Message>"));
    let text = String::from_utf8_lossy(&body[..body.len().min(4096)]);
    let first = |re: &Regex| re.captures(&text).map_or("", |m| m.get(1).map_or("", |g| g.as_str())).to_string();
    match (first(&CODE), first(&MESSAGE)) {
        (c, m) if c.is_empty() => m,
        (c, m) if m.is_empty() => c,
        (c, m) => format!("{c}: {m}"),
    }
}

/// curl's stderr with its -# progress bar taken out: what is left is the error.
pub(crate) fn curl_error_text(stderr: &str) -> String {
    static BAR: LazyLock<Regex> = LazyLock::new(|| re(r"^[#O=\-\s]*(\d+(\.\d+)?%)?\s*$"));
    // The last redraw of the bar has no line end: the error follows it directly.
    static FILLED: LazyLock<Regex> = LazyLock::new(|| re(r"#+\s*\d+(\.\d+)?%"));
    let stderr = FILLED.replace_all(stderr, "\n");
    stderr.split(['\r', '\n']).filter(|l| !BAR.is_match(l)).map(str::trim).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The last percentage in a chunk of curl's -# bar.
pub(crate) fn last_percent(chunk: &str) -> Option<f32> {
    static PERCENT: LazyLock<Regex> = LazyLock::new(|| re(r"(\d+(?:\.\d+)?)%"));
    PERCENT.captures_iter(chunk).last().and_then(|m| m[1].parse().ok())
}

/// The last percentage of the bar so far. curl writes stderr a character at a time, so
/// a read can end inside a number: `cut` carries the unfinished end to the next read.
pub(crate) fn percent_across(cut: &mut Vec<u8>, chunk: &[u8]) -> Option<f32> {
    cut.extend_from_slice(chunk);
    let found = last_percent(&String::from_utf8_lossy(cut));
    let rest = cut.iter().rposition(|b| *b == b'%').map_or(0, |at| at + 1).max(cut.len().saturating_sub(8));
    cut.drain(..rest);
    found
}

/// The first `max` bytes of an answer as text, for an error message.
pub(crate) fn head(body: &[u8], max: usize) -> String {
    String::from_utf8_lossy(&body[..body.len().min(max)]).trim().to_string()
}
