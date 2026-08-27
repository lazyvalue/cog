# Worklog: Installation Event Feed

**Date:** 2026-08-25
**Branches touched:** main (`0157045`)

## Cog execution evidence

- Graph id: `l5o`

### Initial render

```text
graph installation-event-feed (frontiers)
frontier 0: Define installation event contract [open]
frontier 1: Persist global mutation journal [open]
frontier 2: Expose replay and SSE API [open]
frontier 3: Add cog events CLI [open]
frontier 4: Document UI invalidation contract [open]
frontier 5: Verify deploy and notify Yalda [open]
frontier 6: omega [open] (omega)
```

### Node execution

- `epf8` `Define installation event contract`: claimed → closed; output: ACTIVE
  spec defines one durable global cursor, event envelope, filters, JSON recall,
  resumable SSE, and view invalidation semantics.
- `53pn` `Persist global mutation journal`: claimed → closed; output: migration
  0010 and store recall cover owner-log mutations, Mail Entries, and Topic
  binding creation/removal.
- `u3rq` `Expose replay and SSE API`: claimed → closed; output: `GET /v1/events`
  returns `{cursor,events}` or resumable `event: mutation` SSE frames.
- `lm9j` `Add cog events CLI`: claimed → closed; output: recall/follow plus kind,
  entity-kind, Topic, Agent Address, cursor, and limit filters.
- `g1fn` `Document UI invalidation contract`: claimed → closed; output: README,
  domain, specs, server/CLI/storage contracts, and backlog updated.
- `tog3` `Verify deploy and notify Yalda`: claimed → closed; output: workspace
  tests, strict lint, format/diff checks, shared binaries, and Chat notification.
- `drk6` `omega`: claimed → closed; output: installation event feed complete.

### Notes

- Graph `l5o`, seq `12`, topic `deviation`: no subagents were used because the
  active session policy prohibited delegation unless explicitly requested;
  execution remained sequential on the Cog graph.

### Final status

- Status: `complete`

```text
graph installation-event-feed (frontiers)
frontier 0: Define installation event contract [done]
frontier 1: Persist global mutation journal [done]
frontier 2: Expose replay and SSE API [done]
frontier 3: Add cog events CLI [done]
frontier 4: Document UI invalidation contract [done]
frontier 5: Verify deploy and notify Yalda [done]
frontier 6: omega [done] (omega)
```

## Built (with status)

- Added schema v10 `installation_events`, an append-only global journal written
  atomically with durable Cog mutations and enriched with entity, Graph, Agent
  Address, and live Topic Address metadata.
- Added bounded oldest-first recall and one high-water cursor, with kind,
  entity-kind, Topic, and Agent Address filters.
- Added `GET /v1/events?follow=true`: backlog replay, `Last-Event-ID` resume,
  `event: mutation`, durable `id:`, keep-alive, mutation wakeups, and a broker
  mutation backstop.
- Added `cog events` with matching filters and JSON-lines follow output.
- Published debug `cog` and `cogd` binaries to `/Users/scott/.cargo/bin`.
- Posted Yalda the exact contract and activation status in
  `%projects/cog/mail::chat` as Chat Entry `lb6` (communication event `40`).

## Open / unresolved

- PID `66146` remains the pre-feature operator-owned process. It was not
  restarted or signaled. `/v1/events` becomes live and migration 0010 applies on
  the next operator-managed restart; Yalda retains bounded revalidation until
  then.
- Retention/compaction, SSE authentication, and a newest-first tail are deferred.

## Decisions

- A dedicated installation journal is separate from owner-local log `seq` and
  Mail/Chat delivery cursors because each cursor has different ownership and
  semantics.
- Initial consumers capture `limit=0` cursor, fetch current views, then follow
  from that cursor; events are invalidation hints and canonical reads remain the
  source of state.
- No ADR added; the complete contract and rationale live in the focused ACTIVE
  `spec-events`.

## Verification status

- `cargo test --workspace` passes (all workspace tests).
- `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `cargo fmt --all -- --check` and `git diff --check` pass.
- HTTP tests verify filtered JSON recall, high-water cursor, `Last-Event-ID`, and
  SSE event name/id/data framing.
- Store tests verify global ordering, Topic prefix filtering, Agent Address
  filtering, and forward-only resume.
- Shared `cog --help` exposes the `events` command; live endpoint verification
  awaits the required operator restart.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-25-installation-event-feed.md`
  passes.

## Next

- Operator restarts `cogd`, then smoke-tests `cog events --limit 0` and a
  reconnecting `cog events --since <cursor> --follow`; Yalda may remove bounded
  revalidation after confirming the live feed.
