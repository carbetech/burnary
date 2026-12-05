# Collectors

Collection is passive: logs are only read. Only identifiers, timestamps, model names, project
directories and token counts are deserialized; conversation content is never stored.

A log whose size or modification time changed is read again from its start, and the store drops
what it already has. A line still being written is left for the next pass. Symbolic links are not
followed. A missing log directory is reported as unavailable, not as zero usage.

## Codex

Source: `sessions/**/*.jsonl` in the Codex home, plain or compressed (`.jsonl.zst`). The observed format is not a documented,
stable interface (checked with Codex CLI 0.146.0 and earlier logs).

- One event per `token_usage_record`, identified by its `response_id`.
- Logs without records fall back to `token_count` reports whose cumulative total changed.
- A subagent is its own session, linked to its parent thread. The report it inherits from the
  parent is not counted.
- The project is the working directory of the session.

Limits:

- A log mixing old reports and records only has its records counted.
- Archived sessions are outside `sessions/`; the [history import](import.md) includes them.
- Rereading changed logs costs time proportional to their size.

## Claude Code

Source: `projects/**/*.jsonl` in the Claude configuration directory. The observed format is not a
documented, stable interface (checked with Claude Code 2.1.337 and earlier logs).

- One event per message identifier. A message logged several times, or copied into a resumed
  session, is counted once with its highest counts, in the first session read.
- A subagent is a session named `<session>/<agent>`, linked to its parent.
- Locally generated `<synthetic>` messages are ignored.
- The project is the working directory of the first call read.

Limits:

- Calls that are not written to the logs cannot be counted.
- Logs deleted before being collected are lost.
