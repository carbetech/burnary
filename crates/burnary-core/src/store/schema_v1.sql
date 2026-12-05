CREATE TABLE sessions (
    provider  TEXT NOT NULL CHECK (provider IN ('claude_code', 'codex')),
    id        TEXT NOT NULL,
    parent_id TEXT,
    project   TEXT,
    PRIMARY KEY (provider, id)
) STRICT;

CREATE TABLE usage_events (
    provider          TEXT    NOT NULL,
    id                TEXT    NOT NULL,
    session_id        TEXT    NOT NULL,
    occurred_at_ms    INTEGER NOT NULL,
    model             TEXT,
    input             INTEGER CHECK (input >= 0),
    cache_read        INTEGER CHECK (cache_read >= 0),
    cache_write_5m    INTEGER CHECK (cache_write_5m >= 0),
    cache_write_1h    INTEGER CHECK (cache_write_1h >= 0),
    cache_write_other INTEGER CHECK (cache_write_other >= 0),
    output            INTEGER CHECK (output >= 0),
    reasoning         INTEGER CHECK (reasoning >= 0),
    PRIMARY KEY (provider, id),
    FOREIGN KEY (provider, session_id) REFERENCES sessions (provider, id)
) STRICT;

CREATE INDEX usage_events_by_time ON usage_events (occurred_at_ms);

CREATE TABLE checkpoints (
    provider    TEXT    NOT NULL CHECK (provider IN ('claude_code', 'codex')),
    source      TEXT    NOT NULL,
    byte_offset INTEGER NOT NULL CHECK (byte_offset >= 0),
    fingerprint TEXT,
    PRIMARY KEY (provider, source)
) STRICT;
