use std::path::PathBuf;

use burnary_core::model::{
    Batch, Checkpoint, Provider, Session, Timestamp, TokenUsage, UsageEvent,
};
use burnary_core::store::{Error, Store};
use rusqlite::Connection;

const CLAUDE: Provider = Provider::ClaudeCode;

/// Database file removed with its WAL files when the test ends.
struct TempDb(PathBuf);

impl TempDb {
    fn new(name: &str) -> Self {
        let file = format!("burnary-{name}-{}.db", std::process::id());
        Self(std::env::temp_dir().join(file))
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let mut path = self.0.clone().into_os_string();
            path.push(suffix);
            let _ = std::fs::remove_file(path);
        }
    }
}

fn session(provider: Provider) -> Session {
    Session {
        provider,
        id: "s1".into(),
        parent_id: None,
        project: Some("/work/demo".into()),
    }
}

fn event(provider: Provider, output: Option<u64>) -> UsageEvent {
    UsageEvent {
        provider,
        id: "e1".into(),
        session_id: "s1".into(),
        occurred_at: Timestamp(1_700_000_000_000),
        model: Some("model-a".into()),
        tokens: TokenUsage {
            input: Some(10),
            output,
            ..TokenUsage::default()
        },
    }
}

fn checkpoint(offset: u64) -> Checkpoint {
    Checkpoint {
        provider: CLAUDE,
        source: "log.jsonl".into(),
        offset,
        fingerprint: Some("f1".into()),
    }
}

fn batch(events: Vec<UsageEvent>, offset: u64) -> Batch {
    Batch {
        sessions: vec![session(CLAUDE)],
        events,
        checkpoint: Some(checkpoint(offset)),
    }
}

#[test]
fn data_survives_reopening() {
    let db = TempDb::new("reopen");
    Store::open(&db.0)
        .unwrap()
        .apply(&batch(vec![event(CLAUDE, Some(5))], 100))
        .unwrap();

    let store = Store::open(&db.0).unwrap();
    assert_eq!(store.session(CLAUDE, "s1").unwrap(), Some(session(CLAUDE)));
    assert_eq!(
        store.events(CLAUDE, "s1").unwrap(),
        [event(CLAUDE, Some(5))]
    );
    assert_eq!(
        store.checkpoint(CLAUDE, "log.jsonl").unwrap(),
        Some(checkpoint(100))
    );
}

#[test]
fn duplicates_are_stored_once_with_the_highest_counts() {
    let mut store = Store::open_in_memory().unwrap();
    for output in [Some(5), Some(9), Some(7), None, Some(9)] {
        store.apply(&batch(vec![event(CLAUDE, output)], 1)).unwrap();
    }

    assert_eq!(
        store.events(CLAUDE, "s1").unwrap(),
        [event(CLAUDE, Some(9))]
    );
}

#[test]
fn unreported_counts_stay_unknown_rather_than_zero() {
    let mut store = Store::open_in_memory().unwrap();
    store.apply(&batch(vec![event(CLAUDE, None)], 1)).unwrap();
    store.apply(&batch(vec![event(CLAUDE, None)], 1)).unwrap();

    let tokens = store.events(CLAUDE, "s1").unwrap()[0].tokens;
    assert_eq!((tokens.output, tokens.cache_read), (None, None));
}

#[test]
fn identifiers_are_scoped_by_provider() {
    let mut store = Store::open_in_memory().unwrap();
    for provider in [CLAUDE, Provider::Codex] {
        store
            .apply(&Batch {
                sessions: vec![session(provider)],
                events: vec![event(provider, Some(1))],
                checkpoint: None,
            })
            .unwrap();
    }

    assert_eq!(store.events(CLAUDE, "s1").unwrap().len(), 1);
    assert_eq!(store.events(Provider::Codex, "s1").unwrap().len(), 1);
}

#[test]
fn later_session_data_does_not_erase_known_fields() {
    let mut store = Store::open_in_memory().unwrap();
    store.apply(&batch(vec![], 1)).unwrap();
    let mut sparse = session(CLAUDE);
    sparse.project = None;
    store
        .apply(&Batch {
            sessions: vec![sparse],
            ..Batch::default()
        })
        .unwrap();

    assert_eq!(store.session(CLAUDE, "s1").unwrap(), Some(session(CLAUDE)));
}

#[test]
fn a_failed_batch_leaves_nothing_behind() {
    let mut store = Store::open_in_memory().unwrap();
    store.apply(&batch(vec![], 10)).unwrap();
    let mut orphan = event(CLAUDE, Some(1));
    orphan.id = "e2".into();
    orphan.session_id = "missing".into();

    let result = store.apply(&batch(vec![event(CLAUDE, Some(1)), orphan], 20));

    assert!(result.is_err());
    assert!(store.events(CLAUDE, "s1").unwrap().is_empty());
    assert_eq!(
        store.checkpoint(CLAUDE, "log.jsonl").unwrap(),
        Some(checkpoint(10))
    );
}

#[test]
fn a_checkpoint_can_move_backwards_after_rotation() {
    let mut store = Store::open_in_memory().unwrap();
    store.apply(&batch(vec![], 100)).unwrap();
    store.apply(&batch(vec![], 3)).unwrap();

    assert_eq!(
        store.checkpoint(CLAUDE, "log.jsonl").unwrap(),
        Some(checkpoint(3))
    );
}

#[test]
fn a_newer_schema_is_refused_and_left_untouched() {
    let db = TempDb::new("newer");
    let raw = Connection::open(&db.0).unwrap();
    raw.pragma_update(None, "user_version", 99).unwrap();

    assert!(matches!(
        Store::open(&db.0),
        Err(Error::UnsupportedSchema { found: 99, .. })
    ));
    let tables: i64 = raw
        .query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))
        .unwrap();
    assert_eq!(tables, 0);
}

/// Adding a column is a deliberate act: it must not be able to hold content or secrets.
#[test]
fn schema_has_only_the_reviewed_columns() {
    let db = TempDb::new("columns");
    Store::open(&db.0).unwrap();
    let raw = Connection::open(&db.0).unwrap();
    let mut statement = raw
        .prepare(
            "SELECT m.name || '.' || c.name FROM sqlite_schema m, pragma_table_info(m.name) c
             WHERE m.type = 'table' ORDER BY m.name, c.cid",
        )
        .unwrap();
    let columns: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();

    let expected = "checkpoints.provider checkpoints.source checkpoints.byte_offset \
        checkpoints.fingerprint sessions.provider sessions.id sessions.parent_id sessions.project \
        usage_events.provider usage_events.id usage_events.session_id usage_events.occurred_at_ms \
        usage_events.model usage_events.input usage_events.cache_read usage_events.cache_write_5m \
        usage_events.cache_write_1h usage_events.cache_write_other usage_events.output \
        usage_events.reasoning";
    assert_eq!(columns.join(" "), expected);
}
