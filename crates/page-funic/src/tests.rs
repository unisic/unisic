use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::Mutex,
};
use unisic_upload::{Uploads, funic::destination};

const FILES: usize = 130;

/// A Funic of the test's own on loopback: its files, those of them in the trash, and what
/// was asked of it.
#[derive(Default)]
struct Mock {
    files: Vec<Value>,
    trash: Vec<Value>,
    asked: Vec<String>,
    refuse: bool,
    broken: bool,
    /// What it says about changes; None is a server too old for that.
    version: Option<u64>,
    /// What still fits, in bytes; None is a server too old to tell.
    left: Option<u64>,
}

impl Mock {
    fn answer(&mut self, asked: &str, body: &Value) -> (u16, Value) {
        self.asked.push(format!("{asked} {body}"));
        if self.refuse {
            return (401, json!({ "error": "no" }));
        }
        if self.broken {
            return (502, Value::Null);
        }
        let (method, address) = asked.split_once(' ').unwrap();
        let (path, query) = address.split_once('?').unwrap_or((address, ""));
        let number = |key: &str| query.split('&').find_map(|p| p.strip_prefix(key)?.strip_prefix('=')?.parse::<usize>().ok());
        let named = |i: &Value| body["names"].as_array().is_none_or(|n| n.contains(&i["name"]));
        match (method, path) {
            ("GET", "/api/files") => {
                let q = query.split('&').find_map(|p| p.strip_prefix("q=")).unwrap_or("");
                let found = self.files.iter().filter(|i| i["original"].as_str().unwrap().contains(q));
                (200, found.skip(number("offset").unwrap()).take(number("limit").unwrap()).cloned().collect())
            }
            ("GET", "/api/trash") => (200, json!(self.trash)),
            ("GET", "/api/changes") => self.version.map_or((404, Value::Null), |v| (200, json!(v))),
            ("GET", "/api/space") => self.left.map_or((404, Value::Null), |left| (200, json!({ "used": 5, "limit": null, "left": left }))),
            ("GET", "/api/tags") => (200, json!(["cat"])),
            ("GET", "/api/collections") => (200, json!([{ "id": 7, "name": "Trip", "files": 1 }])),
            ("PATCH", "/api/files") => {
                for i in self.files.iter_mut().filter(|i| named(i)) {
                    if body.get("starred").is_some() {
                        i["starred"] = body["starred"].clone();
                    }
                    if let Some(add) = body.get("add_tags") {
                        i["tags"] = add.clone();
                    }
                }
                (200, json!({}))
            }
            ("DELETE", "/api/files") => {
                let (gone, left) = std::mem::take(&mut self.files).into_iter().partition(named);
                self.files = left;
                self.trash.extend::<Vec<Value>>(gone);
                (204, Value::Null)
            }
            ("POST", "/api/trash") => {
                let (back, left) = std::mem::take(&mut self.trash).into_iter().partition(named);
                self.trash = left;
                self.files.splice(0..0, Vec::<Value>::into_iter(back));
                (204, Value::Null)
            }
            ("DELETE", "/api/trash") => {
                self.trash.retain(|i| !named(i));
                (204, Value::Null)
            }
            _ => (404, Value::Null),
        }
    }
}

fn serve() -> (Arc<Mutex<Mock>>, String) {
    let files = (0..FILES).map(|i| json!({ "name": format!("f{i}.webp"), "original": format!("shot-{i}.png"), "size": 1000, "created": 1_700_000_000 - i }));
    let mock = Arc::new(Mutex::new(Mock { files: files.collect(), ..Mock::default() }));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let shared = mock.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut asked = String::new();
            reader.read_line(&mut asked).unwrap();
            let (mut line, mut length) = (String::new(), 0);
            while reader.read_line(&mut line).is_ok_and(|_| !line.trim().is_empty()) {
                if let Some((_, n)) = line.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")) {
                    length = n.trim().parse().unwrap();
                }
                line.clear();
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let (status, answer) = shared.lock().unwrap().answer(asked.rsplit_once(' ').unwrap().0, &serde_json::from_slice(&body).unwrap_or_default());
            let answer = if answer.is_null() { String::new() } else { answer.to_string() };
            write!(stream, "HTTP/1.1 {status} -\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
        }
    });
    (mock, origin)
}

