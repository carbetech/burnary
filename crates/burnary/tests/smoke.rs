use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

/// Runs the binary with an isolated home, so that no real history is read.
fn burnary(home: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_burnary"))
        .args(arguments)
        .env_clear()
        .env("HOME", home)
        .output()
        .expect("burnary should run")
}

fn stdout(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn home(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("burnary-cli-{name}-{}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn binary_prints_its_version() {
    let output = burnary(Path::new("/nonexistent"), &["--version"]);

    assert_eq!(
        stdout(&output),
        format!("burnary {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn unknown_arguments_are_a_usage_error() {
    let output = burnary(Path::new("/nonexistent"), &["report"]);

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn history_is_imported_on_first_launch_including_archives() {
    let home = home("first");
    let archive = home.join(".codex/archived_sessions");
    fs::create_dir_all(&archive).unwrap();
    fs::write(
        archive.join("old.jsonl"),
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"s\"}}\n",
    )
    .unwrap();

    let first = stdout(&burnary(&home, &[]));
    let second = stdout(&burnary(&home, &[]));

    assert!(first.starts_with("First launch"), "{first}");
    assert!(
        first.contains("archived_sessions): 1 files read"),
        "{first}"
    );
    // A tool that is not installed is unavailable, not empty.
    assert!(first.contains(".claude/projects): unavailable"), "{first}");
    assert!(!second.contains("First launch"), "{second}");
    assert!(second.contains("0 files read, 1 unchanged"), "{second}");

    let database = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/burnary/burnary.db")
    } else {
        home.join(".local/share/burnary/burnary.db")
    };
    let mode = fs::metadata(&database).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    fs::remove_dir_all(home).unwrap();
}
