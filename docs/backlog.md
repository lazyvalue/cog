# Backlog

Open, deferred, and flagged work. The *future*. See `docs/worklog/` for the past
and `docs/decisions/` for the why.

Status legend: `IN-FLIGHT` · `READY` · `DEFERRED` · `NEEDS-DECISION`

## Done

- **Graph substrate** — `spec-graph` + `spec-storage` ACTIVE, implemented in
  `cog-core` + `cog-store`.
- **Client/server** — `spec-server` + `spec-cli` ACTIVE, implemented as `cogd`
  (`cog-server`) and `cog` (`cog-cli`); discovery reads added to `cog-store`.
  Verified end to end.
- **Prototypes** — `spec-prototypes` ACTIVE, implemented (marker + clone across
  all crates). Built by dogfooding `/plan` → `/implement` over a cog task graph;
  clone verified end to end.
- **Render** — `spec-render` ACTIVE, implemented (`cog graph render [--mermaid]`).
  Built autonomously via `/plan` → `/implement`; verified live.

## Open

- **`node claim-next <graph>`** — `READY` — atomic "claim one ready node and
  return it" dispatch primitive. Surfaced dogfooding: the orchestration loop is
  `graph ready` + `node claim <id>` by hand, and races with concurrent workers.
- **Human node labels** — `NEEDS-DECISION` — a first-class optional display label
  on nodes (outside opaque content) so nodes can be referenced/read without an
  external id map. Biggest felt friction in plan→implement.
- **Porcelain output** — `READY` — an `--id-only` (or `-q`) mode on create/add so
  ids can be captured in shell without parsing JSON.
- **Bulk graph construction** — `DEFERRED` — submit a whole graph (nodes+edges) in
  one request / import from JSON, so `/plan` is one call not N+M round-trips.
- **Log filtering** — `DEFERRED` — `graph log --kind <k>` / per-node filters.
- **id human-facing prefix** — `DEFERRED` — currently empty; decide a scheme.
- **Multi-process concurrency test** — `DEFERRED` — current test uses threads +
  separate connections, not separate OS processes.
- **Node removal may become disallowed** — `DEFERRED` — long term we may forbid
  removing a node and instead only add / edit / remove edges. For now removal is
  allowed, and blocked while a node is claimed. Revisit when the mutation surface
  is specced.

## Notes

- The two `/spec` design reviewers (adversarial + architecture) are now wired into
  the skill. The four pre-prototype specs had inline self-review only; re-review
  them if revisited.
