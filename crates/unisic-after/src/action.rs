// The program a user sets up to run on every capture, after ExternalActionRunner in
// unisic/src/actions. Every message here is shown as it is, inside "External action
// failed: ...", so it says what happened in words that assume nothing about processes.

use unisic_i18n::{arg, tr};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

/// kMaxConcurrent: holding the shutter queues one more program per capture.
pub const MAX_RUNNING: usize = 4;

/// What the program left: the file it wrote at `$output`, if any, or why it failed.
pub type Outcome = Result<Option<PathBuf>, String>;

/// QProcess::splitCommand: words split at white space, double quotes keep one together,
/// three double quotes in a row are a quote character.
pub fn split(command: &str) -> Vec<String> {
    let (mut words, mut word, mut quotes, mut quoted) = (Vec::new(), String::new(), 0, false);
    for c in command.chars() {
        if c == '"' {
            quotes += 1;
            if quotes == 3 {
                quotes = 0;
                word.push(c);
            }
            continue;
        }
        if quotes == 1 {
            quoted = !quoted;
        }
        quotes = 0;
        if !quoted && c.is_whitespace() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            word.push(c);
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// expandCommand: the program, its arguments with `$input` and `$output` filled in, and
/// `$output` itself, a name beside the input that does not exist yet.
pub fn expand(command: &str, input: &Path) -> Result<(PathBuf, Vec<String>, PathBuf), String> {
    let mut words = split(command).into_iter();
    let Some(exe) = words.next() else { return Err(tr("no command is set.").into()) };
    let suffix = input.extension().map_or("png".into(), |s| s.to_string_lossy());
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    let dir = std::path::absolute(input).ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    // The stem gives way to what follows it: a file name takes 255 bytes.
    let beside = |number: String| dir.join(crate::save::fitted(&stem, &format!("-action{number}.{suffix}")));
    let mut output = beside(String::new());
    for copy in 2.. {
        if !output.exists() {
            break;
        }
        output = beside(format!("-{copy}"));
    }
    let program = find(&exe).ok_or_else(|| arg(tr("the program \"%1\" was not found. Check the spelling, or install it first."), &[&exe]))?;
    let (input, out) = (input.to_string_lossy(), output.to_string_lossy());
    let args = words.map(|arg| arg.replace("$input", &input).replace("$output", &out)).collect();
    Ok((program, args, output))
}

// QStandardPaths::findExecutable: an absolute path as it is, anything else on PATH.
fn find(exe: &str) -> Option<PathBuf> {
    const SUFFIXES: &[&str] = if cfg!(windows) { &["exe", "cmd", "bat", "com"] } else { &[] };
    let path = Path::new(exe);
    if path.is_absolute() {
        return named(path, SUFFIXES);
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| named(&dir.join(exe), SUFFIXES))
}

// A name without an extension takes each of `suffixes` first, so "magick" finds magick.exe
// and "npm" finds npm.cmd, not the shell script of that name installed beside it.
fn named(path: &Path, suffixes: &[&str]) -> Option<PathBuf> {
    let suffixed = suffixes.iter().filter(|_| path.extension().is_none()).map(|s| path.with_extension(s));
    suffixed.chain(std::iter::once(path.to_path_buf())).find(|p| executable(p))
}

fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    path.is_file()
}

/// One program running on one capture.
pub struct Running {
    child: Child,
    input: PathBuf,
    remove_input: bool,
    output: PathBuf,
    deadline: Instant,
    timeout: Duration,
    said: mpsc::Receiver<Vec<u8>>,
}

/// ExternalActionRunner::run up to the start: `input` is removed when the run ends if
/// `remove_input` (a scratch file of an unsaved capture), and here already on failure.
pub fn start(command: &str, input: &Path, remove_input: bool, timeout: Duration) -> Result<Running, String> {
    let started = expand(command, input).and_then(|(program, args, output)| {
        let (mut said, writer) = std::io::pipe().map_err(|e| arg(tr("Unisic could not start it (%1)."), &[&e]))?;
        let mut cmd = Command::new(program);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        cmd.args(args).stdin(Stdio::null()).stdout(writer.try_clone().map_err(|e| e.to_string())?).stderr(writer);
        let child = cmd.spawn().map_err(|e| arg(tr("Unisic could not start it (%1)."), &[&e]))?;
        // The pipe ends only once no copy of its writing end is left here.
        drop(cmd);
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || drain(&mut said, tell));
        Ok(Running { child, input: input.into(), remove_input, output, deadline: Instant::now() + timeout, timeout, said: told })
    });
    if started.is_err() && remove_input {
        let _ = std::fs::remove_file(input);
    }
    started
}

