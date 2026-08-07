# Backlog

Open, deferred, and flagged work. The *future*. See `docs/worklog/` for the past
and `docs/decisions/` for the why.

Status legend: `IN-FLIGHT` · `READY` · `DEFERRED` · `NEEDS-DECISION`

## Done

- **Graph substrate** — `spec-graph` + `spec-storage` `ACTIVE`, implemented in
  `cog-core` + `cog-store`. See the 2026-08-06 worklog.

## Open

- **Spec the CLI surface** — `IN-FLIGHT` — `spec-cli` interview underway (command
  taxonomy, db/actor resolution, JSON input, output/error convention). Builds on
  `spec-storage`.
- **Implement `cog-cli`** — `READY` (after `spec-cli`) — reconcile the scaffold
  `hash-id` demo to the real store API.
- **Server** — `DEFERRED` — transport and lifecycle. Deferred until the CLI proves
  the store API.
- **Prototypes** — `DEFERRED` — parameterized, repeatable definitions that
  instantiate into graphs; where "deviation from plan" comparison lives.
- **id human-facing prefix** — `DEFERRED` — currently empty; decide a scheme.
- **Multi-process concurrency test** — `DEFERRED` — current test uses threads +
  separate connections, not separate OS processes.
- **Node removal may become disallowed** — `DEFERRED` — long term we may forbid
  removing a node and instead only add / edit / remove edges. For now removal is
  allowed, and blocked while a node is claimed. Revisit when the mutation surface
  is specced.
