# spec-cli — cog client

**Status:** ACTIVE
**Last updated:** 2026-08-25

`cog`, the command-line client. It turns `cog <noun> <verb>` invocations into HTTP
calls to `cogd` and prints the JSON response. It holds no domain logic of its own.

## Builds On

- [spec-server.md](spec-server.md) — WHY: every command is a request to a `cogd`
  endpoint. HOW: `cog` maps each `<noun> <verb>` to the matching `/v1` route,
  sends the actor header, and renders the JSON result or error.

Architecture per [ADR-0006](../decisions/0006-client-server-over-http.md).

## Overview

`cog` is a thin client. It resolves where the server is and who the **Actor** is,
sends one HTTP request per invocation, and prints the result as JSON on stdout (or
an error on stderr). Configuration comes from flags, environment, and a nearest
`.cog.config` (KDL) file, in that precedence.

## Behaviors

**Command → request.** Each `cog <noun> <verb>` maps to a `cogd` route (§
Interfaces): mutations `POST /v1/{noun}/{verb}` with a JSON body built from the
arguments, reads `GET`. The response is printed verbatim as JSON.

**Server locator.** Base URL precedence: `--server <url>` > `$COG_ADDR` >
`.cog.config` `client.url` > `http://127.0.0.1:7666`.

**Actor.** Precedence: `--actor <id>` > `$COG_ACTOR` > `.cog.config` `client.actor`
> the OS user (`$USER`). Sent on every mutation as the `X-Cog-Actor` header.

**Config file.** The nearest `.cog.config`, found by walking up from the current
directory (like `.git`). KDL. The `client` block supplies `actor` and `url` with
flag > env > config > default precedence. The optional `notes` block is shared
with `cogd` and supplies its authoritative valid-topic set; the client tolerates
and preserves that server-owned setting but does not enforce it locally.

**JSON input.** Where a command takes JSON (node/omega content), the argument
accepts inline JSON, `@path` to read a file, or `-` to read stdin.

**Output & errors.** Success → the server's JSON object/array on stdout, exit 0.
Any non-2xx → the server's `{"error":{"code","message"}}` printed on stderr, exit
1. Argument/usage errors exit 2 (clap). No server reachable → a clear
`no cog server reachable at <url>` error on stderr that includes the underlying
transport cause and a hint about loopback/network permission for sandboxed
agents, exit 1; `cog` never autostarts one.

## Data Model

`cog` owns no persistent state. Its only configuration artifact is `.cog.config`:

```kdl
client {
    actor "scott"
    url "http://127.0.0.1:7666"
}
notes {
    valid-topics "decision" "progress" "deviation" "blocker" "authorization" "finding" "verification" "review" "deployment"
}
```

Wire request/response shapes are defined by `spec-server`; `cog` does not redefine
them.

## Interfaces

The command surface. Ids and inputs are positional or flag arguments; each row
maps to the `spec-server` route noted.

**Mutations** (send `X-Cog-Actor`):

| command | → route |
| --- | --- |
| `cog graph create <name> [--description] [--omega <json>]` | `POST graph/create` |
| `cog graph edit <id> [--name] [--description]` | `POST graph/edit` |
| `cog graph seal|unseal <id>` | `POST graph/{seal,unseal}` |
| `cog node add <graph> --content <json>` | `POST node/add` |
| `cog node edit <id> --content <json>` | `POST node/edit` |
| `cog node remove <id>` | `POST node/remove` |
| `cog node claim|release|reopen <id>` | `POST node/{claim,release,reopen}` |
| `cog node close <id> --resolution <done\|failed\|abandoned>` | `POST node/close` |
| `cog edge add|remove <graph> <from> <to>` | `POST edge/{add,remove}` |

**Reads**:

| command | → route |
| --- | --- |
| `cog graph list` | `GET /graphs` |
| `cog graph get <id>` | `GET /graph/{id}` |
| `cog graph status <id>` | `GET /graph/{id}/status` |
| `cog graph ready <id>` | `GET /graph/{id}/ready` |
| `cog graph islands <id>` | `GET /graph/{id}/islands` |
| `cog graph nodes <id> [--include-tombstoned]` | `GET /graph/{id}/nodes` |
| `cog graph edges <id>` | `GET /graph/{id}/edges` |
| `cog graph log <id> [--since <seq>] [--limit <n>] [--kind <k>…] [--follow]` | `GET /graph/{id}/log[?since&limit&kind&follow]` |
| `cog node get <id>` | `GET /node/{id}` |
| `cog node log <id> [--since <seq>] [--limit <n>] [--kind <k>…] [--follow]` | `GET /node/{id}/log[?since&limit&kind&follow]` |
| `cog config valid-topics` | `GET /config/valid-topics` |
| `cog events [--since] [--limit] [--kind…] [--entity-kind…] [--topic] [--address] [--follow]` | `GET /events[?filters&follow]` |

Proposed (see [spec-prototypes](spec-prototypes.md)): `cog graph prototype|unprototype <id>`,
`cog graph clone <source> <target>`, and `cog graph list --prototypes`.

## Constraints

- Thin: parse arguments, resolve config, make one request, render the response.
  No domain logic, no local state, no caching.
- One request per invocation.
- Non-goals (later / other specs): interactive shell; auth; client-side
  enforcement of the server's note-topic policy.

## Revision History

- 2026-08-06 — DRAFT — initial draft. Client half of ADR-0006; builds on
  `spec-server`.
- 2026-08-06 — ACTIVE — implemented as the `cog-cli` crate (`cog`, reqwest + kdl).
  Verified end to end against a live `cogd`.
- 2026-08-12 — ACTIVE — added `cog config valid-topics`, a server-backed read of
  the effective note-topic policy.
- 2026-08-25 — ACTIVE — added `cog events` JSON recall and JSON-lines SSE follow
  for the installation event feed (see spec-events).
