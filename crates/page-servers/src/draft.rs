// The edit sheet's form, after DestinationsPage.qml's open() and buildDest(): a
// destination spread over text fields, and put back together for Save and Test.
use serde_json::{Map, Value};
use unisic_i18n::tr;
use unisic_upload::Destination;

#[derive(Clone, Default)]
pub struct Draft {
    /// The destination as opened. Keys the form does not own (method, deletionUrlPath,
    /// urlReplace, builtin, ...) survive the round trip through it.
    base: Destination,
    pub name: String,
    pub curl: bool,
    pub url: String,
    /// 0 multipart, 1 JSON body.
    pub body: usize,
    pub form_name: String,
    pub data: String,
    pub args: String,
    pub url_path: String,
    pub headers: String,
    pub client_id: String,
    pub user_key: String,
    pub user: String,
    pub s3_region: String,
    pub public_base: String,
}

fn json_text(map: &Map<String, Value>) -> String {
    if map.is_empty() { String::new() } else { Value::Object(map.clone()).to_string() }
}

/// A JSON object typed into a field; empty text is no object at all.
fn json_object(text: &str, invalid: &str) -> Result<Map<String, Value>, String> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    serde_json::from_str(text).map_err(|_| invalid.to_owned())
}

impl Draft {
    /// What "Add custom server" opens with.
    pub fn new_server() -> Self {
        Self { form_name: "file".into(), url_path: "$json:url$".into(), ..Default::default() }
    }

    pub fn of(d: &Destination) -> Self {
        Self {
            base: d.clone(),
            name: d.name.clone(),
            curl: d.is_curl(),
            url: d.request_url.clone(),
            body: usize::from(d.body == "json"),
            form_name: if d.file_form_name.is_empty() { "file".into() } else { d.file_form_name.clone() },
            data: d.data.clone(),
            args: json_text(&d.arguments),
            url_path: d.url_path.clone(),
            headers: json_text(&d.headers),
            client_id: d.imgur_client_id(),
            user_key: d.vgy_me_user_key(),
            user: d.user.clone(),
            s3_region: d.s3_region.clone(),
            public_base: d.public_url_base.clone(),
        }
    }

    /// The name the server had when the sheet opened; empty for a new one.
    pub fn original(&self) -> &str {
        &self.base.name
    }

    fn typed_url(&self) -> Destination {
        Destination { request_url: self.url.clone(), ..Default::default() }
    }

    // Off the URL field, so retyping the address swaps the credential field at once.
    pub fn imgur(&self) -> bool {
        !self.curl && self.typed_url().is_imgur()
    }

    pub fn vgy_me(&self) -> bool {
        !self.curl && self.typed_url().is_vgy_me()
    }

    /// The destination the form describes, or why Save and Test cannot use it yet.
    pub fn build(&self) -> Result<Destination, String> {
        let mut d = self.base.clone();
        d.name = self.name.trim().into();
        d.request_url = self.url.trim().into();
        if d.request_url.is_empty() {
            return Err(tr("Enter a request URL").into());
        }
        d.kind = if self.curl { "curl" } else { "http" }.into();
        if d.method.is_empty() {
            d.method = "POST".into();
        }
        let url_path = self.url_path.trim();
        if self.curl {
            d.user = self.user.trim().into();
            d.s3_region = self.s3_region.trim().into();
            // A signed S3 upload over plain http hands the file to anyone on the
            // path. This machine's own loopback (MinIO) never leaves it.
            let https = d.request_url.to_ascii_lowercase().starts_with("https://");
            if !d.s3_region.is_empty() && !https && !unisic_upload::is_local_address(&d.request_url) {
                return Err(tr("An S3 address must start with https://").into());
            }
            d.public_url_base = self.public_base.trim().into();
            // Empty means something here: a plain FTP or SFTP folder answers
            // nothing, and the link comes from the public URL base.
            d.url_path = url_path.into();
            d.headers = json_object(&self.headers, tr("Headers are not valid JSON. Fix or clear the field"))?;
        } else {
            d.url_path = if url_path.is_empty() { "$text$" } else { url_path }.into();
            let kind = if d.url_path.starts_with("$json:") { "json" } else { "text" };
            d.extra.insert("responseType".into(), kind.into());
            if self.imgur() {
                // The Client-ID field owns the Authorization header; any other
                // header the destination carries survives.
                let id = self.client_id.trim();
                if id.is_empty() {
                    d.headers.remove("Authorization");
                } else {
                    d.headers.insert("Authorization".into(), format!("Client-ID {id}").into());
                }
            } else {
                d.headers = json_object(&self.headers, tr("Headers are not valid JSON. Fix or clear the field"))?;
            }
            if self.body == 1 {
                d.file_form_name.clear();
                d.arguments.clear();
                d.body = "json".into();
                d.data = self.data.clone();
            } else {
                d.body.clear();
                d.data.clear();
                let form = self.form_name.trim();
                d.file_form_name = if form.is_empty() { "file" } else { form }.into();
                if self.vgy_me() {
                    d.arguments.retain(|k, _| !k.eq_ignore_ascii_case("userkey"));
                    let key = self.user_key.trim();
                    if !key.is_empty() {
                        d.arguments.insert("userkey".into(), key.into());
                    }
                } else {
                    d.arguments = json_object(&self.args, tr("Extra form fields are not valid JSON. Fix or clear the field"))?;
                }
            }
        }
        Ok(d)
    }

