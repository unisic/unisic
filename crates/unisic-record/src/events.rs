//! Marks a game sets by itself in a kept session: kills, deaths, goals and round ends, only from
//! the interfaces the games offer for it. Counter-Strike 2 and Dota 2 post their state to a local
//! address named in a file in their cfg folder (Game State Integration); League of Legends (Live
//! Client Data API) and War Thunder answer on a local port while a match runs; Rocket League sends
//! its events on one once its Stats API is switched on in its ini file. No game's memory or
//! picture is read, and nothing leaves this computer.

use crate::{
    Phase, Shared, game,
    marks::MarkKind::{self, Death, Goal, Kill, Round},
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

/// Dota 2 reads its cfg files only from this folder, which it does not come with.
const DOTA: &str = "gamestate_integration";

/// The updates a second asked of Rocket League, off (0) as it comes. An odd number, so that
/// turning the marks off takes back our own setting and not one the user made for another tool.
const RATE: &str = "3";

/// War Thunder's words between who did it and whom it happened to, in each of its languages.
const DOWNED: &[&str] = &[
    "shot down", "destroyed", "abattu", "détruit", "ha abbattuto", "ha distrutto", "abgeschossen", "zerstört", "ha derribado", "ha destruido", "сбил",
    "уничтожил", "zestrzelił", "zniszczył", "sestřelil", "zničil", "düşürdü:", "imha etti:", "击落了", "击毁了", "によって 撃破されました", "によって撃破されました",
    "によって 撃墜されました", "によって撃墜されました", "撃墜されました", "abateu", "destruiu", "збив", "знищив", "oborio", "uništio", "lelőtte:", "megsemmisítette:", "격추 >", "격파 >",
    "збіў", "знішчыў", "l-a doborât pe", "l-a distrus pe", "擊落了", "擊毀了", "bắn hạ", "đã phá huỷ", "đã phá hủy",
];

static ON: AtomicBool = AtomicBool::new(false);
static WAR_THUNDER_NAME: Mutex<String> = Mutex::new(String::new());

/// Whether the games' marks are wanted; true when that changed and `set_up` is due.
pub fn want(on: bool) -> bool {
    ON.swap(on, Relaxed) != on
}

/// Whom War Thunder's reports are about; a running recording follows it.
pub fn set_war_thunder_name(name: &str) {
    *WAR_THUNDER_NAME.lock().unwrap() = plain(name);
}

/// How the installed games will report, None for those not there.
#[derive(Default)]
pub struct Ready {
    /// Sent along by Counter-Strike 2 and Dota 2.
    token: Option<String>,
    /// Where Rocket League listens.
    rocket: Option<u16>,
}

/// Brings the games' settings in line with `want`: our cfg files written, or taken away, and
/// Rocket League's Stats API switched on, or off. Also what failed. Reads and writes files.
pub fn set_up() -> (Ready, Option<String>) {
    // One at a time, and each looks at what is wanted now: a quick off and on ends on.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap();
    let (on, clients) = (ON.load(Relaxed), game::steam_roots());
    let mut cfg = dirs_of(&clients, 730, "game/csgo/cfg");
    cfg.extend(dirs_of(&clients, 570, "game/dota/cfg").into_iter().map(|dir| dir.join(DOTA)));
    #[allow(unused_mut)]
    let mut rocket = dirs_of(&clients, 252950, "TAGame/Config");
    // ponytail: on Linux only Steam's copy; Heroic's installed.json when someone asks.
    #[cfg(windows)]
    rocket.extend(crate::win::installs::epic().into_iter().filter(|(name, _)| name.starts_with("Rocket League")).map(|(_, dir)| Path::new(&dir).join("TAGame/Config")));
    let (token, failed) = configure(&cfg, on);
    let (rocket, broken) = stats_api(&rocket, on);
    (Ready { token, rocket }, failed.or(broken).map(|e| arg(tr("Could not set up marks from a game: %1"), &[&e])))
}

/// The folder `sub` of the Steam game `app` in every library of the clients at `clients`.
fn dirs_of(clients: &[PathBuf], app: u32, sub: &str) -> Vec<PathBuf> {
    let text = |path: PathBuf| String::from_utf8_lossy(&game::read_small(path)).into_owned();
    let mut roots = clients.to_vec();
    for client in clients {
        roots.extend(game::library_paths(&text(client.join("steamapps/libraryfolders.vdf"))).into_iter().map(PathBuf::from));
    }
    let mut dirs: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| {
            let folder = game::manifest_install_dir(&text(root.join(format!("steamapps/appmanifest_{app}.acf"))));
            // The same library through a link, or listed by two clients, counts once.
            (!folder.is_empty()).then(|| root.join("steamapps/common").join(folder).join(sub).canonicalize().ok())?
        })
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

fn failed(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// A folder that cannot be written does not keep the others from it: the last failure is told.
fn configure(dirs: &[PathBuf], on: bool) -> (Option<String>, Option<String>) {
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
    let text = |data: &str| {
        format!(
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
{data}	}}
}}
"#
        )
    };
    let (mut ready, mut failure) = (false, None);
    for ((dir, file), old) in dirs.iter().zip(&files).zip(&written) {
        let dota = dir.ends_with(DOTA);
        if dota {
            // It may be there; when it cannot be made, writing the file says why.
            let _ = fs::create_dir(dir);
        }
        let parts: &[&str] = if dota { &["provider", "map", "player"] } else { &["provider", "map", "round", "player_id", "player_state", "player_match_stats"] };
        let text = text(&parts.iter().map(|part| format!("\t\t\"{part}\" \"1\"\n")).collect::<String>());
        match if *old == text { Ok(()) } else { fs::write(file, &text) } {
            Ok(()) => ready = true,
            Err(e) => failure = Some(failed(file, e)),
        }
    }
    (ready.then_some(token), failure)
}

