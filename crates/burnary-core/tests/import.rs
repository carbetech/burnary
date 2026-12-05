//! Histories are synthetic.

use std::fs;
use std::ops::ControlFlow;
use std::path::PathBuf;

use burnary_core::collect::{Progress, Report, Source, Summary, import};
use burnary_core::model::Provider;
use burnary_core::store::Store;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("burnary-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// Writes `files` Claude Code logs of `calls` calls each.
    fn history(&self, files: usize, calls: usize) -> Source {
        for f in 0..files {
            let log: String = (0..calls)
                .map(|c| {
                    format!(
                        r#"{{"type":"assistant","sessionId":"s{f}","timestamp":"2026-01-02T03:04:05Z","message":{{"id":"m{f}-{c}","usage":{{"output_tokens":1}}}}}}"#
                    ) + "\n"
                })
                .collect();
            fs::write(self.0.join(format!("s{f:04}.jsonl")), log).unwrap();
        }
        Source {
            provider: Provider::ClaudeCode,
            root: self.0.clone(),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stored(store: &Store, files: usize) -> usize {
    (0..files)
        .map(|f| {
            store
                .events(Provider::ClaudeCode, &format!("s{f}"))
                .unwrap()
                .len()
        })
        .sum()
}

fn report(summary: &Summary, index: usize) -> Report {
    *summary.sources[index].outcome.as_ref().unwrap()
}

fn run(store: &mut Store, sources: &[Source]) -> Summary {
    import(store, sources, |_| ControlFlow::Continue(())).unwrap()
}

#[test]
fn an_interrupted_import_resumes_after_restart_without_duplicates() {
    let dir = TempDir::new("interrupted");
    let sources = [dir.history(10, 3)];
    let db = TempDir::new("interrupted-db");
    let path = db.0.join("burnary.db");

    let mut store = Store::open(&path).unwrap();
    let summary = import(&mut store, &sources, |p| {
        if p.files_done == 4 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })
    .unwrap();
    assert!(summary.interrupted);
    assert_eq!(stored(&store, 10), 12);
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let summary = run(&mut store, &sources);

    assert!(!summary.interrupted);
    let report = report(&summary, 0);
    assert_eq!((report.files_read, report.files_unchanged), (6, 4));
    assert_eq!(stored(&store, 10), 30);
}

#[test]
fn a_large_history_is_imported_once_with_complete_progress() {
    let dir = TempDir::new("large");
    let sources = [dir.history(200, 250)];
    let mut store = Store::open_in_memory().unwrap();
    let mut seen: Vec<Progress> = Vec::new();

    import(&mut store, &sources, |p| {
        seen.push(p);
        ControlFlow::Continue(())
    })
    .unwrap();
    let again = run(&mut store, &sources);

    assert_eq!(seen.len(), 201);
    assert!(seen.windows(2).all(|w| w[0].bytes_done < w[1].bytes_done));
    let last = seen[200];
    assert_eq!((last.files_done, last.files_total), (200, 200));
    assert_eq!(last.bytes_done, last.bytes_total);
    assert_eq!(report(&again, 0).files_unchanged, 200);
    assert_eq!(stored(&store, 200), 50_000);
}

#[test]
fn an_unavailable_source_does_not_stop_the_others() {
    let dir = TempDir::new("unavailable");
    let missing = Source {
        provider: Provider::Codex,
        root: dir.0.join("missing"),
    };
    let mut store = Store::open_in_memory().unwrap();

    let summary = run(&mut store, &[missing, dir.history(2, 1)]);

    assert!(summary.sources[0].outcome.is_err());
    assert_eq!(report(&summary, 1).files_read, 2);
    assert!(!summary.interrupted);
}
