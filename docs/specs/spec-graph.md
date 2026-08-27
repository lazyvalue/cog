# spec-graph — Graph substrate

**Status:** ACTIVE
**Last updated:** 2026-08-09

The foundational domain model: graphs of nodes joined by directional edges, the
execution semantics over them, and the records they keep. Terms in **bold** are
defined in [DOMAIN.md](../../DOMAIN.md) and are not redefined here.

## Overview

A **Graph** is a mutable directed acyclic graph of **Nodes** joined by directional
**Edges**. Every graph owns exactly one auto-constructed **Omega node**; the graph
completes when omega closes.

A node holds a **Status** that inhabits one of three **Status types** —
`open`, `claimed`, `closed`. Execution flows toward omega: a node is **Reachable**
when its predecessors are closed and **Ready** when it is reachable, open, and not
an **Island** (a node with no path to omega). The set of ready nodes is the
parallelizable frontier.

A graph's status and every other computed property are **derived, never stored**
([ADR-0003](../decisions/0003-derived-state-is-never-stored.md)). Primary derived
status is `Open` / `Ready Set Zero` / `Complete`; an orthogonal islands indicator
and an operator **Sealed** lock sit beside it.

Two append-only logs record history: a per-node log and a single graph log — the
graph log is the one deviation timeline
([ADR-0002](../decisions/0002-graph-log-single-deviation-timeline.md)).

This spec defines the logical model and its invariants. SQLite is the durable
owner; its schema, the CLI/JSON binding, prototypes (parameterized templates), and
the server are sibling specs.

## Behaviors

**Name.** Every graph carries a mandatory human-readable `name`, distinct from
its immutable id and operator-facing description. The name is editable, is not
interpreted by cog, and is used for display. Legacy empty names fall back to the
graph id when rendered. Nodes carry the same kind of human-readable label.

**Identity.** A node id is `hash(content | creator | created-ns | nonce)` —
SHA-256, rendered base36 with a short prefix. `content` stands in for beads'
title/description, since cog content is opaque JSON; `creator` is an opaque actor
identifier supplied at creation (its identity model is out of scope here);
`created-ns` is the server creation timestamp in nanoseconds. Length is adaptive
(3–8 chars, chosen so estimated collision probability stays ≤ 25% as the graph
grows); on a uniqueness clash at insert the `nonce` advances, then the length
grows as a fallback. The id is fixed at creation and never recomputed when content
changes. Graph ids use the same scheme over graph creation metadata, not over the
node set. A leading kind tag (`node` / `graph`) is hashed in as well, so the two
id spaces cannot collide on matching surface strings. (The human-facing prefix is
currently empty; see Revision History.)

**Node lifecycle.** A node is created `open`. Legal transitions:
`open→claimed` (claim), `claimed→open` (release), `open→closed` and
`claimed→closed` (close), `closed→open` (reopen). A close names a `closed`
inhabitant (`done`, `failed`, `abandoned`); the inhabitant records the outcome and
does not affect execution — any close, including `failed`, satisfies successors'
predecessor condition.

