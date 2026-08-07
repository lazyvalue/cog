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

## Open

- **Implement prototypes** — `READY` — `spec-prototypes` (DRAFT, both reviewers
  run). Add the `graphs.prototype` column + `mark_prototype`/`unmark_prototype` +
  `clone` to `cog-store`, the endpoints to `cogd`, and the commands to `cog`;
  `cog-core` `Graph` gains `prototype`.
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
