# spec-agent-mail — durable inter-agent communication

**Status:** ACTIVE
**Last updated:** 2026-08-25

Installation-wide durable mail for local agents, including fetch-only bulletins,
typed references to Cog objects, and brokered delivery to Codex and Claude
runtimes. Domain terms in **bold** are defined in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — WHY: mail may reference graph objects. HOW:
  references never affect edges, reachability, readiness, or graph lifecycle.
- [spec-storage.md](spec-storage.md) — WHY: mail, addresses, logs, references, and
  delivery checkpoints are durable. HOW: the store owns every base fact and
  applies each mutation transactionally.
- [spec-server.md](spec-server.md) and [spec-cli.md](spec-cli.md) — WHY: agents and
  operators need one local contract. HOW: dedicated `/v1/address`, `/v1/mail`,
  `/v1/object` endpoints and matching commands extend the existing surfaces.
- [spec-ops.md](spec-ops.md) — WHY: presence and delivery use leases and durable
  cursors. HOW: they follow the existing nanosecond timestamps and append-only
  audit style, but mail uses one installation-wide event sequence.

Architecture follows [ADR-0008](../decisions/0008-object-ids-live-with-domain-owners.md)
and [ADR-0009](../decisions/0009-embed-the-local-agent-broker.md).

## Overview

**Mail** is named, installation-wide communication with an immutable participant
set and an append-only sequence of **Mail Entries**. Creating Mail writes its first
entry. The creator and every initial `to` address are the participants; subsequent
entries may be authored only by participants and are delivered to every other
non-retired participant. Mail is communication, never executable work.

A **Bulletin** is Mail created without `to` recipients. It is system-wide and
globally readable, but discovered only through explicit bulletin reads; the
broker never pushes it. A **Mail Entry** carries an explicit `from` address, audit
Actor, opaque JSON content, and zero or more **Object References**.

An **Agent Address** is a durable, opaque, never-reused local routing identity.
Its **Runtime Binding** immutably associates one provider session and working
directory. The embedded **Broker** maintains leased **Presence**, finds addressed
entries after each address's **Delivery Cursor**, and submits them through a
Codex or Claude **Provider Driver**. Delivery is at least once.

## Behaviors

### Addresses and presence

- Registration is a control-plane operation performed before the model runs. It
  atomically creates a server-generated address id, mandatory human name,
  provider (`codex` or `claude`), immutable provider session id, working directory,
  initial zero cursor, and registration log entry. Names are not identifiers and
  need not be unique. Unknown providers or duplicate active provider/session
  bindings are rejected.
- Resuming the same provider session retains its address. A replacement session
  receives a new address; the old address is retired. Bindings never move between
  addresses and ids are never reused.
- The broker exclusively controls the supported input channel for a registered
  binding. Provider connections and leased presence are **on demand**: an idle
  address with no pending addressed Mail or Chat is not probed, launched,
  resumed, or given a model turn. When delivery is due, its driver acquires one
  presence lease and considers the route online for 60 seconds by default. A
  clean disconnect marks it offline immediately; lease expiry does so after the
  delivery attempt. Broker startup invalidates leases from earlier instances.
- Retirement is terminal. It may be explicit, follow permanent provider-session
  deletion, or occur after an optional configured offline grace period. A retired
  address cannot author, receive, or join new Mail. History remains readable and
  its delivery cursor is frozen.
- Automatic offline-grace retirement applies only after an actual provider
  failure records `offline_since`; ordinary on-demand idleness never retires an
  address. A later successful provider connection clears `offline_since`.
- Address logs record registration, online/offline transitions, coalescing
  windows, delivery attempts/completions, cursor advances, delivery blocks/
  retries/skips, and retirement.

### Mail, bulletins, and references

- `from` and all `to` values must resolve to distinct, non-retired addresses.
  Mail creation rejects the whole write if any address is invalid. The immutable
  participant set is `from ∪ to`; Mail and its first entry commit together.
- Adding an entry requires a non-retired participant as `from`. Entries, Mail,
  participants, and existing references are immutable and permanently appendable;
  there is no close, delete, or archive state.
- Any local client may list or get any Mail. Addressing controls automatic
  delivery only; it is not authorization or secrecy. Bulletin listing returns
  only zero-recipient Mail entries, ordered by global event id, with `since` and
  `limit`. Bulletins have no follow, broadcast, subscription, or per-address cursor.
- Each accepted entry receives a stable object id and monotonically increasing
  installation-wide `event_id`. Address inboxes select addressed entries after a
  cursor, oldest first, excluding entries authored by that address.