**Reachability and readiness.** A node is reachable when every node with an edge
into it is closed. It is ready when it is reachable, `open`, and not an island.
Readiness is always re-derived from current state, never latched: a reopen
([reopen](#state-machine)) can make a previously-ready successor un-ready, and a
mutation changes the ready set immediately.

**Islands.** A node with no directed path to omega is an island. Islands are
permitted to exist — they are not rejected at insert — but never become ready and
so never execute until an edge connects them to the omega-reaching component.

**Omega.** Each graph is created with exactly one omega node. It has editable
content, no outgoing edges, and otherwise behaves as a normal node: it becomes
ready when its predecessors close, and closing it makes the graph `Complete`.

**Graph status (derived).**
- Primary, in precedence order: `Complete` if omega is closed; else `Open` if at
  least one node is ready; else `Ready Set Zero` (omega open, every workable node
  claimed).
- Islands indicator, present only when islands exist: `Islands Incomplete` if any
  island is not closed, else `Islands Complete`. Orthogonal to the primary status
  — e.g. `Complete + Islands Incomplete` is valid.
- `Sealed`: an operator lock, orthogonal to both. The derived status keeps
  computing while sealed.

**Mutation.** The structural mutations are: add node, remove node, add edge,
remove edge, edit node content. Rules:
- Adding an edge that would introduce a directed cycle is rejected on write; the
  acyclic invariant is enforced on every write and never repaired after
  ([ADR-0001](../decisions/0001-omega-node-gates-execution.md) relies on it).
- Removing a `claimed` node is blocked until it is released or closed.
- A `Complete` graph is still mutable — reopening omega or adding connected work
  resumes it.
- A `Sealed` graph rejects every mutation until the operator unseals it.

**Records.** Every structural mutation and every status transition appends an
entry to the graph log. Notes about the graph append directly to that log. A
node's own updates — its transitions and notes about that node — append to its
node log. Transitions therefore appear in both, by design
([ADR-0002](../decisions/0002-graph-log-single-deviation-timeline.md)). Logs are
append-only and never edited.

## Data Model

Stored base facts, owned by the graph store (SQLite; schema deferred):

- **Node** — `id`, `content` (opaque JSON cog never interprets), `status`
  (an inhabitant plus its type), `log`.
- **Edge** — `from`, `to`.
- **Graph** — `id`, `name`, `description`, its nodes and edges, the omega node id,
  a `sealed` flag, `log`. A graph may also carry a `prototype` marker (proposed —
  see [spec-prototypes](spec-prototypes.md)).
- **Log entry** (node and graph logs share the shape) — `seq` (monotonic integer
  per log, the authoritative order), `at` (server-assigned wall-clock timestamp),
  `kind` (short event tag), `data` (arbitrary JSON). Ordering is by `seq`, not
  `at`.

Derived on read, never stored: a node's reachability, readiness, and island
membership; a graph's primary status, islands indicator, and its ready set.

Ownership: the server owns the clock and each log's `seq` sequence. A node's
status is a stored base fact; every predicate over it is derived.

## Interfaces

Transport-agnostic logical operations. The CLI and JSON binding are deferred to
`spec-cli`; the operations are the stable contract those bindings expose.

- **Graph**: create, edit (name/description), seal, unseal, get (with derived
  status and ready set), read log.
- **Node**: add, edit content, remove, claim, release, close (with a `closed`
  inhabitant), reopen, get, read log.
- **Edge**: add (rejected on cycle), remove.

Message surface: None (no inter-service messaging at this layer).

## State Machine

Node status — the only stored state machine:

```
        claim              close(done|failed|abandoned)
 open ─────────▶ claimed ───────────────────────▶ closed
   │  ◀───────── release                            │
   │                                                │
   └───────────── close ───────────────────────────┤
                                                    │
   ◀──────────────── reopen ────────────────────────┘
```

`closed` is not terminal — reopen returns a node to `open`. There is no terminal
node status; a graph reaches its terminal condition (`Complete`) when the omega
node is closed, which is itself reversible by reopening omega on an unsealed graph.

Graph status is not a stored machine — it is derived per the rules in Behaviors.

## Constraints

- A graph is acyclic at all times; cycle-creating edges are rejected on write.
- A graph has exactly one omega node, present from creation, with no outgoing
  edges.
- Node and graph ids are immutable once created.
- Logs are append-only; entries are never edited or deleted.
- Readiness, reachability, island membership, and graph status are always derived
  from current base facts and never persisted ([ADR-0003](../decisions/0003-derived-state-is-never-stored.md)).
- A `claimed` node cannot be removed; a `Sealed` graph cannot be mutated.
- Node `content` is opaque to cog; cog never reads or interprets it.

Non-goals (sibling specs): prototypes and parameterization; the CLI surface and
JSON shapes; the server; the physical SQLite schema; typed edges; cyclic graphs;
operator- or prototype-defined custom statuses.

## Revision History

- 2026-08-06 — DRAFT — initial draft. Records ADR-0001 (omega gates execution),
  ADR-0002 (single deviation timeline), ADR-0003 (derived state never stored).
- 2026-08-06 — ACTIVE — implemented in `cog-core` (types + id derivation) and
  `cog-store` (schema, mutations, derivation views). Deviations from the initial
  draft: node/graph ids are domain-separated by a leading kind tag; the
  human-facing id prefix is empty for now (deferred).
- 2026-08-09 — ACTIVE — clarified that `name` is the graph's human-readable
  display label, symmetric with a node name; renderers expose it and fall back to
  the id only for empty legacy values.
