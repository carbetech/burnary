# Data model

Types are in `crates/burnary-core/src/model.rs`, the schema in
`crates/burnary-core/src/store/schema_v1.sql`.

| Table | Content | Key |
|---|---|---|
| `sessions` | Provider session, optional parent (subagent) and project directory | provider, id |
| `usage_events` | One model call: UTC time in milliseconds, model, token counts | provider, id |
| `checkpoints` | Bytes read from a source, and a fingerprint to detect replacement | provider, source |

No column holds prompts, responses, source code or secrets. Project directories and source
paths are stored and can themselves be sensitive.

## Token categories

`input`, `cache_read`, `cache_write_5m`, `cache_write_1h`, `cache_write_other` and `output` do
not overlap. `reasoning` is a part of `output`: never add it to a total. A missing value means
the provider did not report it, not zero.

Collectors normalize provider counts. In observed Codex logs, input includes cached input and
output includes reasoning, so cached input must be subtracted from input. Cache writes were
always zero in those logs, so whether Codex includes them in input is **not verified**.

## Writing

- A batch (sessions, events, checkpoint) is one transaction.
- A repeated event is stored once and keeps the highest value of each counter. Claude Code logs
  a message several times, sometimes with growing counts.
- Migrations are applied on open. A database from a newer Burnary is refused.

## Not covered yet

Quotas and accounts (BUR-007) and retention (BUR-008) will add their own migrations.
