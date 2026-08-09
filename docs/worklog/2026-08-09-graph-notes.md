# Worklog: graph-owned notes

**Date:** 2026-08-09
**Branches touched:** current branch

## Built (with status)

- **Graph-owned notes** — `spec-notes` remains ACTIVE. `cog graph add-note`
  appends an operator note directly to the graph log; `cog graph read-notes`
  reads those entries with the existing topic filter.
- The previous graph-wide aggregation of node-owned notes remains available as
  `cog graph read-node-notes` and `GET /v1/graph/:id/node-notes`.
- Implemented across `cog-store`, `cogd`, and `cog`, with store, request-mapping,
  and HTTP seam coverage. No schema migration was needed.

## Open / unresolved

- No new open work. The command/route semantic change is intentional: callers
  using the old grouped `graph read-notes` response must use
  `graph read-node-notes` instead.

## Decisions

- **Owner-local reads are symmetric.** `graph read-notes` and `node read-notes`
  both return notes owned by the named entity. The cross-node aggregation gets
  an explicit name instead of overloading the graph-owned response shape.
- **Graph notes respect the seal and are not cloned/imported.** They are
  historical mutations on a specific graph, not reusable workflow definition.
- No ADR minted; these are scoped extensions of the existing notes contract and
  are recorded in `spec-notes`.

## Verification status

- `cargo test --workspace`: **165 passed**, 0 failed, 0 warnings.
- `git diff --check`: clean.
- Store and HTTP tests cover ownership separation, graph-log visibility, topic
  filtering, invalid topics, absent graphs, and sealed graphs. CLI tests cover
  JSON input, both read routes, and query encoding.
- `cargo fmt --all -- --check` was run but the repository has broad pre-existing
  rustfmt drift under the installed formatter; formatting the whole workspace
  would rewrite unrelated code, so no bulk format was applied.

## Next

- Release notes should call out the `graph read-notes` response change for any
  external scripts; use `graph read-node-notes` for the former grouped result.
