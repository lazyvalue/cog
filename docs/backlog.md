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
- **Render** — `spec-render` ACTIVE, implemented (`cog graph render [--mermaid]`,
  ascii is a dependency-tree drawing). Built autonomously via `/plan` →
  `/implement`; verified live.
- **Ergonomics** — `spec-ergonomics` ACTIVE: mandatory node **names** (shown in
  render), **`claim-next`** dispatch primitive (with **`--wait`** long-poll),
  **`--field`** extraction, one-call **import**. The four dogfooding gaps, closed;
  `claim-next --wait` makes cog a real work queue. Verified end to end.
- **Ops** — `spec-ops` ACTIVE: **leases** (heartbeat + reclaim of dead workers),
  **durable shutdown** (SIGTERM checkpoint + `admin checkpoint`), **`graph watch`**
  (SSE). Verified end to end, including surviving SIGTERM + WAL deletion.

## Open

- **Node output + inputs** — `READY` (next) — `close --output <json>` stores an
  output on the node; `node inputs <id>` returns predecessors' outputs; opt-in
  `claim-next --with-inputs` bundles `{node, inputs}` (option 3 — claim stays a
  bare node by default). The "communication" half of the brief.
- **Topics on updates** — `READY` — `node update <id> --topic <t> --data <json>` +
  `graph updates <g> --topic <t>` grouped by node. Subsumes a deviation view and
  log filtering; operator picks the topics.
- **Log filtering** — subsumed by topics on updates (above).
- **Address nodes by name** — `DEFERRED` — `cog node claim <name> --graph <g>`;
  needs graph-scoped name resolution (names are mandatory now but non-unique).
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
