// Discord Rich Presence: "Recording screen with Unisic" on the user's Discord profile while
// they record, "Clipping <game>" while instant replay runs, or "Instant replay on" with no
// game, each with the time since it began. Discord's local IPC carries it:
// frames of an opcode and a length (u32 little endian each) before their JSON, on the
// socket discord-ipc-<0..9> (a named pipe of that name on Windows). A thread of its own
// talks to Discord, so a Discord that is missing, hangs or restarts costs the UI nothing.

use gpui::{App, Global};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::Duration,
};

/// The Discord application the presence belongs to. UNISIC_DISCORD_CLIENT_ID at build time
/// names another one, or with "" leaves the presence and its switch out.
pub const CLIENT_ID: &str = match option_env!("UNISIC_DISCORD_CLIENT_ID") {
    Some(id) => id,
    None => "1583202185443934240",
};

/// The button under the presence.
const SITE: &str = "https://unisic.app";
/// Discord shows a picture from a URL as well as an uploaded asset, but never a local file.
/// It keeps its first copy of a URL, so each version asks under its own.
const LOGO: &str = concat!("https://unisic.app/apple-icon.png?v=", env!("CARGO_PKG_VERSION"));
/// A wanted presence is sent again this often: it comes back after Discord restarts, and
/// shows once Discord starts.
const AGAIN: Duration = Duration::from_secs(60);
/// The most Discord may say in one frame, and how many frames it may say before answering.
const MAX_FRAME: usize = 64 << 10;
const MAX_FRAMES: usize = 16;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

/// What the profile says.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Unix milliseconds when the recording began.
    Recording { since: i64 },
    Clipping(Clipping),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clipping {
    /// "" while no game is detected.
    pub game: String,
    /// The Steam AppId, whose store picture is the large image without an icon; 0 and no
    /// icon show the logo there.
    pub steam_app: u32,
    /// The game's icon as Discord shows it (art::discord_icon), the large image.
    pub icon: Option<String>,
    /// Unix milliseconds when clipping this game began.
    pub since: i64,
    /// Where the game is sold, (label, URL): a button above Unisic's own.
    pub store: Option<(String, String)>,
}

/// This build names a Discord application.
pub fn available() -> bool {
    !CLIENT_ID.is_empty()
}

struct Presence(mpsc::Sender<Option<Status>>);

impl Global for Presence {}

/// Puts `status` on the user's Discord profile, or with None takes it down. Never
/// blocks; the thread starts with the first presence and waits for the next one.
pub fn show(status: Option<Status>, cx: &mut App) {
    if !available() {
        return;
    }
    if cx.try_global::<Presence>().is_none() {
        if status.is_none() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        if let Err(e) = std::thread::Builder::new().name("discord-presence".into()).spawn(move || run(&rx, CLIENT_ID, connect)) {
            return eprintln!("unisic-gpui: Discord presence: {e}");
        }
        cx.set_global(Presence(tx));
    }
    _ = cx.global::<Presence>().0.send(status);
}

trait Pipe: Read + Write + Send {}

impl<T: Read + Write + Send> Pipe for T {}

/// Ends when the sender is dropped. With nothing to show it sleeps on the channel.
fn run(wanted: &Receiver<Option<Status>>, client_id: &str, connect: fn() -> io::Result<Box<dyn Pipe>>) {
    let (pid, mut nonce) = (std::process::id(), 0u64);
    let mut link: Option<Box<dyn Pipe>> = None;
    let mut want: Option<Status> = None;
    // Discord turned this presence down: it is not sent again until it changes.
    let mut refused = false;
    loop {
        let next = match want.is_some() && !refused {
            true => wanted.recv_timeout(AGAIN),
            false => wanted.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(wish) => (want, refused) = (wanted.try_iter().last().unwrap_or(wish), false),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let Some(status) = &want else {
            // Closing the connection takes the presence down as well; asking is quicker.
            if let Some(mut pipe) = link.take() {
                nonce += 1;
                _ = call(&mut pipe, &set_activity(None, pid, nonce), nonce);
            }
            continue;
        };
        // A connection that broke gets one fresh one: Discord restarted.
        for _ in 0..2 {
            let fresh = link.is_none();
            if fresh {
                link = connect().and_then(|mut pipe| handshake(&mut pipe, client_id).map(|()| pipe)).ok();
            }
            let Some(pipe) = &mut link else { break };
            nonce += 1;
            match call(pipe, &set_activity(Some(status), pid, nonce), nonce) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                    eprintln!("unisic-gpui: Discord presence refused: {e}");
                    refused = true;
                    break;
                }
                Err(_) if fresh => {
                    link = None;
                    break;
                }
                Err(_) => link = None,
            }
        }
    }
}