/// Enough of the program's words for the message, whatever their script.
const SAID_BYTES: u64 = 8192;

/// Sends the first [`SAID_BYTES`] of `said`, then reads on to its end and throws the rest
/// away. A program left behind (`gimp $input &`) keeps the pipe, and this thread, for as
/// long as it lives: closing our end would break it at its next word.
fn drain(mut said: impl Read, tell: mpsc::Sender<Vec<u8>>) {
    let mut head = Vec::new();
    let _ = (&mut said).take(SAID_BYTES).read_to_end(&mut head);
    let _ = tell.send(head);
    let _ = std::io::copy(&mut said, &mut std::io::sink());
}

impl Running {
    /// None while the program runs. Once it has ended (or was stopped at the timeout),
    /// the outcome, with the scratch input and a failed run's output removed.
    pub fn poll(&mut self) -> Option<Outcome> {
        let outcome = match self.child.try_wait() {
            Ok(None) if Instant::now() < self.deadline => return None,
            Ok(None) => {
                let _ = self.child.kill();
                let _ = self.child.wait();
                Err(arg(tr("it did not respond for %1 s, so Unisic stopped it."), &[&self.timeout.as_secs()]))
            }
            Ok(Some(status)) if status.success() => Ok(self.output.exists().then(|| self.output.clone())),
            Ok(Some(status)) => {
                // A child it left behind may hold the pipe open: what came so far is enough.
                let said = self.said.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
                let said: String = String::from_utf8_lossy(&said).trim().chars().take(1000).collect();
                Err(if said.is_empty() { arg(tr("it stopped with error code %1."), &[&code(status)]) } else { said })
            }
            Err(e) => Err(arg(tr("Unisic could not start it (%1)."), &[&e])),
        };
        if self.remove_input {
            let _ = std::fs::remove_file(&self.input);
        }
        // expand picked a name nobody had, so a file there now is this run's leftover.
        if !matches!(outcome, Ok(Some(_))) {
            let _ = std::fs::remove_file(&self.output);
        }
        Some(outcome)
    }
}

