// The built binary's answers that need no window: the help, the version, the exit
// codes of a bad command line, and the bash completion reading the help, as the
// original's CTest runs tests/bash-completion.sh.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_unisic-gpui")).args(args).output().unwrap()
}

#[test]
fn help_and_version_answer_first_and_exit_0() {
    let help = run(&["--region", "--help", "--bogus"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).starts_with("Usage: unisic-gpui [OPTION]\n"));
    let version = run(&["--version", "--help"]);
    assert_eq!(version.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&version.stdout), format!("{}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn a_bad_command_line_exits_2_with_the_help_on_stderr() {
    for (args, message) in [
        (&["--bogus"][..], "Unknown option: --bogus\n\nUsage: unisic-gpui"),
        (&["--region", "--delay", "61"], "--delay expects whole seconds from 0 to 60\n\nUsage:"),
        (&["--format", "png"], "--format requires --output\n\nUsage:"),
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).starts_with(message), "{args:?}");
    }
}

#[test]
fn bash_completion_reads_the_help() {
    let root = env!("CARGO_MANIFEST_DIR");
    let run = Command::new("bash")
        .arg(format!("{root}/tests/bash-completion.sh"))
        .arg(env!("CARGO_BIN_EXE_unisic-gpui"))
        .arg(format!("{root}/resources/completions/unisic-gpui.bash"))
        .output();
    let Ok(run) = run else { return eprintln!("no bash, skipped") };
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{out}{}", String::from_utf8_lossy(&run.stderr));
}
