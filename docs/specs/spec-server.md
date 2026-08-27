# spec-server — cogd HTTP server

**Status:** ACTIVE
**Last updated:** 2026-08-25

`cogd`, the server that owns `cog-store` and exposes it over a loopback HTTP API.
It defines the wire protocol the `cog` client speaks (see `spec-cli`). Domain
terms in **bold** are defined in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-storage.md](spec-storage.md) — WHY: `cogd` owns a `cog-store` instance and
  every endpoint is a store operation. HOW: it maps each mutation and read to an
  HTTP request and serializes the domain types as JSON.

Architecture per [ADR-0006](../decisions/0006-client-server-over-http.md): two
binaries (`cogd`, `cog`); the client never opens the database.

## Overview

`cogd` is a foreground HTTP server. It holds one `cog-store` `Store` behind a
mutex and serves an RPC-over-HTTP API under `/v1`: mutations are `POST
/v1/{noun}/{verb}` with a JSON body, reads are `GET`. Requests and responses are
`application/json`. The mutating **Actor** arrives in an `X-Cog-Actor` header.
Errors use a single envelope. It binds loopback `127.0.0.1:7666` by default with
no authentication.

Named entities this spec introduces: the endpoint set (§ Interfaces), the error
envelope and code→status map (§ Behaviors), and the default port `7666`.

## Behaviors

**Request handling.** Each request is decoded, the mutating ones locking the
mutex, applied to the store, and the result serialized. A mutation and its store
transaction are one unit — `cogd` adds no state of its own.

**Concurrency.** The single `Store` sits behind a mutex, so all requests
serialize (reads included). Correct and simple for a local tool; a connection
pool for concurrent reads is a future change, not now.

**Actor.** Every mutation requires an `X-Cog-Actor` header; its value is passed to
the store as the mutation's actor. A mutation without the header is rejected
(`actor_required`, 400) — attribution is mandatory. Reads ignore the header.

**Errors.** Any failure returns `{"error":{"code":"…","message":"…"}}` with the
status:

| code | status |
| --- | --- |
| `bad_request` (malformed/missing body), `actor_required` | 400 |
| `not_found` | 404 |
| `conflict`, `sealed`, `claimed_removal` | 409 |
| `cycle`, `cross_graph` | 422 |
| `id_exhausted`, and internal (`sqlite`, `json`) | 500 |

Store `Error` variants map to the like-named codes; `bad_request` and
`actor_required` originate in `cogd` before the store is reached.

**Database.** Resolution: `--db` > `$COG_DB` > default `$HOME/.cog/cog.db`.
`cogd` opens the store (running migrations) at startup.

**Configuration.** At startup, `cogd` discovers the nearest `.cog.config` by
walking upward from its current directory. The optional KDL
`notes { valid-topics "…" }` setting becomes the store's authoritative allowlist
for new note writes. Missing configuration leaves topics unrestricted. A
malformed file, invalid configured topic, or duplicate configured topic fails
startup rather than silently weakening the policy.

**Configuration read.** `GET /v1/config/valid-topics` reports the policy loaded
by the running server as `{restricted, valid_topics}`. A configured allowlist
returns `restricted: true` and its deterministically sorted values. An
unconfigured server returns `restricted: false` and an empty array. The read is
authoritative for the running process; it does not re-read the file.

**Lifecycle & bind.** `cogd` runs in the foreground until killed; daemonizing is
the operator's job. It binds `127.0.0.1:7666` by default (`--addr` overrides), no
auth. `GET /v1/health` returns `{"status":"ok","version":"…"}` for the client's
reachability check.

## Data Model

`cogd` owns no persistent state; `cog-store` (SQLite) is the durable owner. Wire
values are the JSON serialization of the `cog-core` domain types — `Graph`,
`Node`, `Edge`, `LogEntry`, and the derived `GraphState` (`{status, islands,
sealed}`). Request bodies carry only ids and inputs; `content` fields are opaque
JSON forwarded verbatim to the store.

