# Backlog

Open, deferred, and flagged work. The *future*. See `docs/worklog/` for the past
and `docs/decisions/` for the why.

Status legend: `IN-FLIGHT` · `READY` · `DEFERRED` · `NEEDS-DECISION`

## Open

- **Spec the domain model** — `NEEDS-DECISION` — Graph / Node / Edge, hash-id
  scheme, status derivation, mutation rules. Run `/spec` before implementing
  beyond the current scaffold.
- **Spec the CLI surface** — `DEFERRED` — command set, JSON output shapes,
  stdin/file input. Depends on domain model spec.
- **Server** — `DEFERRED` — transport and lifecycle. Deferred until CLI and core
  are proven.
- **Node removal may become disallowed** — `DEFERRED` — long term we may forbid
  removing a node and instead only add / edit / remove edges. For now removal is
  allowed, and blocked while a node is claimed. Revisit when the mutation surface
  is specced.
