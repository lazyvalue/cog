# Worklog: human-readable graph render names

**Date:** 2026-08-09
**Branches touched:** current branch

## Cog execution evidence

- Graph id: `u2n`

### Initial render

```text
graph (frontiers)
frontier 0: Render graph name in every mode [open]
frontier 1: Update naming documentation [open]
frontier 2: Verify graph-name feature [open]
frontier 3: omega [open] (omega)
```

### Node execution

- `7xh` `Render graph name in every mode`: claimed → closed; output: `{"artifact":"crates/cog-core/src/render.rs","behavior":{"ascii":"named header","frontiers":"named header","mermaid":"named enclosing subgraph","fallback":"graph id"},"verification":"9 render tests passed"}`
- `r7w` `Update naming documentation`: claimed → closed; output: `{"artifacts":["DOMAIN.md","docs/specs/spec-graph.md","docs/specs/spec-render.md","README.md"]}`
- `ixj` `Verify graph-name feature`: claimed → closed; output: `{"verification":{"workspace_tests":"165 passed","focused_server_test":"passed","live_render":"passed","diff_check":"clean"}}`
- `xu6` `omega`: claimed → closed; output: `{"outcome":"Rendered graphs identify themselves by human-readable name in every mode."}`

### Notes

- Graph, seq `2`, topic `decision`: graphs already stored names; the feature closes the render-identity gap in all modes and preserves id fallback for empty legacy names.

### Final status

- Status: `complete`

```text
graph render-human-readable-graph-name (frontiers)
frontier 0: Render graph name in every mode [done]
frontier 1: Update naming documentation [done]
frontier 2: Verify graph-name feature [done]
frontier 3: omega [done] (omega)
```

## Built (with status)

- ASCII dependency-tree and frontier renders include the graph name in the first
  line.
- Mermaid renders enclose nodes and edges in a subgraph titled with the graph
  name.
- Empty legacy graph names fall back to graph id, matching node render behavior.
- Domain, graph/render specs, and README now define and document graph names as
  human-readable display labels.

## Open / unresolved

- None.

## Decisions

- No schema or transport change: `Graph.name` already existed throughout the
  store/API/CLI; only render identity was absent.
- Mermaid uses an enclosing subgraph so the graph name is visible in the rendered
  diagram, not merely present in a source comment.

## Verification status

- `cargo test --workspace`: 165 passed, 0 failed.
- Focused HTTP render test covers named ASCII, Mermaid, and frontiers responses.
- Live `cog graph render u2n --frontiers` displays
  `graph render-human-readable-graph-name (frontiers)`.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-09-human-readable-graph-render.md` passes.
- `git diff --check` passes.

## Next

- None.
