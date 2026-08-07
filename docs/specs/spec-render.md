# spec-render — graph rendering

**Status:** ACTIVE
**Last updated:** 2026-08-06

A read that renders a graph's structure as text in one of two modes: **ascii** (a
readable dependency listing) and **mermaid** (a flowchart diagram). Pure
formatting over base facts; it stores nothing. Domain terms in **bold** are
defined in [DOMAIN.md](../../DOMAIN.md).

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
Two modes:

- **mermaid** — a `graph TD` flowchart; nodes as `id["id · status"]`, edges as
  `from --> to`, the omega node marked.
- **ascii** — nodes in a deterministic topological order, one per line, each
  showing its id, status, and successors; the omega node marked.

Node labels are the node id and its status only. Content is opaque (spec-graph),
so it is never read for a label.

## Behaviors

**Rendering.** `render(graph, nodes, edges, mode) -> String` is a pure function in
`cog-core`. It excludes tombstoned nodes and their edges. Ordering is
deterministic — topological by dependency, ties broken by id — so the same graph
always renders identically. The omega node is marked in both modes.

**Endpoint.** `GET /v1/graph/{id}/render?mode=ascii|mermaid` (default `ascii`)
gathers the base facts and returns `{"mode": "...", "text": "..."}`. A missing
graph is `not_found` (404). An unrecognized mode is `bad_request` (400).

**Command.** `cog graph render <id> [--mermaid]` calls the endpoint and prints the
`text` field **raw** — this is the one command whose stdout is not JSON, so the
diagram can be piped to a file or pasted into a mermaid viewer. Errors still
follow the standard envelope on stderr.

## Data Model

None. Render stores nothing; it is a pure function over base facts owned by
`cog-store`. The function lives in `cog-core` so it is unit-testable without a
database or HTTP.

## Interfaces

- **Core**: `cog_core::render::{to_ascii, to_mermaid}` (or one `render(mode)`).
- **Server**: `GET /v1/graph/{id}/render?mode=ascii|mermaid`.
- **CLI**: `cog graph render <id> [--mermaid]` — prints raw text.

## Constraints

- Pure and stateless; deterministic output for a given graph.
- Tombstoned nodes and their edges are excluded.
- Content is never read (opacity preserved); labels are id + status.
- Non-goals: 2D ascii-art layout; content-derived labels or titles; styling,
  colors, or themes; live/animated views.

## Revision History

- 2026-08-06 — DRAFT — initial draft. Built autonomously by dogfooding
  `/plan` → `/implement`.
- 2026-08-06 — ACTIVE — implemented in `cog-core` (render module), `cogd`
  (`GET /v1/graph/{id}/render`), and `cog` (`graph render [--mermaid]`). Verified
  live.
