//! Codex rollout logs.
//!
//! `token_usage_record` lines describe one call each and are used when present. Older logs only
//! have `token_count` lines, whose cumulative total tells a new call from a repeated report.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::value::RawValue;

use super::{Error, Parser, Report, parse_timestamp};
use crate::model::{Batch, Provider, Session, Timestamp, TokenUsage, UsageEvent};
use crate::store::Store;

/// Collects every log under `sessions`, usually `~/.codex/sessions`.
pub fn collect(store: &mut Store, sessions: &Path) -> Result<Report, Error> {
    super::run::<Codex>(store, Provider::Codex, sessions)
}

// Only the fields below are deserialized: conversation content is never loaded into values.

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    #[serde(borrow)]
    payload: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Meta {
    id: String,
    parent_thread_id: Option<String>,
    cwd: Option<String>,
}

#[derive(Deserialize)]
struct TurnContext {
    turn_id: Option<String>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct Record {
    response_id: String,
    turn_id: Option<String>,
    usage: Counts,
}

#[derive(Deserialize)]
struct EventKind {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct TokenCount {
    info: Option<Info>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Counts,
    last_token_usage: Counts,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
struct Counts {
    input_tokens: Option<u64>,
    cached_input_tokens: Option<u64>,
    cache_write_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    reasoning_output_tokens: Option<u64>,
    total_tokens: Option<u64>,
}

impl Counts {
    /// Codex counts cached tokens in its input; the model keeps categories apart.
    fn normalize(self) -> TokenUsage {
        let cached =
            self.cached_input_tokens.unwrap_or(0) + self.cache_write_input_tokens.unwrap_or(0);
        TokenUsage {
            input: self.input_tokens.map(|n| n.saturating_sub(cached)),
            cache_read: self.cached_input_tokens,
            cache_write_other: self.cache_write_input_tokens,
            output: self.output_tokens,
            reasoning: self.reasoning_output_tokens,
            ..TokenUsage::default()
        }
    }
}

struct Call {
    /// `None` for `token_count` calls, whose identifier needs the thread.
    response_id: Option<String>,
    turn_id: Option<String>,
    model: Option<String>,
    at: Timestamp,
    counts: Counts,
}

#[derive(Default)]
pub(super) struct Codex {
    meta: Option<Meta>,
    turn_models: HashMap<String, String>,
    model: Option<String>,
    records: Vec<Call>,
    counted: Vec<(Counts, Call)>,
    last_total: Option<Counts>,
}

impl Codex {
    fn parse(&mut self, line: &[u8]) -> Option<()> {
        let line: Line = serde_json::from_slice(line).ok()?;
        let payload = line.payload.map(RawValue::get);
        match line.kind.as_str() {
            // A log describes one thread: later metadata would be replayed history.
            "session_meta" if self.meta.is_none() => {
                self.meta = Some(serde_json::from_str(payload?).ok()?);
            }
            "turn_context" => {
                let context: TurnContext = serde_json::from_str(payload?).ok()?;
                if let Some(model) = context.model {
                    if let Some(turn) = context.turn_id {
                        self.turn_models.insert(turn, model.clone());
                    }
                    self.model = Some(model);
                }
            }
            "token_usage_record" => {
                let record: Record = serde_json::from_str(payload?).ok()?;
                self.records.push(Call {
                    response_id: Some(record.response_id),
                    turn_id: record.turn_id,
                    model: self.model.clone(),
                    at: parse_timestamp(line.timestamp.as_deref()?)?,
                    counts: record.usage,
                });
            }
            "event_msg" => {
                let event: EventKind = serde_json::from_str(payload?).ok()?;
                if event.kind != "token_count" {
                    return Some(());
                }
                let count: TokenCount = serde_json::from_str(payload?).ok()?;
                // Reports without counts only carry rate limits.
                let Some(info) = count.info else {
                    return Some(());
                };
                if self.last_total == Some(info.total_token_usage) {
                    return Some(());
                }
                self.last_total = Some(info.total_token_usage);
                self.counted.push((
                    info.total_token_usage,
                    Call {
                        response_id: None,
                        turn_id: None,
                        model: self.model.clone(),
                        at: parse_timestamp(line.timestamp.as_deref()?)?,
                        counts: info.last_token_usage,
                    },
                ));
            }
            _ => {}
        }
        Some(())
    }
}

impl Parser for Codex {
    fn line(&mut self, line: &[u8]) -> bool {
        self.parse(line).is_some()
    }

    fn finish(self) -> Batch {
        // Without metadata nothing can be attributed; the file is read again once it changes.
        let Some(meta) = self.meta else {
            return Batch::default();
        };
        let calls: Vec<(String, Call)> = if self.records.is_empty() {
            let subagent = meta.parent_thread_id.is_some();
            self.counted
                .into_iter()
                .enumerate()
                // A subagent log starts with a report inherited from its parent, recognizable
                // because its total is larger than its last call.
                .filter(|(i, (total, call))| {
                    !(subagent && *i == 0 && total.total_tokens != call.counts.total_tokens)
                })
                .map(|(i, (total, call))| {
                    let total = total.total_tokens.unwrap_or(0);
                    (format!("count:{}:{i}:{total}", meta.id), call)
                })
                .collect()
        } else {
            self.records
                .into_iter()
                .filter_map(|mut call| Some((call.response_id.take()?, call)))
                .collect()
        };

        let events = calls
            .into_iter()
            .map(|(id, call)| UsageEvent {
                provider: Provider::Codex,
                id,
                session_id: meta.id.clone(),
                occurred_at: call.at,
                model: call
                    .turn_id
                    .and_then(|turn| self.turn_models.get(&turn).cloned())
                    .or(call.model),
                tokens: call.counts.normalize(),
            })
            .collect();
        Batch {
            sessions: vec![Session {
                provider: Provider::Codex,
                id: meta.id,
                parent_id: meta.parent_thread_id,
                project: meta.cwd,
            }],
            events,
            checkpoint: None,
        }
    }
}
