// --gif and --record: one recording to --output, then exit.

use crate::session::{self, Kind, Request};
use gpui::{App, Application, QuitMode};
use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};
use unisic_record::{Options, Output, source::Backend};

pub const USAGE: &str = "       unisic (--gif | --record) [--fullscreen | --window | --region | --area x,y,w,h] --output <path>
                   [--duration <seconds>] [--fps <n>] [--cursor] [--quality <n>] [--screen <name>]
                   [--source auto|kwin-cast|kwin-shot|portal] [--audio system,mic,app=<binary>,tracks]
                   [--highlight] [--keys] [--countdown <seconds>]
  --record takes the format from the path: .mp4 or .webm. Recording ends after --duration,
  at the duration limit, or on Ctrl+C (SIGINT, SIGTERM), and the file is finished either way;
  on Windows Ctrl+C does not finish it, give --duration there.
  --quality is 0..2 for a GIF (palette) and 0..100 for a video. --audio is for a video:
  the system output, the default microphone, the streams of an application, each on its own track.
  --highlight draws the pointer with a halo and click ripples, --keys the keys pressed; the
  ripples and the keys need read access to /dev/input (the input group).";

/// None when the arguments ask for no recording; the usage error otherwise.
pub fn parse(args: &[String]) -> Option<Result<Request, String>> {
    let gif = args.iter().any(|a| a == "--gif");
    if !gif && !args.iter().any(|a| a == "--record") {
        return None;
    }
    // Without a file and options the app records it, as the original's --gif does.
    if args.iter().all(|a| ["--gif", "--record", "--fullscreen", "--region", "--window"].contains(&a.as_str())) {
        return None;
    }
    Some((|| {
        if gif && args.iter().any(|a| a == "--record") {
            return Err("pick one of --gif and --record".to_string());
        }
        let (mut kind, mut path, mut area, mut screen) = (None, None::<PathBuf>, None, None);
        let (mut duration, mut fps, mut quality, mut backend) = (None, None, None, Backend::Auto);
        let mut options = Options::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = |what: &str| args.next().ok_or(format!("{arg} needs {what}"));
            let k = match arg.as_str() {
                "--gif" | "--record" => continue,
                "--fullscreen" => Kind::Screen,
                "--window" => Kind::Window,
                "--region" => Kind::Region,
                "--area" => {
                    let v: Vec<i32> = value("x,y,w,h")?.split(',').map(|v| v.trim().parse().ok()).collect::<Option<_>>().unwrap_or_default();
                    let [x, y, w, h] = v[..] else { return Err("--area needs x,y,w,h".into()) };
                    if w <= 0 || h <= 0 {
                        return Err("--area needs a width and a height above 0".into());
                    }
                    area = Some([x, y, w, h]);
                    Kind::Region
                }
                "--output" => {
                    path = Some(value("a path")?.into());
                    continue;
                }
                "--screen" => {
                    screen = Some(value("a screen name")?.clone());
                    continue;
                }
                "--cursor" => {
                    options.include_cursor = true;
                    continue;
                }
                "--highlight" => {
                    (options.include_cursor, options.cursor_highlight) = (true, true);
                    continue;
                }
                "--keys" => {
                    options.keystrokes = true;
                    continue;
                }
                "--countdown" => {
                    options.countdown_secs = value("seconds")?.parse().map_err(|_| "--countdown needs a whole number")?;
                    continue;
                }
                "--duration" | "--fps" | "--quality" => {
                    let n: u32 = value("a number")?.parse().map_err(|_| format!("{arg} needs a whole number"))?;
                    *match arg.as_str() {
                        "--duration" => &mut duration,
                        "--fps" => &mut fps,
                        _ => &mut quality,
                    } = Some(n);
                    continue;
                }
                "--audio" => {
                    for part in value("a list")?.split(',') {
                        match part.trim() {
                            "system" => options.audio.system = true,
                            "mic" => options.audio.microphone = true,
                            "tracks" => options.audio.separate_tracks = true,
                            app => options.audio.apps.push(app.strip_prefix("app=").filter(|a| !a.is_empty()).ok_or(format!("no audio source {app:?}"))?.into()),
                        }
                    }
                    continue;
                }
                "--source" => {
                    let name = value("a source")?;
                    backend = Backend::parse(name).ok_or(format!("no source {name:?}"))?;
                    continue;
                }
                other => return Err(format!("unknown argument {other:?}")),
            };
            if kind.replace(k).is_some() {
                return Err("pick one of --fullscreen, --window, --region and --area".into());
            }
        }
        let path = path.ok_or("--output <path> is required")?;
        let named = Output::from_path(&path);
        let output = if gif { named.filter(|o| o.animation()).unwrap_or(Output::Gif) } else { named.filter(|o| !o.animation()).ok_or("--record needs an .mp4 or .webm path")? };
        // A quality named here is meant as it is.
        if quality.is_some() {
            options.level = 0;
        }
        if gif {
            (options.gif_fps, options.gif_quality) = (fps.unwrap_or(options.gif_fps), quality.unwrap_or(options.gif_quality).min(2));
            // The switch replaces the settings' limit, it does not add to it.
            options.gif_max_secs = duration.unwrap_or(options.gif_max_secs);
        } else {
            options.video_format = output;
            (options.video_fps, options.video_quality_percent) = (fps.unwrap_or(options.video_fps), quality.unwrap_or(options.video_quality_percent).min(100));
            options.video_max_secs = duration.unwrap_or(options.video_max_secs);
        }
        Ok(Request { kind: kind.unwrap_or(Kind::Screen), output, options, path: Some(path), backend, area, screen })
    })())
}

