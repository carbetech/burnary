# History import

Running `burnary` imports everything not imported yet: on first launch, the whole available
history. Progress is shown on a terminal.

| Source | Directory |
|---|---|
| Claude Code | `$CLAUDE_CONFIG_DIR/projects`, default `~/.claude/projects` |
| Codex | `$CODEX_HOME/sessions` and `archived_sessions`, default under `~/.codex` |

The database is `$XDG_DATA_HOME/burnary/burnary.db`, by default under
`~/Library/Application Support` on macOS and `~/.local/share` on Linux. It is created readable
by its owner only.

## Interruption and recovery

Each log is committed with its checkpoint in one transaction. After an interruption, including
a killed process, run `burnary` again: committed logs are skipped, the rest is imported.

Logs are read line by line. The calls of one log are held in memory until it is committed, so
memory grows with the largest log, not with the history. The progress step is one log.

An unavailable source is reported and does not stop the others. A database error stops the import.

Logs that carry no token counts add no usage, which does not prove that nothing was consumed.
