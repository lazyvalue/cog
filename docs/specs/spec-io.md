# spec-io — node output and inputs

**Status:** ACTIVE
**Last updated:** 2026-08-07

The communication half of cog: a node produces an **output** when it closes, and a
node's **inputs** are its predecessors' outputs, so results flow downstream along
the edges. cog is the bus — it never reads the JSON. Pull, not push. Domain terms
in **bold** are in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: output is a base fact on a node; a node's
  inputs are the outputs of its predecessors. HOW: adds an `output` column and an
  `inputs` read that follows incoming edges.
- [spec-ergonomics.md](spec-ergonomics.md) — WHY: the claim path can bundle inputs.
  HOW: an opt-in flag on `claim-next`.

## Overview

A worker that closes a node may attach its result as an opaque JSON **output**,
stored on the node. A successor, when it runs, reads its **inputs** — the outputs
of its (closed) predecessors — and proceeds. Because a node is **ready** only when
every predecessor is closed, a ready node's inputs are always complete. This is the
build-system model: a node reads its dependencies' outputs; cog stores and routes
by edge, never interpreting the payload.

## Behaviors

**Output.** `close(actor, node, resolution, output: Option<&Value>)` stores an
optional opaque JSON `output` on the node — a base fact, distinct from `content`
(its input) and from the log. Default null. Reopening and re-closing overwrites it
(one output per node; no history). **Clone** produces fresh nodes with no output (a
clone is a fresh run, not a replay of results).

**Inputs.** `inputs(node)` returns, for each non-tombstoned incoming edge, the
predecessor's `{id, name, output}`. A predecessor closed without an output shows
`output: null`. `get_node` also returns the node's own `output`.

**Claim bundle (opt-in).** `claim-next` with `?with_inputs=true` (client
`--with-inputs`) returns `{node, inputs}` in one call; **without the flag it returns
the bare node, unchanged**. `claim` and `get_node` are unchanged. So the default
shape — the one scripts and `--field` rely on — never breaks; the bundle is there
when a worker wants work and data in one round-trip.

## Data Model

- `nodes` gains `output TEXT` (nullable JSON; a `spec-storage` migration).
  `cog_core::Node` gains `output: Option<Value>`.
- No other new state. `inputs` composes existing edges + node outputs.

## Interfaces

- **Store**: `close` gains an `output` parameter; `inputs(node) -> Vec<(HashId,
  String, Option<Value>)>`; `Node.output`.
- **Server**: `POST /v1/node/close` body gains optional `output`; `GET
  /v1/node/{id}/inputs` → `[{node, name, output}]`; `POST /v1/node/claim-next`
  gains `?with_inputs=true` → `{node, inputs}`.
- **CLI**: `cog node close <id> --resolution <r> [--output <json>]`; `cog node
  inputs <id>`; `cog node claim-next <graph> [--with-inputs]`.

## Constraints

- Output is opaque; cog never reads or validates it.
- Pull model: successors read inputs; cog never pushes an output into a node.
- The `claim-next` response is a bare node by default; `--with-inputs` is opt-in.
- Clone does not copy output.
- Non-goals: pushing outputs into successors; typed/validated outputs; output
  history (one current output per node); output on any state but a close.

## Revision History

- 2026-08-07 — DRAFT — initial draft. Built autonomously by dogfooding
  `/plan` → `/implement`.
- 2026-08-07 — ACTIVE — implemented across `cog-core` (Node.output), `cog-store`
  (migration 0005, output on close, `inputs`), `cogd` (close output, `node
  inputs`, `claim-next ?with_inputs`), and `cog`. Verified: a `build` output flowed
  to the `test` worker via `claim-next --with-inputs` in one call; the default
  claim shape stayed a bare node.