fn code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return signal;
    }
    status.code().unwrap_or(-1)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn wait(mut running: Running) -> Outcome {
        loop {
            if let Some(outcome) = running.poll() {
                return outcome;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-after-action-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_command_splits_as_qprocess_does() {
        assert_eq!(split(r#"  oxipng -o 4  "$input"  "#), ["oxipng", "-o", "4", "$input"]);
        assert_eq!(split(r#"sh -c "cp $input $output""#), ["sh", "-c", "cp $input $output"]);
        assert_eq!(split(r#"echo """quoted""" "" x"#), ["echo", "\"quoted\"", "x"]);
        assert!(split("   ").is_empty());
    }

    #[test]
    fn the_output_is_a_new_name_beside_the_input() {
        let dir = temp("expand");
        let input = dir.join("shot.jpg");
        let (program, args, output) = expand("sh -c x$input:$output", &input).unwrap();
        assert!(program.is_absolute() && program.ends_with("sh"));
        assert_eq!(output, dir.join("shot-action.jpg"));
        assert_eq!(args, ["-c".to_string(), format!("x{}:{}", input.display(), output.display())]);
        std::fs::write(dir.join("shot-action.jpg"), "").unwrap();
        std::fs::write(dir.join("shot-action-2.jpg"), "").unwrap();
        assert_eq!(expand("sh", &input).unwrap().2, dir.join("shot-action-3.jpg"));
        assert_eq!(expand("sh", &dir.join("bare")).unwrap().2, dir.join("bare-action.png"));
        assert_eq!(expand("", &input).unwrap_err(), "no command is set.");
        let missing = expand("unisic-no-such-program x", &input).unwrap_err();
        assert_eq!(missing, "the program \"unisic-no-such-program\" was not found. Check the spelling, or install it first.");
        assert!(expand("/etc/hostname", &input).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_program_is_found_without_its_exe_suffix() {
        let dir = temp("find");
        let tool = dir.join(format!("tool{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        assert_eq!(find(dir.join("tool").to_str().unwrap()), Some(tool));
        assert_eq!(find(dir.join("tool.png").to_str().unwrap()), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_executable_suffix_wins_over_the_bare_name() {
        let dir = temp("suffix");
        for name in ["tool", "tool.cmd"] {
            std::fs::write(dir.join(name), "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(dir.join(name), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        assert_eq!(named(&dir.join("tool"), &["exe", "cmd"]), Some(dir.join("tool.cmd")));
        assert_eq!(named(&dir.join("tool"), &[]), Some(dir.join("tool")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_window_title_cannot_become_shell_code() {
        let dir = temp("title");
        let title = "-$(touch x)`id`;a&b'c!{d}[e]~f#g%h^i=j\u{2019}";
        let template = unisic_settings::filename::with_app("%window%_%process%", title, "$HOME");
        let stem = unisic_settings::filename::expand(&template, 1, &jiff::Zoned::now());
        let (_, args, _) = expand(r#"sh -c "cp $input $output""#, &dir.join(format!("{stem}.png"))).unwrap();
        let line = args[1].replace(&*dir.to_string_lossy(), "");
        assert!(line.starts_with("cp /_") && !line.contains(|c| "$`();&'!{}[]~#%^=\u{2019}".contains(c)), "{line}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_a_program_says_is_capped_and_still_read() {
        let mut said = std::io::Cursor::new(vec![b'x'; 100_000]);
        let (tell, told) = mpsc::channel();
        drain(&mut said, tell);
        assert_eq!((told.recv().unwrap().len() as u64, said.position()), (SAID_BYTES, 100_000));
    }

    #[test]
    fn a_run_reports_its_output_its_words_or_its_code() {
        let dir = temp("run");
        let input = dir.join("shot.png");
        std::fs::write(&input, "picture").unwrap();
        let long = Duration::from_secs(30);
        let copied = wait(start("cp $input $output", &input, false, long).unwrap()).unwrap();
        assert_eq!(copied.as_deref(), Some(dir.join("shot-action.png").as_path()));
        assert_eq!(std::fs::read_to_string(copied.unwrap()).unwrap(), "picture");
        assert_eq!(wait(start("true $input", &input, false, long).unwrap()), Ok(None));
        let said = wait(start(r#"sh -c "echo '  went wrong  ' >&2; exit 3""#, &input, false, long).unwrap());
        assert_eq!(said, Err("went wrong".into()));
        assert_eq!(wait(start(r#"sh -c "exit 3""#, &input, false, long).unwrap()), Err("it stopped with error code 3.".into()));
        // A failed run leaves no half-written output behind.
        let half = wait(start(r#"sh -c "echo half > $output; exit 1""#, &input, false, long).unwrap());
        assert!(half.is_err() && !dir.join("shot-action-2.png").exists());
        assert!(input.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hung_program_is_stopped_and_a_scratch_input_always_goes() {
        let dir = temp("timeout");
        let input = dir.join("scratch.png");
        std::fs::write(&input, "picture").unwrap();
        let began = Instant::now();
        let stopped = wait(start("sleep 30", &input, true, Duration::from_secs(1)).unwrap());
        assert_eq!(stopped, Err("it did not respond for 1 s, so Unisic stopped it.".into()));
        assert!(began.elapsed() < Duration::from_secs(10) && !input.exists());
        std::fs::write(&input, "picture").unwrap();
        assert!(start("unisic-no-such-program", &input, true, Duration::from_secs(1)).is_err());
        assert!(!input.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
