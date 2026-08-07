# Backlog

Open, deferred, and flagged work. The *future*. See `docs/worklog/` for the past
and `docs/decisions/` for the why.

Status legend: `IN-FLIGHT` · `READY` · `DEFERRED` · `NEEDS-DECISION`

## Done

- **Graph substrate** — `spec-graph` + `spec-storage` `ACTIVE`, implemented in
  `cog-core` + `cog-store`. See the 2026-08-06 worklog.

## Open

- **Write `spec-cli`** — `READY` — `spec-server` (DRAFT) now exists; client
  decisions already settled (ADR-0006, noun-verb commands, locator/actor/config
  precedence, JSON I/O). A thin client spec over the server's wire protocol.
- **Implement `cogd` + `cog` + store discovery reads** — `READY` (after the
  specs) — the two binaries per `spec-server`/`spec-cli`; add `list_graphs` /
  `list_nodes` to `cog-store` (the `spec-storage` revision).

## Notes

- `spec-server` is `DRAFT`; the two design reviewers are still unwired, so it has
  had only inline self-review.
- **Prototypes** — `DEFERRED` — parameterized, repeatable definitions that
  instantiate into graphs; where "deviation from plan" comparison lives.
- **id human-facing prefix** — `DEFERRED` — currently empty; decide a scheme.
- **Multi-process concurrency test** — `DEFERRED` — current test uses threads +
  separate connections, not separate OS processes.
- **Node removal may become disallowed** — `DEFERRED` — long term we may forbid
  removing a node and instead only add / edit / remove edges. For now removal is
  allowed, and blocked while a node is claimed. Revisit when the mutation surface
  is specced.
