//! Marks a game sets by itself in a kept session: kills, deaths and round ends, only from the
//! interfaces the games offer for it. Counter-Strike 2 posts its state to a local address named
//! in a file in its cfg folder (Game State Integration); League of Legends answers on
//! 127.0.0.1:2999 while a match runs (Live Client Data API). No game's memory, picture or
//! files are read, and nothing leaves this computer.

use crate::{
    Phase, Shared, game,
    marks::MarkKind::{self, Death, Kill, Round},
};
use serde_json::Value;
use std::{
    fs,
    hash::{BuildHasher, RandomState},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};
use unisic_i18n::{arg, tr};

/// Named in the game's cfg file, so it cannot move while the game runs.
const PORT: u16 = 24317;
const CFG: &str = "gamestate_integration_unisic.cfg";
/// Far above the few kilobytes the game sends with the parts asked for.
const MOST_BYTES: usize = 64 * 1024;

static ON: AtomicBool = AtomicBool::new(false);

/// Whether the games' marks are wanted; true when that changed and `set_up` is due.
pub fn want(on: bool) -> bool {
    ON.swap(on, Relaxed) != on
}

/// Brings Counter-Strike 2's cfg folder in line with `want`: our file written, or taken away.
/// The token the game will send, None without the game, and what failed. Reads and writes files.
pub fn set_up() -> (Option<String>, Option<String>) {
    // One at a time, and each looks at what is wanted now: a quick off and on ends on.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap();
    let (token, failed) = configure(&cfg_dirs(&game::steam_roots()), ON.load(Relaxed));
    (token, failed.map(|e| arg(tr("Could not set up Counter-Strike 2: %1"), &[&e])))
}

/// Counter-Strike 2's cfg folder in every library of the Steam clients at `clients`.
fn cfg_dirs(clients: &[PathBuf]) -> Vec<PathBuf> {
    let text = |path: PathBuf| String::from_utf8_lossy(&game::read_small(path)).into_owned();
    let mut roots = clients.to_vec();
    for client in clients {
        roots.extend(game::library_paths(&text(client.join("steamapps/libraryfolders.vdf"))).into_iter().map(PathBuf::from));
    }
    let mut dirs: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| {
            let folder = game::manifest_install_dir(&text(root.join("steamapps/appmanifest_730.acf")));
            // The same library through a link, or listed by two clients, counts once.
            (!folder.is_empty()).then(|| root.join("steamapps/common").join(folder).join("game/csgo/cfg").canonicalize().ok())?
        })
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// A folder that cannot be written does not keep the others from it: the last failure is told.
fn configure(dirs: &[PathBuf], on: bool) -> (Option<String>, Option<String>) {
    let failed = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let files: Vec<PathBuf> = dirs.iter().map(|dir| dir.join(CFG)).collect();
    if !on {
        let left = files.iter().filter(|f| f.exists()).filter_map(|f| fs::remove_file(f).err().map(|e| failed(f, e)));
        return (None, left.last());
    }
    // A running game keeps the token it read at its start, so a token once written stays.
    let written: Vec<String> = files.iter().map(|f| String::from_utf8_lossy(&game::read_small(f)).into_owned()).collect();
    let token = written
        .iter()
        .find_map(|text| game::vdf_values(text, "token").into_iter().find(|t| t.len() == 32 && t.bytes().all(|b| b.is_ascii_hexdigit())))
        .unwrap_or_else(|| format!("{:016x}{:016x}", RandomState::new().hash_one(0), RandomState::new().hash_one(1)));
    let text = format!(
        r#""Unisic"
{{
	"uri" "http://127.0.0.1:{PORT}/"
	"timeout" "5.0"
	"buffer" "0.1"
	"throttle" "0.1"
	"heartbeat" "10.0"
	"auth" {{ "token" "{token}" }}
	"data"
	{{
		"provider" "1"
		"map" "1"
		"round" "1"
		"player_id" "1"
		"player_state" "1"
		"player_match_stats" "1"
	}}
}}
"#
    );
    let (mut ready, mut failure) = (false, None);
    for (file, old) in files.iter().zip(&written) {
        match if *old == text { Ok(()) } else { fs::write(file, &text) } {
            Ok(()) => ready = true,
            Err(e) => failure = Some(failed(file, e)),
        }
    }
    (ready.then_some(token), failure)
}

