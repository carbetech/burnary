//! Normalized usage data. No type here can hold a prompt, a response or a secret.

/// Observed tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    ClaudeCode,
    Codex,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
        }
    }
}

/// UTC instant, in milliseconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(pub i64);

/// Token counts of one model call. `None` means the provider did not report the category.
///
/// Categories do not overlap, except `reasoning`, which is a part of `output`.
/// Providers that include cached tokens in their input count must subtract them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenUsage {
    /// Input tokens neither read from nor written to a cache.
    pub input: Option<u64>,
    pub cache_read: Option<u64>,
    /// Cache writes with a five-minute lifetime.
    pub cache_write_5m: Option<u64>,
    /// Cache writes with a one-hour lifetime.
    pub cache_write_1h: Option<u64>,
    /// Cache writes whose lifetime is not reported.
    pub cache_write_other: Option<u64>,
    /// All output tokens, reasoning included.
    pub output: Option<u64>,
    pub reasoning: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub provider: Provider,
    /// Identifier given by the provider.
    pub id: String,
    /// Parent session, for subagents.
    pub parent_id: Option<String>,
    /// Project directory, when it can be detected.
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageEvent {
    pub provider: Provider,
    /// Stable identifier derived from the source data, unique per provider.
    /// Reading the same data again must produce the same identifier.
    pub id: String,
    pub session_id: String,
    pub occurred_at: Timestamp,
    pub model: Option<String>,
    pub tokens: TokenUsage,
}

/// How far one source has been read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub provider: Provider,
    /// Identifies the source, typically a file path.
    pub source: String,
    /// Number of bytes consumed.
    pub offset: u64,
    /// Lets a collector detect that the source was replaced or rotated.
    pub fingerprint: Option<String>,
}

/// Data written atomically.
#[derive(Debug, Clone, Default)]
pub struct Batch {
    pub sessions: Vec<Session>,
    pub events: Vec<UsageEvent>,
    pub checkpoint: Option<Checkpoint>,
}