## Interfaces

All paths are under `/v1`. Success bodies are bare JSON (no envelope); errors use
the envelope above.

**Mutations** — `POST`, JSON body, `X-Cog-Actor` required. Creates return the new
object; the rest return `{"ok":true}`.

| endpoint | body | response |
| --- | --- | --- |
| `graph/create` | `{name, description, omega_content?}` | `Graph` |
| `graph/edit` | `{id, name?, description?}` (each optional; a partial edit) | `{ok}` |
| `graph/seal` / `graph/unseal` | `{id}` | `{ok}` |
| `node/add` | `{graph, content}` | `Node` |
| `node/edit` | `{node, content}` | `{ok}` |
| `node/remove` | `{node}` | `{ok}` |
| `node/claim` / `node/release` / `node/reopen` | `{node}` | `{ok}` |
| `node/close` | `{node, resolution}` | `{ok}` |
| `edge/add` / `edge/remove` | `{graph, from, to}` | `{ok}` |

**Reads** — `GET`, no body, no actor.

| endpoint | response |
| --- | --- |
| `/graphs` | `[Graph]` |
| `/graph/{id}` | `Graph` |
| `/graph/{id}/status` | `GraphState` |
| `/graph/{id}/ready` | `[node id]` |
| `/graph/{id}/islands` | `[node id]` |
| `/graph/{id}/nodes` | `[Node]` (excludes tombstoned; `?include_tombstoned=true`) |
| `/graph/{id}/edges` | `[Edge]` |
| `/graph/{id}/log` | `[LogEntry]`; `?since=&limit=&kind=` (repeatable) filter, `?follow=true` streams SSE (see spec-ops) |
| `/node/{id}` | `Node` |
| `/node/{id}/log` | `[LogEntry]`; same `?since&limit&kind&follow` as the graph log |
| `/config/valid-topics` | `{restricted: bool, valid_topics: [string]}` |
| `/events` | `{cursor, events}`; `?since=&limit=&kind=&entity_kind=&topic=&address=` filters, `?follow=true` streams resumable SSE (see spec-events) |
| `/health` | `{status, version}` |

`/graphs` and `/graph/{id}/nodes` require the `list_graphs` / `list_nodes` store
reads added in the spec-storage revision of this date.

Proposed (see [spec-prototypes](spec-prototypes.md)): `POST /v1/graph/prototype`,
`/v1/graph/unprototype`, `/v1/graph/clone`, and a `?prototype=true` filter on
`GET /v1/graphs`.

Message surface: None.

## State Machine

None — request handling is stateless; all state lives in `cog-store`.

## Constraints

- Loopback bind, no authentication; remote access or auth would change the
  transport contract and needs its own decision.
- One `Store` behind a mutex; all requests serialize.
- Mutations require `X-Cog-Actor`; reads never mutate.
- The API is versioned under `/v1`.
- `cogd` holds no state beyond the store handle; it is safe to restart.
- Configuration is loaded once at startup; changing `.cog.config` requires a
  restart.
- Non-goals (other specs / later): authentication and remote access; a connection
  pool; daemonization; the client (`spec-cli`); prototypes.

## Revision History

- 2026-08-06 — DRAFT — initial draft. Realizes ADR-0006; depends on the
  spec-storage revision adding `list_graphs` / `list_nodes`.
- 2026-08-06 — ACTIVE — implemented as the `cog-server` crate (`cogd`, axum).
  `graph/edit` accepts a partial body (`name`/`description` optional) — the store's
  `edit_graph` now leaves a `None` field unchanged.
- 2026-08-12 — ACTIVE — `cogd` discovers `.cog.config` and applies its optional
  note-topic allowlist to the store.
- 2026-08-12 — ACTIVE — added an effective valid-topic policy read for clients.
- 2026-08-25 — ACTIVE — added `GET /v1/events` installation-wide recall and SSE
  follow with `Last-Event-ID` resume (see spec-events).
