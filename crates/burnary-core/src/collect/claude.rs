//! Claude Code session logs.
//!
//! One call is one message identifier, logged on several lines (one per content block) and
//! sometimes copied to another log when a session is resumed. Subagents have their own logs.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use super::{Error, Parser, Report, parse_timestamp};
use crate::model::{Batch, Provider, Session, TokenUsage, UsageEvent};
use crate::store::Store;

/// Placeholder model of messages produced locally, such as API errors: not a model call.
const SYNTHETIC_MODEL: &str = "<synthetic>";

/// Collects every log under `projects`, usually `~/.claude/projects`.
pub fn collect(store: &mut Store, projects: &Path) -> Result<Report, Error> {
    super::run::<Claude>(store, Provider::ClaudeCode, projects)
}

// Only the fields below are deserialized: conversation content is never loaded into values.

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    session_id: Option<String>,
    agent_id: Option<String>,
    cwd: Option<String>,
    timestamp: Option<String>,
    message: Option<Message>,
}

/// `message` is also a plain string on some line types.
#[derive(Deserialize)]
#[serde(untagged)]
enum Message {
    Call {
        id: Option<String>,
        model: Option<String>,
        usage: Option<Usage>,
    },
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_creation: Option<CacheCreation>,
    output_tokens_details: Option<OutputDetails>,
}

#[derive(Deserialize)]
struct CacheCreation {
    ephemeral_5m_input_tokens: Option<u64>,
    ephemeral_1h_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct OutputDetails {
    thinking_tokens: Option<u64>,
}

impl Usage {
    fn normalize(self) -> TokenUsage {
        let (cache_write_5m, cache_write_1h, cache_write_other) = match self.cache_creation {
            Some(by_ttl) => (
                by_ttl.ephemeral_5m_input_tokens,
                by_ttl.ephemeral_1h_input_tokens,
                None,
            ),
            None => (None, None, self.cache_creation_input_tokens),
        };
        TokenUsage {
            input: self.input_tokens,
            cache_read: self.cache_read_input_tokens,
            cache_write_5m,
            cache_write_1h,
            cache_write_other,
            output: self.output_tokens,
            reasoning: self.output_tokens_details.and_then(|d| d.thinking_tokens),
        }
    }
}

#[derive(Default)]
pub(super) struct Claude {
    sessions: HashMap<String, Session>,
    events: Vec<UsageEvent>,
}

impl Claude {
    fn parse(&mut self, line: &[u8]) -> Option<()> {
        let line: Line = serde_json::from_slice(line).ok()?;
        if line.kind.as_deref() != Some("assistant") {
            return Some(());
        }
        let Some(Message::Call {
            id,
            model,
            usage: Some(usage),
        }) = line.message
        else {
            return Some(());
        };
        if model.as_deref() == Some(SYNTHETIC_MODEL) {
            return Some(());
        }

        let root = line.session_id?;
        // A subagent shares its parent's session identifier.
        let (session_id, parent_id) = match line.agent_id {
            Some(agent) => (format!("{root}/{agent}"), Some(root)),
            None => (root, None),
        };
        self.events.push(UsageEvent {
            provider: Provider::ClaudeCode,
            id: id?,
            session_id: session_id.clone(),
            occurred_at: parse_timestamp(line.timestamp.as_deref()?)?,
            model,
            tokens: usage.normalize(),
        });
        // The project is where the session started, even if it later changed directory.
        let session = self
            .sessions
            .entry(session_id.clone())
            .or_insert_with(|| Session {
                provider: Provider::ClaudeCode,
                id: session_id,
                parent_id,
                project: None,
            });
        session.project = session.project.take().or(line.cwd);
        Some(())
    }
}

impl Parser for Claude {
    fn line(&mut self, line: &[u8]) -> bool {
        self.parse(line).is_some()
    }

    fn finish(self) -> Batch {
        Batch {
            sessions: self.sessions.into_values().collect(),
            events: self.events,
            checkpoint: None,
        }
    }
}
