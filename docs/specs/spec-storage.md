# spec-storage — SQLite persistence

**Status:** ACTIVE
**Last updated:** 2026-08-25

The durable owner of the graph substrate: the SQLite schema that persists base
facts, the transactional mutations that change them, and the SQL views that derive
everything else. Terms in **bold** are defined in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: it defines the entities, typed statuses,
  logs, execution rules, and derivation this layer stores and computes. HOW: this
  spec maps that logical model to SQLite tables and realizes its derivation as SQL
  views.

## Overview

`cog-store` is a crate over `cog-core` that binds the graph substrate to a single
SQLite database. `cog-core` holds the domain types and id hashing; `cog-store`
holds the schema, the transactional mutations, and all derivation
([ADR-0004](../decisions/0004-derivation-lives-in-sql.md)).

The database stores only **base facts** — `graphs`, `nodes`, `edges`, a `statuses`
lookup, and a unified `log_entries` table. Every derived property — a node's
readiness, the **ready** set, **graph status**, the **island** set — is a SQL
**view** whose body is a recursive CTE over those tables; nothing derived is
stored ([ADR-0003](../decisions/0003-derived-state-is-never-stored.md),
[ADR-0005](../decisions/0005-derivation-as-sql-views.md)).

## Behaviors

**Base facts vs. derivation.** The store persists base facts and computes
derivation live through views. A read of readiness or status runs the view's
recursive CTE; there is no cached column to refresh or repair.

**Transactional mutations.** Each mutation is one transaction that writes the
base-fact change **and** appends its `log_entries` row(s), so a change and its
record commit together or not at all. A structural mutation also appends the
graph-log entry; a status transition appends to both the node log and the graph
log, per spec-graph.

**Sequence allocation.** A log entry's `seq` is `max(seq)+1` for its owner,
computed inside the write transaction. SQLite's single writer makes this
race-free. `seq` is the authoritative order; `at` is informational.

**Claims are compare-and-swap.** Claim/close/release/reopen are conditional
updates that assert the expected status. Claim is
`UPDATE nodes SET status='claimed' WHERE id=? AND status IN (open-type statuses) AND tombstoned=0`;
zero rows affected means another agent won, and the caller fails cleanly. This is
how concurrent agents never double-claim.

**Cycle rejection.** Adding an edge `from→to` is rejected inside the insert
transaction if `to` can already reach `from` (a recursive-CTE reachability probe
over non-tombstoned edges). The acyclic invariant is enforced on write, never
repaired.

**Tombstoning.** Removing a node or edge sets `tombstoned=1`; the row and, for a
node, its log are retained. All derivation excludes tombstoned rows and their
edges. A `claimed` node cannot be tombstoned (blocked until released or closed).

**Concurrency.** WAL mode with `busy_timeout` set, so a blocked writer waits
rather than erroring. One writer at a time; cross-process (CLI) concurrency is
handled by SQLite file locking. In-process write serialization for a future server
is out of scope.

**Migrations.** The schema is versioned by `PRAGMA user_version` and migrated
forward, in a transaction, when the store opens. Forward-only; no down-migrations.

**Installation journal.** Migration 0010 adds `installation_events`. Every
logged mutation, Mail Entry, and Topic Binding change appends immutable global
invalidation metadata in the same transaction. Its autoincrement `event_id` is
independent of owner-local log `seq` and communication delivery cursors.

## Data Model

SQLite is the durable owner. The server owns the clock and each log's `seq`.
Encodings: JSON → `TEXT`; timestamps → `INTEGER` unix nanoseconds; booleans →
`INTEGER` `0/1`; ids → `TEXT`.

**Base-fact tables**

- `graphs(id PK, name, description, omega_node_id, sealed, created_at)` — `sealed`
  is a base fact (operator lock), not derived. Gains a `prototype` boolean and a
  `clone` mutation (proposed — see [spec-prototypes](spec-prototypes.md)).
- `nodes(id PK, graph_id → graphs, content, status → statuses, tombstoned,
  created_at)` — `content` is opaque JSON, `TEXT` with `CHECK(json_valid(content))`.
- `edges(graph_id → graphs, from_id, to_id, tombstoned, PRIMARY KEY(graph_id,
  from_id, to_id))` — index on `(to_id)` for predecessor lookups.
- `statuses(name PK, type)` — the fixed inhabitant→type map, seeded:
  `open→open`, `claimed→claimed`, `done→closed`, `failed→closed`,
  `abandoned→closed`. `nodes.status` references it; readiness joins to read the
  type. One source of truth for the mapping.