/// Records as asked and returns the exit code: 0 saved, 1 failed, 3 cancelled.
pub fn run(request: Request, app: Application) -> i32 {
    unisic_record::stop_on_signals();
    let code = Rc::new(Cell::new(1));
    let (result, canceled) = (code.clone(), code.clone());
    app.with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
        unisic_kit::chrome::exit_on_quit(code.clone(), cx);
        session::start(request, None, cx, move |ended, cx| {
            if let Ok(Some(done)) = &ended {
                // Into the history before the end, so the app lists it.
                let (file, kind) = (done.path.clone(), done.kind());
                cx.spawn(async move |cx| {
                    session::remember_file(file, kind, "", 0., cx).await;
                    cx.update(|cx| {
                        unisic_shell::sound::recording(cx);
                        cx.quit();
                    });
                })
                .detach();
            }
            let saved = matches!(ended, Ok(Some(_)));
            code.set(match ended {
                Ok(Some(done)) => {
                    let secs = done.duration.as_secs_f64();
                    println!(
                        "{} {}x{} {} frames ({} new) {secs:.2} s {:.1} fps {} dropped {} bytes {} pointer samples",
                        done.path.display(),
                        done.width,
                        done.height,
                        done.frames,
                        done.fresh,
                        done.frames as f64 / secs.max(0.001),
                        done.dropped,
                        done.bytes,
                        done.pointer_samples
                    );
                    if let Some(note) = &done.note {
                        eprintln!("unisic: {note}");
                    }
                    0
                }
                Ok(None) => 3,
                Err(e) => {
                    eprintln!("unisic: {e}");
                    1
                }
            });
            if !saved {
                cx.quit();
            }
        });
        // A signal while the region is still being picked: there is no recorder to stop yet.
        // (One in the countdown is the recorder's own business: it gives up without a file.)
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                if unisic_record::signalled() && cx.update(|cx| session::status(cx)).is_none_or(|s| s.phase == unisic_record::Phase::Starting) {
                    cx.update(|cx| session::stop(cx));
                    cx.background_executor().timer(Duration::from_millis(1500)).await;
                    if cx.update(|cx| session::status(cx)).is_some_and(|s| s.phase == unisic_record::Phase::Starting) {
                        // `start`'s callback will not run to say so.
                        canceled.set(3);
                        cx.update(|cx| cx.quit());
                    }
                }
            }
        })
        .detach();
    });
    result.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Option<Result<Request, String>> {
        super::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn cli() {
        assert!(parse(&["--fullscreen", "--output", "a.png"]).is_none());
        // No file: the app (or the running instance) records, see unisic_shell::instance.
        assert!(parse(&["--gif"]).is_none());
        assert!(parse(&["--record", "--window"]).is_none());
        let r = parse(&["--gif", "--area", "10,20,300,200", "--output", "a.gif", "--duration", "3", "--fps", "20", "--cursor"]).unwrap().unwrap();
        assert_eq!((r.kind, r.output, r.area), (Kind::Region, Output::Gif, Some([10, 20, 300, 200])));
        assert_eq!(parse(&["--gif", "--output", "a.webp"]).unwrap().unwrap().output, Output::WebP);
        assert_eq!((r.options.gif_fps, r.options.gif_max_secs, r.options.include_cursor), (20, 3, true));
        let r = parse(&["--record", "--window", "--output", "a.webm", "--quality", "80", "--source", "kwin-cast"]).unwrap().unwrap();
        assert_eq!((r.kind, r.output, r.backend), (Kind::Window, Output::WebM, Backend::KwinCast));
        assert_eq!((r.options.video_quality_percent, r.options.video_max_secs), (80, 0));
        assert_eq!(parse(&["--record", "--output", "a.mp4"]).unwrap().unwrap().kind, Kind::Screen);
        for bad in [
            &["--record", "--output", "a.gif"][..],
            &["--record", "--output", "a.webp"],
            &["--gif", "--duration", "5"],
            &["--gif", "--record", "--output", "a.gif"],
            &["--gif", "--area", "1,2,3", "--output", "a.gif"],
            &["--gif", "--area", "1,2,0,4", "--output", "a.gif"],
            &["--gif", "--region", "--window", "--output", "a.gif"],
            &["--gif", "--output", "a.gif", "--source", "x11"],
            &["--gif", "--output", "a.gif", "--duration", "soon"],
        ] {
            assert!(parse(bad).unwrap().is_err(), "{bad:?}");
        }
    }
}
