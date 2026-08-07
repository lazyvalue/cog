# spec-notes — operator notes with topics

**Status:** ACTIVE
**Last updated:** 2026-08-07

An operator-authored channel over the append-only log: a **note** is a log entry a
person attaches to a node, tagged with a **topic**, carrying opaque JSON. Notes are
read back filtered by topic and grouped by node. This subsumes a deviation view and
log filtering — the operator picks the topics. Cog never interprets a note. Domain
terms in **bold** are in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: a note is a log entry, and the per-owner
  append-only log with `seq`, `at`, `kind`, and `data` is already the substrate.
  HOW: adds `actor` and `topic` columns to that log and a note-only read.
- [spec-ergonomics.md](spec-ergonomics.md) — WHY: `--field` and JSON-on-stdin
  conventions carry over to `--data`. HOW: no change; notes reuse them.

## Overview

A **note** is an operator-authored **log entry** on a node: `kind="note"`, a
required **topic**, and required opaque JSON data. It is written by the same actor
machinery as any mutation and lands in the node's append-only log alongside the
system-generated entries. What sets a note apart is that a person authored it and
chose its topic — so the read must answer *who* wrote it.

**Actor promotion.** Today every log append buries the **actor** inside `data` as
`{"actor": …}`. A note's `data` is the operator's opaque payload, so the actor
cannot live there. This spec promotes actor to a first-class `actor` column on
`log_entries`, populated for *every* entry (system and note alike) and surfaced on
`LogEntry`. System appends stop stashing actor in `data`; the payload `data` now
carries only event-specific fields. This is a deliberate contract change to the log
`data` shape, made once here.

Notes are read two ways: **`read-notes`** on a single node, and **`read-notes`** on
a graph, which returns every node's notes grouped by node. Both accept an optional
topic filter. The pre-existing `log` reads are unchanged — they show the full stream
(system entries plus notes); the note reads are the filtered, note-only view.

## Behaviors

**Add.** `add_note(actor, node, topic, data)` appends a `kind="note"` log entry to
the node's log with the given `topic` and opaque JSON `data`. Allowed on any live
node in any status (open, claimed, or closed) — annotating a closed node is the
post-hoc deviation-record case. Rejected when the node is tombstoned or absent, and
**rejected when the graph is sealed** (a note is a mutation like any other; the seal
admits no exception).

**Topic.** A free-form label, opaque to cog. A pure `cog-core` validator gates it:
non-empty after trimming, at most 64 characters, no newline. It is stored verbatim
(untrimmed otherwise). Cog never interprets it beyond this validation. The validator
is the single gate — the CLI pre-check and the store write both call it.

**Read one node.** `node_notes(node, topic: Option)` returns that node's notes
ordered by `seq`, optionally filtered to a single topic. Returns the notes of a
tombstoned node too — its log is retained. An empty topic string is treated as no
filter (topics are never empty).

**Read a graph.** `graph_notes(graph, topic: Option)` returns the notes of every
non-tombstoned node in the graph, **grouped by node**. It joins `log_entries` to
`nodes` on `owner_id = nodes.id`, filtering `owner_kind='node'`, `kind='note'`,
`nodes.graph_id`, and `tombstoned=0`. Groups are ordered by node creation order;
notes within a group by `seq`. A node with no matching note is omitted. An optional
topic (empty = absent) filters every group.

**Log reads unchanged.** A note is a log entry, so it also appears in `node log` /
`graph log`, now carrying `actor` and (for notes) `topic`. `topic` is omitted from
the JSON when null (`skip_serializing_if`), so system entries keep their prior shape
apart from the intended `actor` promotion.

## Data Model

- `log_entries` gains two columns (one `spec-storage` migration): `actor TEXT NOT
  NULL DEFAULT ''` (backfilled from the existing `data.actor`) and `topic TEXT`
  (nullable). System entries leave `topic` `NULL`; a note sets it. No new table.
- `cog_core::LogEntry` becomes `{ seq, at, actor, kind, topic: Option<String>,
  data }`, with `topic` skipped when serializing `None`.
- Every `append_log` caller passes `actor` as a distinct argument, not inside
  `data`; `data` now holds only event-specific fields.
- Writes are **node-owned only** — this feature adds no graph-owned notes, though
  the log substrate (`owner_kind`) would permit them.

## Interfaces

- **Core**: `validate_topic(&str) -> Result<()>` — the single topic gate.
- **Store**: `append_log(tx, owner_kind, owner_id, at, actor, kind, topic:
  Option<&str>, data)` (extended signature; existing callers pass `None` topic);
  `add_note(actor, node, topic, data) -> LogEntry` composing `graph_of_node` →
  `ensure_not_sealed` → node-live check → `append_log(kind="note", …)`;
  `node_notes(node, topic) -> Vec<LogEntry>`; `graph_notes(graph, topic) ->
  Vec<NoteGroup>` where a `NoteGroup` is `{ node: HashId, name: String, notes:
  Vec<LogEntry> }`. `LogEntry.actor` / `.topic` flow through the existing `node_log`
  / `graph_log` reads.
- **Server**:
  - `POST /v1/node/add-note` — body `{ node, topic, data }` → the appended entry.
  - `GET /v1/node/{id}/notes?topic=<t>` → `[LogEntry]`.
  - `GET /v1/graph/{id}/notes?topic=<t>` → `[{ node, name, notes: [LogEntry] }]`.
- **CLI**:
  - `cog node add-note <id> --topic <t> --data <json>` (data via arg or stdin).
  - `cog node read-notes <id> [--topic <t>]`.
  - `cog graph read-notes <g> [--topic <t>]`.

## Constraints

- Topic and data are both **required** on write; `--data '{}'` is the empty-payload
  marker. Data is opaque JSON; cog never reads or validates it.
- A note is immutable and append-only — no edit, no delete (the log is append-only).
- Notes respect the **seal** — no exception.
- The verbs are `add-note` / `read-notes`, not `note` / `notes`, so the write and
  read are not one keystroke apart.
- Non-goals: graph-owned notes; typed/validated topics or data; editing or deleting
  a note; notifying on a note (the log/`watch` stream is a separate concern);
  cross-graph note queries.

## Revision History

- 2026-08-07 — DRAFT — initial draft from the `/spec` interview. Term chosen: a
  **note** (not "update"). Topic is a nullable column on `log_entries`; the note
  read is note-only and grouped by node; notes respect the seal.
- 2026-08-07 — DRAFT — revised after the two design reviews. Promoted `actor` to a
  first-class log column (was buried in `data`) so a note answers *who*; extended
  `append_log` instead of a parallel insert; lifted topic validation into
  `cog-core`; specified the `graph_notes` join, tombstoned-node reads, empty-topic
  handling, and `skip_serializing_if` on `topic`. Seal ruling unchanged (notes
  respect the seal).
- 2026-08-07 — ACTIVE — implemented across `cog-core` (LogEntry actor+topic,
  NoteGroup, validate_topic), `cog-store` (migration 0006, extended append_log +
  all callers, add_note/node_notes/graph_notes), `cogd` (add-note + notes routes),
  and `cog` (add-note / read-notes). Built by dogfooding `/plan` → `/implement`
  over graph `nk1`. Verified end to end against a live cogd: add-note returns the
  authored entry (actor, kind=note, topic, data); node/graph read-notes and the
  topic filter; empty and >64-char topics rejected; seal rejects add-note; system
  log entries now carry actor top-level and omit topic. Workspace: 157 tests, 0
  warnings.
