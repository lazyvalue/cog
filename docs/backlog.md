# Backlog

Open, deferred, and flagged work. The *future*. See `docs/worklog/` for the past
and `docs/decisions/` for the why.

Status legend: `IN-FLIGHT` · `READY` · `DEFERRED` · `NEEDS-DECISION`

## Done

- **Graph substrate** — `spec-graph` + `spec-storage` `ACTIVE`, implemented in
  `cog-core` + `cog-store`. See the 2026-08-06 worklog.

## Open

- **Spec the server (`spec-server`)** — `IN-FLIGHT` — `cogd` HTTP server owning
  `cog-store`: transport, wire protocol/endpoints, lifecycle, server-side db
  resolution, the port-7666 constant. Prerequisite for `spec-cli`. See ADR-0006.
- **Spec the CLI surface (`spec-cli`)** — `READY` (after `spec-server`) — client
  decisions already settled: noun-verb commands, locator (`--server` > `$COG_ADDR`
  > `.cog.config` `client.url` > `http://127.0.0.1:7666`), actor (`--actor` >
  `$COG_ACTOR` > config > OS user), nearest `.cog.config` (KDL), JSON input
  (inline/`@file`/`-`), output/error convention. A thin client over the server's
  wire protocol. See ADR-0006.
- **Implement `cogd` + `cog`** — `READY` (after the specs) — the two binaries;
  reconcile the scaffold `hash-id` demo.
- **Prototypes** — `DEFERRED` — parameterized, repeatable definitions that
  instantiate into graphs; where "deviation from plan" comparison lives.
- **id human-facing prefix** — `DEFERRED` — currently empty; decide a scheme.
- **Multi-process concurrency test** — `DEFERRED` — current test uses threads +
  separate connections, not separate OS processes.
- **Node removal may become disallowed** — `DEFERRED` — long term we may forbid
  removing a node and instead only add / edit / remove edges. For now removal is
  allowed, and blocked while a node is claimed. Revisit when the mutation surface
  is specced.