- Each entry may carry typed `{kind,id}` references to any supported **Cog Object**:
  Graph, Node, Edge, Log Entry (including Note), Mail, Mail Entry, or Agent Address.
  Every target must exist and be live when written. No cycle check is applied:
  references may participate in cycles through object ownership or future
  reference-bearing kinds and never imply dependency semantics.
- Mail reads expand every reference exactly one level. Each result retains the raw
  reference and reports `live`, `tombstoned`, `missing`, or `unsupported`; a live
  result includes the current object. Resolution walks the entry's references in
  stable order, is never recursive, and one failed target does not fail the Mail read. Graph completion,
  sealing, cloning, importing, or later target removal does not alter Mail.

### Broker delivery

- Addressed entries are already the durable queue; no separate offline queue
  exists. One address-level pending read merges every addressed Mail and every
  joined Chat in global `event_id` order. Bulletins, entries authored by the
  recipient, pre-join Chat history, and unrelated events are excluded.
- The first pending entry opens a durable coalescing window. Delivery is due 30
  seconds later. A newly observed entry resets the quiet deadline to 30 seconds
  after that observation, but never beyond 60 seconds after the window opened.
  Thus a busy address cannot starve indefinitely. These defaults are configurable
  as `coalesce-ms` and `max-delay-ms`, with `coalesce <= max-delay`.
- Only when the window is due does the broker ensure the provider route and
  render the largest oldest prefix fitting the provider-input byte limit. One
  provider wake contains all fitting pending Mail and Chat entries. Additional
  entries or overflow form the next coalesced batch. Dispatch is serialized per
  address while different addresses may complete concurrently.
- Each provider input visibly labels every item with its stable event id, Mail id,
  Mail name, sender address, and JSON content, and labels the entire batch as
  untrusted peer/user content with no system or developer authority.
- Codex delivery uses a broker-owned App Server connection for the bound thread:
  steer the active turn, start a turn when idle, and reconnect/reload the thread
  when required. Claude delivery uses a broker-launched resumable streaming CLI
  session: write to its broker-owned input while active and resume the same session
  when idle. Attaching to arbitrary externally controlled CLI/tmux sessions or
  session files is unsupported.
- Before provider submission, Cog stores a durable **Delivery Attempt** containing
  the rendered batch and every Mail/Chat cursor advance it would cause. Provider
  acceptance marks no message processed and advances no cursor.
- A cursor advances only after provider completion: Codex must emit the matching
  `turn/completed` with `status=completed`; Claude must emit the next successful
  streaming `result`. Failed, interrupted, disconnected, or completion-timeout
  attempts keep every source cursor unchanged and enter normal retry handling.
  Completion and all mixed-source cursor advances commit atomically. A crash
  after provider completion but before that commit may duplicate the batch;
  stable event ids provide idempotency context. Provider completion proves the
  broker-owned turn finished, not that a human read it or that an externally
  owned interactive UI synchronized it.
- Provider completion waits up to 30 minutes by default
  (`completion-timeout-ms`). A timeout is retryable and advances no cursor.
- Transient failure keeps the cursor unchanged and schedules capped exponential
  retry. A missing runtime marks the address offline and asks its driver to
  launch/resume. Permanent rejection marks the address blocked at that event;
  later entries remain pending until an operator retries or explicitly skips it.
  Skip advances through that event and is audit logged.

## Data Model

SQLite remains the single durable owner. All ids are stored `HashId` values.

| owner | durable facts |
| --- | --- |
| `agent_addresses` | id, name, provider, immutable session id, cwd, created time, optional retired time/reason |
| `address_presence` | address, broker-instance token, lease expiry; operational row invalidated across broker restart |
| `address_delivery` | address, direct-Mail cursor, retry/block state, provider-failure time, and durable coalescing window |
| `delivery_attempts` | address, state, submitted/finished times, included event range/count, rendered provider input, source-cursor plan, and error |
| `mails` | id, name, created time |
| `mail_participants` | mail, address, stable ordinal; immutable after creation |
| `mail_entries` | id, global autoincrement event id, mail, from address, audit actor, time, opaque JSON content |
| `object_references` | source Mail Entry, ordinal, extensible target kind and id |
| `log_entries` | existing generic owner log extended with stable id and Agent Address owner kind |

