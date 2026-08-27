# spec-ops — leases, durable shutdown, live watch

**Status:** ACTIVE
**Last updated:** 2026-08-25

Reliability and observability for running cog as a work queue: claim **leases** so a
dead worker's node is reclaimed, **durable shutdown** so killing `cogd` never loses
data, and a **watch** stream for live status. Domain terms in **bold** are in
[DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: a lease is an expiry on a claim; reclaim is
  a `claimed→open` transition. HOW: adds a lease timestamp and a reclaim mutation.
- [spec-storage.md](spec-storage.md), [spec-server.md](spec-server.md),
  [spec-cli.md](spec-cli.md), [spec-ergonomics.md](spec-ergonomics.md) — the column,
  endpoints, commands, and the `claim-next`/`Notify` this builds on.

## Overview

- **Lease** — a claim carries an expiry. A claimed node not heartbeat before its
  lease expires is automatically **reclaimed** (`claimed→open`), returning to the
  ready set — so a crashed worker never deadlocks a node.
- **Durable shutdown** — `cogd` checkpoints the WAL into the database on a graceful
  signal, and on demand, so a kill never strands committed data in the `-wal`.
- **Watch** — an SSE stream of a graph's state changes for a live view.
- **Event feed** — a filtered, replayable read of an owner's append-only log
  (`log_entries`), served over the same `/log` surface, with an optional live
  `follow` mode that streams new entries as they are appended.

## Behaviors

**Leases.** `nodes` gains `lease_expires_at` (nullable ns). Claiming a node (via
`claim` or `claim_next`) sets it to `now + LEASE_TTL` (a default constant);
release/close/reopen clear it. `heartbeat(actor, node)` extends a claimed node's
lease to `now + LEASE_TTL` (error if the node is not claimed). A claimed node whose
`lease_expires_at < now` is **expired**; `reclaim_expired(graph)` flips every
expired node `claimed→open` and logs a `lease_expired` event. `claim_next` runs the
reclaim first, so a dead worker's node is offered to the next caller. `cog_core::Node`
exposes `lease_expires_at`.

**Durable shutdown.** The store offers `checkpoint()` = `PRAGMA
wal_checkpoint(TRUNCATE)`. `cogd` installs a `SIGTERM`/`SIGINT` handler: it stops
accepting, drains in-flight requests (axum graceful shutdown), checkpoints, then
exits 0. `POST /v1/admin/checkpoint` runs a checkpoint on demand (for safe backups).
This closes the data-loss gap where an abrupt kill left committed rows only in the
`-wal` sidecar.

**Watch.** `GET /v1/graph/{id}/events` is an SSE stream (`text/event-stream`). On
connect it emits the current state (`{status, ready:[…]}`); thereafter, on every
mutation (via the existing `Notify`), it emits the updated state. Keep-alive comments
hold the connection. It is read-only and broadcasts to all subscribers (unlike
`claim-next`, which is exclusive). `cog graph watch <id>` streams and prints each
event until interrupted.

**Event feed.** The append-only log is the durable event record; this feed makes
it recallable and replayable without a new table. `GET /v1/graph/{id}/log` and
`GET /v1/node/{id}/log` gain three optional, composable query params:

- `since=<seq>` — return only entries with `seq > since` (forward-only). Omitted =
  from the beginning.
- `limit=<n>` — return at most `n` entries, oldest first. Omitted = unbounded.
- `kind=<k>` — repeatable; include only entries whose `kind` is in the set (OR).
  Omitted = every kind. `heartbeat` is the noisy kind a caller filters out this way.

The cursor is the owner's own `seq` (per-`(owner_kind, owner_id)`, monotonic — see
spec-storage). The graph log is the complete feed for a graph: every node status
change already appends to both the node log and the graph log, so watching a
graph's log observes all of its nodes' transitions.