/// Switches Rocket League's Stats API on in the ini files of its config folders `dirs`, or off
/// where we switched it on: the port it will listen on, and what failed.
fn stats_api(dirs: &[PathBuf], on: bool) -> (Option<u16>, Option<String>) {
    let (mut port, mut failure) = (None, None);
    for dir in dirs {
        // The game takes the first of the two that is there.
        let files = ["TAStatsAPI.ini", "DefaultStatsAPI.ini"].map(|name| dir.join(name)).into_iter().filter(|f| f.exists());
        for file in files.take(if on { 1 } else { 2 }) {
            let bytes = game::read_small(&file);
            // Not cut short, and in no other encoding: it is written back whole.
            let Some(text) = String::from_utf8(bytes).ok().filter(|t| t.len() < 60 * 1024) else { continue };
            let Some((new, listens)) = with_rate(&text, on) else { continue };
            match if new == text { Ok(()) } else { fs::write(&file, new) } {
                Ok(()) => port = port.or(on.then_some(listens)),
                Err(e) => failure = Some(failed(&file, e)),
            }
        }
    }
    (port, failure)
}

/// The Stats API's ini file switched on, or off again, and the port in it; None without the rate.
fn with_rate(ini: &str, on: bool) -> Option<(String, u16)> {
    let value = |line: &str, key: &str| line.split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case(key)).map(|(_, v)| v.trim().to_string());
    let rate = ini.lines().find_map(|l| value(l, "PacketSendRate"))?;
    let port = ini.lines().find_map(|l| value(l, "Port")?.parse().ok()).unwrap_or(49123);
    let is_off = rate.parse::<f64>().is_ok_and(|r| r <= 0.);
    let new = match on {
        true if is_off => RATE,
        false if rate == RATE => "0",
        _ => return Some((ini.to_string(), port)),
    };
    let line = |l: &str| if value(l, "PacketSendRate").is_some() { format!("PacketSendRate={new}{}", &l[l.trim_end().len()..]) } else { l.to_string() };
    Some((ini.split_inclusive('\n').map(line).collect(), port))
}

