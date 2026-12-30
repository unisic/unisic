// The command line of unisic/src/main.cpp: its help, its checks in their order, and
// what a launch asks for.

use std::path::PathBuf;
use unisic_shell::{
    Action,
    instance::{Command, MAX_DELAY_MS, Run},
};

/// printHelp. The completions in resources/completions read the options and their
/// value names from here, so a line keeps the `  --option VALUE   description` shape.
pub const HELP: &str = "Usage: unisic [OPTION]

Capture:
  --fullscreen                 Capture all screens
  --region                     Capture a selected region
  --scroll                     Capture a scrolling region (long screenshot)
  --window                     Capture the active window
  --monitor                    Capture the screen under the cursor
  --screen NAME                Capture the monitor named NAME (a wrong name lists them)
  --recapture                  Capture the last selected region again
  --measure                    Measure a selected region
  --gif                        Record a selected region as a GIF

Capture options:
  --delay SECONDS              Delay a screenshot by 0 to 60 seconds
  --output PATH                Save a screenshot to PATH; use - for stdout
  --format FORMAT              Use png, jpg, webp, or gif with --output

Recording to a file (--gif or --record, with --output):
  --record                     Record a video; PATH ends in .mp4 or .webm
  --area GEOMETRY              Record the rectangle x,y,w,h
  --duration SECONDS           Stop after SECONDS
  --fps N                      Frames per second
  --quality N                  0 to 2 for a GIF, 0 to 100 for a video
  --cursor                     Show the pointer
  --highlight                  Draw a halo around the pointer and a ripple at each click
  --keys                       Show the keys pressed
  --countdown SECONDS          Count down before recording
  --audio SOURCES              system, mic, app=BINARY and tracks, comma-separated
  --source SOURCE              auto, kwin-cast, kwin-shot or portal

Other options:
  --export-settings PATH       Export settings without starting the UI
  --import-settings PATH       Import settings without starting the UI
  --upload PATH                Upload a file to the active server and print its link
  --hotkey ID                  Run a configured hotkey action
  --tray-only                  Start without showing the main window
  --help                       Show this help and exit
  --version                    Show the version and exit
";

/// What the command line asks for, once it passed the checks.
#[derive(Debug, PartialEq)]
pub enum Cli {
    /// `--output`: this process takes the shot, writes it and exits.
    Output { run: Run, path: PathBuf, format: String },
    /// The running instance does it, or this process starts as the instance.
    Launch(Command),
}

// isKnownOption and optionRequiresValue, with this port's --upload. --help and
// --version are answered before this, a recording to a file by page_record::cli.
const FLAGS: [&str; 12] = [
    "--fullscreen", "--region", "--scroll", "--window", "--measure", "--monitor", "--recapture", "--gif",
    "--record", "--tray-only", "--help", "--version",
];
const VALUED: [&str; 8] =
    ["--screen", "--delay", "--output", "--format", "--export-settings", "--import-settings", "--hotkey", "--upload"];
/// What makes a `--gif` or `--record` a recording to a file, page_record::cli's.
const RECORDING: [&str; 11] = [
    "--output", "--area", "--duration", "--fps", "--quality", "--cursor", "--highlight", "--keys", "--countdown", "--audio", "--source",
];
// The ones the original also takes as `--option=value`.
const JOINED: [&str; 4] = ["--screen", "--delay", "--output", "--format"];

// cliCommand's order: the first of these given is the capture.
const CAPTURES: [(&str, Action); 7] = [
    ("--fullscreen", Action::CaptureFullscreen),
    ("--region", Action::CaptureRegion),
    ("--scroll", Action::CaptureScroll),
    ("--window", Action::CaptureWindow),
    ("--measure", Action::Measure),
    ("--monitor", Action::CaptureScreen),
    ("--recapture", Action::Recapture),
];

/// cliValue: the first `--name VALUE` or `--name=VALUE`.
pub fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().enumerate().find_map(|(i, arg)| match arg.strip_prefix(name) {
        Some("") => args.get(i + 1).map(String::as_str),
        Some(joined) => joined.strip_prefix('='),
        None => None,
    })
}