- `log_entries(owner_kind, owner_id, seq, at, kind, data, PRIMARY KEY(owner_kind,
  owner_id, seq))` — one table for node and graph logs; `owner_kind ∈
  {'node','graph'}`, `owner_id` the entity id, `data` opaque JSON `TEXT`.
  Append-only. Integrity of the polymorphic owner is enforced in the store, not by
  a foreign key.
- `installation_events(event_id PK, at, actor, kind, entity_kind, entity_id,
  graph_id?, address_id?, topic_addresses, data)` — append-only global mutation
  journal; JSON Topic Address arrays and data are checked with `json_valid`.

**Derivation views** (recursive CTEs over the base tables, tombstoned rows
excluded; each is global and filtered by `graph_id` by the caller):

- readiness / ready set — a node is ready when it is not tombstoned, its status is
  an `open`-type status, every non-tombstoned node pointing to it is `closed`-type,
  and it has a directed path to its graph's `omega_node_id`.
- islands — nodes with no directed path to omega.
- graph status — `Complete` if the omega node is `closed`-type; else `Open` if a
  ready node exists; else `Ready Set Zero`. The islands indicator
  (`Islands Incomplete`/`Islands Complete`) is derived alongside. `Sealed` is read
  from the base `sealed` flag, orthogonal.

## Interfaces

The `cog-store` API (Rust, synchronous), transport-agnostic. The CLI and server
bind to it later.

- **Lifecycle**: open (path configurable; default a single `cog.db`), which runs
  pending migrations.
- **Mutations** (each one transaction, with its log append): create graph (with
  its omega node), edit graph name/description, seal, unseal; add node, edit
  content, tombstone node; add edge (cycle-checked), tombstone edge; claim,
  release, close (with a `closed` inhabitant), reopen.
- **Base reads**: get graph, get node, list edges, read a node or graph log,
  `list_graphs` (all graphs), and `list_nodes` (a graph's nodes, tombstoned
  excluded by default) — the discovery reads so ids are not lost. A log read takes
  optional filters — `since` (return `seq > since`, forward-only), `limit` (at most
  N, oldest first), and a `kind` set (include only these kinds; empty = all) —
  used by the spec-ops event feed for recall and replay.
- **Derived reads** (from the views): node readiness, the ready set, graph status
  and islands indicator, the island set.

Message surface: None.

## State Machine

Node status is the only stored state; its transitions are the compare-and-swap
updates above and follow the machine in spec-graph — this spec does not restate
it. Graph status is a view, not stored state.

## Constraints

- Only base facts are stored; all derivation is views, computed live
  (ADR-0003, ADR-0005).
- Every mutation and its log append are one atomic transaction.
- `seq` is monotonic per `(owner_kind, owner_id)`, assigned `max+1` in the write
  transaction; `log_entries` is append-only, never updated or deleted.
- Acyclicity is checked on edge insert and never repaired after.
- Tombstoned rows are excluded from every view; a `claimed` node cannot be
  tombstoned.
- WAL mode, `busy_timeout` set, one writer at a time.
- Schema is migrated forward-only, tracked by `PRAGMA user_version`.
- Non-goals (other specs): CLI commands and JSON shapes; the server and in-process
  connection pooling; the DB file location policy; prototypes; typed edges; any
  cached/stored derivation.

## Revision History

- 2026-08-06 — DRAFT — initial draft. Records ADR-0004 (derivation lives in SQL)
  and ADR-0005 (derivation as views, not a cache); builds on ADR-0003.
- 2026-08-06 — ACTIVE — implemented in `cog-store`. Deviations from the initial
  draft: migrations are hand-rolled on `PRAGMA user_version` (not
  `rusqlite_migration`); write transactions use `BEGIN IMMEDIATE` so a contended
  writer waits on `busy_timeout` rather than erroring; the `statuses` table is
  seeded from `cog_core::Status::ALL`, keeping the enum as the single source of
  the status→type map.
- 2026-08-06 — revision — add two discovery reads (`list_graphs`, `list_nodes`)
  to the interface, `DRAFT` pending implementation, needed by `spec-server`.
- 2026-08-18 — revision — log reads gain optional `since`/`limit`/`kind` filters
  (forward-only, oldest-first) over the existing `log_entries` table, backing the
  spec-ops event feed. No schema change.
- 2026-08-25 — ACTIVE — migration 0010 and filtered installation event page read
  implement the durable cursor specified by spec-events.