    /// `build` plus what only Save asks for. `names` are the servers there are.
    pub fn build_for_save(&self, names: &[String]) -> Result<Destination, String> {
        let mut d = self.build()?;
        if d.name.is_empty() {
            return Err(tr("Enter a name").into());
        }
        let renamed = self.original() != d.name;
        // Saving onto another server's name would silently replace its config.
        if renamed && names.contains(&d.name) {
            return Err(tr("A server with this name already exists").into());
        }
        // A renamed copy of a builtin is a custom server: with the flag it could
        // never be deleted, and the original would come back beside it.
        if renamed && !self.original().is_empty() {
            d.builtin = false;
        }
        Ok(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dest(json: Value) -> Destination {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn round_trip_keeps_what_the_form_does_not_own() {
        let d = dest(serde_json::json!({
            "name": "catbox.moe", "type": "http", "requestUrl": "https://catbox.moe/user/api.php", "method": "POST",
            "fileFormName": "fileToUpload", "arguments": {"reqtype": "fileupload"}, "urlPath": "$text$",
            "deletionUrlPath": "$json:del$", "urlReplace": "a", "urlReplaceWith": "b", "builtin": true,
            "responseType": "text", "somethingElse": 3,
        }));
        let draft = Draft::of(&d);
        assert_eq!(draft.args, r#"{"reqtype":"fileupload"}"#);
        assert_eq!(draft.build().unwrap(), d);
        assert_eq!(draft.build_for_save(&["catbox.moe".into()]).unwrap(), d);

        // Renamed: a custom copy, and never onto a name that is taken.
        let renamed = Draft { name: " mine ".into(), ..draft.clone() };
        let saved = renamed.build_for_save(&["catbox.moe".into()]).unwrap();
        assert!(saved.name == "mine" && !saved.builtin);
        let taken = renamed.build_for_save(&["catbox.moe".into(), "mine".into()]).unwrap_err();
        assert_eq!(taken, "A server with this name already exists");
        assert_eq!(Draft { name: " ".into(), ..draft }.build_for_save(&[]).unwrap_err(), "Enter a name");
    }

    #[test]
    fn what_stops_save_and_test() {
        let new = Draft::new_server();
        assert_eq!(new.build().unwrap_err(), "Enter a request URL");
        let typed = Draft { url: " https://h.test/up ".into(), ..new };
        let d = typed.build().unwrap();
        assert_eq!((d.request_url.as_str(), d.kind.as_str(), d.method.as_str()), ("https://h.test/up", "http", "POST"));
        assert_eq!((d.file_form_name.as_str(), d.url_path.as_str()), ("file", "$json:url$"));
        assert_eq!(d.extra["responseType"], "json");

        let bad = Draft { headers: "{oops".into(), ..typed.clone() };
        assert_eq!(bad.build().unwrap_err(), "Headers are not valid JSON. Fix or clear the field");
        // An array parses as JSON and is still not a set of headers.
        assert!(Draft { headers: "[1]".into(), ..typed.clone() }.build().is_err());
        let bad = Draft { args: "x".into(), ..typed.clone() };
        assert_eq!(bad.build().unwrap_err(), "Extra form fields are not valid JSON. Fix or clear the field");
        // The field is not shown for a JSON body, so it cannot block one.
        let json = Draft { body: 1, data: r#"{"f":"$base64$"}"#.into(), args: "x".into(), ..typed.clone() }.build().unwrap();
        assert_eq!((json.body.as_str(), json.data.as_str()), ("json", r#"{"f":"$base64$"}"#));
        assert!(json.file_form_name.is_empty() && json.arguments.is_empty());
        // An empty extractor is the whole answer for http, and nothing for curl.
        assert_eq!(Draft { url_path: " ".into(), ..typed.clone() }.build().unwrap().url_path, "$text$");

        let curl = Draft { curl: true, url: "sftp://h.test/dir/".into(), url_path: String::new(), user: "bob:pw".into(), ..typed };
        let d = curl.build().unwrap();
        assert_eq!((d.kind.as_str(), d.url_path.as_str(), d.user.as_str()), ("curl", "", "bob:pw"));
        let s3 = Draft { s3_region: "auto".into(), url: "http://bucket.test/%file%".into(), ..curl.clone() };
        assert_eq!(s3.build().unwrap_err(), "An S3 address must start with https://");
        assert!(Draft { url: "http://127.0.0.1:9000/b/%file%".into(), ..s3.clone() }.build().is_ok());
        assert!(Draft { url: "http://[::1]:9000/b/%file%".into(), ..s3.clone() }.build().is_ok());
        assert!(Draft { url: "http://127.0.0.1.evil.test/%file%".into(), ..s3.clone() }.build().is_err());
        assert!(Draft { url: "HTTPS://bucket.test/%file%".into(), ..s3 }.build().is_ok());
    }

    #[test]
    fn imgur_and_vgy_me_own_their_key() {
        let imgur = Draft { url: "https://api.imgur.com/3/image".into(), client_id: " abc ".into(), ..Draft::new_server() };
        assert!(imgur.imgur() && !imgur.vgy_me());
        let d = imgur.build().unwrap();
        assert_eq!(d.headers["Authorization"], "Client-ID abc");
        assert_eq!(Draft::of(&d).client_id, "abc");
        assert!(Draft { client_id: String::new(), ..Draft::of(&d) }.build().unwrap().headers.is_empty());
        // A file server at the same host has no Client-ID field.
        assert!(!Draft { curl: true, ..imgur }.imgur());

        let vgy = dest(serde_json::json!({"name": "v", "requestUrl": "https://vgy.me/upload", "arguments": {"UserKey": "old", "x": "1"}}));
        let draft = Draft { user_key: "new".into(), ..Draft::of(&vgy) };
        assert_eq!(draft.user_key, "new");
        let d = draft.build().unwrap();
        // One key, under the spelling vgy.me reads; the other fields stay.
        assert_eq!(d.arguments.len(), 2);
        assert_eq!((d.arguments["userkey"].as_str(), d.arguments["x"].as_str()), (Some("new"), Some("1")));
    }
}