/// The original's checks, in its order, with its messages; the message goes on
/// stderr above the help, and the launch exits 2.
pub fn parse(args: &[String]) -> Result<Cli, String> {
    // The desktop opens a link of the theme gallery, of a Funic file or of a Funic server with the link alone.
    if let [link] = args
        && let Some(rest) = link.strip_prefix("unisic://")
    {
        if let Some(link) = unisic_upload::funic::Link::parse(rest) {
            return Ok(Cli::Launch(Command::File(link)));
        }
        if let Some(host) = unisic_upload::funic::connect_host(rest) {
            return Ok(Cli::Launch(Command::Connect(host)));
        }
        let id = rest.strip_prefix("theme/").map(|id| id.trim_end_matches('/')).filter(|id| unisic_settings::themes::shared_id(id));
        return id.map(|id| Cli::Launch(Command::Theme(id.into()))).ok_or_else(|| format!("Not a Unisic link: {link}"));
    }
    for arg in args {
        let known = FLAGS.contains(&arg.as_str())
            || VALUED.contains(&arg.as_str())
            || JOINED.iter().any(|o| arg.strip_prefix(o).is_some_and(|rest| rest.starts_with('=')));
        if arg.starts_with("--") && !known {
            return Err(format!("Unknown option: {arg}"));
        }
    }
    for (i, arg) in args.iter().enumerate() {
        let next_missing = args.get(i + 1).is_none_or(|next| next.starts_with("--"));
        if (VALUED.contains(&arg.as_str()) && next_missing) || (arg.starts_with("--") && arg.ends_with('=')) {
            return Err(format!("{arg} requires a value"));
        }
    }
    let mut args_left = args.iter();
    while let Some(arg) = args_left.next() {
        if !arg.starts_with("--") {
            return Err(format!("Unexpected argument: {arg}"));
        }
        if VALUED.contains(&arg.as_str()) {
            args_left.next();
        }
    }
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--upload") && args.len() != 2 {
        return Err("--upload takes one file and nothing else".into());
    }
    let delay_ms = match value(args, "--delay") {
        None => None,
        Some(secs) => match secs.parse::<u32>() {
            Ok(secs) if secs <= MAX_DELAY_MS / 1000 => Some(secs * 1000),
            _ => return Err("--delay expects whole seconds from 0 to 60".into()),
        },
    };
    let screen = value(args, "--screen").filter(|name| !name.is_empty()).map(String::from);
    let capture = CAPTURES.iter().find(|(flag, _)| has(flag)).map(|(_, action)| *action);
    let capture = capture.map(Run::new).or_else(|| {
        screen.clone().map(|name| Run { screen: Some(name), ..Run::new(Action::CaptureMonitor) })
    });
    let needs = "requires --fullscreen, --region, --scroll, --window, --measure, --monitor, --screen, or --recapture";
    if delay_ms.is_some() && capture.is_none() {
        return Err(format!("--delay {needs}"));
    }
    let output = value(args, "--output").filter(|path| !path.is_empty());
    if output.is_some() && capture.is_none() {
        return Err(format!("--output {needs}"));
    }
    let format = value(args, "--format").unwrap_or("png").to_lowercase();
    let format = if format == "jpeg" { "jpg".to_string() } else { format };
    let format_given = args.iter().any(|a| a == "--format" || a.starts_with("--format="));
    if format_given && output.is_none() {
        return Err("--format requires --output".into());
    }
    if output.is_some() && !["png", "jpg", "webp", "gif"].contains(&format.as_str()) {
        return Err("--format expects png, jpg, webp, or gif".into());
    }
    // Without --output a recording flag picks its source among the capture flags.
    let (gif, video) = (has("--gif"), has("--record"));
    if gif || video {
        if delay_ms.is_some() {
            return Err("--delay does not go with --gif or --record".into());
        }
        let action = match (gif, video, capture.map(|run| run.action)) {
            (true, true, _) => return Err("pick one of --gif and --record".into()),
            (true, _, None | Some(Action::CaptureRegion)) => Action::RecordGif,
            (true, _, Some(Action::CaptureFullscreen)) => Action::GifScreen,
            (_, true, None | Some(Action::CaptureRegion)) => Action::RecordVideo,
            (_, true, Some(Action::CaptureFullscreen)) => Action::RecordScreen,
            (_, true, Some(Action::CaptureWindow)) => Action::RecordWindow,
            _ => return Err("--gif records a region or the full screen, --record also a window".into()),
        };
        return Ok(Cli::Launch(Command::Run(Run::new(action))));
    }
    if let Some(run) = capture {
        let run = Run { delay_ms, ..run };
        return Ok(match output {
            Some(path) => Cli::Output { run, path: path.into(), format },
            None => Cli::Launch(Command::Run(run)),
        });
    }
    if let Some(id) = value(args, "--hotkey") {
        // The original ignores an id it does not know; a typo here says so instead.
        let action = Action::from_id(id).filter(|a| Action::HOTKEYS.contains(a) || matches!(a, Action::StopRecording | Action::SmokeTest));
        let action = action.ok_or_else(|| format!("--hotkey: no action {id:?}"))?;
        return Ok(Cli::Launch(Command::Run(Run { hotkey: true, ..Run::new(action) })));
    }
    Ok(Cli::Launch(if has("--tray-only") { Command::Tray } else { Command::Show }))
}