/// Listens to the games until the recording of `shared` ends.
pub(crate) fn watch(shared: &Arc<Shared>) {
    let (valve, lol, thunder) = (shared.clone(), shared.clone(), shared.clone());
    thread::spawn(move || {
        // A failure was told when the setting was turned on, or at the app's start.
        let (ready, _) = set_up();
        if let Some(port) = ready.rocket {
            let rocket = valve.clone();
            thread::spawn(move || rocket_marks(&rocket, port));
        }
        if let Some(token) = ready.token {
            valve_marks(&valve, PORT, &token);
        }
    });
    thread::spawn(move || lol_marks(&lol));
    thread::spawn(move || thunder_marks(&thunder, 8111));
}

fn over(shared: &Shared) -> bool {
    shared.aborted() || shared.stopping() || [Phase::Encoding as u8, Phase::Done as u8].contains(&shared.phase.load(Relaxed))
}

/// Seconds between two looks for a game not running, within one of the recording's end.
fn rest(shared: &Shared, seconds: u64) {
    (0..seconds).take_while(|_| !over(shared)).for_each(|_| thread::sleep(Duration::from_secs(1)));
}

fn answers(port: u16) -> Option<TcpStream> {
    TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_millis(200)).ok()
}

fn tell(shared: &Shared, problem: String) {
    shared.problems.lock().unwrap().push(problem);
}

/// A number, which the games' interfaces may also send as text.
fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}

/// The player's own kills and deaths; None while there is nothing to compare with.
#[derive(Default)]
struct Score(Option<(i64, i64)>);

impl Score {
    /// What `now` adds to the last one, when it `counts`.
    fn read(&mut self, now: Option<(i64, i64)>, counts: bool) -> Vec<MarkKind> {
        let was = std::mem::replace(&mut self.0, now);
        // Fewer than before is a new match, not a play.
        match was.zip(now).filter(|(was, now)| counts && now.0 >= was.0 && now.1 >= was.1) {
            Some((was, now)) => [(now.0 > was.0).then_some(Kill), (now.1 > was.1).then_some(Death)].into_iter().flatten().collect(),
            None => Vec::new(),
        }
    }
}

/// What the last state of Counter-Strike 2 said.
#[derive(Default)]
struct Cs2 {
    score: Score,
    live: bool,
}

impl Cs2 {
    fn read(&mut self, state: &Value) -> Vec<MarkKind> {
        let Some(phase) = state["map"]["phase"].as_str() else {
            *self = Self::default();
            return Vec::new();
        };
        let warmup = phase.eq_ignore_ascii_case("warmup");
        // After a death the player sent is whoever is being watched.
        let me = state["provider"]["steamid"].as_str();
        let own = me.is_some() && me == state["player"]["steamid"].as_str();
        let stats = &state["player"]["match_stats"];
        let now = number(&stats["kills"]).zip(number(&stats["deaths"])).filter(|_| own);
        let mut out = self.score.read(now, !warmup);
        let round = state["round"]["phase"].as_str().unwrap_or("");
        out.extend((self.live && round == "over" && !warmup).then_some(Round));
        self.live = round == "live";
        out
    }
}

/// What the last state of Dota 2 said.
#[derive(Default)]
struct Dota {
    score: Score,
    match_id: Value,
}

impl Dota {
    fn read(&mut self, state: &Value) -> Vec<MarkKind> {
        // A watched match has the players of both teams one level deeper, so no numbers here.
        let player = &state["player"];
        let now = number(&player["kills"]).zip(number(&player["deaths"])).filter(|_| player["activity"] == "playing");
        let same = state["map"]["matchid"] == self.match_id;
        self.match_id = state["map"]["matchid"].clone();
        self.score.read(now, same && state["map"]["game_state"] == "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS")
    }
}

