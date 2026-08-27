# spec-events — installation mutation feed

**Status:** ACTIVE
**Last updated:** 2026-08-25

A single durable, resumable **Installation Event Feed** lets local clients
invalidate Home, Topic, Graph, Bulletin, Chat, and Agent views without polling
each resource. It complements owner-local graph/node logs and communication
delivery cursors; it does not replace either.

## Builds On

- [spec-storage.md](spec-storage.md) — SQLite transactions and forward-only
  migrations make an event durable atomically with its mutation.
- [spec-ops.md](spec-ops.md) — existing owner-local log recall and SSE framing.
- [spec-agent-mail.md](spec-agent-mail.md) and
  [spec-topics.md](spec-topics.md) — the installation-scoped objects and Topic
  Addresses whose views need invalidation.

## Contract

Every committed domain mutation appends one or more immutable Installation
Events in the same transaction. Events have one installation-wide, strictly
increasing `event_id`; `event_id` is the resumable cursor and is never reused.
Transactions that roll back publish no events. The feed starts when migration
0010 is applied; older owner-local logs are not synthesized into it.

The JSON envelope is:

```json
{
  "event_id": 42,
  "at": 1787680000000000000,
  "actor": "codex",
  "kind": "chat_entry_sent",
  "entity_kind": "chat",
  "entity_id": "x9k",
  "graph_id": null,
  "address_id": null,
  "topic_addresses": ["projects/cog/mail::chat"],
  "data": {}
}
```

- `kind` is the stored mutation/log kind. Consumers must tolerate new kinds.
- `entity_kind` and `entity_id` identify the mutated owner (`graph`, `node`,
  `mail`, `chat`, `agent_address`, or `topic_binding`). Consumers must tolerate
  new entity kinds.
- `graph_id` identifies the affected Graph for graph- and node-owned events.
- `address_id` identifies the affected Agent Address for address-owned events.
- `topic_addresses` contains every live Topic Address bound to the affected
  Graph, Bulletin, or Chat at event creation time. Topic binding creation and
  removal events contain the changed address explicitly.
- `data` is mutation-specific JSON copied from the durable owner log, or the
  Topic binding target for binding events. It is diagnostic metadata, not a
  stable materialized-view schema.

An object mutation and each Topic binding created by the same API call are
distinct, adjacent events in the same transaction. An idempotent Topic bind
that changes no state appends no event. Tombstoning a binding emits
`topic_removed` and preserves the removed address in `topic_addresses`.

## Recall and Follow

`GET /v1/events` accepts:

- `since=<event_id>` — events with `event_id > since`; omitted means `0`.
- `limit=<n>` — oldest-first result bound, clamped to `0..1000`; default `100`.
- repeatable `kind=<kind>` — OR filter by mutation kind.
- repeatable `entity_kind=<kind>` — OR filter by entity kind.
- `topic=<path-or-address>` — events whose captured Topic Addresses contain
  that exact address or descend from that Topic path.
- `address=<agent-address-id>` — events whose `address_id` matches.
- `follow=true` — return Server-Sent Events instead of JSON.

Without `follow`, the response is `{ "cursor": N, "events": [...] }`, where
`cursor` is the installation high-water event id observed by that read. A
consumer can read a cursor with `limit=0`, fetch initial views, then follow from
that cursor; mutations during the view fetch are replayed.

With `follow`, Cog first replays the filtered backlog, then tails newly committed
events. Every SSE frame uses `event: mutation`, `id: <event_id>`, and the complete
JSON envelope as `data`. `Last-Event-ID` seeds `since` only when the query omits
`since`. `limit` bounds the initial replay only, never the live tail. Keep-alive
comments preserve idle connections. Reconnect with the last accepted id for
gap-free, duplicate-free replay from Cog's perspective.

`cog events` maps to JSON recall. `cog events --follow` maps to SSE and prints
one event envelope as JSON per line. It accepts the same `--since`, `--limit`,
repeatable `--kind`, repeatable `--entity-kind`, `--topic`, and `--address`
filters.

## UI Invalidation

- Every event invalidates the installation Home view.
- A non-null `graph_id` invalidates that Graph view.
- Every `topic_addresses` item invalidates its exact Topic Address view and
  every ancestor Topic path view.
- A non-null `address_id` invalidates that Agent view.
- Bulletin, Chat, and Mail detail views use `entity_kind` plus `entity_id`.

These are invalidation hints, not replacement state. After an event, clients
re-read the affected view through its canonical read endpoint. Unknown kinds or
metadata fields must trigger conservative Home/entity revalidation rather than
disconnecting the feed.

## Constraints and Non-goals

- Installation-local and unauthenticated, matching the loopback server trust
  model.
- Append-only and retained indefinitely in v1; compaction is future work.
- One feed, not one connection or cursor per object. Cursors are consumer-owned;
  Cog stores no read/unread state for this feed.
- No pre-migration backfill, state reconstruction, transactional snapshot API,
  cross-installation federation, or exactly-once client processing.
- Owner-local graph/node log `seq` and Mail/Chat delivery cursors remain separate
  contracts with separate meanings.

## Revision History

- 2026-08-25 — ACTIVE — initial contract, requested by the Yalda UI integration.