/// Listens to the games until the recording of `shared` ends.
pub(crate) fn watch(shared: &Arc<Shared>) {
    let (cs2, lol) = (shared.clone(), shared.clone());
    thread::spawn(move || {
        // A failure was told when the setting was turned on, or at the app's start.
        if let (Some(token), _) = set_up() {
            cs2_marks(&cs2, PORT, &token);
        }
    });
    thread::spawn(move || lol_marks(&lol));
}

fn over(shared: &Shared) -> bool {
    shared.aborted() || shared.stopping() || [Phase::Encoding as u8, Phase::Done as u8].contains(&shared.phase.load(Relaxed))
}

fn tell(shared: &Shared, problem: String) {
    shared.problems.lock().unwrap().push(problem);
}

/// A number, which the games' interfaces may also send as text.
fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}

/// What the last state of Counter-Strike 2 said.
#[derive(Default)]
struct Cs2 {
    /// The player's own kills and deaths; None while there is nothing to compare with.
    seen: Option<(i64, i64)>,
    live: bool,
}

impl Cs2 {
    fn read(&mut self, state: &Value) -> Vec<MarkKind> {
        let mut out = Vec::new();
        let Some(phase) = state["map"]["phase"].as_str() else {
            *self = Self::default();
            return out;
        };
        let warmup = phase.eq_ignore_ascii_case("warmup");
        // After a death the player sent is whoever is being watched.
        let me = state["provider"]["steamid"].as_str();
        let own = me.is_some() && me == state["player"]["steamid"].as_str();
        let stats = &state["player"]["match_stats"];
        let now = number(&stats["kills"]).zip(number(&stats["deaths"])).filter(|_| own);
        // Fewer than before is a new match, not a play.
        if let (Some(was), Some(now)) = (self.seen, now)
            && !warmup
            && now.0 >= was.0
            && now.1 >= was.1
        {
            out.extend((now.0 > was.0).then_some(Kill));
            out.extend((now.1 > was.1).then_some(Death));
        }
        self.seen = now;
        let round = state["round"]["phase"].as_str().unwrap_or("");
        out.extend((self.live && round == "over" && !warmup).then_some(Round));
        self.live = round == "live";
        out
    }
}

fn cs2_marks(shared: &Shared, port: u16, token: &str) {
    let began = Instant::now();
    let mut told = false;
    let listener = loop {
        if over(shared) {
            return;
        }
        // The ring this one replaces may still hold the port for a moment.
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).and_then(|l| l.set_nonblocking(true).map(|()| l)) {
            Ok(listener) => break listener,
            Err(_) if !told && began.elapsed() > Duration::from_secs(5) => {
                told = true;
                tell(shared, arg(tr("Counter-Strike 2 marks are off: another program uses port %1"), &[&port]));
            }
            Err(_) => thread::sleep(Duration::from_secs(1)),
        }
    };
    let mut game = Cs2::default();
    while !over(shared) {
        // The game waits for an answer before it sends the next state, so one at a time is enough.
        let Ok((stream, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        // Any page in a browser can post to this port; only the game knows the token.
        if let Some(state) = post(stream).and_then(|body| serde_json::from_slice::<Value>(&body).ok())
            && state["auth"]["token"].as_str() == Some(token)
        {
            game.read(&state).into_iter().for_each(|kind| _ = shared.mark(kind));
        }
    }
}

/// The body of the one POST request on `stream`, answered; None for anything else, for more
/// than `MOST_BYTES`, and for a request not whole within 2 s.
fn post(mut stream: TcpStream) -> Option<Vec<u8>> {
    let until = Instant::now() + Duration::from_secs(2);
    stream.set_nonblocking(false).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut got = Vec::new();
    let more = |stream: &mut TcpStream, got: &mut Vec<u8>| {
        let left = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
        stream.set_read_timeout(Some(left)).ok()?;
        let mut chunk = [0; 4096];
        let n = stream.read(&mut chunk).ok().filter(|n| *n > 0)?;
        got.extend_from_slice(&chunk[..n]);
        (got.len() <= MOST_BYTES).then_some(())
    };
    let head = loop {
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        more(&mut stream, &mut got)?;
    };
    let text = String::from_utf8_lossy(&got[..head]).to_ascii_lowercase();
    let field = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)?.trim_start().strip_prefix(':')).map(str::trim);
    let length: usize = field("content-length")?.parse().ok()?;
    if !text.starts_with("post ") || length > MOST_BYTES - head.min(MOST_BYTES) {
        return None;
    }
    if field("expect") == Some("100-continue") {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").ok()?;
    }
    while got.len() < head + length {
        more(&mut stream, &mut got)?;
    }
    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    Some(got[head..head + length].to_vec())
}