fn valve_marks(shared: &Shared, port: u16, token: &str) {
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
                tell(shared, arg(tr("Counter-Strike 2 and Dota 2 marks are off: another program uses port %1"), &[&port]));
            }
            Err(_) => thread::sleep(Duration::from_secs(1)),
        }
    };
    let (mut cs2, mut dota) = (Cs2::default(), Dota::default());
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
            let found = if number(&state["provider"]["appid"]) == Some(570) { dota.read(&state) } else { cs2.read(&state) };
            found.into_iter().for_each(|kind| _ = shared.mark(kind));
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
    let mut game: Option<Lol> = None;
    while !over(shared) {
        if answers(2999).is_none() {
            game = None;
            rest(shared, 5);
            continue;
        }
        let answer = match &mut game {
            None => get("https://127.0.0.1:2999/liveclientdata/activeplayername").map(|name| game = name.as_str().filter(|n| !n.is_empty()).map(Lol::new)),
            // ponytail: marked when read, up to 2 s late; EventTime against gamestats' gameTime if it matters.
            Some(game) => get("https://127.0.0.1:2999/liveclientdata/eventdata").map(|events| game.read(&events).into_iter().for_each(|kind| _ = shared.mark(kind))),
        };
        if answer.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return tell(shared, arg(tr("Marks from %1 need the curl program"), &[&"League of Legends"]));
        }
        thread::sleep(Duration::from_secs(2));
    }
}

/// The newest report of a War Thunder battle seen; None before the first answer, whose reports
/// are in the past.
#[derive(Default)]
struct Thunder(Option<i64>);

impl Thunder {
    fn read(&mut self, answer: &Value, me: &str) -> Vec<MarkKind> {
        let Some(reports) = answer["damage"].as_array() else { return Vec::new() };
        let id = |r: &Value| number(&r["id"]).unwrap_or(0);
        let last = self.0;
        self.0 = Some(reports.iter().map(id).fold(last.unwrap_or(0), i64::max));
        let Some(last) = last else { return Vec::new() };
        reports.iter().filter(|r| id(r) > last).filter_map(|r| downed(r["msg"].as_str()?, me)).collect()
    }
}

