# spec-render — graph rendering

**Status:** ACTIVE
**Last updated:** 2026-08-09

A read that renders a graph's structure as text in one of three modes: **ascii**
(a readable dependency tree), **mermaid** (a flowchart diagram), and
**frontiers** (parallel waves). Pure formatting over base facts; it stores
nothing. Domain terms in **bold** are defined in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: it renders a graph's nodes, edges, and
  node statuses. HOW: a pure function over those base facts, marking the omega
  node.
- [spec-server.md](spec-server.md) / [spec-cli.md](spec-cli.md) — WHY: exposed as
  a read endpoint and a client command. HOW: the endpoint gathers the base facts
  and calls the render function; the command prints the result.

## Overview

Rendering turns a graph's structure into human- or tool-readable text. It is a
pure function of the graph's non-tombstoned **nodes**, its **edges**, and its
**omega** id — no new state, no SQL derivation (it is formatting, not derivation).
Every mode identifies the graph by its human-readable **name**, falling back to
the graph id only for an empty legacy name. Three modes:

- **mermaid** — a `graph TD` flowchart enclosed in a subgraph titled with the
  graph name; nodes as `id["name · status"]`, edges as `from --> to`, the omega
  node marked.
- **ascii** — a dependency **tree drawing** oriented top-left to bottom-right:
  roots at the left margin, each node's children indented beneath it with `├─` /
  `└─` / `│` connectors (like `cargo tree`), and the **omega node as the last and
  deepest line**. Because a graph is a DAG, a node reached by more than one parent
  is drawn in full under its *deepest* parent (the one on the longest path from a
  root), with siblings ordered deepest-last so the descent toward omega is always
  the final branch. The node's other, shallower parents show a reference line
  carrying the direction and target frontier — `(↑ f3)` when the full draw is above,
  `(↓ f3)` when it is below — so every edge is represented without redrawing
  subtrees. Each full node is tagged with its **frontier** `(fN)`; omega is
  `(fN, omega)`.
- **frontiers** — a layered view: one row per **frontier** (`frontier N: …`),
  listing the nodes of that wave in id order. It makes the parallelizable frontier
  explicit — each row is what can run once the rows above close. It is a planning
  layering (longest-path depth), not the runtime schedule, since a node is claimable
  the moment its own predecessors close.

A node's **frontier** is the length of its longest dependency chain from a root —
the parallel wave it can first run in. Roots are frontier 0; a node is one past its
deepest predecessor. Node labels are the node id (or name) and status only. Content
is opaque (spec-graph), so it is never read for a label.

## Behaviors

**Rendering.** `render(graph, nodes, edges, mode) -> String` is a pure function in
`cog-core`. The caller passes non-tombstoned nodes/edges. Output is deterministic —
nodes are visited in a fixed order (longest-path depth, then id) — so the same
graph always renders identically. The graph name appears in the ascii/frontiers
header and as the Mermaid subgraph title. The omega node is marked in every mode.
The ascii mode draws a dependency tree: each node under its deepest parent,
siblings ordered by subtree depth so the path to omega descends last (placing
omega at the bottom-right), a node drawn elsewhere shown as a `(↑ fN)` / `(↓ fN)`
reference, and each node tagged with its frontier. The frontiers mode groups nodes
by frontier, one wave per row.

**Endpoint.** `GET /v1/graph/{id}/render?mode=ascii|mermaid|frontiers` (default
`ascii`) gathers the base facts and returns `{"mode": "...", "text": "..."}`. A
missing graph is `not_found` (404). An unrecognized mode is `bad_request` (400).

**Command.** `cog graph render <id> [--mermaid] [--frontiers]` calls the endpoint
and prints the `text` field **raw** — this is the one command whose stdout is not
JSON, so the diagram can be piped to a file or pasted into a mermaid viewer.
`--frontiers` takes precedence over `--mermaid`. Errors still follow the standard
envelope on stderr.

## Data Model

None. Render stores nothing; it is a pure function over base facts owned by
`cog-store`. The function lives in `cog-core` so it is unit-testable without a
database or HTTP.

## Interfaces

- **Core**: `cog_core::render::render(graph, nodes, edges, mode)` with `Mode::{Ascii,
  Mermaid, Frontiers}`.
- **Server**: `GET /v1/graph/{id}/render?mode=ascii|mermaid|frontiers`.
- **CLI**: `cog graph render <id> [--mermaid] [--frontiers]` — prints raw text.

## Constraints

- Pure and stateless; deterministic output for a given graph.
- Tombstoned nodes and their edges are excluded.
- Content is never read (opacity preserved); labels use graph/node names and
  status, with id fallback for an empty name.
- The ascii tree is a DAG projection: a shared node is drawn once and
  back-referenced, not redrawn per parent.
- Non-goals: a full node-link 2D layout with routed/crossing edges (the tree
  projection is deliberate); content-derived labels or titles; styling, colors, or
  themes; live/animated views.

## Revision History

- 2026-08-06 — DRAFT — initial draft. Built autonomously by dogfooding
  `/plan` → `/implement`.
- 2026-08-06 — ACTIVE — implemented in `cog-core` (render module), `cogd`
  (`GET /v1/graph/{id}/render`), and `cog` (`graph render [--mermaid]`). Verified
  live.
- 2026-08-06 — revision — the ascii mode is now a dependency-tree drawing
  (indented `├─`/`└─`/`│` connectors, `(↑ seen)` back-references) instead of a flat
  topological listing. Server/CLI surfaces unchanged.
- 2026-08-07 — revision — the ascii tree is reoriented top-left to bottom-right:
  each shared node is drawn under its *deepest* parent (not its first) and siblings
  are ordered deepest-last, so the omega node is the last and deepest line.
  Shallower parents show `(↑ seen)` / `(↓ below)` references. Core-only change;
  server/CLI surfaces unchanged.
- 2026-08-07 — revision — added **frontiers**: each node is tagged with its frontier
  `(fN)` in the ascii tree (references became `(↑ fN)` / `(↓ fN)`, replacing the
  `seen`/`below` wording), and a new **frontiers** render mode lists nodes one wave
  per row (`cog graph render --frontiers`, `?mode=frontiers`). Verified live.
- 2026-08-09 — revision — every render mode now identifies the graph by its
  human-readable name: ascii/frontiers include it in the header and Mermaid uses
  it as the enclosing subgraph title. Empty legacy names fall back to graph id.
