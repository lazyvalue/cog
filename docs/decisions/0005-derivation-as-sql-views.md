# Derivation is exposed as SQL views, not a cached column

Derived reads — readiness, the ready set, graph status, islands — are SQL views
whose bodies are recursive CTEs over the base tables. Reads `SELECT` from the
views; nothing derived is stored.

## Considered Options

- **A cached `is_blocked` column** refreshed by triggers or an explicit recompute
  (beads' approach) — rejected: SQLite cannot auto-maintain a stored
  transitive-closure value (generated columns are same-row only; there are no
  materialized views), so a cache needs hand-written recompute plus drift repair —
  beads ships `recompute-blocked` and a `doctor` fix for exactly this. No measured
  need at cog's bounded, epic-sized graphs.

## Consequences

Readiness can never drift from the base facts. Every ready-set or status read runs
a recursive CTE, accepted as cheap at this scale. Adding a cache later means
introducing drift management and amending ADR-0003.
