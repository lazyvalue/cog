# Worklog: implement agent mail

**Date:** 2026-08-22
**Branches touched:** main (0157045; uncommitted implementation work)

## Cog execution evidence

- Graph id: `f83`

### Initial render

```text
graph implement-agent-mail (frontiers)
frontier 0: Build core mail and address model [open]
frontier 1: Implement durable mail storage [open]
frontier 2: Build embedded broker and provider drivers [open], Expose address mail and object HTTP APIs [open]
frontier 3: Add complete CLI surface [open]
frontier 4: Verify end-to-end agent mail [open]
frontier 5: Activate spec and finalize evidence [open]
frontier 6: omega [open] (omega)
```

### Node execution

- `j3nu` `Build core mail and address model`: claimed → closed; output: dedicated
  Agent Mail wire types, domain-separated ids, bounded untrusted delivery render,
  and additive Edge/Log Entry ids.
- `pb2p` `Implement durable mail storage`: claimed → closed; output: migration
  `0007`, collision-safe id backfill, atomic append-only Mail/address operations,
  references, presence leases, delivery cursors, retry/block/skip, and store tests.
- `22xf` `Expose address mail and object HTTP APIs`: claimed → closed; output:
  dedicated address/Mail/object routes, error mapping, broker wake integration,
  and validated `.cog.config` settings.
- `1yn8` `Build embedded broker and provider drivers`: claimed → closed; output:
  embedded per-address broker plus Codex App Server and Claude streaming CLI
  drivers, with deterministic acceptance/retry/presence tests.
- `yil2` `Add complete CLI surface`: claimed → closed; output: dedicated
  `address`, `mail`, and `object` commands with JSON/file/stdin and typed refs.
- `a2t6` `Verify end-to-end agent mail`: claimed → closed; output:
  `cargo fmt`, strict workspace Clippy, 207 workspace tests, and inline code review
  pass; two review findings fixed before closure.
- `eg9k` `Activate spec and finalize evidence`: claimed → closed; output: ACTIVE
  spec, README/config/migration guidance, backlog and worklog evidence.
- `th2c` `omega`: claimed → closed; output: implementation and evidence complete.

### Notes

- Implementation nodes record local-execution deviations because current session
  policy prohibited subagent delegation; work remained serialized through Cog.
- `a2t6`, finding seq `2`, records the implementation review and verification.
  Deviation seq `3` corrects its workspace-test arithmetic from 267 to 207.
- The verification review added Codex RPC timeout cleanup and retained online
  presence for a healthy runtime whose delivery cursor is operator-blocked.
- No agent started, stopped, restarted, or signaled the operator-owned `cogd`.
  HTTP test fixtures bound only ephemeral in-process loopback listeners.

### Final status

- Status: `complete`

```text
graph implement-agent-mail (frontiers)
frontier 0: Build core mail and address model [done]
frontier 1: Implement durable mail storage [done]
frontier 2: Build embedded broker and provider drivers [done], Expose address mail and object HTTP APIs [done]
frontier 3: Add complete CLI surface [done]
frontier 4: Verify end-to-end agent mail [done]
frontier 5: Activate spec and finalize evidence [done]
frontier 6: omega [done] (omega)
```

## Built (with status)

- `spec-agent-mail` is ACTIVE and implemented across `cog-core`, `cog-store`,
  `cog-server`, and `cog-cli`.
- SQLite migration `0007_agent_mail.sql` adds durable addresses, presence,
  delivery state, Mail, entries, object references, and stable Edge/Log Entry ids.
- The embedded broker delivers addressed entries to Codex App Server or Claude
  streaming CLI sessions; Bulletins remain explicit fetch-only reads.
- Dedicated HTTP and CLI nouns cover registration/lifecycle, Mail history/inbox/
  bulletins, delivery recovery, and generic Cog-object resolution.

## Open / unresolved

- Real provider credentials and live Codex/Claude sessions were intentionally not
  used in repository tests. Protocol shaping and broker transitions are verified
  deterministically; operator deployment supplies actual session ids and binaries.
- Topics/pub-sub, bulletin follow/push, attachments, full-text search, external
  session injection, authentication, and federation remain V1 non-goals.

## Decisions

- ADR-0008: object ids live with domain owners — referenceability without a
  central lifecycle registry.
- ADR-0009: embed the local broker — appropriate for the single-host deployment,
  with provider drivers retained as an extractable seam.

## Verification status

- `cargo fmt --all --check` passes.
- `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `cargo test --workspace` passes: 207 tests across unit, integration, property,
  broker, HTTP, migration, concurrency, and CLI suites.
- `git diff --check` passes.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-22-implement-agent-mail.md`
  passes.

## Next

- The operator can restart the already-owned `cogd` at their convenience to load
  the new binary and migration, then register real Codex/Claude session bindings.
