// The built binary's answers that need no window: the help, the version, the exit
// codes of a bad command line, and the bash completion reading the help, as the
// original's CTest runs tests/bash-completion.sh.

use std::{
    io::{ErrorKind, Write},
    process::{Command, Output},
};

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
    assert_eq!(String::from_utf8_lossy(&version.stdout), format!("{}\n", unisic_log::VERSION));
}

#[test]
fn a_bad_command_line_exits_2_with_the_help_on_stderr() {
    for (args, message) in [
        (&["--bogus"][..], "Unknown option: --bogus\n\nUsage: unisic-gpui"),
        (&["--region", "--delay", "61"], "--delay expects whole seconds from 0 to 60\n\nUsage:"),
        (&["--format", "png"], "--format requires --output\n\nUsage:"),
        (&["--upload", "a.png", "--region"], "--upload takes one file and nothing else\n\nUsage:"),
        (&["--gif", "--delay", "3"], "--delay requires --fullscreen"),
        (&["--gif", "--duration", "5"], "--output <path> is required\n\nUsage:"),
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).starts_with(message), "{args:?}");
    }
}

// On Linux and macOS the home is one with the original's settings in it, which a start
// copies; Windows does not take its folders from the environment.
#[test]
fn a_bad_command_line_copies_nothing_from_the_original() {
    let home = std::env::temp_dir().join(format!("unisic-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    for config in [".config/unisic", "Library/Preferences/unisic"] {
        std::fs::create_dir_all(home.join(config)).unwrap();
        std::fs::write(home.join(config).join("unisic.conf"), "[General]\nautoSave=false\n").unwrap();
    }
    let ours = home.join("ours");
    for args in [&["--bogus"][..], &["--gif", "--fps", "x"], &["--upload", "a.png", "--region"]] {
        let status = Command::new(env!("CARGO_BIN_EXE_unisic-gpui"))
            .args(args)
            .env("HOME", &home)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env("UNISIC_GPUI_CONFIG", ours.join("config"))
            .env("UNISIC_GPUI_DATA", ours.join("data"))
            .output()
            .unwrap()
            .status;
        assert_eq!(status.code(), Some(2), "{args:?}");
        assert!(!ours.exists(), "{args:?}");
    }
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn bash_completion_reads_the_help() {
    let root = env!("CARGO_MANIFEST_DIR");
    let run = Command::new("bash")
        .arg(format!("{root}/tests/bash-completion.sh"))
        .arg(env!("CARGO_BIN_EXE_unisic-gpui"))
        .arg(format!("{root}/resources/completions/unisic-gpui.bash"))
        .output();
    let run = match run {
        // Straight to stderr: the harness swallows eprintln! of a test that passes.
        Err(e) if e.kind() == ErrorKind::NotFound => return writeln!(std::io::stderr(), "bash_completion_reads_the_help: no bash, skipped").unwrap(),
        run => run.unwrap(),
    };
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{out}{}", String::from_utf8_lossy(&run.stderr));
}
