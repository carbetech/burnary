# Collectors

Collection is passive: logs are only read. Only identifiers, timestamps, model names, project
directories and token counts are deserialized; conversation content is never stored.

A log whose size or modification time changed is read again from its start, and the store drops
what it already has. A line still being written is left for the next pass. Symbolic links are not
followed. A missing log directory is reported as unavailable, not as zero usage.

## Codex

Source: `sessions/**/*.jsonl` in the Codex home. The observed format is not a documented,
stable interface (checked with Codex CLI 0.146.0 and earlier logs).

- One event per `token_usage_record`, identified by its `response_id`.
- Logs without records fall back to `token_count` reports whose cumulative total changed.
- A subagent is its own session, linked to its parent thread. The report it inherits from the
  parent is not counted.
- The project is the working directory of the session.

Limits:

- A log mixing old reports and records only has its records counted.
- Archived sessions are outside `sessions/` and are not collected.
- Rereading changed logs costs time proportional to their size.
