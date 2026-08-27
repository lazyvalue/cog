# Backlog

Open, deferred, and flagged work. The *future*. See `docs/worklog/` for the past
and `docs/decisions/` for the why.

Status legend: `IN-FLIGHT` · `READY` · `DEFERRED` · `NEEDS-DECISION`

## Done

- **Graph substrate** — `spec-graph` + `spec-storage` ACTIVE, implemented in
  `cog-core` + `cog-store`.
- **Client/server** — `spec-server` + `spec-cli` ACTIVE, implemented as `cogd`
  (`cog-server`) and `cog` (`cog-cli`); discovery reads added to `cog-store`.
  Verified end to end.
- **Prototypes** — `spec-prototypes` ACTIVE, implemented (marker + clone across
  all crates). Built by dogfooding `/plan` → `/implement` over a cog task graph;
  clone verified end to end.
- **Render** — `spec-render` ACTIVE, implemented (`cog graph render [--mermaid]`,
  ascii is a dependency-tree drawing). Built autonomously via `/plan` →
  `/implement`; verified live.
- **Ergonomics** — `spec-ergonomics` ACTIVE: mandatory node **names** (shown in
  render), **`claim-next`** dispatch primitive (with **`--wait`** long-poll),
  **`--field`** extraction, one-call **import**. The four dogfooding gaps, closed;
  `claim-next --wait` makes cog a real work queue. Verified end to end.
- **Ops** — `spec-ops` ACTIVE: **leases** (heartbeat + reclaim of dead workers),
  **durable shutdown** (SIGTERM checkpoint + `admin checkpoint`), **`graph watch`**
  (SSE). Verified end to end, including surviving SIGTERM + WAL deletion.
- **Event feed** — `spec-ops` revision (2026-08-18): `graph log`/`node log` gain
  `--since`/`--limit`/`--kind` recall filters and a `--follow` SSE mode over the
  append-only log, each event tagged with its `seq` and resumable via
  `Last-Event-ID`. `watch` stays the `{status,ready}` state view; the log is now
  the replayable event stream. Verified end to end (see worklog 2026-08-18).
- **Node I/O** — `spec-io` ACTIVE: **output** on `close --output`, **`node inputs`**
  (predecessors' outputs), opt-in **`claim-next --with-inputs`** bundle. The
  communication half — results flow along the edges. Verified end to end.
- **Notes** — `spec-notes` ACTIVE: operator-authored **notes** on a graph or node
  (`graph|node add-note --topic --data`), with owner-local reads and a cross-node
  graph read (`graph read-node-notes`). A note is a `kind="note"` log entry with a
  **topic**; `.cog.config` may constrain new writes to an authoritative allowlist,
  while historical topics remain readable. **Actor** is a first-class log
  column. Subsumes the deviation view and log filtering. Verified end to end.
- **Agent Mail** — `spec-agent-mail` ACTIVE: durable installation-wide Mail with
  append-only entries, explicit sender and addressed participants, fetch-only
  Bulletins, references to every durable Cog object, leased address presence,
  and an embedded broker for Codex App Server and Claude streaming CLI sessions.
  Addressed delivery is lazy, address-wide, durably coalesced, completion-gated,
  resumable, and at least once; Bulletins are never pushed.
  Verified across core, migration/store, HTTP, CLI, and deterministic broker/
  provider protocol tests.
- **Hierarchical Topics and Chats** — `spec-topics` ACTIVE: immutable,
  never-reused `topic/path::leaf-key` bindings address Graphs, Bulletins, and
  Chats; recursive Topic discovery is paginated and one object may have
  multiple addresses. Chats add member-only sending, durable per-membership
  cursors, explicit history replay, and event-ordered broker
  delivery merged with direct Mail. Verified across core, migration/store, HTTP,
  CLI, and broker tests.
- **Installation Event Feed** — `spec-events` ACTIVE: migration 0010 adds one
  durable global mutation cursor; `GET /v1/events` and `cog events` provide
  filtered recall plus resumable SSE with Home, Topic, Graph, Bulletin, Chat,
  and Agent invalidation metadata.

## Open

- **Event feed tail / auth** — `DEFERRED` — a newest-first `--tail N` owner-log
  read and SSE auth. Cross-object/global recall is now the Installation Event
  Feed in `spec-events`; owner logs remain independently scoped.
- **Address nodes by name** — `DEFERRED` — `cog node claim <name> --graph <g>`;
  needs graph-scoped name resolution (names are mandatory now but non-unique).
- **id human-facing prefix** — `DEFERRED` — currently empty; decide a scheme.
- **Multi-process concurrency test** — `DEFERRED` — current test uses threads +
  separate connections, not separate OS processes.
- **Node removal may become disallowed** — `DEFERRED` — long term we may forbid
  removing a node and instead only add / edit / remove edges. For now removal is
  allowed, and blocked while a node is claimed. Revisit when the mutation surface
  is specced.
- **`cog status` / ping** — `DEFERRED` — a client command to check the server is up
  (currently scripts curl `/v1/health`).
- **Per-claim lease TTL** — `DEFERRED` — lease TTL is a 60s constant (`spec-ops`);
  allow a per-claim override.
- **SSE `graph watch` hardening** — `DEFERRED` — no auth (loopback only); a
  `Lagged` resync path and a TUI would help.
- **Topic-addressable object kinds** — `DEFERRED` — V1 Topic Bindings target only
  Graphs, Bulletins, and Chats. Extend the compatible-kind registry only
  when another durable object has a concrete hierarchical-discovery use case.
- **Chat topic filters** — `DEFERRED` — a Chat is one explicit membership unit.
  Pattern memberships, derived-prefix broadcast,
  and content filters remain out of scope.

## Notes

- The two `/spec` design reviewers (adversarial + architecture) are wired into the
  skill, but only **`spec-prototypes`** was actually run through both. Every other
  spec (graph, storage, server, cli, render, ergonomics, ops, io) had inline
  self-review only — re-review before hardening.
- cog is self-hosting: build the next feature by `/plan`→`/implement` over a cog
  graph (see the 2026-08-07 worklog). Repository agents use the existing
  operator-owned `cogd` and never manage its lifecycle.
- `main` is the only branch. Twelve specs are ACTIVE.
