// ShareX custom uploader (.sxcu) to a destination: the common image and file
// uploader shape, unknown fields ignored.
use crate::{Destination, extract::leaf};
use regex::Regex;
use unisic_i18n::{arg, tr};
use serde_json::{Map, Value};
use std::sync::LazyLock;

/// ShareX's `{response}`, `{json:path}` and `{regex:...}` as our `$...$` tokens.
fn translate_tokens(text: &str) -> String {
    static BRACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{(json|regex):([^}]+)\}").expect("a fixed pattern"));
    BRACE.replace_all(&text.replace("{response}", "$text$"), "$$${1}:${2}$$").into_owned()
}

pub(crate) fn to_destination(raw: &[u8], fallback_name: &str) -> Result<Destination, String> {
    let sx: Map<String, Value> = serde_json::from_slice(raw).map_err(|e| arg(tr("Not a valid .sxcu file: %1"), &[&e]))?;
    let text = |keys: &[&str]| keys.iter().find_map(|k| sx.get(*k)).map(leaf).unwrap_or_default();
    let object = |key: &str| sx.get(key).and_then(Value::as_object).cloned().unwrap_or_default();

    // Only RequestURL is the endpoint. ShareX's "URL" is the response template.
    let mut request_url = text(&["RequestURL", "RequestUrl"]);
    if request_url.is_empty() {
        return Err(tr("The .sxcu file has no RequestURL").into());
    }
    let params = object("Parameters");
    if !params.is_empty()
        && let Ok(mut url) = url::Url::parse(&request_url)
    {
        url.query_pairs_mut().extend_pairs(params.iter().map(|(k, v)| (k, leaf(v))));
        request_url = url.into();
    }

    let json_body = text(&["Body"]).eq_ignore_ascii_case("JSON");
    let url_path = Some(translate_tokens(&text(&["URL"]))).filter(|p| p.contains('$')).unwrap_or_else(|| "$text$".into());
    let deletion_url_path = translate_tokens(&text(&["DeletionURL", "DeletionUrl"]));
    let thumbnail_url_path = translate_tokens(&text(&["ThumbnailURL", "ThumbnailUrl"]));
    // ShareX's RegexList is numbered patterns, ours is one literal pattern: importing
    // it as it is would resolve every link to garbage.
    if sx.contains_key("RegexList") || [&url_path, &deletion_url_path, &thumbnail_url_path].iter().any(|p| p.contains("$regex:")) {
        return Err(tr("This .sxcu uses ShareX RegexList response parsing, which Unisic can't import yet. \
                    Edit the destination's URL extractor to a $json:…$ or $text$ token after importing.")
            .into());
    }
    let method = Some(text(&["RequestMethod", "RequestType"]).to_uppercase()).filter(|m| !m.is_empty()).unwrap_or_else(|| "POST".into());
    let mut extra = Map::new();
    extra.insert("responseType".into(), if json_body || url_path.contains("$json:") { "json" } else { "text" }.into());
    Ok(Destination {
        name: Some(text(&["Name"])).filter(|n| !n.is_empty()).unwrap_or_else(|| fallback_name.into()),
        kind: "http".into(),
        request_url,
        method,
        file_form_name: text(&["FileFormName"]),
        headers: object("Headers"),
        arguments: object("Arguments"),
        body: if json_body { "json".into() } else { String::new() },
        data: if json_body { translate_tokens(&text(&["Data"])) } else { String::new() },
        url_path,
        deletion_url_path,
        thumbnail_url_path,
        extra,
        ..Default::default()
    })
}
