//! Fixtures are synthetic.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use burnary_core::collect::{Error, codex};
use burnary_core::model::{Provider, Timestamp, TokenUsage, UsageEvent};
use burnary_core::store::Store;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex/sessions")
}

fn events(store: &Store, session: &str) -> Vec<UsageEvent> {
    store.events(Provider::Codex, session).unwrap()
}

/// Input, cache read, output.
fn totals(events: &[UsageEvent]) -> (u64, u64, u64) {
    events.iter().fold((0, 0, 0), |sum, e| {
        let t: TokenUsage = e.tokens;
        (
            sum.0 + t.input.unwrap(),
            sum.1 + t.cache_read.unwrap(),
            sum.2 + t.output.unwrap(),
        )
    })
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("burnary-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture_lines() -> Vec<String> {
    let text = fs::read_to_string(fixtures().join("2026/01/02/main.jsonl")).unwrap();
    text.lines().map(|line| format!("{line}\n")).collect()
}

#[test]
fn totals_match_the_logs_without_double_counting() {
    let mut store = Store::open_in_memory().unwrap();
    let report = codex::collect(&mut store, &fixtures()).unwrap();

    assert_eq!(report.files_read, 3);
    assert_eq!(report.invalid_lines, 0);
    // Cached tokens are removed from the input: 100 + 200 input of which 40 + 150 cached.
    assert_eq!(totals(&events(&store, "main")), (110, 190, 50));
    // The report inherited from the parent is not counted again.
    assert_eq!(totals(&events(&store, "child")), (60, 40, 20));
    // Without usage records, repeated cumulative reports are counted once.
    assert_eq!(totals(&events(&store, "old")), (110, 190, 50));
}

#[test]
fn sessions_keep_model_project_parent_and_time() {
    let mut store = Store::open_in_memory().unwrap();
    codex::collect(&mut store, &fixtures()).unwrap();

    let main = events(&store, "main");
    let models: Vec<_> = main.iter().map(|e| e.model.as_deref()).collect();
    assert_eq!(models, [Some("model-a"), Some("model-b")]);
    assert_eq!(main[0].occurred_at, Timestamp(1_767_323_041_000));
    let child = store.session(Provider::Codex, "child").unwrap().unwrap();
    assert_eq!(child.parent_id.as_deref(), Some("main"));
    assert_eq!(child.project.as_deref(), Some("/work/demo"));
}

#[test]
fn a_second_pass_skips_unchanged_files() {
    let mut store = Store::open_in_memory().unwrap();
    codex::collect(&mut store, &fixtures()).unwrap();

    let report = codex::collect(&mut store, &fixtures()).unwrap();

    assert_eq!((report.files_read, report.files_unchanged), (0, 3));
    assert_eq!(events(&store, "main").len(), 2);
}

#[test]
fn an_incomplete_line_is_read_once_finished() {
    let dir = TempDir::new("partial");
    let log = dir.0.join("log.jsonl");
    let lines = fixture_lines();
    let (head, tail) = lines[7].split_at(30);
    fs::write(&log, lines[..7].concat() + head).unwrap();
    let mut store = Store::open_in_memory().unwrap();

    let report = codex::collect(&mut store, &dir.0).unwrap();
    assert_eq!(report.invalid_lines, 0);
    assert_eq!(events(&store, "main").len(), 1);

    let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
    file.write_all(tail.as_bytes()).unwrap();
    codex::collect(&mut store, &dir.0).unwrap();
    assert_eq!(events(&store, "main").len(), 2);
}

#[test]
fn a_rotated_file_is_read_again_without_losing_or_duplicating() {
    let dir = TempDir::new("rotation");
    let log = dir.0.join("log.jsonl");
    let lines = fixture_lines();
    fs::write(&log, lines.concat()).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    codex::collect(&mut store, &dir.0).unwrap();

    fs::write(&log, lines[..4].concat()).unwrap();
    let report = codex::collect(&mut store, &dir.0).unwrap();

    assert_eq!(report.files_read, 1);
    assert_eq!(events(&store, "main").len(), 2);
}

#[test]
fn invalid_lines_are_counted_and_skipped() {
    let dir = TempDir::new("invalid");
    let lines = fixture_lines();
    let text = format!("{}not json\n{}", lines[0], lines[1..].concat());
    fs::write(dir.0.join("log.jsonl"), text).unwrap();
    let mut store = Store::open_in_memory().unwrap();

    let report = codex::collect(&mut store, &dir.0).unwrap();

    assert_eq!(report.invalid_lines, 1);
    assert_eq!(events(&store, "main").len(), 2);
}

#[test]
fn a_missing_directory_is_unavailable_rather_than_empty() {
    let mut store = Store::open_in_memory().unwrap();
    let result = codex::collect(&mut store, Path::new("/nonexistent/burnary"));

    assert!(matches!(result, Err(Error::Unavailable(_))), "{result:?}");
}

#[test]
fn compressed_logs_are_read_and_not_counted_twice() {
    let dir = TempDir::new("compressed");
    let text = fixture_lines().concat();
    // Without the final newline: a compressed log is complete.
    let compressed = zstd::encode_all(text.trim_end().as_bytes(), 0).unwrap();
    fs::write(dir.0.join("log.jsonl.zst"), compressed).unwrap();
    fs::write(dir.0.join("broken.jsonl.zst"), "not zstd").unwrap();
    let mut store = Store::open_in_memory().unwrap();

    let report = codex::collect(&mut store, &dir.0).unwrap();
    assert_eq!((report.files_read, report.unreadable), (1, 1));
    assert_eq!(totals(&events(&store, "main")), (110, 190, 50));

    // The same log, also present uncompressed.
    fs::write(dir.0.join("log.jsonl"), text).unwrap();
    codex::collect(&mut store, &dir.0).unwrap();
    assert_eq!(events(&store, "main").len(), 2);
}
