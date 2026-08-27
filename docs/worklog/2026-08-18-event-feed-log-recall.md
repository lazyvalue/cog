# Worklog: event-feed-log-recall

**Date:** 2026-08-18
**Branches touched:** main (0157045 at start) — uncommitted working tree

## Cog execution evidence

- Graph id: `6e8`

### Initial render

Shown to the user before implementation began:

```text
graph event-feed-log-recall (frontiers)
frontier 0: spec [open]
frontier 1: store [open]
frontier 2: server [open]
frontier 3: cli [open]
frontier 4: docs [open]
frontier 5: worklog [open]
frontier 6: omega [open] (omega)
```

### Node execution

- `0kmg` spec: claimed → closed; output: revised spec-ops (Event feed term, Behaviors for Event feed + Follow/Last-Event-ID, Data Model, Interfaces, Constraints, DRAFT revision) and spec-storage (log-read since/limit/kind filters + revision).
- `6xqy` store: claimed → closed; output: `LogFilter{since,limit,kinds}` + `graph_log_filtered`/`node_log_filtered`/`read_log_filtered` in `cog-store`, exported from lib; dynamic `kind IN(...)`+`LIMIT`, all bound params, `ORDER BY seq`. Test `graph_log_filtered_applies_since_limit_and_kind`.
- `juo2` server: claimed → closed; output: `GET /v1/graph/:id/log` and `/v1/node/:id/log` gain `?since&limit&kind(repeatable)&follow`; follow = SSE that replays the filtered backlog then tails via the existing `Notify`, each event `id:<seq>`; `Last-Event-ID` seeds `since`. Tests for filtered read (incl. header) and follow backlog+tail.
- `hnb0` cli: claimed → closed; output: `cog graph log` / `cog node log` gain `--since/--limit/--kind(repeatable)/--follow`; `is_watch`→`is_stream`, `stream_watch`→`stream_sse`; `log_query` builds the query string. Tests for detection and query mapping; live smoke on a throwaway cogd.
- `v2w4` docs: claimed → closed; output: README (log rows + watch-vs-follow walkthrough), spec-cli and spec-server interface tables updated.
- `vhpo` worklog: claimed → closed; output: this file; backlog updated.

### Notes

- None on the graph (decisions were settled in the pre-build interview and recorded in the specs; captured in node outputs).

### Final status

- Status: `complete`

```text
graph event-feed-log-recall (frontiers)
frontier 0: spec [done]
frontier 1: store [done]
frontier 2: server [done]
frontier 3: cli [done]
frontier 4: docs [done]
frontier 5: worklog [done]
frontier 6: omega [closed] (omega)
```

## Built (with status)

- **Store filters** (`crates/cog-store/src/read.rs`, exported in `lib.rs`): `LogFilter` + `graph_log_filtered`/`node_log_filtered`. Verified: `cargo test -p cog-store` green.
- **Server event feed** (`crates/cog-server/src/lib.rs`): `?since&limit&kind&follow` on both log endpoints; SSE follow with `id:<seq>` and `Last-Event-ID` catch-up. Verified: `cargo test -p cog-server` green (33 tests).
- **CLI flags + streaming** (`crates/cog-cli/src/lib.rs`): `--since/--limit/--kind/--follow` on `graph log` and `node log`; follow reuses the SSE printer. Verified: `cargo test -p cog-cli` green (55 tests).
- **Docs**: README, spec-cli, spec-server, spec-ops, spec-storage. Verified: full `cargo test` green.
- **Live smoke**: throwaway cogd on `127.0.0.1:7777` — filters, follow backlog+tail, and `Last-Event-ID` (explicit `since` wins) all confirmed on the wire.

## Open / unresolved

- Not committed — working tree only, on `main`. Commit/PR left to the user.
- Deferred by design (recorded as spec-ops non-goals): a `tail`/newest-first read, a cross-graph event feed, SSE auth. See backlog.

## Decisions

- Event feed lives on the `/log` surface, not on `/events` (which stays the `{status,ready}` state view). No ADR: reversible, low surprise given the existing log/seq design.
- Cursor is the owner's own `seq`; `--kind` is a repeatable OR filter (all kinds by default); `since`/`limit` are forward-only. Recorded in spec-ops Constraints.

## Verification status

- Verified: unit + contract tests across all three crates and a live end-to-end smoke of every new param and the follow stream.
- Assumed: no load/soak testing of many concurrent followers; the follow loop re-reads the graph log on every server-wide `Notify` (same wake granularity as `watch`).
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-18-event-feed-log-recall.md` passes.

## Next

- Commit the working tree and open a PR.
- If follower fan-out grows, consider narrowing the `Notify` wake to the affected graph (shared with `watch`).
- Revisit the deferred `tail` read if operators ask for "last N events" without paging from the start.
