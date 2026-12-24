// The active window on niri, over its IPC socket: its org.gnome.Shell.Screenshot has no
// ScreenshotWindow. niri writes the PNG to a path we name some time after it answered.
// It also puts the picture on the clipboard and shows its own notification; its IPC has
// no way to ask it not to.

use crate::Image;
use std::{
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(5);

pub fn socket() -> Option<OsString> {
    std::env::var_os("NIRI_SOCKET").filter(|s| !s.is_empty())
}

pub fn capture_window(cursor: bool) -> Result<Image, String> {
    let socket = PathBuf::from(socket().ok_or("NIRI_SOCKET is not set")?);
    let id = focused(&ask(&socket, "\"FocusedWindow\"")?)?;
    let path = super::gnome::next_shot_path();
    let file = path.to_str().ok_or_else(|| format!("{} is not UTF-8", path.display()))?;
    let shot = ask(&socket, &request(id, cursor, file)).and_then(|reply| if reply.starts_with("{\"Ok\"") { written(&path) } else { Err(format!("niri: {reply}")) });
    let _ = fs::remove_file(&path);
    shot
}

/// One request a connection, which every niri with a socket takes.
fn ask(socket: &Path, request: &str) -> Result<String, String> {
    let talk = || {
        let mut stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(LIMIT))?;
        stream.set_write_timeout(Some(LIMIT))?;
        writeln!(stream, "{request}")?;
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply)?;
        Ok(reply.trim().to_string())
    };
    talk().map_err(|e: std::io::Error| format!("niri's socket: {e}"))
}

/// The id is the first field of niri's Window.
fn focused(reply: &str) -> Result<u64, String> {
    let digits = |rest: &str| rest.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok());
    if reply == r#"{"Ok":{"FocusedWindow":null}}"# {
        return Err("no window is focused".into());
    }
    reply.strip_prefix(r#"{"Ok":{"FocusedWindow":{"id":"#).and_then(digits).ok_or_else(|| "niri's answer names no window".into())
}

// A niri before 25.11 takes no `path` and saves to its own folder; the wait then runs out.
fn request(id: u64, cursor: bool, file: &str) -> String {
    let file = file.replace('\\', "\\\\").replace('"', "\\\"");
    format!(r#"{{"Action":{{"ScreenshotWindow":{{"id":{id},"write_to_disk":true,"show_pointer":{cursor},"path":"{file}"}}}}}}"#)
}

/// The picture once all of it is there: a file cut short does not decode.
fn written(path: &Path) -> Result<Image, String> {
    let asked = Instant::now();
    loop {
        match image::open(path) {
            Ok(image) => return Ok(image.to_rgba8()),
            Err(e) if asked.elapsed() > LIMIT => return Err(format!("niri wrote no picture: {e}")),
            Err(_) => std::thread::sleep(Duration::from_millis(15)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_focused_window_is_read_from_the_answer() {
        assert_eq!(focused(r#"{"Ok":{"FocusedWindow":{"id":12,"title":"\"id\":7","app_id":"a"}}}"#), Ok(12));
        assert_eq!(focused(r#"{"Ok":{"FocusedWindow":null}}"#), Err("no window is focused".into()));
        assert!(focused(r#"{"Err":"error parsing request"}"#).is_err() && focused("").is_err());
        assert_eq!(request(12, false, r#"/run/a"b.png"#), r#"{"Action":{"ScreenshotWindow":{"id":12,"write_to_disk":true,"show_pointer":false,"path":"/run/a\"b.png"}}}"#);
    }

    #[test]
    fn a_picture_still_being_written_is_waited_for() {
        let path = std::env::temp_dir().join(format!("unisic-niri-{}.png", std::process::id()));
        let mut png = Vec::new();
        Image::new(3, 2).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        fs::write(&path, &png[..png.len() / 2]).unwrap();
        let late = path.clone();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            fs::write(&late, &png).unwrap();
        });
        assert_eq!(written(&path).map(|i| i.dimensions()), Ok((3, 2)));
        writer.join().unwrap();
        fs::remove_file(path).unwrap();
    }
}
