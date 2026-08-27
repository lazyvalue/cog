# spec-notes — operator notes with topics

**Status:** ACTIVE
**Last updated:** 2026-08-09

An operator-authored channel over the append-only log: a **note** is a log entry a
person attaches to a graph or node, tagged with a **topic**, carrying opaque JSON.
Notes are read back from their owner, filtered by topic; a separate graph read
aggregates notes owned by its nodes. This subsumes a deviation view and log
filtering. Operators choose topics from the installation's configured set when
one exists; cog otherwise leaves them unrestricted. Cog never interprets a
note's data. Domain terms in **bold** are in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: a note is a log entry, and the per-owner
  append-only log with `seq`, `at`, `kind`, and `data` is already the substrate.
  HOW: uses its graph/node owner distinction and adds note-only reads.
- [spec-ergonomics.md](spec-ergonomics.md) — WHY: `--field` and JSON-on-stdin
  conventions carry over to `--data`. HOW: no change; notes reuse them.

## Overview

A **note** is an operator-authored **log entry** on a graph or node:
`kind="note"`, a required **topic**, and required opaque JSON data. It is written
by the same actor machinery as any mutation and lands in its owner's append-only
log alongside system-generated entries. What sets a note apart is that a person
authored it and chose its topic — so the read must answer *who* wrote it.

**Actor promotion.** Every log entry carries its **actor** in a first-class
`actor` column rather than embedding it in `data`. The payload remains fully
operator-owned for notes and event-specific for system entries.

Notes are read owner-locally with **`read-notes`** on either a graph or node. A
graph also offers **`read-node-notes`**, which returns every live node's notes
grouped by node. All reads accept an optional topic filter. The pre-existing
`log` reads are unchanged — they show the owner's full stream (system entries
plus notes); note reads are the filtered, note-only view.

## Behaviors

**Add to a node.** `add_note(actor, node, topic, data)` appends a `kind="note"`
entry to the node's log. Allowed on any live node in any status (open, claimed,
or closed) — annotating a closed node is the post-hoc deviation-record case.
Rejected when the node is tombstoned or absent.

**Add to a graph.** `add_graph_note(actor, graph, topic, data)` appends the same
entry shape directly to the graph's log with `owner_kind='graph'`. Allowed on
open or complete graphs and on prototypes. Rejected when the graph is absent.
Graph notes are historical annotations and are not copied by clone or import.

**Seal.** Both writes are **rejected when the graph is sealed**. A note is a
mutation like any other; the seal admits no exception.

**Topic.** A label selected by the operator and stored verbatim. A pure
`cog-core` validator always requires it to be non-empty after trimming, at most
64 characters, and free of newlines. When the nearest `.cog.config` contains a
`notes.valid-topics` setting, `cogd` additionally requires an exact,
case-sensitive match with one of those values for both graph- and node-owned
note writes. The configured values must themselves pass the base validator;
invalid or duplicate values make server startup fail. Cog never interprets the
meaning of a valid topic.

The `notes` block is optional. Its absence preserves the original unrestricted
behavior. A present `valid-topics` node with no values intentionally permits no
note writes. Configuration is loaded once at `cogd` startup; changing the file
requires a restart. The policy affects new writes only: existing log history,
owner-local reads, grouped reads, and topic filters are never revalidated.

**Read one owner.** `node_notes(node, topic: Option)` returns that node's notes
ordered by `seq`, optionally filtered to one topic. It returns the notes of a
tombstoned node too — its log is retained. `graph_notes(graph, topic: Option)`
returns notes owned directly by that graph under the same ordering and filtering
rules. An empty topic string is treated as no filter (topics are never empty).

**Read a graph's node notes.** `graph_node_notes(graph, topic: Option)` returns
the notes of every non-tombstoned node in the graph, **grouped by node**. It
joins `log_entries` to `nodes` on `owner_id = nodes.id`, filtering
`owner_kind='node'`, `kind='note'`, `nodes.graph_id`, and `tombstoned=0`. Groups
are ordered by node creation order; notes within a group by `seq`. A node with no
matching note is omitted. An optional topic (empty = absent) filters every group.

**Log reads unchanged.** A note is a log entry, so it also appears in its
owner's `log` read, carrying `actor` and `topic`. `topic` is omitted from the JSON
when null (`skip_serializing_if`), so system entries retain their normal shape.

## Data Model