fn set_activity(status: Option<&Status>, pid: u32, nonce: u64) -> Value {
    let mut args = json!({ "pid": pid });
    if let Some(status) = status {
        args["activity"] = activity(status);
    }
    json!({ "cmd": "SET_ACTIVITY", "nonce": nonce.to_string(), "args": args })
}

fn activity(status: &Status) -> Value {
    let plain = |details: &str, since: i64| {
        json!({
            "type": 0,
            "name": "Unisic",
            "details": details,
            "timestamps": { "start": since },
            "assets": { "large_image": LOGO, "large_text": "Unisic" },
            "buttons": [{ "label": "Get Unisic", "url": SITE }],
        })
    };
    match status {
        Status::Recording { since } => {
            let mut activity = plain("Recording screen with Unisic", *since);
            // The member list shows `details` instead of the name.
            activity["status_display_type"] = json!(2);
            activity
        }
        Status::Clipping(c) => {
            let mut activity = plain("Instant replay on", c.since);
            // Discord drops a presence whose texts run past 128 characters.
            let game: String = c.game.chars().take(100).collect();
            let picture = c.icon.clone().or_else(|| (c.steam_app > 0).then(|| format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{}/header.jpg", c.steam_app)));
            if let Some(picture) = picture {
                activity["assets"] = json!({
                    "large_image": picture,
                    "large_text": game,
                    "small_image": LOGO,
                    "small_text": "Unisic",
                });
            }
            if !game.is_empty() {
                // Discord shows at most two buttons, each label at most 32 characters.
                if let Some((label, url)) = &c.store {
                    activity["buttons"] = json!([{ "label": label, "url": url }, { "label": "Get Unisic", "url": SITE }]);
                }
                activity["name"] = json!(format!("{game} with Unisic"));
                activity["details"] = json!(format!("Clipping {game}"));
                activity["state"] = json!("with Unisic");
            }
            activity
        }
    }
}

fn write_frame(pipe: &mut dyn Pipe, op: u32, body: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(body);
    pipe.write_all(&frame)?;
    pipe.flush()
}

fn read_frame(pipe: &mut dyn Pipe) -> io::Result<(u32, Vec<u8>)> {
    let mut head = [0u8; 8];
    pipe.read_exact(&mut head)?;
    let op = u32::from_le_bytes(head[..4].try_into().unwrap());
    let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::other(format!("a frame of {len} bytes")));
    }
    let mut body = vec![0; len];
    pipe.read_exact(&mut body)?;
    Ok((op, body))
}

/// Reads up to the frame `done` accepts, answering pings on the way.
fn answer(pipe: &mut dyn Pipe, done: impl Fn(&Value) -> Option<io::Result<()>>) -> io::Result<()> {
    for _ in 0..MAX_FRAMES {
        match read_frame(pipe)? {
            (FRAME, body) => {
                if let Some(result) = done(&serde_json::from_slice(&body).unwrap_or_default()) {
                    return result;
                }
            }
            (PING, body) => write_frame(pipe, PONG, &body)?,
            (CLOSE, body) => return Err(io::Error::new(io::ErrorKind::ConnectionAborted, String::from_utf8_lossy(&body).into_owned())),
            _ => {}
        }
    }
    Err(io::Error::other("Discord did not answer"))
}

fn handshake(pipe: &mut dyn Pipe, client_id: &str) -> io::Result<()> {
    write_frame(pipe, HANDSHAKE, json!({ "v": 1, "client_id": client_id }).to_string().as_bytes())?;
    answer(pipe, |v| (v["evt"] == "READY").then_some(Ok(())))
}

