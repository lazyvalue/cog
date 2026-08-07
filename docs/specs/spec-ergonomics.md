# spec-ergonomics — node names, claim-next, field extraction, import

**Status:** ACTIVE
**Last updated:** 2026-08-07

Four ergonomics features surfaced by dogfooding the `/plan` → `/implement` loop:
mandatory node **names**, a **claim-next** dispatch primitive, client **field
extraction**, and one-call graph **import**. Domain terms in **bold** are defined
in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: a node gains a mandatory name; claim-next
  is a claim over the ready set. HOW: adds a `name` base fact and a
  select-and-claim operation.
- [spec-storage.md](spec-storage.md), [spec-server.md](spec-server.md),
  [spec-cli.md](spec-cli.md), [spec-render.md](spec-render.md) — the column,
  endpoints, commands, and render labels these features touch.

## Overview

- **Name** — every node carries a mandatory, human-readable `name` (a display
  label). It is a base fact, not interpreted by cog and distinct from opaque
  content; it need not be unique. Render labels use it; `claim-next` returns it.
- **claim-next** — atomically claim one **ready** node of a graph and return it,
  the natural work-dispatch primitive.
- **Field extraction** — a client flag that prints one top-level field of a JSON
  response raw, for shell scripting.
- **Import** — create an entire graph (nodes + edges) in one request.

## Behaviors

**Names.** `nodes` gains a `name TEXT NOT NULL` column; `cog_core::Node` gains
`name: String`. Adding a node requires a name. The omega node is created with the
name `"omega"`. Clone copies each source node's name. Render labels show the name
(id kept for the tree's dedup key and mermaid node id): ascii `name [status]`,
mermaid `id["name · status"]`.

**claim-next.** `claim_next(actor, graph) -> Option<Node>` selects, in one
transaction, a **ready** node of the graph (deterministic: smallest id), claims it
(`open→claimed`), and returns it; `None` when no node is ready. Race-free under the
single writer. Over HTTP: `POST /v1/node/claim-next` body `{graph}` → `200` with
the claimed Node, or `204` when nothing is ready. The client `cog node claim-next
<graph>` prints the Node on `200` (exit 0) and exits **3** with no stdout on `204`,
so `while n=$(cog node claim-next g); do …; done` terminates cleanly.

**Blocking claim-next.** `?wait=<seconds>` (client `--wait <secs>`) turns the call
into a long-poll: if no node is ready, the server waits up to that long for one to
become ready, then claims and returns it; only on the deadline does it return
`204`. The claim stays exclusive (the same CAS), so many blocked workers each get a
distinct node. `cogd` wakes waiters via a `tokio::Notify` signaled after every
mutation, with a short poll interval as a backstop; a waiter never holds the store
lock while awaiting. The client widens its HTTP timeout to cover `wait`. `wait` is
capped server-side.

**Field extraction.** A global client flag `--field <key>` (and `-r`): on a
successful JSON-**object** response, print only that top-level key's value raw
(strings unquoted; objects/arrays as compact JSON). A missing key is an error
(exit 1). Ignored by `graph render` (already raw). Does not change the wire.

**Import.** `import_graph(actor, name, description, omega_content, nodes:
[(name, content)], edges: [(from_name, to_name)])` creates, in one transaction, a
graph and its omega, then every named node (mapping name→id, plus the reserved
name `"omega"` → the omega id), then every edge via the normal cycle-checked
insert. Node names in an import must be unique (else `conflict`); an edge naming an
unknown node is `conflict`. Returns the graph and the name→id map. Over HTTP:
`POST /v1/graph/import` body `{name, description, omega_content?, nodes:[{name,
content}], edges:[{from, to}]}` → `{graph, ids: {name: id}}`. Client: `cog graph
import <inline|@file|->`.

## Data Model

- `nodes` gains `name TEXT NOT NULL` (base fact; a `spec-storage` migration).
  `cog_core::Node` gains `name`.
- No other new state. claim-next and import compose existing base facts.

## Interfaces

- **Store**: `add_node` gains a `name`; `claim_next(actor, graph)`;
  `import_graph(...)`; `get_node`/`list_nodes`/`clone` carry the name.
- **Server**: `POST /v1/node/add` body gains `name`; `POST /v1/node/claim-next`
  (optional `?wait=<secs>`); `POST /v1/graph/import`.
- **CLI**: `cog node add <graph> --name <name> --content <json>`; `cog node
  claim-next <graph> [--wait <secs>]`; `cog graph import <spec>`; global
  `--field <key>`.

## Constraints

- `name` is mandatory and never null; it is a display label, not an identifier —
  nodes are still addressed by id. Not unique except within a single import.
- claim-next is one transaction; the choice of ready node is deterministic.
- Import is all-or-nothing (one transaction).
- Non-goals: addressing nodes by name (still by id); unique-name enforcement across
  a graph; nested field paths in `--field`; renaming after creation (future).

## Revision History

- 2026-08-07 — DRAFT — initial draft. Built autonomously by dogfooding
  `/plan` → `/implement`.
- 2026-08-07 — ACTIVE — implemented across `cog-core` (Node.name, render labels),
  `cog-store` (migration 0003, `claim_next`, `import_graph`), `cogd`, and `cog`.
  Verified end to end: `--field`, one-call import, names in render, and a
  `claim-next` dispatch loop draining a graph in dependency order.
- 2026-08-07 — revision — `claim-next` gains an optional `?wait`/`--wait`
  long-poll (block until a node is ready), backed by a `tokio::Notify` in `cogd`.
