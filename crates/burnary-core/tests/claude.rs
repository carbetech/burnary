//! Fixtures are synthetic.

use std::path::Path;

use burnary_core::collect::claude;
use burnary_core::model::{Provider, TokenUsage, UsageEvent};
use burnary_core::store::Store;

const CLAUDE: Provider = Provider::ClaudeCode;

fn collected() -> Store {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/projects");
    let mut store = Store::open_in_memory().unwrap();
    let report = claude::collect(&mut store, &projects).unwrap();
    assert_eq!((report.files_read, report.invalid_lines), (3, 0));
    store
}

fn events(store: &Store, session: &str) -> Vec<UsageEvent> {
    store.events(CLAUDE, session).unwrap()
}

fn ids(events: &[UsageEvent]) -> Vec<&str> {
    events.iter().map(|e| e.id.as_str()).collect()
}

#[test]
fn repeated_and_copied_messages_are_counted_once() {
    let store = collected();
    let first = events(&store, "s1");

    // The synthetic error message is not a call.
    assert_eq!(ids(&first), ["m1", "m2"]);
    // The resumed session only adds its own message.
    assert_eq!(ids(&events(&store, "s2")), ["m4"]);
    // The highest count of a growing message is kept.
    assert_eq!(first[0].tokens.output, Some(8));
}

#[test]
fn cached_and_thinking_tokens_are_separated() {
    let store = collected();
    let first = events(&store, "s1");

    assert_eq!(
        first[0].tokens,
        TokenUsage {
            input: Some(10),
            cache_read: Some(100),
            cache_write_5m: Some(10),
            cache_write_1h: Some(20),
            cache_write_other: None,
            output: Some(8),
            reasoning: Some(3),
        }
    );
    // Without a lifetime breakdown, cache writes are kept apart.
    let tokens = first[1].tokens;
    assert_eq!(
        (tokens.cache_write_5m, tokens.cache_write_other),
        (None, Some(30))
    );
}

#[test]
fn subagents_are_linked_and_projects_are_the_starting_directory() {
    let store = collected();
    let child = store.session(CLAUDE, "s1/a1").unwrap().unwrap();

    assert_eq!(child.parent_id.as_deref(), Some("s1"));
    assert_eq!(ids(&events(&store, "s1/a1")), ["m3"]);
    let parent = store.session(CLAUDE, "s1").unwrap().unwrap();
    assert_eq!(parent.project.as_deref(), Some("/work/demo"));
}