fn page(cx: &mut TestAppContext) -> (Arc<Mutex<Mock>>, Entity<FunicPage>, &mut VisualTestContext) {
    let dir = std::env::temp_dir().join(format!("unisic-page-funic-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Every test sets the same value, so the race between them is harmless.
    unsafe { std::env::set_var("UNISIC_DATA", &dir) };
    let (mock, origin) = serve();
    let mut uploads = Uploads::open(&dir);
    uploads.destinations = vec![destination(&origin, "key")];
    cx.update(|cx| {
        unisic_kit::input::bind_text_keys(cx);
        funic::refresh(&uploads, cx);
    });
    let (view, cx) = cx.add_window_view(|_, cx| FunicPage::new(cx));
    cx.simulate_resize(gpui::size(px(1060.), px(700.)));
    settle(cx);
    (mock, view, cx)
}

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

fn press(name: &'static str, modifiers: Modifiers, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on the page")).center();
    cx.simulate_click(at, modifiers);
    settle(cx);
}

fn names(view: &Entity<FunicPage>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, _| v.shown().iter().map(|i| i.name.clone()).collect())
}

#[gpui::test]
fn files_come_in_parts_and_a_deleted_one_goes_through_the_trash_and_back(cx: &mut TestAppContext) {
    let (mock, view, cx) = page(cx);
    assert_eq!(names(&view, cx).len(), PAGE);
    view.read_with(cx, |v, _| v.scroll.set_offset(point(px(0.), px(-100_000.))));
    settle(cx);
    view.read_with(cx, |v, _| assert!(v.list.len() == FILES && !v.more));

    view.read_with(cx, |v, _| v.scroll.set_offset(point(px(0.), px(0.))));
    settle(cx);
    press("select-0", Modifiers::default(), cx);
    press("thumb-2", Modifiers::shift(), cx);
    let act = |f: fn(&mut FunicPage, &mut Window, &mut Context<FunicPage>), cx: &mut VisualTestContext| {
        view.update_in(cx, f);
        settle(cx);
    };
    act(|v, window, cx| { v.key("delete", false, window, cx); }, cx);
    assert_eq!(names(&view, cx).len(), FILES - 3);
    assert_eq!(mock.lock().unwrap().trash.len(), 3);

    act(|v, _, cx| v.show_trash(true, cx), cx);
    assert_eq!(names(&view, cx), ["f0.webp", "f1.webp", "f2.webp"]);
    act(|v, _, cx| v.restore(vec!["f1.webp".into()], cx), cx);
    // Delete asks first here, and Return is not the answer.
    act(|v, window, cx| { v.key("delete", false, window, cx); }, cx);
    act(|v, window, cx| { v.key("enter", false, window, cx); }, cx);
    assert!(view.read_with(cx, |v, _| v.modal_open()));
    assert_eq!(mock.lock().unwrap().trash.len(), 2);
    act(|v, _, cx| v.accept(cx), cx);
    assert_eq!(names(&view, cx), ["f2.webp"]);
    act(|v, _, cx| v.show_trash(false, cx), cx);
    assert_eq!(names(&view, cx)[0], "f1.webp");
}

#[gpui::test]
fn a_star_and_the_details_reach_the_server_and_the_search_waits_for_the_typing(cx: &mut TestAppContext) {
    let (mock, view, cx) = page(cx);
    press("star-1", Modifiers::default(), cx);
    assert_eq!(mock.lock().unwrap().files[1]["starred"], true);
    assert!(view.read_with(cx, |v, _| v.list[1].starred && !v.list[0].starred));

    view.update(cx, |v, cx| {
        v.open_details(vec!["f0.webp".into()], cx);
        v.type_tags("dog, cat", cx);
        v.save_details(cx);
        assert!(v.modal_open(), "open until the server took it");
    });
    settle(cx);
    view.read_with(cx, |v, _| assert!(!v.modal_open() && v.list[0].tags == ["dog", "cat"]));

    let asked = mock.lock().unwrap().asked.len();
    view.update(cx, |v, cx| {
        for text in ["shot-1", "shot-12", "shot-129"] {
            v.query.text = text.into();
            v.requery(TYPING, cx);
        }
    });
    settle(cx);
    assert_eq!(mock.lock().unwrap().asked.len(), asked);
    cx.executor().advance_clock(TYPING);
    settle(cx);
    assert_eq!(names(&view, cx), ["f129.webp"]);
    assert_eq!(mock.lock().unwrap().asked[asked..].iter().filter(|a| a.contains("/api/files")).count(), 1);
}

#[gpui::test]
fn a_file_being_compressed_is_asked_about_again_and_a_refused_key_says_so(cx: &mut TestAppContext) {
    let (mock, view, cx) = page(cx);
    mock.lock().unwrap().files[0]["pending"] = true.into();
    view.update(cx, |v, cx| v.reload(cx));
    settle(cx);
    assert!(view.read_with(cx, |v, _| v.list[0].pending));
    mock.lock().unwrap().files[0]["pending"] = false.into();
    cx.executor().advance_clock(POLL);
    settle(cx);
    assert!(view.read_with(cx, |v, _| !v.list[0].pending && v.load.is_none()));

    mock.lock().unwrap().refuse = true;
    view.update(cx, |v, cx| v.reload(cx));
    settle(cx);
    view.read_with(cx, |v, _| assert!(v.fail == Some(Fail::Key) && v.list.is_empty()));
}

#[gpui::test]
fn a_file_added_elsewhere_appears_and_the_keyboard_stays_on_its_own(cx: &mut TestAppContext) {
    let (mock, view, cx) = page(cx);
    let add = |name: &str| {
        let mut mock = mock.lock().unwrap();
        mock.files.insert(0, json!({ "name": name, "original": name, "size": 1 }));
        mock.version = mock.version.map(|v| v + 1);
    };
    add("old.png");
    cx.executor().advance_clock(RETRY);
    settle(cx);
    assert_eq!(names(&view, cx)[0], "f0.webp", "a server too old to tell is not asked again");

    mock.lock().unwrap().version = Some(5);
    view.update(cx, |v, cx| v.open(v.server.clone(), cx));
    settle(cx);
    assert_eq!(names(&view, cx)[0], "old.png");
    view.update(cx, |v, _| v.toggle_select("f0.webp"));
    add("new.png");
    cx.executor().advance_clock(PAUSE);
    settle(cx);
    assert_eq!(names(&view, cx)[..3], ["new.png", "old.png", "f0.webp"]);
    view.read_with(cx, |v, _| assert!(v.cursor == 1 && v.selection.contains("f0.webp")));

    // The server is away for a moment: the list stays, and what it missed comes after.
    mock.lock().unwrap().broken = true;
    cx.executor().advance_clock(PAUSE);
    settle(cx);
    assert_eq!(names(&view, cx)[0], "new.png");
    mock.lock().unwrap().broken = false;
    add("later.png");
    cx.executor().advance_clock(RETRY);
    settle(cx);
    assert_eq!(names(&view, cx)[0], "later.png");

    // Without the server the page asks nothing more.
    cx.update(|_, cx| {
        let mut uploads = Uploads::open(&std::env::temp_dir());
        uploads.destinations.clear();
        funic::refresh(&uploads, cx);
    });
    settle(cx);
    let asked = mock.lock().unwrap().asked.len();
    cx.executor().advance_clock(RETRY);
    settle(cx);
    assert_eq!(mock.lock().unwrap().asked.len(), asked);
}

#[gpui::test]
fn the_space_left_is_read_when_the_server_tells_it(cx: &mut TestAppContext) {
    let (mock, view, cx) = page(cx);
    assert_eq!(view.read_with(cx, |v, _| (v.space.left, v.choices.tags.len())), (None, 2), "an older server");
    mock.lock().unwrap().left = Some(7 << 30);
    view.update(cx, |v, cx| v.ask(cx));
    settle(cx);
    assert_eq!(view.read_with(cx, |v, _| (v.space.used, v.space.left)), (5, Some(7 << 30)));
}
