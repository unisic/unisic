// Uploads here go to a server this file starts on 127.0.0.1 and nowhere else:
// `curl::run` refuses every other host in a test build.
use crate::{curl::*, *};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Debug, Default)]
struct Seen {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl Seen {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

/// One-request-per-connection HTTP on a free loopback port. `answer` gives the
/// status and body; None holds the connection open without answering.
fn serve(mut answer: impl FnMut(&Seen) -> Option<(u16, String)> + Send + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let mut req = Seen {
                method: parts.next().unwrap_or("").into(),
                path: parts.next().unwrap_or("").into(),
                ..Default::default()
            };
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                let Some((k, v)) = line.trim_end().split_once(':') else { break };
                req.headers.insert(k.to_ascii_lowercase(), v.trim().into());
            }
            if req.headers.get("expect").is_some_and(|e| e.starts_with("100")) {
                stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
            }
            req.body = vec![0; req.headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0)];
            reader.read_exact(&mut req.body).unwrap();
            let reply = answer(&req);
            log.lock().unwrap().push(req);
            match reply {
                Some((status, body)) => {
                    let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                }
                // Held until the client hangs up, which is what a cancel must cause.
                None => {
                    let _ = reader.read(&mut [0; 1]);
                }
            }
        }
    });
    Server { url, seen }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("unisic-upload-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn dest(json: serde_json::Value) -> Destination {
    serde_json::from_value(json).unwrap()
}

fn png(name: &str) -> Payload {
    Payload::Data { bytes: b"\x89PNG fake".to_vec(), name: name.into(), mime: "image/png".into() }
}

fn one(d: &Destination, payload: &Payload) -> Result<Uploaded, String> {
    upload_to(std::slice::from_ref(d), std::slice::from_ref(&d.name), payload, &Job::default())
}

#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