fn call(pipe: &mut dyn Pipe, payload: &Value, nonce: u64) -> io::Result<()> {
    write_frame(pipe, FRAME, payload.to_string().as_bytes())?;
    let nonce = nonce.to_string();
    answer(pipe, |v| {
        (v["nonce"] == nonce.as_str()).then(|| match v["evt"] == "ERROR" {
            true => Err(io::Error::new(io::ErrorKind::InvalidData, v["data"]["message"].as_str().unwrap_or("error").to_string())),
            false => Ok(()),
        })
    })
}

#[cfg(unix)]
fn connect() -> io::Result<Box<dyn Pipe>> {
    use std::{os::unix::net::UnixStream, path::PathBuf};
    // Discord itself, the Flatpak and the Snap; $XDG_RUNTIME_DIR on Linux, $TMPDIR on macOS.
    let bases = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().filter_map(std::env::var_os).map(PathBuf::from).chain([PathBuf::from("/tmp")]);
    for base in bases {
        for sub in ["", "app/com.discordapp.Discord", "snap.discord"] {
            for i in 0..10 {
                if let Ok(stream) = UnixStream::connect(base.join(sub).join(format!("discord-ipc-{i}"))) {
                    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
                    return Ok(Box::new(stream));
                }
            }
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

// No timeouts on a pipe opened as a file: a Discord that hangs holds this thread only.
#[cfg(windows)]
fn connect() -> io::Result<Box<dyn Pipe>> {
    (0..10)
        .find_map(|i| std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok())
        .map(|pipe| Box::new(pipe) as Box<dyn Pipe>)
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

#[cfg(not(any(unix, windows)))]
fn connect() -> io::Result<Box<dyn Pipe>> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::OnceLock;

    static SOCKET: OnceLock<std::path::PathBuf> = OnceLock::new();

    fn fake() -> io::Result<Box<dyn Pipe>> {
        let stream = UnixStream::connect(SOCKET.get().unwrap())?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        Ok(Box::new(stream))
    }

    fn json_frame(pipe: &mut dyn Pipe) -> (u32, Value) {
        let (op, body) = read_frame(pipe).unwrap();
        (op, serde_json::from_slice(&body).unwrap())
    }

    fn reply(pipe: &mut dyn Pipe, value: Value) {
        write_frame(pipe, FRAME, value.to_string().as_bytes()).unwrap();
    }

    // A stand-in for Discord: the handshake, a ping, a presence, a refusal, a restart, the clearing.
    #[test]
    fn the_presence_is_shown_survives_a_restart_and_is_taken_down() {
        let dir = std::env::temp_dir().join(format!("unisic-discord-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("discord-ipc-0");
        _ = std::fs::remove_file(&path);
        let server = UnixListener::bind(&path).unwrap();
        SOCKET.set(path).unwrap();
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || run(&rx, "123", fake));
        let clipping = Clipping { game: "Hades II".into(), steam_app: 1145350, icon: None, since: 1_700_000_000_000, store: Some(("View on Steam".into(), "https://store.steampowered.com/app/1145350".into())) };
        tx.send(Some(Status::Clipping(clipping.clone()))).unwrap();

        let mut pipe: Box<dyn Pipe> = Box::new(server.accept().unwrap().0);
        assert_eq!(json_frame(&mut *pipe), (HANDSHAKE, json!({ "v": 1, "client_id": "123" })));
        reply(&mut *pipe, json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }));
        let (op, set) = json_frame(&mut *pipe);
        assert_eq!((op, &set["cmd"], set["args"]["pid"].as_u64()), (FRAME, &json!("SET_ACTIVITY"), Some(u64::from(std::process::id()))));
        let activity = &set["args"]["activity"];
        assert_eq!((&activity["details"], &activity["state"], &activity["name"]), (&json!("Clipping Hades II"), &json!("with Unisic"), &json!("Hades II with Unisic")));
        assert_eq!(activity["timestamps"]["start"], 1_700_000_000_000i64);
        assert_eq!(activity["assets"]["large_image"], "https://cdn.cloudflare.steamstatic.com/steam/apps/1145350/header.jpg");
        assert_eq!((&activity["assets"]["small_image"], &activity["buttons"][0]["url"]), (&json!(LOGO), &json!("https://store.steampowered.com/app/1145350")));
        assert_eq!(activity["buttons"][1]["url"], "https://unisic.app");
        // A ping first is answered in kind, then the answer to the presence counts.
        write_frame(&mut *pipe, PING, b"{}").unwrap();
        assert_eq!(json_frame(&mut *pipe), (PONG, json!({})));
        reply(&mut *pipe, json!({ "cmd": "SET_ACTIVITY", "nonce": set["nonce"], "evt": null }));

        // No game: the app alone, with the logo alone.
        tx.send(Some(Status::Clipping(Clipping { game: String::new(), steam_app: 0, icon: None, since: 1, store: None }))).unwrap();
        let (_, set) = json_frame(&mut *pipe);
        let activity = &set["args"]["activity"];
        assert_eq!((&activity["name"], &activity["details"], &activity["state"]), (&json!("Unisic"), &json!("Instant replay on"), &Value::Null));
        reply(&mut *pipe, json!({ "nonce": set["nonce"] }));

        // A recording: the logo alone, and nothing of a game.
        tx.send(Some(Status::Recording { since: 5 })).unwrap();
        let (_, set) = json_frame(&mut *pipe);
        let recording = json!({
            "type": 0,
            "name": "Unisic",
            "details": "Recording screen with Unisic",
            "status_display_type": 2,
            "timestamps": { "start": 5 },
            "assets": { "large_image": LOGO, "large_text": "Unisic" },
            "buttons": [{ "label": "Get Unisic", "url": SITE }],
        });
        assert_eq!(set["args"]["activity"], recording);
        reply(&mut *pipe, json!({ "nonce": set["nonce"] }));

        // A game Steam did not start shows the logo alone. Discord refuses it: no resend.
        tx.send(Some(Status::Clipping(Clipping { game: "Celeste".into(), steam_app: 0, icon: None, since: 1, store: None }))).unwrap();
        let (_, set) = json_frame(&mut *pipe);
        assert_eq!(set["args"]["activity"]["assets"], json!({ "large_image": LOGO, "large_text": "Unisic" }));
        reply(&mut *pipe, json!({ "cmd": "SET_ACTIVITY", "nonce": set["nonce"], "evt": "ERROR", "data": { "message": "no" } }));

        // Discord quits and comes back: the next presence takes a new connection.
        drop(pipe);
        tx.send(Some(Status::Clipping(clipping))).unwrap();
        let mut pipe: Box<dyn Pipe> = Box::new(server.accept().unwrap().0);
        assert_eq!(json_frame(&mut *pipe).0, HANDSHAKE);
        reply(&mut *pipe, json!({ "evt": "READY" }));
        let (_, set) = json_frame(&mut *pipe);
        assert_eq!(set["args"]["activity"]["details"], "Clipping Hades II");
        reply(&mut *pipe, json!({ "nonce": set["nonce"] }));

        // Taken down: a presence-less SET_ACTIVITY, then the connection closes.
        tx.send(None).unwrap();
        let (_, set) = json_frame(&mut *pipe);
        assert_eq!(set["args"], json!({ "pid": std::process::id() }));
        reply(&mut *pipe, json!({ "nonce": set["nonce"] }));
        let mut rest = Vec::new();
        assert_eq!(pipe.read_to_end(&mut rest).unwrap(), 0);
        drop(tx);
        worker.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_huge_or_closing_frame_is_an_error() {
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut a: Box<dyn Pipe> = Box::new(a);
        b.write_all(&[1, 0, 0, 0, 0, 0, 0x10, 0]).unwrap();
        assert!(read_frame(&mut *a).is_err());
        let (a, b) = UnixStream::pair().unwrap();
        let (mut a, mut b): (Box<dyn Pipe>, Box<dyn Pipe>) = (Box::new(a), Box::new(b));
        write_frame(&mut *b, CLOSE, br#"{"code":4000,"message":"Invalid Client ID"}"#).unwrap();
        assert_eq!(handshake(&mut *a, "1").unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    }
}