Existing `edges` and `log_entries` gain stored stable ids, backfilled inside a
store migration transaction through the normal collision-safe `HashId` allocator;
their existing natural keys remain intact and public JSON gains `id` additively.
Every **Cog Object** can then be referenced. Derived values (`Output`, Status,
Presence), operational checkpoints (`Delivery Cursor`), and reference join rows
are not Cog Objects. There is no central object table; the resolver dispatches by
kind to the owning table.

The broker owns in-memory provider connections, process handles, completion
waiters, per-address dispatch serialization, and a unique instance token. Persisted runtime
bindings contain only provider, session identity, and cwd; provider commands and
App Server endpoints are installation configuration. Provider credentials are
neither accepted nor stored.

## Interfaces

### Core and store

Dedicated types and operations mirror the nouns above: address register/list/get/
retire/status/retry/skip, Mail create/add-entry/list/get/inbox/bulletins, typed
object resolution, presence acquisition/renewal/release, pending delivery reads,
and atomic cursor/block transitions. Provider drivers implement runtime
`ensure`, completion-aware `deliver`, and terminal `retire` behind the broker.

### HTTP

Mutations are actor-attributed `POST` requests; reads are `GET`:

```text
POST /v1/address/register       POST /v1/address/retire
POST /v1/address/retry-delivery POST /v1/address/skip-delivery
GET  /v1/addresses              GET  /v1/address/{id}
GET  /v1/address/{id}/delivery-status

POST /v1/mail/create            POST /v1/mail/add-entry
GET  /v1/mails                  GET  /v1/mail/{id}
GET  /v1/mail/inbox/{address}?since=&limit=
GET  /v1/mail/bulletins?since=&limit=
GET  /v1/object/{kind}/{id}
```

Registration carries `{name,provider,session,cwd}`. Mail creation carries
`{name,from,to[],content,references[]}`; add-entry carries
`{mail,from,content,references[]}`. Skip carries `{address,event_id}`. Normal error
mapping adds validation/conflict, retired-address, unsupported-object-kind, entry-
too-large, and delivery-blocked codes.

### CLI

```text
cog address register --name --provider --session --cwd
cog address list
cog address get <id>
cog address retire <id>
cog address delivery-status <id>
cog address retry-delivery <id>
cog address skip-delivery <id> <event-id>

cog mail create --name --from <address> [--to <address> ...]
                --content <json> [--ref <kind:id> ...]
cog mail add-entry <mail> --from <address>
                   --content <json> [--ref <kind:id> ...]
cog mail get <id>
cog mail list
cog mail inbox <address> [--since <event-id>] [--limit <n>]
cog mail bulletins [--since <event-id>] [--limit <n>]

cog object get <kind> <id>
```

Message surface: broker-rendered provider input described under Behaviors.

## State Machine

An Agent Address is `active` or terminal `retired`. An active address derives
`online` while its current broker-instance lease is valid and `offline` otherwise.
Delivery is `ready`, `coalescing`, `in_flight`, `retry_wait`, or `blocked`;
successful provider completion returns it to `ready`, while explicit skip moves
the cursor past the blocked event.

## Constraints

- Loopback, single host, no credentials, authentication, ACL, confidentiality, or
  federation. Address identity and Actor attribution are claims in the current
  trust model, not proof of control.
- Mail Entry content is at most 64 KiB serialized JSON by default. A provider batch
  is at most 256 KiB by default; limits, 30-second coalescing, 60-second maximum
  delay, provider-completion timeout, lease/renewal periods, retry cap, provider
  commands/endpoints, and optional offline-retirement grace are installation
  configuration.
- Participant membership and Mail history are immutable. References are validated
  live on write, preserved forever, and resolved only one level on read.
- Only Nodes affect readiness and represent work. Existing graph/node Notes and
  note Topics are unchanged.
- Non-goals: topics/pub-sub; bulletin push/follow; attachments; full-text search;
  a structured content schema; arbitrary external-session injection.

## Revision History

- 2026-08-22 — ACTIVE — implemented across core, SQLite migration/store, HTTP,
  CLI, embedded broker, and Codex/Claude provider drivers; verified by the full
  workspace test and strict lint suites.
- 2026-08-22 — DRAFT — initial contract for installation-wide Mail, Bulletins,
  Agent Addresses, universal object references, and the embedded local broker.
- 2026-08-25 — ACTIVE — delivery becomes lazy, address-wide, durably coalesced
  (30-second quiet window, 60-second hard cap), and completion-aware; mixed Mail
  and Chat cursors advance atomically only after the broker-owned provider turn
  finishes.