// tests/UploadUrlTest.cpp: curlTarget, responseTemplate, offeredVariablesResolve
#[test]
fn urls_and_tokens() {
    for (url, name, want) in [
        ("sftp://host/dir", "a b.png", "sftp://host/dir/a%20b.png"),
        ("sftp://host/dir/", "a b.png", "sftp://host/dir/a%20b.png"),
        ("https://host/up/%file%?to=inbox", "a b.png", "https://host/up/a%20b.png?to=inbox"),
        ("https://host/up/%file%", "../../etc/x.png", "https://host/up/.._.._etc_x.png"),
        ("sftp://host/dir/", "../../etc/x.png", "sftp://host/dir/.._.._etc_x.png"),
    ] {
        assert_eq!(curl_target_url(url, name), want);
    }
    assert_eq!(request_url_with_file_name("https://api.host/v1/upload", "shot.png"), "https://api.host/v1/upload");

    assert_eq!(extract_url("https://host/$json:data.id$", br#"{"data":{"id":"abc123"}}"#), "https://host/abc123");
    let answer = br#"{"data":{"link":"https://host/x.png"},"files":[{"url":"u0"},{"url":"u1"}],"n":7}"#;
    assert_eq!(extract_url("$text$", answer), String::from_utf8_lossy(answer));
    assert_eq!(extract_url("$json:data.link$", answer), "https://host/x.png");
    assert_eq!(extract_url("$json:files[1].url$", answer), "u1");
    assert_eq!(extract_url("$json:n$", answer), "7");
    assert_eq!(extract_url(r#"$regex:"link":"([^"]+)"$"#, answer), "https://host/x.png");
    // PCRE as in QRegularExpression: look-around, back-references, group 1 only once a group took part.
    assert_eq!(extract_url(r#"$regex:(?<="link":")[^"]+$"#, answer), "https://host/x.png");
    assert_eq!(extract_url(r#"$regex:"url":(["'])(u1)\1$"#, answer), "\"");
    assert_eq!(extract_url(r#"$regex:(x)?"n":(\d)$"#, answer), "");
    assert_eq!(extract_url(r#"$regex:(?:x)?"n":\d$"#, answer), r#""n":7"#);
    assert_eq!(extract_url("$json:data.link$?d=$json:n$", answer), "https://host/x.png?d=7");
    // Nothing found is no link, never the spec itself.
    assert_eq!(extract_url("$json:nope.deeper$", answer), "");
    assert_eq!(extract_url("$regex:zzz(\\d+)$", answer), "");
    assert_eq!(extract_url("$regex:(unclosed$", answer), "");
    assert_eq!(extract_url("", answer), "");

    assert_eq!(server_error_message(br#"{"error":true,"messages":{"Unauthorized":"Bad key"}}"#), "Bad key");
    assert_eq!(server_error_message(br#"{"message":"too big"}"#), "too big");
    assert_eq!(server_error_message(b"<html>"), "");
}

// AppContext::importSettings: the file's servers replace the list, the one it names goes on top.
#[test]
fn a_settings_import_replaces_the_servers() {
    let dir = scratch("replace");
    let mut up = Uploads::open(&dir);
    up.save_destination(dest(serde_json::json!({"name": "gone", "requestUrl": "https://a"})), "").unwrap();
    let file = serde_json::json!([{"name": "old", "requestUrl": "https://b"}, {"name": "named", "requestUrl": "https://c"}, 7]);
    up.replace_all(file.as_array().unwrap().clone(), "named").unwrap();
    let names = Uploads::open(&dir).names();
    assert_eq!(names[..2], ["named", "old"]);
    // The built-in servers come back; what was only here does not.
    assert!(names.contains(&"catbox.moe".to_string()) && !names.contains(&"gone".to_string()), "{names:?}");
    assert_eq!(up.json()[0]["requestUrl"], "https://c");
}

#[test]
fn settings_cli_exports_and_imports_the_servers_too() {
    let dir = scratch("cli");
    // Only this test reads the settings and the servers from the default folders.
    unsafe {
        std::env::set_var("UNISIC_CONFIG", dir.join("config"));
        std::env::set_var("UNISIC_DATA", dir.join("data"));
    }
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(settings_cli(&args(&["unisic", "--version"])), None);
    assert_eq!(settings_cli(&args(&["unisic", "--export-settings"])), Some(2));
    let missing = dir.join("nope.json");
    assert_eq!(settings_cli(&args(&["unisic", "--import-settings", missing.to_str().unwrap()])), Some(1));
    let mut up = Uploads::open(dir.join("config"));
    up.save_destination(dest(serde_json::json!({"name": "mine", "requestUrl": "https://m"})), "").unwrap();
    up.set_active("mine").unwrap();
    let out = dir.join("out.json");
    assert_eq!(settings_cli(&args(&["unisic", "--export-settings", out.to_str().unwrap()])), Some(0));
    let root: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!((&root["destinations"][0]["name"], &root["settings"]["activeDestination"]), (&"mine".into(), &"mine".into()));
    // An import replaces the servers and puts the one it names on top; a file with none keeps them.
    let file = dir.join("in.json");
    std::fs::write(&file, r#"{"app":"unisic","settings":{"activeDestination":"theirs"},"destinations":[{"name":"x","requestUrl":"https://x"},{"name":"theirs","requestUrl":"https://t"}]}"#).unwrap();
    assert_eq!(settings_cli(&args(&["unisic", "--import-settings", file.to_str().unwrap()])), Some(0));
    assert_eq!(Uploads::open(dir.join("config")).names()[..2], ["theirs", "x"]);
    std::fs::write(&file, r#"{"app":"unisic","settings":{}}"#).unwrap();
    assert_eq!(settings_cli(&args(&["unisic", "--import-settings", file.to_str().unwrap()])), Some(0));
    assert_eq!(Uploads::open(dir.join("config")).names()[..2], ["theirs", "x"]);
}

// tests/UploadUrlTest.cpp: uploadChain
#[test]
fn chain_and_store() {
    let order: Vec<String> = ["a", "b", "c"].map(String::from).into();
    assert_eq!(upload_chain("b", &order, &order, true), ["b", "a", "c"]);
    assert_eq!(upload_chain("gone", &order, &["c".to_string()], true), ["a", "c"]);
    assert_eq!(upload_chain("c", &order, &order, false), ["c"]);
    assert!(upload_chain("a", &[], &[], true).is_empty());

    let dir = scratch("store");
    let mut up = Uploads::open(&dir);
    assert!(up.problem.is_none() && up.options == Options::default());
    assert_eq!(up.names()[0], "catbox.moe");
    assert!(up.destinations.iter().all(|d| d.needs().is_empty()), "every built-in server works with no setup");
    // No key of ours in what is written, and nobody else may read it.
    let raw = std::fs::read_to_string(up.file()).unwrap();
    assert!(!raw.contains("Client-ID") && !raw.contains("Authorization"), "{raw}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(up.file()).unwrap().permissions().mode() & 0o777, 0o600);
    }

    let scratch_dest = |name: &str, url: &str| dest(serde_json::json!({"name": name, "requestUrl": url}));
    up.save_destination(scratch_dest("first", "https://api.imgur.com/3/image"), "").unwrap();
    up.save_destination(scratch_dest("second", "https://vgy.me/upload"), "").unwrap();
    assert_eq!(up.find("first").unwrap().needs(), "Needs a Client-ID");
    assert_eq!(up.find("second").unwrap().needs(), "Needs a user key");
    up.set_active("second").unwrap();
    assert_eq!(up.active().unwrap().name, "second");
    let at = up.names().iter().position(|n| n == "first").unwrap();
    up.move_destination(at, 0).unwrap();
    assert_eq!(up.names()[..2], ["first", "second"]);
    // A rename keeps the place, and with it the active server.
    up.save_destination(scratch_dest("renamed", "https://api.imgur.com/3/image"), "first").unwrap();
    assert_eq!(up.names()[0], "renamed");
    assert!(up.find("first").is_none());
    // Both scratch servers need setup: the first is tried, the second never.
    let chain = up.chain_for("");
    assert_eq!(chain[0], "renamed");
    assert!(!chain.contains(&"second".to_string()) && chain.contains(&"catbox.moe".to_string()));

    let two = ["renamed".to_string(), "second".to_string()];
    let err = upload_to(&up.destinations, &two, &png("x.png"), &Job::default()).unwrap_err();
    assert!(err.starts_with("renamed: ") && err.contains("; second: "), "{err}");
    // A hand-picked server reports its own failure and stops there.
    let err = upload_to(&up.destinations, &two[..1], &png("x.png"), &Job::default()).unwrap_err();
    assert!(err.contains("Client-ID") && !err.contains("second"), "{err}");
    let err = upload_to(&up.destinations, &["gone".to_string()], &png("x.png"), &Job::default()).unwrap_err();
    assert!(err.contains("gone"), "{err}");

    // What this struct does not know survives a save, and a reopen sees the same list.
    let mut odd = scratch_dest("odd", "http://127.0.0.1:1/");
    odd.extra.insert("responseType".into(), "json".into());
    up.save_destination(odd.clone(), "").unwrap();
    let again = Uploads::open(&dir);
    assert_eq!(again.destinations, up.destinations);
    assert_eq!(again.find("odd").unwrap().extra["responseType"], "json");
    up.remove_destination("odd").unwrap();
    assert!(Uploads::open(&dir).find("odd").is_none());

    // A settings import: its list replaces ours, the server it names goes on top, the
    // built-ins come back, and the list it exports is the one it took.
    let list = vec![serde_json::json!({ "name": "a", "requestUrl": "https://a.test" }), serde_json::json!({ "name": "b", "requestUrl": "https://b.test" })];
    up.replace_all(list, "b").unwrap();
    assert_eq!(up.names()[..3], ["b", "a", "catbox.moe"]);
    assert!(up.find("second").is_none());
    assert_eq!(Uploads::open(&dir).json(), up.json());

    // A damaged file is set aside, not overwritten with the built-ins.
    std::fs::write(up.file(), r#"[{"name": "mine", "user": "bob:hunter2""#).unwrap();
    let broken = Uploads::open(&dir);
    let problem = broken.problem.unwrap();
    assert!(problem.contains("broken-") && !problem.contains("hunter2"), "{problem}");
    assert_eq!(broken.destinations.len(), 3);
    let kept = std::fs::read_dir(&dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains("broken-")).unwrap();
    assert!(std::fs::read_to_string(kept.path()).unwrap().contains("hunter2"));
    let _ = std::fs::remove_dir_all(&dir);
}

// Shapes the C++ app writes or reads by itself: one server it cannot read does not take
// the others with it, and the file as it was is kept, private.
#[test]
fn a_bad_server_is_left_out_and_the_rest_kept() {
    let dir = scratch("lenient");
    let file = dir.join("destinations.json");
    std::fs::write(
        &file,
        r#"[{"name":"mine","requestUrl":"https://a.test","headers":null,"arguments":[]},
            {"name":"other","requestUrl":"https://b.test","headers":"x","user":"bob:hunter2"},
            {"name":7}]"#,
    )
    .unwrap();
    let up = Uploads::open(&dir);
    assert!(up.find("mine").is_some_and(|d| d.headers.is_empty() && d.arguments.is_empty()));
    assert!(up.find("other").is_some());
    let problem = up.problem.unwrap();
    assert!(problem.contains("broken-") && !problem.contains("hunter2"), "{problem}");
    let kept = std::fs::read_dir(&dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains("broken-")).unwrap();
    assert!(std::fs::read_to_string(kept.path()).unwrap().contains(r#"{"name":7}"#));
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&kept.metadata().unwrap().permissions()) & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_config_is_cleaned() {
    let dir = scratch("old");
    std::fs::write(
        dir.join("destinations.json"),
        r#"[{"name":"0x0.st","builtin":true,"requestUrl":"https://0x0.st"},
            {"name":"Imgur (anonymous)","builtin":true,"requestUrl":"https://api.imgur.com/3/image",
             "headers":{"Authorization":"Client-ID REPLACE_WITH_YOUR_IMGUR_CLIENT_ID"}},
            {"name":"mine","requestUrl":"https://api.imgur.com/3/image","headers":{"Authorization":"Client-ID abc"}}]"#,
    )
    .unwrap();
    let up = Uploads::open(&dir);
    assert!(up.find("0x0.st").is_none());
    assert!(up.find("Imgur (anonymous)").unwrap().headers.is_empty());
    assert_eq!(up.find("mine").unwrap().imgur_client_id(), "abc");
    assert_eq!(up.find("mine").unwrap().needs(), "");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn retired_servers_leave_unless_the_user_needs_them() {
    let dir = scratch("retired");
    let listed = |name: &str, url: &str, arguments: Value| serde_json::json!({"name": name, "builtin": true, "requestUrl": url, "arguments": arguments});
    let litterbox = |time: &str| {
        let url = "https://litterbox.catbox.moe/resources/internals/api.php";
        listed("litterbox (72h)", url, serde_json::json!({"reqtype": "fileupload", "time": time}))
    };
    let uguu = || listed("uguu.se (48h)", "https://uguu.se/upload", serde_json::json!({}));
    let vgy = |arguments: Value| listed("vgy.me", "https://vgy.me/upload", arguments);
    let catbox = || listed("catbox.moe", "https://catbox.moe/user/api.php", serde_json::json!({"reqtype": "fileupload"}));
    let left = |list: Vec<Value>, active: &str| {
        let mut up = Uploads::open(&dir);
        up.replace_all(list, active).unwrap();
        assert_eq!(Uploads::open(&dir).names(), up.names(), "they do not come back");
        assert!(RETIRED.iter().all(|(name, ..)| up.find(name).is_none_or(|d| !d.builtin)), "one that stays can be deleted");
        up.names()
    };
    let now = ["catbox.moe", "tmpfiles.org (1h)", "buzzheavier.com"];
    assert_eq!(left(vec![catbox(), uguu(), litterbox("72h"), vgy(serde_json::json!({}))], "catbox.moe"), now);
    // The default server, a changed one, one with a key, and the user's own of that name.
    assert_eq!(left(vec![catbox(), litterbox("72h"), uguu()], "litterbox (72h)")[..2], ["litterbox (72h)", "catbox.moe"]);
    assert_eq!(left(vec![catbox(), litterbox("24h")], "")[1], "litterbox (72h)");
    assert_eq!(left(vec![catbox(), vgy(serde_json::json!({"userkey": "k"}))], "")[1], "vgy.me");
    assert_eq!(left(vec![catbox(), serde_json::json!({"name": "vgy.me", "requestUrl": "https://vgy.me/upload"})], "")[1], "vgy.me");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_sxcu_import_never_replaces_a_server_and_reads_no_large_file() {
    let dir = scratch("sxcu-twice");
    let file = dir.join("Host.sxcu");
    let mut up = Uploads::open(&dir);
    for (url, name) in [("https://a.example", "Host"), ("https://b.example", "Host 2"), ("https://c.example", "Host 3")] {
        std::fs::write(&file, format!(r#"{{"RequestURL":"{url}"}}"#)).unwrap();
        assert_eq!(up.import_sxcu(&file).unwrap(), name);
        assert_eq!(up.active().unwrap().request_url, url);
    }
    assert_eq!(up.find("Host").unwrap().request_url, "https://a.example");

    std::fs::File::create(&file).unwrap().set_len((1 << 20) + 1).unwrap();
    assert!(up.import_sxcu(&file).unwrap_err().starts_with("Cannot open"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sharex_list_is_added_once_and_keeps_its_active_server() {
    let dir = scratch("sharex-list");
    let mut up = Uploads::open(&dir);
    let list = [
        serde_json::json!({ "Name": "A", "RequestURL": "https://a.example" }),
        serde_json::json!({ "Name": "B", "RequestURL": "https://b.example" }),
        serde_json::json!({ "Name": "broken" }),
    ];
    assert_eq!(up.import_sharex(&list, Some(1)), Ok((2, vec!["broken".to_owned()], true)));
    assert_eq!(up.active().unwrap().name, "B");
    assert_eq!(up.import_sharex(&list, None).unwrap().0, 0, "the same servers again");
    let other = [serde_json::json!({ "Name": "A", "RequestURL": "https://c.example" })];
    assert_eq!(up.import_sharex(&other, None).unwrap().0, 1);
    assert_eq!(up.find("A 2").unwrap().request_url, "https://c.example");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sxcu_import() {
    let dir = scratch("sxcu");
    let file = dir.join("My Host.sxcu");
    std::fs::write(
        &file,
        r#"{"Version":"15.0.0","DestinationType":"ImageUploader","RequestMethod":"post",
            "RequestURL":"https://up.example/api","Parameters":{"k":"v w"},
            "Headers":{"X-Api-Key":"s3cret"},"Body":"MultipartFormData","Arguments":{"a":"1"},
            "FileFormName":"img","URL":"https://up.example/{json:data.id}.png",
            "DeletionURL":"{json:data.del}","ThumbnailURL":"{response}"}"#,
    )
    .unwrap();
    let mut up = Uploads::open(&dir);
    assert_eq!(up.import_sxcu(&file).unwrap(), "My Host");
    let d = up.active().unwrap();
    assert_eq!(d.name, "My Host");
    assert_eq!(d.request_url, "https://up.example/api?k=v+w");
    assert_eq!((d.method.as_str(), d.file_form_name.as_str()), ("POST", "img"));
    assert_eq!(d.url_path, "https://up.example/$json:data.id$.png");
    assert_eq!((d.deletion_url_path.as_str(), d.thumbnail_url_path.as_str()), ("$json:data.del$", "$text$"));
    assert_eq!(d.headers["X-Api-Key"], "s3cret");
    assert_eq!(d.extra["responseType"], "json");

    // ShareX's "URL" is the response template, never the endpoint.
    std::fs::write(&file, r#"{"URL":"https://up.example/{json:id}"}"#).unwrap();
    assert!(up.import_sxcu(&file).unwrap_err().contains("RequestURL"));
    std::fs::write(&file, r#"{"RequestURL":"https://x.example","RegexList":["a"],"URL":"{regex:1|1}"}"#).unwrap();
    assert!(up.import_sxcu(&file).unwrap_err().contains("RegexList"));
    std::fs::write(&file, "not json").unwrap();
    assert!(up.import_sxcu(&file).unwrap_err().starts_with("Not a valid .sxcu file"));
    assert!(up.import_sxcu(&dir.join("absent.sxcu")).unwrap_err().starts_with("Cannot open"));

    std::fs::write(&file, r#"{"Name":"J","RequestURL":"https://x.example","Body":"JSON","Data":"{\"f\":\"{json:x}\"}"}"#).unwrap();
    up.import_sxcu(&file).unwrap();
    let d = up.active().unwrap();
    assert_eq!((d.body.as_str(), d.url_path.as_str(), d.data.as_str()), ("json", "$text$", r#"{"f":"$json:x$"}"#));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn multipart_upload() {
    let server = serve(|_| Some((200, r#"{"data":{"link":"https://cdn.test/page/x.png","del":"D1","thumb":"T1"}}"#.into())));
    let d = dest(serde_json::json!({
        "name": "local", "requestUrl": format!("{}/up/%file%?q=1", server.url), "fileFormName": "img",
        "headers": {"Authorization": "Client-ID sekret", "X-Odd": "a\"b\r\noutput = \"/tmp/pwned\""},
        "arguments": {"reqtype": "fileupload", "note": "a=b;c \"q\""},
        "urlPath": "$json:data.link$", "deletionUrlPath": "https://cdn.test/del/$json:data.del$",
        "thumbnailUrlPath": "$json:data.thumb$", "urlReplace": "/page/", "urlReplaceWith": "/dl/",
    }));
    let job = Job::default();
    let done = upload_to(std::slice::from_ref(&d), &["local".into()], &png("my \"shot\".png"), &job).unwrap();
    assert_eq!(done.url, "https://cdn.test/dl/x.png");
    assert_eq!(done.delete_url, "https://cdn.test/del/D1");
    assert_eq!((done.thumbnail_url.as_str(), done.server.as_str()), ("T1", "local"));
    assert!(done.failed.is_empty());
    assert_eq!(job.progress(), Some(1.0));

    let seen = server.seen.lock().unwrap()[0].clone();
    assert_eq!((seen.method.as_str(), seen.path.as_str()), ("POST", "/up/my%20shot.png?q=1"));
    assert_eq!(seen.headers["authorization"], "Client-ID sekret");
    // The newline was dropped, so the rest stayed inside the header's value.
    assert_eq!(seen.headers["x-odd"], "a\"boutput = \"/tmp/pwned\"");
    assert!(seen.headers["content-type"].starts_with("multipart/form-data; boundary="));
    let body = seen.text();
    assert!(body.contains("name=\"reqtype\"\r\n\r\nfileupload\r\n"), "{body}");
    assert!(body.contains("name=\"note\"\r\n\r\na=b;c \"q\"\r\n"), "{body}");
    assert!(body.contains("name=\"img\"; filename=\"my shot.png\"\r\nContent-Type: image/png\r\n\r\n\u{FFFD}PNG fake\r\n"), "{body}");
}

#[test]
fn file_upload_and_test_image() {
    let server = serve(|_| Some((200, " https://cdn.test/t.png \n".into())));
    let d = dest(serde_json::json!({"name": "t", "requestUrl": server.url, "urlPath": "$text$", "method": "PUT"}));
    assert_eq!(test_destination(&d, &Job::default()).unwrap(), "https://cdn.test/t.png");
    let seen = server.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.method, "PUT");
    // The generated image arrives whole, and is one.
    let at = seen.body.windows(8).position(|w| w == b"\x89PNG\r\n\x1a\n").unwrap();
    let image = image::load_from_memory(&seen.body[at..]).unwrap();
    assert_eq!((image.width(), image.height()), (64, 64));
    assert!(seen.text().contains("filename=\"unisic-test.png\""));

    let dir = scratch("file");
    let file = dir.join("clip one.txt");
    std::fs::write(&file, "hello file").unwrap();
    let done = one(&d, &Payload::File(file.clone())).unwrap();
    assert_eq!(done.url, "https://cdn.test/t.png");
    let body = server.seen.lock().unwrap()[1].text();
    assert!(body.contains("filename=\"clip one.txt\"\r\nContent-Type: text/plain\r\n\r\nhello file\r\n"), "{body}");

    // regularFileOnly: a folder, a missing file and a link are refused before curl runs.
    let before = server.seen.lock().unwrap().len();
    assert!(one(&d, &Payload::File(dir.clone())).unwrap_err().starts_with("Cannot read"));
    assert!(one(&d, &Payload::File(dir.join("absent"))).unwrap_err().starts_with("Cannot read"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&file, dir.join("link.txt")).unwrap();
        assert!(one(&d, &Payload::File(dir.join("link.txt"))).unwrap_err().starts_with("Cannot read"));
    }
    assert_eq!(server.seen.lock().unwrap().len(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_body_upload() {
    let server = serve(|_| Some((201, r#"{"content":{"download_url":"https://raw.test/x.png"}}"#.into())));
    let d = dest(serde_json::json!({
        "name": "gh", "requestUrl": format!("{}/repo/contents/%file%", server.url), "method": "put", "body": "json",
        "headers": {"Authorization": "Bearer tok"},
        "data": r#"{"message":"Upload $filename$","type":"$mime$","content":"$base64$"}"#,
        "urlPath": "$json:content.download_url$",
    }));
    assert_eq!(one(&d, &png("a.png")).unwrap().url, "https://raw.test/x.png");
    let seen = server.seen.lock().unwrap()[0].clone();
    assert_eq!((seen.method.as_str(), seen.path.as_str()), ("PUT", "/repo/contents/a.png"));
    assert_eq!(seen.headers["content-type"], "application/json");
    assert_eq!(seen.text(), r#"{"message":"Upload a.png","type":"image/png","content":"iVBORyBmYWtl"}"#);
    // The staged body does not outlive the transfer.
    let prefix = format!("unisic-upload-{}-", std::process::id());
    let left: Vec<_> = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix) && e.path().is_file())
        .collect();
    // Other tests stage files at the same moment; none of them is a JSON body.
    assert!(left.iter().all(|e| !std::fs::read_to_string(e.path()).unwrap_or_default().contains("iVBORyBmYWtl")));
}

#[test]
fn curl_destinations() {
    // A plain PUT whose address ends in the file name, the answer parsed (buzzheavier's shape).
    let server = serve(|_| Some((200, r#"{"data":{"id":"abc"}}"#.into())));
    let put = dest(serde_json::json!({
        "name": "put", "type": "curl", "requestUrl": format!("{}/%file%", server.url),
        "urlPath": "https://host.test/$json:data.id$", "headers": {"X-Token": "t0k"}, "user": "bob:hunter2",
    }));
    assert_eq!(one(&put, &png("a b.png")).unwrap().url, "https://host.test/abc");
    let seen = server.seen.lock().unwrap()[0].clone();
    assert_eq!((seen.method.as_str(), seen.path.as_str()), ("PUT", "/a%20b.png"));
    assert_eq!(seen.body, b"\x89PNG fake");
    assert_eq!(seen.headers["x-token"], "t0k");
    assert_eq!(seen.headers["authorization"], "Basic Ym9iOmh1bnRlcjI=");

    // A folder: the name is appended, the link comes from the public base.
    let folder = dest(serde_json::json!({
        "name": "dav", "type": "curl", "requestUrl": format!("{}/shots/", server.url), "publicUrlBase": "https://pub.test/s/",
    }));
    assert_eq!(one(&folder, &png("a b.png")).unwrap().url, "https://pub.test/s/a%20b.png");
    assert_eq!(server.seen.lock().unwrap()[1].path, "/shots/a%20b.png");
    // Neither an extractor nor a base: uploaded, and no link to give.
    let bare = Destination { public_url_base: String::new(), ..folder.clone() };
    assert_eq!(one(&bare, &png("x.png")).unwrap().url, "");

    // S3: a SigV4-signed PUT with the picture's type; the object's address is the link.
    let s3 = dest(serde_json::json!({
        "name": "s3", "type": "curl", "requestUrl": format!("{}/bucket/", server.url), "user": "AKIDEXAMPLE:secretkey", "s3Region": "eu-west-1",
    }));
    assert_eq!(one(&s3, &png("o.png")).unwrap().url, format!("{}/bucket/o.png", server.url));
    let seen = server.seen.lock().unwrap()[3].clone();
    let auth = &seen.headers["authorization"];
    assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/") && auth.contains("/eu-west-1/s3/aws4_request"), "{auth}");
    assert!(!auth.contains("secretkey"));
    assert_eq!(seen.headers["content-type"], "image/png");
    // Signed requests do not leave this machine over plain http.
    let plain = Destination { request_url: "http://bucket.example/".into(), ..s3.clone() };
    assert_eq!(one(&plain, &png("o.png")).unwrap_err(), "An S3 address must start with https://");

    // Schemes: a file server address may be ftp or sftp, never a local file.
    let local = Destination { request_url: "file:///tmp/".into(), ..bare.clone() };
    assert!(one(&local, &png("x.png")).is_err());
    assert!(!std::path::Path::new("/tmp/x.png").exists() || cfg!(windows));
}

// Nothing of the destination is on the command line, where any local user reads it.
#[test]
fn secrets_stay_off_argv() {
    let secret = "s3kr1t-value";
    let file = std::path::Path::new("/nonexistent/in.png");
    let http = dest(serde_json::json!({
        "name": "h", "requestUrl": format!("https://h.test/up?key={secret}"), "headers": {"Authorization": secret},
        "arguments": {"userkey": secret},
    }));
    let sftp = dest(serde_json::json!({
        "name": "s", "type": "curl", "requestUrl": "sftp://h.test/dir", "user": format!("bob:{secret}"), "insecure": true,
    }));
    let s3 = Destination { request_url: "https://b.test/".into(), s3_region: "auto".into(), ..sftp.clone() };
    for d in [&http, &sftp, &s3] {
        let request = build(d, file, "in.png", "image/png", false).unwrap();
        assert!(request.args.iter().all(|a| !a.contains(secret) && !a.contains("h.test")), "{:?}", request.args);
        assert!(request.config.contains(secret));
        assert_eq!(request.args.contains(&"--insecure".to_string()), d.name == "s" && d.s3_region.is_empty());
        // And what a caller may log of it shows no secret either.
        assert!(!redact(&request.config).contains(secret), "{}", redact(&request.config));
    }
    let strict = Destination { insecure: false, ..sftp };
    assert!(!build(&strict, file, "in.png", "image/png", false).unwrap().args.contains(&"--insecure".to_string()));
}

// catbox.moe answers in plain text: a sentence is why it refused, not the link.
#[test]
fn a_sentence_is_no_link() {
    let server = serve(|seen| {
        Some((200, if seen.path == "/said" { "File too large, sorry" } else { "files.test/a.png" }.into()))
    });
    let at = |path: &str| dest(serde_json::json!({"name": path, "requestUrl": format!("{}{path}", server.url), "urlPath": "$text$"}));
    assert_eq!(one(&at("/said"), &png("x.png")).unwrap_err(), "Server reported error: File too large, sorry");
    let done = upload_to(&[at("/said"), at("/took")], &["/said".into(), "/took".into()], &png("x.png"), &Job::default()).unwrap();
    assert_eq!((done.url.as_str(), done.server.as_str(), done.failed.len()), ("files.test/a.png", "/took", 1));
}

// Known limits are held against the file before a byte of it goes out: the loopback
// guard of a test run would answer "Refused" had the upload got that far.
#[test]
fn a_file_over_the_limit_is_not_sent() {
    let dir = scratch("limit");
    let mut up = Uploads::open(&dir);
    let litterbox = "https://litterbox.catbox.moe/resources/internals/api.php";
    up.save_destination(dest(serde_json::json!({"name": "litterbox (72h)", "requestUrl": litterbox})), "").unwrap();
    let file = dir.join("clip.mp4");
    let sized = |bytes: u64| std::fs::File::create(&file).unwrap().set_len(bytes).unwrap();
    let send = |names: &[&str]| {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        upload_to(&up.destinations, &names, &Payload::File(file.clone()), &Job::default()).unwrap_err()
    };
    let limit = 200 << 20;
    sized(limit);
    assert!(send(&["catbox.moe"]).starts_with("Refused"));
    sized(limit + 1);
    assert_eq!(send(&["catbox.moe"]), "The file is 210 MB, catbox.moe takes at most 200 MB");
    // The chain goes on to the server that takes it, and says why the others did not.
    let err = send(&["catbox.moe", "tmpfiles.org (1h)", "litterbox (72h)"]);
    assert!(err.contains("takes at most 200 MB; ") && err.contains("takes at most 100 MB; ") && err.contains("litterbox (72h): Refused"), "{err}");
    sized((1 << 30) + 1);
    assert!(send(&["litterbox (72h)"]).ends_with("takes at most 1 GB"));
    // A server whose limit is not known gets the file, as does one of the user's own.
    assert_eq!(dest(serde_json::json!({"name": "catbox.moe", "requestUrl": "https://mine.test/"})).size_limit(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn errors_quote_the_server() {
    let server = serve(|seen| {
        Some(match seen.path.as_str() {
            "/json" => (400, r#"{"error":true,"messages":{"Unauthorized":"The userkey is not valid"}}"#.into()),
            "/text" => (413, "File too large, 5 MB at most".into()),
            // A file server address gets the file name appended.
            "/s3/x.png" => (403, "<Error><Code>SignatureDoesNotMatch</Code><Message>Check your key</Message></Error>".into()),
            "/flag" => (200, r#"{"error":true,"message":"quota reached"}"#.into()),
            _ => (200, "<html>welcome</html>".into()),
        })
    });
    let at = |path: &str| dest(serde_json::json!({"name": path, "requestUrl": format!("{}{path}", server.url), "urlPath": "$json:url$"}));
    let err = one(&at("/json"), &png("x.png")).unwrap_err();
    assert!(err.contains("400") && err.ends_with(": The userkey is not valid"), "{err}");
    let err = one(&at("/text"), &png("x.png")).unwrap_err();
    assert!(err.contains("413") && err.ends_with(": File too large, 5 MB at most"), "{err}");
    let s3 = Destination { kind: "curl".into(), s3_region: "auto".into(), user: "k:s".into(), url_path: String::new(), ..at("/s3") };
    let err = one(&s3, &png("x.png")).unwrap_err();
    assert!(err.contains("403") && err.ends_with(": SignatureDoesNotMatch: Check your key"), "{err}");
    assert_eq!(one(&at("/flag"), &png("x.png")).unwrap_err(), "Server reported error: quota reached");
    assert_eq!(
        one(&at("/page"), &png("x.png")).unwrap_err(),
        "Upload succeeded but no URL found in response: <html>welcome</html>"
    );
    // The progress bar is not part of an error.
    assert!(!one(&at("/text"), &png("x.png")).unwrap_err().contains('#'));
    // Nobody listening: curl's own words.
    let dead = dest(serde_json::json!({"name": "dead", "requestUrl": "http://127.0.0.1:1/", "urlPath": "$text$"}));
    let err = one(&dead, &png("x.png")).unwrap_err();
    assert!(err.to_lowercase().contains("connect"), "{err}");
    // And a host that is not this machine is never contacted from a test.
    let far = dest(serde_json::json!({"name": "far", "requestUrl": "https://example.com/", "urlPath": "$text$"}));
    assert!(one(&far, &png("x.png")).unwrap_err().starts_with("Refused"));
}

#[test]
fn failure_chain_and_links() {
    let server = serve(|_| Some((200, "https://cdn.test/ok.png".into())));
    let dir = scratch("chain");
    let mut up = Uploads::open(&dir);
    // Only local servers: the built-in public hosts must not be in any chain here.
    for name in up.names() {
        up.remove_destination(&name).unwrap();
    }
    up.save_destination(dest(serde_json::json!({"name": "dead", "requestUrl": "http://127.0.0.1:1/", "urlPath": "$text$"})), "").unwrap();
    up.save_destination(dest(serde_json::json!({"name": "live", "requestUrl": server.url, "urlPath": "$text$"})), "").unwrap();
    let file = dir.join("shot.png");
    std::fs::write(&file, "png").unwrap();

    let links = upload_file_with(&up, &file, &Job::default()).unwrap();
    assert_eq!((links.url.as_str(), links.server.as_str(), links.link()), ("https://cdn.test/ok.png", "live", "https://cdn.test/ok.png"));
    assert!(links.copy && links.short_url.is_empty());
    assert!(links.note.starts_with("dead failed, uploaded to live. dead: "), "{}", links.note);
    assert_eq!(links.fell_back_from, "dead");
    assert!(!links.fell_back_why.is_empty() && !links.fell_back_why.starts_with("dead: "), "{}", links.fell_back_why);
    let why = &links.fell_back_why;
    assert_eq!(links.toast(true), format!("dead failed, uploaded to live, link copied. {why}"));
    assert_eq!(links.toast(false), format!("dead failed, uploaded to live: {}. {why}", links.link()));
    let plain = Links { url: "https://h/x".into(), server: "live".into(), ..Default::default() };
    assert_eq!((plain.toast(true), plain.toast(false)), ("Uploaded, link copied".into(), "Uploaded: https://h/x".into()));
    assert_eq!(Links::default().toast(true), "Uploaded");
    assert!(plain.opens_in_browser());
    assert!(!Links { url: "file:///etc/passwd".into(), ..Default::default() }.opens_in_browser());

    // Chain off: the active server's own error, and the other one is not asked.
    up.options = Options { failure_chain: false, ..Default::default() };
    let asked = server.seen.lock().unwrap().len();
    let err = upload_file_with(&up, &file, &Job::default()).unwrap_err();
    assert!(!err.starts_with("dead: ") && err.to_lowercase().contains("connect"), "{err}");
    assert_eq!(server.seen.lock().unwrap().len(), asked);

    // A shortener that cannot be reached (refused here: it is not local) costs only
    // the short form. No copy when the user turned that off.
    up.set_active("live").unwrap();
    up.options = Options { shorten_url: true, copy_link: false, ..Default::default() };
    let links = upload_file_with(&up, &file, &Job::default()).unwrap();
    assert_eq!(links.link(), "https://cdn.test/ok.png");
    assert!(!links.copy && links.note.starts_with("is.gd could not shorten the link"), "{}", links.note);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shortener() {
    assert_eq!(parse_shorten_reply("isgd", true, b"https://is.gd/AbC12\n").unwrap(), "https://is.gd/AbC12");
    assert_eq!(parse_shorten_reply("tinyurl", true, b"https://tinyurl.com/2xyz").unwrap(), "https://tinyurl.com/2xyz");
    // The other service's host, plain http, a bare host, a page, a failed request.
    for (service, ok, body) in [
        ("isgd", true, &b"https://tinyurl.com/2xyz"[..]),
        ("isgd", true, b"http://is.gd/AbC12"),
        ("isgd", true, b"https://is.gd/"),
        ("isgd", true, b"<html>https://is.gd/AbC12</html>"),
        ("isgd", true, b"https://is.gd/a\nhttps://is.gd/b"),
        ("isgd", false, b"https://is.gd/AbC12"),
        ("tinyurl", true, b"Error"),
    ] {
        assert_eq!(parse_shorten_reply(service, ok, body), Err(String::new()), "{}", String::from_utf8_lossy(body));
    }
    assert_eq!(parse_shorten_reply("isgd", false, b"Error: Please enter a valid URL"), Err("Please enter a valid URL".into()));

    let server = serve(|seen| Some(if seen.path.contains("bad") { (400, "Error: no".into()) } else { (200, "https://is.gd/q1".into()) }));
    let api = format!("{}/create.php?format=simple&", server.url);
    assert_eq!(shorten_at(&api, "isgd", "https://cdn.test/a b.png?x=1&y=2").unwrap(), "https://is.gd/q1");
    let seen = server.seen.lock().unwrap()[0].clone();
    assert_eq!((seen.method.as_str(), seen.path.as_str()), ("GET", "/create.php?format=simple&url=https%3A%2F%2Fcdn.test%2Fa%20b.png%3Fx%3D1%26y%3D2"));
    assert_eq!(shorten_at(&api, "isgd", "bad").unwrap_err(), "no");
    assert!(shorten("isgd", "https://cdn.test/x").unwrap_err().starts_with("Refused"));
}

#[test]
fn cancel_kills_curl() {
    // Answers nothing: the transfer hangs until it is canceled.
    let server = serve(|_| None);
    let d = dest(serde_json::json!({"name": "slow", "requestUrl": server.url, "urlPath": "$text$"}));
    let job = Arc::new(Job::default());
    let (worker_job, dests) = (job.clone(), vec![d.clone(), Destination { name: "next".into(), ..d }]);
    let names = ["slow".to_string(), "next".to_string()];
    let worker = std::thread::spawn(move || upload_to(&dests, &names, &png("x.png"), &worker_job));
    while server.seen.lock().unwrap().is_empty() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let pid = job.pid();
    assert_ne!(pid, 0);
    #[cfg(target_os = "linux")]
    assert!(alive(pid));
    job.cancel();
    assert_eq!(worker.join().unwrap().unwrap_err(), "Upload canceled");
    // Reaped, not just signalled, and the next server of the chain was not started.
    #[cfg(target_os = "linux")]
    assert!(!alive(pid));
    assert_eq!(job.pid(), pid);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(server.seen.lock().unwrap().len(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn no_curl_left_after_success_or_failure() {
    let server = serve(|seen| Some(if seen.path == "/no" { (500, "boom".into()) } else { (200, "https://cdn.test/x".into()) }));
    for path in ["/yes", "/no"] {
        let d = dest(serde_json::json!({"name": "d", "requestUrl": format!("{}{path}", server.url), "urlPath": "$text$"}));
        let job = Job::default();
        let sent = upload_to(std::slice::from_ref(&d), &["d".into()], &png("x.png"), &job);
        assert_eq!(sent.is_ok(), path == "/yes");
        assert!(job.pid() != 0 && !alive(job.pid()));
    }
}

#[test]
fn curl_lookup_and_config() {
    let dir = scratch("path");
    let name = format!("tool{}", std::env::consts::EXE_SUFFIX);
    std::fs::write(dir.join(&name), "").unwrap();
    let path = std::env::join_paths([dir.join("empty"), dir.clone()]).unwrap();
    assert_eq!(find_in(&path, "tool"), Some(dir.join(&name)));
    assert_eq!(find_in(&path, "absent"), None);
    assert_eq!(config_line("header", "a: \"b\\c\"\r\nurl = x"), "header = \"a: \\\"b\\\\c\\\"url = x\"\n");
    assert_eq!(mime_for("A.JPG"), "image/jpeg");
    assert_eq!(mime_for("noext"), "application/octet-stream");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn progress_survives_any_split_of_the_bar() {
    let bar = b"\r##                 5.3%\r######## 42%\r################ 100.0%\n";
    for size in 1..bar.len() {
        let (mut cut, mut seen) = (Vec::new(), Vec::new());
        for chunk in bar.chunks(size) {
            seen.extend(crate::extract::percent_across(&mut cut, chunk));
        }
        // A read holding two redraws reports the later one only.
        assert!(seen.iter().all(|p| [5.3, 42., 100.].contains(p)) && seen.is_sorted(), "{seen:?} in reads of {size} bytes");
        assert_eq!(seen.last(), Some(&100.), "in reads of {size} bytes");
    }
}

#[test]
fn the_header_pill_reads_the_uploads_under_way() {
    use std::sync::{Arc, atomic::AtomicU32};
    let job = |p| Arc::new(AtomicU32::new(p));
    assert_eq!(summed(&[]), None);
    assert_eq!(summed(&[job(0)]), Some(None));
    // Unknown ones wait; the known ones are averaged.
    assert_eq!(summed(&[job(0), job(201), job(601)]), Some(Some(0.4)));
}

#[test]
fn a_get_says_the_status_and_sends_the_headers() {
    let server = serve(|seen| Some(if seen.path == "/gone" { (404, "nope".into()) } else { (200, "0123456789".into()) }));
    assert_eq!(get(&format!("{}/x", server.url), &["Authorization: Bearer k"], 100).unwrap(), (200, b"0123456789".to_vec()));
    assert_eq!(server.seen.lock().unwrap()[0].headers["authorization"], "Bearer k");
    assert_eq!(get(&format!("{}/gone", server.url), &[], 100).unwrap(), (404, b"nope".to_vec()));
    // A body over the limit is not taken, as GameArt aborts at 8 MB.
    assert!(get(&format!("{}/x", server.url), &[], 4).is_err());
    assert!(get("https://example.invalid/", &[], 100).unwrap_err().starts_with("Refused"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_child_ends_with_the_thread_that_started_it() {
    use std::os::unix::process::ExitStatusExt;
    let mut child = std::thread::spawn(|| {
        let mut command = std::process::Command::new("sleep");
        command.arg("5");
        crate::die_with_parent(&mut command);
        command.spawn().unwrap()
    })
    .join()
    .unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
}

#[test]
fn funic_addresses_and_destination() {
    use crate::funic;
    assert_eq!(funic::origin("img.example.com/app/api").unwrap(), "https://img.example.com");
    assert_eq!(funic::origin(" http://10.0.0.2:3000/ ").unwrap(), "http://10.0.0.2:3000");
    assert!(funic::origin("ftp://x").is_err() && funic::origin("").is_err());
    let c = funic::start("https://img.example.com", "my pc").unwrap();
    assert!(c.url.starts_with("https://img.example.com/app/connect?challenge=") && c.url.ends_with("&name=my%20pc"));
    assert_eq!(c.code.len(), 9);
    let d = funic::destination("https://img.example.com", "uk_1");
    let body = br#"{"url":"/f/a.png","thumbnail":"/t/a.png","delete":"/app?delete=a.png"}"#;
    assert_eq!(crate::extract_url(&d.url_path, body), "https://img.example.com/f/a.png");
    assert_eq!(crate::extract_url(&d.deletion_url_path, body), "https://img.example.com/app?delete=a.png");
    assert_eq!(crate::extract_url(&d.thumbnail_url_path, body), "https://img.example.com/t/a.png");
    assert_eq!(d.name, "Funic (img.example.com)");
}

// A link of any page can offer a server: it must not take the uploads over, nor another server's name.
#[test]
fn an_offered_funic_joins_the_end_of_the_list() {
    let mut up = Uploads::open(&scratch("offered"));
    let first = up.names()[0].clone();
    let name = up.add_offered(crate::funic::destination("https://img.example.com", "uk_1")).unwrap();
    assert_eq!((up.names()[0].as_str(), up.names().last()), (first.as_str(), Some(&name)));

    // The same server again brings its new key only, wherever the user has put it.
    up.set_active(&name).unwrap();
    let count = up.names().len();
    assert_eq!(up.add_offered(crate::funic::destination("https://img.example.com", "uk_2")), Ok(name.clone()));
    assert_eq!((up.names().len(), up.names()[0].as_str()), (count, name.as_str()));
    assert!(up.json()[0].to_string().contains("uk_2"));

    // Another address under the name of a server that is here gets a name of its own.
    let mut other = crate::funic::destination("https://other.example.com", "uk_3");
    other.name.clone_from(&name);
    assert_eq!(up.add_offered(other), Ok(format!("{name} 2")));
    assert!(up.json()[0].to_string().contains("uk_2"));
}

#[test]
fn a_funic_link_uses_the_accounts_own_domain() {
    use crate::funic::{self, Item, Server};
    let server = serve(|seen| {
        assert_eq!(seen.path, "/api/files?format=json");
        let link = match seen.headers.get("authorization").map(String::as_str) {
            Some("Bearer own") => r#","link":"https://i.friend.com/f/a.png""#,
            Some("Bearer odd") => r#","link":"file:///etc/passwd""#,
            _ => "",
        };
        Some((200, format!(r#"{{"url":"/f/a.png","thumbnail":"/t/a.png","delete":"/app?delete=a.png"{link}}}"#)))
    });
    let plain = format!("{}/f/a.png", server.url);
    for (key, link) in [("own", "https://i.friend.com/f/a.png"), ("odd", &plain), ("none", &plain)] {
        let done = one(&funic::destination(&server.url, key), &png("a.png")).unwrap();
        assert_eq!((done.url.as_str(), done.delete_url), (link, format!("{}/app?delete=a.png", server.url)), "{key}");
    }
    let funic = Server::of(&funic::destination(&server.url, "own")).unwrap();
    let item = |link: Option<&str>| Item { name: "a.png".into(), link: link.map(Into::into), ..Default::default() };
    assert_eq!(funic.link(&item(None)), plain);
    assert_eq!(funic.link(&item(Some("https://i.friend.com/f/a.png"))), "https://i.friend.com/f/a.png");
    assert_eq!(funic.link(&item(Some("file:///etc/passwd"))), plain);
}

#[test]
fn a_large_file_goes_to_funic_in_parts() {
    use crate::funic;
    let whole: Vec<u8> = (0..1100u32).map(|i| (i % 251) as u8).collect();
    let big = |name: &str| Payload::Data { bytes: whole.clone(), name: name.into(), mime: "video/mp4".into() };
    let got = Arc::new(Mutex::new(Vec::new()));
    let (store, mut broke, mut lost) = (got.clone(), false, false);
    let server = serve(move |seen| {
        let mut file = store.lock().unwrap();
        Some(match (seen.method.as_str(), seen.path.split('?').next().unwrap()) {
            ("POST", "/api/parts") if seen.path.contains("exe") => (415, "no".into()),
            ("POST", "/api/parts") => (200, r#"{"id":"abc123"}"#.into()),
            ("PUT", "/api/parts/abc123") if file.len() == 400 && !broke => {
                broke = true;
                (502, "<html>".into())
            }
            ("PUT", "/api/parts/abc123") => {
                let at: usize = seen.path.split("at=").nth(1).unwrap().parse().unwrap();
                if at != file.len() {
                    return Some((409, file.len().to_string()));
                }
                file.extend_from_slice(&seen.body);
                // This part arrives and its answer does not.
                if file.len() == 1100 && !lost {
                    lost = true;
                    return Some((502, String::new()));
                }
                (200, file.len().to_string())
            }
            ("POST", "/api/files") => (200, r#"{"url":"/f/a1.mp4","delete":"/app?delete=a1.mp4","thumbnail":"/t/a1.mp4"}"#.into()),
            _ => (204, String::new()),
        })
    });
    let to = funic::destination(&server.url, "uk_1");
    assert_eq!(one(&to, &big("my clip.mp4")).unwrap().url, format!("{}/f/a1.mp4", server.url));
    assert_eq!(*got.lock().unwrap(), whole);
    let paths: Vec<String> = server.seen.lock().unwrap().drain(..).map(|s| {
        assert_eq!(s.headers["authorization"], "Bearer uk_1");
        format!("{} {}", s.method, s.path)
    }).collect();
    assert_eq!(paths, [
        "POST /api/parts?name=my%20clip.mp4&size=1100",
        "PUT /api/parts/abc123?at=0",
        "PUT /api/parts/abc123?at=400",
        "PUT /api/parts/abc123?at=400",
        "PUT /api/parts/abc123?at=800",
        "PUT /api/parts/abc123?at=800",
        "POST /api/files?format=json&name=my%20clip.mp4&parts=abc123",
    ]);
    assert_eq!(one(&to, &big("x.exe")).unwrap_err(), "HTTP 415: no");

    // A Funic from before parts gets the file in one request.
    let old = serve(|seen| Some(if seen.path.starts_with("/api/parts") { (404, "<html>".into()) } else { (200, r#"{"url":"/f/a1.mp4"}"#.into()) }));
    assert!(one(&funic::destination(&old.url, "uk_1"), &big("a.mp4")).is_ok());

    // One that refuses a part: said once, and what it holds is dropped.
    let full = serve(|seen| Some(match seen.method.as_str() {
        "PUT" => (507, "the server is out of disk space".into()),
        "POST" => (200, r#"{"id":"abc123"}"#.into()),
        _ => (204, String::new()),
    }));
    assert_eq!(one(&funic::destination(&full.url, "uk_1"), &big("a.mp4")).unwrap_err(), "HTTP 507: the server is out of disk space");
    assert_eq!(full.seen.lock().unwrap().iter().map(|s| s.method.clone()).collect::<Vec<_>>(), ["POST", "PUT", "DELETE"]);
}

#[test]
fn a_proxys_413_page_is_put_in_words() {
    let server = serve(|_| Some((413, "<html><head><title>413 Request Entity Too Large</title>".into())));
    let d = dest(serde_json::json!({"name": "d", "requestUrl": server.url, "urlPath": "$text$"}));
    assert_eq!(one(&d, &png("a.png")).unwrap_err(), "The file is too large for this server or the proxy in front of it");
}

#[test]
fn a_connected_funic_is_managed_with_its_key() {
    use crate::funic::{self, Deleted, Fail, Query};
    let server = serve(|seen| {
        let trashed = |n: &str| format!(r#"[{{"name":"{n}","original":"a","size":1,"video":false,"pending":false,"deleted":5}}]"#);
        Some(match (seen.method.as_str(), seen.path.as_str()) {
            _ if seen.path.starts_with("/t/") => (if seen.path == "/t/theirs.png" { 200 } else { 404 }, String::new()),
            _ if seen.headers.get("authorization").map(String::as_str) != Some("Bearer uk_1") => (401, "no".into()),
            ("GET", "/api/trash") => (200, trashed("mine.mp4")),
            ("GET", "/api/trash/mine.mp4") => (200, "RIFF....WEBPVP8 ".into()),
            ("GET", "/api/trash/odd.png") => (200, "<html>".into()),
            ("GET", _) => (200, r#"[{"name":"a1.png","starred":true,"later":1},{"name":"../../x.png"},{"name":"a.b.png"},{"name":"b2.tgz"},{"name":"b3.P/F"}]"#.into()),
            _ => (204, String::new()),
        })
    });
    let job = Job::default();
    let dest = funic::destination(&server.url, "uk_1");
    let funic = funic::Server::of(&dest).unwrap();
    assert!(funic::Server::of(&Destination { deletion_url_path: String::new(), ..dest }).is_none());

    // The question is encoded, and names that are no stored names never get further.
    let query = Query { text: "a&b=c".into(), collection: Some(3), ..Default::default() };
    let items = funic.files(&query, 60, 60, &job).unwrap();
    assert_eq!(items.iter().map(|i| (i.name.as_str(), i.starred)).collect::<Vec<_>>(), [("a1.png", true), ("b2.tgz", false)]);
    assert_eq!(items.iter().map(funic::Item::other).collect::<Vec<_>>(), [false, true]);
    assert_eq!(server.seen.lock().unwrap()[0].path, "/api/files?limit=60&offset=60&q=a%26b%3Dc&collection=3");

    // 204 comes for every name, so what it did is looked up.
    assert_eq!(funic.delete_sent("mine.mp4", &job), Ok(Deleted::Trashed));
    assert_eq!(funic.delete_sent("gone.png", &job), Ok(Deleted::Gone));
    assert!(matches!(funic.delete_sent("theirs.png", &job), Err(Fail::Other(_))));

    funic.change(&["a1.png".into()], serde_json::json!({ "starred": false }), &job).unwrap();
    let last = server.seen.lock().unwrap().last().cloned().unwrap();
    assert_eq!((last.method.as_str(), serde_json::from_str::<serde_json::Value>(&last.text()).unwrap()), ("PATCH", serde_json::json!({ "names": ["a1.png"], "starred": false })));

    assert!(funic.preview("mine.mp4", true, &job).unwrap().is_some());
    assert_eq!(funic.preview("odd.png", true, &job), Ok(None));
    assert_eq!(funic.preview("a1.png", false, &job), Ok(None));
    assert!(!server.seen.lock().unwrap().last().unwrap().headers.contains_key("authorization"), "a public picture needs no key");

    let revoked = funic::Server::of(&funic::destination(&server.url, "uk_2")).unwrap();
    assert_eq!(revoked.trash(&job), Err(Fail::Key));

    assert_eq!(funic::file_of("https://img.example.com/app?delete=a1.png"), Some(("https://img.example.com", "a1.png")));
    assert!(funic::file_of("https://img.example.com/app?delete=../a.png").is_none() && funic::file_of("https://other.example/d/1").is_none());
}

#[test]
fn a_funic_file_link_names_one_file_and_brings_only_media() {
    use crate::funic::Link;
    let link = Link::parse("edit/Img.Example.com:8443/a1.png").unwrap();
    assert_eq!((link.edit, link.host.as_str(), link.name.as_str()), (true, "img.example.com:8443", "a1.png"));
    assert_eq!(Link::parse(&link.to_string()), Some(link));
    for bad in [
        "copy/a@b.example/a1.png", "copy/b.example/../a1.png", "copy/b.example/..", "copy/b.example/a1.png?x", "copy//a1.png", "copy/:80/a1.png",
        "copy/b.example%2f/a1.png", "copy/b.example:x/a1.png", "copy/b.example/a1.exe", "open/b.example/a1.png", "copy/b.example/a1.png/", "copy/-/", "",
    ] {
        assert_eq!(Link::parse(bad), None, "{bad}");
    }

    // The mock names no content type, as a page that is no file would name another one.
    let server = serve(|seen| Some((if seen.path == "/f/a1.png?raw" { 200 } else { 404 }, "x".into())));
    let host = server.url.strip_prefix("http://").unwrap();
    let dir = scratch("funic-link");
    let ask = |name: &str| Link::parse(&format!("copy/{host}/{name}")).unwrap().fetch(&dir.join("got"), &Job::default());
    assert_eq!(ask("a1.png"), Err("The server did not send a picture or a video".into()));
    assert!(ask("gone.png").unwrap_err().contains("404"));
    assert_eq!(server.seen.lock().unwrap().iter().map(|s| s.path.as_str()).collect::<Vec<_>>(), ["/f/a1.png?raw", "/f/gone.png?raw"]);
}

#[test]
fn only_unisic_app_and_what_is_under_it_is_ours() {
    use crate::funic::ours;
    for host in ["unisic.app", "funic.unisic.app", "a.b.unisic.app:8443"] {
        assert!(ours(host), "{host}");
    }
    for host in ["notunisic.app", "unisic.app.example.com", "funic-unisic.app", "unisic.app:x", "[::1]", "localhost"] {
        assert!(!ours(host), "{host}");
    }
}