- `log_entries` has `owner_kind`, `owner_id`, `actor`, and nullable `topic`.
  System entries leave `topic` `NULL`; a note sets it. No new table or migration
  is required for graph notes.
- `cog_core::LogEntry` is `{ seq, at, actor, kind, topic: Option<String>, data }`,
  with `topic` skipped when serializing `None`.
- Every `append_log` caller passes actor separately from event-specific `data`.
- Writes are graph- or node-owned, selected by the operation; ownership is fixed
  when appended.
- `Store` carries an optional configured topic allowlist. Its unconfigured
  constructors remain unrestricted; `cogd` opens it with the allowlist loaded
  from `.cog.config` so every HTTP client receives the same enforcement.

## Interfaces

- **Core**: `validate_topic(&str) -> Result<()>` validates the base shape;
  configured store writes also require allowlist membership.
- **Store**: `append_log(tx, owner_kind, owner_id, at, actor, kind, topic,
  data)`; `add_note(actor, node, topic, data) -> LogEntry` composing
  `graph_of_node` → `ensure_not_sealed` → node-live check → `append_log`;
  `add_graph_note(actor, graph, topic, data) -> LogEntry` composing
  `validate_topic` → `ensure_not_sealed` → `append_log(owner_kind="graph")`;
  owner-local `node_notes` / `graph_notes` return `Vec<LogEntry>`;
  `graph_node_notes(graph, topic) -> Vec<NoteGroup>`, where a `NoteGroup` is
  `{ node: HashId, name: String, notes: Vec<LogEntry> }`;
  `valid_note_topics() -> Option<Vec<String>>` exposes the effective sorted
  policy without permitting mutation.
- **Server**:
  - `POST /v1/node/add-note` — body `{ node, topic, data }` → appended entry.
  - `POST /v1/graph/add-note` — body `{ graph, topic, data }` → appended entry.
  - `GET /v1/node/{id}/notes?topic=<t>` → owner-local `[LogEntry]`.
  - `GET /v1/graph/{id}/notes?topic=<t>` → owner-local `[LogEntry]`.
  - `GET /v1/graph/{id}/node-notes?topic=<t>` →
    `[{ node, name, notes: [LogEntry] }]`.
  - `GET /v1/config/valid-topics` →
    `{ restricted: bool, valid_topics: [string] }`.
- **CLI**:
  - `cog node add-note <id> --topic <t> --data <json>`.
  - `cog node read-notes <id> [--topic <t>]`.
  - `cog graph add-note <g> --topic <t> --data <json>`.
  - `cog graph read-notes <g> [--topic <t>]`.
  - `cog graph read-node-notes <g> [--topic <t>]`.
  - `cog config valid-topics`.

## Constraints

- Topic and data are both **required** on write; `--data '{}'` is the
  empty-payload marker. Data is opaque JSON; cog never reads or validates it.
- A note is immutable and append-only — no edit, delete, or move.
- Notes respect the **seal** — no exception.
- The verbs are `add-note` / `read-notes`, not `note` / `notes`, so the write and
  read are not one keystroke apart.
- Non-goals: typed note data; cloning or importing note history;
  notifying on a note (the log/`watch` stream is a separate concern);
  cross-graph note queries.

## Revision History

- 2026-08-07 — DRAFT — initial draft from the `/spec` interview. Term chosen: a
  **note** (not "update"). Topic is a nullable column on `log_entries`; the note
  read is note-only and grouped by node; notes respect the seal.
- 2026-08-07 — DRAFT — promoted `actor` to a first-class log column; extended
  `append_log`; lifted topic validation into `cog-core`; specified grouped reads,
  tombstoned-node reads, empty-topic handling, and serialization.
- 2026-08-07 — ACTIVE — implemented node-owned notes across core, store, server,
  and CLI. Verified end to end; workspace had 157 tests and 0 warnings.
- 2026-08-09 — ACTIVE — added graph-owned notes using the existing graph log.
  `graph read-notes` now means the graph owner's notes, symmetric with the node
  command; the former grouped cross-node read moved to `graph read-node-notes`.
  No schema migration was required because `owner_kind='graph'` was already part
  of the log key. Workspace: 165 tests, 0 warnings.
- 2026-08-12 — ACTIVE — added an optional, server-authoritative topic allowlist
  from `.cog.config`. It constrains new graph and node note writes without
  rewriting or revalidating existing history.
- 2026-08-12 — ACTIVE — exposed the running server's effective policy through a
  read-only endpoint and CLI command.