**Follow (live replay).** `GET /v1/graph/{id}/log?follow=true` (and the node form)
upgrades the read to an SSE stream (`text/event-stream`). It first emits every
existing entry matching the `since`/`limit`/`kind` filter, each as an SSE event
whose `id:` is the entry `seq`; then, on every mutation (via the existing
`Notify`), it queries entries after the last-sent `seq` and emits them, so a
follower never misses or duplicates an entry. `limit` bounds only the initial
backlog, not the live tail. Keep-alive comments hold the connection.

On reconnect a client resumes with no gap: the SSE `Last-Event-ID` request header,
when present, seeds the starting cursor exactly as `since` would (an explicit
`since` query param, if also given, wins). Because the cursor is the durable
`seq`, catch-up after a dropped connection replays precisely the missed entries.
The feed is read-only and broadcasts to all subscribers. Historical entries are
never mutated, so replay is deterministic.

## Data Model

- `nodes` gains `lease_expires_at INTEGER` (nullable; a `spec-storage` migration).
  `cog_core::Node` gains `lease_expires_at: Option<i64>`.
- No other new stored state. Reclaim and checkpoint operate on existing facts; watch
  derives from base facts on each wake.
- The event feed adds no stored state: `since`/`limit`/`kind` are read filters over
  the existing `log_entries` table, and follow reuses the existing `Notify`.

## Interfaces

- **Store**: `claim`/`claim_next` set a lease; `heartbeat(actor, node)`;
  `reclaim_expired(actor, graph)`; `checkpoint()`; `Node.lease_expires_at`.
- **Server**: `POST /v1/node/heartbeat` `{node}`; `POST /v1/graph/reclaim-stale`
  `{graph}`; `POST /v1/admin/checkpoint`; `GET /v1/graph/{id}/events` (SSE); graceful
  shutdown on signal. `GET /v1/graph/{id}/log` and `GET /v1/node/{id}/log` accept
  `?since=&limit=&kind=` (repeatable) and `?follow=true` (SSE, honors
  `Last-Event-ID`).
- **CLI**: `cog node heartbeat <id>`; `cog graph reclaim-stale <graph>`; `cog admin
  checkpoint`; `cog graph watch <id>`. `cog graph log <id>` and `cog node log <id>`
  accept `--since <seq>`, `--limit <n>`, `--kind <k>` (repeatable), and `--follow`.

## Constraints

- Lease TTL is a constant default (per-claim TTL is a future extension).
- Reclaim only affects **expired** claimed nodes; a live (heartbeat) claim is never
  taken.
- Checkpoint on graceful shutdown and on demand; cog does not otherwise
  auto-checkpoint (WAL autocheckpoint remains SQLite's default).
- Watch is read-only and broadcast; it never claims or mutates.
- The event feed is read-only. `since` is forward-only (`seq > since`); `limit`
  bounds the initial backlog, never the live tail; `kind` is an OR set. The cursor
  is the owner's own `seq`; there is no global cross-graph cursor.
- Non-goals: per-claim TTL; worker identity/ownership on a lease (any actor may
  heartbeat, for now); SSE auth; a `tail`/backward-from-newest read (forward-only
  for now). The separate installation-wide feed is specified by spec-events;
  these owner-local log cursors remain unchanged.

## Revision History

- 2026-08-07 — DRAFT — initial draft. Built autonomously by dogfooding
  `/plan` → `/implement`.
- 2026-08-07 — ACTIVE — implemented across `cog-core` (Node.lease_expires_at),
  `cog-store` (migration 0004, leases/heartbeat/reclaim/checkpoint), `cogd`
  (heartbeat/reclaim-stale/checkpoint/SSE endpoints + graceful shutdown), and `cog`
  (`node heartbeat`, `graph reclaim-stale`, `admin checkpoint`, `graph watch`).
  Verified: lease on claim, watch stream, checkpoint truncation, and durable
  survival of SIGTERM + WAL deletion.
- 2026-08-18 — DRAFT revision — add the **Event feed**: `since`/`limit`/`kind`
  read filters and a `follow` SSE mode on the existing `/log` surface, with
  `Last-Event-ID` catch-up. No new stored state. Turns the append-only log into a
  recallable, replayable event stream (closes the earlier "historical event
  replay" non-goal). Pairs with a spec-storage read-interface revision.
