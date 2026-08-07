# spec-prototypes — reusable workflows by cloning

**Status:** ACTIVE
**Last updated:** 2026-08-06

Reusable workflows in cog are ordinary graphs marked as **prototypes** and
**cloned** into a target graph, then tailored by editing. There is no template
document or parameter language (ADR-0007). Domain terms in **bold** are defined in
[DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: a **prototype** is a graph and a **clone**
  produces nodes and edges in a graph. HOW: this spec adds a graph-level prototype
  marker and defines clone over the existing graph model (nodes, edges, omega,
  islands, the graph log).
- [spec-storage.md](spec-storage.md) — WHY: the marker is a stored graph flag and
  clone is a transactional mutation. HOW: it adds a `graphs.prototype` column and a
  `clone` mutation that reuses id allocation and the log append.

The wire and command surfaces are in [spec-server.md](spec-server.md) and
[spec-cli.md](spec-cli.md).

## Overview

A **prototype** is a graph carrying a `prototype` flag — an operator-set boolean,
orthogonal to `sealed`. Only a prototype can be cloned. **Clone** copies a
prototype's non-omega nodes and their internal edges into a target graph as fresh
`open` nodes, to be wired into the target by ordinary edge mutations. A workflow is
reused by cloning a prototype and editing the result; how far execution then drifts
is read from the target's graph log.

## Behaviors

**The prototype marker.** A graph's `prototype` flag is set and cleared by operator
mutations (like seal/unseal) and is independent of `sealed`. Marking and unmarking
are **exempt from the sealed guard** (as seal/unseal are), so a sealed graph can be
made a prototype. The flag gates clone — cloning a non-prototype source is rejected
— and lets a graph listing filter to prototypes. A prototype is often also sealed to
keep the canonical copy stable, but that is the operator's choice.

**Clone.** `clone(source, target)` requires that `source` is a prototype, `target`
is not sealed, and `source ≠ target`; a missing source or target is `not_found`. In
one transaction it:

- creates, for each non-omega node of `source`, a fresh node in `target` — a new
  id, the source content copied verbatim, status `open`, an empty log;
- adds, for each `source` edge whose endpoints are both non-omega, the
  corresponding edge between the two new nodes;
- copies nothing touching the source omega, so the cloned sink nodes have no path
  to the target's omega — they are **islands** until wired in;
- leaves the target's omega and existing nodes untouched;
- appends one graph-log event to `target` recording the `source` graph id and the
  source→new node-id mapping.

Leaving the cloned sinks as islands is deliberate: a terminal node the operator
forgets to wire simply never becomes ready, rather than being auto-attached to the
target omega — which would be wrong when several prototypes are cloned into one
target. A prototype with only its omega clones zero nodes and still records the
clone event.

The cloned nodes are fresh ids that reference only each other, and the copied
subgraph is acyclic by construction (the source is acyclic, minus omega). Clone
therefore inserts the copied edges directly, **skipping the per-edge cycle check
and the omega-outgoing guard** that `add_edge` applies — the invariant licenses the
shortcut. Clone is repeatable: cloning several prototypes into one target, then
wiring them together, is the normal way to compose a workflow.

The single clone event is the one **multi-structural** exception to ADR-0002's
one-entry-per-mutation rule. It carries the node mapping, not the copied edges;
graph structure is read from the `nodes`/`edges` tables, not reconstructed from the
log, so the event does not need to be structurally self-contained.

**Deviation.** cog records only the clone event. Whether an agent records an
execution-time deviation as a node update or a new node is the operator's practice,
not something cog mandates. The graph log — the clone followed by later edits — is
the deviation record; there is no diff against a fixed template.

## Data Model

- `graphs` gains a `prototype` boolean base fact (default false), owned by the
  store — a `spec-storage` revision. The `cog-core` `Graph` type gains a matching
  `prototype: bool`.
- Clone writes node and edge rows into the target and one `log_entries` row; the
  source→new id mapping lives in that event's `data`, not in a stored per-node
  column (ADR-0007, ADR-0003).

## Interfaces

Additions to the existing surfaces, each referencing this spec.

- **Store**: `mark_prototype` / `unmark_prototype(actor, graph)`; `clone(actor,
  source, target) -> Vec<(source_node, new_node)>`; `list_graphs` gains a
  prototype filter.
- **Server** (`spec-server`): `POST /v1/graph/prototype` and `/v1/graph/unprototype`
  (`{id}` → `{ok}`); `POST /v1/graph/clone` (`{source, target}` → the id mapping);
  `GET /v1/graphs?prototype=true`.
- **CLI** (`spec-cli`): `cog graph prototype <id>` / `cog graph unprototype <id>`;
  `cog graph clone <source> <target>`; `cog graph list --prototypes`.

## Constraints

- Only a prototype can be cloned; the target must be unsealed; `source ≠ target`.
- Cloned nodes are always fresh (new ids, `open`, empty logs); the source omega and
  its edges are never copied; cloned sinks are islands until wired.
- No stored per-node provenance; the clone's id mapping lives in the graph-log
  event (derived-deviation, not a stored diff). The clone event is the sole
  multi-structural log entry (ADR-0002 exception).
- Content is copied verbatim and node ids are not rewritten, so a prototype must
  not embed node ids in its content — a copied reference would still point at the
  source node.
- Non-goals: parameters / templating / substitution; prototype composition or
  nesting; gates / async coordination; prototype content-versioning.

## Revision History

- 2026-08-06 — DRAFT — initial draft. Records ADR-0007 (prototypes are clonable
  graphs). Drives revisions to spec-graph (the marker), spec-storage (the column +
  clone), spec-server, and spec-cli. Folds in the two design reviews: single atomic
  clone log event documented as the ADR-0002 exception; acyclic-by-construction
  license to skip cycle checks; mark/unmark exempt from the sealed guard;
  missing-target `not_found`; empty-prototype no-op-with-log; content-id caveat;
  deliberate silent-island default.
- 2026-08-06 — ACTIVE — implemented across `cog-core` (Graph.prototype),
  `cog-store` (migration 0002, mark/unmark, clone), `cogd`
  (`graph/prototype`|`unprototype`|`clone`, `?prototype` filter), and `cog`
  (matching commands). Built by dogfooding: `/plan` created a cog task graph and
  `/implement` drove it with subagents. Verified end to end via the `cog` client.
