# Derivation lives in SQL

All derived reads — readiness, reachability, island membership, graph status — are
computed by SQL queries in `cog-store`, not by functions in `cog-core`. There is
one source of truth for the derivation logic.

## Considered Options

- **Pure derivation functions in `cog-core`** over a loaded graph — rejected: it
  splits derivation from the store and risks two implementations drifting. A
  single source of truth in SQL was preferred over a separately-testable pure
  core.

## Consequences

`cog-core` holds domain types and id hashing only; it carries no derivation logic.
Derivation is exercised through the database — recursive CTEs compute path-to-omega
and reachability — so its tests run against SQLite rather than pure functions.
Reversing this means relocating the derivation and its tests.
