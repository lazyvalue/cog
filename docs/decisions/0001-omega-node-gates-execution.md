# Connectivity to the omega node gates execution

Every graph has one automatically-constructed omega node; a graph completes when
its omega node closes. A node is executed only if it can trace a directed path to
the omega node — a node without such a path (an *island*) is permitted to exist
but never becomes ready.

## Considered Options

- **Implicit edges to omega** (every sink node auto-points to omega) — rejected:
  it hides the graph's real shape and makes "is this work on the completion path?"
  unanswerable from the edges alone.
- **Reject island nodes at insert** — rejected: mutation must stay flexible, so a
  node can be added before the edge that connects it to the completion path.

## Consequences

Readiness has three conditions (path-to-omega, all predecessors closed, open), so
the ready set is exactly the work that both can run and contributes to completion.
Islands are a normal, recorded intermediate state during mutation, not an error.
