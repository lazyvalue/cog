# Worklog: show valid note topics

**Date:** 2026-08-12
**Branches touched:** current branch

## Cog execution evidence

- Graph id: `zbn`

### Initial render

```text
graph show-valid-note-topics (frontiers)
frontier 0: define-effective-config-read [open]
frontier 1: implement-config-valid-topics [open]
frontier 2: verify-and-document-config-read [open]
frontier 3: omega [open] (omega)
```

### Node execution

- `srn9` `define-effective-config-read`: claimed → closed; output records the
  command, endpoint, authoritative source, and configured/unrestricted shapes.
- `e8cm` `implement-config-valid-topics`: claimed → closed; output records the
  store accessor, HTTP read, CLI mapping, and focused seam tests.
- `640z` `verify-and-document-config-read`: claimed → closed; output records
  README/spec updates, full-suite verification, publication, restart, and live
  command output.
- `4rnp` `omega`: claimed → closed; output records the shipped outcome.

### Notes

- Graph, seq `2`, topic `decision`: the server-backed command returns
  `{restricted, valid_topics}`; unrestricted is explicit rather than encoded as
  a null list.
- Node `e8cm`, seq `1`, topic `deviation`: the first CLI compile used a borrowed
  route where the request helper required an owned string; corrected and all
  focused checks passed.

### Final status

- Status: `complete`

```text
graph show-valid-note-topics (frontiers)
frontier 0: define-effective-config-read [done]
frontier 1: implement-config-valid-topics [done]
frontier 2: verify-and-document-config-read [done]
frontier 3: omega [done] (omega)
```

## Built (with status)

- `cog config valid-topics` reads the policy loaded by the running `cogd`.
- `GET /v1/config/valid-topics` returns a deterministic sorted list plus an
  explicit `restricted` flag.
- The store exposes its effective policy read-only; configuration remains loaded
  once at server startup.
- README and the CLI, server, and notes specs document the command.

## Open / unresolved

- None.

## Decisions

- Query the server rather than parse `.cog.config` in the CLI, so the answer is
  authoritative for the running process.
- Represent unrestricted policy as `{restricted:false, valid_topics:[]}` and an
  empty configured allowlist as `{restricted:true, valid_topics:[]}`.

## Verification status

- Focused CLI, store, and server HTTP tests pass.
- `cargo test --workspace` passes.
- The republished command returns this repository's nine configured topics from
  the restarted live daemon.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-12-show-valid-note-topics.md`
  passes.
- `git diff --check` passes.

## Next

- None.