/// A match of League of Legends.
struct Lol {
    /// The player's own name, without the tag after "#".
    me: String,
    /// The newest event seen; None before the first answer, whose events are in the past.
    last: Option<i64>,
}

impl Lol {
    fn new(name: &str) -> Self {
        Self { me: bare(name).to_string(), last: None }
    }

    fn read(&mut self, answer: &Value) -> Vec<MarkKind> {
        let Some(events) = answer["Events"].as_array() else { return Vec::new() };
        let id = |e: &Value| number(&e["EventID"]).unwrap_or(-1);
        let newest = events.iter().map(id).max().unwrap_or(-1);
        // A lower number is another match, whose first events are in the past too.
        let last = self.last.replace(newest).filter(|last| *last <= newest).unwrap_or(newest);
        let is_me = |v: &Value| !self.me.is_empty() && v.as_str().map(bare) == Some(&self.me);
        events
            .iter()
            .filter(|e| id(e) > last && e["EventName"] == "ChampionKill")
            .filter_map(|e| if is_me(&e["KillerName"]) { Some(Kill) } else { is_me(&e["VictimName"]).then_some(Death) })
            .collect()
    }
}

fn bare(name: &str) -> &str {
    name.split('#').next().unwrap_or("").trim()
}

fn lol_marks(shared: &Shared) {
    let port = SocketAddr::from((Ipv4Addr::LOCALHOST, 2999));
    let mut game: Option<Lol> = None;
    while !over(shared) {
        if TcpStream::connect_timeout(&port, Duration::from_millis(200)).is_err() {
            game = None;
            // Within a second of the recording's end, five seconds between two looks.
            (0..5).take_while(|_| !over(shared)).for_each(|_| thread::sleep(Duration::from_secs(1)));
            continue;
        }
        let answer = match &mut game {
            None => lol_get("activeplayername").map(|name| game = name.as_str().filter(|n| !n.is_empty()).map(Lol::new)),
            // ponytail: marked when read, up to 2 s late; EventTime against gamestats' gameTime if it matters.
            Some(game) => lol_get("eventdata").map(|events| game.read(&events).into_iter().for_each(|kind| _ = shared.mark(kind))),
        };
        if answer.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return tell(shared, tr("League of Legends marks need the curl program").to_string());
        }
        thread::sleep(Duration::from_secs(2));
    }
}