/// Whether page_record::cli takes these arguments: a recording to a file. `--gif` or
/// `--record` with none of its options records in the app, as the original's `--gif` does.
pub fn records(args: &[String]) -> bool {
    args.iter().any(|a| a == "--gif" || a == "--record") && args.iter().any(|a| RECORDING.contains(&a.split('=').next().unwrap_or(a)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, String> {
        let args: Vec<_> = args.iter().map(|a| a.to_string()).collect();
        // main asks this first: a line it sends to the recorder never reaches `parse`.
        assert!(!records(&args), "{args:?}");
        super::parse(&args)
    }

    fn launch(action: Action) -> Result<Cli, String> {
        Ok(Cli::Launch(Command::Run(Run::new(action))))
    }

    fn output(run: Run, path: &str, format: &str) -> Result<Cli, String> {
        Ok(Cli::Output { run, path: path.into(), format: format.into() })
    }

    #[test]
    fn launches_parse_as_the_original_reads_them() {
        assert_eq!(parse(&[]), Ok(Cli::Launch(Command::Show)));
        assert_eq!(parse(&["--tray-only"]), Ok(Cli::Launch(Command::Tray)));
        assert_eq!(parse(&["unisic://theme/nord-2/"]), Ok(Cli::Launch(Command::Theme("nord-2".into()))));
        let link = unisic_upload::funic::Link { edit: true, host: "img.example.com:8443".into(), name: "ab12.png".into() };
        assert_eq!(parse(&["unisic://edit/img.example.com:8443/ab12.png"]), Ok(Cli::Launch(Command::File(link))));
        assert_eq!(parse(&["unisic://connect/IMG.example.com:8443/"]), Ok(Cli::Launch(Command::Connect("img.example.com:8443".into()))));
        for bad in ["unisic://connect/", "unisic://connect/img.example.com@evil.example", "unisic://connect/a.example/x", "unisic://connect/аpple.example", "unisic://theme/../x", "unisic://theme/", "unisic://other/x", "unisic://copy/a@b.example/x.png", "unisic://copy/b.example/x.exe"] {
            assert_eq!(parse(&[bad]), Err(format!("Not a Unisic link: {bad}")));
        }
        assert_eq!(parse(&["--region"]), launch(Action::CaptureRegion));
        assert_eq!(parse(&["--monitor"]), launch(Action::CaptureScreen));
        assert_eq!(parse(&["--recapture"]), launch(Action::Recapture));
        assert_eq!(parse(&["--measure"]), launch(Action::Measure));
        assert_eq!(parse(&["--gif"]), launch(Action::RecordGif));
        let screen = Run { screen: Some("DP-1".into()), ..Run::new(Action::CaptureMonitor) };
        assert_eq!(parse(&["--screen", "DP-1"]), Ok(Cli::Launch(Command::Run(screen.clone()))));
        assert_eq!(parse(&["--screen=DP-1"]), Ok(Cli::Launch(Command::Run(screen))));
        let hotkey = Run { hotkey: true, ..Run::new(Action::CopyLast) };
        assert_eq!(parse(&["--hotkey", "copy-last"]), Ok(Cli::Launch(Command::Run(hotkey))));
        // Several at once: the first in cliCommand's order wins, the screen last of all.
        assert_eq!(parse(&["--window", "--region", "--fullscreen"]), launch(Action::CaptureFullscreen));
        assert_eq!(parse(&["--screen", "DP-1", "--recapture"]), launch(Action::Recapture));
        assert_eq!(parse(&["--tray-only", "--gif"]), launch(Action::RecordGif));
        // A recording flag takes a capture flag as its source.
        assert_eq!(parse(&["--region", "--gif"]), launch(Action::RecordGif));
        assert_eq!(parse(&["--gif", "--fullscreen"]), launch(Action::GifScreen));
        assert_eq!(parse(&["--record"]), launch(Action::RecordVideo));
        assert_eq!(parse(&["--record", "--fullscreen"]), launch(Action::RecordScreen));
        assert_eq!(parse(&["--record", "--window"]), launch(Action::RecordWindow));
        let stop = Run { hotkey: true, ..Run::new(Action::StopRecording) };
        assert_eq!(parse(&["--hotkey", "stop-recording"]), Ok(Cli::Launch(Command::Run(stop))));
        let smoke = Run { hotkey: true, ..Run::new(Action::SmokeTest) };
        assert_eq!(parse(&["--hotkey", "smoke-test"]), Ok(Cli::Launch(Command::Run(smoke))));
        let delayed = Run { delay_ms: Some(3000), ..Run::new(Action::CaptureRegion) };
        assert_eq!(parse(&["--region", "--delay", "3"]), Ok(Cli::Launch(Command::Run(delayed.clone()))));
        assert_eq!(parse(&["--delay=3", "--region"]), Ok(Cli::Launch(Command::Run(delayed))));
        assert_eq!(parse(&["--delay", "60", "--window"]), Ok(Cli::Launch(Command::Run(Run { delay_ms: Some(60_000), ..Run::new(Action::CaptureWindow) }))));
    }

    #[test]
    fn output_takes_one_shot() {
        assert_eq!(parse(&["--fullscreen", "--output", "/tmp/a.png"]), output(Run::new(Action::CaptureFullscreen), "/tmp/a.png", "png"));
        assert_eq!(parse(&["--output=-", "--region", "--format=JPEG"]), output(Run::new(Action::CaptureRegion), "-", "jpg"));
        assert_eq!(parse(&["--recapture", "--output", "a", "--format", "gif"]), output(Run::new(Action::Recapture), "a", "gif"));
        assert_eq!(parse(&["--measure", "--output", "m.png"]), output(Run::new(Action::Measure), "m.png", "png"));
        assert_eq!(parse(&["--measure", "--region", "--output", "m.png"]), output(Run::new(Action::CaptureRegion), "m.png", "png"));
        let screen = Run { screen: Some("HDMI-A-1".into()), delay_ms: Some(0), ..Run::new(Action::CaptureMonitor) };
        assert_eq!(parse(&["--screen", "HDMI-A-1", "--delay", "0", "--output", "s.webp"]), output(screen, "s.webp", "png"));
        // The first of a repeated option counts, as cliValue reads it.
        assert_eq!(parse(&["--scroll", "--output", "a", "--output", "b"]), output(Run::new(Action::CaptureScroll), "a", "png"));
    }

    #[test]
    fn bad_arguments_get_the_original_messages() {
        let err = |args: &[&str]| parse(args).unwrap_err();
        assert_eq!(err(&["--area"]), "Unknown option: --area");
        assert_eq!(err(&["--hotkey=copy-last"]), "Unknown option: --hotkey=copy-last");
        assert_eq!(err(&["--region", "--cursor"]), "Unknown option: --cursor");
        assert_eq!(err(&["--region", "--output"]), "--output requires a value");
        assert_eq!(err(&["--output", "--region"]), "--output requires a value");
        assert_eq!(err(&["--region", "--output="]), "--output= requires a value");
        assert_eq!(err(&["--hotkey"]), "--hotkey requires a value");
        assert_eq!(err(&["--region", "shot.png"]), "Unexpected argument: shot.png");
        assert_eq!(err(&["-r"]), "Unexpected argument: -r");
        for delay in ["61", "-1", "1.5", "x", "4294967296"] {
            assert_eq!(err(&["--region", "--delay", delay]), "--delay expects whole seconds from 0 to 60", "{delay}");
        }
        assert!(err(&["--delay", "3"]).starts_with("--delay requires --fullscreen"));
        assert!(err(&["--gif", "--delay", "3"]).starts_with("--delay requires --fullscreen"));
        assert_eq!(err(&["--gif", "--window"]), "--gif records a region or the full screen, --record also a window");
        assert_eq!(err(&["--gif", "--scroll"]), "--gif records a region or the full screen, --record also a window");
        assert_eq!(err(&["--gif", "--region", "--delay", "3"]), "--delay does not go with --gif or --record");
        assert_eq!(err(&["--gif", "--bogus"]), "Unknown option: --bogus");
        assert_eq!(err(&["--upload", "a.png", "--region"]), "--upload takes one file and nothing else");
        assert_eq!(err(&["--gif", "--record"]), "pick one of --gif and --record");
        assert!(err(&["--output", "a.png"]).starts_with("--output requires --fullscreen"));
        assert_eq!(err(&["--region", "--format", "jpg"]), "--format requires --output");
        assert_eq!(err(&["--region", "--output", "a", "--format", "bmp"]), "--format expects png, jpg, webp, or gif");
        assert_eq!(err(&["--hotkey", "quit"]), "--hotkey: no action \"quit\"");
    }

    #[test]
    fn recordings_go_to_their_own_parser() {
        let args = |a: &[&str]| a.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(records(&args(&["--record", "--output", "a.mp4"])));
        assert!(records(&args(&["--gif", "--output", "a.gif"])));
        assert!(!records(&args(&["--gif"])));
        assert!(!records(&args(&["--record", "--window"])));
        assert!(!records(&args(&["--region", "--output", "a.png"])));
        assert!(records(&args(&["--gif", "--output=a.gif"])));
        // Every option only the recorder knows goes to it, whatever stands beside it.
        let words = page_record::cli::USAGE.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
        for option in words.filter(|w| w.starts_with("--") && !FLAGS.contains(w) && !VALUED.contains(w)) {
            assert!(records(&args(&["--tray-only", "--gif", option])), "{option}");
        }
    }

    #[test]
    fn the_help_lists_every_option_the_parsers_know() {
        let listed: Vec<&str> = HELP.lines().filter_map(|l| l.trim_start().strip_prefix("--").map(|_| l.split_whitespace().next().unwrap())).collect();
        for option in FLAGS.iter().chain(&VALUED) {
            assert!(listed.contains(option), "{option} is not in the help");
        }
        let words = page_record::cli::USAGE.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
        for option in words.filter(|w| w.starts_with("--")) {
            assert!(listed.contains(&option), "{option} of the recording CLI is not in the help");
        }
        // The man page, which CMake generated in the original so its version could not drift.
        let man = include_str!("../resources/unisic.1");
        assert!(man.contains(&format!("\"unisic {}\"", env!("CARGO_PKG_VERSION"))), "the man page names another version");
        for option in listed {
            assert!(man.contains(&option.replace('-', "\\-")), "{option} is not in the man page");
        }
    }
}