/// Single spaces between the words, without the invisible ones some languages have.
fn plain(text: &str) -> String {
    text.replace('\u{200b}', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "[TAG] who (vehicle) shot down [TAG] whom (vehicle)", as `me` sees it.
fn downed(report: &str, me: &str) -> Option<MarkKind> {
    let report = plain(report);
    // The name stands right before its vehicle, after a space or a sign for the player's system.
    let named = |part: &str| {
        !me.is_empty() && part.match_indices(&format!("{me} (")).any(|(at, _)| !part[..at].ends_with(|c: char| c.is_alphanumeric() || "_-.".contains(c)))
    };
    report.match_indices(") ").find_map(|(at, _)| {
        let (who, rest) = (&report[..at + 1], &report[at + 2..]);
        let whom = DOWNED.iter().find_map(|word| rest.strip_prefix(word)).filter(|whom| !whom.is_empty() && !whom.starts_with(" by ") && !whom.starts_with(" par "))?;
        if named(who) { Some(Kill) } else { named(whom).then_some(Death) }
    })
}

fn thunder_marks(shared: &Shared, port: u16) {
    let mut game = Thunder::default();
    while !over(shared) {
        let me = WAR_THUNDER_NAME.lock().unwrap().clone();
        if me.is_empty() || answers(port).is_none() {
            game = Thunder::default();
            rest(shared, 5);
            continue;
        }
        match get(&format!("http://127.0.0.1:{port}/hudmsg?lastEvt=0&lastDmg={}", game.0.unwrap_or(0))) {
            Ok(answer) => game.read(&answer, &me).into_iter().for_each(|kind| _ = shared.mark(kind)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return tell(shared, arg(tr("Marks from %1 need the curl program"), &[&"War Thunder"])),
            Err(_) => {}
        }
        rest(shared, 2);
    }
}

/// The player's team in Rocket League; None before a match says it, and while watching one.
#[derive(Default)]
struct Rocket(Option<i64>);

impl Rocket {
    fn read(&mut self, message: &Value) -> Option<MarkKind> {
        // The data may itself be JSON text.
        let text = message["Data"].as_str().map(|text| serde_json::from_str(text).unwrap_or_default());
        let data: &Value = text.as_ref().unwrap_or(&message["Data"]);
        match message["Event"].as_str()? {
            "UpdateState" if data["Game"]["bReplay"] != true => {
                // The boost is told only of the player's own team, and of both to who watches.
                let mut teams = data["Players"].as_array()?.iter().filter(|p| !p["Boost"].is_null()).filter_map(|p| number(&p["TeamNum"]));
                if let Some(team) = teams.next() {
                    self.0 = teams.all(|other| other == team).then_some(team);
                }
            }
            "MatchCreated" | "MatchDestroyed" | "ReplayCreated" => self.0 = None,
            "GoalScored" => return (self.0.is_some() && number(&data["Scorer"]["TeamNum"]) == self.0).then_some(Goal),
            _ => {}
        }
        None
    }
}

/// Takes the whole JSON values off the front of `got`; None for anything else than JSON, and
/// for more than `MOST_BYTES` of one not whole.
fn messages(got: &mut Vec<u8>) -> Option<Vec<Value>> {
    let mut values = serde_json::Deserializer::from_slice(got).into_iter();
    let mut out = Vec::new();
    while let Some(value) = values.next() {
        match value {
            Ok(value) => out.push(value),
            Err(e) if e.is_eof() => break,
            Err(_) => return None,
        }
    }
    let read = values.byte_offset();
    got.drain(..read);
    (got.len() <= MOST_BYTES).then_some(out)
}

fn rocket_marks(shared: &Shared, port: u16) {
    while !over(shared) {
        if let Some(mut stream) = answers(port).filter(|s| s.set_read_timeout(Some(Duration::from_secs(1))).is_ok()) {
            let (mut game, mut got, mut chunk) = (Rocket::default(), Vec::new(), [0; 16 * 1024]);
            while !over(shared) {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => got.extend_from_slice(&chunk[..n]),
                    Err(e) if [std::io::ErrorKind::WouldBlock, std::io::ErrorKind::TimedOut, std::io::ErrorKind::Interrupted].contains(&e.kind()) => continue,
                    Err(_) => break,
                }
                let Some(new) = messages(&mut got) else { break };
                new.iter().filter_map(|message| game.read(message)).for_each(|kind| _ = shared.mark(kind));
            }
        }
        rest(shared, 5);
    }
}

/// One answer of the match running on this computer; Null when it gives none yet.
fn get(url: &str) -> std::io::Result<Value> {
    let mut command = Command::new("curl");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    // --insecure: the game signs its own certificate, and the address is this computer.
    command.args(["-q", "-sSf", "--insecure", "--noproxy", "*", "--proto", "=http,https", "--max-time", "2", "--max-filesize", "4M"]);
    let out = command.arg(url).output()?;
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
        let cfg_dirs = |clients: &[PathBuf]| dirs_of(clients, 730, "game/csgo/cfg");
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
        let dota = cfg.join(DOTA);
        assert!(configure(std::slice::from_ref(&dota), true).0.is_some(), "its folder is made");
        let text = fs::read_to_string(dota.join(CFG)).unwrap();
        assert!(text.contains("\"player\" \"1\"") && !text.contains("round") && text.matches('{').count() == text.matches('}').count());
        assert_eq!(configure(std::slice::from_ref(&dota), false), (None, None));
        assert!(!dota.join(CFG).exists());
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

    #[test]
    fn a_match_of_dota() {
        let state = |id: &str, phase: &str, kills: i64, deaths: i64| json!({ "provider": { "appid": 570 }, "map": { "matchid": id, "game_state": format!("DOTA_GAMERULES_STATE_{phase}") },
            "player": { "activity": "playing", "kills": kills, "deaths": deaths } });
        let mut game = Dota::default();
        for (what, state, want) in [
            ("joined late", state("1", "GAME_IN_PROGRESS", 4, 1), vec![]),
            ("traded", state("1", "GAME_IN_PROGRESS", 5, 2), vec![Kill, Death]),
            ("the same again", state("1", "GAME_IN_PROGRESS", 5, 2), vec![]),
            ("over", state("1", "POST_GAME", 6, 2), vec![]),
            ("another match with more", state("2", "GAME_IN_PROGRESS", 7, 2), vec![]),
            ("a death", state("2", "GAME_IN_PROGRESS", 7, 3), vec![Death]),
            ("watching", json!({ "map": { "matchid": "2", "game_state": "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS" }, "player": { "team2": { "player0": { "kills": 9, "deaths": 9 } } } }), vec![]),
            ("the menu", json!({ "player": { "activity": "menu" } }), vec![]),
        ] {
            assert_eq!(game.read(&state), want, "{what}");
        }
    }

    #[test]
    fn a_battle_of_war_thunder() {
        for (report, want) in [
            ("[CLAN] Me (Т-80БВМ) уничтожил =CLNM= player_twelve (M1A2 SEP)", Some(Kill)),
            ("=CLNE= foe (Type 90 (B) \"Fuji\") shot down .CLNI. ⋇Me (◍M1A1 HC)", Some(Death)),
            ("Me\t(P-51)\u{a0}düşürdü:\u{200b} foe (Bf 109)", Some(Kill)),
            ("Me (P-51) によって撃墜されました foe (Bf 109)", Some(Kill)),
            ("Me (P-51) set afire foe (Bf 109)", None),
            ("NotMe (P-51) shot down foe (Bf 109)", None),
            ("Me2 (P-51) destroyed foe (Bf 109)", None),
            ("Me (P-51) destroyed by foe (Bf 109)", None),
            ("Me (P-51) destroyed", None),
            ("Me потерял связь", None),
        ] {
            assert_eq!(downed(report, "Me"), want, "{report}");
        }
        assert_eq!(downed("Player Eight (Yak-3) destroyed foe (Bf 109)", &plain(" Player  Eight ")), Some(Kill));
        assert_eq!(downed("(Yak-3) destroyed foe (Bf 109)", ""), None);
        let kill = |id: i64| json!({ "id": id, "msg": "Me (P-51) destroyed foe (Bf 109)" });
        let mut game = Thunder::default();
        let mut read = |reports: &[Value]| game.read(&json!({ "events": [], "damage": reports }), "Me");
        assert_eq!(read(&[kill(1), kill(2)]), [], "before the recording");
        assert_eq!(read(&[kill(2), kill(3)]), [Kill]);
        assert_eq!(read(&[]), []);
        assert_eq!(read(&[kill(3)]), [], "told once");
        assert_eq!(game.read(&Value::Null, "Me"), []);
    }

    /// Asked through curl for what is newer than the last answer.
    #[test]
    fn war_thunder_is_asked_on_its_port() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared::new());
        *shared.ring.lock().unwrap() = Some(replay::Ring { dir: PathBuf::new(), segments: 0, seconds: 0, level: 0, tracks: audio::Tracks::default(), session_dir: Some(PathBuf::new()) });
        set_war_thunder_name("Me");
        let theirs = shared.clone();
        let asking = thread::spawn(move || thunder_marks(&theirs, port));
        for (since, id) in [(0, 7), (7, 8)] {
            // A look whether the game is there comes before each question, and asks nothing.
            let (mut stream, asked) = listener
                .incoming()
                .find_map(|stream| {
                    let (mut stream, mut got) = (stream.unwrap(), [0; 4096]);
                    let n = stream.read(&mut got).unwrap_or(0);
                    (n > 0).then(|| (stream, String::from_utf8_lossy(&got[..n]).into_owned()))
                })
                .unwrap();
            assert!(asked.starts_with(&format!("GET /hudmsg?lastEvt=0&lastDmg={since} ")), "{asked}");
            let body = json!({ "damage": [{ "id": id, "msg": "Me (P-51) shot down foe (Bf 109)" }] }).to_string();
            stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        }
        let until = Instant::now() + Duration::from_secs(5);
        while shared.marks.lock().unwrap().is_empty() && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        shared.stop.store(true, Relaxed);
        drop(listener);
        asking.join().unwrap();
        assert_eq!(shared.marks.lock().unwrap().iter().map(|m| m.kind).collect::<Vec<_>>(), [Kill]);
        assert_eq!(*shared.problems.lock().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn rocket_leagues_stats_api_is_switched_on_and_back() {
        let ini = "[TAGame.MatchStatsExporter_TA]\r\n; PacketSendRate is off at 0\r\nPacketSendRate=0\r\nPort=5000\r\n";
        let on = ini.replace("Rate=0", "Rate=3");
        assert_eq!(with_rate(ini, true), Some((on.clone(), 5000)));
        assert_eq!(with_rate(&on, true), Some((on.clone(), 5000)));
        assert_eq!(with_rate(&on, false), Some((ini.to_string(), 5000)));
        let theirs = "PacketSendRate = 60";
        assert_eq!((with_rate(theirs, true), with_rate(theirs, false)), (Some((theirs.into(), 49123)), Some((theirs.into(), 49123))), "set for another tool");
        assert_eq!(with_rate("[Other]\nPort=1", true), None);
        let dir = scratch("rocket");
        let (main, fallback) = (dir.join("TAStatsAPI.ini"), dir.join("DefaultStatsAPI.ini"));
        assert_eq!(stats_api(std::slice::from_ref(&dir), true), (None, None), "a version without it");
        fs::write(&fallback, ini).unwrap();
        assert_eq!(stats_api(std::slice::from_ref(&dir), true), (Some(5000), None));
        assert_eq!(fs::read_to_string(&fallback).unwrap(), on);
        fs::write(&main, ini).unwrap();
        assert_eq!(stats_api(std::slice::from_ref(&dir), true), (Some(5000), None));
        assert_eq!(fs::read_to_string(&main).unwrap(), on);
        assert_eq!(stats_api(std::slice::from_ref(&dir), false), (None, None));
        assert!([&main, &fallback].iter().all(|f| fs::read_to_string(f).unwrap() == ini));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Goals over a real connection, cut in the middle of a message as TCP does.
    #[test]
    fn a_match_of_rocket_league() {
        let update = |boosts: [Option<i64>; 2]| json!({ "Event": "UpdateState", "Data": { "Players": [{ "TeamNum": 0, "Boost": boosts[0] }, { "TeamNum": 1, "Boost": boosts[1] }], "Game": { "bReplay": false } } });
        let goal = |team: i64| json!({ "Event": "GoalScored", "Data": json!({ "Scorer": { "Name": "a", "TeamNum": team } }).to_string() });
        let sent = [goal(0), update([None, Some(3)]), goal(1), goal(0), json!({ "Event": "BallHit", "Data": {} }), update([Some(1), Some(1)]), goal(1), update([None, Some(0)]), goal(1)];
        let sent = sent.iter().map(Value::to_string).collect::<Vec<_>>().join("\n");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared::new());
        *shared.ring.lock().unwrap() = Some(replay::Ring { dir: PathBuf::new(), segments: 0, seconds: 0, level: 0, tracks: audio::Tracks::default(), session_dir: Some(PathBuf::new()) });
        let theirs = shared.clone();
        let listening = thread::spawn(move || rocket_marks(&theirs, port));
        let (mut stream, _) = listener.accept().unwrap();
        for part in sent.as_bytes().chunks(150) {
            stream.write_all(part).unwrap();
            thread::sleep(Duration::from_millis(10));
        }
        let until = Instant::now() + Duration::from_secs(5);
        while shared.marks.lock().unwrap().len() < 2 && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        shared.stop.store(true, Relaxed);
        listening.join().unwrap();
        assert_eq!(shared.marks.lock().unwrap().iter().map(|m| m.kind).collect::<Vec<_>>(), [Goal, Goal]);
        assert_eq!(messages(&mut b"HTTP/1.1".to_vec()), None);
        assert_eq!(messages(&mut [b"\"".as_slice(), &[b'a'; MOST_BYTES]].concat()), None);
    }

    /// The listener as the game meets it: real requests, and what must not get through.
    #[test]
    fn only_the_game_sets_marks() {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        let shared = Arc::new(Shared::new());
        *shared.ring.lock().unwrap() = Some(replay::Ring { dir: PathBuf::new(), segments: 0, seconds: 0, level: 0, tracks: audio::Tracks::default(), session_dir: Some(PathBuf::new()) });
        let theirs = shared.clone();
        let listening = thread::spawn(move || valve_marks(&theirs, port, "t"));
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