/// One answer of the match running on this computer; Null when it gives none yet.
fn lol_get(what: &str) -> std::io::Result<Value> {
    let mut command = Command::new("curl");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    // --insecure: the game signs its own certificate, and the address is this computer.
    command.args(["-q", "-sSf", "--insecure", "--noproxy", "*", "--proto", "=https", "--max-time", "2", "--max-filesize", "4M"]);
    let out = command.arg(format!("https://127.0.0.1:2999/liveclientdata/{what}")).output()?;
    Ok(serde_json::from_slice(&out.stdout).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{audio, replay};
    use serde_json::json;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-events-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn the_cfg_goes_to_every_install_keeps_its_token_and_goes_away() {
        let dir = scratch("cfg");
        let (client, library) = (dir.join("Steam"), dir.join("big drive"));
        fs::create_dir_all(client.join("steamapps")).unwrap();
        let cfg = library.join("steamapps/common/CS 2/game/csgo/cfg");
        fs::create_dir_all(&cfg).unwrap();
        let listed = library.to_string_lossy().replace('\\', "\\\\");
        fs::write(client.join("steamapps/libraryfolders.vdf"), format!("\"0\" {{ \"path\" \"{listed}\" }} \"1\" {{ \"path\" \"{listed}\" }}")).unwrap();
        assert_eq!(cfg_dirs(std::slice::from_ref(&client)), Vec::<PathBuf>::new(), "not installed");
        fs::write(library.join("steamapps/appmanifest_730.acf"), "\"AppState\" { \"installdir\" \"CS 2\" }").unwrap();
        let dirs = cfg_dirs(&[client, dir.join("no such client")]);
        assert_eq!(dirs, [cfg.canonicalize().unwrap()]);

        assert_eq!(configure(&[], true), (None, None));
        let token = configure(&dirs, true).0.unwrap();
        let text = fs::read_to_string(cfg.join(CFG)).unwrap();
        assert_eq!(token.len(), 32);
        assert!(text.contains(&token) && text.contains("127.0.0.1:24317") && text.matches('{').count() == text.matches('}').count());
        assert_eq!(configure(&dirs, true), (Some(token.clone()), None), "a running game still sends the first one");
        fs::write(cfg.join(CFG), format!("\"token\" \"{token}\" an older layout")).unwrap();
        let (kept, failure) = configure(&[dir.join("gone"), cfg.clone()], true);
        assert_eq!(kept, Some(token), "one bad library does not cost the other");
        assert!(failure.is_some_and(|e| e.contains("gone")));
        assert_eq!(fs::read_to_string(cfg.join(CFG)).unwrap(), text);
        assert_eq!(configure(&dirs, false), (None, None));
        assert_eq!(fs::read_dir(&cfg).unwrap().count(), 0);
        assert_eq!(configure(&[dir.join("gone")], true).0, None);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn state(player: &str, phase: &str, round: &str, kills: i64, deaths: i64) -> Value {
        json!({ "auth": { "token": "t" }, "provider": { "steamid": "1" }, "map": { "phase": phase }, "round": { "phase": round },
            "player": { "steamid": player, "match_stats": { "kills": kills, "deaths": deaths } } })
    }

    #[test]
    fn a_match_of_counter_strike() {
        let mut game = Cs2::default();
        for (what, state, want) in [
            ("joined late", state("1", "live", "live", 7, 3), vec![]),
            ("a kill", state("1", "live", "live", 8, 3), vec![Kill]),
            ("the same again", state("1", "live", "live", 8, 3), vec![]),
            ("traded", state("1", "live", "live", 9, 4), vec![Kill, Death]),
            ("watching a teammate with more", state("2", "live", "live", 20, 9), vec![]),
            ("the round ends while watching", state("2", "live", "over", 21, 9), vec![Round]),
            ("told once", state("2", "live", "over", 21, 9), vec![]),
            ("back as oneself", state("1", "live", "freezetime", 9, 4), vec![]),
            ("a new match", state("1", "warmup", "live", 0, 0), vec![]),
            ("warming up", state("1", "warmup", "live", 5, 1), vec![]),
            ("warmup over", state("1", "live", "freezetime", 0, 0), vec![]),
            ("the first kill, as text", json!({ "provider": { "steamid": "1" }, "map": { "phase": "live" }, "round": { "phase": "live" }, "player": { "steamid": "1", "match_stats": { "kills": "1", "deaths": "0" } } }), vec![Kill]),
            ("the menu", json!({ "provider": { "steamid": "1" }, "player": { "steamid": "1" } }), vec![]),
            ("no ids at all", json!({ "map": { "phase": "live" }, "player": { "match_stats": { "kills": 1, "deaths": 1 } } }), vec![]),
        ] {
            assert_eq!(game.read(&state), want, "{what}");
        }
    }

    #[test]
    fn a_match_of_league() {
        let kill = |id: i64, killer: &str, victim: &str| json!({ "EventID": id, "EventName": "ChampionKill", "EventTime": 1.0, "KillerName": killer, "VictimName": victim });
        let mut all = vec![json!({ "EventID": 0, "EventName": "GameStart" }), kill(1, "Me", "Foe")];
        let mut game = Lol::new("Me#EUW");
        let mut read = |all: &[Value]| game.read(&json!({ "Events": all }));
        assert_eq!(read(&all), [], "before the recording");
        all.extend([kill(2, "Me", "Foe"), kill(3, "Foe#1", "Me#EUW"), kill(4, "Foe", "Friend"), json!({ "EventID": 5, "EventName": "DragonKill", "KillerName": "Me" })]);
        assert_eq!(read(&all), [Kill, Death]);
        assert_eq!(read(&all), []);
        assert_eq!(read(&all[..2]), [], "another match");
        assert_eq!(read(&all[..3]), [Kill]);
        let mut fresh = Lol::new("Me");
        assert_eq!(fresh.read(&json!({ "Events": [] })), []);
        assert_eq!(fresh.read(&json!({ "Events": [kill(0, "Me", "Foe")] })), [Kill], "the first event of a match seen from its start");
        assert_eq!(fresh.read(&Value::Null), []);
        assert_eq!(Lol::new("").read(&json!({ "Events": [kill(0, "", "")] })), []);
    }

    /// The listener as the game meets it: real requests, and what must not get through.
    #[test]
    fn only_the_game_sets_marks() {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        let shared = Arc::new(Shared::new());
        *shared.ring.lock().unwrap() = Some(replay::Ring { dir: PathBuf::new(), segments: 0, seconds: 0, tracks: audio::Tracks::default(), session_dir: Some(PathBuf::new()) });
        let theirs = shared.clone();
        let listening = thread::spawn(move || cs2_marks(&theirs, port, "t"));
        let send = |raw: &[u8]| {
            let mut stream = (0..50).find_map(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, port)).ok().or_else(|| { thread::sleep(Duration::from_millis(100)); None })).unwrap();
            stream.write_all(raw).unwrap();
            let mut answer = String::new();
            let _ = stream.read_to_string(&mut answer);
            answer
        };
        let request = |body: String| format!("POST / HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes();
        assert!(send(&request(state("1", "live", "live", 0, 0).to_string())).starts_with("HTTP/1.1 200"));
        send(&request(state("1", "live", "live", 1, 0).to_string()));
        send(&request(state("1", "live", "live", 9, 0).to_string().replace("\"t\"", "\"guess\"")));
        send(&request("not json".into()));
        assert_eq!(send(b"GET / HTTP/1.1\r\nContent-Length: 0\r\n\r\n"), "");
        assert_eq!(send(b"POST / HTTP/1.1\r\nContent-Length: 99999999999\r\n\r\n"), "");
        assert_eq!(send(b"POST / HTTP/1.1\r\nContent-Length: 18446744073709551616\r\n\r\n"), "");
        assert_eq!(send(b"POST / HTTP/1.1\r\nContent-Length: 50\r\n\r\ncut short"), "", "given up after 2 s");
        send(&request(state("1", "live", "live", 1, 1).to_string()));
        shared.stop.store(true, Relaxed);
        listening.join().unwrap();
        assert_eq!(shared.marks.lock().unwrap().iter().map(|m| m.kind).collect::<Vec<_>>(), [Kill, Death]);
        assert_eq!(*shared.problems.lock().unwrap(), Vec::<String>::new());
    }
}
