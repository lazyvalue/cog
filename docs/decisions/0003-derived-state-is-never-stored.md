# Derived state is never stored

Cog persists only base facts — nodes, edges, node statuses, and log entries.
Everything computed from them — a node's readiness, a graph's status,
reachability, island membership — is derived on read and is never written back.

## Consequences

No cached derivation can drift from the base facts: a mutation or a reopen
changes every derived result immediately, with nothing to invalidate. The cost is
recomputation on each read, accepted as cheap at this scale.
