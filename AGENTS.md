# Contribution rules for coding agents

## Scope discipline

- Implement exactly what the ticket asks. Do not add speculative modules, abstractions or
  dependencies "for later".
- Do not touch anything listed as out of scope in the ticket.
- Add a dependency only when the ticket requires it, and justify it in the PR description.

## Privacy

- Never store, log or export prompts, responses, source code, credentials or tokens.
- Collection is passive: never modify, move or delete the files of an observed tool.
- Never transmit credentials.
- Test fixtures are anonymized or synthetic. Never commit real session files.

## Honesty about capabilities

- Unavailable or stale data is reported as such, never as zero and never as operational.
- Document any technical infeasibility in the PR, with evidence, a safe workaround and its limits.

## Layout

- `crates/burnary-core`: library logic. `crates/burnary`: the command-line binary.

## Validation

- Features come with tests, and documentation is updated where needed.
- `nix develop --command just ci` must pass before a PR is opened.
- Code, comments, documentation and commit messages are in English.
